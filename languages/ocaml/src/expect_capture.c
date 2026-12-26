#define _POSIX_C_SOURCE 200809L

#include "expect_capture.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <sys/stat.h>
#include <unistd.h>

static int saved_stdout = -1;
static int saved_stderr = -1;
static int capture_active;
static int capture_unusable;

static int fail(int error)
{
    errno = error;
    return -1;
}

static int duplicate_to(int from, int to)
{
    int result;
    do {
        result = dup2(from, to);
    } while (result < 0 && errno == EINTR);
    return result;
}

int mimoid_ocaml_expect_flush(void)
{
    const int output_error = fflush(stdout) == EOF ? errno : 0;
    const int error_error = fflush(stderr) == EOF ? errno : 0;
    const int error = output_error != 0 ? output_error : error_error;
    return error != 0 ? fail(error) : 0;
}

static void close_saved(void)
{
    if (saved_stdout >= 0) {
        close(saved_stdout);
        saved_stdout = -1;
    }
    if (saved_stderr >= 0) {
        close(saved_stderr);
        saved_stderr = -1;
    }
}

int mimoid_ocaml_expect_begin(int output_fd)
{
    if (capture_unusable) {
        return fail(EIO);
    }
    if (capture_active) {
        return fail(EBUSY);
    }
    if (output_fd <= STDERR_FILENO) {
        return fail(EBADF);
    }
    struct stat output;
    if (fstat(output_fd, &output) < 0) {
        return -1;
    }
    if (!S_ISREG(output.st_mode)) {
        return fail(EINVAL);
    }
    const int flags = fcntl(output_fd, F_GETFL);
    if (flags < 0) {
        return -1;
    }
    if ((flags & O_ACCMODE) == O_RDONLY) {
        return fail(EBADF);
    }
    if (mimoid_ocaml_expect_flush() < 0) {
        return -1;
    }

    saved_stdout = fcntl(STDOUT_FILENO, F_DUPFD_CLOEXEC, STDERR_FILENO + 1);
    if (saved_stdout < 0) {
        return -1;
    }
    saved_stderr = fcntl(STDERR_FILENO, F_DUPFD_CLOEXEC, STDERR_FILENO + 1);
    if (saved_stderr < 0 || duplicate_to(output_fd, STDOUT_FILENO) < 0) {
        const int error = errno;
        close_saved();
        return fail(error);
    }
    if (duplicate_to(output_fd, STDERR_FILENO) < 0) {
        const int error = errno;
        if (duplicate_to(saved_stdout, STDOUT_FILENO) < 0) {
            capture_unusable = 1;
        }
        close_saved();
        return fail(error);
    }
    capture_active = 1;
    return 0;
}

int mimoid_ocaml_expect_finish(void)
{
    if (!capture_active) {
        return fail(EINVAL);
    }
    const int flush_error = mimoid_ocaml_expect_flush() < 0 ? errno : 0;
    const int output_error =
        duplicate_to(saved_stdout, STDOUT_FILENO) < 0 ? errno : 0;
    const int error_error =
        duplicate_to(saved_stderr, STDERR_FILENO) < 0 ? errno : 0;
    close_saved();
    capture_active = 0;

    if (output_error != 0 || error_error != 0) {
        capture_unusable = 1;
        return fail(output_error != 0 ? output_error : error_error);
    }
    return flush_error != 0 ? fail(flush_error) : 0;
}

int64_t mimoid_ocaml_expect_position(void)
{
    if (!capture_active) {
        return fail(EINVAL);
    }
    if (mimoid_ocaml_expect_flush() < 0) {
        return -1;
    }
    return lseek(STDOUT_FILENO, 0, SEEK_CUR);
}
