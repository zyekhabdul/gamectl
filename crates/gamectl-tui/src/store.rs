use std::path::Path;
use std::process::{Command, Stdio};

use crate::data::strip_ansi;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreSubView {
    Search,
    Freebies,
    Owned,
}

impl StoreSubView {
    pub const ALL: [StoreSubView; 3] = [
        StoreSubView::Search,
        StoreSubView::Freebies,
        StoreSubView::Owned,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StoreSubView::Search => "Search",
            StoreSubView::Freebies => "Freebies",
            StoreSubView::Owned => "Owned",
        }
    }

    pub fn next(self) -> Self {
        match self {
            StoreSubView::Search => StoreSubView::Freebies,
            StoreSubView::Freebies => StoreSubView::Owned,
            StoreSubView::Owned => StoreSubView::Search,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreItem {
    pub store: String,
    pub item_id: String,
    pub title: String,
    pub platforms: String,
    pub status: String,
    pub item_type: String,
    pub parent_appid: String,
    pub url: String,
}

fn clean_field(s: &str) -> String {
    strip_ansi(s).trim().to_string()
}

/// Parse 7-column `gamectl search-stores` TSV output (with 5-column fallback).
pub fn parse_search_tsv(stdout: &str) -> Vec<StoreItem> {
    let mut items = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 4 {
            continue;
        }
        let store = clean_field(cols[0]).to_ascii_uppercase();
        let item_id = clean_field(cols[1]);
        let title = clean_field(cols[2]);
        if store.is_empty() || item_id.is_empty() || title.is_empty() {
            continue;
        }
        let platforms = clean_field(cols[3]);
        let status = cols
            .get(4)
            .map(|s| clean_field(s).to_ascii_uppercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "AVAILABLE".to_string());
        let item_type = cols
            .get(5)
            .map(|s| clean_field(s).to_ascii_uppercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "GAME".to_string());
        let parent_appid = cols.get(6).map(|s| clean_field(s)).unwrap_or_default();

        items.push(StoreItem {
            store,
            item_id,
            title,
            platforms,
            status,
            item_type,
            parent_appid,
            url: String::new(),
        });
    }
    items
}

/// Parse 5-column `gamectl epic free` TSV: `STATE\tTITLE\tWINDOW\tSLUG\tURL`.
pub fn parse_epic_free_tsv(stdout: &str) -> Vec<StoreItem> {
    let mut items = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 4 {
            continue;
        }
        let status = clean_field(cols[0]).to_ascii_uppercase();
        let title = clean_field(cols[1]);
        let window = clean_field(cols[2]);
        let slug = clean_field(cols[3]);
        let url = cols.get(4).map(|s| clean_field(s)).unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        items.push(StoreItem {
            store: "EPIC".to_string(),
            item_id: if slug.is_empty() { title.clone() } else { slug },
            title,
            platforms: if window.is_empty() {
                "windows".to_string()
            } else {
                window
            },
            status: if status.is_empty() {
                "ACTIVE".to_string()
            } else {
                status
            },
            item_type: "FREEBIE".to_string(),
            parent_appid: String::new(),
            url,
        });
    }
    items
}

/// Parse 5-column `gamectl gog free` TSV: `STATE\tID\tTITLE\tPLATFORMS\tURL`.
pub fn parse_gog_free_tsv(stdout: &str) -> Vec<StoreItem> {
    let mut items = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 4 {
            continue;
        }
        let status = clean_field(cols[0]).to_ascii_uppercase();
        let item_id = clean_field(cols[1]);
        let title = clean_field(cols[2]);
        let platforms = clean_field(cols[3]);
        let url = cols.get(4).map(|s| clean_field(s)).unwrap_or_default();
        if item_id.is_empty() || title.is_empty() {
            continue;
        }
        items.push(StoreItem {
            store: "GOG".to_string(),
            item_id,
            title,
            platforms,
            status: if status.is_empty() {
                "FREE".to_string()
            } else {
                status
            },
            item_type: "FREEBIE".to_string(),
            parent_appid: String::new(),
            url,
        });
    }
    items
}

/// Parse 5-column `gamectl epic list` / `gamectl gog list` TSV:
/// `STORE\tID\tTITLE\tPLATFORMS\tSTATUS`.
pub fn parse_owned_tsv(stdout: &str) -> Vec<StoreItem> {
    let mut items = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 4 {
            continue;
        }
        let store = clean_field(cols[0]).to_ascii_uppercase();
        let item_id = clean_field(cols[1]);
        let title = clean_field(cols[2]);
        let platforms = clean_field(cols[3]);
        let status = cols
            .get(4)
            .map(|s| clean_field(s).to_ascii_uppercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "AVAILABLE".to_string());
        if store.is_empty() || item_id.is_empty() || title.is_empty() {
            continue;
        }
        items.push(StoreItem {
            store,
            item_id,
            title,
            platforms,
            status,
            item_type: "GAME".to_string(),
            parent_appid: String::new(),
            url: String::new(),
        });
    }
    items
}

fn run_gamectl_tsv(gamectl_bin: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(gamectl_bin)
        .args(args)
        .output()
        .map_err(|e| format!("Failed to run gamectl {}: {e}", args.join(" ")))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        Ok(stdout)
    } else if !stderr.is_empty() {
        Err(stderr)
    } else {
        Err(format!(
            "gamectl {} failed (exit {})",
            args.join(" "),
            out.status.code().unwrap_or(-1)
        ))
    }
}

/// Query cross-store search (`gamectl search-stores <query>`).
pub fn fetch_store_search(gamectl_bin: &Path, query: &str) -> Result<Vec<StoreItem>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let out = run_gamectl_tsv(gamectl_bin, &["search-stores", q])?;
    Ok(parse_search_tsv(&out))
}

/// Query Epic + GOG weekly freebies & giveaways.
pub fn fetch_store_freebies(gamectl_bin: &Path) -> Result<Vec<StoreItem>, String> {
    let mut items = Vec::new();
    let mut errors = Vec::new();

    match run_gamectl_tsv(gamectl_bin, &["epic", "free"]) {
        Ok(out) => items.extend(parse_epic_free_tsv(&out)),
        Err(e) => errors.push(format!("Epic: {e}")),
    }
    match run_gamectl_tsv(gamectl_bin, &["gog", "free"]) {
        Ok(out) => items.extend(parse_gog_free_tsv(&out)),
        Err(e) => errors.push(format!("GOG: {e}")),
    }

    if !items.is_empty() {
        Ok(items)
    } else if errors.is_empty() {
        Ok(Vec::new())
    } else {
        Err(errors.join(" | "))
    }
}

/// Query Epic + GOG owned catalogs (`gamectl epic list` / `gamectl gog list`).
pub fn fetch_store_owned(gamectl_bin: &Path) -> Result<Vec<StoreItem>, String> {
    let mut items = Vec::new();
    let mut errors = Vec::new();

    match run_gamectl_tsv(gamectl_bin, &["epic", "list"]) {
        Ok(out) => items.extend(parse_owned_tsv(&out)),
        Err(e) => errors.push(format!("Epic: {e}")),
    }
    match run_gamectl_tsv(gamectl_bin, &["gog", "list"]) {
        Ok(out) => items.extend(parse_owned_tsv(&out)),
        Err(e) => errors.push(format!("GOG: {e}")),
    }

    if !items.is_empty() {
        Ok(items)
    } else if errors.is_empty() {
        Ok(Vec::new())
    } else {
        Err(format!(
            "No owned store catalog loaded ({}) — authenticate via CLI if needed",
            errors.join(" | ")
        ))
    }
}

/// Build non-interactive CLI download arguments for a selected store entry.
pub fn build_install_args(item: &StoreItem) -> Result<Vec<String>, String> {
    let id = item.item_id.trim();
    if id.is_empty() {
        return Err("Selected item has empty ID".to_string());
    }
    match item.store.as_str() {
        "STEAM" => {
            let target_id = if item.item_type == "DLC" && !item.parent_appid.trim().is_empty() {
                item.parent_appid.trim()
            } else {
                id
            };
            Ok(vec![
                "download".to_string(),
                target_id.to_string(),
                "--yes".to_string(),
            ])
        }
        "EPIC" => {
            if item.item_type == "FREEBIE" {
                Err(format!(
                    "Epic promotion '{}': claim via 'gamectl epic claim' or browser ({})",
                    item.title,
                    if item.url.is_empty() {
                        "https://store.epicgames.com/free-games"
                    } else {
                        &item.url
                    }
                ))
            } else {
                Ok(vec![
                    "epic".to_string(),
                    "download".to_string(),
                    id.to_string(),
                ])
            }
        }
        "GOG" => Ok(vec![
            "gog".to_string(),
            "download".to_string(),
            id.to_string(),
        ]),
        "AMAZON" => Ok(vec![
            "amazon".to_string(),
            "download".to_string(),
            id.to_string(),
        ]),
        other => Err(format!("Install unsupported for store '{other}'")),
    }
}

/// Spawn a detached background install via `gamectl`; progress appears in Tab 3 Downloads.
pub fn spawn_background_install(gamectl_bin: &Path, item: &StoreItem) -> Result<String, String> {
    let args = build_install_args(item)?;
    let mut cmd = Command::new(gamectl_bin);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn install for {}: {e}", item.title))?;
    Ok(format!(
        "Started background install for {} [{}] (PID {}) — monitoring in Downloads",
        item.title,
        item.store,
        child.id()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_search_freebies_and_owned_tsv_extract_fields_and_badges() {
        let search_out = "\
STEAM\t367520\tHollow Knight\tlinux,windows\tAVAILABLE\tGAME\t
STEAM\t916000\tHollow Knight Soundtrack\twindows\tAVAILABLE\tDLC\t367520
GOG\t1207658924\tTerraria\tlinux,windows\tINSTALLED\tGAME\t
";
        let s = parse_search_tsv(search_out);
        assert_eq!(s.len(), 3);
        assert_eq!(s[0].store, "STEAM");
        assert_eq!(s[0].item_type, "GAME");
        assert_eq!(s[1].item_type, "DLC");
        assert_eq!(s[1].parent_appid, "367520");
        assert_eq!(s[2].status, "INSTALLED");

        let epic_free = "ACTIVE\tCeleste\t2026-12-01..2026-12-08\tceleste\thttps://store.epicgames.com/p/celeste\n";
        let ef = parse_epic_free_tsv(epic_free);
        assert_eq!(ef.len(), 1);
        assert_eq!(ef[0].store, "EPIC");
        assert_eq!(ef[0].item_type, "FREEBIE");
        assert_eq!(ef[0].status, "ACTIVE");
        assert_eq!(ef[0].url, "https://store.epicgames.com/p/celeste");

        let gog_free = "GIVEAWAY\t1438660754\tJotun\twindows,linux\thttps://www.gog.com/giveaway\n";
        let gf = parse_gog_free_tsv(gog_free);
        assert_eq!(gf.len(), 1);
        assert_eq!(gf[0].store, "GOG");
        assert_eq!(gf[0].item_id, "1438660754");

        let owned = "EPIC\tfish\tTerraria Epic\twindows\tAVAILABLE\n";
        let ow = parse_owned_tsv(owned);
        assert_eq!(ow.len(), 1);
        assert_eq!(ow[0].store, "EPIC");
        assert_eq!(ow[0].item_id, "fish");
        assert_eq!(ow[0].status, "AVAILABLE");
    }

    #[test]
    fn build_install_args_routes_steam_dlc_epic_gog_and_freebies() {
        let steam_game = StoreItem {
            store: "STEAM".into(),
            item_id: "105600".into(),
            title: "Terraria".into(),
            platforms: "linux".into(),
            status: "AVAILABLE".into(),
            item_type: "GAME".into(),
            parent_appid: String::new(),
            url: String::new(),
        };
        assert_eq!(
            build_install_args(&steam_game).expect("steam game"),
            vec!["download", "105600", "--yes"]
        );

        let steam_dlc = StoreItem {
            store: "STEAM".into(),
            item_id: "916000".into(),
            title: "OST".into(),
            platforms: "windows".into(),
            status: "AVAILABLE".into(),
            item_type: "DLC".into(),
            parent_appid: "367520".into(),
            url: String::new(),
        };
        assert_eq!(
            build_install_args(&steam_dlc).expect("steam dlc"),
            vec!["download", "367520", "--yes"]
        );

        let epic_owned = StoreItem {
            store: "EPIC".into(),
            item_id: "codename1".into(),
            title: "Celeste".into(),
            platforms: "windows".into(),
            status: "AVAILABLE".into(),
            item_type: "GAME".into(),
            parent_appid: String::new(),
            url: String::new(),
        };
        assert_eq!(
            build_install_args(&epic_owned).expect("epic owned"),
            vec!["epic", "download", "codename1"]
        );

        let epic_freebie = StoreItem {
            item_type: "FREEBIE".into(),
            ..epic_owned
        };
        assert!(build_install_args(&epic_freebie).is_err());

        let gog_item = StoreItem {
            store: "GOG".into(),
            item_id: "1438660754".into(),
            title: "Jotun".into(),
            platforms: "linux".into(),
            status: "GIVEAWAY".into(),
            item_type: "FREEBIE".into(),
            parent_appid: String::new(),
            url: String::new(),
        };
        assert_eq!(
            build_install_args(&gog_item).expect("gog item"),
            vec!["gog", "download", "1438660754"]
        );
    }
}
