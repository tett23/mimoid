---- MODULE Lock ----
\* Threads that each hold one lock once (root ADR 0471). `Threads.hs` is a program for it, and the
\* last two definitions are for the lines that it records.
EXTENDS Naturals
CONSTANT T
VARIABLES holder, done
vars == <<holder, done>>

Init == holder = {} /\ done = {}
Enter(t) == holder = {} /\ t \notin done /\ holder' = {t} /\ UNCHANGED done
Leave(t) == t \in holder /\ holder' = holder \ {t} /\ done' = done \cup {t}
Next == \E t \in T : Enter(t) \/ Leave(t)
Finished == done = T /\ UNCHANGED vars
Spec == Init /\ [][Next \/ Finished]_vars

Mutex == \A a, b \in holder : a = b

Log_Enter(t) == Enter(t)
Log_Leave(t) == Leave(t)
====
