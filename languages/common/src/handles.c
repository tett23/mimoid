/* The handles of a Haskell program, its arguments and its environment (ADR 0196). A failure is
   one of the numbers of `failures.c`. H_FLUSHES tells whether other code can leave output in
   the buffers of C, and H_THREADS whether the program can start threads (ADR 0216). */
static int64_t h_monotonic_now(const int64_t *argv) {
    (void)argv;
    const int64_t nanos_per_second = 1000000000;
#ifdef _WIN32
    LARGE_INTEGER ticks, frequency;
    if (!QueryPerformanceCounter(&ticks) || !QueryPerformanceFrequency(&frequency) ||
        ticks.QuadPart < 0 || frequency.QuadPart <= 0) return INT64_MIN;
    const int64_t sec = ticks.QuadPart / frequency.QuadPart;
    const int64_t rem = ticks.QuadPart % frequency.QuadPart;
    if (rem > INT64_MAX / nanos_per_second) return INT64_MIN;
    const int64_t ns = rem * nanos_per_second / frequency.QuadPart;
    if (sec > (INT64_MAX - ns) / nanos_per_second) return INT64_MIN;
    return sec * nanos_per_second + ns;
#else
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0 ||
        ts.tv_sec < 0 || ts.tv_nsec < 0 || ts.tv_nsec >= nanos_per_second ||
        ts.tv_sec > (INT64_MAX - ts.tv_nsec) / nanos_per_second) return INT64_MIN;
    return ts.tv_sec * nanos_per_second + ts.tv_nsec;
#endif
}

static int64_t h_realtime_now(const int64_t *argv) {
    (void)argv;
    const int64_t nanos_per_second = 1000000000;
#ifdef _WIN32
    FILETIME ft;
    GetSystemTimeAsFileTime(&ft);
    uint64_t ticks = ((uint64_t)ft.dwHighDateTime << 32) | (uint64_t)ft.dwLowDateTime;
    const uint64_t epoch_diff = 116444736000000000ULL;
    if (ticks < epoch_diff) return INT64_MIN;
    uint64_t unix_100ns = ticks - epoch_diff;
    if (unix_100ns > (uint64_t)INT64_MAX / 100ULL) return INT64_MIN;
    return (int64_t)(unix_100ns * 100ULL);
#else
    struct timespec ts;
    if (clock_gettime(CLOCK_REALTIME, &ts) != 0 ||
        ts.tv_sec < 0 || ts.tv_nsec < 0 || ts.tv_nsec >= nanos_per_second ||
        (int64_t)ts.tv_sec > (INT64_MAX - (int64_t)ts.tv_nsec) / nanos_per_second) return INT64_MIN;
    return (int64_t)ts.tv_sec * nanos_per_second + (int64_t)ts.tv_nsec;
#endif
}

static int h_argc;
static char **h_argv;

struct bytes {
    uint8_t *at;
    int64_t len;
};

/* The bytes of a string or a byte array of the program. */
static struct bytes h_bytes(int64_t object) {
    uint8_t *p = (uint8_t *)(uintptr_t)object;
    struct bytes b = { p + 16, p ? (int64_t)*(const uint32_t *)(p + 8) : 0 };
    return b;
}

/* At most `max` of the bytes. */
static struct bytes h_first(int64_t object, int64_t max) {
    struct bytes b = h_bytes(object);
    if (b.len > max) b.len = max > 0 ? max : 0;
    return b;
}

/* A copy that ends with NUL, or NULL if a byte is NUL. */
static char *h_c_string(int64_t object) {
    struct bytes b = h_bytes(object);
    if (object == 0 || memchr(b.at, 0, (size_t)b.len) != NULL) return NULL;
    char *s = (char *)malloc((size_t)b.len + 1);
    if (s == NULL) return NULL;
    memcpy(s, b.at, (size_t)b.len);
    s[b.len] = '\0';
    return s;
}

/* Copies `s` if it fits, and returns its length. */
static int64_t h_copy_out(const char *s, int64_t object, int64_t max) {
    if (s == NULL) return RC_NOT_FOUND;
    int64_t len = (int64_t)strlen(s);
    struct bytes b = h_first(object, max);
    if (len <= b.len) memcpy(b.at, s, (size_t)len);
    return len;
}

static int64_t h_arg_into(const int64_t *argv) {
    return argv[0] >= 0 && argv[0] < h_argc ? h_copy_out(h_argv[argv[0]], argv[1], argv[2]) : RC_NOT_FOUND;
}

static int64_t h_env_into(const int64_t *argv) {
    char *name = h_c_string(argv[0]);
    int64_t rc = h_copy_out(name ? getenv(name) : NULL, argv[1], argv[2]);
    free(name);
    return rc;
}

#ifdef _WIN32

static int64_t h_open(const int64_t *argv) { (void)argv; return RC_UNSUPPORTED; }
static int64_t h_close(const int64_t *argv) { (void)argv; return RC_UNSUPPORTED; }
static int64_t h_check(const int64_t *argv) { (void)argv; return RC_UNSUPPORTED; }
static int64_t h_wait(const int64_t *argv) { (void)argv; return RC_UNSUPPORTED; }
static int64_t h_encoding(const int64_t *argv) { (void)argv; return RC_UNSUPPORTED; }
static int64_t h_set_encoding(const int64_t *argv) { (void)argv; return RC_UNSUPPORTED; }
static int64_t h_get(const int64_t *argv) { (void)argv; return RC_UNSUPPORTED; }

static int64_t h_put(const int64_t *argv) {
    int64_t fd = argv[0];
    if (fd == 0) return RC_WRONG_WAY;
    if (fd != 1 && fd != 2) return fd < 0 ? RC_CLOSED : RC_UNSUPPORTED;
    struct bytes b = h_first(argv[1], argv[2]);
    fflush(fd == 1 ? stdout : stderr);
    while (b.len > 0) {
        int n = _write((int)fd, b.at, (unsigned)(b.len < 0x40000000 ? b.len : 0x40000000));
        if (n <= 0) return n < 0 && errno == EBADF ? RC_CLOSED : RC_UNSUPPORTED;
        b.at += n;
        b.len -= n;
    }
    return 0;
}

#else

struct handle {
    int fd;
    uint8_t readable, writable, closed, encoding;
#if H_THREADS
    uint8_t busy; /* a thread is in the system with it */
#endif
    dev_t dev;
    ino_t ino;
    uint8_t *ahead; /* bytes that h_wait has read */
    size_t ahead_len;
};

/* The number of a handle is its index, and is not used again. */
static struct handle h_standard[3] = {
    { .fd = 0, .readable = 1 }, { .fd = 1, .writable = 1 }, { .fd = 2, .writable = 1 }
};
static struct handle *h_table = h_standard;
static int64_t h_count = 3;

enum way { READS = 0, WRITES = 1, EITHER = 2 };

static int64_t h_failure(int error) {
    switch (error) {
    case ENOENT: case ENXIO: return RC_NOT_FOUND;
    case EACCES: case EPERM: case EROFS: return RC_PERMISSION;
    case EEXIST: return RC_EXISTS;
    case EBUSY: case ETXTBSY: return RC_BUSY;
    case ENOSPC: case EMFILE: case ENFILE: case ENOMEM: return RC_FULL;
    case EISDIR: case ENOTDIR: return RC_WRONG_TYPE;
    case EPIPE: return RC_VANISHED;
    case EBADF: return RC_CLOSED;
    default: return RC_UNSUPPORTED;
    }
}

/* The open handle `n`, or NULL and the failure in `rc`. */
static struct handle *h_find(int64_t n, enum way way, int64_t *rc) {
    *rc = RC_CLOSED;
    if (n < 0 || n >= h_count || h_table[n].closed) return NULL;
    struct handle *h = &h_table[n];
    *rc = RC_WRONG_WAY;
    if ((way == READS && !h->readable) || (way == WRITES && !h->writable)) return NULL;
    *rc = 0;
    return h;
}

/* `h_use` is `h_find` for an operation that can wait in the system, or that ends the handle. It
   waits until no other thread is in the system with the handle. Between H_SYSTEM and H_RETURN,
   other threads run and can move the table, so H_RETURN finds the handle again. */
#if H_THREADS
static struct handle *h_use(int64_t n, enum way way, int64_t *rc) {
    for (;;) {
        struct handle *h = h_find(n, way, rc);
        if (h == NULL || !h->busy) return h;
        t_wait_for_handle(n);
    }
}
#define H_SYSTEM(h, n) ((h)->busy = 1, t_enter_system())
#define H_RETURN(h, n) (t_leave_system(), (h) = &h_table[n], (h)->busy = 0, t_handle_is_free(n))
#else
#define h_use h_find
#define H_SYSTEM(h, n) ((void)0)
#define H_RETURN(h, n) ((void)0)
#endif

/* Waits until `poll` reports the file, at most `ms` milliseconds, or without a limit if `ms` is
   negative. Returns what `poll` returns. */
static int h_poll(int fd, short events, int64_t ms) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    int64_t end = now.tv_sec * 1000 + now.tv_nsec / 1000000 + (ms < INT32_MAX ? ms : INT32_MAX);
    for (;;) {
        struct pollfd p = { .fd = fd, .events = events };
        int rc = poll(&p, 1, ms < 0 ? -1 : ms < INT32_MAX ? (int)ms : INT32_MAX);
        if (rc >= 0 || errno != EINTR) return rc;
        if (ms < 0) continue;
        clock_gettime(CLOCK_MONOTONIC, &now);
        ms = end - (now.tv_sec * 1000 + now.tv_nsec / 1000000);
        if (ms < 0) ms = 0;
    }
}

/* Whether a call that failed can be tried again. A descriptor that does not block, which the
   program can inherit, is waited for. */
static int h_again(int fd, short events) {
    if (errno == EINTR) return 1;
    return (errno == EAGAIN || errno == EWOULDBLOCK) && h_poll(fd, events, -1) >= 0;
}

static int64_t h_read(int fd, uint8_t *to, size_t max) {
    for (;;) {
        ssize_t n = read(fd, to, max);
        if (n >= 0) return n;
        if (!h_again(fd, POLLIN)) return h_failure(errno);
    }
}

/* Opens a file, with a descriptor above those of the standard handles: one of them can be closed
   when the program starts. */
static int h_open_file(const char *path, int flags) {
    int fd;
    do fd = open(path, flags | O_NOCTTY | O_CLOEXEC, 0666); while (fd < 0 && errno == EINTR);
    if (fd < 0 || fd > 2) return fd;
    int above = fcntl(fd, F_DUPFD_CLOEXEC, 3);
    int error = errno;
    close(fd);
    errno = error;
    return above;
}

/* A file has one handle that writes, or any number that read. */
static int h_in_use(const struct stat *st, int writes) {
    for (int64_t i = 3; i < h_count; i++) {
        const struct handle *h = &h_table[i];
        if (!h->closed && h->dev == st->st_dev && h->ino == st->st_ino && (writes || h->writable)) return 1;
    }
    return 0;
}

static int64_t h_add(struct handle h) {
    size_t size = (size_t)h_count * sizeof h;
    struct handle *table = (struct handle *)realloc(h_table == h_standard ? NULL : h_table, size + sizeof h);
    if (table == NULL) return RC_FULL;
    if (h_table == h_standard) memcpy(table, h_standard, sizeof h_standard);
    h_table = table;
    h_table[h_count] = h;
    return h_count++;
}

static int64_t h_open(const int64_t *argv) {
    static const int flags[4] = { O_RDONLY, O_WRONLY | O_CREAT, O_WRONLY | O_CREAT | O_APPEND, O_RDWR | O_CREAT };
    int64_t mode = argv[1];
    if (mode < 0 || mode > 3) return RC_UNSUPPORTED;
    char *path = h_c_string(argv[0]);
    if (path == NULL) return RC_NOT_FOUND;
    int fd = h_open_file(path, flags[mode]);
    int error = errno;
    free(path);
    if (fd < 0) return h_failure(error);
    struct stat st;
    int64_t rc;
    if (fstat(fd, &st) != 0) rc = h_failure(errno);
    else if (S_ISDIR(st.st_mode)) rc = RC_WRONG_TYPE;
    else if (S_ISREG(st.st_mode) && h_in_use(&st, mode != 0)) rc = RC_BUSY;
    /* The file is made empty after the check. */
    else if (mode == 1 && S_ISREG(st.st_mode) && ftruncate(fd, 0) != 0) rc = h_failure(errno);
    else {
        struct handle h = {
            .fd = fd, .readable = mode == 0 || mode == 3, .writable = mode != 0, .dev = st.st_dev, .ino = st.st_ino
        };
        rc = h_add(h);
    }
    if (rc < 0) close(fd);
    return rc;
}

static int64_t h_close(const int64_t *argv) {
    int64_t rc;
    struct handle *h = h_use(argv[0], EITHER, &rc);
    /* Closed before, which is no failure. */
    if (h == NULL) return argv[0] >= 0 && argv[0] < h_count ? 0 : rc;
    h->closed = 1;
    free(h->ahead);
    h->ahead = NULL;
    h->ahead_len = 0;
    /* The descriptor is closed even when `close` was interrupted. */
    if (close(h->fd) != 0 && errno != EINTR && errno != EBADF) return h_failure(errno);
    return 0;
}

static int64_t h_check(const int64_t *argv) {
    int64_t rc;
    h_find(argv[0], argv[1] == 0 ? READS : argv[1] == 1 ? WRITES : EITHER, &rc);
    return rc;
}

static int64_t h_wait(const int64_t *argv) {
    enum { AHEAD = 4096 };
    int64_t rc;
    struct handle *h = h_use(argv[0], READS, &rc);
    if (h == NULL) return rc;
    if (h->ahead_len > 0) return 1;
    if (h->ahead == NULL && (h->ahead = (uint8_t *)malloc(AHEAD)) == NULL) return RC_FULL;
    int fd = h->fd;
    uint8_t *ahead = h->ahead;
    H_SYSTEM(h, argv[0]);
    int ready = h_poll(fd, POLLIN, argv[1]);
    int64_t n = ready < 0 ? h_failure(errno) : ready == 0 ? 0 : h_read(fd, ahead, AHEAD);
    H_RETURN(h, argv[0]);
    if (ready == 0) return 0;
    if (n <= 0) return n == 0 ? RC_EOF : n;
    h->ahead_len = (size_t)n;
    return 1;
}

static int64_t h_encoding(const int64_t *argv) {
    int64_t rc;
    struct handle *h = h_find(argv[0], EITHER, &rc);
    return h == NULL ? rc : h->encoding;
}

static int64_t h_set_encoding(const int64_t *argv) {
    int64_t rc;
    struct handle *h = h_find(argv[0], EITHER, &rc);
    if (h != NULL) h->encoding = (uint8_t)argv[1];
    return rc;
}

static int64_t h_get(const int64_t *argv) {
    int64_t rc;
    struct handle *h = h_use(argv[0], READS, &rc);
    if (h == NULL) return rc;
    struct bytes b = h_first(argv[1], argv[2]);
    if (b.len == 0) return 0;
    if (h->ahead_len == 0) {
        int fd = h->fd;
        H_SYSTEM(h, argv[0]);
        rc = h_read(fd, b.at, (size_t)b.len);
        H_RETURN(h, argv[0]);
        return rc;
    }
    size_t n = h->ahead_len < (size_t)b.len ? h->ahead_len : (size_t)b.len;
    memcpy(b.at, h->ahead, n);
    h->ahead_len -= n;
    memmove(h->ahead, h->ahead + n, h->ahead_len);
    return (int64_t)n;
}

static int64_t h_put(const int64_t *argv) {
    int64_t rc;
    struct handle *h = h_use(argv[0], WRITES, &rc);
    if (h == NULL) return rc;
    struct bytes b = h_first(argv[1], argv[2]);
    if (H_FLUSHES && argv[0] == 1) fflush(stdout);
    if (H_FLUSHES && argv[0] == 2) fflush(stderr);
    int fd = h->fd;
    H_SYSTEM(h, argv[0]);
    while (rc == 0 && b.len > 0) {
        ssize_t n = write(fd, b.at, (size_t)b.len);
        if (n > 0) {
            b.at += n;
            b.len -= n;
        } else if (n == 0) {
            rc = RC_UNSUPPORTED;
        } else if (!h_again(fd, POLLOUT)) {
            rc = h_failure(errno);
        }
    }
    H_RETURN(h, argv[0]);
    return rc;
}

#endif
