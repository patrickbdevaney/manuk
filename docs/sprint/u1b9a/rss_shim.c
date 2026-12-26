#include <malloc.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
static void dump(const char*tag){FILE*f=fopen("/proc/self/smaps","r");char l[512],name[256]="";long rss;while(fgets(l,sizeof l,f)){unsigned long a,b;char p[8],nm[256];int n=sscanf(l,"%lx-%lx %7s %*s %*s %*s %255s",&a,&b,p,nm);if(n>=3&&strchr(l,'-')&&l[0]!='R'&&(l[0]>='0'&&l[0]<='f')&&strstr(l," r")||strstr(l," -")){if(n==4)snprintf(name,256,"%s",nm);else name[0]=0;}if(!strncmp(l,"Rss:",4)){sscanf(l+4,"%ld",&rss);if(rss>100000)fprintf(stderr,"SMAPS %s %ld kB %s\n",tag,rss,name);}}fclose(f);}
static void*th(void*a){long pg=sysconf(_SC_PAGESIZE);int d=0;for(;;){usleep(200000);FILE*f=fopen("/proc/self/statm","r");long s,r;if(f){if(fscanf(f,"%ld %ld",&s,&r)==2){if(r*pg>5200000000L&&d<1){d++;fprintf(stderr,"MSHIM rss=%ld\n",r*pg);dump("hi");}if(r*pg>3000000000L&&r*pg<3300000000L&&d==0){static int e;if(!e){e=1;fprintf(stderr,"MSHIM3 rss=%ld\n",r*pg);dump("mid");}}}fclose(f);}}return 0;}
__attribute__((constructor)) static void init(){pthread_t t;pthread_create(&t,0,th,0);}
