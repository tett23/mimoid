/* Sleeps for `us` microseconds (ADR 0216). */
static void t_sleep(int64_t us) {
#ifdef _WIN32
    while (us > 0) {
        int64_t ms = us / 1000 + (us % 1000 != 0);
        if (ms > 0x7fffffff) ms = 0x7fffffff;
        Sleep((unsigned long)ms);
        us -= ms * 1000;
    }
#else
    struct timespec left = { .tv_sec = (time_t)(us / 1000000), .tv_nsec = (long)(us % 1000000) * 1000 };
    while (us > 0 && nanosleep(&left, &left) != 0 && errno == EINTR) {}
#endif
}
