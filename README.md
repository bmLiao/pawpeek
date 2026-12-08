# PawPeek 🐾

<img src="asset-processing/gifs/fox_row_6.gif" alt="PawPeek 吉祥物狐狸" width="160" align="right">

會探頭看你 AI 在忙什麼的桌寵。PawPeek 是 Claude Code 插件：桌面上一隻透明背景的小寵物，隨 Claude Code 的狀態換動作、冒泡泡說話。

> **🤖 AI 開發專案**：程式碼與文件由 AI（Anthropic Claude，透過 Claude Code）撰寫，想法、需求與測試回饋來自 BM.Liao。使用前請自行評估，有問題歡迎回報。

> **原出處**：fork 自 [Jedeiah/agent-critter](https://github.com/Jedeiah/agent-critter)（MIT），感謝原作者 chj 與 Agent Critter Contributors。原始版權聲明保留於 [LICENSE](LICENSE)。

## Demo

| 待機 | 工作中 | 等你確認 | 出錯 |
|:---:|:---:|:---:|:---:|
| <img src="asset-processing/gifs/fox_row_0.gif" alt="待機" width="112"> | <img src="asset-processing/gifs/fox_row_7.gif" alt="工作中" width="112"> | <img src="asset-processing/gifs/fox_row_6.gif" alt="等你確認" width="112"> | <img src="asset-processing/gifs/fox_row_8.gif" alt="出錯" width="112"> |
| **嚴重錯誤** | **拖曳** | **舔舔手** | **打瞌睡** |
| <img src="asset-processing/gifs/fox_row_5.gif" alt="嚴重錯誤" width="112"> | <img src="asset-processing/gifs/fox_row_1.gif" alt="拖曳" width="112"> | <img src="asset-processing/gifs/fox_row_3.gif" alt="舔舔手" width="112"> | <img src="asset-processing/gifs/fox_row_4.gif" alt="打瞌睡" width="112"> |

預設外觀是專案吉祥物狐狸，也可以換成任何 [Petdex](https://petdex.dev) 外觀或自己的圖。

## 特色

- 繁體中文介面，所有台詞都能在 `messages.json` 自訂
- 寵物頭上的打字泡泡，靠近螢幕上緣時自動改到下方
- 外觀可用 Petdex 名稱或本機圖片，本機沒有時自動下載
- 不搶焦點、不打斷全螢幕遊戲或影片
- 記住位置與大小，支援多螢幕與不同縮放比例

## 安裝

需求：[Claude Code](https://docs.claude.com/en/docs/claude-code)，以及 Windows 10/11 或 macOS（Apple Silicon / Intel）。

在 Claude Code 輸入：

```
/plugin marketplace add bmLiao/pawpeek
/plugin install pawpeek@pawpeek
/reload-plugins
```

或在終端機執行：

```sh
claude plugin marketplace add bmLiao/pawpeek
claude plugin install pawpeek@pawpeek
```

開一個新的 Claude Code 對話，桌寵出現在桌面上就是安裝成功。

### 更新

建議開啟自動更新：輸入 `/plugin` → **Marketplaces** → 選 `pawpeek` → **Enable auto-update**。看到「Plugin updated」時執行 `/reload-plugins`。

沒開也沒關係，有新版時桌寵會冒泡泡提醒。手動更新：

```
/plugin marketplace update pawpeek
/plugin update pawpeek@pawpeek
/reload-plugins
```

> 設了 `DISABLE_AUTOUPDATER=1` 或 `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` 時自動更新會停用，可另外設 `FORCE_AUTOUPDATE_PLUGINS=1` 保留插件更新。

### GitHub Copilot（🧪 測試中）

VS Code Copilot 與 Copilot CLI 可以載入同一個插件，Windows 上已可使用；macOS 已實測 VS Code 內建 Copilot 視窗（Windows 上的這個視窗待實測）。

- **VS Code**：設定開啟 `chat.plugins.enabled` →「Chat: Open Customizations」→ Configure Marketplaces → 加入 `bmLiao/pawpeek` → 安裝。更新時執行「Chat: Update Plugins」（和 Claude Code 是分開安裝、分開更新）。
- **VS Code 內建 Copilot 視窗**（新版 VS Code）不讀插件的 hook，改讀 `~/.copilot/hooks/`。桌寵啟動時會自動寫入 `~/.copilot/hooks/pawpeek.json`，所以只要用 Claude Code 叫出過一次桌寵就會生效。
  只用 Copilot 的話，手動執行一次插件裡的執行檔：macOS `bin/pawpeek --setup-copilot`、Windows `bin\pawpeek.exe --setup-copilot`，再開新的 Copilot 聊天。
  不想要：執行 `--remove-copilot`（之後不再自動加回），或在 `文件/.pawpeek/.env` 設 `COPILOT_HOOKS=off`。
- 新版 VS Code Copilot 也能用 `/pawpeek:show`、`/pawpeek:quit` 等斜線指令（需要桌寵出現過一次，見下方）；也可以用 **F1** 換外觀、**Esc** 讓寵物離開。
- 想先叫出寵物、不想為此送訊息（花 token）：點兩下「文件」資料夾裡 `.pawpeek/叫出桌寵.cmd`（macOS：`叫出桌寵.command`，`.pawpeek` 是隱藏資料夾，Finder 按 ⌘⇧. 顯示）。桌寵出現過一次就會產生這個檔案，只用 Copilot 的人執行 `--setup-copilot` 時也會產生。
  - 想開機就叫出：Windows 按 Win+R 輸入 `shell:startup`，把 `叫出桌寵.cmd` 的捷徑放進去；macOS 到「系統設定 → 一般 → 登入項目」加入 `叫出桌寵.command`。
  - 也可以在終端機直接執行插件裡的 `bin/pawpeek --show`（Windows：`bin\pawpeek.exe --show`）。
- 「等你確認」狀態還不支援。

### 寵物不見了？

執行 `/pawpeek:show`（或 `bin/pawpeek --show`）把寵物叫回來。想回報問題時，附上「文件」資料夾裡 `.pawpeek/logs/` 的紀錄檔（只保留最近 3 天），裡面有啟動 / 結束原因、螢幕變化與畫面有沒有回應。
- VS Code 更新後若跳出「Copilot's new agent runtime uses different formats and locations for some customizations」詢問要不要遷移：清單裡的 `pawpeek.json` 由桌寵自己維護，選忽略即可。

## 使用

| 操作 | 效果 |
|------|------|
| 單擊 | 說一句話；「等你確認」時清掉這則提示，換下一個等確認的對話 |
| 雙擊 | 顯示目前對話數與狀態 |
| 拖曳 | 移動位置 |
| `[` / `]` | 縮小 / 放大（0.5x～1.5x） |
| F1 | 換外觀：輸入 Petdex 名稱，或匯入自己的圖 |
| F2 | 閉嘴模式：只說需要你處理的事（等你確認、出錯、完成、更新提醒） |
| F3 | 小寵物：右下角多三隻同外觀的小寵物 |
| F4 | 快捷鍵說明 |
| Esc | 讓寵物離開（下次開新對話會再出現） |

鍵盤操作要先點一下寵物；同一個鍵再按一次關閉。所有對話的程式都關掉後，寵物會自己離開。

完成、等你確認、出錯的泡泡第一行會標出是哪個資料夾的對話（例如 `📁 pawpeek`）。

### 斜線指令

| 指令 | 說明 |
|------|------|
| `/skin` | 選一張圖匯入成外觀，預覽後確認 |
| `/set-skin [名稱\|路徑\|default]` | 切換外觀；不帶參數列出可用外觀 |
| `/quit` | 讓寵物離開 |
| `/show` | 叫出寵物；程式還在但寵物不見時也能叫回來 |

### 狀態

| Claude Code | 寵物 |
|-------------|------|
| 閒置 | 待機，偶爾自言自語 |
| 工作中 | 工作中動畫 |
| 等你確認（權限請求） | 等待動畫，提醒你回去處理 |
| 限流、伺服器錯誤 | 出錯動畫 |
| 認證、帳單、模型錯誤 | 嚴重錯誤動畫，留到你下一次操作 |

同時開多個對話時，顯示最需要注意的那個：等你確認 > 嚴重錯誤 > 出錯 > 工作中 > 閒置。對話停在同一狀態超過 30 分鐘沒動靜（例如直接關掉終端機），會自動回到閒置。

## 設定

設定在「文件」資料夾下的 `.pawpeek/`，第一次啟動時自動產生：

| 檔案 | 用途 |
|------|------|
| `.env` | `PET_SKIN=` 外觀（Petdex 名稱、圖片路徑，留空用預設）；`UPDATE_CHECK=off` 關閉新版提醒 |
| `messages.json` | 所有台詞 |
| `pets/` | 下載或匯入的外觀 |

自訂外觀的圖片格式：8 欄 × 9 或 11 列，每格 192×208（可等比例縮放），png 或 webp。11 列的圖多出的第 9、10 列會加進待機時隨機做的小動作（自言自語、單擊、小寵物），沒有這兩列也能用。

### 自訂台詞

改 `messages.json` 存檔，下次啟動生效。

- 陣列會隨機挑一句；字串和陣列可以互換。
- 刪掉的欄位改用預設值。
- 更新版本時會自動補上新欄位，你改過的內容不會被覆蓋。
- 已經有的台詞不會跟著新版的預設值更新；想換成新版預設台詞，刪掉 `messages.json`（或其中某個欄位），下次啟動會重新產生。

| 欄位 | 用途 |
|------|------|
| `state_bubble` | 各狀態一直顯示的台詞 |
| `chatter` | 各狀態的自言自語，單擊時也從這裡挑 |
| `done` | 工作完成時 |
| `greeting` / `goodbye` | 打招呼 / 告別 |
| `dblclick` | 雙擊回報 |
| `folder.tag` | 泡泡第一行的資料夾名稱，清空就不顯示 |
| `help` | F4 快捷鍵說明 |

台詞裡可以用 `{count}`（對話數）、`{state}`（狀態）、`{folder}`（資料夾）等參數，各欄位能用哪些見檔案內的預設值。

## 移除

```
/plugin uninstall pawpeek@pawpeek
```

要連設定一起清掉，刪除「文件」下的 `.pawpeek/` 與家目錄的 `.pawpeek/`。

## 致謝

- [Jedeiah/agent-critter](https://github.com/Jedeiah/agent-critter)：原始專案
- [Petdex](https://github.com/crafter-station/petdex)：外觀格式與社群外觀
- [wry](https://github.com/tauri-apps/wry)、[tao](https://github.com/tauri-apps/tao)：視窗與 WebView

想自己編譯或參與開發，請見 [PLUGIN.md](PLUGIN.md)。

## 授權

[MIT](LICENSE)，保留原專案版權聲明。

---

感謝匿名隊長提供專案專屬吉祥物（萌狐）。
