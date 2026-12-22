#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""產生日文、簡體中文的 FSCJK16／FSCJK12 字型包。

字集是該語言實際顯示的字，加上玩家取名用的漢字：
  - ASCII 0x20-0x7E（覆蓋層用字型包的 ASCII 畫數字與英文）
  - 語言檔（lang/<語言>.lng）的全部非 ASCII 字
  - 觸控覆蓋層文字（crates/fs-touch/src/text.rs 的 ja: 或 sc: 欄位）
  - 簡報譯文（lang/<語言>/missNN.txt，有才掃）
  - 該語言通行編碼的全部漢字（charsets.py：日文 JIS X 0208、簡中 GB2312），公司、玩家與存檔名稱用
  - 標點：CJK 符號與標點 U+3000-303F、全形與半形 U+FF00-FFEF（與繁中字型包相同）
  - 日文另收平假名 U+3041-309F、片假名 U+30A0-30FF，讓玩家輸入的假名名稱都畫得出來
  - 與語言無關的符號 ☰ ✎（Noto Sans CJK 沒有，取自 DejaVu Sans）

字形一律以 tools/ttf2fnt.py 的 render_glyph 點陣化，對齊規則與繁中字型包相同。字型在 .ttc 內以家族名稱
找（Noto Sans CJK JP、Noto Sans CJK SC），不寫死索引。ASCII、語言檔、覆蓋層文字、簡報譯文缺字時失敗，
標點、假名與取名用的漢字只收字型有的碼位。只在容器內執行，見 build-packs.sh。

用法：build_pack.py <ja|sc> <rust 目錄> <輸出目錄>
"""
import re
import struct
import sys
from pathlib import Path

sys.path.insert(0, "/tools")
import charsets  # noqa: E402
import freetype  # noqa: E402
from ttf2fnt import render_glyph  # noqa: E402

NOTO = "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"
DEJAVU = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"
SYMBOLS = "☰✎"

LANGS = {
    # 代號: (字型家族, 語言檔, 簡報資料夾, text.rs 欄位, 輸出檔名前綴)
    "ja": ("Noto Sans CJK JP", "japanese.lng", "japanese", "ja", "japanese"),
    "sc": ("Noto Sans CJK SC", "chinese-cn.lng", "chinese-cn", "sc", "chinese-cn"),
}


def find_face(path, family):
    n = freetype.Face(path, 0).num_faces
    for i in range(n):
        f = freetype.Face(path, i)
        if f.family_name.decode() == family:
            return i
    sys.exit(f"{path} 沒有 {family}")


def non_ascii(text):
    return {ord(c) for c in text if ord(c) >= 0x80 and not c.isspace()}


def overlay_chars(text_rs, field):
    src = Path(text_rs).read_text(encoding="utf-8")
    vals = re.findall(r'\b' + field + r':\s*"((?:[^"\\]|\\.)*)"', src)
    if not vals:
        sys.exit(f"{text_rs} 沒有 {field}: 欄位")
    return non_ascii("".join(vals))


def main(code, rust, out_dir):
    family, lng, brief_dir, field, prefix = LANGS[code]
    rust = Path(rust)
    lang_dir = rust / "assets" / "lang"
    required = set(range(0x20, 0x7F))
    required |= non_ascii((lang_dir / lng).read_text(encoding="utf-8"))
    required |= overlay_chars(rust / "crates" / "fs-touch" / "src" / "text.rs", field)
    briefs = sorted((lang_dir / brief_dir).glob("*.txt")) if (lang_dir / brief_dir).is_dir() else []
    for p in briefs:
        required |= non_ascii(p.read_text(encoding="utf-8"))
    optional = set(range(0x3000, 0x3040)) | set(range(0xFF00, 0xFFF0)) | charsets.han(code)
    if code == "ja":
        optional |= set(range(0x3041, 0x30A0)) | set(range(0x30A0, 0x3100))
    symbols = {ord(c) for c in SYMBOLS}
    required -= symbols
    face_idx = find_face(NOTO, family)
    for size in (16, 12):
        noto = freetype.Face(NOTO, face_idx)
        noto.set_pixel_sizes(0, size)
        dejavu = freetype.Face(DEJAVU, 0)
        dejavu.set_pixel_sizes(0, size)
        missing = "".join(chr(cp) for cp in sorted(required) if noto.get_char_index(cp) == 0)
        if missing:
            sys.exit(f"{family} 缺字：{missing}")
        glyphs = {cp: render_glyph(noto, cp, size) for cp in required}
        for cp in optional - required:
            if noto.get_char_index(cp) != 0:
                glyphs[cp] = render_glyph(noto, cp, size)
        for cp in symbols:
            if dejavu.get_char_index(cp) == 0:
                sys.exit(f"DejaVu Sans 沒有 U+{cp:04X}")
            glyphs[cp] = render_glyph(dejavu, cp, size)
        cps = sorted(glyphs)
        dst = Path(out_dir) / f"{prefix}-{size}.fnt"
        with open(dst, "wb") as f:
            f.write(b"FSCJK16\0" if size == 16 else b"FSCJK12\0")
            f.write(struct.pack("<I", len(cps)))
            for cp in cps:
                f.write(struct.pack("<I", cp))
            for cp in cps:
                f.write(glyphs[cp])
        print(f"{dst.name}: {family}（face {face_idx}）{len(cps)} 字，必要 {len(required)}，簡報 {len(briefs)} 檔")


if __name__ == "__main__":
    main(*sys.argv[1:4])
