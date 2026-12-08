//! 在 `<文件>/.pawpeek/`（與 `.env` 同一層）放一個「叫出桌寵」的啟動檔，點兩下等於執行 `pawpeek --show`。
//! 給沒有斜線指令、不知道插件裝在哪的人（特別是只用 VS Code Copilot 的人）；想開機叫出就自己把它加進開機啟動。
//!
//! - Windows：`叫出桌寵.cmd`；macOS：`叫出桌寵.command`（其他系統不產生）
//! - 桌寵（正式版）啟動時、以及 `--setup-copilot` 時寫入 / 更新，規則同 `copilot_hooks`：
//!   檔案不存在、記錄的執行檔不見了、或自己的版本比較新才覆寫；測試版與 `target/` 底下的執行檔不寫。
//! - 檔案裡的 `pawpeek-launcher <版本>` 記錄是哪一版寫的。

use std::path::{Path, PathBuf};

const MARK: &str = "pawpeek-launcher ";

#[cfg(target_os = "windows")]
const FILE_NAME: Option<&str> = Some("叫出桌寵.cmd");
#[cfg(target_os = "macos")]
const FILE_NAME: Option<&str> = Some("叫出桌寵.command");
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const FILE_NAME: Option<&str> = None;

/// `<文件>/.pawpeek/叫出桌寵.cmd`（或 `.command`）；不支援的系統回傳 None
pub fn launcher_file() -> Option<PathBuf> {
    FILE_NAME.map(|n| crate::config::app_dir().join(n))
}

const USERPROFILE_VAR: &str = "%USERPROFILE%";

/// Windows 批次檔（CRLF、只用 ASCII、不切代碼頁）。
/// cmd.exe 邊讀邊跑、用位元組位置記下一行，檔案有中文又中途 `chcp 65001` 時位置會算錯，
/// 把某行的後半段當指令執行；所以註解與訊息都用英文，使用者資料夾換成 `%USERPROFILE%`。
/// 剩下的路徑仍有非 ASCII 字元（插件不在使用者資料夾底下）時才退回 `chcp 65001`。
pub fn render_cmd(exe: &str, version: &str) -> String {
    render_cmd_with(exe, version, std::env::var("USERPROFILE").ok().as_deref())
}

fn render_cmd_with(exe: &str, version: &str, userprofile: Option<&str>) -> String {
    let p = match userprofile.map(|u| u.trim_end_matches('\\')).filter(|u| !u.is_empty()) {
        Some(u) if exe.len() > u.len()
            && exe.is_char_boundary(u.len())
            && exe[..u.len()].eq_ignore_ascii_case(u)
            && exe[u.len()..].starts_with('\\') =>
        {
            format!("{USERPROFILE_VAR}{}", exe[u.len()..].replace('%', "%%"))
        }
        _ => exe.replace('%', "%%"),
    };
    let mut lines = vec!["@echo off".to_string()];
    if !p.is_ascii() { lines.push("chcp 65001 >nul".to_string()); }
    lines.extend([
        format!("rem {MARK}{version}"),
        "rem Show the PawPeek desktop pet. Generated and updated by PawPeek.".to_string(),
        "rem Start at login: Win+R, type shell:startup, put a shortcut to this file there.".to_string(),
        format!("set \"P={p}\""),
        "if exist \"%P%\" goto run".to_string(),
        "echo PawPeek executable not found: %P%".to_string(),
        "echo The plugin may have been updated. Start a Claude Code or Copilot chat once and this file will update itself.".to_string(),
        "pause".to_string(),
        "exit /b 1".to_string(),
        ":run".to_string(),
        "\"%P%\" --show".to_string(),
        "if errorlevel 1 pause".to_string(),
        String::new(),
    ]);
    lines.join("\r\n")
}

/// macOS `.command`（Finder 點兩下會開終端機執行）
pub fn render_sh(exe: &str, version: &str) -> String {
    let p = exe.replace('\'', "'\\''");
    [
        "#!/bin/sh".to_string(),
        format!("# {MARK}{version}"),
        "# 叫出 PawPeek 桌寵（不用送訊息給 agent）。這個檔案由桌寵自動產生與更新。".to_string(),
        "# 想開機自動叫出：系統設定 → 一般 → 登入項目，按「+」加入這個檔案。".to_string(),
        format!("p='{p}'"),
        "if [ -x \"$p\" ]; then".to_string(),
        "  \"$p\" --show".to_string(),
        "else".to_string(),
        "  echo \"找不到桌寵程式：$p\"".to_string(),
        "  echo \"插件可能更新過了：先用 Claude Code 或 Copilot 開一次對話，這個檔案會自動更新。\"".to_string(),
        "fi".to_string(),
        String::new(),
    ]
    .join("\n")
}

fn render(exe: &str, version: &str) -> String {
    if cfg!(target_os = "windows") { render_cmd(exe, version) } else { render_sh(exe, version) }
}

/// 從既有檔案讀出 (寫入的版本, 指向的執行檔)；不是本程式寫的格式回傳 None
fn recorded(content: &str) -> Option<(String, String)> {
    let version = content.lines().find_map(|l| l.split_once(MARK).map(|(_, v)| v.trim().to_string()))?;
    let exe = content.lines().find_map(|l| {
        if let Some(rest) = l.strip_prefix("set \"P=") {
            return rest.strip_suffix('"').map(|s| expand_cmd_path(s, std::env::var("USERPROFILE").ok().as_deref()));
        }
        l.strip_prefix("p='")?.strip_suffix('\'').map(|s| s.replace("'\\''", "'"))
    })?;
    Some((version, exe))
}

/// 把 `set "P=..."` 的值還原成實際路徑：開頭的 `%USERPROFILE%` 換回使用者資料夾、`%%` 換回 `%`
fn expand_cmd_path(s: &str, userprofile: Option<&str>) -> String {
    match (s.strip_prefix(USERPROFILE_VAR), userprofile) {
        (Some(rest), Some(u)) => format!("{}{}", u.trim_end_matches('\\'), rest.replace("%%", "%")),
        _ => s.replace("%%", "%"),
    }
}

/// 自動更新時要不要覆寫既有檔案
fn should_write(existing: Option<&str>, desired: &str, version: &str, exists: impl Fn(&str) -> bool) -> bool {
    let Some(cur) = existing else { return true };
    if cur == desired { return false; }
    match recorded(cur) {
        None => true,
        Some((v, exe)) => !exists(&exe) || crate::copilot_hooks::parse_version(version) > crate::copilot_hooks::parse_version(&v),
    }
}

fn write(path: &Path, content: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
    std::fs::write(path, content)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// 寫入或更新啟動檔。`force`：不管版本一律指向這次執行的執行檔（`--setup-copilot` 用）。
/// 回傳檔案路徑（有寫或本來就是最新）；測試版、`target/` 底下的執行檔、不支援的系統回傳 None。
pub fn ensure(force: bool) -> Option<PathBuf> {
    if cfg!(debug_assertions) { return None; }
    let path = launcher_file()?;
    let exe = crate::copilot_hooks::current_exe()?;
    if crate::copilot_hooks::is_build_output(&exe) { return None; }
    let version = env!("CARGO_PKG_VERSION");
    let desired = render(&exe, version);
    let existing = std::fs::read_to_string(&path).ok();
    if force || should_write(existing.as_deref(), &desired, version, |p| Path::new(p).is_file()) {
        write(&path, &desired).ok()?;
    }
    Some(path)
}

/// 桌寵啟動時呼叫
pub fn ensure_auto() { let _ = ensure(false); ensure_path_file(); }

/// `<文件>/.pawpeek/pawpeek-path.txt`：第一行執行檔完整路徑、第二行版本（UTF-8）。
/// 斜線指令在 Copilot 裡拿不到插件路徑（`${CLAUDE_PLUGIN_ROOT}` 沒被代換）時，從這裡找執行檔（`commands/*.md`）。
/// 寫入規則同啟動檔：測試版與 `target/` 底下不寫；檔案不存在、記錄的執行檔不見了、或自己的版本比較新才覆寫。
pub fn path_file() -> PathBuf { crate::config::app_dir().join("pawpeek-path.txt") }

fn render_path(exe: &str, version: &str) -> String { format!("{exe}\n{version}\n") }

fn should_write_path(existing: Option<&str>, desired: &str, version: &str, exists: impl Fn(&str) -> bool) -> bool {
    let Some(cur) = existing else { return true };
    if cur == desired { return false; }
    let mut lines = cur.lines();
    match (lines.next(), lines.next()) {
        (Some(exe), Some(v)) if !exe.trim().is_empty() => {
            !exists(exe.trim()) || crate::copilot_hooks::parse_version(version) > crate::copilot_hooks::parse_version(v.trim())
        }
        _ => true,
    }
}

fn ensure_path_file() {
    if cfg!(debug_assertions) { return; }
    let Some(exe) = crate::copilot_hooks::current_exe() else { return };
    if crate::copilot_hooks::is_build_output(&exe) { return; }
    let path = path_file();
    let version = env!("CARGO_PKG_VERSION");
    let desired = render_path(&exe, version);
    let existing = std::fs::read_to_string(&path).ok();
    if should_write_path(existing.as_deref(), &desired, version, |p| Path::new(p).is_file()) {
        if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
        let _ = std::fs::write(&path, desired);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmd_round_trip() {
        let exe = r"C:\Users\王 小明\100%\.claude\plugins\cache\pawpeek\pawpeek\1.3.17\bin\pawpeek.exe";
        // 使用者資料夾換成 %USERPROFILE%，整份檔案只剩 ASCII、不切代碼頁
        let out = render_cmd_with(exe, "1.3.17", Some(r"C:\Users\王 小明"));
        assert!(out.contains("\r\n") && out.is_ascii() && !out.contains("chcp"));
        assert!(out.contains(r#"set "P=%USERPROFILE%\100%%\.claude\"#));
        let line = out.lines().find_map(|l| l.strip_prefix("set \"P=")?.strip_suffix('"')).unwrap();
        assert_eq!(expand_cmd_path(line, Some(r"C:\Users\王 小明")), exe);
        // 大小寫不同也算同一個資料夾；只比對完整的資料夾名稱
        assert!(render_cmd_with(exe, "1", Some(r"c:\users\王 小明\")).contains("%USERPROFILE%\\100"));
        assert!(!render_cmd_with(exe, "1", Some(r"C:\Users\王 小")).contains("%USERPROFILE%"));
    }

    #[test]
    fn cmd_non_ascii_fallback() {
        let exe = r"D:\工具\pawpeek.exe";
        let out = render_cmd_with(exe, "1.3.21", Some(r"C:\Users\bob"));
        assert!(out.contains("chcp 65001 >nul"));
        assert!(out.lines().filter(|l| !l.is_ascii()).all(|l| l.starts_with("set \"P=")));
        let out = render_cmd_with(r"D:\tools\pawpeek.exe", "1.3.21", None);
        assert!(out.is_ascii() && !out.contains("chcp"));
        assert_eq!(recorded(&out).map(|r| r.1), Some(r"D:\tools\pawpeek.exe".into()));
    }

    #[test]
    fn sh_round_trip() {
        let exe = "/Users/o'neil/.claude/plugins/cache/pawpeek/pawpeek/1.3.17/bin/pawpeek-macos";
        let out = render_sh(exe, "1.3.17");
        assert!(out.starts_with("#!/bin/sh\n"));
        assert_eq!(recorded(&out), Some(("1.3.17".into(), exe.into())));
    }

    #[test]
    fn path_file_rules() {
        let old = render_path("/a/1.3.21/pawpeek", "1.3.21");
        let new = render_path(r"C:\Users\王\1.3.22\pawpeek.exe", "1.3.22");
        assert_eq!(new.lines().next(), Some(r"C:\Users\王\1.3.22\pawpeek.exe"));
        let yes = |_: &str| true;
        let no = |_: &str| false;
        assert!(should_write_path(None, &new, "1.3.22", yes));
        assert!(!should_write_path(Some(&new), &new, "1.3.22", yes));
        assert!(should_write_path(Some(&old), &new, "1.3.22", yes)); // 版本較新
        assert!(!should_write_path(Some(&new), &old, "1.3.21", yes)); // 舊版不蓋新版
        assert!(should_write_path(Some(&new), &old, "1.3.21", no)); // 記錄的執行檔不見了
        assert!(should_write_path(Some(""), &new, "1.3.22", yes));
    }

    #[test]
    fn overwrite_rules() {
        let old = render_sh("/a/1.3.16/pawpeek", "1.3.16");
        let new = render_sh("/a/1.3.17/pawpeek", "1.3.17");
        let yes = |_: &str| true;
        let no = |_: &str| false;
        assert!(should_write(None, &new, "1.3.17", yes));
        assert!(!should_write(Some(&new), &new, "1.3.17", yes));
        assert!(should_write(Some(&old), &new, "1.3.17", yes)); // 版本較新
        assert!(!should_write(Some(&new), &old, "1.3.16", yes)); // 舊版不蓋新版
        assert!(should_write(Some(&new), &old, "1.3.16", no)); // 記錄的執行檔不見了
        assert!(!should_write(Some(&render_sh("/b/pawpeek", "1.3.17")), &new, "1.3.17", yes)); // 同版不同路徑不互蓋
        assert!(should_write(Some("手改的內容"), &new, "1.3.17", yes));
    }

    /// 實際用 sh 執行產生的 .command：執行檔存在時帶 --show 呼叫，不存在時印提示、不出錯
    #[cfg(unix)]
    #[test]
    fn sh_script_runs() {
        let d = std::env::temp_dir().join(format!("pawpeek launcher o'test {}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let stub = d.join("pet stub");
        let got = d.join("got");
        let q = |p: &Path| format!("'{}'", p.display().to_string().replace('\'', "'\\''"));
        std::fs::write(&stub, format!("#!/bin/sh\necho \"$1\" > {}\n", q(&got))).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        let script = d.join("run.command");
        std::fs::write(&script, render_sh(&stub.to_string_lossy(), "1.0.0")).unwrap();
        let st = std::process::Command::new("/bin/sh").arg(&script).status().unwrap();
        assert!(st.success());
        assert_eq!(std::fs::read_to_string(&got).unwrap().trim(), "--show");
        std::fs::remove_file(&stub).unwrap();
        let out = std::process::Command::new("/bin/sh").arg(&script).output().unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains("找不到桌寵程式"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
