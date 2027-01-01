/* The files and directories of a Haskell program, by their paths (ADR 0212). It follows
   `handles.c`. Each function does one operation of the system. */
#ifdef _WIN32
#define F_UNSUPPORTED(name) \
    static int64_t name(const int64_t *argv) { (void)argv; return RC_UNSUPPORTED; }
F_UNSUPPORTED(f_stat)
F_UNSUPPORTED(f_access)
F_UNSUPPORTED(f_mkdir)
F_UNSUPPORTED(f_koka_ensure_dir)
F_UNSUPPORTED(f_unlink)
F_UNSUPPORTED(f_rmdir)
F_UNSUPPORTED(f_rename)
F_UNSUPPORTED(f_chmod)
F_UNSUPPORTED(f_symlink)
F_UNSUPPORTED(f_copy)
F_UNSUPPORTED(f_dir_into)
F_UNSUPPORTED(f_readlink_into)
F_UNSUPPORTED(f_realpath_into)
F_UNSUPPORTED(f_cwd_into)
F_UNSUPPORTED(f_chdir)
F_UNSUPPORTED(f_home_into)
#else

/* The failure with the kind that GHC gives to `error`. */
static int64_t f_failure(int error) {
    switch (error) {
    case ENOENT: return RC_NOT_FOUND;
    case EACCES: case EPERM: case EROFS: case EDQUOT: case EFBIG: return RC_PERMISSION;
    case EEXIST: return RC_EXISTS;
    case EBUSY: case ETXTBSY: return RC_BUSY;
    case ENOSPC: case EMFILE: case EMLINK: return RC_FULL;
    case EISDIR: return RC_WRONG_TYPE;
    case ENOTDIR: return RC_NOT_DIRECTORY;
    case EINVAL: case ENAMETOOLONG: case ELOOP: return RC_INVALID;
    default:
        /* The same number as EEXIST on some systems. */
        return error == ENOTEMPTY ? RC_NOT_EMPTY : RC_UNSUPPORTED;
    }
}

static int64_t f_result(int rc) {
    return rc == 0 ? 0 : f_failure(errno);
}

/* What `field` tells about a path: 0 is its kind (1 for a file, 2 for a directory, 3 for a link),
   1 its size and 2 its mode. */
static int64_t f_stat(const int64_t *argv) {
    char *path = h_c_string(argv[0]);
    if (path == NULL) return RC_INVALID;
    struct stat st;
    int64_t rc = f_result(argv[1] ? stat(path, &st) : lstat(path, &st));
    free(path);
    if (rc != 0) return rc;
    switch (argv[2]) {
    case 0: return S_ISDIR(st.st_mode) ? 2 : S_ISLNK(st.st_mode) ? 3 : 1;
    case 1: return (int64_t)st.st_size;
    default: return (int64_t)(st.st_mode & 07777);
    }
}

/* Runs a call that takes `path` and gives 0 or -1. */
#define F_CALL(name, call) \
    static int64_t name(const int64_t *argv) { \
        char *path = h_c_string(argv[0]); \
        if (path == NULL) return RC_INVALID; \
        int64_t rc = f_result(call); \
        free(path); \
        return rc; \
    }
F_CALL(f_access, access(path, (argv[1] & 4 ? R_OK : 0) | (argv[1] & 2 ? W_OK : 0) | (argv[1] & 1 ? X_OK : 0)))
F_CALL(f_mkdir, mkdir(path, (mode_t)argv[1]))

/* Koka `std/os/dir/ensure-dir-err` (ADR 0394): recursively creates directories within the
   approved writable root without modifying `f_mkdir` or existing directories. */
static int koka_path_within(const char *path, const char *root) {
    size_t rlen = strlen(root);
    if (rlen == 1 && root[0] == '/') return path[0] == '/';
    return strncmp(path, root, rlen) == 0 && (path[rlen] == '\0' || path[rlen] == '/');
}

struct koka_parts {
    char **items;
    size_t len;
    size_t cap;
};

static void koka_parts_free(struct koka_parts *p) {
    for (size_t i = 0; i < p->len; i++) free(p->items[i]);
    free(p->items);
    p->items = NULL;
    p->len = 0;
    p->cap = 0;
}

static int koka_parts_push_n(struct koka_parts *p, const char *s, size_t n) {
    if (p->len == p->cap) {
        size_t ncap = p->cap ? p->cap * 2 : 16;
        char **more = (char **)realloc(p->items, ncap * sizeof(char *));
        if (more == NULL) return -1;
        p->items = more;
        p->cap = ncap;
    }
    char *copy = (char *)malloc(n + 1);
    if (copy == NULL) return -1;
    memcpy(copy, s, n);
    copy[n] = '\0';
    p->items[p->len++] = copy;
    return 0;
}

static int koka_parts_split(const char *path, struct koka_parts *out) {
    const char *s = path;
    while (*s != '\0') {
        while (*s == '/') s++;
        if (*s == '\0') break;
        const char *start = s;
        while (*s != '\0' && *s != '/') s++;
        size_t n = (size_t)(s - start);
        if (n == 1 && start[0] == '.') continue;
        if (koka_parts_push_n(out, start, n) != 0) return -1;
    }
    return 0;
}

static int koka_parts_prepend(struct koka_parts *dst, const struct koka_parts *prefix) {
    if (prefix->len == 0) return 0;
    size_t need = dst->len + prefix->len;
    if (need > dst->cap) {
        size_t ncap = dst->cap ? dst->cap : 16;
        while (ncap < need) ncap *= 2;
        char **more = (char **)realloc(dst->items, ncap * sizeof(char *));
        if (more == NULL) return -1;
        dst->items = more;
        dst->cap = ncap;
    }
    memmove(dst->items + prefix->len, dst->items, dst->len * sizeof(char *));
    for (size_t i = 0; i < prefix->len; i++) {
        dst->items[i] = prefix->items[i];
    }
    dst->len = need;
    return 0;
}

static char *koka_parts_join(const struct koka_parts *p) {
    if (p->len == 0) return strdup("/");
    size_t total = 1;
    for (size_t i = 0; i < p->len; i++) total += 1 + strlen(p->items[i]);
    char *out = (char *)malloc(total);
    if (out == NULL) return NULL;
    char *w = out;
    for (size_t i = 0; i < p->len; i++) {
        *w++ = '/';
        size_t n = strlen(p->items[i]);
        memcpy(w, p->items[i], n);
        w += n;
    }
    *w = '\0';
    return out;
}

static char *koka_readlink_alloc(const char *path, int64_t *err) {
    size_t size = 4096;
    char *buf = NULL;
    for (;; size *= 2) {
        char *more = (char *)realloc(buf, size);
        if (more == NULL) {
            free(buf);
            *err = RC_UNSUPPORTED;
            return NULL;
        }
        buf = more;
        ssize_t n = readlink(path, buf, size - 1);
        if (n < 0) {
            *err = f_failure(errno);
            free(buf);
            return NULL;
        }
        if ((size_t)n < size - 1) {
            buf[n] = '\0';
            return buf;
        }
    }
}

static int64_t koka_resolve_dir_target(const char *abs_path, char **out_resolved) {
    struct koka_parts cur = {0};
    struct koka_parts pending = {0};
    int64_t rc = 0;
    int hops = 0;
    if (koka_parts_split(abs_path, &pending) != 0) {
        rc = RC_UNSUPPORTED;
        goto done;
    }
    size_t head = 0;
    while (head < pending.len) {
        char *comp = pending.items[head];
        pending.items[head++] = NULL;
        if (strcmp(comp, ".") == 0) {
            free(comp);
            continue;
        }
        if (strcmp(comp, "..") == 0) {
            free(comp);
            if (cur.len > 0) {
                free(cur.items[--cur.len]);
            }
            continue;
        }
        if (koka_parts_push_n(&cur, comp, strlen(comp)) != 0) {
            free(comp);
            rc = RC_UNSUPPORTED;
            goto done;
        }
        free(comp);
        char *cand = koka_parts_join(&cur);
        if (cand == NULL) {
            rc = RC_UNSUPPORTED;
            goto done;
        }
        struct stat st;
        if (lstat(cand, &st) == 0) {
            if (S_ISLNK(st.st_mode)) {
                if (++hops > 40) {
                    free(cand);
                    rc = RC_INVALID;
                    goto done;
                }
                int64_t lerr = 0;
                char *target = koka_readlink_alloc(cand, &lerr);
                free(cand);
                if (target == NULL) {
                    rc = lerr;
                    goto done;
                }
                /* Pop the symlink name itself; if target is absolute reset `cur`. */
                free(cur.items[--cur.len]);
                if (target[0] == '/') {
                    koka_parts_free(&cur);
                }
                /* Compact remaining pending entries so prepend keeps exact order. */
                size_t rem = pending.len - head;
                memmove(pending.items, pending.items + head, rem * sizeof(char *));
                pending.len = rem;
                head = 0;
                struct koka_parts tparts = {0};
                int sret = koka_parts_split(target, &tparts);
                free(target);
                if (sret != 0 || koka_parts_prepend(&pending, &tparts) != 0) {
                    koka_parts_free(&tparts);
                    rc = RC_UNSUPPORTED;
                    goto done;
                }
                /* Ownership of strings transferred into `pending`. */
                free(tparts.items);
                continue;
            }
            if (!S_ISDIR(st.st_mode)) {
                free(cand);
                rc = RC_NOT_DIRECTORY;
                goto done;
            }
            free(cand);
        } else {
            int e = errno;
            free(cand);
            if (e != ENOENT) {
                rc = f_failure(e);
                goto done;
            }
        }
    }
    *out_resolved = koka_parts_join(&cur);
    if (*out_resolved == NULL) rc = RC_UNSUPPORTED;
done:
    for (size_t i = head; i < pending.len; i++) free(pending.items[i]);
    free(pending.items);
    koka_parts_free(&cur);
    return rc;
}

static int64_t f_koka_ensure_dir(const int64_t *argv) {
    char *raw = h_c_string(argv[0]);
    if (raw == NULL || raw[0] == '\0') {
        free(raw);
        return RC_INVALID;
    }
    mode_t req_mode = argv[1] < 0 ? 0755 : (mode_t)(argv[1] & 07777);
    const char *env_root = getenv("MIMOID_KOKA_APPROVED_OUT");
    char *approved = NULL;
    char *cwd = NULL;
    char *abs_path = NULL;
    char *resolved = NULL;
    int64_t rc = 0;

    if (env_root != NULL && env_root[0] != '\0') {
        approved = realpath(env_root, NULL);
        if (approved == NULL) {
            rc = RC_PERMISSION;
            goto done;
        }
    }
    cwd = getcwd(NULL, 0);
    if (cwd == NULL) {
        rc = f_failure(errno);
        goto done;
    }
    if (approved == NULL) {
        approved = realpath(cwd, NULL);
        if (approved == NULL) {
            rc = f_failure(errno);
            goto done;
        }
    }
    if (raw[0] == '/') {
        abs_path = strdup(raw);
    } else {
        size_t len = strlen(cwd) + 1 + strlen(raw) + 1;
        abs_path = (char *)malloc(len);
        if (abs_path != NULL) {
            strcpy(abs_path, cwd);
            strcat(abs_path, "/");
            strcat(abs_path, raw);
        }
    }
    if (abs_path == NULL) {
        rc = RC_UNSUPPORTED;
        goto done;
    }
    rc = koka_resolve_dir_target(abs_path, &resolved);
    if (rc != 0) goto done;
    if (!koka_path_within(resolved, approved)) {
        rc = RC_PERMISSION;
        goto done;
    }
    size_t rlen = strlen(approved);
    if (strlen(resolved) <= rlen) {
        /* Target is the approved root itself, which already exists. */
        rc = 0;
        goto done;
    }
    size_t start = (rlen == 1 && approved[0] == '/') ? 1 : rlen + 1;
    char *prefix = strdup(resolved);
    if (prefix == NULL) {
        rc = RC_UNSUPPORTED;
        goto done;
    }
    size_t total_len = strlen(prefix);
    for (size_t i = start; i <= total_len; i++) {
        if (prefix[i] == '/' || prefix[i] == '\0') {
            char saved = prefix[i];
            prefix[i] = '\0';
            struct stat st;
            if (lstat(prefix, &st) == 0) {
                if (!S_ISDIR(st.st_mode)) {
                    rc = RC_NOT_DIRECTORY;
                    free(prefix);
                    goto done;
                }
            } else if (errno == ENOENT) {
                if (mkdir(prefix, req_mode) != 0) {
                    if (errno == EEXIST) {
                        if (lstat(prefix, &st) != 0 || !S_ISDIR(st.st_mode)) {
                            rc = RC_NOT_DIRECTORY;
                            free(prefix);
                            goto done;
                        }
                    } else {
                        rc = f_failure(errno);
                        free(prefix);
                        goto done;
                    }
                }
            } else {
                rc = f_failure(errno);
                free(prefix);
                goto done;
            }
            prefix[i] = saved;
        }
    }
    free(prefix);
done:
    free(raw);
    free(approved);
    free(cwd);
    free(abs_path);
    free(resolved);
    return rc;
}
F_CALL(f_unlink, unlink(path))
F_CALL(f_rmdir, rmdir(path))
F_CALL(f_chmod, chmod(path, (mode_t)argv[1]))
F_CALL(f_chdir, chdir(path))

static int64_t f_two(const int64_t *argv, int (*call)(const char *, const char *)) {
    char *from = h_c_string(argv[0]), *to = h_c_string(argv[1]);
    int64_t rc = from == NULL || to == NULL ? RC_INVALID : f_result(call(from, to));
    free(from);
    free(to);
    return rc;
}

static int64_t f_rename(const int64_t *argv) {
    return f_two(argv, rename);
}

static int64_t f_symlink(const int64_t *argv) {
    return f_two(argv, symlink);
}

/* Failures of the destination and of its directory. */
enum { F_AT_TARGET = -100, F_AT_DIRECTORY = -200 };

/* Writes all of `from` to `to`. */
static int64_t f_transfer(int from, int to) {
    static char buffer[65536];
    for (;;) {
        ssize_t n = read(from, buffer, sizeof buffer);
        if (n < 0 && errno == EINTR) continue;
        if (n < 0) return f_failure(errno);
        if (n == 0) return 0;
        for (ssize_t done = 0; done < n;) {
            ssize_t w = write(to, buffer + done, (size_t)(n - done));
            if (w < 0 && errno == EINTR) continue;
            if (w < 0) return F_AT_TARGET + f_failure(errno);
            done += w;
        }
    }
}

/* Copies a file with its mode. The copy is a file of its own in the directory of `to` until all of
   it is written, so a failure changes nothing. */
static int64_t f_copy_file(const char *from, const char *to, char *made) {
    const char *name = strrchr(to, '/');
    size_t len = name ? (size_t)(name + 1 - to) : 0;
    memcpy(made, to, len);
    strcpy(made + len, ".copyFileXXXXXX");
    int out = mkstemp(made);
    if (out < 0) return F_AT_DIRECTORY + f_failure(errno);
    fcntl(out, F_SETFD, FD_CLOEXEC);
    int64_t rc = 0;
    struct stat st;
    int in = open(from, O_RDONLY | O_NOCTTY | O_NONBLOCK | O_CLOEXEC);
    if (in < 0) rc = f_failure(errno);
    if (rc == 0 && fstat(in, &st) != 0) rc = f_failure(errno);
    if (rc == 0 && S_ISDIR(st.st_mode)) rc = RC_WRONG_TYPE;
    if (rc == 0) rc = f_transfer(in, out);
    /* As in GHC, a mode that cannot be set is not a failure. */
    if (rc == 0 && fchmod(out, st.st_mode & 07777) != 0) errno = 0;
    if (in >= 0) close(in);
    if (close(out) != 0 && errno != EINTR && rc == 0) rc = F_AT_TARGET + f_failure(errno);
    if (rc == 0 && rename(made, to) != 0) rc = F_AT_TARGET + f_failure(errno);
    if (rc != 0) unlink(made);
    return rc;
}

static int64_t f_copy(const int64_t *argv) {
    char *from = h_c_string(argv[0]), *to = h_c_string(argv[1]);
    char *made = to ? (char *)malloc(strlen(to) + 32) : NULL;
    int64_t rc = from == NULL || made == NULL ? RC_INVALID : f_copy_file(from, to, made);
    free(from);
    free(to);
    free(made);
    return rc;
}

/* The names in a directory, each with a NUL at its end. The result is the number of bytes of all
   names, which are complete if it is not more than the size of the buffer. */
static int64_t f_dir_into(const int64_t *argv) {
    char *path = h_c_string(argv[0]);
    if (path == NULL) return RC_INVALID;
    DIR *dir = opendir(path);
    int64_t rc = dir ? 0 : f_failure(errno);
    free(path);
    if (dir == NULL) return rc;
    struct bytes b = h_first(argv[1], argv[2]);
    for (;;) {
        errno = 0;
        struct dirent *entry = readdir(dir);
        if (entry == NULL) {
            if (errno == EINTR) continue;
            if (errno != 0) rc = f_failure(errno);
            break;
        }
        int64_t len = (int64_t)strlen(entry->d_name) + 1;
        if (rc + len <= b.len) memcpy(b.at + rc, entry->d_name, (size_t)len);
        rc += len;
    }
    closedir(dir);
    return rc;
}

/* Copies out and frees a string that a call made, or NULL with the failure in `errno`. */
static int64_t f_give(char *s, int64_t object, int64_t max) {
    if (s == NULL) return f_failure(errno);
    int64_t len = h_copy_out(s, object, max);
    free(s);
    return len;
}

static int64_t f_readlink_into(const int64_t *argv) {
    char *path = h_c_string(argv[0]);
    if (path == NULL) return RC_INVALID;
    struct bytes b = h_first(argv[1], argv[2]);
    char *target = NULL;
    size_t size = 4096;
    ssize_t n;
    for (;; size *= 2) {
        char *more = (char *)realloc(target, size);
        if (more == NULL) {
            free(target);
            free(path);
            return RC_UNSUPPORTED;
        }
        target = more;
        n = readlink(path, target, size);
        if (n < (ssize_t)size) break;
    }
    int64_t rc = n < 0 ? f_failure(errno) : n;
    if (n >= 0 && n <= b.len) memcpy(b.at, target, (size_t)n);
    free(target);
    free(path);
    return rc;
}

static int64_t f_realpath_into(const int64_t *argv) {
    char *path = h_c_string(argv[0]);
    if (path == NULL) return RC_INVALID;
    char *real = realpath(path, NULL);
    int error = errno;
    free(path);
    errno = error;
    return f_give(real, argv[1], argv[2]);
}

static int64_t f_cwd_into(const int64_t *argv) {
    return f_give(getcwd(NULL, 0), argv[0], argv[1]);
}

/* The home directory of the user in the list of the system. */
static int64_t f_home_into(const int64_t *argv) {
    struct passwd user, *found = NULL;
    char *buffer = NULL;
    int error = ERANGE;
    for (size_t size = 1024; error == ERANGE; size *= 2) {
        char *more = (char *)realloc(buffer, size);
        if (more == NULL) {
            free(buffer);
            return RC_UNSUPPORTED;
        }
        buffer = more;
        error = getpwuid_r(geteuid(), &user, buffer, size, &found);
    }
    int64_t rc = error != 0 ? f_failure(error) : found == NULL ? RC_NOT_FOUND : h_copy_out(user.pw_dir, argv[0], argv[1]);
    free(buffer);
    return rc;
}
#endif
