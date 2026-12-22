/* Usage: steps <program> [argument...]
 * Runs the program one instruction at a time and prints how many it took on standard error. For
 * Linux machines whose performance counters are not available. */
#include <signal.h>
#include <stdio.h>
#include <sys/ptrace.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc < 2) {
        return 2;
    }
    const pid_t child = fork();
    if (child < 0) {
        perror("fork");
        return 1;
    }
    if (child == 0) {
        ptrace(PTRACE_TRACEME, 0, NULL, NULL);
        execv(argv[1], argv + 1);
        perror(argv[1]);
        _exit(127);
    }
    long long steps = 0;
    int status;
    while (waitpid(child, &status, 0) == child && WIFSTOPPED(status)) {
        const int sig = WSTOPSIG(status);
        steps++;
        if (ptrace(PTRACE_SINGLESTEP, child, NULL, (void *)(long)(sig == SIGTRAP ? 0 : sig)) != 0) {
            perror("ptrace");
            return 1;
        }
    }
    fprintf(stderr, "%lld\n", steps);
    return WIFEXITED(status) ? WEXITSTATUS(status) : 1;
}
