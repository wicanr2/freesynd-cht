// SPDX-License-Identifier: GPL-3.0-or-later
//! `docs/rust-remake/worklist.json` 的檢查工具。
//!
//! 每個未完成項掛一個 verify。verify 為真代表仍未完成；為假代表東西已做好、條目還沒移走，
//! 這時以 exit 1 回報，`--prune` 會把這些條目從 JSON 移除。
//!
//! 用法（在 `rust/` 下）：`./docker/cargo.sh run -q -p fs-worklist -- [check|render|prune]`

use regex::Regex;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Open,
    Manual,
    Stale,
}

const SRC_EXT: &[&str] = &["rs", "kt", "java", "toml", "gradle", "sh", "wgsl", "json"];

fn is_test_file(p: &Path) -> bool {
    let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
    name.starts_with("test_")
        || name.contains("_test.")
        || name == "tests.rs"
        || p.components().any(|c| c.as_os_str() == "tests" || c.as_os_str() == "target")
}

fn collect(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        let Ok(rd) = fs::read_dir(path) else { return };
        let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for e in entries {
            collect(&e, out);
        }
    } else if path.is_file() && !is_test_file(path) {
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
        if SRC_EXT.contains(&ext) {
            out.push(path.to_path_buf());
        }
    }
}

fn pattern_found(root: &Path, paths: &[String], re: &Regex) -> bool {
    let mut files = Vec::new();
    for p in paths {
        collect(&root.join(p), &mut files);
    }
    files.iter().any(|f| fs::read_to_string(f).map(|s| re.is_match(&s)).unwrap_or(false))
}

fn evaluate(root: &Path, item: &Value) -> Result<Status, String> {
    let v = &item["verify"];
    let kind = v["kind"].as_str().ok_or("verify.kind 缺漏")?;
    let paths = || -> Vec<String> {
        v["paths"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default()
    };
    let re = || -> Result<Regex, String> {
        let pat = v["pattern"].as_str().ok_or("verify.pattern 缺漏")?;
        Regex::new(&regex::escape(pat)).map_err(|e| e.to_string())
    };
    Ok(match kind {
        "manual" => Status::Manual,
        "absent" => {
            if pattern_found(root, &paths(), &re()?) {
                Status::Stale
            } else {
                Status::Open
            }
        }
        "present" => {
            if pattern_found(root, &paths(), &re()?) {
                Status::Open
            } else {
                Status::Stale
            }
        }
        other => return Err(format!("未知的 verify.kind：{other}")),
    })
}

fn repo_root() -> PathBuf {
    // 在 rust/ 下執行，repo 根在上一層。
    let cwd = std::env::current_dir().expect("cwd");
    if cwd.join("docs/rust-remake/worklist.json").exists() { cwd } else { cwd.join("..") }
}

fn item_line(item: &Value) -> String {
    serde_json::to_string(item).expect("serialize")
}

fn write_json(path: &Path, doc: &Value, items: &[Value]) -> std::io::Result<()> {
    let mut s = String::from("{\n");
    for (k, v) in doc.as_object().expect("object") {
        if k == "items" {
            continue;
        }
        s.push_str(&format!("  {}: {},\n", serde_json::to_string(k)?, serde_json::to_string(v)?));
    }
    s.push_str("  \"items\": [\n");
    for (i, it) in items.iter().enumerate() {
        s.push_str("    ");
        s.push_str(&item_line(it));
        s.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
    }
    s.push_str("  ]\n}\n");
    fs::write(path, s)
}

fn main() -> ExitCode {
    let cmd = std::env::args().nth(1).unwrap_or_else(|| "check".into());
    let root = repo_root();
    let path = root.join("docs/rust-remake/worklist.json");
    let doc: Value = match fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
    {
        Ok(d) => d,
        Err(e) => {
            eprintln!("讀不到 {}：{e}", path.display());
            return ExitCode::from(2);
        }
    };
    let items = doc["items"].as_array().cloned().unwrap_or_default();
    let mut results = Vec::new();
    for it in &items {
        match evaluate(&root, it) {
            Ok(st) => results.push(st),
            Err(e) => {
                eprintln!("{}：{e}", it["id"]);
                return ExitCode::from(2);
            }
        }
    }
    let stale: Vec<&Value> = items.iter().zip(&results).filter(|(_, s)| **s == Status::Stale).map(|(i, _)| i).collect();
    match cmd.as_str() {
        "check" => {
            let mut groups: Vec<(String, usize, usize)> = Vec::new();
            for (it, st) in items.iter().zip(&results) {
                let g = it["group"].as_str().unwrap_or("-").to_string();
                let e = match groups.iter_mut().find(|x| x.0 == g) {
                    Some(e) => e,
                    None => {
                        groups.push((g, 0, 0));
                        groups.last_mut().unwrap()
                    }
                };
                if *st == Status::Stale { e.2 += 1 } else { e.1 += 1 }
            }
            println!("{:<14} {:>5} {:>5}", "group", "未完成", "可移除");
            for (g, open, st) in &groups {
                println!("{g:<14} {open:>5} {st:>5}");
            }
            let manual = results.iter().filter(|s| **s == Status::Manual).count();
            println!("合計 {} 項，manual {}，可移除 {}", items.len(), manual, stale.len());
            for s in &stale {
                println!("可移除：{}", s["id"].as_str().unwrap_or("?"));
            }
            if stale.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(1) }
        }
        "prune" => {
            let keep: Vec<Value> =
                items.iter().zip(&results).filter(|(_, s)| **s != Status::Stale).map(|(i, _)| i.clone()).collect();
            if let Err(e) = write_json(&path, &doc, &keep) {
                eprintln!("寫入失敗：{e}");
                return ExitCode::from(2);
            }
            for s in &stale {
                println!("移除：{}", s["id"].as_str().unwrap_or("?"));
            }
            ExitCode::SUCCESS
        }
        "render" => {
            println!("<!-- 由 fs-worklist render 產生，不要手改。權威資料是 worklist.json。 -->\n");
            println!("| id | 層 | 組 | 項目 | 檢查 |\n|---|---|---|---|---|");
            for (it, st) in items.iter().zip(&results) {
                let mark = match st {
                    Status::Open => "未完成",
                    Status::Manual => "人工",
                    Status::Stale => "可移除",
                };
                println!(
                    "| `{}` | {} | {} | {} | {} |",
                    it["id"].as_str().unwrap_or(""),
                    it["layer"].as_str().unwrap_or(""),
                    it["group"].as_str().unwrap_or(""),
                    it["title"].as_str().unwrap_or(""),
                    mark
                );
            }
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("未知指令 {other}，可用 check、prune、render");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn absent_and_present_both_directions() {
        let dir = std::env::temp_dir().join(format!("fsw-{}", std::process::id()));
        let src = dir.join("src");
        fs::create_dir_all(&src).unwrap();
        let item =
            |kind: &str| json!({"id":"x","verify":{"kind":kind,"paths":["src"],"pattern":"移植自 FreeSynd `a/b.cpp`"}});
        // 訊號不在：absent 判未完成，present 判可移除。
        fs::write(src.join("m.rs"), "fn f() {}").unwrap();
        assert_eq!(evaluate(&dir, &item("absent")).unwrap(), Status::Open);
        assert_eq!(evaluate(&dir, &item("present")).unwrap(), Status::Stale);
        // 訊號在：反過來。
        fs::write(src.join("m.rs"), "//! 移植自 FreeSynd `a/b.cpp`（…）").unwrap();
        assert_eq!(evaluate(&dir, &item("absent")).unwrap(), Status::Stale);
        assert_eq!(evaluate(&dir, &item("present")).unwrap(), Status::Open);
        // 測試檔不算。
        fs::write(src.join("m.rs"), "").unwrap();
        fs::create_dir_all(src.join("tests")).unwrap();
        fs::write(src.join("tests/t.rs"), "移植自 FreeSynd `a/b.cpp`").unwrap();
        assert_eq!(evaluate(&dir, &item("absent")).unwrap(), Status::Open);
        assert_eq!(evaluate(&dir, &json!({"id":"m","verify":{"kind":"manual"}})).unwrap(), Status::Manual);
        fs::remove_dir_all(&dir).unwrap();
    }
}
