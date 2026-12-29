/* FL.P1.12: LD_PRELOAD high-watermark heap snapshot. Every live allocation is tracked with its stack; whenever the
 * process's Pss_Anon (minus this tracker's own pages) reaches a new high, a stop-the-world snapshot records the live
 * set, the resident bytes of each chunk (/proc/self/pagemap), /proc/self/smaps and glibc's mallinfo2.
 * The check runs every CHECK_BYTES allocated, before each large free, and from a 1 ms sampler thread.
 * SIGUSR2: write peak.* and now.* into $PEAKHEAP_OUT.
 * Build: gcc -O2 -shared -fPIC -o peakheap.so peakheap.c -ldl -lpthread */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <execinfo.h>
#include <fcntl.h>
#include <malloc.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

extern void *__libc_malloc(size_t), *__libc_calloc(size_t, size_t), *__libc_realloc(void *, size_t), *__libc_memalign(size_t, size_t);
extern void __libc_free(void *);

#define SLOTS (1u << 20)
#define STACKS (1u << 17)
#define DEPTH 24
#define CHECK_BYTES (256 * 1024)
#define BIG_FREE (64 * 1024)
#define STEP_KB 256
#define RANGES 4096
#define PAGES (1u << 22)
#define SMAPS_MAX (4u << 20)

typedef struct { uintptr_t p; uint64_t size; uint32_t stack; } Rec;             /* p: 0 empty, 1 tombstone */
typedef struct { uint64_t hash; uint32_t n; void *pc[DEPTH]; } Stack;
typedef struct { uint64_t addr, req, usable; uint32_t stack; } Snap;
typedef struct { uint64_t a, b, first; } Range;
typedef struct { uint64_t n, n_ranges; long anon_kb; struct mallinfo2 mi; size_t smaps_len; char smaps[SMAPS_MAX + 1]; Range r[RANGES]; uint8_t present[PAGES / 8]; Snap e[SLOTS]; } Image;

static Rec *tab;
static Stack *stacks;
static Image *peak, *now;
static pthread_mutex_t mu = PTHREAD_MUTEX_INITIALIZER;
static __thread int busy __attribute__((tls_model("initial-exec")));
static int ready, pm_fd = -1;
static volatile uint64_t since;
static volatile sig_atomic_t want_dump;
static long best_kb;
static const char *outdir;
static int mutant_miss; /* PEAKHEAP_MUTANT=miss: do not track 1-2 KB allocations; report.py's G2 must go red */

/* Every tracker region is written through at start: its pages are real anon memory from then on, so its share of
 * Pss_Anon is exactly its size (a read-only scan of an untouched page would otherwise map the zero page). */
static struct { uintptr_t a, b; } own[8];
static int n_own;
static long own_total_kb;
static void *map(size_t n) {
  n = (n + 4095) & ~4095ul;
  void *p = mmap(0, n, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
  if (p == MAP_FAILED) _exit(97);
  madvise(p, n, MADV_NOHUGEPAGE);
  memset(p, 0, n);
  own[n_own].a = (uintptr_t)p;
  own[n_own++].b = (uintptr_t)p + n;
  own_total_kb += (long)(n / 1024);
  return p;
}
static long pss_anon_kb(void) {
  char b[2048];
  int fd = open("/proc/self/smaps_rollup", O_RDONLY);
  if (fd < 0) return 0;
  ssize_t n = read(fd, b, sizeof b - 1);
  close(fd);
  if (n <= 0) return 0;
  b[n] = 0;
  char *s = strstr(b, "Pss_Anon:");
  return s ? atol(s + 9) : 0;
}

/* which pages of every rw mapping are present (bit 63 of /proc/self/pagemap); report.py turns this into per-chunk bytes */
static void pages(Image *im) {
  static uint64_t e[4096];
  uint64_t nr = 0, bit = 0;
  memset(im->present, 0, sizeof im->present);
  for (char *l = im->smaps; l && *l; l = strchr(l, '\n'), l = l ? l + 1 : 0) {
    char *end;
    if (!((*l >= '0' && *l <= '9') || (*l >= 'a' && *l <= 'f'))) continue;
    uintptr_t a = strtoul(l, &end, 16);
    if (*end != '-') continue;
    uintptr_t b = strtoul(end + 1, &end, 16);
    if (end[1] != 'r' || end[2] != 'w') continue;
    uint64_t np = (b - a) >> 12;
    if (nr == RANGES || bit + np > PAGES) _exit(96); /* fail loudly, never under-count */
    im->r[nr++] = (Range){a, b, bit};
    for (uint64_t pg = 0; pg < np; pg += 4096) {
      uint64_t k = np - pg < 4096 ? np - pg : 4096;
      if (pread(pm_fd, e, k * 8, (off_t)(((a >> 12) + pg) * 8)) != (ssize_t)(k * 8)) break;
      for (uint64_t i = 0; i < k; i++)
        if (e[i] >> 63 & 1) im->present[(bit + pg + i) / 8] |= 1 << ((bit + pg + i) % 8);
    }
    bit += np;
  }
  im->n_ranges = nr;
}

/* caller holds mu */
static void capture(Image *im, long anon_kb) {
  im->mi = mallinfo2();
  int fd = open("/proc/self/smaps", O_RDONLY);
  size_t len = 0; ssize_t k;
  while (fd >= 0 && len < SMAPS_MAX && (k = read(fd, im->smaps + len, SMAPS_MAX - len)) > 0) len += k;
  if (fd >= 0) close(fd);
  im->smaps_len = len;
  im->smaps[len] = 0;
  pages(im);
  uint64_t n = 0;
  for (size_t i = 0; i < SLOTS; i++) {
    if (!tab[i].p) continue;
    uintptr_t p = tab[i].p;
    size_t u = malloc_usable_size((void *)p);
    /* the 8-byte size word ahead of the user pointer belongs to this chunk */
    im->e[n++] = (Snap){p, tab[i].size, u + 8, tab[i].stack};
  }
  im->n = n;
  im->anon_kb = anon_kb;
}

static void check(void) {
  if (!ready) return;
  if (pss_anon_kb() - own_total_kb <= best_kb + STEP_KB) return;
  busy++;
  pthread_mutex_lock(&mu);
  long raw = pss_anon_kb(), kb = raw - own_total_kb;
  if (kb > best_kb + STEP_KB) { best_kb = kb; capture(peak, raw); }
  pthread_mutex_unlock(&mu);
  busy--;
}

static uint32_t intern(void **pc, int n) {
  uint64_t h = 1469598103934665603ull;
  for (int i = 0; i < n; i++) h = (h ^ (uintptr_t)pc[i]) * 1099511628211ull;
  if (!h) h = 1;
  for (uint32_t i = 0, j = h % STACKS; i < STACKS; i++, j = (j + 1) % STACKS) {
    if (!stacks[j].hash) { stacks[j].hash = h; stacks[j].n = n; memcpy(stacks[j].pc, pc, n * sizeof *pc); return j; }
    if (stacks[j].hash == h) return j;
  }
  _exit(98); /* stack table full: fail loudly, never mis-attribute */
}
static size_t slot_of(uintptr_t p) { return (size_t)((p >> 4) * 0x9E3779B97F4A7C15ull >> 43) % SLOTS; }

static void add(void *p, size_t s) {
  if (!p || busy || !ready || (mutant_miss && s >= 1024 && s < 2048)) return;
  busy++;
  void *bt[DEPTH + 2];
  int n = backtrace(bt, DEPTH + 2) - 2;
  if (n < 0) n = 0;
  pthread_mutex_lock(&mu);
  uint32_t st = intern(bt + 2, n);
  size_t i = 0, j = slot_of((uintptr_t)p);
  for (; i < SLOTS; i++, j = (j + 1) % SLOTS)
    if (!tab[j].p) { tab[j] = (Rec){(uintptr_t)p, s, st}; break; }
  if (i == SLOTS) _exit(99);
  pthread_mutex_unlock(&mu);
  busy--;
  if (__atomic_add_fetch(&since, s, __ATOMIC_RELAXED) >= CHECK_BYTES) { since = 0; check(); }
}
static void del(void *p) {
  if (!p || !ready) return;
  pthread_mutex_lock(&mu);
  size_t i = slot_of((uintptr_t)p);
  while (tab[i].p && tab[i].p != (uintptr_t)p) i = (i + 1) % SLOTS;
  if (tab[i].p) { /* linear-probing delete by backward shift: no tombstones */
    for (size_t j = (i + 1) % SLOTS; tab[j].p; j = (j + 1) % SLOTS) {
      size_t h = slot_of(tab[j].p);
      if (((j - h) & (SLOTS - 1)) >= ((j - i) & (SLOTS - 1))) { tab[i] = tab[j]; i = j; }
    }
    tab[i].p = 0;
  }
  pthread_mutex_unlock(&mu);
}

void *malloc(size_t s) { void *p = __libc_malloc(s); add(p, s); return p; }
void *calloc(size_t a, size_t b) { void *p = __libc_calloc(a, b); add(p, a * b); return p; }
void free(void *p) {
  if (p && !busy && ready && malloc_usable_size(p) >= BIG_FREE) check();
  if (!busy) del(p);
  __libc_free(p);
}
void *realloc(void *q, size_t s) {
  if (q && !busy && ready && malloc_usable_size(q) >= BIG_FREE) check();
  if (!busy) del(q);
  void *p = __libc_realloc(q, s);
  add(p, s);
  return p;
}
void *memalign(size_t a, size_t s) { void *p = __libc_memalign(a, s); add(p, s); return p; }
void *aligned_alloc(size_t a, size_t s) { return memalign(a, s); }
int posix_memalign(void **out, size_t a, size_t s) {
  if (a % sizeof(void *) || (a & (a - 1)) || !a) return EINVAL;
  void *p = memalign(a, s);
  if (!p) return ENOMEM;
  *out = p;
  return 0;
}

static void write_image(const char *tag, Image *im) {
  char path[4096];
  snprintf(path, sizeof path, "%s/%s.smaps", outdir, tag);
  FILE *f = fopen(path, "w");
  if (!f) return;
  fwrite(im->smaps, 1, im->smaps_len, f);
  fclose(f);
  snprintf(path, sizeof path, "%s/%s.live", outdir, tag);
  f = fopen(path, "w");
  if (!f) return;
  fprintf(f, "META anon_kb=%ld own_kb=%ld uordblks=%zu hblkhd=%zu fordblks=%zu arena=%zu n=%lu\n", im->anon_kb, own_total_kb,
          im->mi.uordblks, im->mi.hblkhd, im->mi.fordblks, im->mi.arena, (unsigned long)im->n);
  for (int i = 0; i < n_own; i++) fprintf(f, "OWN %lx %lx\n", (unsigned long)own[i].a, (unsigned long)own[i].b);
  for (uint64_t i = 0; i < im->n_ranges; i++) {
    fprintf(f, "R %lx %lx ", (unsigned long)im->r[i].a, (unsigned long)im->r[i].b);
    for (uint64_t pg = 0, np = (im->r[i].b - im->r[i].a) >> 12; pg < np; pg++) {
      uint64_t bit = im->r[i].first + pg;
      fputc(im->present[bit / 8] >> (bit % 8) & 1 ? '1' : '0', f);
    }
    fputc('\n', f);
  }
  static unsigned char used[STACKS];
  memset(used, 0, sizeof used);
  for (uint64_t i = 0; i < im->n; i++) used[im->e[i].stack] = 1;
  for (uint32_t s = 0; s < STACKS; s++) {
    if (!used[s]) continue;
    fprintf(f, "S %u", s);
    for (uint32_t k = 0; k < stacks[s].n; k++) {
      Dl_info d;
      if (dladdr(stacks[s].pc[k], &d) && d.dli_fname)
        fprintf(f, " %s!%lx", d.dli_fname, (unsigned long)((char *)stacks[s].pc[k] - (char *)d.dli_fbase - 1));
    }
    fprintf(f, "\n");
  }
  for (uint64_t i = 0; i < im->n; i++)
    fprintf(f, "A %lx %lu %lu %u\n", (unsigned long)im->e[i].addr, (unsigned long)im->e[i].req, (unsigned long)im->e[i].usable, im->e[i].stack);
  fclose(f);
}

static void *sampler(void *a) {
  busy = 1;
  for (;;) {
    usleep(2000);
    check();
    if (want_dump) {
      pthread_mutex_lock(&mu);
      long raw = pss_anon_kb();
      capture(now, raw);
      write_image("peak", peak);
      write_image("now", now);
      pthread_mutex_unlock(&mu);
      char path[4096];
      snprintf(path, sizeof path, "%s/done", outdir);
      close(open(path, O_CREAT | O_WRONLY, 0600));
      want_dump = 0;
    }
  }
  return a;
}
static void on_usr2(int s) { want_dump = s != 0; }

__attribute__((constructor)) static void start(void) {
  outdir = getenv("PEAKHEAP_OUT");
  if (!outdir) return;
  mutant_miss = getenv("PEAKHEAP_MUTANT") != 0;
  busy = 1;
  tab = map(SLOTS * sizeof(Rec));
  stacks = map(STACKS * sizeof(Stack));
  peak = map(sizeof(Image));
  now = map(sizeof(Image));
  pm_fd = open("/proc/self/pagemap", O_RDONLY);
  void *warm[4];
  backtrace(warm, 4);
  signal(SIGUSR2, on_usr2);
  pthread_t t;
  pthread_create(&t, 0, sampler, 0);
  ready = 1;
  busy = 0;
}
