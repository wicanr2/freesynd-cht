// SPDX-License-Identifier: GPL-3.0-or-later
//! 覆蓋層自己的文字：元件、放大面板、系統選單與確認框、輸入對話框標題，以及遊戲層加的快捷鈕。
//! 選單本身的文字來自語言檔，不在這裡。
//!
//! 每則文字是一個 [`OverlayText`] 常數，繁中、簡中、日文、英文四種寫法都要寫，少一種就編譯不過。
//! 依遊戲語言取用（[`OverlayText::get`]）：繁中、簡中、日文各用自己的寫法；法、義、德文用英文，覆蓋層沒有這三種譯文。
//!
//! 英文一律寫大寫：覆蓋層字型（`fonts/chinese-16.fnt` 等）的 ASCII 字形各自貼齊格子上緣，沒有共同基線，
//! 小寫的 p、g、y 看起來像大寫。原版的英文介面本來就全用大寫。
//!
//! 標籤太寬時由平台層的排版（`fs_platform::touch_overlay` 的 `layout`）降倍率、改用 12 像素字型，或在空白處折成兩行。
//! 中日文標籤沒有空白，只會縮小，或在全形斜線之後折行；fs-platform 的測試 `overlay_labels_fit_their_boxes` 檢查每種語言的標籤都放得進元件。

use fs_engine::common::Lang;

/// 覆蓋層的一則文字，四種寫法。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OverlayText {
    /// 繁體中文。
    pub tc: &'static str,
    /// 簡體中文。
    pub sc: &'static str,
    /// 日文。
    pub ja: &'static str,
    /// 英文，全大寫。
    pub en: &'static str,
}

impl OverlayText {
    /// 依遊戲語言取用。
    pub fn get(self, lang: Lang) -> &'static str {
        match lang {
            Lang::ChineseTc => self.tc,
            Lang::ChineseSc => self.sc,
            Lang::Japanese => self.ja,
            Lang::English | Lang::French | Lang::Italian | Lang::German => self.en,
        }
    }
}

/// 定義文字常數，並把全部常數收進 [`ALL`]（字型覆蓋率與版面測試逐一檢查）。
macro_rules! overlay_texts {
    ($($(#[$doc:meta])* $name:ident = { tc: $tc:literal, sc: $sc:literal, ja: $ja:literal, en: $en:literal };)*) => {
        $(
            $(#[$doc])*
            pub const $name: OverlayText = OverlayText { tc: $tc, sc: $sc, ja: $ja, en: $en };
        )*
        /// 本模組全部的文字。
        pub const ALL: &[OverlayText] = &[$($name),*];
    };
}

overlay_texts! {
    /// 停靠欄的返回鈕。
    BACK = { tc: "返回", sc: "返回", ja: "戻る", en: "BACK" };
    /// 全選幹員。
    SELECT_ALL = { tc: "全選", sc: "全选", ja: "全員", en: "ALL" };
    PAUSE = { tc: "暫停", sc: "暂停", ja: "一時停止", en: "PAUSE" };
    /// 開武器面板。
    WEAPONS = { tc: "武器", sc: "武器", ja: "武器", en: "WEAPONS" };
    /// 接續指令的切換鈕。
    QUEUE = { tc: "接續", sc: "接续", ja: "予約", en: "QUEUE" };
    FIRE = { tc: "開火", sc: "开火", ja: "射撃", en: "FIRE" };
    /// 開火鎖定中的開火鈕。
    LOCK = { tc: "鎖定", sc: "锁定", ja: "ロック", en: "LOCK" };
    /// 任務結束後的繼續鈕。
    CONTINUE = { tc: "繼續", sc: "继续", ja: "続ける", en: "CONTINUE" };

    /// IPA 面板的全開鈕。
    IPA_MAX = { tc: "IPA 全開", sc: "IPA 全开", ja: "IPA 最大", en: "IPA MAX" };
    CLOSE = { tc: "關閉", sc: "关闭", ja: "閉じる", en: "CLOSE" };
    /// 武器動作表：全隊使用。
    SQUAD_USE = { tc: "全隊使用", sc: "全队使用", ja: "全員で使用", en: "SQUAD USE" };
    /// 武器動作表：丟棄。
    DROP = { tc: "丟棄", sc: "丢弃", ja: "捨てる", en: "DROP" };
    CANCEL = { tc: "取消", sc: "取消", ja: "キャンセル", en: "CANCEL" };

    /// 系統選單：關閉選單繼續。
    RESUME = { tc: "繼續", sc: "继续", ja: "再開", en: "RESUME" };
    SOUND_TOGGLE = { tc: "音效開關", sc: "音效开关", ja: "効果音 ON/OFF", en: "SOUND ON/OFF" };
    MUSIC_TOGGLE = { tc: "音樂開關", sc: "音乐开关", ja: "音楽 ON/OFF", en: "MUSIC ON/OFF" };
    SOUND_UP = { tc: "音效音量 +", sc: "音效音量 +", ja: "効果音量 +", en: "SOUND +" };
    SOUND_DOWN = { tc: "音效音量 -", sc: "音效音量 -", ja: "効果音量 -", en: "SOUND -" };
    MUSIC_UP = { tc: "音樂音量 +", sc: "音乐音量 +", ja: "音楽音量 +", en: "MUSIC +" };
    MUSIC_DOWN = { tc: "音樂音量 -", sc: "音乐音量 -", ja: "音楽音量 -", en: "MUSIC -" };
    ABORT = { tc: "放棄任務", sc: "放弃任务", ja: "任務を放棄", en: "ABORT MISSION" };
    SELF_DESTRUCT = { tc: "幹員自毀", sc: "干员自毁", ja: "エージェント自爆", en: "SELF-DESTRUCT" };
    OK = { tc: "確定", sc: "确定", ja: "OK", en: "OK" };

    /// 確認頁標題：放棄任務。
    ASK_ABORT = { tc: "放棄任務？", sc: "放弃任务？", ja: "任務を放棄しますか？", en: "ABORT THE MISSION?" };
    /// 確認頁標題：幹員自毀。
    ASK_SELF_DESTRUCT = {
        tc: "選取中的幹員自毀？",
        sc: "让选中的干员自毁？",
        ja: "選択中のエージェントを自爆させますか？",
        en: "SELF-DESTRUCT THE SELECTED AGENTS?"
    };
    /// 主選單按返回的離開確認。
    ASK_QUIT = { tc: "離開遊戲？", sc: "退出游戏？", ja: "ゲームを終了しますか？", en: "QUIT THE GAME?" };
    /// 冷啟動時詢問是否接續自動存檔。
    ASK_RESUME = {
        tc: "接續上次的進度？",
        sc: "继续上次的进度？",
        ja: "前回の続きから再開しますか？",
        en: "CONTINUE WHERE YOU LEFT OFF?"
    };

    /// 遊戲層的快捷鈕：世界地圖上一個領地。
    PREV_REGION = { tc: "上一個領地", sc: "上一个领地", ja: "前の地域", en: "PREV REGION" };
    /// 遊戲層的快捷鈕：世界地圖下一個領地。
    NEXT_REGION = { tc: "下一個領地", sc: "下一个领地", ja: "次の地域", en: "NEXT REGION" };
    /// 遊戲層的快捷鈕：簡報上一頁。
    PREV_PAGE = { tc: "上一頁", sc: "上一页", ja: "前のページ", en: "PREV PAGE" };
    /// 遊戲層的快捷鈕：簡報下一頁。
    NEXT_PAGE = { tc: "下一頁", sc: "下一页", ja: "次のページ", en: "NEXT PAGE" };
    /// 遊戲層的快捷鈕：隊伍選擇全員套用。
    APPLY_ALL = { tc: "全員套用", sc: "全员应用", ja: "全員に適用", en: "APPLY TO ALL" };

    /// 遊戲層的快捷鈕：世界地圖調降稅率。遊戲自己的稅率鈕是圖片，沒有文字。
    TAX_DOWN = { tc: "稅 -", sc: "税 -", ja: "税 -", en: "TAX -" };
    /// 遊戲層的快捷鈕：世界地圖調升稅率。
    TAX_UP = { tc: "稅 +", sc: "税 +", ja: "税 +", en: "TAX +" };

    /// 平台層輸入對話框的標題（最小快照用；game 層的快照用面板標題）：存檔名稱。
    SAVE_NAME = { tc: "存檔名稱", sc: "存档名称", ja: "セーブ名", en: "SAVE NAME" };
    /// 平台層輸入對話框的標題：其他名稱欄位。
    NAME = { tc: "名稱", sc: "名称", ja: "名前", en: "NAME" };
}

/// 系統鈕的符號。
pub const SYSTEM_SYMBOL: &str = "☰";
/// 輸入鈕的符號。
pub const INPUT_SYMBOL: &str = "✎";
/// 與語言無關的符號標籤。每個語言的字型包都收這兩個字（繁中見 `rust/tools/fonts/extra-glyphs.txt`，日文、簡中見
/// `rust/tools/fonts/build_pack.py`）。
pub const SYMBOLS: &[&str] = &[SYSTEM_SYMBOL, INPUT_SYMBOL];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_by_language_and_english_is_upper_case() {
        assert_eq!(BACK.get(Lang::ChineseTc), "返回");
        assert_eq!(BACK.get(Lang::Japanese), "戻る");
        assert_eq!(SELECT_ALL.get(Lang::ChineseSc), "全选");
        for l in [Lang::English, Lang::French, Lang::Italian, Lang::German] {
            assert_eq!(BACK.get(l), "BACK");
        }
        for t in ALL {
            assert_eq!(t.en, t.en.to_ascii_uppercase(), "英文標籤要大寫：{}", t.en);
            assert!(t.en.is_ascii(), "{}", t.en);
            for s in [t.tc, t.sc, t.ja, t.en] {
                assert!(!s.is_empty() && s.trim() == s, "{t:?}");
            }
        }
    }
}
