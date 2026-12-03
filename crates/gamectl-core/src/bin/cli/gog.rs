use std::path::PathBuf;

use reqwest::Client;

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
use gamectl_core::{CoreError, Result};

use super::common::{
    build_http, detect_clipboard_tool, print_usage, prompt_code_with_clipboard, take_opt_val,
    try_open_browser,
};

pub async fn handle_gog(args: &[String]) -> Result<()> {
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

pub fn parse_gog_auth_args(args: &[String]) -> Result<(String, String)> {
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

pub fn parse_gog_info_args(args: &[String]) -> Result<(String, String, String)> {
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

pub fn parse_gog_install_args(args: &[String]) -> Result<(String, String, String, String, bool)> {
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

pub fn parse_gog_download_installer_args(
    args: &[String],
) -> Result<(String, String, String, String)> {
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

pub fn cmd_gog_manifest_inspect(args: &[String]) -> Result<()> {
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
}
