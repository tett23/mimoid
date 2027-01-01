#include <errno.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

static int helper(int argc, char **argv) {
    pid_t pid = fork();
    if (pid < 0) {
        perror("fork");
        return 1;
    }
    if (pid == 0) {
        execv(argv[0], argv);
        int error = errno;
        perror("execv");
        _exit(error == EPERM || error == EACCES ? 20 : 21);
    }
    if (argc && !strcmp(argv[argc - 1], "abandon")) {
        for (int i = 0; i < 200 && access("ready", F_OK); ++i)
            usleep(10000);
        return access("ready", F_OK) != 0;
    }
    int status;
    if (waitpid(pid, &status, 0) < 0 || !WIFEXITED(status))
        return 2;
    return WEXITSTATUS(status);
}

int main(int argc, char **argv) {
    if (argc >= 2 && !strcmp(argv[1], "approved-argv")) {
        FILE *marker = fopen("entry.started", "w");
        if (!marker || fclose(marker))
            return 8;
        const char *fixture = getenv("MIMOID_FIXTURE");
        if (argc != 4 || strcmp(argv[2], "") || strcmp(argv[3], "selected") ||
            !fixture || strcmp(fixture, "approved"))
            return 9;
        if (fork() >= 0 || errno != EPERM)
            return 10;
        return puts("exact child argv") == EOF;
    }
    if (argc >= 3 && !strcmp(argv[1], "helper"))
        return helper(argc - 2, argv + 2);
    if (argc < 2 || strcmp(argv[1], "leaf"))
        return 3;
    if (setsid() >= 0 || errno != EPERM)
        return 4;
    if (setpgid(0, 0) >= 0 || errno != EPERM)
        return 5;

    pid_t ignored;
    char *args[] = {argv[0], "leaf", NULL};
    char *environment[] = {NULL};
    if (posix_spawn(&ignored, argv[0], NULL, NULL, args, environment) != EPERM)
        return 6;

    if (argc > 2) {
        FILE *ready = fopen("ready", "w");
        if (!ready || fclose(ready))
            return 7;
        for (;;)
            pause();
    }
    return puts("approved grandchild") == EOF;
}
