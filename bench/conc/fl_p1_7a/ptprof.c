// FL.P1.7.a: first-touch function profiler. usage: ptprof SYMS OUT -- cmd args...
// SYMS: lines "hexoffset name" (function entries of the unstripped build of cmd). Plants int3 at each entry (once per
// function: the byte is restored on first hit) and appends the name to OUT in first-touch order. Follows threads/forks.
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <fcntl.h>
#include <errno.h>
#include <sys/ptrace.h>
#include <sys/wait.h>
#include <sys/user.h>
#include <signal.h>
typedef struct { unsigned long off; char *name; unsigned char orig; char done; } Sym;
static Sym *S; static size_t N;
static int cmp(const void *a, const void *b) { unsigned long x = ((Sym*)a)->off, y = ((Sym*)b)->off; return x < y ? -1 : x > y; }
static Sym *find(unsigned long off) {
  size_t lo = 0, hi = N;
  while (lo < hi) { size_t m = (lo + hi) / 2; if (S[m].off < off) lo = m + 1; else hi = m; }
  return lo < N && S[lo].off == off ? &S[lo] : NULL;
}
int main(int argc, char **argv) {
  if (argc < 5 || strcmp(argv[3], "--")) { fprintf(stderr, "usage\n"); return 2; }
  FILE *f = fopen(argv[1], "r"); if (!f) { perror("syms"); return 2; }
  size_t cap = 1 << 16; S = malloc(cap * sizeof(Sym)); char line[8192];
  while (fgets(line, sizeof line, f)) {
    char *sp = strchr(line, ' '); if (!sp) continue; *sp = 0; char *nm = sp + 1; nm[strcspn(nm, "\n")] = 0;
    if (N == cap) { cap *= 2; S = realloc(S, cap * sizeof(Sym)); }
    S[N].off = strtoul(line, 0, 16); S[N].name = strdup(nm); S[N].done = 0; N++;
  }
  fclose(f); qsort(S, N, sizeof(Sym), cmp);
  FILE *out = fopen(argv[2], "w"); if (!out) { perror("out"); return 2; }
  pid_t child = fork();
  if (!child) { ptrace(PTRACE_TRACEME, 0, 0, 0); raise(SIGSTOP); execv(argv[4], argv + 4); perror("exec"); _exit(127); }
  int st; waitpid(child, &st, __WALL);
  ptrace(PTRACE_SETOPTIONS, child, 0, PTRACE_O_TRACECLONE | PTRACE_O_TRACEFORK | PTRACE_O_TRACEVFORK | PTRACE_O_TRACEEXEC | PTRACE_O_EXITKILL);
  ptrace(PTRACE_CONT, child, 0, 0);
  waitpid(child, &st, __WALL); // exec event stop
  char path[64]; snprintf(path, sizeof path, "/proc/%d/maps", child);
  char exe[4096]; ssize_t n = readlink("/proc/self/fd/0", exe, 1); (void)n;
  snprintf(path, sizeof path, "/proc/%d/exe", child); n = readlink(path, exe, sizeof exe - 1); exe[n > 0 ? n : 0] = 0;
  snprintf(path, sizeof path, "/proc/%d/maps", child); FILE *m = fopen(path, "r"); unsigned long base = 0; 
  while (fgets(line, sizeof line, m)) { if (strstr(line, exe)) { base = strtoul(line, 0, 16); break; } }
  fclose(m); if (!base) { fprintf(stderr, "no base\n"); return 2; }
  snprintf(path, sizeof path, "/proc/%d/mem", child); int mem = open(path, O_RDWR); if (mem < 0) { perror("mem"); return 2; }
  size_t planted = 0; unsigned char cc = 0xCC;
  for (size_t i = 0; i < N; i++) {
    if (i && S[i].off == S[i-1].off) { S[i].done = 1; continue; }
    if (pread(mem, &S[i].orig, 1, base + S[i].off) != 1) { S[i].done = 1; continue; }
    if (pwrite(mem, &cc, 1, base + S[i].off) != 1) { S[i].done = 1; continue; }
    planted++;
  }
  fprintf(stderr, "ptprof: base %lx planted %zu of %zu\n", base, planted, N);
  ptrace(PTRACE_CONT, child, 0, 0);
  size_t hits = 0; int live = 1;
  while (live > 0) {
    pid_t p = waitpid(-1, &st, __WALL); if (p < 0) break;
    if (WIFEXITED(st) || WIFSIGNALED(st)) { live--; if (p == child) break; continue; }
    int sig = WSTOPSIG(st), ev = st >> 16, inject = 0;
    if (ev == PTRACE_EVENT_CLONE || ev == PTRACE_EVENT_FORK || ev == PTRACE_EVENT_VFORK) { live++; }
    else if (ev == PTRACE_EVENT_EXEC) { ptrace(PTRACE_DETACH, p, 0, 0); live--; continue; }
    else if (sig == SIGTRAP) {
      struct user_regs_struct r;
      if (ptrace(PTRACE_GETREGS, p, 0, &r) == 0) {
        Sym *s = find(r.rip - 1 - base);
        if (s) {
          if (!s->done) { s->done = 1; hits++; fprintf(out, "%s\n", s->name); fflush(out);
            pwrite(mem, &s->orig, 1, base + s->off); }
          r.rip -= 1; ptrace(PTRACE_SETREGS, p, 0, &r);
        } else inject = SIGTRAP;
      }
    } else if (sig == SIGSTOP) inject = 0; else inject = sig;
    ptrace(PTRACE_CONT, p, 0, inject);
  }
  fprintf(stderr, "ptprof: %zu functions touched\n", hits); fclose(out); return 0;
}
