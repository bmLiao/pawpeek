use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use tao::event::Event;
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

use crate::config::{fill, Messages, SkinSource};
use crate::server::start_server;
use crate::state::LightState;
use crate::state::StateMachine;

const FIXED_PORT: u16 = 47390;

#[derive(Debug, Clone)]
pub enum UiCommand {
    /// 合併狀態，以及造成這個狀態的對話的資料夾名稱（分不出來為 None）
    /// (狀態, 資料夾名稱, 等待確認時顯示的是哪個對話——換成下一則時要重新顯示)
    SetState(LightState, Option<String>, Option<String>),
    /// 換上新的 spritesheet（例如 Petdex 下載完成）
    SetSprite(Vec<u8>),
    /// 外部指令：匯入自訂外觀（`pawpeek --import-skin`）
    ImportSkin,
    /// 讓 WebView 取得鍵盤焦點（點寵物後可用 +/- 縮放）
    /// 檢查寵物是否還在某個螢幕上（拔掉螢幕後救回來）
    CheckOnScreen,
    /// 外部指令：依 .env 重新載入外觀（`pawpeek --set-skin` 改完 .env 後送來）
    ReloadSkin,
    /// F1 面板輸入的外觀（Petdex 名稱、圖片路徑或 default）
    SetSkin(String),
    /// 在寵物頁執行的 JS（例如泡泡改到寵物下方）
    PetJs(String),
    SessionCount(u32),
    ShowBubble { text: String, duration_ms: u64 },
    /// 有新版：交給前端，等第一次待機時以特殊泡泡顯示
    UpdateAvailable(String),
    Greeting,
    Goodbye,
    Quit,
    /// 外部指令：把寵物叫回來（`pawpeek --show`，docs/BEHAVIOR.md §10）
    Show,
    /// `--show` 發現畫面沒有回應時的救回步驟：1 重新載入寵物頁 → 2 再確認一次 → 3 重新啟動程式
    Revive(u8),
    /// 每 10 秒：檢查螢幕 / 視窗 / 畫面狀態，有變化才寫診斷紀錄（只記錄，不改行為）
    Watch,
    /// macOS：定時檢查滑鼠是否在可點範圍內，切換視窗的滑鼠穿透（docs/BEHAVIOR.md §4.1）
    #[cfg(target_os = "macos")]
    MacHitTest,
    /// 測試版限定：把寵物視窗畫面存成 PNG（`pawpeek --snapshot <路徑>`）
    #[cfg(all(debug_assertions, target_os = "macos"))]
    Snapshot(String),
}

fn state_name(s: LightState) -> &'static str {
    match s {
        LightState::Idle => "idle",
        LightState::Running => "running",
        LightState::NeedConfirm => "waiting",
        LightState::ToolError => "review",
        LightState::ErrorFinal => "failed",
    }
}

/// Rust 字串 → JS 字串字面值（避免使用者文字中的引號弄壞腳本）
fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// WebView2 的畫面程式（browser / renderer）崩潰或無回應時，結束主程式。
/// 不設 `.manual-quit`，所以下一個 hook 送來時會自動重新啟動 daemon。
#[cfg(target_os = "windows")]
fn watch_webview_crash(webview: &wry::WebView, proxy: tao::event_loop::EventLoopProxy<UiCommand>) {
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use webview2_com::ProcessFailedEventHandler;
    use wry::WebViewExtWindows;

    let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_UNKNOWN_PROCESS_EXITED;
        if let Some(args) = args {
            unsafe { let _ = args.ProcessFailedKind(&mut kind); }
        }
        // GPU / 子 frame / 外掛等程式掛掉 WebView2 會自行復原，不需結束
        let fatal = kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
            || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
            || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE;
        crate::applog::note(&format!("WebView2 畫面程式失敗 kind={} fatal={fatal}", kind.0));
        if fatal && proxy.send_event(UiCommand::Quit).is_err() {
            std::process::exit(1);
        }
        Ok(())
    }));
    unsafe {
        let mut token = 0i64;
        match webview.controller().CoreWebView2() {
            Ok(core) => {
                if let Err(e) = core.add_ProcessFailed(&handler, &mut token) {
                    eprintln!("[pawpeek] 無法監聽 WebView2 崩潰事件: {e}");
                }
            }
            Err(e) => eprintln!("[pawpeek] 取得 CoreWebView2 失敗: {e}"),
        }
    }
}

pub fn run_daemon(port: u16) -> Result<(), String> {
    // 通訊埠被占用時等一下再試（`--show` 重新啟動時，舊的程式正在結束、還沒放開）
    let mut listener = TcpListener::bind(format!("127.0.0.1:{}", port));
    for _ in 0..30 {
        if listener.is_ok() { break; }
        std::thread::sleep(std::time::Duration::from_millis(100));
        listener = TcpListener::bind(format!("127.0.0.1:{}", port));
    }
    let listener = listener.map_err(|_| format!("Port {} already in use", port))?;
    crate::applog::install_panic_hook();
    crate::applog::note(&format!("啟動 v{} {} port={port} exe={}", crate::update::CURRENT_VERSION, std::env::consts::OS,
        std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()));
    let state = Arc::new(Mutex::new(StateMachine::new()));
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))] // macOS 的 set_activation_policy 需要 &mut
    let mut event_loop = EventLoopBuilder::<UiCommand>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let state_srv = Arc::clone(&state);
    let proxy_cmd = std::sync::Mutex::new(proxy.clone());
    let on_cmd: crate::server::CmdHandler = Arc::new(move |cmd: &str| {
        let ui = match cmd {
            "import_skin" => UiCommand::ImportSkin,
            "reload_skin" => UiCommand::ReloadSkin,
            // `pawpeek --show`：沒在跑時由 send_cmd 啟動；已經在跑就把寵物叫回來（重新顯示、拉回螢幕、畫面沒回應就重新載入）
            "show" => { crate::applog::note("收到 --show"); UiCommand::Show }
            // 手動離開：下次新 session 開始才會再出現
            "quit" => { crate::applog::note("收到 --quit，離開"); mark_manual_quit(); UiCommand::Quit }
            // 測試版限定：`pawpeek --js <程式碼>` 在寵物頁執行 JS（實測面板 / 泡泡用，見 PLUGIN.md）
            c if cfg!(debug_assertions) && c.starts_with("js:") => UiCommand::PetJs(c[3..].to_string()),
            #[cfg(all(debug_assertions, target_os = "macos"))]
            c if c.starts_with("snapshot:") => UiCommand::Snapshot(c[9..].to_string()),
            _ => return,
        };
        if let Ok(p) = proxy_cmd.lock() { let _ = p.send_event(ui); }
    });
    std::thread::spawn(move || { start_server(listener, state_srv, on_cmd); });
    // VS Code 內建 Copilot 只讀 ~/.copilot/hooks/：寫入 / 更新 PawPeek 的 hook（見 copilot_hooks.rs）
    std::thread::spawn(crate::copilot_hooks::ensure_auto);
    // 在 文件/.pawpeek/ 放「叫出桌寵」啟動檔（見 launcher.rs）
    std::thread::spawn(crate::launcher::ensure_auto);

    // Window
    let mut window_builder = WindowBuilder::new()
        .with_inner_size(tao::dpi::LogicalSize::new(140.0, 180.0))
        .with_decorations(false).with_transparent(true).with_always_on_top(true)
        .with_resizable(false)
        // 先不顯示、顯示時不啟用：預設會在 build 時就以 SW_SHOW 顯示並搶走焦點
        // （那時下面的 WS_EX_NOACTIVATE 還沒設上）；之後 set_visible 會改用 SW_SHOWNOACTIVATE
        .with_visible(false).with_focused(false);
    #[cfg(target_os = "windows")]
    { use tao::platform::windows::WindowBuilderExtWindows;
      window_builder = window_builder.with_skip_taskbar(true).with_no_redirection_bitmap(true); }
    // macOS：關掉系統視窗陰影。透明視窗的系統陰影依當下不透明像素描輪廓並快取，
    // 泡泡出現 / 消失 / 改大小後不會重算，殘留成泡泡外的一圈外框；泡泡與面板自己有 CSS 陰影。
    #[cfg(target_os = "macos")]
    { use tao::platform::macos::WindowBuilderExtMacOS;
      window_builder = window_builder.with_has_shadow(false); }
    let window = window_builder.build(&event_loop).expect("window");

    // Windows: 强制移除所有边框/标题栏样式，解决 Windows 11 顶部白线
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::WindowExtWindows;
        unsafe {
            extern "system" {
                fn SetWindowLongPtrW(hwnd: isize, index: i32, new_long: isize) -> isize;
                fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
                fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
                fn CallWindowProcW(prev: isize, hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
            }
            let hwnd = window.hwnd();
            let _ = SCREEN_PROXY.set(Mutex::new(proxy.clone()));
            PET_HWND.store(hwnd as isize, std::sync::atomic::Ordering::SeqCst);
            let style = GetWindowLongPtrW(hwnd, -16);
            // 去掉边框、标题栏、以及最大化/最小化/系统菜单能力
            // ~(WS_BORDER|WS_THICKFRAME|WS_CAPTION|WS_MINIMIZEBOX|WS_MAXIMIZEBOX|WS_SYSMENU)
            SetWindowLongPtrW(hwnd, -16, style & !((0x00800000_i32 | 0x00040000 | 0x00C00000 | 0x00020000 | 0x00010000 | 0x00080000) as isize));
            let ex_style = GetWindowLongPtrW(hwnd, -20);
            // 保留原有移除项 + 添加 WS_EX_NOACTIVATE 防止启动时抢焦点
            SetWindowLongPtrW(hwnd, -20, (ex_style & !((0x00000001_i32 | 0x00000200 | 0x00020000) as isize)) | 0x08000000);
            SetWindowPos(hwnd, 0, 0, 0, 0, 0, 0x0020 | 0x0002 | 0x0001 | 0x0004);

            // Subclass WndProc：拦截 WM_SYSCOMMAND 的最大化/最小化/还原
            // （样式位只隐藏按钮，ShowWindow/UI Automation 仍可触发，必须在消息层拦截）
            static PREV_PROC: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
            extern "system" fn wnd_proc(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize {
                const WM_SYSCOMMAND: u32 = 0x0112;
                const SC_MINIMIZE: usize = 0xF020;
                const SC_MAXIMIZE: usize = 0xF030;
                const SC_RESTORE: usize = 0xF120;
                // 螢幕接上 / 拔掉 / 改配置：檢查寵物是否還在某個螢幕上
                const WM_DISPLAYCHANGE: u32 = 0x007E;
                if msg == WM_DISPLAYCHANGE {
                    if let Some(p) = SCREEN_PROXY.get() {
                        if let Ok(p) = p.lock() { let _ = p.send_event(UiCommand::CheckOnScreen); }
                    }
                }
                if msg == WM_SYSCOMMAND {
                    let cmd = wparam & 0xFFF0;
                    if cmd == SC_MINIMIZE || cmd == SC_MAXIMIZE || cmd == SC_RESTORE {
                        return 0; // 吞掉，不处理
                    }
                }
                let prev = PREV_PROC.load(std::sync::atomic::Ordering::Relaxed);
                unsafe { CallWindowProcW(prev, hwnd, msg, wparam, lparam) }
            }
            // GWLP_WNDPROC = -4
            let prev = SetWindowLongPtrW(hwnd, -4, wnd_proc as *const () as isize);
            PREV_PROC.store(prev, std::sync::atomic::Ordering::Relaxed);
        }
    }

    // 啟動位置：上次記住的位置；不在任何螢幕上（或沒記錄）才重置到
    // 作用中視窗（通常是開 Claude 的終端機）內側右下角，找不到就主螢幕中央
    {
        let active = active_window_rect();
        // 移到縮放比例不同的螢幕時 Windows 會重新調整視窗大小與位置 → 用新大小再算一次
        for _ in 0..2 {
            let sf = window.scale_factor();
            let size = window.outer_size();
            let (sw, sh) = (size.width as i32, size.height as i32);
            let (x, y) = match load_position() {
                Some((x, y)) if on_any_monitor(&window, x + sw / 2, y + sh / 2) => (x, y),
                _ => home_spot_for(&window, active, (sw, sh)),
            };
            set_window_pos(&window, x, y);
            if window.scale_factor() == sf { break; }
        }
    }

    #[cfg(target_os = "macos")]
    { use tao::platform::macos::EventLoopExtMacOS;
      event_loop.set_activation_policy(tao::platform::macos::ActivationPolicy::Accessory);
      // 啟動時不要把程式拉到前景（tao 預設會 activateIgnoringOtherApps(true)，搶走正在操作的視窗焦點）
      event_loop.set_activate_ignoring_other_apps(false); }

    // Wrap window for sharing with IPC handler (Petdex-style direct drag)
    let win_arc = Arc::new(Mutex::new(window));
    let window = win_arc.clone(); // keep name `window` for later

    // 設定檔：<文件>/.pawpeek/{messages.json,.env}（沒有就產生範本）
    crate::config::ensure_files();
    let msgs = Arc::new(Messages::load());

    // 依 .env 的 PET_SKIN 載入外觀；讀不到就先用內建預設
    let (sheet, startup_bubble, pending_download) = load_skin_from_env(&msgs);
    let saved_scale: f64 = std::fs::read_to_string(data_dir().join("pet-scale"))
        .ok().and_then(|s| s.trim().parse().ok()).unwrap_or(1.0);
    let html = crate::webview::build_page(&msgs.to_js(), saved_scale, load_quiet());

    // Custom protocol: / 返回 HTML，/sprite 返回精灵图
    let html_bytes: Vec<u8> = html.into_bytes();
    let sprite_mime = crate::skin::mime(&sheet);
    let sprite_data: Arc<Mutex<(Vec<u8>, &'static str)>> = Arc::new(Mutex::new((sheet, sprite_mime)));
    let sprite_serve = Arc::clone(&sprite_data);

    // WebView: IPC handler moves window directly, no EventLoop roundtrip
    let drag_win = win_arc.clone();
    let proxy_ipc = proxy.clone();
    let state_ipc = Arc::clone(&state);
    // 泡泡展開狀態：(沒有泡泡時的視窗大小（實體像素）, 泡泡是否在寵物下方)
    let frame_state = FrameState::default();
    // macOS 可點範圍（視窗內 CSS 像素 = 點）；還沒收到前端回報時是 None（整個視窗可點）
    #[cfg(target_os = "macos")]
    let mac_hit: Arc<Mutex<Option<Vec<[f64; 4]>>>> = Arc::new(Mutex::new(None));
    #[cfg(target_os = "macos")]
    let mac_hit_ipc = Arc::clone(&mac_hit);

    let webview_builder = WebViewBuilder::new();
    // 關閉瀏覽器快捷鍵（F5 / Ctrl+R 重新整理、Ctrl+F 尋找、Ctrl+P 列印等），複製貼上不受影響
    #[cfg(target_os = "windows")]
    let webview_builder = {
        use wry::WebViewBuilderExtWindows;
        webview_builder.with_browser_accelerator_keys(false)
    };
    // macOS：視窗沒焦點時，第一下點擊預設只用來取得焦點、不會傳進網頁（要點兩次才能拖曳 / 單擊）→ 第一下就傳進去
    #[cfg(target_os = "macos")]
    let webview_builder = webview_builder.with_accept_first_mouse(true);
    let webview = webview_builder
        .with_transparent(true)
        // 預設會在建立後把鍵盤焦點移進 WebView2，連帶把視窗帶到前景
        .with_focused(false)
        .with_custom_protocol("pet".into(), move |_id, request| {
            let path = request.uri().path();
            if path == "/sprite" {
                let guard = sprite_serve.lock().unwrap();
                let mime = guard.1;
                let bytes = guard.0.clone();
                wry::http::Response::builder()
                    .header("Content-Type", mime)
                    .header("Cache-Control", "no-store")
                    .body(std::borrow::Cow::from(bytes))
                    .unwrap()
            } else {
                wry::http::Response::builder()
                    .header("Content-Type", "text/html; charset=utf-8")
                    .body(std::borrow::Cow::from(html_bytes.clone()))
                    .unwrap()
            }
        })
        .with_url("pet://localhost/")
        .with_ipc_handler(move |msg| {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(msg.body()) {
                if v.get("type").and_then(|t| t.as_str()) == Some("savePos") {
                    *DRAG_CURSOR.lock().unwrap() = None;
                    if let Ok(w) = drag_win.lock() {
                        // 存「沒有泡泡時」的位置，重開時寵物才會在同一個地方
                        let (x, y) = match (w.outer_position(), frame_state.get(w.scale_factor())) {
                            (Ok(_), Some((base, below))) => {
                                let (x, y) = crate::bubble::base_origin(content_rect(&w), base, below);
                                let (ox, oy) = frame_offset(&w);
                                (x - ox, y - oy)
                            }
                            (Ok(pos), None) => (pos.x, pos.y),
                            _ => (0, 0),
                        };
                        save_position(x, y);
                    }
                }
                if v.get("type").and_then(|t| t.as_str()) == Some("center") {
                    if let Ok(w) = drag_win.lock() {
                        // 螢幕被拔掉時：寵物（不含泡泡）回到作用中視窗旁，找不到就主螢幕中央
                        {
                            let active = active_window_rect();
                            let cur = content_rect(&w);
                            let (mut base, below) = frame_state.get(w.scale_factor()).unwrap_or(((cur.w, cur.h), false));
                            // 跨到縮放比例不同的螢幕時視窗大小會變 → 換算寵物大小後再對一次位置
                            for _ in 0..2 {
                                let sf = w.scale_factor();
                                let (bx, by) = crate::bubble::base_origin(content_rect(&w), base, below);
                                let (tx, ty) = home_spot_for(&w, active, base);
                                let out = w.outer_position().unwrap_or_default();
                                set_window_pos(&w, out.x + tx - bx, out.y + ty - by);
                                let (ox, oy) = frame_offset(&w);
                                save_position(tx - ox, ty - oy);
                                let nsf = w.scale_factor();
                                if nsf == sf { break; }
                                let k = nsf / sf;
                                base = ((base.0 as f64 * k).round() as i32, (base.1 as f64 * k).round() as i32);
                                frame_state.set(base, below, nsf);
                            }
                        }
                    }
                }
                // 畫面回應檢查（Watch / Show 送出的 ping）
                if v.get("type").and_then(|t| t.as_str()) == Some("pong") {
                    if let Some(n) = v.get("seq").and_then(|n| n.as_u64()) {
                        PONG_SEQ.fetch_max(n, std::sync::atomic::Ordering::SeqCst);
                    }
                }
                // 前端 JS 錯誤：寫進診斷紀錄（每次啟動最多 50 則，避免同一個錯誤洗版）
                if v.get("type").and_then(|t| t.as_str()) == Some("jsError") {
                    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                    if N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 50 {
                        crate::applog::note(&format!("前端錯誤：{}", v.get("msg").and_then(|m| m.as_str()).unwrap_or("")));
                    }
                }
                // 測試版：前端的除錯訊息（F1 面板開關等）
                if v.get("type").and_then(|t| t.as_str()) == Some("debug") {
                    debug_note(&format!("前端：{}", v.get("msg").and_then(|m| m.as_str()).unwrap_or("")));
                }
                // F1 面板：輸入外觀名稱 / 匯入自訂外觀
                if v.get("type").and_then(|t| t.as_str()) == Some("importSkin") { debug_note("收到 importSkin"); }
                if v.get("type").and_then(|t| t.as_str()) == Some("setSkin") {
                    if let Some(s) = v.get("value").and_then(|s| s.as_str()) {
                        let _ = proxy_ipc.send_event(UiCommand::SetSkin(s.to_string()));
                    }
                }
                if v.get("type").and_then(|t| t.as_str()) == Some("importSkin") {
                    let _ = proxy_ipc.send_event(UiCommand::ImportSkin);
                }
                // 等待確認時點寵物：清掉目前這則提示，換下一則（下一次輪詢就會通知前端）
                if v.get("type").and_then(|t| t.as_str()) == Some("dismissConfirm") {
                    let mut s = state_ipc.lock().unwrap_or_else(|e| e.into_inner());
                    if s.dismiss_confirm() {
                        debug_note("點寵物清掉待確認提示");
                        let _ = proxy_ipc.send_event(UiCommand::SetState(s.current_state(), s.current_folder(), s.current_confirm()));
                    }
                }
                // F1 面板的「到 Petdex 找外觀」：用預設瀏覽器開網站
                if v.get("type").and_then(|t| t.as_str()) == Some("openPetdex") {
                    open_petdex();
                }
                // F1 面板的「讓寵物離開」：和 /pawpeek:quit 相同，下次新對話開始才會再出現
                if v.get("type").and_then(|t| t.as_str()) == Some("quit") {
                    debug_note("收到 quit");
                    crate::applog::note("面板選「讓寵物離開」，離開");
                    mark_manual_quit();
                    let _ = proxy_ipc.send_event(UiCommand::Quit);
                }
                if v.get("type").and_then(|t| t.as_str()) == Some("saveQuiet") {
                    save_quiet(v.get("on").and_then(|b| b.as_bool()).unwrap_or(false));
                }
                #[cfg(target_os = "macos")]
                if v.get("type").and_then(|t| t.as_str()) == Some("hitRects") {
                    if let Ok(mut h) = mac_hit_ipc.lock() { *h = Some(parse_hit_rects(&v)); }
                }
                if v.get("type").and_then(|t| t.as_str()) == Some("saveScale") {
                    if let Some(s) = v.get("scale").and_then(|s| s.as_f64()) {
                        save_scale(s.clamp(0.5, 1.5) as f32);
                    }
                }
                if v.get("type").and_then(|t| t.as_str()) == Some("resize") {
                    let num = |k: &str, d: u64| v.get(k).and_then(|x| x.as_f64()).map(|x| x.max(0.0) as u64).unwrap_or(d).clamp(80, 800) as f64;
                    let (w, h) = (num("w", 140), num("h", 180));
                    let (bw, bh) = (num("baseW", w as u64), num("baseH", h as u64));
                    if let Ok(win) = drag_win.lock() {
                        // 寵物在螢幕上的位置不動：泡泡往上長，頂端放不下就往下長
                        let sf = win.scale_factor();
                        let px = |x: f64| (x * sf).round() as i32;
                        // 一律用內容區（inner）計算：外框可能含看不見的邊框，混用會讓寵物每次縮放都往右下偏
                        let cur = content_rect(&win);
                        let (old_base, below) = frame_state.get(sf).unwrap_or(((cur.w, cur.h), false));
                        let screen_top = win.current_monitor().map(|m| m.position().y).unwrap_or(i32::MIN / 2);
                        let f = crate::bubble::next_frame(cur, old_base, below, (px(bw), px(bh)), (px(w), px(h)), screen_top);
                        frame_state.set((px(bw), px(bh)), f.below, sf);
                        if f.below != below {
                            let _ = proxy_ipc.send_event(UiCommand::PetJs(format!("setBubbleSide({})", f.below)));
                        }
                        let (ox, oy) = frame_offset(&win);
                        // 視窗大小 / 位置改變後舊的形狀會錯位：先還原整個視窗，再請前端重新回報
                        #[cfg(target_os = "windows")]
                        set_hit_region(&win, &[]);
                        #[cfg(not(target_os = "macos"))]
                        {
                            let _ = win.set_inner_size(tao::dpi::PhysicalSize::new(f.rect.w as u32, f.rect.h as u32));
                            win.set_outer_position(tao::dpi::PhysicalPosition::new(f.rect.x - ox, f.rect.y - oy));
                        }
                        // macOS：大小與位置一次同步設定（tao 的是非同步，下一則訊息會讀到舊位置而飄移）
                        #[cfg(target_os = "macos")]
                        mac_set_frame(&win, f.rect.x - ox, f.rect.y - oy, f.rect.w as u32, f.rect.h as u32);
                        let _ = proxy_ipc.send_event(UiCommand::PetJs("window.__lastHit='';".into()));
                        debug_note(&format!("resize 要求 {}x{} base {}x{} → 視窗 {:?} below={} 頂端={} 實際 {:?}",
                            px(w), px(h), px(bw), px(bh), f.rect, f.below, screen_top, content_rect(&win)));
                    }
                }
                #[cfg(target_os = "windows")]
                if v.get("type").and_then(|t| t.as_str()) == Some("hitRects") {
                    let rects: Vec<[f64; 4]> = v.get("rects").and_then(|r| r.as_array()).map(|a| a.iter().filter_map(|r| {
                        let r = r.as_array()?;
                        let n = |i: usize| r.get(i).and_then(|x| x.as_f64());
                        Some([n(0)?, n(1)?, n(2)?, n(3)?])
                    }).collect()).unwrap_or_default();
                    if let Ok(w) = drag_win.lock() { set_hit_region(&w, &rects); }
                }
                // 拖曳：按下時記原生游標位置，之後每則 move 依原生游標的位移移動視窗（docs/BEHAVIOR.md §4）。
                // 前端的 dx/dy 是 CSS 像素，縮放不是 100% 時與實體像素不同，只在拿不到原生游標時備用
                if v.get("type").and_then(|t| t.as_str()) == Some("dragStart") {
                    *DRAG_CURSOR.lock().unwrap() = native_cursor();
                }
                if v.get("type").and_then(|t| t.as_str()) == Some("move") {
                    if let Ok(w) = drag_win.lock() {
                        // Windows：把按住的那一點（ax, ay：目前在視窗內的 CSS 像素）放回游標底下。
                        // 跨到縮放比例不同的螢幕時 Windows 會自動改視窗大小與位置，用位移累加會跳開，絕對位置不會
                        #[cfg(target_os = "windows")]
                        if let (Some(c), Some(ax), Some(ay)) = (native_cursor(), v.get("ax").and_then(|x| x.as_f64()), v.get("ay").and_then(|x| x.as_f64())) {
                            // 移過去若換了縮放比例（Windows 已重設大小 / 位置），用新的比例再對一次
                            for _ in 0..2 {
                                let sf = w.scale_factor();
                                let (ox, oy) = frame_offset(&w);
                                set_window_pos(&w, (c.0 - ax * sf).round() as i32 - ox, (c.1 - ay * sf).round() as i32 - oy);
                                if w.scale_factor() == sf { break; }
                            }
                            return;
                        }
                        let mut last = DRAG_CURSOR.lock().unwrap();
                        match (native_cursor(), *last) {
                            (Some(now), Some(prev)) => {
                                move_window_by(&w, now.0 - prev.0, now.1 - prev.1);
                                *last = Some(now);
                            }
                            // 沒收到 dragStart：從現在開始算
                            (Some(now), None) => *last = Some(now),
                            (None, _) => {
                                let dx = v.get("dx").and_then(|d| d.as_i64()).unwrap_or(0) as i32;
                                let dy = v.get("dy").and_then(|d| d.as_i64()).unwrap_or(0) as i32;
                                let pos = w.outer_position().unwrap_or_default();
                                set_window_pos(&w, pos.x + dx, pos.y + dy);
                            }
                        }
                    }
                }
            }
        })
        .build(&*window.lock().unwrap()).expect("webview");

    // 生命週期：畫面程式崩潰 → 主程式一起結束
    #[cfg(target_os = "windows")]
    watch_webview_crash(&webview, proxy.clone());

    // macOS: WKWebView drawsBackground = NO (must be AFTER webview build)
    #[cfg(target_os = "macos")]
    { use tao::platform::macos::WindowExtMacOS;
      let w = window.lock().unwrap();
      let ns: *mut std::ffi::c_void = w.ns_window();
      if !ns.is_null() { unsafe {
        let win: &objc::runtime::Object = &*(ns as *const objc::runtime::Object);
        let _: () = objc::msg_send![win, setOpaque: false];
        let _: () = objc::msg_send![win, setAcceptsMouseMovedEvents: true];
        // 不用系統拖曳：會被擋在選單列下方。改走前端拖曳（IPC move），見 docs/BEHAVIOR.md §4
        let _: () = objc::msg_send![win, setMovableByWindowBackground: false];
        // 程式設定位置時 AppKit 也會呼叫 constrainFrameRect:toScreen:，把視窗頂端限制在選單列下方
        // （底部不限制，所以往下拖得出去、往上拖不出去）→ 覆寫成原樣回傳，上下都不限制
        mac_disable_frame_constraint(win);
        let c: *mut objc::runtime::Object = objc::msg_send![objc::class!(NSColor), clearColor];
        let _: () = objc::msg_send![win, setBackgroundColor: c];
        let cv: *mut objc::runtime::Object = objc::msg_send![win, contentView];
        if !cv.is_null() {
          let subs: *mut objc::runtime::Object = objc::msg_send![cv, subviews];
          if !subs.is_null() {
          let n: usize = objc::msg_send![subs, count];
          for i in 0..n {
            let v: *mut objc::runtime::Object = objc::msg_send![subs, objectAtIndex: i];
            if v.is_null() { continue; }
            let no: *mut objc::runtime::Object = objc::msg_send![objc::class!(NSNumber), numberWithBool: false];
            let k: *mut objc::runtime::Object = objc::msg_send![objc::class!(NSString), stringWithUTF8String: b"drawsBackground\0".as_ptr() as *const i8];
            let _: () = objc::msg_send![v, setValue: no forKey: k];
          }
          }
        }
      }}
    }

    // 顯示視窗（不搶焦點，見 show_window）
    show_window(&window.lock().unwrap());
    // 啟動時用 WS_EX_NOACTIVATE 避免搶焦點；顯示後拿掉，之後點桌寵就照系統預設取得焦點
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::WindowExtWindows;
        extern "system" {
            fn SetWindowLongPtrW(hwnd: isize, index: i32, new_long: isize) -> isize;
            fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
        }
        let hwnd = window.lock().unwrap().hwnd() as isize;
        unsafe { SetWindowLongPtrW(hwnd, -20, GetWindowLongPtrW(hwnd, -20) & !0x08000000); }
        // 只靠建立時的 always_on_top 不保險（中間 set_visible 會重寫整個延伸樣式）：顯示後再同步設一次置頂
        force_topmost(&window.lock().unwrap());
    }

    // 啟動提示 + 需要時從 Petdex 下載外觀（稍等頁面載入完成再送氣泡）
    if startup_bubble.is_some() || pending_download.is_some() {
        let proxy_skin = proxy.clone();
        let msgs_skin = Arc::clone(&msgs);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(2000));
            let bubble = |text: String, ms: u64| {
                if !text.is_empty() {
                    let _ = proxy_skin.send_event(UiCommand::ShowBubble { text, duration_ms: ms });
                }
            };
            if let Some(text) = startup_bubble { bubble(text, 4000); }
            if let Some(name) = pending_download { download_skin(&proxy_skin, &msgs_skin, &name); }
        });
    }

    // 新版檢查：只在啟動時查一次（稍等讓打招呼泡泡先跑完）
    if crate::update::enabled(&crate::config::load_env()) {
        let proxy_upd = proxy.clone();
        let msgs_upd = Arc::clone(&msgs);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(5));
            let Some(latest) = crate::update::check() else { return };
            let text = fill(
                &msgs_upd.text("update.available"),
                &[("latest", latest.as_str()), ("current", crate::update::CURRENT_VERSION)],
            );
            if !text.is_empty() {
                let _ = proxy_upd.send_event(UiCommand::UpdateAvailable(text));
            }
        });
    }

    // 輪詢：同步狀態與對話數、清理失聯對話、打招呼 / 告別（自言自語由前端依狀態處理）
    let state_poll = Arc::clone(&state);
    let proxy_poll = proxy.clone();
    std::thread::spawn(move || {
        let mut prev_count = 0u32;
        let mut prev_exit = false;
        let mut tick: u64 = 0;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            tick += 1;
            let (cur, folder, confirm, count, exiting) = {
                let mut s = state_poll.lock().unwrap_or_else(|e| e.into_inner());
                // 每分鐘檢查一次失聯的對話（終端機被直接關掉時不會送 SessionEnd）
                if tick % 60 == 0 {
                    s.expire_stale(std::time::Instant::now(), crate::state::STALE_TIMEOUT);
                }
                // 每 5 秒檢查 agent 程序：關掉 VS Code / 終端機（沒送 SessionEnd）時把它的對話結束
                if tick % 5 == 0 {
                    let n = s.end_dead_agents(crate::agent::is_alive);
                    if n > 0 { debug_note(&format!("agent 已結束，結束 {n} 個對話")); }
                }
                // 等待確認中的對話：看紀錄有沒有按 Esc 取消（Claude Code 不會送事件）
                if s.poll_transcripts() { debug_note("對話紀錄：確認已取消或已處理"); }
                (s.current_state(), s.current_folder(), s.current_confirm(), s.session_count(), s.should_exit())
            };
            let _ = proxy_poll.send_event(UiCommand::SetState(cur, folder, confirm));
            let _ = proxy_poll.send_event(UiCommand::SessionCount(count));

            // 打招呼：對話數變多（待機中）；告別：要離開了（沒有對話、程式也都關掉，見 StateMachine::update_exit）
            if count > 0 && prev_count == 0 && cur == LightState::Idle {
                let _ = proxy_poll.send_event(UiCommand::Greeting);
            } else if count > prev_count && prev_count > 0 && cur == LightState::Idle {
                let _ = proxy_poll.send_event(UiCommand::Greeting);
            } else if exiting && !prev_exit && count == 0 && !matches!(cur, LightState::ErrorFinal) {
                let _ = proxy_poll.send_event(UiCommand::Goodbye);
            }
            prev_count = count;
            prev_exit = exiting;
        }
    });

    // 診斷：每 10 秒檢查一次螢幕 / 視窗 / 畫面狀態（docs/BEHAVIOR.md §10）；
    // 執行緒醒來時發現時間跳很多，代表系統睡眠過（或卡住）
    {
        let p = proxy.clone();
        std::thread::spawn(move || {
            let mut prev = std::time::SystemTime::now();
            loop {
                std::thread::sleep(std::time::Duration::from_secs(10));
                let now = std::time::SystemTime::now();
                let gap = now.duration_since(prev).map(|d| d.as_secs()).unwrap_or(0);
                if gap > 40 { crate::applog::note(&format!("暫停了約 {gap} 秒才醒來（系統睡眠 / 喚醒或很忙）")); }
                prev = now;
                if p.send_event(UiCommand::Watch).is_err() { break; }
            }
        });
    }
    let mut watch_prev = String::new();
    let mut ping_sent: u64 = 0;
    let mut unresponsive = false;

    // Event loop
    let mut last_state: Option<LightState> = None;
    let mut last_confirm: Option<String> = None;
    let mut exit_at: Option<std::time::Instant> = None;
    let state_exit = Arc::clone(&state);
    let webview = Some(webview);
    let msgs_ui = Arc::clone(&msgs);
    let proxy_import = proxy.clone();
    // macOS：每 50ms 檢查一次滑鼠位置，範圍外讓滑鼠穿透到底下的視窗（Windows 用 SetWindowRgn，不需要）
    #[cfg(target_os = "macos")]
    {
        let p = proxy.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if p.send_event(UiCommand::MacHitTest).is_err() { break; }
        });
    }
    event_loop.run(move |event, _, control_flow| {
        // 有事件才醒來（其他執行緒的通知、視窗事件都會叫醒；輪詢執行緒每秒也會送一次狀態）
        *control_flow = ControlFlow::Wait;

        let (should_exit, count) = {
            let s = state_exit.lock().unwrap_or_else(|e| e.into_inner());
            (s.should_exit(), s.session_count())
        };
        if should_exit && count == 0 {
            if exit_at.is_none() { exit_at = Some(std::time::Instant::now()); }
            let deadline = exit_at.unwrap() + std::time::Duration::from_secs(2);
            if std::time::Instant::now() >= deadline {
                crate::applog::note("沒有對話了，離開");
                *control_flow = ControlFlow::Exit; return;
            }
            *control_flow = ControlFlow::WaitUntil(deadline);
        } else { exit_at = None; }

        match event {
            Event::UserEvent(cmd) => match cmd {
                UiCommand::SetState(state, folder, confirm) => {
                    // 同狀態不重播；但等待確認換成下一則（另一個對話）時要重新顯示
                    if last_state == Some(state) && last_confirm == confirm { return; }
                    let prev = last_state.map(state_name);
                    last_state = Some(state);
                    last_confirm = confirm;
                    // 動畫與說話（進入狀態那一句、持久台詞、自言自語、資料夾名稱）都由前端依狀態處理
                    if let Some(ref wv) = webview {
                        let prev_js = prev.map(|p| format!("'{p}'")).unwrap_or_else(|| "null".into());
                        let folder_js = folder.as_deref().map(js_str).unwrap_or_else(|| "null".into());
                        let _ = wv.evaluate_script(&format!("onHookState('{}',{},{})", state_name(state), prev_js, folder_js));
                    }
                }
                UiCommand::SetSprite(bytes) => {
                    let mime = crate::skin::mime(&bytes);
                    *sprite_data.lock().unwrap() = (bytes, mime);
                    if let Some(ref wv) = webview {
                        let bust = std::time::SystemTime::now()
                            .duration_since(std::time::SystemTime::UNIX_EPOCH)
                            .unwrap_or_default().as_millis();
                        let _ = wv.evaluate_script(&format!(
                            "loadSprite('/sprite?t={t}');", t=bust
                        ));
                    }
                }
                UiCommand::SessionCount(n) => {
                    if let Some(ref wv) = webview {
                        let _ = wv.evaluate_script(&format!("window.__sessions={}", n));
                    }
                }
                // 以下都是特殊狀態：只顯示一次，期間不被自言自語、單擊、雙擊或狀態台詞蓋掉
                UiCommand::ShowBubble { text, duration_ms } => {
                    if let Some(ref wv) = webview {
                        let _ = wv.evaluate_script(&format!("speech.special({},{})", js_str(&text), duration_ms));
                    }
                }
                UiCommand::UpdateAvailable(text) => {
                    // 前端在第一次待機時顯示，狀態改變就結束
                    if let Some(ref wv) = webview {
                        let _ = wv.evaluate_script(&format!("queueUpdate({})", js_str(&text)));
                    }
                }
                UiCommand::Greeting => {
                    let b = msgs_ui.pick("greeting");
                    if let (Some(wv), false) = (webview.as_ref(), b.is_empty()) {
                        let _ = wv.evaluate_script(&format!("speech.special({},3000)", js_str(&b)));
                    }
                }
                UiCommand::Goodbye => {
                    let b = msgs_ui.pick("goodbye");
                    if let (Some(wv), false) = (webview.as_ref(), b.is_empty()) {
                        let _ = wv.evaluate_script(&format!("speech.special({},4000)", js_str(&b)));
                    }
                }
                UiCommand::ImportSkin => {
                    use std::sync::atomic::Ordering;
                    // 同時只跑一個匯入流程
                    if !IMPORTING.swap(true, Ordering::SeqCst) {
                        let proxy = proxy_import.clone();
                        let msgs = Arc::clone(&msgs_ui);
                        let original = sprite_data.lock().unwrap().0.clone();
                        std::thread::spawn(move || {
                            import_skin_flow(&proxy, &msgs, original);
                            IMPORTING.store(false, Ordering::SeqCst);
                        });
                    }
                }
                UiCommand::ReloadSkin => {
                    let proxy = proxy_import.clone();
                    let msgs = Arc::clone(&msgs_ui);
                    std::thread::spawn(move || {
                        let (sheet, warn, pending) = load_skin_from_env(&msgs);
                        let _ = proxy.send_event(UiCommand::SetSprite(sheet));
                        let text = match (warn, &pending) {
                            (Some(w), _) => w,
                            (None, None) => msgs.text("skin.changed"),
                            (None, Some(_)) => String::new(),
                        };
                        if !text.is_empty() { let _ = proxy.send_event(UiCommand::ShowBubble { text, duration_ms: 3000 }); }
                        if let Some(name) = pending { download_skin(&proxy, &msgs, &name); }
                    });
                }
                UiCommand::SetSkin(value) => {
                    let proxy = proxy_import.clone();
                    let msgs = Arc::clone(&msgs_ui);
                    std::thread::spawn(move || set_skin_from_panel(&proxy, &msgs, &value));
                }
                UiCommand::PetJs(js) => { if let Some(ref wv) = webview { let _ = wv.evaluate_script(&js); } }
                UiCommand::CheckOnScreen => {
                    let lost = window.lock().map(|w| {
                        let pos = w.outer_position().unwrap_or_default();
                        let size = w.outer_size();
                        !on_any_monitor(&w, pos.x + size.width as i32 / 2, pos.y + size.height as i32 / 2)
                    }).unwrap_or(false);
                    if lost {
                        if let Some(ref wv) = webview {
                            // 置中流程在 IPC 處理（需要泡泡狀態）
                            let _ = wv.evaluate_script("window.ipc.postMessage(JSON.stringify({type:'center'}))");
                        }
                    }
                }
                UiCommand::Quit => *control_flow = ControlFlow::Exit,
                UiCommand::Watch => {
                    if let Ok(w) = window.lock() {
                        let (sig, detail) = window_diag(&w);
                        if sig != watch_prev {
                            crate::applog::note(&format!("狀態：{detail}"));
                            watch_prev = sig;
                        }
                        // Windows：置頂旗標掉了就補回（記一筆，確認是不是真的會掉）
                        #[cfg(target_os = "windows")]
                        if w.is_visible() && !is_topmost(&w) {
                            force_topmost(&w);
                            crate::applog::note(&format!("置頂掉了，已補回（補回後置頂={}）", is_topmost(&w)));
                        }
                    }
                    // 上一次的 ping 到現在（10 秒）都沒回 → 畫面沒有回應；只在變化時記一筆
                    let answered = PONG_SEQ.load(std::sync::atomic::Ordering::SeqCst) >= ping_sent;
                    if !answered && !unresponsive { crate::applog::note("畫面沒有回應（10 秒內沒回 ping）"); unresponsive = true; }
                    if answered && unresponsive { crate::applog::note("畫面恢復回應"); unresponsive = false; }
                    if answered {
                        ping_sent = PING_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                        if let Some(ref wv) = webview { let _ = wv.evaluate_script(&ping_js(ping_sent)); }
                    }
                }
                UiCommand::Show => {
                    if let Ok(w) = window.lock() {
                        crate::applog::note(&format!("--show 前：{}", window_diag(&w).1));
                        // 重新顯示、放到最上層（不搶焦點）
                        show_window(&w);
                        #[cfg(target_os = "windows")]
                        force_topmost(&w);
                        #[cfg(not(target_os = "windows"))]
                        w.set_always_on_top(true);
                        // 不在任何螢幕上 → 移到作用中視窗旁 / 主螢幕中央（畫面沒回應時前端的 center 流程也跑不了，直接在這裡搬）
                        let r = content_rect(&w);
                        if !on_any_monitor(&w, r.x + r.w / 2, r.y + r.h / 2) {
                            let (tx, ty) = home_spot_for(&w, active_window_rect(), (r.w, r.h));
                            let out = w.outer_position().unwrap_or_default();
                            set_window_pos(&w, out.x + tx - r.x, out.y + ty - r.y);
                            let (ox, oy) = frame_offset(&w);
                            save_position(tx - ox, ty - oy);
                            crate::applog::note(&format!("--show：寵物不在任何螢幕上，移到 ({tx}, {ty})"));
                        }
                    }
                    // 確認畫面還活著：2 秒內沒回就進入救回步驟
                    if let Some(ref wv) = webview { ping_then(wv, &proxy_import, "--show：畫面有回應", 1); }
                }
                UiCommand::Revive(1) => {
                    crate::applog::note("--show：畫面 2 秒內沒回應，重新載入寵物頁");
                    if let Some(ref wv) = webview {
                        if let Err(e) = wv.load_url("pet://localhost/") { crate::applog::note(&format!("重新載入失敗：{e}")); }
                    }
                    // 新頁面不知道目前狀態：下一次輪詢重新送
                    last_state = None;
                    last_confirm = None;
                    let p = proxy_import.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_secs(3));
                        let _ = p.send_event(UiCommand::Revive(2));
                    });
                }
                UiCommand::Revive(2) => {
                    if let Some(ref wv) = webview { ping_then(wv, &proxy_import, "--show：重新載入後恢復", 3); }
                }
                UiCommand::Revive(_) => {
                    // 畫面程式卡死時重新載入也沒用：開一個新的常駐程式（會等這個放開通訊埠），這個結束
                    crate::applog::note("--show：重新載入後仍沒回應，重新啟動程式");
                    start_detached_daemon(port);
                    *control_flow = ControlFlow::Exit;
                }
                #[cfg(all(debug_assertions, target_os = "macos"))]
                UiCommand::Snapshot(path) => { if let Some(ref wv) = webview { snapshot_webview(wv, &path); } }
                #[cfg(target_os = "macos")]
                UiCommand::MacHitTest => {
                    let rects = mac_hit.lock().map(|h| h.clone()).unwrap_or(None);
                    if let Ok(w) = window.lock() { mac_update_mouse_passthrough(&w, rects.as_deref()); }
                }
            },
            // Windows：換到縮放比例不同的螢幕 → 視窗形狀（實體像素）是用舊比例算的，還原整個視窗並請前端重新回報矩形
            #[cfg(target_os = "windows")]
            Event::WindowEvent { event: tao::event::WindowEvent::ScaleFactorChanged { scale_factor, .. }, .. } => {
                // 這個事件是在 SetWindowPos 裡同步送來的，拖曳時 IPC 處理正拿著視窗鎖：不能等鎖、也不在這裡呼叫 WebView，排進佇列
                if let Ok(w) = window.try_lock() { set_hit_region(&w, &[]); }
                let _ = proxy.send_event(UiCommand::PetJs("window.__lastHit='';".into()));
                crate::applog::note(&format!("縮放比例變成 {scale_factor}"));
            }
            Event::WindowEvent { event: tao::event::WindowEvent::CloseRequested, .. } => {
                crate::applog::note("視窗被要求關閉，離開");
                *control_flow = ControlFlow::Exit;
            }
            // 視窗被直接銷毀（未經 CloseRequested）也結束程式
            Event::WindowEvent { event: tao::event::WindowEvent::Destroyed, .. } => {
                crate::applog::note("視窗被銷毀，離開");
                *control_flow = ControlFlow::Exit;
            }
            Event::LoopDestroyed => crate::applog::note("結束"),
            _ => {}
        }
    });

    // event_loop.run never returns; Ok(()) is unreachable
    #[allow(unreachable_code)]
    Ok(())
}

/// 請 WMI 代為啟動常駐程式：WMI 服務建立的程序不在呼叫端的 Job Object 裡，不會被 agent 連帶關掉。
/// WMI 建立的程序不繼承環境變數，所以埠號用 `--port` 傳。要等 PowerShell 跑完（它本身在 Job 裡）。
#[cfg(windows)]
fn spawn_via_wmi(port: u16) -> bool {
    use std::os::windows::process::CommandExt;
    let Ok(exe) = std::env::current_exe() else { return false };
    let exe_s = exe.display().to_string().replace('\'', "''");
    let dir_s = exe.parent().map(|d| d.display().to_string()).unwrap_or_default().replace('\'', "''");
    // CreateFlags 8 = DETACHED_PROCESS（不開主控台視窗）
    let script = format!(
        "$s = New-CimInstance -ClassName Win32_ProcessStartup -ClientOnly -Property @{{CreateFlags=[uint32]8}}; \
         $r = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{{CommandLine='\"{exe_s}\" --daemon --port {port}'; CurrentDirectory='{dir_s}'; ProcessStartupInformation=$s}}; \
         exit [int]$r.ReturnValue"
    );
    let child = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn();
    let Ok(mut child) = child else { return false };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return st.success(),
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(50)),
            _ => { let _ = child.kill(); return false; }
        }
    }
}

pub fn start_detached_daemon(_port: u16) -> bool {
    if is_manual_quit() { return false; }
    // Windows：子程序會繼承所有可繼承的控制代碼。hook 的 stdin/stdout/stderr 是 agent 給的管道，
    // 被常駐程式繼承後 agent 等不到管道關閉，會卡到逾時（Copilot 實測：卡 10 秒並跳過 UserPromptSubmit）
    #[cfg(windows)]
    unsafe {
        extern "system" {
            fn GetStdHandle(n: u32) -> isize;
            fn SetHandleInformation(h: isize, mask: u32, flags: u32) -> i32;
        }
        const HANDLE_FLAG_INHERIT: u32 = 1;
        for n in [-10i32 as u32, -11i32 as u32, -12i32 as u32] { // STD_INPUT / OUTPUT / ERROR
            let h = GetStdHandle(n);
            if h != 0 && h != -1 { SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0); }
        }
    }
    let spawn = |_flags: u32| {
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap_or_default());
        cmd.args(["--daemon", "--port", &_port.to_string()]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        #[cfg(windows)] { use std::os::windows::process::CommandExt; cmd.creation_flags(_flags); }
        cmd.spawn().is_ok()
    };
    // CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS
    const DETACHED: u32 = 0x0000_0200 | 0x0000_0008;
    // CREATE_BREAKAWAY_FROM_JOB：Copilot 把 hook 放進 Job Object，hook 結束就連同子程序一起關掉，
    // 寵物會每個 hook 出現一次、幾秒後消失（實測）。脫離 Job 才能常駐；Job 不允許脫離時建立會失敗，改用一般方式
    const BREAKAWAY: u32 = 0x0100_0000;
    // Job 不允許脫離（Copilot）：改請 WMI 代為啟動；都不行才用一般方式（可能會被連帶關掉）
    #[cfg(windows)]
    let wmi = || spawn_via_wmi(_port);
    #[cfg(not(windows))]
    let wmi = || false;
    let mode = if spawn(DETACHED | BREAKAWAY) { "breakaway" }
        else if wmi() { "wmi" }
        else if spawn(DETACHED) { "detached" }
        else { "failed" };
    // 除錯：PAWPEEK_HOOK_LOG 有設時記下用了哪種方式啟動
    if let Ok(path) = std::env::var("PAWPEEK_HOOK_LOG") {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            use std::io::Write;
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
            let _ = writeln!(f, "{}", serde_json::json!({ "t": t, "spawn": mode, "pid": std::process::id() }));
        }
    }
    mode != "failed"
}
/// 測試版（debug build，顯示 DEMO）預設用的埠：和已安裝的正式版分開，兩隻可以同時開、各收各的事件
const DEBUG_PORT: u16 = 47391;

/// 通訊埠：正式版 47390、測試版 47391；環境變數 `PAWPEEK_PORT` 可再改掉
/// （hook 啟動的常駐程式會繼承環境變數，兩邊一致）
pub fn fixed_port() -> u16 {
    let default = if cfg!(debug_assertions) { DEBUG_PORT } else { FIXED_PORT };
    std::env::var("PAWPEEK_PORT").ok().and_then(|s| s.trim().parse().ok()).unwrap_or(default)
}

pub fn is_manual_quit() -> bool {
    data_dir().join(".manual-quit").exists()
}

pub fn clear_manual_quit() {
    let _ = std::fs::remove_file(data_dir().join(".manual-quit"));
}

fn mark_manual_quit() {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(".manual-quit"), "");
}

/// 給 WndProc（WM_DISPLAYCHANGE）通知主迴圈用
#[cfg(target_os = "windows")]
static SCREEN_PROXY: std::sync::OnceLock<Mutex<tao::event_loop::EventLoopProxy<UiCommand>>> = std::sync::OnceLock::new();

/// 可點範圍：把視窗形狀裁成前端回報的矩形（寵物方框 + 顯示中的泡泡，視窗內 CSS 像素），範圍外滑鼠穿透到底下的視窗。
/// 不能用 WS_EX_LAYERED | WS_EX_TRANSPARENT：這個視窗是 NOREDIRECTIONBITMAP（透明背景需要），
/// 變成 layered 後畫面就停住不再更新（不論建立時或中途設定都一樣）。
#[cfg(target_os = "windows")]
fn set_hit_region(w: &tao::window::Window, rects: &[[f64; 4]]) {
    use tao::platform::windows::WindowExtWindows;
    extern "system" {
        fn CreateRectRgn(l: i32, t: i32, r: i32, b: i32) -> isize;
        fn CombineRgn(dst: isize, a: isize, b: isize, mode: i32) -> i32;
        fn DeleteObject(o: isize) -> i32;
        fn SetWindowRgn(hwnd: isize, rgn: isize, redraw: i32) -> i32;
    }
    let hwnd = w.hwnd() as isize;
    if rects.is_empty() { unsafe { SetWindowRgn(hwnd, 0, 1); } return; }
    let sf = w.scale_factor();
    // 視窗區域以外框左上角為原點；內容區可能有看不見的邊框偏移
    let (ox, oy) = match (w.inner_position(), w.outer_position()) {
        (Ok(i), Ok(o)) => (i.x - o.x, i.y - o.y),
        _ => (0, 0),
    };
    unsafe {
        let rgn = CreateRectRgn(0, 0, 0, 0);
        for r in rects {
            let px = |v: f64| (v * sf).round() as i32;
            let part = CreateRectRgn(ox + px(r[0]), oy + px(r[1]), ox + px(r[0] + r[2]), oy + px(r[1] + r[3]));
            CombineRgn(rgn, rgn, part, 2); // RGN_OR
            DeleteObject(part);
        }
        // 成功後區域歸系統管理，不能再刪
        if SetWindowRgn(hwnd, rgn, 1) == 0 { DeleteObject(rgn); }
    }
}

static IMPORTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// 桌寵視窗的 HWND：給系統對話框當擁有者，對話框才會蓋在最上層而不是只在工作列閃
static PET_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

#[cfg(target_os = "windows")]
struct PetParent(std::num::NonZeroIsize);

#[cfg(target_os = "windows")]
impl raw_window_handle::HasWindowHandle for PetParent {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let raw = raw_window_handle::RawWindowHandle::Win32(raw_window_handle::Win32WindowHandle::new(self.0));
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw) })
    }
}

#[cfg(target_os = "windows")]
impl raw_window_handle::HasDisplayHandle for PetParent {
    fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        let raw = raw_window_handle::RawDisplayHandle::Windows(raw_window_handle::WindowsDisplayHandle::new());
        Ok(unsafe { raw_window_handle::DisplayHandle::borrow_raw(raw) })
    }
}

/// 對話框的擁有者視窗（Windows 以外回傳 None）
#[cfg(target_os = "windows")]
fn pet_parent() -> Option<PetParent> {
    std::num::NonZeroIsize::new(PET_HWND.load(std::sync::atomic::Ordering::SeqCst)).map(PetParent)
}

/// Petdex 網站（F1 面板的按鈕）
const PETDEX_URL: &str = "https://petdex.dev/";

/// 用預設瀏覽器開 Petdex 網站
fn open_petdex() {
    #[cfg(target_os = "windows")]
    { let _ = std::process::Command::new("explorer.exe").arg(PETDEX_URL).spawn(); }
    #[cfg(target_os = "macos")]
    { let _ = std::process::Command::new("open").arg(PETDEX_URL).spawn(); }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    { let _ = std::process::Command::new("xdg-open").arg(PETDEX_URL).spawn(); }
}

macro_rules! with_parent {
    ($dialog:expr) => {{
        #[allow(unused_mut)]
        let mut d = $dialog;
        #[cfg(target_os = "windows")]
        if let Some(p) = pet_parent() { d = d.set_parent(&p); }
        d
    }};
}

/// 匯入自訂外觀：選檔 → 檢查 → 預覽 → 確認保留 → 存檔並寫入 .env
/// 格式有誤就不換圖；按「否」或存檔失敗就換回 `original`
fn import_skin_flow(proxy: &tao::event_loop::EventLoopProxy<UiCommand>, msgs: &Messages, original: Vec<u8>) {
    use rfd::{AsyncFileDialog, AsyncMessageDialog, MessageButtons, MessageDialogResult, MessageLevel};
    let title = msgs.text("import.title");
    let alert = |text: String| {
        pollster::block_on(
            with_parent!(AsyncMessageDialog::new())
                .set_title(&title)
                .set_description(text)
                .set_level(MessageLevel::Warning)
                .set_buttons(MessageButtons::Ok)
                .show(),
        );
    };

    let picked = pollster::block_on(
        with_parent!(AsyncFileDialog::new())
            .set_title(msgs.text("import.pick_title"))
            .add_filter("png / webp", &["png", "webp"])
            .pick_file(),
    );
    let Some(file) = picked else { return }; // 取消
    let path = file.path().to_path_buf();
    let file_name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();

    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(_) => return alert(fill(&msgs.text("import.read_error"), &[("name", file_name.as_str())])),
    };
    let rows = match crate::skin::validate_sheet(&bytes) {
        Ok(r) => r,
        Err(crate::skin::SheetError::NotImage) => {
            return alert(fill(&msgs.text("import.not_image"), &[("name", file_name.as_str())]))
        }
        Err(crate::skin::SheetError::BadSize { w, h }) => {
            let (w, h) = (w.to_string(), h.to_string());
            return alert(fill(&msgs.text("import.bad_size"), &[("w", w.as_str()), ("h", h.as_str())]));
        }
    };

    let slug = crate::skin::CUSTOM_SLUG;
    let _ = proxy.send_event(UiCommand::SetSprite(bytes.clone()));
    let rows_s = rows.to_string();
    let answer = pollster::block_on(
        with_parent!(AsyncMessageDialog::new())
            .set_title(&title)
            .set_description(fill(&msgs.text("import.confirm"), &[("name", file_name.as_str()), ("rows", rows_s.as_str())]))
            .set_level(MessageLevel::Info)
            .set_buttons(MessageButtons::YesNo)
            .show(),
    );
    if answer != MessageDialogResult::Yes {
        let _ = proxy.send_event(UiCommand::SetSprite(original));
        return;
    }

    match crate::skin::save_local(slug, &bytes).and_then(|_| crate::config::save_pet_skin(slug)) {
        Ok(()) => {
            let text = fill(&msgs.text("import.saved"), &[("name", file_name.as_str())]);
            if !text.is_empty() { let _ = proxy.send_event(UiCommand::ShowBubble { text, duration_ms: 4000 }); }
        }
        Err(e) => {
            let _ = proxy.send_event(UiCommand::SetSprite(original));
            let err = e.to_string();
            alert(fill(&msgs.text("import.save_error"), &[("err", err.as_str())]));
        }
    }
}

/// 依 .env 的 PET_SKIN 取得外觀：(圖片, 提示氣泡, 需要從 Petdex 下載的名稱)
/// 讀不到時先回傳內建預設圖片
fn load_skin_from_env(msgs: &Messages) -> (Vec<u8>, Option<String>, Option<String>) {
    let default = || crate::skin::DEFAULT_SPRITESHEET.to_vec();
    match crate::config::skin_source(&crate::config::load_env()) {
        SkinSource::Default => (default(), None, None),
        SkinSource::File(path) => match std::fs::read(&path) {
            Ok(b) if crate::skin::is_image(&b) => (b, None, None),
            _ => {
                let name = path.display().to_string();
                (default(), Some(fill(&msgs.text("skin.image_error"), &[("name", name.as_str())])), None)
            }
        },
        SkinSource::Name(name) => match crate::skin::load_local(&name) {
            Some(b) => (b, None, None),
            None => (default(), None, Some(name)),
        },
    }
}

/// 測試版（debug build）的除錯紀錄：寫到 `<文件>/.pawpeek/pet-debug.log`（正式版不記）
fn debug_note(msg: &str) {
    if !cfg!(debug_assertions) { return; }
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(crate::config::app_dir().join("pet-debug.log")) {
        use std::io::Write;
        let _ = writeln!(f, "{t} {msg}");
    }
}

/// F1 面板輸入的外觀（Petdex 名稱、圖片路徑或 default）：換成功才寫入 .env，
/// 找不到 / 網路錯誤 / 圖片不符時保留目前外觀（在背景執行緒呼叫）
fn set_skin_from_panel(proxy: &tao::event_loop::EventLoopProxy<UiCommand>, msgs: &Messages, value: &str) {
    let value = value.trim();
    debug_note(&format!("setSkin 開始：[{value}]"));
    if value.is_empty() { return; }
    let bubble = |text: String, ms: u64| {
        debug_note(&format!("  泡泡：{text}"));
        if !text.is_empty() { let _ = proxy.send_event(UiCommand::ShowBubble { text, duration_ms: ms }); }
    };
    let apply = |slug: &str, bytes: Vec<u8>, text: String| {
        match crate::config::save_pet_skin(slug) {
            Ok(()) => { debug_note(&format!("  已換成 [{slug}]")); let _ = proxy.send_event(UiCommand::SetSprite(bytes)); bubble(text, 3000); }
            Err(e) => bubble(fill(&msgs.text("panel.save_error"), &[("err", e.to_string().as_str())]), 4000),
        }
    };
    if crate::skin::is_default_keyword(value) {
        return apply("", crate::skin::DEFAULT_SPRITESHEET.to_vec(), msgs.text("skin.changed"));
    }
    match crate::config::parse_skin(value) {
        SkinSource::Default => {}
        SkinSource::File(path) => {
            let name = path.display().to_string();
            match std::fs::read(&path).ok().filter(|b| crate::skin::validate_sheet(b).is_ok()) {
                Some(b) => {
                    let slug = crate::skin::CUSTOM_SLUG;
                    match crate::skin::save_local(slug, &b) {
                        Ok(_) => apply(slug, b, msgs.text("skin.changed")),
                        Err(e) => bubble(fill(&msgs.text("panel.save_error"), &[("err", e.to_string().as_str())]), 4000),
                    }
                }
                None => bubble(fill(&msgs.text("panel.bad_image"), &[("name", name.as_str())]), 4000),
            }
        }
        SkinSource::Name(name) => {
            if let Some(b) = crate::skin::load_local(&name).filter(|b| crate::skin::validate_sheet(b).is_ok()) {
                return apply(&name, b, msgs.text("skin.changed"));
            }
            bubble(fill(&msgs.text("skin.downloading"), &[("name", name.as_str())]), 30000);
            match crate::skin::download(&name) {
                Ok((slug, b)) if crate::skin::validate_sheet(&b).is_ok() => apply(&slug, b, msgs.text("skin.installed")),
                Ok((slug, _)) => bubble(fill(&msgs.text("panel.bad_image"), &[("name", slug.as_str())]), 4000),
                Err(crate::skin::DownloadError::NotFound) => bubble(fill(&msgs.text("panel.not_found"), &[("name", name.as_str())]), 4000),
                Err(crate::skin::DownloadError::Network) => bubble(msgs.text("panel.network_error"), 4000),
            }
        }
    }
}

/// 從 Petdex 下載外觀並換上（在背景執行緒呼叫）
fn download_skin(proxy: &tao::event_loop::EventLoopProxy<UiCommand>, msgs: &Messages, name: &str) {
    let bubble = |text: String, ms: u64| {
        if !text.is_empty() { let _ = proxy.send_event(UiCommand::ShowBubble { text, duration_ms: ms }); }
    };
    bubble(fill(&msgs.text("skin.downloading"), &[("name", name)]), 5000);
    match crate::skin::download(name) {
        Ok((_, bytes)) => {
            let _ = proxy.send_event(UiCommand::SetSprite(bytes));
            bubble(msgs.text("skin.installed"), 3000);
        }
        Err(crate::skin::DownloadError::NotFound) => bubble(fill(&msgs.text("skin.not_found"), &[("name", name)]), 4000),
        Err(crate::skin::DownloadError::Network) => bubble(msgs.text("skin.network_error"), 4000),
    }
}

/// 畫面回應檢查的序號：送出的 ping / 前端回的 pong（最大值）
static PING_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PONG_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn ping_js(seq: u64) -> String {
    format!("window.ipc.postMessage(JSON.stringify({{type:'pong',seq:{seq}}}))")
}

/// 送 ping 給畫面；2 秒內有回就記 `ok_note`，沒回就送 `Revive(next)`
fn ping_then(wv: &wry::WebView, proxy: &tao::event_loop::EventLoopProxy<UiCommand>, ok_note: &'static str, next: u8) {
    let seq = PING_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let _ = wv.evaluate_script(&ping_js(seq));
    let p = proxy.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(2));
        if PONG_SEQ.load(std::sync::atomic::Ordering::SeqCst) >= seq {
            crate::applog::note(ok_note);
        } else {
            let _ = p.send_event(UiCommand::Revive(next));
        }
    });
}

/// 顯示視窗。macOS：tao 的 set_visible(true) 是 makeKeyAndOrderFront（會取得焦點），
/// 改用 orderFrontRegardless：只放到最上層、不搶焦點；點寵物時才取得焦點（之後快捷鍵可用）
fn show_window(w: &tao::window::Window) {
    #[cfg(not(target_os = "macos"))]
    w.set_visible(true);
    #[cfg(target_os = "macos")]
    { use tao::platform::macos::WindowExtMacOS;
      let ns: *mut std::ffi::c_void = w.ns_window();
      if ns.is_null() { w.set_visible(true); } else { unsafe {
        let win: &objc::runtime::Object = &*(ns as *const objc::runtime::Object);
        let _: () = objc::msg_send![win, orderFrontRegardless];
      }}
    }
}

/// 診斷用的視窗狀態：(用來比對有沒有變化的摘要, 完整描述)。摘要不含視窗位置，拖曳不會一直記
fn window_diag(w: &tao::window::Window) -> (String, String) {
    let monitors: Vec<String> = w.available_monitors().map(|m| {
        let (p, s) = (m.position(), m.size());
        format!("{}x{}@{},{}", s.width, s.height, p.x, p.y)
    }).collect();
    let r = content_rect(w);
    let on_screen = on_any_monitor(w, r.x + r.w / 2, r.y + r.h / 2);
    let sig = format!("螢幕 [{}] 在螢幕上={on_screen} 顯示={}{}", monitors.join(" "), w.is_visible(), platform_window_diag(w));
    (sig.clone(), format!("{sig} 視窗 {},{} {}x{}", r.x, r.y, r.w, r.h))
}

/// macOS：在不在目前的桌面（Spaces）、有沒有被完全遮住、視窗層級、透明度
#[cfg(target_os = "macos")]
fn platform_window_diag(w: &tao::window::Window) -> String {
    use tao::platform::macos::WindowExtMacOS;
    let ns = w.ns_window() as *mut objc::runtime::Object;
    if ns.is_null() { return String::new(); }
    unsafe {
        let active: objc::runtime::BOOL = objc::msg_send![ns, isOnActiveSpace];
        let occ: usize = objc::msg_send![ns, occlusionState];
        let level: isize = objc::msg_send![ns, level];
        let alpha: f64 = objc::msg_send![ns, alphaValue];
        format!(" 目前桌面={} 沒被遮住={} level={level} alpha={alpha}", active == objc::runtime::YES, occ & 2 != 0)
    }
}

/// Windows：是否被縮小（寵物不該被縮小，出現就是異常）、是否置頂（WS_EX_TOPMOST）
#[cfg(target_os = "windows")]
fn platform_window_diag(w: &tao::window::Window) -> String {
    use tao::platform::windows::WindowExtWindows;
    extern "system" { fn IsIconic(hwnd: isize) -> i32; }
    format!(" 縮小={} 置頂={}", unsafe { IsIconic(w.hwnd() as isize) } != 0, is_topmost(w))
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn platform_window_diag(_w: &tao::window::Window) -> String { String::new() }

/// 依作用中視窗計算寵物（不含泡泡）左上角，見 `bubble::home_spot`
fn home_spot_for(w: &tao::window::Window, active: Option<crate::bubble::Rect>, base: (i32, i32)) -> (i32, i32) {
    let rect = |m: &tao::monitor::MonitorHandle| {
        let (p, s) = (m.position(), m.size());
        crate::bubble::Rect { x: p.x, y: p.y, w: s.width as i32, h: s.height as i32 }
    };
    let monitors: Vec<_> = w.available_monitors().map(|m| rect(&m)).collect();
    let primary = w.primary_monitor().map(|m| rect(&m))
        .or_else(|| monitors.first().copied())
        .unwrap_or(crate::bubble::Rect { x: 0, y: 0, w: 1920, h: 1080 });
    crate::bubble::home_spot(active, &monitors, primary, base)
}

#[cfg(target_os = "windows")]
mod win_active {
    extern "system" {
        pub fn GetForegroundWindow() -> isize;
        pub fn GetAncestor(hwnd: isize, flags: u32) -> isize;
        pub fn IsWindow(hwnd: isize) -> i32;
        pub fn IsWindowVisible(hwnd: isize) -> i32;
        pub fn IsIconic(hwnd: isize) -> i32;
        pub fn GetWindowRect(hwnd: isize, rect: *mut [i32; 4]) -> i32;
        pub fn GetClassNameW(hwnd: isize, buf: *mut u16, len: i32) -> i32;
    }
}

/// 可以當「回家」參考的視窗：可見、沒縮小、不是桌寵自己、不是桌面或工作列
#[cfg(target_os = "windows")]
fn usable_window_rect(hwnd: isize) -> Option<crate::bubble::Rect> {
    use win_active::*;
    if hwnd == 0 { return None; }
    let hwnd = unsafe { GetAncestor(hwnd, 2) }; // GA_ROOT
    if hwnd == 0 || hwnd == PET_HWND.load(std::sync::atomic::Ordering::SeqCst) { return None; }
    unsafe {
        if IsWindow(hwnd) == 0 || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 { return None; }
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
        let class = String::from_utf16_lossy(&buf[..n]);
        if matches!(class.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") { return None; }
        let mut r = [0i32; 4];
        if GetWindowRect(hwnd, &mut r) == 0 { return None; }
        let rect = crate::bubble::Rect { x: r[0], y: r[1], w: r[2] - r[0], h: r[3] - r[1] };
        (rect.w > 0 && rect.h > 0).then_some(rect)
    }
}

/// 作用中視窗的位置
#[cfg(target_os = "windows")]
fn active_window_rect() -> Option<crate::bubble::Rect> {
    usable_window_rect(unsafe { win_active::GetForegroundWindow() })
}

#[cfg(not(target_os = "windows"))]
fn active_window_rect() -> Option<crate::bubble::Rect> { None }

/// 點 (x, y)（實體像素）是否落在任一個已連接的螢幕上
fn on_any_monitor(w: &tao::window::Window, x: i32, y: i32) -> bool {
    w.available_monitors().any(|m| {
        let (p, s) = (m.position(), m.size());
        x >= p.x && y >= p.y && x < p.x + s.width as i32 && y < p.y + s.height as i32
    })
}

/// 內容區在螢幕上的位置與大小（實體像素）
fn content_rect(w: &tao::window::Window) -> crate::bubble::Rect {
    let pos = w.inner_position().or_else(|_| w.outer_position()).unwrap_or_default();
    // macOS：tao 的 inner_size 讀的是它自己的 view，被 wry 的 WebView 取代後不再跟著視窗變大小（永遠是初始大小），
    // 用它算位置會讓寵物每次改大小就往旁邊跑、面板被裁切。視窗無邊框，外框大小 = 內容區大小
    #[cfg(target_os = "macos")]
    let size = w.outer_size();
    #[cfg(not(target_os = "macos"))]
    let size = w.inner_size();
    crate::bubble::Rect { x: pos.x, y: pos.y, w: size.width as i32, h: size.height as i32 }
}

/// 移動視窗外框左上角到 (x, y)（實體像素）。
/// Windows / 其他平台：照原本用 tao 的 `set_outer_position`。
/// macOS：tao 的 `set_outer_position` / `set_inner_size` 是排進主執行緒佇列「稍後」才執行，
/// 但 `outer_position` 等讀取是立即的 → 拖曳、泡泡 / 面板改大小接連發生時會讀到舊位置，寵物上下飄移。
/// 所以 macOS 改成當下同步設定。
/// 沒有泡泡時的寵物視窗大小（實體像素）與泡泡方向，連同記錄時的縮放比例。
/// 讀取時換算成視窗目前的比例：拖到縮放比例不同的螢幕（Retina ↔ 1x、Windows 100% ↔ 150%）後，
/// 用舊比例的大小算「寵物在視窗裡的哪裡」會差一截，泡泡出現 / 消失或存位置時寵物就會跳
#[derive(Default)]
struct FrameState(std::cell::Cell<Option<((i32, i32), bool, f64)>>);
impl FrameState {
    fn get(&self, sf: f64) -> Option<((i32, i32), bool)> {
        self.0.get().map(|((w, h), below, s0)| {
            let k = if s0 > 0.0 { sf / s0 } else { 1.0 };
            (((w as f64 * k).round() as i32, (h as f64 * k).round() as i32), below)
        })
    }
    fn set(&self, base: (i32, i32), below: bool, sf: f64) { self.0.set(Some((base, below, sf))); }
}

/// 拖曳中上一次的原生游標位置（`native_cursor` 的座標系）；按下時設定、放開（savePos）時清掉
static DRAG_CURSOR: Mutex<Option<(f64, f64)>> = Mutex::new(None);

/// 原生游標位置。Windows：實體像素（tao 已把程式設為 per-monitor DPI aware，與 `outer_position` 同座標系，
/// 跨縮放不同的螢幕也連續）。macOS：點（Cocoa 螢幕座標，左下為原點；各螢幕單位一致）。
#[cfg(target_os = "windows")]
fn native_cursor() -> Option<(f64, f64)> {
    #[repr(C)]
    struct Point { x: i32, y: i32 }
    extern "system" { fn GetCursorPos(p: *mut Point) -> i32; }
    let mut p = Point { x: 0, y: 0 };
    (unsafe { GetCursorPos(&mut p) } != 0).then(|| (p.x as f64, p.y as f64))
}
#[cfg(target_os = "macos")]
fn native_cursor() -> Option<(f64, f64)> {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgPoint { x: f64, y: f64 }
    let m: CgPoint = unsafe { objc::msg_send![objc::class!(NSEvent), mouseLocation] };
    Some((m.x, m.y))
}
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn native_cursor() -> Option<(f64, f64)> { None }

/// 依原生游標位移（`native_cursor` 的單位）移動視窗。
/// macOS 直接在點座標上搬 frame（不經縮放比例換算，跨 Retina / 1x 螢幕也不跳、不累積四捨五入誤差）
#[cfg(target_os = "macos")]
fn move_window_by(w: &tao::window::Window, dx: f64, dy: f64) {
    use tao::platform::macos::WindowExtMacOS;
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgRect { x: f64, y: f64, w: f64, h: f64 }
    let ns: *mut std::ffi::c_void = w.ns_window();
    if ns.is_null() { return; }
    unsafe {
        let win: &objc::runtime::Object = &*(ns as *const objc::runtime::Object);
        let f: CgRect = objc::msg_send![win, frame];
        // 兩者都是左下為原點，y 往上，位移直接相加
        let rect = CgRect { x: f.x + dx, y: f.y + dy, ..f };
        let _: () = objc::msg_send![win, setFrame: rect display: true];
    }
}
#[cfg(not(target_os = "macos"))]
fn move_window_by(w: &tao::window::Window, dx: f64, dy: f64) {
    let pos = w.outer_position().unwrap_or_default();
    set_window_pos(w, pos.x + dx.round() as i32, pos.y + dy.round() as i32);
}

/// Windows：同步把視窗放到置頂層最上面（不移動、不改大小、不搶焦點）。
/// tao 的 `set_always_on_top(true)` 在旗標本來就是 true 時不會呼叫 SetWindowPos，救不回被蓋掉的置頂
#[cfg(target_os = "windows")]
fn force_topmost(w: &tao::window::Window) {
    use tao::platform::windows::WindowExtWindows;
    extern "system" { fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32; }
    // HWND_TOPMOST = -1；SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE
    unsafe { SetWindowPos(w.hwnd() as isize, -1, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0010); }
}

/// Windows：視窗目前有沒有 WS_EX_TOPMOST
#[cfg(target_os = "windows")]
fn is_topmost(w: &tao::window::Window) -> bool {
    use tao::platform::windows::WindowExtWindows;
    extern "system" { fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize; }
    unsafe { GetWindowLongPtrW(w.hwnd() as isize, -20) & 0x0000_0008 != 0 }
}

fn set_window_pos(w: &tao::window::Window, x: i32, y: i32) {
    #[cfg(target_os = "macos")]
    { let s = w.outer_size(); mac_set_frame(w, x, y, s.width, s.height); }
    #[cfg(not(target_os = "macos"))]
    w.set_outer_position(tao::dpi::PhysicalPosition::new(x, y));
}

/// macOS：同步設定視窗外框（實體像素，左上為原點）。座標換算與 tao 相同（以主螢幕高度翻轉 y、除以視窗縮放比例）。
/// 視窗無邊框（decorations: false），外框 = 內容區。
#[cfg(target_os = "macos")]
fn mac_set_frame(w: &tao::window::Window, x: i32, y: i32, width: u32, height: u32) {
    use tao::platform::macos::WindowExtMacOS;
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgRect { x: f64, y: f64, w: f64, h: f64 } // = NSRect {{origin}, {size}}（64 位元為 double）
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGMainDisplayID() -> u32;
        fn CGDisplayPixelsHigh(display: u32) -> usize;
    }
    let ns: *mut std::ffi::c_void = w.ns_window();
    if ns.is_null() { return; }
    let sf = w.scale_factor();
    let (lx, ly, lw, lh) = (x as f64 / sf, y as f64 / sf, width as f64 / sf, height as f64 / sf);
    let main_h = unsafe { CGDisplayPixelsHigh(CGMainDisplayID()) } as f64;
    let rect = CgRect { x: lx, y: main_h - (ly + lh), w: lw, h: lh };
    unsafe {
        let win: &objc::runtime::Object = &*(ns as *const objc::runtime::Object);
        let _: () = objc::msg_send![win, setFrame: rect display: true];
    }
}

/// macOS：把寵物視窗類別的 `constrainFrameRect:toScreen:` 換成「原樣回傳」，視窗可以移到選單列上方 / 螢幕外。
/// 換的是 tao 的視窗類別（這個程式只有寵物一個 tao 視窗；系統對話框是別的類別，不受影響）。
#[cfg(target_os = "macos")]
unsafe fn mac_disable_frame_constraint(win: &objc::runtime::Object) {
    use objc::runtime::{Class, Imp, Object, Sel};
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgRect { x: f64, y: f64, w: f64, h: f64 }
    extern "C" fn keep_frame(_this: &Object, _sel: Sel, frame: CgRect, _screen: *mut Object) -> CgRect { frame }
    extern "C" {
        fn class_replaceMethod(cls: *const Class, name: Sel, imp: Imp, types: *const std::os::raw::c_char) -> Option<Imp>;
    }
    let cls = objc::runtime::object_getClass(win as *const Object);
    if cls.is_null() { return; }
    let imp: Imp = std::mem::transmute(keep_frame as extern "C" fn(&Object, Sel, CgRect, *mut Object) -> CgRect);
    let types = b"{CGRect={CGPoint=dd}{CGSize=dd}}@:{CGRect={CGPoint=dd}{CGSize=dd}}@\0";
    class_replaceMethod(cls, objc::sel!(constrainFrameRect:toScreen:), imp, types.as_ptr() as *const _);
}

/// 測試版限定：用 WKWebView 的 takeSnapshot 把寵物視窗畫面存成 PNG（透明背景保留 alpha）。
/// 只截自己的視窗內容，不需要螢幕錄製權限。結果寫進 pet-debug.log
#[cfg(all(debug_assertions, target_os = "macos"))]
fn snapshot_webview(wv: &wry::WebView, path: &str) {
    use objc::runtime::{Object, BOOL, YES};
    use std::ffi::c_void;
    use wry::WebViewExtMacOS;
    let web = wv.webview();
    let web_ptr = &*web as *const _ as *mut Object;
    let path = path.to_string();
    let block = block2::RcBlock::new(move |image: *mut c_void, _err: *mut c_void| unsafe {
        if image.is_null() { debug_note(&format!("snapshot 失敗：{path}")); return; }
        let img = image as *mut Object;
        let tiff: *mut Object = objc::msg_send![img, TIFFRepresentation];
        let rep: *mut Object = objc::msg_send![objc::class!(NSBitmapImageRep), imageRepWithData: tiff];
        let props: *mut Object = objc::msg_send![objc::class!(NSDictionary), dictionary];
        let png: *mut Object = objc::msg_send![rep, representationUsingType: 4usize properties: props]; // NSBitmapImageFileTypePNG
        let c = std::ffi::CString::new(path.as_str()).unwrap_or_default();
        let ns_path: *mut Object = objc::msg_send![objc::class!(NSString), stringWithUTF8String: c.as_ptr()];
        let ok: BOOL = if png.is_null() { objc::runtime::NO } else { objc::msg_send![png, writeToFile: ns_path atomically: true] };
        debug_note(&format!("snapshot {}：{path}", if ok == YES { "完成" } else { "存檔失敗" }));
    });
    unsafe {
        let nil: *mut Object = std::ptr::null_mut();
        let _: () = objc::msg_send![web_ptr, takeSnapshotWithConfiguration: nil completionHandler: &*block as *const _ as *const c_void];
    }
}

/// 前端 `hitRects` 訊息的矩形清單（[x, y, w, h]，視窗內 CSS 像素）
#[cfg(target_os = "macos")]
fn parse_hit_rects(v: &serde_json::Value) -> Vec<[f64; 4]> {
    v.get("rects").and_then(|r| r.as_array()).map(|a| a.iter().filter_map(|r| {
        let r = r.as_array()?;
        let n = |i: usize| r.get(i).and_then(|x| x.as_f64());
        Some([n(0)?, n(1)?, n(2)?, n(3)?])
    }).collect()).unwrap_or_default()
}

/// macOS：滑鼠在可點範圍（寵物、F3 小寵物、面板）外就讓視窗忽略滑鼠（照常顯示、點擊穿透到底下的視窗）。
/// 按著滑鼠鍵時不切換（拖曳中游標可能跑出範圍）。`rects` 為 None（還沒收到前端回報）時整個視窗可點。
#[cfg(target_os = "macos")]
fn mac_update_mouse_passthrough(w: &tao::window::Window, rects: Option<&[[f64; 4]]>) {
    use tao::platform::macos::WindowExtMacOS;
    use std::sync::atomic::{AtomicBool, Ordering};
    static IGNORING: AtomicBool = AtomicBool::new(false);
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgPoint { x: f64, y: f64 }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CgRect { x: f64, y: f64, w: f64, h: f64 }
    let ns: *mut std::ffi::c_void = w.ns_window();
    if ns.is_null() { return; }
    unsafe {
        let win: &objc::runtime::Object = &*(ns as *const objc::runtime::Object);
        let pressed: usize = objc::msg_send![objc::class!(NSEvent), pressedMouseButtons];
        if pressed != 0 { return; }
        // 都是 Cocoa 螢幕座標（點，左下為原點）→ 換成視窗內左上為原點
        let m: CgPoint = objc::msg_send![objc::class!(NSEvent), mouseLocation];
        let f: CgRect = objc::msg_send![win, frame];
        let (lx, ly) = (m.x - f.x, f.y + f.h - m.y);
        let inside = match rects {
            None => true,
            Some(rs) => rs.iter().any(|r| lx >= r[0] && lx < r[0] + r[2] && ly >= r[1] && ly < r[1] + r[3]),
        };
        let ignore = !inside;
        if IGNORING.swap(ignore, Ordering::Relaxed) != ignore {
            let _: () = objc::msg_send![win, setIgnoresMouseEvents: ignore];
        }
    }
}

/// 內容區左上角相對外框左上角的位移（看不見的邊框寬度）
fn frame_offset(w: &tao::window::Window) -> (i32, i32) {
    match (w.inner_position(), w.outer_position()) {
        (Ok(i), Ok(o)) => (i.x - o.x, i.y - o.y),
        _ => (0, 0),
    }
}

fn data_dir() -> std::path::PathBuf {
    let home = crate::home_dir().unwrap_or_else(|| ".".into());
    crate::app_dir_in(std::path::Path::new(&home)).join("data")
}

fn save_scale(s: f32) {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("pet-scale"), s.to_string());
}

/// F2 閉嘴模式：檔案內容 "1" 代表開，沒有檔案或其他內容都是關（預設關）
fn load_quiet() -> bool {
    std::fs::read_to_string(data_dir().join("quiet")).map(|s| s.trim() == "1").unwrap_or(false)
}

fn save_quiet(on: bool) {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("quiet"), if on { "1" } else { "0" });
}

fn save_position(x: i32, y: i32) {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("position"), format!("{}\n{}", x, y));
}

fn load_position() -> Option<(i32, i32)> {
    let data = std::fs::read_to_string(data_dir().join("position")).ok()?;
    let mut lines = data.trim().lines();
    let x: i32 = lines.next()?.parse().ok()?;
    let y: i32 = lines.next()?.parse().ok()?;
    Some((x, y))
}