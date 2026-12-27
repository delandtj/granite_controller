import glob,sys; sys.path.insert(0,__file__.rsplit('/',2)[0])
import sds_capture as sc, numpy as np
import matplotlib; matplotlib.use('Agg'); import matplotlib.pyplot as plt
S,pat,out=sys.argv[1:4]
D=sorted(glob.glob(S+'/scope/'+pat)); f,ax=plt.subplots(len(D),1,figsize=(10,3*len(D)),squeeze=False)
for a,d in zip(ax[:,0],D):
    n=d.rsplit('/',1)[1][16:]
    for ch,tv in sc.load(d).items():
        t,v=[np.array(x) for x in tv]
        if len(v)<10: continue
        a.plot(t*1e6,v,lw=.6,label=str(ch)); y=v-v.mean(); F=abs(np.fft.rfft(y*np.hanning(len(y))))*4/len(y)/2; fr=np.fft.rfftfreq(len(y),t[1]-t[0]); i=[]
        for k in np.argsort(F)[::-1]:
            if all(abs(k-j)>6 for j in i): i.append(k)
            if len(i)==6: break
        print(n,ch,'mean %.2f pkpk %.2f rms %.3f n %d'%(v.mean(),np.ptp(v),y.std(),len(v)),'| peaks',', '.join('%.4g kHz %.2f V'%(fr[k]/1e3,F[k]) for k in i))
    a.set_title(n); a.set_xlabel('us'); a.set_ylabel('V'); a.grid(); a.legend()
plt.tight_layout(); plt.savefig(out,dpi=80)
