#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <signal.h>
#include <sys/ptrace.h>
#include <sys/wait.h>
#include <sys/user.h>
#include <time.h>
#include <errno.h>
/* Same output format as samp3 (rip, then 128 stack words) for each on-CPU sample of the MAIN thread.
   Uses PTRACE_SEIZE + PTRACE_INTERRUPT on the main thread only: no SIGSTOP to the whole group, so the
   other threads are never group-stopped (samp3 left 39 tokio threads stuck in do_signal_stop). The
   state is read from /proc/<pid>/stat first and the process is only interrupted when it is 'R'. */
int main(int argc,char**argv){
  int us=atoi(argv[1]); FILE*o=fopen(argv[2],"w");
  pid_t p=fork();
  if(!p){ raise(SIGSTOP); execv(argv[3],argv+3); _exit(127);}
  int st;
  waitpid(p,&st,WUNTRACED);
  if(ptrace(PTRACE_SEIZE,p,0,PTRACE_O_TRACEEXEC|PTRACE_O_EXITKILL)<0){perror("seize");return 1;}
  kill(p,SIGCONT);
  for(;;){
    if(waitpid(p,&st,0)<0) return 1;
    if(WIFEXITED(st)||WIFSIGNALED(st)) return 1;
    if(WIFSTOPPED(st) && (st>>16)==PTRACE_EVENT_EXEC) break;
    int sig=WSTOPSIG(st); ptrace(PTRACE_CONT,p,0,(sig==SIGTRAP||sig==SIGSTOP)?0:sig);
  }
  ptrace(PTRACE_CONT,p,0,0);
  long n=0, all=0; int maps=0; unsigned long lo=0,hi=0;
  char path[64], buf[512];
  sprintf(path,"/proc/%d/stat",p);
  for(;;){
    struct timespec ts={0,us*1000}; nanosleep(&ts,0);
    FILE*s=fopen(path,"r"); char state='?';
    if(s){ if(fgets(buf,sizeof buf,s)){ char*q=strrchr(buf,')'); if(q) state=q[2]; } fclose(s); }
    if(state!='R'){ if(state=='Z'||state=='X') break; continue; }
    all++;
    if(ptrace(PTRACE_INTERRUPT,p,0,0)<0) break;
    if(waitpid(p,&st,0)<0) break;
    if(WIFEXITED(st)||WIFSIGNALED(st)) break;
    struct user_regs_struct r;
    if(WIFSTOPPED(st) && ptrace(PTRACE_GETREGS,p,0,&r)==0){
      if(!hi && n>=50){ char c[96]; sprintf(c,"/proc/%d/maps",p); FILE*m=fopen(c,"r"); char l[512]; while(m&&fgets(l,512,m)){ if(strstr(l," r-xp ")&&strstr(l,argv[3])){ sscanf(l,"%lx-%lx",&lo,&hi); break;} } if(m)fclose(m); }
      fprintf(o,"%llx",r.rip);
      for(int k=0;k<12288;k++){ errno=0; long w=ptrace(PTRACE_PEEKDATA,p,(void*)(r.rsp+8*k),0); if(errno) break; if(hi&&(unsigned long)w>=lo&&(unsigned long)w<hi) fprintf(o," %lx",w); }
      fprintf(o,"\n"); n++;
      if(!maps && n==300){ char c[96]; sprintf(c,"cat /proc/%d/maps > maps.txt",p); if(system(c)){} maps=1; }
    }
    int sig=WSTOPSIG(st); int pass=(sig==SIGTRAP||(st>>16)==PTRACE_EVENT_STOP)?0:sig;
    ptrace(PTRACE_CONT,p,0,pass);
  }
  fprintf(stderr,"TEXT %lx %lx\n",lo,hi); fprintf(stderr,"on-cpu samples %ld of %ld\n",n,all); fclose(o); return 0;
}
