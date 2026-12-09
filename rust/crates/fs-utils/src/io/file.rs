// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `utils/include/fs-utils/io/file.h`。
//! 移植自 FreeSynd `utils/src/file.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! C++ 的 `File` 是靜態類別，路徑存在類別的靜態成員。Rust 版改成 [`FilePaths`] 結構，由呼叫端建構並傳入：
//!
//! | C++ 靜態成員 | [`FilePaths`] 欄位 |
//! |---|---|
//! | `ourDataPath_` | `freesynd_data_dir`：FreeSynd 自有資料（語言檔、字型、`ref/*.dat`） |
//! | `dataPath_` | `original_data_dir`：玩家自備的原版資料 |
//! | `userConfFolderPath_` | `user_conf_dir`：放 `user.conf` 的資料夾 |
//! | `savePath_` | `save_dir`：存檔資料夾 |
//!
//! 各平台的預設值計算保留為獨立函式（[`default_ini_folder`]、[`default_freesynd_data_dir`]、
//! [`default_original_data_dir`]、[`default_user_conf_dir`]），內部再拆成不依賴編譯目標的純函式，方便在任何主機上測試。
//! Android 由呼叫端傳入內部儲存路徑，見 [`FilePaths::for_android`]。
//!
//! 與 C++ 的差異（登記在 known-differences）：
//!
//! - C++ 為 Windows 中文路徑做的 `GetModuleFileNameW` 與 codecvt 修正不需移植，`std::path` 原生處理寬字元。
//! - macOS 的 `CFBundle` 改以可執行檔位於 `X.app/Contents/MacOS/` 推得 `X.app/Contents/Resources`；
//!   `CFPreferences` 的 `data_dir`、`freesynd_data_dir` 設定不讀取，視同未設定（空字串）。
//! - C++ 的 `loadOriginalFileToMem` 多配置一個結尾 NUL，Rust 回傳的 `Vec` 沒有這個位元組。
//! - C++ 讀取失敗時以 `Error::setError` 存全域訊息，Rust 回傳 [`FileError`]（`Display` 與 C++ 訊息相同）。
//! - C++ 在 RNC 解壓失敗或空檔時有重複釋放、回傳懸空指標的問題；Rust 回傳錯誤。
//! - C++ 的 `testOriginalData` 在 CRC 欄位不是十六進位時因 `std::stoul` 例外而終止，Rust 把該行記為無效並判定失敗。
//! - C++ 的 `getenv("HOME")` 為空時是未定義行為，Rust 回傳 [`FileError::HomeNotSet`]。

use std::fs;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::io::config_file::{ConfigError, ConfigFile, ConfigRead};
use crate::io::crc32::crc32;
use crate::io::dernc::{self, RncError};
use crate::io::format_version::FormatVersion;
use crate::io::portable_file::PortableFile;

/// 存檔欄位數（0 到 9）。
pub const SAVE_SLOT_COUNT: usize = 10;

/// 沒有設定 `FSR_INSTALL_PREFIX` 編譯期環境變數時的安裝前綴，對應 CMake 的 `CMAKE_INSTALL_PREFIX` 預設值。
pub const DEFAULT_INSTALL_PREFIX: &str = "/usr/local";

/// 檔案與路徑操作的錯誤。`Display` 的文字與 C++ 設定的錯誤訊息相同。
#[derive(Debug, Error)]
pub enum FileError {
    #[error("Couldn't open file '{filename}' in path {dir}")]
    CannotOpen { filename: String, dir: String },
    #[error("File '{filename}' in path {dir} is empty")]
    Empty { filename: String, dir: String },
    #[error("Read length is zero for file '{filename}'")]
    ZeroLength { filename: String },
    #[error("Error loading file '{filename}': {source}")]
    Rnc {
        filename: String,
        #[source]
        source: RncError,
    },
    #[error("Cannot find configuration file {path}.")]
    ConfNotFound { path: String },
    #[error("Directory does not exist: {path}.")]
    DirNotFound { path: String },
    #[error("Could not create directory {path}: {source}")]
    CannotCreateDir {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("Cannot read directory {path}: {source}")]
    CannotReadDir {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("Checksums file for original data is not found: {path}")]
    ChecksumFileNotFound { path: String },
    #[error("Environment variable HOME is not set")]
    HomeNotSet,
    #[error(transparent)]
    Config(#[from] ConfigError),
}

// ---- 各平台的預設值 ----

/// 可執行檔所在的資料夾；取不到時回傳 `.`。對應 C++ Windows 版的 `exeFolder()`。
pub fn exe_folder() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn install_prefix() -> &'static str {
    option_env!("FSR_INSTALL_PREFIX").unwrap_or(DEFAULT_INSTALL_PREFIX)
}

/// Unix 的 `freesynd.ini` 資料夾：`<prefix>/etc/freesynd`（前綴為 `/usr` 時依 GNUInstallDirs 是 `/etc/freesynd`）。
pub fn unix_etc_dir(prefix: &Path) -> PathBuf {
    if prefix == Path::new("/usr") {
        PathBuf::from("/etc/freesynd")
    } else {
        prefix.join("etc").join("freesynd")
    }
}

/// Unix 的 FreeSynd 資料夾：`<prefix>/share/freesynd`。
pub fn unix_data_dir(prefix: &Path) -> PathBuf {
    prefix.join("share").join("freesynd")
}

/// Windows 的 FreeSynd 資料夾：執行檔資料夾加 `data`。
pub fn windows_data_dir(exe_folder: &Path) -> PathBuf {
    exe_folder.join("data")
}

/// macOS 應用程式封包的資源資料夾：可執行檔位於 `X.app/Contents/MacOS/` 時回傳 `X.app/Contents/Resources`。
/// 不在封包內回傳 None（C++ 的 `getResourcePath` 回傳 false）。
pub fn macos_resource_dir(exe: &Path) -> Option<PathBuf> {
    let macos_dir = exe.parent()?;
    if macos_dir.file_name()? != "MacOS" {
        return None;
    }
    let contents = macos_dir.parent()?;
    if contents.file_name()? != "Contents" {
        return None;
    }
    let app = contents.parent()?;
    if app.extension()? != "app" {
        return None;
    }
    Some(contents.join("Resources"))
}

fn current_macos_resource_dir() -> Option<PathBuf> {
    macos_resource_dir(&std::env::current_exe().ok()?)
}

/// `freesynd.ini` 所在資料夾的預設值。Windows 為執行檔資料夾，其餘為 `<prefix>/etc/freesynd`。
pub fn default_ini_folder() -> PathBuf {
    if cfg!(windows) {
        exe_folder()
    } else {
        unix_etc_dir(Path::new(install_prefix()))
    }
}

/// FreeSynd 自有資料夾的預設值。Windows 為執行檔資料夾下的 `data`，macOS 為封包的資源資料夾，其餘為 `<prefix>/share/freesynd`。
pub fn default_freesynd_data_dir() -> PathBuf {
    if cfg!(windows) {
        windows_data_dir(&exe_folder())
    } else if cfg!(target_os = "macos") {
        current_macos_resource_dir().unwrap_or_default()
    } else {
        unix_data_dir(Path::new(install_prefix()))
    }
}

/// 原版資料夾的預設值。macOS 為封包資源資料夾下的 `data`，其餘與 FreeSynd 自有資料夾相同。
pub fn default_original_data_dir(freesynd_data_dir: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        current_macos_resource_dir()
            .unwrap_or_default()
            .join("data")
    } else {
        freesynd_data_dir.to_path_buf()
    }
}

/// 使用者設定資料夾的預設值。Windows 為執行檔資料夾（可攜版，`user.conf` 與存檔跟著 exe），其餘為 `$HOME/.freesynd`。
pub fn default_user_conf_dir() -> Result<PathBuf, FileError> {
    if cfg!(windows) {
        Ok(exe_folder())
    } else {
        user_conf_dir_in_home(std::env::var_os("HOME").map(PathBuf::from).as_deref())
    }
}

/// `$HOME/.freesynd`；沒有家目錄回傳 [`FileError::HomeNotSet`]。
pub fn user_conf_dir_in_home(home: Option<&Path>) -> Result<PathBuf, FileError> {
    match home {
        Some(h) if !h.as_os_str().is_empty() => Ok(h.join(".freesynd")),
        _ => Err(FileError::HomeNotSet),
    }
}

/// `freesynd.ini` 的完整路徑。`ini_folder` 為空時使用 [`default_ini_folder`]。
pub fn get_ini_full_path(ini_folder: &str) -> PathBuf {
    let dir = if ini_folder.is_empty() {
        default_ini_folder()
    } else {
        PathBuf::from(ini_folder)
    };
    dir.join("freesynd.ini")
}

/// 讀取 FreeSynd 的設定。
///
/// Windows 與 Linux 讀 `freesynd.ini`；檔案不存在回傳 [`FileError::ConfNotFound`]。
/// macOS 沒有 `freesynd.ini`，C++ 讀 `CFPreferences`，Rust 版回傳 `data_dir` 與 `freesynd_data_dir` 皆為空字串的設定，
/// 讓呼叫端落到封包內的預設資料夾。
pub fn get_freesynd_conf(ini_folder: &str) -> Result<ConfigFile, FileError> {
    if cfg!(target_os = "macos") {
        let mut conf = ConfigFile::new();
        conf.add("data_dir", "");
        conf.add("freesynd_data_dir", "");
        return Ok(conf);
    }
    let ini_path = get_ini_full_path(ini_folder);
    if !ini_path.exists() {
        log::error!(target: "File", "Cannot find configuration file {}.", ini_path.display());
        return Err(FileError::ConfNotFound {
            path: ini_path.display().to_string(),
        });
    }
    log::info!(target: "File", "Reading configuration from file {}.", ini_path.display());
    Ok(ConfigFile::from_file(&ini_path)?)
}

/// `testOriginalData` 的結果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OriginalDataReport {
    /// 比對過的檔案數。
    pub checked: usize,
    /// 找不到的檔案（清單中的名稱）。
    pub missing: Vec<String>,
    /// CRC32 不符的檔案。
    pub mismatched: Vec<String>,
    /// CRC 欄位無法解析的行。
    pub invalid_lines: Vec<String>,
}

impl OriginalDataReport {
    /// 全部檔案都存在且 CRC 相符。
    pub fn is_ok(&self) -> bool {
        self.missing.is_empty() && self.mismatched.is_empty() && self.invalid_lines.is_empty()
    }
}

/// 模擬 `std::stoul(s, nullptr, 16)`：略過前導空白、可選正負號與 `0x`，讀十六進位數字，其後的字元忽略。沒有數字回傳 None。
fn stoul_hex(s: &str) -> Option<u64> {
    let t = s.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let (neg, t) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let t = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .unwrap_or(t);
    let end = t.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(t.len());
    if end == 0 {
        return None;
    }
    let v = u64::from_str_radix(&t[..end], 16).unwrap_or(u64::MAX);
    Some(if neg { v.wrapping_neg() } else { v })
}

/// 檔案存放位置。見模組說明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePaths {
    /// FreeSynd 自有資料夾。
    pub freesynd_data_dir: PathBuf,
    /// 原版資料夾。
    pub original_data_dir: PathBuf,
    /// 放 `user.conf` 的資料夾。
    pub user_conf_dir: PathBuf,
    /// 存檔資料夾。
    pub save_dir: PathBuf,
}

impl Default for FilePaths {
    /// 與 C++ 靜態成員的初值相同：資料夾 `./data/`、存檔 `.`、使用者設定資料夾為空。
    fn default() -> Self {
        FilePaths {
            freesynd_data_dir: PathBuf::from("./data/"),
            original_data_dir: PathBuf::from("./data/"),
            user_conf_dir: PathBuf::new(),
            save_dir: PathBuf::from("."),
        }
    }
}

impl FilePaths {
    pub fn new(
        freesynd_data_dir: impl Into<PathBuf>,
        original_data_dir: impl Into<PathBuf>,
        user_conf_dir: impl Into<PathBuf>,
        save_dir: impl Into<PathBuf>,
    ) -> Self {
        FilePaths {
            freesynd_data_dir: freesynd_data_dir.into(),
            original_data_dir: original_data_dir.into(),
            user_conf_dir: user_conf_dir.into(),
            save_dir: save_dir.into(),
        }
    }

    /// Android：由呼叫端傳入應用程式的內部儲存路徑（`Context.getFilesDir()`）。
    ///
    /// 版面：`<internal>/data` 放 FreeSynd 自有資料與玩家的原版資料，`<internal>` 放 `user.conf`，
    /// `<internal>/save` 放存檔（與 [`FilePaths::get_default_save_folder`] 一致）。
    /// 需要把原版資料放在其他位置時，建構後直接改 `original_data_dir`。
    pub fn for_android(internal_storage: impl AsRef<Path>) -> Self {
        let root = internal_storage.as_ref();
        FilePaths {
            freesynd_data_dir: root.join("data"),
            original_data_dir: root.join("data"),
            user_conf_dir: root.to_path_buf(),
            save_dir: root.join("save"),
        }
    }

    /// 設定 FreeSynd 自有資料夾；`path` 為空時使用 [`default_freesynd_data_dir`]。
    pub fn set_freesynd_data_folder(&mut self, path: &str) {
        self.freesynd_data_dir = if path.is_empty() {
            default_freesynd_data_dir()
        } else {
            PathBuf::from(path)
        };
        log::debug!(target: "File", "set our data path to {}", self.freesynd_data_dir.display());
    }

    /// 設定原版資料夾；`path` 為空時使用 [`default_original_data_dir`]。
    pub fn set_original_data_folder(&mut self, path: &str) {
        self.original_data_dir = if path.is_empty() {
            default_original_data_dir(&self.freesynd_data_dir)
        } else {
            PathBuf::from(path)
        };
        log::debug!(target: "File", "set data path to {}", self.original_data_dir.display());
    }

    /// 取得或建立使用者設定資料夾。
    ///
    /// `user_conf_folder` 非空（命令列指定）時直接使用，資料夾不存在就回傳錯誤；
    /// 為空時用 [`default_user_conf_dir`]，不存在就建立。
    pub fn get_or_create_user_conf_folder(
        &mut self,
        user_conf_folder: &str,
    ) -> Result<(), FileError> {
        if !user_conf_folder.is_empty() {
            self.user_conf_dir = PathBuf::from(user_conf_folder);
            if !self.user_conf_dir.exists() {
                log::error!(target: "File", "Directory does not exist: {}.", user_conf_folder);
                return Err(FileError::DirNotFound {
                    path: user_conf_folder.to_string(),
                });
            }
            return Ok(());
        }

        self.user_conf_dir = default_user_conf_dir()?;
        if !self.user_conf_dir.exists() {
            log::debug!(target: "File", "Creating user config folder {}", self.user_conf_dir.display());
            fs::create_dir_all(&self.user_conf_dir).map_err(|source| {
                log::error!(target: "File", "Could not create user conf folder.");
                FileError::CannotCreateDir {
                    path: self.user_conf_dir.display().to_string(),
                    source,
                }
            })?;
        }
        Ok(())
    }

    /// 設定存檔資料夾，不存在就建立。建立失敗時資料夾仍然設定好，回傳錯誤。
    pub fn upsert_save_data_folder(&mut self, path: &str) -> Result<(), FileError> {
        self.save_dir = PathBuf::from(path);
        let result = if self.save_dir.exists() {
            Ok(())
        } else {
            fs::create_dir_all(&self.save_dir).map_err(|source| {
                log::error!(target: "File", "Could not create save folder.");
                FileError::CannotCreateDir {
                    path: path.to_string(),
                    source,
                }
            })
        };
        log::debug!(target: "File", "set save path to {path}");
        result
    }

    /// 預設的存檔資料夾：`<user_conf_dir>/save`。
    pub fn get_default_save_folder(&self) -> PathBuf {
        self.user_conf_dir.join("save")
    }

    /// `user.conf` 的完整路徑與它是否存在。
    pub fn get_user_conf_full_path(&self) -> (PathBuf, bool) {
        let p = self.user_conf_dir.join("user.conf");
        let exists = p.exists();
        (p, exists)
    }

    /// 原版資料檔的完整路徑：原版資料夾加上整個檔名轉成大寫或小寫。不檢查檔案是否存在。
    pub fn get_original_data_full_path(&self, filename: &str, uppercase: bool) -> PathBuf {
        let second_part = if uppercase {
            filename.to_ascii_uppercase()
        } else {
            filename.to_ascii_lowercase()
        };
        self.original_data_dir.join(second_part)
    }

    /// FreeSynd 自有資料檔的完整路徑。不檢查檔案是否存在。
    pub fn get_freesynd_data_full_path(&self, filename: &str) -> PathBuf {
        self.freesynd_data_dir.join(filename)
    }

    /// 存檔欄位（0 到 9）的檔案路徑，檔名為兩位數字加 `.fsg`。
    pub fn get_full_path_for_save_slot(&self, slot: i32) -> PathBuf {
        let name = if slot < 10 {
            format!("0{slot}.fsg")
        } else {
            format!("{slot}.fsg")
        };
        self.save_dir.join(name)
    }

    /// 讀入原版資料檔的原始位元組（不解壓）。先試小寫檔名，再試大寫。
    pub fn load_original_file_to_mem(&self, filename: &str) -> Result<Vec<u8>, FileError> {
        let data = fs::read(self.get_original_data_full_path(filename, false))
            .or_else(|_| fs::read(self.get_original_data_full_path(filename, true)));
        match data {
            Ok(d) if !d.is_empty() => Ok(d),
            Ok(_) => {
                let e = FileError::Empty {
                    filename: filename.to_string(),
                    dir: self.original_data_dir.display().to_string(),
                };
                log::error!(target: "File", "{e}");
                Err(e)
            }
            Err(_) => {
                let e = FileError::CannotOpen {
                    filename: filename.to_string(),
                    dir: self.original_data_dir.display().to_string(),
                };
                log::error!(target: "File", "{e}");
                Err(e)
            }
        }
    }

    /// 讀入原版資料檔；RNC 壓縮的檔案自動解壓。
    pub fn load_original_file(&self, filename: &str) -> Result<Vec<u8>, FileError> {
        let data = self.load_original_file_to_mem(filename)?;
        if !dernc::is_rnc_compressed(&data) {
            return Ok(data);
        }
        if dernc::unpacked_length(&data).map_err(|source| FileError::Rnc {
            filename: filename.to_string(),
            source,
        })? == 0
        {
            let e = FileError::ZeroLength {
                filename: filename.to_string(),
            };
            log::error!(target: "File", "{e}");
            return Err(e);
        }
        dernc::unpack_to_vec(&data).map_err(|source| {
            let e = FileError::Rnc {
                filename: filename.to_string(),
                source,
            };
            log::error!(target: "File", "{e}");
            e
        })
    }

    /// 開啟原版資料檔供讀取，先試小寫檔名，再試大寫。
    pub fn open_original_file(&self, filename: &str) -> Option<fs::File> {
        fs::File::open(self.get_original_data_full_path(filename, false))
            .or_else(|_| fs::File::open(self.get_original_data_full_path(filename, true)))
            .ok()
    }

    /// 讀存檔資料夾中的存檔名稱，回傳 [`SAVE_SLOT_COUNT`] 個欄位，沒有存檔的欄位為空字串。
    pub fn get_game_saved_names(&self) -> Result<Vec<String>, FileError> {
        let mut files = vec![String::new(); SAVE_SLOT_COUNT];
        let entries = fs::read_dir(&self.save_dir).map_err(|source| FileError::CannotReadDir {
            path: self.save_dir.display().to_string(),
            source,
        })?;
        for entry in entries.flatten() {
            Self::add_save_filename_at_index(&entry.path(), &mut files);
        }
        Ok(files)
    }

    /// 副檔名為 `.fsg`、檔名開頭是 0 到 9 的存檔，把存檔名稱放進對應欄位。
    ///
    /// 檔名以 `istringstream >> size_t` 取數字，所以 `abc.fsg` 會得到 0 而覆蓋第 0 欄，這是 C++ 的行為。
    fn add_save_filename_at_index(filename: &Path, files: &mut [String]) {
        if filename.extension().is_none_or(|e| e != "fsg") {
            return;
        }
        let stem = filename
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let index = u64::from_config_str(&stem);
        if index < files.len() as u64 {
            let mut infile = PortableFile::new();
            if infile.open_to_read(filename).is_ok() && infile.good() {
                // 先讀版本
                let v_maj = infile.read8();
                let v_min = infile.read8();
                let v = FormatVersion::new(v_maj, v_min);
                // 再讀存檔名稱
                files[index as usize] =
                    infile.read_string_n_lossy(if v == 0x0100 { 25 } else { 31 }, true);
            }
        }
    }

    /// 以 `ref/original_data.crc` 驗證原版資料的 CRC32，回傳詳細結果。
    ///
    /// 清單每行是 `檔名 CRC32（十六進位）`，以 `#` 或 `;` 開頭的行略過。
    pub fn check_original_data(&self) -> Result<OriginalDataReport, FileError> {
        log::info!(target: "File", "Testing original Syndicate data...");

        let crc_path = self.get_freesynd_data_full_path("ref/original_data.crc");
        let bytes = fs::read(&crc_path).map_err(|_| {
            log::error!(target: "File",
                "Checksums file for original data is not found. Look at INSTALL/README file for possible solutions.");
            FileError::ChecksumFileNotFound { path: crc_path.display().to_string() }
        })?;
        let text = String::from_utf8_lossy(&bytes);

        let mut report = OriginalDataReport::default();
        for line in text.split('\n') {
            if line.is_empty() {
                continue;
            }
            let Some(pos) = line.find(' ') else {
                continue;
            };
            // 略過註解
            if line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let flname = &line[..pos];
            let Some(expected) = stoul_hex(&line[pos + 1..]) else {
                log::error!(target: "File", "invalid checksum line \"{line}\"");
                report.invalid_lines.push(line.to_string());
                continue;
            };
            let Ok(data) = self.load_original_file_to_mem(flname) else {
                log::error!(target: "File",
                    "file not found \"{}\" \"{}\"\nLook at INSTALL/README file for possible solutions.",
                    self.get_original_data_full_path(flname, false).display(), flname);
                report.missing.push(flname.to_string());
                continue;
            };
            report.checked += 1;
            if expected != u64::from(crc32(&data)) {
                log::error!(target: "File", "file test failed \"{flname}\"");
                report.mismatched.push(flname.to_string());
            }
        }
        if report.is_ok() {
            log::info!(target: "File", "Test passed. CRC32 for data is correct.");
        } else {
            log::error!(target: "File", "failed to test original Syndicate data...");
        }
        Ok(report)
    }

    /// 驗證原版資料；全部相符回傳 true。清單檔案不存在也回傳 false。對應 C++ 的 `testOriginalData`。
    pub fn test_original_data(&self) -> bool {
        self.check_original_data().is_ok_and(|r| r.is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::dernc::tests::make_packet;
    use crate::testdata;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fs-utils-file-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn default_paths_match_cpp_initial_values() {
        let p = FilePaths::default();
        assert_eq!(p.freesynd_data_dir, PathBuf::from("./data/"));
        assert_eq!(p.original_data_dir, PathBuf::from("./data/"));
        assert_eq!(p.user_conf_dir, PathBuf::new());
        assert_eq!(p.save_dir, PathBuf::from("."));
    }

    #[test]
    fn platform_default_functions() {
        assert_eq!(
            unix_etc_dir(Path::new("/usr/local")),
            PathBuf::from("/usr/local/etc/freesynd")
        );
        assert_eq!(
            unix_etc_dir(Path::new("/usr")),
            PathBuf::from("/etc/freesynd")
        );
        assert_eq!(
            unix_etc_dir(Path::new("/opt/fs")),
            PathBuf::from("/opt/fs/etc/freesynd")
        );
        assert_eq!(
            unix_data_dir(Path::new("/usr/local")),
            PathBuf::from("/usr/local/share/freesynd")
        );
        assert_eq!(
            windows_data_dir(Path::new("C:/極道梟雄")),
            PathBuf::from("C:/極道梟雄/data")
        );
        assert_eq!(
            macos_resource_dir(Path::new(
                "/Applications/FreeSynd.app/Contents/MacOS/freesynd"
            )),
            Some(PathBuf::from(
                "/Applications/FreeSynd.app/Contents/Resources"
            ))
        );
        assert_eq!(
            macos_resource_dir(Path::new("/usr/local/bin/freesynd")),
            None
        );
        assert_eq!(
            macos_resource_dir(Path::new("/x/Foo/Contents/MacOS/freesynd")),
            None
        );
        assert_eq!(macos_resource_dir(Path::new("freesynd")), None);
        assert_eq!(
            user_conf_dir_in_home(Some(Path::new("/home/u"))).unwrap(),
            PathBuf::from("/home/u/.freesynd")
        );
        assert!(matches!(
            user_conf_dir_in_home(None),
            Err(FileError::HomeNotSet)
        ));
        assert!(matches!(
            user_conf_dir_in_home(Some(Path::new(""))),
            Err(FileError::HomeNotSet)
        ));
        // 目前平台的預設值至少要非空
        assert!(!default_ini_folder().as_os_str().is_empty());
        assert!(get_ini_full_path("/etc/x").ends_with("freesynd.ini"));
        assert_eq!(
            get_ini_full_path("/etc/x"),
            PathBuf::from("/etc/x/freesynd.ini")
        );
        assert!(!exe_folder().as_os_str().is_empty());
    }

    #[test]
    fn android_layout() {
        let p = FilePaths::for_android("/data/user/0/app/files");
        assert_eq!(
            p.freesynd_data_dir,
            PathBuf::from("/data/user/0/app/files/data")
        );
        assert_eq!(p.original_data_dir, p.freesynd_data_dir);
        assert_eq!(p.user_conf_dir, PathBuf::from("/data/user/0/app/files"));
        assert_eq!(p.get_default_save_folder(), p.save_dir);
    }

    #[test]
    fn explicit_setters_and_empty_defaults() {
        let mut p = FilePaths::default();
        p.set_freesynd_data_folder("/srv/fs");
        p.set_original_data_folder("/srv/orig");
        assert_eq!(p.freesynd_data_dir, PathBuf::from("/srv/fs"));
        assert_eq!(p.original_data_dir, PathBuf::from("/srv/orig"));
        p.set_freesynd_data_folder("");
        assert_eq!(p.freesynd_data_dir, default_freesynd_data_dir());
        p.set_original_data_folder("");
        assert_eq!(
            p.original_data_dir,
            default_original_data_dir(&p.freesynd_data_dir)
        );
    }

    #[test]
    fn path_composition() {
        let p = FilePaths::new("/fs", "/orig", "/home/u/.freesynd", "/saves");
        assert_eq!(
            p.get_original_data_full_path("Game01.Dat", false),
            PathBuf::from("/orig/game01.dat")
        );
        assert_eq!(
            p.get_original_data_full_path("Game01.Dat", true),
            PathBuf::from("/orig/GAME01.DAT")
        );
        assert_eq!(
            p.get_original_data_full_path("sub/Dir.dat", true),
            PathBuf::from("/orig/SUB/DIR.DAT")
        );
        assert_eq!(
            p.get_freesynd_data_full_path("ref/weapons.dat"),
            PathBuf::from("/fs/ref/weapons.dat")
        );
        assert_eq!(
            p.get_full_path_for_save_slot(3),
            PathBuf::from("/saves/03.fsg")
        );
        assert_eq!(
            p.get_full_path_for_save_slot(10),
            PathBuf::from("/saves/10.fsg")
        );
        assert_eq!(
            p.get_default_save_folder(),
            PathBuf::from("/home/u/.freesynd/save")
        );
    }

    #[test]
    fn user_conf_folder_given_or_created() {
        let dir = temp_dir("userconf");
        let mut p = FilePaths::default();
        p.get_or_create_user_conf_folder(dir.to_str().unwrap())
            .unwrap();
        assert_eq!(p.user_conf_dir, dir);
        let (conf, exists) = p.get_user_conf_full_path();
        assert_eq!(conf, dir.join("user.conf"));
        assert!(!exists);
        fs::write(&conf, "a=1\n").unwrap();
        assert!(p.get_user_conf_full_path().1);
        let missing = dir.join("nope");
        assert!(matches!(
            p.get_or_create_user_conf_folder(missing.to_str().unwrap()),
            Err(FileError::DirNotFound { .. })
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_folder_is_created() {
        let dir = temp_dir("savedir");
        let mut p = FilePaths::default();
        let target = dir.join("a").join("save");
        p.upsert_save_data_folder(target.to_str().unwrap()).unwrap();
        assert!(target.is_dir());
        assert_eq!(p.save_dir, target);
        // 已存在不報錯
        p.upsert_save_data_folder(target.to_str().unwrap()).unwrap();
        // 建立失敗：路徑被一般檔案擋住，資料夾仍然設定
        let blocker = dir.join("file");
        fs::write(&blocker, "x").unwrap();
        let bad = blocker.join("sub");
        assert!(p.upsert_save_data_folder(bad.to_str().unwrap()).is_err());
        assert_eq!(p.save_dir, bad);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_original_file_tries_lower_then_upper_case() {
        let dir = temp_dir("case");
        fs::write(dir.join("UPPER.DAT"), b"upper").unwrap();
        fs::write(dir.join("lower.dat"), b"lower").unwrap();
        fs::write(dir.join("empty.dat"), b"").unwrap();
        let p = FilePaths::new(&dir, &dir, &dir, &dir);
        assert_eq!(p.load_original_file_to_mem("Upper.Dat").unwrap(), b"upper");
        assert_eq!(p.load_original_file_to_mem("LOWER.DAT").unwrap(), b"lower");
        assert_eq!(p.load_original_file("lower.dat").unwrap(), b"lower");
        let e = p.load_original_file_to_mem("none.dat").unwrap_err();
        assert!(matches!(e, FileError::CannotOpen { .. }));
        assert!(
            e.to_string()
                .starts_with("Couldn't open file 'none.dat' in path ")
        );
        assert!(matches!(
            p.load_original_file_to_mem("empty.dat"),
            Err(FileError::Empty { .. })
        ));
        assert!(p.open_original_file("upper.dat").is_some());
        assert!(p.open_original_file("none.dat").is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_original_file_unpacks_rnc() {
        let dir = temp_dir("rnc");
        let (packed, expected) = make_packet(&[&[(b"hello ", Some((6, 6))), (b"world", None)]]);
        fs::write(dir.join("PACKED.DAT"), &packed).unwrap();
        fs::write(dir.join("RAW.DAT"), b"just raw bytes").unwrap();
        let p = FilePaths::new(&dir, &dir, &dir, &dir);
        assert_eq!(p.load_original_file("packed.dat").unwrap(), expected);
        // 不解壓的版本拿到原始封包
        assert_eq!(p.load_original_file_to_mem("packed.dat").unwrap(), packed);
        assert_eq!(p.load_original_file("raw.dat").unwrap(), b"just raw bytes");
        // 壞掉的封包：CRC 錯
        let mut bad = packed.clone();
        let last = bad.len() - 1;
        bad[last] ^= 0xFF;
        fs::write(dir.join("BAD.DAT"), &bad).unwrap();
        let e = p.load_original_file("bad.dat").unwrap_err();
        assert!(matches!(
            e,
            FileError::Rnc {
                source: RncError::PackedCrcError,
                ..
            }
        ));
        assert_eq!(
            e.to_string(),
            "Error loading file 'bad.dat': CRC error in packed data"
        );
        // 解壓後長度為 0
        let mut zero = vec![0u8; 18];
        zero[..4].copy_from_slice(b"RNC\x01");
        fs::write(dir.join("ZERO.DAT"), &zero).unwrap();
        assert!(matches!(
            p.load_original_file("zero.dat"),
            Err(FileError::ZeroLength { .. })
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saved_names_follow_slot_index_and_version() {
        let dir = temp_dir("saves");
        let write_save = |name: &str, vmaj: u8, vmin: u8, slot_len: usize, slot: &str| {
            let mut f = PortableFile::new();
            f.open_to_overwrite(dir.join(name)).unwrap();
            f.write8(vmaj);
            f.write8(vmin);
            f.write_string(slot, slot_len);
            f.write32(1234);
            drop(f);
        };
        write_save("00.fsg", 1, 1, 31, "first save");
        write_save("03.fsg", 1, 0, 25, "old format v1.0");
        write_save("09.fsg", 1, 3, 31, "last");
        write_save("10.fsg", 1, 1, 31, "out of range");
        write_save("readme.txt", 1, 1, 31, "not a save");
        // 檔名不是數字的存檔，C++ 取到 0 而覆蓋第 0 欄
        let p = FilePaths::new(&dir, &dir, &dir, &dir);
        let names = p.get_game_saved_names().unwrap();
        assert_eq!(names.len(), SAVE_SLOT_COUNT);
        assert_eq!(names[0], "first save");
        assert_eq!(names[3], "old format v1.0");
        assert_eq!(names[9], "last");
        assert!(names[1].is_empty() && names[2].is_empty());
        let missing = FilePaths::new(&dir, &dir, &dir, dir.join("nope"));
        assert!(matches!(
            missing.get_game_saved_names(),
            Err(FileError::CannotReadDir { .. })
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stoul_hex_parsing() {
        assert_eq!(stoul_hex("ef00fdce"), Some(0xef00fdce));
        assert_eq!(stoul_hex("EF00FDCE"), Some(0xef00fdce));
        assert_eq!(stoul_hex("0x10"), Some(16));
        assert_eq!(stoul_hex("  1f\r"), Some(0x1f));
        assert_eq!(stoul_hex("12zz"), Some(0x12));
        assert_eq!(stoul_hex("-1"), Some(u64::MAX));
        assert_eq!(stoul_hex("zz"), None);
        assert_eq!(stoul_hex(""), None);
    }

    #[test]
    fn check_original_data_reports_missing_and_mismatched() {
        let root = temp_dir("crc");
        let ours = root.join("ours");
        let orig = root.join("orig");
        fs::create_dir_all(ours.join("ref")).unwrap();
        fs::create_dir_all(&orig).unwrap();
        fs::write(orig.join("GOOD.DAT"), b"123456789").unwrap();
        fs::write(orig.join("BAD.DAT"), b"tampered").unwrap();
        fs::write(
            ours.join("ref/original_data.crc"),
            "# comment line\n;also comment\ngood.dat cbf43926\nbad.dat 00000001\ngone.dat 00000002\nnospace\n#skipped.dat ffffffff\ngarbage.dat zz\n\n",
        )
        .unwrap();
        let p = FilePaths::new(&ours, &orig, &root, &root);
        let r = p.check_original_data().unwrap();
        assert_eq!(r.checked, 2);
        assert_eq!(r.mismatched, ["bad.dat"]);
        assert_eq!(r.missing, ["gone.dat"]);
        assert_eq!(r.invalid_lines, ["garbage.dat zz"]);
        assert!(!r.is_ok());
        assert!(!p.test_original_data());
        // 只剩下相符的清單：通過
        fs::write(ours.join("ref/original_data.crc"), "good.dat CBF43926\r\n").unwrap();
        assert!(p.test_original_data());
        // 清單不存在
        let none = FilePaths::new(root.join("nowhere"), &orig, &root, &root);
        assert!(matches!(
            none.check_original_data(),
            Err(FileError::ChecksumFileNotFound { .. })
        ));
        assert!(!none.test_original_data());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn freesynd_conf_from_ini_folder() {
        if cfg!(target_os = "macos") {
            let c = get_freesynd_conf("").unwrap();
            assert_eq!(c.read::<String>("data_dir").unwrap(), "");
            return;
        }
        let dir = temp_dir("ini");
        assert!(matches!(
            get_freesynd_conf(dir.to_str().unwrap()),
            Err(FileError::ConfNotFound { .. })
        ));
        fs::write(
            dir.join("freesynd.ini"),
            "# ini\nfreesynd_data_dir = /x/y\ndata_dir =\ntime_for_click = 80\n",
        )
        .unwrap();
        let c = get_freesynd_conf(dir.to_str().unwrap()).unwrap();
        assert_eq!(c.read::<String>("freesynd_data_dir").unwrap(), "/x/y");
        assert_eq!(c.read::<String>("data_dir").unwrap(), "");
        assert_eq!(c.read_or("time_for_click", 0u32), 80);
        let _ = fs::remove_dir_all(&dir);
    }

    /// 對玩家自備的原版資料跑 `testOriginalData`，結果與 C++ 參考版相同（見 fixture）。
    #[test]
    fn original_data_crc_matches_cpp_oracle() {
        let Some(orig) = testdata::synd_data_dir() else {
            return;
        };
        let p = FilePaths::new(testdata::freesynd_data_dir(), &orig, ".", ".");
        let report = p.check_original_data().unwrap();
        let expected = include_str!("../../tests/fixtures/original_data_crc_oracle.txt");
        let want = |key: &str| -> Vec<String> {
            expected
                .lines()
                .find_map(|l| l.strip_prefix(key))
                .map(|rest| rest.split_whitespace().map(str::to_string).collect())
                .unwrap_or_default()
        };
        let checked: usize = want("checked ")[0].parse().unwrap();
        eprintln!(
            "testOriginalData：比對 {} 個檔案，缺 {:?}，CRC 不符 {:?}",
            report.checked, report.missing, report.mismatched
        );
        assert_eq!(report.checked, checked);
        assert_eq!(report.missing, want("missing "));
        assert_eq!(report.mismatched, want("mismatched "));
        assert!(report.invalid_lines.is_empty());
    }

    /// 以 `load_original_file` 載入原版資料夾的每個檔案（RNC 自動解壓），與 C++ `File::loadOriginalFile` 的 SHA-256 比對。
    #[test]
    fn load_original_file_matches_cpp_oracle() {
        let Some(orig) = testdata::synd_data_dir() else {
            return;
        };
        let p = FilePaths::new(testdata::freesynd_data_dir(), &orig, ".", ".");
        let list = include_str!("../../tests/fixtures/rnc_oracle_sha256.txt");
        let (mut compared, mut skipped) = (0, 0);
        for line in list
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        {
            let f: Vec<&str> = line.split_whitespace().collect();
            let (name, raw_sha, size, sha) = (f[0], f[2], f[3], f[4]);
            // 資料夾裡的檔案與 oracle 當時不同（例如使用者換過資料）就略過
            let Ok(raw) = fs::read(orig.join(name)) else {
                skipped += 1;
                continue;
            };
            if testdata::sha256::sha256_hex(&raw) != raw_sha {
                skipped += 1;
                continue;
            }
            let got = p
                .load_original_file(&name.to_ascii_lowercase())
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(got.len().to_string(), size, "{name}");
            assert_eq!(testdata::sha256::sha256_hex(&got), sha, "{name}");
            compared += 1;
        }
        eprintln!("load_original_file 比對：{compared} 個與 C++ 一致，略過 {skipped} 個");
        assert!(compared > 0 || skipped > 0);
    }
}
