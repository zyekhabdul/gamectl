use std::collections::HashMap;
use std::io::Read as _;

use flate2::read::{GzDecoder, ZlibDecoder};
use serde::Deserialize;
use serde_json::Value;

use crate::download::sanitize_relative_path;
use crate::error::{CoreError, Result};

#[derive(Debug, Clone)]
pub struct GogDepotRef {
    pub product_id: String,
    pub manifest_hash: String,
    pub languages: Vec<String>,
    pub size: u64,
    pub compressed_size: u64,
}

#[derive(Debug, Clone)]
pub struct GogBuildMeta {
    pub base_product_id: String,
    pub install_directory: String,
    pub depots: Vec<GogDepotRef>,
    pub product_names: HashMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GogChunk {
    #[serde(rename = "compressedMd5", default)]
    pub compressed_md5: String,
    #[serde(default)]
    pub md5: String,
    #[serde(rename = "compressedSize", default)]
    pub compressed_size: u64,
    #[serde(default)]
    pub size: u64,
}

impl GogChunk {
    /// Returns the normalized lowercase CDN/cache hash (`compressedMd5` if set, else `md5`).
    pub fn effective_hash(&self) -> String {
        let primary = self.compressed_md5.trim();
        if !primary.is_empty() {
            primary.to_ascii_lowercase()
        } else {
            self.md5.trim().to_ascii_lowercase()
        }
    }
}

#[derive(Debug, Clone)]
pub struct GogDepotFile {
    pub path: String,
    pub chunks: Vec<GogChunk>,
    pub executable: bool,
}

impl GogDepotFile {
    pub fn download_size(&self) -> u64 {
        self.chunks.iter().map(|c| c.compressed_size).sum()
    }

    pub fn disk_size(&self) -> u64 {
        self.chunks.iter().map(|c| c.size).sum()
    }
}

#[derive(Debug, Clone, Default)]
pub struct GogDepotManifest {
    pub directories: Vec<String>,
    pub files: Vec<GogDepotFile>,
}

impl GogDepotManifest {
    pub fn total_download_size(&self) -> u64 {
        self.files.iter().map(GogDepotFile::download_size).sum()
    }

    pub fn total_disk_size(&self) -> u64 {
        self.files.iter().map(GogDepotFile::disk_size).sum()
    }
}

fn value_to_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

pub fn decompress_zlib_or_raw(bytes: &[u8]) -> Result<Vec<u8>> {
    let trimmed = bytes.iter().position(|b| !b.is_ascii_whitespace());
    if let Some(idx) = trimmed
        && matches!(bytes[idx], b'{' | b'[')
    {
        return Ok(bytes.to_vec());
    }

    let mut zlib_out = Vec::new();
    if ZlibDecoder::new(bytes).read_to_end(&mut zlib_out).is_ok() && !zlib_out.is_empty() {
        return Ok(zlib_out);
    }

    let mut gz_out = Vec::new();
    if GzDecoder::new(bytes).read_to_end(&mut gz_out).is_ok() && !gz_out.is_empty() {
        return Ok(gz_out);
    }

    Err(CoreError::Manifest(
        "GOG v2 manifest payload is neither plain JSON nor valid zlib/gzip stream".to_string(),
    ))
}

fn depot_matches_language(languages: &[String], requested: &str) -> bool {
    if languages.is_empty() {
        return true;
    }
    let req_lower = requested.trim().to_ascii_lowercase();
    let req_prefix = req_lower.split(['-', '_']).next().unwrap_or("en");

    languages.iter().any(|lang| {
        let l = lang.trim().to_ascii_lowercase();
        if l.is_empty() || l == "*" || l == req_lower {
            return true;
        }
        let l_prefix = l.split(['-', '_']).next().unwrap_or("");
        l_prefix == req_prefix || (req_prefix == "en" && l == "english")
    })
}

pub fn parse_v2_build_meta(bytes: &[u8], language: &str) -> Result<GogBuildMeta> {
    let raw = decompress_zlib_or_raw(bytes)?;
    let root: Value = serde_json::from_slice(&raw)?;

    let base_product_id = value_to_string(root.get("baseProductId"));
    let install_directory = value_to_string(root.get("installDirectory"));

    let mut product_names = HashMap::new();
    if let Some(products) = root.get("products").and_then(Value::as_array) {
        for p in products {
            let pid = value_to_string(p.get("productId"));
            let name = value_to_string(p.get("name"));
            if !pid.is_empty() && !name.is_empty() {
                product_names.insert(pid, name);
            }
        }
    }

    let raw_depots = root
        .get("depots")
        .and_then(Value::as_array)
        .ok_or_else(|| CoreError::Manifest("GOG build meta missing 'depots' array".to_string()))?;

    let mut all_depots = Vec::with_capacity(raw_depots.len());
    for item in raw_depots {
        let manifest_hash = value_to_string(item.get("manifest"));
        if manifest_hash.is_empty() {
            continue;
        }
        let product_id = value_to_string(item.get("productId"));
        let languages: Vec<String> = item
            .get("languages")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(ToOwned::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let size = item.get("size").and_then(Value::as_u64).unwrap_or(0);
        let compressed_size = item
            .get("compressedSize")
            .and_then(Value::as_u64)
            .unwrap_or(0);

        all_depots.push(GogDepotRef {
            product_id,
            manifest_hash,
            languages,
            size,
            compressed_size,
        });
    }

    if all_depots.is_empty() {
        return Err(CoreError::Manifest(
            "GOG build meta contains no valid depots".to_string(),
        ));
    }

    let req_lang = if language.trim().is_empty() {
        "en-US"
    } else {
        language.trim()
    };
    let filtered: Vec<GogDepotRef> = all_depots
        .iter()
        .filter(|d| depot_matches_language(&d.languages, req_lang))
        .cloned()
        .collect();
    let depots = if filtered.is_empty() {
        all_depots
    } else {
        filtered
    };

    Ok(GogBuildMeta {
        base_product_id,
        install_directory,
        depots,
        product_names,
    })
}

pub fn parse_v2_depot_manifest(bytes: &[u8]) -> Result<GogDepotManifest> {
    let raw = decompress_zlib_or_raw(bytes)?;
    let root: Value = serde_json::from_slice(&raw)?;

    let items = root
        .get("depot")
        .and_then(|d| d.get("items"))
        .or_else(|| root.get("items"))
        .and_then(Value::as_array)
        .ok_or_else(|| {
            CoreError::Manifest("GOG depot manifest missing 'depot.items' array".to_string())
        })?;

    let mut out = GogDepotManifest::default();
    for item in items {
        let kind = item
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("DepotFile");
        let path_raw = item
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if path_raw.is_empty() {
            continue;
        }
        let clean = sanitize_relative_path(path_raw)?;
        let normalized_path = clean.to_string_lossy().replace('\\', "/");

        if kind == "DepotDirectory" {
            out.directories.push(normalized_path);
            continue;
        }

        let chunks: Vec<GogChunk> = item
            .get("chunks")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|c| serde_json::from_value::<GogChunk>(c.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();

        let executable = item
            .get("flags")
            .and_then(Value::as_array)
            .is_some_and(|flags| {
                flags.iter().any(|f| {
                    f.as_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case("executable"))
                })
            });

        out.files.push(GogDepotFile {
            path: normalized_path,
            chunks,
            executable,
        });
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use flate2::Compression;
    use flate2::write::ZlibEncoder;

    use super::*;

    fn zlib_compress(data: &[u8]) -> Vec<u8> {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(data).expect("zlib write");
        enc.finish().expect("zlib finish")
    }

    #[test]
    fn parse_zlib_build_meta_and_filter_language() {
        let json = serde_json::json!({
            "baseProductId": 1207658924,
            "installDirectory": "Witcher 3",
            "products": [
                {"productId": 1207658924, "name": "The Witcher 3"}
            ],
            "depots": [
                {
                    "productId": "1207658924",
                    "manifest": "aaa111",
                    "languages": ["*"],
                    "size": 1000,
                    "compressedSize": 400
                },
                {
                    "productId": "1207658924",
                    "manifest": "bbb222",
                    "languages": ["en-US"],
                    "size": 200,
                    "compressedSize": 100
                },
                {
                    "productId": "1207658924",
                    "manifest": "ccc333",
                    "languages": ["fr-FR"],
                    "size": 200,
                    "compressedSize": 100
                }
            ]
        });
        let compressed = zlib_compress(&serde_json::to_vec(&json).expect("json"));
        let meta = parse_v2_build_meta(&compressed, "en-US").expect("build meta");
        assert_eq!(meta.base_product_id, "1207658924");
        assert_eq!(meta.install_directory, "Witcher 3");
        assert_eq!(meta.depots.len(), 2);
        assert_eq!(meta.depots[0].manifest_hash, "aaa111");
        assert_eq!(meta.depots[1].manifest_hash, "bbb222");
        assert_eq!(
            meta.product_names.get("1207658924").map(String::as_str),
            Some("The Witcher 3")
        );
    }

    #[test]
    fn parse_zlib_depot_manifest_extracts_files_and_rejects_traversal() {
        let valid = serde_json::json!({
            "depot": {
                "items": [
                    {"type": "DepotDirectory", "path": "bin\\x64"},
                    {
                        "type": "DepotFile",
                        "path": "bin\\x64\\Game.exe",
                        "flags": ["executable"],
                        "chunks": [{
                            "compressedMd5": "d41d8cd98f00b204e9800998ecf8427e",
                            "md5": "0cc175b9c0f1b6a831c399e269772661",
                            "compressedSize": 12,
                            "size": 1
                        }]
                    }
                ]
            }
        });
        let z_valid = zlib_compress(&serde_json::to_vec(&valid).expect("valid json"));
        let parsed = parse_v2_depot_manifest(&z_valid).expect("depot manifest");
        assert_eq!(parsed.directories, vec!["bin/x64".to_string()]);
        assert_eq!(parsed.files.len(), 1);
        assert_eq!(parsed.files[0].path, "bin/x64/Game.exe");
        assert!(parsed.files[0].executable);
        assert_eq!(parsed.total_download_size(), 12);
        assert_eq!(parsed.total_disk_size(), 1);

        let evil_rel = serde_json::json!({
            "depot": {
                "items": [
                    {"type": "DepotFile", "path": "..\\..\\evil.exe", "chunks": []}
                ]
            }
        });
        assert!(parse_v2_depot_manifest(&serde_json::to_vec(&evil_rel).expect("evil")).is_err());

        let evil_abs = serde_json::json!({
            "depot": {
                "items": [
                    {"type": "DepotFile", "path": "/etc/passwd", "chunks": []}
                ]
            }
        });
        assert!(parse_v2_depot_manifest(&serde_json::to_vec(&evil_abs).expect("abs")).is_err());
    }
}
