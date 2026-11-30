use std::collections::{HashMap, HashSet};

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{CoreError, Result};
use crate::gog::auth::GogSession;

const EMBED_GOG_HOST: &str = "https://embed.gog.com";
const API_GOG_HOST: &str = "https://api.gog.com";
const CONTENT_SYSTEM_HOST: &str = "https://content-system.gog.com";
pub const GOG_CDN_META_BASE: &str = "https://gog-cdn-fastly.gog.com/content-system/v2/meta";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GogWorksOn {
    #[serde(rename = "Windows", default)]
    pub windows: bool,
    #[serde(rename = "Linux", default)]
    pub linux: bool,
    #[serde(rename = "Mac", default)]
    pub mac: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GogCatalogItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub platforms: String,
    #[serde(rename = "worksOn")]
    pub works_on: GogWorksOn,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GogBuildEntry {
    #[serde(default)]
    pub build_id: String,
    #[serde(default)]
    pub product_id: String,
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub version_name: String,
    #[serde(default)]
    pub generation: u32,
    #[serde(default)]
    pub link: String,
    #[serde(default)]
    pub date_published: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GogSecureUrl {
    pub url_format: String,
    #[serde(default)]
    pub parameters: HashMap<String, Value>,
}

#[derive(Debug, Clone)]
pub struct GogInstallerTarget {
    pub url: String,
    pub filename: String,
    pub size: u64,
    pub os: String,
    pub language: String,
}

fn value_id_to_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn parse_works_on(v: Option<&Value>) -> GogWorksOn {
    let Some(obj) = v.and_then(Value::as_object) else {
        return GogWorksOn {
            windows: true,
            linux: false,
            mac: false,
        };
    };
    let get_bool = |k1: &str, k2: &str| {
        obj.get(k1)
            .or_else(|| obj.get(k2))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    GogWorksOn {
        windows: get_bool("Windows", "windows"),
        linux: get_bool("Linux", "linux"),
        mac: get_bool("Mac", "mac"),
    }
}

fn format_platforms(w: &GogWorksOn) -> String {
    let mut parts = Vec::new();
    if w.linux {
        parts.push("linux");
    }
    if w.windows {
        parts.push("windows");
    }
    if w.mac {
        parts.push("mac");
    }
    if parts.is_empty() {
        "unknown".to_string()
    } else {
        parts.join(",")
    }
}

pub fn parse_filtered_products_page(bytes: &[u8]) -> Result<(Vec<GogCatalogItem>, u32)> {
    let root: Value = serde_json::from_slice(bytes)?;
    let total_pages = root.get("totalPages").and_then(Value::as_u64).unwrap_or(1) as u32;
    let products = root
        .get("products")
        .and_then(Value::as_array)
        .ok_or_else(|| CoreError::Api("GOG catalog response missing 'products'".to_string()))?;

    let mut items = Vec::with_capacity(products.len());
    for prod in products {
        let id = value_id_to_string(prod.get("id"));
        if id.is_empty() {
            continue;
        }
        let title = prod
            .get("title")
            .or_else(|| prod.get("name"))
            .and_then(Value::as_str)
            .unwrap_or(&id)
            .trim()
            .to_string();
        let slug = prod
            .get("slug")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let works_on = parse_works_on(prod.get("worksOn"));
        let platforms = format_platforms(&works_on);
        items.push(GogCatalogItem {
            id,
            title,
            slug,
            platforms,
            works_on,
        });
    }
    Ok((items, total_pages.max(1)))
}

pub async fn fetch_owned_game_ids(http: &Client, session: &GogSession) -> Result<Vec<String>> {
    let url = format!("{EMBED_GOG_HOST}/user/data/games");
    let resp = http
        .get(&url)
        .bearer_auth(&session.access_token)
        .send()
        .await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(CoreError::Api(format!(
            "GOG owned game IDs query failed: HTTP {status}"
        )));
    }
    let root: Value = serde_json::from_slice(&resp.bytes().await?)?;
    let owned = root
        .get("owned")
        .and_then(Value::as_array)
        .ok_or_else(|| CoreError::Api("GOG user/data/games missing 'owned' array".to_string()))?;

    let ids: Vec<String> = owned
        .iter()
        .map(|v| value_id_to_string(Some(v)))
        .filter(|s| !s.is_empty())
        .collect();
    Ok(ids)
}

pub async fn fetch_owned_catalog(
    http: &Client,
    session: &GogSession,
) -> Result<Vec<GogCatalogItem>> {
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    let mut page: u32 = 1;

    loop {
        let url = format!("{EMBED_GOG_HOST}/account/getFilteredProducts?mediaType=1&page={page}");
        let resp = http
            .get(&url)
            .bearer_auth(&session.access_token)
            .send()
            .await?;
        let status = resp.status();
        if status.is_success() {
            let bytes = resp.bytes().await?;
            let (page_items, total_pages) = parse_filtered_products_page(&bytes)?;
            for item in page_items {
                if seen.insert(item.id.clone()) {
                    rows.push(item);
                }
            }
            if page >= total_pages {
                break;
            }
            page += 1;
        } else if page == 1 {
            break;
        } else {
            return Err(CoreError::Api(format!(
                "GOG library page {page} query failed: HTTP {status}"
            )));
        }
    }

    if rows.is_empty() {
        let ids = fetch_owned_game_ids(http, session).await?;
        for batch in ids.chunks(50) {
            let joined = batch.join(",");
            let url = format!("{API_GOG_HOST}/products?ids={joined}");
            let resp = http
                .get(&url)
                .bearer_auth(&session.access_token)
                .send()
                .await?;
            if !resp.status().is_success() {
                continue;
            }
            let arr: Vec<Value> = serde_json::from_slice(&resp.bytes().await?)?;
            for prod in arr {
                let id = value_id_to_string(prod.get("id"));
                if id.is_empty() || !seen.insert(id.clone()) {
                    continue;
                }
                let title = prod
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or(&id)
                    .trim()
                    .to_string();
                let slug = prod
                    .get("slug")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let works_on = parse_works_on(prod.get("content_system_compatibility"));
                let platforms = format_platforms(&works_on);
                rows.push(GogCatalogItem {
                    id,
                    title,
                    slug,
                    platforms,
                    works_on,
                });
            }
        }
    }

    rows.sort_by_key(|a| a.title.to_lowercase());
    Ok(rows)
}

pub fn normalize_gog_os(platform: &str) -> Result<&'static str> {
    match platform.trim().to_ascii_lowercase().as_str() {
        "" | "win" | "windows" | "win64" => Ok("windows"),
        "mac" | "macos" | "osx" | "darwin" => Ok("osx"),
        "linux" => Ok("linux"),
        other => Err(CoreError::InvalidInput(format!(
            "unsupported GOG platform '{other}' (expected windows, linux, or osx)"
        ))),
    }
}

pub async fn fetch_product_builds(
    http: &Client,
    session: &GogSession,
    product_id: &str,
    os: &str,
) -> Result<Vec<GogBuildEntry>> {
    let norm_os = normalize_gog_os(os)?;
    if norm_os == "linux" {
        return Err(CoreError::Api(
            "GOG Galaxy v2 builds endpoint only serves windows/osx; use linux installer flow"
                .to_string(),
        ));
    }
    let url =
        format!("{CONTENT_SYSTEM_HOST}/products/{product_id}/os/{norm_os}/builds?generation=2");
    let resp = http
        .get(&url)
        .bearer_auth(&session.access_token)
        .send()
        .await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(CoreError::Api(format!(
            "GOG builds query failed for {product_id} ({norm_os}): HTTP {status}"
        )));
    }
    let root: Value = serde_json::from_slice(&resp.bytes().await?)?;
    let items = root
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| CoreError::Api("GOG builds response missing 'items'".to_string()))?;

    let mut builds = Vec::new();
    for item in items {
        let link = value_id_to_string(item.get("link"));
        if link.is_empty() {
            continue;
        }
        let generation = item.get("generation").and_then(Value::as_u64).unwrap_or(2) as u32;
        if generation != 2 {
            continue;
        }
        builds.push(GogBuildEntry {
            build_id: value_id_to_string(item.get("build_id")),
            product_id: value_id_to_string(item.get("product_id")),
            os: value_id_to_string(item.get("os")),
            version_name: value_id_to_string(item.get("version_name")),
            generation,
            link,
            date_published: value_id_to_string(item.get("date_published")),
        });
    }
    if builds.is_empty() {
        return Err(CoreError::Api(format!(
            "no GOG Galaxy v2 builds found for product {product_id} ({norm_os})"
        )));
    }
    Ok(builds)
}

pub async fn fetch_secure_link(
    http: &Client,
    session: &GogSession,
    product_id: &str,
    generation: u32,
) -> Result<Vec<GogSecureUrl>> {
    let url = format!(
        "{CONTENT_SYSTEM_HOST}/products/{product_id}/secure_link?_version=2&generation={generation}&path=/"
    );
    let resp = http
        .get(&url)
        .bearer_auth(&session.access_token)
        .send()
        .await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(CoreError::Api(format!(
            "GOG secure_link request failed for {product_id}: HTTP {status}"
        )));
    }
    let root: Value = serde_json::from_slice(&resp.bytes().await?)?;
    let urls_val = root
        .get("urls")
        .cloned()
        .ok_or_else(|| CoreError::Api("GOG secure_link missing 'urls' array".to_string()))?;
    let parsed: Vec<GogSecureUrl> = serde_json::from_value(urls_val)?;
    if parsed.is_empty() {
        return Err(CoreError::Api(format!(
            "GOG secure_link returned empty mirror list for {product_id}"
        )));
    }
    Ok(parsed)
}

pub fn format_galaxy_hash_path(hash_hex: &str) -> Result<String> {
    let clean = hash_hex.trim().to_ascii_lowercase();
    if clean.len() < 4 || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(CoreError::InvalidInput(format!(
            "invalid GOG chunk/manifest hash '{hash_hex}'"
        )));
    }
    Ok(format!("{}/{}/{}", &clean[0..2], &clean[2..4], clean))
}

pub fn meta_manifest_cdn_url(manifest_hash: &str) -> Result<String> {
    let suffix = format_galaxy_hash_path(manifest_hash)?;
    Ok(format!("{GOG_CDN_META_BASE}/{suffix}"))
}

pub fn build_chunk_url(endpoint: &GogSecureUrl, compressed_md5: &str) -> Result<String> {
    let suffix = format_galaxy_hash_path(compressed_md5)?;
    let mut url = endpoint.url_format.clone();
    let has_path_placeholder = url.contains("{path}");

    for (k, v) in &endpoint.parameters {
        let mut val_str = match v {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            _ => continue,
        };
        if k == "path" {
            let trimmed = val_str.trim_end_matches('/');
            val_str = if trimmed.is_empty() {
                format!("/{suffix}")
            } else {
                format!("{trimmed}/{suffix}")
            };
        }
        let token = format!("{{{k}}}");
        url = url.replace(&token, &val_str);
    }

    if url.contains("{path}") {
        url = url.replace("{path}", &format!("/{suffix}"));
    }

    if has_path_placeholder {
        if let Some(scheme_pos) = url.find("://") {
            let (scheme, rest) = url.split_at(scheme_pos + 3);
            let fixed_rest = rest.replace("//", "/");
            url = format!("{scheme}{fixed_rest}");
        }
    } else if let Some((base, query)) = url.split_once('?') {
        url = format!("{}/{suffix}?{query}", base.trim_end_matches('/'));
    } else {
        url = format!("{}/{suffix}", url.trim_end_matches('/'));
    }

    Ok(url)
}

async fn resolve_gog_downlink(session: &GogSession, downlink: &str) -> Result<String> {
    let no_redirect_client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(15))
        .build()?;
    let resp = no_redirect_client
        .get(downlink)
        .bearer_auth(&session.access_token)
        .send()
        .await?;
    let status = resp.status();
    if status.is_redirection()
        && let Some(loc) = resp.headers().get(reqwest::header::LOCATION)
        && let Ok(loc_str) = loc.to_str()
    {
        return Ok(loc_str.to_string());
    }
    if !status.is_success() {
        return Err(CoreError::Api(format!(
            "GOG installer downlink resolution failed: HTTP {status}"
        )));
    }
    let root: Value = serde_json::from_slice(&resp.bytes().await?)?;
    root.get("downlink")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| CoreError::Api("GOG downlink response missing 'downlink' URL".to_string()))
}

pub async fn fetch_installer_target(
    http: &Client,
    session: &GogSession,
    product_id: &str,
    os: &str,
    language: &str,
) -> Result<(String, GogInstallerTarget)> {
    let norm_os = normalize_gog_os(os)?;
    let url = format!("{API_GOG_HOST}/products/{product_id}?expand=downloads");
    let resp = http
        .get(&url)
        .bearer_auth(&session.access_token)
        .send()
        .await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(CoreError::Api(format!(
            "GOG product downloads query failed for {product_id}: HTTP {status}"
        )));
    }
    let root: Value = serde_json::from_slice(&resp.bytes().await?)?;
    let title = root
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or(product_id)
        .trim()
        .to_string();

    let installers = root
        .get("downloads")
        .and_then(|d| d.get("installers"))
        .and_then(Value::as_array)
        .ok_or_else(|| {
            CoreError::Api(format!(
                "GOG product {product_id} has no offline 'installers' metadata"
            ))
        })?;

    let req_lang = language
        .trim()
        .split(['-', '_'])
        .next()
        .unwrap_or("en")
        .to_ascii_lowercase();

    let mut os_matches: Vec<&Value> = installers
        .iter()
        .filter(|inst| {
            inst.get("os")
                .and_then(Value::as_str)
                .is_some_and(|s| s.eq_ignore_ascii_case(norm_os))
        })
        .collect();

    if os_matches.is_empty() {
        return Err(CoreError::Api(format!(
            "no GOG '{norm_os}' offline installer found for product {product_id}"
        )));
    }

    os_matches.sort_by_key(|inst| {
        let lang = inst
            .get("language")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        if lang == req_lang || lang == "en" || lang == "english" {
            0usize
        } else {
            1usize
        }
    });

    let chosen = os_matches[0];
    let inst_lang = chosen
        .get("language")
        .and_then(Value::as_str)
        .unwrap_or("en")
        .to_string();
    let files = chosen
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| CoreError::Api("GOG installer entry missing 'files'".to_string()))?;
    let first_file = files
        .first()
        .ok_or_else(|| CoreError::Api("GOG installer files list is empty".to_string()))?;
    let downlink = first_file
        .get("downlink")
        .and_then(Value::as_str)
        .ok_or_else(|| CoreError::Api("GOG installer file missing 'downlink'".to_string()))?;
    let size = first_file.get("size").and_then(Value::as_u64).unwrap_or(0);

    let resolved_url = resolve_gog_downlink(session, downlink).await?;
    let filename = resolved_url
        .split('?')
        .next()
        .unwrap_or(&resolved_url)
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| {
            if norm_os == "linux" {
                format!("gog_{product_id}.sh")
            } else {
                format!("setup_gog_{product_id}.exe")
            }
        });

    Ok((
        title,
        GogInstallerTarget {
            url: resolved_url,
            filename,
            size,
            os: norm_os.to_string(),
            language: inst_lang,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_chunk_url_handles_path_template_and_direct_mirror() {
        let mut params = HashMap::new();
        params.insert(
            "path".to_string(),
            Value::String("/content-system/v2/store/1207658924/1".to_string()),
        );
        params.insert("token".to_string(), Value::String("TOK123".to_string()));
        let endpoint = GogSecureUrl {
            url_format: "https://gog-cdn-fastly.gog.com/{path}?token={token}".to_string(),
            parameters: params,
        };
        let built = build_chunk_url(&endpoint, "abcdef0123456789").expect("templated chunk url");
        assert_eq!(
            built,
            "https://gog-cdn-fastly.gog.com/content-system/v2/store/1207658924/1/ab/cd/abcdef0123456789?token=TOK123"
        );

        let direct = GogSecureUrl {
            url_format: "https://cdn.example.com/root?expires=99".to_string(),
            parameters: HashMap::new(),
        };
        assert_eq!(
            build_chunk_url(&direct, "0011223344").expect("direct url"),
            "https://cdn.example.com/root/00/11/0011223344?expires=99"
        );

        let fallback_path = GogSecureUrl {
            url_format: "https://cdn.gog.com/{path}?token={token}".to_string(),
            parameters: HashMap::from([("token".to_string(), Value::String("TK".to_string()))]),
        };
        assert_eq!(
            build_chunk_url(&fallback_path, "deadbeef00").expect("fallback {path}"),
            "https://cdn.gog.com/de/ad/deadbeef00?token=TK"
        );

        assert!(build_chunk_url(&endpoint, "../bad").is_err());
        assert!(build_chunk_url(&endpoint, "abc").is_err());
    }

    #[test]
    fn parse_filtered_products_page_extracts_catalog_and_platforms() {
        let body = br#"{
            "totalPages": 2,
            "products": [
                {"id": 1207658924, "title": "The Witcher 3", "slug": "the_witcher_3", "worksOn": {"Windows": true, "Linux": false, "Mac": false}},
                {"id": "142050", "title": "FTL", "slug": "ftl", "worksOn": {"Windows": true, "Linux": true, "Mac": true}}
            ]
        }"#;
        let (items, total) = parse_filtered_products_page(body).expect("catalog page");
        assert_eq!(total, 2);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "1207658924");
        assert_eq!(items[0].platforms, "windows");
        assert_eq!(items[1].platforms, "linux,windows,mac");
    }
}
