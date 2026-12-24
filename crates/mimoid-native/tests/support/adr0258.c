/* ADR 0258. usage: harness array|bytes|kept|append [length] */
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

typedef int64_t i64;
extern void *__mimoid_alloc(i64);
extern void __mimoid_drop(void *);
extern i64 __mimoid_heap_in_use(void);
extern i64 __mimoid_last_error(void);
extern void *make_array(i64);
extern void *make_bytes(i64);
extern void *append(void *, void *);

#define CHECK(c)                                                                                   \
    do {                                                                                           \
        if (!(c)) {                                                                                \
            fprintf(stderr, "%s:%d: %s\n", __FILE__, __LINE__, #c);                                \
            exit(1);                                                                               \
        }                                                                                          \
    } while (0)

enum { STR = 0x53545200, WORDS = 6 };
static uint64_t *neighbours[2];
static i64 in_use;

static uint32_t *string_of(uint32_t len) {
    uint32_t *s = __mimoid_alloc(16 + (i64)len);
    CHECK(s);
    s[0] = 1, s[1] = STR, s[2] = len, s[3] = 0;
    memset(s + 4, 'x', len);
    return s;
}

static int unchanged(void) {
    for (int k = 0; k < 2; k++) {
        uint32_t *header = (uint32_t *)neighbours[k];
        if (header[0] != 1 || header[1] != STR || header[2] != 32) return 0;
        for (int i = 2; i < WORDS; i++)
            if (neighbours[k][i] != 0x7878787878787878) return 0;
    }
    return __mimoid_heap_in_use() == in_use;
}

/* The library stops with a trap unless it returns errors. */
static void stopped(int sig) {
    (void)sig;
    int good = unchanged() && __mimoid_last_error() == 4;
    if (good) write(1, "refused\n", 8);
    _exit(good ? 0 : 2);
}

int main(int argc, char **argv) {
    CHECK(argc == 3);
    i64 n = strtoll(argv[2], 0, 10);
    if (!strcmp(argv[1], "kept")) {
        uint32_t *a = make_array(n), *b = make_bytes(n);
        CHECK(a && b && a[2] == n && b[2] == n);
        for (i64 i = 0; i < n; i++) CHECK(((i64 *)a)[2 + i] == ((i64 *)a)[2]);
        for (i64 i = 0; i < n; i++) CHECK(((char *)b)[16 + i] == 0);
        CHECK(n == 0 || ((i64 *)a)[2] != 0);
        puts("kept");
        return 0;
    }
    int is_append = !strcmp(argv[1], "append");
    uint32_t *text = is_append ? string_of((uint32_t)n) : 0;
    if (is_append) text[0] = 3; /* `append` may use up both arguments. */
    neighbours[0] = (uint64_t *)string_of(32);
    uint32_t *gap = string_of(32);
    neighbours[1] = (uint64_t *)string_of(32);
    __mimoid_drop(gap);
    in_use = __mimoid_heap_in_use();
    signal(SIGTRAP, stopped);
    signal(SIGILL, stopped);
    void *made = is_append                  ? append(text, text)
                 : !strcmp(argv[1], "array") ? make_array(n)
                                             : make_bytes(n);
    CHECK(!made);
    CHECK(__mimoid_last_error() == 4);
    CHECK(unchanged());
    puts("refused");
    return 0;
}
