//! VS Code 內建 Copilot（agent host，背後是 `copilot-runtime`）不讀插件的 `hooks/hooks.json`，
//! 只讀使用者層級的 `~/.copilot/hooks/*.json`（Windows：`%USERPROFILE%\.copilot\hooks\`）。
//! 這裡負責產生與維護 `~/.copilot/hooks/pawpeek.json`，內容就是插件的 `hooks.json`，只把指令換成直接呼叫本機執行檔。
//!
//! - 桌寵啟動時（正式版）自動寫入 / 更新：`ensure_auto`
//! - 只用 Copilot 的使用者手動設定：`pawpeek --setup-copilot`；不要了：`pawpeek --remove-copilot`（`.env` 記下 `COPILOT_HOOKS=off`）
//!
//! 指令裡會先檢查執行檔還在不在，不在就吃掉 stdin 正常結束：
//! Copilot 的 PreToolUse hook 失敗會擋下工具呼叫，插件更新後舊版本資料夾被清掉時不能出錯。
//! 指令結尾的 `# pawpeek-hooks <版本>` 記錄是哪一版寫的，避免舊版桌寵把新版寫的路徑改回去。

use std::path::{Path, PathBuf};

const PLUGIN_HOOKS: &str = include_str!("../hooks/hooks.json");
const FILE_NAME: &str = "pawpeek.json";
const MARK: &str = "# pawpeek-hooks ";
/// `.env` 的開關：填 off 時不自動寫入
pub const ENV_KEY: &str = "COPILOT_HOOKS";

/// `~/.copilot/hooks/pawpeek.json`
pub fn hooks_file() -> Option<PathBuf> {
    home().map(|h| h.join(".copilot").join("hooks").join(FILE_NAME))
}

/// Copilot 用的家目錄：Windows 以 USERPROFILE 為準（Git Bash 等環境的 HOME 可能指向別處）
fn home() -> Option<PathBuf> {
    #[cfg(windows)]
    let v = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    #[cfg(not(windows))]
    let v = std::env::var_os("HOME");
    v.filter(|s| !s.is_empty()).map(PathBuf::from)
}

fn sh_quote(s: &str) -> String { format!("'{}'", s.replace('\'', "'\\''")) }
fn ps_quote(s: &str) -> String { format!("'{}'", s.replace('\'', "''")) }

/// macOS / Linux（`command` 欄位，經 sh 執行）
fn sh_command(exe: &str, version: &str) -> String {
    format!("p={}; if [ -x \"$p\" ]; then exec \"$p\" --hook; else cat >/dev/null; fi {MARK}{version}", sh_quote(exe))
}

/// Windows（`powershell` 欄位）
fn ps_command(exe: &str, version: &str) -> String {
    format!("$p = {}; if (Test-Path -LiteralPath $p) {{ & $p --hook }}; exit 0 {MARK}{version}", ps_quote(exe))
}

/// 產生檔案內容：插件的 hooks.json，每個 hook 的指令換成直接呼叫 `exe`
pub fn render(exe: &str, version: &str) -> String {
    let mut v: serde_json::Value = serde_json::from_str(PLUGIN_HOOKS).expect("hooks/hooks.json 格式錯誤");
    if let Some(events) = v.get_mut("hooks").and_then(|h| h.as_object_mut()) {
        for groups in events.values_mut().filter_map(|g| g.as_array_mut()) {
            for hook in groups.iter_mut().filter_map(|g| g.get_mut("hooks")).filter_map(|h| h.as_array_mut()).flatten() {
                if let Some(h) = hook.as_object_mut() {
                    h.insert("command".into(), sh_command(exe, version).into());
                    h.insert("powershell".into(), ps_command(exe, version).into());
                }
            }
        }
    }
    serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
}

/// 從既有檔案讀出 (寫入的版本, 指向的執行檔)；不是本程式寫的格式回傳 None
fn recorded(content: &str) -> Option<(String, String)> {
    let v: serde_json::Value = serde_json::from_str(content).ok()?;
    let cmd = v.get("hooks")?.as_object()?.values()
        .filter_map(|g| g.as_array()).flatten()
        .filter_map(|g| g.get("hooks")?.as_array()).flatten()
        .find_map(|h| h.get("command")?.as_str())?;
    let version = cmd.rsplit_once(MARK)?.1.trim().to_string();
    let rest = cmd.strip_prefix("p='")?;
    let end = rest.find("'; if [")?;
    Some((version, rest[..end].replace("'\\''", "'")))
}

pub(crate) fn parse_version(v: &str) -> Vec<u64> {
    v.split('.').map(|p| p.trim().parse().unwrap_or(0)).collect()
}

/// 自動更新時要不要覆寫既有檔案
fn should_write(existing: Option<&str>, desired: &str, version: &str, exists: impl Fn(&str) -> bool) -> bool {
    let Some(cur) = existing else { return true };
    if cur == desired { return false; }
    match recorded(cur) {
        None => true, // 不是本程式的格式（壞掉或手改）：重寫
        Some((v, exe)) => !exists(&exe) || parse_version(version) > parse_version(&v),
    }
}

fn write(path: &Path, content: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
    std::fs::write(path, content)
}

/// 執行檔是否在 cargo 的 `target/` 資料夾底下（開發中的編譯結果，不是安裝的插件）
pub(crate) fn is_build_output(exe: &str) -> bool {
    Path::new(exe).components().any(|c| c.as_os_str() == "target")
}

/// 這次執行的執行檔完整路徑（hook 檔與「叫出桌寵」啟動檔都用這個）
pub(crate) fn current_exe() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(strip_verbatim(&exe.canonicalize().unwrap_or(exe).to_string_lossy()))
}

/// Windows 的 canonicalize 會加長路徑前綴 `\\?\`（例如 `\\?\C:\Users\...`），
/// Windows PowerShell 5.1、cmd、Git Bash 不一定認得。磁碟路徑（`\\?\X:\`）拿掉前綴；
/// 網路路徑（`\\?\UNC\...`）等其他形式保持原樣。macOS 路徑不會有這個前綴，不受影響。
pub(crate) fn strip_verbatim(p: &str) -> String {
    if let Some(rest) = p.strip_prefix(r"\\?\") {
        let b = rest.as_bytes();
        if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
            return rest.to_string();
        }
    }
    p.to_string()
}

/// 桌寵啟動時呼叫：寫入或更新 `~/.copilot/hooks/pawpeek.json`。
/// 測試版（debug build）不寫，避免把 target/ 的路徑寫進使用者設定；`.env` 設 `COPILOT_HOOKS=off` 也不寫。
pub fn ensure_auto() {
    if cfg!(debug_assertions) { return; }
    let off = crate::config::load_env().get(ENV_KEY).map(|v| v.trim().eq_ignore_ascii_case("off")).unwrap_or(false);
    if off { return; }
    let (Some(path), Some(exe)) = (hooks_file(), current_exe()) else { return };
    // 開發時在 repo 用 cargo build --release 編出的執行檔（在 target/ 底下）也不寫，避免蓋掉已安裝插件的路徑
    if is_build_output(&exe) { return; }
    let version = env!("CARGO_PKG_VERSION");
    let desired = render(&exe, version);
    let existing = std::fs::read_to_string(&path).ok();
    if should_write(existing.as_deref(), &desired, version, |p| Path::new(p).is_file()) {
        let _ = write(&path, &desired);
    }
}

/// `--setup-copilot`：一律寫入（指向這次執行的執行檔），並取消 `COPILOT_HOOKS=off`
pub fn setup() -> Result<PathBuf, String> {
    let path = hooks_file().ok_or("找不到使用者家目錄")?;
    let exe = current_exe().ok_or("找不到執行檔路徑")?;
    write(&path, &render(&exe, env!("CARGO_PKG_VERSION"))).map_err(|e| format!("寫入 {} 失敗：{e}", path.display()))?;
    set_env_flag("")?;
    Ok(path)
}

/// `--remove-copilot`：刪掉檔案，並在 `.env` 記下 `COPILOT_HOOKS=off`（之後桌寵啟動不再自動寫入）
pub fn remove() -> Result<PathBuf, String> {
    let path = hooks_file().ok_or("找不到使用者家目錄")?;
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("刪除 {} 失敗：{e}", path.display())),
    }
    set_env_flag("off")?;
    Ok(path)
}

fn set_env_flag(value: &str) -> Result<(), String> {
    crate::config::ensure_files();
    let env_path = crate::config::app_dir().join(".env");
    let content = std::fs::read_to_string(&env_path).unwrap_or_else(|_| crate::config::DEFAULT_ENV.to_string());
    let current = crate::config::load_env().get(ENV_KEY).cloned().unwrap_or_default();
    if current.trim() == value && content.contains(ENV_KEY) { return Ok(()); }
    std::fs::write(&env_path, crate::config::set_env_value(&content, ENV_KEY, value))
        .map_err(|e| format!("寫入 {} 失敗：{e}", env_path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_keeps_every_plugin_event() {
        let out: serde_json::Value = serde_json::from_str(&render("/x/pawpeek-macos", "1.2.3")).unwrap();
        let plugin: serde_json::Value = serde_json::from_str(PLUGIN_HOOKS).unwrap();
        let keys = |v: &serde_json::Value| v["hooks"].as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys(&out), keys(&plugin));
        let h = &out["hooks"]["PreToolUse"][0]["hooks"][0];
        assert!(h["command"].as_str().unwrap().contains("exec \"$p\" --hook"));
        assert!(h["powershell"].as_str().unwrap().contains("Test-Path -LiteralPath $p"));
        assert!(!h["command"].as_str().unwrap().contains("CLAUDE_PLUGIN_ROOT"));
    }

    #[test]
    fn recorded_roundtrip_with_quotes() {
        let exe = "/Users/o'neil/My Plugins/pawpeek-macos";
        assert_eq!(recorded(&render(exe, "1.3.15")), Some(("1.3.15".into(), exe.into())));
        let win = r"C:\Users\o'neil\.claude\plugins\pawpeek.exe";
        assert_eq!(recorded(&render(win, "2.0.0")), Some(("2.0.0".into(), win.into())));
    }

    #[test]
    fn quoting() {
        assert_eq!(sh_quote("a'b"), r"'a'\''b'");
        assert_eq!(ps_quote("a'b"), "'a''b'");
    }

    #[test]
    fn write_rules() {
        let old = render("/old/pawpeek", "1.3.14");
        let new = render("/new/pawpeek", "1.3.15");
        let all = |_: &str| true;
        assert!(should_write(None, &new, "1.3.15", all));
        assert!(!should_write(Some(&new), &new, "1.3.15", all));
        // 新版蓋舊版
        assert!(should_write(Some(&old), &new, "1.3.15", all));
        // 舊版不蓋新版（新版執行檔還在）
        assert!(!should_write(Some(&new), &old, "1.3.14", all));
        // 同版不同路徑：不互相覆蓋
        assert!(!should_write(Some(&render("/a/pawpeek", "1.3.15")), &new, "1.3.15", all));
        // 記錄的執行檔不見了：就算比較舊也接手
        assert!(should_write(Some(&new), &old, "1.3.14", |p| p != "/new/pawpeek"));
        // 不認得的內容：重寫
        assert!(should_write(Some("{}"), &new, "1.3.15", all));
        assert!(parse_version("1.10.0") > parse_version("1.9.9"));
    }

    #[test]
    fn strip_verbatim_only_drive_paths() {
        assert_eq!(strip_verbatim(r"\\?\C:\Users\a\pawpeek.exe"), r"C:\Users\a\pawpeek.exe");
        assert_eq!(strip_verbatim(r"\\?\UNC\server\share\pawpeek.exe"), r"\\?\UNC\server\share\pawpeek.exe");
        assert_eq!(strip_verbatim(r"C:\Users\a\pawpeek.exe"), r"C:\Users\a\pawpeek.exe");
        assert_eq!(strip_verbatim("/Users/a/bin/pawpeek-macos"), "/Users/a/bin/pawpeek-macos");
        assert_eq!(strip_verbatim(r"\\?\C:"), r"\\?\C:");
    }

    #[test]
    fn build_output_is_skipped() {
        assert!(is_build_output("/Users/me/pawpeek/target/release/pawpeek"));
        assert!(is_build_output(r"C:\dev\pawpeek\target\release\pawpeek.exe") == cfg!(windows));
        assert!(!is_build_output("/Users/me/.claude/plugins/cache/pawpeek/pawpeek/1.3.15/bin/pawpeek-macos"));
        assert!(!is_build_output("/Users/me/targets/pawpeek"));
    }

    /// 測試用暫存資料夾（路徑含空白與單引號，順便測引號處理）
    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pawpeek hooks o'test {tag} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// 執行指令並從 stdin 餵資料，回傳結束碼
    fn run_with_stdin(mut cmd: std::process::Command, input: &str) -> i32 {
        use std::io::Write;
        let mut child = cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
            .spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        child.wait().unwrap().code().unwrap_or(-1)
    }

    const PAYLOAD: &str = r#"{"hook_event_name":"PreToolUse","session_id":"abc"}"#;

    /// macOS / Linux：照 Copilot 的方式（bash -c）執行產生的指令
    #[cfg(unix)]
    #[test]
    fn sh_command_runs_and_skips_missing() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("sh");
        let stub = dir.join("stub");
        let q = |name: &str| sh_quote(&dir.join(name).to_string_lossy());
        std::fs::write(&stub, format!("#!/bin/sh\necho \"$1\" > {}\ncat > {}\n", q("arg"), q("got"))).unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();

        let mut c = std::process::Command::new("/bin/bash");
        c.arg("-c").arg(sh_command(&stub.to_string_lossy(), "9.9.9"));
        assert_eq!(run_with_stdin(c, PAYLOAD), 0);
        assert_eq!(std::fs::read_to_string(dir.join("got")).unwrap(), PAYLOAD);
        assert_eq!(std::fs::read_to_string(dir.join("arg")).unwrap().trim(), "--hook");

        // 執行檔不在：結束碼 0（不能擋下 Copilot 的工具呼叫）
        let mut c = std::process::Command::new("/bin/bash");
        c.arg("-c").arg(sh_command(&dir.join("missing").to_string_lossy(), "9.9.9"));
        assert_eq!(run_with_stdin(c, PAYLOAD), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Windows：用 powershell -Command 執行產生的指令（本機沒有 Windows，靠 CI 的 windows-latest 驗證）。
    /// 同時跑插件 hooks.json 原本的寫法當對照：對照組失敗代表是測試環境的 stdin 傳法不同，不是這裡的指令有問題。
    #[cfg(windows)]
    #[test]
    fn ps_command_runs_and_skips_missing() {
        let dir = temp_dir("ps");
        let stub = dir.join("stub.cmd");
        std::fs::write(&stub, "@echo %1> \"%~dp0arg.txt\"\r\n@findstr \"^\" > \"%~dp0got.txt\"\r\n").unwrap();
        let ps = |script: String| {
            let mut c = std::process::Command::new("powershell.exe");
            c.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
            c
        };
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();

        // 對照組：插件原本的寫法
        let control = format!("& {} --hook", ps_quote(&stub.to_string_lossy()));
        assert_eq!(run_with_stdin(ps(control), PAYLOAD), 0);
        assert!(read("got.txt").contains(PAYLOAD), "對照組沒收到 stdin：{:?}", read("got.txt"));
        let _ = std::fs::remove_file(dir.join("got.txt"));
        let _ = std::fs::remove_file(dir.join("arg.txt"));

        // 產生的指令
        assert_eq!(run_with_stdin(ps(ps_command(&stub.to_string_lossy(), "9.9.9")), PAYLOAD), 0);
        assert!(read("got.txt").contains(PAYLOAD), "沒收到 stdin：{:?}", read("got.txt"));
        assert_eq!(read("arg.txt").trim(), "--hook");

        // 執行檔不在：結束碼 0
        assert_eq!(run_with_stdin(ps(ps_command(&dir.join("missing.exe").to_string_lossy(), "9.9.9")), PAYLOAD), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Windows：家目錄以 USERPROFILE 為準
    #[cfg(windows)]
    #[test]
    fn windows_hooks_file_under_userprofile() {
        let profile = std::env::var_os("USERPROFILE").unwrap();
        assert_eq!(hooks_file().unwrap(), PathBuf::from(profile).join(".copilot").join("hooks").join("pawpeek.json"));
    }
}
