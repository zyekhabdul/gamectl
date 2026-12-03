use std::env;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveProcess {
    pub pid: u32,
    pub title: String,
    pub dir: String,
    pub bin: String,
    pub log_file: String,
    pub scope_unit: String,
    pub sandboxed: bool,
    pub paused: bool,
    pub runtime_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameEntry {
    pub appid: String,
    pub title: String,
    pub status: String,
    pub dir: String,
    pub bin: String,
    pub store: String,
    pub is_windows: bool,
    pub has_saves: bool,
    pub snapshot_count: usize,
    pub running_pid: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct SystemSummary {
    pub os_name: String,
    pub display: String,
    pub gbe_ready: bool,
    pub active_count: usize,
    pub active_summary: String,
}

#[derive(Debug, Clone)]
pub struct ActionItem {
    pub key: char,
    pub category: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub cli_action: ActionKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionKind {
    LaunchOrManage,
    InjectGbe,
    Wrappers,
    SavesAndSync,
    WinePrefix,
    Fixes,
    LanAndPersona,
    DesktopAndShortcut,
    ProtonDb,
    UnpackStub,
}

/// Resolve the `gamectl` executable path (env override, local ./bin/gamectl, or PATH).
pub fn resolve_gamectl_bin() -> PathBuf {
    if let Ok(p) = env::var("GAMECTL_BIN")
        && !p.trim().is_empty()
    {
        return PathBuf::from(p);
    }
    let local = PathBuf::from("bin/gamectl");
    if local.exists() {
        return local;
    }
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("gamectl");
        if sibling.exists() {
            return sibling;
        }
    }
    PathBuf::from("gamectl")
}

/// Strip ANSI escape sequences from a string.
pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for nc in chars.by_ref() {
                    if nc.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Truncate a long path or string in the middle so it never wraps awkwardly.
pub fn truncate_middle(text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max_width {
        return text.to_string();
    }
    if max_width <= 3 {
        return text.chars().take(max_width).collect();
    }
    let keep = max_width - 3;
    let left_len = keep / 2;
    let right_len = keep - left_len;
    let left: String = text.chars().take(left_len).collect();
    let right: String = text
        .chars()
        .rev()
        .take(right_len)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{left}...{right}")
}

fn current_uid() -> String {
    if let Ok(uid) = env::var("UID")
        && !uid.trim().is_empty()
    {
        return uid.trim().to_string();
    }
    if let Ok(status) = fs::read_to_string("/proc/self/status")
        && let Some(line) = status.lines().find(|l| l.starts_with("Uid:"))
        && let Some(uid) = line.split_whitespace().nth(1)
    {
        return uid.to_string();
    }
    "1000".to_string()
}

pub(crate) fn runtime_dir() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_RUNTIME_DIR")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg);
    }
    PathBuf::from(format!("/tmp/gamectl-{}", current_uid()))
}

pub(crate) fn is_pid_stopped_in_proc(pid: u32) -> bool {
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    if let Some(idx) = stat.rfind(") ") {
        let state = stat[idx + 2..].chars().next().unwrap_or(' ');
        return state == 'T' || state == 't';
    }
    false
}

pub fn load_active_processes() -> Vec<ActiveProcess> {
    let dir = runtime_dir().join("active_games");
    let mut active = Vec::new();
    let Ok(entries) = fs::read_dir(&dir) else {
        return active;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("info") {
            continue;
        }
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let mut pid: Option<u32> = None;
        let mut title = String::new();
        let mut game_dir = String::new();
        let mut bin = String::new();
        let mut log_file = String::new();
        let mut scope_unit = String::new();
        let mut sandboxed = false;
        let mut runtime_type = String::new();
        for line in content.lines() {
            if let Some(v) = line.strip_prefix("PID=") {
                pid = v.trim().parse::<u32>().ok();
            } else if let Some(v) = line.strip_prefix("TITLE=") {
                title = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("DIR=") {
                game_dir = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("BIN=") {
                bin = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("LOG=") {
                log_file = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("SCOPE_UNIT=") {
                scope_unit = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("SANDBOXED=") {
                sandboxed = v.trim() == "1";
            } else if let Some(v) = line.strip_prefix("TYPE=") {
                runtime_type = v.trim().to_string();
            }
        }
        if let Some(p) = pid
            && Path::new(&format!("/proc/{p}")).exists()
        {
            let pause_marker = path.with_extension("paused");
            let paused = pause_marker.exists() || is_pid_stopped_in_proc(p);
            active.push(ActiveProcess {
                pid: p,
                title,
                dir: game_dir,
                bin,
                log_file,
                scope_unit,
                sandboxed,
                paused,
                runtime_type,
            });
        }
    }
    active.sort_by(|a, b| a.title.cmp(&b.title).then(a.pid.cmp(&b.pid)));
    active
}

pub fn read_log_tail_incremental(
    path: &str,
    offset: &mut u64,
    lines: &mut Vec<String>,
    max_lines: usize,
) -> bool {
    if path.is_empty() {
        return false;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let Ok(meta) = file.metadata() else {
        return false;
    };
    let len = meta.len();
    let mut changed = false;

    if len < *offset {
        *offset = 0;
        lines.clear();
        changed = true;
    }
    if len == *offset {
        return changed;
    }

    const MAX_COLD_READ: u64 = 65_536;
    let mut skipped_partial = false;
    if *offset == 0 && len > MAX_COLD_READ {
        *offset = len - MAX_COLD_READ;
        skipped_partial = true;
    }

    if file.seek(SeekFrom::Start(*offset)).is_err() {
        return changed;
    }
    let mut buf = Vec::new();
    if file.read_to_end(&mut buf).is_err() {
        return changed;
    }
    if buf.is_empty() {
        return changed;
    }
    *offset += buf.len() as u64;

    let text = String::from_utf8_lossy(&buf);
    let mut chunk_lines = text.lines();
    if skipped_partial {
        let _ = chunk_lines.next();
    }
    for line in chunk_lines {
        lines.push(strip_ansi(line));
    }
    if lines.len() > max_lines {
        let drop_cnt = lines.len() - max_lines;
        lines.drain(0..drop_cnt);
    }
    true
}

pub fn run_live_command(gamectl_bin: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new(gamectl_bin)
        .args(args)
        .output()
        .map_err(|e| format!("Failed to execute {}: {e}", gamectl_bin.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if output.status.success() {
        Ok(if stdout.is_empty() { stderr } else { stdout })
    } else {
        Err(if stderr.is_empty() { stdout } else { stderr })
    }
}

fn load_active_pids() -> Vec<(String, String, u32)> {
    load_active_processes()
        .into_iter()
        .map(|p| (p.dir, p.title, p.pid))
        .collect()
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub fn resolve_gamectl_core_bin(gamectl_bin: &Path) -> Option<PathBuf> {
    if let Ok(p) = env::var("GAMECTL_CORE_BIN") {
        let trimmed = p.trim();
        if trimmed.is_empty() {
            return None;
        }
        let cand = PathBuf::from(trimmed);
        return is_executable_file(&cand).then_some(cand);
    }

    if let Some(dir) = gamectl_bin.parent()
        && !dir.as_os_str().is_empty()
    {
        let sib = dir.join("gamectl-core");
        if is_executable_file(&sib) {
            return Some(sib);
        }
    }
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sib = dir.join("gamectl-core");
        if is_executable_file(&sib) {
            return Some(sib);
        }
    }
    let local = PathBuf::from("bin/gamectl-core");
    if is_executable_file(&local) {
        return Some(local);
    }
    if let Ok(home) = env::var("HOME")
        && !home.is_empty()
    {
        let home_bin = Path::new(&home).join(".local/bin/gamectl-core");
        if is_executable_file(&home_bin) {
            return Some(home_bin);
        }
    }
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let cand = dir.join("gamectl-core");
            if is_executable_file(&cand) {
                return Some(cand);
            }
        }
    }
    None
}

pub fn parse_games_tsv(stdout: &str, active: &[(String, String, u32)]) -> Vec<GameEntry> {
    let mut games = Vec::new();

    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 4 {
            continue;
        }
        let appid = strip_ansi(cols[0]).trim().to_string();
        let title = strip_ansi(cols[1]).trim().to_string();
        let status = strip_ansi(cols[2])
            .trim()
            .trim_matches(|c| c == '[' || c == ']')
            .to_string();
        let dir = cols[3].trim().to_string();
        let bin = cols.get(4).map(|s| s.trim()).unwrap_or("").to_string();
        let store = cols
            .get(5)
            .map(|s| s.trim().to_uppercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "STANDALONE".to_string());

        let is_windows =
            bin.to_ascii_lowercase().ends_with(".exe") || Path::new(&dir).join("pfx").is_dir();
        let has_saves = Path::new(&dir).join("saves").is_dir();
        let snapshot_count = fs::read_dir(Path::new(&dir).join(".save_snapshots"))
            .map(|rd| rd.flatten().count())
            .unwrap_or(0);
        let running_pid = active
            .iter()
            .find(|(adir, _, _)| adir == &dir)
            .map(|(_, _, p)| *p);

        games.push(GameEntry {
            appid,
            title,
            status,
            dir,
            bin,
            store,
            is_windows,
            has_saves,
            snapshot_count,
            running_pid,
        });
    }

    games
}

pub fn load_games(gamectl_bin: &Path) -> Result<Vec<GameEntry>, String> {
    let active = load_active_pids();

    if let Some(core_bin) = resolve_gamectl_core_bin(gamectl_bin)
        && let Ok(out) = Command::new(&core_bin).args(["scan", "--tsv"]).output()
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        return Ok(parse_games_tsv(&stdout, &active));
    }

    let output = Command::new(gamectl_bin)
        .arg("--list")
        .output()
        .map_err(|e| format!("Failed to execute {}: {e}", gamectl_bin.display()))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!("gamectl --list failed: {}", err.trim()));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_games_tsv(&stdout, &active))
}

pub fn load_system_summary() -> SystemSummary {
    let os_name = fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                .map(|v| v.trim_matches('"').to_string())
        })
        .unwrap_or_else(|| "Linux".to_string());

    let display = if let Ok(w) = env::var("WAYLAND_DISPLAY")
        && !w.is_empty()
    {
        format!("Wayland ({w})")
    } else if let Ok(d) = env::var("DISPLAY")
        && !d.is_empty()
    {
        format!("X11 ({d})")
    } else {
        "Headless TTY".to_string()
    };

    let home = env::var("HOME").unwrap_or_default();
    let gbe_l64 = Path::new(&home).join(".local/share/gbe-fork/regular/x64/libsteam_api.so");
    let gbe_w64 =
        Path::new(&home).join(".local/share/gbe-fork/windows/release/regular/x64/steam_api64.dll");
    let gbe_ready = gbe_l64.exists() && gbe_w64.exists();

    let active = load_active_pids();
    let active_count = active.len();
    let active_summary = if active.is_empty() {
        "None".to_string()
    } else {
        active
            .iter()
            .map(|(_, title, pid)| format!("{title} [PID:{pid}]"))
            .collect::<Vec<_>>()
            .join(", ")
    };

    SystemSummary {
        os_name,
        display,
        gbe_ready,
        active_count,
        active_summary,
    }
}

pub fn build_game_actions(game: Option<&GameEntry>) -> Vec<ActionItem> {
    let launch_label = if game.and_then(|g| g.running_pid).is_some() {
        "Manage Running Game"
    } else {
        "Launch Game"
    };
    let mut items = vec![
        ActionItem {
            key: 'l',
            category: "PLAY",
            label: launch_label,
            description: "Start game in cgroups v2 scope or open Process HUD if running",
            cli_action: ActionKind::LaunchOrManage,
        },
        ActionItem {
            key: 'i',
            category: "OFFLINE/DRM",
            label: "Inject GBE Fork",
            description: "Apply Goldberg Steam Emulator for offline play & DLC unlock",
            cli_action: ActionKind::InjectGbe,
        },
        ActionItem {
            key: 'u',
            category: "OFFLINE/DRM",
            label: "Unpack SteamStub DRM",
            description: "Remove Valve SteamStub binary wrapper (Steamless/ELF)",
            cli_action: ActionKind::UnpackStub,
        },
        ActionItem {
            key: 'w',
            category: "RUNTIME",
            label: "Wrappers & Performance",
            description: "Toggle GameMode, MangoHud, Gamescope FSR & DXVK/WineD3D",
            cli_action: ActionKind::Wrappers,
        },
        ActionItem {
            key: 's',
            category: "SAVES",
            label: "Save Snapshots & Sync",
            description: "Create/restore 3-slot backup or sync via SSH/rclone",
            cli_action: ActionKind::SavesAndSync,
        },
        ActionItem {
            key: 'x',
            category: "FIXES",
            label: "Community Fixes & Mods",
            description: "Apply OnlineFix, BepInEx DLL overrides & community patches",
            cli_action: ActionKind::Fixes,
        },
        ActionItem {
            key: 'n',
            category: "LAN/ID",
            label: "LAN Persona & P2P Share",
            description: "Set offline player name/SteamID64 or share game over LAN",
            cli_action: ActionKind::LanAndPersona,
        },
        ActionItem {
            key: 'd',
            category: "SHORTCUT",
            label: "Desktop / Steam Shortcut",
            description: "Create .desktop launcher or fetch cover/hero artwork",
            cli_action: ActionKind::DesktopAndShortcut,
        },
        ActionItem {
            key: 'b',
            category: "COMPAT",
            label: "ProtonDB Report",
            description: "Check community Linux/Proton compatibility rating",
            cli_action: ActionKind::ProtonDb,
        },
    ];

    if game.is_some_and(|g| g.is_windows) {
        items.insert(
            4,
            ActionItem {
                key: 'p',
                category: "WINE",
                label: "Wine Prefix Manager",
                description: "Open winecfg, regedit, cmd, winetricks or clean prefix",
                cli_action: ActionKind::WinePrefix,
            },
        );
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_ansi_removes_color_codes() {
        let raw = "\x1b[1;32m[GBE_FORK]\x1b[0m";
        assert_eq!(strip_ansi(raw), "[GBE_FORK]");
    }

    #[test]
    fn truncate_middle_preserves_ends() {
        let path = "/home/aomiqaza/.local/share/Steam/compatibilitytools.d/GE-Proton7-55/proton";
        let short = truncate_middle(path, 35);
        assert_eq!(short.chars().count(), 35);
        assert!(short.contains("..."));
        assert!(short.ends_with("proton"));
    }

    #[test]
    fn build_game_actions_includes_wine_only_for_windows() {
        let linux_game = GameEntry {
            appid: "105600".into(),
            title: "Terraria".into(),
            status: "GBE_FORK".into(),
            dir: "/games/Terraria".into(),
            bin: "Terraria".into(),
            store: "STEAM".into(),
            is_windows: false,
            has_saves: true,
            snapshot_count: 1,
            running_pid: None,
        };
        let win_game = GameEntry {
            is_windows: true,
            bin: "game.exe".into(),
            ..linux_game.clone()
        };
        assert!(
            !build_game_actions(Some(&linux_game))
                .iter()
                .any(|a| a.key == 'p')
        );
        assert!(
            build_game_actions(Some(&win_game))
                .iter()
                .any(|a| a.key == 'p')
        );
    }

    #[test]
    fn incremental_log_tail_reads_appends_and_resets_on_truncate() {
        use std::io::Write;
        let unique = std::process::id();
        let path = env::temp_dir().join(format!("gamectl_tui_tail_test_{unique}.log"));
        let _ = fs::remove_file(&path);
        fs::write(&path, "line1\nline2\n").expect("write initial");

        let mut offset = 0u64;
        let mut lines = Vec::new();
        let p_str = path.to_string_lossy().to_string();

        assert!(read_log_tail_incremental(
            &p_str,
            &mut offset,
            &mut lines,
            100
        ));
        assert_eq!(lines, vec!["line1", "line2"]);
        assert!(!read_log_tail_incremental(
            &p_str,
            &mut offset,
            &mut lines,
            100
        ));

        let mut f = fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .expect("open append");
        writeln!(f, "line3").expect("append line3");
        assert!(read_log_tail_incremental(
            &p_str,
            &mut offset,
            &mut lines,
            100
        ));
        assert_eq!(lines, vec!["line1", "line2", "line3"]);

        fs::write(&path, "reset1\n").expect("truncate rewrite");
        assert!(read_log_tail_incremental(
            &p_str,
            &mut offset,
            &mut lines,
            100
        ));
        assert_eq!(lines, vec!["reset1"]);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn parse_games_tsv_handles_raw_and_formatted_rows() {
        let raw_core = "105600  \tTerraria              \t[GBE_FORK]  \t/games/Terraria\tTerraria.bin.x86_64\tSTEAM\n\
                        142050  \tHollow Knight         \t[GOG]       \t/games/HK\thollow.exe\tGOG\n";
        let active = vec![("/games/HK".to_string(), "Hollow Knight".to_string(), 4242)];
        let parsed = parse_games_tsv(raw_core, &active);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].appid, "105600");
        assert_eq!(parsed[0].status, "GBE_FORK");
        assert_eq!(parsed[0].store, "STEAM");
        assert!(!parsed[0].is_windows);
        assert_eq!(parsed[0].running_pid, None);

        assert_eq!(parsed[1].appid, "142050");
        assert_eq!(parsed[1].status, "GOG");
        assert!(parsed[1].is_windows);
        assert_eq!(parsed[1].running_pid, Some(4242));

        let ansi_legacy = "\x1b[2m105600\x1b[0m\t\x1b[1mTerraria\x1b[0m\t\x1b[32m[GBE_FORK]  \x1b[0m\t/games/Terraria\tTerraria\tSTEAM\n";
        let parsed_legacy = parse_games_tsv(ansi_legacy, &[]);
        assert_eq!(parsed_legacy.len(), 1);
        assert_eq!(parsed_legacy[0].status, "GBE_FORK");
        assert_eq!(parsed_legacy[0].title, "Terraria");
    }
}
