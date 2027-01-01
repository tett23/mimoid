/* Goes before shim.c (ADR 0475): the calls of pthread, the sleep and the safepoint of threads.c and
   sleep.c become calls of the harness in after.c. The text of threads.c stays as it is. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static int r_lock(pthread_mutex_t *l, const char *function);
static int r_unlock(pthread_mutex_t *l, const char *function);
static int r_wait(pthread_cond_t *c, pthread_mutex_t *l);
static int r_timed_wait(pthread_cond_t *c, pthread_mutex_t *l, const struct timespec *until);
static int r_sleep(const struct timespec *a, struct timespec *b);
#define pthread_mutex_lock(l) r_lock((l), __func__)
#define pthread_mutex_unlock(l) r_unlock((l), __func__)
#define pthread_cond_wait(c, l) r_wait((c), (l))
#define pthread_cond_timedwait(c, l, t) r_timed_wait((c), (l), (t))
#define nanosleep(a, b) r_sleep((a), (b))
#define __mimoid_set_safepoint(f) r_set_safepoint(f)
#define main shim_main
