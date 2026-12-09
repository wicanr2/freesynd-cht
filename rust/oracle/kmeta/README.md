# kernel 任務外資料層對拍

C++ 參考版對 `fs-kernel` 的 `model/{agent,ipa_stim,research,time,weapon,...}` 與 `mgr/` 產生 golden 值與存檔位元組。只用 FreeSynd 自有資料（`ref/*.dat`、`lang/*.lng`）。Rust 端的對應測試在 `crates/fs-kernel/src/mgr/scenario_tests.rs` 與各模組的測試。

| 檔 | 用途 |
|---|---|
| `build-kernel.sh` | 先跑 `../build-cpp.sh` 備好 `~/syndicates/.rs-cache/cpp-oracle`，再建 `fs_kernel` 靜態庫 |
| `run-harness.sh` | 編譯並執行 `golden.cpp`，輸出在 `$KMETA_WORK/w/out` |
| `golden.cpp` | IPA、GameTime、Weapon、Mod、研究軌跡與存檔 |
| `evalorder.cpp` | 確認 GCC 對 `createAgent` 兩個 `rand()` 引數的求值順序（由右至左） |
