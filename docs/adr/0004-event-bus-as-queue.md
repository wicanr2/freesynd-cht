# ADR 0004：全域事件匯流排改成 kernel 事件佇列

日期：2026-12-09。狀態：採用。

## 背景

C++ 的 `EventManager`（`engine/include/fs-engine/events/event.h`）是全域的型別化回呼表。發送端都在 kernel，接收端都在 game 的選單與 renderer，回呼抓著 `this` 指標：

| 事件 | 發送端 | 接收端 |
|---|---|---|
| `QuitEvent` | `LogoutMenu` | `BaseApp` |
| `ObjectiveEndedEvent{succeeded}` | `ObjectiveDesc` | `GamePlayMinimapRenderer` |
| `TargetObjectiveStartedEvent{target}` | `TargetObjective` | `GamePlayMinimapRenderer` |
| `EvacuateObjectiveStartedEvent{evacuationPoint}` | `ObjEvacuate` | `GamePlayMinimapRenderer` |
| `MissionEndedEvent{status}` | `Mission` | `GameplayMenu`、`GamePlayMinimapRenderer` |
| `AgentDiedEvent{ped}` | `PedInstance` | `GameplayMenu` |
| `ShootingWeaponSelectedEvent{ped, isSelected}` | `PedInstance` | `GameplayMenu` |
| `PoliceWarningEmittedEvent` | `ia/actions` | `GameplayMenu` |
| `ResearchEndEvent{pResearch}` | `ResearchManager` | `ResearchMenu`（整個生命週期）、`DebriefMenu`（只在 `handleBeforeShow` 內） |

Rust 不用全域可變狀態，回呼也無法同時借用選單與 kernel。

## 決定

1. `fs_kernel::events::KernelEvent` 列舉上表除 `QuitEvent` 以外的事件。指標換成 id：`PedId`、`ObjRef`、`ResearchId`。
2. 發送端把事件推進呼叫端傳入的 `&mut EventQueue`（`Vec<KernelEvent>`）。`Mission` 自帶一個 `events` 佇列；`ResearchManager` 的更新函式接收佇列參數。
3. game 層在每次呼叫 kernel（任務 tick、研究推進、任務結束處理）之後，立刻依序把佇列內的事件派送給有登記的選單與 renderer，順序同 C++ 的發送順序。登記的時機與解除時機照 C++：`ResearchMenu` 建構到解構、`GameplayMenu` 在 `handleShow` 到 `handleLeave`、`DebriefMenu` 只包住 `handle_mission_end` 那一次呼叫。
4. `QuitEvent` 不進佇列：`LogoutMenu` 透過 `MenuManager` 設定結束旗標，`App` 在下一幀檢查。

## 後果

- 回呼從「發送點當下執行」延後到「這次 kernel 呼叫結束後」。上表的接收端只改 UI 狀態（選取、提示、小地圖標記），kernel 在同一次呼叫內不讀這些狀態，所以玩家看到的結果與 C++ 相同。若之後發現接收端會改動 kernel 讀取的狀態，要在此登記並改成發送端直接呼叫。
- 這項差異登記在 `docs/rust-remake/known-differences.md`。

## 補充（2026-12-10，kernel 第二段合併後）

- kernel 內部的反應在 kernel 內完成，game 層不重做：
  - `ShootingWeaponSelected`：持槍名單的增刪、對其他行人廣播 WeaponOut 或 WeaponCleared，已在 `ped_fire_shooting_weapon_selected` 處理。game 層只更新介面。
  - `AgentDied`：全隊陣亡時 kernel 已呼叫 `end_with_status(Failed)`，`MissionEnded{Failed}` 排在 `AgentDied` 之前。game 層只做 `updateSelectionForDeadAgent`。
- `PoliceWarningEmitted`：game 層播 PUTDOWN_WEAPON，受 `canPlayPoliceWarnSound_` 計時器限制。
- `mission.sounds`：說服成功（Persuade）、爆炸（ExplosionBig），以及各武器經 `weapon_play_sound` 的開火音效，game 層逐一播放。
- 行為之間的事件不經 `mission.events`：行為被取出期間收到的事件排入 `pending_behaviour_events`，放回時依序投遞。與 C++ 當下重入處理的差異登記在 known-differences。
