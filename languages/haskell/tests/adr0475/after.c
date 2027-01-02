/* Goes after shim.c (ADR 0475): the harness. It knows no rule of the model. It reads the states and
   the actions of a path from a file, makes the choices of the path on the real threads.c and
   Conc.hs, and compares. Or it writes a log of what happens, for TLC to compare. */
#undef pthread_mutex_lock
#undef pthread_mutex_unlock
#undef pthread_cond_wait
#undef pthread_cond_timedwait
#undef nanosleep
#undef __mimoid_set_safepoint
#undef main

#define N 16
#define R_CYCLE 70        /* the exit code of a value that needs itself */
#define R_UNKNOWN 1000000 /* as in HaskellThreadsTrace.tla */
#define R_LOG_LINES 20000 /* a program that goes around writes more */
#define R_LOG_TOO_LONG 98
#define R_DIFFERS 99

/* Where a step is complete: `done_at` in a path. tests/adr0475/paths.rs writes the same numbers. */
enum {
    AT_QUERY,      /* its thread asks for the next operation */
    AT_TURN,       /* a thread gets the turn */
    AT_TOKEN,      /* its thread leaves t_park with the turn that it had */
    AT_REGISTERED, /* its thread is in the MVar, and has not looked at the result yet */
    AT_UNPARK,     /* its thread has unparked another one, and unparks more */
    AT_IDLE,       /* no thread has the turn */
    AT_EXIT
};

/* The places in the order of `enum t_place`, and then those of the model alone. */
static const char *r_place_name[] = {
    "run", "queue", "system", "park", "thunk", "handle", "delay", "throw", "?", "done"
};
enum { P_RUN = 0, P_QUEUE = 1, P_SYSTEM = 2, P_DONE = 9 };

struct state { int now, nq, q[N], place[N], answer[N], token[N], full[N], top[N], result[N]; };
/* `op` is what the thread does when it asks (see Drive.hs), or -1 when it does not ask. */
struct step { char act[16]; int t, op, done_at; struct state after; };
/* Where the replay of a path is: `pos` steps are complete, and the next one runs if `going`. */
struct shared { int pos, going, ok, missed; char msg[1500]; };

static enum { R_OFF, R_REPLAY, R_WRITE_LOG } r_mode;
static struct shared *r_sh;
static struct step *r_steps; /* r_steps[0] holds the initial state */
static int r_n, r_ms, r_ks, r_nsteps;
static int r_ready, r_release;
static __thread int r_full_now[N]; /* what this thread has just seen in the MVars */
static pthread_mutex_t r_m = PTHREAD_MUTEX_INITIALIZER; /* taken after t_lock */
static pthread_cond_t r_c = PTHREAD_COND_INITIALIZER;
static __thread int r_returning, r_alone;
/* For SwitchSeen: whether the operation has let go of the turn once, so that it has to wait, and at
   which safepoint from there the turn goes away. tryReadMVar is not seen from here, so the
   safepoint of a read can come before its first look as well, which changes nothing. */
static __thread int r_tried;
static int r_at;

static void r_fail(const char *f, ...) {
    va_list a;
    va_start(a, f);
    struct step *s = &r_steps[r_sh->pos + r_sh->going];
    int n = snprintf(r_sh->msg, 300, "step %d/%d %s(%d)%s: ", r_sh->pos + r_sh->going, r_nsteps,
        s->act, s->t, r_sh->going ? "" : " done");
    vsnprintf(r_sh->msg + n, 1000, f, a);
    _exit(R_DIFFERS);
}
/* The operation had too few safepoints. The path starts again, with an earlier one. */
static void r_not_missed(void) {
    if (!r_sh->going || strcmp(r_steps[r_sh->pos + 1].act, "SwitchSeen")) return;
    if (r_at == 1) r_fail("no safepoint comes");
    r_sh->missed = 1;
    _exit(R_DIFFERS);
}

/* A thread in threadDelay has a place of its own in threads.c, and is in the system in the model. */
static int r_place(const struct thread *t) {
    return t == t_now ? P_RUN : t->place == T_DELAY ? P_SYSTEM : (int)t->place;
}

/* The state of threads.c. The caller has t_lock. */
static void r_get(struct state *s) {
    memset(s, 0, sizeof *s);
    s->now = t_now ? (int)t_now->number : 0;
    for (struct thread *t = t_first; t && s->nq < N; t = t->next_queued) s->q[s->nq++] = (int)t->number;
    for (int i = 0; i < N; i++) s->place[i] = P_DONE;
    for (struct thread *t = t_all; t; t = t->next) {
        if (t->number >= N) continue;
        int i = (int)t->number;
        s->place[i] = r_place(t);
        s->answer[i] = (int)t->answer;
        s->token[i] = t->token;
    }
}

static void r_show(char *b, size_t z, const struct state *s) {
    int n = snprintf(b, z, "now=%d queue=", s->now);
    for (int i = 0; i < s->nq; i++) n += snprintf(b + n, z - n, "%d", s->q[i]);
    for (int i = 1; i <= r_n; i++) {
        n += snprintf(b + n, z - n, " %d:%s/%d/%d", i, r_place_name[s->place[i]], s->answer[i], s->token[i]);
    }
}

/* Compares threads.c with the model. `stop` is the thread whose wait just ended, or 0. */
static void r_compare(const char *where, int stop) {
    struct state g, *w = &r_steps[r_sh->pos].after;
    r_get(&g);
    /* The only thread keeps the turn in a call of the system. The model lets go of it. */
    int alone = w->now == 0 && t_count == 1 && g.now && w->place[g.now] == P_SYSTEM;
    if (alone) {
        g.place[g.now] = P_SYSTEM;
        g.now = 0;
    }
    int bad = g.now != w->now || g.nq != w->nq, in_system = 0;
    for (int i = 0; i < w->nq && !bad; i++) bad = g.q[i] != w->q[i];
    for (int i = 1; i <= r_n; i++) {
        if (g.place[i] != w->place[i]) bad = 1;
        if (w->place[i] != P_DONE && g.token[i] != w->token[i]) bad = 1;
        if ((w->place[i] == P_QUEUE || i == stop) && g.answer[i] != w->answer[i]) bad = 1;
        in_system += g.place[i] == P_SYSTEM;
    }
    if (in_system - alone != t_in_system + t_delays) bad = 1;
    if (!bad) return;
    char a[400], b[400];
    r_show(a, sizeof a, &g);
    r_show(b, sizeof b, w);
    r_fail("%s: code %s in_system=%d; model %s", where, a, (int)(t_in_system + t_delays), b);
}

/* The step after those that are complete. After the last one comes the step "end". */
static struct step *r_next_step(void) { return &r_steps[r_sh->pos + 1]; }
static int r_is(const struct step *s, const char *act) { return strcmp(s->act, act) == 0; }
/* Whether a step of `t` runs that is complete here. */
static int r_completes(int at, int t) {
    struct step *s = r_next_step();
    return r_sh->going && s->done_at == at && s->t == t;
}
static void r_end_if_last(void) {
    if (r_sh->pos < r_nsteps) return;
    r_sh->ok = 1;
    _exit(0);
}
/* The step that runs is complete. The caller has both locks. */
static void r_finish(const char *where, int stop) {
    r_sh->pos++;
    r_sh->going = 0;
    r_compare(where, stop);
    r_end_if_last();
}

/* Does the returns from the system that come next. The caller has r_m and not t_lock. */
static void r_returns(void) {
    while (!r_sh->going && r_is(r_next_step(), "SystemReturns")) {
        int want = r_sh->pos + 1;
        r_sh->going = 1;
        r_release = r_next_step()->t;
        pthread_cond_broadcast(&r_c);
        while (r_sh->pos < want) pthread_cond_wait(&r_c, &r_m);
    }
}
/* `t` goes on without a question. The caller has r_m and not t_lock. */
static void r_go_on(int t) {
    if (r_sh->going) return;
    r_returns();
    struct step *s = r_next_step();
    if (s->op >= 0) return;
    if (s->t != t) r_fail("thread %d goes on, the model does %s(%d)", t, s->act, s->t);
    r_sh->going = 1;
}

/* No thread has the turn. The caller has t_lock. */
static void r_idle(void) {
    pthread_mutex_lock(&r_m);
    if (r_sh->going && r_next_step()->done_at == AT_IDLE) {
        r_finish("idle", 0);
        struct step *s = r_next_step();
        if (!r_is(s, "SystemReturns")) r_fail("no thread has the turn");
        r_sh->going = 1;
        r_release = s->t;
        pthread_cond_broadcast(&r_c);
    }
    pthread_mutex_unlock(&r_m);
}

/* This thread has the turn after a function that can give it away. */
static void r_turn(void) {
    int t = (int)t_self->number;
    pthread_mutex_lock(&t_lock);
    pthread_mutex_lock(&r_m);
    struct step *s = r_next_step();
    if (r_completes(AT_TOKEN, t)) r_finish("token", 0);
    else if (r_sh->going && s->done_at == AT_TURN && (s->t != t || s->after.now == t)) {
        /* The only thread gets no answer. */
        int alone = r_alone || (t_count == 1 && r_is(s, "Yield"));
        r_alone = 0;
        r_finish("turn", alone ? 0 : t);
        pthread_cond_broadcast(&r_c);
    } else if (r_sh->going && s->t != t) r_fail("thread %d has the turn", t);
    pthread_mutex_unlock(&t_lock);
    r_go_on(t);
    pthread_mutex_unlock(&r_m);
}

static void r_complete_here(int at, const char *where) {
    int t = (int)t_self->number;
    pthread_mutex_lock(&t_lock);
    pthread_mutex_lock(&r_m);
    int completes = r_completes(at, t);
    if (completes) r_finish(where, 0);
    pthread_mutex_unlock(&t_lock);
    if (completes) r_go_on(t);
    pthread_mutex_unlock(&r_m);
}

static int64_t rt_safepoint(void);
/* Before t_park: the thread has looked, and there is no result. */
static void r_parks(void) {
    int t = (int)t_self->number;
    r_not_missed();
    r_complete_here(AT_REGISTERED, "registered");
    /* A safepoint here is not in every build. The turn can go away here all the same. */
    if (r_sh->going && r_is(r_next_step(), "SwitchParks")) rt_safepoint();
    pthread_mutex_lock(&r_m);
    struct step *s = r_next_step();
    if (!r_sh->going || s->t != t || !(r_is(s, "Await") || r_is(s, "Park"))) {
        r_fail("thread %d parks, the model does %s(%d)", t, s->act, s->t);
    }
    pthread_mutex_unlock(&r_m);
}

static int64_t (*r_real_safepoint)(void);
extern void __mimoid_set_safepoint(int64_t (*fn)(void));
static void r_request(void) {
    if (t_safepoint_base) __atomic_store_n(&t_safepoint_base[SP_REQUEST], 1, __ATOMIC_RELEASE);
}
/* A replay asks for the turn all the time, so each safepoint comes here. The path tells which one
   gives it. */
static int64_t r_safepoint(void) {
    if (r_mode != R_REPLAY) return r_real_safepoint();
    if (!r_ready || t_safepoint_base[SP_HOLD] != 0) return 0;
    /* A thread that waits in an MVar has a mask, until it has the result. */
    int waits = t_safepoint_base[SP_MASK] != 0;
    if (waits) {
        r_not_missed();
        r_complete_here(AT_REGISTERED, "registered");
    }
    struct step *s = r_next_step();
    if (!r_sh->going || s->t != (int)t_self->number) return 0;
    if (r_is(s, "SwitchSeen")) {
        if (!r_tried && s->op % 16 != 5) return 0;
        static __thread int pos, seen;
        if (pos != r_sh->pos + 1) seen = 0;
        pos = r_sh->pos + 1;
        if (++seen < r_at) return 0;
    } else if (!r_is(s, "SwitchBetween") || (!waits && s->op < 0)) return 0;
    return r_real_safepoint();
}
void r_set_safepoint(int64_t (*fn)(void)) {
    r_real_safepoint = fn;
    __mimoid_set_safepoint(r_safepoint);
    if (r_mode == R_REPLAY) r_request();
}

/* The log: one line for each time that a thread lets go of the lock, and one before it waits. */
static FILE *r_log;
static int r_every;        /* ask for the turn each time that the lock was free so often, or never */
static volatile int r_gap; /* 1: a delay ends only after the first t_unpark has ended; 2: it has */
static __thread int r_waits;
static __thread const char *r_function;
static void r_log_state(const char *event, const char *function) {
    static int lines;
    if (++lines > R_LOG_LINES) {
        fflush(r_log);
        _exit(R_LOG_TOO_LONG);
    }
    fprintf(r_log, "%s %s %d %d ", event, function, (int)t_self->number, t_now ? (int)t_now->number : 0);
    for (struct thread *t = t_first; t; t = t->next_queued) fprintf(r_log, "%d,", (int)t->number);
    fprintf(r_log, " ");
    for (struct thread *t = t_all; t; t = t->next) {
        fprintf(r_log, "%d:%s:%d:%d,", (int)t->number, r_place_name[r_place(t)], t->token, (int)t->answer);
    }
    fprintf(r_log, "\n");
}

static int r_lock(pthread_mutex_t *l, const char *function) {
    r_function = function;
    if (r_mode == R_REPLAY && r_ready) {
        if (!strcmp(function, "t_park")) r_parks();
        if (!strcmp(function, "t_hold_delta")) r_tried = 1;
        /* It has just answered the request. */
        if (!strcmp(function, "rt_safepoint")) r_request();
    }
    return pthread_mutex_lock(l);
}
static int r_unlock(pthread_mutex_t *l, const char *function) {
    if (!r_ready || r_mode == R_OFF) return pthread_mutex_unlock(l);
    if (r_mode == R_WRITE_LOG) {
        r_log_state("U", function);
        r_waits = 0;
        static int count;
        if (r_every && ++count % r_every == 0) r_request();
        pthread_mutex_unlock(l);
        if (r_gap == 1 && !strcmp(function, "t_unpark")) {
            r_gap = 2;
            usleep(5000);
        }
        return 0;
    }
    int has = t_now == t_self;
    if (t_now == NULL) r_idle();
    pthread_mutex_unlock(l);
    r_returning = 0;
    if (!strcmp(function, "t_unpark")) r_complete_here(AT_UNPARK, "unpark");
    static const char *gives[] = {
        "t_leave_system", "t_wait_for_thunk", "t_run", "t_park", "t_yield", "t_delay", "rt_safepoint"
    };
    for (size_t i = 0; has && i < sizeof gives / sizeof *gives; i++) {
        if (!strcmp(function, gives[i])) {
            r_turn();
            break;
        }
    }
    return 0;
}

/* This thread waits next. The caller has t_lock. */
static void r_waits_now(void) {
    if (!r_ready) return;
    if (r_mode == R_WRITE_LOG && !r_waits) {
        r_waits = 1;
        r_log_state("W", r_function);
        /* Another thread can change them now. */
        for (int m = 0; m < N; m++) r_full_now[m] = R_UNKNOWN;
    }
    if (r_mode != R_REPLAY) return;
    if (r_returning) {
        r_returning = 0;
        pthread_mutex_lock(&r_m);
        struct step *s = r_next_step();
        if (!r_sh->going || !r_is(s, "SystemReturns") || s->t != (int)t_self->number) {
            r_fail("thread %d returns", (int)t_self->number);
        }
        r_finish("return", 0);
        pthread_cond_broadcast(&r_c);
        pthread_mutex_unlock(&r_m);
    } else if (t_now == NULL) r_idle();
}
static int r_wait(pthread_cond_t *c, pthread_mutex_t *l) {
    r_waits_now();
    return pthread_cond_wait(c, l);
}
/* The path says when a call of the system ends. */
static void r_wait_for_return(void) {
    int t = (int)t_self->number;
    pthread_mutex_lock(&r_m);
    while (r_release != t) pthread_cond_wait(&r_c, &r_m);
    r_release = 0;
    r_returning = 1;
    pthread_mutex_unlock(&r_m);
}
static int r_timed_wait(pthread_cond_t *c, pthread_mutex_t *l, const struct timespec *until) {
    r_waits_now();
    int delays = t_self->place == T_DELAY;
    /* A wait for the turn never asks for it in a replay: the harness does. */
    if (r_mode == R_REPLAY && !delays) return pthread_cond_wait(c, l);
    if (r_mode == R_REPLAY || (r_gap && delays)) {
        pthread_mutex_unlock(l);
        if (r_mode == R_REPLAY) r_wait_for_return();
        else while (r_gap != 2) usleep(100);
        pthread_mutex_lock(l);
        r_waits = 0;
        return ETIMEDOUT;
    }
    int rc = pthread_cond_timedwait(c, l, until);
    if (delays) r_waits = 0;
    return rc;
}
static int r_sleep(const struct timespec *a, struct timespec *b) {
    if (r_mode != R_REPLAY) return nanosleep(a, b);
    pthread_mutex_lock(&t_lock);
    r_alone = t_now == t_self;
    if (r_alone) r_idle();
    pthread_mutex_unlock(&t_lock);
    r_wait_for_return();
    return 0;
}

static int r_env(const char *name) {
    const char *v = getenv(name);
    return v ? atoi(v) : 0;
}

/* What the thread does next in the log mode: as R_SCRIPT says, or at random. R_SCRIPT has the
   kinds of the operations of each thread, as in "14,5,3,2". */
static int r_choose(int t, int k, int max) {
    static __thread unsigned seed;
    static __thread int started, left;
    if (!started) {
        started = 1;
        left = max;
        seed = (unsigned)r_env("R_SEED") * 7919u + (unsigned)t * 104729u;
        rand_r(&seed);
    }
    int kind = rand_r(&seed) % 20, m = 1 + rand_r(&seed) % r_ms, th = 1 + rand_r(&seed) % r_ks;
    /* What the value of a put was in the model: its thread, and the operations that were left. */
    int value = 256 * (t * 16 + left);
    const char *script = getenv("R_SCRIPT");
    if (script) {
        for (int i = 1; i < t; i++) script = strchr(script, ',') + 1;
        char c = script[max - left];
        if (c < '1' || c > '9') return 0;
        left--;
        kind = c - '0';
        return kind + (kind > 2 ? 16 : 0) + (kind == 4 ? value : 0);
    }
    if (left == 0 || (kind == 0 && (t != 1 || k))) return 0;
    left--;
    return kind < 3 ? 1 : kind < 6 ? 2 : kind < 10 ? 3 + 16 * m : kind < 14 ? 4 + 16 * m + value
        : kind < 15 ? 5 + 16 * m : 6 + 16 * th;
}

/* Drive.hs calls these three. */
int64_t r_size(int64_t i) { return i == 0 ? r_n : i == 1 ? r_ms : r_ks; }
int64_t r_full(int64_t m, int64_t v) {
    r_full_now[m] = (int)v;
    return 0;
}
/* `k` is the innermost thunk of this thread, and `result` is that of its last operation. */
int64_t r_next(int64_t k, int64_t result) {
    int t = (int)t_self->number;
    if (r_mode == R_OFF) return 0;
    if (r_mode == R_WRITE_LOG) {
        pthread_mutex_lock(&t_lock);
        r_ready = 1;
        fprintf(r_log, "R r %d %d %d", t, (int)k, (int)result);
        for (int m = 1; m <= r_ms; m++) fprintf(r_log, " %d", r_full_now[m]);
        int op = r_choose(t, (int)k, r_env("R_OPS"));
        fprintf(r_log, "\nQ q %d %d %d\n", t, op % 16, op / 16 % 16);
        pthread_mutex_unlock(&t_lock);
        return op;
    }
    if (!r_ready && t != 1) r_fail("starts in thread %d", t);
    r_ready = 1;
    pthread_mutex_lock(&t_lock);
    pthread_mutex_lock(&r_m);
    r_not_missed();
    if (r_sh->going && !r_completes(AT_QUERY, t)) {
        r_fail("thread %d has finished the operation (result %d)", t, (int)result);
    }
    struct state *w = &r_steps[r_sh->pos + r_sh->going].after;
    if (w->now != t) r_fail("thread %d asks", t);
    if (w->top[t] != k) r_fail("thread %d evaluates %d, in the model %d", t, (int)k, w->top[t]);
    if (w->result[t] != result) r_fail("thread %d got %d, in the model %d", t, (int)result, w->result[t]);
    for (int m = 1; m <= r_ms; m++) {
        if (w->full[m] != r_full_now[m]) r_fail("MVar %d has %d, in the model %d", m, r_full_now[m], w->full[m]);
    }
    if (r_sh->going) r_finish("question", 0);
    pthread_mutex_unlock(&t_lock);
    r_returns();
    struct step *s = r_next_step();
    if (s->t != t || s->op < 0) r_fail("thread %d asks, the model does %s(%d)", t, s->act, s->t);
    r_sh->going = 1;
    r_tried = 0;
    pthread_mutex_unlock(&r_m);
    return s->op;
}

static const char *r_text; /* the rest of the file of the paths */
static int r_int(void) {
    char *end;
    long v = strtol(r_text, &end, 10);
    if (end == r_text) {
        fprintf(stderr, "the file of the paths is too short\n");
        exit(3);
    }
    r_text = end;
    return (int)v;
}
static void r_ints(int *a, int n) { for (int i = 0; i < n; i++) a[i] = r_int(); }
static void r_word(char *to, size_t size) {
    while (*r_text == ' ' || *r_text == '\n') r_text++;
    size_t n = strcspn(r_text, " \n");
    snprintf(to, size, "%.*s", (int)n, r_text);
    r_text += n;
}
static void r_state(struct state *s) {
    s->now = r_int();
    s->nq = r_int();
    r_ints(s->q, s->nq);
    r_ints(s->place + 1, r_n);
    r_ints(s->answer + 1, r_n);
    r_ints(s->token + 1, r_n);
    r_ints(s->top + 1, r_n);
    r_ints(s->result + 1, r_n);
    r_ints(s->full + 1, r_ms);
}

/* Whether the program ended by itself as the last step of the path says. */
static int r_ended_well(int status) {
    struct step *s = r_next_step();
    if (r_sh->msg[0] || !r_sh->going || s->done_at != AT_EXIT || r_sh->pos + 1 != r_nsteps) return 0;
    return WIFEXITED(status) && WEXITSTATUS(status) == (r_is(s, "Ends") ? 0 : R_CYCLE);
}

static int r_replay(char **argv, int first, int by) {
    int f = open(argv[1], O_RDONLY);
    struct stat info;
    if (f < 0 || fstat(f, &info) != 0 || info.st_size == 0) return 3;
    size_t size = (size_t)info.st_size;
    /* Not read: to fork is slow for a program with much memory of its own. */
    const char *text = mmap(NULL, size, PROT_READ, MAP_PRIVATE, f, 0);
    if (text == MAP_FAILED || text[size - 1] != 0) return 3;
    close(f);
    r_text = text;
    int paths = r_int(), done = 0, bad = 0, steps = 0;
    r_n = r_int();
    r_ms = r_int();
    r_ks = r_int();
    int seconds = getenv("R_SECONDS") ? r_env("R_SECONDS") : 4;
    r_sh = mmap(NULL, sizeof *r_sh, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANON, -1, 0);
    for (int p = 0; p < paths; p++) {
        r_nsteps = r_int();
        r_steps = calloc((size_t)r_nsteps + 2, sizeof *r_steps);
        strcpy(r_steps[0].act, "Init");
        strcpy(r_steps[r_nsteps + 1].act, "end");
        r_state(&r_steps[0].after);
        for (int i = 1; i <= r_nsteps; i++) {
            struct step *s = &r_steps[i];
            r_word(s->act, sizeof s->act);
            s->t = r_int();
            s->op = r_int();
            s->done_at = r_int();
            r_state(&s->after);
        }
        if (p % by == first) {
            int st, ok;
            r_at = 1 + p % 16;
        again:
            memset(r_sh, 0, sizeof *r_sh);
            pid_t pid = fork();
            if (pid == 0) {
                r_mode = R_REPLAY;
                alarm((unsigned)seconds);
                freopen("/dev/null", "w", stderr);
                exit(shim_main(1, argv));
            }
            waitpid(pid, &st, 0);
            if (r_sh->missed) {
                r_at /= 2;
                goto again;
            }
            ok = r_sh->ok || r_ended_well(st);
            struct step *s = r_next_step();
            if (!ok && !r_sh->msg[0]) {
                int signal = WIFSIGNALED(st) ? WTERMSIG(st) : 0;
                snprintf(r_sh->msg, 200, "step %d/%d %s(%d): %s %d", r_sh->pos + r_sh->going, r_nsteps,
                    s->act, s->t, signal == SIGALRM ? "the path does not end, seconds"
                    : signal ? "signal" : "the program ended with",
                    signal == SIGALRM ? seconds : signal ? signal : WEXITSTATUS(st));
            }
            done++;
            steps += r_sh->pos + (ok && !r_sh->ok);
            if (!ok && bad++ < 3) printf("path %d: %s\n", p, r_sh->msg);
            fflush(stdout);
        }
        free(r_steps);
        if (bad && getenv("R_FIRST")) break;
    }
    printf("paths %d, steps %d, bad %d\n", done, steps, bad);
    return bad != 0;
}

/* <paths> [first step]: replays every path, or those with a number first, first + step and so on.
   Without an argument, the program runs once and writes the file of R_LOG. */
int main(int argc, char **argv) {
    if (argc > 1) return r_replay(argv, argc > 3 ? atoi(argv[2]) : 0, argc > 3 ? atoi(argv[3]) : 1);
    r_log = fopen(getenv("R_LOG"), "w");
    if (r_log == NULL) return 3;
    setvbuf(r_log, NULL, _IOLBF, 0);
    r_mode = R_WRITE_LOG;
    r_n = r_env("R_THREADS");
    r_ms = r_env("R_MVARS");
    r_ks = r_env("R_THUNKS");
    r_every = r_env("R_EVERY");
    r_gap = r_env("R_GAP");
    /* A program without Drive.hs asks nothing. */
    r_ready = r_n == 0;
    alarm(15);
    return shim_main(argc, argv);
}
