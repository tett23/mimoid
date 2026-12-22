#ifndef FFI_H
#define FFI_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <wchar.h>

/* The value comes back as it is. */
#define SAME(name, type) type same_##name(type x);
SAME(i8, int8_t) SAME(i16, int16_t) SAME(i32, int32_t) SAME(i64, int64_t)
SAME(u8, uint8_t) SAME(u16, uint16_t) SAME(u32, uint32_t) SAME(u64, uint64_t)
SAME(char, char) SAME(int, int) SAME(uint, unsigned int) SAME(long, long)
SAME(ullong, unsigned long long) SAME(size, size_t) SAME(uintptr, uintptr_t)
SAME(double, double) SAME(float, float) SAME(ptr, void *)
#undef SAME

#define TWICE(x) ((x) * 2)
#define ANSWER 42

uint64_t double_bits(double x);
uint32_t float_bits(float x);
int zero_args(void);
double nine_args(int8_t a, uint8_t b, int16_t c, int32_t d, int64_t e, float f, double g,
                 const int *h, bool i);

/* Prints a line at once, so that lines of C and Haskell keep their order. */
void say(const char *line);

void tick(void);
int ticks(void);
int counted(int x);

typedef int (*Callback)(int);
int call_many(Callback f, int n);
int call_named(int n);

int fail_with_enoent(void);

typedef struct Thing Thing;
Thing *thing_new(int n);
int thing_number(const Thing *t);
void thing_free(Thing *t);

void *offset(void *p, int n);
int write_address(char **out);
int follow(int **p);
long sum_after_calls(const int *xs, int n, Callback f, int calls);
int free_from_callback(char *(*make)(int), int n);
int is_null(const void *p, size_t n);
void *c_malloc(size_t n);
void put_int(int *p, int x);
int get_int(const int *p);

int in_thread(Callback f);
#endif
