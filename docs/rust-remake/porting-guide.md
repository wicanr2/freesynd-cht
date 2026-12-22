# Rust remake 移植規範

適用於 `rust/` 下所有 crate。架構總覽見 [README.md](README.md)，決策紀錄見 `docs/adr/`。

## 參考版本

| 項目 | 值 |
|---|---|
| C++ 參考版 | `~/syndicates/freesynd` 分支 `i18n/zhtw-briefings`，commit `6f34330`（上游 `fa27909` 加 patches 00、01、04 到 07） |
| HD 版面參考 | 分支 `hd/640x480`（`3370af7`）與 `hd/1024x768`（`aed7e9c`），差異改由 `DisplayProfile` 在執行時切換 |
| 原版資料 | 玩家自備，測試時以環境變數 `FSR_SYND_DATA` 指定，`rust/docker/cargo.sh` 會自動掛到 `/synd-data` |
| FreeSynd 自有資料 | `rust/assets/`（語言檔、CJK 字型、游標、`ref/*.dat`），GPL／OFL |

C++ 參考版是規格。移植不改遊戲行為；C++ 的已知 bug 照搬，並在 [known-differences.md](known-differences.md) 登記。要修就另開項目。

## 檔案對應

- 一個 C++ `.h`／`.cpp` 對應一個 Rust 模組檔，目錄結構照 C++：`kernel/src/model/ped.cpp` 對應 `crates/fs-kernel/src/model/ped.rs`。
- 一個 C++ 檔過大（超過約 1500 行）時可拆成子模組，例如 `model/mission/{mod.rs, shooting.rs, surfaces.rs}`，在 `mod.rs` 開頭寫明對應關係。
- 檔頭第一行是 SPDX，之後每個對應的 C++ 來源檔各寫一行 `//! 移植自 FreeSynd `<路徑>`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。`，`.h` 與 `.cpp` 都有的話兩行都寫。worklist 的 verify 靠這一行判斷模組是否已移植，路徑要與 C++ repo 內的相對路徑完全相同：

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `kernel/src/model/ped.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
```

## 命名

| C++ | Rust |
|---|---|
| `class PedInstance` | `struct PedInstance`（型別名保留 C++ 的字，方便對照） |
| `fooBar()` 方法 | `foo_bar()` |
| 成員 `foo_`、`pFoo_` | `foo` |
| `enum { kFooBar }` | `enum Foo { FooBar }`；位元遮罩用 `pub const FOO_BAR: u32` |
| `kScreenWidth` 常數 | `SCREEN_WIDTH` |
| getter `health()` | `health()`；setter `setHealth(n)` 對應 `set_health(n)` |

## 數值忠實度

- 整數寬度與正負號照 C++：`int` 用 `i32`，`uint8_t` 用 `u8`，`size_t` 用 `usize`。
- C++ 依賴無號溢位繞回的地方用 `wrapping_*`。其餘照一般運算；debug build 的溢位 panic 代表找到差異，要查清楚。
- 整數除法與 `%` 在 Rust 與 C++ 同為向零截斷，直接用。負數右移在兩邊都是算術右移。
- `double` 用 `f64`，`float` 用 `f32`，運算順序照抄，不合併、不改寫成等價式。
- 隱式轉型要寫成明確的 `as`，位置與 C++ 發生轉型的位置相同。

## 錯誤處理

- 讀檔與資料解碼回傳 `Result<T, E>`，錯誤型別用 `thiserror`。C++ 回傳 `false` 或 `NULL` 的地方對應 `Option`／`Result`。
- C++ 拋 `InitializationFailedException` 的地方回傳 `Err(InitializationFailed)`。
- `assert` 對應 `debug_assert!`；C++ 會因此崩潰的資料錯誤，Rust 改成回傳錯誤或記錄日誌並安全退回，並登記在 known-differences。
- 不寫 `unsafe`（workspace lint 設為 deny）。`fs-platform` 確有需要時才局部 `#[allow(unsafe_code)]` 並註明理由。

## 日誌

`log` crate。`LOG(...)` 對應 `log::debug!`，`FSINFO` 對應 `log::info!`，`FSERR` 對應 `log::error!`。target 用 C++ 的類別名，例如 `log::error!(target: "SpriteManager", "...")`。

## 全域狀態

- 不用 `static mut`，也不用 thread-local 的可變全域。
- C++ 單例（`g_Ctx`、`g_App`、`g_System`、各 Manager）改成明確傳入的結構。常見組合：
  - `fs_engine::app_context::AppContext`：設定與語言。
  - `&mut dyn fs_engine::system::System`：平台服務。
  - 圖形資源（sprite、字型、動畫）放在 `fs_engine::gfx::GfxResources` 之類的聚合結構，由呼叫端傳入。
- 唯一例外：啟動時設定一次、之後唯讀的值可用 `OnceLock`，例如 `fs_engine::common::display_profile()`。

## 繪圖

- 所有繪製畫到 `fs_engine::gfx::canvas::Canvas`（RGBA8）。C++ 的 `FSTexture` 對應 `fs_engine::gfx::texture::Texture`，`render*` 方法多一個 `&mut Canvas` 參數。
- C++ 的 `g_System.drawRect(...)` 等對應 `canvas.draw_rect(...)`。
- C++ 用 render target 的地方（先 `setAsRenderTarget` 再畫），Rust 改成對 `texture.target_mut()` 取得的畫布作畫。
- 選單在 HD 設定檔下的 Y 座標映射用 `fs_engine::common::map_y`，位置與 `hd/640x480` 分支呼叫 `mapY` 的位置相同。

## kernel 物件模型

見 `docs/adr/0002-kernel-arena-model.md`。要點：

- `Mission` 擁有所有地圖物件，按種類放在 `Vec` arena，以型別化 id 互相參照（`PedId`、`VehicleId`、`StaticId`、`WeaponId`）。C++ 的 `MapObject*`／`ShootableMapObject*` 對應 `ObjRef` 列舉。
- 需要同時改自己與 mission 的 C++ 方法，寫成 `impl Mission { fn ped_xxx(&mut self, id: PedId, ...) }`，每次存取物件都重新以 id 取短借用。
- 只讀寫自己欄位的方法留在物件本身。
- 物件持有、又需要 `&mut Mission` 的元件（行為元件、動作佇列），執行時用 `std::mem::take` 暫時取出，跑完放回。

## 亂數

`fs_utils::misc::rng`。C++ 用 libc `rand()` 與 `std::mt19937` 的地方分別對應 `GameRng::rand()` 與 `GameRng` 內的 mt19937。對拍模式下兩者都以固定種子初始化，並重現 glibc `random()` 與 libstdc++ `uniform_int_distribution` 的演算法。亂數產生器由呼叫端傳入，不放全域。

## 測試

- 每個模組附單元測試。依賴原版資料的測試用 `fs_utils::testdata::synd_data_dir()`，回傳 `None` 時直接 `return`（略過）。
- 測試與 fixture 不得內嵌原版資料的位元組、解出的圖片或文字。可以內嵌從 C++ 參考版輸出算得的雜湊值或長度、數量等統計值。
- 驗證字串時只用 FreeSynd 自有的語言檔（`rust/assets/lang`），不引用任務簡報原文。

## 建置指令

主機不裝 Rust。一律透過 `rust/docker/cargo.sh`：

```bash
cd ~/syndicates/freesynd-cht/rust
./docker/cargo.sh --tgt <代號> test -p fs-utils          # 各代理用自己的 target 目錄
./docker/cargo.sh --tgt <代號> clippy -p fs-utils -- -D warnings
./docker/cargo.sh --tgt <代號> fmt --all               # 格式設定在 rust/rustfmt.toml（寬度 120）
./docker/cargo.sh --net fetch                            # 只有新增相依時才需要網路
```

`--tgt` 讓並行工作各用一個 target 目錄，避免 cargo 檔案鎖互等。主機磁碟有限，同一代號重複使用，不要每次換新名字。

## CJK 字型

每個中日文語言一組字型包（16 與 12 像素），對照見 [platforms.md](platforms.md)「遊戲語言」。fs-game 的兩個測試（`fs-game/src/touch.rs`）把關：

- `every_language_has_glyphs_for_its_text`：每種語言的語言檔、觸控覆蓋層文字（`fs_touch::text`）與 ASCII 都在該語言的字型包裡。
- `overlay_literals_come_from_the_text_module`：fs-touch、`touch.rs` 與平台層覆蓋層的非測試段字串常值，非 ASCII 字只能出現在 `fs_touch::text`（與語言無關的符號 ☰ ✎ 除外），新增的覆蓋層文字才會有四種語言的寫法。

日文與簡中的 `rust/assets/fonts/japanese-{16,12}.fnt`、`chinese-cn-{16,12}.fnt` 由 `rust/tools/fonts/build-packs.sh` 整包產生（Noto Sans CJK JP、SC，字集見 `build_pack.py`），語言檔或覆蓋層文字新增了字就重跑。

繁中的 `rust/assets/fonts/chinese-{16,12}.fnt` 由 C++ 版的 `fonts/` 複製而來，另外附加了觸控覆蓋層用到的字。補字的步驟：

1. 把碼位與字型代號加進 `rust/tools/fonts/extra-glyphs.txt`。CJK 字用 `noto`（與既有字模同源），Noto Sans CJK TC 沒有的符號用 `dejavu`。
2. 執行 `rust/tools/fonts/add-glyphs.sh`。它在容器內就地更新兩個 atlas：既有字模原樣保留，新字以 `tools/ttf2fnt.py` 的 `render_glyph` 點陣化。

容器鎖 freetype-py 2.5.1（FreeType 2.13.2）。用它從 `tools/charset.txt` 重產 atlas，與入庫的既有 1675 字逐位元相同。入庫檔另有 U+8070「聰」，目前的 `tools/charset.txt` 沒有這個字，所以補字用附加的方式，不從字集整份重產。

## 相依

已核可的 crate 見 `rust/Cargo.toml` 的 `[workspace.dependencies]`。要加新 crate，先在回報中提出理由與版本，由主線決定後加進 workspace。

## 已知差異

[known-differences.md](known-differences.md) 分兩區：「刻意不照做」與「Rust 自有」。每列寫 C++ 怎麼做、Rust 怎麼做、理由。
