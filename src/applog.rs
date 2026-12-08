//! 診斷紀錄：正式版也會寫，用來追查「程序還在但寵物不見」之類的狀況（docs/BEHAVIOR.md §10）
//!
//! - 位置：`<文件>/.pawpeek/logs/pawpeek-YYYY-MM-DD.log`（本地日期，一天一個檔）
//! - 只保留最近 3 天：daemon 啟動時與跨日寫入時刪掉更舊的檔
//! - 每行：`HH:MM:SS.mmm [pid] 訊息`

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 保留幾天（含今天）
pub const KEEP_DAYS: i64 = 3;
const PREFIX: &str = "pawpeek-";
const SUFFIX: &str = ".log";

/// 上次寫入的日期：跨日時才清理舊檔
static LAST_DATE: Mutex<Option<chrono::NaiveDate>> = Mutex::new(None);

pub fn log_dir() -> PathBuf {
    crate::config::app_dir().join("logs")
}

/// 寫一行紀錄（失敗就算了，不影響寵物）
pub fn note(msg: &str) {
    let now = chrono::Local::now();
    let today = now.date_naive();
    let dir = log_dir();
    {
        let mut last = LAST_DATE.lock().unwrap_or_else(|e| e.into_inner());
        if *last != Some(today) {
            let _ = std::fs::create_dir_all(&dir);
            prune(&dir, today);
            *last = Some(today);
        }
    }
    let path = dir.join(format!("{PREFIX}{}{SUFFIX}", today.format("%Y-%m-%d")));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{} [{}] {}", now.format("%H:%M:%S%.3f"), std::process::id(), msg);
    }
}

/// 刪掉 `today` 往前超過 KEEP_DAYS 天的紀錄檔（只動符合檔名格式的檔）
pub fn prune(dir: &Path, today: chrono::NaiveDate) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        if is_expired(name, today) { let _ = std::fs::remove_file(e.path()); }
    }
}

fn is_expired(name: &str, today: chrono::NaiveDate) -> bool {
    let Some(date) = name.strip_prefix(PREFIX).and_then(|s| s.strip_suffix(SUFFIX)) else { return false };
    let Ok(date) = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d") else { return false };
    (today - date).num_days() >= KEEP_DAYS
}

/// daemon 裡程式崩潰（panic）時先寫進紀錄再照原本方式處理
pub fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        note(&format!("程式崩潰（panic）：{info}"));
        prev(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> chrono::NaiveDate { chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap() }

    #[test]
    fn keeps_last_three_days() {
        let today = d("2026-12-08");
        assert!(!is_expired("pawpeek-2026-12-08.log", today));
        assert!(!is_expired("pawpeek-2026-12-06.log", today));
        assert!(is_expired("pawpeek-2026-12-05.log", today));
        assert!(is_expired("pawpeek-2025-12-31.log", today));
    }

    #[test]
    fn ignores_other_files() {
        let today = d("2026-12-08");
        assert!(!is_expired("notes.txt", today));
        assert!(!is_expired("pawpeek-abc.log", today));
        assert!(!is_expired("pet-debug.log", today));
    }
}
