# C++ 參考版對拍資料

C++ 參考版（`~/syndicates/freesynd` commit `6f34330`）加上本目錄的 dump 工具，對玩家自備的原版資料輸出解碼結果的 SHA-256。Rust 測試讀 `expected/*.json`，對同一份資料比對。

`expected/` 只放雜湊、尺寸與數量，不放任何原版資料的位元組、圖片或文字。

## 檔案

| 路徑 | 內容 |
|---|---|
| `build-cpp.sh` | 在 `freesynd-build` 映像內從 `git archive 6f34330` 建 C++ 參考版與 dump 工具，輸出在 `~/syndicates/.rs-cache/cpp-oracle/` |
| `cpp/*.cpp` | dump 工具，連結 C++ 參考版的 `fs_utils`、`fs_engine`、`fs_kernel` |
| `run-dump.sh` | 掛上原版資料執行 dump，寫 `expected/*.json` |
| `expected/*.json` | 雜湊 |

## 雜湊格式

所有雜湊都是小寫十六進位 SHA-256。「索引像素」指每像素一個位元組的調色盤索引，列優先，透明為 255，與 C++ 解碼後的緩衝區相同。

| 檔案 | 鍵 | 值 |
|---|---|---|
| `palettes.json` | 調色盤檔名（例如 `mselect.pal`、`hpal01.dat`） | 256 色轉成 C++ `fs_eng::Palette` 後的 RGBA 位元組（1024 bytes）的雜湊 |
| `sprites-<tab 檔名去副檔名>.json` | `count`；以及每個 sprite 編號 | `"<寬>x<高>:<索引像素雜湊>"`，寬是 `Sprite::width()` |
| `tiles.json` | `count`；每個 tile 編號 | `"<Tile::EType 數值>:<64×48 索引像素雜湊>"` |
| `animations.json` | `anims`、`frames`、`elements` 三個數量；`tables` | `tables` 是依序把 `firstFramePerAnim_`（u16）、`frames_` 每筆五個欄位、`elements_` 每筆五個欄位（`flipped` 當 0／1）都寫成小端序 i32 串接後的雜湊 |
| `fli-<檔名去副檔名>.json` | `frames`、`width`、`height`（FLI 檔頭）；每個影格編號 | 該影格解碼後的索引畫面（寬×高）加上當下調色盤 RGBA（1024 bytes）串接的雜湊 |
| `logos.json` | `count`；`big-<編號>`、`small-<編號>` | 索引像素雜湊 |
| `sounds-<tab 檔名去副檔名>.json` | `count`；每個樣本編號 | 送進混音器之前的樣本位元組雜湊 |

kernel 與選單畫面的對拍格式之後追加在本表。

fs-utils 的對拍原始碼與腳本在 `crates/fs-utils/tests/oracle/`（RNC、設定檔、PortableFile、亂數）。
