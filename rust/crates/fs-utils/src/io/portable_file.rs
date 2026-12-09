// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `utils/include/fs-utils/io/portablefile.h`。
//! 移植自 FreeSynd `utils/src/portablefile.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! 可攜的檔案讀寫，供存檔使用。預設為**大端序**（C++ 的 `big_endian_` 初值為 true），
//! 存檔格式 1.1 以後都是大端序；1.0 版用原生位元組序，載入時以 [`PortableFile::set_system_endian`] 切換。
//!
//! C++ 以 `std::fstream` 實作，讀到檔尾後串流進入失敗狀態，之後的讀取都回傳 0。Rust 版重現這個行為：
//!
//! - 讀取模式把整個檔案載入記憶體，自行維護 `eofbit`／`failbit`。
//! - 短讀（檔案剩餘位元組不足）時，已讀到的位元組補 0 到完整寬度再依位元組序解讀，之後 [`PortableFile::good`] 為 false。
//! - 寫入模式用 `BufWriter`，離開作用域時會盡力 flush；要檢查寫入結果請呼叫 [`PortableFile::flush`]。
//!
//! 字串以位元組處理（C++ 的 `std::string`），截斷可能落在多位元組字元中間，所以介面用 `&[u8]` 與 `Vec<u8>`，
//! 另提供 `_lossy` 版本回傳 `String`。
//!
//! 已知差異（登記在 known-differences）：
//!
//! - [`PortableFile::read_string`]（讀到 NUL 為止）的 C++ 註解寫「consumes a nul」，實際上只 `peek`
//!   而不消耗 NUL；Rust 版照搬實際行為。
//! - `seek` 到接近 `i64::MAX` 這類超過檔案系統上限的位置時，C++ 的 `lseek` 失敗，串流立刻進入失敗狀態；
//!   Rust 讀取模式在記憶體內移動，要到下一次讀取才失敗。超過檔尾但在檔案系統上限內的位置，兩者相同。
//! - 對照 C++ 的測試涵蓋 `tests/fixtures/portable_file/`：C++ 寫出的位元組、讀取腳本逐步的回傳值與串流狀態、
//!   寫入模式下的 seek。

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

fn system_big_endian() -> bool {
    cfg!(target_endian = "big")
}

enum Stream {
    /// 尚未開啟，或開啟失敗。
    Closed,
    Read(ReadStream),
    Write(WriteStream),
}

struct ReadStream {
    data: Vec<u8>,
    pos: usize,
    eof: bool,
    fail: bool,
}

struct WriteStream {
    w: BufWriter<File>,
    fail: bool,
}

impl ReadStream {
    fn good(&self) -> bool {
        !self.eof && !self.fail
    }

    /// 對應 `std::istream::read(buf, n)`：串流不是 good 時只設 failbit；
    /// 不足 n 個位元組時設 eofbit 與 failbit。回傳實際讀到的位元組數（gcount）。
    fn read(&mut self, buf: &mut [u8]) -> usize {
        if !self.good() {
            self.fail = true;
            return 0;
        }
        let avail = self.data.len().saturating_sub(self.pos);
        let n = buf.len().min(avail);
        if n > 0 {
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
        }
        if n < buf.len() {
            self.eof = true;
            self.fail = true;
        }
        n
    }

    /// 對應 `std::istream::peek()`：串流不是 good 時設 failbit 並回傳 None；讀到檔尾時設 eofbit。
    fn peek(&mut self) -> Option<u8> {
        if !self.good() {
            self.fail = true;
            return None;
        }
        match self.data.get(self.pos) {
            Some(&b) => Some(b),
            None => {
                self.eof = true;
                None
            }
        }
    }

    /// 對應 `std::istream::get(buf, n, '\0')`，最多讀 `n - 1` 個字元，遇到 NUL 不消耗。
    /// 回傳讀到的位元組並附加到 `out`。一個字元都沒讀到時設 failbit，讀到檔尾時設 eofbit。
    fn get_until_nul(&mut self, n: usize, out: &mut Vec<u8>) {
        if !self.good() {
            self.fail = true;
            return;
        }
        let mut count = 0;
        while count + 1 < n {
            match self.data.get(self.pos) {
                None => {
                    self.eof = true;
                    break;
                }
                Some(0) => break,
                Some(&b) => {
                    out.push(b);
                    self.pos += 1;
                    count += 1;
                }
            }
        }
        if count == 0 {
            self.fail = true;
        }
    }

    /// 對應 `seekg`：先清 eofbit；failbit 已設定時什麼也不做；位置為負數或失敗時設 failbit。
    fn seek(&mut self, from: SeekFrom) {
        self.eof = false;
        if self.fail {
            return;
        }
        let base: i128 = match from {
            SeekFrom::Start(p) => i128::from(p),
            SeekFrom::Current(d) => self.pos as i128 + i128::from(d),
            SeekFrom::End(d) => self.data.len() as i128 + i128::from(d),
        };
        if base < 0 {
            self.fail = true;
        } else {
            // 與 filebuf 相同，可以定位到檔尾之後；之後讀取會碰到 EOF
            self.pos = usize::try_from(base).unwrap_or(usize::MAX);
        }
    }
}

impl WriteStream {
    fn write(&mut self, bytes: &[u8]) {
        if self.fail {
            return;
        }
        if self.w.write_all(bytes).is_err() {
            self.fail = true;
        }
    }

    fn seek(&mut self, from: SeekFrom) {
        if self.fail {
            return;
        }
        if self.w.seek(from).is_err() {
            self.fail = true;
        }
    }
}

/// 可攜的檔案讀寫。見模組說明。
pub struct PortableFile {
    stream: Stream,
    big_endian: bool,
}

impl Default for PortableFile {
    fn default() -> Self {
        PortableFile::new()
    }
}

impl PortableFile {
    pub fn new() -> Self {
        PortableFile {
            stream: Stream::Closed,
            big_endian: true,
        }
    }

    /// 開啟檔案讀取。失敗時 [`PortableFile::good`] 為 false，同時回傳錯誤。
    pub fn open_to_read(&mut self, path: impl AsRef<Path>) -> std::io::Result<()> {
        match std::fs::read(path) {
            Ok(data) => {
                self.stream = Stream::Read(ReadStream {
                    data,
                    pos: 0,
                    eof: false,
                    fail: false,
                });
                Ok(())
            }
            Err(e) => {
                self.stream = Stream::Closed;
                Err(e)
            }
        }
    }

    /// 開啟檔案寫入（建立或清空）。C++ 的 `ios::out` 在沒有 `app` 或 `in` 時就會截斷檔案，
    /// 所以與 [`PortableFile::open_to_overwrite`] 行為相同。
    pub fn open_to_write(&mut self, path: impl AsRef<Path>) -> std::io::Result<()> {
        self.open_write(path)
    }

    /// 開啟檔案寫入並截斷。
    pub fn open_to_overwrite(&mut self, path: impl AsRef<Path>) -> std::io::Result<()> {
        self.open_write(path)
    }

    fn open_write(&mut self, path: impl AsRef<Path>) -> std::io::Result<()> {
        match File::create(path) {
            Ok(f) => {
                self.stream = Stream::Write(WriteStream {
                    w: BufWriter::new(f),
                    fail: false,
                });
                Ok(())
            }
            Err(e) => {
                self.stream = Stream::Closed;
                Err(e)
            }
        }
    }

    /// 以記憶體內容當作讀取來源（Rust 版新增，方便測試與嵌入資料）。
    pub fn from_bytes(data: Vec<u8>) -> Self {
        let mut f = PortableFile::new();
        f.stream = Stream::Read(ReadStream {
            data,
            pos: 0,
            eof: false,
            fail: false,
        });
        f
    }

    /// 對應 C++ 的 `operator bool`（`f_.good()`）：已開啟，且沒有碰到檔尾或失敗。
    pub fn good(&self) -> bool {
        match &self.stream {
            Stream::Closed => false,
            Stream::Read(r) => r.good(),
            Stream::Write(w) => !w.fail,
        }
    }

    /// 是否為大端序，預設 true。
    pub fn big_endian(&self) -> bool {
        self.big_endian
    }

    /// 設定位元組序；false 為小端序。
    pub fn set_big_endian(&mut self, value: bool) {
        self.big_endian = value;
    }

    /// 改用本機的位元組序。
    pub fn set_system_endian(&mut self) {
        self.big_endian = system_big_endian();
    }

    /// 把寫入緩衝送進檔案。讀取模式什麼也不做。
    pub fn flush(&mut self) -> std::io::Result<()> {
        match &mut self.stream {
            Stream::Write(w) => w.w.flush(),
            _ => Ok(()),
        }
    }

    fn seek_from(&mut self, from: SeekFrom) {
        match &mut self.stream {
            Stream::Read(r) => r.seek(from),
            Stream::Write(w) => w.seek(from),
            Stream::Closed => {}
        }
    }

    /// 往前跳過 `bytes_forward` 個位元組（可為負）。
    pub fn skip(&mut self, bytes_forward: i64) {
        self.seek_from(SeekFrom::Current(bytes_forward));
    }

    /// 移到從檔頭算起的位置。
    pub fn seek(&mut self, byte_position: i64) {
        match u64::try_from(byte_position) {
            Ok(p) => self.seek_from(SeekFrom::Start(p)),
            Err(_) => self.fail_seek(),
        }
    }

    /// 往回退 `bytes_backward` 個位元組。
    pub fn rewind(&mut self, bytes_backward: i64) {
        self.seek_from(SeekFrom::Current(bytes_backward.wrapping_neg()));
    }

    /// 負的絕對位置：串流進入失敗狀態。
    fn fail_seek(&mut self) {
        match &mut self.stream {
            Stream::Read(r) => {
                r.eof = false;
                r.fail = true;
            }
            Stream::Write(w) => w.fail = true,
            Stream::Closed => {}
        }
    }

    /// 目前位置；串流失敗或未開啟時回傳 -1（同 `tellg`）。
    pub fn offset(&mut self) -> i64 {
        match &mut self.stream {
            Stream::Read(r) => {
                // tellg 的 sentry 在串流不是 good 時會設 failbit 並回傳 -1
                if r.good() {
                    r.pos as i64
                } else {
                    r.fail = true;
                    -1
                }
            }
            Stream::Write(w) => {
                if w.fail {
                    -1
                } else {
                    w.w.stream_position().map_or(-1, |p| p as i64)
                }
            }
            Stream::Closed => -1,
        }
    }

    // ---- 寫入 ----

    fn write_raw(&mut self, bytes: &[u8]) {
        if let Stream::Write(w) = &mut self.stream {
            w.write(bytes);
        } else if let Stream::Read(r) = &mut self.stream {
            // 在只讀的串流上寫入：C++ 會讓串流進入失敗狀態
            r.fail = true;
        }
    }

    pub fn write64(&mut self, value: u64) {
        let b = if self.big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        };
        self.write_raw(&b);
    }

    pub fn write32(&mut self, value: u32) {
        let b = if self.big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        };
        self.write_raw(&b);
    }

    pub fn write16(&mut self, value: u16) {
        let b = if self.big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        };
        self.write_raw(&b);
    }

    pub fn write8(&mut self, value: u8) {
        self.write_raw(&[value]);
    }

    pub fn write8b(&mut self, value: bool) {
        self.write_raw(&[u8::from(value)]);
    }

    pub fn write_float(&mut self, value: f32) {
        self.write32(value.to_bits());
    }

    pub fn write_double(&mut self, value: f64) {
        self.write64(value.to_bits());
    }

    /// 寫入固定長度的字串；比 `length` 短時以 NUL 補齊，比 `length` 長時截斷。
    pub fn write_string(&mut self, value: impl AsRef<[u8]>, length: usize) {
        let value = value.as_ref();
        if length > value.len() {
            self.write_raw(value);
            self.write_zeros(length - value.len());
        } else {
            self.write_raw(&value[..length]);
        }
    }

    /// 寫入不定長度的字串，可選擇附加結尾的 NUL。
    pub fn write_variable_string(&mut self, value: impl AsRef<[u8]>, nul_terminate: bool) {
        self.write_raw(value.as_ref());
        if nul_terminate {
            self.write_raw(&[0]);
        }
    }

    pub fn write_zeros(&mut self, length: usize) {
        const ZEROS: [u8; 256] = [0; 256];
        let mut left = length;
        while left > 0 {
            let n = left.min(ZEROS.len());
            self.write_raw(&ZEROS[..n]);
            left -= n;
        }
    }

    // ---- 讀取 ----

    /// 讀至多 `buf.len()` 個位元組，回傳實際讀到的數量。
    fn read_raw(&mut self, buf: &mut [u8]) -> usize {
        match &mut self.stream {
            Stream::Read(r) => r.read(buf),
            // 在只寫的串流上讀取：C++ 會讓串流進入失敗狀態
            Stream::Write(w) => {
                w.fail = true;
                0
            }
            Stream::Closed => 0,
        }
    }

    pub fn read64(&mut self) -> u64 {
        let mut buf = [0u8; 8];
        self.read_raw(&mut buf);
        if self.big_endian {
            u64::from_be_bytes(buf)
        } else {
            u64::from_le_bytes(buf)
        }
    }

    pub fn read32(&mut self) -> u32 {
        let mut buf = [0u8; 4];
        self.read_raw(&mut buf);
        if self.big_endian {
            u32::from_be_bytes(buf)
        } else {
            u32::from_le_bytes(buf)
        }
    }

    /// 讀 32 位元有號整數。C++ 以較繁瑣的方式把無號值轉成有號，結果與 `value as i32` 相同。
    pub fn reads32(&mut self) -> i32 {
        let value = self.read32();
        if value <= i32::MAX as u32 {
            value as i32
        } else if value >= i32::MIN as u32 {
            -((!value) as i32) - 1
        } else {
            i32::MIN
        }
    }

    pub fn read16(&mut self) -> u16 {
        let mut buf = [0u8; 2];
        self.read_raw(&mut buf);
        if self.big_endian {
            u16::from_be_bytes(buf)
        } else {
            u16::from_le_bytes(buf)
        }
    }

    pub fn read8(&mut self) -> u8 {
        let mut buf = [0u8; 1];
        self.read_raw(&mut buf);
        buf[0]
    }

    pub fn read8b(&mut self) -> bool {
        self.read8() != 0
    }

    pub fn read_float(&mut self) -> f32 {
        f32::from_bits(self.read32())
    }

    pub fn read_double(&mut self) -> f64 {
        f64::from_bits(self.read64())
    }

    /// 讀到 NUL 為止的字串。見模組說明：NUL 不會被消耗，且一個字元都讀不到時串流進入失敗狀態。
    pub fn read_string(&mut self) -> Vec<u8> {
        let mut value = Vec::new();
        while self.good() {
            let Stream::Read(r) = &mut self.stream else {
                break;
            };
            r.get_until_nul(256, &mut value);
            if r.peek() == Some(0) {
                break;
            }
        }
        value
    }

    /// 精確讀 `length` 個位元組。`strip_nul` 為 true 時去掉尾端的 NUL；
    /// 全由 NUL 組成的字串不會被去掉（C++ 的 `find_last_not_of` 找不到時不裁切）。
    pub fn read_string_n(&mut self, length: i32, strip_nul: bool) -> Vec<u8> {
        let mut value = Vec::new();
        let mut length = length;
        if length < 0 && self.good() {
            // C++ 把負的長度原樣傳給 istream::read，實際讀到 0 個位元組不等於 length，eofbit 與 failbit 都會設起來；
            // 迴圈裡的 `length -= n` 之後歸零，所以只發生一次（tests/fixtures/portable_file/strings_neg_len.out）
            if let Stream::Read(r) = &mut self.stream {
                r.eof = true;
                r.fail = true;
            }
            length = 0;
        }
        while self.good() && length > 0 {
            let n = length.min(256) as usize;
            let mut buf = [0u8; 256];
            let got = self.read_raw(&mut buf[..n]);
            length -= n as i32;
            value.extend_from_slice(&buf[..got]);
            if !self.good_for_chunk() {
                break;
            }
        }

        if strip_nul && let Some(last) = value.iter().rposition(|&b| b != 0) {
            value.truncate(last + 1);
        }
        value
    }

    /// C++ 迴圈裡的 `f_.fail()`：eofbit 單獨設定不算失敗，但短讀會同時設兩者。
    fn good_for_chunk(&self) -> bool {
        match &self.stream {
            Stream::Read(r) => !r.fail,
            _ => false,
        }
    }

    /// [`PortableFile::read_string`] 的 `String` 版本，非 UTF-8 的位元組以 U+FFFD 取代。
    pub fn read_string_lossy(&mut self) -> String {
        String::from_utf8_lossy(&self.read_string()).into_owned()
    }

    /// [`PortableFile::read_string_n`] 的 `String` 版本，非 UTF-8 的位元組以 U+FFFD 取代。
    pub fn read_string_n_lossy(&mut self, length: i32, strip_nul: bool) -> String {
        String::from_utf8_lossy(&self.read_string_n(length, strip_nul)).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fs-utils-portable-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn default_is_big_endian() {
        let mut f = PortableFile::new();
        assert!(f.big_endian());
        assert!(!f.good());
        assert_eq!(f.offset(), -1);
        f.set_big_endian(false);
        assert!(!f.big_endian());
        f.set_system_endian();
        assert_eq!(f.big_endian(), cfg!(target_endian = "big"));
    }

    #[test]
    fn write_and_read_byte_layout() {
        let path = temp_path("layout.bin");
        let mut w = PortableFile::new();
        w.open_to_write(&path).unwrap();
        assert!(w.good());
        w.write8(0xAB);
        w.write16(0x0102);
        w.write32(0x0304_0506);
        w.write64(0x0708_090A_0B0C_0D0E);
        w.write8b(true);
        w.write8b(false);
        w.set_big_endian(false);
        w.write16(0x0102);
        w.write32(0x0304_0506);
        w.write64(0x0708_090A_0B0C_0D0E);
        w.flush().unwrap();
        drop(w);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(
            bytes,
            [
                0xAB, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D,
                0x0E, 1, 0, // 小端序
                0x02, 0x01, 0x06, 0x05, 0x04, 0x03, 0x0E, 0x0D, 0x0C, 0x0B, 0x0A, 0x09, 0x08, 0x07,
            ]
        );

        let mut r = PortableFile::new();
        r.open_to_read(&path).unwrap();
        assert_eq!(r.read8(), 0xAB);
        assert_eq!(r.read16(), 0x0102);
        assert_eq!(r.read32(), 0x0304_0506);
        assert_eq!(r.read64(), 0x0708_090A_0B0C_0D0E);
        assert!(r.read8b());
        assert!(!r.read8b());
        r.set_big_endian(false);
        assert_eq!(r.read16(), 0x0102);
        assert_eq!(r.read32(), 0x0304_0506);
        assert_eq!(r.read64(), 0x0708_090A_0B0C_0D0E);
        assert!(r.good());
        assert_eq!(r.offset(), bytes.len() as i64);
        // 已經讀到剛好檔尾，下一次讀取才失敗
        assert_eq!(r.read8(), 0);
        assert!(!r.good());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn floats_and_signed_roundtrip() {
        let path = temp_path("floats.bin");
        let mut w = PortableFile::new();
        w.open_to_overwrite(&path).unwrap();
        w.write_float(1.5);
        w.write_double(-2.25);
        w.write_float(f32::NAN);
        w.write32(0xFFFF_FFFF);
        w.write32(0x8000_0000);
        w.write32(0x7FFF_FFFF);
        w.write32(5);
        drop(w);
        let mut r = PortableFile::new();
        r.open_to_read(&path).unwrap();
        assert_eq!(r.read_float(), 1.5);
        assert_eq!(r.read_double(), -2.25);
        assert!(r.read_float().is_nan());
        assert_eq!(r.reads32(), -1);
        assert_eq!(r.reads32(), i32::MIN);
        assert_eq!(r.reads32(), i32::MAX);
        assert_eq!(r.reads32(), 5);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn short_read_zero_pads_and_fails() {
        // 剩 2 個位元組讀 32 位元：補 0 到完整寬度再依位元組序解讀
        let mut r = PortableFile::from_bytes(vec![0x12, 0x34]);
        assert_eq!(r.read32(), 0x1234_0000);
        assert!(!r.good());
        assert_eq!(r.read32(), 0);
        assert_eq!(r.read8(), 0);
        let mut r = PortableFile::from_bytes(vec![0x12, 0x34]);
        r.set_big_endian(false);
        assert_eq!(r.read32(), 0x0000_3412);
        let mut r = PortableFile::from_bytes(vec![0x12]);
        assert_eq!(r.read16(), 0x1200);
        let mut r = PortableFile::from_bytes(vec![]);
        assert_eq!(r.read64(), 0);
        assert!(!r.good());
    }

    #[test]
    fn fixed_length_strings() {
        let path = temp_path("strings.bin");
        let mut w = PortableFile::new();
        w.open_to_write(&path).unwrap();
        w.write_string("abc", 6); // 補 NUL
        w.write_string("abcdefgh", 4); // 截斷
        w.write_string("", 3); // 全 NUL
        w.write_variable_string("xy", true);
        w.write_variable_string("z", false);
        w.write_zeros(3);
        drop(w);
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"abc\0\0\0abcd\0\0\0xy\0z\0\0\0".to_vec()
        );

        let mut r = PortableFile::new();
        r.open_to_read(&path).unwrap();
        assert_eq!(r.read_string_n(6, true), b"abc");
        assert_eq!(r.read_string_n(4, true), b"abcd");
        // 全 NUL 的字串不會被裁切（C++ 的 find_last_not_of 回傳 npos）
        assert_eq!(r.read_string_n(3, true), b"\0\0\0");
        assert_eq!(r.read_string_n(3, false), b"xy\0");
        assert!(r.good());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn read_string_n_handles_short_and_long_reads() {
        // 長度超過 256 要分段讀
        let data: Vec<u8> = (0..600u32).map(|i| (i % 250 + 1) as u8).collect();
        let mut r = PortableFile::from_bytes(data.clone());
        assert_eq!(r.read_string_n(600, false), data);
        assert!(r.good());
        // 檔案比要求的短：回傳讀到的部分，串流失敗
        let mut r = PortableFile::from_bytes(b"abc".to_vec());
        assert_eq!(r.read_string_n(10, false), b"abc");
        assert!(!r.good());
        // 長度 0 不讀；負數同樣不讀，但串流進入失敗狀態（C++ 把負數傳給 istream::read，見 strings_neg_len.out）
        let mut r = PortableFile::from_bytes(b"abc".to_vec());
        assert_eq!(r.read_string_n(0, true), b"");
        assert!(r.good());
        assert_eq!(r.read_string_n(-5, true), b"");
        assert!(!r.good());
        let mut r = PortableFile::from_bytes(b"abc".to_vec());
        assert_eq!(r.read_string_n(3, true), b"abc");
        assert_eq!(r.read_string_n(2, true), b"");
        assert_eq!(r.read_string_n_lossy(1, true), "");
    }

    #[test]
    fn read_string_stops_at_nul_without_consuming_it() {
        let mut r = PortableFile::from_bytes(b"hello\0world\0".to_vec());
        assert_eq!(r.read_string(), b"hello");
        assert!(r.good());
        // NUL 沒被消耗：下一個 get 一個字元都讀不到，串流失敗，回傳空字串
        assert_eq!(r.offset(), 5);
        assert_eq!(r.read_string(), b"");
        assert!(!r.good());
        assert_eq!(r.offset(), -1);
        // 沒有 NUL 的資料讀到檔尾
        let mut r = PortableFile::from_bytes(b"tail".to_vec());
        assert_eq!(r.read_string_lossy(), "tail");
        assert!(!r.good());
        // 超過 255 位元組要分段
        let long = vec![b'q'; 700];
        let mut r = PortableFile::from_bytes(long.clone());
        assert_eq!(r.read_string(), long);
        // 一開始就是 NUL
        let mut r = PortableFile::from_bytes(b"\0abc".to_vec());
        assert_eq!(r.read_string(), b"");
        assert!(!r.good());
    }

    #[test]
    fn seek_skip_rewind_offset() {
        let mut r = PortableFile::from_bytes((0u8..20).collect());
        assert_eq!(r.offset(), 0);
        r.skip(5);
        assert_eq!(r.read8(), 5);
        assert_eq!(r.offset(), 6);
        r.rewind(4);
        assert_eq!(r.read8(), 2);
        r.seek(15);
        assert_eq!(r.read8(), 15);
        r.seek(0);
        assert_eq!(r.read8(), 0);
        // 超過檔尾後讀取失敗；失敗後 seek 不會恢復（failbit 仍在）
        r.seek(100);
        assert_eq!(r.read8(), 0);
        assert!(!r.good());
        r.seek(0);
        assert!(!r.good());
        assert_eq!(r.read8(), 0);
        // 只有 eofbit（沒有 failbit）時 seek 會清掉 eofbit：這裡以剛好讀到檔尾再 peek 的路徑製造
        let mut r = PortableFile::from_bytes(b"ab\0".to_vec());
        let _ = r.read_string();
        assert!(r.good());
        r.seek(0);
        assert_eq!(r.read8(), b'a');
        // 負的位置使串流失敗
        r.seek(-1);
        assert!(!r.good());
    }

    #[test]
    fn write_mode_seek_overwrites_in_place() {
        let path = temp_path("seek-write.bin");
        let mut w = PortableFile::new();
        w.open_to_write(&path).unwrap();
        w.write32(0);
        w.write32(0xDEAD_BEEF);
        assert_eq!(w.offset(), 8);
        w.seek(0);
        w.write32(0x1111_1111);
        assert_eq!(w.offset(), 4);
        w.skip(4);
        w.flush().unwrap();
        drop(w);
        assert_eq!(
            std::fs::read(&path).unwrap(),
            [0x11, 0x11, 0x11, 0x11, 0xDE, 0xAD, 0xBE, 0xEF]
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn open_failures_leave_stream_bad() {
        let mut f = PortableFile::new();
        let missing = temp_path("no-such-dir").join("nope.bin");
        assert!(f.open_to_read(&missing).is_err());
        assert!(!f.good());
        assert!(f.open_to_write(&missing).is_err());
        assert!(!f.good());
        // 沒開啟時讀取回傳 0、寫入不出錯
        assert_eq!(f.read32(), 0);
        f.write32(1);
    }

    #[test]
    fn writing_to_reader_fails_the_stream() {
        let mut r = PortableFile::from_bytes(vec![1, 2, 3]);
        r.write8(9);
        assert!(!r.good());
    }

    /// 存檔格式 1.1 的片段：版本號兩個位元組、31 位元組的存檔名稱，接著大端序整數。
    #[test]
    fn save_header_sketch_roundtrip() {
        let path = temp_path("save.fsg");
        let mut w = PortableFile::new();
        w.open_to_overwrite(&path).unwrap();
        w.write8(1);
        w.write8(1);
        w.write_string("slot name", 31);
        w.write32(100_000_000);
        drop(w);
        let mut r = PortableFile::new();
        r.open_to_read(&path).unwrap();
        assert_eq!(r.read8(), 1);
        assert_eq!(r.read8(), 1);
        assert_eq!(r.read_string_n_lossy(31, true), "slot name");
        assert_eq!(r.reads32(), 100_000_000);
        let _ = std::fs::remove_file(&path);
    }

    // ---- 與 C++ oracle 對拍（fixtures 由 tests/fixtures/portable_file 提供）----

    fn fixture_dir() -> PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/portable_file")
    }

    fn esc(bytes: &[u8]) -> String {
        let mut o = String::new();
        for &c in bytes {
            match c {
                b'\n' => o.push_str("\\n"),
                b'\r' => o.push_str("\\r"),
                b'\t' => o.push_str("\\t"),
                b'\\' => o.push_str("\\\\"),
                c if !(0x20..0x7f).contains(&c) => o.push_str(&format!("\\x{c:02x}")),
                c => o.push(c as char),
            }
        }
        o
    }

    /// 與 oracle 的 `show` 相同：長字串只印頭 16 個與尾 8 個位元組。
    fn show(bytes: &[u8]) -> String {
        if bytes.len() <= 32 {
            esc(bytes)
        } else {
            format!("{}...{}", esc(&bytes[..16]), esc(&bytes[bytes.len() - 8..]))
        }
    }

    /// 執行 oracle 的讀取腳本，輸出格式與 `tests/fixtures/portable_file/*.out` 相同。
    fn run_script(data: &[u8], script: &str) -> String {
        let mut f = PortableFile::from_bytes(data.to_vec());
        let mut out = format!("open good={}\n", u8::from(f.good()));
        for line in script
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let mut parts = line.split(' ');
            let op = parts.next().unwrap();
            let arg = |p: Option<&str>| -> i64 { p.unwrap().parse().unwrap() };
            let res = match op {
                "r8" => f.read8().to_string(),
                "r16" => f.read16().to_string(),
                "r32" => f.read32().to_string(),
                "r64" => f.read64().to_string(),
                "reads32" => f.reads32().to_string(),
                "r8b" => f.read8b().to_string(),
                "rf" => format!("{:08x}", f.read_float().to_bits()),
                "rd" => format!("{:016x}", f.read_double().to_bits()),
                "rstr" => {
                    let s = f.read_string();
                    format!("{}:{}", s.len(), show(&s))
                }
                "rstrn" => {
                    let n = arg(parts.next()) as i32;
                    let strip = arg(parts.next()) != 0;
                    let s = f.read_string_n(n, strip);
                    format!("{}:{}", s.len(), show(&s))
                }
                "be" => {
                    f.set_big_endian(true);
                    String::new()
                }
                "le" => {
                    f.set_big_endian(false);
                    String::new()
                }
                "sys" => {
                    f.set_system_endian();
                    String::new()
                }
                "seek" => {
                    f.seek(arg(parts.next()));
                    String::new()
                }
                "skip" => {
                    f.skip(arg(parts.next()));
                    String::new()
                }
                "rewind" => {
                    f.rewind(arg(parts.next()));
                    String::new()
                }
                "tell" => f.offset().to_string(),
                "reopen" => {
                    f = PortableFile::from_bytes(data.to_vec());
                    String::new()
                }
                other => panic!("未知操作 {other}"),
            };
            out.push_str(&format!("{line} => {res} good={}\n", u8::from(f.good())));
        }
        out
    }

    /// 與 C++ `oracle_pf write` 寫同一串資料。
    fn write_reference(f: &mut PortableFile) {
        f.write8(0xAB);
        f.write16(0x0102);
        f.write32(0x0304_0506);
        f.write64(0x0708_090A_0B0C_0D0E);
        f.write8b(true);
        f.write8b(false);
        f.write_float(1.5);
        f.write_double(-2.25);
        f.write_float(f32::NAN);
        f.write32(0xFFFF_FFFF);
        f.write32(0x8000_0000);
        f.write32(0x7FFF_FFFF);
        f.write_string("abc", 6);
        f.write_string("abcdefgh", 4);
        f.write_string("", 3);
        f.write_variable_string("xy", true);
        f.write_variable_string("z", false);
        f.write_zeros(3);
        f.write_string("slot name", 31);
        f.write32(100_000_000);
        f.set_big_endian(false);
        f.write16(0x0102);
        f.write32(0x0304_0506);
        f.write64(0x0708_090A_0B0C_0D0E);
        f.write_float(-0.5);
        f.write_double(1e-300);
        f.write_string("le", 4);
        f.set_system_endian();
        f.write32(0xCAFE_BABE);
        f.set_big_endian(true);
        f.write_variable_string("L".repeat(600), true);
        f.write_zeros(300);
        f.write16(0xBEEF);
    }

    #[test]
    fn writer_is_byte_identical_to_cpp() {
        let path = temp_path("ref.bin");
        let mut f = PortableFile::new();
        f.open_to_write(&path).unwrap();
        write_reference(&mut f);
        assert!(f.good());
        f.flush().unwrap();
        drop(f);
        let expected = std::fs::read(fixture_dir().join("ref.bin")).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), expected);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn read_scripts_match_cpp_oracle() {
        let dir = fixture_dir();
        let data = std::fs::read(dir.join("ref.bin")).unwrap();
        let mut scripts: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "script"))
            .collect();
        scripts.sort();
        assert!(scripts.len() >= 10, "讀取腳本太少：{}", scripts.len());
        for script in &scripts {
            let got = run_script(&data, &std::fs::read_to_string(script).unwrap());
            let expected = std::fs::read_to_string(script.with_extension("out")).unwrap();
            assert_eq!(got, expected, "{}", script.display());
        }
    }

    #[test]
    fn write_mode_seek_matches_cpp_oracle() {
        let path = temp_path("write2.bin");
        {
            let mut pre = PortableFile::new();
            pre.open_to_write(&path).unwrap();
            for _ in 0..40 {
                pre.write8(0xEE);
            }
            pre.flush().unwrap();
        }
        let mut out = String::new();
        let mut w = PortableFile::new();
        w.open_to_write(&path).unwrap();
        let g = |w: &PortableFile| u8::from(w.good());
        out.push_str(&format!("open good={}\n", g(&w)));
        for i in 0..20u8 {
            w.write8(i);
        }
        out.push_str(&format!("off={} good={}\n", w.offset(), g(&w)));
        w.seek(4);
        out.push_str(&format!("seek4 off={} good={}\n", w.offset(), g(&w)));
        w.write16(0xAABB);
        out.push_str(&format!("w16 off={}\n", w.offset()));
        w.skip(2);
        w.write8(0x77);
        out.push_str(&format!("skip2+w8 off={}\n", w.offset()));
        w.rewind(3);
        w.write8(0x55);
        out.push_str(&format!("rewind3+w8 off={}\n", w.offset()));
        w.seek(30);
        w.write8(0x99);
        out.push_str(&format!("seek30+w8 off={} good={}\n", w.offset(), g(&w)));
        w.seek(-1);
        out.push_str(&format!("seek-1 off={} good={}\n", w.offset(), g(&w)));
        w.write8(0x11);
        out.push_str(&format!("after fail good={}\n", g(&w)));
        let _ = w.flush();
        drop(w);
        assert_eq!(
            out,
            std::fs::read_to_string(fixture_dir().join("write2.expected")).unwrap()
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            std::fs::read(fixture_dir().join("write2.bin")).unwrap()
        );
        let _ = std::fs::remove_file(&path);
    }
}
