/* PEAK.1: ptrace PC sampler for the MAIN thread of a child, RUNNING samples only.
 * usage: cpu-profile-samp US OUT_RIPS MAX_SECS cmd args...   (writes ./maps.txt at sample 1000); each OUT line is "monotonic_ns rip"
 * perf is blocked on this host (perf_event_paranoid=4). Derived from target/u1b-prof/samp.c (FL.J1.c.a);
 * differs by: skips the sample when /proc/PID/stat says the thread is not in state R (a thread blocked on
 * the network or a futex is not CPU time), and stops itself after MAX_SECS wall. */
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
#include <signal.h>
#include <string.h>
#include <sys/ptrace.h>
#include <sys/wait.h>
#include <sys/user.h>
#include <time.h>
static char state(pid_t p) {
  char b[64], s[512]; snprintf(b, sizeof b, "/proc/%d/stat", p);
  FILE *f = fopen(b, "r"); if (!f) return '?';
  size_t n = fread(s, 1, sizeof s - 1, f); fclose(f); s[n] = 0;
  char *r = strrchr(s, ')'); return r && r[1] == ' ' ? r[2] : '?';
}
int main(int argc, char **argv) {
  int us = atoi(argv[1]); FILE *o = fopen(argv[2], "w"); double maxs = atof(argv[3]);
  /* PTRACE_SEIZE + PTRACE_INTERRUPT stops only the main thread. The old SIGSTOP approach group-stops
   * every thread and PTRACE_CONT resumes just the traced one, so a multi-threaded child (a render has
   * 36-54 threads) wedged and the profile was of a hung process. */
  int pf[2]; if (pipe(pf)) return 1;
  pid_t p = fork();
  if (!p) { char c; close(pf[1]); if (read(pf[0], &c, 1) < 0) _exit(126); execv(argv[4], argv + 4); _exit(127); }
  close(pf[0]);
  if (ptrace(PTRACE_SEIZE, p, 0, 0)) { perror("seize"); return 1; }
  if (write(pf[1], "x", 1) < 0) return 1;
  int st;
  long n = 0, seen = 0; struct timespec t0; clock_gettime(CLOCK_MONOTONIC, &t0);
  for (;;) {
    struct timespec ts = {0, (long)us * 1000}; nanosleep(&ts, 0);
    struct timespec t1; clock_gettime(CLOCK_MONOTONIC, &t1);
    if ((t1.tv_sec - t0.tv_sec) > maxs) { kill(p, SIGKILL); waitpid(p, &st, __WALL); break; }
    seen++;
    if (state(p) != 'R') continue;
    ptrace(PTRACE_INTERRUPT, p, 0, 0);
    for (;;) {
      if (waitpid(p, &st, __WALL) < 0) goto done;
      if (WIFEXITED(st) || WIFSIGNALED(st)) goto done;
      if ((st >> 16) == PTRACE_EVENT_STOP) {
        struct user_regs_struct r;
        if (ptrace(PTRACE_GETREGS, p, 0, &r) == 0) {
          fprintf(o, "%lld %llx\n", (long long)t1.tv_sec * 1000000000LL + t1.tv_nsec, r.rip); n++; /* PEAK.1.3: CLOCK_MONOTONIC ns, same clock as python time.monotonic() */
          if (n == 1000) { char c[64]; sprintf(c, "cat /proc/%d/maps > maps.txt", p); if (system(c)) {} }
        }
        ptrace(PTRACE_CONT, p, 0, 0); break;
      }
      ptrace(PTRACE_CONT, p, 0, WSTOPSIG(st)); /* a real signal-delivery-stop: pass it on, keep waiting for ours */
    }
  }
done:
  fprintf(stderr, "samples %ld of %ld ticks\n", n, seen); return 0;
}
