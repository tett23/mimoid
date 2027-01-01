#define _POSIX_C_SOURCE 200809L

#include "../../../../languages/ocaml/src/expect_capture.h"

#include <assert.h>
#include <errno.h>
#include <spawn.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

static int fail_replacement_fd = -1;

static int checked_dup2(int from, int to)
{
    if (to == fail_replacement_fd) {
        fail_replacement_fd = -1;
        errno = EIO;
        return -1;
    }
    return dup2(from, to);
}

/* Inject one failing system call while exercising the production rollback. */
#define dup2 checked_dup2
#include "../../../../languages/ocaml/src/expect_capture.c"
#undef dup2

static void root_adr0369_i2_a1_captures_between_checkpoints(void)
{
    FILE *output = tmpfile();
    assert(output != NULL);
    const int fd = fileno(output);
    assert(mimoid_ocaml_expect_begin(fd) == 0);
    assert(mimoid_ocaml_expect_position() == 0);
    assert(mimoid_ocaml_expect_position() == 0);
    assert(fputs("out", stdout) >= 0);
    assert(mimoid_ocaml_expect_position() == 3);
    assert(fputs("err", stderr) >= 0);
    assert(mimoid_ocaml_expect_position() == 6);
    assert(mimoid_ocaml_expect_finish() == 0);

    char bytes[6];
    assert(pread(fd, bytes, sizeof bytes, 0) == (ssize_t)sizeof bytes);
    assert(memcmp(bytes, "outerr", sizeof bytes) == 0);
    assert(fclose(output) == 0);
}

static void root_adr0369_i1_a2_restores_descriptors_on_error(void)
{
    FILE *original = tmpfile();
    FILE *capture = tmpfile();
    assert(original != NULL && capture != NULL);
    int saved_stdout = dup(STDOUT_FILENO);
    assert(saved_stdout >= 0);
    assert(dup2(fileno(original), STDOUT_FILENO) >= 0);

    fail_replacement_fd = STDERR_FILENO;
    assert(mimoid_ocaml_expect_begin(fileno(capture)) == -1);
    assert(errno == EIO);
    assert(fputs("restored", stdout) >= 0);
    assert(fflush(stdout) == 0);

    char bytes[8];
    assert(pread(fileno(original), bytes, sizeof bytes, 0) == (ssize_t)sizeof bytes);
    assert(memcmp(bytes, "restored", sizeof bytes) == 0);

    assert(mimoid_ocaml_expect_begin(fileno(capture)) == 0);
    assert(mimoid_ocaml_expect_begin(fileno(capture)) == -1);
    assert(errno == EBUSY);
    assert(mimoid_ocaml_expect_finish() == 0);
    assert(dup2(saved_stdout, STDOUT_FILENO) >= 0);
    assert(close(saved_stdout) == 0);
    assert(fclose(original) == 0);
    assert(fclose(capture) == 0);
}

static void root_adr0369_i1_a2_stops_after_failed_restoration(void)
{
    FILE *capture = tmpfile();
    assert(capture != NULL);
    int original_stderr = dup(STDERR_FILENO);
    assert(original_stderr >= 0);

    assert(mimoid_ocaml_expect_begin(fileno(capture)) == 0);
    fail_replacement_fd = STDERR_FILENO;
    assert(mimoid_ocaml_expect_finish() == -1);
    assert(errno == EIO);
    assert(mimoid_ocaml_expect_begin(fileno(capture)) == -1);
    assert(errno == EIO);

    assert(dup2(original_stderr, STDERR_FILENO) >= 0);
    assert(close(original_stderr) == 0);
    assert(fclose(capture) == 0);
}

static void run_writer(char *executable)
{
    char *const argv[] = {executable, NULL};
    char *const environment[] = {NULL};
    pid_t child;
    assert(posix_spawn(&child, executable, NULL, NULL, argv, environment) == 0);
    int status;
    assert(waitpid(child, &status, 0) == child);
    assert(WIFEXITED(status) && WEXITSTATUS(status) == 0);
}

static void root_adr0369_i2_captures_native_ocaml_writers(char *out, char *err)
{
    FILE *capture = tmpfile();
    assert(capture != NULL);
    const int fd = fileno(capture);
    assert(mimoid_ocaml_expect_begin(fd) == 0);
    run_writer(out);
    assert(mimoid_ocaml_expect_position() == 3);
    run_writer(err);
    assert(mimoid_ocaml_expect_position() == 6);
    assert(mimoid_ocaml_expect_finish() == 0);

    char bytes[6];
    assert(pread(fd, bytes, sizeof bytes, 0) == (ssize_t)sizeof bytes);
    assert(memcmp(bytes, "outerr", sizeof bytes) == 0);
    assert(fclose(capture) == 0);
}

int main(int argc, char **argv)
{
    assert(argc == 1 || argc == 3);
    root_adr0369_i2_a1_captures_between_checkpoints();
    root_adr0369_i1_a2_restores_descriptors_on_error();
    if (argc == 3) {
        root_adr0369_i2_captures_native_ocaml_writers(argv[1], argv[2]);
    }
    root_adr0369_i1_a2_stops_after_failed_restoration();
    return 0;
}
