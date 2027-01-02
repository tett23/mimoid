//! Errors that are put into the code and the model, to see that the checks find them (ADR 0475 A2
//! and A3). Each is a list of texts and what comes in their place.

use super::text;
use super::tlc::MODEL;

pub const THREADS_C: &str = "languages/common/src/threads.c";
pub const CONC_HS: &str = "languages/haskell/lib/GHC/Internal/Conc.hs";

/// How small a run finds an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundBy {
    /// The replay with two threads
    Two,
    /// The replay with three threads that start one operation each
    Three,
    /// The replay with three threads that start two operations each, without thunks and safepoints
    ThreeTwice,
    /// The log of `thunks.hs`. `threads.c` says what happens in an order that is not so.
    Log,
}

pub struct Mutant {
    pub id: &'static str,
    pub path: &'static str,
    pub found_by: FoundBy,
    changes: &'static [(&'static str, &'static str)],
}

impl Mutant {
    /// The file with the error in it. A text that is not there fails.
    pub fn apply(&self, text: &str) -> String {
        self.changes
            .iter()
            .fold(text.to_owned(), |text, (old, new)| {
                assert!(
                    text.contains(old),
                    "{}: {} has no `{old}`",
                    self.id,
                    self.path
                );
                text.replace(old, new)
            })
    }

    pub fn text(&self) -> String {
        self.apply(&text(self.path))
    }
}

pub fn mutant(id: &str) -> &'static Mutant {
    MUTANTS
        .iter()
        .find(|m| m.id == id)
        .unwrap_or_else(|| panic!("no mutant {id}"))
}

macro_rules! mutants {
    ($($id:literal $path:ident $found:ident [$($old:literal => $new:literal),+ $(,)?])+) => {
        pub const MUTANTS: &[Mutant] = &[$(Mutant {
            id: $id, path: $path, found_by: FoundBy::$found, changes: &[$(($old, $new)),+],
        }),+];
    };
}

mutants! {
    // t_leave wakes no thread that waits for a thunk.
    "C1" THREADS_C Two [
        "static void t_leave(void) {\n    t_enqueue_all(T_THUNK, 1);" => "static void t_leave(void) {"
    ]
    // The answers of a deadlock and of a cycle are each other's.
    "C2" THREADS_C Two [
        "t_enqueue_all(T_PARKED, -1)) t_enqueue_all(T_THUNK, 0)"
            => "t_enqueue_all(T_PARKED, 0)) t_enqueue_all(T_THUNK, -1)"
    ]
    // A thread that finds its thunk busy again wakes the others.
    "C3" THREADS_C Two [
        "if (again) T_SWAP_THREAD_STATE(t_self->state, NULL);\n    else t_leave();"
            => "(void)again; t_leave();"
    ]
    // t_unpark forgets a thread that does not wait yet.
    "C4" THREADS_C Two ["    else if (t != NULL) t->token = 1;\n" => ""]
    // The last thread of the queue comes first.
    "C5" THREADS_C Three [
        "    t->next_queued = NULL;\n    if (t_first == NULL) t_first = t;\n    \
         else t_last->next_queued = t;\n    t_last = t;"
            => "    t->next_queued = t_first;\n    t_first = t;"
    ]
    // A thread that returns from the system does not take the turn that nothing has.
    "C6" THREADS_C Two ["if (t_now == NULL) t_pass();\n" => "\n"]
    // A thread that ends wakes no thread that waits for a thunk.
    "C7" THREADS_C Two [
        "    t_enqueue_all(T_THUNK, 1);\n    struct thread *before" => "    struct thread *before"
    ]
    // A cycle is found before a deadlock.
    "C8" THREADS_C Two [
        "!t_enqueue_all(T_PARKED, -1)) t_enqueue_all(T_THUNK, 0)"
            => "!t_enqueue_all(T_THUNK, 0)) t_enqueue_all(T_PARKED, -1)"
    ]
    // A thread that returns from the system takes the turn away.
    "C9" THREADS_C Two ["if (t_now == NULL) t_pass();\n" => "t_pass();\n"]
    // t_park leaves the token.
    "C10" THREADS_C Two ["        t_self->token = 0;\n" => ""]
    // A thread counts as in the system only after it has given the turn.
    "C11" THREADS_C Two [
        "        t_in_system++;\n        t_pass();\n" => "        t_pass();\n        t_in_system++;\n",
        "        t_delays++;\n        t_pass();\n" => "        t_pass();\n        t_delays++;\n",
    ]
    // yield wakes no thread that waits for a thunk.
    "C12" THREADS_C Two [
        "    if (t_count > 1) {\n        t_leave();\n        t_enqueue(t_self, 0);"
            => "    if (t_count > 1) {\n        T_SWAP_THREAD_STATE(t_self->state, NULL);\n        \
                t_enqueue(t_self, 0);"
    ]
    // t_unpark does not take the lock. The checks find it because the log lacks its lines. The race
    // itself is for ThreadSanitizer (ADR 0250 A7).
    "C13" THREADS_C Log [
        "static int64_t t_unpark(const int64_t *argv) {\n    pthread_mutex_lock(&t_lock);"
            => "static int64_t t_unpark(const int64_t *argv) {",
        "    else if (t != NULL) t->token = 1;\n    pthread_mutex_unlock(&t_lock);"
            => "    else if (t != NULL) t->token = 1;",
    ]
    // A delay that has ended counts as one for ever.
    "C15" THREADS_C Two [
        "            t_delays--;\n            t_enqueue(t_self, 0);" => "            t_enqueue(t_self, 0);"
    ]
    // putMVar serves no thread that reads when none takes.
    "H1" CONC_HS Two [
        "Nothing -> set r (Full x noQueue) >> mapM_ (give x) (reverse readers)"
            => "Nothing -> set r (Full x noQueue)"
    ]
    // The last thread that came to an MVar is served first.
    "H2" CONC_HS Three [
        "push (Queue front back) !x = Queue front (x : back)"
            => "push (Queue front back) !x = Queue (x : front) back"
    ]
    // A takeMVar that an exception ends stays in the MVar.
    "H3" CONC_HS Two [
        "Empty readers takers -> set r (Empty (without mine readers) (withoutQueue mine takers))\n"
            => "Empty readers takers -> set r (Empty (without mine readers) takers)\n"
    ]
    // takeMVar does not wake the thread whose value comes into the MVar.
    "H4" CONC_HS Two ["    writeIORef slot True\n    wake n\n" => "    writeIORef slot True\n"]
    // putMVar wakes the thread that takes before those that read.
    "H5" CONC_HS Three [
        "    mapM_ (give x) (reverse readers)\n    give x t\n"
            => "    give x t\n    mapM_ (give x) (reverse readers)\n"
    ]
    // A putMVar that an exception ends stays in the MVar.
    "H6" CONC_HS Two [
        "Full y putters -> set r (Full y (withoutQueue (\\(Putter n _ _) -> n == me) putters))"
            => "Full y putters -> set r (Full y putters)"
    ]
    // takeMVar forgets the other threads that put.
    "H7" CONC_HS ThreeTwice ["    set r (Full y rest)\n" => "    set r (Full y (rest `seq` noQueue))\n"]
    // readMVar waits as takeMVar does.
    "H8" CONC_HS Two [
        "set r (Empty (t : readers) takers)" => "set r (Empty readers (push takers t))"
    ]
    // The last thread that came to read is served first.
    "H9" CONC_HS Three [
        "    mapM_ (give x) (reverse readers)\n    give x t\n"
            => "    mapM_ (give x) readers\n    give x t\n",
        "set r (Full x noQueue) >> mapM_ (give x) (reverse readers)"
            => "set r (Full x noQueue) >> mapM_ (give x) readers",
    ]
    // takeMVar waits outside of the MVar when it became full since the first look. This is how it
    // was before it held the turn.
    "H10" CONC_HS Two [
        "    Full x putters -> takeFull r putters >> return (return x)\n"
            => "    Full _ _ -> newTaker >>= awaitValue r\n"
    ]
    // A thread that finds its thunk busy again wakes the others, in the model.
    "M1" MODEL Two [
        "/\\ Become(Pass([Turns EXCEPT !.place[t] = \"thunk\"]))" => "/\\ Become(Leave(t, \"thunk\"))"
    ]
    // Put serves the thread that takes before those that read, in the model.
    "M2" MODEL Three [
        "Unpark(Append(readers[m], Head(takers[m])))" => "Unpark(<<Head(takers[m])>> \\o readers[m])"
    ]
    // CallSystem wakes no thread that waits for a thunk, in the model.
    "M3" MODEL Two [
        "/\\ Become(Leave(t, \"system\"))" => "/\\ Become(Pass([Turns EXCEPT !.place[t] = \"system\"]))"
    ]
}

/// What takeMVar, putMVar and readMVar were before they held the turn (ADR 0250): an operation that
/// has seen that it waits goes on to wait, also when the MVar has changed since then.
pub const WITHOUT_HOLD: &[(&str, &str)] = &[(
    "       IN CASE wait[t].kind = \"take\" -> DoTake(t, m, op)\n",
    "       IN CASE (full[m] = None) # (wait[t].kind # \"put\") ->
                 /\\ wait' = [wait EXCEPT ![t].stage = \"in\"]
                 /\\ answer' = [answer EXCEPT ![t] = \"go\"]
                 /\\ UNCHANGED <<now, queue, place, token, wakes, switches, evals, thunk, cells>>
                 /\\ UNCHANGED <<served, ended>>
            [] wait[t].kind = \"take\" -> DoTake(t, m, op)\n",
)];
