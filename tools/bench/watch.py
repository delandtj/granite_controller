# Read-only watch of the plane over the controller's API. usage: PW on stdin; watch.py SECONDS LOGFILE
import sys,json,ssl,time,urllib.request,urllib.error,http.cookiejar,datetime
B='https://192.168.64.163/api/v1'; PW=sys.stdin.readline().strip(); T=float(sys.argv[1]); DBG=len(sys.argv)>3; L=open(sys.argv[2],'a',buffering=1)
c=ssl.create_default_context(); c.check_hostname=False; c.verify_mode=ssl.CERT_NONE
op=urllib.request.build_opener(urllib.request.HTTPSHandler(context=c),urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))
def req(p,m='GET',b=None):
    r=urllib.request.Request(B+p,method=m,data=json.dumps(b).encode() if b is not None else None,headers={'Content-Type':'application/json'})
    return json.loads(op.open(r,timeout=12).read())
def say(s): s=datetime.datetime.now().strftime('%F %T ')+s; print(s,flush=True); L.write(s+'\n')
try: req('/session','POST',{'password':PW})
except urllib.error.HTTPError as e: say('login refused: %d %s'%(e.code,e.read()[:200])); sys.exit(3)
say('logged in'); t0=time.time(); last=None; seen=set(); fails=0; polls=0; first=True; bad=0; hb=t0; UP={}
while time.time()-t0<T:
    try:
        P=req('/planes')['planes']; polls+=1; fails=0
        if DBG and polls==1: say('raw '+json.dumps(P)[:900])
        for p in P:
            k=p.get('plane'); u=p.get('uptime_s') or 0
            if u<UP.get(k,0)-5: say('CORE RESTART plane %s: uptime %s -> %s boot %s'%(k,UP[k],u,p.get('boot_count'))); bad+=1
            UP[k]=u
            if p.get('present',True): p['units']=req('/planes/%s/units'%p.get('plane'))['units']
        st=[(p.get('plane'),[u['unit'] for u in p['units'] if u['present']],[u.get('times_lost') for u in p['units']],[u.get('segment_errors') for u in p['units']]) for p in P]
        if st!=last: say('state '+json.dumps(st)+('' if first else '  <-- CHANGED')); bad+=(not first); last=st
        for p in P:
            r=req('/planes/%s/log'%p.get('plane'))
            for x in r.get('lines') or []:
                k=json.dumps(x,sort_keys=True)
                if k not in seen:
                    seen.add(k); say(('old  ' if first else 'NEW  ')+k); bad+=(not first)
        first=False
    except urllib.error.HTTPError as e:
        fails+=1; say('http %d %s'%(e.code,e.read()[:120]))
        if e.code==401: say('session ended, stopping'); break
    except Exception as e: fails+=1; say('no answer: %s'%e)
    if bad>=80 or fails>=12: say('stopping early: too many events or failures'); break
    if time.time()-hb>1800: hb=time.time(); say('still watching, %d polls, %d changes'%(polls,bad))
    time.sleep(15)
say('END polls %d changes %d last %s'%(polls,bad,json.dumps(last)))
try: req('/session','DELETE')
except Exception: pass
