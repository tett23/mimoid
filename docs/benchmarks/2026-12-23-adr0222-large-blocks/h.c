#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <dlfcn.h>
#include <pthread.h>
#include <unistd.h>
#include <libproc.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <mach/mach.h>
typedef int64_t i64; typedef uint64_t u64;
extern void *__mimoid_alloc(i64); extern void *__mimoid_alloc_uninit(i64); extern void __mimoid_drop(void*);
extern i64 __mimoid_heap_in_use(void); extern void __mimoid_reset_heap(void); extern i64 run_id(i64); extern i64 __mimoid_get_error(void);
static volatile long maps, unmaps;
void *mmap(void *a,size_t n,int p,int f,int d,off_t o){static void*(*r)(void*,size_t,int,int,int,off_t);if(!r)r=dlsym(RTLD_NEXT,"mmap");__sync_fetch_and_add(&maps,1);return r(a,n,p,f,d,o);}
int munmap(void*a,size_t n){static int(*r)(void*,size_t);if(!r)r=dlsym(RTLD_NEXT,"munmap");__sync_fetch_and_add(&unmaps,1);return r(a,n);}
static u64 insns(void){struct rusage_info_v4 r;proc_pid_rusage(getpid(),RUSAGE_INFO_V4,(rusage_info_t*)&r);return r.ri_instructions;}
static double fp(void){task_vm_info_data_t t;mach_msg_type_number_t c=TASK_VM_INFO_COUNT;task_info(mach_task_self(),TASK_VM_INFO,(task_info_t)&t,&c);return t.phys_footprint/1048576.0;}
static u64 rs=88172645463325252ULL; static __thread u64 trs; static u64 rnd(u64*s){*s^=*s<<13;*s^=*s>>7;*s^=*s<<17;return *s;}
// a cell of a leaf: rc = 1, a string tag set by the caller
extern int TAG; int TAG;
static void*mk(i64 n){int*p=__mimoid_alloc(n);if(!p)return 0;p[0]=1;p[1]=TAG;((i64*)p)[1]=0;return p;}
static int bad;
#define CK(c,...) do{if(!(c)){if(bad++<8){printf("BAD %d: ",__LINE__);printf(__VA_ARGS__);puts("");}}}while(0)
static void zero(char*p,i64 n){for(i64 i=0;i<n;i++)if(p[i]){CK(0,"not zero size %lld at %lld",n,i);return;}}
static void mix(u64 seed,int steps,int live){char**v=calloc(live,8);i64*z=calloc(live,8);unsigned char*k=calloc(live,1);trs=seed;
 for(int s=0;s<steps;s++){int i=rnd(&trs)%live;if(v[i]){for(i64 j=16;j<z[i];j+=(z[i]>4000?61:1))if((unsigned char)v[i][j]!=k[i]){CK(0,"content %lld",z[i]);break;}CK((unsigned char)v[i][z[i]-1]==k[i]||z[i]<=16,"tail %lld",z[i]);__mimoid_drop(v[i]);v[i]=0;}
  else{i64 n=16+(rnd(&trs)%(rnd(&trs)%4==0?100000:rnd(&trs)%2?3000:300));char*p=__mimoid_alloc(n);CK(((u64)p&15)==0||n<=256,"align");zero(p,n);k[i]=1+rnd(&trs)%255;memset(p+16,k[i],n-16);((int*)p)[0]=1;((int*)p)[1]=TAG;((i64*)p)[1]=0;v[i]=p;z[i]=n;}}
 for(int i=0;i<live;i++)if(v[i])__mimoid_drop(v[i]);free(v);free(z);free(k);}
static void*th(void*a){mix((u64)a*7919+3,100000,300);return 0;}
int main(int c,char**a){TAG=atoi(a[1]);char*m=a[2];i64 n=c>3?atoll(a[3]):0;
 if(!strcmp(m,"pair")){for(int i=0;i<1000;i++)__mimoid_drop(mk(n));long m0=maps;u64 t=insns();int it=20000;for(int i=0;i<it;i++){char*p=mk(n);for(i64 j=4096;j<n;j+=4096)*(i64*)(p+j)=j;__mimoid_drop(p);}t=insns()-t;printf("%lld %llu maps %ld\n",n,t/it,maps-m0);}
 else if(!strcmp(m,"amp")){i64 cnt=atoll(a[4]);void**v=malloc(8*cnt);for(int r=0;r<3;r++){for(i64 i=0;i<cnt;i++)v[i]=mk(n);for(i64 i=0;i<cnt;i++)__mimoid_drop(v[i]);}long m0=maps;u64 t=insns();int R=50;for(int r=0;r<R;r++){for(i64 i=0;i<cnt;i++)v[i]=mk(n);for(i64 i=0;i<cnt;i++)__mimoid_drop(v[(i*7+r)%cnt]);}t=insns()-t;printf("size %lld count %lld = %.1f MB: %llu insns/pair, %.2f maps/round, footprint %.1f\n",n,cnt,n*cnt/1048576.,t/(R*cnt),(maps-m0)/(double)R,fp());}
 else if(!strcmp(m,"mix")){mix(12345,1000000,500);printf("bad %d use %lld maps %ld unmaps %ld fp %.1f\n",bad,__mimoid_heap_in_use(),maps,unmaps,fp());}
 else if(!strcmp(m,"mt")){pthread_t t[4];for(long i=0;i<4;i++)pthread_create(&t[i],0,th,(void*)(i+1));for(int i=0;i<4;i++)pthread_join(t[i],0);printf("bad %d use %lld maps %ld unmaps %ld\n",bad,__mimoid_heap_in_use(),maps,unmaps);}
 else if(!strcmp(m,"other")){/* fill every cache and list, then alternate one pair per class */static void*v[40000];int k=0;for(i64 z=300;z<=65536;z=z*5/4)for(int i=0;i<(z>4096?60:400);i++)v[k++]=mk(z);while(k)__mimoid_drop(v[--k]);double f=fp();long m0=maps;for(int r=0;r<20000;r++){__mimoid_drop(mk(300+(r*3571LL)%65000));}printf("alternate maps %ld fp %.1f\n",maps-m0,f);
  for(int r=0;r<3000;r++){static void*x[64][17];for(int c=0;c<32;c++){i64 z=((c%4+5LL)<<(6+c/4));for(int i=0;i<2;i++)x[c][i]=mk(z);}for(int c=0;c<32;c++)for(int i=0;i<2;i++)__mimoid_drop(x[c][i]);}printf("all classes maps %ld\n",maps-m0);}
 else if(!strcmp(m,"adv")){/* X has one free block; alloc fills X and opens Y; free X first */i64 cap=((n>4096?1048576:65536)-96)/(n+16);void**x=malloc(8*(cap+2));for(i64 i=0;i<cap-1;i++)x[i]=mk(n);long m0=maps;for(int r=0;r<20000;r++){void*a=mk(n),*b=mk(n);__mimoid_drop(a);__mimoid_drop(b);}printf("adversary maps %ld\n",maps-m0);}
 else if(!strcmp(m,"dirty")){void*v[400];for(int i=0;i<400;i++){v[i]=__mimoid_alloc(300);memset(v[i],255,300);*(int*)v[i]=1;((int*)v[i])[1]=TAG;}for(int i=0;i<400;i++)__mimoid_drop(v[i]);for(int k=0;k<60;k++){char*p=__mimoid_alloc(4096);zero(p,4096);}for(int z=257;z<=320;z++){char*q=__mimoid_alloc(300);memset(q,255,300);*(int*)q=1;((int*)q)[1]=TAG;__mimoid_drop(q);q=__mimoid_alloc(z);zero(q,z);*(int*)q=1;((int*)q)[1]=TAG;__mimoid_drop(q);}printf("dirty bad %d\n",bad);}
 else if(!strcmp(m,"order")){i64 cap=((n>4096?1048576:65536)-96)/(n+16);for(int o=0;o<3;o++){i64 k=cap*3+1;void**x=malloc(8*k);for(i64 i=0;i<k;i++)x[i]=mk(n);for(i64 i=0;i<k;i++)__mimoid_drop(x[o==0?i:o==1?k-1-i:(i*7)%k]);printf("order %d k %lld live maps %ld use %lld; ",o,k,maps-unmaps,__mimoid_heap_in_use());}puts("");}
 else if(!strcmp(m,"reset")){for(int r=0;r<10;r++){for(int i=0;i<2000;i++)mk(1000);for(int i=0;i<20;i++)mk(200000);__mimoid_reset_heap();if(r==0||r==9)printf("round %d fp %.1f live maps %ld\n",r,fp(),maps-unmaps);}mix(5,20000,100);printf("bad %d use %lld\n",bad,__mimoid_heap_in_use());}
 else if(!strcmp(m,"grow")){double pk=0;for(double s=300;s<60000;s*=1.25){i64 k=20971520/s;void**v=malloc(8*k);for(i64 i=0;i<k;i++){v[i]=mk(s);for(i64 j=4096;j<s;j+=4096)((char*)v[i])[j]=1;}double f=fp();if(f>pk)pk=f;for(i64 i=0;i<k;i++)__mimoid_drop(v[i]);free(v);}printf("peak %.1f end %.1f maps %ld\n",pk,fp(),maps);}
 else if(!strcmp(m,"swap")){static void*v[5000];double f1=0;for(int s=0;s<2000000;s++){int i=rnd(&rs)%5000;if(v[i])__mimoid_drop(v[i]);double u=(rnd(&rs)%10000)/10000.;i64 z=257+(i64)(40000*u*u*u*u);char*p=mk(z);for(i64 j=4096;j<z;j+=4096)p[j]=1;v[i]=p;if(s==20000)f1=fp();}printf("20k %.1f end %.1f use %.1f maps %ld\n",f1,fp(),__mimoid_heap_in_use()/1048576.,maps);}
 else if(!strcmp(m,"dfree")){void*p=mk(n);void*q=mk(n);__mimoid_drop(p);i64 u=__mimoid_heap_in_use();((int*)p)[0]=1;__mimoid_drop(p);printf("use %lld -> %lld, distinct %d\n",u,__mimoid_heap_in_use(),mk(n)!=mk(n));(void)q;}
 else if(!strcmp(m,"steps")){i64 z[]={256,257,320,321,65536,65537};for(int i=0;i<6;i++){i64 u=__mimoid_heap_in_use();mk(z[i]);printf("%lld ",__mimoid_heap_in_use()-u);}puts("");}
 else if(!strcmp(m,"limit")){int k=0;while(mk(300))k++;printf("n %d use %lld\n",k,__mimoid_heap_in_use());}
 else if(!strcmp(m,"cont")){long m0=maps;i64 r=0;for(int i=0;i<100000;i++)r+=run_id(1);printf("sum %lld maps %ld unmaps %ld\n",r,maps-m0,unmaps);}
 return 0;}
