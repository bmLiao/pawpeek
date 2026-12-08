---
description: 讓桌寵離開（下次開新的 Claude Code 對話時會再出現）
---

依執行指令用的 shell 選一段，**整段照抄、不要改寫或拆開**（它會自己找到桌寵程式；不要另外搜尋路徑）：

- bash / zsh / Git Bash（macOS、Linux，或 Windows 上的 Claude Code）：

```
p="${CLAUDE_PLUGIN_ROOT}/bin/pawpeek"; [ -x "$p" ] || p=$(head -n 1 "$HOME/Documents/.pawpeek/pawpeek-path.txt" 2>/dev/null); if [ -n "$p" ] && [ -e "$p" ]; then "$p" --quit; else echo "找不到桌寵程式：先開一次 Claude Code 或 Copilot 對話讓桌寵出現過，再試一次。"; fi
```

- PowerShell（Windows 的 VS Code Copilot 等）：

```
$p = @('${CLAUDE_PLUGIN_ROOT}', $env:CLAUDE_PLUGIN_ROOT) | Where-Object { $_ } | ForEach-Object { Join-Path $_ 'bin\pawpeek.exe' } | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1; if (-not $p) { $p = Get-Content -LiteralPath (Join-Path ([Environment]::GetFolderPath('MyDocuments')) '.pawpeek\pawpeek-path.txt') -Encoding UTF8 -TotalCount 1 -ErrorAction SilentlyContinue }; if ($p -and (Test-Path -LiteralPath $p)) { & $p --quit } else { '找不到桌寵程式：先開一次 Claude Code 或 Copilot 對話讓桌寵出現過，再試一次。' }
```

執行完只用一句繁體中文轉述指令輸出的結果，不要做其他事。
