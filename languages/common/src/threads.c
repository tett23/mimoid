/* The threads of a Haskell program (ADR 0216). Each is a thread of the system, and only the one
   that has the turn runs the code of the program and touches its heap. The others wait in the
   queue, or outside: in a call of the system, or for something that only another thread can do.
   Only a program that can start a thread has this code. */
/* The number of words of the thread state swap routine (root ADR 0216, 0459).
   Default is 11; safepoints add MASK, HOLD, THREAD, EXC_ASYNC for 15. */
#ifndef T_STATE_WORDS
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
#define T_STATE_WORDS 15
#else
#define T_STATE_WORDS 11
#endif
#endif

#if defined(H_SAFEPOINTS) && H_SAFEPOINTS && T_STATE_WORDS != 15
#error "H_SAFEPOINTS requires T_STATE_WORDS == 15"
#endif
#if defined(H_SAFEPOINTS) && !H_SAFEPOINTS && T_STATE_WORDS != 11
#error "T_STATE_WORDS must be 11 when H_SAFEPOINTS is 0"
#endif

#if T_STATE_WORDS == 11
#define T_SWAP_THREAD_STATE __mimoid_swap_thread_state
#elif T_STATE_WORDS == 15
#define T_SWAP_THREAD_STATE __mimoid_swap_thread_state_15
#else
#error "unsupported T_STATE_WORDS (expected 11 or 15)"
#endif

extern void T_SWAP_THREAD_STATE(int64_t *save, const int64_t *load);
extern void __mimoid_set_thunk_wait(int64_t (*wait)(int64_t thunk, int64_t again));
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
#include <errno.h>
#include <signal.h>
#include <string.h>
#include <time.h>
extern int64_t *__mimoid_safepoint_flag(void);
extern void __mimoid_set_safepoint(int64_t (*fn)(void));
extern void __mimoid_raise_exc(int64_t exc);
enum { SP_MASK = 0, SP_HOLD = 1, SP_THREAD = 2, SP_EXC_ASYNC = 3, SP_REQUEST = 4 };
static int64_t *t_safepoint_base = NULL;
static int t_sigurg_installed = 0;
static struct sigaction t_prev_sigurg;
struct t_pending {
    int64_t exc;
    struct thread *from;
    struct t_pending *next;
};
#endif
extern void __mimoid_release_run_stack(void);
extern void __mimoid_dup(int64_t value);
extern void __mimoid_drop(int64_t value);
extern int64_t __mimoid_last_error(void);
extern int64_t _hs_run_thread(int64_t action);

enum t_place {
    T_RUNS,    /* has the turn */
    T_QUEUED,
    T_SYSTEM,  /* in a call of the system */
    T_PARKED,  /* until another thread unparks it */
    T_THUNK,   /* until another thread has evaluated a value */
    T_HANDLE   /* until the operation on a handle ends */
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
    , T_DELAY      /* in timed threadDelay (interruptible) */
    , T_THROW_WAIT /* waiting for throwTo delivery */
#endif
};

struct thread {
    int64_t number;
    enum t_place place;
    int token;        /* unparked before it parked */
    int64_t answer;   /* of the wait that ended */
    int64_t handle;
    int64_t action;
    int64_t state[T_STATE_WORDS];
    pthread_cond_t turn;
    struct thread *next, *next_queued;
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
    pthread_t os;
    int interrupted;
    struct t_pending *pend_head, *pend_tail;
    struct t_pending *waiting_send;
    struct thread *waiting_target;
#endif
};

static struct thread t_main = { .number = 1, .place = T_RUNS, .turn = PTHREAD_COND_INITIALIZER };
static __thread struct thread *t_self = &t_main;

/* All that follows is read and written with the lock. */
static pthread_mutex_t t_lock = PTHREAD_MUTEX_INITIALIZER;
static struct thread *t_now = &t_main;             /* has the turn, or NULL */
static struct thread *t_all = &t_main, *t_newest = &t_main;
static struct thread *t_first, *t_last;            /* the queue */
static int64_t t_last_number = 1;
static int64_t t_count = 1, t_in_system;
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
static int64_t t_delays = 0;

static void t_sigurg_handler(int sig) {
    if (t_prev_sigurg.sa_handler != SIG_DFL && t_prev_sigurg.sa_handler != SIG_IGN
        && t_prev_sigurg.sa_handler != NULL) {
        t_prev_sigurg.sa_handler(sig);
    }
}

static void t_install_sigurg(void) {
    if (t_sigurg_installed) return;
    t_sigurg_installed = 1;
    t_main.os = pthread_self();
    struct sigaction sa;
    memset(&sa, 0, sizeof sa);
    sa.sa_handler = t_sigurg_handler;
    sa.sa_flags = 0; /* no SA_RESTART */
    sigemptyset(&sa.sa_mask);
    sigaction(SIGURG, &sa, &t_prev_sigurg);
}
#endif

/* With T_CHECK_TURN, a program ends when a thread that has not the turn calls the host. */
static void t_check_turn(void) {
#ifdef T_CHECK_TURN
    if (t_now != t_self) abort();
#endif
}

static void t_enqueue(struct thread *t, int64_t answer) {
    t->place = T_QUEUED;
    t->answer = answer;
    t->next_queued = NULL;
    if (t_first == NULL) t_first = t;
    else t_last->next_queued = t;
    t_last = t;
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
    /* Wake a thread waiting in pthread_cond_wait so it re-enters 20ms timed wait (ADR 0250). */
    if (t != t_self && t_now != NULL && t_now != t) pthread_cond_signal(&t->turn);
#endif
}

/* Puts every thread that waits at `place` in the queue, the main thread first. */
static int t_enqueue_all(enum t_place place, int64_t answer) {
    int found = 0;
    for (struct thread *t = t_all; t != NULL; t = t->next) {
        if (t->place != place) continue;
        t_enqueue(t, answer);
        found = 1;
    }
    return found;
}

#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
/* Pops the oldest pending exception from `t` (caller holds `t_lock`). */
static int64_t t_pop_pending_locked(struct thread *t) {
    struct t_pending *p = t->pend_head;
    t->pend_head = p->next;
    if (t->pend_head == NULL) t->pend_tail = NULL;
    int64_t exc = p->exc;
    if (p->from != NULL) {
        p->from->waiting_send = NULL;
        p->from->waiting_target = NULL;
        if (p->from->place == T_THROW_WAIT) t_enqueue(p->from, 0);
    }
    free(p);
    return exc;
}

/* Cancels a pending throwTo sent by `sender` (caller holds `t_lock` AND the turn). */
static void t_cancel_send_locked(struct thread *sender) {
    struct t_pending *target_p = sender->waiting_send;
    struct thread *target = sender->waiting_target;
    sender->waiting_send = NULL;
    sender->waiting_target = NULL;
    if (target_p == NULL || target == NULL) return;
    struct t_pending **pp = &target->pend_head;
    struct t_pending *prev = NULL;
    while (*pp != NULL) {
        if (*pp == target_p) {
            *pp = target_p->next;
            if (target->pend_tail == target_p) target->pend_tail = prev;
            if (target_p->exc != 0) __mimoid_drop(target_p->exc);
            free(target_p);
            return;
        }
        prev = *pp;
        pp = &(*pp)->next;
    }
}
#endif

/* Gives the turn to the first thread of the queue. When no thread can go on, the threads that are
   parked get the answer -1. Without one of these, every thread waits for a value of another one,
   and the answer 0 tells them that the values are a cycle. */
static void t_pass(void) {
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
    int quiet = (t_in_system == 0 && t_delays == 0);
#else
    int quiet = (t_in_system == 0);
#endif
    if (t_first == NULL && quiet && !t_enqueue_all(T_PARKED, -1)) t_enqueue_all(T_THUNK, 0);
    t_now = t_first;
    if (t_now == NULL) return;
    t_first = t_now->next_queued;
    if (t_now != t_self) pthread_cond_signal(&t_now->turn);
}

/* Leaves the turn. The threads that wait for a value look at it again. */
static void t_leave(void) {
    t_enqueue_all(T_THUNK, 1);
    T_SWAP_THREAD_STATE(t_self->state, NULL);
}

/* Waits for the turn, and returns the answer to the wait that ended. */
static int64_t t_come_back(void) {
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
    while (t_now != t_self) {
        if (t_safepoint_base != NULL && (t_self->place == T_QUEUED || t_self->place == T_THUNK)) {
            struct timespec ts;
            clock_gettime(CLOCK_REALTIME, &ts);
            ts.tv_nsec += 20000000L;
            if (ts.tv_nsec >= 1000000000L) {
                ts.tv_sec += 1;
                ts.tv_nsec -= 1000000000L;
            }
            int rc = pthread_cond_timedwait(&t_self->turn, &t_lock, &ts);
            if (rc == ETIMEDOUT && t_now != NULL && t_now != t_self
                && (t_self == t_first || t_self->place == T_THUNK)) {
                __atomic_store_n(&t_safepoint_base[SP_REQUEST], 1, __ATOMIC_RELEASE);
            }
        } else {
            pthread_cond_wait(&t_self->turn, &t_lock);
        }
    }
#else
    while (t_now != t_self) pthread_cond_wait(&t_self->turn, &t_lock);
#endif
    t_self->place = T_RUNS;
    T_SWAP_THREAD_STATE(NULL, t_self->state);
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
    if (t_safepoint_base != NULL && t_self->pend_head != NULL && t_safepoint_base[SP_MASK] == 0) {
        __atomic_store_n(&t_safepoint_base[SP_REQUEST], 1, __ATOMIC_RELEASE);
    }
#endif
    return t_self->answer;
}

#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
/* With T_YIELD_ALWAYS, every safepoint outside a held turn gives the turn to the next thread, so
   that a function that needs to hold it fails without the timer (ADR 0250 A4). */
#ifdef T_YIELD_ALWAYS
#define T_IDLE_REQUEST 1
#else
#define T_IDLE_REQUEST 0
#endif

/* Throws an exception of another thread in this one. It masks the next one until `catch` sets the
   state of its handler. Or the next one could come first, and the handler would not run. */
static void t_raise_async(int64_t exc) {
    t_safepoint_base[SP_EXC_ASYNC] = 1;
    if (t_safepoint_base[SP_MASK] == 0) t_safepoint_base[SP_MASK] = 1;
    __mimoid_raise_exc(exc);
}

/* Called from a safepoint slow path (root ADR 0250 Stage 1 & 2). */
static int64_t rt_safepoint(void) {
    if (t_safepoint_base == NULL) return 0;
    if (t_safepoint_base[SP_HOLD] != 0) return 0;
    __atomic_store_n(&t_safepoint_base[SP_REQUEST], T_IDLE_REQUEST, __ATOMIC_RELEASE);
    pthread_mutex_lock(&t_lock);
    int woke_thunk = t_enqueue_all(T_THUNK, 1);
    if (woke_thunk || t_first != NULL) {
        T_SWAP_THREAD_STATE(t_self->state, NULL);
        t_enqueue(t_self, 0);
        t_pass();
        t_come_back();
    }
    if (t_self->pend_head != NULL && t_safepoint_base[SP_MASK] == 0) {
        int64_t exc = t_pop_pending_locked(t_self);
        pthread_mutex_unlock(&t_lock);
        t_raise_async(exc);
        return 1;
    }
    pthread_mutex_unlock(&t_lock);
    return 0;
}
#endif

static int64_t t_wait_at(enum t_place place) {
    t_self->place = place;
    t_pass();
    return t_come_back();
}

/* Before and after a call of the system that can wait. In between, the thread must not touch the
   heap, but it can read and write the bytes of an object that it holds. The only thread keeps the
   turn: no other one can start while it waits. */
static void t_enter_system(void) {
    pthread_mutex_lock(&t_lock);
    if (t_count > 1) {
        t_leave();
        t_self->place = T_SYSTEM;
        t_in_system++;
        t_pass();
    }
    pthread_mutex_unlock(&t_lock);
}

static void t_leave_system(void) {
    pthread_mutex_lock(&t_lock);
    if (t_self->place == T_SYSTEM) {
        t_in_system--;
        t_enqueue(t_self, 0);
        if (t_now == NULL) t_pass();
        t_come_back();
    }
    pthread_mutex_unlock(&t_lock);
}

/* Waits until the operation on the handle `n` ends. */
static void t_wait_for_handle(int64_t n) {
    pthread_mutex_lock(&t_lock);
    t_leave();
    t_self->handle = n;
    t_wait_at(T_HANDLE);
    pthread_mutex_unlock(&t_lock);
}

static void t_handle_is_free(int64_t n) {
    pthread_mutex_lock(&t_lock);
    for (struct thread *t = t_all; t != NULL; t = t->next) {
        if (t->place == T_HANDLE && t->handle == n) t_enqueue(t, 0);
    }
    pthread_mutex_unlock(&t_lock);
}

/* The runtime found a value that is under evaluation. `again` tells that it found the same value
   just before: such a wait does not wake the others that wait for a value, or two threads would
   wake each other without end. */
static int64_t t_wait_for_thunk(int64_t thunk, int64_t again) {
    (void)thunk;
    t_check_turn();
    pthread_mutex_lock(&t_lock);
    if (again) T_SWAP_THREAD_STATE(t_self->state, NULL);
    else t_leave();
    int64_t answer = t_wait_at(T_THUNK);
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
    if (answer == 2 && t_safepoint_base != NULL && t_self->pend_head != NULL && t_safepoint_base[SP_MASK] == 0) {
        int64_t exc = t_pop_pending_locked(t_self);
        pthread_mutex_unlock(&t_lock);
        t_raise_async(exc);
        return 2;
    }
#endif
    pthread_mutex_unlock(&t_lock);
    return answer;
}

static void *t_run(void *thread) {
    t_self = (struct thread *)thread;
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
    t_self->os = pthread_self();
#endif
    pthread_mutex_lock(&t_lock);
    t_come_back();
    pthread_mutex_unlock(&t_lock);
    int64_t result = _hs_run_thread(t_self->action);
    /* A failure of the runtime ends the program, as in the main thread. */
    if (__mimoid_last_error() != 0) exit((int)result);
    /* The function borrows its argument. */
    __mimoid_drop(t_self->action);
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
    /* Drop any undelivered pending exceptions and wake waiting senders before releasing the turn. */
    pthread_mutex_lock(&t_lock);
    while (t_self->pend_head != NULL) {
        int64_t exc = t_pop_pending_locked(t_self);
        if (exc != 0) {
            pthread_mutex_unlock(&t_lock);
            __mimoid_drop(exc);
            pthread_mutex_lock(&t_lock);
        }
    }
    pthread_mutex_unlock(&t_lock);
#endif
    __mimoid_release_run_stack();
    pthread_mutex_lock(&t_lock);
    t_enqueue_all(T_THUNK, 1);
    struct thread *before = t_all;
    while (before->next != t_self) before = before->next;
    before->next = t_self->next;
    if (t_newest == t_self) t_newest = before;
    t_count--;
    t_pass();
    pthread_mutex_unlock(&t_lock);
    pthread_cond_destroy(&t_self->turn);
    free(t_self);
    return NULL;
}

#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
static void t_init_safepoints(void) {
    if (t_safepoint_base == NULL) {
        t_safepoint_base = __mimoid_safepoint_flag() - SP_REQUEST;
        __mimoid_set_safepoint(rt_safepoint);
#ifdef T_YIELD_ALWAYS
        __atomic_store_n(&t_safepoint_base[SP_REQUEST], 1, __ATOMIC_RELEASE);
#endif
    }
}
#endif

static int64_t t_fork(const int64_t *argv) {
    struct thread *t = (struct thread *)calloc(1, sizeof *t);
    if (t == NULL) return RC_FULL;
    __mimoid_set_thunk_wait(t_wait_for_thunk);
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
    t_install_sigurg();
    t_init_safepoints();
#endif
    pthread_cond_init(&t->turn, NULL);
    t->action = argv[0];
    /* The state of a new thread. */
    int64_t own[T_STATE_WORDS];
    T_SWAP_THREAD_STATE(own, NULL);
    T_SWAP_THREAD_STATE(t->state, own);
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
    /* Child inherits the parent's MASK (ADR 0250). */
    t->state[11] = own[11];
#endif
    pthread_attr_t attr;
    pthread_attr_init(&attr);
    pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED);
    pthread_t id;
    pthread_mutex_lock(&t_lock);
    int64_t number = RC_FULL;
    if (pthread_create(&id, &attr, t_run, t) == 0) {
        number = t->number = ++t_last_number;
        __mimoid_dup(t->action);
        t_newest->next = t;
        t_newest = t;
        t_count++;
        t_enqueue(t, 0);
    }
    pthread_mutex_unlock(&t_lock);
    pthread_attr_destroy(&attr);
    if (number < 0) {
        pthread_cond_destroy(&t->turn);
        free(t);
    }
    return number;
}

static int64_t t_number(const int64_t *argv) {
    (void)argv;
    return t_self->number;
}

static int64_t t_park(const int64_t *argv) {
    (void)argv;
    int64_t answer = 0;
    pthread_mutex_lock(&t_lock);
    if (t_self->token) {
        t_self->token = 0;
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
    } else if (t_safepoint_base != NULL && t_self->pend_head != NULL && t_safepoint_base[SP_MASK] <= 1) {
        answer = -4;
#endif
    } else {
        t_leave();
        answer = t_wait_at(T_PARKED);
    }
    pthread_mutex_unlock(&t_lock);
    return answer;
}

static int64_t t_unpark(const int64_t *argv) {
    pthread_mutex_lock(&t_lock);
    struct thread *t = t_all;
    while (t != NULL && t->number != argv[0]) t = t->next;
    if (t != NULL && t->place == T_PARKED) t_enqueue(t, 0);
    else if (t != NULL) t->token = 1;
    pthread_mutex_unlock(&t_lock);
    return 0;
}

static int64_t t_yield(const int64_t *argv) {
    (void)argv;
    pthread_mutex_lock(&t_lock);
    if (t_count > 1) {
        t_leave();
        t_enqueue(t_self, 0);
        t_pass();
        t_come_back();
    }
    pthread_mutex_unlock(&t_lock);
    return 0;
}

static int64_t t_delay(const int64_t *argv) {
    if (argv[0] <= 0) return t_yield(argv);
#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
    pthread_mutex_lock(&t_lock);
    if (t_safepoint_base != NULL && t_self->pend_head != NULL && t_safepoint_base[SP_MASK] <= 1) {
        pthread_mutex_unlock(&t_lock);
        return -4;
    }
    if (t_count > 1) {
        struct timespec ts;
        clock_gettime(CLOCK_REALTIME, &ts);
        ts.tv_sec += argv[0] / 1000000;
        ts.tv_nsec += (argv[0] % 1000000) * 1000;
        if (ts.tv_nsec >= 1000000000L) {
            ts.tv_sec += 1;
            ts.tv_nsec -= 1000000000L;
        }
        t_leave();
        t_self->place = T_DELAY;
        t_delays++;
        t_pass();
        while (t_self->place == T_DELAY) {
            int rc = pthread_cond_timedwait(&t_self->turn, &t_lock, &ts);
            if (rc == ETIMEDOUT) break;
        }
        if (t_self->place == T_DELAY) {
            t_delays--;
            t_enqueue(t_self, 0);
            if (t_now == NULL) t_pass();
        }
        int64_t ans = t_come_back();
        pthread_mutex_unlock(&t_lock);
        return ans;
    }
    pthread_mutex_unlock(&t_lock);
#endif
    t_enter_system();
    t_sleep(argv[0]);
    t_leave_system();
    return 0;
}

#if defined(H_SAFEPOINTS) && H_SAFEPOINTS
static int64_t t_get_mask(const int64_t *argv) {
    (void)argv;
    t_init_safepoints();
    return t_safepoint_base[SP_MASK];
}

static int64_t t_set_mask(const int64_t *argv) {
    t_init_safepoints();
    int64_t prev = t_safepoint_base[SP_MASK];
    t_safepoint_base[SP_MASK] = argv[0];
    if (argv[0] == 0) {
        pthread_mutex_lock(&t_lock);
        if (t_self->pend_head != NULL) {
            __atomic_store_n(&t_safepoint_base[SP_REQUEST], 1, __ATOMIC_RELEASE);
        }
        pthread_mutex_unlock(&t_lock);
    }
    return prev;
}

static int64_t t_raise_pending(const int64_t *argv) {
    t_init_safepoints();
    int64_t max_mask = argv[0] ? 1 : 0;
    pthread_mutex_lock(&t_lock);
    if (t_self->pend_head != NULL && t_safepoint_base[SP_MASK] <= max_mask) {
        int64_t exc = t_pop_pending_locked(t_self);
        pthread_mutex_unlock(&t_lock);
        t_raise_async(exc);
        return 1;
    }
    pthread_mutex_unlock(&t_lock);
    return 0;
}

static int64_t t_hold_delta(const int64_t *argv) {
    t_init_safepoints();
    int64_t next = t_safepoint_base[SP_HOLD] + argv[0];
    if (next < 0) next = 0;
    t_safepoint_base[SP_HOLD] = next;
    if (next == 0 && t_safepoint_base[SP_MASK] == 0) {
        pthread_mutex_lock(&t_lock);
        if (t_self->pend_head != NULL) {
            __atomic_store_n(&t_safepoint_base[SP_REQUEST], 1, __ATOMIC_RELEASE);
        }
        pthread_mutex_unlock(&t_lock);
    }
    return next;
}

static int64_t t_get_exc_async(const int64_t *argv) {
    (void)argv;
    t_init_safepoints();
    return t_safepoint_base[SP_EXC_ASYNC];
}

static int64_t t_set_exc_async(const int64_t *argv) {
    t_init_safepoints();
    int64_t prev = t_safepoint_base[SP_EXC_ASYNC];
    t_safepoint_base[SP_EXC_ASYNC] = argv[0];
    return prev;
}

/* Throws `argv[1]` asynchronously to thread `argv[0]` (root ADR 0250).
   Returns 0 when delivered or target exited, -4 when caller was interrupted, -5 for self. */
static int64_t t_throw_to(const int64_t *argv) {
    t_init_safepoints();
    t_install_sigurg();
    int64_t target_num = argv[0];
    int64_t exc = argv[1];
    /* Self throw delivers immediately even under mask/uninterruptibleMask (ADR 0250). */
    if (target_num == t_self->number) return -5;
    pthread_mutex_lock(&t_lock);
    /* Caller receives its own pending exception before throwing (ADR 0250). */
    if (t_self->pend_head != NULL && t_safepoint_base[SP_MASK] <= 1) {
        pthread_mutex_unlock(&t_lock);
        return -4;
    }
    struct thread *target = t_all;
    while (target != NULL && target->number != target_num) target = target->next;
    if (target == NULL) {
        pthread_mutex_unlock(&t_lock);
        return 0;
    }
    struct t_pending *p = (struct t_pending *)calloc(1, sizeof *p);
    if (p == NULL) {
        pthread_mutex_unlock(&t_lock);
        return 0;
    }
    __mimoid_dup(exc);
    p->exc = exc;
    p->from = t_self;
    p->next = NULL;
    if (target->pend_tail == NULL) target->pend_head = target->pend_tail = p;
    else {
        target->pend_tail->next = p;
        target->pend_tail = p;
    }
    int64_t tmask = target->state[11];
    if (target->place == T_PARKED && tmask <= 1) {
        t_enqueue(target, -4);
    } else if (target->place == T_DELAY && tmask <= 1) {
        t_delays--;
        t_enqueue(target, -4);
        pthread_cond_signal(&target->turn);
    } else if (target->place == T_THUNK && tmask == 0) {
        t_enqueue(target, 2);
    } else if (target->place == T_THROW_WAIT && tmask <= 1) {
        t_cancel_send_locked(target);
        t_enqueue(target, -4);
    } else if (target->place == T_SYSTEM) {
        target->interrupted = 1;
        pthread_kill(target->os, SIGURG);
    }
    t_self->waiting_send = p;
    t_self->waiting_target = target;
    t_leave();
    int64_t ans = t_wait_at(T_THROW_WAIT);
    pthread_mutex_unlock(&t_lock);
    return ans;
}
#else
static int64_t t_get_mask(const int64_t *argv) { (void)argv; return 0; }
static int64_t t_set_mask(const int64_t *argv) { (void)argv; return 0; }
static int64_t t_raise_pending(const int64_t *argv) { (void)argv; return 0; }
static int64_t t_hold_delta(const int64_t *argv) { (void)argv; return 0; }
static int64_t t_get_exc_async(const int64_t *argv) { (void)argv; return 0; }
static int64_t t_set_exc_async(const int64_t *argv) { (void)argv; return 0; }
static int64_t t_throw_to(const int64_t *argv) { (void)argv; return 0; }
#endif
