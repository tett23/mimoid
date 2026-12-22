#include "ffi.h"

#include <errno.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define SAME(name, type) type same_##name(type x) { return x; }
SAME(i8, int8_t) SAME(i16, int16_t) SAME(i32, int32_t) SAME(i64, int64_t)
SAME(u8, uint8_t) SAME(u16, uint16_t) SAME(u32, uint32_t) SAME(u64, uint64_t)
SAME(char, char) SAME(int, int) SAME(uint, unsigned int) SAME(long, long)
SAME(ullong, unsigned long long) SAME(size, size_t) SAME(uintptr, uintptr_t)
SAME(double, double) SAME(float, float) SAME(ptr, void *)

uint64_t double_bits(double x) { uint64_t b; memcpy(&b, &x, 8); return b; }
uint32_t float_bits(float x) { uint32_t b; memcpy(&b, &x, 4); return b; }
int zero_args(void) { return 5; }
double nine_args(int8_t a, uint8_t b, int16_t c, int32_t d, int64_t e, float f, double g,
                 const int *h, bool i) {
    return a + b * 10.0 + c * 100.0 + d * 1000.0 + (double)e + f + g + *h + (i ? 0.125 : 0);
}

void say(const char *line) { puts(line); fflush(stdout); }

static int tick_count;
void tick(void) { tick_count++; }
int ticks(void) { return tick_count; }
int counted(int x) { tick_count++; return x + 1; }

int call_many(Callback f, int n) {
    int sum = 0;
    for (int i = 1; i <= n; i++) sum += f(i);
    return sum;
}
/* A test may export this function from Haskell. */
__attribute__((weak)) int hs_named(int n) { return n; }
int call_named(int n) { return hs_named(n); }

int fail_with_enoent(void) { errno = ENOENT; return -1; }

struct Thing { int n; };
Thing *thing_new(int n) { Thing *t = malloc(sizeof *t); t->n = n; return t; }
int thing_number(const Thing *t) { return t->n; }
void thing_free(Thing *t) { printf("free %d\n", t->n); fflush(stdout); free(t); }

void *offset(void *p, int n) { return (char *)p + n; }
int write_address(char **out) { *out = strdup("from C"); return 6; }
int follow(int **p) { return **p; }
long sum_after_calls(const int *xs, int n, Callback f, int calls) {
    long sum = 0;
    for (int i = 0; i < calls; i++) (void)f(i);
    for (int i = 0; i < n; i++) sum = sum * 10 + xs[i];
    return sum;
}
int free_from_callback(char *(*make)(int), int n) {
    int total = 0;
    for (int i = 0; i < n; i++) { char *s = make(i % 26); total += (int)strlen(s) + s[0]; free(s); }
    return total;
}
int is_null(const void *p, size_t n) { return p == NULL ? -1 : (int)n; }
void *c_malloc(size_t n) { return malloc(n); }
void put_int(int *p, int x) { *p = x; }
int get_int(const int *p) { return *p; }

static void *run_thread(void *f) { return (void *)(intptr_t)((Callback)f)(1); }
int in_thread(Callback f) {
    pthread_t t;
    void *r;
    pthread_create(&t, NULL, run_thread, (void *)f);
    pthread_join(t, &r);
    return (int)(intptr_t)r;
}
