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

/// Windows 批次檔（CRLF、UTF-8 不加 BOM，靠 `chcp 65001` 讀中文路徑與訊息）
pub fn render_cmd(exe: &str, version: &str) -> String {
    let p = exe.replace('%', "%%");
    [
        "@echo off".to_string(),
        "chcp 65001 >nul".to_string(),
        format!("rem {MARK}{version}"),
        "rem 叫出 PawPeek 桌寵（不用送訊息給 agent）。這個檔案由桌寵自動產生與更新。".to_string(),
        "rem 想開機自動叫出：Win+R 輸入 shell:startup，把這個檔案的捷徑放進開啟的資料夾。".to_string(),
        format!("set \"P={p}\""),
        "if exist \"%P%\" goto run".to_string(),
        "echo 找不到桌寵程式：%P%".to_string(),
        "echo 插件可能更新過了：先用 Claude Code 或 Copilot 開一次對話，這個檔案會自動更新。".to_string(),
        "pause".to_string(),
        "exit /b 1".to_string(),
        ":run".to_string(),
        "\"%P%\" --show".to_string(),
        "if errorlevel 1 pause".to_string(),
        String::new(),
    ]
    .join("\r\n")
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
            return rest.strip_suffix('"').map(|s| s.replace("%%", "%"));
        }
        l.strip_prefix("p='")?.strip_suffix('\'').map(|s| s.replace("'\\''", "'"))
    })?;
    Some((version, exe))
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
pub fn ensure_auto() { let _ = ensure(false); }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmd_round_trip() {
        let exe = r"C:\Users\王 小明\100%\.claude\plugins\cache\pawpeek\pawpeek\1.3.17\bin\pawpeek.exe";
        let out = render_cmd(exe, "1.3.17");
        assert!(out.contains("\r\n") && !out.starts_with('\u{feff}'));
        assert!(out.contains(r#"set "P=C:\Users\王 小明\100%%\"#));
        assert_eq!(recorded(&out), Some(("1.3.17".into(), exe.into())));
    }

    #[test]
    fn sh_round_trip() {
        let exe = "/Users/o'neil/.claude/plugins/cache/pawpeek/pawpeek/1.3.17/bin/pawpeek-macos";
        let out = render_sh(exe, "1.3.17");
        assert!(out.starts_with("#!/bin/sh\n"));
        assert_eq!(recorded(&out), Some(("1.3.17".into(), exe.into())));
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
