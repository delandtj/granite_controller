import sys,json,ssl,urllib.request,http.cookiejar
B='https://192.168.64.163/api/v1'; c=ssl.create_default_context(); c.check_hostname=False; c.verify_mode=ssl.CERT_NONE
op=urllib.request.build_opener(urllib.request.HTTPSHandler(context=c),urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))
def req(p,m='GET',b=None):
    for k in range(3):
        try: return json.loads(op.open(urllib.request.Request(B+p,method=m,data=json.dumps(b).encode() if b else None,headers={'Content-Type':'application/json'}),timeout=12).read())
        except OSError as e: err=e
    raise err
req('/session','POST',{'password':sys.stdin.readline().strip()}); r=req('/planes/0')
print('uptime',r['plane'].get('uptime_s'),[(u['unit'],u['present'],u.get('volts'),u.get('amps')) for u in r['plane']['units']]); print('fields',json.dumps(r['nodes'][0])[:700])
for n in r['nodes']: print({k:v for k,v in n.items() if k in('id','name','slot','unit','power','state','present','v','a','w','volts','temp_c','module','module_class','faults','fault','enabled','pgood')})
try: req('/session','DELETE')
except Exception: pass
