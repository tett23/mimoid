/* Usage: driver <name> <n> <rounds>
 *        driver <name> <n> count <reps>
 * Prints the value of mimoid_<name>(n, 3) and the least thread CPU time of one round, in
 * nanoseconds per call of the loop. A round repeats the loop until it takes about 3 ms, not
 * counting the time to fill its arrays, which is timed with no repetition. Stops after a minute,
 * because a miscompiled loop may never end. The second form only repeats the loop, for a tool that
 * counts instructions. names.h lists the entry points as X(<name>). */
#define _GNU_SOURCE
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#define X(name) extern int64_t mimoid_##name(int64_t n, int64_t reps);
#include "names.h"
#undef X

static const struct {
    const char *name;
    int64_t (*run)(int64_t, int64_t);
} entries[] = {
#define X(name) {#name, mimoid_##name},
#include "names.h"
};

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_THREAD_CPUTIME_ID, &t);
    return (double)t.tv_sec * 1e9 + (double)t.tv_nsec;
}

static double timed(int64_t (*run)(int64_t, int64_t), int64_t n, int64_t reps) {
    const double start = now();
    run(n, reps);
    return now() - start;
}

static double least(int64_t (*run)(int64_t, int64_t), int64_t n, int64_t reps, int rounds) {
    double best = 1e300;
    for (int r = 0; r < rounds; r++) {
        const double took = timed(run, n, reps);
        if (took < best) {
            best = took;
        }
    }
    return best;
}

int main(int argc, char **argv) {
    const int count = argc == 5 && strcmp(argv[3], "count") == 0;
    if (argc != 4 && !count) {
        return 2;
    }
    const int64_t n = atoll(argv[2]);
    const int rounds = atoi(argv[3]);
    alarm(60);
    for (size_t i = 0; i < sizeof entries / sizeof *entries; i++) {
        if (strcmp(entries[i].name, argv[1]) != 0) {
            continue;
        }
        if (count) {
            printf("%lld\n", (long long)entries[i].run(n, atoll(argv[4])));
            return 0;
        }
        const int64_t value = entries[i].run(n, 3);
        const double setup = least(entries[i].run, n, 0, rounds);
        int64_t reps = 1;
        while (timed(entries[i].run, n, reps) - setup < 3e6) {
            reps *= 2;
        }
        const double took = least(entries[i].run, n, reps, rounds) - setup;
        printf("%lld %.4f\n", (long long)value, took / (double)reps);
        return 0;
    }
    return 2;
}
