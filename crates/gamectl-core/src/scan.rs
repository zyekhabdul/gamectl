use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::auth::default_config_dir;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScannedGame {
    pub appid: String,
    pub title: String,
    pub status: String,
    pub dir: String,
    pub bin: String,
    pub store: String,
}

#[derive(Debug, Clone, Default)]
pub struct ScanEnv {
    pub home: Option<PathBuf>,
    pub xdg_config_home: Option<PathBuf>,
    pub xdg_data_home: Option<PathBuf>,
    pub steam_root: Option<PathBuf>,
    pub library_dir: Option<String>,
    pub library_dirs: Option<String>,
    pub epic_installed_file: Option<PathBuf>,
    pub legendary_config_path: Option<PathBuf>,
    pub gog_installed_file: Option<PathBuf>,
    pub nile_config_path: Option<PathBuf>,
    pub gbe_dir: Option<PathBuf>,
    pub gbe_x64: Option<PathBuf>,
    pub gbe_x86: Option<PathBuf>,
    pub gbe_win_x64: Option<PathBuf>,
    pub gbe_win_x86: Option<PathBuf>,
    pub is_64bit_host: bool,
}

fn non_empty_env_path(name: &str) -> Option<PathBuf> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn non_empty_env_str(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

impl ScanEnv {
    pub fn from_process() -> Self {
        let is_64bit_host = matches!(
            std::env::consts::ARCH,
            "x86_64" | "aarch64" | "powerpc64" | "riscv64"
        );
        Self {
            home: non_empty_env_path("HOME"),
            xdg_config_home: non_empty_env_path("XDG_CONFIG_HOME"),
            xdg_data_home: non_empty_env_path("XDG_DATA_HOME"),
            steam_root: non_empty_env_path("STEAM_ROOT"),
            library_dir: non_empty_env_str("GAMECTL_LIBRARY_DIR"),
            library_dirs: non_empty_env_str("GAMECTL_LIBRARY_DIRS"),
            epic_installed_file: non_empty_env_path("GAMECTL_EPIC_INSTALLED_FILE"),
            legendary_config_path: non_empty_env_path("LEGENDARY_CONFIG_PATH"),
            gog_installed_file: non_empty_env_path("GAMECTL_GOG_INSTALLED_FILE"),
            nile_config_path: non_empty_env_path("NILE_CONFIG_PATH"),
            gbe_dir: None,
            gbe_x64: non_empty_env_path("GAMECTL_GBE_X64"),
            gbe_x86: non_empty_env_path("GAMECTL_GBE_X86"),
            gbe_win_x64: non_empty_env_path("GAMECTL_GBE_WIN_X64"),
            gbe_win_x86: non_empty_env_path("GAMECTL_GBE_WIN_X86"),
            is_64bit_host,
        }
    }

    fn config_dir(&self) -> PathBuf {
        if let Some(ref xdg) = self.xdg_config_home {
            return xdg.clone();
        }
        if let Some(ref home) = self.home {
            return home.join(".config");
        }
        default_config_dir()
            .parent()
            .map_or_else(|| PathBuf::from(".config"), Path::to_path_buf)
    }

    fn expand_tilde(&self, raw: &str) -> PathBuf {
        if let Some(ref home) = self.home {
            if raw == "~" {
                return home.clone();
            }
            if let Some(rest) = raw.strip_prefix("~/") {
                return home.join(rest);
            }
        }
        PathBuf::from(raw)
    }
}

pub fn has_tui_control(s: &str) -> bool {
    s.chars().any(|c| matches!(c, '\t' | '\r' | '\n'))
}

pub fn validate_tui_field(s: &str) -> bool {
    if has_tui_control(s) {
        eprintln!("[ERROR] TUI fields cannot contain TAB, CR or newline: {s:?}");
        return false;
    }
    true
}

fn canonical_or_raw(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn sorted_dir_entries(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    paths.sort();
    paths
}

fn parse_vdf_kv_value(line: &str, key: &str) -> Option<String> {
    let trimmed = line.trim();
    let needle = format!("\"{key}\"");
    let after_key = trimmed.strip_prefix(&needle)?;
    if !after_key.chars().next().is_some_and(char::is_whitespace) {
        return None;
    }
    let rest = after_key.trim_start();
    let inner = rest.strip_prefix('"')?;
    let end = inner.find('"')?;
    Some(inner[..end].to_string())
}

pub fn discover_steam_libraries(env: &ScanEnv) -> Vec<PathBuf> {
    let mut candidate_roots: Vec<PathBuf> = Vec::new();
    if let Some(ref sr) = env.steam_root {
        candidate_roots.push(sr.clone());
    }
    if let Some(ref home) = env.home {
        candidate_roots.push(home.join(".local/share/Steam"));
        candidate_roots.push(home.join(".steam/steam"));
        candidate_roots.push(home.join(".steam/root"));
        candidate_roots.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
        candidate_roots.push(home.join("snap/steam/common/.local/share/Steam"));
    }

    let mut seen_libs: HashSet<PathBuf> = HashSet::new();
    let mut libs: Vec<PathBuf> = Vec::new();

    for root in candidate_roots {
        if !root.is_dir() {
            continue;
        }
        let primary = root.join("steamapps");
        if primary.is_dir() {
            let canon = canonical_or_raw(&primary);
            if seen_libs.insert(canon) {
                libs.push(primary.clone());
            }
        }
        for vdf in [
            root.join("steamapps/libraryfolders.vdf"),
            root.join("config/libraryfolders.vdf"),
        ] {
            let Ok(content) = fs::read_to_string(&vdf) else {
                continue;
            };
            for line in content.lines() {
                if let Some(lib_path) = parse_vdf_kv_value(line, "path") {
                    let p_apps = PathBuf::from(lib_path).join("steamapps");
                    if p_apps.is_dir() {
                        let canon = canonical_or_raw(&p_apps);
                        if seen_libs.insert(canon) {
                            libs.push(p_apps);
                        }
                    }
                }
            }
        }
    }

    libs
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

fn is_non_empty_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0)
}

fn is_shebang_script(path: &Path) -> bool {
    if !is_non_empty_file(path) {
        return false;
    }
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut buf = [0u8; 2];
    f.read_exact(&mut buf).is_ok() && buf == *b"#!"
}

fn read_elf_class(path: &Path) -> Option<u8> {
    if !is_non_empty_file(path) {
        return None;
    }
    let mut f = File::open(path).ok()?;
    let mut hdr = [0u8; 5];
    let n = f.read(&mut hdr).ok()?;
    if n >= 4 && hdr[..4] == [0x7f, b'E', b'L', b'F'] {
        Some(if n >= 5 { hdr[4] } else { 0 })
    } else {
        None
    }
}

fn is_ignored_binary_name(name: &str) -> bool {
    const EXACT: &[&str] = &[
        "installscript.vdf",
        "createdump",
        "monoconfig",
        "monomachineconfig",
        "crashpad_handler",
        "chrome-sandbox",
    ];
    if EXACT.contains(&name) {
        return true;
    }
    if name.contains(".so.") || name.ends_with(".so") {
        return true;
    }
    const SUFFIXES: &[&str] = &[
        ".dll", ".dylib", ".exe", ".EXE", ".lock", ".log", ".png", ".bmp", ".txt", ".pkg", ".vdf",
        ".json", ".cfg", ".ini", ".xml", ".md", ".README", ".config", ".orig",
    ];
    SUFFIXES.iter().any(|suf| name.ends_with(suf))
}

fn is_ignored_windows_exe(name: &str) -> bool {
    name.starts_with("UnityCrashHandler")
        || name.starts_with("DXSETUP")
        || name.starts_with("dotnet")
        || name.contains("unins")
        || name.contains("setup")
        || name.contains("installer")
        || name.contains("redist")
        || name.contains("CrashReport")
}

fn pick_native_linux_binary(dir: &Path, is_64bit_host: bool) -> Option<String> {
    let mut fallback: Option<String> = None;
    for path in sorted_dir_entries(dir) {
        if !is_executable_file(&path) || !is_non_empty_file(&path) {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !validate_tui_field(fname) || is_ignored_binary_name(fname) {
            continue;
        }
        let is_script = is_shebang_script(&path);
        let elf_cls = if is_script {
            None
        } else {
            match read_elf_class(&path) {
                Some(c) => Some(c),
                None => continue,
            }
        };

        if is_64bit_host {
            if is_script
                || elf_cls == Some(2)
                || fname.ends_with(".x86_64")
                || fname.ends_with(".x64")
                || fname.ends_with("_64")
                || fname.ends_with("64")
            {
                return Some(fname.to_string());
            }
        } else if is_script
            || elf_cls == Some(1)
            || fname.ends_with(".x86")
            || fname.ends_with("32")
        {
            return Some(fname.to_string());
        }

        if fallback.is_none() {
            fallback = Some(fname.to_string());
        }
    }
    fallback
}

pub fn find_game_binary(dir: &Path, is_64bit_host: bool) -> Option<String> {
    let base = dir.file_name()?.to_str()?.to_string();
    let clean_base: String = base.chars().filter(|c| *c != ' ').collect();
    let lower_base = base.to_lowercase();
    let lower_clean = clean_base.to_lowercase();

    // Priority 1: Common launch scripts or matching names
    for c in [
        "start.sh",
        "run.sh",
        "launch.sh",
        "start",
        "run",
        base.as_str(),
        clean_base.as_str(),
        lower_base.as_str(),
        lower_clean.as_str(),
    ] {
        let cand = dir.join(c);
        if cand.is_file() && validate_tui_field(c) && is_executable_file(&cand) {
            return Some(c.to_string());
        }
    }

    // Priority 2: Native Linux executables matching host architecture
    if let Some(native_bin) = pick_native_linux_binary(dir, is_64bit_host) {
        return Some(native_bin);
    }

    // Priority 3: Windows executables matching title/folder name
    for c in [
        format!("{base}.exe"),
        format!("{clean_base}.exe"),
        format!("{lower_base}.exe"),
        format!("{lower_clean}.exe"),
    ] {
        let cand = dir.join(&c);
        if cand.is_file() && validate_tui_field(&c) {
            return Some(c);
        }
    }

    // Priority 4: Any root .exe/.EXE excluding setup/redist/crash handlers
    for path in sorted_dir_entries(dir) {
        if !path.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !(fname.ends_with(".exe") || fname.ends_with(".EXE")) {
            continue;
        }
        if !validate_tui_field(fname) || is_ignored_windows_exe(fname) {
            continue;
        }
        return Some(fname.to_string());
    }

    // Priority 5a: Subdirectory native Linux executables
    for sub in [
        "bin",
        "bin/x64",
        "bin/x86_64",
        "bin/linux64",
        "bin/linux",
        "x86_64",
        "x64",
        "linux64",
        "linux",
        "game",
    ] {
        let subdir = dir.join(sub);
        if !subdir.is_dir() {
            continue;
        }
        for c in [&base, &clean_base, &lower_base, &lower_clean] {
            let cand = subdir.join(c);
            if cand.is_file() && validate_tui_field(c) && is_executable_file(&cand) {
                return Some(format!("{sub}/{c}"));
            }
        }
        if let Some(sub_bin) = pick_native_linux_binary(&subdir, is_64bit_host) {
            return Some(format!("{sub}/{sub_bin}"));
        }
    }

    // Priority 5: Subdirectory .exe in standard game binary folders
    for sub in [
        "bin",
        "bin/x64",
        "bin/Win64",
        "Binaries/Win64",
        "Binaries/Win32",
        "x64",
    ] {
        let subdir = dir.join(sub);
        if !subdir.is_dir() {
            continue;
        }
        for path in sorted_dir_entries(&subdir) {
            if !path.is_file() {
                continue;
            }
            let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !(fname.ends_with(".exe") || fname.ends_with(".EXE")) {
                continue;
            }
            if !validate_tui_field(fname) || is_ignored_windows_exe(fname) {
                continue;
            }
            return Some(format!("{sub}/{fname}"));
        }
    }

    // Priority 6: Unrecognized +x files when no native ELF/shebang or Windows PE exists
    for path in sorted_dir_entries(dir) {
        if !is_executable_file(&path) {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !validate_tui_field(fname) || is_ignored_binary_name(fname) {
            continue;
        }
        return Some(fname.to_string());
    }

    None
}

fn find_steam_api_file_depth3(dir: &Path, names: &[&str], depth: usize) -> Option<PathBuf> {
    if depth > 3 {
        return None;
    }
    for name in names {
        let direct = dir.join(name);
        if direct.is_file() {
            return Some(direct);
        }
    }
    if depth == 3 {
        return None;
    }
    for entry in sorted_dir_entries(dir) {
        if entry.is_dir()
            && let Some(found) = find_steam_api_file_depth3(&entry, names, depth + 1)
        {
            return Some(found);
        }
    }
    None
}

fn resolve_gbe_template(env: &ScanEnv, platform: &str, arch: &str) -> Option<PathBuf> {
    let base_gbe = env.gbe_dir.clone().or_else(|| {
        env.xdg_data_home
            .as_ref()
            .map(|d| d.join("gbe-fork"))
            .or_else(|| env.home.as_ref().map(|h| h.join(".local/share/gbe-fork")))
    });

    let mut cands: Vec<PathBuf> = Vec::new();
    match (platform, arch) {
        ("windows", "x64") => {
            if let Some(ref p) = env.gbe_win_x64 {
                cands.push(p.clone());
            }
            if let Some(ref b) = base_gbe {
                cands.push(b.join("windows/release/regular/x64/steam_api64.dll"));
                cands.push(b.join("windows/regular/x64/steam_api64.dll"));
                cands.push(b.join("regular/x64/steam_api64.dll"));
                cands.push(b.join("windows/release/experimental/x64/steam_api64.dll"));
            }
        }
        ("windows", _) => {
            if let Some(ref p) = env.gbe_win_x86 {
                cands.push(p.clone());
            }
            if let Some(ref b) = base_gbe {
                cands.push(b.join("windows/release/regular/x86/steam_api.dll"));
                cands.push(b.join("windows/regular/x86/steam_api.dll"));
                cands.push(b.join("regular/x86/steam_api.dll"));
                cands.push(b.join("windows/release/experimental/x86/steam_api.dll"));
            }
        }
        (_, "x64") => {
            if let Some(ref p) = env.gbe_x64 {
                cands.push(p.clone());
            }
            if let Some(ref b) = base_gbe {
                cands.push(b.join("regular/x64/libsteam_api.so"));
                cands.push(b.join("experimental/x64/libsteam_api.so"));
            }
        }
        _ => {
            if let Some(ref p) = env.gbe_x86 {
                cands.push(p.clone());
            }
            if let Some(ref b) = base_gbe {
                cands.push(b.join("regular/x86/libsteam_api.so"));
                cands.push(b.join("experimental/x86/libsteam_api.so"));
            }
        }
    }

    cands.into_iter().find(|p| p.is_file())
}

fn files_identical(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b)) else {
        return false;
    };
    if ma.len() != mb.len() {
        return false;
    }
    let (Ok(ba), Ok(bb)) = (fs::read(a), fs::read(b)) else {
        return false;
    };
    ba == bb
}

fn is_gbe_library(api_file: &Path, env: &ScanEnv) -> bool {
    let Some(name) = api_file.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let (platform, arch) = match name {
        "steam_api64.dll" => ("windows", "x64"),
        "steam_api.dll" => ("windows", "x86"),
        "libsteam_api.so" => {
            let arch = if read_elf_class(api_file) == Some(1) {
                "x86"
            } else {
                "x64"
            };
            ("linux", arch)
        }
        _ => return false,
    };
    let Some(template) = resolve_gbe_template(env, platform, arch) else {
        return false;
    };
    files_identical(&template, api_file)
}

fn bytes_contain_ascii_ci_markers(data: &[u8]) -> bool {
    const NEEDLES: &[&[u8]] = &[
        b"steam_settings/configs.user.ini",
        b"coldclient",
        b"goldberg",
        b"gbe_fork",
    ];
    NEEDLES.iter().any(|needle| {
        data.windows(needle.len())
            .any(|w| w.eq_ignore_ascii_case(needle))
    })
}

pub fn resolve_game_drm_status(gdir: &Path, bin_file: &str, env: &ScanEnv) -> String {
    if !gdir.is_dir() {
        return "STANDALONE".to_string();
    }

    let is_win = bin_file.ends_with(".exe")
        || bin_file.ends_with(".EXE")
        || bin_file.ends_with(".bat")
        || bin_file.ends_with(".BAT");

    let api_file = if is_win {
        [
            "steam_api64.dll",
            "steam_api.dll",
            "libsteam_api.so",
            "lib64/libsteam_api.so",
        ]
        .iter()
        .map(|rel| gdir.join(rel))
        .find(|p| p.is_file())
        .or_else(|| {
            find_steam_api_file_depth3(
                gdir,
                &["steam_api64.dll", "steam_api.dll", "libsteam_api.so"],
                0,
            )
        })
    } else {
        [
            "libsteam_api.so",
            "lib64/libsteam_api.so",
            "steam_api64.dll",
            "steam_api.dll",
        ]
        .iter()
        .map(|rel| gdir.join(rel))
        .find(|p| p.is_file())
        .or_else(|| {
            find_steam_api_file_depth3(
                gdir,
                &["libsteam_api.so", "steam_api64.dll", "steam_api.dll"],
                0,
            )
        })
    };

    // Order checks from instant stat()/size checks to full-file reads so GBE-patched
    // games skip hashing/reading multi-megabyte steam_api libraries whenever possible.
    let orig_next_to_api = api_file.as_ref().is_some_and(|p| {
        let mut os = p.as_os_str().to_os_string();
        os.push(".orig");
        PathBuf::from(os).is_file()
    });
    let mut is_gbe = orig_next_to_api
        || gdir.join("libsteam_api.so.orig").is_file()
        || gdir.join("lib64/libsteam_api.so.orig").is_file()
        || gdir.join("steam_api64.dll.orig").is_file()
        || gdir.join("steam_api.dll.orig").is_file()
        || gdir.join("steam_settings").is_dir()
        || gdir.join("local_save.txt").is_file()
        || gdir.join(".gamectl_gbe").is_file();

    if !is_gbe && let Some(ref api) = api_file {
        if let Ok(meta) = fs::metadata(api)
            && meta.len() > 7_000_000
        {
            is_gbe = true;
        } else if is_gbe_library(api, env) {
            is_gbe = true;
        } else if let Ok(bytes) = fs::read(api)
            && bytes_contain_ascii_ci_markers(&bytes)
        {
            is_gbe = true;
        }
    }

    if is_gbe {
        "GBE_FORK".to_string()
    } else if let Some(ref api) = api_file {
        if api
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("dll"))
        {
            "VALVE_DLL".to_string()
        } else {
            "VALVE_SO".to_string()
        }
    } else {
        "STANDALONE".to_string()
    }
}

pub fn resolve_game_appid(gdir: &Path, default_val: &str) -> String {
    if !gdir.is_dir() {
        return default_val.to_string();
    }
    for rel in [
        "steam_appid.txt",
        "steam_settings/steam_appid.txt",
        ".gamectl_appid",
    ] {
        let cand = gdir.join(rel);
        let Ok(content) = fs::read_to_string(&cand) else {
            continue;
        };
        for line in content.lines() {
            let digits: String = line.chars().filter(char::is_ascii_digit).collect();
            if !digits.is_empty() {
                return digits;
            }
        }
    }
    default_val.to_string()
}

fn scan_steam_phase(
    env: &ScanEnv,
    seen_dirs: &mut HashSet<PathBuf>,
    seen_appids: &mut HashSet<String>,
    games: &mut Vec<ScannedGame>,
) {
    for steam_lib in discover_steam_libraries(env) {
        for path in sorted_dir_entries(&steam_lib) {
            let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !(fname.starts_with("appmanifest_") && fname.ends_with(".acf") && path.is_file()) {
                continue;
            }
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            let mut appid = String::new();
            let mut name = String::new();
            let mut installdir = String::new();
            for line in content.lines() {
                if appid.is_empty()
                    && let Some(v) = parse_vdf_kv_value(line, "appid")
                    && !v.is_empty()
                    && v.bytes().all(|b| b.is_ascii_digit())
                {
                    appid = v;
                } else if name.is_empty()
                    && let Some(v) = parse_vdf_kv_value(line, "name")
                {
                    name = v;
                } else if installdir.is_empty()
                    && let Some(v) = parse_vdf_kv_value(line, "installdir")
                {
                    installdir = v;
                }
                if !appid.is_empty() && !name.is_empty() && !installdir.is_empty() {
                    break;
                }
            }

            if name.starts_with("Steam Linux Runtime")
                || name.starts_with("Proton")
                || name.starts_with("Steamworks")
            {
                continue;
            }
            if installdir.is_empty() {
                continue;
            }

            let gdir = steam_lib.join("common").join(&installdir);
            let gdir_str = gdir.to_string_lossy().to_string();
            if !validate_tui_field(&appid)
                || !validate_tui_field(&name)
                || !validate_tui_field(&gdir_str)
            {
                continue;
            }
            if !gdir.is_dir() {
                continue;
            }

            let canon_gdir = canonical_or_raw(&gdir);
            if seen_dirs.contains(&canon_gdir) || seen_dirs.contains(&gdir) {
                continue;
            }
            seen_dirs.insert(canon_gdir);
            seen_dirs.insert(gdir.clone());
            if !appid.is_empty() && appid != "STANDALONE" {
                seen_appids.insert(appid.clone());
            }

            let Some(gbin) = find_game_binary(&gdir, env.is_64bit_host) else {
                continue;
            };
            if gbin.is_empty() {
                continue;
            }
            let status = resolve_game_drm_status(&gdir, &gbin, env);
            let final_appid = if appid.is_empty() {
                "STANDALONE".to_string()
            } else {
                appid
            };
            games.push(ScannedGame {
                appid: final_appid,
                title: name,
                status,
                dir: gdir_str,
                bin: gbin,
                store: "STEAM".to_string(),
            });
        }
    }
}

fn json_val_as_string(val: Option<&Value>) -> String {
    match val {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn scan_json_store_entries(
    s_label: &str,
    s_tag: &str,
    s_file: &Path,
    allow_arr: bool,
    env: &ScanEnv,
    seen_dirs: &mut HashSet<PathBuf>,
    games: &mut Vec<ScannedGame>,
) {
    if !s_file.is_file() {
        return;
    }
    let Ok(raw) = fs::read_to_string(s_file) else {
        eprintln!(
            "[ERROR] Invalid {s_label} installed.json payload in {}",
            s_file.display()
        );
        return;
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&raw) else {
        eprintln!(
            "[ERROR] Invalid {s_label} installed.json payload in {}",
            s_file.display()
        );
        return;
    };

    let entries: Vec<(String, &Value)> = match &parsed {
        Value::Object(map) => map.iter().map(|(k, v)| (k.clone(), v)).collect(),
        Value::Array(arr) if allow_arr => arr
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v))
            .collect(),
        _ => {
            eprintln!(
                "[ERROR] Invalid {s_label} installed.json payload in {}",
                s_file.display()
            );
            return;
        }
    };

    for (k, v) in entries {
        let Some(obj) = v.as_object() else {
            let safe_k: String = k
                .chars()
                .map(|c| {
                    if matches!(c, '\t' | '\r' | '\n') {
                        '_'
                    } else {
                        c
                    }
                })
                .collect();
            let safe_k = if safe_k.is_empty() {
                "unknown".to_string()
            } else {
                safe_k
            };
            eprintln!(
                "[ERROR] Invalid {s_label} metadata entry ({safe_k}) in {}",
                s_file.display()
            );
            continue;
        };

        let mut id = json_val_as_string(
            obj.get("app_name")
                .or_else(|| obj.get("id"))
                .or_else(|| obj.get("product_id"))
                .or_else(|| obj.get("product").and_then(|p| p.get("id"))),
        );
        if id.is_empty() && !(allow_arr && k.bytes().all(|b| b.is_ascii_digit())) {
            id = k.clone();
        }
        let mut title = json_val_as_string(
            obj.get("title")
                .or_else(|| obj.get("product").and_then(|p| p.get("title"))),
        );
        if title.is_empty() {
            title = id.clone();
        }
        let ipath = json_val_as_string(obj.get("path").or_else(|| obj.get("install_path")));
        let exe = json_val_as_string(obj.get("executable"));

        if id.is_empty()
            || ipath.is_empty()
            || has_tui_control(&id)
            || has_tui_control(&title)
            || has_tui_control(&ipath)
            || has_tui_control(&exe)
        {
            let safe_k: String = k
                .chars()
                .map(|c| {
                    if matches!(c, '\t' | '\r' | '\n') {
                        '_'
                    } else {
                        c
                    }
                })
                .collect();
            let safe_k = if safe_k.is_empty() {
                "unknown".to_string()
            } else {
                safe_k
            };
            eprintln!(
                "[ERROR] Invalid {s_label} metadata entry ({safe_k}) in {}",
                s_file.display()
            );
            continue;
        }

        let j_path = PathBuf::from(&ipath);
        if !j_path.is_dir() {
            continue;
        }
        let canon_jdir = canonical_or_raw(&j_path);
        if seen_dirs.contains(&canon_jdir) || seen_dirs.contains(&j_path) {
            continue;
        }
        seen_dirs.insert(canon_jdir);
        seen_dirs.insert(j_path.clone());

        let j_gbin = if !exe.is_empty()
            && !exe.starts_with('/')
            && !exe.contains("..")
            && j_path.join(&exe).is_file()
        {
            exe
        } else {
            let Some(found) = find_game_binary(&j_path, env.is_64bit_host) else {
                continue;
            };
            found
        };
        if j_gbin.is_empty() {
            continue;
        }

        let title_override = j_path.join(".gamectl_title");
        if title_override.is_file()
            && let Ok(t) = fs::read_to_string(&title_override)
        {
            let trimmed = t.trim_end_matches('\n');
            if !trimmed.is_empty() {
                title = trimmed.to_string();
            }
        }

        if !validate_tui_field(&id)
            || !validate_tui_field(&title)
            || !validate_tui_field(&ipath)
            || !validate_tui_field(&j_gbin)
        {
            continue;
        }

        let mut j_status = resolve_game_drm_status(&j_path, &j_gbin, env);
        if j_status == "STANDALONE" {
            j_status = s_tag.to_string();
        }
        games.push(ScannedGame {
            appid: id,
            title,
            status: j_status,
            dir: ipath,
            bin: j_gbin,
            store: s_tag.to_string(),
        });
    }
}

fn custom_library_search_dirs(env: &ScanEnv) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(ref home) = env.home {
        dirs.push(home.join("Games"));
        dirs.push(home.join("GOG Games"));
        dirs.push(home.join(".local/share/lutris/games"));

        let single_cfg = home.join(".config/gamectl/library_dir");
        if let Ok(content) = fs::read_to_string(&single_cfg)
            && let Some(first) = content.lines().next()
        {
            let trimmed = first.trim_end_matches('\r').trim();
            if !trimmed.is_empty() {
                dirs.push(env.expand_tilde(trimmed));
            }
        }

        let multi_cfg = home.join(".config/gamectl/libraries");
        if let Ok(content) = fs::read_to_string(&multi_cfg) {
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                dirs.push(env.expand_tilde(trimmed));
            }
        }
    }

    if let Some(ref lib_dir) = env.library_dir {
        let trimmed = lib_dir.trim();
        if !trimmed.is_empty() {
            dirs.push(env.expand_tilde(trimmed));
        }
    }
    if let Some(ref lib_dirs) = env.library_dirs {
        for part in lib_dirs.split(':') {
            let trimmed = part.trim();
            if !trimmed.is_empty() {
                dirs.push(env.expand_tilde(trimmed));
            }
        }
    }

    dirs
}

fn scan_custom_dirs_phase(
    env: &ScanEnv,
    seen_dirs: &mut HashSet<PathBuf>,
    seen_appids: &mut HashSet<String>,
    games: &mut Vec<ScannedGame>,
) {
    for base_dir in custom_library_search_dirs(env) {
        if !base_dir.is_dir() {
            continue;
        }
        for gdir in sorted_dir_entries(&base_dir) {
            if !gdir.is_dir() {
                continue;
            }
            let gdir_str = gdir.to_string_lossy().to_string();
            if !validate_tui_field(&gdir_str) {
                continue;
            }

            let canon_gdir = canonical_or_raw(&gdir);
            if seen_dirs.contains(&canon_gdir) || seen_dirs.contains(&gdir) {
                continue;
            }
            seen_dirs.insert(canon_gdir);
            seen_dirs.insert(gdir.clone());

            let folder_name = gdir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            if folder_name.starts_with('.') {
                continue;
            }

            let Some(gbin) = find_game_binary(&gdir, env.is_64bit_host) else {
                continue;
            };
            if gbin.is_empty() {
                continue;
            }

            let mut row_store = "STANDALONE".to_string();
            let mut gog_id = String::new();
            let mut gog_name = String::new();

            let gog_info = sorted_dir_entries(&gdir).into_iter().find(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|n| n.starts_with("goggame-") && n.ends_with(".info"))
            });

            if let Some(info_path) = gog_info {
                let Ok(raw) = fs::read_to_string(&info_path) else {
                    eprintln!("[ERROR] Invalid GOG metadata in {gdir_str}");
                    continue;
                };
                let Ok(val) = serde_json::from_str::<Value>(&raw) else {
                    eprintln!("[ERROR] Invalid GOG metadata in {gdir_str}");
                    continue;
                };
                gog_id = json_val_as_string(val.get("gameId").or_else(|| val.get("rootGameId")));
                gog_name = json_val_as_string(val.get("name"));
                if has_tui_control(&gog_id) || has_tui_control(&gog_name) {
                    eprintln!("[ERROR] Invalid GOG metadata in {gdir_str}");
                    continue;
                }
                if gog_id.is_empty()
                    && let Some(fname) = info_path.file_name().and_then(|s| s.to_str())
                {
                    gog_id = fname
                        .strip_prefix("goggame-")
                        .and_then(|s| s.strip_suffix(".info"))
                        .unwrap_or("")
                        .to_string();
                }
                row_store = "GOG".to_string();
            } else if gdir.join(".gog_id").is_file() {
                gog_id = fs::read_to_string(gdir.join(".gog_id"))
                    .unwrap_or_default()
                    .trim_end_matches('\n')
                    .to_string();
                if gdir.join("gameinfo").is_file() {
                    gog_name = fs::read_to_string(gdir.join("gameinfo"))
                        .unwrap_or_default()
                        .lines()
                        .next()
                        .unwrap_or("")
                        .to_string();
                }
                if !gog_id.is_empty() {
                    row_store = "GOG".to_string();
                }
            }

            let appid = if row_store == "GOG" {
                if gog_id.is_empty() {
                    "STANDALONE".to_string()
                } else {
                    gog_id
                }
            } else {
                resolve_game_appid(&gdir, "STANDALONE")
            };

            if row_store != "GOG" && appid != "STANDALONE" {
                if seen_appids.contains(&appid) {
                    continue;
                }
                seen_appids.insert(appid.clone());
            }

            let mut title = if gog_name.is_empty() {
                folder_name.clone()
            } else {
                gog_name
            };
            if gdir.join(".gamectl_title").is_file() {
                let raw_t = fs::read_to_string(gdir.join(".gamectl_title")).unwrap_or_default();
                let trimmed = raw_t.trim_end_matches('\n');
                title = if trimmed.is_empty() {
                    folder_name.clone()
                } else {
                    trimmed.to_string()
                };
            }
            if title.is_empty() {
                title = folder_name;
            }
            if !validate_tui_field(&appid)
                || !validate_tui_field(&title)
                || !validate_tui_field(&gbin)
            {
                continue;
            }

            let mut status = resolve_game_drm_status(&gdir, &gbin, env);
            if row_store == "GOG" && status == "STANDALONE" {
                status = "GOG".to_string();
            }
            games.push(ScannedGame {
                appid,
                title,
                status,
                dir: gdir_str,
                bin: gbin,
                store: row_store,
            });
        }
    }
}

pub fn scan_installed_games_with_env(env: &ScanEnv) -> Vec<ScannedGame> {
    let cfg_dir = env.config_dir();
    let epic_native_installed = env
        .epic_installed_file
        .clone()
        .unwrap_or_else(|| cfg_dir.join("gamectl/epic_installed.json"));
    let epic_installed = env
        .legendary_config_path
        .clone()
        .unwrap_or_else(|| cfg_dir.join("legendary"))
        .join("installed.json");
    let amazon_installed = env
        .nile_config_path
        .clone()
        .unwrap_or_else(|| cfg_dir.join("nile"))
        .join("installed.json");
    let gog_native_installed = env
        .gog_installed_file
        .clone()
        .unwrap_or_else(|| cfg_dir.join("gamectl/gog_installed.json"));

    let mut seen_dirs: HashSet<PathBuf> = HashSet::new();
    let mut seen_appids: HashSet<String> = HashSet::new();
    let mut games: Vec<ScannedGame> = Vec::new();

    scan_steam_phase(env, &mut seen_dirs, &mut seen_appids, &mut games);
    scan_json_store_entries(
        "Epic",
        "EPIC",
        &epic_native_installed,
        false,
        env,
        &mut seen_dirs,
        &mut games,
    );
    scan_json_store_entries(
        "Epic",
        "EPIC",
        &epic_installed,
        false,
        env,
        &mut seen_dirs,
        &mut games,
    );
    scan_json_store_entries(
        "Amazon",
        "AMAZON",
        &amazon_installed,
        true,
        env,
        &mut seen_dirs,
        &mut games,
    );
    scan_json_store_entries(
        "GOG",
        "GOG",
        &gog_native_installed,
        false,
        env,
        &mut seen_dirs,
        &mut games,
    );
    scan_custom_dirs_phase(env, &mut seen_dirs, &mut seen_appids, &mut games);

    let _ = HashMap::<String, ()>::new();
    games
}

pub fn filter_by_store(games: Vec<ScannedGame>, store_filter: &str) -> Vec<ScannedGame> {
    let upper = store_filter.trim().to_ascii_uppercase();
    if upper.is_empty() || upper == "ALL" {
        return games;
    }
    games
        .into_iter()
        .filter(|g| g.store.eq_ignore_ascii_case(&upper))
        .collect()
}

pub fn format_tsv_line(g: &ScannedGame) -> String {
    let clean_stat = if g.status.starts_with('[') && g.status.ends_with(']') {
        g.status.clone()
    } else {
        format!("[{}]", g.status)
    };
    format!(
        "{:<8}\t{:<22}\t{:<12}\t{}\t{}\t{}",
        g.appid, g.title, clean_stat, g.dir, g.bin, g.store
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_env(root: &Path) -> ScanEnv {
        ScanEnv {
            home: Some(root.join("home")),
            xdg_config_home: Some(root.join("xdg_cfg")),
            xdg_data_home: Some(root.join("xdg_data")),
            is_64bit_host: true,
            ..ScanEnv::default()
        }
    }

    #[test]
    fn steam_acf_vdf_filters_tools_and_dedups_symlink_and_appid() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let env = base_env(tmp.path());
        let steam_main = tmp.path().join("home/.local/share/Steam/steamapps");
        let steam_extra = tmp.path().join("extra_steam");
        let steam_extra_apps = steam_extra.join("steamapps");
        fs::create_dir_all(steam_main.join("common/Terraria")).expect("mkdir terraria");
        fs::create_dir_all(steam_main.join("common/Proton 9.0")).expect("mkdir proton");
        fs::create_dir_all(steam_extra_apps.join("common/Celeste")).expect("mkdir celeste");

        fs::write(steam_main.join("common/Terraria/Terraria.exe"), b"MZ").expect("exe");
        fs::write(steam_main.join("common/Proton 9.0/proton"), b"#!/bin/sh\n").expect("proton");
        fs::write(steam_extra_apps.join("common/Celeste/Celeste.exe"), b"MZ").expect("exe");

        fs::write(
            steam_main.join("libraryfolders.vdf"),
            format!(
                "\"libraryfolders\"\n{{\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
                steam_extra.display()
            ),
        )
        .expect("vdf");

        fs::write(
            steam_main.join("appmanifest_105600.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\"105600\"\n\t\"name\"\t\"Terraria\"\n\t\"installdir\"\t\"Terraria\"\n}\n",
        )
        .expect("acf");
        fs::write(
            steam_main.join("appmanifest_1493710.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\"1493710\"\n\t\"name\"\t\"Proton 9.0\"\n\t\"installdir\"\t\"Proton 9.0\"\n}\n",
        )
        .expect("proton acf");
        fs::write(
            steam_extra_apps.join("appmanifest_504230.acf"),
            "\"AppState\"\n{\n\t\"appid\"\t\"504230\"\n\t\"name\"\t\"Celeste\"\n\t\"installdir\"\t\"Celeste\"\n}\n",
        )
        .expect("celeste acf");

        // Duplicate via symlink + AppID collision in ~/Games
        let games_dir = tmp.path().join("home/Games");
        fs::create_dir_all(&games_dir).expect("mkdir Games");
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            steam_main.join("common/Terraria"),
            games_dir.join("TerrariaLink"),
        )
        .expect("symlink");
        let dup_dir = games_dir.join("CelesteStandalone");
        fs::create_dir_all(&dup_dir).expect("mkdir dup");
        fs::write(dup_dir.join("Celeste.exe"), b"MZ").expect("exe");
        fs::write(dup_dir.join("steam_appid.txt"), "504230\n").expect("appid");

        let scanned = scan_installed_games_with_env(&env);
        assert_eq!(scanned.len(), 2, "scanned={scanned:?}");
        assert_eq!(scanned[0].appid, "105600");
        assert_eq!(scanned[0].store, "STEAM");
        assert_eq!(scanned[1].appid, "504230");
        assert_eq!(scanned[1].store, "STEAM");
    }

    #[test]
    fn custom_dirs_reject_control_chars_and_preserve_literal_backslashes() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let env = base_env(tmp.path());
        let games = tmp.path().join("home/Games");

        let valid = games.join("Player's \\t game");
        let bad_tab = games.join("bad\ttab");
        let bad_meta = games.join("BadMeta");
        for d in [&valid, &bad_tab, &bad_meta] {
            fs::create_dir_all(d).expect("mkdir");
            fs::write(d.join("game.exe"), b"MZ").expect("exe");
        }
        fs::write(bad_meta.join(".gamectl_title"), "bad\nmetadata\n").expect("title");

        let scanned = scan_installed_games_with_env(&env);
        assert_eq!(scanned.len(), 1, "scanned={scanned:?}");
        assert_eq!(scanned[0].title, "Player's \\t game");
        assert_eq!(scanned[0].store, "STANDALONE");
    }

    #[test]
    fn json_stores_and_gog_markers_and_drm_detection_work() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut env = base_env(tmp.path());

        let epic_dir = tmp.path().join("epic_hades");
        fs::create_dir_all(&epic_dir).expect("epic dir");
        fs::write(epic_dir.join("Hades.exe"), b"MZ").expect("exe");
        let epic_json = tmp.path().join("xdg_cfg/gamectl/epic_installed.json");
        fs::create_dir_all(epic_json.parent().expect("parent")).expect("mkdir");
        fs::write(
            &epic_json,
            serde_json::json!({
                "Hades": {
                    "app_name": "Hades",
                    "title": "Hades",
                    "install_path": epic_dir.to_string_lossy(),
                    "executable": "Hades.exe"
                },
                "Broken": "not-an-object"
            })
            .to_string(),
        )
        .expect("write epic json");

        let nile_dir = tmp.path().join("amazon_game");
        fs::create_dir_all(&nile_dir).expect("amazon dir");
        fs::write(nile_dir.join("game.exe"), b"MZ").expect("exe");
        let nile_json = tmp.path().join("xdg_cfg/nile/installed.json");
        fs::create_dir_all(nile_json.parent().expect("parent")).expect("mkdir");
        fs::write(
            &nile_json,
            serde_json::json!([{
                "id": "amzn_1",
                "path": nile_dir.to_string_lossy(),
                "product": {"title": "Amazon Test"}
            }])
            .to_string(),
        )
        .expect("write nile json");

        let gog_dir = tmp.path().join("home/GOG Games/HollowKnight");
        fs::create_dir_all(&gog_dir).expect("gog dir");
        fs::write(gog_dir.join("hollow.exe"), b"MZ").expect("exe");
        fs::write(
            gog_dir.join("goggame-142050.info"),
            r#"{"gameId":"142050","name":"Hollow Knight"}"#,
        )
        .expect("gog info");

        let gbe_game = tmp.path().join("home/Games/GbeGame");
        fs::create_dir_all(gbe_game.join("steam_settings")).expect("gbe dir");
        fs::write(gbe_game.join("game.exe"), b"MZ").expect("exe");
        fs::write(gbe_game.join("steam_api64.dll"), b"stub").expect("dll");

        let valve_game = tmp.path().join("home/Games/ValveGame");
        fs::create_dir_all(&valve_game).expect("valve dir");
        fs::write(valve_game.join("game.exe"), b"MZ").expect("exe");
        fs::write(valve_game.join("steam_api64.dll"), b"real_valve").expect("dll");

        env.gbe_win_x64 = None;
        let scanned = scan_installed_games_with_env(&env);
        assert_eq!(scanned.len(), 5, "scanned={scanned:?}");

        let by_title: HashMap<&str, &ScannedGame> =
            scanned.iter().map(|g| (g.title.as_str(), g)).collect();
        assert_eq!(by_title["Hades"].store, "EPIC");
        assert_eq!(by_title["Hades"].status, "EPIC");
        assert_eq!(by_title["Amazon Test"].store, "AMAZON");
        assert_eq!(by_title["Hollow Knight"].store, "GOG");
        assert_eq!(by_title["Hollow Knight"].appid, "142050");
        assert_eq!(by_title["GbeGame"].status, "GBE_FORK");
        assert_eq!(by_title["ValveGame"].status, "VALVE_DLL");

        let gog_only = filter_by_store(scanned, "gog");
        assert_eq!(gog_only.len(), 1);
        assert_eq!(gog_only[0].appid, "142050");
    }

    #[cfg(unix)]
    #[test]
    fn find_game_binary_prioritizes_arch_and_ignores_crash_handlers() {
        use std::os::unix::fs::PermissionsExt as _;

        let tmp = tempfile::tempdir().expect("tempdir");
        let dir = tmp.path().join("MyGame");
        fs::create_dir_all(&dir).expect("mkdir");

        // Crash handler ignored, real exe selected
        fs::write(dir.join("UnityCrashHandler64.exe"), b"MZ").expect("crash");
        fs::write(dir.join("RealGame.exe"), b"MZ").expect("real");
        assert_eq!(
            find_game_binary(&dir, true).as_deref(),
            Some("RealGame.exe")
        );

        // 64-bit ELF beats 32-bit ELF on 64-bit host
        let elf32 = dir.join("game.x86");
        let elf64 = dir.join("game.x86_64");
        fs::write(&elf32, b"\x7fELF\x01rest").expect("elf32");
        fs::write(&elf64, b"\x7fELF\x02rest").expect("elf64");
        fs::set_permissions(&elf32, fs::Permissions::from_mode(0o755)).expect("chmod");
        fs::set_permissions(&elf64, fs::Permissions::from_mode(0o755)).expect("chmod");
        assert_eq!(find_game_binary(&dir, true).as_deref(), Some("game.x86_64"));
        assert_eq!(find_game_binary(&dir, false).as_deref(), Some("game.x86"));

        // start.sh Priority 1 overrides ELF
        let sh = dir.join("start.sh");
        fs::write(&sh, b"#!/bin/sh\n").expect("sh");
        fs::set_permissions(&sh, fs::Permissions::from_mode(0o755)).expect("chmod");
        assert_eq!(find_game_binary(&dir, true).as_deref(), Some("start.sh"));
    }
}
