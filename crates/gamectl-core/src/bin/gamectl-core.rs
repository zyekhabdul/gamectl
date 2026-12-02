use std::io::{BufRead as _, IsTerminal as _};
use std::path::PathBuf;
use std::process::{ExitCode, Stdio};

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
use gamectl_core::gog::api::{
    GogBuildEntry, fetch_installer_target, fetch_owned_catalog, fetch_product_builds,
    fetch_secure_link, meta_manifest_cdn_url, normalize_gog_os,
};
use gamectl_core::gog::auth::{
    GogSession, ensure_valid_gog_session, exchange_gog_code, extract_gog_code_from_clipboard,
    gog_auth_url, gog_session_file_path, load_gog_session_from_disk, safe_gog_status_summary,
    save_gog_session_to_path,
};
use gamectl_core::gog::download::{download_and_install_v2, download_installer_file};
use gamectl_core::gog::manifest::{
    GogBuildMeta, GogDepotManifest, decompress_zlib_or_raw, parse_v2_build_meta,
    parse_v2_depot_manifest,
};
use gamectl_core::manifest::parse_manifest_bytes;
use gamectl_core::{CoreError, Result};

#[tokio::main(flavor = "multi_thread")]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "--help" | "-h" | "help") {
        print_usage();
        return ExitCode::SUCCESS;
    }

    let res = match args[0].as_str() {
        "epic" => handle_epic(&args[1..]).await,
        "gog" => handle_gog(&args[1..]).await,
        "--version" | "-v" => {
            println!("gamectl-core v{}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => Err(CoreError::InvalidInput(format!(
            "unknown subcommand '{other}'"
        ))),
    };

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("[ERROR] {err}");
            ExitCode::FAILURE
        }
    }
}

fn print_usage() {
    println!(
        "gamectl-core - MIT Native Engine for gamectl\n\n\
         Usage:\n  \
         gamectl-core epic auth-url\n  \
         gamectl-core epic auth [--code <code>] [--json <session_file>]\n  \
         gamectl-core epic status\n  \
         gamectl-core epic list [--json]\n  \
         gamectl-core epic free [--json] [--file <path>] [--url <url>] [--no-auth] [--unclaimed-only]\n  \
         gamectl-core epic info <app_name> [--json]\n  \
         gamectl-core epic install <app_name> --dir <target_dir> [--platform <Windows|Linux>] [--dry-run]\n  \
         gamectl-core epic manifest-inspect <path.manifest>\n  \
         gamectl-core gog auth-url\n  \
         gamectl-core gog auth [--code <code_or_url>] [--json <session_file>]\n  \
         gamectl-core gog status\n  \
         gamectl-core gog list [--json]\n  \
         gamectl-core gog info <product_id> [--platform <windows|osx|linux>] [--lang <en-US>] [--json]\n  \
         gamectl-core gog install <product_id> --dir <target_dir> [--platform <windows|osx|linux>] [--lang <en-US>] [--dry-run]\n  \
         gamectl-core gog download-installer <product_id> --out <file> [--platform <linux|windows>] [--lang <en-US>]\n  \
         gamectl-core gog manifest-inspect <file>"
    );
}

fn build_http() -> Result<Client> {
    Ok(Client::builder()
        .user_agent(
            "UELauncher/14.0.8-22004686+++Portal+Release-Live Windows/10.0.19044.1.256.64bit",
        )
        .connect_timeout(std::time::Duration::from_secs(15))
        .build()?)
}

fn env_nonempty(name: &str) -> bool {
    std::env::var(name)
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
}

fn command_exists(cmd: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| {
        let candidate = dir.join(cmd);
        candidate.is_file()
    })
}

fn try_open_browser(url: &str) -> bool {
    if env_nonempty("GAMECTL_NO_BROWSER")
        || !std::io::stdin().is_terminal()
        || (!env_nonempty("DISPLAY") && !env_nonempty("WAYLAND_DISPLAY"))
    {
        return false;
    }
    std::process::Command::new("xdg-open")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

#[derive(Clone, Copy)]
enum ClipboardTool {
    WlPaste,
    Xclip,
    Xsel,
}

fn detect_clipboard_tool() -> Option<ClipboardTool> {
    if env_nonempty("GAMECTL_NO_CLIPBOARD") {
        return None;
    }
    if env_nonempty("WAYLAND_DISPLAY") && command_exists("wl-paste") {
        Some(ClipboardTool::WlPaste)
    } else if env_nonempty("DISPLAY") && command_exists("xclip") {
        Some(ClipboardTool::Xclip)
    } else if env_nonempty("DISPLAY") && command_exists("xsel") {
        Some(ClipboardTool::Xsel)
    } else {
        None
    }
}

fn read_clipboard(tool: ClipboardTool) -> Option<String> {
    let mut cmd = match tool {
        ClipboardTool::WlPaste => {
            let mut c = std::process::Command::new("wl-paste");
            c.arg("--no-newline");
            c
        }
        ClipboardTool::Xclip => {
            let mut c = std::process::Command::new("xclip");
            c.args(["-o", "-selection", "clipboard"]);
            c
        }
        ClipboardTool::Xsel => {
            let mut c = std::process::Command::new("xsel");
            c.args(["--clipboard", "--output"]);
            c
        }
    };
    let out = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

async fn prompt_code_with_clipboard<F>(
    prompt_label: &str,
    extractor: F,
    clipboard_tool: Option<ClipboardTool>,
) -> Result<String>
where
    F: Fn(&str) -> Option<String>,
{
    let initial_clip = clipboard_tool.and_then(read_clipboard).unwrap_or_default();

    eprint!("{prompt_label}");
    let _ = std::io::Write::flush(&mut std::io::stderr());

    let (tx, mut rx) = tokio::sync::oneshot::channel::<std::io::Result<String>>();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut line = String::new();
        let res = stdin.lock().read_line(&mut line).map(|_| line);
        let _ = tx.send(res);
    });

    let Some(tool) = clipboard_tool else {
        let line = rx.await.map_err(|_| {
            CoreError::Io(std::io::Error::other("stdin reader closed unexpectedly"))
        })??;
        return Ok(line.trim().to_string());
    };

    loop {
        tokio::select! {
            res = &mut rx => {
                let line = res.map_err(|_| {
                    CoreError::Io(std::io::Error::other("stdin reader closed unexpectedly"))
                })??;
                return Ok(line.trim().to_string());
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(400)) => {
                if let Some(clip) = read_clipboard(tool)
                    && clip != initial_clip
                    && let Some(found) = extractor(&clip)
                {
                    println!("\n[INFO] Kode login terdeteksi otomatis dari clipboard. Memproses...");
                    return Ok(found);
                }
            }
        }
    }
}

async fn handle_epic(args: &[String]) -> Result<()> {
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

fn parse_epic_auth_args(args: &[String]) -> Result<(String, String)> {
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
struct EpicFreeArgs {
    as_json: bool,
    file: String,
    url: String,
    no_auth: bool,
    unclaimed_only: bool,
}

fn parse_epic_free_args(args: &[String]) -> Result<EpicFreeArgs> {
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

fn parse_epic_install_args(args: &[String]) -> Result<(String, String, String, bool)> {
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

fn cmd_manifest_inspect(args: &[String]) -> Result<()> {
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

async fn handle_gog(args: &[String]) -> Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { &[] } else { &args[1..] };
    let http = build_http()?;

    match sub {
        "auth-url" => {
            println!("{}", gog_auth_url());
            Ok(())
        }
        "status" => {
            println!("{}", safe_gog_status_summary());
            Ok(())
        }
        "auth" => cmd_gog_auth(&http, rest).await,
        "list" => cmd_gog_list(&http, rest).await,
        "info" => cmd_gog_info(&http, rest).await,
        "install" => cmd_gog_install(&http, rest).await,
        "download-installer" => cmd_gog_download_installer(&http, rest).await,
        "manifest-inspect" => cmd_gog_manifest_inspect(rest),
        "--help" | "-h" | "help" => {
            print_usage();
            Ok(())
        }
        other => Err(CoreError::InvalidInput(format!(
            "unknown gog command '{other}'"
        ))),
    }
}

fn take_opt_val<'a>(
    args: &[String],
    idx: &mut usize,
    flags: &[&'a str],
) -> Result<Option<(&'a str, String)>> {
    let cur = &args[*idx];
    if let Some((flag, val)) = cur.split_once('=') {
        for &cand in flags {
            if cand == flag {
                if val.is_empty() {
                    return Err(CoreError::InvalidInput(format!(
                        "option '{flag}' requires a non-empty value"
                    )));
                }
                *idx += 1;
                return Ok(Some((cand, val.to_string())));
            }
        }
        return Ok(None);
    }
    for &cand in flags {
        if cand == cur && *idx + 1 < args.len() {
            let val = args[*idx + 1].clone();
            if val.is_empty() {
                return Err(CoreError::InvalidInput(format!(
                    "option '{cand}' requires a non-empty value"
                )));
            }
            *idx += 2;
            return Ok(Some((cand, val)));
        }
    }
    Ok(None)
}

fn parse_gog_auth_args(args: &[String]) -> Result<(String, String)> {
    let mut code = String::new();
    let mut json_file = String::new();
    let mut i = 0;
    while i < args.len() {
        if let Some((flag, val)) = take_opt_val(args, &mut i, &["--code", "--json"])? {
            if flag == "--code" {
                code = val;
            } else {
                json_file = val;
            }
            continue;
        }
        let arg = args[i].as_str();
        if !arg.starts_with('-') && code.is_empty() {
            code = arg.to_string();
            i += 1;
        } else {
            return Err(CoreError::InvalidInput(format!(
                "unexpected option '{arg}' for gog auth"
            )));
        }
    }
    Ok((code, json_file))
}

async fn cmd_gog_auth(http: &Client, args: &[String]) -> Result<()> {
    let (mut code, json_file) = parse_gog_auth_args(args)?;

    if !json_file.is_empty() {
        let raw = std::fs::read_to_string(&json_file)?;
        let sess: GogSession = serde_json::from_str(&raw)?;
        save_gog_session_to_path(&gog_session_file_path(), &sess)?;
        println!("[VERIFIED] Imported GOG session (user={}).", sess.user_id);
        return Ok(());
    }

    if code.is_empty() {
        let url = gog_auth_url();
        let clipboard_tool = detect_clipboard_tool();
        println!("=== Login GOG Galaxy ===");
        if try_open_browser(&url) {
            println!("[INFO] Browser dibuka otomatis. (Jika tidak terbuka, buka link di bawah)");
        } else {
            println!("[INFO] Buka link berikut di browser Anda:");
        }
        println!("  {url}\n");
        println!("Langkah mudah:");
        println!("  1. Login ke akun GOG di browser sampai halaman kosong 'on_login_success'.");
        println!("  2. Klik address bar (Ctrl+L) lalu salin seluruh link-nya (Ctrl+C).");
        if clipboard_tool.is_some() {
            println!(
                "  3. Kembali ke sini -- kode otomatis terdeteksi (atau paste manual lalu Enter).\n"
            );
        } else {
            println!(
                "  3. Paste link tersebut (Ctrl+Shift+V) ke prompt di bawah lalu tekan Enter.\n"
            );
        }
        code = prompt_code_with_clipboard(
            "GOG code or redirect URL: ",
            extract_gog_code_from_clipboard,
            clipboard_tool,
        )
        .await?;
    }

    let sess = exchange_gog_code(http, &code).await?;
    let user = if sess.user_id.is_empty() {
        "gog_user".to_string()
    } else {
        sess.user_id
    };
    println!("[VERIFIED] Authenticated GOG account: {user}");
    Ok(())
}

async fn cmd_gog_list(http: &Client, args: &[String]) -> Result<()> {
    let as_json = args.iter().any(|a| a == "--json");
    let session = ensure_valid_gog_session(http).await?;
    let rows = fetch_owned_catalog(http, &session).await?;
    if as_json {
        println!("{}", serde_json::to_string(&rows)?);
    } else {
        for r in rows {
            println!("{}\t{}\t{}", r.id, r.title, r.platforms);
        }
    }
    Ok(())
}

fn parse_gog_info_args(args: &[String]) -> Result<(String, String, String)> {
    let mut product_id = String::new();
    let mut platform = "windows".to_string();
    let mut lang = "en-US".to_string();
    let mut i = 0;
    while i < args.len() {
        if let Some((flag, val)) = take_opt_val(args, &mut i, &["--platform", "--lang"])? {
            if flag == "--platform" {
                platform = val;
            } else {
                lang = val;
            }
            continue;
        }
        match args[i].as_str() {
            "--json" => i += 1,
            arg if !arg.starts_with('-') && product_id.is_empty() => {
                product_id = arg.to_string();
                i += 1;
            }
            other => {
                return Err(CoreError::InvalidInput(format!(
                    "unexpected option '{other}' for gog info"
                )));
            }
        }
    }
    if product_id.is_empty() {
        return Err(CoreError::InvalidInput(
            "Usage: gamectl-core gog info <product_id> [--platform windows|osx|linux] [--lang en-US] [--json]"
                .to_string(),
        ));
    }
    Ok((product_id, platform, lang))
}

async fn resolve_gog_v2_build(
    http: &Client,
    session: &GogSession,
    product_id: &str,
    platform: &str,
    lang: &str,
) -> Result<(GogBuildEntry, GogBuildMeta, Vec<GogDepotManifest>)> {
    let builds = fetch_product_builds(http, session, product_id, platform).await?;
    let build = builds[0].clone();
    let meta_bytes = http.get(&build.link).send().await?.bytes().await?;
    let meta = parse_v2_build_meta(&meta_bytes, lang)?;
    let mut depots = Vec::with_capacity(meta.depots.len());
    for dref in &meta.depots {
        let mf_url = meta_manifest_cdn_url(&dref.manifest_hash)?;
        let resp = http.get(&mf_url).send().await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(CoreError::Api(format!(
                "GOG depot manifest {} fetch failed: HTTP {status}",
                dref.manifest_hash
            )));
        }
        let parsed = parse_v2_depot_manifest(&resp.bytes().await?)?;
        depots.push(parsed);
    }
    Ok((build, meta, depots))
}

async fn cmd_gog_info(http: &Client, args: &[String]) -> Result<()> {
    let (product_id, platform, lang) = parse_gog_info_args(args)?;
    let norm_os = normalize_gog_os(&platform)?;
    let session = ensure_valid_gog_session(http).await?;

    if norm_os == "linux" {
        let (title, target) =
            fetch_installer_target(http, &session, &product_id, norm_os, &lang).await?;
        let payload = serde_json::json!({
            "product_id": product_id,
            "title": title,
            "platform": "linux",
            "delivery": "installer",
            "filename": target.filename,
            "language": target.language,
            "download_size": target.size,
        });
        println!("{}", serde_json::to_string(&payload)?);
        return Ok(());
    }

    let (build, meta, depots) =
        resolve_gog_v2_build(http, &session, &product_id, norm_os, &lang).await?;
    let title = meta
        .product_names
        .get(&product_id)
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| meta.install_directory.clone());
    let dl_bytes: u64 = depots
        .iter()
        .map(GogDepotManifest::total_download_size)
        .sum();
    let disk_bytes: u64 = depots.iter().map(GogDepotManifest::total_disk_size).sum();
    let file_count: usize = depots.iter().map(|d| d.files.len()).sum();

    let payload = serde_json::json!({
        "product_id": product_id,
        "title": title,
        "platform": norm_os,
        "delivery": "galaxy-v2",
        "build_id": build.build_id,
        "version": build.version_name,
        "depots": depots.len(),
        "files": file_count,
        "download_size": dl_bytes,
        "disk_size": disk_bytes,
    });
    println!("{}", serde_json::to_string(&payload)?);
    Ok(())
}

fn parse_gog_install_args(args: &[String]) -> Result<(String, String, String, String, bool)> {
    let mut product_id = String::new();
    let mut target_dir = String::new();
    let mut platform = "windows".to_string();
    let mut lang = "en-US".to_string();
    let mut dry_run = false;

    let mut i = 0;
    while i < args.len() {
        if let Some((flag, val)) = take_opt_val(
            args,
            &mut i,
            &["--dir", "--game-folder", "--platform", "--lang"],
        )? {
            match flag {
                "--dir" | "--game-folder" => target_dir = val,
                "--platform" => platform = val,
                _ => lang = val,
            }
            continue;
        }
        match args[i].as_str() {
            "--dry-run" | "-n" => {
                dry_run = true;
                i += 1;
            }
            "-y" | "--yes" => i += 1,
            arg if !arg.starts_with('-') && product_id.is_empty() => {
                product_id = arg.to_string();
                i += 1;
            }
            other => {
                return Err(CoreError::InvalidInput(format!(
                    "unexpected option '{other}' for gog install"
                )));
            }
        }
    }

    if product_id.is_empty() || target_dir.is_empty() {
        return Err(CoreError::InvalidInput(
            "Usage: gamectl-core gog install <product_id> --dir <target_dir> [--platform windows|osx|linux] [--lang en-US] [--dry-run]"
                .to_string(),
        ));
    }
    Ok((product_id, target_dir, platform, lang, dry_run))
}

async fn cmd_gog_install(http: &Client, args: &[String]) -> Result<()> {
    let (product_id, target_dir, platform, lang, dry_run) = parse_gog_install_args(args)?;
    let norm_os = normalize_gog_os(&platform)?;
    if load_gog_session_from_disk().is_none() {
        return Err(CoreError::Auth(
            "GOG session missing; run 'gamectl gog auth'".to_string(),
        ));
    }
    let session = ensure_valid_gog_session(http).await?;

    if norm_os == "linux" {
        let (title, target) =
            fetch_installer_target(http, &session, &product_id, norm_os, &lang).await?;
        if dry_run {
            println!(
                "[DRY-RUN] GOG linux installer product={} title={} file={} bytes={}",
                product_id, title, target.filename, target.size
            );
            return Ok(());
        }
        let dest = PathBuf::from(&target_dir).join(&target.filename);
        let written = download_installer_file(http, &session, &target.url, &dest).await?;
        println!(
            "[VERIFIED] Downloaded GOG Linux installer ({written} bytes): {} (extract with 'gamectl import {}')",
            dest.display(),
            dest.display()
        );
        return Ok(());
    }

    let (build, meta, depots) =
        resolve_gog_v2_build(http, &session, &product_id, norm_os, &lang).await?;
    let file_count: usize = depots.iter().map(|d| d.files.len()).sum();
    let dl_bytes: u64 = depots
        .iter()
        .map(GogDepotManifest::total_download_size)
        .sum();
    let disk_bytes: u64 = depots.iter().map(GogDepotManifest::total_disk_size).sum();

    if dry_run {
        println!(
            "[DRY-RUN] GOG product={} os={} version={} files={} dl_bytes={} disk_bytes={}",
            product_id, norm_os, build.version_name, file_count, dl_bytes, disk_bytes
        );
        return Ok(());
    }

    let mirrors = fetch_secure_link(http, &session, &product_id, build.generation).await?;
    let title = meta
        .product_names
        .get(&product_id)
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if meta.install_directory.is_empty() {
                format!("GOG {product_id}")
            } else {
                meta.install_directory.clone()
            }
        });
    let dest = PathBuf::from(&target_dir);
    download_and_install_v2(
        http,
        &session,
        &product_id,
        build.generation,
        mirrors,
        &depots,
        &dest,
        &title,
        &build.version_name,
        norm_os,
    )
    .await?;
    println!(
        "[VERIFIED] GOG install complete: {} ({}) -> {}",
        title,
        product_id,
        dest.display()
    );
    Ok(())
}

fn parse_gog_download_installer_args(args: &[String]) -> Result<(String, String, String, String)> {
    let mut product_id = String::new();
    let mut out_file = String::new();
    let mut platform = "linux".to_string();
    let mut lang = "en-US".to_string();
    let mut i = 0;

    while i < args.len() {
        if let Some((flag, val)) =
            take_opt_val(args, &mut i, &["--out", "-o", "--platform", "--lang"])?
        {
            match flag {
                "--out" | "-o" => out_file = val,
                "--platform" => platform = val,
                _ => lang = val,
            }
            continue;
        }
        let arg = args[i].as_str();
        if !arg.starts_with('-') && product_id.is_empty() {
            product_id = arg.to_string();
            i += 1;
        } else {
            return Err(CoreError::InvalidInput(format!(
                "unexpected option '{arg}' for gog download-installer"
            )));
        }
    }

    if product_id.is_empty() || out_file.is_empty() {
        return Err(CoreError::InvalidInput(
            "Usage: gamectl-core gog download-installer <product_id> --out <file> [--platform linux|windows] [--lang en-US]"
                .to_string(),
        ));
    }
    Ok((product_id, out_file, platform, lang))
}

async fn cmd_gog_download_installer(http: &Client, args: &[String]) -> Result<()> {
    let (product_id, out_file, platform, lang) = parse_gog_download_installer_args(args)?;
    let norm_os = normalize_gog_os(&platform)?;
    let session = ensure_valid_gog_session(http).await?;
    let (title, target) =
        fetch_installer_target(http, &session, &product_id, norm_os, &lang).await?;
    let dest = PathBuf::from(&out_file);
    let written = download_installer_file(http, &session, &target.url, &dest).await?;
    println!(
        "[VERIFIED] Downloaded GOG installer '{title}' ({norm_os}, {written} bytes) -> {}",
        dest.display()
    );
    Ok(())
}

fn cmd_gog_manifest_inspect(args: &[String]) -> Result<()> {
    let path = args.first().ok_or_else(|| {
        CoreError::InvalidInput("Usage: gamectl-core gog manifest-inspect <file>".to_string())
    })?;
    let raw = std::fs::read(path)?;
    let decompressed = decompress_zlib_or_raw(&raw)?;
    let root: serde_json::Value = serde_json::from_slice(&decompressed)?;
    if root.get("depot").is_some() {
        let depot = parse_v2_depot_manifest(&decompressed)?;
        let out = serde_json::json!({
            "kind": "depot",
            "directories": depot.directories.len(),
            "files": depot.files.len(),
            "download_bytes": depot.total_download_size(),
            "disk_bytes": depot.total_disk_size(),
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        let meta = parse_v2_build_meta(&decompressed, "en-US")?;
        let out = serde_json::json!({
            "kind": "build-meta",
            "base_product_id": meta.base_product_id,
            "install_directory": meta.install_directory,
            "depots": meta.depots.len(),
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
    }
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
    fn parse_gog_cli_args_cover_auth_install_and_installer() {
        assert_eq!(
            parse_gog_auth_args(&s(&["--code", "GOG_CODE"])).expect("gog flag code"),
            ("GOG_CODE".to_string(), String::new())
        );
        assert_eq!(
            parse_gog_auth_args(&s(&["--json", "/tmp/gog.json"])).expect("gog json"),
            (String::new(), "/tmp/gog.json".to_string())
        );
        assert!(parse_gog_auth_args(&s(&["--unknown"])).is_err());

        let inst = parse_gog_install_args(&s(&[
            "1207658924",
            "--dir",
            "/games/Witcher3",
            "--platform",
            "windows",
            "--lang",
            "en-US",
            "--dry-run",
        ]))
        .expect("gog install args");
        assert_eq!(
            inst,
            (
                "1207658924".to_string(),
                "/games/Witcher3".to_string(),
                "windows".to_string(),
                "en-US".to_string(),
                true
            )
        );
        assert!(parse_gog_install_args(&s(&["1207658924"])).is_err());

        let dl_inst = parse_gog_download_installer_args(&s(&[
            "142050",
            "--out",
            "/tmp/ftl.sh",
            "--platform",
            "linux",
        ]))
        .expect("gog download-installer");
        assert_eq!(
            dl_inst,
            (
                "142050".to_string(),
                "/tmp/ftl.sh".to_string(),
                "linux".to_string(),
                "en-US".to_string()
            )
        );
        assert!(parse_gog_download_installer_args(&s(&["142050"])).is_err());

        // --flag=value parity + empty rejection
        assert_eq!(
            parse_gog_auth_args(&s(&["--code=EQ_CODE"])).expect("auth --code="),
            ("EQ_CODE".to_string(), String::new())
        );
        assert_eq!(
            parse_gog_install_args(&s(&[
                "1207658924",
                "--dir=/games/W3",
                "--platform=linux",
                "--lang=pl-PL",
            ]))
            .expect("install --flag="),
            (
                "1207658924".to_string(),
                "/games/W3".to_string(),
                "linux".to_string(),
                "pl-PL".to_string(),
                false
            )
        );
        assert_eq!(
            parse_gog_download_installer_args(&s(&[
                "142050",
                "--out=/tmp/a.sh",
                "--platform=linux",
            ]))
            .expect("dl-inst --flag="),
            (
                "142050".to_string(),
                "/tmp/a.sh".to_string(),
                "linux".to_string(),
                "en-US".to_string()
            )
        );
        assert!(parse_gog_install_args(&s(&["1207658924", "--dir=/g", "--platform="])).is_err());
    }

    #[test]
    fn cmd_gog_manifest_inspect_validates_file_and_parses_depot() {
        assert!(cmd_gog_manifest_inspect(&[]).is_err());
        assert!(cmd_gog_manifest_inspect(&s(&["/nonexistent/gog.json"])).is_err());

        let dir = tempfile::tempdir().expect("tempdir");
        let depot_path = dir.path().join("depot.json");
        let json_depot = serde_json::json!({
            "depot": {
                "items": [
                    {"type": "DepotDirectory", "path": "data"},
                    {"type": "DepotFile", "path": "data/game.exe", "flags": ["executable"], "chunks": []}
                ]
            }
        });
        std::fs::write(&depot_path, serde_json::to_vec(&json_depot).expect("json"))
            .expect("write gog depot");
        cmd_gog_manifest_inspect(&s(&[&depot_path.to_string_lossy()])).expect("inspect gog ok");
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
