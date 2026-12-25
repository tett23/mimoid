/* The child processes of a Haskell program (ADR 0216). It follows `handles.c`, whose table holds
   the ends of the pipes that the program keeps. */
#ifdef __APPLE__
/* `addchdir_np` has another name in new SDKs. */
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
#endif

extern char **environ;

#if H_THREADS
#define P_ENTER_SYSTEM() t_enter_system()
#define P_LEAVE_SYSTEM() t_leave_system()
#else
#define P_ENTER_SYSTEM() ((void)0)
#define P_LEAVE_SYSTEM() ((void)0)
#endif

/* What a stream of the child is, when it is not the number of a handle. */
enum { P_INHERIT = -1, P_CLOSED = -2, P_PIPE = -3 };

/* Moves a descriptor above those of the standard handles. No program that is started keeps it. */
static int p_above(int fd) {
    if (fd > 2) {
        if (fcntl(fd, F_SETFD, FD_CLOEXEC) == 0) return fd;
    }
    int above = fcntl(fd, F_DUPFD_CLOEXEC, 3);
    int error = errno;
    close(fd);
    errno = error;
    return above;
}

/* The end to read and the end to write. On a failure, no descriptor is left. */
static int p_open_pipe(int ends[2]) {
    int made[2];
    ends[0] = ends[1] = -1;
    if (pipe(made) != 0) return errno;
    ends[0] = p_above(made[0]);
    int error = ends[0] < 0 ? errno : 0;
    ends[1] = p_above(made[1]);
    if (ends[1] < 0 && error == 0) error = errno;
    if (error == 0) return 0;
    for (int i = 0; i < 2; i++) {
        if (ends[i] >= 0) close(ends[i]);
        ends[i] = -1;
    }
    return error;
}

static int64_t p_add_handle(int fd, int writes) {
    return h_add((struct handle){ .fd = fd, .readable = !writes, .writable = (uint8_t)writes });
}

/* Forgets a handle that the program has not seen. */
static void p_drop_handle(int64_t n) {
    close(h_table[n].fd);
    h_table[n].closed = 1;
}

static void p_write_u32(int64_t object, int index, int64_t value) {
    struct bytes b = h_bytes(object);
    uint32_t v = (uint32_t)value;
    if ((index + 1) * 4 <= b.len) memcpy(b.at + index * 4, &v, 4);
}

/* Takes the next string of `b`, which ends with NUL. */
static char *p_next(struct bytes *b) {
    uint8_t *end = b->len > 0 ? (uint8_t *)memchr(b->at, 0, (size_t)b->len) : NULL;
    if (end == NULL) return NULL;
    char *s = (char *)b->at;
    b->len -= end + 1 - b->at;
    b->at = end + 1;
    return s;
}

/* Takes a number and as many strings, as `exec` reads them. */
static char **p_next_list(struct bytes *b, const char *count) {
    long n = count ? strtol(count, NULL, 10) : -1;
    if (n < 0 || n > b->len) return NULL;
    char **list = (char **)calloc((size_t)n + 1, sizeof *list);
    if (list == NULL) return NULL;
    for (long i = 0; i < n; i++) {
        if ((list[i] = p_next(b)) == NULL) {
            free(list);
            return NULL;
        }
    }
    return list;
}

/* Starts a program. `streams` holds descriptors, P_INHERIT or P_CLOSED. The streams get theirs one
   after another, as in the process package of GHC: with descriptor 2 as stream 1 and descriptor 1
   as stream 2, both are descriptor 2. The ones of `pipes` are closed in the child. */
static int p_start(pid_t *pid, const int streams[3], const int pipes[3], const char *dir, char **args, char **env) {
    posix_spawn_file_actions_t actions;
    posix_spawnattr_t attr;
    int error = posix_spawn_file_actions_init(&actions);
    if (error != 0) return error;
    error = posix_spawnattr_init(&attr);
    if (error != 0) {
        posix_spawn_file_actions_destroy(&actions);
        return error;
    }
    for (int i = 0; i < 3 && error == 0; i++) {
        if (streams[i] == i) continue;
        if (streams[i] >= 0) error = posix_spawn_file_actions_adddup2(&actions, streams[i], i);
        else if (streams[i] == P_CLOSED && fcntl(i, F_GETFD) >= 0) error = posix_spawn_file_actions_addclose(&actions, i);
    }
    for (int i = 0; i < 3 && error == 0; i++) {
        if (pipes[i] >= 0) error = posix_spawn_file_actions_addclose(&actions, pipes[i]);
    }
    if (error == 0 && dir != NULL) error = posix_spawn_file_actions_addchdir_np(&actions, dir);
    /* This program ignores the signal (ADR 0196). */
    sigset_t defaults;
    sigemptyset(&defaults);
    sigaddset(&defaults, SIGPIPE);
    if (error == 0) error = posix_spawnattr_setsigdefault(&attr, &defaults);
    if (error == 0) error = posix_spawnattr_setflags(&attr, POSIX_SPAWN_SETSIGDEF);
    if (error == 0) error = posix_spawnp(pid, args[0], &actions, &attr, args, env);
    posix_spawnattr_destroy(&attr);
    posix_spawn_file_actions_destroy(&actions);
    return error;
}

/* Reads the three streams, the directory after a `+` or a `-` for none, the arguments with their
   number, and the environment in the same way after a `+` or a `-` for that of this program.
   Writes the handle and the descriptor of each pipe, or zeros. Returns the number of the process. */
static int64_t p_spawn(const int64_t *argv) {
    struct bytes b = h_bytes(argv[0]);
    int64_t spec[3], rc = 0, kept[3] = { 0, 0, 0 };
    int streams[3] = { P_INHERIT, P_INHERIT, P_INHERIT }, owned[3] = { -1, -1, -1 }, pipes[3] = { -1, -1, -1 };
    int error = 0;
    for (int i = 0; i < 3; i++) {
        const char *s = p_next(&b);
        spec[i] = s ? strtoll(s, NULL, 10) : P_CLOSED;
    }
    const char *dir = p_next(&b);
    char **args = p_next_list(&b, p_next(&b));
    const char *env_count = p_next(&b);
    char **env = env_count && *env_count == '+' ? p_next_list(&b, env_count + 1) : environ;
    if (dir == NULL || env_count == NULL || args == NULL || args[0] == NULL || env == NULL) rc = RC_FULL;

    /* Waits for other threads before anything is opened. */
    for (int i = 0; i < 3 && rc == 0; i++) {
        if (spec[i] >= 0) h_use(spec[i], EITHER, &rc);
    }
    for (int i = 0; i < 3 && rc == 0 && error == 0; i++) {
        if (spec[i] >= 0) {
            const struct handle *h = h_find(spec[i], EITHER, &rc);
            if (h == NULL) break;
            streams[i] = h->fd;
        } else if (spec[i] == P_PIPE) {
            int ends[2];
            error = p_open_pipe(ends);
            if (error != 0) break;
            streams[i] = owned[i] = pipes[i] = ends[i == 0 ? 0 : 1];
            int own = ends[i == 0 ? 1 : 0];
            kept[i] = p_add_handle(own, i == 0);
            if (kept[i] < 0) {
                close(own);
                kept[i] = 0;
                rc = RC_FULL;
            }
        } else {
            streams[i] = (int)spec[i];
        }
    }
    pid_t pid = 0;
    if (rc == 0 && error == 0) error = p_start(&pid, streams, pipes, *dir == '+' ? dir + 1 : NULL, args, env);
    if (rc == 0 && error != 0) rc = h_failure(error);
    for (int i = 0; i < 3; i++) {
        if (owned[i] >= 0) close(owned[i]);
        if (rc != 0) {
            if (kept[i] != 0) p_drop_handle(kept[i]);
        } else {
            p_write_u32(argv[1], 2 * i, kept[i]);
            p_write_u32(argv[1], 2 * i + 1, h_table[kept[i]].fd);
        }
    }
    if (env != environ) free(env);
    free(args);
    return rc != 0 ? rc : pid;
}

/* With a second argument, waits until the process has ended and returns 0: another thread can wait
   for it too. Without, takes the status: the exit code, or 256 and the number of the signal. */
static int64_t p_wait(const int64_t *argv) {
    pid_t pid = (pid_t)argv[0];
    if (argv[1] != 0) {
        siginfo_t info;
        int result, error;
        P_ENTER_SYSTEM();
        do result = waitid(P_PID, (id_t)pid, &info, WEXITED | WNOWAIT); while (result != 0 && errno == EINTR);
        error = errno;
        P_LEAVE_SYSTEM();
        return result == 0 ? 0 : error == ECHILD ? RC_NOT_FOUND : h_failure(error);
    }
    int status;
    pid_t ended;
    do ended = waitpid(pid, &status, WNOHANG); while (ended < 0 && errno == EINTR);
    if (ended == 0) return RC_RUNNING;
    if (ended < 0) return errno == ECHILD ? RC_NOT_FOUND : h_failure(errno);
    return WIFSIGNALED(status) ? 256 + WTERMSIG(status) : WEXITSTATUS(status);
}

static int64_t p_signal(const int64_t *argv) {
    if (kill((pid_t)argv[0], (int)argv[1]) == 0) return 0;
    return errno == ESRCH ? RC_NOT_FOUND : h_failure(errno);
}

/* Writes the handle and the descriptor of the end to read, then those of the end to write. */
static int64_t p_pipe(const int64_t *argv) {
    int ends[2];
    int error = p_open_pipe(ends);
    if (error != 0) return h_failure(error);
    int64_t handles[2];
    for (int i = 0; i < 2; i++) {
        handles[i] = p_add_handle(ends[i], i);
        if (handles[i] >= 0) continue;
        close(ends[0]);
        close(ends[1]);
        if (i == 1) h_table[handles[0]].closed = 1;
        return RC_FULL;
    }
    for (int i = 0; i < 2; i++) {
        p_write_u32(argv[0], 2 * i, handles[i]);
        p_write_u32(argv[0], 2 * i + 1, ends[i]);
    }
    return 0;
}

static int64_t p_getpid(const int64_t *argv) {
    (void)argv;
    return getpid();
}
