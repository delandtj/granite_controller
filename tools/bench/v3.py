import socket,time,sys
s=socket.create_connection(('192.168.64.164',5025),4); s.settimeout(3)
def w(c): s.sendall((c+'\n').encode()); time.sleep(0.1)
def q(c):
    s.sendall((c+'\n').encode())
    try: return s.recv(400).decode(errors='replace').strip()
    except Exception: return 'no reply'
bw,vd,of,acq,td=sys.argv[1:6]
for c in ['TRMD AUTO','C2:TRA OFF','C1:TRA ON','C1:ATTN 10','C1:CPL '+(sys.argv[6] if len(sys.argv)>6 else 'D1M'),'BWL C1,'+bw,'C1:VDIV '+vd,'C1:OFST '+of,'ACQW '+acq,'TDIV '+td]: w(c)
time.sleep(2.0); print(bw,acq,td,q('C1:BWL?'),q('BWL?'),' '.join(q('C1:PAVA? '+p).split(',')[-1]+' '+p.lower() for p in('MEAN','PKPK','MIN','MAX','FREQ'))); s.close()
