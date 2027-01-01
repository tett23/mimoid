---- MODULE HaskellThreads ----
\* The rules by which the threads of a Haskell program wait and wake (ADR 0216). It follows
\* `languages/common/src/threads.c`, and `takeMVar`, `putMVar` and `readMVar` of
\* `languages/haskell/lib/GHC/Internal/Conc.hs`. A step is what a thread does while it has the
\* turn and does not call the system. An exception ends the evaluation of all thunks of its thread
\* in one step, and the thread goes on after it.
\*
\* A safepoint (ADR 0250) can take the turn from a thread wherever it does not hold it with
\* `prim'holdTurn`. So an operation is one step only as far as it holds the turn. `Switch` and the
\* actions whose names start with it are what `rt_safepoint` does. ADR 0475 compares this model with
\* the code: `HaskellThreads.map.tsv` lists what belongs to what.
EXTENDS Integers, FiniteSets, Sequences

CONSTANTS
    Threads,   \* 1 .. n, where 1 is the main thread
    MVars,
    Thunks,
    MaxOps,    \* How many operations each thread starts
    MaxSwitches  \* How many times safepoints take the turn from a thread

Main == 1

ASSUME Main \in Threads /\ Threads = 1 .. Cardinality(Threads)

VARIABLES
    now,       \* The thread that has the turn, or 0
    queue,     \* The threads that wait for the turn
    place,     \* "run", "queue", "system", "park", "thunk" or "done"
    answer,    \* What the last wait returned: "go", "blocked" or "cycle"
    token,     \* Whether a thread was unparked while it was not parked
    left,      \* How many operations a thread can still start
    wait,      \* The operation that a thread is in. Its stage is "seen" when it has to wait but is
               \* not in the MVar yet, "in" when it is, "parks" when it has no result and parks next
    wakes,     \* The operations that the one with the turn has served and not yet woken
    switches,  \* How many times safepoints can still take the turn
    evals,     \* The thunks that a thread evaluates, the innermost last
    thunk,     \* "new", "busy" or "done"
    full,      \* The value of each MVar, or None
    putters, takers, readers,  \* The operations that wait at each MVar
    served,    \* The operations that wait no more
    puts, takes,  \* All operations at each MVar, in the order in which they began
    got,       \* The takes with their values
    ended      \* "no", "main" or "cycle"

vars == <<now, queue, place, answer, token, left, wait, wakes, switches, evals, thunk, full, putters, takers,
          readers, served, puts, takes, got, ended>>
turns == <<now, queue, place, answer>>
cells == <<full, putters, takers, readers, puts, takes, got>>

None == <<0, 0>>
Free == [kind |-> "none", at |-> 0, op |-> None, stage |-> "none"]
Seqs(s) == {s[i] : i \in 1 .. Len(s)}
Without(s, x) == SelectSeq(s, LAMBDA y: y # x)
\* An operation is its thread and the number of operations that were left. A put has itself as
\* its value.
OpOf(t) == <<t, left[t]>>

Init ==
    /\ now = Main
    /\ queue = [i \in 1 .. Cardinality(Threads) - 1 |-> i + 1]
    /\ place = [t \in Threads |-> IF t = Main THEN "run" ELSE "queue"]
    /\ answer = [t \in Threads |-> "go"]
    /\ token = [t \in Threads |-> FALSE]
    /\ left = [t \in Threads |-> MaxOps]
    /\ wait = [t \in Threads |-> Free]
    /\ wakes = <<>>
    /\ switches = MaxSwitches
    /\ evals = [t \in Threads |-> <<>>]
    /\ thunk = [k \in Thunks |-> "new"]
    /\ full = [m \in MVars |-> None]
    /\ putters = [m \in MVars |-> <<>>]
    /\ takers = [m \in MVars |-> <<>>]
    /\ readers = [m \in MVars |-> <<>>]
    /\ served = {}
    /\ puts = [m \in MVars |-> <<>>]
    /\ takes = [m \in MVars |-> <<>>]
    /\ got = {}
    /\ ended = "no"

------------------------------------------------------------------------------------------
\* The turn. `s` is a record of the variables in `turns`.

Turns == [now |-> now, queue |-> queue, place |-> place, answer |-> answer]
Become(s) == now' = s.now /\ queue' = s.queue /\ place' = s.place /\ answer' = s.answer

InOrder(ts) == SelectSeq([i \in 1 .. Cardinality(Threads) |-> i], LAMBDA t: t \in ts)

Enqueue(s, ts, a) ==
    [s EXCEPT !.queue = @ \o InOrder(ts),
              !.place = [t \in Threads |-> IF t \in ts THEN "queue" ELSE @[t]],
              !.answer = [t \in Threads |-> IF t \in ts THEN a ELSE @[t]]]
At(s, p) == {t \in Threads : s.place[t] = p}
EnqueueAt(s, p, a) == Enqueue(s, At(s, p), a)

\* t_pass
Pass(s) ==
    LET woken == CASE s.queue # <<>> \/ At(s, "system") # {} -> s
                   [] At(s, "park") # {} -> EnqueueAt(s, "park", "blocked")
                   [] OTHER -> EnqueueAt(s, "thunk", "cycle")
    IN IF woken.queue = <<>> THEN [woken EXCEPT !.now = 0]
       ELSE LET t == Head(woken.queue)
            IN [woken EXCEPT !.now = t, !.queue = Tail(@), !.place[t] = "run"]

\* t_leave, then t_pass with the thread at `p`
Leave(t, p) == Pass([EnqueueAt(Turns, "thunk", "go") EXCEPT !.place[t] = p])

------------------------------------------------------------------------------------------
\* The operations. A thread starts one between two others, or in the evaluation of a thunk.

\* The thread can go on. It wakes all that it has served before it does anything else.
Goes(t) == ended = "no" /\ now = t /\ wakes = <<>>
Starts(t) == Goes(t) /\ wait[t] = Free /\ left[t] > 0
             /\ left' = [left EXCEPT ![t] = @ - 1]

Yield(t) ==
    /\ Starts(t)
    /\ Become(Pass(Enqueue(EnqueueAt(Turns, "thunk", "go"), {t}, "go")))
    /\ UNCHANGED <<token, wait, wakes, switches, evals, thunk, cells, served, ended>>

CallSystem(t) ==
    /\ Starts(t)
    /\ Become(Leave(t, "system"))
    /\ UNCHANGED <<token, wait, wakes, switches, evals, thunk, cells, served, ended>>

SystemReturns(t) ==
    /\ ended = "no" /\ place[t] = "system"
    /\ LET s == Enqueue(Turns, {t}, "go") IN Become(IF now = 0 THEN Pass(s) ELSE s)
    /\ UNCHANGED <<token, left, wait, wakes, switches, evals, thunk, cells, served, ended>>

\* t_unpark for the thread of the first of the operations `ops`. The others follow one by one,
\* and a thread can return from the system in between.
Unpark(ops) ==
    IF ops = <<>> THEN UNCHANGED <<turns, token, served>> /\ wakes' = <<>>
    ELSE LET u == Head(ops)[1]
         IN /\ IF place[u] = "park"
               THEN Become(Enqueue(Turns, {u}, "go")) /\ UNCHANGED token
               ELSE token' = [token EXCEPT ![u] = TRUE] /\ UNCHANGED turns
            /\ served' = served \cup {Head(ops)}
            /\ wakes' = Tail(ops)

Wake(t) ==
    /\ ended = "no" /\ now = t /\ wakes # <<>> /\ Unpark(wakes)
    /\ UNCHANGED <<left, wait, switches, evals, thunk, cells, ended>>

\* The operation waits. The thread parks in a later step.
Register(t, kind, m, op) ==
    /\ wait' = [wait EXCEPT ![t] = [kind |-> kind, at |-> m, op |-> op, stage |-> "in"]]
    /\ now' = now /\ queue' = queue /\ place' = place
    /\ answer' = [answer EXCEPT ![t] = "go"]
    /\ UNCHANGED <<token, served, wakes>>

\* What the operation `op` of `t` does while it holds the turn. `wait'` is for both: when the
\* operation starts, and when it looks again after another thread had the turn.
DoTake(t, m, op) ==
    /\ takes' = [takes EXCEPT ![m] = Append(@, op)]
    /\ IF full[m] = None
       THEN /\ Register(t, "take", m, op)
            /\ takers' = [takers EXCEPT ![m] = Append(@, op)]
            /\ UNCHANGED <<full, putters, got>>
       ELSE /\ got' = got \cup {<<op, full[m]>>}
            /\ IF putters[m] = <<>>
               THEN full' = [full EXCEPT ![m] = None] /\ Unpark(<<>>) /\ UNCHANGED putters
               ELSE /\ full' = [full EXCEPT ![m] = Head(putters[m])]
                    /\ putters' = [putters EXCEPT ![m] = Tail(@)]
                    /\ Unpark(<<Head(putters[m])>>)
            /\ wait' = [wait EXCEPT ![t] = Free]
            /\ UNCHANGED takers
    /\ UNCHANGED <<switches, evals, thunk, readers, puts, ended>>

DoPut(t, m, op) ==
    /\ puts' = [puts EXCEPT ![m] = Append(@, op)]
    /\ IF full[m] # None
       THEN /\ Register(t, "put", m, op)
            /\ putters' = [putters EXCEPT ![m] = Append(@, op)]
            /\ UNCHANGED <<full, takers, readers, got>>
       ELSE /\ readers' = [readers EXCEPT ![m] = <<>>]
            /\ IF takers[m] = <<>>
               THEN /\ full' = [full EXCEPT ![m] = op]
                    /\ Unpark(readers[m])
                    /\ UNCHANGED <<takers, got>>
               ELSE /\ takers' = [takers EXCEPT ![m] = Tail(@)]
                    /\ got' = got \cup {<<Head(takers[m]), op>>}
                    /\ Unpark(Append(readers[m], Head(takers[m])))
                    /\ UNCHANGED full
            /\ wait' = [wait EXCEPT ![t] = Free]
            /\ UNCHANGED putters
    /\ UNCHANGED <<switches, evals, thunk, takes, ended>>

DoRead(t, m, op) ==
    /\ IF full[m] # None
       THEN wait' = [wait EXCEPT ![t] = Free] /\ UNCHANGED <<turns, token, served, wakes, readers>>
       ELSE /\ Register(t, "read", m, op)
            /\ readers' = [readers EXCEPT ![m] = Append(@, op)]
    /\ UNCHANGED <<switches, evals, thunk, full, putters, takers, puts, takes, got, ended>>

Take(t, m) == Starts(t) /\ DoTake(t, m, OpOf(t))
Put(t, m) == Starts(t) /\ DoPut(t, m, OpOf(t))
Read(t, m) == Starts(t) /\ DoRead(t, m, OpOf(t))

\* The operation had to wait, and another thread had the turn before it was in the MVar.
Again(t) ==
    /\ Goes(t) /\ wait[t].stage = "seen" /\ UNCHANGED left
    /\ LET m == wait[t].at  op == wait[t].op
       IN CASE wait[t].kind = "take" -> DoTake(t, m, op)
            [] wait[t].kind = "put" -> DoPut(t, m, op)
            [] OTHER -> DoRead(t, m, op)

\* t_park
Parks(t) ==
    /\ wait' = [wait EXCEPT ![t].stage = "in"]
    /\ IF token[t]
       THEN token' = [token EXCEPT ![t] = FALSE] /\ UNCHANGED turns
       ELSE Become(Leave(t, "park")) /\ UNCHANGED token

\* A thread in an operation on an MVar has the turn: `await`.
Await(t) ==
    /\ Goes(t) /\ wait[t].stage = "in"
    /\ LET op == wait[t].op
           m == wait[t].at
       IN CASE op \in served ->
                 /\ wait' = [wait EXCEPT ![t] = Free]
                 /\ UNCHANGED <<turns, token, evals, thunk, cells>>
            [] op \notin served /\ answer[t] = "blocked" ->
                 /\ wait' = [wait EXCEPT ![t] = Free]
                 /\ takers' = [takers EXCEPT ![m] = Without(@, op)]
                 /\ putters' = [putters EXCEPT ![m] = Without(@, op)]
                 /\ readers' = [readers EXCEPT ![m] = Without(@, op)]
                 /\ takes' = [takes EXCEPT ![m] = Without(@, op)]
                 /\ puts' = [puts EXCEPT ![m] = Without(@, op)]
                 /\ thunk' = [k \in Thunks |->
                                IF k \in Seqs(evals[t]) THEN "new" ELSE thunk[k]]
                 /\ evals' = [evals EXCEPT ![t] = <<>>]
                 /\ UNCHANGED <<turns, token, full, got>>
            [] OTHER -> Parks(t) /\ UNCHANGED <<evals, thunk, cells>>
    /\ UNCHANGED <<left, wakes, switches, served, ended>>

\* The turn came back between the look at the result and t_park.
Park(t) ==
    /\ Goes(t) /\ wait[t].stage = "parks" /\ Parks(t)
    /\ UNCHANGED <<left, wakes, switches, evals, thunk, cells, served, ended>>

------------------------------------------------------------------------------------------
\* rt_safepoint. The answer of the last wait stays: the thread has it in a variable of its own.
\* Nothing of this happens when no other thread could run.

Switch(t) ==
    /\ Goes(t) /\ switches > 0 /\ switches' = switches - 1
    /\ queue # <<>> \/ At(Turns, "thunk") # {}
    /\ LET s == Pass(Enqueue(EnqueueAt(Turns, "thunk", "go"), {t}, answer[t])) IN Become(s)
    /\ UNCHANGED <<token, wakes, evals, thunk, cells, served, ended>>

\* Between two operations, or in an operation that is in the MVar
SwitchBetween(t) == Switch(t) /\ wait[t].stage \in {"none", "in"} /\ wait[t].kind # "force"
                    /\ UNCHANGED <<left, wait>>

\* After the operation has seen that it has to wait, and before it holds the turn to look again
SwitchSeen(t, kind, m) ==
    /\ Starts(t) /\ (full[m] = None) = (kind # "put")
    /\ wait' = [wait EXCEPT ![t] = [kind |-> kind, at |-> m, op |-> OpOf(t), stage |-> "seen"]]
    /\ Switch(t)

\* After `await` has seen that there is no result, and before t_park
SwitchParks(t) ==
    /\ wait[t].stage = "in" /\ wait[t].op \notin served /\ answer[t] # "blocked"
    /\ wait' = [wait EXCEPT ![t].stage = "parks"]
    /\ Switch(t) /\ UNCHANGED left

Switches(t) == \/ SwitchBetween(t) \/ SwitchParks(t)
               \/ \E m \in MVars, kind \in {"take", "put", "read"} : SwitchSeen(t, kind, m)

------------------------------------------------------------------------------------------
\* The thunks, and the end of a thread

Force(t, k) ==
    /\ Starts(t)
    /\ CASE thunk[k] = "done" -> UNCHANGED <<turns, wait, evals, thunk>>
         [] thunk[k] = "new" ->
              /\ thunk' = [thunk EXCEPT ![k] = "busy"]
              /\ evals' = [evals EXCEPT ![t] = Append(@, k)]
              /\ UNCHANGED <<turns, wait>>
         [] OTHER ->
              /\ wait' = [wait EXCEPT ![t] = [kind |-> "force", at |-> k, op |-> None, stage |-> "none"]]
              /\ Become(Leave(t, "thunk"))
              /\ UNCHANGED <<evals, thunk>>
    /\ UNCHANGED <<token, wakes, switches, cells, served, ended>>

\* A thread that waits for a thunk has the turn again.
Look(t) ==
    /\ Goes(t) /\ wait[t].kind = "force"
    /\ LET k == wait[t].at
       IN CASE answer[t] = "cycle" ->
                 ended' = "cycle" /\ UNCHANGED <<turns, wait, evals, thunk>>
            [] answer[t] # "cycle" /\ thunk[k] = "busy" ->
                 \* The others that wait for a thunk stay where they are.
                 /\ Become(Pass([Turns EXCEPT !.place[t] = "thunk"]))
                 /\ UNCHANGED <<wait, evals, thunk, ended>>
            [] answer[t] # "cycle" /\ thunk[k] = "new" ->
                 /\ thunk' = [thunk EXCEPT ![k] = "busy"]
                 /\ evals' = [evals EXCEPT ![t] = Append(@, k)]
                 /\ wait' = [wait EXCEPT ![t] = Free]
                 /\ UNCHANGED <<turns, ended>>
            [] OTHER ->
                 /\ wait' = [wait EXCEPT ![t] = Free]
                 /\ UNCHANGED <<turns, evals, thunk, ended>>
    /\ UNCHANGED <<token, left, wakes, switches, cells, served>>

Evaluated(t) ==
    /\ Goes(t) /\ wait[t] = Free /\ evals[t] # <<>>
    /\ thunk' = [thunk EXCEPT ![evals[t][Len(evals[t])]] = "done"]
    /\ evals' = [evals EXCEPT ![t] = SubSeq(@, 1, Len(@) - 1)]
    /\ UNCHANGED <<turns, token, left, wait, wakes, switches, cells, served, ended>>

Ends(t) ==
    /\ Goes(t) /\ wait[t] = Free /\ evals[t] = <<>>
    /\ IF t = Main THEN ended' = "main" /\ UNCHANGED turns
       ELSE Become(Leave(t, "done")) /\ UNCHANGED ended
    /\ UNCHANGED <<token, left, wait, wakes, switches, evals, thunk, cells, served>>

Runs(t) ==
    \/ Yield(t) \/ CallSystem(t) \/ Wake(t) \/ Again(t) \/ Await(t) \/ Park(t)
    \/ Look(t) \/ Evaluated(t) \/ Ends(t) \/ Switches(t)
    \/ \E m \in MVars : Take(t, m) \/ Put(t, m) \/ Read(t, m)
    \/ \E k \in Thunks : Force(t, k)

Stops == ended # "no" /\ UNCHANGED vars

Next == Stops \/ \E t \in Threads : Runs(t) \/ SystemReturns(t)

Spec == Init /\ [][Next]_vars
        /\ WF_vars(\E t \in Threads : Runs(t))
        /\ \A t \in Threads : WF_vars(SystemReturns(t))

------------------------------------------------------------------------------------------
\* A thread is in the queue once if it can go on, and nowhere in it otherwise.
QueueIsExact ==
    /\ Cardinality(Seqs(queue)) = Len(queue)
    /\ \A t \in Threads : (place[t] = "queue") <=> (t \in Seqs(queue))
    /\ \A t \in Threads : (place[t] = "run") <=> (now = t)
    /\ now = 0 => queue = <<>> /\ \E t \in Threads : place[t] = "system"

\* A thread that waits can be found by the one that serves it, even before it is parked.
WaiterIsRegistered ==
    \A t \in Threads : wait[t].stage \in {"in", "parks"} /\ wait[t].op \notin served \cup Seqs(wakes) =>
        LET m == wait[t].at
        IN wait[t].op \in Seqs(takers[m]) \cup Seqs(putters[m]) \cup Seqs(readers[m])

\* The k-th take gets the value of the k-th put. The ones that an exception ended do not count.
ValuesInOrder ==
    \A m \in MVars : \A i \in 1 .. Len(takes[m]) : \A g \in got :
        g[1] = takes[m][i] => i <= Len(puts[m]) /\ g[2] = puts[m][i]

\* No value goes to two takes.
ValuesGoOnce == \A g, h \in got : g[2] = h[2] => g = h

\* No take is without a value while the MVar has one.
NoValueIsLeft == \A m \in MVars : full[m] # None => takers[m] = <<>> /\ readers[m] = <<>>

\* The threads whose thunk `t` waits for, directly or through others.
Blocks(t) == IF wait[t].kind # "force" THEN {}
             ELSE {u \in Threads : wait[t].at \in Seqs(evals[u])}
RECURSIVE Reach(_, _)
Reach(ts, n) == IF n = 0 THEN ts
                ELSE Reach(ts \cup UNION {Blocks(t) : t \in ts}, n - 1)
CyclesAreReal ==
    ended = "cycle" => \E t \in Threads : t \in Reach(Blocks(t), Cardinality(Threads))

ProgramEnds == <>(ended # "no")
====
