---- MODULE HaskellThreads ----
\* The rules by which the threads of a Haskell program wait and wake (ADR 0216). It follows
\* `languages/common/src/threads.c`, and `takeMVar`, `putMVar` and `readMVar` of
\* `languages/haskell/lib/GHC/Internal/Conc.hs`. A step is what a thread does while it has the
\* turn and does not call the system. An exception ends the evaluation of all thunks of its thread
\* in one step, and the thread goes on after it.
EXTENDS Integers, FiniteSets, Sequences

CONSTANTS
    Threads,   \* 1 .. n, where 1 is the main thread
    MVars,
    Thunks,
    MaxOps     \* How many operations each thread starts

Main == 1

ASSUME Main \in Threads /\ Threads = 1 .. Cardinality(Threads)

VARIABLES
    now,       \* The thread that has the turn, or 0
    queue,     \* The threads that wait for the turn
    place,     \* "run", "queue", "system", "park", "thunk" or "done"
    answer,    \* What the last wait returned: "go", "blocked" or "cycle"
    token,     \* Whether a thread was unparked while it was not parked
    left,      \* How many operations a thread can still start
    wait,      \* The operation that a thread is in
    evals,     \* The thunks that a thread evaluates, the innermost last
    thunk,     \* "new", "busy" or "done"
    full,      \* The value of each MVar, or None
    putters, takers, readers,  \* The operations that wait at each MVar
    served,    \* The operations that wait no more
    puts, takes,  \* All operations at each MVar, in the order in which they began
    got,       \* The takes with their values
    ended      \* "no", "main" or "cycle"

vars == <<now, queue, place, answer, token, left, wait, evals, thunk, full, putters, takers,
          readers, served, puts, takes, got, ended>>
turns == <<now, queue, place, answer>>
cells == <<full, putters, takers, readers, puts, takes, got>>

None == <<0, 0>>
Free == [kind |-> "none", at |-> 0, op |-> None]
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

Starts(t) == ended = "no" /\ now = t /\ wait[t] = Free /\ left[t] > 0
             /\ left' = [left EXCEPT ![t] = @ - 1]

Yield(t) ==
    /\ Starts(t)
    /\ Become(Pass(Enqueue(EnqueueAt(Turns, "thunk", "go"), {t}, "go")))
    /\ UNCHANGED <<token, wait, evals, thunk, cells, served, ended>>

CallSystem(t) ==
    /\ Starts(t)
    /\ Become(Leave(t, "system"))
    /\ UNCHANGED <<token, wait, evals, thunk, cells, served, ended>>

SystemReturns(t) ==
    /\ ended = "no" /\ place[t] = "system"
    /\ LET s == Enqueue(Turns, {t}, "go") IN Become(IF now = 0 THEN Pass(s) ELSE s)
    /\ UNCHANGED <<token, left, wait, evals, thunk, cells, served, ended>>

\* t_unpark for the threads of the operations `ops`, one after another
Unpark(ops) ==
    LET parked == {op \in Seqs(ops) : place[op[1]] = "park"}
        order == SelectSeq(ops, LAMBDA op: op \in parked)
        ts == {op[1] : op \in parked}
    IN /\ now' = now
       /\ queue' = queue \o [i \in 1 .. Len(order) |-> order[i][1]]
       /\ place' = [t \in Threads |-> IF t \in ts THEN "queue" ELSE place[t]]
       /\ answer' = [t \in Threads |-> IF t \in ts THEN "go" ELSE answer[t]]
       /\ token' = [t \in Threads |->
                      token[t] \/ \E op \in Seqs(ops) \ parked : op[1] = t]
       /\ served' = served \cup Seqs(ops)

\* The operation waits. The thread parks in a later step, as nothing gets the turn in between.
Register(t, kind, m) ==
    /\ wait' = [wait EXCEPT ![t] = [kind |-> kind, at |-> m, op |-> OpOf(t)]]
    /\ now' = now /\ queue' = queue /\ place' = place
    /\ answer' = [answer EXCEPT ![t] = "go"]
    /\ UNCHANGED <<token, served>>

Take(t, m) ==
    /\ Starts(t)
    /\ takes' = [takes EXCEPT ![m] = Append(@, OpOf(t))]
    /\ IF full[m] = None
       THEN /\ Register(t, "take", m)
            /\ takers' = [takers EXCEPT ![m] = Append(@, OpOf(t))]
            /\ UNCHANGED <<full, putters, got>>
       ELSE /\ got' = got \cup {<<OpOf(t), full[m]>>}
            /\ IF putters[m] = <<>>
               THEN full' = [full EXCEPT ![m] = None] /\ Unpark(<<>>) /\ UNCHANGED putters
               ELSE /\ full' = [full EXCEPT ![m] = Head(putters[m])]
                    /\ putters' = [putters EXCEPT ![m] = Tail(@)]
                    /\ Unpark(<<Head(putters[m])>>)
            /\ UNCHANGED <<takers, wait>>
    /\ UNCHANGED <<evals, thunk, readers, puts, ended>>

Put(t, m) ==
    /\ Starts(t)
    /\ puts' = [puts EXCEPT ![m] = Append(@, OpOf(t))]
    /\ IF full[m] # None
       THEN /\ Register(t, "put", m)
            /\ putters' = [putters EXCEPT ![m] = Append(@, OpOf(t))]
            /\ UNCHANGED <<full, takers, readers, got>>
       ELSE /\ readers' = [readers EXCEPT ![m] = <<>>]
            /\ IF takers[m] = <<>>
               THEN /\ full' = [full EXCEPT ![m] = OpOf(t)]
                    /\ Unpark(readers[m])
                    /\ UNCHANGED <<takers, got>>
               ELSE /\ takers' = [takers EXCEPT ![m] = Tail(@)]
                    /\ got' = got \cup {<<Head(takers[m]), OpOf(t)>>}
                    /\ Unpark(Append(readers[m], Head(takers[m])))
                    /\ UNCHANGED full
            /\ UNCHANGED <<putters, wait>>
    /\ UNCHANGED <<evals, thunk, takes, ended>>

Read(t, m) ==
    /\ Starts(t)
    /\ IF full[m] # None THEN UNCHANGED <<turns, token, served, wait, readers>>
       ELSE /\ Register(t, "read", m)
            /\ readers' = [readers EXCEPT ![m] = Append(@, OpOf(t))]
    /\ UNCHANGED <<evals, thunk, full, putters, takers, puts, takes, got, ended>>

\* A thread in an operation on an MVar has the turn: `await`.
Await(t) ==
    /\ ended = "no" /\ now = t /\ wait[t].kind \in {"take", "put", "read"}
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
            [] op \notin served /\ answer[t] # "blocked" /\ token[t] ->
                 /\ token' = [token EXCEPT ![t] = FALSE]
                 /\ UNCHANGED <<turns, wait, evals, thunk, cells>>
            [] OTHER ->
                 /\ Become(Leave(t, "park"))
                 /\ UNCHANGED <<token, wait, evals, thunk, cells>>
    /\ UNCHANGED <<left, served, ended>>

Force(t, k) ==
    /\ Starts(t)
    /\ CASE thunk[k] = "done" -> UNCHANGED <<turns, wait, evals, thunk>>
         [] thunk[k] = "new" ->
              /\ thunk' = [thunk EXCEPT ![k] = "busy"]
              /\ evals' = [evals EXCEPT ![t] = Append(@, k)]
              /\ UNCHANGED <<turns, wait>>
         [] OTHER ->
              /\ wait' = [wait EXCEPT ![t] = [kind |-> "force", at |-> k, op |-> None]]
              /\ Become(Leave(t, "thunk"))
              /\ UNCHANGED <<evals, thunk>>
    /\ UNCHANGED <<token, cells, served, ended>>

\* A thread that waits for a thunk has the turn again.
Look(t) ==
    /\ ended = "no" /\ now = t /\ wait[t].kind = "force"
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
    /\ UNCHANGED <<token, left, cells, served>>

Evaluated(t) ==
    /\ ended = "no" /\ now = t /\ wait[t] = Free /\ evals[t] # <<>>
    /\ thunk' = [thunk EXCEPT ![evals[t][Len(evals[t])]] = "done"]
    /\ evals' = [evals EXCEPT ![t] = SubSeq(@, 1, Len(@) - 1)]
    /\ UNCHANGED <<turns, token, left, wait, cells, served, ended>>

Ends(t) ==
    /\ ended = "no" /\ now = t /\ wait[t] = Free /\ evals[t] = <<>>
    /\ IF t = Main THEN ended' = "main" /\ UNCHANGED turns
       ELSE Become(Leave(t, "done")) /\ UNCHANGED ended
    /\ UNCHANGED <<token, left, wait, evals, thunk, cells, served>>

Runs(t) ==
    \/ Yield(t) \/ CallSystem(t) \/ Await(t) \/ Look(t) \/ Evaluated(t) \/ Ends(t)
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

\* A thread that is parked can be found by the one that serves it.
ParkedIsRegistered ==
    \A t \in Threads : place[t] = "park" =>
        LET m == wait[t].at
        IN wait[t].op \in Seqs(takers[m]) \cup Seqs(putters[m]) \cup Seqs(readers[m])

\* The k-th take gets the value of the k-th put. The ones that an exception ended do not count.
ValuesInOrder ==
    \A m \in MVars : \A i \in 1 .. Len(takes[m]) : \A g \in got :
        g[1] = takes[m][i] => i <= Len(puts[m]) /\ g[2] = puts[m][i]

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
