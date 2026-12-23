#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <unistd.h>
#include <libproc.h>
#include <sys/resource.h>
static uint64_t in(void){struct rusage_info_v4 a;proc_pid_rusage(getpid(),RUSAGE_INFO_V4,(rusage_info_t*)&a);return a.ri_instructions;}
#define R(f,n) do{extern int64_t f(int64_t);f(n);uint64_t t=in();int64_t r=f(n);printf("%-16s %lld %llu\n",#f,(long long)r,in()-t);}while(0)
int main(){
#ifdef CYC
R(run_cyclic_ones,CYC);
#else
R(run_sum_loop,3000000);R(run_licm_loop,3000000);R(run_tree_fbip,200);R(run_non_tail,2000);R(run_lazy_unused,5);R(run_list_fbip,200);
#endif
}
