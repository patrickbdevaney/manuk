// LD_PRELOAD live-bytes-by-site counter for allocations >= MINSZ. Dumps when RSS crosses each 500MB step.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <execinfo.h>
#include <malloc.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>
#ifndef MINSZ
#define MINSZ 1024
#endif
#define NSLOT (1u<<24)
#define NSITE 65536
#define DEPTH 12
typedef struct { uintptr_t p; uint32_t site; uint32_t sz; } slot_t;
typedef struct { void* pc[DEPTH]; long live; long cnt; uint64_t h; } site_t;
static slot_t* tab; static site_t* sites; static pthread_mutex_t mu = PTHREAD_MUTEX_INITIALIZER;
static __thread int busy; static int ready;
static void* (*r_malloc)(size_t); static void (*r_free)(void*); static void* (*r_calloc)(size_t,size_t); static void* (*r_realloc)(void*,size_t);
static long live_all, live_big;
static long szc[40], szn[40];
static char boot[1<<16]; static size_t bootn;
static void init(void){ if(ready) return; r_malloc=dlsym(RTLD_NEXT,"malloc"); r_free=dlsym(RTLD_NEXT,"free"); r_calloc=dlsym(RTLD_NEXT,"calloc"); r_realloc=dlsym(RTLD_NEXT,"realloc");
  tab=mmap(0,sizeof(slot_t)*NSLOT,PROT_READ|PROT_WRITE,MAP_PRIVATE|MAP_ANONYMOUS|MAP_NORESERVE,-1,0);
  sites=mmap(0,sizeof(site_t)*NSITE,PROT_READ|PROT_WRITE,MAP_PRIVATE|MAP_ANONYMOUS|MAP_NORESERVE,-1,0);
  void* b[4]; busy=1; backtrace(b,4); busy=0; ready=1; }
static int cls(size_t n){int c=0; while(n>1){n>>=1;c++;} return c;}
static void rec(void* p,size_t req){ if(!p) return; size_t u=malloc_usable_size(p); int c=cls(u); __atomic_add_fetch(&live_all,u,__ATOMIC_RELAXED); __atomic_add_fetch(&szc[c],u,__ATOMIC_RELAXED); __atomic_add_fetch(&szn[c],1,__ATOMIC_RELAXED);
  if(u<MINSZ||busy) return; busy=1; void* raw[40]; int rn=backtrace(raw,40); void* bt[DEPTH+2]; int n=2; bt[0]=bt[1]=0; for(int i=2;i<rn&&n<DEPTH+2;i++){ if(n>2&&bt[n-1]==raw[i]) continue; bt[n++]=raw[i]; } uint64_t h=1469598103934665603ULL; for(int i=2;i<n;i++){h^=(uintptr_t)bt[i]; h*=1099511628211ULL;}
  pthread_mutex_lock(&mu); uint32_t si=h%NSITE; while(sites[si].h&&sites[si].h!=h) si=(si+1)%NSITE; if(!sites[si].h){sites[si].h=h; for(int i=2;i<n;i++) sites[si].pc[i-2]=bt[i];}
  sites[si].live+=u; sites[si].cnt++; live_big+=u; uint32_t k=((uintptr_t)p>>4)*2654435761u%NSLOT; while(tab[k].p) k=(k+1)%NSLOT; tab[k].p=(uintptr_t)p; tab[k].site=si; tab[k].sz=u>0xffffffffu?0xffffffffu:u;
  pthread_mutex_unlock(&mu); busy=0; }
static void unrec(void* p){ if(!p||!ready) return; size_t u=malloc_usable_size(p); __atomic_sub_fetch(&live_all,u,__ATOMIC_RELAXED); int c=cls(u); __atomic_sub_fetch(&szc[c],u,__ATOMIC_RELAXED); __atomic_sub_fetch(&szn[c],1,__ATOMIC_RELAXED);
  if(u<MINSZ) return; pthread_mutex_lock(&mu); uint32_t k=((uintptr_t)p>>4)*2654435761u%NSLOT; while(tab[k].p&&tab[k].p!=(uintptr_t)p) k=(k+1)%NSLOT;
  if(tab[k].p){ sites[tab[k].site].live-=tab[k].sz; sites[tab[k].site].cnt--; live_big-=tab[k].sz; tab[k].p=1; /* tombstone */ } pthread_mutex_unlock(&mu); }
void* malloc(size_t n){ if(!ready){ if(!r_malloc){ if(!bootn&&0){} static int in; if(!in){in=1; init(); in=0; goto go;} void* r=boot+bootn; bootn+=(n+15)&~15; return r; } } go: { void* p=r_malloc(n); rec(p,n); return p; } }
void free(void* p){ if((char*)p>=boot&&(char*)p<boot+sizeof boot) return; if(!ready){ if(r_free) r_free(p); return;} unrec(p); r_free(p); }
void* calloc(size_t a,size_t b){ if(!ready){ if(!r_calloc){ void* r=boot+bootn; bootn+=(a*b+15)&~15; memset(r,0,a*b); return r; } } void* p=r_calloc(a,b); rec(p,a*b); return p; }
void* realloc(void* o,size_t n){ if((char*)o>=boot&&(char*)o<boot+sizeof boot){ void* p=malloc(n); memcpy(p,o,n<sizeof boot?n:0); return p; } if(!ready) return r_realloc(o,n); unrec(o); void* p=r_realloc(o,n); rec(p,n); return p; }
static void dump(long rss){ struct mallinfo2 mi=mallinfo2(); fprintf(stderr,"HS rss=%ld live_all=%ld live_ge1k=%ld arena=%zu fordblks=%zu hblkhd=%zu\n",rss,live_all,live_big,mi.arena,mi.fordblks,mi.hblkhd);
  for(int c=0;c<40;c++) if(szc[c]>10000000) fprintf(stderr,"HS cls 2^%d live=%ld n=%ld\n",c,szc[c],szn[c]);
  pthread_mutex_lock(&mu); for(int r=0;r<12;r++){ int bi=-1; long bl=0; for(int i=0;i<NSITE;i++) if(sites[i].h&&sites[i].live>bl){bl=sites[i].live;bi=i;} if(bi<0||bl<20000000) break; fprintf(stderr,"HS site live=%ld n=%ld :",bl,sites[bi].cnt); for(int j=0;j<DEPTH;j++) fprintf(stderr," %p",sites[bi].pc[j]); fprintf(stderr,"\n"); long sv=sites[bi].live; sites[bi].live=-sv; sites[bi].cnt=-sites[bi].cnt; }
  for(int i=0;i<NSITE;i++) if(sites[i].h&&sites[i].live<0){sites[i].live=-sites[i].live; sites[i].cnt=-sites[i].cnt;}
  pthread_mutex_unlock(&mu); }
static void* th(void* a){ busy=1; long pg=sysconf(_SC_PAGESIZE); long next=1000000000L; for(;;){ usleep(100000); FILE*f=fopen("/proc/self/statm","r"); long s,r; if(f){ if(fscanf(f,"%ld %ld",&s,&r)==2 && r*pg>next){ next=r*pg+500000000L; dump(r*pg);} fclose(f);} } return 0; }
__attribute__((constructor)) static void ctor(){ init(); pthread_t t; pthread_create(&t,0,th,0); FILE*m=fopen("/proc/self/maps","r"); char l[400]; while(fgets(l,400,m)) if(strstr(l,"/manuk")&&strstr(l," r-xp")==0){ fprintf(stderr,"HS base %s",l); break;} fclose(m);} 
