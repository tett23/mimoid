---- MODULE MultithreadedRcAndThunk ----
EXTENDS Integers, FiniteSets, Sequences, TLC

CONSTANTS
    Threads,      \* Set of thread IDs, e.g. {1, 2}
    Cells,        \* Set of heap cell IDs, e.g. {1}
    Thunks,       \* Set of thunk IDs, e.g. {1, 2}
    Tasks,        \* Set of parallel task IDs, e.g. {1, 2}
    CyclicThunk,  \* Distinguished thunk ID modeling a self-referential thunk
    MaxRc         \* Maximum reference count bound for finite-state TLC checking

ASSUME
    /\ IsFiniteSet(Threads) /\ Cardinality(Threads) >= 2
    /\ IsFiniteSet(Cells) /\ Cardinality(Cells) >= 1
    /\ IsFiniteSet(Thunks) /\ Cardinality(Thunks) >= 1
    /\ CyclicThunk \in Thunks
    /\ IsFiniteSet(Tasks) /\ Cardinality(Tasks) >= 1
    /\ MaxRc \in Nat /\ MaxRc >= 2

\* Constants matching src/mssa.rs:29-32
UNFORCED   == 0
EVALUATING == 1
EVALUATED  == 2

\* Sentinel for null/empty owner or thread
NO_THREAD  == 0
IMMORTAL   == 999

SumOverThreads(f, c) ==
    LET RECURSIVE Sum(_)
        Sum(S) == IF S = {} THEN 0
                  ELSE LET t == CHOOSE x \in S : TRUE
                       IN f[t, c] + Sum(S \ {t})
    IN Sum(Threads)

VARIABLES
    \* --- Atomic RC & DropReuse (src/wasm.rs, src/native/{aarch64,x86_64}.rs) ---
    rc,              \* [Cells -> Int]
    alive,           \* [Cells -> BOOLEAN]
    isImmortal,      \* [Cells -> BOOLEAN]
    heldRefs,        \* [Threads x Cells -> Nat]
    pendingReclaim,  \* [Threads -> SUBSET Cells] (threads that observed rc 1 -> 0)
    reusedBy,        \* [Cells -> Threads \cup {NO_THREAD}] (active DropReuse rc==1 owner)
    freeCount,       \* [Cells -> Nat]
    uafError,        \* BOOLEAN
    doubleFree,      \* BOOLEAN

    \* --- Thunk evaluation (THUNK_STATE_EVALUATING, src/wasm.rs:2244-2617) ---
    thunkState,      \* [Thunks -> {UNFORCED, EVALUATING, EVALUATED}]
    thunkOwner,      \* [Thunks -> Threads \cup {NO_THREAD}]
    thunkEvalCount,  \* [Thunks -> Nat]
    thunkResult,     \* [Thunks -> {0, 1}]
    threadForcePC,   \* [Threads x Thunks -> {"idle", "evaluating", "waiting", "done", "cyclic_err"}]

    \* --- Chase-Lev WorkStealingDeque (src/runtime.rs:7-108, 156-226) ---
    \* Single owner thread (CHOOSE t \in Threads : TRUE) operates bottom; others steal from top.
    dequeOwner,      \* Thread ID owning the deque
    top,             \* Int
    bottom,          \* Int
    ring,            \* Sequence/Map of tasks in deque
    popStep,         \* {"idle", "after_dec", "cas_single"}
    popCandidate,    \* Task ID or 0
    stealStep,       \* [Threads -> {"idle", "read_slot"}]
    stealTop,        \* [Threads -> Int]
    stealCandidate,  \* [Threads -> Tasks \cup {0}]
    execCount,       \* [Tasks -> Nat]
    phaseDone        \* BOOLEAN

vars == <<
    rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, uafError, doubleFree,
    thunkState, thunkOwner, thunkEvalCount, thunkResult, threadForcePC,
    dequeOwner, top, bottom, ring, popStep, popCandidate, stealStep, stealTop, stealCandidate,
    execCount, phaseDone
>>

AllTasksExecuted == \A task \in Tasks : execCount[task] = 1
AllThunksResolved ==
    \A k \in Thunks :
        IF k = CyclicThunk
        THEN \E t \in Threads : threadForcePC[t, k] = "cyclic_err"
        ELSE thunkState[k] = EVALUATED
AllCellsReclaimed ==
    \A c \in Cells :
        (~isImmortal[c]) => (~alive[c] /\ rc[c] = 0 /\ freeCount[c] = 1)

AllDone ==
    /\ AllTasksExecuted
    /\ AllThunksResolved
    /\ AllCellsReclaimed
    /\ \A t \in Threads : pendingReclaim[t] = {}

Init ==
    LET firstThread == CHOOSE t \in Threads : TRUE
        taskSeq == CHOOSE f \in [1..Cardinality(Tasks) -> Tasks] :
                      \A x, y \in 1..Cardinality(Tasks) : x # y => f[x] # f[y]
    IN
    /\ rc = [c \in Cells |-> 1]
    /\ alive = [c \in Cells |-> TRUE]
    /\ isImmortal = [c \in Cells |-> FALSE]
    /\ heldRefs = [t \in Threads, c \in Cells |-> IF t = firstThread THEN 1 ELSE 0]
    /\ pendingReclaim = [t \in Threads |-> {}]
    /\ reusedBy = [c \in Cells |-> NO_THREAD]
    /\ freeCount = [c \in Cells |-> 0]
    /\ uafError = FALSE
    /\ doubleFree = FALSE
    /\ thunkState = [k \in Thunks |-> UNFORCED]
    /\ thunkOwner = [k \in Thunks |-> NO_THREAD]
    /\ thunkEvalCount = [k \in Thunks |-> 0]
    /\ thunkResult = [k \in Thunks |-> 0]
    /\ threadForcePC = [t \in Threads, k \in Thunks |-> "idle"]
    /\ dequeOwner = firstThread
    /\ top = 0
    /\ bottom = Cardinality(Tasks)
    /\ ring = [i \in 0..(Cardinality(Tasks) - 1) |-> taskSeq[i + 1]]
    /\ popStep = "idle"
    /\ popCandidate = 0
    /\ stealStep = [t \in Threads |-> "idle"]
    /\ stealTop = [t \in Threads |-> 0]
    /\ stealCandidate = [t \in Threads |-> 0]
    /\ execCount = [task \in Tasks |-> 0]
    /\ phaseDone = FALSE

\* --------------------------------------------------------------------------
\* 1. Atomic RC & DropReuse Actions
\* --------------------------------------------------------------------------

\* Thread t duplicates a cell it currently holds (requires heldRefs[t, c] >= 1).
\* Models CAS loop in build_rt_rc_adjust (is_dup=true) / __mimoid_dup.
AtomicDup(t, c) ==
    /\ heldRefs[t, c] >= 1
    /\ reusedBy[c] # t
    /\ rc[c] < MaxRc
    /\ IF ~alive[c] THEN
           /\ uafError' = TRUE
           /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, doubleFree>>
       ELSE IF isImmortal[c] \/ rc[c] <= 0 \/ rc[c] = IMMORTAL THEN
           UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, uafError, doubleFree>>
       ELSE
           /\ rc' = [rc EXCEPT ![c] = @ + 1]
           /\ heldRefs' = [heldRefs EXCEPT ![t, c] = @ + 1]
           /\ UNCHANGED <<alive, isImmortal, pendingReclaim, reusedBy, freeCount, uafError, doubleFree>>
    /\ UNCHANGED <<thunkState, thunkOwner, thunkEvalCount, thunkResult, threadForcePC,
                   dequeOwner, top, bottom, ring, popStep, popCandidate, stealStep, stealTop, stealCandidate,
                   execCount, phaseDone>>

\* Thread t transfers one logical reference to thread t2 (e.g. task capture).
TransferRef(t1, t2, c) ==
    /\ t1 # t2
    /\ heldRefs[t1, c] >= 1
    /\ reusedBy[c] = NO_THREAD
    /\ heldRefs' = [heldRefs EXCEPT ![t1, c] = @ - 1, ![t2, c] = @ + 1]
    /\ UNCHANGED <<rc, alive, isImmortal, pendingReclaim, reusedBy, freeCount, uafError, doubleFree,
                   thunkState, thunkOwner, thunkEvalCount, thunkResult, threadForcePC,
                   dequeOwner, top, bottom, ring, popStep, popCandidate, stealStep, stealTop, stealCandidate,
                   execCount, phaseDone>>

\* Thread t reads cell payload while holding a reference.
ReadCell(t, c) ==
    /\ heldRefs[t, c] >= 1
    /\ IF ~alive[c]
       THEN uafError' = TRUE
       ELSE UNCHANGED uafError
    /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, doubleFree,
                   thunkState, thunkOwner, thunkEvalCount, thunkResult, threadForcePC,
                   dequeOwner, top, bottom, ring, popStep, popCandidate, stealStep, stealTop, stealCandidate,
                   execCount, phaseDone>>

\* Thread t atomically decrements rc via Drop.
\* Only the unique thread observing old rc == 1 enters pendingReclaim[t].
AtomicDropDec(t, c) ==
    /\ heldRefs[t, c] >= 1
    /\ reusedBy[c] # t
    /\ IF ~alive[c] THEN
           /\ uafError' = TRUE
           /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, doubleFree>>
       ELSE IF isImmortal[c] \/ rc[c] <= 0 \/ rc[c] = IMMORTAL THEN
           /\ heldRefs' = [heldRefs EXCEPT ![t, c] = @ - 1]
           /\ UNCHANGED <<rc, alive, isImmortal, pendingReclaim, reusedBy, freeCount, uafError, doubleFree>>
       ELSE
           LET oldRc == rc[c] IN
           /\ rc' = [rc EXCEPT ![c] = oldRc - 1]
           /\ heldRefs' = [heldRefs EXCEPT ![t, c] = @ - 1]
           /\ pendingReclaim' = IF oldRc = 1
                                THEN [pendingReclaim EXCEPT ![t] = @ \cup {c}]
                                ELSE pendingReclaim
           /\ UNCHANGED <<alive, isImmortal, reusedBy, freeCount, uafError, doubleFree>>
    /\ UNCHANGED <<thunkState, thunkOwner, thunkEvalCount, thunkResult, threadForcePC,
                   dequeOwner, top, bottom, ring, popStep, popCandidate, stealStep, stealTop, stealCandidate,
                   execCount, phaseDone>>

\* Thread t reclaims a cell for which it observed rc == 1 -> 0.
ReclaimCell(t, c) ==
    /\ c \in pendingReclaim[t]
    /\ pendingReclaim' = [pendingReclaim EXCEPT ![t] = @ \ {c}]
    /\ IF ~alive[c] THEN
           /\ doubleFree' = TRUE
           /\ freeCount' = [freeCount EXCEPT ![c] = @ + 1]
           /\ UNCHANGED alive
       ELSE
           /\ alive' = [alive EXCEPT ![c] = FALSE]
           /\ freeCount' = [freeCount EXCEPT ![c] = @ + 1]
           /\ UNCHANGED doubleFree
    /\ UNCHANGED <<rc, isImmortal, heldRefs, reusedBy, uafError,
                   thunkState, thunkOwner, thunkEvalCount, thunkResult, threadForcePC,
                   dequeOwner, top, bottom, ring, popStep, popCandidate, stealStep, stealTop, stealCandidate,
                   execCount, phaseDone>>

\* Thread t executes DropReuse(src=c).
\* When rc == 1, t obtains exclusive in-place reuse token (reusedBy[c] = t).
\* When rc > 1, CAS decrements rc -> rc - 1 and returns null token (no reuse).
DropReuseAttempt(t, c) ==
    /\ heldRefs[t, c] >= 1
    /\ reusedBy[c] = NO_THREAD
    /\ IF ~alive[c] THEN
           /\ uafError' = TRUE
           /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, doubleFree>>
       ELSE IF rc[c] = 1 THEN
           /\ reusedBy' = [reusedBy EXCEPT ![c] = t]
           /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, freeCount, uafError, doubleFree>>
       ELSE IF isImmortal[c] \/ rc[c] <= 0 \/ rc[c] = IMMORTAL THEN
           /\ heldRefs' = [heldRefs EXCEPT ![t, c] = @ - 1]
           /\ UNCHANGED <<rc, alive, isImmortal, pendingReclaim, reusedBy, freeCount, uafError, doubleFree>>
       ELSE
           \* rc > 1: CAS(rc -> rc - 1) and return 0 (no reuse)
           /\ rc' = [rc EXCEPT ![c] = @ - 1]
           /\ heldRefs' = [heldRefs EXCEPT ![t, c] = @ - 1]
           /\ UNCHANGED <<alive, isImmortal, pendingReclaim, reusedBy, freeCount, uafError, doubleFree>>
    /\ UNCHANGED <<thunkState, thunkOwner, thunkEvalCount, thunkResult, threadForcePC,
                   dequeOwner, top, bottom, ring, popStep, popCandidate, stealStep, stealTop, stealCandidate,
                   execCount, phaseDone>>

\* Thread t completes AllocReuse on the exclusively held cell.
FinishAllocReuse(t, c) ==
    /\ reusedBy[c] = t
    /\ reusedBy' = [reusedBy EXCEPT ![c] = NO_THREAD]
    /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, freeCount, uafError, doubleFree,
                   thunkState, thunkOwner, thunkEvalCount, thunkResult, threadForcePC,
                   dequeOwner, top, bottom, ring, popStep, popCandidate, stealStep, stealTop, stealCandidate,
                   execCount, phaseDone>>

\* --------------------------------------------------------------------------
\* 2. Thunk Evaluation (THUNK_STATE_EVALUATING) Actions
\* --------------------------------------------------------------------------

\* Thread t forces thunk k: observes EVALUATED -> fast path done.
ForceObserveEvaluated(t, k) ==
    /\ threadForcePC[t, k] \in {"idle", "waiting"}
    /\ thunkState[k] = EVALUATED
    /\ threadForcePC' = [threadForcePC EXCEPT ![t, k] = "done"]
    /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, uafError, doubleFree,
                   thunkState, thunkOwner, thunkEvalCount, thunkResult,
                   dequeOwner, top, bottom, ring, popStep, popCandidate, stealStep, stealTop, stealCandidate,
                   execCount, phaseDone>>

\* Thread t forces thunk k: CAS(UNFORCED -> EVALUATING) succeeds.
ForceClaimEval(t, k) ==
    /\ threadForcePC[t, k] \in {"idle", "waiting"}
    /\ thunkState[k] = UNFORCED
    /\ thunkState' = [thunkState EXCEPT ![k] = EVALUATING]
    /\ thunkOwner' = [thunkOwner EXCEPT ![k] = t]
    /\ threadForcePC' = [threadForcePC EXCEPT ![t, k] = "evaluating"]
    /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, uafError, doubleFree,
                   thunkEvalCount, thunkResult,
                   dequeOwner, top, bottom, ring, popStep, popCandidate, stealStep, stealTop, stealCandidate,
                   execCount, phaseDone>>

\* Thread t observes EVALUATING: if thunkOwner == t -> self-cycle error; else wait.
ForceObserveEvaluating(t, k) ==
    /\ threadForcePC[t, k] \in {"idle", "evaluating", "waiting"}
    /\ thunkState[k] = EVALUATING
    /\ IF thunkOwner[k] = t THEN
           \* Self re-entry detected via owner_tid == my_tid -> ERR_CYCLIC_THUNK
           /\ k = CyclicThunk
           /\ threadForcePC' = [threadForcePC EXCEPT ![t, k] = "cyclic_err"]
       ELSE
           \* Another thread is evaluating: wait for EVALUATED
           /\ threadForcePC[t, k] # "evaluating"
           /\ threadForcePC' = [threadForcePC EXCEPT ![t, k] = "waiting"]
    /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, uafError, doubleFree,
                   thunkState, thunkOwner, thunkEvalCount, thunkResult,
                   dequeOwner, top, bottom, ring, popStep, popCandidate, stealStep, stealTop, stealCandidate,
                   execCount, phaseDone>>

\* Thread t finishes evaluating non-cyclic thunk k and publishes EVALUATED.
ForceCompleteEval(t, k) ==
    /\ threadForcePC[t, k] = "evaluating"
    /\ k # CyclicThunk
    /\ thunkState[k] = EVALUATING
    /\ thunkOwner[k] = t
    /\ thunkResult' = [thunkResult EXCEPT ![k] = 1]
    /\ thunkEvalCount' = [thunkEvalCount EXCEPT ![k] = @ + 1]
    /\ thunkOwner' = [thunkOwner EXCEPT ![k] = NO_THREAD]
    /\ thunkState' = [thunkState EXCEPT ![k] = EVALUATED]
    /\ threadForcePC' = [threadForcePC EXCEPT ![t, k] = "done"]
    /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, uafError, doubleFree,
                   dequeOwner, top, bottom, ring, popStep, popCandidate, stealStep, stealTop, stealCandidate,
                   execCount, phaseDone>>

\* --------------------------------------------------------------------------
\* 3. Chase-Lev WorkStealingDeque Actions (src/runtime.rs:61-108)
\* --------------------------------------------------------------------------

\* Owner thread begins pop: b = bottom - 1; bottom = b; fence(SeqCst).
DequePopBegin ==
    LET t == dequeOwner IN
    /\ popStep = "idle"
    /\ top < bottom
    /\ bottom' = bottom - 1
    /\ popStep' = "after_dec"
    /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, uafError, doubleFree,
                   thunkState, thunkOwner, thunkEvalCount, thunkResult, threadForcePC,
                   dequeOwner, top, ring, popCandidate, stealStep, stealTop, stealCandidate,
                   execCount, phaseDone>>

\* Owner checks top vs bottom after decrement.
DequePopCheck ==
    /\ popStep = "after_dec"
    /\ LET b == bottom
           curTop == top
       IN
       IF curTop < b THEN
           \* Multiple elements remain: no CAS on top needed
           LET task == ring[b] IN
           /\ execCount' = [execCount EXCEPT ![task] = @ + 1]
           /\ popStep' = "idle"
           /\ UNCHANGED <<top, bottom, popCandidate>>
       ELSE IF curTop = b THEN
           \* Last element race with Steal: must CAS top -> top + 1
           /\ popCandidate' = ring[b]
           /\ popStep' = "cas_single"
           /\ UNCHANGED <<top, bottom, execCount>>
       ELSE
           \* curTop > b: stolen concurrently, restore bottom = b + 1
           /\ bottom' = b + 1
           /\ popStep' = "idle"
           /\ UNCHANGED <<top, popCandidate, execCount>>
    /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, uafError, doubleFree,
                   thunkState, thunkOwner, thunkEvalCount, thunkResult, threadForcePC,
                   dequeOwner, ring, stealStep, stealTop, stealCandidate, phaseDone>>

\* Owner resolves single-element CAS(top, b, b + 1) and restores bottom = b + 1.
DequePopSingleCas ==
    /\ popStep = "cas_single"
    /\ LET b == bottom IN
       IF top = b THEN
           \* Owner won CAS
           /\ top' = b + 1
           /\ bottom' = b + 1
           /\ execCount' = [execCount EXCEPT ![popCandidate] = @ + 1]
           /\ popStep' = "idle"
           /\ popCandidate' = 0
       ELSE
           \* Thief won CAS: restore bottom and return None
           /\ bottom' = b + 1
           /\ popStep' = "idle"
           /\ popCandidate' = 0
           /\ UNCHANGED <<top, execCount>>
    /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, uafError, doubleFree,
                   thunkState, thunkOwner, thunkEvalCount, thunkResult, threadForcePC,
                   dequeOwner, ring, stealStep, stealTop, stealCandidate, phaseDone>>

\* Non-owner worker thread t starts steal: reads t = top, b = bottom, and slot ring[t].
DequeStealRead(t) ==
    /\ t # dequeOwner
    /\ stealStep[t] = "idle"
    /\ top < bottom
    /\ stealTop' = [stealTop EXCEPT ![t] = top]
    /\ stealCandidate' = [stealCandidate EXCEPT ![t] = ring[top]]
    /\ stealStep' = [stealStep EXCEPT ![t] = "read_slot"]
    /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, uafError, doubleFree,
                   thunkState, thunkOwner, thunkEvalCount, thunkResult, threadForcePC,
                   dequeOwner, top, bottom, ring, popStep, popCandidate, execCount, phaseDone>>

\* Non-owner worker thread t executes CAS(top, curTop, curTop + 1).
DequeStealCas(t) ==
    /\ t # dequeOwner
    /\ stealStep[t] = "read_slot"
    /\ IF top = stealTop[t] THEN
           /\ top' = stealTop[t] + 1
           /\ execCount' = [execCount EXCEPT ![stealCandidate[t]] = @ + 1]
       ELSE
           /\ UNCHANGED <<top, execCount>>
    /\ stealStep' = [stealStep EXCEPT ![t] = "idle"]
    /\ stealCandidate' = [stealCandidate EXCEPT ![t] = 0]
    /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, uafError, doubleFree,
                   thunkState, thunkOwner, thunkEvalCount, thunkResult, threadForcePC,
                   dequeOwner, bottom, ring, popStep, popCandidate, stealTop, phaseDone>>

\* Normal termination stuttering step (distinguishes valid completion from deadlock).
DoneStutter ==
    /\ AllDone
    /\ phaseDone' = TRUE
    /\ UNCHANGED <<rc, alive, isImmortal, heldRefs, pendingReclaim, reusedBy, freeCount, uafError, doubleFree,
                   thunkState, thunkOwner, thunkEvalCount, thunkResult, threadForcePC,
                   dequeOwner, top, bottom, ring, popStep, popCandidate, stealStep, stealTop, stealCandidate,
                   execCount>>

Next ==
    \/ \E t \in Threads, c \in Cells :
          AtomicDup(t, c) \/ ReadCell(t, c) \/ AtomicDropDec(t, c) \/ ReclaimCell(t, c)
          \/ DropReuseAttempt(t, c) \/ FinishAllocReuse(t, c)
    \/ \E t1, t2 \in Threads, c \in Cells : TransferRef(t1, t2, c)
    \/ \E t \in Threads, k \in Thunks :
          ForceObserveEvaluated(t, k) \/ ForceClaimEval(t, k)
          \/ ForceObserveEvaluating(t, k) \/ ForceCompleteEval(t, k)
    \/ DequePopBegin \/ DequePopCheck \/ DequePopSingleCas
    \/ \E t \in Threads : DequeStealRead(t) \/ DequeStealCas(t)
    \/ DoneStutter

Spec == Init /\ [][Next]_vars

\* --------------------------------------------------------------------------
\* Safety Invariants
\* --------------------------------------------------------------------------

TypeOK ==
    /\ \A c \in Cells : rc[c] >= 0 /\ freeCount[c] >= 0
    /\ \A k \in Thunks : thunkState[k] \in {UNFORCED, EVALUATING, EVALUATED}

NoUseAfterFree ==
    /\ ~uafError
    /\ \A t \in Threads, c \in Cells : heldRefs[t, c] > 0 => alive[c]

NoDoubleFree ==
    /\ ~doubleFree
    /\ \A c \in Cells : freeCount[c] <= 1

NoDataRace ==
    /\ \A c \in Cells : reusedBy[c] # NO_THREAD =>
          (rc[c] = 1 /\ heldRefs[reusedBy[c], c] = 1 /\
           \A t \in Threads \ {reusedBy[c]} : heldRefs[t, c] = 0)
    /\ \A k \in Thunks : thunkEvalCount[k] <= 1
    /\ \A k \in Thunks : thunkState[k] = EVALUATING => thunkOwner[k] \in Threads
    /\ \A task \in Tasks : execCount[task] <= 1

DropReuseExclusivity ==
    \A c \in Cells :
        reusedBy[c] # NO_THREAD =>
            (rc[c] = 1 /\ alive[c] /\ heldRefs[reusedBy[c], c] = 1 /\
             \A t \in Threads \ {reusedBy[c]} : heldRefs[t, c] = 0)

RcMatchesHeldRefs ==
    \A c \in Cells :
        (~isImmortal[c] /\ alive[c]) => rc[c] = SumOverThreads(heldRefs, c)

SingleThunkEvaluation ==
    \A k \in Thunks :
        /\ thunkEvalCount[k] <= 1
        /\ (thunkState[k] = EVALUATED => thunkEvalCount[k] = 1 /\ thunkResult[k] = 1)
        /\ (k = CyclicThunk => thunkEvalCount[k] = 0)

NoSelfDeadlock ==
    \A t \in Threads, k \in Thunks :
        (threadForcePC[t, k] = "waiting") => (thunkOwner[k] # t)

WorkStealingExactExecution ==
    /\ \A task \in Tasks : execCount[task] <= 1
    /\ phaseDone => \A task \in Tasks : execCount[task] = 1

NoMemoryLeak ==
    /\ \A c \in Cells :
          (~isImmortal[c] /\ alive[c] /\ SumOverThreads(heldRefs, c) = 0) =>
              (\E t \in Threads : c \in pendingReclaim[t])
    /\ phaseDone => AllCellsReclaimed

====
