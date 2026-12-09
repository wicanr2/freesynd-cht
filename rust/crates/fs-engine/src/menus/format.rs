// SPDX-License-Identifier: GPL-3.0-or-later
//! printf 樣式的格式化，給 `MenuText::set_text_formated` 用。
//!
//! C++ `MenuText::setTextFormated` 以 `vsprintf` 套用語言檔裡的格式字串（例如 `DEBRIEF_TIME_FORMAT`、
//! `SELECT_SUBTITLE`）。語言檔與遊戲程式用到的轉換有 `%d`、`%i`、`%s`、`%02d`、`%%`，這裡支援
//! 旗標 `-`、`0`、`+`、空白，寬度、精度，以及 `d`、`i`、`u`、`x`、`X`、`c`、`s`。
//!
//! 與 C++ 的差異：引數不足時缺的轉換輸出空字串（C 是未定義行為）；結果不受 C++ 200 位元組暫存區限制
//! （C++ 超過時越界寫入）。

/// 一個格式化引數。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatArg<'a> {
    Int(i64),
    Str(&'a str),
}

impl From<i32> for FormatArg<'_> {
    fn from(v: i32) -> Self {
        FormatArg::Int(v as i64)
    }
}

impl From<i64> for FormatArg<'_> {
    fn from(v: i64) -> Self {
        FormatArg::Int(v)
    }
}

impl From<u32> for FormatArg<'_> {
    fn from(v: u32) -> Self {
        FormatArg::Int(v as i64)
    }
}

impl<'a> From<&'a str> for FormatArg<'a> {
    fn from(v: &'a str) -> Self {
        FormatArg::Str(v)
    }
}

impl<'a> From<&'a String> for FormatArg<'a> {
    fn from(v: &'a String) -> Self {
        FormatArg::Str(v.as_str())
    }
}

/// 以 C 的 printf 規則格式化。
pub fn c_format(fmt: &str, args: &[FormatArg]) -> String {
    let mut out = String::new();
    let mut args = args.iter();
    let mut chars = fmt.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        // 旗標
        let (mut left, mut zero, mut plus, mut space) = (false, false, false, false);
        while let Some(&f) = chars.peek() {
            match f {
                '-' => left = true,
                '0' => zero = true,
                '+' => plus = true,
                ' ' => space = true,
                '#' => {}
                _ => break,
            }
            chars.next();
        }
        // 寬度
        let mut width = 0usize;
        while let Some(&d) = chars.peek() {
            if let Some(v) = d.to_digit(10) {
                width = width * 10 + v as usize;
                chars.next();
            } else {
                break;
            }
        }
        // 精度
        let mut precision: Option<usize> = None;
        if chars.peek() == Some(&'.') {
            chars.next();
            let mut p = 0usize;
            while let Some(&d) = chars.peek() {
                if let Some(v) = d.to_digit(10) {
                    p = p * 10 + v as usize;
                    chars.next();
                } else {
                    break;
                }
            }
            precision = Some(p);
        }
        // 長度修飾（h、l、ll、z）不影響結果
        while matches!(chars.peek(), Some('h' | 'l' | 'z' | 'j' | 't')) {
            chars.next();
        }
        let Some(conv) = chars.next() else {
            out.push('%');
            break;
        };
        let body: String = match conv {
            '%' => {
                out.push('%');
                continue;
            }
            'd' | 'i' | 'u' | 'x' | 'X' => {
                let v = match args.next() {
                    Some(FormatArg::Int(v)) => *v,
                    Some(FormatArg::Str(_)) | None => {
                        continue;
                    }
                };
                let (neg, digits) = match conv {
                    'u' => (false, (v as u32).to_string()),
                    'x' => (false, format!("{:x}", v as u32)),
                    'X' => (false, format!("{:X}", v as u32)),
                    _ => (v < 0, v.unsigned_abs().to_string()),
                };
                let mut digits = digits;
                if let Some(p) = precision {
                    if p == 0 && digits == "0" {
                        digits.clear();
                    }
                    while digits.len() < p {
                        digits.insert(0, '0');
                    }
                }
                let sign = if neg {
                    "-"
                } else if plus && matches!(conv, 'd' | 'i') {
                    "+"
                } else if space && matches!(conv, 'd' | 'i') {
                    " "
                } else {
                    ""
                };
                if zero && !left && precision.is_none() {
                    let pad = width.saturating_sub(sign.len() + digits.len());
                    format!("{sign}{}{digits}", "0".repeat(pad))
                } else {
                    format!("{sign}{digits}")
                }
            }
            'c' => match args.next() {
                Some(FormatArg::Int(v)) => char::from_u32(*v as u32).map(String::from).unwrap_or_default(),
                _ => continue,
            },
            's' => match args.next() {
                Some(FormatArg::Str(s)) => match precision {
                    Some(p) => s.chars().take(p).collect(),
                    None => s.to_string(),
                },
                _ => continue,
            },
            other => {
                // 不認得的轉換原樣輸出
                out.push('%');
                out.push(other);
                continue;
            }
        };
        let len = body.chars().count();
        if len >= width {
            out.push_str(&body);
        } else if left {
            out.push_str(&body);
            out.push_str(&" ".repeat(width - len));
        } else {
            out.push_str(&" ".repeat(width - len));
            out.push_str(&body);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_printf() {
        assert_eq!(c_format("%d", &[1234.into()]), "1234");
        assert_eq!(c_format("%i%%", &[87.into()]), "87%");
        assert_eq!(c_format("%02d:%02d", &[3.into(), 45.into()]), "03:45");
        assert_eq!(c_format("%5d|%-5d|", &[42.into(), 42.into()]), "   42|42   |");
        assert_eq!(c_format("%05d", &[(-42).into()]), "-0042");
        assert_eq!(c_format("%s 研究", &["雷射".into()]), "雷射 研究");
        assert_eq!(c_format("%.2s", &["abc".into()]), "ab");
        assert_eq!(c_format("%x %X", &[255.into(), 255.into()]), "ff FF");
        assert_eq!(c_format("%d %s", &[1.into()]), "1 ");
        assert_eq!(c_format("100%", &[]), "100%");
    }
}
