#include <stdint.h>

extern int64_t hs_wait(int64_t n);

int64_t call_back(int64_t n) { return hs_wait(n); }
