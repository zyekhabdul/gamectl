use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use flate2::read::ZlibDecoder;
use futures::stream::{FuturesUnordered, StreamExt as _};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt as _;
use tokio::sync::{Mutex, Semaphore};

use crate::auth::default_config_dir;
use crate::download::sanitize_relative_path;
use crate::error::{CoreError, Result};
use crate::gog::api::{GogSecureUrl, build_chunk_url, fetch_secure_link};
use crate::gog::auth::GogSession;
use crate::gog::manifest::{GogChunk, GogDepotManifest};
use crate::gog::md5::md5_hex;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GogInstalledEntry {
    pub product_id: String,
    pub title: String,
    pub install_path: String,
    pub version: String,
    pub install_size: u64,
    pub platform: String,
}

pub fn gog_installed_db_path() -> PathBuf {
    if let Ok(p) = std::env::var("GAMECTL_GOG_INSTALLED_FILE")
        && !p.trim().is_empty()
    {
        return PathBuf::from(p);
    }
    default_config_dir().join("gog_installed.json")
}

pub fn record_gog_installed_entry(entry: &GogInstalledEntry) -> Result<()> {
    let db_path = gog_installed_db_path();
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut map: HashMap<String, GogInstalledEntry> = std::fs::read_to_string(&db_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    map.insert(entry.product_id.clone(), entry.clone());

    let tmp = db_path.with_extension("json.tmp");
    let body = serde_json::to_string_pretty(&map)?;
    std::fs::write(&tmp, format!("{body}\n"))?;
    std::fs::rename(&tmp, &db_path)?;
    Ok(())
}

pub fn decode_gog_chunk(
    raw: &[u8],
    expected_compressed_md5: &str,
    expected_md5: &str,
) -> Result<Vec<u8>> {
    if !expected_compressed_md5.trim().is_empty() {
        let actual = md5_hex(raw);
        if !actual.eq_ignore_ascii_case(expected_compressed_md5.trim()) {
            return Err(CoreError::Integrity(format!(
                "GOG compressed chunk MD5 mismatch: expected {expected_compressed_md5}, got {actual}"
            )));
        }
    }

    let decoded = if !expected_md5.trim().is_empty()
        && expected_compressed_md5.eq_ignore_ascii_case(expected_md5.trim())
    {
        raw.to_vec()
    } else {
        let mut out = Vec::new();
        match ZlibDecoder::new(raw).read_to_end(&mut out) {
            Ok(_) if !out.is_empty() || raw.is_empty() => out,
            _ => {
                if !expected_md5.trim().is_empty()
                    && md5_hex(raw).eq_ignore_ascii_case(expected_md5.trim())
                {
                    raw.to_vec()
                } else {
                    return Err(CoreError::Manifest(format!(
                        "failed to zlib-inflate GOG chunk {expected_compressed_md5}"
                    )));
                }
            }
        }
    };

    if !expected_md5.trim().is_empty() {
        let actual_raw = md5_hex(&decoded);
        if !actual_raw.eq_ignore_ascii_case(expected_md5.trim()) {
            return Err(CoreError::Integrity(format!(
                "GOG chunk MD5 mismatch after inflate: expected {expected_md5}, got {actual_raw}"
            )));
        }
    }

    Ok(decoded)
}

async fn download_single_chunk(
    http: &Client,
    session: &GogSession,
    product_id: &str,
    generation: u32,
    mirrors: &Arc<Mutex<Vec<GogSecureUrl>>>,
    chunk: &GogChunk,
    dest_file: &Path,
) -> Result<()> {
    let chunk_hash = chunk.effective_hash();
    let mut last_err: Option<CoreError> = None;

    for attempt in 0..3 {
        let snapshot = {
            let guard = mirrors.lock().await;
            guard.clone()
        };

        let mut need_refresh = false;
        for endpoint in &snapshot {
            let url = build_chunk_url(endpoint, &chunk_hash)?;
            match http.get(&url).send().await {
                Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                    Ok(bytes) => {
                        let decoded = decode_gog_chunk(&bytes, &chunk.compressed_md5, &chunk.md5)?;
                        let tmp = dest_file.with_extension("part");
                        tokio::fs::write(&tmp, &decoded).await?;
                        tokio::fs::rename(&tmp, dest_file).await?;
                        return Ok(());
                    }
                    Err(e) => last_err = Some(CoreError::Http(e)),
                },
                Ok(resp) => {
                    let st = resp.status();
                    if st == reqwest::StatusCode::UNAUTHORIZED
                        || st == reqwest::StatusCode::FORBIDDEN
                    {
                        need_refresh = true;
                    }
                    last_err = Some(CoreError::Api(format!("GOG chunk {chunk_hash} HTTP {st}")));
                }
                Err(e) => last_err = Some(CoreError::Http(e)),
            }
        }

        if attempt < 2
            && (need_refresh || last_err.is_some())
            && let Ok(fresh) = fetch_secure_link(http, session, product_id, generation).await
        {
            let mut guard = mirrors.lock().await;
            *guard = fresh;
        }
    }

    Err(last_err.unwrap_or_else(|| {
        CoreError::Api(format!("all GOG mirrors failed for chunk {chunk_hash}"))
    }))
}

pub fn write_gog_scanner_markers(target_dir: &Path, product_id: &str, title: &str) -> Result<()> {
    let has_info = std::fs::read_dir(target_dir).ok().is_some_and(|entries| {
        entries.flatten().any(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.starts_with("goggame-") && name.ends_with(".info")
        })
    });
    if !has_info {
        std::fs::write(target_dir.join(".gog_id"), format!("{product_id}\n"))?;
    }
    if !title.trim().is_empty() {
        std::fs::write(
            target_dir.join(".gamectl_title"),
            format!("{}\n", title.trim()),
        )?;
    }
    Ok(())
}

pub async fn assemble_depots_from_cache(
    depots: &[GogDepotManifest],
    cache_dir: &Path,
    target_dir: &Path,
) -> Result<()> {
    for depot in depots {
        for dir_rel in &depot.directories {
            let clean = sanitize_relative_path(dir_rel)?;
            tokio::fs::create_dir_all(target_dir.join(clean)).await?;
        }

        for file in &depot.files {
            let clean = sanitize_relative_path(&file.path)?;
            let dest = target_dir.join(&clean);
            if let Some(parent) = dest.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            let tmp_dest = dest.with_extension("gamectl_tmp");
            let mut fh = tokio::fs::File::create(&tmp_dest).await?;
            for chunk in &file.chunks {
                let key = chunk.effective_hash();
                if key.is_empty() {
                    continue;
                }
                let chunk_path = cache_dir.join(format!("{key}.bin"));
                let raw_chunk = tokio::fs::read(&chunk_path).await?;
                if !chunk.md5.trim().is_empty() {
                    let actual = md5_hex(&raw_chunk);
                    if !actual.eq_ignore_ascii_case(chunk.md5.trim()) {
                        let _ = tokio::fs::remove_file(&tmp_dest).await;
                        return Err(CoreError::Integrity(format!(
                            "cached GOG chunk {key} MD5 mismatch during assembly of {}",
                            file.path
                        )));
                    }
                }
                fh.write_all(&raw_chunk).await?;
            }
            fh.flush().await?;
            drop(fh);
            tokio::fs::rename(&tmp_dest, &dest).await?;

            #[cfg(unix)]
            if file.executable || dest.extension().and_then(|e| e.to_str()) == Some("sh") {
                use std::os::unix::fs::PermissionsExt as _;
                let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755));
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn download_and_install_v2(
    http: &Client,
    session: &GogSession,
    product_id: &str,
    generation: u32,
    initial_mirrors: Vec<GogSecureUrl>,
    depots: &[GogDepotManifest],
    target_dir: &Path,
    title: &str,
    version: &str,
    platform: &str,
) -> Result<()> {
    std::fs::create_dir_all(target_dir)?;
    let cache_dir = target_dir.join(".gamectl_gog_chunks");
    std::fs::create_dir_all(&cache_dir)?;

    let mut needed: HashMap<String, GogChunk> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for depot in depots {
        for file in &depot.files {
            for chunk in &file.chunks {
                let key = chunk.effective_hash();
                if key.is_empty() {
                    continue;
                }
                if seen.insert(key.clone()) {
                    needed.insert(key.clone(), chunk.clone());
                    order.push(key);
                }
            }
        }
    }

    let sem = Arc::new(Semaphore::new(8));
    let mirrors = Arc::new(Mutex::new(initial_mirrors));
    let mut futs = FuturesUnordered::new();

    for key in order {
        let Some(chunk) = needed.remove(&key) else {
            continue;
        };
        let chunk_file = cache_dir.join(format!("{key}.bin"));
        if chunk_file.is_file() {
            continue;
        }
        let sem_c = Arc::clone(&sem);
        let http_c = http.clone();
        let sess_c = session.clone();
        let pid_c = product_id.to_string();
        let mirrors_c = Arc::clone(&mirrors);
        futs.push(tokio::spawn(async move {
            let _permit = sem_c
                .acquire_owned()
                .await
                .map_err(|_| CoreError::Api("GOG chunk semaphore closed".to_string()))?;
            download_single_chunk(
                &http_c,
                &sess_c,
                &pid_c,
                generation,
                &mirrors_c,
                &chunk,
                &chunk_file,
            )
            .await
        }));
    }

    while let Some(res) = futs.next().await {
        match res {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(e),
            Err(e) => return Err(CoreError::Api(format!("GOG chunk task join error: {e}"))),
        }
    }

    assemble_depots_from_cache(depots, &cache_dir, target_dir).await?;
    let _ = std::fs::remove_dir_all(&cache_dir);
    write_gog_scanner_markers(target_dir, product_id, title)?;

    let install_size: u64 = depots.iter().map(GogDepotManifest::total_disk_size).sum();
    let entry = GogInstalledEntry {
        product_id: product_id.to_string(),
        title: title.to_string(),
        install_path: target_dir.to_string_lossy().into_owned(),
        version: version.to_string(),
        install_size,
        platform: platform.to_string(),
    };
    record_gog_installed_entry(&entry)?;
    Ok(())
}

pub async fn download_installer_file(
    http: &Client,
    session: &GogSession,
    target_url: &str,
    dest_path: &Path,
) -> Result<u64> {
    if let Some(parent) = dest_path.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent).await?;
    }

    let tmp_path = dest_path.with_extension("gamectl_tmp");
    let mut req = http.get(target_url);
    if target_url.contains("gog.com/") && !session.access_token.trim().is_empty() {
        req = req.bearer_auth(&session.access_token);
    }

    let resp = req.send().await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(CoreError::Api(format!(
            "GOG installer download failed: HTTP {status}"
        )));
    }

    let mut fh = tokio::fs::File::create(&tmp_path).await?;
    let mut stream = resp.bytes_stream();
    let mut written: u64 = 0;

    while let Some(item) = stream.next().await {
        match item {
            Ok(chunk) => {
                if let Err(e) = fh.write_all(&chunk).await {
                    drop(fh);
                    let _ = tokio::fs::remove_file(&tmp_path).await;
                    return Err(CoreError::Io(e));
                }
                written = written.saturating_add(chunk.len() as u64);
            }
            Err(e) => {
                drop(fh);
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return Err(CoreError::Http(e));
            }
        }
    }

    fh.flush().await?;
    drop(fh);
    tokio::fs::rename(&tmp_path, dest_path).await?;

    #[cfg(unix)]
    if dest_path.extension().and_then(|e| e.to_str()) == Some("sh") {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(dest_path, std::fs::Permissions::from_mode(0o755));
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use flate2::Compression;
    use flate2::write::ZlibEncoder;

    use super::*;
    use crate::gog::manifest::GogDepotFile;

    fn zlib_compress(data: &[u8]) -> Vec<u8> {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data).expect("zlib write");
        enc.finish().expect("zlib finish")
    }

    #[tokio::test]
    async fn decode_and_assemble_gog_chunks_writes_markers_and_rejects_bad_md5() {
        let p1 = b"Hello ";
        let p2 = b"GOG Native ";
        let p3 = b"v2!";
        let z1 = zlib_compress(p1);
        let z2 = zlib_compress(p2);

        let c1 = GogChunk {
            compressed_md5: md5_hex(&z1).to_ascii_uppercase(),
            md5: md5_hex(p1),
            compressed_size: z1.len() as u64,
            size: p1.len() as u64,
        };
        let c2 = GogChunk {
            compressed_md5: md5_hex(&z2),
            md5: md5_hex(p2),
            compressed_size: z2.len() as u64,
            size: p2.len() as u64,
        };
        // Uncompressed chunk carrying only md5
        let c3 = GogChunk {
            compressed_md5: String::new(),
            md5: md5_hex(p3).to_ascii_uppercase(),
            compressed_size: p3.len() as u64,
            size: p3.len() as u64,
        };

        let d1 = decode_gog_chunk(&z1, &c1.compressed_md5, &c1.md5).expect("decode c1");
        let d2 = decode_gog_chunk(&z2, &c2.compressed_md5, &c2.md5).expect("decode c2");
        let d3 = decode_gog_chunk(p3, &c3.compressed_md5, &c3.md5).expect("decode c3 raw");
        assert!(decode_gog_chunk(b"tampered", &c1.compressed_md5, &c1.md5).is_err());

        let tmp = tempfile::tempdir().expect("tempdir");
        let cache = tmp.path().join("cache");
        let target = tmp.path().join("game");
        std::fs::create_dir_all(&cache).expect("mkdir cache");
        std::fs::create_dir_all(&target).expect("mkdir target");
        std::fs::write(cache.join(format!("{}.bin", c1.effective_hash())), &d1).expect("write d1");
        std::fs::write(cache.join(format!("{}.bin", c2.effective_hash())), &d2).expect("write d2");
        std::fs::write(cache.join(format!("{}.bin", c3.effective_hash())), &d3).expect("write d3");

        let manifest = GogDepotManifest {
            directories: vec!["bin".to_string()],
            files: vec![GogDepotFile {
                path: "bin/start.sh".to_string(),
                chunks: vec![c1, c2, c3],
                executable: true,
            }],
        };
        assemble_depots_from_cache(&[manifest], &cache, &target)
            .await
            .expect("assemble");
        write_gog_scanner_markers(&target, "1207658924", "Witcher Test").expect("markers");

        let out = std::fs::read(target.join("bin/start.sh")).expect("read assembled");
        assert_eq!(out, b"Hello GOG Native v2!");
        assert_eq!(
            std::fs::read_to_string(target.join(".gog_id"))
                .expect(".gog_id")
                .trim(),
            "1207658924"
        );
        assert_eq!(
            std::fs::read_to_string(target.join(".gamectl_title"))
                .expect(".gamectl_title")
                .trim(),
            "Witcher Test"
        );
    }
}
