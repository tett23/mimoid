---- MODULE HaskellThreadsTrace ----
\* Is what a program did a behaviour of HaskellThreads (ADR 0475)? The module Log has one definition,
\* `Log`: a sequence of events, which languages/haskell/tests/adr0475/log.rs makes from the lines that
\* the harness wrote. TLC finds a whole behaviour when it says that NotEnd is violated. It prints how
\* far it came.
EXTENDS HaskellThreads, TLC, Log

VARIABLES
    i,     \* The next event
    pend   \* For each thread, what it was told to do and has not begun: <<kind, at, innermost thunk>>

Nothing == <<9, 0, 0>>
Unknown == 1000000
E == Log[i]
Is(name) == i <= Len(Log) /\ E[1] = name /\ i' = i + 1

\* The state of threads.c: E has it from the third place on.
Same(n, q, p, k, a) ==
    /\ n = E[3] /\ q = E[4]
    /\ \A t \in Threads : p[t] = E[5][t] /\ (p[t] # "done" => k[t] = E[6][t])
    /\ \A t \in Threads : p[t] = "queue" /\ E[7][t] # "any" => a[t] = E[7][t]
SeenNow == Same(now, queue, place, token, answer)
SeenNext == Same(now', queue', place', token', answer')

------------------------------------------------------------------------------------------
\* A run of Drive.hs. The log has what each thread is told to do, so every step is one of the model.

V16(op) == op[1] * 16 + op[2]
Top(t) == IF evals[t] = <<>> THEN 0 ELSE evals[t][Len(evals[t])]
Kind == <<"", "", "take", "put", "read">>

Begin(t) ==
    LET kind == pend[t][1]  at == pend[t][2]
    IN CASE kind = 1 -> Yield(t)
         [] kind = 2 -> CallSystem(t)
         [] kind = 3 -> Take(t, at)
         [] kind = 4 -> Put(t, at)
         [] kind = 5 -> Read(t, at)
         [] kind = 6 -> Force(t, at)
         [] kind = 0 /\ pend[t][3] > 0 -> Evaluated(t)
         [] kind = 0 /\ pend[t][3] = 0 -> Ends(t)

\* What the log does not show
Hidden ==
    /\ i <= Len(Log) /\ now # 0 /\ UNCHANGED i
    /\ \/ pend[now] # Nothing /\ Begin(now) /\ pend' = [pend EXCEPT ![now] = Nothing]
       \/ /\ UNCHANGED pend
          /\ Wake(now) \/ Again(now) \/ Await(now) \/ Park(now) \/ Look(now)

\* A thread is told what to do. <<"told", thread, kind, at, innermost thunk>>
Told == /\ Is("told") /\ now = E[2] /\ wait[now] = Free /\ wakes = <<>> /\ pend[now] = Nothing
        /\ pend' = [pend EXCEPT ![now] = <<E[3], E[4], E[5]>>]
        /\ UNCHANGED vars

\* A thread asks what to do. <<"asks", thread, innermost thunk, the value of each MVar, the number of
\* its operation, the value of its take>>. Without a take, the value is 0, and 1 is an exception.
Asks == /\ Is("asks") /\ now = E[2] /\ wait[now] = Free /\ wakes = <<>> /\ pend[now] = Nothing
        /\ Top(now) = E[3]
        /\ \A m \in MVars : E[4][m] # Unknown => V16(full[m]) = E[4][m]
        /\ LET mine == {g \in got : g[1] = <<now, E[5]>>}
           IN /\ E[6] = 1 => mine = {}
              /\ E[6] > 1 => \E g \in mine : V16(g[2]) = E[6]
        /\ UNCHANGED <<vars, pend>>

Gives == /\ Is("rt_safepoint") /\ now = E[2]
         /\ \/ UNCHANGED pend /\ (SwitchBetween(now) \/ SwitchParks(now))
            \/ /\ pend[now][1] \in {3, 4, 5}
               /\ SwitchSeen(now, Kind[pend[now][1]], pend[now][2])
               /\ pend' = [pend EXCEPT ![now] = Nothing]
         /\ SeenNext

Returns == Is("returns") /\ SystemReturns(E[2]) /\ SeenNext /\ UNCHANGED pend
Shown == Is("state") /\ SeenNow /\ UNCHANGED <<vars, pend>>

Start == i = 1 /\ pend = [t \in Threads |-> Nothing] /\ TLCSet(1, 1)
AskedSpec ==
    /\ Init /\ Start
    /\ [][Told \/ Asks \/ Gives \/ Returns \/ Shown \/ Hidden]_<<vars, i, pend>>

------------------------------------------------------------------------------------------
\* A run of any program. The log has only what threads.c does, so the operations on the MVars and the
\* thunks are not in it. What they do to the turn is written here with the words of the model.

rest == <<left, wait, wakes, switches, evals, thunk, cells, served, ended>>

ParksIn(t) ==
    /\ now = t /\ ~token[t] /\ Become(Leave(t, "park")) /\ UNCHANGED <<token, rest>>
TakesToken(t) ==
    now = t /\ token[t] /\ token' = [token EXCEPT ![t] = FALSE] /\ UNCHANGED <<turns, rest>>
Unparks ==
    \/ \E u \in Threads :
         \/ place[u] = "park" /\ Become(Enqueue(Turns, {u}, "go")) /\ UNCHANGED <<token, rest>>
         \/ place[u] \notin {"park", "done"} /\ token' = [token EXCEPT ![u] = TRUE]
            /\ UNCHANGED <<turns, rest>>
    \/ UNCHANGED vars  \* The other thread has ended, or has a token.
WaitsForThunk(t) ==
    /\ now = t /\ UNCHANGED <<token, rest>>
    /\ Become(Leave(t, "thunk")) \/ Become(Pass([Turns EXCEPT !.place[t] = "thunk"]))
Forks ==
    /\ UNCHANGED <<token, rest>>
    /\ \E u \in Threads : place[u] = "done" /\ Become(Enqueue(Turns, {u}, "go"))

Turn == /\ i <= Len(Log) /\ i' = i + 1 /\ UNCHANGED pend
        /\ LET t == E[2] IN
           CASE E[1] = "yields" -> Yield(t)
             [] E[1] = "calls" -> CallSystem(t)
             [] E[1] = "returns" -> SystemReturns(t)
             [] E[1] = "ends" -> Ends(t)
             [] E[1] = "parks" -> ParksIn(t)
             [] E[1] = "token" -> TakesToken(t)
             [] E[1] = "unparks" -> Unparks
             [] E[1] = "thunk" -> WaitsForThunk(t)
             [] E[1] = "forks" -> Forks
             [] E[1] = "rt_safepoint" -> SwitchBetween(t)
             [] E[1] = "state" -> UNCHANGED vars
        /\ SeenNext

\* Only the main thread is there at first. The others are "done" until they start.
OneThread ==
    /\ now = Main /\ queue = <<>>
    /\ place = [t \in Threads |-> IF t = Main THEN "run" ELSE "done"]
    /\ answer = [t \in Threads |-> "go"] /\ token = [t \in Threads |-> FALSE]
    /\ left = [t \in Threads |-> MaxOps] /\ wait = [t \in Threads |-> Free]
    /\ wakes = <<>> /\ switches = MaxSwitches
    /\ evals = [t \in Threads |-> <<>>] /\ thunk = [k \in Thunks |-> "new"]
    /\ full = [m \in MVars |-> None] /\ putters = [m \in MVars |-> <<>>]
    /\ takers = [m \in MVars |-> <<>>] /\ readers = [m \in MVars |-> <<>>]
    /\ served = {} /\ puts = [m \in MVars |-> <<>>] /\ takes = [m \in MVars |-> <<>>]
    /\ got = {} /\ ended = "no"

TurnsSpec == OneThread /\ Start /\ [][Turn]_<<vars, i, pend>>

------------------------------------------------------------------------------------------
Far == i > TLCGet(1) => TLCSet(1, i) /\ PrintT(<<"reached", i>>)
NotEnd == i <= Len(Log)
====
