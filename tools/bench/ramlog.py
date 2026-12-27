import subprocess,struct,re,sys
PR=['--chip','STM32G070CBTx','--probe','0483:3748:37C3BF71064E57343642291843']
def dump(a=0x20000000,n=9216):
    o=subprocess.run(['probe-rs','read',*PR,'b32',hex(a),str(n)],capture_output=True,text=True,timeout=30)
    w=[]
    for l in o.stdout.splitlines():
        l=l.split(':',1)[-1]; w+=[int(x,16) for x in re.findall(r'\b[0-9a-fA-F]{8}\b',l)]
    if len(w)!=n: sys.exit('read %d of %d words: %s'%(len(w),n,o.stderr[-300:]))
    return struct.pack('<%dI'%n,*w)
if __name__=='__main__':
    b=dump()
    for m in re.finditer(rb'[ -~]{6,}',b): print(hex(0x20000000+m.start()),m.group().decode())
