#define _GNU_SOURCE
#include <dlfcn.h>
#include <execinfo.h>
#include <malloc.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <pthread.h>
#include <unistd.h>
#define TH 16384
#define N (1<<20)
#define D 10
typedef struct{void*p;size_t sz;void*bt[D];int n;}E;
static E tab[N]; static pthread_mutex_t mu=PTHREAD_MUTEX_INITIALIZER;
static __thread int busy;
static void*(*rm)(size_t);static void(*rf)(void*);static void*(*rr)(void*,size_t);static void*(*rc)(size_t,size_t);
static char boot[65536];static size_t bo;
static void init(){ if(rm)return; rm=dlsym(RTLD_NEXT,"malloc"); rf=dlsym(RTLD_NEXT,"free"); rr=dlsym(RTLD_NEXT,"realloc"); rc=dlsym(RTLD_NEXT,"calloc");}
static void add(void*p,size_t s){ if(!p||s<TH||busy)return; busy=1; void*bt[D+3];int n=backtrace(bt,D+3);
 pthread_mutex_lock(&mu); size_t h=((size_t)p>>4)%N; for(int i=0;i<N;i++){E*e=&tab[(h+i)%N]; if(!e->p||e->p==(void*)1){e->p=p;e->sz=s;e->n=n>3?n-3:0;memcpy(e->bt,bt+3,sizeof(void*)*e->n);break;}}
 pthread_mutex_unlock(&mu); busy=0;}
static void del(void*p){ if(!p)return; pthread_mutex_lock(&mu); size_t h=((size_t)p>>4)%N; for(int i=0;i<N;i++){E*e=&tab[(h+i)%N]; if(e->p==p){e->p=(void*)1;break;} if(!e->p)break;} pthread_mutex_unlock(&mu);}
void*malloc(size_t s){ if(!rm){ if(bo+s+16>sizeof boot)return 0; void*r=boot+bo;bo+=(s+15)&~15;return r;} void*p=rm(s);add(p,s);return p;}
void*calloc(size_t a,size_t b){ if(!rc){void*r=malloc(a*b);memset(r,0,a*b);return r;} void*p=rc(a,b);add(p,a*b);return p;}
void*realloc(void*q,size_t s){ if((char*)q>=boot&&(char*)q<boot+sizeof boot){void*r=malloc(s);memcpy(r,q,s);return r;} if(q)del(q); void*p=rr(q,s);add(p,s);return p;}
void free(void*p){ if((char*)p>=boot&&(char*)p<boot+sizeof boot)return; if(!rf)return; del(p); rf(p);}
static int cmp(const void*a,const void*b){return ((size_t*)b)[0]>((size_t*)a)[0]?1:-1;}
static volatile int flag;static void sig(int s){flag=1;}
static void dump(){ busy=1; FILE*f=fopen("/tmp/live.txt","w"); pthread_mutex_lock(&mu);
 size_t tot=0; for(int i=0;i<N;i++) if(tab[i].p>(void*)1){ tot+=tab[i].sz; fprintf(f,"%zu",tab[i].sz); for(int k=0;k<tab[i].n;k++){Dl_info d; if(dladdr(tab[i].bt[k],&d)&&d.dli_fbase) fprintf(f," %s:%lx",strrchr(d.dli_fname,'/')?strrchr(d.dli_fname,'/')+1:d.dli_fname,(unsigned long)((char*)tab[i].bt[k]-(char*)d.dli_fbase)); else fprintf(f," ?");} fprintf(f,"\n");}
 fprintf(f,"TOTAL %zu\n",tot); pthread_mutex_unlock(&mu); fclose(f); busy=0;}
static void*th(void*a){busy=1;for(;;){usleep(50000);if(flag){flag=0;dump();}}return 0;}
__attribute__((constructor)) static void c(){init();signal(SIGUSR1,sig);pthread_t t;pthread_create(&t,0,th,0);}
