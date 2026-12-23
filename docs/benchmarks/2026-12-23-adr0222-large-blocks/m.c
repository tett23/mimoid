#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <dlfcn.h>
#include <unistd.h>
#include <libproc.h>
#include <sys/mman.h>
#include <sys/resource.h>
extern int64_t RUN(int64_t); extern int64_t __mimoid_heap_in_use(void);
static long maps;
void *mmap(void *a,size_t n,int p,int f,int d,off_t o){static void*(*r)(void*,size_t,int,int,int,off_t);if(!r)r=dlsym(RTLD_NEXT,"mmap");maps++;return r(a,n,p,f,d,o);}
int main(int c,char**v){struct rusage_info_v4 a,b;proc_pid_rusage(getpid(),RUSAGE_INFO_V4,(rusage_info_t*)&a);int64_t r=RUN(atoll(v[1]));proc_pid_rusage(getpid(),RUSAGE_INFO_V4,(rusage_info_t*)&b);
struct rusage u;getrusage(RUSAGE_SELF,&u);printf("%lld insns %.3fG maps %ld use %lld rss %.1fMB cpu %.0fms\n",(long long)r,(b.ri_instructions-a.ri_instructions)/1e9,maps,(long long)__mimoid_heap_in_use(),u.ru_maxrss/1048576.,(u.ru_utime.tv_sec+u.ru_stime.tv_sec)*1e3+(u.ru_utime.tv_usec+u.ru_stime.tv_usec)/1e3);return 0;}
