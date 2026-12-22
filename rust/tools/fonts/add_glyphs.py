#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""把 extra-glyphs.txt 列的字與 Big5 的全部漢字（charsets.py，玩家取名用）附加進既有的 FSCJK16／FSCJK12 atlas。

既有字模原樣保留（同碼位不覆蓋），新字以 tools/ttf2fnt.py 的 render_glyph 點陣化，
所以新舊字的對齊規則相同。extra-glyphs.txt 的字在字型裡
沒有時直接失敗，不寫出空白字模；Big5 的漢字只收字型有的。
只在容器內執行，見 add-glyphs.sh。
"""
import struct
import sys

sys.path.insert(0, "/tools")
import charsets  # noqa: E402
import freetype  # noqa: E402
from ttf2fnt import render_glyph  # noqa: E402

FONTS = {
    "noto": ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 3),
    "dejavu": ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 0),
}


def load_atlas(path):
    b = open(path, "rb").read()
    magic = b[:8]
    size = {b"FSCJK16\0": 16, b"FSCJK12\0": 12}[magic]
    n = struct.unpack_from("<I", b, 8)[0]
    cps = struct.unpack_from("<%dI" % n, b, 12)
    off = 12 + 4 * n
    g = size * 2
    assert len(b) == off + n * g, f"{path}: 檔案長度不符"
    return magic, size, {cp: b[off + i * g: off + (i + 1) * g] for i, cp in enumerate(cps)}


def parse_extra(path):
    out = []
    for line in open(path, encoding="utf-8"):
        line = line.split("#", 1)[0].strip()
        if line:
            cp, font = line.split()[:2]
            out.append((int(cp, 16), font))
    return out


def main(src, dst, extra):
    magic, size, glyphs = load_atlas(src)
    before = len(glyphs)
    faces = {}
    for cp, font in parse_extra(extra):
        if cp in glyphs:
            continue
        if font not in faces:
            path, idx = FONTS[font]
            face = freetype.Face(path, idx)
            face.set_pixel_sizes(0, size)
            faces[font] = face
        face = faces[font]
        if face.get_char_index(cp) == 0:
            sys.exit(f"{FONTS[font][0]} 沒有 U+{cp:04X}")
        glyphs[cp] = render_glyph(face, cp, size)
    path, idx = FONTS["noto"]
    noto = freetype.Face(path, idx)
    noto.set_pixel_sizes(0, size)
    for cp in charsets.han("tc"):
        if cp not in glyphs and noto.get_char_index(cp) != 0:
            glyphs[cp] = render_glyph(noto, cp, size)
    cps = sorted(glyphs)
    with open(dst, "wb") as f:
        f.write(magic)
        f.write(struct.pack("<I", len(cps)))
        for cp in cps:
            f.write(struct.pack("<I", cp))
        for cp in cps:
            f.write(glyphs[cp])
    print(f"{dst}: {before} -> {len(cps)} 字（{size}px）")


if __name__ == "__main__":
    main(*sys.argv[1:4])
