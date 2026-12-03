use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::data::{is_pid_stopped_in_proc, runtime_dir, strip_ansi};

const STALL_THRESHOLD_SECS: u64 = 60;
const LOG_TAIL_LINES: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadEngine {
    Standalone,
    Steam,
}

impl DownloadEngine {
    pub fn label(self) -> &'static str {
        match self {
            DownloadEngine::Standalone => "Standalone",
            DownloadEngine::Steam => "Steam",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadState {
    Running,
    Starting,
    Paused,
    Stalled,
    Completed,
    Failed,
    OfflineQueue,
    UpdatePending,
}

impl DownloadState {
    pub fn label(self) -> &'static str {
        match self {
            DownloadState::Running => "RUNNING",
            DownloadState::Starting => "STARTING",
            DownloadState::Paused => "PAUSED",
            DownloadState::Stalled => "STALLED",
            DownloadState::Completed => "COMPLETED",
            DownloadState::Failed => "FAILED",
            DownloadState::OfflineQueue => "STEAM IDLE",
            DownloadState::UpdatePending => "UPDATE",
        }
    }

    pub fn short_badge(self) -> &'static str {
        match self {
            DownloadState::Running => "[RUN]",
            DownloadState::Starting => "[START]",
            DownloadState::Paused => "[PAUSED]",
            DownloadState::Stalled => "[STALL]",
            DownloadState::Completed => "[DONE]",
            DownloadState::Failed => "[FAIL]",
            DownloadState::OfflineQueue => "[IDLE]",
            DownloadState::UpdatePending => "[UPD]",
        }
    }

    fn sort_rank(self) -> u8 {
        match self {
            DownloadState::Running => 0,
            DownloadState::Paused => 1,
            DownloadState::Stalled => 2,
            DownloadState::Starting => 3,
            DownloadState::Failed => 4,
            DownloadState::Completed => 5,
            DownloadState::UpdatePending => 6,
            DownloadState::OfflineQueue => 7,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadTask {
    pub engine: DownloadEngine,
    pub state: DownloadState,
    pub appid: String,
    pub title: String,
    pub percent: u16,
    pub bytes_info: String,
    pub pid: Option<u32>,
    pub target_dir: String,
    pub ref_path: PathBuf,
    pub log_path: Option<PathBuf>,
    pub log_tail: Vec<String>,
}

/// Format integer bytes into B, KB, MB, or GB matching bash download telemetry.
pub fn format_bytes(bytes: u64) -> String {
    if bytes >= 1_073_741_824 {
        let gb = bytes / 1_073_741_824;
        let rem = (bytes % 1_073_741_824) / 104_857_600;
        format!("{gb}.{rem} GB")
    } else if bytes >= 1_048_576 {
        format!("{} MB", bytes / 1_048_576)
    } else if bytes >= 1024 {
        format!("{} KB", bytes / 1024)
    } else {
        format!("{bytes} B")
    }
}

/// Format megabytes cleanly as MB or GB for progress Gauge labels.
pub fn format_mb(mb: f64) -> String {
    if mb >= 1024.0 {
        format!("{:.2} GB", mb / 1024.0)
    } else {
        format!("{mb:.2} MB")
    }
}

fn has_control_chars(s: &str) -> bool {
    s.bytes().any(|b| b == b'\t' || b == b'\r' || b == b'\n')
}

/// Parse depot-dl log lines into (percent, bytes_summary, state).
pub fn parse_depot_dl_log(content: &str) -> (u16, String, DownloadState) {
    let mut tot_mb = 0.0_f64;
    let mut dl_mb = 0.0_f64;
    let mut has_dl = false;
    let mut done = false;
    let mut err = false;

    for line in content.lines() {
        let clean = strip_ansi(line);
        let trimmed = clean.trim();
        if trimmed.starts_with("[DEPOT_START]") {
            for tok in trimmed.split_whitespace() {
                if let Some(rest) = tok.strip_prefix('(') {
                    let num_str = rest.trim_end_matches(|c: char| !c.is_ascii_digit() && c != '.');
                    if let Ok(val) = num_str.parse::<f64>() {
                        tot_mb += val;
                    }
                }
            }
        } else if let Some(rest) = trimmed.strip_prefix("[PROGRESS] Transferred:")
            && let Some(first_num) = rest.split_whitespace().next()
            && let Ok(val) = first_num.parse::<f64>()
        {
            dl_mb = val;
            has_dl = true;
        } else if trimmed.starts_with("[SUCCESS]") {
            done = true;
        } else if trimmed.starts_with("[ERROR]") {
            err = true;
        }
    }

    if done {
        let final_dl = if has_dl { dl_mb } else { tot_mb };
        let final_tot = if tot_mb > 0.0 { tot_mb } else { dl_mb };
        return (
            100,
            format!("{} / {}", format_mb(final_dl), format_mb(final_tot)),
            DownloadState::Completed,
        );
    }
    if err && !has_dl {
        return (0, "0.00 MB / 0.00 MB".to_string(), DownloadState::Failed);
    }
    if tot_mb > 0.0 && has_dl {
        let pct = ((dl_mb / tot_mb) * 100.0).floor().clamp(0.0, 100.0) as u16;
        return (
            pct,
            format!("{} / {}", format_mb(dl_mb), format_mb(tot_mb)),
            DownloadState::Running,
        );
    }
    if tot_mb > 0.0 {
        return (
            0,
            format!("0.00 MB / {}", format_mb(tot_mb)),
            DownloadState::Starting,
        );
    }
    if has_dl {
        return (
            0,
            format!("{} transferred", format_mb(dl_mb)),
            DownloadState::Running,
        );
    }
    (0, "0.00 MB / 0.00 MB".to_string(), DownloadState::Starting)
}

/// Extract the last `max_lines` ANSI-stripped lines from a log file.
pub fn tail_last_lines(content: &str, max_lines: usize) -> Vec<String> {
    if max_lines == 0 {
        return Vec::new();
    }
    let mut lines: Vec<String> = content.lines().map(strip_ansi).collect();
    if lines.len() > max_lines {
        lines.drain(0..(lines.len() - max_lines));
    }
    lines
}

fn parse_stage_dir_name(dir_name: &str) -> (Option<String>, Option<u32>) {
    let Some(rest) = dir_name.strip_prefix("depot_dl_") else {
        return (None, None);
    };
    let Some((app_part, pid_part)) = rest.rsplit_once('_') else {
        return (None, None);
    };
    let appid = (!app_part.is_empty()).then(|| app_part.to_string());
    let pid = pid_part.parse::<u32>().ok();
    (appid, pid)
}

fn file_mtime_secs(path: &Path) -> Option<u64> {
    let meta = fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    modified
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

/// Parse one standalone staging directory (`status.info` + `download.log`).
pub fn parse_staging_dir(
    stage_dir: &Path,
    now_secs: u64,
    is_pid_alive: impl Fn(u32) -> bool,
    is_pid_stopped: impl Fn(u32) -> bool,
) -> Option<DownloadTask> {
    if !stage_dir.is_dir() {
        return None;
    }

    let dir_name = stage_dir.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let (mut appid, mut pid) = parse_stage_dir_name(dir_name);
    let mut title = "Standalone CDN Download".to_string();
    let mut target_dir = String::new();
    let mut log_path = stage_dir.join("download.log");
    let mut status_override = String::new();

    let status_file = stage_dir.join("status.info");
    if let Ok(content) = fs::read_to_string(&status_file) {
        for line in content.lines() {
            if let Some(v) = line.strip_prefix("APPID=") {
                let v = v.trim();
                if !v.is_empty() {
                    appid = Some(v.to_string());
                }
            } else if let Some(v) = line.strip_prefix("TITLE=") {
                let v = v.trim();
                if !v.is_empty() {
                    title = v.to_string();
                }
            } else if let Some(v) = line.strip_prefix("TARGET_DIR=") {
                target_dir = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("PID=") {
                if let Ok(parsed) = v.trim().parse::<u32>() {
                    pid = Some(parsed);
                }
            } else if let Some(v) = line.strip_prefix("LOG_FILE=") {
                let p = PathBuf::from(v.trim());
                if p.is_file() {
                    log_path = p;
                }
            } else if let Some(v) = line.strip_prefix("STATUS=") {
                status_override = v.trim().to_ascii_uppercase();
            }
        }
    }

    let appid = appid?;
    let active_pid = pid?;
    if !is_pid_alive(active_pid) {
        return None;
    }
    if has_control_chars(&appid) || has_control_chars(&title) || has_control_chars(&target_dir) {
        return None;
    }

    let log_content = fs::read_to_string(&log_path).unwrap_or_default();
    let (mut percent, bytes_info, mut state) = parse_depot_dl_log(&log_content);
    let log_tail = tail_last_lines(&log_content, LOG_TAIL_LINES);

    if is_pid_stopped(active_pid) || status_override == "PAUSED" {
        state = DownloadState::Paused;
    } else if status_override == "COMPLETED" {
        state = DownloadState::Completed;
        percent = 100;
    } else if status_override == "FAILED" {
        state = DownloadState::Failed;
    } else if matches!(state, DownloadState::Running | DownloadState::Starting)
        && let Some(mtime) = file_mtime_secs(&log_path)
        && now_secs.saturating_sub(mtime) >= STALL_THRESHOLD_SECS
    {
        state = DownloadState::Stalled;
    }

    Some(DownloadTask {
        engine: DownloadEngine::Standalone,
        state,
        appid,
        title,
        percent,
        bytes_info,
        pid: Some(active_pid),
        target_dir,
        ref_path: stage_dir.to_path_buf(),
        log_path: log_path.is_file().then_some(log_path),
        log_tail,
    })
}

fn parse_vdf_kv(line: &str) -> Option<(&str, &str)> {
    let mut rest = line.trim_start();
    rest = rest.strip_prefix('"')?;
    let k_end = rest.find('"')?;
    let key = &rest[..k_end];
    rest = rest[k_end + 1..].trim_start();
    rest = rest.strip_prefix('"')?;
    let v_end = rest.find('"')?;
    Some((key, &rest[..v_end]))
}

/// Parse a Steam `appmanifest_<appid>.acf` file for active or queued download progress.
pub fn parse_acf_manifest(acf_path: &Path, steam_running: bool) -> Option<DownloadTask> {
    let content = fs::read_to_string(acf_path).ok()?;
    let mut appid = String::new();
    let mut name = String::new();
    let mut installdir = String::new();
    let mut state_flags: u64 = 0;
    let mut bytes_dl: u64 = 0;
    let mut bytes_total: u64 = 0;

    for line in content.lines() {
        let Some((key, val)) = parse_vdf_kv(line) else {
            continue;
        };
        match key {
            "appid" if appid.is_empty() => appid = val.to_string(),
            "name" if name.is_empty() => name = val.to_string(),
            "installdir" if installdir.is_empty() => installdir = val.to_string(),
            "StateFlags" => state_flags = val.parse::<u64>().unwrap_or(0),
            "BytesDownloaded" => bytes_dl = val.parse::<u64>().unwrap_or(0),
            "BytesToDownload" => bytes_total = val.parse::<u64>().unwrap_or(0),
            _ => {}
        }
    }

    if appid.is_empty() {
        return None;
    }

    let state = if state_flags == 4 {
        return None;
    } else if (state_flags & 512) != 0 {
        if steam_running {
            DownloadState::Paused
        } else {
            DownloadState::OfflineQueue
        }
    } else if (state_flags & 1024) != 0 {
        if steam_running {
            DownloadState::Running
        } else {
            DownloadState::OfflineQueue
        }
    } else if (state_flags & 2) != 0 {
        DownloadState::UpdatePending
    } else {
        return None;
    };

    if has_control_chars(&name) || has_control_chars(&installdir) {
        return None;
    }

    let percent = if bytes_total > 0 {
        bytes_dl
            .saturating_mul(100)
            .div_euclid(bytes_total)
            .min(100) as u16
    } else {
        0
    };
    let bytes_info = format!("{} / {}", format_bytes(bytes_dl), format_bytes(bytes_total));
    let target_dir = acf_path
        .parent()
        .map(|p| p.join("common").join(&installdir))
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();

    Some(DownloadTask {
        engine: DownloadEngine::Steam,
        state,
        appid,
        title: if name.is_empty() { installdir } else { name },
        percent,
        bytes_info,
        pid: None,
        target_dir,
        ref_path: acf_path.to_path_buf(),
        log_path: None,
        log_tail: Vec::new(),
    })
}

fn is_pid_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).is_dir()
}

fn is_steam_client_running() -> bool {
    let Ok(entries) = fs::read_dir("/proc") else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(s) = name.to_str() else {
            continue;
        };
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Ok(comm) = fs::read_to_string(entry.path().join("comm"))
            && comm.trim() == "steam"
        {
            return true;
        }
    }
    false
}

fn discover_steamapps_dirs() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(sr) = env::var("STEAM_ROOT")
        && !sr.trim().is_empty()
    {
        roots.push(PathBuf::from(sr.trim()));
    }
    if let Ok(home) = env::var("HOME")
        && !home.trim().is_empty()
    {
        let h = Path::new(home.trim());
        roots.push(h.join(".local/share/Steam"));
        roots.push(h.join(".steam/steam"));
        roots.push(h.join(".steam/root"));
    }

    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut push_if_dir = |candidate: PathBuf| {
        if candidate.is_dir() {
            let key = fs::canonicalize(&candidate).unwrap_or_else(|_| candidate.clone());
            if seen.insert(key) {
                dirs.push(candidate);
            }
        }
    };

    for root in roots {
        if !root.is_dir() {
            continue;
        }
        push_if_dir(root.join("steamapps"));
        for vdf in [
            root.join("steamapps/libraryfolders.vdf"),
            root.join("config/libraryfolders.vdf"),
        ] {
            let Ok(content) = fs::read_to_string(&vdf) else {
                continue;
            };
            for line in content.lines() {
                if let Some((key, val)) = parse_vdf_kv(line)
                    && key == "path"
                {
                    push_if_dir(Path::new(val).join("steamapps"));
                }
            }
        }
    }
    dirs
}

/// Collect unified download tasks from standalone staging directories and Steam ACF manifests.
pub fn load_download_tasks() -> Vec<DownloadTask> {
    let run_dir = runtime_dir();
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let mut tasks = Vec::new();
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();

    if let Ok(entries) = fs::read_dir(&run_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(name) = path.file_name().and_then(|s| s.to_str())
                && name.starts_with("depot_dl_")
                && seen_paths.insert(path.clone())
                && let Some(task) =
                    parse_staging_dir(&path, now_secs, is_pid_alive, is_pid_stopped_in_proc)
            {
                tasks.push(task);
            }
        }
    }

    let staging_sub = run_dir.join("staging");
    if staging_sub.is_dir()
        && let Ok(entries) = fs::read_dir(&staging_sub)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if seen_paths.insert(path.clone())
                && let Some(task) =
                    parse_staging_dir(&path, now_secs, is_pid_alive, is_pid_stopped_in_proc)
            {
                tasks.push(task);
            }
        }
    }

    let steam_live = is_steam_client_running();
    for steamapps in discover_steamapps_dirs() {
        let Ok(entries) = fs::read_dir(&steamapps) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if fname.starts_with("appmanifest_")
                && fname.ends_with(".acf")
                && path.is_file()
                && let Some(task) = parse_acf_manifest(&path, steam_live)
            {
                tasks.push(task);
            }
        }
    }

    tasks.sort_by(|a, b| {
        let eng_a = u8::from(a.engine != DownloadEngine::Standalone);
        let eng_b = u8::from(b.engine != DownloadEngine::Standalone);
        a.state
            .sort_rank()
            .cmp(&b.state.sort_rank())
            .then(eng_a.cmp(&eng_b))
            .then(a.appid.cmp(&b.appid))
    });
    tasks
}

fn send_signal(pid: u32, sig: &str) -> Result<(), String> {
    let status = Command::new("kill")
        .args([sig, &pid.to_string()])
        .status()
        .map_err(|e| format!("Failed to invoke kill {sig} {pid}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("kill {sig} {pid} exited with {status}"))
    }
}

/// Toggle pause/resume on a standalone downloader via SIGSTOP/SIGCONT.
pub fn toggle_pause_download(task: &DownloadTask) -> Result<String, String> {
    if task.engine != DownloadEngine::Standalone {
        return Err(
            "Pause/Resume controls apply to Standalone downloads (Steam Client is external)"
                .to_string(),
        );
    }
    let Some(pid) = task.pid else {
        return Err("No downloader PID recorded for this task".to_string());
    };
    if !is_pid_alive(pid) {
        return Err(format!("Downloader PID {pid} is no longer active"));
    }

    if is_pid_stopped_in_proc(pid) || task.state == DownloadState::Paused {
        send_signal(pid, "-CONT")?;
        Ok(format!("Resumed {} (SIGCONT -> PID {pid})", task.title))
    } else {
        send_signal(pid, "-STOP")?;
        Ok(format!("Paused {} (SIGSTOP -> PID {pid})", task.title))
    }
}

pub(crate) fn remove_staging_under(root: &Path, target: &Path) -> Result<PathBuf, String> {
    let canon_root = fs::canonicalize(root)
        .map_err(|e| format!("Failed to resolve runtime dir {}: {e}", root.display()))?;
    let canon_target = fs::canonicalize(target)
        .map_err(|e| format!("Failed to resolve staging dir {}: {e}", target.display()))?;
    if canon_target == canon_root || !canon_target.starts_with(&canon_root) {
        return Err(format!(
            "Refusing to remove directory outside runtime root: {}",
            target.display()
        ));
    }
    fs::remove_dir_all(&canon_target).map_err(|e| {
        format!(
            "Failed to clean staging dir {}: {e}",
            canon_target.display()
        )
    })?;
    Ok(canon_target)
}

/// Terminate a standalone downloader (SIGTERM) and remove its runtime staging directory.
pub fn cancel_download(task: &DownloadTask) -> Result<String, String> {
    if task.engine != DownloadEngine::Standalone {
        return Err("Cancel/cleanup never deletes Steam appmanifest_*.acf files".to_string());
    }
    if let Some(pid) = task.pid
        && is_pid_alive(pid)
    {
        if is_pid_stopped_in_proc(pid) || task.state == DownloadState::Paused {
            let _ = send_signal(pid, "-CONT");
        }
        send_signal(pid, "-TERM")?;
    }
    if task.ref_path.exists() {
        remove_staging_under(&runtime_dir(), &task.ref_path)?;
    }
    Ok(format!(
        "Cancelled & cleaned {} ({})",
        task.title, task.appid
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let dir = env::temp_dir().join(format!("{prefix}_{}_{}", std::process::id(), nanos));
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn parse_depot_dl_log_tracks_progress_completion_and_errors() {
        let partial = "\
[DEPOT_START] Depot 105601 (100.0 MB)
[DEPOT_START] Depot 105602 (100.0 MB)
[PROGRESS] Transferred: 50.0 MB (10 files)
";
        let (pct, bytes, state) = parse_depot_dl_log(partial);
        assert_eq!(pct, 25);
        assert_eq!(bytes, "50.00 MB / 200.00 MB");
        assert_eq!(state, DownloadState::Running);

        let complete = format!("{partial}[SUCCESS] All depots complete.\n");
        let (pct, _bytes, state) = parse_depot_dl_log(&complete);
        assert_eq!(pct, 100);
        assert_eq!(state, DownloadState::Completed);

        let failed = "[ERROR] 401 unauthorized\n";
        let (pct, _bytes, state) = parse_depot_dl_log(failed);
        assert_eq!(pct, 0);
        assert_eq!(state, DownloadState::Failed);
    }

    #[test]
    fn parse_staging_dir_reads_status_info_tail10_paused_stalled_and_skips_dead_pid() {
        let tmp = TempDir::new("gamectl_tui_dl_stage");
        let stage = tmp.0.join("depot_dl_105600_4242");
        fs::create_dir_all(&stage).expect("mkdir stage");
        let log_path = stage.join("download.log");
        let mut log_body = String::from(
            "[DEPOT_START] Depot 105601 (100.0 MB)\n[PROGRESS] Transferred: 42.5 MB\n",
        );
        for i in 1..=12 {
            log_body.push_str(&format!("\x1b[36mline-{i:02}\x1b[0m\n"));
        }
        fs::write(&log_path, log_body).expect("write log");
        fs::write(
            stage.join("status.info"),
            format!(
                "APPID=105600\nTITLE=Terraria\nTARGET_DIR=/games/Terraria\nPID=4242\nLOG_FILE={}\nSTATUS=DOWNLOADING\n",
                log_path.display()
            ),
        )
        .expect("write status.info");

        let mtime = file_mtime_secs(&log_path).unwrap_or(1_000);
        // Dead PID is purged/skipped
        assert!(parse_staging_dir(&stage, mtime, |_| false, |_| false).is_none());

        // Live running PID
        let running =
            parse_staging_dir(&stage, mtime + 5, |p| p == 4242, |_| false).expect("running task");
        assert_eq!(running.appid, "105600");
        assert_eq!(running.title, "Terraria");
        assert_eq!(running.percent, 42);
        assert_eq!(running.bytes_info, "42.50 MB / 100.00 MB");
        assert_eq!(running.state, DownloadState::Running);
        assert_eq!(running.log_tail.len(), 10);
        assert_eq!(
            running.log_tail.first().map(String::as_str),
            Some("line-03")
        );
        assert_eq!(running.log_tail.last().map(String::as_str), Some("line-12"));

        // Paused PID
        let paused = parse_staging_dir(&stage, mtime + 5, |_| true, |_| true).expect("paused task");
        assert_eq!(paused.state, DownloadState::Paused);

        // Stalled (>60s without log write while running)
        let stalled =
            parse_staging_dir(&stage, mtime + 75, |_| true, |_| false).expect("stalled task");
        assert_eq!(stalled.state, DownloadState::Stalled);
    }

    #[test]
    fn parse_acf_manifest_maps_stateflags_and_bytes() {
        let tmp = TempDir::new("gamectl_tui_dl_acf");
        let acf_dl = tmp.0.join("appmanifest_413150.acf");
        let mut f = File::create(&acf_dl).expect("create acf");
        writeln!(
            f,
            "\"AppState\"\n{{\n\t\"appid\" \"413150\"\n\t\"name\" \"Stardew Valley\"\n\t\"StateFlags\" \"1026\"\n\t\"BytesDownloaded\" \"524288000\"\n\t\"BytesToDownload\" \"1048576000\"\n\t\"installdir\" \"Stardew Valley\"\n}}"
        )
        .expect("write acf");

        let live = parse_acf_manifest(&acf_dl, true).expect("live steam download");
        assert_eq!(live.engine, DownloadEngine::Steam);
        assert_eq!(live.state, DownloadState::Running);
        assert_eq!(live.percent, 50);
        assert_eq!(live.bytes_info, "500 MB / 1000 MB");

        let offline = parse_acf_manifest(&acf_dl, false).expect("offline queue");
        assert_eq!(offline.state, DownloadState::OfflineQueue);

        let acf_installed = tmp.0.join("appmanifest_105600.acf");
        fs::write(
            &acf_installed,
            "\"AppState\"\n{\n\t\"appid\" \"105600\"\n\t\"name\" \"Terraria\"\n\t\"StateFlags\" \"4\"\n}\n",
        )
        .expect("write installed acf");
        assert!(parse_acf_manifest(&acf_installed, true).is_none());
    }

    #[test]
    fn cancel_download_refuses_path_outside_runtime_dir() {
        let tmp = TempDir::new("gamectl_tui_dl_guard");
        let runtime_root = tmp.0.join("runtime");
        let outside = tmp.0.join("important_games");
        let inside = runtime_root.join("depot_dl_105600_99");
        fs::create_dir_all(&runtime_root).expect("mkdir runtime");
        fs::create_dir_all(&outside).expect("mkdir outside");
        fs::create_dir_all(&inside).expect("mkdir inside");

        let err = remove_staging_under(&runtime_root, &outside).expect_err("must reject outside");
        assert!(err.contains("Refusing to remove"), "{err}");
        assert!(outside.is_dir());

        let err_root =
            remove_staging_under(&runtime_root, &runtime_root).expect_err("must reject root");
        assert!(err_root.contains("Refusing to remove"), "{err_root}");
        assert!(runtime_root.is_dir());

        remove_staging_under(&runtime_root, &inside).expect("allow staging subdir");
        assert!(!inside.exists());
    }
}
