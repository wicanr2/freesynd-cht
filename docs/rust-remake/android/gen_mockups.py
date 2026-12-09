#!/usr/bin/env python3
"""極道梟雄 Rust remake：Android 觸控介面視覺稿產生器。

只用標準函式庫，輸出純文字 SVG 到 mockups/。遊戲畫面一律是抽象占位方塊，
不含原版美術。在容器內執行：

    docker run --rm --network none -u $(id -u):$(id -g) --memory 1g --cpus 1 \
        --pids-limit 128 --log-opt max-size=10m --log-opt max-file=3 \
        -v "$PWD":/w -w /w python:3.12-slim python3 gen_mockups.py
"""
import html
import os

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "mockups")
FONT = '"Noto Sans CJK TC", "Noto Sans TC", sans-serif'

# 配色
BG = "#101318"
INK = "#e6edf3"
MUTED = "#8b98a8"
BEZEL = "#2b3038"
BAR = "#07090c"
CANVAS = "#1b2129"
BLOCK = "#333c47"
BLOCK_HI = "#46525f"
BLOCK_TXT = "#b4bdc8"
TEAL = "#35c2b0"
RED = "#ef5350"
AMBER = "#f2b134"
GREEN = "#7ee787"
BLUE = "#58a6ff"
GREY = "#9aa7b5"

STYLES = {
    "teal": ("#12302d", TEAL, "#d9fffa"),
    "red": ("#3a1617", RED, "#ffe3e3"),
    "amber": ("#3a2c0c", AMBER, "#fff3d1"),
    "grey": ("#1d232b", GREY, "#e6edf3"),
    "green": ("#143021", GREEN, "#e2ffe9"),
    "blue": ("#10263f", BLUE, "#deeeff"),
    "off": ("#15191f", "#4a5563", "#77828f"),
}


def esc(s):
    return html.escape(str(s), quote=True)


def text_w(s, size):
    w = 0.0
    for ch in str(s):
        w += 1.0 if ord(ch) > 0x2E7F else 0.6
    return w * size


def tokens(s):
    """ASCII 連續字元（英文單字、數字、識別字）不拆開，中日韓字元逐字斷行。"""
    out, cur = [], ""
    for ch in s:
        if ord(ch) > 0x2E7F or ch == " ":
            if cur:
                out.append(cur)
                cur = ""
            out.append(ch)
        else:
            cur += ch
    if cur:
        out.append(cur)
    return out


def wrap(s, size, max_w):
    lines, cur = [], ""
    for tok in tokens(s):
        if tok in "。，、；：）」％" and cur:
            cur += tok
        elif text_w(cur + tok, size) > max_w and cur:
            lines.append(cur.rstrip())
            cur = tok.lstrip()
        else:
            cur += tok
    if cur:
        lines.append(cur)
    return lines


class Svg:
    def __init__(self, w, title, subtitle=None):
        self.w = w
        self.h = 0
        self.p = []
        self.text(40, 44, title, 24, INK, weight="700")
        if subtitle:
            self.text(40, 70, subtitle, 14, MUTED)

    def add(self, s):
        self.p.append(s)

    def touch(self, y):
        self.h = max(self.h, y)

    def rect(self, x, y, w, h, fill="none", stroke=None, sw=1, rx=0, op=None, dash=None):
        a = f'<rect x="{x:.1f}" y="{y:.1f}" width="{w:.1f}" height="{h:.1f}" fill="{fill}"'
        if rx:
            a += f' rx="{rx:.1f}"'
        if stroke:
            a += f' stroke="{stroke}" stroke-width="{sw}"'
        if op is not None:
            a += f' opacity="{op}"'
        if dash:
            a += f' stroke-dasharray="{dash}"'
        self.add(a + "/>")
        self.touch(y + h)

    def text(self, x, y, s, size=13, fill=INK, anchor="start", weight=None, op=None):
        a = f'<text x="{x:.1f}" y="{y:.1f}" font-size="{size}" fill="{fill}"'
        if anchor != "start":
            a += f' text-anchor="{anchor}"'
        if weight:
            a += f' font-weight="{weight}"'
        if op is not None:
            a += f' opacity="{op}"'
        self.add(a + f">{esc(s)}</text>")
        self.touch(y + 4)

    def line(self, x1, y1, x2, y2, stroke=MUTED, sw=1.5, dash=None, marker=None, op=None):
        a = f'<line x1="{x1:.1f}" y1="{y1:.1f}" x2="{x2:.1f}" y2="{y2:.1f}" stroke="{stroke}" stroke-width="{sw}"'
        if dash:
            a += f' stroke-dasharray="{dash}"'
        if marker:
            a += f' marker-end="url(#{marker})"'
        if op is not None:
            a += f' opacity="{op}"'
        self.add(a + "/>")

    def circle(self, cx, cy, r, fill="none", stroke=None, sw=1.5, op=None, dash=None):
        a = f'<circle cx="{cx:.1f}" cy="{cy:.1f}" r="{r:.1f}" fill="{fill}"'
        if stroke:
            a += f' stroke="{stroke}" stroke-width="{sw}"'
        if op is not None:
            a += f' opacity="{op}"'
        if dash:
            a += f' stroke-dasharray="{dash}"'
        self.add(a + "/>")

    def poly(self, pts, fill="none", stroke=None, sw=1, op=None):
        d = " ".join(f"{x:.1f},{y:.1f}" for x, y in pts)
        a = f'<polygon points="{d}" fill="{fill}"'
        if stroke:
            a += f' stroke="{stroke}" stroke-width="{sw}"'
        if op is not None:
            a += f' opacity="{op}"'
        self.add(a + "/>")

    def path(self, d, stroke=MUTED, sw=1.5, fill="none", marker=None, dash=None):
        a = f'<path d="{d}" stroke="{stroke}" stroke-width="{sw}" fill="{fill}"'
        if marker:
            a += f' marker-end="url(#{marker})"'
        if dash:
            a += f' stroke-dasharray="{dash}"'
        self.add(a + "/>")

    def badge(self, x, y, n, color="#ffffff"):
        self.circle(x, y, 10, fill=color, stroke="#000000", sw=1)
        self.text(x, y + 4.5, n, 12, "#000000", anchor="middle", weight="700")

    def finger(self, x, y, hold=False, color="#ffffff"):
        self.circle(x, y, 15, fill=color, stroke=color, sw=2, op=0.28)
        self.circle(x, y, 15, stroke=color, sw=2)
        self.circle(x, y, 4, fill=color)
        if hold:
            self.circle(x, y, 23, stroke=color, sw=1.5, dash="4 4")

    def legend(self, x, y, items, col_w=None, cols=2, size=13):
        """編號說明。items: [(n, text)]。回傳結束的 y。"""
        if col_w is None:
            col_w = (self.w - 2 * x) / cols
        per = -(-len(items) // cols)
        end = y
        for c in range(cols):
            cy = y
            for n, t in items[c * per:(c + 1) * per]:
                cx = x + c * col_w
                self.badge(cx + 10, cy - 4, n)
                for i, ln in enumerate(wrap(t, size, col_w - 70)):
                    self.text(cx + 28, cy + i * (size + 6), ln, size, INK)
                    last = cy + i * (size + 6)
                cy = last + size + 14
            end = max(end, cy)
        self.touch(end)
        return end

    def note(self, x, y, lines, size=13, fill=MUTED):
        for i, ln in enumerate(lines):
            self.text(x, y + i * (size + 7), ln, size, fill)
        return y + len(lines) * (size + 7)

    def save(self, name):
        h = int(self.h + 36)
        head = (
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {self.w} {h}" '
            f'width="{self.w}" height="{h}" font-family=\'{FONT}\'>\n'
            "<defs>"
            '<marker id="arr" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">'
            f'<path d="M0,0 L10,5 L0,10 z" fill="{MUTED}"/></marker>'
            '<marker id="arrw" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">'
            '<path d="M0,0 L10,5 L0,10 z" fill="#ffffff"/></marker>'
            '<pattern id="hatch" width="8" height="8" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">'
            f'<line x1="0" y1="0" x2="0" y2="8" stroke="{RED}" stroke-width="2" opacity="0.55"/></pattern>'
            "</defs>\n"
            f'<rect width="{self.w}" height="{h}" fill="{BG}"/>\n'
        )
        with open(os.path.join(OUT, name), "w", encoding="utf-8") as f:
            f.write(head + "\n".join(self.p) + "\n</svg>\n")
        print("wrote", name, self.w, h)


class Device:
    """裝置外框。座標單位 dp，k 是 SVG px/dp。"""

    def __init__(self, svg, x, y, w, h, k, cut_l=0, cut_r=0, canvas=(640, 400), swap=False, label=None):
        self.s, self.x, self.y, self.w, self.h, self.k = svg, x, y, w, h, k
        self.cut_l, self.cut_r, self.swap = cut_l, cut_r, swap
        self.cw, self.ch = canvas
        uw = w - cut_l - cut_r
        self.scale = min(uw / self.cw, h / self.ch)
        self.cvw, self.cvh = self.cw * self.scale, self.ch * self.scale
        self.cx = cut_l + (uw - self.cvw) / 2
        self.cy = (h - self.cvh) / 2
        self.bar = self.cx - cut_l
        self.docked = self.bar >= 88
        s = svg
        s.rect(x - 9, y - 9, w * k + 18, h * k + 18, fill=BEZEL, rx=22)
        s.rect(x, y, w * k, h * k, fill=BAR, rx=10)
        if cut_l:
            px, py = self.px(11, h / 2 - 20)
            s.rect(px, py, 10 * k, 40 * k, fill="#000000", stroke="#3a4350", rx=5 * k)
        if cut_r:
            px, py = self.px(w - 21, h / 2 - 20)
            s.rect(px, py, 10 * k, 40 * k, fill="#000000", stroke="#3a4350", rx=5 * k)
        px, py = self.px(self.cx, self.cy)
        s.rect(px, py, self.cvw * k, self.cvh * k, fill=CANVAS, stroke="#3a4350")
        if label:
            s.text(x, y - 18, label, 13, MUTED)

    # 座標換算
    def px(self, dx, dy):
        return self.x + dx * self.k, self.y + dy * self.k

    def L(self, lx, ly):
        return self.px(self.cx + lx * self.scale, self.cy + ly * self.scale)

    def lk(self):
        return self.scale * self.k

    def side(self, right):
        """回傳停靠列的 x 起點（dp）。right 指主手側；左右手對調時交換。"""
        if self.swap:
            right = not right
        return (self.cx + self.cvw + (self.bar - 88) / 2) if right else (self.cut_l + (self.bar - 88) / 2)

    # 畫布內占位
    def lrect(self, lx, ly, lw, lh, label=None, fill=BLOCK, stroke="#56616e", size=11, tcol=BLOCK_TXT, dash=None, op=None, rx=0):
        x, y = self.L(lx, ly)
        w, h = lw * self.lk(), lh * self.lk()
        self.s.rect(x, y, w, h, fill=fill, stroke=stroke, dash=dash, op=op, rx=rx)
        if label:
            self.s.text(x + w / 2, y + h / 2 + size * 0.36, label, size, tcol, anchor="middle")

    def ltext(self, lx, ly, t, size=11, fill=BLOCK_TXT, anchor="start", weight=None):
        x, y = self.L(lx, ly)
        self.s.text(x, y, t, size, fill, anchor=anchor, weight=weight)

    def ldiamond(self, cx, cy, w, h, label=None, fill=BLOCK):
        pts = [self.L(cx, cy - h / 2), self.L(cx + w / 2, cy), self.L(cx, cy + h / 2), self.L(cx - w / 2, cy)]
        self.s.poly(pts, fill=fill, stroke="#56616e")
        if label:
            x, y = self.L(cx, cy)
            self.s.text(x, y + 4, label, 11, BLOCK_TXT, anchor="middle")

    def ldot(self, lx, ly, color, r=5, ring=False):
        x, y = self.L(lx, ly)
        self.s.circle(x, y, r, fill=color, stroke="#000000", sw=1)
        if ring:
            self.s.circle(x, y, r + 5, stroke=color, sw=1.5)

    def lbadge(self, lx, ly, n):
        x, y = self.L(lx, ly)
        self.s.badge(x, y, n)

    # 覆蓋層元件（dp）
    def btn(self, dx, dy, dw, dh, label, style="teal", sub=None, op=None, size=13, round_=False):
        fill, stroke, tcol = STYLES[style]
        x, y = self.px(dx, dy)
        w, h = dw * self.k, dh * self.k
        rx = min(w, h) / 2 if round_ else 8
        self.s.rect(x, y, w, h, fill=fill, stroke=stroke, sw=1.5, rx=rx, op=op)
        ty = y + h / 2 + size * 0.36 - (7 if sub else 0)
        self.s.text(x + w / 2, ty, label, size, tcol, anchor="middle", weight="700", op=op)
        if sub:
            self.s.text(x + w / 2, ty + size + 2, sub, 10, tcol, anchor="middle", op=op)

    def dbadge(self, dx, dy, n):
        x, y = self.px(dx, dy)
        self.s.badge(x, y, n)

    def column(self, right, items, top=8, gap=6):
        """在停靠列排一欄按鈕。items: [(label, style, height, sub)]。回傳各鈕 (dx, dy, h)。"""
        x0 = self.side(right)
        y = top
        out = []
        for label, style, hh, sub in items:
            self.btn(x0, y, 88, hh, label, style, sub)
            out.append((x0, y, hh))
            y += hh + gap
        return out


def phone(svg, x, y, k=1.3, canvas=(640, 400), swap=False, label=None):
    return Device(svg, x, y, 800, 360, k, cut_l=32, canvas=canvas, swap=swap, label=label)


# ---------------------------------------------------------------- 畫布占位內容

def menu_frame(d, title):
    d.ltext(320, 52, title, 17, INK, anchor="middle", weight="700")


def canvas_battle(d, selected=(0,)):
    ch = d.ch
    d.lrect(0, 0, 128, ch, fill="#232a33")
    for n in range(4):
        x, y = (n & 1) * 64, (n >> 1) * 100
        sel = n in selected
        d.lrect(x + 1, y + 1, 62, 44, f"幹員 {n + 1}", fill=BLOCK_HI if sel else BLOCK,
                stroke=GREEN if sel else "#56616e", size=10)
        for kk, col in enumerate(("#c0554f", "#4f7fc0", "#b08a4f")):
            bx = 4 if n % 2 == 0 else 68
            by = (48 if n < 2 else 148) + 14 * kk
            d.lrect(bx, by, 56, 10, fill="#1b2129", stroke="#56616e")
            d.lrect(bx, by, 22 + 9 * kk, 10, fill=col, stroke=None)
    d.lrect(0, 90, 128, 10, "全選", fill="#2c3440", size=8)
    for j in range(2):
        for i in range(4):
            d.lrect(32 * i + 1, 207 + 32 * j + 1, 30, 30, "武" if i + j * 4 < 5 else None,
                    fill=BLOCK if i + j * 4 < 5 else "#232a33", size=9)
    d.lrect(1, 272, 126, 127, "小地圖", fill="#202730", size=11)
    d.lrect(128, 0, 512, ch, fill="#161b22", stroke=None)
    for cx, cy, w, h in ((250, 95, 150, 80), (470, 70, 170, 90), (330, 250, 190, 100), (545, 300, 150, 80)):
        d.ldiamond(cx, cy, w, h, "建築")
    d.ltext(384, 20, "地圖（等角視角占位）", 11, MUTED, anchor="middle")
    for i, (ax, ay) in enumerate(((300, 170), (322, 182), (344, 170), (366, 182))):
        d.ldot(ax, ay, TEAL, ring=i in selected)
    for cxv, cyv in ((430, 160), (455, 205), (520, 180), (240, 320)):
        d.ldot(cxv, cyv, GREY, r=4)
    for ex, ey in ((560, 140), (585, 152)):
        d.ldot(ex, ey, RED, r=5)


def canvas_main(d):
    menu_frame(d, "主選單")
    for i, t in enumerate(("公司設定", "開始任務", "載入與儲存", "重新開始", "退出遊戲")):
        d.lrect(201, 130 + 34 * i, 300, 25, t, size=12)


def canvas_conf(d, naming=False):
    d.lrect(28, 22, 100, 60, "標誌", size=11)
    d.ltext(32, 103, "公司名稱：（目前值）", 11)
    d.ltext(32, 125, "玩家名稱：（目前值）", 11)
    if not naming:
        d.ltext(445, 44, "選擇欲變更的選項", 12, INK, anchor="middle")
        for i, t in enumerate(("顏色與標誌", "公司名稱", "玩家名稱", "AI：正常")):
            d.lrect(325, 65 + 25 * i, 240, 20, t, size=11)
    else:
        d.ltext(445, 44, "變更公司名稱", 12, INK, anchor="middle")
        d.lrect(300, 77, 272, 26, fill="#12181f", stroke=GREEN)
        d.ltext(312, 95, "極道企業▏", 12, INK)
        d.lrect(291, 122, 125, 23, "確定", size=11)
        d.lrect(476, 122, 123, 23, "取消", size=11)
    d.lrect(17, 347, 128, 25, "接受", size=11, fill=BLOCK if not naming else "#232a33")
    d.lrect(500, 347, 128, 25, "選單", size=11, fill=BLOCK if not naming else "#232a33")


def canvas_map(d):
    d.lrect(14, 60, 612, 268, fill="#161b22")
    d.ltext(320, 78, "世界地圖（50 塊領地，占位）", 11, MUTED, anchor="middle")
    blocks = ((40, 100, 90, 60), (140, 92, 70, 50), (120, 170, 80, 90), (230, 110, 110, 70), (250, 200, 70, 80),
              (350, 100, 120, 60), (360, 180, 90, 70), (480, 110, 110, 80), (470, 215, 60, 50), (545, 240, 60, 50))
    for i, (x, y, w, h) in enumerate(blocks):
        d.lrect(x, y, w, h, "領地", fill=BLOCK_HI if i == 3 else BLOCK, stroke=GREEN if i == 3 else "#56616e", size=10)
    d.ltext(24, 322, "人口 / 稅 / 擁有 / 狀態（選中領地的資訊列）", 10)
    d.lrect(17, 347, 128, 25, "簡報", size=11)
    d.lrect(375, 346, 30, 25, "稅−", size=9)
    d.lrect(435, 346, 30, 25, "稅+", size=9)
    d.lrect(500, 347, 128, 25, "選單", size=11)


def canvas_brief(d):
    menu_frame(d, "任務簡報")
    d.lrect(20, 76, 462, 232, fill="#161b22")
    for i in range(8):
        d.lrect(30, 88 + 24 * i, 430 - (i % 3) * 60, 12, fill="#2c3440", stroke=None)
    d.ltext(250, 300, "任務簡報內文（占位）", 10, MUTED, anchor="middle")
    d.lrect(427, 316, 26, 22, "◀", size=10)
    d.lrect(461, 316, 26, 22, "▶", size=10)
    d.lrect(500, 87, 127, 22, "資金", size=10, fill="#232a33")
    d.lrect(500, 118, 127, 10, "情報", size=8)
    d.lrect(500, 169, 127, 10, "增強", size=8)
    d.lrect(504, 220, 120, 120, "小地圖", fill="#202730", size=10)
    d.lrect(17, 347, 128, 25, "接受", size=11)
    d.lrect(148, 347, 99, 25, "地圖", size=11)
    d.lrect(500, 347, 128, 25, "選單", size=11)


def canvas_select(d):
    menu_frame(d, "隊伍選擇")
    for n in range(4):
        x = 20 if n % 2 == 0 else 82
        y = 84 if n < 2 else 162
        d.lrect(x, y, 58, 66, f"幹員{n + 1}", fill=BLOCK_HI if n == 0 else BLOCK,
                stroke=GREEN if n == 0 else "#56616e", size=10)
    d.lrect(20, 151, 120, 10, "全員套用", fill="#2c3440", size=8)
    for i, t in enumerate(("研究", "隊伍", "強化", "裝備", "接受")):
        d.lrect(16, 234 + 28 * i, 129, 25, t, size=10, fill=BLOCK_HI if t == "裝備" else BLOCK)
    d.lrect(160, 84, 190, 250, fill="#161b22")
    cx, cy = d.L(255, 120)
    d.s.circle(cx, cy, 12, fill=BLOCK, stroke="#56616e")
    d.lrect(235, 138, 40, 70, fill=BLOCK)
    d.lrect(215, 140, 16, 60, fill=BLOCK)
    d.lrect(279, 140, 16, 60, fill=BLOCK)
    d.lrect(237, 212, 16, 80, fill=BLOCK)
    d.lrect(257, 212, 16, 80, fill=BLOCK)
    d.ltext(255, 320, "幹員與義體部位（占位）", 10, MUTED, anchor="middle")
    for j in range(2):
        for i in range(4):
            d.lrect(366 + 32 * i + 1, 308 + 32 * j + 1, 30, 30, "武" if i + j * 4 < 3 else None,
                    fill=BLOCK if i + j * 4 < 3 else "#232a33", size=9)
    d.lrect(504, 110, 122, 230, fill="#161b22")
    for i in range(11):
        d.lrect(508, 113 + 14 * i, 112, 11, fill=GREEN if i == 4 else "#2c3440", stroke=None, op=0.9 if i == 4 else None)
    d.lrect(500, 347, 128, 25, "選單", size=11)


def canvas_research(d):
    menu_frame(d, "研究")
    d.lrect(20, 84, 122, 120, fill="#161b22")
    for i in range(6):
        d.lrect(24, 87 + 14 * i, 112, 11, fill="#2c3440", stroke=None)
    d.lrect(16, 210, 129, 25, "經費+", size=10)
    d.lrect(16, 260, 129, 25, "經費−", size=10)
    d.lrect(16, 290, 129, 25, "強化", size=10)
    d.lrect(16, 318, 129, 25, "裝備", size=10, fill=BLOCK_HI)
    d.lrect(16, 346, 129, 25, "接受", size=10)
    d.lrect(158, 100, 330, 240, "研究進度圖（占位）", fill="#161b22", size=11)
    d.lrect(504, 110, 122, 230, fill="#161b22")
    for i in range(9):
        d.lrect(508, 113 + 14 * i, 112, 11, fill="#2c3440", stroke=None)
    d.lrect(500, 347, 128, 25, "選單", size=11)


def canvas_debrief(d):
    menu_frame(d, "任務檢討")
    d.lrect(40, 80, 560, 250, fill="#161b22")
    for i, t in enumerate(("任務狀態：完成", "已派幹員：4", "任務耗時", "擊殺敵方幹員", "誤殺平民", "已說服人員", "命中率")):
        d.ltext(70, 110 + 30 * i, t, 11)
        d.lrect(330, 100 + 30 * i, 120, 12, fill="#2c3440", stroke=None)
    d.lrect(16, 346, 129, 25, "接受", size=11)
    d.lrect(500, 347, 128, 25, "選單", size=11)


def canvas_loadsave(d, sel=2):
    menu_frame(d, "載入/儲存")
    for i in range(10):
        hi = i == sel
        d.lrect(165, 100 + 24 * i, 370, 22, fill="#12181f" if hi else "#232a33", stroke=GREEN if hi else "#56616e")
        d.ltext(175, 115 + 24 * i, ("存檔名稱（占位）" if i < 3 else "空"), 10, INK if hi else BLOCK_TXT)
    d.lrect(46, 346, 99, 25, "載入", size=11)
    d.lrect(147, 346, 99, 25, "儲存", size=11)
    d.lrect(501, 346, 126, 25, "選單", size=11)


# ---------------------------------------------------------------- 視覺稿

def std_left(d, back="返回", back_sub="Esc"):
    return d.column(False, [("☰", "grey", 48, "系統"), (back, "grey", 48, back_sub)])


def m01_layout():
    s = Svg(1240, "版面與安全區", "畫布等比縮放後置中。兩側黑邊夠寬時，控制元件停靠在黑邊；不夠寬時浮在地圖上。單位 dp。")
    d = phone(s, 100, 130, 1.3, label="手機 800×360 dp（20:9），畫布 640×400，縮放 0.9 dp/px，側邊列各 96 dp")
    canvas_battle(d)
    x, y = d.px(0, 0)
    s.rect(x, y, 32 * d.k, 360 * d.k, fill="url(#hatch)", rx=10)
    s.text(x + 16 * d.k, y + 22, "瀏海", 11, "#ffb4b4", anchor="middle")
    cols = d.column(False, [("1", "green", 52, None), ("2", "teal", 52, None), ("3", "teal", 52, None), ("4", "teal", 52, None)], gap=4)
    d.btn(d.side(False), 242, 88, 48, "全選", "teal")
    d.btn(d.side(False), 296, 88, 48, "IPA", "blue")
    d.column(True, [("☰", "grey", 48, None), ("暫停", "grey", 48, None), ("武器", "blue", 52, None), ("接續", "amber", 52, None), ("開火", "red", 108, "按住")])
    # 尺寸標註
    x1, y1 = d.px(32, 372)
    x2, _ = d.px(128, 372)
    x3, _ = d.px(704, 372)
    x4, _ = d.px(800, 372)
    for a, b, t in ((x1, x2, "左列 96"), (x2, x3, "畫布 576×360"), (x3, x4, "右列 96")):
        s.line(a + 2, y1, b - 2, y1, stroke=MUTED, marker="arr")
        s.line(b - 2, y1, a + 2, y1, stroke=MUTED, marker="arr")
        s.text((a + b) / 2, y1 + 18, t, 12, MUTED, anchor="middle")
    xa, ya = d.px(0, 372)
    s.text(xa + 16 * d.k, ya + 18, "inset 32", 12, "#ffb4b4", anchor="middle")
    d.dbadge(16, 60, 1)
    d.dbadge(704 + 80, 300, 2)
    d.dbadge(128 + 64, 14, 3)

    top2 = 130 + 360 * 1.3 + 90
    d2 = phone(s, 100, top2, 0.62, canvas=(640, 480), label="手機，HD 畫布 640×480：縮放 0.75 dp/px，側邊列各 144 dp")
    canvas_battle(d2)
    for i in range(4):
        d2.btn(d2.cut_l + 8, 8 + 56 * i, 128, 52, str(i + 1), "teal", size=11)
    d2.btn(d2.cx + d2.cvw + 8, 236, 128, 108, "開火", "red", size=11)
    d2.btn(d2.cx + d2.cvw + 8, 8, 128, 48, "☰", "grey", size=11)

    d3 = Device(s, 660, top2, 1280, 800, 0.37, label="平板 1280×800 dp（16:10），畫布 640×400 滿版：縮放 2.0 dp/px，浮動模式")
    canvas_battle(d3)
    d3.btn(1156, 668, 108, 108, "開火", "red", op=0.75, size=11, round_=True)
    d3.btn(1172, 580, 76, 76, "接續", "amber", op=0.75, size=10, round_=True)
    d3.btn(1208, 16, 56, 56, "☰", "grey", op=0.75, size=10)
    d3.btn(1140, 16, 56, 56, "Ⅱ", "grey", op=0.75, size=10)
    d3.btn(272, 16, 72, 56, "全選", "teal", op=0.75, size=10)
    d3.dbadge(1150, 660, 4)

    y = max(top2 + 360 * 0.62, top2 + 800 * 0.37) + 60
    s.legend(60, y, [
        (1, "安全區：畫布與控制元件都避開瀏海 inset。inset 由 Kotlin 端的 WindowInsets 監聽器傳入，左右兩側各自計算。"),
        (2, "停靠模式：單側黑邊 ≥ 88 dp 時啟用。控制元件畫在黑邊上，不透明，不遮地圖。開火鈕在主手側底部，高 108 dp。"),
        (3, "原版左側面板仍在畫布內照常顯示。手機上它的 IPA 條只有 9 dp 高，所以另給放大面板，不要求玩家直接點。"),
        (4, "浮動模式：黑邊不足 88 dp 時啟用。控制元件浮在地圖上，閒置透明度 60%，手指在地圖上操作時淡到 25%。"),
        (5, "左右手對調：設定開啟後，兩側停靠列互換，浮動元件水平鏡射。畫布位置不變。"),
        (6, "所有可點元件最小 48×48 dp，元件間距至少 4 dp，距螢幕邊緣至少 8 dp。"),
    ])
    s.save("01-layout-safe-area.svg")


def native_screen(s, x, y, w, h, title):
    s.rect(x - 6, y - 6, w + 12, h + 12, fill=BEZEL, rx=16)
    s.rect(x, y, w, h, fill="#151a21", rx=8)
    s.text(x + 24, y + 34, title, 16, INK, weight="700")


def m02_import():
    s = Svg(1240, "首次啟動：匯入原版資料", "這四個畫面是 Android 原生介面（Kotlin），不經遊戲畫布。App 不含原版素材，資料由玩家自備。")
    w, h = 540, 250
    xs, ys = (60, 640), (120, 430)
    # 1
    x, y = xs[0], ys[0]
    native_screen(s, x, y, w, h, "歡迎")
    s.note(x + 24, y + 66, ["極道梟雄需要 1993 年原版遊戲的資料檔才能執行。", "請準備您合法擁有的原版資料夾，或它的 ZIP 壓縮檔。", "資料只會複製到本機的 App 私有空間，不會上傳。"], 13, INK)
    s.rect(x + 24, y + 172, 230, 52, fill="#12302d", stroke=TEAL, sw=1.5, rx=8)
    s.text(x + 139, y + 204, "選擇資料夾", 15, "#d9fffa", anchor="middle", weight="700")
    s.rect(x + 276, y + 172, 230, 52, fill="#1d232b", stroke=GREY, sw=1.5, rx=8)
    s.text(x + 391, y + 204, "選擇 ZIP 檔", 15, INK, anchor="middle", weight="700")
    s.badge(x + w - 20, y + 20, 1)
    # 2
    x, y = xs[1], ys[0]
    native_screen(s, x, y, w, h, "系統檔案選擇器")
    s.rect(x + 24, y + 54, w - 48, 130, fill="#0f1318", stroke="#3a4350", rx=6)
    for i, t in enumerate(("▸ Documents", "▸ Games", "▾ Syndicate", "    DATA/（382 個檔案）")):
        s.text(x + 44, y + 82 + i * 26, t, 13, INK if i >= 2 else MUTED)
    s.rect(x + w - 230, y + 196, 206, 40, fill="#10263f", stroke=BLUE, sw=1.5, rx=8)
    s.text(x + w - 127, y + 222, "使用這個資料夾", 14, "#deeeff", anchor="middle", weight="700")
    s.text(x + 24, y + 222, "畫面由 Android 系統提供", 12, MUTED)
    s.badge(x + w - 20, y + 20, 2)
    # 3
    x, y = xs[0], ys[1]
    native_screen(s, x, y, w, h, "檢核與複製")
    for i, (t, st, col) in enumerate((("尋找資料檔", "382 / 382", GREEN), ("檢核 CRC32", "371 / 382", AMBER), ("複製到 App 私有空間", "等待中", MUTED), ("重建中文任務簡報", "等待中", MUTED))):
        yy = y + 70 + i * 34
        s.text(x + 24, yy, t, 13, INK)
        s.text(x + w - 24, yy, st, 13, col, anchor="end")
        s.rect(x + 24, yy + 8, w - 48, 6, fill="#232a33", rx=3)
        frac = (1.0, 0.97, 0.0, 0.0)[i]
        if frac:
            s.rect(x + 24, yy + 8, (w - 48) * frac, 6, fill=col, rx=3)
    s.rect(x + w - 150, y + 198, 126, 40, fill="#1d232b", stroke=GREY, sw=1.5, rx=8)
    s.text(x + w - 87, y + 224, "取消", 14, INK, anchor="middle", weight="700")
    s.badge(x + w - 20, y + 20, 3)
    # 4
    x, y = xs[1], ys[1]
    native_screen(s, x, y, w, h, "結果")
    s.text(x + 24, y + 64, "成功：382 個檔案通過檢核。", 13, GREEN)
    s.rect(x + 24, y + 78, 180, 44, fill="#12302d", stroke=TEAL, sw=1.5, rx=8)
    s.text(x + 114, y + 106, "開始遊戲", 15, "#d9fffa", anchor="middle", weight="700")
    s.line(x + 24, y + 136, x + w - 24, y + 136, stroke="#3a4350", sw=1)
    s.text(x + 24, y + 160, "失敗時列出明細：", 13, AMBER)
    s.note(x + 24, y + 182, ["缺少 3 個檔案：GAME07.DAT、MAP12.DAT、MISS031.DAT", "內容不符 1 個檔案：HSPR-0.DAT（可能是其他版本）"], 12, INK)
    s.rect(x + w - 200, y + 78, 176, 44, fill="#1d232b", stroke=GREY, sw=1.5, rx=8)
    s.text(x + w - 112, y + 106, "重新選擇", 15, INK, anchor="middle", weight="700")
    s.badge(x + w - 20, y + 20, 4)
    for (ax, ay, bx, by) in ((xs[0] + w + 10, ys[0] + h / 2, xs[1] - 10, ys[0] + h / 2),
                             (xs[0] + w + 10, ys[1] + h / 2, xs[1] - 10, ys[1] + h / 2)):
        s.line(ax, ay, bx, by, stroke=MUTED, sw=2, marker="arr")
    s.path(f"M{xs[1] + w / 2},{ys[0] + h + 10} C{xs[1] + w / 2},{ys[0] + h + 40} {xs[0] + w / 2},{ys[0] + h + 10} {xs[0] + w / 2},{ys[1] - 12}", sw=2, marker="arr")
    s.legend(60, ys[1] + h + 60, [
        (1, "啟動時檢查私有空間是否已有通過檢核的資料。沒有才顯示這個畫面。兩個按鈕分別開啟資料夾選擇器與單檔選擇器。"),
        (2, "資料夾用 ACTION_OPEN_DOCUMENT_TREE，ZIP 用 ACTION_OPEN_DOCUMENT。兩者都不需要儲存權限。Android 11 起不能選 Download 根目錄，說明文字要提示玩家放在子資料夾。"),
        (3, "先比對檔名（不分大小寫，往下找三層），再逐檔算 CRC32 比對清單，全部通過才複製。複製到暫存目錄後整個目錄改名，中斷不會留下半套資料。"),
        (4, "成功後進入遊戲。失敗時列出缺少與不符的檔名，玩家可重新選擇。之後可從系統選單的「重新匯入資料」再進來。"),
    ])
    s.save("02-first-run-import.svg")


def menu_mock(name, title, subtitle, canvas_fn, right_items, legend, extra=None, left_items=None):
    s = Svg(1240, title, subtitle)
    d = phone(s, 100, 120, 1.3)
    canvas_fn(d)
    if left_items is None:
        std_left(d)
    else:
        d.column(False, left_items)
    d.column(True, right_items)
    if extra:
        extra(s, d)
    s.legend(60, 120 + 360 * 1.3 + 56, legend)
    s.save(name)


def lens(s, d, lx, ly, text, n=None, right=False):
    """清單精選時的放大鏡。right 為真時畫在手指右上方。"""
    x, y = d.L(lx, ly)
    bx = x + 96 if right else x - 200
    s.rect(bx, y - 66, 190, 44, fill="#0f1318", stroke=GREEN, sw=1.5, rx=8)
    s.text(bx + 95, y - 38, text, 15, INK, anchor="middle", weight="700")
    if right:
        s.line(bx, y - 30, x + 76, y - 4, stroke=GREEN, sw=1.5)
    else:
        s.line(x - 10, y - 30, x + 24, y - 4, stroke=GREEN, sw=1.5)
    s.finger(x + 56, y + 6)
    if n:
        s.badge(bx, y - 66, n)


def m03_main():
    def extra(s, d):
        d.lbadge(510, 176, 1)
        d.dbadge(704 + 92, 14, 2)
        d.dbadge(32 + 92, 14, 3)
        x, y = d.L(455, 178)
        s.finger(x, y)
    menu_mock("03-main-menu.svg", "主選單", "選單畫面的共通規則：直接點畫布上的項目，或用右側情境快捷列。",
              canvas_main,
              [("公司設定", "teal", 48, "F1"), ("開始任務", "teal", 48, "F2"), ("載入與儲存", "teal", 48, "F3"),
               ("重新開始", "teal", 48, "F4"), ("退出遊戲", "teal", 48, "F5")],
              [(1, "直接點選：手指按下時，引擎收到滑鼠移動，項目依原版的游標停留效果亮起。手指滑到別項，亮起的項目跟著換。放開才送出左鍵點擊。"),
               (2, "情境快捷列：列出本畫面有熱鍵的項目，每顆 88×48 dp。點一下送出對應鍵碼（此處 F1 到 F5）。項目在畫布上的行距只有 31 dp，這一列是保證點得準的路徑。"),
               (3, "系統鈕開啟音效、音樂、控制設定。返回鈕與 Android 返回手勢都送出 Esc。主選單按返回會先跳出離開確認。"),
               (4, "點擊落點不在任何項目內時，取 12 dp 內最近的項目。超出就當作沒點到。")],
              extra=extra)


def m04_conf():
    s = Svg(1240, "公司設定與命名", "文字輸入不在畫布內組字。改用系統輸入對話框，玩家可用任何已安裝的輸入法。")
    d = phone(s, 100, 120, 1.0, label="步驟一：進入命名子面板，引擎的文字欄位取得輸入焦點")
    canvas_conf(d, naming=True)
    std_left(d)
    d.column(True, [("✎ 輸入", "green", 56, "開啟鍵盤"), ("確定", "teal", 48, "Enter"), ("取消", "grey", 48, "Esc")])
    d.lbadge(300, 77, 1)
    d.dbadge(704 + 92, 14, 2)

    y2 = 120 + 360 + 70
    d2 = phone(s, 100, y2, 1.0, label="步驟二：系統輸入對話框（Android 原生 AlertDialog 與 EditText）")
    canvas_conf(d2, naming=True)
    x, y = d2.px(32, 0)
    s.rect(x, y, 768, 360, fill="#000000", op=0.55)
    x, y = d2.px(200, 14)
    s.rect(x, y, 400, 150, fill="#222831", stroke="#4a5563", rx=12)
    s.text(x + 20, y + 30, "變更公司名稱", 15, INK, weight="700")
    s.rect(x + 20, y + 44, 360, 40, fill="#12181f", stroke=GREEN, rx=6)
    s.text(x + 32, y + 70, "極道企業", 16, INK)
    s.text(x + 110, y + 70, "ㄐㄧˊ", 16, AMBER)
    s.text(x + 380, y + 100, "4 / 16", 11, MUTED, anchor="end")
    s.rect(x + 196, y + 108, 84, 32, fill="#1d232b", stroke=GREY, rx=6)
    s.text(x + 238, y + 129, "取消", 13, INK, anchor="middle")
    s.rect(x + 296, y + 108, 84, 32, fill="#12302d", stroke=TEAL, rx=6)
    s.text(x + 338, y + 129, "確定", 13, "#d9fffa", anchor="middle")
    x, y = d2.px(32, 178)
    s.rect(x, y, 768, 182, fill="#1a1f26", stroke="#3a4350")
    s.rect(x + 12, y + 8, 744, 30, fill="#232a33", rx=4)
    s.text(x + 24, y + 28, "候選字：  極   及   集   級   吉   即   急", 13, INK)
    for r in range(3):
        for c in range(11):
            s.rect(x + 14 + c * 67.5, y + 46 + r * 33, 62, 28, fill="#2a313b", rx=4)
    s.text(x + 384, y + 166, "系統輸入法（注音、倉頡、手寫、語音都由系統處理）", 12, MUTED, anchor="middle")
    d2.dbadge(200, 14, 3)
    d2.dbadge(32 + 12, 190, 4)
    s.legend(60, y2 + 360 + 56, [
        (1, "引擎回報文字欄位取得焦點後，覆蓋層顯示「✎ 輸入」。公司設定的命名子面板一進入就自動開啟對話框。"),
        (2, "確定與取消對應引擎在這個子面板認得的 Enter 與 Esc。輸入焦點存在時，字母熱鍵的快捷鈕全部隱藏，避免被當成文字。"),
        (3, "對話框帶入目前名稱與長度上限。按確定後，覆蓋層先清空引擎欄位，再逐字送出文字事件。字型沒有的字會被略過，並提示玩家。"),
        (4, "組字與候選字都在系統對話框內完成，引擎只收到最後的字串。這條路不依賴 winit 的 IME 事件。"),
    ])
    s.save("04-company-naming.svg")


def m05_map():
    def extra(s, d):
        d.lbadge(230, 110, 1)
        d.dbadge(704 + 92, 14, 2)
        d.dbadge(704 + 92, 118, 3)
        x, y = d.L(285, 150)
        s.finger(x, y)
    menu_mock("05-world-map.svg", "世界地圖（領地）", "領地形狀不規則，小塊領地用左右鍵逐一切換。",
              canvas_map,
              [("◀ 領地", "teal", 48, "←"), ("領地 ▶", "teal", 48, "→"), ("稅 −", "amber", 48, "↓  長按 ×10"),
               ("稅 +", "amber", 48, "↑  長按 ×10"), ("簡報", "teal", 48, "B"), ("選單", "grey", 48, "M")],
              [(1, "點領地：座標原樣送出左鍵點擊，由引擎用領地遮罩判定。這裡不做吸附，避免選到鄰近領地。"),
               (2, "◀ 與 ▶ 送出左右方向鍵，引擎依序跳到上一個、下一個可選領地。小領地用這兩顆選。"),
               (3, "稅率鈕送出上下方向鍵，一次 1%。長按 400 ms 後改送 Ctrl 加方向鍵，一次 10%，並每 80 ms 重複。"),
               (4, "簡報與選單對應項目文字裡的加速鍵 B、M。")],
              extra=extra)


def m06_brief():
    def extra(s, d):
        d.dbadge(704 + 92, 14, 1)
        d.dbadge(704 + 92, 118, 2)
        d.lbadge(504, 220, 3)
        x, y = d.L(600, 280)
        s.finger(x, y, hold=True)
    menu_mock("06-briefing.svg", "任務簡報", "翻頁、購買情報與增強、捲動小地圖。",
              canvas_brief,
              [("◀ 上頁", "teal", 48, "←"), ("下頁 ▶", "teal", 48, "→"), ("情報", "amber", 48, "代點"),
               ("增強", "amber", 48, "代點"), ("接受", "green", 48, "A"), ("選單", "grey", 48, "M")],
              [(1, "翻頁鈕送出左右方向鍵。在內文區左右滑動超過 48 dp 也會翻頁。"),
               (2, "情報與增強在畫布上只有 9 dp 高，沒有熱鍵。快捷列的同名鈕會在該項目中心代送一次左鍵點擊。"),
               (3, "小地圖分成上下左右四個區，點一下捲一格。按住 400 ms 後每 80 ms 重複點擊。"),
               (4, "接受進入隊伍選擇。地圖鈕（回世界地圖）直接點畫布，落點容許 12 dp 誤差。")],
              extra=extra)


def m07_select():
    def extra(s, d):
        lens(s, d, 508, 175, "勸服器", 3)
        d.lbadge(20, 84, 1)
        d.lbadge(366, 308, 2)
        d.dbadge(704 + 92, 14, 4)
        x, y = d.L(49, 136)
        s.finger(x, y, hold=True)
        x1, y1 = d.L(382, 324)
        x2, y2 = d.L(111, 195)
        s.path(f"M{x1},{y1} Q{(x1 + x2) / 2},{y1 + 60} {x2 + 8},{y2 + 6}", stroke=AMBER, sw=2, marker="arr", dash="6 4")
        s.finger(x1, y1, color=AMBER)
    menu_mock("07-squad-select.svg", "隊伍選擇與裝備", "原版在這個畫面用到右鍵：切換幹員出擊狀態、拖曳武器給隊友。",
              canvas_select,
              [("研究", "teal", 48, "代點"), ("隊伍", "teal", 48, "代點"), ("強化", "teal", 48, "代點"),
               ("裝備", "teal", 48, "代點"), ("接受", "green", 48, "A"), ("選單", "grey", 48, "M")],
              [(1, "幹員格：點一下切換目前幹員（左鍵）。長按 400 ms 切換出擊或待命（右鍵），震動一下提示。"),
               (2, "武器格：點一下選取。長按後不放開並拖到另一名幹員的格子，把武器交給他（右鍵按下、移動、放開）。"),
               (3, "清單精選：清單行距只有 13 dp。手指按在清單上時，反白行跟著手指移動，上方放大鏡顯示該行文字。手指每移動 48 dp 才換一行，放開即選定，橫向滑出清單則取消。"),
               (4, "左下角五顆項目行距 25 dp，快捷列提供同名鈕代點。「全員套用」那一條只有 9 dp 高，收進左側列當切換鈕。")],
              extra=extra,
              left_items=[("☰", "grey", 48, "系統"), ("返回", "grey", 48, "Esc"), ("全員套用", "amber", 48, "切換")])


def m08_research():
    def extra(s, d):
        lens(s, d, 24, 122, "研究項目名稱", 1, right=True)
        d.dbadge(704 + 92, 14, 2)
    menu_mock("08-research.svg", "研究", "兩個清單都用清單精選，經費用快捷列調整。",
              canvas_research,
              [("經費 +", "amber", 48, "↑  可按住"), ("經費 −", "amber", 48, "↓  可按住"), ("強化", "teal", 48, "代點"),
               ("裝備", "teal", 48, "代點"), ("接受", "green", 48, "A"), ("選單", "grey", 48, "M")],
              [(1, "左側是可研究項目，右側是已有的裝備或義體。兩個清單都用清單精選，做法與隊伍選擇相同。"),
               (2, "經費鈕送出上下方向鍵，只有在引擎顯示經費按鈕時才出現。按住 400 ms 後每 80 ms 重複。"),
               (3, "選定研究項目後畫布上出現的「研究」「取消」兩顆，行距 23 dp，直接點即可，落點容許 12 dp 誤差。"),
               (4, "強化與裝備是分頁切換鈕，快捷列代點。")],
              extra=extra)


def m13_debrief():
    def extra(s, d):
        d.dbadge(704 + 92, 14, 1)
    menu_mock("13-debrief.svg", "任務檢討", "只有確認與離開兩個動作。",
              canvas_debrief,
              [("接受", "green", 56, "A"), ("選單", "grey", 48, "M")],
              [(1, "接受回到世界地圖，選單回到主選單。兩者都可直接點畫布，也可用快捷列。"),
               (2, "進入這個畫面時寫入一次自動存檔，內容是公司層的進度（資金、領地、幹員、研究）。")],
              extra=extra)


def m14_loadsave():
    def extra(s, d):
        lens(s, d, 400, 152, "第 3 格：存檔名稱", 1)
        d.dbadge(704 + 92, 14, 2)
        d.dbadge(704 + 92, 126, 3)
    menu_mock("14-load-save.svg", "載入與儲存", "先選格，再決定載入、儲存或改名。選格時不會自動彈出鍵盤。",
              canvas_loadsave,
              [("載入", "teal", 48, "代點"), ("儲存", "green", 48, "代點"), ("✎ 命名", "blue", 48, "開啟鍵盤"), ("選單", "grey", 48, "M")],
              [(1, "十個存檔格行距 22 dp，用清單精選選格。放開後引擎讓該格的文字欄位取得焦點並反白。"),
               (2, "載入與儲存代點畫布上的同名按鈕。引擎要求存檔名稱不能是空的。名稱為空時按儲存，覆蓋層先填入預設名稱（例如「存檔 12-09 21:30」）再送出。"),
               (3, "命名鈕開啟系統輸入對話框，流程與公司命名相同。只有按這顆才會出現鍵盤。"),
               (4, "存檔寫在 App 私有空間。存檔內容是公司層進度，任務進行中的狀態不在存檔內。")],
              extra=extra)


def m09_battle_phone():
    s = Svg(1240, "戰場（手機，停靠模式）", "左列管「選誰」，右列管「做什麼」，地圖區直接用手勢下指令。")
    d = phone(s, 100, 120, 1.3)
    canvas_battle(d, selected=(0, 1))
    d.column(False, [("1", "green", 52, "已選"), ("2", "green", 52, "已選"), ("3", "teal", 52, None), ("4", "teal", 52, None)], gap=4)
    d.btn(d.side(False), 242, 88, 48, "全選", "teal", "鍵 0")
    d.btn(d.side(False), 296, 88, 48, "IPA", "blue", "開面板")
    d.column(True, [("☰", "grey", 48, "系統"), ("暫停", "grey", 48, "鍵 P"), ("武器", "blue", 52, "開面板"), ("接續", "amber", 52, "排入佇列"), ("開火", "red", 108, "按住或點一下鎖定")])
    # 移動標記
    x, y = d.L(420, 260)
    s.circle(x, y, 9, stroke=GREEN, sw=2)
    s.circle(x, y, 17, stroke=GREEN, sw=1.5, op=0.6)
    s.finger(x + 26, y + 22)
    x1, y1 = d.L(333, 176)
    s.line(x1, y1, x - 8, y - 6, stroke=GREEN, sw=1.5, dash="5 4")
    # 開火
    xe, ye = d.L(560, 140)
    s.circle(xe, ye, 13, stroke=RED, sw=2)
    s.line(xe - 20, ye, xe + 20, ye, stroke=RED, sw=1.5)
    s.line(xe, ye - 20, xe, ye + 20, stroke=RED, sw=1.5)
    d.lbadge(398, 246, 1)
    d.lbadge(596, 118, 2)
    d.dbadge(32 + 92, 14, 3)
    d.dbadge(32 + 92, 302, 4)
    d.dbadge(704 + 92, 122, 5)
    d.dbadge(704 + 92, 180, 6)
    d.dbadge(704 + 92, 242, 7)
    d.lbadge(112, 290, 8)
    d.dbadge(704 + 92, 14, 9)
    s.legend(60, 120 + 360 * 1.3 + 56, [
        (1, "點地圖：選取中的幹員走到該點（左鍵）。點到路人是跟隨，點到車輛是上下車，點到地上的武器是撿起。落點 20 dp 內有目標時吸附到目標。"),
        (2, "開火：按住開火鈕，另一指點住目標（右鍵按下），拖動可改瞄準點，放開停火。單手時在地圖上長按 350 ms 也會開火。"),
        (3, "幹員鈕：點一下只選這名（鍵 1 到 4）。長按 400 ms 加入或移出選取（Ctrl 加數字鍵）。400 ms 內連點兩下，畫面置中到該幹員。"),
        (4, "IPA 鈕開啟放大的 IPA 面板。全選鈕送出鍵 0，在全隊與單人之間切換。"),
        (5, "武器鈕開啟放大的武器面板。勸服器也在這裡選，選定後幹員靠近目標就會自動勸服。"),
        (6, "接續是切換鈕。開啟時，點地圖的移動、上車、撿武器都帶 Ctrl，排到目前行動之後執行。"),
        (7, "開火鈕高 108 dp。按住是暫時開火模式。快速點一下（250 ms 內）會鎖定開火模式，再點一下解除。"),
        (8, "小地圖：點一下，選取中的幹員走到該位置。單指或雙指在主地圖上拖曳是捲動畫面。"),
        (9, "系統鈕與 Android 返回手勢都開啟系統選單並暫停遊戲，不會直接放棄任務。"),
    ])
    s.save("09-battle-phone.svg")


def m10_battle_tablet():
    s = Svg(1240, "戰場（平板，浮動模式）", "畫布滿版時沒有黑邊。原版面板夠大，直接點；地圖上只留五個浮動元件。")
    d = Device(s, 108, 120, 1280, 800, 0.8)
    canvas_battle(d, selected=(0,))
    d.btn(1156, 668, 108, 108, "開火", "red", "按住", op=0.8, round_=True)
    d.btn(1172, 576, 76, 76, "接續", "amber", op=0.8, round_=True)
    d.btn(1208, 16, 56, 56, "☰", "grey", op=0.8)
    d.btn(1140, 16, 56, 56, "Ⅱ", "grey", "暫停", op=0.8)
    d.btn(272, 16, 76, 56, "全選", "teal", "鍵 0", op=0.8)
    # 面板上的觸控區外框
    for n in range(4):
        d.lrect((n & 1) * 64, (n >> 1) * 100, 64, 46, fill="none", stroke=TEAL, dash="5 4")
        for kk in range(3):
            bx = 0 if n % 2 == 0 else 64
            by = (48 if n < 2 else 148) + 14 * kk - 2
            d.lrect(bx, by, 64, 14, fill="none", stroke=BLUE, dash="3 3")
    for j in range(2):
        for i in range(4):
            d.lrect(32 * i, 207 + 32 * j, 32, 32, fill="none", stroke=TEAL, dash="5 4")
    d.lrect(0, 271, 128, 129, fill="none", stroke=TEAL, dash="5 4")
    x, y = d.L(440, 240)
    s.finger(x, y)
    s.circle(x, y, 26, stroke=GREEN, sw=1.5, op=0.6)
    d.lbadge(20, 8, 1)
    d.lbadge(120, 62, 2)
    d.lbadge(120, 215, 3)
    d.dbadge(1156, 668, 4)
    d.dbadge(272, 16, 5)
    d.lbadge(120, 280, 6)
    s.legend(60, 120 + 800 * 0.8 + 56, [
        (1, "幹員格在平板上是 128×92 dp，直接點。點一下選取，長按 400 ms 加入或移出選取。"),
        (2, "IPA 條高 20 dp、行距 28 dp。觸控區擴成整個行距（藍色虛線），按下後左右拖動調整數值。若該幹員在選取中，選取中的幹員一起變動。"),
        (3, "武器格 64×64 dp，直接點。長按 400 ms 跳出動作表：全隊使用、丟棄。"),
        (4, "開火鈕與接續鈕浮在主手側下方，閒置透明度 60%。手指在地圖上操作時，其他浮動元件淡到 25%。"),
        (5, "原版的全選條只有 20 dp 高，另給一顆浮動鈕。"),
        (6, "小地圖 256 dp 見方，點一下移動。地圖手勢與手機相同。"),
    ])
    s.save("10-battle-tablet.svg")


def gesture_card(s, x, y, w, h, n, title, lines):
    s.rect(x, y, w, h, fill="#151a21", stroke="#2f3742", rx=10)
    s.badge(x + 20, y + 22, n)
    s.text(x + 38, y + 27, title, 15, INK, weight="700")
    s.rect(x + 14, y + 42, w - 28, 118, fill="#161b22", stroke="#2f3742", rx=6)
    yy = y + 182
    for ln in lines:
        for seg in wrap(ln, 12.5, w - 28):
            s.text(x + 14, yy, seg, 12.5, INK)
            yy += 19
    return x + 14, y + 42, w - 28, 118


def m11_gestures():
    s = Svg(1240, "戰場手勢", "地圖區的八個手勢。括號內是送進引擎的事件。")
    w, h, gx, gy = 272, 262, 18, 18
    x0, y0 = 50, 100
    cards = []
    defs = [
        ("點一下：移動", ["按下到放開位移 < 12 dp，且未達長按時間。", "（滑鼠移動、左鍵按下、左鍵放開）"]),
        ("長按：開火", ["不動 350 ms 後開火並震動。拖動改瞄準，放開停火。", "（滑鼠移動、右鍵按下 … 右鍵放開）"]),
        ("開火鈕加點地圖", ["一指按住開火鈕，另一指碰地圖立即開火，沒有延遲。", "（右鍵按下 … 右鍵放開）"]),
        ("拖曳：捲動地圖", ["單指位移 ≥ 12 dp 或雙指同時拖曳。畫面跟著手指走。", "（中鍵按下、相對移動、中鍵放開）"]),
        ("突擊", ["開火中，第二指點地圖。IPA 全開，邊走邊打。", "（右鍵按住時送左鍵按下與放開）"]),
        ("接續", ["接續鈕亮著時點地圖，指令排到目前行動之後。", "（Ctrl 按下、左鍵點擊、Ctrl 放開）"]),
        ("點小地圖：移動", ["落在畫布的小地圖範圍內，座標原樣送出。", "（滑鼠移動、左鍵按下、左鍵放開）"]),
        ("點目標：跟隨、上車、撿拾", ["落點 20 dp 內有人、車或武器時吸附到它。", "（滑鼠移動到目標、左鍵點擊）"]),
    ]
    for i, (t, ls) in enumerate(defs):
        cx = x0 + (i % 4) * (w + gx)
        cy = y0 + (i // 4) * (h + gy)
        cards.append(gesture_card(s, cx, cy, w, h, i + 1, t, ls))
    # 1 tap
    ax, ay, aw, ah = cards[0]
    s.circle(ax + 60, ay + 80, 6, fill=TEAL, stroke="#000", sw=1)
    s.line(ax + 68, ay + 76, ax + 150, ay + 50, stroke=GREEN, dash="5 4")
    s.circle(ax + 160, ay + 46, 10, stroke=GREEN, sw=2)
    s.finger(ax + 184, ay + 66)
    # 2 long press
    ax, ay, aw, ah = cards[1]
    s.circle(ax + 50, ay + 84, 6, fill=TEAL, stroke="#000", sw=1)
    s.circle(ax + 170, ay + 44, 6, fill=RED, stroke="#000", sw=1)
    s.line(ax + 58, ay + 80, ax + 162, ay + 46, stroke=RED, sw=2, dash="2 5")
    s.finger(ax + 192, ay + 66, hold=True)
    s.text(ax + 214, ay + 108, "350 ms", 11, MUTED, anchor="middle")
    # 3 fire button + tap
    ax, ay, aw, ah = cards[2]
    s.rect(ax + aw - 62, ay + 60, 52, 50, fill="#3a1617", stroke=RED, sw=1.5, rx=8)
    s.text(ax + aw - 36, ay + 78, "開火", 12, "#ffe3e3", anchor="middle", weight="700")
    s.finger(ax + aw - 30, ay + 104, color="#ffb4b4")
    s.circle(ax + 40, ay + 86, 6, fill=TEAL, stroke="#000", sw=1)
    s.circle(ax + 120, ay + 40, 6, fill=RED, stroke="#000", sw=1)
    s.line(ax + 48, ay + 82, ax + 112, ay + 44, stroke=RED, sw=2, dash="2 5")
    s.finger(ax + 134, ay + 56)
    # 4 pan
    ax, ay, aw, ah = cards[3]
    s.finger(ax + 70, ay + 76)
    s.finger(ax + 106, ay + 52)
    s.line(ax + 96, ay + 82, ax + 176, ay + 82, stroke="#ffffff", sw=2, marker="arrw")
    s.line(ax + 132, ay + 52, ax + 212, ay + 52, stroke="#ffffff", sw=2, marker="arrw")
    s.text(ax + 150, ay + 108, "內容跟著手指移動", 11, MUTED, anchor="middle")
    # 5 assault
    ax, ay, aw, ah = cards[4]
    s.circle(ax + 44, ay + 90, 6, fill=TEAL, stroke="#000", sw=1)
    s.circle(ax + 200, ay + 34, 6, fill=RED, stroke="#000", sw=1)
    s.line(ax + 52, ay + 86, ax + 192, ay + 36, stroke=RED, sw=2, dash="2 5")
    s.finger(ax + 212, ay + 52, hold=True, color="#ffb4b4")
    s.line(ax + 52, ay + 92, ax + 112, ay + 92, stroke=GREEN, dash="5 4")
    s.circle(ax + 122, ay + 92, 9, stroke=GREEN, sw=2)
    s.finger(ax + 144, ay + 104)
    # 6 queue
    ax, ay, aw, ah = cards[5]
    s.rect(ax + aw - 62, ay + 8, 52, 36, fill="#3a2c0c", stroke=AMBER, sw=1.5, rx=8)
    s.text(ax + aw - 36, ay + 31, "接續", 12, "#fff3d1", anchor="middle", weight="700")
    s.circle(ax + 30, ay + 90, 6, fill=TEAL, stroke="#000", sw=1)
    pts = [(ax + 80, ay + 60), (ax + 130, ay + 94), (ax + 186, ay + 70)]
    prev = (ax + 36, ay + 88)
    for i, (px_, py_) in enumerate(pts):
        s.line(prev[0], prev[1], px_, py_, stroke=AMBER, dash="5 4")
        s.circle(px_, py_, 9, stroke=AMBER, sw=2)
        s.text(px_, py_ + 4, i + 1, 10, AMBER, anchor="middle")
        prev = (px_, py_)
    # 7 minimap
    ax, ay, aw, ah = cards[6]
    s.rect(ax + 12, ay + 12, 94, 94, fill="#202730", stroke="#56616e")
    s.text(ax + 59, ay + 30, "小地圖", 11, BLOCK_TXT, anchor="middle")
    s.circle(ax + 40, ay + 60, 3, fill=TEAL)
    s.finger(ax + 84, ay + 84)
    s.line(ax + 120, ay + 60, ax + 170, ay + 60, stroke=MUTED, marker="arr")
    s.text(ax + 210, ay + 64, "走到該處", 12, INK, anchor="middle")
    # 8 snap
    ax, ay, aw, ah = cards[7]
    s.circle(ax + 120, ay + 56, 6, fill=GREY, stroke="#000", sw=1)
    s.circle(ax + 120, ay + 56, 26, stroke=AMBER, sw=1.5, dash="4 4")
    s.text(ax + 120, ay + 104, "吸附半徑 20 dp", 11, MUTED, anchor="middle")
    s.finger(ax + 142, ay + 70)
    s.circle(ax + 40, ay + 86, 6, fill=TEAL, stroke="#000", sw=1)
    s.line(ax + 48, ay + 82, ax + 112, ay + 58, stroke=AMBER, dash="5 4")
    yb = y0 + 2 * (h + gy) + 30
    s.note(60, yb, [
        "所有滑鼠鍵按下之前，先送一次滑鼠移動到同一點。引擎靠滑鼠移動事件判定游標下的目標，少了這一步會點不到人。",
        "勸服器不需要手勢：在武器面板選定後，幹員靠近可勸服的目標就會自動發動。",
        "FreeSynd 沒有框選。多選靠幹員鈕的長按，或全選鈕。",
    ], 13, INK)
    s.touch(yb + 70)
    s.save("11-battle-gestures.svg")


def m12_popovers():
    s = Svg(1240, "戰場面板：IPA、武器、系統選單", "手機上原版面板太小的部分，改用放大面板操作。面板內容是畫布對應區域的即時放大影像。")
    k = 1.0
    # IPA
    d = phone(s, 100, 120, k, label="IPA 面板（點左列的 IPA 鈕開啟）")
    canvas_battle(d, selected=(0, 1))
    d.column(False, [("1", "green", 52, None), ("2", "green", 52, None), ("3", "teal", 52, None), ("4", "teal", 52, None)], gap=4)
    d.btn(d.side(False), 242, 88, 48, "全選", "teal")
    d.btn(d.side(False), 296, 88, 48, "IPA", "blue", "關閉")
    d.column(True, [("☰", "grey", 48, None), ("暫停", "grey", 48, None), ("武器", "blue", 52, None), ("接續", "amber", 52, None), ("開火", "red", 108, None)])
    x, y = d.px(136, 8)
    s.rect(x, y, 330, 344, fill="#10151b", stroke=BLUE, sw=1.5, rx=10, op=0.97)
    for i in range(4):
        st = "green" if i == 0 else "grey"
        f, st2, tc = STYLES[st]
        s.rect(x + 12 + i * 78, y + 10, 70, 48, fill=f, stroke=st2, rx=8)
        s.text(x + 47 + i * 78, y + 40, f"幹員 {i + 1}", 13, tc, anchor="middle", weight="700")
    for i, (t, col, frac) in enumerate((("腎上腺素", "#c0554f", 0.45), ("感知", "#4f7fc0", 0.6), ("智力", "#b08a4f", 0.75))):
        yy = y + 70 + i * 64
        s.text(x + 14, yy + 34, t, 13, INK)
        s.rect(x + 84, yy + 4, 234, 56, fill="none", stroke="#2f3742", dash="3 3", rx=6)
        s.rect(x + 90, yy + 20, 222, 24, fill="#1b2129", stroke="#56616e")
        s.rect(x + 90, yy + 20, 222 * frac, 24, fill=col)
        s.line(x + 90 + 222 * frac + 30, yy + 16, x + 90 + 222 * frac + 30, yy + 48, stroke="#ffffff", sw=2)
    s.finger(x + 90 + 222 * 0.6, y + 70 + 64 + 32)
    f, st2, tc = STYLES["amber"]
    s.rect(x + 12, y + 284, 150, 50, fill=f, stroke=st2, rx=8)
    s.text(x + 87, y + 314, "IPA 全開", 14, tc, anchor="middle", weight="700")
    f, st2, tc = STYLES["grey"]
    s.rect(x + 174, y + 284, 144, 50, fill=f, stroke=st2, rx=8)
    s.text(x + 246, y + 314, "關閉", 14, tc, anchor="middle", weight="700")
    s.badge(x + 12, y + 10, 1)
    s.badge(x + 84, y + 74, 2)
    s.badge(x + 12, y + 284, 3)

    # 武器
    y2 = 120 + 360 + 70
    d2 = phone(s, 100, y2, k, label="武器面板（點右列的武器鈕開啟）與長按動作表")
    canvas_battle(d2, selected=(0, 1))
    d2.column(False, [("1", "green", 52, None), ("2", "green", 52, None), ("3", "teal", 52, None), ("4", "teal", 52, None)], gap=4)
    d2.btn(d2.side(False), 242, 88, 48, "全選", "teal")
    d2.btn(d2.side(False), 296, 88, 48, "IPA", "blue")
    d2.column(True, [("☰", "grey", 48, None), ("暫停", "grey", 48, None), ("武器", "blue", 52, "關閉"), ("接續", "amber", 52, None), ("開火", "red", 108, None)])
    x, y = d2.px(440, 108)
    s.rect(x, y, 256, 144, fill="#10151b", stroke=BLUE, sw=1.5, rx=10, op=0.97)
    names = ("勸服器", "手槍", "衝鋒槍", "醫療包", "掃描器")
    for j in range(2):
        for i in range(4):
            idx = i + j * 4
            hi = idx == 2
            s.rect(x + 10 + i * 60, y + 10 + j * 64, 56, 56, fill=BLOCK_HI if hi else (BLOCK if idx < 5 else "#1b2129"),
                   stroke=GREEN if hi else "#56616e", rx=4)
            if idx < 5:
                s.text(x + 38 + i * 60, y + 42 + j * 64, names[idx], 11, BLOCK_TXT, anchor="middle")
    s.finger(x + 10 + 3 * 60 + 40, y + 10 + 44, hold=True)
    ax, ay = x - 190, y - 20
    s.rect(ax, ay, 176, 168, fill="#222831", stroke="#4a5563", rx=10)
    s.text(ax + 14, ay + 26, "醫療包", 13, MUTED)
    for i, (t, sub) in enumerate((("全隊使用", "Ctrl 加左鍵"), ("丟棄", "右鍵"), ("取消", ""))):
        s.rect(ax + 10, ay + 36 + i * 44, 156, 40, fill="#1d232b", stroke=GREY, rx=6)
        s.text(ax + 24, ay + 61 + i * 44, t, 13, INK, weight="700")
        s.text(ax + 156, ay + 61 + i * 44, sub, 10, MUTED, anchor="end")
    s.badge(x + 10, y + 10, 4)
    s.badge(ax, ay, 5)

    # 系統選單
    y3 = y2 + 360 + 70
    d3 = phone(s, 100, y3, k, label="系統選單（點 ☰ 或按 Android 返回；開啟時遊戲暫停）")
    canvas_battle(d3)
    x, y = d3.px(32, 0)
    s.rect(x, y, 768, 360, fill="#000000", op=0.6)
    x, y = d3.px(180, 14)
    s.rect(x, y, 472, 332, fill="#222831", stroke="#4a5563", rx=12)
    s.text(x + 20, y + 32, "遊戲暫停", 16, INK, weight="700")
    left = (("繼續", "green"), ("放棄任務", "red"), ("幹員自毀", "red"), ("重新匯入資料", "grey"))
    for i, (t, st) in enumerate(left):
        f, st2, tc = STYLES[st]
        s.rect(x + 20, y + 48 + i * 58, 200, 50, fill=f, stroke=st2, rx=8)
        s.text(x + 120, y + 78 + i * 58, t, 14, tc, anchor="middle", weight="700")
    rows = (("音效", "開"), ("音樂", "開"), ("左右手對調", "關"), ("長按開火", "開"), ("震動回饋", "開"), ("浮動元件透明度", "60%"))
    for i, (t, v) in enumerate(rows):
        yy = y + 48 + i * 46
        s.rect(x + 240, yy, 212, 40, fill="#1d232b", stroke="#3a4350", rx=6)
        s.text(x + 252, yy + 25, t, 13, INK)
        s.text(x + 440, yy + 25, v, 13, TEAL, anchor="end", weight="700")
    s.badge(x + 20, y + 48, 6)
    s.badge(x + 20, y + 106, 7)
    s.badge(x + 240, y + 48, 8)
    s.legend(60, y3 + 360 + 56, [
        (1, "上排選擇要調整的幹員。若該幹員在選取中，引擎會讓選取中的幹員一起變動。"),
        (2, "每條滑桿的觸控列高 56 dp。按下與拖動時，覆蓋層在原版 IPA 條的對應位置送出左鍵按下、滑鼠移動、左鍵放開。條內影像取自畫布，白線是依賴值標記。"),
        (3, "IPA 全開：依序在三條 IPA 條的最右端各送一次左鍵點擊。"),
        (4, "武器格放大到 56 dp。點一下在該格的畫布位置送左鍵點擊（選取或取消選取）。"),
        (5, "長按 400 ms 跳出動作表。全隊使用送 Ctrl 加左鍵（醫療包與能量護盾適用），丟棄送右鍵。"),
        (6, "開啟選單時若遊戲未暫停，覆蓋層送出鍵 P；關閉時再送一次恢復。"),
        (7, "放棄任務送 Esc，幹員自毀送 Ctrl 加 D。兩者都要再確認一次。"),
        (8, "音效與音樂開關送 F10、F9。其餘四項是覆蓋層自己的設定，存在 App 私有空間。"),
    ])
    s.save("12-battle-panels.svg")


def node(s, x, y, w, h, title, sub=None, color=TEAL):
    s.rect(x, y, w, h, fill="#151a21", stroke=color, sw=1.8, rx=10)
    s.text(x + w / 2, y + (h / 2 + 5 if not sub else h / 2 - 3), title, 14, INK, anchor="middle", weight="700")
    if sub:
        s.text(x + w / 2, y + h / 2 + 15, sub, 11, MUTED, anchor="middle")


def elabel(s, x, y, lines, anchor="middle"):
    for i, ln in enumerate(lines):
        s.text(x, y + i * 16, ln, 11.5, "#c9d3de", anchor=anchor)


def both(s, x1, y1, x2, y2):
    s.line(x1, y1, x2, y2, marker="arr")
    s.line(x2, y2, x1, y1, marker="arr")


def m15_state():
    s = Svg(1240, "覆蓋層狀態機", "三個互相獨立的狀態機：地圖區手勢、開火模式、覆蓋層模式。")
    s.text(40, 108, "地圖區手勢（以第一根落在地圖區的手指為主）", 15, INK, weight="700")
    node(s, 60, 250, 150, 60, "Idle", "沒有手指")
    node(s, 330, 250, 170, 60, "Pending", "已按下，未判定")
    node(s, 690, 130, 200, 60, "Pan", "中鍵按住，送相對移動", AMBER)
    node(s, 690, 250, 200, 60, "Click", "送出左鍵點擊", GREEN)
    node(s, 690, 370, 200, 60, "Aim", "右鍵按住，拖動改瞄準", RED)
    node(s, 1010, 370, 190, 60, "Assault", "Aim 中送一次左鍵點擊", RED)
    s.line(210, 280, 328, 280, marker="arr")
    elabel(s, 269, 268, ["按下"])
    s.path("M500,262 C570,240 600,170 688,162", marker="arr")
    elabel(s, 548, 176, ["位移 ≥ 12 dp", "或第二指落下"])
    s.line(500, 280, 688, 280, marker="arr")
    elabel(s, 594, 268, ["放開，位移 < 12 dp"])
    s.path("M500,298 C570,320 600,390 688,398", marker="arr")
    elabel(s, 540, 372, ["不動滿 350 ms", "（長按開火開啟時）"])
    s.path("M135,310 C135,470 520,470 688,416", marker="arr")
    elabel(s, 330, 462, ["開火模式不是 Off 時按下：跳過 Pending"])
    s.line(890, 392, 1008, 392, marker="arr")
    elabel(s, 949, 380, ["第二指點一下"])
    s.line(1008, 414, 892, 414, marker="arr")
    elabel(s, 949, 432, ["送完即回"])
    elabel(s, 910, 152, ["離開：手指全部放開。", "送中鍵放開，回 Idle。"], anchor="start")
    elabel(s, 910, 278, ["送完立即回 Idle。"], anchor="start")
    elabel(s, 790, 456, ["離開：該指放開，或開火鈕放開。", "送右鍵放開，回 Idle。"])

    y0 = 560
    s.text(40, y0, "開火模式（開火鈕）", 15, INK, weight="700")
    node(s, 60, y0 + 50, 130, 56, "Off")
    node(s, 300, y0 + 50, 130, 56, "Hold", "按住中", RED)
    node(s, 300, y0 + 190, 130, 56, "Latched", "鎖定", RED)
    s.line(190, y0 + 66, 298, y0 + 66, marker="arr")
    elabel(s, 244, y0 + 56, ["按下"])
    s.line(298, y0 + 92, 192, y0 + 92, marker="arr")
    elabel(s, 244, y0 + 112, ["放開：按超過 250 ms", "或期間有瞄準"])
    s.line(365, y0 + 106, 365, y0 + 188, marker="arr")
    elabel(s, 374, y0 + 142, ["放開：250 ms 內", "且期間沒有瞄準"], anchor="start")
    s.path(f"M300,{y0 + 218} C170,{y0 + 218} 125,{y0 + 180} 125,{y0 + 108}", marker="arr")
    elabel(s, 190, y0 + 240, ["再按一下"])

    x1 = 600
    s.text(x1, y0, "覆蓋層模式", 15, INK, weight="700")
    node(s, x1, y0 + 90, 150, 56, "Normal", "依畫面顯示元件")
    node(s, x1 + 270, y0 + 30, 180, 50, "Panel", "IPA、武器、動作表", BLUE)
    node(s, x1 + 270, y0 + 93, 180, 50, "SystemMenu", "暫停中", GREY)
    node(s, x1 + 270, y0 + 156, 180, 50, "TextPrompt", "系統輸入對話框", GREEN)
    node(s, x1, y0 + 200, 150, 56, "Suspended", "沒有繪圖表面", AMBER)
    both(s, x1 + 152, y0 + 104, x1 + 268, y0 + 58)
    both(s, x1 + 152, y0 + 118, x1 + 268, y0 + 118)
    both(s, x1 + 152, y0 + 132, x1 + 268, y0 + 178)
    both(s, x1 + 75, y0 + 148, x1 + 75, y0 + 198)
    elabel(s, x1 + 84, y0 + 178, ["切到背景 / 回前景"], anchor="start")
    elabel(s, x1 + 462, y0 + 52, ["進：面板鈕、長按武器", "出：點面板外"], anchor="start")
    elabel(s, x1 + 462, y0 + 114, ["進：☰、返回", "出：繼續"], anchor="start")
    elabel(s, x1 + 462, y0 + 177, ["進：✎ 輸入", "出：確定或取消"], anchor="start")
    s.note(60, y0 + 300, [
        "進入 Panel、SystemMenu、TextPrompt、Suspended 時，地圖區手勢強制回 Idle：按住中的右鍵與中鍵先放開，開火模式回 Off。",
        "畫面切換（引擎回報的畫面代號改變）時同樣強制歸零，避免上一個畫面的按鍵狀態留到下一個畫面。",
    ], 13, INK)
    s.touch(y0 + 350)
    s.save("15-overlay-state-machine.svg")


def main():
    os.makedirs(OUT, exist_ok=True)
    m01_layout()
    m02_import()
    m03_main()
    m04_conf()
    m05_map()
    m06_brief()
    m07_select()
    m08_research()
    m09_battle_phone()
    m10_battle_tablet()
    m11_gestures()
    m12_popovers()
    m13_debrief()
    m14_loadsave()
    m15_state()


if __name__ == "__main__":
    main()
