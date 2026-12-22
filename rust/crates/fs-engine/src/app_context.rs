// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `engine/include/fs-engine/appcontext.h`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//! 移植自 FreeSynd `engine/src/appcontext.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! C++ 的 `AppContext` 單例（`g_Ctx`）改成一般結構，由 App 持有並以參照傳給需要的地方。
//! 路徑狀態（C++ `File` 的靜態成員）收在 [`FilePaths`]，也由這裡持有。

use std::fs;
use std::path::Path;

use fs_utils::io::config_file::ConfigFile;
use fs_utils::io::file::{FilePaths, get_freesynd_conf};

use crate::common::{DisplayProfile, InitializationFailed, Lang};

#[derive(Debug)]
pub struct AppContext {
    pub paths: FilePaths,
    fullscreen: bool,
    play_intro: bool,
    /// 滑鼠按下到放開在這個時間內（毫秒）視為點擊。
    time_for_click: u32,
    test_files: bool,
    smart_ai: bool,
    language: Option<ConfigFile>,
    curr_language: Lang,
    sound_volume: i32,
    scale_factor: i32,
    display_profile: DisplayProfile,
}

impl Default for AppContext {
    fn default() -> Self {
        AppContext {
            paths: FilePaths::default(),
            fullscreen: false,
            play_intro: true,
            time_for_click: 80,
            test_files: false,
            smart_ai: true,
            language: None,
            curr_language: Lang::English,
            sound_volume: 0,
            scale_factor: 0,
            display_profile: DisplayProfile::HdCrisp,
        }
    }
}

impl AppContext {
    pub fn new() -> AppContext {
        AppContext::default()
    }

    /// 讀 `freesynd.ini` 與 `user.conf`。`system_language` 是 `language = 0` 時採用的系統語言。
    pub fn read_configuration(
        &mut self,
        ini_folder: &str,
        user_conf_folder: &str,
        system_language: Lang,
    ) -> Result<(), InitializationFailed> {
        self.read_freesynd_ini(ini_folder)?;
        self.read_or_create_user_conf(user_conf_folder, system_language)
    }

    /// 不經 `freesynd.ini`，直接指定兩個資料夾（Android 與測試用），再讀 `user.conf`。
    pub fn read_configuration_with_paths(
        &mut self,
        paths: FilePaths,
        user_conf_folder: &str,
        system_language: Lang,
    ) -> Result<(), InitializationFailed> {
        self.paths = paths;
        self.read_or_create_user_conf(user_conf_folder, system_language)
    }

    fn read_freesynd_ini(&mut self, ini_folder: &str) -> Result<(), InitializationFailed> {
        let ini = get_freesynd_conf(ini_folder)
            .map_err(|_| InitializationFailed(format!("Failed to read configuration in folder: {ini_folder}")))?;
        self.time_for_click = ini.read_or("time_for_click", 80u32);
        let mut dir = String::new();
        if ini.read_into(&mut dir, "freesynd_data_dir") {
            self.paths.set_freesynd_data_folder(&dir);
        } else {
            return Err(InitializationFailed("Cannot find key freesynd_data_dir in config file freesynd.ini".into()));
        }
        let mut orig = String::new();
        if ini.read_into(&mut orig, "data_dir") {
            self.paths.set_original_data_folder(&orig);
        } else {
            return Err(InitializationFailed("Cannot find key data_dir in config file freesynd.ini".into()));
        }
        Ok(())
    }

    fn read_or_create_user_conf(
        &mut self,
        user_conf_folder: &str,
        system_language: Lang,
    ) -> Result<(), InitializationFailed> {
        self.paths.get_or_create_user_conf_folder(user_conf_folder).map_err(|_| {
            InitializationFailed(format!("Failed to read user configuration in folder: {user_conf_folder}"))
        })?;
        let (conf_path, conf_exist) = self.paths.get_user_conf_full_path();
        let mut user_conf = ConfigFile::new();
        if conf_exist {
            log::info!(target: "AppContext", "Reading user configuration from existing file: {}", conf_path.display());
            user_conf = ConfigFile::from_file(&conf_path)
                .map_err(|_| InitializationFailed("Failed to read user configuration".into()))?;
        }
        // 本分支預設全螢幕，與 C++ 相同。
        self.fullscreen = user_conf.read_or("fullscreen", true);
        self.play_intro = user_conf.read_or("play_intro", true);
        self.test_files = user_conf.read_or("test_data", true);
        self.sound_volume = user_conf.read_or("sound_volume", 100i32);
        self.scale_factor = user_conf.read_or("scale_factor", 0i32);
        self.smart_ai = user_conf.read_or("ai_smart", true);
        // Rust 版新增：三條 C++ 解析度分支合併成執行時設定，見 known-differences。
        let profile_name: String = user_conf.read_or("display_profile", String::from(DisplayProfile::HdCrisp.name()));
        self.display_profile = DisplayProfile::from_name(&profile_name).unwrap_or(DisplayProfile::HdCrisp);
        let language_id: i32 = user_conf.read_or("language", 0i32);

        let default_dir = self.paths.get_default_save_folder().display().to_string();
        let save_dir: String = user_conf.read_or("save_data_dir", default_dir);
        // C++ 忽略 upsertSaveDataFolder 的回傳值。
        let _ = self.paths.upsert_save_data_folder(&save_dir);

        if !conf_exist {
            log::info!(target: "AppContext", "Initializing user configuration file in {}", conf_path.display());
            user_conf.add("fullscreen", self.fullscreen);
            user_conf.add("play_intro", self.play_intro);
            user_conf.add("test_data", self.test_files);
            user_conf.add("language", language_id);
            user_conf.add("save_data_dir", save_dir.as_str());
            user_conf.add("sound_volume", self.sound_volume);
            user_conf.add("ai_smart", self.smart_ai);
            user_conf.add("display_profile", self.display_profile.name());
            if !write_user_conf(&user_conf, &conf_path) {
                return Err(InitializationFailed(format!(
                    "Failed to update user configuration in folder: {}",
                    conf_path.display()
                )));
            }
        }
        self.read_language(language_id, system_language)
    }

    /// 依語言 id 載入語言檔（id 對照見 [`Lang::from_conf_id`]）。0 表示依系統語言。
    fn read_language(&mut self, language_id: i32, system_language: Lang) -> Result<(), InitializationFailed> {
        self.curr_language = Lang::from_conf_id(language_id).unwrap_or(system_language);
        let filename = self.curr_language.lang_file();
        match ConfigFile::from_file(self.paths.get_freesynd_data_full_path(filename)) {
            Ok(cf) => {
                self.language = Some(cf);
                Ok(())
            }
            Err(_) => {
                self.language = None;
                Err(InitializationFailed(format!("Unable to load language file : {filename}")))
            }
        }
    }

    pub fn is_full_screen(&self) -> bool {
        self.fullscreen
    }
    pub fn is_play_intro(&self) -> bool {
        self.play_intro
    }
    pub fn is_test_files(&self) -> bool {
        self.test_files
    }
    pub fn is_smart_ai(&self) -> bool {
        self.smart_ai
    }
    pub fn set_smart_ai(&mut self, b: bool) {
        self.smart_ai = b;
    }
    pub fn sound_volume(&self) -> i32 {
        self.sound_volume
    }
    pub fn scale_factor(&self) -> i32 {
        self.scale_factor
    }
    pub fn time_for_click(&self) -> u32 {
        self.time_for_click
    }
    pub fn curr_language(&self) -> Lang {
        self.curr_language
    }
    pub fn display_profile(&self) -> DisplayProfile {
        self.display_profile
    }

    /// 取語言檔字串，找不到回傳 `"?"`。
    pub fn get_message(&self, id: &str) -> String {
        let mut msg = String::new();
        match &self.language {
            Some(l) if l.read_into(&mut msg, id) => msg,
            _ => "?".to_string(),
        }
    }

    /// 把 `user.conf` 的單一鍵改掉後寫回。對應 C++ 的 `update*` 系列。
    fn update_key<T: fs_utils::io::config_file::ConfigWrite>(&self, key: &str, value: T) {
        let (path, _) = self.paths.get_user_conf_full_path();
        log::debug!(target: "AppContext", "Updating {key} in {}", path.display());
        let mut conf = ConfigFile::from_file(&path).unwrap_or_default();
        conf.add(key, value);
        write_user_conf(&conf, &path);
    }

    pub fn update_intro_flag(&mut self) {
        self.update_key("play_intro", false);
    }

    pub fn deactivate_test_flag(&mut self) {
        self.update_key("test_data", false);
    }

    /// 音量必須大於等於 0，否則不寫。C++ 原樣：不更新記憶體內的 `sound_volume`。
    pub fn update_sound_volume(&mut self, volume: i32) {
        if volume < 0 {
            return;
        }
        self.update_key("sound_volume", volume);
    }

    pub fn update_smart_ai(&mut self, smart: bool) {
        self.smart_ai = smart;
        self.update_key("ai_smart", smart);
    }
}

fn write_user_conf(conf: &ConfigFile, path: &Path) -> bool {
    match fs::write(path, conf.to_text()) {
        Ok(()) => true,
        Err(e) => {
            log::error!(target: "AppContext", "Cannot write new configuration to file {}: {e}", path.display());
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("fsr-appctx-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn creates_default_user_conf_and_reads_language() {
        let conf_dir = tmp("conf");
        let data = fs_utils::testdata::freesynd_data_dir();
        let mut paths = FilePaths::default();
        paths.set_freesynd_data_folder(&data.display().to_string());
        let mut ctx = AppContext::new();
        ctx.read_configuration_with_paths(paths, &conf_dir.display().to_string(), Lang::ChineseTc).unwrap();
        assert!(ctx.is_full_screen());
        assert!(ctx.is_play_intro());
        assert_eq!(ctx.sound_volume(), 100);
        assert_eq!(ctx.curr_language(), Lang::ChineseTc);
        assert_ne!(ctx.get_message("MENU_MAIN_BUT"), "?");
        assert_eq!(ctx.get_message("NO_SUCH_KEY_XYZ"), "?");
        let text = fs::read_to_string(conf_dir.join("user.conf")).unwrap();
        assert!(text.contains("play_intro"));
        assert!(!text.contains("scale_factor"), "C++ 不寫 scale_factor");

        ctx.update_intro_flag();
        ctx.update_sound_volume(42);
        let mut again = AppContext::new();
        let mut paths = FilePaths::default();
        paths.set_freesynd_data_folder(&data.display().to_string());
        again.read_configuration_with_paths(paths, &conf_dir.display().to_string(), Lang::English).unwrap();
        assert!(!again.is_play_intro());
        assert_eq!(again.sound_volume(), 42);
        fs::remove_dir_all(&conf_dir).unwrap();
    }

    /// `user.conf` 的 language 6、7 選日文、簡體中文；0 跟隨系統語言。
    #[test]
    fn conf_language_selects_japanese_and_simplified_chinese() {
        let data = fs_utils::testdata::freesynd_data_dir();
        let load = |id: i32, system: Lang| {
            let conf_dir = tmp(&format!("lang{id}"));
            fs::write(conf_dir.join("user.conf"), format!("language = {id}\n")).unwrap();
            let mut paths = FilePaths::default();
            paths.set_freesynd_data_folder(&data.display().to_string());
            let mut ctx = AppContext::new();
            ctx.read_configuration_with_paths(paths, &conf_dir.display().to_string(), system).unwrap();
            fs::remove_dir_all(&conf_dir).unwrap();
            (ctx.curr_language(), ctx.get_message("MAIN_TITLE"))
        };
        assert_eq!(load(6, Lang::English), (Lang::Japanese, "メインメニュー".to_owned()));
        assert_eq!(load(7, Lang::English), (Lang::ChineseSc, "主菜单".to_owned()));
        assert_eq!(load(4, Lang::Japanese), (Lang::English, "MAIN MENU".to_owned()));
        assert_eq!(load(0, Lang::Japanese).0, Lang::Japanese);
        assert_eq!(load(0, Lang::ChineseSc).0, Lang::ChineseSc);
    }

    /// 隨附的每個語言檔鍵集合與 english.lng 相同。法、義、德文的語言檔沿用 C++ 版，缺公司設定 AI 切換鈕的兩個鍵
    /// （C++ 版也只有英文有），`get_message` 回傳「?」。
    #[test]
    fn every_lang_file_has_the_english_keys() {
        let data = fs_utils::testdata::freesynd_data_dir();
        let keys = |l: Lang| -> std::collections::BTreeSet<String> {
            let cf = ConfigFile::from_file(data.join(l.lang_file()))
                .unwrap_or_else(|e| panic!("{} 讀不到：{e:?}", l.lang_file()));
            cf.iter().map(|(k, _)| k.to_owned()).collect()
        };
        let en = keys(Lang::English);
        assert!(en.len() > 200, "english.lng 只有 {} 個鍵", en.len());
        for l in Lang::ALL.into_iter().filter(|&l| l != Lang::English) {
            let k = keys(l);
            let missing: Vec<_> = en.difference(&k).map(String::as_str).collect();
            let extra: Vec<_> = k.difference(&en).collect();
            let gap: &[&str] = if l.is_cjk() { &[] } else { &["CONF_AI_NORMAL", "CONF_AI_SMART"] };
            assert!(missing == gap && extra.is_empty(), "{}：缺 {missing:?}，多 {extra:?}", l.lang_file());
        }
    }

    /// 中日文語言檔的格式指定（`%s`、`%02d`）與快捷鍵字母（`&` 之後的字）與英文相同：
    /// 格式指定的順序對應呼叫端的引數，快捷鍵對應按鍵。
    #[test]
    fn cjk_lang_files_keep_format_specs_and_accelerators() {
        let data = fs_utils::testdata::freesynd_data_dir();
        let read = |l: Lang| ConfigFile::from_file(data.join(l.lang_file())).unwrap();
        let specs = |s: &str| -> Vec<String> {
            let mut out = Vec::new();
            let mut it = s.chars().peekable();
            while let Some(c) = it.next() {
                if c == '%' {
                    let mut spec = String::from('%');
                    while let Some(&n) = it.peek() {
                        spec.push(n);
                        it.next();
                        if n.is_ascii_alphabetic() || n == '%' {
                            break;
                        }
                    }
                    out.push(spec);
                }
            }
            out
        };
        let accel = |s: &str| s.split_once('&').and_then(|(_, r)| r.chars().next()).map(|c| c.to_ascii_uppercase());
        let en = read(Lang::English);
        for l in [Lang::ChineseTc, Lang::Japanese, Lang::ChineseSc] {
            let cf = read(l);
            for (k, v) in en.iter() {
                let t: String = cf.read(k).unwrap();
                assert_eq!(specs(&t), specs(v), "{} 的 {k}", l.lang_file());
                assert_eq!(accel(&t), accel(v), "{} 的 {k}", l.lang_file());
            }
        }
    }
}
