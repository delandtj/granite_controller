import sys,struct; sys.path.insert(0,sys.argv[2]); import ramlog
from elftools.elf.elffile import ELFFile
d=ELFFile(open(sys.argv[1],'rb')).get_dwarf_info(); T={}
def nm(x): a=x.attributes.get('DW_AT_name'); return a.value.decode() if a else ''
want={}
for cu in d.iter_CUs():
    for x in cu.iter_DIEs():
        if x.tag=='DW_TAG_structure_type' and nm(x) in('Plane','Channel') and x.attributes.get('DW_AT_byte_size'):
            m={nm(c):c.attributes['DW_AT_data_member_location'].value for c in x.iter_children() if c.tag=='DW_TAG_member'}
            if 'channels' in m or 'silent_monitors' in m: want[nm(x)]=(x.attributes['DW_AT_byte_size'].value,m)
        if x.tag=='DW_TAG_enumeration_type' and nm(x)=='ChannelState': want['st']={c.attributes['DW_AT_const_value'].value:nm(c) for c in x.iter_children()}
print({k:(v if k!='Plane' else (v[0],v[1]['channels'])) for k,v in want.items()})
psz,pm=want['Plane']; csz,cm=want['Channel']; b=ramlog.dump(0x20000050,0xbd0//4)
for pad in (16,):
    c=b[pad+pm['channels']:][:csz*4]
    st=[c[i*csz+cm['state']] for i in range(4)]
    if all(s in want['st'] for s in st): 
        print('pad',pad)
        for i in range(4):
            q=b[pad+pm['channels']+i*csz:][:csz]
            if len(q)==csz: print('unit',i,want['st'].get(q[cm['state']],q[cm['state']]),'naks',q[cm['naks']],'needs_config',q[cm['needs_config']],'next_scan',struct.unpack_from('<Q',q,cm['next_scan_ms'])[0],'silent',q[cm['silent_monitors']:cm['silent_monitors']+2].hex())
