# 推廣片合成環境（make.sh 的 assets.sh、compose.sh 使用）：ffmpeg、ImageMagick 7、Noto CJK 字型（含 extra 的
# Black、Medium 等字重）、Python。基底與 rust/tools/fonts/Dockerfile 相同（python:3.12-slim，Debian trixie）。
# 建置（apt 需要網路）：docker build -t freesynd-rs-video:1 rust/tools/promo
FROM python:3.12-slim@sha256:6c4dd321d176d61ea848dc8c73a4f7dbae8f70e0ee48bb411ea2f045b599fa8e
RUN apt-get update && apt-get install -y --no-install-recommends \
        ffmpeg imagemagick fonts-noto-cjk fonts-noto-cjk-extra fonts-dejavu-core \
    && rm -rf /var/lib/apt/lists/* \
    && for f in /etc/ImageMagick-*/policy.xml; do \
           sed -i -e 's/rights="none" pattern="@\*"/rights="read" pattern="@*"/' \
                  -e 's/name="disk" value="1GiB"/name="disk" value="4GiB"/' "$f"; \
       done
