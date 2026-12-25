---- MODULE HaskellStm ----
\* The transactions of `languages/haskell/lib/GHC/Internal/STM.hs` (ADR 0251). A step is what a
\* thread does without giving up the turn: one read or write, the end of a transaction, the
\* registration of a wait. Between two steps any other thread can have the turn, as at the
\* safepoints of ADR 0250. An exception can end a transaction, or a wait, at any step.
EXTENDS Integers, FiniteSets

CONSTANTS
    Threads,
    Vars,
    MaxOps     \* How many transactions each thread starts

VARIABLES
    val,       \* The value of each variable: the clock at which it was written
    clock,     \* The number of transactions that wrote
    snaps,     \* The values of all variables at each clock
    place,     \* "idle", "body", "ready" to park, "park" or "done"
    left,      \* How many transactions a thread can still start
    reads,     \* What a transaction read of each variable, or None
    writes,    \* The variables that a transaction will write
    seen,      \* The clock at which all that was read was still so
    waiting,   \* The threads that wait for each variable
    woken,     \* The mark of a waiter
    token,     \* Whether a thread was unparked while it was not parked
    serial     \* Whether each transaction that ended read the values of the clock at which it did

vars == <<val, clock, snaps, place, left, reads, writes, seen, waiting, woken, token, serial>>

None == -1
NoReads == [v \in Vars |-> None]
WasRead(t) == {v \in Vars : reads[t][v] # None}
IsCurrent(t) == \A v \in WasRead(t) : reads[t][v] = val[v]
ReadAt(t, c) == \A v \in WasRead(t) : reads[t][v] = snaps[c][v]

Init ==
    /\ val = [v \in Vars |-> 0]
    /\ clock = 0
    /\ snaps = [c \in {0} |-> [v \in Vars |-> 0]]
    /\ place = [t \in Threads |-> "idle"]
    /\ left = [t \in Threads |-> MaxOps]
    /\ reads = [t \in Threads |-> NoReads]
    /\ writes = [t \in Threads |-> {}]
    /\ seen = [t \in Threads |-> 0]
    /\ waiting = [v \in Vars |-> {}]
    /\ woken = [t \in Threads |-> FALSE]
    /\ token = [t \in Threads |-> FALSE]
    /\ serial = TRUE

\* The state of a transaction that begins, or begins again.
Fresh(t) ==
    /\ place' = [place EXCEPT ![t] = "body"]
    /\ reads' = [reads EXCEPT ![t] = NoReads]
    /\ writes' = [writes EXCEPT ![t] = {}]
    /\ seen' = [seen EXCEPT ![t] = clock]

\* The state of a thread that left its transaction.
Leave(t) ==
    /\ place' = [place EXCEPT ![t] = IF left[t] = 0 THEN "done" ELSE "idle"]
    /\ reads' = [reads EXCEPT ![t] = NoReads]
    /\ writes' = [writes EXCEPT ![t] = {}]
    /\ UNCHANGED seen

Start(t) ==
    /\ place[t] = "idle"
    /\ left[t] > 0
    /\ left' = [left EXCEPT ![t] = @ - 1]
    /\ Fresh(t)
    /\ UNCHANGED <<val, clock, snaps, waiting, woken, token, serial>>

\* A variable that the transaction read or wrote does not come from the variable again.
Read(t, v) ==
    /\ place[t] = "body"
    /\ reads[t][v] = None
    /\ v \notin writes[t]
    /\ IF seen[t] = clock \/ IsCurrent(t)
       THEN /\ reads' = [reads EXCEPT ![t][v] = val[v]]
            /\ seen' = [seen EXCEPT ![t] = clock]
            /\ UNCHANGED <<place, writes>>
       ELSE Fresh(t)
    /\ UNCHANGED <<val, clock, snaps, left, waiting, woken, token, serial>>

Write(t, v) ==
    /\ place[t] = "body"
    /\ writes' = [writes EXCEPT ![t] = @ \cup {v}]
    /\ UNCHANGED <<val, clock, snaps, place, left, reads, seen, waiting, woken, token, serial>>

\* The left side of `orElse` ends with `retry`: what it wrote goes, what it read stays.
Discard(t, ws) ==
    /\ place[t] = "body"
    /\ ws \subseteq writes[t]
    /\ writes' = [writes EXCEPT ![t] = ws]
    /\ UNCHANGED <<val, clock, snaps, place, left, reads, seen, waiting, woken, token, serial>>

\* The threads to wake. Each is unparked once.
Wake(ts) ==
    LET new == {t \in ts : ~woken[t]}
    IN  /\ woken' = [t \in Threads |-> woken[t] \/ t \in new]
        /\ token' = [t \in Threads |-> token[t] \/ t \in new]

Commit(t) ==
    /\ place[t] = "body"
    /\ IF writes[t] = {}
       THEN /\ serial' = (serial /\ ReadAt(t, seen[t]))
            /\ Leave(t)
            /\ UNCHANGED <<val, clock, snaps, woken, token>>
       ELSE IF ~IsCurrent(t)
       THEN /\ Fresh(t)
            /\ UNCHANGED <<val, clock, snaps, woken, token, serial>>
       ELSE LET new == [v \in Vars |-> IF v \in writes[t] THEN clock + 1 ELSE val[v]]
            IN  /\ val' = new
                /\ clock' = clock + 1
                /\ snaps' = [c \in 0 .. clock + 1 |-> IF c = clock + 1 THEN new ELSE snaps[c]]
                /\ serial' = (serial /\ ReadAt(t, clock))
                /\ Wake(UNION {waiting[v] : v \in writes[t]})
                /\ Leave(t)
    /\ UNCHANGED <<left, waiting>>

Throw(t) ==
    /\ place[t] = "body"
    /\ Leave(t)
    /\ UNCHANGED <<val, clock, snaps, left, waiting, woken, token, serial>>

Retry(t) ==
    /\ place[t] = "body"
    /\ IF IsCurrent(t)
       THEN /\ waiting' = [v \in Vars |-> IF v \in WasRead(t) THEN waiting[v] \cup {t} ELSE waiting[v]]
            /\ woken' = [woken EXCEPT ![t] = FALSE]
            /\ place' = [place EXCEPT ![t] = "ready"]
            /\ UNCHANGED <<reads, writes, seen>>
       ELSE /\ Fresh(t)
            /\ UNCHANGED <<waiting, woken>>
    /\ UNCHANGED <<val, clock, snaps, left, token, serial>>

\* `rt_thread_park` returns at once if the thread was unparked before.
Park(t) ==
    /\ place[t] = "ready"
    /\ ~token[t]
    /\ place' = [place EXCEPT ![t] = "park"]
    /\ UNCHANGED <<val, clock, snaps, left, reads, writes, seen, waiting, woken, token, serial>>

Unregister(t) == waiting' = [v \in Vars |-> waiting[v] \ {t}]

\* The wait ends if the mark is set, and goes on after a wake that was for another wait.
Unpark(t) ==
    /\ place[t] \in {"ready", "park"}
    /\ token[t]
    /\ token' = [token EXCEPT ![t] = FALSE]
    /\ IF woken[t]
       THEN Fresh(t) /\ Unregister(t)
       ELSE /\ place' = [place EXCEPT ![t] = "ready"]
            /\ UNCHANGED <<reads, writes, seen, waiting>>
    /\ UNCHANGED <<val, clock, snaps, left, woken, serial>>

\* The mark was set, but the wake was taken by an interruption: the thread looks at the mark.
SeeMark(t) ==
    /\ place[t] = "ready"
    /\ woken[t]
    /\ Fresh(t)
    /\ Unregister(t)
    /\ UNCHANGED <<val, clock, snaps, left, woken, token, serial>>

Interrupt(t) ==
    /\ place[t] \in {"ready", "park"}
    /\ Unregister(t)
    /\ Leave(t)
    /\ UNCHANGED <<val, clock, snaps, left, woken, token, serial>>

Next == \E t \in Threads :
    \/ Start(t) \/ Commit(t) \/ Throw(t) \/ Retry(t)
    \/ Park(t) \/ Unpark(t) \/ SeeMark(t) \/ Interrupt(t)
    \/ \E v \in Vars : Read(t, v) \/ Write(t, v)
    \/ \E ws \in SUBSET Vars : Discard(t, ws) /\ ws # writes[t]

Spec == Init /\ [][Next]_vars /\ \A t \in Threads : WF_vars(Unpark(t) \/ SeeMark(t))

\* I1
WritesAreSeenAtOnce == val = snaps[clock]

\* I2: what a transaction read was all so at one clock.
BodySeesOneMoment ==
    \A t \in Threads : place[t] = "body" => ReadAt(t, seen[t])

\* I3: a transaction gives the same as if it ran alone at its clock. The clocks of those that
\* wrote are all different.
CommitsAreSerial == serial

\* I4: a thread that sleeps without a wake read nothing that has changed since, and is
\* registered at all that it read. One that was woken does not sleep on.
NoWakeIsMissed ==
    \A t \in Threads : place[t] \in {"ready", "park"} =>
        /\ \A v \in WasRead(t) : t \in waiting[v]
        /\ ~woken[t] => IsCurrent(t)
        /\ (place[t] = "park" /\ woken[t]) => token[t]

\* I6
NothingIsLeftBehind ==
    \A t \in Threads : place[t] \notin {"ready", "park"} =>
        /\ \A v \in Vars : t \notin waiting[v]
        /\ place[t] # "body" => (reads[t] = NoReads /\ writes[t] = {})

WokenThreadsGoOn ==
    \A t \in Threads : (place[t] = "park" /\ woken[t]) ~> place[t] # "park"
====
