# Poll the plane log ring in the core's RAM and print each new line. usage: planelog.py SECONDS [OUTFILE]
import sys,time,struct,re,datetime
sys.path.insert(0,__file__.rsplit('/',1)[0]); import ramlog
A,N=0x20000800,1024
TX=32
def lines(b):
    r={}
    for o in range(0,len(b)-(TX+8)+1,4):
        up,lv,ln=struct.unpack_from('<IBB',b,o+TX); t=b[o:o+TX]
        if lv in(1,2,3) and 4<=ln<=TX and all(32<=c<127 for c in t[:ln]): r[o]=(up,t[:ln].decode())
    return r
if __name__=='__main__':
    T=float(sys.argv[1]); f=open(sys.argv[2],'a',buffering=1) if len(sys.argv)>2 else None
    seen=set(); bad=0; reads=0; t0=time.time()
    while time.time()-t0<T:
        try: b=ramlog.dump(A,N); reads+=1
        except (SystemExit,Exception) as e: bad+=1; time.sleep(1); continue
        for i,(up,tx) in sorted(lines(b).items(),key=lambda x:x[1][0]):
            if (up,tx) not in seen:
                seen.add((up,tx)); s='%s  up %10.3f s  %s'%(datetime.datetime.now().strftime('%T'),up/1000,tx); print(s,flush=True); f and f.write(s+'\n')
        time.sleep(0.5)
    print('reads %d, failed %d'%(reads,bad))
