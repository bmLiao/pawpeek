use std::env;
use std::io::{self, Read};
use std::time::Duration;
use pawpeek::client::{send_event_str, send_raw_json};

use pawpeek::daemon::{run_daemon, start_detached_daemon, fixed_port, is_manual_quit, clear_manual_quit};

/// 除錯用：環境變數 `PAWPEEK_HOOK_LOG` 指向檔案時，記下每次收到的 hook 資料與對應到的事件（測試各家 agent 用）
/// 測試版（debug build）沒設環境變數時也記錄，寫到 `<文件>/.pawpeek/hook-debug.jsonl`
/// （VS Code Copilot 的 hook 繼承 VS Code 的環境變數，沒辦法另外設）
fn debug_log_path() -> Option<std::path::PathBuf> {
    match env::var("PAWPEEK_HOOK_LOG") {
        Ok(p) => Some(p.into()),
        Err(_) if cfg!(debug_assertions) => Some(pawpeek::config::app_dir().join("hook-debug.jsonl")),
        Err(_) => None,
    }
}

fn debug_log(raw: &[u8], parsed: Option<&serde_json::Value>) {
    let Some(path) = debug_log_path() else { return };
    let event = parsed
        .and_then(|v| serde_json::from_value::<pawpeek::hook::HookPayload>(v.clone()).ok())
        .map(|p| (pawpeek::hook::map_hook_event(&p), p.session_id));
    let rec = serde_json::json!({
        "t": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0),
        "exe": env::current_exe().ok().map(|p| p.display().to_string()),
        "mapped": event.as_ref().map(|e| e.0),
        "session": event.and_then(|e| e.1),
        "input": parsed.cloned().unwrap_or_else(|| serde_json::Value::String(String::from_utf8_lossy(raw).into_owned())),
    });
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        use std::io::Write;
        let _ = writeln!(f, "{rec}");
    }
}

/// hook 模式：讀 stdin 的 JSON 轉給桌寵。
/// 任何情況都正常結束（結束碼 0、stdout 不輸出）：Copilot 的 PreToolUse hook 出錯會擋下工具呼叫。
fn read_stdin_and_send(port: u16) {
    let mut stdin_bytes = Vec::new();
    if io::stdin().read_to_end(&mut stdin_bytes).is_err() {
        debug_log(b"(stdin read error)", None);
        return;
    }
    // 有些 shell（例如 Windows PowerShell 管線）會在開頭加 UTF-8 BOM
    if stdin_bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { stdin_bytes.drain(..3); }
    let parsed = serde_json::from_slice::<serde_json::Value>(&stdin_bytes).ok();
    debug_log(&stdin_bytes, parsed.as_ref());
    if stdin_bytes.is_empty() || stdin_bytes.iter().all(|&b| b.is_ascii_whitespace()) {
        return;
    }
    // 桌寵一行讀一筆：重新壓成單行 JSON（agent 送來的可能有換行縮排）
    // 同時附上 agent 程序的 PID：agent 沒送 SessionEnd 就結束時，桌寵靠它知道對話已結束（見 agent.rs）
    if let Some(ref v) = parsed {
        let mut v = v.clone();
        if let (serde_json::Value::Object(m), Some(pid)) = (&mut v, pawpeek::agent::find_agent_pid()) {
            m.insert("pawpeek_agent_pid".into(), pid.into());
        }
        if let Ok(compact) = serde_json::to_vec(&v) { stdin_bytes = compact; }
    }

    // 用户手动退出后，只有新会话开始才允许重新启动
    if is_manual_quit() {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&stdin_bytes) {
            if v.get("hook_event_name").and_then(|n| n.as_str()) == Some("SessionStart") {
                clear_manual_quit(); // 新会话：允许重启
            } else {
                return; // 其他 hook 不重启
            }
        } else {
            return;
        }
    }

    // 結束事件不為了轉交而啟動桌寵：桌寵沒在跑就代表沒有要結束的對話。
    // （VS Code 開新聊天時會對舊聊天送 SessionEnd，若啟動桌寵，它收到後發現沒有對話就離開，造成多閃一次）
    let is_end = parsed.as_ref()
        .and_then(|v| serde_json::from_value::<pawpeek::hook::HookPayload>(v.clone()).ok())
        .map(|p| pawpeek::hook::map_hook_event(&p) == "session_end")
        .unwrap_or(false);

    // Try sending; if daemon not running, start it and poll up to ~2s
    let mut daemon_started = false;
    for _ in 0..20 {
        match send_raw_json(port, &stdin_bytes) {
            Ok(()) => return,
            Err(ref e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                if is_end { return; }
                if !daemon_started {
                    start_detached_daemon(port);
                    daemon_started = true;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(_) => return,
        }
    }
}

/// 送外部指令給桌寵；沒在跑就啟動它（使用者主動操作：手動離開過也允許重新啟動）
fn send_cmd(port: u16, json: &[u8]) -> bool {
    clear_manual_quit();
    allow_foreground();
    let mut daemon_started = false;
    for _ in 0..50 {
        match send_raw_json(port, json) {
            Ok(()) => return true,
            Err(ref e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                if !daemon_started {
                    start_detached_daemon(port);
                    daemon_started = true;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => { eprintln!("無法連線到桌寵：{e}"); return false; }
        }
    }
    false
}

/// `--import-skin`：請桌寵跳出匯入外觀視窗（實際流程在 daemon 內處理）
fn import_skin(port: u16) {
    if send_cmd(port, br#"{"cmd":"import_skin"}"#) {
        println!("已通知桌寵：請在跳出的視窗選擇寵物圖片（png / webp），預覽後再決定是否保留。");
        return;
    }
    eprintln!("桌寵沒有回應，請稍後再試。");
    std::process::exit(1);
}

/// `--set-skin [值]`：換外觀。值可以是 Petdex 名稱、圖片路徑或 default；
/// 不帶值則列出目前設定與本機已有的寵物。
fn set_skin(port: u16, value: &str) {
    if value.trim().is_empty() {
        let env = pawpeek::config::load_env();
        let cur = env.get("PET_SKIN").map(|s| s.trim()).filter(|s| !s.is_empty()).unwrap_or("（內建預設）");
        println!("目前外觀：{cur}");
        let pets = pawpeek::skin::list_local();
        if pets.is_empty() {
            println!("本機還沒有其他寵物。");
        } else {
            println!("本機可用：{}", pets.join("、"));
        }
        println!("用法：--set-skin <Petdex 名稱 | 圖片路徑 | default>");
        return;
    }
    pawpeek::config::ensure_files();
    match pawpeek::skin::apply(value) {
        Ok(msg) => {
            println!("{msg}");
            if !send_cmd(port, br#"{"cmd":"reload_skin"}"#) {
                println!("（設定已存好，但桌寵沒有回應，下次啟動會套用。）");
            }
        }
        Err(e) => {
            eprintln!("換外觀失敗：{e}");
            std::process::exit(1);
        }
    }
}

/// Windows：允許桌寵把視窗帶到前景（否則選檔視窗可能被壓在後面）
fn allow_foreground() {
    #[cfg(target_os = "windows")]
    unsafe {
        extern "system" { fn AllowSetForegroundWindow(pid: u32) -> i32; }
        AllowSetForegroundWindow(u32::MAX); // ASFW_ANY
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    // `--port N`：啟動常駐程式時指定埠（WMI 代為啟動時不繼承環境變數，見 daemon::spawn_via_wmi）
    let port = args.iter().position(|a| a == "--port")
        .and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok())
        .unwrap_or_else(fixed_port);

    if args.len() >= 2 && args[1] == "--daemon" {
        match run_daemon(port) {
            Ok(()) => {}
            Err(e) => {
                eprintln!("{}", e);
                std::process::exit(1);
            }
        }
        return;
    }

    if args.len() >= 2 && args[1] == "--import-skin" {
        import_skin(port);
        return;
    }

    if args.len() >= 2 && args[1] == "--quit" {
        // 沒在跑就什麼都不做（不要為了關閉而啟動它）
        match send_raw_json(port, br#"{"cmd":"quit"}"#) {
            Ok(()) => println!("桌寵已離開，下次開新的 Claude Code 對話時會再出現。"),
            Err(_) => println!("桌寵目前沒有在執行。"),
        }
        return;
    }

    // 測試版限定：在寵物頁執行 JS（例：pawpeek --js "togglePanel('help')"）
    if cfg!(debug_assertions) && args.len() >= 3 && args[1] == "--js" {
        let line = serde_json::json!({ "cmd": format!("js:{}", args[2..].join(" ")) }).to_string();
        if send_raw_json(port, line.as_bytes()).is_err() { println!("桌寵目前沒有在執行。"); }
        return;
    }

    // 測試版限定：把寵物視窗畫面存成 PNG（macOS；例：pawpeek --snapshot /tmp/pet.png）
    if cfg!(debug_assertions) && args.len() >= 3 && args[1] == "--snapshot" {
        let path = std::path::Path::new(&args[2]);
        let path = if path.is_absolute() { path.to_path_buf() } else { env::current_dir().unwrap_or_default().join(path) };
        let line = serde_json::json!({ "cmd": format!("snapshot:{}", path.display()) }).to_string();
        if send_raw_json(port, line.as_bytes()).is_err() { println!("桌寵目前沒有在執行。"); }
        return;
    }

    // VS Code 內建 Copilot / Copilot CLI：把 hook 寫進 ~/.copilot/hooks/pawpeek.json（見 copilot_hooks.rs）
    // 手動叫出桌寵（`/pawpeek:show`，不用送訊息給 agent）：沒在跑就啟動；已經在跑就把寵物叫回來（docs/BEHAVIOR.md §10）
    if args.len() >= 2 && args[1] == "--show" {
        if send_cmd(port, br#"{"cmd":"show"}"#) {
            println!("桌寵出來了。");
        } else {
            eprintln!("桌寵沒有回應，請稍後再試。");
            std::process::exit(1);
        }
        return;
    }

    if args.len() >= 2 && args[1] == "--setup-copilot" {
        match pawpeek::copilot_hooks::setup() {
            Ok(path) => {
                println!("已設定 Copilot hook：{}\n開一個新的 Copilot 聊天，桌寵就會出現。", path.display());
                if let Some(l) = pawpeek::launcher::ensure(true) {
                    println!("想直接叫出桌寵：點兩下 {}（也可以自己加進開機啟動）。", l.display());
                }
            }
            Err(e) => { eprintln!("設定失敗：{e}"); std::process::exit(1); }
        }
        return;
    }
    if args.len() >= 2 && args[1] == "--remove-copilot" {
        match pawpeek::copilot_hooks::remove() {
            Ok(path) => println!("已移除 Copilot hook：{}\n之後桌寵啟動也不會再自動加回（要恢復請執行 --setup-copilot）。", path.display()),
            Err(e) => { eprintln!("移除失敗：{e}"); std::process::exit(1); }
        }
        return;
    }

    if args.len() >= 2 && args[1] == "--set-skin" {
        // 名稱可能含空白：其餘參數全部接起來
        set_skin(port, &args[2..].join(" "));
        return;
    }

    if args.len() >= 2 && args[1] == "--hook" {
        read_stdin_and_send(port);
        return;
    }

    // Legacy: --event <name>
    let session_id = env::var("CLAUDE_SESSION_ID").unwrap_or_else(|_| "default_session".to_string());
    let event = if args.len() >= 3 && args[1] == "--event" {
        &args[2]
    } else {
        "idle"
    };

    let mut daemon_started = false;
    for _ in 0..20 {
        match send_event_str(port, event, &session_id) {
            Ok(()) => return,
            Err(ref e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                if !daemon_started {
                    start_detached_daemon(port);
                    daemon_started = true;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(_) => return,
        }
    }
}
