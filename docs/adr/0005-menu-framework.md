# ADR 0005：選單框架與全域單例的 Rust 結構

日期：2026-12-09。狀態：採用。

## 背景

C++ 的選單（`engine/include/fs-engine/menus/`）是繼承 `Menu` 的類別，由 `MenuManager` 持有，處理函式裡直接取用全域單例：

| 巨集 | 類別 | 層 |
|---|---|---|
| `g_System` | `System` | engine |
| `g_Ctx` | `AppContext` | engine |
| `g_AnimMgr`、`g_SpriteMgr` | `AnimationManager` | engine |
| `g_LogoMgr` | `LogoManager` | engine |
| `g_SoundMgr`、`g_MusicMgr` | `SoundManager`、`MusicManager` | engine |
| `g_agentMgr`、`g_modMgr`、`g_weaponMgr`、`g_missionCtrl` | `AgentManager`、`ModManager`、`WeaponManager`、`MissionManager` | kernel |
| `g_gameCtrl`、`g_Session` | `GameController`、`GameSession` | game |

widget 以指標回呼所屬選單；`ListBox` 以 `ModelListener` 觀察 `SequenceModel`。

## 決定

1. **引擎資源**收成 `fs_engine::menus::MenuResources`：選單 sprite、選單調色盤、`FontManager`、`LogoManager`、背景快照、選單色常數、滑鼠按下計時。`MenuManager` 持有 `MenuResources` 與選單表，兩者是不同欄位，派送事件時分開借用。
2. **選單**是 trait 物件 `Box<dyn Menu<G>>`。`G` 是 game 層的狀態型別（fs-game 定義，內含 `GameController`、`GameSession`、kernel 各 Manager、`AnimationManager`、音效與音樂管理），fs-engine 不需要知道它的內容。
3. 每個處理函式收一個情境參數：

   ```rust
   pub struct MenuCtx<'a, G> {
       pub res: &'a mut MenuResources,
       pub app: &'a mut AppContext,
       pub game: &'a mut G,
       pub sys: &'a mut dyn System,
       pub canvas: &'a mut Canvas,
       pub nav: &'a mut Navigation,   // goto_menu、要求結束
   }
   ```

   C++ 處理函式裡的 `g_xxx` 一律改成 `ctx.xxx`。
4. **共通欄位**（`statics_`、`actions_`、`hotKeys_`、`group_`、`focusedWgId_`、`pCaptureInput_`、`isCachable_`、`paused_`、`cursorOnShow_`）放在 `MenuBase`，trait 以 `base()`／`base_mut()` 取用。C++ `Menu` 的非虛擬函式（`keyEvent`、`mouseDownEvent`、`render`…）寫成 `MenuManager` 對 `dyn Menu<G>` 的泛用函式，在適當時機呼叫 trait 的 `handle_*` 鉤子，順序照 C++。
5. **widget** 由 `MenuBase` 持有，以 widget id 指稱。widget 不持有選單參照：按鈕觸發時回傳動作，由泛用函式轉成 `goto_menu` 或呼叫選單的 `handle_action`。
6. **`ListBox` 與 `SequenceModel`**：模型仍在 game 或 kernel 層，list box 每次繪製前由選單把標籤交給它。C++ `handleModelChanged` 的時機若有可觀察的差異（例如捲動位置重設），照 C++ 在對應操作後明確呼叫。
7. **切換選單**照 C++：`goto_menu` 只記下下一個選單 id 並丟棄之後的輸入，`handle_tick` 結束時才離開與顯示，含 FLI 過場。
8. game 層的全域單例都成為 `G` 的欄位；kernel 函式以參數取得所需的 Manager（ADR 0002 第 6 點）。

## 後果

- 處理函式簽名多一個 `ctx`。選單之間不能直接互相存取，C++ 若有選單讀另一個選單的狀態，改放到 `G`。
- `AppContext::get_message` 等字串查詢經 `ctx.app`，語言檔仍只載入一份。
