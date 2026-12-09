#!/usr/bin/env bash
# 產生 tests/fixtures 的 C++ oracle 腳本。
# 使用前設定 ORACLE_WORK（工作目錄，內含 src/、shim/ 與各腳本，容器內掛成 /out）與 SYNDICATES（預設 ~/syndicates）。
# oracle 用 docker 包裝：freesynd 唯讀、synd-data 唯讀、assets 唯讀、/out 為工作目錄
exec timeout -s KILL 900 docker run --rm --network none -u "$(id -u):$(id -g)" \
  --memory 4g --cpus 2 --pids-limit 256 \
  --log-opt max-size=10m --log-opt max-file=3 \
  -v "${SYNDICATES:-$HOME/syndicates}/freesynd:/fs":ro \
  -v "${SYNDICATES:-$HOME/syndicates}/freesynd/synd-data:/synd-data":ro \
  -v "${SYNDICATES:-$HOME/syndicates}/freesynd-cht/rust/assets:/assets":ro \
  -v "${SYNDICATES:-$HOME/syndicates}/freesynd-cht/tools:/cht-tools":ro \
  -v "${ORACLE_WORK:?把 ORACLE_WORK 設成含 src/、shim/、scripts 的工作目錄}":/out \
  -w /out freesynd-build:latest bash -c "$1"
