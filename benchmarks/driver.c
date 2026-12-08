#define _POSIX_C_SOURCE 199309L
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#ifdef CYCLIC_ONLY
extern int64_t run_cyclic_ones(int64_t n);
#else
extern int64_t run_sum_loop(int64_t k);
extern int64_t run_licm_loop(int64_t n);
extern int64_t run_tree_fbip(int64_t iters);
extern int64_t run_non_tail(int64_t n);
extern int64_t run_lazy_unused(int64_t x);
extern int64_t run_list_fbip(int64_t iters);
#endif

#define ARENA_BYTES (512u * 1024u * 1024u)
static uint8_t arena[ARENA_BYTES];
static size_t arena_off = 0;
static uint64_t alloc_count = 0;
static uint64_t alloc_bytes = 0;
static uint64_t freelist_hits = 0;
static uint64_t free_count = 0;
static uint64_t live_bytes = 0;
static uint64_t peak_bytes = 0;

static const size_t BIN_SIZES[8] = {16, 24, 32, 48, 64, 96, 128, 256};
static void *free_bins[8] = {NULL};

static int find_bin(size_t sz) {
    for (int i = 0; i < 8; i++) {
        if (sz <= BIN_SIZES[i]) return i;
    }
    return -1;
}

void *calloc(size_t n, size_t size) {
    size_t total = n * size;
    total = (total + 15u) & ~((size_t)15u);
    if (total == 0) total = 16;
    int bin = find_bin(total);
    size_t block_sz = (bin >= 0) ? BIN_SIZES[bin] : total;

    alloc_count += 1;
    alloc_bytes += block_sz;
    live_bytes += block_sz;
    if (live_bytes > peak_bytes) peak_bytes = live_bytes;

    if (bin >= 0 && free_bins[bin] != NULL) {
        void *ptr = free_bins[bin];
        free_bins[bin] = *(void **)ptr;
        freelist_hits += 1;
        memset(ptr, 0, block_sz);
        return ptr;
    }

    size_t alloc_total = 16u + block_sz;
    if (arena_off + alloc_total > ARENA_BYTES) {
        return NULL;
    }
    uint64_t *hdr = (uint64_t *)&arena[arena_off];
    arena_off += alloc_total;
    hdr[0] = (uint64_t)(int64_t)bin;
    hdr[1] = (uint64_t)block_sz;
    void *ptr = (void *)(hdr + 2);
    memset(ptr, 0, block_sz);
    return ptr;
}

void free(void *ptr) {
    if (!ptr) return;
    if ((uint8_t *)ptr < arena || (uint8_t *)ptr >= arena + ARENA_BYTES) return;
    uint64_t *hdr = ((uint64_t *)ptr) - 2;
    int bin = (int)(int64_t)hdr[0];
    size_t block_sz = (size_t)hdr[1];
    free_count += 1;
    if (live_bytes >= block_sz) live_bytes -= block_sz;
    if (bin >= 0 && bin < 8) {
        *(void **)ptr = free_bins[bin];
        free_bins[bin] = ptr;
    }
}

static void reset_heap(void) {
    arena_off = 0;
    alloc_count = 0;
    alloc_bytes = 0;
    freelist_hits = 0;
    free_count = 0;
    live_bytes = 0;
    peak_bytes = 0;
    for (int i = 0; i < 8; i++) free_bins[i] = NULL;
}

static uint64_t now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ull + (uint64_t)ts.tv_nsec;
}

static void bench_one(const char *name, int64_t (*fn)(int64_t), int64_t arg, int64_t expected, int runs) {
    reset_heap();
    int64_t warmup = fn(arg);
    if (warmup != expected) {
        fprintf(stderr, "MISMATCH %s: got %lld expected %lld\n", name, (long long)warmup, (long long)expected);
        exit(2);
    }
    uint64_t ac = alloc_count;
    uint64_t ab = alloc_bytes;
    uint64_t fh = freelist_hits;
    uint64_t fc = free_count;
    uint64_t pb = peak_bytes;
    uint64_t ar = arena_off;
    uint64_t t0 = now_ns();
    volatile int64_t sink = 0;
    for (int i = 0; i < runs; i++) {
        reset_heap();
        sink = fn(arg);
    }
    uint64_t dt = now_ns() - t0;
    (void)sink;
    double ms_per_run = ((double)dt / (double)runs) / 1e6;
    printf("NATIVE %-14s result=%lld ms=%.4f allocs=%llu hits=%llu frees=%llu peak=%llu arena=%llu total_req=%llu\n",
           name, (long long)warmup, ms_per_run, (unsigned long long)ac, (unsigned long long)fh,
           (unsigned long long)fc, (unsigned long long)pb, (unsigned long long)ar, (unsigned long long)ab);
}

int main(int argc, char **argv) {
    int quick = 0;
    for (int i = 1; i < argc; i++) {
        if (strcmp(argv[i], "--quick") == 0) {
            quick = 1;
        }
    }
    if (quick) {
#ifdef CYCLIC_ONLY
        bench_one("cyclic_ones", run_cyclic_ones, 100ll, 100ll, 1);
#else
        bench_one("sum_loop", run_sum_loop, 10000ll, 50005000ll, 1);
        bench_one("licm_loop", run_licm_loop, 10000ll, 18350000ll, 1);
        bench_one("tree_fbip", run_tree_fbip, 2ll, 16384ll + 2ll * 1024ll, 1);
        bench_one("non_tail", run_non_tail, 100ll, 100ll, 1);
        bench_one("lazy_unused", run_lazy_unused, 1000ll, 1001ll, 1);
        bench_one("list_fbip", run_list_fbip, 5ll, 500500ll + 5ll * 1000ll, 1);
#endif
    } else {
#ifdef CYCLIC_ONLY
        bench_one("cyclic_ones", run_cyclic_ones, 10000ll, 10000ll, 5);
#else
        bench_one("sum_loop", run_sum_loop, 5000000ll, 12500002500000ll, 5);
        bench_one("licm_loop", run_licm_loop, 5000000ll, 9175000000ll, 5);
        bench_one("tree_fbip", run_tree_fbip, 50ll, 16384ll + 50ll * 1024ll, 5);
        bench_one("non_tail", run_non_tail, 50000ll, 50000ll, 5);
        bench_one("lazy_unused", run_lazy_unused, 100000ll, 100001ll, 5);
        bench_one("list_fbip", run_list_fbip, 200ll, 500500ll + 200ll * 1000ll, 5);
#endif
    }
    return 0;
}
