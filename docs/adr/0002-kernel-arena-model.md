# ADR 0002：kernel 物件模型採 arena 加型別化 id

日期：2026-12-09。狀態：採用。

## 背景

C++ 的 kernel 是指標網：`PedInstance` 持有 `WeaponInstance*`、目標 `ShootableMapObject*`、所在車輛 `Vehicle*`，行為元件與動作再回頭呼叫 `Mission*`。直接改寫成 `Rc<RefCell<T>>` 會在「行人更新時掃描所有行人（含自己）」這類常見路徑上觸發執行期借用衝突。

## 決定

1. `Mission` 擁有所有地圖物件，依種類放在 arena：

   | arena | 元素 | id |
   |---|---|---|
   | `peds` | `PedInstance` | `PedId(u16)` |
   | `vehicles` | `Vehicle`（含車與火車） | `VehicleId(u16)` |
   | `statics` | `Static`（門、窗、樹、號誌等以 `StaticKind` 區分） | `StaticId(u16)` |
   | `weapons` | `WeaponInstance`（地上的與身上的都在這裡，以 owner 欄區分） | `WeaponId(u16)` |
   | `sfx_objects` | `SfxObject` | 索引 |
   | `projectile_shots` | `ProjectileShot` 等 | 索引 |

   任務進行中物件不從 arena 刪除；C++ 從清單移除的地方改成更新狀態或從 id 清單移除。

2. C++ 的多型指標 `MapObject*`、`ShootableMapObject*` 對應

   ```rust
   pub enum ObjRef { Ped(PedId), Vehicle(VehicleId), Static(StaticId), Weapon(WeaponId) }
   ```

   虛擬函式（`handleHit`、`draw`、`animate`、`isPathBlocker`…）寫成 `Mission` 上依 `ObjRef` 分派的方法。

3. 共用欄位放在可嵌入的結構：`MapObjectBase`（id、nature、位置、尺寸、方向、動畫播放器、可繪製旗標）、`ShootableData`（health、start_health）、`MovableData`（速度、目的路徑、hold_on）。trait `MapObject` 提供 `base()`／`base_mut()`。

4. 同時要改自己與 mission 的方法寫成 `impl Mission { fn ped_xxx(&mut self, id: PedId, ...) }`，每次存取都以 id 重新取短借用。

5. 物件持有、又需要 `&mut Mission` 的元件（`Behaviour` 的元件、動作佇列），執行時以 `std::mem::take` 暫時取出，跑完放回。取出期間送給該物件的行為事件排入 `mission.pending_behaviour_events`，放回時依序投遞，保持 C++ 的處理順序。

6. Manager 單例（`WeaponManager`、`ModManager`、`AgentManager`、`ResearchManager`、`MissionManager`）成為 `GameSession` 或呼叫端持有的一般結構，以參數傳入。

## 後果

- 方法簽名比 C++ 長，存取欄位要多寫一次 `self.peds[id]`。換來的是借用規則在編譯期成立，執行期不會 panic。
- id 為 `u16`，與 C++ 物件的 `id_` 欄位同寬；arena 索引與 C++ 容器索引一致，對拍時可直接比對。

## 補充：任務外的武器與物件 id（2026-12-09）

C++ 的 `WeaponInstance` 在任務外由 `Agent`（冷凍艙裡的幹員）持有，任務開始時 `PedManager::initOurAgent` 把指標移給行人，任務結束時 `GameController::transferAgentToCryoChamber` 用 `transferWeapons` 移回。

1. `WeaponInstance` 是值型別（`Clone`）。任務外放在 `Agent::weapons: Vec<WeaponInstance>`。
2. 任務開始時把值推進 `Mission::weapons`，行人只持有 `WeaponId`。任務結束時把行人身上的武器複製回 `Agent`，arena 隨任務整個丟棄，不必刪單一元素。
3. C++ 物件的 `id_` 來自全域計數器（例如 `weaponIdCnt`），與 arena 索引不同。Rust 把它保留成物件欄位 `obj_id`，計數器放在 `GameSession` 持有的 `IdCounters`，以參數傳入建立函式。對拍比對的是 `obj_id`。
4. `WeaponHolder` 分兩半：幹員的庫存（`Vec<WeaponInstance>` 的增刪、重量）放在 `model/weapon_holder.rs` 給 `Agent` 用；行人的選取邏輯（`selectWeapon`、`selectShootingWeaponWithSameTypeFirst` 等）以 `WeaponId` 操作，寫成 `impl Mission`。
