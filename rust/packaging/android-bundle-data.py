#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""把玩家自有的原版資料放進 APK 的 assets/synd-data/（android-apk.sh --with-data 在容器內呼叫）。

用法：android-bundle-data.py <原版資料目錄> <assets 目錄>

規則與 Java 端 DataImporter 相同：<assets>/ref/original_data.crc 列出的每個檔都要找到、長度大於 0、
CRC32 相符，才寫入小寫檔名與檢核標記 fsr-verified（內容為檔數加換行）。任何一個缺檔或不符就失敗，
不產生半套資料。來源目錄往下找三層，以第一個含 hblk01.dat 的目錄為資料根，檔名不分大小寫。
"""
import os
import sys
import zlib

MARKER = "fsr-verified"
ANCHOR = "hblk01.dat"
MAX_DEPTH = 3


def read_crc_list(path):
    out = {}
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith("#") or line.startswith(";"):
                continue
            parts = line.split()
            if len(parts) < 2:
                continue
            out[parts[0].lower()] = int(parts[1], 16)
    return out


def find_root(src):
    """回傳資料根目錄內「小寫檔名 → 路徑」。找不到 ANCHOR 回傳 None。"""
    queue = [(src, 0)]
    while queue:
        d, depth = queue.pop(0)
        entries = sorted(os.listdir(d))
        files = {e.lower(): os.path.join(d, e) for e in entries if os.path.isfile(os.path.join(d, e))}
        if ANCHOR in files:
            return files
        if depth < MAX_DEPTH:
            queue.extend((os.path.join(d, e), depth + 1) for e in entries if os.path.isdir(os.path.join(d, e)))
    return None


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    src, assets = sys.argv[1], sys.argv[2]
    expected = read_crc_list(os.path.join(assets, "ref", "original_data.crc"))
    files = find_root(src)
    if files is None:
        sys.exit(f"失敗：{src} 往下 {MAX_DEPTH} 層找不到 {ANCHOR}")
    missing, mismatched, blobs = [], [], {}
    for name, crc in expected.items():
        path = files.get(name)
        if path is None:
            missing.append(name)
            continue
        with open(path, "rb") as f:
            data = f.read()
        if not data or (zlib.crc32(data) & 0xFFFFFFFF) != crc:
            mismatched.append(name)
            continue
        blobs[name] = data
    if missing or mismatched:
        sys.exit(f"失敗：缺 {len(missing)} 個檔 {missing}，CRC 不符 {len(mismatched)} 個檔 {mismatched}")
    out = os.path.join(assets, "synd-data")
    os.makedirs(out)
    for name, data in blobs.items():
        with open(os.path.join(out, name), "wb") as f:
            f.write(data)
    with open(os.path.join(out, MARKER), "w", encoding="utf-8") as f:
        f.write(f"{len(blobs)}\n")
    total = sum(len(b) for b in blobs.values())
    print(f"內附原版資料 {len(blobs)} 個檔，共 {total} 位元組，CRC 全部相符")


if __name__ == "__main__":
    main()
