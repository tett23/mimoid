/* The C side of the FFI of mimoid-hs (ADR 0184): errno, the memory that is not a Haskell byte
   array, finalizers, and the checks around calls. */
#include <errno.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _WIN32
#define MIMOID_THREAD __declspec(thread)
#else
#define MIMOID_THREAD __thread
#endif

extern int64_t __mimoid_last_error(void);

/* ---- calls --------------------------------------------------------------- */

/* errno as the last C function left it on this thread. */
static MIMOID_THREAD int saved_errno;
/* How many calls from Haskell to C are running on this thread. */
static MIMOID_THREAD int call_depth;
/* The same for all threads: a thread that is not in a call must not enter Haskell while
   another one is. */
static int calls_running;

int mimoid_ffi_enter(void) {
    __atomic_add_fetch(&calls_running, 1, __ATOMIC_SEQ_CST);
    call_depth++;
    errno = saved_errno;
    return call_depth;
}

void mimoid_ffi_leave(int depth) {
    saved_errno = errno;
    call_depth = depth - 1;
    __atomic_sub_fetch(&calls_running, 1, __ATOMIC_SEQ_CST);
}

int mimoid_ffi_get_errno(void) { return saved_errno; }

void mimoid_ffi_set_errno(int e) { saved_errno = e; }

void mimoid_ffi_export_enter(void) {
    if (call_depth == 0 && __atomic_load_n(&calls_running, __ATOMIC_SEQ_CST) != 0) {
        fprintf(stderr, "mimoid: a foreign export was called from another thread than the one "
                        "that runs Haskell (ADR 0184)\n");
        fflush(stderr);
        _Exit(70);
    }
}

static void stop(int64_t code, const char *what) {
    fflush(stdout);
    fprintf(stderr, "mimoid: runtime error %lld%s\n", (long long)code, what);
    fflush(stderr);
    exit(70);
}

/* An uncaught exception in an exported function. */
void mimoid_ffi_uncaught(void) { stop(9, ": uncaught exception"); }

/* Any other error in an exported function. */
void mimoid_ffi_export_leave(void) {
    int64_t e = __mimoid_last_error();
    if (e != 0) stop(e, " in a foreign export");
}

/* ---- memory -------------------------------------------------------------- */

int64_t mimoid_ffi_address(const void *p) { return (int64_t)(uintptr_t)p; }

int64_t mimoid_ffi_load(const void *p, int64_t size) {
    switch (size) {
    case 1: return *(const uint8_t *)p;
    case 2: { uint16_t v; memcpy(&v, p, 2); return v; }
    case 4: { uint32_t v; memcpy(&v, p, 4); return v; }
    default: { int64_t v; memcpy(&v, p, 8); return v; }
    }
}

void mimoid_ffi_store(void *p, int64_t size, int64_t x) {
    switch (size) {
    case 1: *(uint8_t *)p = (uint8_t)x; break;
    case 2: { uint16_t v = (uint16_t)x; memcpy(p, &v, 2); break; }
    case 4: { uint32_t v = (uint32_t)x; memcpy(p, &v, 4); break; }
    default: memcpy(p, &x, 8); break;
    }
}

double mimoid_ffi_load_double(const void *p) { double d; memcpy(&d, p, 8); return d; }
void mimoid_ffi_store_double(void *p, double d) { memcpy(p, &d, 8); }
float mimoid_ffi_load_float(const void *p) { float f; memcpy(&f, p, 4); return f; }
void mimoid_ffi_store_float(void *p, float f) { memcpy(p, &f, 4); }

void mimoid_ffi_copy(void *dst, const void *src, int64_t n) { memmove(dst, src, (size_t)n); }

void *mimoid_ffi_malloc(int64_t n) { return malloc(n > 0 ? (size_t)n : 1); }
void *mimoid_ffi_calloc(int64_t n) { return calloc(n > 0 ? (size_t)n : 1, 1); }
void *mimoid_ffi_realloc(void *p, int64_t n) { return realloc(p, n > 0 ? (size_t)n : 1); }
void mimoid_ffi_free(void *p) { free(p); }
void *mimoid_ffi_free_function(void) { return (void *)&free; }

/* Called after an action that had the address: its argument is alive until then. */
void mimoid_ffi_touch(const void *p) { (void)p; }

/* ---- stable pointers ------------------------------------------------------ */

extern void __mimoid_dup(int64_t value);
extern void __mimoid_drop(int64_t value);

typedef struct {
    int64_t value;
} Stable;

void *mimoid_ffi_stable_new(int64_t value) {
    Stable *s = malloc(sizeof *s);
    if (!s) abort();
    __mimoid_dup(value);
    s->value = value;
    return s;
}

int64_t mimoid_ffi_stable_get(const void *p) {
    int64_t value = ((const Stable *)p)->value;
    __mimoid_dup(value);
    return value;
}

void mimoid_ffi_stable_free(void *p) {
    __mimoid_drop(((Stable *)p)->value);
    free(p);
}

/* ---- finalizers ----------------------------------------------------------- */

typedef struct Finalizer {
    void (*run)(void *);
    void *arg;
    struct Finalizer *next;
    struct Finalizer *prev;
} Finalizer;

/* The finalizers that have not run, the newest first. */
static Finalizer *finalizers;

static void run_finalizer(Finalizer *f) {
    if (f->prev) f->prev->next = f->next; else finalizers = f->next;
    if (f->next) f->next->prev = f->prev;
    void (*run)(void *) = f->run;
    void *arg = f->arg;
    free(f);
    int depth = mimoid_ffi_enter();
    run(arg);
    mimoid_ffi_leave(depth);
}

static void run_all_finalizers(void) {
    while (finalizers) run_finalizer(finalizers);
}

/* Registers `run(arg)` for the end of the program, and returns a handle to run it before. */
int64_t mimoid_ffi_add_finalizer(void *run, void *arg) {
    static int registered;
    Finalizer *f = malloc(sizeof *f);
    if (!f) abort();
    if (!registered) {
        registered = 1;
        atexit(run_all_finalizers);
    }
    f->run = (void (*)(void *))run;
    f->arg = arg;
    f->next = finalizers;
    f->prev = NULL;
    if (finalizers) finalizers->prev = f;
    finalizers = f;
    return (int64_t)(uintptr_t)f;
}

/* Runs a finalizer now, unless it has run. */
void mimoid_ffi_run_finalizer(int64_t handle) {
    for (Finalizer *f = finalizers; f; f = f->next) {
        if ((int64_t)(uintptr_t)f == handle) {
            run_finalizer(f);
            return;
        }
    }
}
