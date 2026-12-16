import struct, sys

data = open(sys.argv[1], 'rb').read()
pe = struct.unpack_from('<I', data, 0x3c)[0]
assert data[pe:pe+4] == b'PE\0\0'
nsec = struct.unpack_from('<H', data, pe + 6)[0]
opt_size = struct.unpack_from('<H', data, pe + 20)[0]
opt = pe + 24
magic = struct.unpack_from('<H', data, opt)[0]
dd = opt + (112 if magic == 0x20b else 96)
exp_rva, exp_size = struct.unpack_from('<II', data, dd)
secs = []
so = opt + opt_size
for i in range(nsec):
    name, vsize, va, rsize, raw = struct.unpack_from('<8sIIII', data, so + i * 40)
    secs.append((va, vsize, raw, rsize))

def rva2off(rva):
    for va, vsize, raw, rsize in secs:
        if va <= rva < va + max(vsize, rsize):
            return raw + (rva - va)
    return None

off = rva2off(exp_rva)
nfun, nname = struct.unpack_from('<II', data, off + 20)[0], struct.unpack_from('<I', data, off + 24)[0]
names_rva = struct.unpack_from('<I', data, off + 32)[0]
noff = rva2off(names_rva)
want = sys.argv[2:] if len(sys.argv) > 2 else None
allnames = []
for i in range(nname):
    nr = struct.unpack_from('<I', data, noff + i * 4)[0]
    o = rva2off(nr)
    e = data.index(b'\0', o)
    nm = data[o:e].decode('utf-8', 'replace')
    allnames.append(nm)
if want:
    for w in want:
        print(w, w in allnames)
else:
    for nm in allnames:
        print(nm)
