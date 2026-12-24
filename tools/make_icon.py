# -*- coding: utf-8 -*-
"""生成 Zime 图标（纯标准库，无 Pillow 依赖）。

产出：
  crates/zime-settings/assets/zime.ico        多尺寸图标（PNG 内嵌：16/20/24/32/40/48/64/128/256）
  crates/zime-settings/assets/zime-64.rgba    64×64 原始 RGBA，供设置窗口 iced 运行时图标
  crates/zime-settings/assets/zime.rc         rc.exe 资源脚本（由 build.rs 调用）

图形：朱砂红圆角方块（#C2462C，与设置界面「关于」品牌图标同色）+ 白色粗体「Z」，
6× 超采样抗锯齿，小尺寸（16px）依然清晰。
"""
import pathlib
import struct
import zlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
ASSETS = ROOT / "crates" / "zime-settings" / "assets"
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]

# 朱砂红（#C2462C）：设置界面浅色主题的 accent，关于页品牌块（红底白 Z）同色
TOP = (0xC2, 0x46, 0x2C)
BOT = (0xC2, 0x46, 0x2C)

# 白色「Z」多边形（归一化坐标，顺时针）
Z_POLY = [
    (0.245, 0.275), (0.755, 0.275), (0.755, 0.410),
    (0.435, 0.590), (0.755, 0.590), (0.755, 0.725),
    (0.245, 0.725), (0.245, 0.590), (0.565, 0.410),
    (0.245, 0.410),
]


def in_round_rect(x, y, r):
    """点 (x,y) ∈ [0,1]² 是否在圆角方块内（半径 r）。"""
    if x < 0 or x > 1 or y < 0 or y > 1:
        return False
    dx = max(0.0, r - x, x - (1 - r))
    dy = max(0.0, r - y, y - (1 - r))
    return dx * dx + dy * dy <= r * r


def in_poly(x, y, poly):
    inside = False
    n = len(poly)
    j = n - 1
    for i in range(n):
        xi, yi = poly[i]
        xj, yj = poly[j]
        if (yi > y) != (yj > y):
            xc = xi + (y - yi) * (xj - xi) / (yj - yi)
            if x < xc:
                inside = not inside
        j = i
    return inside


def render(size, ss=6):
    """渲染 size×size RGBA 字节（straight alpha）。"""
    out = bytearray(size * size * 4)
    inv = 1.0 / (size * ss)
    for py in range(size):
        for px in range(size):
            cov_bg = 0
            cov_z = 0
            for sy in range(ss):
                y = (py * ss + sy + 0.5) * inv
                for sx in range(ss):
                    x = (px * ss + sx + 0.5) * inv
                    if in_round_rect(x, y, 0.235):
                        cov_bg += 1
                        if in_poly(x, y, Z_POLY):
                            cov_z += 1
            total = ss * ss
            if cov_bg == 0:
                continue
            # 底色按 y 做轻微纵向渐变
            cy = (py + 0.5) / size
            br = int(round(TOP[0] + (BOT[0] - TOP[0]) * cy))
            bg = int(round(TOP[1] + (BOT[1] - TOP[1]) * cy))
            bb = int(round(TOP[2] + (BOT[2] - TOP[2]) * cy))
            # Z 白色覆盖在底色上（按采样比例混合）
            fg = cov_z / total
            r = int(round(br + (255 - br) * fg))
            g = int(round(bg + (255 - bg) * fg))
            b = int(round(bb + (255 - bb) * fg))
            a = int(round(255 * cov_bg / total))
            i = (py * size + px) * 4
            out[i] = r
            out[i + 1] = g
            out[i + 2] = b
            out[i + 3] = a
    return bytes(out)


def png(size, rgba):
    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    raw = bytearray()
    stride = size * 4
    for y in range(size):
        raw.append(0)
        raw.extend(rgba[y * stride:(y + 1) * stride])
    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + chunk(b"IEND", b"")
    )


def write_ico(images):
    n = len(images)
    head = struct.pack("<HHH", 0, 1, n)
    entries = b""
    data = b""
    offset = 6 + 16 * n
    for size, blob in images:
        w = 0 if size >= 256 else size
        entries += struct.pack("<BBBBHHII", w, w, 0, 0, 1, 32, len(blob), offset)
        data += blob
        offset += len(blob)
    return head + entries + data


def main():
    ASSETS.mkdir(parents=True, exist_ok=True)
    images = []
    rgba64 = None
    for s in SIZES:
        rgba = render(s)
        if s == 64:
            rgba64 = rgba
        images.append((s, png(s, rgba)))
    (ASSETS / "zime.ico").write_bytes(write_ico(images))
    (ASSETS / "zime-64.rgba").write_bytes(rgba64)
    (ASSETS / "zime.rc").write_text(
        "// Zime 图标资源（由 tools/make_icon.py 生成，build.rs 用 Windows SDK rc.exe 编译）\n"
        '1 ICON "zime.ico"\n',
        encoding="utf-8",
    )
    print("OK %s / zime.ico (%d 尺寸) / zime-64.rgba" % (ASSETS, len(images)))


if __name__ == "__main__":
    main()
