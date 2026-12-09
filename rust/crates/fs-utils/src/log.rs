// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `utils/include/fs-utils/log/log.h`。
//! 移植自 FreeSynd `utils/src/log.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! C++ 版以巨集 `LOG`、`FSINFO`、`FSERR` 寫入 `game.log`，並以位元遮罩（flag）過濾類別。Rust 版對應如下：
//!
//! | C++ | Rust |
//! |---|---|
//! | `LOG(...)` | `log::debug!(target: "類別名", ...)` |
//! | `FSINFO(...)` | `log::info!(target: "類別名", ...)` |
//! | `FSERR(...)` | `log::error!(target: "類別名", ...)` |
//! | `Log::k_FLG_*` | [`FLG_ALL`] 等常數 |
//! | `Log::initialize(mask, filename)` | [`initialize`]、[`FileLogger::open`] |
//! | `Log::close()` | [`close`]、[`FileLogger::close`] |
//! | `fs_utl::Error`（靜態的最後錯誤訊息） | [`LastError`]，由呼叫端持有，不放全域 |
//!
//! 已知差異：
//!
//! - `log` crate 的記錄沒有 C++ 的類別旗標與方法名，所以遮罩只決定要不要開檔（遮罩為 [`FLG_NONE`] 時不建立檔案、
//!   不寫任何東西），開檔後所有記錄都寫入。需要依旗標判斷的呼叫端用 [`can_log`]。
//! - 檔案內每行格式為 `[等級] [target]: 訊息`；C++ 為 `[等級] [類別] [元件] [方法]: 訊息`。
//! - C++ 的 `LOG` 只在 `_DEBUG` 編譯時有作用，`FSINFO`、`FSERR` 另外一律印到標準輸出。Rust 版由主程式決定
//!   `log` 的過濾等級與標準錯誤輸出（例如 `env_logger`）；本模組只負責檔案。要同時送給主程式的記錄器，
//!   用 [`initialize_with_chain`]。
//! - `Log::initialize` 在遮罩字串空白時，C++ 註解寫「設為 ALL」，實際程式碼是 NONE，這裡照程式碼。

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// 啟用所有類別。
pub const FLG_ALL: u64 = 0xffff_ffff;
/// 停用日誌。
pub const FLG_NONE: u64 = 0x0000_0000;
/// 一般資訊。
pub const FLG_INFO: u64 = 0x0000_0001;
/// 使用者介面。
pub const FLG_UI: u64 = 0x0000_0002;
/// 圖形元件。
pub const FLG_GFX: u64 = 0x0000_0004;
/// 記憶體。
pub const FLG_MEM: u64 = 0x0000_0008;
/// 輸入輸出事件。
pub const FLG_IO: u64 = 0x0000_0010;
/// 遊戲 AI。
pub const FLG_GAME: u64 = 0x0000_0020;
/// 音效系統。
pub const FLG_SND: u64 = 0x0000_0040;

/// 單一類別旗標的可讀名稱；不是上述類別的值回傳 `UNKWN`。
pub fn type_to_str(type_: u64) -> &'static str {
    match type_ {
        FLG_INFO => "INFOS",
        FLG_UI => "UI   ",
        FLG_GFX => "GFX  ",
        FLG_MEM => "MEMRY",
        FLG_IO => "IO   ",
        FLG_GAME => "GAME ",
        FLG_SND => "SOUND",
        _ => "UNKWN",
    }
}

/// 解析遮罩字串，旗標以 `:` 分隔：`INFO`、`UI`、`GFX`、`MEM`、`GAME`、`IO`、`SND`、`ALL`。
/// 不認得的旗標忽略；`ALL` 會把遮罩直接設為 [`FLG_ALL`]（後面的旗標不再改變它，因為已包含所有位元）。
pub fn mask_from_string(mask: &str) -> u64 {
    let mut res = FLG_NONE;
    for flag in mask.split(':') {
        match flag {
            "INFO" => res |= FLG_INFO,
            "UI" => res |= FLG_UI,
            "GFX" => res |= FLG_GFX,
            "MEM" => res |= FLG_MEM,
            "GAME" => res |= FLG_GAME,
            "IO" => res |= FLG_IO,
            "SND" => res |= FLG_SND,
            "ALL" => res = FLG_ALL,
            _ => {}
        }
    }
    res
}

fn level_str(level: ::log::Level) -> &'static str {
    match level {
        ::log::Level::Error => "ERROR",
        ::log::Level::Warn => "WARN ",
        ::log::Level::Info => "INFO ",
        ::log::Level::Debug => "DEBUG",
        ::log::Level::Trace => "TRACE",
    }
}

/// 把 `log` 記錄寫進檔案的記錄器，對應 C++ 的 `Log` 類別。
pub struct FileLogger {
    mask: AtomicU64,
    file: Mutex<Option<File>>,
    chain: Option<Box<dyn ::log::Log>>,
}

impl FileLogger {
    /// 以遮罩開檔（截斷），寫入起始訊息。遮罩為 [`FLG_NONE`] 時不開檔。
    pub fn open(mask: u64, path: impl AsRef<Path>) -> std::io::Result<Self> {
        Self::open_with_chain(mask, path, None)
    }

    /// 同 [`FileLogger::open`]，另外把每筆記錄轉送給 `chain`（例如主程式的標準錯誤記錄器）。
    pub fn open_with_chain(
        mask: u64,
        path: impl AsRef<Path>,
        chain: Option<Box<dyn ::log::Log>>,
    ) -> std::io::Result<Self> {
        let file = if mask != FLG_NONE {
            let mut f = File::create(path)?;
            f.write_all(b"---- Starts logging ----\n")?;
            f.flush()?;
            Some(f)
        } else {
            None
        };
        Ok(FileLogger {
            mask: AtomicU64::new(mask),
            file: Mutex::new(file),
            chain,
        })
    }

    /// 目前的遮罩。
    pub fn mask(&self) -> u64 {
        self.mask.load(Ordering::Relaxed)
    }

    /// 檔案已開啟，且遮罩包含 `type_` 的任一位元。對應 `Log::canLog`。
    pub fn can_log(&self, type_: u64) -> bool {
        let open = self.file.lock().map(|f| f.is_some()).unwrap_or(false);
        open && (type_ & self.mask()) != 0
    }

    /// 寫入結尾訊息並關檔。對應 `Log::close`。
    pub fn close(&self) {
        if let Ok(mut guard) = self.file.lock() {
            if let Some(f) = guard.as_mut() {
                let _ = f.write_all(b"---- End of logging. ----\n");
                let _ = f.flush();
            }
            *guard = None;
        }
    }
}

impl Drop for FileLogger {
    fn drop(&mut self) {
        self.close();
    }
}

impl ::log::Log for FileLogger {
    fn enabled(&self, metadata: &::log::Metadata) -> bool {
        let open = self.file.lock().map(|f| f.is_some()).unwrap_or(false);
        open || self.chain.as_ref().is_some_and(|c| c.enabled(metadata))
    }

    fn log(&self, record: &::log::Record) {
        if let Ok(mut guard) = self.file.lock()
            && let Some(f) = guard.as_mut()
        {
            let _ = writeln!(
                f,
                "[{}] [{}]: {}",
                level_str(record.level()),
                record.target(),
                record.args()
            );
            let _ = f.flush();
        }
        if let Some(c) = &self.chain {
            c.log(record);
        }
    }

    fn flush(&self) {
        if let Ok(mut guard) = self.file.lock()
            && let Some(f) = guard.as_mut()
        {
            let _ = f.flush();
        }
        if let Some(c) = &self.chain {
            c.flush();
        }
    }
}

static GLOBAL: OnceLock<FileLogger> = OnceLock::new();

/// 解析遮罩字串並把檔案記錄器註冊成全域的 `log` 記錄器，對應 `Log::initialize(mask, filename)`。
/// 已經有別的全域記錄器，或開檔失敗時回傳錯誤。
pub fn initialize(mask: &str, filename: impl AsRef<Path>) -> std::io::Result<()> {
    initialize_with_chain(mask, filename, None)
}

/// 同 [`initialize`]，並把每筆記錄轉送給 `chain`。
pub fn initialize_with_chain(
    mask: &str,
    filename: impl AsRef<Path>,
    chain: Option<Box<dyn ::log::Log>>,
) -> std::io::Result<()> {
    let logger = FileLogger::open_with_chain(mask_from_string(mask), filename, chain)?;
    if GLOBAL.set(logger).is_err() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "game log is already initialized",
        ));
    }
    let global = GLOBAL.get().expect("剛設定完");
    ::log::set_logger(global)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::AlreadyExists, e.to_string()))?;
    ::log::set_max_level(::log::LevelFilter::Debug);
    Ok(())
}

/// 全域記錄器是否可以寫類別 `type_`。尚未 [`initialize`] 回傳 false。對應 `Log::canLog`。
pub fn can_log(type_: u64) -> bool {
    GLOBAL.get().is_some_and(|l| l.can_log(type_))
}

/// 關閉全域記錄器的檔案。對應 `Log::close`。
pub fn close() {
    if let Some(l) = GLOBAL.get() {
        l.close();
    }
}

/// 最後一筆錯誤訊息，取代 C++ `fs_utl::Error` 的靜態成員。由呼叫端持有，需要顯示錯誤時再取出。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LastError {
    msg: String,
}

impl LastError {
    pub fn new() -> Self {
        LastError::default()
    }

    /// 設定錯誤訊息並記到日誌。`comp` 與 `method` 對應 C++ 的元件與方法名。
    pub fn set_error(&mut self, comp: &str, method: &str, msg: impl Into<String>) {
        self.msg = msg.into();
        ::log::error!(target: comp, "[{method}] {}", self.msg);
    }

    /// 最後一筆錯誤訊息；沒有錯誤時為空字串。
    pub fn get_error(&self) -> &str {
        &self.msg
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::log::Log;

    fn record_to(logger: &FileLogger, level: ::log::Level, target: &str, msg: &str) {
        logger.log(
            &::log::Record::builder()
                .level(level)
                .target(target)
                .args(format_args!("{msg}"))
                .build(),
        );
    }

    fn temp_path(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("fs-utils-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn flag_constants_match_cpp() {
        assert_eq!(FLG_ALL, 0xffff_ffff);
        assert_eq!(FLG_NONE, 0);
        assert_eq!(
            [
                FLG_INFO, FLG_UI, FLG_GFX, FLG_MEM, FLG_IO, FLG_GAME, FLG_SND
            ],
            [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40]
        );
    }

    #[test]
    fn type_names() {
        assert_eq!(type_to_str(FLG_INFO), "INFOS");
        assert_eq!(type_to_str(FLG_UI), "UI   ");
        assert_eq!(type_to_str(FLG_GFX), "GFX  ");
        assert_eq!(type_to_str(FLG_MEM), "MEMRY");
        assert_eq!(type_to_str(FLG_IO), "IO   ");
        assert_eq!(type_to_str(FLG_GAME), "GAME ");
        assert_eq!(type_to_str(FLG_SND), "SOUND");
        assert_eq!(type_to_str(FLG_ALL), "UNKWN");
        assert_eq!(type_to_str(FLG_NONE), "UNKWN");
        assert_eq!(type_to_str(FLG_IO | FLG_UI), "UNKWN");
    }

    #[test]
    fn mask_parsing() {
        assert_eq!(mask_from_string(""), FLG_NONE);
        assert_eq!(mask_from_string("INFO"), FLG_INFO);
        assert_eq!(mask_from_string("INFO:UI:MEM:GFX:GAME:IO:SND"), 0x7f);
        assert_eq!(mask_from_string("IO:GAME"), FLG_IO | FLG_GAME);
        assert_eq!(mask_from_string("ALL"), FLG_ALL);
        assert_eq!(mask_from_string("IO:ALL:UI"), FLG_ALL);
        assert_eq!(mask_from_string("io"), FLG_NONE);
        assert_eq!(mask_from_string("BOGUS:IO:"), FLG_IO);
        assert_eq!(mask_from_string(":::"), FLG_NONE);
    }

    #[test]
    fn file_logger_writes_header_lines_and_footer() {
        let path = temp_path("game.log");
        let logger = FileLogger::open(FLG_IO | FLG_GFX, &path).unwrap();
        assert_eq!(logger.mask(), FLG_IO | FLG_GFX);
        assert!(logger.can_log(FLG_IO));
        assert!(logger.can_log(FLG_GFX));
        assert!(!logger.can_log(FLG_UI));
        assert!(
            logger.enabled(
                &::log::Metadata::builder()
                    .level(::log::Level::Debug)
                    .build()
            )
        );
        record_to(&logger, ::log::Level::Debug, "File", "set data path to /x");
        record_to(&logger, ::log::Level::Info, "App", "hello");
        record_to(&logger, ::log::Level::Error, "SpriteManager", "boom");
        logger.flush();
        logger.close();
        assert!(!logger.can_log(FLG_IO));
        // 關閉後不再寫入
        record_to(&logger, ::log::Level::Info, "App", "ignored");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "---- Starts logging ----\n[DEBUG] [File]: set data path to /x\n[INFO ] [App]: hello\n[ERROR] [SpriteManager]: boom\n---- End of logging. ----\n"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn none_mask_creates_no_file() {
        let path = temp_path("none.log");
        let _ = std::fs::remove_file(&path);
        let logger = FileLogger::open(FLG_NONE, &path).unwrap();
        assert!(!path.exists());
        assert!(!logger.can_log(FLG_IO));
        assert!(
            !logger.enabled(
                &::log::Metadata::builder()
                    .level(::log::Level::Error)
                    .build()
            )
        );
        record_to(&logger, ::log::Level::Error, "X", "nothing");
        assert!(!path.exists());
    }

    #[test]
    fn open_failure_is_reported() {
        let bad = temp_path("no-dir").join("sub").join("x.log");
        assert!(FileLogger::open(FLG_ALL, bad).is_err());
    }

    #[test]
    fn chain_receives_records() {
        use std::sync::Arc;
        struct Collect(Arc<Mutex<Vec<String>>>);
        impl ::log::Log for Collect {
            fn enabled(&self, _: &::log::Metadata) -> bool {
                true
            }
            fn log(&self, r: &::log::Record) {
                self.0
                    .lock()
                    .unwrap()
                    .push(format!("{}:{}", r.target(), r.args()));
            }
            fn flush(&self) {}
        }
        let seen = Arc::new(Mutex::new(Vec::new()));
        let path = temp_path("chain.log");
        let logger =
            FileLogger::open_with_chain(FLG_NONE, &path, Some(Box::new(Collect(seen.clone()))))
                .unwrap();
        // 檔案沒開，但 chain 願意接收
        assert!(logger.enabled(&::log::Metadata::builder().level(::log::Level::Info).build()));
        record_to(&logger, ::log::Level::Info, "T", "m");
        logger.flush();
        assert_eq!(seen.lock().unwrap().as_slice(), ["T:m"]);
    }

    /// 全域記錄器只能註冊一次，所以只在這一個測試裡呼叫 `initialize`。
    #[test]
    fn global_initialize_registers_logger_once() {
        assert!(!can_log(FLG_IO));
        let path = temp_path("global.log");
        initialize("IO:UI", &path).unwrap();
        assert!(can_log(FLG_IO));
        assert!(can_log(FLG_UI));
        assert!(!can_log(FLG_GAME));
        ::log::error!(target: "GlobalTest", "visible in file");
        close();
        assert!(!can_log(FLG_IO));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("---- Starts logging ----\n"));
        assert!(text.contains("[ERROR] [GlobalTest]: visible in file\n"));
        assert!(text.ends_with("---- End of logging. ----\n"));
        // 第二次註冊失敗
        let err = initialize("ALL", temp_path("global2.log")).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn last_error_keeps_latest_message() {
        let mut e = LastError::new();
        assert_eq!(e.get_error(), "");
        e.set_error("File", "loadFile", "Error loading file 'x'");
        assert_eq!(e.get_error(), "Error loading file 'x'");
        e.set_error("File", "loadFile", String::from("second"));
        assert_eq!(e.get_error(), "second");
    }
}
