# SPDX-License-Identifier: GPL-3.0-or-later
# 依 marks.txt 算按鍵前後各 8 秒錄音的 RMS（S16 交錯取樣，聲道數不影響 RMS）。
import array, math
raw = open("/out/audio.raw", "rb").read()
marks = {l.split()[0]: int(l.split()[2]) for l in open("/out/marks.txt")}
def rms(a, b):
    a -= a % 4; b -= b % 4
    s = array.array("h"); s.frombytes(raw[a:b])
    return math.sqrt(sum(x * x for x in s) / max(1, len(s))), max((abs(x) for x in s), default=0)
print("按鍵前 8 秒 RMS %.1f 峰值 %d" % rms(marks["before"], marks["presses"]))
print("按鍵後 8 秒 RMS %.1f 峰值 %d" % rms(marks["after"], marks["end"]))
sec = 88200
print("每秒 RMS：", " ".join("%.0f" % rms(i, i + sec)[0] for i in range(0, len(raw) - sec, sec)))
print("標記（秒）：", {k: round(v / sec, 1) for k, v in marks.items()})
