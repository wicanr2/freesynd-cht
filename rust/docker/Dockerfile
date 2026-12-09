# 極道梟雄 Rust remake 建置映像（Linux 原生 + Windows 交叉編譯 + headless 截圖）。
# 基底以 digest 鎖版：rust:1-bookworm = rustc 1.100.1（2026-11-25）。
FROM rust:1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85

RUN apt-get update && apt-get install -y --no-install-recommends \
        pkg-config cmake \
        libasound2-dev libudev-dev \
        libx11-dev libxcursor-dev libxrandr-dev libxi-dev \
        libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev \
        libvulkan1 mesa-vulkan-drivers libegl1 libgl1-mesa-dri \
        xvfb xauth x11-utils xdotool imagemagick \
        mingw-w64 \
        librsvg2-bin fonts-noto-cjk \
    && rm -rf /var/lib/apt/lists/*

RUN rustup component add clippy rustfmt \
    && rustup target add x86_64-pc-windows-gnu

# 非 root UID 執行時，HOME 與 CARGO_HOME 由 cargo.sh 指到掛載的快取目錄。
ENV CARGO_TERM_COLOR=never
