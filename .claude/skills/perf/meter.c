// Runs a command with its output thrown away, and prints: exit code, wall ms, peak KB, million instructions.
// It is small on purpose: a child's peak memory includes that of the process that started it.
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#ifdef __linux__
#include <linux/perf_event.h>
#include <sys/syscall.h>
#endif

// Counts user-space instructions of `pid` from its exec on. -1 when the machine doesn't allow it.
static int count(pid_t pid) {
#ifdef __linux__
    struct perf_event_attr a;
    memset(&a, 0, sizeof a);
    a.type = PERF_TYPE_HARDWARE;
    a.size = sizeof a;
    a.config = PERF_COUNT_HW_INSTRUCTIONS;
    a.disabled = a.enable_on_exec = a.inherit = a.exclude_kernel = a.exclude_hv = 1;
    return syscall(SYS_perf_event_open, &a, pid, -1, -1, 0);
#else
    (void)pid;
    return -1;
#endif
}

int main(int argc, char **argv) {
    int gate[2];
    if (argc < 2 || pipe(gate)) return 2;
    pid_t pid = fork();
    if (pid == 0) {
        char go;
        close(gate[1]);
        if (read(gate[0], &go, 1) != 1) _exit(126);
        int null = open("/dev/null", O_WRONLY);
        dup2(null, 1);
        dup2(null, 2);
        execv(argv[1], argv + 1);
        _exit(127);
    }
    int counter = count(pid), status;
    struct timespec a, b;
    struct rusage u;
    long long n = 0;
    clock_gettime(CLOCK_MONOTONIC, &a);
    if (write(gate[1], "x", 1) != 1 || wait4(pid, &status, 0, &u) != pid) return 2;
    clock_gettime(CLOCK_MONOTONIC, &b);
    if (counter < 0 || read(counter, &n, sizeof n) != sizeof n) n = 0;
#ifdef __APPLE__
    u.ru_maxrss /= 1024;  // Bytes there, KB elsewhere.
#endif
    printf("%d %.3f %ld %.3f\n", WIFEXITED(status) ? WEXITSTATUS(status) : 128, (b.tv_sec - a.tv_sec) * 1e3 + (b.tv_nsec - a.tv_nsec) / 1e6, (long)u.ru_maxrss, n / 1e6);
}
