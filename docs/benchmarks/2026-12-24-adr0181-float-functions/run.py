"""Runs the programs of gen.sh, before and after in turn, and prints the medians.

usage: run.py <runs> [<function> ...], in the directory of gen.sh. Needs macOS.
"""
import subprocess,re,statistics as st,sys,glob
fs=sys.argv[2:] or sorted(f[:-3] for f in glob.glob('*.hs')); n=int(sys.argv[1])
def one(b):
    r=subprocess.run(['taskpolicy','-m','2000','/usr/bin/time','-l','./'+b],capture_output=True,text=True)
    return float(re.search(r'([\d.]+) user',r.stderr)[1]), int(re.search(r'(\d+)  instr',r.stderr)[1])
for f in fs:
    v={'0':[],'1':[]}
    try:
        for _ in range(n):
            for b in '01': v[b].append(one(f+'.'+b))
    except Exception as e: print(f,'fail',e); continue
    a,b=[st.median(x[0] for x in v[k]) for k in '01']; i,j=[st.median(x[1] for x in v[k])/1e6 for k in '01']
    print('%-6s user %.3f %.3f ratio %.2f  insn M %.0f %.0f ratio %.2f'%(f,a,b,b/a if a else 0,i,j,j/i),flush=True)
