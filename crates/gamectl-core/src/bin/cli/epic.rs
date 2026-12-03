use std::path::PathBuf;

use reqwest::Client;

use gamectl_core::api::{
    build_catalog_list, fetch_account_entitlements, fetch_catalog_item_title, fetch_library_items,
    resolve_manifest_target,
};
use gamectl_core::auth::{
    EpicSession, ensure_valid_session, epic_auth_url, exchange_authorization_code,
    extract_epic_code_from_clipboard, load_session_from_disk, safe_status_summary,
    save_session_to_path, session_file_path,
};
use gamectl_core::download::download_and_install;
use gamectl_core::freebies::{
    DEFAULT_FREE_GAMES_URL, OwnedCatalog, build_combined_checkout_url, fetch_free_games_raw,
    parse_free_games_promotions,
};
use gamectl_core::manifest::parse_manifest_bytes;
use gamectl_core::{CoreError, Result};

use super::common::{
    build_http, detect_clipboard_tool, print_usage, prompt_code_with_clipboard, take_opt_val,
    try_open_browser,
};

pub async fn handle_epic(args: &[String]) -> Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { &[] } else { &args[1..] };
    let http = build_http()?;

    match sub {
        "auth-url" => {
            println!("{}", epic_auth_url());
            Ok(())
        }
        "status" => {
            println!("{}", safe_status_summary());
            Ok(())
        }
        "auth" => cmd_epic_auth(&http, rest).await,
        "list" => cmd_epic_list(&http, rest).await,
        "free" => cmd_epic_free(&http, rest).await,
        "info" => cmd_epic_info(&http, rest).await,
        "install" => cmd_epic_install(&http, rest).await,
        "manifest-inspect" => cmd_manifest_inspect(rest),
        "--help" | "-h" | "help" => {
            print_usage();
            Ok(())
        }
        other => Err(CoreError::InvalidInput(format!(
            "unknown epic command '{other}'"
        ))),
    }
}

pub fn parse_epic_auth_args(args: &[String]) -> Result<(String, String)> {
    let mut code = String::new();
    let mut json_file = String::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--code" if i + 1 < args.len() => {
                code = args[i + 1].clone();
                i += 2;
            }
            "--json" if i + 1 < args.len() => {
                json_file = args[i + 1].clone();
                i += 2;
            }
            arg if !arg.starts_with('-') && code.is_empty() => {
                code = arg.to_string();
                i += 1;
            }
            other => {
                return Err(CoreError::InvalidInput(format!(
                    "unexpected option '{other}' for epic auth"
                )));
            }
        }
    }
    Ok((code, json_file))
}

async fn cmd_epic_auth(http: &Client, args: &[String]) -> Result<()> {
    let (mut code, json_file) = parse_epic_auth_args(args)?;

    if !json_file.is_empty() {
        let raw = std::fs::read_to_string(&json_file)?;
        let sess: EpicSession = serde_json::from_str(&raw)?;
        save_session_to_path(&session_file_path(), &sess)?;
        println!("[VERIFIED] Imported Epic session ({}).", sess.display_name);
        return Ok(());
    }

    if code.is_empty() {
        let url = epic_auth_url();
        let clipboard_tool = detect_clipboard_tool();
        println!("=== Login Epic Games ===");
        if try_open_browser(&url) {
            println!("[INFO] Browser dibuka otomatis. (Jika tidak terbuka, buka link di bawah)");
        } else {
            println!("[INFO] Buka link berikut di browser Anda:");
        }
        println!("  {url}\n");
        println!("Langkah mudah:");
        println!("  1. Login ke akun Epic Games di browser.");
        println!(
            "  2. Setelah muncul halaman teks {{ \"warning\": ... }}, tekan Ctrl+A lalu Ctrl+C."
        );
        if clipboard_tool.is_some() {
            println!(
                "  3. Kembali ke sini -- kode otomatis terdeteksi (atau paste manual lalu Enter).\n"
            );
        } else {
            println!(
                "  3. Paste teks tersebut (Ctrl+Shift+V) ke prompt di bawah lalu tekan Enter.\n"
            );
        }
        code = prompt_code_with_clipboard(
            "Authorization code: ",
            extract_epic_code_from_clipboard,
            clipboard_tool,
        )
        .await?;
    }

    let sess = exchange_authorization_code(http, &code).await?;
    let acct = if !sess.display_name.is_empty() {
        sess.display_name
    } else {
        sess.account_id
    };
    println!("[VERIFIED] Authenticated Epic account: {acct}");
    Ok(())
}

async fn cmd_epic_list(http: &Client, args: &[String]) -> Result<()> {
    let as_json = args.iter().any(|a| a == "--json");
    let session = ensure_valid_session(http).await?;
    let rows = build_catalog_list(http, &session).await?;
    if as_json {
        println!("{}", serde_json::to_string(&rows)?);
    } else {
        for r in rows {
            println!("{}\t{}\t{}", r.app_name, r.app_title, r.build_version);
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpicFreeArgs {
    pub as_json: bool,
    pub file: String,
    pub url: String,
    pub no_auth: bool,
    pub unclaimed_only: bool,
}

pub fn parse_epic_free_args(args: &[String]) -> Result<EpicFreeArgs> {
    let mut parsed = EpicFreeArgs {
        as_json: false,
        file: String::new(),
        url: String::new(),
        no_auth: false,
        unclaimed_only: false,
    };
    let mut i = 0;
    while i < args.len() {
        if let Some((flag, val)) = take_opt_val(args, &mut i, &["--file", "--url"])? {
            if flag == "--file" {
                parsed.file = val;
            } else {
                parsed.url = val;
            }
            continue;
        }
        match args[i].as_str() {
            "--json" => {
                parsed.as_json = true;
                i += 1;
            }
            "--no-auth" => {
                parsed.no_auth = true;
                i += 1;
            }
            "--unclaimed-only" => {
                parsed.unclaimed_only = true;
                i += 1;
            }
            other => {
                return Err(CoreError::InvalidInput(format!(
                    "unexpected option '{other}' for epic free"
                )));
            }
        }
    }
    Ok(parsed)
}

async fn cmd_epic_free(http: &Client, args: &[String]) -> Result<()> {
    let opts = parse_epic_free_args(args)?;
    let raw = if !opts.file.is_empty() {
        std::fs::read_to_string(&opts.file)?
    } else {
        let target_url = if !opts.url.is_empty() {
            opts.url.clone()
        } else if let Ok(env_url) = std::env::var("GAMECTL_EPIC_FREE_URL")
            && !env_url.trim().is_empty()
        {
            env_url
        } else {
            DEFAULT_FREE_GAMES_URL.to_string()
        };
        fetch_free_games_raw(http, &target_url).await?
    };

    let owned = if opts.no_auth || load_session_from_disk().is_none() {
        None
    } else {
        match ensure_valid_session(http).await {
            Ok(session) => {
                let (ent_res, lib_res) = tokio::join!(
                    fetch_account_entitlements(http, &session),
                    fetch_library_items(http, &session)
                );
                let ent_ok = ent_res.is_ok();
                let lib_ok = lib_res.is_ok();
                let entitlements = match ent_res {
                    Ok(v) => v,
                    Err(err) => {
                        eprintln!("[WARN] Epic entitlements check failed: {err}");
                        Vec::new()
                    }
                };
                let library_items = match lib_res {
                    Ok(v) => v,
                    Err(err) => {
                        eprintln!("[WARN] Epic library check failed: {err}");
                        Vec::new()
                    }
                };
                if ent_ok || lib_ok {
                    Some(OwnedCatalog {
                        library_items,
                        entitlements,
                    })
                } else {
                    None
                }
            }
            Err(err) => {
                eprintln!("[WARN] Epic ownership check skipped: {err}");
                None
            }
        }
    };

    let mut offers = parse_free_games_promotions(&raw, owned.as_ref())?;
    if opts.unclaimed_only {
        offers.retain(|o| o.state == "ACTIVE" && o.owned_status != "OWNED");
    }
    let combined_checkout_url = build_combined_checkout_url(&offers);

    if opts.as_json {
        let payload = serde_json::json!({
            "offers": offers,
            "combined_checkout_url": combined_checkout_url,
        });
        println!("{}", serde_json::to_string(&payload)?);
    } else {
        for o in &offers {
            println!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                o.state, o.owned_status, o.title, o.window, o.slug, o.store_url, o.checkout_url
            );
        }
    }
    Ok(())
}

async fn cmd_epic_info(http: &Client, args: &[String]) -> Result<()> {
    let app_name = args.iter().find(|a| !a.starts_with('-')).ok_or_else(|| {
        CoreError::InvalidInput("Usage: gamectl-core epic info <app_name> [--json]".to_string())
    })?;
    let session = ensure_valid_session(http).await?;
    let target = resolve_manifest_target(http, &session, app_name, "Windows").await?;
    let mf_bytes = http.get(&target.manifest_url).send().await?.bytes().await?;
    let parsed = parse_manifest_bytes(&mf_bytes)?;
    let (title, dev, dlc_count) =
        fetch_catalog_item_title(http, &session, &target.namespace, &target.catalog_item_id)
            .await
            .unwrap_or_else(|| (app_name.clone(), String::new(), 0));

    let dlcs: Vec<serde_json::Value> = (0..dlc_count).map(|_| serde_json::json!({})).collect();
    let payload = serde_json::json!({
        "app_name": target.app_name,
        "game": {
            "title": title,
            "developer": dev,
            "app_version": parsed.build_version,
            "dlc_list": dlcs,
        },
        "manifest": {
            "download_size": parsed.total_download_size(),
            "disk_size": parsed.total_disk_size(),
            "version": parsed.build_version,
            "launch_exe": parsed.launch_exe,
        }
    });
    println!("{}", serde_json::to_string(&payload)?);
    Ok(())
}

pub fn parse_epic_install_args(args: &[String]) -> Result<(String, String, String, bool)> {
    let mut app_name = String::new();
    let mut target_dir = String::new();
    let mut platform = "Windows".to_string();
    let mut dry_run = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" | "--game-folder" if i + 1 < args.len() => {
                target_dir = args[i + 1].clone();
                i += 2;
            }
            "--platform" if i + 1 < args.len() => {
                platform = args[i + 1].clone();
                i += 2;
            }
            "--dry-run" | "-n" => {
                dry_run = true;
                i += 1;
            }
            "-y" | "--yes" => {
                i += 1;
            }
            arg if !arg.starts_with('-') && app_name.is_empty() => {
                app_name = arg.to_string();
                i += 1;
            }
            other => {
                return Err(CoreError::InvalidInput(format!(
                    "unexpected option '{other}' for epic install"
                )));
            }
        }
    }

    if app_name.is_empty() || target_dir.is_empty() {
        return Err(CoreError::InvalidInput(
            "Usage: gamectl-core epic install <app_name> --dir <target_dir> [--platform Windows]"
                .to_string(),
        ));
    }
    Ok((app_name, target_dir, platform, dry_run))
}

async fn cmd_epic_install(http: &Client, args: &[String]) -> Result<()> {
    let (app_name, target_dir, platform, dry_run) = parse_epic_install_args(args)?;

    if load_session_from_disk().is_none() {
        return Err(CoreError::Auth(
            "Epic session missing; run 'gamectl epic auth'".to_string(),
        ));
    }
    let session = ensure_valid_session(http).await?;
    let target = resolve_manifest_target(http, &session, &app_name, &platform).await?;
    let mf_bytes = http.get(&target.manifest_url).send().await?.bytes().await?;
    let parsed = parse_manifest_bytes(&mf_bytes)?;

    if dry_run {
        println!(
            "[DRY-RUN] Epic app={} version={} files={} dl_bytes={} disk_bytes={}",
            target.app_name,
            parsed.build_version,
            parsed.files.len(),
            parsed.total_download_size(),
            parsed.total_disk_size()
        );
        return Ok(());
    }

    let (title, _, _) =
        fetch_catalog_item_title(http, &session, &target.namespace, &target.catalog_item_id)
            .await
            .unwrap_or_else(|| (app_name.clone(), String::new(), 0));

    let dest = PathBuf::from(&target_dir);
    download_and_install(http, &target, &parsed, &dest, &title, &platform).await?;
    println!(
        "[VERIFIED] Epic install complete: {} ({}) -> {}",
        title,
        target.app_name,
        dest.display()
    );
    Ok(())
}

pub fn cmd_manifest_inspect(args: &[String]) -> Result<()> {
    let path = args.first().ok_or_else(|| {
        CoreError::InvalidInput("Usage: gamectl-core epic manifest-inspect <file>".to_string())
    })?;
    let raw = std::fs::read(path)?;
    let parsed = parse_manifest_bytes(&raw)?;
    let out = serde_json::json!({
        "app_name": parsed.app_name,
        "build_version": parsed.build_version,
        "feature_level": parsed.feature_level,
        "launch_exe": parsed.launch_exe,
        "files": parsed.files.len(),
        "chunks": parsed.chunks.len(),
        "download_bytes": parsed.total_download_size(),
        "disk_bytes": parsed.total_disk_size(),
    });
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|v| (*v).to_string()).collect()
    }

    #[test]
    fn parse_epic_auth_args_covers_flags_positional_and_errors() {
        assert_eq!(
            parse_epic_auth_args(&s(&["--code", "abc123"])).expect("flag code"),
            ("abc123".to_string(), String::new())
        );
        assert_eq!(
            parse_epic_auth_args(&s(&["--json", "/tmp/sess.json"])).expect("json file"),
            (String::new(), "/tmp/sess.json".to_string())
        );
        assert_eq!(
            parse_epic_auth_args(&s(&["pos_code"])).expect("positional code"),
            ("pos_code".to_string(), String::new())
        );
        assert!(parse_epic_auth_args(&s(&["--bogus"])).is_err());
    }

    #[test]
    fn parse_epic_install_args_covers_options_and_required_fields() {
        let parsed = parse_epic_install_args(&s(&[
            "Hades",
            "--game-folder",
            "/games/Hades",
            "--platform",
            "Linux",
            "-n",
            "-y",
        ]))
        .expect("install args");
        assert_eq!(
            parsed,
            (
                "Hades".to_string(),
                "/games/Hades".to_string(),
                "Linux".to_string(),
                true
            )
        );

        assert!(parse_epic_install_args(&s(&["Hades"])).is_err());
        assert!(parse_epic_install_args(&s(&["--dir", "/games/Hades"])).is_err());
        assert!(parse_epic_install_args(&s(&["Hades", "--dir", "/g", "--unknown"])).is_err());
    }

    #[test]
    fn cmd_manifest_inspect_validates_file_and_args() {
        assert!(cmd_manifest_inspect(&[]).is_err());
        assert!(cmd_manifest_inspect(&s(&["/nonexistent/path/bad.manifest"])).is_err());

        let dir = tempfile::tempdir().expect("tempdir");
        let mf_path = dir.path().join("sample.manifest");
        let json_mf = serde_json::json!({
            "AppNameString": "TestApp",
            "BuildVersionString": "1.2.3",
            "ManifestFileVersion": "000000000018",
            "LaunchExe": "Binaries/Game.exe",
            "FileManifestList": [{
                "Filename": "Binaries/Game.exe",
                "FileHash": "",
                "FileChunkParts": []
            }],
            "ChunkHashList": {},
            "ChunkShaList": {},
            "DataGroupList": {},
            "ChunkFilesizeList": {}
        });
        std::fs::write(&mf_path, serde_json::to_vec(&json_mf).expect("json"))
            .expect("write manifest");
        cmd_manifest_inspect(&s(&[&mf_path.to_string_lossy()])).expect("inspect ok");
    }

    #[test]
    fn parse_epic_free_args_handles_flags_and_errors() {
        assert_eq!(
            parse_epic_free_args(&s(&[
                "--json",
                "--file",
                "/tmp/free.json",
                "--url=https://example.test/free",
                "--no-auth",
                "--unclaimed-only",
            ]))
            .expect("free args"),
            EpicFreeArgs {
                as_json: true,
                file: "/tmp/free.json".to_string(),
                url: "https://example.test/free".to_string(),
                no_auth: true,
                unclaimed_only: true,
            }
        );
        assert!(parse_epic_free_args(&s(&["--file="])).is_err());
        assert!(parse_epic_free_args(&s(&["--bogus"])).is_err());
    }

    #[tokio::test]
    async fn cmd_epic_free_reads_offline_file_without_auth() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("free.json");
        let json = serde_json::json!({
            "data": {
                "Catalog": {
                    "searchStore": {
                        "elements": [{
                            "title": "Sample Free Game",
                            "namespace": "ns_sample",
                            "id": "off_sample",
                            "catalogNs": {"mappings": [{"pageSlug": "sample-free-game"}]},
                            "promotions": {
                                "promotionalOffers": [{
                                    "promotionalOffers": [{
                                        "startDate": "2026-11-26T16:00:00Z",
                                        "endDate": "2026-12-03T16:00:00Z",
                                        "discountSetting": {"discountPercentage": 0}
                                    }]
                                }]
                            }
                        }]
                    }
                }
            }
        });
        std::fs::write(&path, serde_json::to_vec(&json).expect("json")).expect("write free.json");
        let http = build_http().expect("http");
        cmd_epic_free(
            &http,
            &s(&[
                "--file",
                &path.to_string_lossy(),
                "--no-auth",
                "--json",
                "--unclaimed-only",
            ]),
        )
        .await
        .expect("cmd_epic_free offline ok");
    }
}
