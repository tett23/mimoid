#include <stdint.h>
#include <stdio.h>
#include <time.h>

extern int64_t choose(int64_t);

static uint64_t now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ull + (uint64_t)ts.tv_nsec;
}

int main(void) {
    const int warmup = 1000000;
    const int runs = 5000000;
    if (choose(0) != 7 || choose(5) != 14)
        return 2;
    int64_t sum = 0;
    for (int i = 0; i < warmup; i++)
        sum += choose(i & 1);
    if (sum != 8500000)
        return 2;
    sum = 0;
    uint64_t start = now_ns();
    for (int i = 0; i < runs; i++)
        sum += choose(i & 1);
    double ns = (now_ns() - start) / (double)runs;
    if (sum != 42500000)
        return 2;
    printf("NATIVE choose result=%lld ns=%.3f\n", (long long)sum, ns);
}
