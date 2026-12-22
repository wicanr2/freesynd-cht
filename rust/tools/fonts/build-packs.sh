#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# 產生日文、簡體中文字型包 rust/assets/fonts/{japanese,chinese-cn}-{16,12}.fnt（就地覆寫）。
# 字集與字型見 build_pack.py。語言檔、覆蓋層文字（crates/fs-touch/src/text.rs）或簡報譯文改了字就重跑。
# 在容器內執行；主機只需要 docker 與 /usr/share/fonts 裡的 Noto Sans CJK 與 DejaVu Sans。
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
rust="$(cd "$here/../.." && pwd)"
repo="$(cd "$rust/.." && pwd)"
image=freesynd-rs-fonts
for d in "$repo/tools" "$rust/assets/fonts" "$rust/assets/lang" "$rust/crates/fs-touch/src" /usr/share/fonts; do
  test -d "$d" || { echo "缺目錄 $d" >&2; exit 1; }
done
for f in /usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf; do
  test -f "$f" || { echo "缺字型 $f" >&2; exit 1; }
done
docker image inspect "$image" >/dev/null 2>&1 || timeout 600 docker build -q -t "$image" "$here"
timeout 300 docker run --rm --network none -u "$(id -u):$(id -g)" --memory 1g --cpus 1 --pids-limit 64 \
  --log-opt max-size=10m --log-opt max-file=3 --name "fsr-fonts-$$" \
  -v "$repo/tools:/tools:ro" -v "$here:/work:ro" -v "$rust/assets/lang:/rust/assets/lang:ro" \
  -v "$rust/crates/fs-touch/src:/rust/crates/fs-touch/src:ro" -v "$rust/assets/fonts:/fonts" \
  -v /usr/share/fonts:/usr/share/fonts:ro \
  -e PYTHONDONTWRITEBYTECODE=1 "$image" \
  sh -c 'mkdir -p /tmp/out && for l in ja sc; do python3 /work/build_pack.py $l /rust /tmp/out || exit 1; done && cp /tmp/out/*.fnt /fonts/'
