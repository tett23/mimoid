/* Checks of the span allocator (ADR 0222). The test defines MODE as the function to run. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
#ifdef __APPLE__
#include <dlfcn.h>
#include <libproc.h>
#include <mach/mach.h>
#endif

typedef int64_t i64;
extern void *__mimoid_alloc(i64);
extern void *__mimoid_alloc_uninit(i64);
extern void __mimoid_drop(void *);
extern i64 __mimoid_heap_in_use(void);
extern void __mimoid_reset_heap(void);
extern i64 __mimoid_last_error(void);
extern void __mimoid_release_run_stack(void);
extern i64 run_id(i64);

#define TAG_STRING 0x53545200
#define SMALL_SPAN 65536
#define LARGE_SPAN 1048576

#define CHECK(c, ...)                                                                              \
    do {                                                                                           \
        if (!(c)) {                                                                                \
            printf("line %d: %s: ", __LINE__, #c);                                                 \
            printf(__VA_ARGS__);                                                                   \
            puts("");                                                                              \
            exit(1);                                                                               \
        }                                                                                          \
    } while (0)

/* On macOS the library calls `mmap` and `munmap` of the C library, so they can be counted here.
   On Linux it makes the system calls itself. */
#ifdef __APPLE__
#define COUNTED 1
static volatile long maps, unmaps;
void *mmap(void *a, size_t n, int p, int f, int d, off_t o) {
    static void *(*real)(void *, size_t, int, int, int, off_t);
    if (!real) real = dlsym(RTLD_NEXT, "mmap");
    __sync_fetch_and_add(&maps, 1);
    return real(a, n, p, f, d, o);
}
int munmap(void *a, size_t n) {
    static int (*real)(void *, size_t);
    if (!real) real = dlsym(RTLD_NEXT, "munmap");
    __sync_fetch_and_add(&unmaps, 1);
    return real(a, n);
}
#else
#define COUNTED 0
static long maps, unmaps;
#endif

/* The memory of the process in MB. */
static double footprint(void) {
#ifdef __APPLE__
    task_vm_info_data_t t;
    mach_msg_type_number_t c = TASK_VM_INFO_COUNT;
    task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&t, &c);
    return t.phys_footprint / 1048576.0;
#else
    long pages = 0, resident = 0;
    FILE *f = fopen("/proc/self/statm", "r");
    if (f) {
        if (fscanf(f, "%ld %ld", &pages, &resident) != 2) resident = 0;
        fclose(f);
    }
    return resident * 4096.0 / 1048576.0;
#endif
}

/* The anonymous memory that is mapped for writing, in bytes. Linux only. */
static i64 mapped(void) {
    i64 sum = 0;
#ifdef __linux__
    char line[512];
    FILE *f = fopen("/proc/self/maps", "r");
    while (f && fgets(line, sizeof line, f)) {
        unsigned long from, to, inode;
        char mode[8];
        if (sscanf(line, "%lx-%lx %7s %*s %*s %lu", &from, &to, mode, &inode) == 4 && inode == 0 &&
            mode[1] == 'w' && !strchr(line, '['))
            sum += (i64)(to - from);
    }
    if (f) fclose(f);
#endif
    return sum;
}

static void own(void *p) {
    ((int *)p)[0] = 1;
    ((int *)p)[1] = TAG_STRING;
    ((i64 *)p)[1] = 0;
}

static void *make(i64 n) {
    void *p = __mimoid_alloc(n);
    if (p) own(p);
    return p;
}

static uint64_t next_random(uint64_t *s) {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    return *s;
}

static void check_zero(const char *p, i64 n) {
    for (i64 i = 0; i < n; i++) CHECK(p[i] == 0, "size %lld offset %lld", (long long)n, (long long)i);
}

static void test_sizes(void) {
    static const i64 want[][2] = {{16, 16},       {256, 256},     {257, 320},     {320, 320},
                                  {321, 384},     {512, 512},     {513, 640},     {4096, 4096},
                                  {4097, 5120},   {65535, 65536}, {65536, 65536}, {65537, 69632}};
    void *v[12];
    for (int i = 0; i < 12; i++) {
        i64 before = __mimoid_heap_in_use();
        v[i] = make(want[i][0]);
        i64 grown = __mimoid_heap_in_use() - before;
        CHECK(grown == want[i][1], "size %lld uses %lld", (long long)want[i][0], (long long)grown);
        CHECK(((uintptr_t)v[i] & (want[i][0] > 256 ? 15 : 7)) == 0, "address %p", v[i]);
    }
    for (int i = 0; i < 12; i++) __mimoid_drop(v[i]);
    CHECK(__mimoid_heap_in_use() == 0, "use %lld", (long long)__mimoid_heap_in_use());
}

static void test_zeroed(void) {
    void *v[400];
    for (int i = 0; i < 400; i++) {
        v[i] = __mimoid_alloc(300);
        memset(v[i], 255, 300);
        own(v[i]);
    }
    for (int i = 0; i < 400; i++) __mimoid_drop(v[i]);
    /* The empty spans now serve another class. */
    for (int i = 0; i < 60; i++) {
        v[i] = __mimoid_alloc(4096);
        check_zero(v[i], 4096);
    }
    for (int i = 0; i < 60; i++) {
        own(v[i]);
        __mimoid_drop(v[i]);
    }
    for (int n = 257; n <= 320; n++) {
        char *p = __mimoid_alloc(300);
        memset(p, 255, 300);
        own(p);
        __mimoid_drop(p);
        p = __mimoid_alloc(n);
        check_zero(p, n);
        own(p);
        __mimoid_drop(p);
    }
    CHECK(__mimoid_heap_in_use() == 0, "use %lld", (long long)__mimoid_heap_in_use());
}

static void mix(uint64_t seed, int steps, int live) {
    unsigned char **v = calloc(live, sizeof *v);
    i64 *size = calloc(live, sizeof *size);
    unsigned char *fill = calloc(live, 1);
    for (int s = 0; s < steps + live; s++) {
        int i = s < steps ? (int)(next_random(&seed) % live) : s - steps;
        if (v[i]) {
            i64 step = size[i] > 4000 ? 61 : 1;
            for (i64 j = 16; j < size[i]; j += step)
                CHECK(v[i][j] == fill[i], "size %lld offset %lld", (long long)size[i], (long long)j);
            CHECK(size[i] == 16 || v[i][size[i] - 1] == fill[i], "end of %lld", (long long)size[i]);
            __mimoid_drop(v[i]);
            v[i] = 0;
        } else if (s < steps) {
            uint64_t kind = next_random(&seed) % 8;
            i64 n = 16 + (i64)(next_random(&seed) % (kind == 0 ? 99985 : kind < 5 ? 3000 : 300));
            v[i] = __mimoid_alloc(n);
            CHECK(((uintptr_t)v[i] & (n > 256 ? 15 : 7)) == 0, "address %p", (void *)v[i]);
            check_zero((char *)v[i], n);
            fill[i] = (unsigned char)(1 + next_random(&seed) % 255);
            memset(v[i] + 16, fill[i], n - 16);
            own(v[i]);
            size[i] = n;
        }
    }
    free(v);
    free(size);
    free(fill);
}

static void test_mixed(void) {
    mix(12345, 1000000, 500);
    CHECK(__mimoid_heap_in_use() == 0, "use %lld", (long long)__mimoid_heap_in_use());
}

static void *mix_thread(void *arg) {
    mix((uint64_t)(uintptr_t)arg * 7919 + 3, 100000, 300);
    return 0;
}

static void test_threads(void) {
    pthread_t t[4];
    for (uintptr_t i = 0; i < 4; i++) pthread_create(&t[i], 0, mix_thread, (void *)(i + 1));
    for (int i = 0; i < 4; i++) pthread_join(t[i], 0);
    CHECK(__mimoid_heap_in_use() == 0, "use %lld", (long long)__mimoid_heap_in_use());
}

/* Makes and frees `count` values of `size` bytes. Returns the maps per round once it is steady. */
static double rounds(i64 size, i64 count, int n) {
    void **v = malloc(count * sizeof *v);
    long before = 0;
    for (int r = 0; r < n + 3; r++) {
        if (r == 3) before = maps;
        for (i64 i = 0; i < count; i++) v[i] = make(size);
        for (i64 i = 0; i < count; i++) __mimoid_drop(v[(i * 7 + r) % count]);
        CHECK(__mimoid_heap_in_use() == 0, "use %lld", (long long)__mimoid_heap_in_use());
    }
    free(v);
    return (double)(maps - before) / n;
}

static void test_rounds(void) {
    static const i64 rows[][3] = {{528, 1, 0},     {65536, 33, 0},    {65536, 200, 0},
                                  {65536, 400, 10}, {65536, 1000, 50}, {320, 10000, 0},
                                  {320, 100000, 451}};
    for (int i = 0; i < 7; i++) {
        /* `count` must not be a multiple of 7. */
        double got = rounds(rows[i][0], rows[i][1], i == 0 ? 20000 : 10);
        printf("%lld x %lld: %.1f maps\n", (long long)rows[i][0], (long long)rows[i][1], got);
        CHECK(got <= rows[i][2], "%.2f maps in a round", got);
        i64 left = mapped();
        CHECK(left <= (37 + 17 + 8) * 1048576LL, "%lld bytes are left", (long long)left);
    }
}

static void test_classes(void) {
    long before = 0;
    for (int r = 0; r < 3000; r++) {
        void *v[32][2];
        if (r == 1) before = maps;
        for (int c = 0; c < 32; c++)
            for (int i = 0; i < 2; i++) v[c][i] = make((c % 4 + 5LL) << (6 + c / 4));
        for (int c = 0; c < 32; c++)
            for (int i = 0; i < 2; i++) __mimoid_drop(v[c][i]);
    }
    CHECK(maps == before, "%ld maps", maps - before);
}

static i64 capacity(i64 size) {
    return ((size > 4096 ? LARGE_SPAN : SMALL_SPAN) - 96) / (size + 16);
}

static void test_edge_of_a_span(void) {
    i64 n = capacity(65536);
    void *v[64];
    for (i64 i = 0; i < n - 1; i++) v[i] = make(65536);
    long before = maps;
    for (int r = 0; r < 20000; r++) {
        void *a = make(65536), *b = make(65536);
        __mimoid_drop(a);
        __mimoid_drop(b);
    }
    CHECK(maps - before <= 1, "%ld maps", maps - before);
    for (i64 i = 0; i < n - 1; i++) __mimoid_drop(v[i]);
}

static void test_orders(void) {
    static const i64 sizes[] = {320, 65536}; /* 300 bytes make a block of 320 */
    for (int s = 0; s < 2; s++) {
        for (int order = 0; order < 3; order++) {
            __mimoid_reset_heap();
            long before = maps - unmaps;
            i64 k = capacity(sizes[s]) * 3 + 1;
            void **v = malloc(k * sizeof *v);
            for (i64 i = 0; i < k; i++) v[i] = make(s ? 65536 : 300);
            CHECK(k % 7 != 0, "%lld", (long long)k);
            for (i64 i = 0; i < k; i++)
                __mimoid_drop(v[order == 0 ? i : order == 1 ? k - 1 - i : i * 7 % k]);
            free(v);
            CHECK(__mimoid_heap_in_use() == 0, "use %lld", (long long)__mimoid_heap_in_use());
            CHECK(!COUNTED || maps - unmaps - before == 4, "%ld spans", maps - unmaps - before);
        }
    }
}

static void test_growing_sizes(void) {
    double peak = 0;
    for (double size = 300; size < 60000; size *= 1.25) {
        i64 k = (i64)(20971520 / size);
        void **v = malloc(k * sizeof *v);
        for (i64 i = 0; i < k; i++) {
            v[i] = make((i64)size);
            for (i64 j = 4096; j < (i64)size; j += 4096) ((char *)v[i])[j] = 1;
        }
        double now = footprint();
        if (now > peak) peak = now;
        for (i64 i = 0; i < k; i++) __mimoid_drop(v[i]);
        free(v);
    }
    double end = footprint();
    printf("peak %.1f MB, end %.1f MB\n", peak, end);
    CHECK(peak <= 45 && end <= 37, "peak %.1f MB, end %.1f MB", peak, end);
}

static void test_double_free(void) {
    void *a = make(1000), *b = make(1000), *c = make(1000);
    __mimoid_drop(a);
    __mimoid_drop(b); /* its free-list link is not null */
    i64 use = __mimoid_heap_in_use();
    __mimoid_drop(b);
    __mimoid_drop(a);
    CHECK(__mimoid_heap_in_use() == use, "use %lld", (long long)__mimoid_heap_in_use());
    void *d = make(1000), *e = make(1000), *f = make(1000);
    CHECK(d != e && e != f && d != f && d != c && e != c && f != c, "%p %p %p", d, e, f);
}

static void test_reset(void) {
    double first = 0, last = 0;
    long live = 0;
    for (int r = 0; r < 10; r++) {
        for (int i = 0; i < 2000; i++) make(1000);
        for (int i = 0; i < 20; i++) make(200000);
        run_id(1);
        __mimoid_reset_heap();
        CHECK(__mimoid_heap_in_use() == 0, "use %lld", (long long)__mimoid_heap_in_use());
        last = footprint();
        if (r == 0) {
            first = last;
            live = maps - unmaps;
        }
        CHECK(maps - unmaps == live, "%ld more mappings", maps - unmaps - live);
    }
    CHECK(last <= first + 1, "%.1f MB, then %.1f MB", first, last);
    mix(5, 20000, 100);
    CHECK(__mimoid_heap_in_use() == 0, "use %lld", (long long)__mimoid_heap_in_use());
}

static void test_limit(void) {
    int k = 0;
    while (make(300)) k++;
    CHECK(k == 3276, "%d values", k);
    CHECK(__mimoid_last_error() == 4, "error %lld", (long long)__mimoid_last_error());
    CHECK(__mimoid_heap_in_use() == 1048320, "use %lld", (long long)__mimoid_heap_in_use());
}

/* Sizes near 2^64, for which the rounding of the size wraps around. */
static void test_huge(void) {
    static const uint64_t below[] = {1, 2, 7, 8, 9, 16, 17, 32, 33, 4095, 4096, 4097, 4119,
                                     4120, 4127, 4128, 8192, 65536, (uint64_t)1 << 62,
                                     ((uint64_t)1 << 63) - 1, (uint64_t)1 << 63};
    void *(*const allocs[])(i64) = {__mimoid_alloc, __mimoid_alloc_uninit};
    for (int f = 0; f < 2; f++) {
        for (size_t k = 0; k < sizeof below / sizeof *below; k++) {
            void *kept = make(1000);
            i64 use = __mimoid_heap_in_use();
            void *p = allocs[f]((i64)(0 - below[k]));
            CHECK(!p, "2^64 - %llu: %p", (unsigned long long)below[k], p);
            CHECK(__mimoid_last_error() == 4, "error %lld", (long long)__mimoid_last_error());
            CHECK(__mimoid_heap_in_use() == use, "use %lld", (long long)__mimoid_heap_in_use());
            __mimoid_drop(kept);
            __mimoid_reset_heap();
            p = allocs[f](0);
            CHECK(p, "no block of 0 bytes");
            __mimoid_reset_heap();
        }
    }
}

static void test_continuation(void) {
    run_id(1);
    long before = maps;
    for (int i = 0; i < 100000; i++) CHECK(run_id(1) == run_id(1), "round %d", i);
    CHECK(maps == before, "%ld maps", maps - before);
    __mimoid_reset_heap();
    CHECK(run_id(1) == run_id(1), "after a reset");
    __mimoid_release_run_stack();
    before = maps;
    for (int i = 0; i < 1000; i++) CHECK(run_id(1) == run_id(1), "round %d", i);
    /* The released stack and its guard are mapped again. */
    CHECK(maps - before <= 2, "%ld maps", maps - before);
}

#ifdef __APPLE__
static uint64_t instructions(void) {
    struct rusage_info_v4 r;
    proc_pid_rusage(getpid(), RUSAGE_INFO_V4, (rusage_info_t *)&r);
    return r.ri_instructions;
}

static int by_value(const void *a, const void *b) {
    uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b;
    return (x > y) - (x < y);
}

/* Prints the instructions of one allocation and its release, the median of five runs. */
static void measure_pairs(void) {
    /* Virtual machines, such as the macOS runners of GitHub, do not count instructions. */
    if (instructions() == 0) {
        printf("alloc-insns not measured: this machine does not count instructions\n");
        return;
    }
    static const i64 sizes[] = {264, 528, 4000, 16000, 64000};
    for (int s = 0; s < 5; s++) {
        uint64_t run[5];
        for (int i = 0; i < 1000; i++) __mimoid_drop(make(sizes[s]));
        for (int k = 0; k < 5; k++) {
            uint64_t before = instructions();
            for (int i = 0; i < 20000; i++) {
                char *p = make(sizes[s]);
                for (i64 j = 4096; j < sizes[s]; j += 4096) *(i64 *)(p + j) = j;
                __mimoid_drop(p);
            }
            run[k] = (instructions() - before) / 20000;
        }
        qsort(run, 5, sizeof *run, by_value);
        CHECK(run[2] > 0, "no instructions counted for %lld", (long long)sizes[s]);
        printf("alloc-insns %lld %llu\n", (long long)sizes[s], (unsigned long long)run[2]);
    }
}
#endif

int main(void) {
    MODE();
    puts("ok");
    return 0;
}
