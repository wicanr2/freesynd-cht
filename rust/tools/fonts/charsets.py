# SPDX-License-Identifier: GPL-3.0-or-later
"""玩家取名用的漢字字集：各語言通行編碼收錄的全部漢字（U+4E00-9FFF），由 Python 內建編碼器列出。

第一級只收常用字，常見的名字用字（簡中「婷」「琪」等）在第二級，所以兩級都收。
"""

# 語言代號: (編碼, 前導位元組範圍)
CODECS = {
    "tc": ("big5", range(0xA1, 0xFA)),
    "ja": ("euc_jp", range(0xA1, 0xFF)),
    "sc": ("gb2312", range(0xA1, 0xFF)),
}


def han(code):
    codec, leads = CODECS[code]
    out = set()
    for hi in leads:
        for lo in range(0x40, 0xFF):
            try:
                s = bytes((hi, lo)).decode(codec)
            except UnicodeDecodeError:
                continue
            if len(s) == 1 and 0x4E00 <= ord(s) <= 0x9FFF:
                out.add(ord(s))
    if code == "tc":
        # 倚天擴充字，通行的 Big5 環境（CP950）都有，Python 的 big5 沒收
        out |= {ord(c) for c in "碁銹裏墻恒粧嫺"}
    return out
