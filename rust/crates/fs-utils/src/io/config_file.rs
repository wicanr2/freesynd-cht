// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `utils/include/fs-utils/io/configfile.h`。
//! 移植自 FreeSynd `utils/src/configfile.cpp`
//! （原作者 Rick Wagner，Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! `key = value` 格式的設定檔。`rust/assets/ref/*.dat` 與 `rust/assets/lang/*.lng` 都用這個格式。
//!
//! 解析流程逐行照搬 C++ 的 `operator>>`，包含它的特殊行為，與 C++ 版的輸出已用 C++ 參考版對拍：
//!
//! - 註解從第一個註解符號起算，行尾的註解會被去掉。
//! - 值可以延續到下一行：下一行不含分隔符、不是空行、不是以註解符號開頭，就接在值後面（以換行相連）。
//! - 最後一行不是鍵值行（註解或空行）時，檔尾多推入一個空行，寫回時多一行空白。
//! - 判斷值是否延續時讀進下一行並截掉註解，所以鍵值行之後的行內註解在寫回時消失。
//! - 只含空白的空行會被推入原始行清單兩次。
//! - 同一個鍵重複出現時，後者覆蓋前者；`add` 對已存在的鍵就地改寫該行。
//!
//! 型別轉換對應 C++ 的 `istringstream >> T` 與 `ostringstream << T`，見 [`ConfigRead`]、[`ConfigWrite`]。
//!
//! 與 C++ 的差異（登記在 known-differences）：
//!
//! - 檔案以位元組讀入，非 UTF-8 的位元組以 U+FFFD 取代（C++ 的 `std::string` 保留原位元組）。
//! - Windows 上 C++ 的文字模式串流會把 `\r\n` 轉成 `\n`、寫出時反向轉換。Rust 版在 Windows 目標上做同樣的轉換。
//! - 鍵不存在的 `read<T>(key)`，C++ 拋 `key_not_found`，Rust 回傳 [`ConfigError::KeyNotFound`]；
//!   建構時開檔失敗拋 `file_not_found`，Rust 回傳 [`ConfigError::FileNotFound`]。
//! - 值為空字串（或只有空白）時，C++ 的 `string_as_T<int>` 回傳未初始化的變數（未定義行為），Rust 回傳 0。

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use thiserror::Error;

/// 設定檔的錯誤。
#[derive(Debug, Error)]
pub enum ConfigError {
    /// 無法開啟檔案，對應 C++ 的 `file_not_found`。
    #[error("config file not found: {filename}")]
    FileNotFound { filename: String },
    /// 鍵不存在，對應 C++ 的 `key_not_found`。
    #[error("config key not found: {key}")]
    KeyNotFound { key: String },
    /// 寫檔失敗。
    #[error("cannot write config file {filename}: {source}")]
    Write {
        filename: String,
        #[source]
        source: std::io::Error,
    },
}

// ---- 與 `istringstream >> T`、`ostringstream << T` 對應的型別轉換 ----

/// 值的讀取轉換，對應 C++ 的 `string_as_T<T>`。
pub trait ConfigRead: Sized {
    fn from_config_str(s: &str) -> Self;
}

/// 值的寫入轉換，對應 C++ 的 `T_as_string<T>`。
pub trait ConfigWrite {
    fn to_config_string(&self) -> String;
}

/// C 區域的 `isspace`。
fn is_c_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// 模擬 `istream >> 整數` 的掃描：略過前導空白、可選正負號、十進位數字。
/// 回傳 `(是否為負, 數字大小)`；沒有任何數字或字串為空時回傳 None。數字大小飽和在 `u128::MAX`。
fn scan_integer(s: &str) -> Option<(bool, u128)> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && is_c_space(b[i]) {
        i += 1;
    }
    if i >= b.len() {
        return None;
    }
    let mut negative = false;
    if b[i] == b'+' || b[i] == b'-' {
        negative = b[i] == b'-';
        i += 1;
    }
    let mut mag: u128 = 0;
    let mut found = false;
    while i < b.len() && b[i].is_ascii_digit() {
        found = true;
        mag = mag
            .saturating_mul(10)
            .saturating_add(u128::from(b[i] - b'0'));
        i += 1;
    }
    found.then_some((negative, mag))
}

/// 有號整數：先以 `long` 取值再夾到型別範圍，溢位時回傳型別的最大或最小值。
fn read_signed(s: &str, min: i128, max: i128) -> i128 {
    match scan_integer(s) {
        None => 0,
        Some((neg, mag)) => {
            let mag = i128::try_from(mag).unwrap_or(i128::MAX);
            let v = if neg { -mag } else { mag };
            v.clamp(min, max)
        }
    }
}

/// 無號整數：溢位時回傳型別的最大值；負號以該型別的模數取負。
fn read_unsigned(s: &str, max: u128) -> u128 {
    match scan_integer(s) {
        None => 0,
        Some((neg, mag)) => {
            if mag > max {
                max
            } else if neg {
                // 在 max + 1 的模數下取負，max 必為 2^n - 1
                (max + 1 - mag) & max
            } else {
                mag
            }
        }
    }
}

macro_rules! impl_signed {
    ($($t:ty),*) => {$(
        impl ConfigRead for $t {
            fn from_config_str(s: &str) -> Self {
                read_signed(s, <$t>::MIN as i128, <$t>::MAX as i128) as $t
            }
        }
        impl ConfigWrite for $t {
            fn to_config_string(&self) -> String {
                self.to_string()
            }
        }
    )*};
}

macro_rules! impl_unsigned {
    ($($t:ty),*) => {$(
        impl ConfigRead for $t {
            fn from_config_str(s: &str) -> Self {
                read_unsigned(s, <$t>::MAX as u128) as $t
            }
        }
        impl ConfigWrite for $t {
            fn to_config_string(&self) -> String {
                self.to_string()
            }
        }
    )*};
}

impl_signed!(i16, i32, i64);
impl_unsigned!(u16, u32, u64);

/// 模擬 `num_get` 對浮點數的字元蒐集，回傳要交給 `strtod` 的字串；沒有可用的字元時回傳 None。
fn scan_float(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && is_c_space(b[i]) {
        i += 1;
    }
    if i >= b.len() {
        return None;
    }
    let mut x = String::new();
    if b[i] == b'+' || b[i] == b'-' {
        x.push(b[i] as char);
        i += 1;
    }
    let mut found_mantissa = false;
    // 前導的 0 合併成一個
    while i < b.len() && b[i] == b'0' {
        if !found_mantissa {
            x.push('0');
            found_mantissa = true;
        }
        i += 1;
    }
    let mut found_dec = false;
    let mut found_sci = false;
    while i < b.len() {
        let c = b[i];
        if c == b'.' {
            if !found_dec && !found_sci {
                x.push('.');
                found_dec = true;
            } else {
                break;
            }
        } else if c.is_ascii_digit() {
            x.push(c as char);
            found_mantissa = true;
        } else if (c == b'e' || c == b'E') && !found_sci && found_mantissa {
            x.push('e');
            found_sci = true;
            i += 1;
            if i < b.len() {
                if b[i] == b'+' || b[i] == b'-' {
                    x.push(b[i] as char);
                } else {
                    // 不是正負號：不前進，讓這個字元走下一輪判斷
                    continue;
                }
            } else {
                break;
            }
        } else {
            break;
        }
        i += 1;
    }
    Some(x)
}

impl ConfigRead for f64 {
    fn from_config_str(s: &str) -> Self {
        let Some(x) = scan_float(s) else {
            return 0.0;
        };
        // strtod 必須吃完整個蒐集到的字串，否則視為失敗並回傳 0
        match x.parse::<f64>() {
            Ok(v) if v == f64::INFINITY => f64::MAX,
            Ok(v) if v == f64::NEG_INFINITY => -f64::MAX,
            Ok(v) => v,
            Err(_) => 0.0,
        }
    }
}

impl ConfigRead for f32 {
    fn from_config_str(s: &str) -> Self {
        let Some(x) = scan_float(s) else {
            return 0.0;
        };
        match x.parse::<f32>() {
            Ok(v) if v == f32::INFINITY => f32::MAX,
            Ok(v) if v == f32::NEG_INFINITY => -f32::MAX,
            Ok(v) => v,
            Err(_) => 0.0,
        }
    }
}

/// 以 `printf("%g")`（精度 6）的規則格式化，等同 `ostream << double` 的預設輸出。
fn format_g(v: f64) -> String {
    const PREC: i32 = 6;
    if v.is_nan() {
        return if v.is_sign_negative() { "-nan" } else { "nan" }.to_string();
    }
    if v.is_infinite() {
        return if v < 0.0 { "-inf" } else { "inf" }.to_string();
    }
    if v == 0.0 {
        return if v.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    let sci = format!("{:.*e}", (PREC - 1) as usize, v);
    let (mantissa, exp) = sci.split_once('e').expect("科學記號格式必有 e");
    let x: i32 = exp.parse().expect("指數為整數");
    if !(-4..PREC).contains(&x) {
        let sign = if x < 0 { '-' } else { '+' };
        format!("{}e{}{:02}", strip_trailing_zeros(mantissa), sign, x.abs())
    } else {
        let decimals = (PREC - 1 - x) as usize;
        strip_trailing_zeros(&format!("{v:.decimals$}"))
    }
}

fn strip_trailing_zeros(s: &str) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s.to_string()
    }
}

impl ConfigWrite for f64 {
    fn to_config_string(&self) -> String {
        format_g(*self)
    }
}

impl ConfigWrite for f32 {
    fn to_config_string(&self) -> String {
        format_g(f64::from(*self))
    }
}

impl ConfigRead for String {
    fn from_config_str(s: &str) -> Self {
        s.to_string()
    }
}

impl ConfigWrite for String {
    fn to_config_string(&self) -> String {
        self.clone()
    }
}

impl ConfigWrite for &str {
    fn to_config_string(&self) -> String {
        (*self).to_string()
    }
}

/// 轉成 `bool`：`FALSE`、`F`、`NO`、`N`、`0`、`NONE`（不分大小寫）為 false，其餘（包含空字串）為 true。
impl ConfigRead for bool {
    fn from_config_str(s: &str) -> Self {
        let sup = s.to_ascii_uppercase();
        !matches!(sup.as_str(), "FALSE" | "F" | "NO" | "N" | "0" | "NONE")
    }
}

/// 寫成 `true` 或 `false`。
impl ConfigWrite for bool {
    fn to_config_string(&self) -> String {
        if *self { "true" } else { "false" }.to_string()
    }
}

// ---- 逐行讀取，模擬 `std::getline` 與串流狀態 ----

/// 模擬 `std::istream` 對 `std::getline` 的行為與 eofbit、failbit。
struct LineStream<'a> {
    rest: &'a str,
    eof: bool,
    fail: bool,
}

impl<'a> LineStream<'a> {
    fn new(text: &'a str) -> Self {
        LineStream {
            rest: text,
            eof: false,
            fail: false,
        }
    }

    /// 對應 `if (is)`。
    fn good(&self) -> bool {
        !self.fail
    }

    /// 對應 `std::getline(is, line)`：先清空 `line`；串流已失敗或碰過檔尾時只設 failbit；
    /// 一個字元也沒讀到（包含分隔字元）時設 eofbit 與 failbit；沒有換行就讀到檔尾時設 eofbit。
    fn getline(&mut self, line: &mut String) {
        line.clear();
        if self.eof || self.fail {
            self.fail = true;
            return;
        }
        if self.rest.is_empty() {
            self.eof = true;
            self.fail = true;
            return;
        }
        match self.rest.find('\n') {
            Some(i) => {
                line.push_str(&self.rest[..i]);
                self.rest = &self.rest[i + 1..];
            }
            None => {
                line.push_str(self.rest);
                self.rest = "";
                self.eof = true;
            }
        }
    }
}

/// 去掉頭尾的空白（` \n\t\v\r\f`）。
fn trim(s: &mut String) {
    const WS: [char; 6] = [' ', '\n', '\t', '\x0b', '\r', '\x0c'];
    let end = s.trim_end_matches(WS).len();
    s.truncate(end);
    let start = s.len() - s.trim_start_matches(WS).len();
    s.drain(..start);
}

/// Windows 的文字模式串流：讀入時 `\r\n` 轉 `\n`，寫出時 `\n` 轉 `\r\n`。
fn text_mode_read(text: String, windows: bool) -> String {
    if windows {
        text.replace("\r\n", "\n")
    } else {
        text
    }
}

fn text_mode_write(text: String, windows: bool) -> String {
    if windows {
        text.replace('\n', "\r\n")
    } else {
        text
    }
}

/// `key = value` 設定檔。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigFile {
    /// 鍵與值之間的分隔符。
    delimiter: String,
    /// 值與註解之間的分隔符。
    comment: String,
    /// 可選的結尾標記。
    sentry: String,
    /// 解析出的鍵與值。
    contents: BTreeMap<String, String>,
    /// 原始的每一行，寫回時用。
    lines: Vec<String>,
    /// 鍵對應 `lines` 的行號。
    line_numbers: BTreeMap<String, usize>,
}

impl Default for ConfigFile {
    fn default() -> Self {
        ConfigFile::new()
    }
}

impl ConfigFile {
    /// 空的設定，分隔符 `=`，註解符號 `#`，沒有結尾標記。
    pub fn new() -> Self {
        ConfigFile::with_syntax("=", "#", "")
    }

    /// 空的設定，指定分隔符、註解符號與結尾標記。
    pub fn with_syntax(delimiter: &str, comment: &str, sentry: &str) -> Self {
        ConfigFile {
            delimiter: delimiter.to_string(),
            comment: comment.to_string(),
            sentry: sentry.to_string(),
            contents: BTreeMap::new(),
            lines: Vec::new(),
            line_numbers: BTreeMap::new(),
        }
    }

    /// 從檔案讀取，對應 C++ 的 `ConfigFile(filename)`。
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        ConfigFile::from_file_with_syntax(path, "=", "#", "")
    }

    /// 從檔案讀取，指定語法。
    pub fn from_file_with_syntax(
        path: impl AsRef<Path>,
        delimiter: &str,
        comment: &str,
        sentry: &str,
    ) -> Result<Self, ConfigError> {
        let mut cf = ConfigFile::with_syntax(delimiter, comment, sentry);
        cf.read_from_file(path)?;
        Ok(cf)
    }

    /// 從字串解析（預設語法）。
    pub fn from_text(text: &str) -> Self {
        let mut cf = ConfigFile::new();
        cf.read_from_text(text);
        cf
    }

    /// 讀取檔案並併入目前的內容，對應 `ifstream in(path); in >> cf`。
    pub fn read_from_file(&mut self, path: impl AsRef<Path>) -> Result<(), ConfigError> {
        let path = path.as_ref();
        let bytes = std::fs::read(path).map_err(|_| ConfigError::FileNotFound {
            filename: path.display().to_string(),
        })?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        self.read_from_text(&text_mode_read(text, cfg!(windows)));
        Ok(())
    }

    /// 解析文字並併入目前的內容，對應 `istringstream in(text); in >> cf`。
    pub fn read_from_text(&mut self, text: &str) {
        let delim = self.delimiter.clone();
        let comm = self.comment.clone();
        let sentry = self.sentry.clone();
        let skip = delim.len();

        let mut is = LineStream::new(text);
        // 可能需要先讀下一行，才知道值在哪裡結束
        let mut nextline = String::new();

        while is.good() || !nextline.is_empty() {
            // 一次讀一整行
            let mut line = String::new();
            if !nextline.is_empty() {
                // 前一輪已經讀進來了
                line = std::mem::take(&mut nextline);
            } else {
                is.getline(&mut line);
            }
            let line_number = self.lines.len();
            self.lines.push(line.clone());

            // 略過註解
            let cut = line.find(comm.as_str()).unwrap_or(line.len());
            line.truncate(cut);

            // 檢查結尾標記
            if !sentry.is_empty() && line.contains(sentry.as_str()) {
                return;
            }

            // 含分隔符的行才解析
            let Some(delim_pos) = line.find(delim.as_str()) else {
                continue;
            };
            let mut key = line[..delim_pos].to_string();
            line.drain(..delim_pos + skip);

            // 值是否延續到下一行：遇到空行、有鍵的下一行、檔尾或結尾標記就停
            while is.good() {
                is.getline(&mut nextline);

                if is.eof {
                    // 不要多加一個空行
                    break;
                }

                let mut nlcopy = nextline.clone();
                trim(&mut nlcopy);
                if nlcopy.is_empty() {
                    self.lines.push(nextline.clone());
                    break;
                }

                if nextline.find(comm.as_str()) != Some(0) {
                    let cut = nextline.find(comm.as_str()).unwrap_or(nextline.len());
                    nextline.truncate(cut);
                } else {
                    // 註解留到下一輪處理
                    break;
                }
                if nextline.contains(delim.as_str()) {
                    // 下一輪會正確處理
                    break;
                }
                if !sentry.is_empty() && nextline.contains(sentry.as_str()) {
                    self.lines.push(nextline.clone());
                    break;
                }

                nlcopy = nextline.clone();
                trim(&mut nlcopy);
                if !nlcopy.is_empty() {
                    self.lines[line_number].push('\n');
                    line.push('\n');
                }
                line.push_str(&nlcopy);
                self.lines[line_number].push_str(&nlcopy);
            }

            // 儲存鍵與值；鍵重複時覆蓋
            trim(&mut key);
            trim(&mut line);
            self.contents.insert(key.clone(), line);
            self.line_numbers.insert(key, line_number);
        }
    }

    /// 讀取鍵的值；鍵不存在回傳 [`ConfigError::KeyNotFound`]。對應 `read<T>(key)`。
    pub fn read<T: ConfigRead>(&self, key: &str) -> Result<T, ConfigError> {
        match self.contents.get(key) {
            Some(v) => Ok(T::from_config_str(v)),
            None => Err(ConfigError::KeyNotFound {
                key: key.to_string(),
            }),
        }
    }

    /// 讀取鍵的值；鍵不存在回傳預設值。對應 `read<T>(key, default)`。
    pub fn read_or<T: ConfigRead>(&self, key: &str, default: T) -> T {
        match self.contents.get(key) {
            Some(v) => T::from_config_str(v),
            None => default,
        }
    }

    /// 讀取鍵的值存入 `var`，回傳是否找到；沒找到時不動 `var`。對應 `readInto(var, key)`。
    pub fn read_into<T: ConfigRead>(&self, var: &mut T, key: &str) -> bool {
        match self.contents.get(key) {
            Some(v) => {
                *var = T::from_config_str(v);
                true
            }
            None => false,
        }
    }

    /// 讀取鍵的值存入 `var`，回傳是否找到；沒找到時把 `var` 設成預設值。對應 `readInto(var, key, default)`。
    pub fn read_into_or<T: ConfigRead>(&self, var: &mut T, key: &str, default: T) -> bool {
        match self.contents.get(key) {
            Some(v) => {
                *var = T::from_config_str(v);
                true
            }
            None => {
                *var = default;
                false
            }
        }
    }

    /// 新增或更新鍵。鍵已存在就改寫它原本那一行，否則在最後加一行。
    pub fn add<T: ConfigWrite>(&mut self, key: &str, value: T) {
        let mut v = value.to_config_string();
        let mut key = key.to_string();
        trim(&mut key);
        trim(&mut v);
        if !self.contents.contains_key(&key) {
            self.line_numbers.insert(key.clone(), self.lines.len());
            // 確保有一行可以放這個鍵
            self.lines.push(String::new());
        }
        // C++ 的 `myLineNumbers[key]` 在鍵不存在時會建立值為 0 的項目
        let idx = *self.line_numbers.entry(key.clone()).or_insert(0);
        self.lines[idx] = format!("{} {} {}", key, self.delimiter, v);
        self.contents.insert(key, v);
    }

    /// 移除鍵及其值。原本那一行留空。
    pub fn remove(&mut self, key: &str) {
        self.contents.remove(key);
        if let Some(idx) = self.line_numbers.remove(key) {
            self.lines[idx].clear();
        }
    }

    /// 鍵是否存在。
    pub fn key_exists(&self, key: &str) -> bool {
        self.contents.contains_key(key)
    }

    pub fn delimiter(&self) -> &str {
        &self.delimiter
    }

    pub fn comment(&self) -> &str {
        &self.comment
    }

    pub fn sentry(&self) -> &str {
        &self.sentry
    }

    /// 設定分隔符，回傳舊值。
    pub fn set_delimiter(&mut self, s: &str) -> String {
        std::mem::replace(&mut self.delimiter, s.to_string())
    }

    /// 設定註解符號，回傳舊值。
    pub fn set_comment(&mut self, s: &str) -> String {
        std::mem::replace(&mut self.comment, s.to_string())
    }

    /// 以鍵的位元組順序走訪所有鍵與值（C++ 的 `std::map` 順序）。
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.contents.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// 鍵的數量。
    pub fn len(&self) -> usize {
        self.contents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.contents.is_empty()
    }

    /// 原始行清單（寫回時使用）。
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// 鍵所在的原始行號。
    pub fn line_number(&self, key: &str) -> Option<usize> {
        self.line_numbers.get(key).copied()
    }

    /// 寫回成文字，對應 `os << cf`：每行加換行，有結尾標記時最後再加一行標記。
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for line in &self.lines {
            out.push_str(line);
            out.push('\n');
        }
        if !self.sentry.is_empty() {
            out.push_str(&self.sentry);
            out.push('\n');
        }
        out
    }

    /// 寫成檔案（截斷），對應 `ofstream file(path, out | trunc); file << cf`。
    pub fn write_to_file(&self, path: impl AsRef<Path>) -> Result<(), ConfigError> {
        let path = path.as_ref();
        let text = text_mode_write(self.to_text(), cfg!(windows));
        std::fs::write(path, text.as_bytes()).map_err(|source| ConfigError::Write {
            filename: path.display().to_string(),
            source,
        })
    }
}

impl fmt::Display for ConfigFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_text())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdata;

    /// 與 C++ oracle 相同格式的傾印：每個鍵一行（值與行號），再接寫回的全文，控制字元以跳脫表示。
    pub(super) fn dump(cf: &ConfigFile) -> String {
        fn esc(s: &str) -> String {
            let mut o = String::new();
            for c in s.chars() {
                match c {
                    '\n' => o.push_str("\\n"),
                    '\r' => o.push_str("\\r"),
                    '\t' => o.push_str("\\t"),
                    '\\' => o.push_str("\\\\"),
                    c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                        o.push_str(&format!("\\x{:02x}", c as u32))
                    }
                    c => o.push(c),
                }
            }
            o
        }
        let mut out = format!("KEYS {}\n", cf.len());
        for (k, v) in cf.iter() {
            out.push_str(&format!(
                "K[{}] V[{}] L{}\n",
                esc(k),
                esc(v),
                cf.line_number(k).unwrap()
            ));
        }
        out.push_str("OUT[");
        out.push_str(&esc(&cf.to_text()));
        out.push_str("]\n");
        out
    }

    #[test]
    fn parses_basic_pairs_comments_and_whitespace() {
        let cf = ConfigFile::from_text(
            "atoms  = 25\nlength = 8.0  # nanometers\nname = Reece Surcher\n",
        );
        assert_eq!(cf.read::<i32>("atoms").unwrap(), 25);
        assert_eq!(cf.read_or("length", 10.0), 8.0);
        assert_eq!(cf.read::<String>("name").unwrap(), "Reece Surcher");
        assert!(cf.key_exists("atoms"));
        assert!(!cf.key_exists("nope"));
        assert_eq!(cf.read_or("nope", 7), 7);
        assert!(matches!(
            cf.read::<i32>("nope"),
            Err(ConfigError::KeyNotFound { .. })
        ));
        // 值之後的註解在寫回時消失（C++ 讀下一行判斷延續時就把註解截掉了，見 tests/fixtures/config/basic.out）
        assert_eq!(
            cf.to_text(),
            "atoms  = 25\nlength = 8.0  \nname = Reece Surcher\n"
        );
    }

    #[test]
    fn read_into_variants() {
        let cf = ConfigFile::from_text("a=1\nb=hello\n");
        let mut a = 99;
        assert!(cf.read_into(&mut a, "a"));
        assert_eq!(a, 1);
        let mut z = 42;
        assert!(!cf.read_into(&mut z, "z"));
        assert_eq!(z, 42);
        assert!(!cf.read_into_or(&mut z, "z", 5));
        assert_eq!(z, 5);
        let mut s = String::new();
        assert!(cf.read_into_or(&mut s, "b", "x".to_string()));
        assert_eq!(s, "hello");
    }

    #[test]
    fn multiline_values_stop_at_blank_key_or_comment() {
        let text = "a = first\n  second\n  third\n\nb = x\nc = y\n# note\n  z\nd = last";
        let cf = ConfigFile::from_text(text);
        assert_eq!(cf.read::<String>("a").unwrap(), "first\nsecond\nthird");
        assert_eq!(cf.read::<String>("b").unwrap(), "x");
        assert_eq!(cf.read::<String>("c").unwrap(), "y");
        assert_eq!(cf.read::<String>("d").unwrap(), "last");
    }

    #[test]
    fn duplicate_keys_keep_last_and_blank_whitespace_lines_double() {
        let cf = ConfigFile::from_text("k = 1\nk = 2\nm = 3\n   \nn = 4\n");
        assert_eq!(cf.read::<i32>("k").unwrap(), 2);
        // 只含空白的行被推入原始行清單兩次（tests/fixtures/config/dup_blank_ws.out）
        let text = cf.to_text();
        assert_eq!(text, "k = 1\nk = 2\nm = 3\n   \n   \nn = 4\n");
    }

    #[test]
    fn sentry_ends_parsing() {
        let mut cf = ConfigFile::with_syntax("=", "#", "END");
        cf.read_from_text("a = 1\nEND\nb = 2\n");
        assert!(cf.key_exists("a"));
        assert!(!cf.key_exists("b"));
        assert_eq!(cf.sentry(), "END");
        assert!(cf.to_text().ends_with("END\nEND\n"));
    }

    #[test]
    fn custom_delimiter_and_comment() {
        let mut cf = ConfigFile::with_syntax(":", ";", "");
        cf.read_from_text("x: 1 ; one\ny: a:b\n");
        assert_eq!(cf.read::<i32>("x").unwrap(), 1);
        assert_eq!(cf.read::<String>("y").unwrap(), "a:b");
        assert_eq!(cf.set_delimiter("="), ":");
        assert_eq!(cf.set_comment("#"), ";");
        assert_eq!(cf.delimiter(), "=");
        assert_eq!(cf.comment(), "#");
    }

    #[test]
    fn add_remove_and_write_back() {
        let mut cf = ConfigFile::from_text("a = 1\nb = 2\n");
        cf.add("a", 10);
        cf.add("c", "three");
        cf.add(" d ", true);
        cf.add("e", 0.9);
        cf.add("f", 5.0);
        assert_eq!(cf.read::<i32>("a").unwrap(), 10);
        assert_eq!(cf.read::<String>("c").unwrap(), "three");
        assert!(cf.read::<bool>("d").unwrap());
        cf.remove("b");
        assert!(!cf.key_exists("b"));
        cf.remove("nope");
        // a 改寫在原位；b 的那一行留空；c、d、e、f 接在後面（tests/fixtures/config_ops/add_existing_and_new.out）
        assert_eq!(
            cf.to_text(),
            "a = 10\n\nc = three\nd = true\ne = 0.9\nf = 5\n"
        );
        // 再 add 一次 b 會接在最後（line_numbers 已清掉）
        cf.add("b", 3);
        assert!(cf.to_text().ends_with("f = 5\nb = 3\n"));
    }

    #[test]
    fn typed_integer_reads_follow_istream() {
        assert_eq!(i32::from_config_str("42"), 42);
        assert_eq!(i32::from_config_str("  -17abc"), -17);
        assert_eq!(i32::from_config_str("+8"), 8);
        assert_eq!(i32::from_config_str("abc"), 0);
        assert_eq!(i32::from_config_str(""), 0);
        assert_eq!(i32::from_config_str("-"), 0);
        assert_eq!(i32::from_config_str("0x10"), 0);
        assert_eq!(i32::from_config_str("2147483648"), i32::MAX);
        assert_eq!(i32::from_config_str("-2147483649"), i32::MIN);
        assert_eq!(i32::from_config_str("99999999999999999999999999"), i32::MAX);
        assert_eq!(i16::from_config_str("40000"), i16::MAX);
        assert_eq!(i64::from_config_str("-9223372036854775809"), i64::MIN);
        assert_eq!(u32::from_config_str("80"), 80);
        assert_eq!(u32::from_config_str("-1"), u32::MAX);
        assert_eq!(u32::from_config_str("-5"), u32::MAX - 4);
        assert_eq!(u32::from_config_str("4294967296"), u32::MAX);
        assert_eq!(u32::from_config_str("-4294967296"), u32::MAX);
        assert_eq!(u16::from_config_str("70000"), u16::MAX);
        assert_eq!(u64::from_config_str("18446744073709551616"), u64::MAX);
        assert_eq!(u64::from_config_str("12 34"), 12);
    }

    #[test]
    fn typed_float_reads_follow_istream() {
        assert_eq!(f64::from_config_str("5.0"), 5.0);
        assert_eq!(f64::from_config_str(" -0.9x"), -0.9);
        assert_eq!(f64::from_config_str(".5"), 0.5);
        assert_eq!(f64::from_config_str("1e3"), 1000.0);
        assert_eq!(f64::from_config_str("1.5E-2"), 0.015);
        assert_eq!(f64::from_config_str("1.5.3"), 1.5);
        assert_eq!(f64::from_config_str("12abc"), 12.0);
        // strtod 沒吃完蒐集到的字串，整個視為失敗
        assert_eq!(f64::from_config_str("1e"), 0.0);
        assert_eq!(f64::from_config_str("1e+"), 0.0);
        assert_eq!(f64::from_config_str("."), 0.0);
        assert_eq!(f64::from_config_str("-"), 0.0);
        assert_eq!(f64::from_config_str("abc"), 0.0);
        assert_eq!(f64::from_config_str("inf"), 0.0);
        assert_eq!(f64::from_config_str("nan"), 0.0);
        assert_eq!(f64::from_config_str("0x1p3"), 0.0);
        assert_eq!(f64::from_config_str("1e999"), f64::MAX);
        assert_eq!(f64::from_config_str("-1e999"), -f64::MAX);
        assert_eq!(f64::from_config_str("000123"), 123.0);
        assert_eq!(f32::from_config_str("0.9"), 0.9f32);
        assert_eq!(f32::from_config_str("1e40"), f32::MAX);
    }

    #[test]
    fn typed_bool_reads() {
        for s in [
            "false", "FALSE", "False", "f", "F", "no", "No", "n", "N", "0", "none", "None",
        ] {
            assert!(!bool::from_config_str(s), "{s}");
        }
        for s in [
            "true", "T", "yes", "y", "1", "-1", "anything", "", "00", " 0",
        ] {
            assert!(bool::from_config_str(s), "{s:?}");
        }
    }

    #[test]
    fn typed_writes_follow_ostream() {
        assert_eq!(5.0f64.to_config_string(), "5");
        assert_eq!(0.9f64.to_config_string(), "0.9");
        assert_eq!(0.1f32.to_config_string(), "0.1");
        assert_eq!(100000.0f64.to_config_string(), "100000");
        assert_eq!(1234567.0f64.to_config_string(), "1.23457e+06");
        assert_eq!(0.0001f64.to_config_string(), "0.0001");
        assert_eq!(0.00001f64.to_config_string(), "1e-05");
        assert_eq!(123456.5f64.to_config_string(), "123456");
        assert_eq!(999999.5f64.to_config_string(), "1e+06");
        assert_eq!((-2.5f64).to_config_string(), "-2.5");
        assert_eq!(0.0f64.to_config_string(), "0");
        assert_eq!((-0.0f64).to_config_string(), "-0");
        assert_eq!(f64::INFINITY.to_config_string(), "inf");
        assert_eq!(f64::NAN.to_config_string(), "nan");
        assert_eq!(1e100f64.to_config_string(), "1e+100");
        assert_eq!((-7i32).to_config_string(), "-7");
        assert_eq!(u64::MAX.to_config_string(), "18446744073709551615");
        assert_eq!(true.to_config_string(), "true");
        assert_eq!(false.to_config_string(), "false");
        assert_eq!("text".to_config_string(), "text");
    }

    #[test]
    fn windows_text_mode_translation() {
        assert_eq!(text_mode_read("a\r\nb\r\n".to_string(), true), "a\nb\n");
        assert_eq!(
            text_mode_read("a\r\nb\r\n".to_string(), false),
            "a\r\nb\r\n"
        );
        assert_eq!(text_mode_write("a\nb\n".to_string(), true), "a\r\nb\r\n");
        assert_eq!(text_mode_write("a\nb\n".to_string(), false), "a\nb\n");
        // CRLF 檔在非 Windows 上：值被 trim 吃掉 \r，但原始行保留
        let cf = ConfigFile::from_text("a = 1\r\nb = 2\r\n");
        assert_eq!(cf.read::<i32>("b").unwrap(), 2);
        assert!(cf.to_text().starts_with("a = 1\r\nb = 2\r\n"));
    }

    #[test]
    fn file_roundtrip_and_missing_file() {
        let dir = std::env::temp_dir().join(format!("fs-utils-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("user.conf");
        let mut cf = ConfigFile::new();
        cf.add("fullscreen", true);
        cf.add("sound_volume", 100);
        cf.add("save_data_dir", "/tmp/x");
        cf.write_to_file(&path).unwrap();
        let back = ConfigFile::from_file(&path).unwrap();
        assert!(back.read::<bool>("fullscreen").unwrap());
        assert_eq!(back.read::<i32>("sound_volume").unwrap(), 100);
        assert_eq!(back.read::<String>("save_data_dir").unwrap(), "/tmp/x");
        // 最後一行是鍵，讀回再寫出不會多空行（tests/fixtures/config/userconf_roundtrip.out）
        assert_eq!(back.to_text(), cf.to_text());
        let missing = dir.join("none.conf");
        assert!(matches!(
            ConfigFile::from_file(&missing),
            Err(ConfigError::FileNotFound { .. })
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn display_matches_to_text() {
        let cf = ConfigFile::from_text("a=1");
        assert_eq!(cf.to_string(), cf.to_text());
        assert_eq!(cf.to_text(), "a=1\n");
    }

    /// `add`／`remove` 的操作序列：`tests/fixtures/config_ops/<名稱>.ops` 對 `<名稱>.in`（沒有就從空設定開始）操作，
    /// 結果與 C++ 傾印比對。每行 `操作<TAB>鍵[<TAB>值]`。
    #[test]
    fn add_and_remove_match_cpp_oracle() {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config_ops");
        let mut scripts: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "ops"))
            .collect();
        scripts.sort();
        for script in &scripts {
            let mut cf = match std::fs::read(script.with_extension("in")) {
                Ok(bytes) => ConfigFile::from_text(&String::from_utf8_lossy(&bytes)),
                Err(_) => ConfigFile::new(),
            };
            for line in std::fs::read_to_string(script)
                .unwrap()
                .lines()
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
            {
                let f: Vec<&str> = line.split('\t').collect();
                let (op, key, val) = (f[0], f[1], f.get(2).copied().unwrap_or(""));
                match op {
                    "add_s" => cf.add(key, val),
                    "add_i" => cf.add(key, val.parse::<i32>().unwrap()),
                    "add_u" => cf.add(key, val.parse::<u32>().unwrap()),
                    "add_b" => cf.add(key, val == "1"),
                    "add_d" => cf.add(key, val.parse::<f64>().unwrap()),
                    "add_f" => cf.add(key, val.parse::<f32>().unwrap()),
                    "remove" => cf.remove(key),
                    other => panic!("未知操作 {other}"),
                }
            }
            let expected = std::fs::read_to_string(script.with_extension("out")).unwrap();
            assert_eq!(dump(&cf), expected, "{}", script.display());
        }
        assert!(scripts.len() >= 9, "操作案例太少：{}", scripts.len());
    }

    /// 對 `rust/assets/ref/*.dat` 與 `rust/assets/lang/*.lng` 解析並傾印，與 C++ `ConfigFile` 的傾印雜湊比對。
    #[test]
    fn assets_match_cpp_oracle() {
        let list = include_str!("../../tests/fixtures/config_oracle_sha256.txt");
        let root = testdata::freesynd_data_dir();
        let mut n = 0;
        for line in list
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        {
            let (rel, sha) = line.split_once(' ').unwrap();
            let cf = ConfigFile::from_file(root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
            let got = testdata::sha256::sha256_hex(dump(&cf).as_bytes());
            assert_eq!(got, sha, "{rel} 的傾印雜湊與 C++ 不同");
            n += 1;
        }
        assert!(n >= 7, "assets 清單太短：{n}");
    }

    /// 邊界案例：輸入檔與 C++ 的傾印都在 `tests/fixtures/config/`。
    #[test]
    fn edge_cases_match_cpp_oracle() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config");
        let mut n = 0;
        let mut names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "in"))
            .collect();
        names.sort();
        for input in names {
            let expected = std::fs::read_to_string(input.with_extension("out")).unwrap();
            let bytes = std::fs::read(&input).unwrap();
            // 非預設語法放在同名的 .args：分隔符、註解符號、結尾標記，以 TAB 分隔
            let mut cf = match std::fs::read_to_string(input.with_extension("args")) {
                Ok(args) => {
                    let f: Vec<&str> = args.split('\t').collect();
                    ConfigFile::with_syntax(f[0], f[1], f[2])
                }
                Err(_) => ConfigFile::new(),
            };
            cf.read_from_text(&String::from_utf8_lossy(&bytes));
            assert_eq!(dump(&cf), expected, "{}", input.display());
            n += 1;
        }
        assert!(n >= 10, "邊界案例太少：{n}");
    }

    /// 型別轉換案例：`type<TAB>輸入<TAB>C++ 結果`，輸入與結果以反斜線跳脫。
    #[test]
    fn typed_conversions_match_cpp_oracle() {
        let cases = include_str!("../../tests/fixtures/config_typed_cases.txt");
        fn unesc(s: &str) -> String {
            let mut o = String::new();
            let mut it = s.chars();
            while let Some(c) = it.next() {
                if c != '\\' {
                    o.push(c);
                    continue;
                }
                match it.next() {
                    Some('n') => o.push('\n'),
                    Some('t') => o.push('\t'),
                    Some('r') => o.push('\r'),
                    Some('\\') => o.push('\\'),
                    Some('x') => {
                        let h: String = it.by_ref().take(2).collect();
                        o.push(u8::from_str_radix(&h, 16).unwrap() as char);
                    }
                    other => panic!("未知跳脫 {other:?}"),
                }
            }
            o
        }
        let mut n = 0;
        for line in cases
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let parts: Vec<&str> = line.split('\t').collect();
            let (ty, input, want) = (parts[0], unesc(parts[1]), parts[2]);
            let got = match ty {
                "i16" => i16::from_config_str(&input).to_config_string(),
                "i32" => i32::from_config_str(&input).to_config_string(),
                "i64" => i64::from_config_str(&input).to_config_string(),
                "u16" => u16::from_config_str(&input).to_config_string(),
                "u32" => u32::from_config_str(&input).to_config_string(),
                "u64" => u64::from_config_str(&input).to_config_string(),
                "f32" => f32::from_config_str(&input).to_config_string(),
                "f64" => f64::from_config_str(&input).to_config_string(),
                "bool" => bool::from_config_str(&input).to_config_string(),
                other => panic!("未知型別 {other}"),
            };
            assert_eq!(got, want, "{ty} 讀 {input:?}");
            n += 1;
        }
        assert!(n >= 100, "型別案例太少：{n}");
    }
}
