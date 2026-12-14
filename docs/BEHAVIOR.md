# PawPeek 動作與說話規格

> 這份文件是寵物「什麼時候做什麼動作、說什麼話」的**唯一規格**。
> 修改狀態、動畫、泡泡、台詞、互動（拖曳 / 單擊 / 雙擊 / 縮放）、自言自語、更新提醒等相關程式前先讀這份，
> 改完把變動同步回來（含「變更紀錄」）。程式與文件不一致時，以使用者確認過的這份規格為準，再修程式。

## 0. 總覽

細節見後面各章；這裡把狀態、循環與寵物的變化集中成一頁。

### 0.1 狀態總表

| 狀態 | 前端名稱 | 怎麼進入 | 怎麼離開 | 主動畫（列・格數・一輪） | 進入時說 | 停留時的台詞 | 自言自語時的動作 | 單擊時的動作 | 優先 |
|------|---------|---------|---------|------------------------|---------|-------------|----------------|-------------|------|
| 待機 | `idle` | `Stop`、`SessionStart`、`Notification`（idle_prompt）、30 分鐘逾時、拖曳放開 | 任何 hook 狀態改變；按住寵物 | `idle`・0・6 格・約 6.6 秒（慢速） | 從工作中回來：`done`；從其他狀態回來：`chatter.idle`；剛啟動：不說（接打招呼）；拖曳回來：不說 | 無持久台詞 | 隨機 `jumping` / `waving` / `review`（＋圖上有的 `look9` / `look10`） 5 秒 | 隨機 `waving` / `jumping` / `waiting` / `review`（＋圖上有的 `look9` / `look10`） 2 秒 | 5（最低） |
| 拖曳中 | `dragging` | 待機時按住 >150ms 或開始移動；非待機時按著直到轉回待機 | 放開後播完這一輪跑步動畫 → 待機；hook 狀態改變 → 直接切過去 | 往右 `running-right`・1、往左 `running-left`・2，8 格・約 1.06 秒 | `chatter.dragging`（持久） | 同左，一直顯示 | 不說 | 不會發生（按著就是拖曳） | 屬於待機底下 |
| 工作中 | `running` | `UserPromptSubmit`、`PreToolUse`、`PostToolUse`、`PreCompact`、未中斷的 `PostToolUseFailure` | 其他 hook；30 分鐘沒事件 → 待機 | `running`・7・6 格・0.82 秒 | `state_bubble.running`（持久） | 持久台詞；自言自語 `chatter.running` 暫時蓋過 4 秒 | 不換動作 | 只說話 | 4 |
| 等待確認 | `waiting` | `PermissionRequest`、`Notification`（permission_prompt / elicitation_dialog） | 其他 hook；30 分鐘沒事件 → 待機 | `waiting`・6・6 格・約 1.0 秒 | `state_bubble.need_confirm`（持久） | 同上，`chatter.waiting` | 不換動作 | 只說話 | 1（最高） |
| 工具出錯 | `review` | `StopFailure`（rate_limit、server_error、未知） | 其他 hook；30 分鐘沒事件 → 待機 | `review`・8・6 格・約 1.0 秒 | `state_bubble.tool_error`（持久） | 同上，`chatter.review` | 不換動作 | 只說話 | 3 |
| 嚴重錯誤 | `failed` | `StopFailure`（認證、帳單、模型、invalid_request 等） | 只有下一次 hook 事件（不逾時） | `failed`・5・8 格・約 1.2 秒 | `state_bubble.error_final`（持久） | 同上，`chatter.failed` | 不換動作 | 只說話 | 2 |

- 「優先」是多對話合併時的順序，數字小的贏。
- 所有狀態都能雙擊（`dblclick.*` 暫時 3 秒）與 `[` / `]` 縮放（特殊 1.5 秒）。
- 每次換動畫至少停 800ms，期間只保留最後一個切換。
- `running-right` / `running-left`（列 1 / 2）只用在拖曳中。

### 0.2 狀態之間怎麼切換

```mermaid
stateDiagram-v2
    [*] --> 待機: 啟動（打招呼）
    待機 --> 工作中: UserPromptSubmit / PreToolUse
    工作中 --> 待機: Stop（說 done）
    工作中 --> 等待確認: PermissionRequest
    等待確認 --> 工作中: 使用者確認後繼續
    工作中 --> 工具出錯: StopFailure（暫時性）
    工作中 --> 嚴重錯誤: StopFailure（認證 / 帳單…）
    工具出錯 --> 工作中: 重新送出
    嚴重錯誤 --> 工作中: 重新送出
    工作中 --> 待機: 30 分鐘沒事件
    等待確認 --> 待機: 30 分鐘沒事件
    工具出錯 --> 待機: 30 分鐘沒事件
    待機 --> 拖曳中: 按住寵物
    拖曳中 --> 待機: 放開，播完這一輪（不說話）
    拖曳中 --> 工作中: hook 狀態改變
```

- 圖上只畫常見路徑；實際上任何 hook 狀態都能直接切到任何狀態（依 §1.1 的觸發）。
- 非待機時按住寵物：只移動視窗，保留原動畫；轉回待機時若還按著，直接進拖曳中。

### 0.3 各狀態內部的循環

每個狀態都是「主動畫一直循環」，中間被小動作或台詞暫時插入，結束後回到主動畫。

**待機**

```
idle 循環 ──┬─ 自言自語（滿 20 秒後每 10 秒擲骰）→ jumping / waving / review 其一 5 秒 ─┐
            ├─ 單擊 → waving / jumping / waiting / review 其一 2 秒（期間不接受單擊）──┤
            ├─ 按住 → 拖曳中：running-right / running-left（依方向）→ 放開播完一輪 ──┤
            └──────────────────────────────────────────────────────────────────── 回 idle 循環
```

**工作中 / 等待確認 / 工具出錯 / 嚴重錯誤**

```
主動畫循環 + 持久台詞 ──┬─ 自言自語 → 換成 chatter.<狀態> 4 秒，動畫不變 ─┐
                        ├─ 單擊 → chatter.<狀態> 4 秒，動畫不變 ──────────┤
                        └──────────────────────── 回到持久台詞（不重打字）
```

**自言自語的頻率**（所有狀態共用，拖曳中與特殊泡泡期間不說）

| 停留時間 | 每 10 秒說話機率 |
|---------|----------------|
| 0～20 秒 | 不說 |
| 20 秒～5 分鐘 | 40% |
| 5～30 分鐘 | 15% |
| 30 分鐘～2 小時 | 5% |
| 超過 2 小時 | 不說 |

兩句之間至少隔 20 秒。

### 0.4 寵物的變化一覽

| 類別 | 變化 | 何時發生 |
|------|------|---------|
| 動畫 | 切換主動畫 | 狀態改變（§1） |
| 動畫 | 插入小動作 | 待機自言自語 5 秒、待機單擊 2 秒 |
| 動畫 | 拖曳換方向 | 拖曳中往左 / 往右移動 ≥6px，換 `running-left` / `running-right` |
| 外觀 | 縮放 | `[` / `]` |
| 外觀 | 換皮膚 | F1 面板（§3.5）、`/set-skin`、`/skin`、啟動時讀 `PET_SKIN` |
| 泡泡 | 閉嘴模式 | F2 開關：只留需要使用者操作或通知的台詞，記住設定（§3.7） |
| 外觀 | 小寵物 | F3 開關：右下角三隻同皮膚小寵物排成三角形；待機各自動作，其他狀態跟主體一致（§3.6） |
| 位置 | 移動視窗 | 拖曳（任何狀態都能移動） |
| 泡泡・特殊 | 打招呼 / 告別 / 縮放 / 外觀 / 更新提醒 | §3.4；會擋住其他台詞 |
| 泡泡・暫時 | 進入待機的一句、自言自語、單擊、雙擊 | 3～4 秒後回持久台詞或淡出 |
| 泡泡・持久 | `state_bubble.*`、拖曳台詞 | 一直顯示到狀態改變 |
| 泡泡・資料夾 | 第一行 `📁 資料夾` | 完成、等待確認、出錯時，知道是哪個對話就加（§3.1.1） |
| 面板 | F1 換外觀 / F4 快捷鍵說明 / Esc 離開 | 同鍵開關，一次一個（§3.5） |

## 1. 狀態

### 1.1 Claude Code 狀態（hook → 狀態機）

hook 事件的對應在 `src/hook.rs`，多對話合併在 `src/state.rs`，前端狀態名稱由 `src/daemon.rs` 的 `state_name` 轉換。

| 狀態 | 前端名稱 | 觸發 | 動畫 | 持久台詞（`state_bubble`） |
|------|---------|------|------|---------------------------|
| 待機 | `idle` | `Stop`、`SessionStart`、`Notification`（idle_prompt 等）、逾時重置 | `idle` | 無 |
| 工作中 | `running` | `UserPromptSubmit`、`PreToolUse`、`PostToolUse`、`PreCompact`、未中斷的 `PostToolUseFailure` | `running` | `running` |
| 等待確認 | `waiting` | `PermissionRequest`、`Notification`（permission_prompt / elicitation_dialog） | `waiting` | `need_confirm` |
| 工具出錯 | `review` | `StopFailure`（rate_limit、server_error、未知錯誤） | `review` | `tool_error` |
| 嚴重錯誤 | `failed` | `StopFailure`（認證、帳單、模型、invalid_request 等） | `failed` | `error_final` |

- 多對話時取最高優先：`等待確認 > 嚴重錯誤 > 工具出錯 > 工作中 > 待機`。
- **等待確認怎麼解除**（那個對話）：
  - 選選項 / 允許：工具有結果時解除（`PostToolUse`，或對話紀錄先寫入工具結果）→ 工作中。允許後工具跑很久時，跑完才解除（按允許的當下 Claude Code 不送事件）。
  - 按 Esc 取消：Claude Code **不送任何事件**，只在對話紀錄（hook 的 `transcript_path`）寫入 `[Request interrupted by user…]`。等待確認時每秒檢查新增的內容，看到就 → 待機（`StateMachine::poll_transcripts`）。沒有 `transcript_path` 的 agent（Copilot）不偵測。
  - 送出新訊息（`UserPromptSubmit`）、其他任何事件、`SessionEnd`：照一般對應。
  - 點一下寵物：清掉目前這則提示，見下方「待確認名單」。
- **待確認名單**：每個要求確認的對話依先後排隊，泡泡只顯示**最早那一個**（資料夾名稱見 §3.1.1）；它解除後換下一個，重新說一次 `need_confirm`；名單空了才回到其他狀態。已在等的對話再送一次確認事件（例如 `PermissionRequest` 後又來 `Notification`）不改順序。
  - 點一下寵物（等待確認時）：那個對話回到確認前的狀態（通常是工作中），換下一則。仍繼續看它的對話紀錄，之後按 Esc 會轉成待機。
- 工作中 / 等待確認 / 工具出錯超過 30 分鐘沒有任何事件，自動回到待機（`STALE_TIMEOUT`）；嚴重錯誤保留到下一次操作。
- 對話結束：收到 `SessionEnd`，或（Windows / macOS）執行 hook 的 agent 程序已經結束（每 5 秒檢查，見下方 Copilot 一節）。
- **只在程式關掉才離開**（Windows / macOS）：對話結束不等於離開。寵物記下每個對話的 agent 程序（Claude Code CLI 是 `claude.exe`（macOS 為 `claude` 或 `node`）、VS Code Copilot 是 `copilot-runtime.exe`（macOS 為 `copilot-runtime`）、Copilot CLI 是 `node.exe`），**沒有對話、而且這些程式都關掉了**才告別、離開（`StateMachine::update_exit`、`lingering`）。
  - 例：VS Code 開新聊天（舊聊天送 `SessionEnd`）→ 不離開；關掉 VS Code → 5 秒內離開。
  - 例：Claude Code CLI 打 `/exit` 或一次性模式（`-p`）跑完 → `claude.exe` 本身結束，算程式關掉 → 離開。
  - 找不到 agent 的對話（Windows / macOS / Linux 以外、程序鏈斷掉）結束時，維持「對話數變 0 就離開」。
  - 手動離開：Esc 面板的「👋 離開」或 `/pawpeek:quit`。
  - 手動叫出：`/pawpeek:show` 或在終端機執行 `pawpeek --show`（不用送訊息給 agent、不花 token）。沒在跑就啟動（也解除手動離開）；已經在跑就把寵物叫回來（見 §10）。這樣叫出的寵物沒有對話，會一直留著，直到按 Esc 離開，或之後有對話開始又結束、所有 agent 也都關掉。
  - **啟動檔**：桌寵（正式版）啟動時，在「文件」下的 `.pawpeek/`（與 `.env` 同一層）放一個點兩下就等於 `pawpeek --show` 的檔案：Windows `叫出桌寵.cmd`、macOS `叫出桌寵.command`（其他系統不產生）。給找不到插件執行檔的人（特別是只用 VS Code Copilot 的人）。見 `src/launcher.rs`。
  - **執行檔位置檔**：同時在 `.pawpeek/` 寫 `pawpeek-path.txt`（第一行執行檔完整路徑、第二行版本，UTF-8；所有系統都寫）。覆寫規則同啟動檔（測試版與 `target/` 底下不寫；不存在、記錄的執行檔不見了、或版本較新才覆寫）。
  - **斜線指令**（`commands/*.md`）：同時給 sh（bash / zsh / Git Bash）與 PowerShell 兩種寫法，由 agent 依自己的 shell 選一段照抄。先用插件路徑（Claude Code 會代換 `${CLAUDE_PLUGIN_ROOT}`；PowerShell 也看同名環境變數，Windows 用 `bin\pawpeek.exe`），找不到再讀 `pawpeek-path.txt`。VS Code Copilot 不代換 `${CLAUDE_PLUGIN_ROOT}`，靠後者；所以桌寵要先出現過一次（任何對話的 hook 或啟動檔），Copilot 的斜線指令才找得到程式。
    - 內容寫死目前執行檔的完整路徑（Windows 拿掉 `\\?\` 長路徑前綴，`~/.copilot/hooks/pawpeek.json` 也一樣；網路路徑保持原樣）；檔案裡的 `pawpeek-launcher <版本>` 記錄寫入的版本。更新規則同 `~/.copilot/hooks/pawpeek.json`：檔案不存在、記錄的執行檔不見了、或自己的版本比較新才覆寫；同版不同路徑不互相覆蓋；測試版與 `target/` 底下的執行檔不寫。`--setup-copilot` 時一律改寫成指向這次的執行檔。
    - 執行檔不見了（插件更新後舊資料夾被清掉）：印出提示（Windows 停在「按任意鍵」），不叫出寵物；下次任何對話叫醒新版桌寵時檔案會自動更新。
    - Windows：批次檔只用 ASCII（註解與提示訊息為英文，路徑中的使用者資料夾寫成 `%USERPROFILE%`），不切換代碼頁——cmd.exe 邊讀邊跑，檔案含中文又中途 `chcp 65001` 會讀錯行、把註解後半段當指令執行。只有路徑在使用者資料夾以外且含非 ASCII 字元時才加 `chcp 65001`。執行時會短暫出現命令列視窗。macOS：Finder 點兩下會開「終端機」執行，跑完視窗留著（終端機的預設行為）。
    - **開機自動叫出由使用者自己設定**，桌寵不會自動登記開機啟動：Windows 把捷徑放進 `shell:startup`；macOS 在「系統設定 → 一般 → 登入項目」加入。刪掉檔案下次桌寵啟動會再產生。

#### GitHub Copilot（🧪 測試中，尚未正式支援）

VS Code Copilot 與 Copilot CLI 會載入同一份 `hooks/hooks.json`（Claude 格式插件）。

**VS Code 內建 Copilot 視窗（agent host，背後是 `copilot-runtime`）不讀插件的 `hooks.json`**，只讀使用者層級的 `~/.copilot/hooks/*.json`（Windows：`%USERPROFILE%\.copilot\hooks\`）與專案的 `.github/hooks/`、`.claude/settings.json`。所以 PawPeek 另外維護 `~/.copilot/hooks/pawpeek.json`（見 `src/copilot_hooks.rs`）：

- 內容 = 插件 `hooks.json` 的事件與設定，指令改成直接呼叫本機執行檔：`command`（macOS，Copilot 以 `/bin/bash` 執行）、`powershell`（Windows）。
- 指令先檢查執行檔還在不在，不在就讀掉 stdin、結束碼 0（插件更新後舊版本資料夾被清掉時，不能擋下 Copilot 的工具呼叫）。
- 指令結尾的 `# pawpeek-hooks <版本>` 記錄寫入的版本。桌寵（正式版）啟動時自動寫入 / 更新：檔案不存在、記錄的執行檔不見了、或自己的版本比較新才覆寫；同版不同路徑不互相覆蓋。測試版、以及 repo `target/` 底下編出的執行檔不寫（避免開發時蓋掉已安裝插件的路徑）。
- 手動：`pawpeek --setup-copilot` 一律寫入（給只用 Copilot、沒有 Claude Code 叫醒桌寵的人）；`pawpeek --remove-copilot` 刪檔並在 `.env` 記 `COPILOT_HOOKS=off`，之後不再自動寫入。
- 實測（macOS，VS Code 1.148）：`SessionStart` → `UserPromptSubmit` → `PreToolUse` / `permissionRequest` / `PostToolUse` → `Stop`，資料為 snake_case（`Stop` 也帶 `transcript_path`）；執行 hook 的上層程序直接是 `copilot-runtime`，VS Code 開著就一直在，所以完成後寵物不會離開，關掉 VS Code 才離開。
- **「Copilot 結束」的定義 = `copilot-runtime` 程序結束**（實際上就是結束 VS Code：macOS ⌘Q、Windows 關掉最後一個視窗）。待機、關聊天面板、開新聊天、關掉其中一個視窗、重新載入視窗都不算（所有視窗共用同一支 `copilot-runtime`，重新載入也不會重開）；單一聊天收到 `SessionEnd` 只讓對話數減一。所以 VS Code 開著時，即使沒有聊天，寵物也會留著。
- 已知：同時用 `copilot plugin install` 裝了插件的 Copilot CLI 可能每個事件收到兩次（尚未實測；以對話 ID 計數，預期不影響狀態）。組織以 managed settings 限制 hooks（`allowManagedHooksOnly` / `disableAllHooks`）時無效。大部分事件送的是與 Claude Code 相容的 snake_case 資料，對應與上表相同；差異如下（Copilot CLI 實測）：

| Copilot 事件 | 資料格式 | 狀態 | 說明 |
|-------------|---------|------|------|
| 2026-12-02 | Windows 啟動檔 `叫出桌寵.cmd` 改為純 ASCII（英文訊息、`%USERPROFILE%`），修正中文註解被當指令執行、出現 `is not recognized` 的錯誤 |
| `SessionStart`（`source` 為 `new` / `resume`…） | 相容 | 開始（打招呼） | matcher 加了 `new` |
| `UserPromptSubmit`、`PreToolUse`、`PostToolUse`、`PostToolUseFailure`、`PreCompact` | 相容 | 工作中 | |
| `permissionRequest` | 原生（`hookName`、`sessionId`） | 工作中 | **每次工具呼叫前都會送**，不代表跳出確認框，所以不算等待確認 |
| `notification`（`permission_prompt` / `elicitation_dialog`） | 原生 | 等待確認 | 預期才是真正的確認框訊號（尚未實測） |
| `Stop` | 相容 | 待機（完成） | Copilot CLI `-p` 模式結束時偶爾收不到 |
| `ErrorOccurred` | 相容 | `recoverable` 為 false → 嚴重錯誤；其他 → 工具出錯 | Copilot 沒有 `StopFailure` |
| `SessionEnd` | 相容 | 結束（告別） | VS Code：開新聊天時會對被取代的舊聊天送出 |

- VS Code Copilot（從本機資料夾載入插件實測）：`SessionStart` → `UserPromptSubmit` → `PreToolUse` / `permissionRequest` / `PostToolUse` → `Stop`，完成時會回到待機，動作切換與 Claude Code 相同。
- **agent 結束就當作對話結束**（Windows / macOS）：hook 會附上執行它的 agent 程序 PID（往上跳過 powershell、cmd、sh、bash、zsh 等殼層，例如 `claude.exe`、VS Code 的 `copilot-runtime.exe`、Copilot CLI 的 `node.exe`；macOS 用 `ps` 查程序表與啟動時間、`kill(pid, 0)` 判斷是否還在）。桌寵記下 PID 與啟動時間，**每 5 秒檢查一次**，程序不在了就把它的對話當作收到 `SessionEnd`；已經沒有對話、只剩程式開著的 agent 也一起檢查，全部關掉才告別、離開（見上方「只在程式關掉才離開」）。關掉 VS Code 或終端機時常常不會送 `SessionEnd`，靠這個收尾。見 `src/agent.rs`、`StateMachine::end_dead_agents`。
- **結束事件不啟動桌寵**：桌寵沒在跑時收到 `SessionEnd`，hook 直接忽略（沒在跑就代表沒有要結束的對話）。否則會為了轉交結束事件把桌寵叫起來，它發現沒有對話又馬上離開，多閃一次。見 `src/main.rs` `read_stdin_and_send`。

- hook 指令：Claude Code 用 `command`（sh 啟動器），Copilot 在 Windows 用 `powershell` 欄位直接執行 `pawpeek.exe`；Copilot 不支援 `args`。
- Copilot 的 `PreToolUse` hook **失敗會擋下工具呼叫**，所以 hook 模式在任何情況下都要結束碼 0、stdout 不輸出（含不支援的作業系統）。
- 測試方式見 [PLUGIN.md](../PLUGIN.md)「用真的 agent 測試 hook」。
- Copilot 把 hook 放進不允許脫離的 Job Object，hook 結束就連同子程序一起關掉（實測：寵物每個 hook 出現一次、1～8 秒後消失）。
  所以常駐程式的啟動順序是：脫離 Job（`CREATE_BREAKAWAY_FROM_JOB`，Claude Code 用這個）→ 不允許時請 WMI 代為啟動（Copilot，寵物約晚 3 秒出現）→ 都不行才用一般方式。見 `src/daemon.rs` `start_detached_daemon`。

### 1.2 前端狀態

| 狀態 | 說明 | 動畫 |
|------|------|------|
| 上表五種 | 跟著 Claude Code 狀態 | 見上表 |
| `dragging`（拖曳中） | 只能從待機進入，見 §4 | 依滑鼠左右方向播 `running-right` / `running-left` |

### 1.3 動畫列（spritesheet 8 欄 × 9 或 11 列）

| 動畫 | 列 | 用途 |
|------|----|------|
| `idle` | 0 | 待機 |
| `running-right` / `running-left` | 1 / 2 | 拖曳中往右 / 往左 |
| `waving` | 3 | 待機自言自語、單擊的小動作 |
| `jumping` | 4 | 待機自言自語、單擊的小動作 |
| `failed` | 5 | 嚴重錯誤 |
| `waiting` | 6 | 等待確認；單擊的小動作 |
| `running` | 7 | 工作中 |
| `review` | 8 | 工具出錯；待機自言自語、單擊的小動作 |
| `look9` / `look10` | 9 / 10 | 只有 11 列的圖（1536×2288）才有；該列有圖時加入待機的小動作（自言自語、單擊、小寵物），沒有就不用。每格 150ms |

- 每個動作至少播 800ms（`MIN_HOLD_MS`），期間的切換只保留最後一個，避免閃爍。
- **格數自動偵測**：載入外觀圖時，每列從右往左找最後一個有圖（不透明）的格子，該列就播到那一格（最多 8 格），讓自訂外觀能用更多連續格。§0 狀態表裡的格數是程式預設（`STATES`），只在偵測不到（整列空白或讀不到像素）時使用；內建外觀（吉祥物狐狸，`assets/default_spritesheet.webp`）實際每列格數是 8、8、8、6、8、6、6、8、8。
  - 每格時間不變，最後一格用原本的 `last`；格數變多一輪就變長。待機例外：格數和預設不同時，一輪總長不變（約 6.6 秒），平均分給每格。
  - 換外觀後立刻用新格數重播目前動作（有排隊中的切換時交給它）。

## 2. 泡泡的三層

高的會擋住低的。實作在 `src/bubble.rs` 的 `speech`。

| 層 | 內容 | 顯示方式 | API |
|----|------|---------|-----|
| **特殊**（最高） | 打招呼、告別、縮放提示、外觀提示、更新提醒 | 只顯示一次；期間暫時台詞、持久台詞都不顯示（狀態動畫照常切換，持久台詞等特殊結束後才補上） | `speech.special(text, ms, untilChange)` |
| **暫時** | 進入待機的一句、自言自語、單擊、雙擊 | 時間到後回到持久台詞或淡出 | `speech.say(text, ms)` |
| **持久** | 工作中等狀態的 `state_bubble`、拖曳台詞 | 一直顯示到狀態改變 | `speech.enter(base, entry)` |

### 2.1 顯示效果

- 出現：淡入後逐字打字（45ms／字），打完後 1 秒掃光第一次，之後每 7 秒掃一輪（一輪 2.5 秒、從左到右；emoji 保留原本彩色，不被掃光染白）。不掃的時候文字靜止（持續掃光每幀都要重畫，WebView2 約吃 40% 一顆核心）。結尾是 `...` / `…` 的文字改成點點動畫。
- 換句話：舊泡泡先淡出（200ms），再淡入新泡泡打字。
- 消失：淡出（200ms）。
- 回到持久台詞（暫時台詞結束後）：直接顯示完整文字，不重打。
- 陰影只用泡泡 / 面板自己的 CSS 陰影。macOS 關閉系統視窗陰影（透明視窗的系統陰影會快取舊輪廓，在泡泡外殘留一圈外框）；Windows 無此問題、不變。

## 3. 說話條件

### 3.1 切換狀態一定說一句

| 進入的狀態 | 說什麼 | 層 |
|-----------|-------|----|
| 工作中 / 等待確認 / 工具出錯 / 嚴重錯誤 | `state_bubble.<狀態>` | 持久 |
| 待機（從工作中回來） | `done` 隨機一句（有資料夾名稱時第一行加 `folder.tag`，見 §3.1.1） | 暫時 4 秒 |
| 待機（從其他狀態回來） | `chatter.idle` 隨機一句 | 暫時 4 秒 |
| 待機（剛啟動） | 不說（打招呼會接著出現） | — |
| 拖曳中 | `chatter.dragging` 隨機一句 | 持久 |
| 拖曳中 → 待機 | 不說（拖曳屬於待機底下的動作） | — |

- 切換狀態時，正在說的暫時台詞立刻停下，自言自語重新計時。
- 閉嘴模式（F2）下工作中、拖曳中、從其他狀態回到待機都不說，見 §3.7。

#### 3.1.1 顯示是哪個資料夾的對話

多個對話（例如 VS Code 與終端機各開一個）同時在跑時，用來分辨是哪個專案完成或在等你。

- 來源：hook 資料的 `cwd`，取最後一層資料夾名稱（`C:\work\pawpeek` → `pawpeek`）。每個對話各自記住（`src/state.rs` `folder_name`）。
- **等待確認**：一律顯示待確認名單的第一個（§1.1），換下一則時跟著換、重新顯示。
- **其他狀態（哪個對話）**：合併狀態改變的那一刻決定（`StateMachine::update_current_state`）：
  1. 觸發這次事件的對話正處於新狀態 → 用它（例如 B 要求確認 → B）。
  2. 否則處於新狀態的對話只有一個 → 用那個（例如 B 完成後回到工作中，工作中的是 A → A）。
  3. 都分不出來（例如逾時一起回到待機、好幾個對話同狀態）或沒有 `cwd` → 不顯示。
- **顯示在哪**：泡泡**第一行**加 `folder.tag`（預設 `📁 {folder}`），只用在：
  - 完成：工作中 → 待機的 `done` 那一句。
  - 等待確認、工具出錯、嚴重錯誤的持久台詞（自言自語 / 單擊的暫時台詞蓋過後，回到持久台詞時仍帶著）。
  - 工作中、其他回到待機的情況不顯示。
- `folder.tag` 清空就完全不顯示。
- 只顯示文字，**一律不搶焦點、不切換視窗**。

### 3.2 自言自語：停留在同一個狀態才會說（不限待機）

- 從進入狀態起滿 20 秒後，每 10 秒擲一次。
- 機率：停留 5 分鐘內 40%、30 分鐘內 15%、之後 5%；停留超過 2 小時不再說。
- 兩句之間至少隔 20 秒（進入狀態那一刻也算一句）。
- 台詞取 `chatter.<狀態>`，暫時 4 秒；待機時另外隨機做 `jumping` / `waving` / `review`（＋圖上有的 `look9` / `look10`） 其中一個動作 5 秒。
- 不說的時候：拖曳中、特殊泡泡顯示中（含更新提醒）。
- **閉嘴模式**（F2，§3.7）：照常擲骰與計時，待機的小動作照做，**只是不冒泡泡**。

### 3.3 互動

| 操作 | 條件 | 說什麼 | 動作 |
|------|------|-------|------|
| 單擊（等你確認時） | 放開後 250ms 內沒有第二下 | 不說；清掉目前這則待確認提示，換下一則或回到其他狀態（§1.1 待確認名單） | 無 |
| 單擊 | 等你確認以外的狀態；放開後 250ms 內沒有第二下才算單擊（避免雙擊時先冒出單擊台詞）；特殊泡泡顯示中不說 | `chatter.<目前狀態>` 隨機一句（拖曳中視為待機），暫時 4 秒 | 待機時隨機 `waving` / `jumping` / `waiting` / `review`（＋圖上有的 `look9` / `look10`） 2 秒，期間不接受下一次單擊 |
| 雙擊 | 任何狀態；會取消等待中的單擊；特殊泡泡顯示中不說 | `dblclick.<狀態>`（對話數與狀態），暫時 3 秒 | 無 |
| `[` / `]` 縮放 | 點過寵物取得焦點後；在 F1 面板輸入框打字時不算 | `zoom.changed`，特殊 1.5 秒 | 無 |
| F1 | 點過寵物取得焦點後 | 不說；開關換外觀面板，見 §3.5 | 無 |
| F2 | 點過寵物取得焦點後 | 不說；開關閉嘴模式，見 §3.7 | 無 |
| F3 | 點過寵物取得焦點後 | 打開說 `minis.on`、關閉說 `minis.off`（隨機一句），暫時 3 秒；特殊泡泡顯示中不說；見 §3.6 | 無 |
| F4 | 點過寵物取得焦點後 | 不說；開關快捷鍵說明，見 §3.5 | 無 |
| Esc | 點過寵物取得焦點後；輸入法選字中不算 | 不說；其他面板開著時關閉它，否則開關離開面板，見 §3.5 | 無 |
| F5 / Ctrl+R | — | 沒有作用：瀏覽器快捷鍵（重新整理、尋找、列印等）全部關閉，避免重新整理讓寵物狀態歸零；輸入框的複製貼上不受影響 | 無 |
| 拖曳 | 見 §4 | | |

### 3.4 特殊泡泡

| 內容 | 觸發 | 時間 |
|------|------|------|
| 打招呼 `greeting` | 對話數從 0 變多，或待機中有新對話加入 | 3 秒 |
| 告別 `goodbye` | 要離開時：沒有對話、程式也都關掉（§1.1；嚴重錯誤時不說） | 4 秒 |
| 縮放 `zoom.changed` | `[` / `]` | 1.5 秒 |
| 外觀：讀圖失敗 `skin.image_error` | 啟動時 `PET_SKIN` 圖片讀不到 | 4 秒 |
| 外觀：下載中 / 完成 / 找不到 / 網路錯誤 | 從 Petdex 下載外觀 | 5 / 3 / 4 / 4 秒 |
| 外觀：切換完成 `skin.changed` 等 | `/set-skin`、`/skin`、F1 面板 | 3～4 秒 |
| 外觀：F1 面板失敗 `panel.not_found` / `network_error` / `bad_image` / `save_error` | F1 面板輸入的外觀換不成（保留目前外觀） | 4 秒 |
| 更新提醒 `update.available` | 見 §5 | 直到狀態改變 |

- 新的特殊泡泡會直接取代正在顯示的特殊泡泡。

### 3.5 面板（F1 換外觀 / F4 快捷鍵說明 / Esc 離開）

共通規則：

- **開關**：點過寵物取得焦點後按對應的鍵打開，**同一個鍵再按一次關閉**。面板上**沒有 ✕ 關閉鈕**。
- **一次只開一個**：開著一個時按另一個面板的鍵，直接換成那一個。
- **Esc**：F1 / F4 面板開著時按 Esc 是關閉它（不會接著開離開面板）；沒有面板時打開離開面板；離開面板開著時再按關閉。
- **位置**：放在泡泡的位置（寵物上方；靠近螢幕頂端時在下方），外框與泡泡相同。面板開著時泡泡先藏起來，關閉後照常顯示。
- **視窗大小**：面板比預留空間大時視窗跟著長大（寵物位置不動）。macOS 關閉面板時縮回原本大小，泡泡方向跟著重新判斷；Windows 不縮回（縮放視窗時 WebView2 會晚一兩幀重繪，寵物會閃一下）。
- 面板算在可點範圍內（§4.1），但在面板上按不會拖曳、也不觸發單擊 / 雙擊。
- 實作：前端 `togglePanel('skin' | 'help' | 'quit')`（`src/webview.rs`，`body` 的 `data-panel` 決定顯示哪個）。

**F1 換外觀**（輸入框一行，下面一行並排兩個按鈕：左「Petdex」、右「匯入」；沒有縮放、沒有離開）：

- 輸入框：輸入 Petdex 寵物名稱（也接受圖片路徑或 `default`），按 Enter 送出，**送出後面板立刻關閉**；空白不送出。打開時游標自動在輸入框。
- 「📁 匯入」按鈕（`panel.import`）：跳出選檔視窗（與 `/skin` 相同流程），**按下後面板關閉**。
- 「🌐 Petdex」按鈕（`panel.petdex`）：用預設瀏覽器開 <https://petdex.dev/>，**按下後面板關閉**。送 `openPetdex` 給主程式，網址固定在 `src/daemon.rs` `PETDEX_URL`（前端不帶網址）。
- **內建文字改短時**：使用者檔案裡還是舊預設的欄位（沒自己改過）啟動時會換成新預設，改過的不動；對照表在 `src/config.rs` `OLD_DEFAULTS`（例如 `panel.import` 舊預設「📁 匯入自訂外觀…」）。
- **輸入名稱的結果**：本機已有就直接換；沒有就從 Petdex 下載，`skin.downloading` 一直顯示到下載結束，成功顯示 `skin.installed`。找不到、網路錯誤、圖片不符時**保留目前外觀、不改 `.env`**，顯示 `panel.*` 提示 4 秒。
- 送 `setSkin` / `importSkin` 給主程式；換外觀在 `src/daemon.rs` `set_skin_from_panel`。

**F4 快捷鍵說明**：

- 標題 `help.title`，同一列右上角顯示目前版本號（`v1.3.11` 這種格式，取自 `Cargo.toml`，不能自訂）；下面是兩欄的說明表，來自 `help.keys`（`"按鍵": "說明"`，依檔案順序一行一列；可自行增刪改）。只有說明、沒有按鈕。
- 舊版的 `help.text`（單一多行字串）不再讀取；使用者檔案升級後會補上 `help.keys`，舊的 `help.text` 留著不用。

**Esc 離開**：

- 標題 `panel.quit_title`，一個「👋 離開」按鈕（`panel.quit`，滑過提示 `panel.quit_hint`）。
- 按下：讓寵物離開，與 `/pawpeek:quit` 相同（不說告別、立刻結束；之後只有新對話開始 `SessionStart` 或執行 `pawpeek --show` 才會再出現）。Copilot 也可以用 `/pawpeek:quit`（見 §1.1「斜線指令」）。
- 只按 Esc 不會離開，一定要點按鈕。

### 3.6 小寵物（F3）

- **F3** 開關：在寵物右下角、**寵物圖層上方**疊三隻小寵物（寬高為寵物方框的 28%），同一個鍵再按一次關閉。小寵物本身不說話、沒有泡泡，不影響面板；打開 / 關閉時主體說一句 `minis.on` / `minis.off`（暫時 3 秒，特殊泡泡顯示中不說）。
- **站位**：在寵物右下角排成**三角形**，每次打開時 ▲（上一下二）/ ▼（上二下一）輪流（第一次隨機），各隻再隨機偏移 ±4%。三角中心約在寵物寬度 83%（右下角偏內）、上排頂在寵物高度 64%、下排 78%（底部略低於寵物底邊）；同排兩隻中心距 32%（寬度 28%），上下排斜向**稍微重疊**，下排疊在上排前面。都在視窗預留的空白內，跟著 `[` / `]` 一起縮放。
- **動作**：
  - **主體待機**：三隻各自播（從隨機一格開始，不同步）。主體做小動作（自言自語 5 秒、單擊 2 秒）時，三隻各換一個**不同的**動作（`jumping` / `waving` / `review` / `waiting`（＋圖上有的 `look9` / `look10`） 隨機分配）同樣長度；另外每 4 秒每隻有 15% 機率自己做個小動作 2～4 秒。
  - **主體在其他狀態**（工作中、等待確認、工具出錯、嚴重錯誤、拖曳中）：三隻和主體畫同一格，動作一致（拖曳中也跟著播左右跑步）。
  - 皮膚永遠和主體相同（換外觀一起換）。
- 小寵物算在視窗形狀內（§4.1），按在上面等於按在寵物上（拖曳、單擊、雙擊）。
- 不記住開關：重新啟動後是關的。
- 實作：`src/webview.rs` `MINIS_JS`（`toggleMinis`、`setMinisFollow` 由 `enterMode` 呼叫、`minisAction` 由 `playAction` 呼叫；`body.minis`、`#minis` 裡三個 canvas）。

### 3.7 閉嘴模式（F2）

- **F2** 開關（所有平台），點過寵物取得焦點後可用。**切換時不說話**。預設關；狀態**會記住**（`<資料夾>/data/quiet`，`1` = 開，沒有檔案 = 關），重開沿用。
- 原則：只說需要使用者操作或通知的內容，以及使用者主動操作的回應。

| 台詞 | 閉嘴模式 |
|------|---------|
| 等待確認、工具出錯、嚴重錯誤的持久台詞（含資料夾名稱） | 說 |
| 完成 `done`（工作中 → 待機） | 說 |
| 更新提醒、外觀提示（下載、切換、失敗） | 說 |
| 單擊、雙擊、縮放提示、打招呼 / 告別 | 說 |
| 工作中的持久台詞 `state_bubble.running` | **不說** |
| 拖曳台詞 `chatter.dragging` | **不說** |
| 自言自語（§3.2） | **不說**（小動作照做） |
| 從其他狀態回到待機的 `chatter.idle` | **不說** |
| F3 小寵物登場 / 退場 `minis.on` / `minis.off` | **不說** |

- 在工作中或拖曳中切換：持久台詞立刻收起 / 顯示（`speech.setBase`，不打斷正在顯示的特殊與暫時台詞，它們結束後才換）。
- 實作：前端 `window.__quiet`、`toggleQuiet`、`modeBase`（`src/webview.rs` `CONTROLLER_JS`），主程式 `load_quiet` / `save_quiet`（`src/daemon.rs`）。

## 4. 拖曳

- **進入**：在可點範圍（§4.1，寵物方框與顯示中的泡泡）按住超過 150ms，或一開始移動，就進入拖曳（比 150ms 短就放開算單擊）。
  - 待機時：切到「拖曳中」，播跑步動畫並說 `chatter.dragging`（持久）。
- **方向**：依滑鼠水平方向播 `running-right`（往右，也是剛開始拖曳時的預設）或 `running-left`（往左）；動畫本身就分左右，畫面不鏡像。
  - 同方向累積移動超過 6px 才換方向（避免手抖左右閃）；停下來保持最後的方向；只上下移動不換方向。
  - 換方向立刻切換動畫，不受 800ms 最短停留限制。
  - 非待機時：可以移動，但保留原本狀態的動畫與台詞；**轉回待機時若仍按著，直接接上拖曳**。
- **放開**：拖曳動作**完整播完這一輪**才回待機，回待機不說話；拖曳台詞隨之淡出。
- Claude 狀態在拖曳中改變（例如開始工作）：直接切到新狀態，拖曳結束。
- **兩個平台走同一套拖曳**（前端 `mousedown` 送 `dragStart`、`mousemove` 送 `move` → 原生端移動視窗；放開送 `savePos` 記住位置）。
  - **視窗跟著原生游標移動**（`src/daemon.rs` `native_cursor`）：前端算的 `dx/dy` 是 CSS 像素，只用來判斷方向、是否算拖曳（>2px），不拿來移動視窗（拿不到原生游標時才備用）。縮放不是 100% 的螢幕（Windows 125% / 150%、macOS Retina）也完整跟上滑鼠。
    - **Windows：按住的點固定在游標底下**。按下時前端記下按在寵物上的哪一點（相對寵物左上角，CSS 像素），每則 `move` 帶上這一點目前在視窗內的位置（`ax/ay`；泡泡出現 / 消失會改變寵物在視窗內的位置，每次重算）；原生端把視窗放在 `GetCursorPos`（實體像素，tao 已設 per-monitor DPI aware）− 這一點 × 縮放比例。跨到縮放比例不同的螢幕時，Windows 會自動改視窗大小與位置，用絕對位置才不會跳開；移過去縮放比例變了就用新比例再對一次。
    - Windows 換縮放比例後，視窗形狀（§4.1）先還原成整個視窗，請前端重新回報矩形，用新比例重裁。
    - **macOS：依游標位移搬視窗**。`dragStart` 記下 `NSEvent mouseLocation`（點），每則 `move` 把與上一次的位移加到視窗 frame（`move_window_by`），直接在點座標上搬、不經縮放比例換算；macOS 換螢幕不會改視窗的點大小，不會跳。`savePos` 時清掉。
  - **換到縮放比例不同的螢幕後位置不跳**（兩個平台）：寵物（不含泡泡）的視窗大小以實體像素記，連同當時的縮放比例（`src/daemon.rs` `FrameState`），讀取時換算成目前的比例。否則 Retina ↔ 1x、Windows 100% ↔ 150% 之間拖過去後，泡泡出現 / 消失重算視窗位置、放開存位置時會用舊大小算寵物在視窗裡的位置，寵物會跳一截。
    - 不用 tao 的 `drag_window()`：Windows 會進入系統移動迴圈，網頁收不到 mouseup，拖曳動畫與單擊判斷會壞。
  - macOS 不用系統的「拖曳視窗背景」（`setMovableByWindowBackground` 關掉）：系統拖曳會把視窗頂端擋在選單列下方，寵物拉不到螢幕上方。改由程式設定位置，並把視窗的 `constrainFrameRect:toScreen:` 換成原樣回傳（`mac_disable_frame_constraint`；AppKit 程式設定位置時也會呼叫它，預設只限制頂端、不限制底部），上下都能拖出螢幕邊緣。
  - macOS 視窗沒焦點時第一下點擊預設只用來取得焦點、不傳進網頁（要點兩次才能拖）→ WebView 設 `with_accept_first_mouse(true)`，第一下就能拖曳 / 單擊。
  - macOS 移動 / 改變視窗大小一律**當下同步設定**（`src/daemon.rs` `set_window_pos`、`mac_set_frame`，直接呼叫 `setFrame:display:`）：tao 的 `set_outer_position` / `set_inner_size` 在 macOS 是排進佇列稍後才執行，接連拖曳或開泡泡 / F1、F4 面板時會讀到舊位置，寵物上下飄移。Windows 照原本用 tao。
  - macOS 讀視窗大小用外框（`outer_size`，`src/daemon.rs` `content_rect`）：tao 的 `inner_size` 讀的是被 wry WebView 取代掉的 view，永遠是初始大小，用它計算會讓寵物每次改大小就往旁邊跑、F1～F4 面板被裁切。

- **出現時不搶焦點**（兩個平台）：寵物出現時不會搶走正在操作的視窗焦點，點過寵物才取得焦點（之後快捷鍵可用）。
  - Windows：視窗先隱藏、以不啟用方式顯示（`WS_EX_NOACTIVATE`），WebView2 建立時也不取得焦點。
- **置頂**（Windows）：除了建立視窗時設 always on top，顯示後再同步設一次 `HWND_TOPMOST`（`force_topmost`，不搶焦點）；每 10 秒的檢查（§10.1）發現 `WS_EX_TOPMOST` 掉了就補回並記一筆。macOS 用視窗層級（建立時設定）。
  - macOS：啟動時不把程式拉到前景（`set_activate_ignoring_other_apps(false)`），視窗用 `orderFrontRegardless` 顯示。

## 4.1 可點範圍

- 視窗只保留寵物矩形（`.pet`，192×208 比例、含縮放）、F3 小寵物（開著時，§3.6）與**顯示中的泡泡**（含尾巴，外擴 9px）；預留給泡泡的其餘透明空間一律穿透，點到底下的視窗。
- **可拖曳區 = 可點區 = 視窗形狀**：擋住滑鼠的地方都能拖曳、單擊、雙擊，不會有「擋住但沒反應」的地方。泡泡顯示時，按在泡泡上也等於按在寵物上（前端 `inHitArea` 用同一份矩形判斷）。
- 做法：前端 `reportHitRects`（`CONTROLLER_JS`）回報矩形（`hitRects`，視窗內 CSS 像素；變動才送，用 ResizeObserver 加每 100ms 檢查），原生端用 `SetWindowRgn` 把視窗裁成這些矩形（`src/daemon.rs` `set_hit_region`）。
- 視窗因泡泡或縮放改變大小時，先還原成整個視窗，等前端重新回報，避免寵物被舊形狀裁到。
- 限制：看得到的地方一定會擋滑鼠。不能用 `WS_EX_LAYERED | WS_EX_TRANSPARENT` 做「看得到但穿透」：這個視窗是 NOREDIRECTIONBITMAP（透明背景需要，拿掉會變白底），變成 layered 後畫面會停住、寵物消失（建立時就設或中途設都一樣）。
- 還沒收到矩形（剛啟動）時整個視窗可點。

**macOS**（與 Windows 不同）：

- 可點範圍 = 寵物方框 + F3 小寵物 + 面板，**泡泡不算**：泡泡照常顯示，但滑鼠穿透到底下的視窗，按在泡泡上不會拖曳、單擊、雙擊。
- 做法：視窗照常整個畫出來；主程式每 50ms 看滑鼠位置（`NSEvent mouseLocation`），在前端回報的矩形外就 `setIgnoresMouseEvents: YES`（`src/daemon.rs` `mac_update_mouse_passthrough`）。**按著滑鼠鍵時不切換**（拖曳中游標可能跑出範圍）。
- 前端 `reportHitRects` 在 macOS 不加泡泡；WebKit 的 `getBoundingClientRect` 在 `body` 有 `zoom` 時可能回傳未乘 zoom 的值，用 100px 探針（`hitScale`）換算成視窗內 CSS 像素。
- Windows 做不到「看得到但穿透」（見上方限制），所以 Windows 的泡泡仍算在可點範圍內。

## 5. 更新提醒

- 桌寵**每次啟動**時檢查一次（啟動 5 秒後讀 GitHub 上的 `bin/VERSION`），比目前版本新才提醒；`.env` 設 `UPDATE_CHECK=off` 關閉。
- 在**第一次待機**時以特殊泡泡顯示；啟動時正在工作就先暫存，等第一次回到待機。
- 顯示期間：待機的自言自語暫停；單擊、雙擊不顯示。
- **狀態改變（含開始拖曳）就結束**，這次執行不再出現；下次啟動會再檢查、再提醒。

## 6. 台詞來源（`messages.json`）

使用者的檔案在「文件」下的 `.pawpeek/messages.json`。陣列會隨機挑一句。

桌寵**每次啟動**時依兩種情況處理這個檔案（`src/config.rs` `ensure_files`）：

| 情況 | 處理 |
|------|------|
| 檔案不存在 | 用內建預設（`assets/messages.json`）產生一份 |
| 檔案已存在 | **只補上缺的 key**（遞迴比對每一層），寫回檔案；使用者改過的值、型別（字串 / 陣列）一律保留，**不會整個還原**；原本的欄位順序保留，新 key 接在同一層最後面 |

- 檔案裡不放註解；欄位與 `{參數}` 的說明寫在 `README.md`〈自訂台詞〉。舊版範本最上層的 `_說明` 啟動時會從使用者檔案移除（只移除這個 key）。
- **新增或改動 `{參數}` 時**：同步更新下表與 `README.md`〈自訂台詞〉。
- 沒有缺 key、也沒有舊 `_說明` 要移除就不寫檔。檔案格式錯誤（不是合法 JSON）時不動它，讀取時改用內建預設。
- 讀取時仍會在記憶體裡用內建預設補齊（檔案寫不進去也不會缺字）。
- **新增台詞時**：只要把新 key 加進 `assets/messages.json`，使用者升級後下次啟動就會自動補進他的檔案，不用另外處理。改掉或刪掉既有 key 不會同步（使用者檔案裡的舊 key 會留著、不再讀取）。

| 欄位 | 用途 |
|------|------|
| `state_bubble.running / need_confirm / tool_error / error_final` | 各狀態的持久台詞 |
| `chatter.idle / running / waiting / review / failed / dragging` | 各狀態的自言自語與單擊台詞；`dragging` 是拖曳台詞 |
| `done` | 工作完成回到待機 |
| `greeting` / `goodbye` | 打招呼 / 告別 |
| `dblclick.*` | 雙擊回報（`{count}`、`{state}`） |
| `zoom.changed` | 縮放提示（`{scale}`） |
| `update.available` | 更新提醒（`{latest}`、`{current}`） |
| `skin.*` / `import.*` | 外觀相關提示與對話框 |
| `minis.on / off` | F3 小寵物登場 / 退場時說的一句（§3.6） |
| `panel.*` | F1 換外觀面板的文字（輸入框提示、按鈕）與失敗提示；`quit_title` / `quit` / `quit_hint` 是 Esc 離開面板 |
| `help.title / keys` | F4 快捷鍵說明：標題、說明表（`"按鍵": "說明"`） |
| `folder.tag` | 資料夾名稱（`{folder}`），放在完成 / 等待確認 / 出錯泡泡的第一行；清空不顯示（§3.1.1） |
| `state_label.*` | 雙擊時 `{state}` 顯示的狀態名稱 |

舊版的 `idle`、`click_head`、`click_body`、`drag` 已併入 `chatter`，不再讀取。

## 7. 程式位置

| 內容 | 位置 |
|------|------|
| hook 事件 → 狀態 | `src/hook.rs` `map_hook_event` |
| 多對話合併、優先順序、逾時 | `src/state.rs` |
| agent 程序偵測（結束就當作對話結束） | `src/agent.rs` |
| `messages.json` 產生 / 補缺的 key | `src/config.rs` `ensure_files` |
| 「叫出桌寵」啟動檔（`文件/.pawpeek/`） | `src/launcher.rs` |
| 狀態通知、特殊泡泡、打招呼 / 告別、更新檢查 | `src/daemon.rs`（`onHookState`、`speech.special`、`queueUpdate`） |
| 泡泡三層、淡入淡出、打字、掃光 | `src/bubble.rs`（`speech`、CSS） |
| 前端狀態、拖曳、單擊、雙擊、自言自語、更新提醒排隊 | `src/webview.rs` `CONTROLLER_JS` |
| 動畫定義與播放 | `src/webview.rs`（`STATES`、`play`、`afterCycle`） |
| 預設台詞 | `assets/messages.json` |
| 診斷紀錄 | `src/applog.rs`；寫入點與 `--show` 救回在 `src/daemon.rs`（`window_diag`、`Watch`、`Show`、`Revive`） |

## 9. 測試版標示

- **測試版**（debug build，`cargo build`）在寵物下方顯示不會消失的 `DEMO`（大寫，外框與泡泡相同：深色底、細邊框、陰影、膠囊圓角），用來分辨正在跑的是不是測試版。
- 位置在寵物方框**內的底部**，置中；不擴大可點範圍（方框外的東西必須算進視窗形狀才畫得出來，見 §4.1）。
- **正式版**（`cargo build --release`，打包與 CI 用的）一律不顯示。
- 這行字不受狀態、泡泡、單擊影響，也不觸發寵物的互動（`pointer-events: none`）。實作在 `src/webview.rs` `build_page` 的 `demo_label`（`cfg!(debug_assertions)`）。
- 要驗證新改動請用 `cargo build` 的測試版跑；`--release` 的結果不會有這行字。
- 測試版預設用 **47391** 埠（正式版 47390），可以和已安裝的正式版同時開著、各收各的事件；環境變數 `PAWPEEK_PORT` 或常駐程式參數 `--port` 可再指定。

## 10. 診斷紀錄與叫回寵物

### 10.1 診斷紀錄

- 正式版、測試版都會寫，位置 `文件/.pawpeek/logs/pawpeek-YYYY-MM-DD.log`（本地日期，一天一個檔），每行 `時:分:秒.毫秒 [pid] 訊息`。
- **只保留最近 3 天**（含今天）：常駐程式啟動、或跨日後第一次寫入時，刪掉更舊的 `pawpeek-*.log`；其他檔案不動。
- 記錄的事件（只記錄、不改變寵物行為）：
  - 啟動（版本、系統、埠、執行檔路徑）、結束與原因（`--quit`、面板離開、沒有對話、視窗被關閉 / 銷毀、`--show` 重新啟動）。
  - 程式崩潰（panic）訊息；Windows WebView2 畫面程式失敗（種類、是否因此結束）。
  - 每 10 秒檢查一次，**有變化才記**：螢幕配置、寵物中心是否在任一螢幕上、視窗是否顯示；macOS 另記是否在目前桌面（Spaces）、是否被完全遮住、視窗層級、透明度；Windows 另記是否被縮小、是否置頂（`WS_EX_TOPMOST`，掉了會補回並記「置頂掉了，已補回」）。拖曳造成的位置變化不單獨記。
  - 畫面回應：每 10 秒請前端回一次 ping，10 秒內沒回記「畫面沒有回應」，恢復時記「畫面恢復回應」。
  - 檢查執行緒醒來時間隔超過 40 秒：記「暫停了約 N 秒」（系統睡眠 / 喚醒或很忙）。
  - 前端 JS 錯誤（`error`、`unhandledrejection`），每次啟動最多 50 則。
- 測試版另有 `pet-debug.log`（細節除錯，正式版不寫），兩者分開。

### 10.2 叫回寵物（`/pawpeek:show`、`pawpeek --show`）

- 沒在跑：啟動（同 §1.1）。
- 已經在跑：依序
  1. 記下當下視窗狀態，重新顯示並放到最上層（不搶焦點，macOS 用 `orderFrontRegardless`），重新設定置頂（Windows 同步呼叫 `SetWindowPos(HWND_TOPMOST)`；tao 的 `set_always_on_top(true)` 在旗標沒變時不會動作，救不回被蓋掉的置頂）。
  2. 寵物中心不在任何螢幕上：移到作用中視窗旁（找不到就主螢幕中央），並記住新位置。
  3. 請畫面回 ping：2 秒內有回就結束；沒回就重新載入寵物頁（狀態下一秒由輪詢重送）。
  4. 重新載入 3 秒後再 ping 一次，2 秒內還是沒回（畫面程式卡死）：開一個新的常駐程式並結束目前這個。新程式會等通訊埠放開（最多約 3 秒）。重新啟動後對話清單從頭累積，下一個 hook 送來才恢復狀態。
- 每一步都寫進診斷紀錄。
- 平台差異：macOS 換螢幕配置時目前不會自動把寵物拉回（Windows 收到 `WM_DISPLAYCHANGE` 會，見 `CheckOnScreen`），所以拔掉外接螢幕後寵物可能留在螢幕外，用 `--show` 叫回。

## 8. 變更紀錄

| 日期 | 變更 |
|------|------|
| 2026-12-14 | §4 Windows 拖曳改為「按住的點固定在游標底下」（原生游標 − 按住點 × 縮放比例），修正跨到縮放比例不同的螢幕時寵物跳離滑鼠；換縮放比例後重新裁切視窗形狀；寵物視窗大小連同縮放比例記錄、讀取時換算，修正兩個平台換螢幕後泡泡出現 / 消失時寵物跳位置；版本 1.3.25 |
| 2026-12-14 | §4 拖曳改為視窗跟著原生游標移動（Windows `GetCursorPos`、macOS `mouseLocation`），修正 Windows 縮放 125% / 150% 時寵物跟不上滑鼠、在縮放不同的螢幕間拖曳會跳；§4 / §10 Windows 顯示後與 `--show` 同步重設置頂，每 10 秒檢查置頂旗標、掉了補回並記錄；版本 1.3.24 |
| 2026-12-08 | §1.1 斜線指令改為 sh / PowerShell 兩種寫法，修正 Windows VS Code Copilot 執行 `/pawpeek:*` 時呼叫 sh 啟動器（非 `.exe`）、`${CLAUDE_PLUGIN_ROOT}` 未代換而找不到程式；新增 `文件/.pawpeek/pawpeek-path.txt` 記錄執行檔位置供備援；版本 1.3.23 |
| 2026-12-08 | 新增 §10：診斷紀錄 `文件/.pawpeek/logs/`（正式版也寫、保留 3 天，記啟動 / 結束原因、崩潰、螢幕與視窗變化、畫面回應、睡眠喚醒、前端錯誤）；`--show` 在已執行時改為把寵物叫回來（重新顯示、拉回螢幕、畫面沒回應就重新載入，仍沒回應就重新啟動）；新增 `/pawpeek:show`；版本 1.3.22 |
| 2026-12-01 | §1.3 內建狐狸外觀重排列：第 4 列（`jumping`）改放打瞌睡、第 5 列（嚴重錯誤）改放頭暈、第 6 列（等待確認）改放愛心、第 8 列（工具出錯）改放趴下；每列格數改為 8、8、8、6、8、6、6、8、8；版本 1.3.20 |
| 2026-12-01 | §1.1 Windows：寫進 `~/.copilot/hooks/pawpeek.json` 與「叫出桌寵」啟動檔的執行檔路徑拿掉長路徑前綴 `\\?\`（只處理磁碟路徑，網路路徑保持原樣），避免 Windows PowerShell 5.1、cmd、Git Bash 不認得而讓 hook 安靜失效；舊檔在新版啟動時自動重寫；版本 1.3.19 |
| 2026-12-01 | §6 預設台詞（`assets/messages.json`）配合預設狐狸外觀改成小狐狸口吻（尾巴、耳朵、嗅嗅、玩球、窩），但不寫明物種，換其他外觀也通用；已存在的使用者檔案照 §6 規則不覆蓋；版本 1.3.18 |
| 2026-12-01 | §1.3 / §0 / §3.2 / §3.3 / §3.6 第 9、10 列（`look9` / `look10`，只有 11 列的圖才有）原本載入但不播；改為該列有圖時加入待機的小動作（自言自語、單擊、小寵物）；版本 1.3.18 |
| 2026-12-01 | §1.1 Copilot：VS Code 內建 Copilot 視窗（agent host）不讀插件 hooks，改由桌寵維護 `~/.copilot/hooks/pawpeek.json`（啟動時自動寫入 / 更新，`--setup-copilot` / `--remove-copilot`、`.env` `COPILOT_HOOKS=off`）；修正此視窗無法叫醒寵物、生命週期不跟著 Copilot 的問題；明訂「Copilot 結束」= `copilot-runtime` 結束（VS Code 結束）；版本 1.3.15 |
| 2026-12-01 | §1.1 新增「叫出桌寵」啟動檔：桌寵啟動時在 `文件/.pawpeek/` 產生 `叫出桌寵.cmd`（Windows）/ `叫出桌寵.command`（macOS），點兩下等於 `pawpeek --show`，可自行加進開機啟動；版本 1.3.17 |
| 2026-12-01 | §1.1 新增 `pawpeek --show`：在終端機手動叫出寵物，不用送訊息給 agent；`target/` 底下的執行檔不自動寫入 `~/.copilot/hooks/pawpeek.json`；版本 1.3.16 |
| 2026-12-01 | 內建預設外觀改為吉祥物狐狸（取代 Petdex 水獺）；`PET_SKIN` 留空的使用者也會換成狐狸 |
| 2026-12-01 | §4 拖曳改播 `running-right` / `running-left`（依滑鼠方向，換方向立刻切換），不再用 `jumping` 水平鏡像；`jumping` 只剩待機小動作 |
| 2026-11-30 | 寵物出現時不搶焦點（macOS）：啟動時不把程式拉到前景（`set_activate_ignoring_other_apps(false)`），視窗用 `orderFrontRegardless` 顯示（不用 tao 會取得焦點的 `set_visible(true)`）；點過寵物才取得焦點。Windows 不變 |
| 2026-11-30 | §2.1 修正 macOS 泡泡外偶爾多一圈外框：關閉系統視窗陰影（Windows 不變） |
| 2026-11-30 | 新增 §3.7 F2 閉嘴模式（所有平台，預設關、記住設定；只留需要使用者操作或通知的台詞，加上單擊、雙擊、縮放、打招呼 / 告別；切換時不說話）；新增 `help.keys.F2`。§4.1 macOS 可點範圍改為寵物 + 小寵物 + 面板（泡泡穿透），用 `setIgnoresMouseEvents` 依滑鼠位置切換；Windows 不變 |
| 2026-11-30 | §4 macOS 改走與 Windows 相同的前端拖曳（不再用系統拖曳）：可拖到選單列上方、拖曳中有動畫與台詞、放開會記住位置；位移依縮放比例換算；macOS 視窗位置 / 大小改為同步設定，修正開泡泡或 F1 / F4 面板時寵物上下飄移；macOS 取消視窗頂端限制（`constrainFrameRect:toScreen:`），往上也能拖出螢幕；macOS 沒焦點時第一下點擊就能拖曳（`accept_first_mouse`）；macOS 讀視窗大小改用外框（tao 的 `inner_size` 永遠是初始大小，造成寵物位移與 F1～F4 面板被裁切）；macOS 關閉面板時視窗縮回原本大小（§3.5） |
| 2026-11-26 | §1.3 每列格數改成依外觀圖自動偵測（最多 8 格），表中格數只是偵測不到時的預設 |
| 2026-11-19 | §3.5 F4 快捷鍵說明面板右上角顯示版本號 |
| 2026-11-18 | macOS：補上「agent 程式關掉就結束對話 / 離開」偵測（原本只有 Windows）；F1 面板的 Petdex 按鈕改用 `open` 開瀏覽器；macOS 執行檔改為 universal（支援 Intel Mac） |
| 2026-11-18 | §3.6 F3 打開 / 關閉小寵物時說一句登場 / 退場台詞（暫時 3 秒）；新增 `minis.on` / `minis.off` |
| 2026-11-18 | 新增 §3.6 F3 小寵物：右下角三隻同皮膚小寵物（疊在寵物上方，三角形排列 ▲ / ▼ 輪流、稍微重疊）；主體待機時各自動作（主體小動作時三隻各換不同動作），其他狀態跟主體一致；不說話；§4.1 視窗形狀加入小寵物；`help.keys` 新增 `F3` |
| 2026-11-17 | §2.1 掃光從持續循環改為打完字 1 秒後掃第一次、之後每 7 秒一輪（降低 CPU / GPU 用量）；主程式事件迴圈改成有事件才醒（原本每 5ms 醒一次） |
| 2026-11-17 | §1.1 新增待確認名單：多個對話等確認時依先後顯示，解除一個換下一個（§3.1.1 等待確認改為顯示名單第一個）；按 Esc 取消確認時 Claude Code 不送事件，改看對話紀錄的「被使用者中斷」轉成待機；§3.3 等你確認時單擊改為清掉這則提示（其他狀態不變） |
| 2026-11-17 | §3.5 F1 換外觀面板新增「🌐 Petdex」按鈕，用預設瀏覽器開 https://petdex.dev/，和「📁 匯入」並排一行（Petdex 在左）（`panel.import` 從「📁 匯入自訂外觀…」改短，仍是舊預設的使用者檔案會自動換新）；新增 `panel.petdex` |
| 2026-11-17 | §3.5 F4 快捷鍵說明改成兩欄表格，內容來自 `messages.json` 的 `help.keys`（按鍵 → 說明）；`help.text` 不再使用 |
| 2026-11-17 | §3.3 關閉 WebView2 瀏覽器快捷鍵（F5 / Ctrl+R 重新整理、Ctrl+F、Ctrl+P 等），前端也擋 F5 / Ctrl+R（舊版 WebView2 備援） |
| 2026-11-17 | §6 `messages.json` 拿掉 `_說明` 註解，欄位與 `{參數}` 說明（含可用欄位）改寫在 `README.md`〈自訂台詞〉；已存在的使用者檔案啟動時移除 `_說明` |
| 2026-11-16 | §1.1 改為**只在程式關掉才離開**：對話結束（例如 VS Code 開新聊天）但 agent 程式還開著就不離開，沒有對話且程式都關掉才告別；原本是對話數變 0 就離開（從第一版沿用，2026-11-16 加上 agent 結束偵測後更容易消失）；§3.4 告別時機同步修改 |
| 2026-11-16 | 新增 §3.1.1：完成、等待確認、出錯的泡泡第一行顯示對話的資料夾名稱（hook 的 `cwd`，`folder.tag`），不搶焦點；§3.5 改為三個面板：F1 換外觀拿掉「離開」、新增 F4 快捷鍵說明、Esc 離開面板，同鍵再按關閉（拿掉 ✕ 關閉鈕）、一次只開一個；新增 `folder.tag`、`help.*`、`panel.quit_title`；`panel.close` 不再使用 |
| 2026-11-16 | §6 預設台詞（`assets/messages.json`）從兔子改成通用小動物，拿掉括號裡的動作描述（動作由外觀動畫表現）；`state_label.waving / jumping` 改為「打招呼」「開心中」。已存在的使用者檔案不會被覆蓋 |
| 2026-11-16 | agent 程序結束（沒送 `SessionEnd`）時，5 秒內把它的對話當作結束（Windows），§1.1 補充 |
| 2026-11-16 | §6 `messages.json`：檔案不存在就產生；已存在就只補缺的 key、保留使用者的值與順序（原本只在記憶體補，檔案不會更新） |
| 2026-11-16 | §3.5 F1 面板新增「👋 離開」按鈕（與 `/pawpeek:quit` 相同），面板改為三項；新增 `panel.quit` / `panel.quit_hint` |
| 2026-11-16 | 桌寵沒在跑時收到 `SessionEnd` 不再啟動桌寵（避免 VS Code 開新聊天時多閃一次）；VS Code Copilot 實測有 `Stop`，§1.1 補充；更新提醒 `update.available` 同時寫出 Claude Code 與 VS Code 的更新方式 |
| 2026-11-16 | 修正 Copilot 下寵物反覆出現又消失：常駐程式脫離 hook 的 Job Object（不允許時改由 WMI 代為啟動）；§1.1 Copilot 補充 |
| 2026-11-16 | 測試版（debug build）預設用 47391 埠，可和已安裝的正式版（47390）同時開、各收各的事件 |
| 2026-11-16 | 新增 §3.5 F1 換外觀面板：輸入 Petdex 名稱（Enter 送出後關閉）、匯入自訂外觀（按下後關閉）、F1 / ✕ / Esc 關閉；面板輸入時 `[` / `]` 不縮放；新增 `panel.*` 台詞 |
| 2026-11-16 | 寵物出現時不搶焦點（Windows）：視窗先隱藏、以不啟用方式顯示，WebView2 建立時也不取得焦點；點過寵物才取得焦點 |
| 2026-11-16 | 🧪 GitHub Copilot 支援（測試中）：§1.1 新增 Copilot 事件對應；hook 指令改成 `command` + `powershell`（不用 `args`）；新增 `ErrorOccurred`；Copilot 的 `permissionRequest` 視為工作中 |
| 2026-11-16 | 新增 §9 測試版標示：測試版（debug build）在寵物方框底部顯示不消失的 `DEMO`（泡泡外框），正式版不顯示 |
| 2026-11-16 | 可點範圍只限寵物矩形與顯示中的泡泡，預留的空白處滑鼠穿透到底下視窗（Windows）；拖曳、單擊、雙擊與可點範圍一致（泡泡上也能拖曳、點擊）；新增 §4.1 |
| 2026-11-11 | 掃光時 emoji 保留原本彩色（原本會變成白色剪影） |
| 2026-11-11 | 新增 §0 總覽：狀態總表、狀態切換圖、各狀態內部循環、寵物變化一覽（只整理文件，行為不變） |
| 2026-11-10 | 拖曳中的 `jumping` 依滑鼠左右方向水平翻轉；單擊等 250ms 確認不是雙擊 |
| 2026-11-10 | 建立本文件。說話改為三層（特殊 / 暫時 / 持久）；切換狀態一定說一句；自言自語不限待機；單擊依目前狀態說話；拖曳在按下時進入、放開等動作播完才回待機；換句話改為淡出；修正掃光隔輪重置；新增更新提醒；台詞改為 `chatter.<狀態>` |
