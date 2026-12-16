import struct, sys, io

def crop(src, dst, x0, y0, x1, y1, scale=1):
    data = open(src, 'rb').read()
    assert data[:2] == b'BM'
    off = struct.unpack_from('<I', data, 10)[0]
    w, h = struct.unpack_from('<ii', data, 18)
    bpp = struct.unpack_from('<H', data, 28)[0]
    flip = h > 0
    ah = abs(h)
    row = ((w * bpp + 31) // 32) * 4
    x0 = max(0, x0); y0 = max(0, y0); x1 = min(w, x1); y1 = min(ah, y1)
    cw, ch = x1 - x0, y1 - y0
    ow, oh = cw * scale, ch * scale
    orow = ((ow * 24 + 31) // 32) * 4
    out = bytearray(orow * oh)
    for oy in range(oh):
        sy = y0 + oy // scale
        if flip:
            sy = ah - 1 - sy
        srow = off + sy * row + x0 * (bpp // 8)
        drow = (oh - 1 - oy) * orow
        for ox in range(ow):
            sx = ox // scale
            b = data[srow + sx * 3]
            g = data[srow + sx * 3 + 1]
            r = data[srow + sx * 3 + 2]
            out[drow + ox * 3] = b
            out[drow + ox * 3 + 1] = g
            out[drow + ox * 3 + 2] = r
    size = 54 + len(out)
    hdr = b'BM' + struct.pack('<IHHI', size, 0, 0, 54)
    bih = struct.pack('<IiiHHIIiiII', 40, ow, oh, 1, 24, 0, len(out), 0, 0, 0, 0)
    open(dst, 'wb').write(hdr + bih + bytes(out))

if __name__ == '__main__':
    src, dst = sys.argv[1], sys.argv[2]
    x0, y0, x1, y1 = map(int, sys.argv[3:7])
    scale = int(sys.argv[7]) if len(sys.argv) > 7 else 1
    crop(src, dst, x0, y0, x1, y1, scale)
    print('ok', dst)
