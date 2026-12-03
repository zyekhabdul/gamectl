use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::data::{runtime_dir, strip_ansi};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemSubView {
    Logs,
    Doctor,
}

impl SystemSubView {
    pub fn label(self) -> &'static str {
        match self {
            SystemSubView::Logs => "Logs",
            SystemSubView::Doctor => "Doctor",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            SystemSubView::Logs => SystemSubView::Doctor,
            SystemSubView::Doctor => SystemSubView::Logs,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevelFilter {
    All,
    Info,
    Warn,
    Error,
}

impl LogLevelFilter {
    pub fn label(self) -> &'static str {
        match self {
            LogLevelFilter::All => "ALL",
            LogLevelFilter::Info => "INFO",
            LogLevelFilter::Warn => "WARN",
            LogLevelFilter::Error => "ERROR",
        }
    }

    pub fn next(self) -> Self {
        match self {
            LogLevelFilter::All => LogLevelFilter::Info,
            LogLevelFilter::Info => LogLevelFilter::Warn,
            LogLevelFilter::Warn => LogLevelFilter::Error,
            LogLevelFilter::Error => LogLevelFilter::All,
        }
    }

    pub fn matches(self, line: &str) -> bool {
        match self {
            LogLevelFilter::All => true,
            LogLevelFilter::Info => line.contains("[INFO") || !line.contains('['),
            LogLevelFilter::Warn => line.contains("[WARN"),
            LogLevelFilter::Error => line.contains("[ERROR"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostComponents {
    pub gbe_ready: bool,
    pub win_runner_ready: bool,
    pub screamapi_ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonaConfig {
    pub account_name: String,
    pub account_steamid: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WrapperConfig {
    pub gamemode: bool,
    pub mangohud: bool,
    pub gamescope: bool,
    pub fsr: bool,
    pub mesa_glthread: bool,
    pub prime: bool,
    pub sandbox: bool,
    pub systemd_scope: bool,
    pub extra_lines: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrapperKey {
    GameMode,
    MangoHud,
    Gamescope,
    Fsr,
    MesaGlThread,
    Prime,
    Sandbox,
    SystemdScope,
}

impl WrapperKey {
    pub fn label(self) -> &'static str {
        match self {
            WrapperKey::GameMode => "GameMode (gamemoderun)",
            WrapperKey::MangoHud => "MangoHud FPS Overlay",
            WrapperKey::Gamescope => "Gamescope Compositor",
            WrapperKey::Fsr => "Gamescope FSR Upscaling",
            WrapperKey::MesaGlThread => "Mesa GLTHREAD Optimization",
            WrapperKey::Prime => "PRIME dGPU Offload",
            WrapperKey::Sandbox => "Bubblewrap (bwrap) Sandbox",
            WrapperKey::SystemdScope => "cgroups v2 systemd-run Scope",
        }
    }

    pub fn get(self, cfg: &WrapperConfig) -> bool {
        match self {
            WrapperKey::GameMode => cfg.gamemode,
            WrapperKey::MangoHud => cfg.mangohud,
            WrapperKey::Gamescope => cfg.gamescope,
            WrapperKey::Fsr => cfg.fsr,
            WrapperKey::MesaGlThread => cfg.mesa_glthread,
            WrapperKey::Prime => cfg.prime,
            WrapperKey::Sandbox => cfg.sandbox,
            WrapperKey::SystemdScope => cfg.systemd_scope,
        }
    }

    pub fn toggle(self, cfg: &mut WrapperConfig) -> bool {
        let next = !self.get(cfg);
        match self {
            WrapperKey::GameMode => cfg.gamemode = next,
            WrapperKey::MangoHud => cfg.mangohud = next,
            WrapperKey::Gamescope => cfg.gamescope = next,
            WrapperKey::Fsr => cfg.fsr = next,
            WrapperKey::MesaGlThread => cfg.mesa_glthread = next,
            WrapperKey::Prime => cfg.prime = next,
            WrapperKey::Sandbox => cfg.sandbox = next,
            WrapperKey::SystemdScope => cfg.systemd_scope = next,
        }
        next
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsEntry {
    InstallGeProton,
    SetupGbe,
    SetupScreamApi,
    EditPersonaName,
    EditPersonaSteamId,
    ToggleWrapper(WrapperKey),
    AddLibraryPath,
    RemoveLibraryPath(usize),
}

pub fn home_dir() -> PathBuf {
    env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

/// Config directory (`~/.config/gamectl`), matching Bash SSoT (`45_wrapper_tui.sh`).
pub fn config_dir() -> PathBuf {
    home_dir().join(".config/gamectl")
}

/// Runtime activity log (`$XDG_RUNTIME_DIR/gamectl.log`).
pub fn runtime_log_path() -> PathBuf {
    runtime_dir().join("gamectl.log")
}

fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create config dir {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, content).map_err(|e| format!("Failed to write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Failed to save {}: {e}", path.display())
    })
}

pub fn load_persona(path: &Path) -> PersonaConfig {
    let default_name = env::var("USER")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Player".to_string());
    let mut cfg = PersonaConfig {
        account_name: default_name,
        account_steamid: String::new(),
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return cfg;
    };
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(v) = trimmed.strip_prefix("account_name")
            && let Some(val) = v.trim_start().strip_prefix('=')
        {
            let name = val.trim();
            if !name.is_empty() {
                cfg.account_name = name.to_string();
            }
        } else if let Some(v) = trimmed.strip_prefix("account_steamid")
            && let Some(val) = v.trim_start().strip_prefix('=')
        {
            cfg.account_steamid = val.trim().to_string();
        }
    }
    cfg
}

pub fn save_persona(path: &Path, cfg: &PersonaConfig) -> Result<(), String> {
    let body = format!(
        "[user::general]\naccount_name={}\naccount_steamid={}\nlanguage=english\n",
        cfg.account_name.trim(),
        cfg.account_steamid.trim()
    );
    write_atomic(path, &body)
}

pub fn load_wrappers(path: &Path) -> WrapperConfig {
    let mut cfg = WrapperConfig::default();
    let Ok(raw) = fs::read_to_string(path) else {
        return cfg;
    };
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            cfg.extra_lines.push(trimmed.to_string());
            continue;
        };
        let key = k.trim();
        let val = v.trim().trim_matches('"').trim_matches('\'');
        let enabled = val == "1";
        match key {
            "gamemode" => cfg.gamemode = enabled,
            "hud" | "mangohud" => cfg.mangohud = enabled,
            "gamescope" => cfg.gamescope = enabled,
            "fsr" => cfg.fsr = enabled,
            "glthread" | "mesa_glthread" => cfg.mesa_glthread = enabled,
            "prime" | "dgpu" => cfg.prime = enabled,
            "sandbox" => cfg.sandbox = enabled,
            "scope" | "systemd_scope" => cfg.systemd_scope = enabled,
            _ => cfg.extra_lines.push(format!("{key}={v}")),
        }
    }
    cfg
}

pub fn save_wrappers(path: &Path, cfg: &WrapperConfig) -> Result<(), String> {
    let b = |flag: bool| if flag { "1" } else { "0" };
    let mut lines = vec![
        format!("gamemode={}", b(cfg.gamemode)),
        format!("mangohud={}", b(cfg.mangohud)),
        format!("gamescope={}", b(cfg.gamescope)),
        format!("fsr={}", b(cfg.fsr)),
        format!("mesa_glthread={}", b(cfg.mesa_glthread)),
        format!("prime={}", b(cfg.prime)),
        format!("sandbox={}", b(cfg.sandbox)),
        format!("systemd_scope={}", b(cfg.systemd_scope)),
    ];
    lines.extend(cfg.extra_lines.iter().cloned());
    write_atomic(path, &(lines.join("\n") + "\n"))
}

pub fn load_libraries(path: &Path) -> Vec<String> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(ToString::to_string)
        .collect()
}

pub fn add_library(path: &Path, home: &str, raw_entry: &str) -> Result<String, String> {
    let trimmed = raw_entry.trim();
    if trimmed.is_empty()
        || trimmed
            .bytes()
            .any(|b| b == b'\t' || b == b'\r' || b == b'\n')
    {
        return Err("Library path must be non-empty and single-line".to_string());
    }
    let expanded = if let Some(rest) = trimmed.strip_prefix("~/") {
        format!("{home}/{rest}")
    } else if trimmed == "~" {
        home.to_string()
    } else {
        trimmed.to_string()
    };
    let mut libs = load_libraries(path);
    if !libs.iter().any(|l| l == &expanded) {
        libs.push(expanded.clone());
        let body = if libs.is_empty() {
            String::new()
        } else {
            libs.join("\n") + "\n"
        };
        write_atomic(path, &body)?;
    }
    Ok(expanded)
}

pub fn remove_library(path: &Path, idx: usize) -> Result<String, String> {
    let mut libs = load_libraries(path);
    if idx >= libs.len() {
        return Err("Library index out of range".to_string());
    }
    let removed = libs.remove(idx);
    let body = if libs.is_empty() {
        String::new()
    } else {
        libs.join("\n") + "\n"
    };
    write_atomic(path, &body)?;
    Ok(removed)
}

fn dir_has_entries(dir: &Path) -> bool {
    fs::read_dir(dir)
        .map(|mut rd| rd.next().is_some())
        .unwrap_or(false)
}

fn find_in_path(bin: &str) -> bool {
    let Some(path_var) = env::var_os("PATH") else {
        return false;
    };
    env::split_paths(&path_var).any(|dir| dir.join(bin).is_file())
}

pub fn detect_host_components(home: &Path) -> HostComponents {
    let gbe_l64 = home.join(".local/share/gbe-fork/regular/x64/libsteam_api.so");
    let gbe_w64 = home.join(".local/share/gbe-fork/windows/release/regular/x64/steam_api64.dll");
    let gbe_ready = gbe_l64.is_file() && gbe_w64.is_file();

    let win_runner_ready = dir_has_entries(&home.join(".local/share/Steam/compatibilitytools.d"))
        || dir_has_entries(&home.join(".local/share/gamectl/runners"))
        || find_in_path("umu-run")
        || find_in_path("wine");

    let screamapi_ready = home.join(".local/share/screamapi").is_dir()
        || home.join(".local/share/gamectl/screamapi").is_dir();

    HostComponents {
        gbe_ready,
        win_runner_ready,
        screamapi_ready,
    }
}

pub fn run_doctor_capture(gamectl_bin: &Path) -> Result<Vec<String>, String> {
    let out = Command::new(gamectl_bin)
        .arg("doctor")
        .output()
        .map_err(|e| format!("Failed to execute gamectl doctor: {e}"))?;
    let mut lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(strip_ansi)
        .collect();
    for line in String::from_utf8_lossy(&out.stderr).lines() {
        let clean = strip_ansi(line);
        if !clean.trim().is_empty() {
            lines.push(clean);
        }
    }
    if lines.is_empty() {
        lines.push(format!(
            "gamectl doctor exited with {}",
            out.status.code().unwrap_or(-1)
        ));
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let dir = env::temp_dir().join(format!("{prefix}_{}_{}", std::process::id(), nanos));
            fs::create_dir_all(&dir).expect("mkdir temp");
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn persona_wrappers_and_libraries_roundtrip_atomically_and_preserve_extra_keys() {
        let tmp = TempDir::new("gamectl_tui_sys_cfg");
        let persona_path = tmp.0.join("persona");
        save_persona(
            &persona_path,
            &PersonaConfig {
                account_name: "SovereignPlayer".into(),
                account_steamid: "76561198012345678".into(),
            },
        )
        .expect("save persona");
        let p = load_persona(&persona_path);
        assert_eq!(p.account_name, "SovereignPlayer");
        assert_eq!(p.account_steamid, "76561198012345678");

        let wrap_path = tmp.0.join("wrappers");
        fs::write(&wrap_path, "gamemode=1\nrenderer=dxvk\ncustom_flag=yes\n")
            .expect("seed wrappers");
        let mut w = load_wrappers(&wrap_path);
        assert!(w.gamemode);
        assert!(!w.mangohud);
        w.mangohud = true;
        save_wrappers(&wrap_path, &w).expect("save wrappers");
        let w2 = load_wrappers(&wrap_path);
        assert!(w2.gamemode);
        assert!(w2.mangohud);
        assert!(w2.extra_lines.iter().any(|l| l == "renderer=dxvk"));
        assert!(w2.extra_lines.iter().any(|l| l == "custom_flag=yes"));

        let lib_path = tmp.0.join("libraries");
        let added = add_library(&lib_path, "/home/tester", "~/MyGames").expect("add lib");
        assert_eq!(added, "/home/tester/MyGames");
        add_library(&lib_path, "/home/tester", "~/MyGames").expect("dedup lib");
        assert_eq!(load_libraries(&lib_path), vec!["/home/tester/MyGames"]);
        let removed = remove_library(&lib_path, 0).expect("remove lib");
        assert_eq!(removed, "/home/tester/MyGames");
        assert!(load_libraries(&lib_path).is_empty());
    }

    #[test]
    fn log_level_filter_matches_info_warn_error_and_all() {
        let info = "[2026-12-03 08:00:00] [INFO ] [LAUNCH] Started game";
        let warn = "[2026-12-03 08:00:01] [WARN ] [RUNNER] Missing optional var";
        let err = "[2026-12-03 08:00:02] [ERROR] [INJECT] Template missing";

        assert!(LogLevelFilter::All.matches(info));
        assert!(LogLevelFilter::All.matches(warn));
        assert!(LogLevelFilter::All.matches(err));

        assert!(LogLevelFilter::Info.matches(info));
        assert!(!LogLevelFilter::Info.matches(warn));
        assert!(!LogLevelFilter::Info.matches(err));

        assert!(LogLevelFilter::Warn.matches(warn));
        assert!(!LogLevelFilter::Warn.matches(info));

        assert!(LogLevelFilter::Error.matches(err));
        assert!(!LogLevelFilter::Error.matches(warn));
    }
}
