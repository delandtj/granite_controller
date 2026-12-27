import sys,struct; sys.path.insert(0,sys.argv[2]); import ramlog
from elftools.elf.elffile import ELFFile
d=ELFFile(open(sys.argv[1],'rb')).get_dwarf_info()
def nm(x): a=x.attributes.get('DW_AT_name'); return a.value.decode() if a else ''
W={}
def ty(x):
    try: return x.get_DIE_from_attribute('DW_AT_type')
    except Exception: return None
for cu in d.iter_CUs():
    for x in cu.iter_DIEs():
        if x.tag=='DW_TAG_structure_type' and nm(x) in('Plane','SlotModel','UnitModel','Intended','SlotIntent') and nm(x) not in W:
            bs=x.attributes.get('DW_AT_byte_size'); m=[(nm(c),c.attributes['DW_AT_data_member_location'].value,ty(c)) for c in x.iter_children() if c.tag=='DW_TAG_member']
            if bs and m: W[nm(x)]=(bs.value,[(n,o,nm(t) if t is not None else '',t.attributes['DW_AT_byte_size'].value if t is not None and 'DW_AT_byte_size' in t.attributes else 0) for n,o,t in m])
P=dict((n,o) for n,o,_,_ in W['Plane'][1]); b=ramlog.dump(0x20000050,0xbd0//4)[16:]
print('core input %.2f V'%(struct.unpack_from('<H',b,P['core_volts'])[0]/100), 'log noted mask', bin(b[P['powered_while_off_noted']]))
F={'u8':'B','i8':'b','u16':'<H','i16':'<h','u32':'<I','i32':'<i','bool':'B'}
def dump(kind,base,n):
    sz,ms=W[kind]
    for i in range(n):
        o=base+i*sz; print(kind,i,' '.join('%s=%s'%(nn,struct.unpack_from(F[t],b,o+off)[0] if t in F else b[o+off:o+off+min(s or 1,8)].hex()) for nn,off,t,s in sorted(ms,key=lambda q:q[1])))
dump('UnitModel',P['units'],4); dump('SlotModel',P['slots'],8)
if 'Intended' in W: dump('Intended',P['intended'],1)
