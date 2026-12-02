use std::collections::{HashMap, HashSet};
use std::time::Duration;

use futures::stream::{self, StreamExt as _};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::auth::EpicSession;
use crate::error::{CoreError, Result};

const LAUNCHER_HOST: &str = "https://launcher-public-service-prod06.ol.epicgames.com";
const LIBRARY_HOST: &str = "https://library-service.live.use1a.on.epicgames.com";
const CATALOG_HOST: &str = "https://catalog-public-service-prod06.ol.epicgames.com";
const ENTITLEMENT_HOST: &str = "https://entitlement-public-service-prod08.ol.epicgames.com";

#[derive(Debug, Clone, Deserialize)]
pub struct LibraryItem {
    pub namespace: String,
    #[serde(rename = "catalogItemId")]
    pub catalog_item_id: String,
    #[serde(rename = "appName")]
    pub app_name: Option<String>,
    #[serde(rename = "sandboxName", default)]
    pub sandbox_name: String,
    #[serde(rename = "recordType", default)]
    pub record_type: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EntitlementRecord {
    pub namespace: String,
    #[serde(rename = "catalogItemId")]
    pub catalog_item_id: String,
}

#[derive(Debug, Clone, Deserialize)]
struct LibraryResponse {
    records: Vec<LibraryItem>,
    #[serde(rename = "responseMetadata")]
    response_metadata: Option<LibraryMetadata>,
}

#[derive(Debug, Clone, Deserialize)]
struct LibraryMetadata {
    #[serde(rename = "nextCursor")]
    next_cursor: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AssetEntry {
    #[serde(rename = "appName")]
    pub app_name: String,
    pub namespace: String,
    #[serde(rename = "catalogItemId")]
    pub catalog_item_id: String,
    #[serde(rename = "buildVersion", default)]
    pub build_version: String,
    #[serde(default)]
    pub metadata: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogSummaryRow {
    pub app_name: String,
    pub app_title: String,
    pub namespace: String,
    pub catalog_item_id: String,
    pub build_version: String,
    pub asset_infos: HashMap<String, Value>,
}

#[derive(Debug, Clone)]
pub struct ManifestTarget {
    pub manifest_url: String,
    pub base_urls: Vec<String>,
    pub cloud_dir: String,
    pub app_name: String,
    pub namespace: String,
    pub catalog_item_id: String,
    pub build_version: String,
}

pub async fn fetch_library_items(http: &Client, session: &EpicSession) -> Result<Vec<LibraryItem>> {
    let mut items = Vec::new();
    let mut cursor: Option<String> = None;

    loop {
        let mut url = format!("{LIBRARY_HOST}/library/api/public/items?includeMetadata=true");
        if let Some(ref c) = cursor {
            url.push_str("&cursor=");
            url.push_str(c);
        }
        let resp = http
            .get(&url)
            .bearer_auth(&session.access_token)
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(CoreError::Api(format!(
                "library items query failed: HTTP {status}"
            )));
        }
        let bytes = resp.bytes().await?;
        let body: LibraryResponse = serde_json::from_slice(&bytes)?;
        items.extend(body.records);
        cursor = body.response_metadata.and_then(|m| m.next_cursor);
        if cursor.as_deref().is_none_or(str::is_empty) {
            break;
        }
    }
    Ok(items)
}

pub async fn fetch_account_entitlements(
    http: &Client,
    session: &EpicSession,
) -> Result<Vec<EntitlementRecord>> {
    if session.account_id.trim().is_empty() {
        return Err(CoreError::Auth(
            "Epic session missing account_id for entitlements check".to_string(),
        ));
    }

    const PAGE_SIZE: usize = 500;
    const MAX_PAGES: usize = 20;
    let mut all = Vec::new();
    let mut start = 0usize;

    for _ in 0..MAX_PAGES {
        let url = format!(
            "{ENTITLEMENT_HOST}/entitlement/api/account/{}/entitlements?start={start}&count={PAGE_SIZE}",
            session.account_id
        );
        let resp = http
            .get(&url)
            .bearer_auth(&session.access_token)
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(CoreError::Api(format!(
                "entitlements query failed: HTTP {status}"
            )));
        }
        let bytes = resp.bytes().await?;
        let page: Vec<EntitlementRecord> = serde_json::from_slice(&bytes)?;
        let count = page.len();
        all.extend(page);
        if count < PAGE_SIZE {
            break;
        }
        start += PAGE_SIZE;
    }
    Ok(all)
}

pub async fn fetch_platform_assets(
    http: &Client,
    session: &EpicSession,
    platform: &str,
) -> Result<Vec<AssetEntry>> {
    let url = format!("{LAUNCHER_HOST}/launcher/api/public/assets/{platform}?label=Live");
    let resp = http
        .get(&url)
        .bearer_auth(&session.access_token)
        .send()
        .await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(CoreError::Api(format!(
            "platform assets query failed ({platform}): HTTP {status}"
        )));
    }
    let bytes = resp.bytes().await?;
    Ok(serde_json::from_slice(&bytes)?)
}

pub fn parse_catalog_item_metadata(val: &Value, item_id: &str) -> Option<(String, String, usize)> {
    let item = val.get(item_id)?;
    let title = item
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let dev = item
        .get("developer")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let dlc_count = item
        .get("dlcItemList")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    Some((title, dev, dlc_count))
}

pub async fn fetch_catalog_item_title(
    http: &Client,
    session: &EpicSession,
    namespace: &str,
    item_id: &str,
) -> Option<(String, String, usize)> {
    let url = format!(
        "{CATALOG_HOST}/catalog/api/shared/namespace/{namespace}/bulk/items?id={item_id}&includeDLCDetails=true&country=US&locale=en"
    );
    let resp = http
        .get(&url)
        .bearer_auth(&session.access_token)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    let val: Value = serde_json::from_slice(&bytes).ok()?;
    parse_catalog_item_metadata(&val, item_id)
}

fn sanitize_catalog_title(raw: &str) -> String {
    raw.replace(['\t', '\r', '\n'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_placeholder_sandbox_name(name: &str) -> bool {
    let trimmed = name.trim();
    trimmed.is_empty()
        || matches!(
            trimmed.to_ascii_lowercase().as_str(),
            "live" | "production" | "release" | "stage" | "staging"
        )
}

pub fn merge_catalog_rows(
    win_assets: Vec<AssetEntry>,
    lib_items: &[LibraryItem],
) -> Vec<CatalogSummaryRow> {
    let mut lib_by_key: HashMap<(String, String), &LibraryItem> = HashMap::new();
    let mut lib_by_app: HashMap<&str, &LibraryItem> = HashMap::new();
    for item in lib_items {
        lib_by_key.insert((item.namespace.clone(), item.catalog_item_id.clone()), item);
        if let Some(ref an) = item.app_name {
            lib_by_app.insert(an.as_str(), item);
        }
    }

    let mut rows = Vec::new();
    for asset in win_assets {
        let mut title = asset.app_name.clone();
        if let Some(li) = lib_by_key
            .get(&(asset.namespace.clone(), asset.catalog_item_id.clone()))
            .or_else(|| lib_by_app.get(asset.app_name.as_str()))
            && !is_placeholder_sandbox_name(&li.sandbox_name)
        {
            let clean = sanitize_catalog_title(&li.sandbox_name);
            if !clean.is_empty() {
                title = clean;
            }
        }
        let mut asset_infos = HashMap::new();
        asset_infos.insert("Windows".to_string(), serde_json::json!({}));
        rows.push(CatalogSummaryRow {
            app_name: asset.app_name,
            app_title: title,
            namespace: asset.namespace,
            catalog_item_id: asset.catalog_item_id,
            build_version: asset.build_version,
            asset_infos,
        });
    }
    rows
}

pub fn apply_resolved_titles(
    rows: &mut [CatalogSummaryRow],
    titles: &HashMap<(String, String), String>,
) {
    for row in rows {
        if let Some(raw_title) = titles.get(&(row.namespace.clone(), row.catalog_item_id.clone())) {
            let clean = sanitize_catalog_title(raw_title);
            if !clean.is_empty() {
                row.app_title = clean;
            }
        }
    }
}

pub async fn fetch_catalog_titles_bulk(
    http: &Client,
    session: &EpicSession,
    rows: &[CatalogSummaryRow],
) -> HashMap<(String, String), String> {
    let mut seen: HashSet<(&str, &str)> = HashSet::new();
    let mut by_ns: HashMap<&str, Vec<&str>> = HashMap::new();
    for row in rows {
        if row.namespace.is_empty() || row.catalog_item_id.is_empty() {
            continue;
        }
        if seen.insert((row.namespace.as_str(), row.catalog_item_id.as_str())) {
            by_ns
                .entry(row.namespace.as_str())
                .or_default()
                .push(row.catalog_item_id.as_str());
        }
    }

    let mut batches: Vec<(String, Vec<String>)> = Vec::new();
    for (ns, ids) in by_ns {
        for chunk in ids.chunks(50) {
            batches.push((
                ns.to_string(),
                chunk.iter().map(|s| (*s).to_string()).collect(),
            ));
        }
    }

    let token = session.access_token.as_str();
    let results = stream::iter(batches)
        .map(|(ns, ids)| async move {
            let mut url = format!("{CATALOG_HOST}/catalog/api/shared/namespace/{ns}/bulk/items?");
            for id in &ids {
                url.push_str("id=");
                url.push_str(id);
                url.push('&');
            }
            url.push_str("country=US&locale=en");

            let Ok(resp) = http
                .get(&url)
                .bearer_auth(token)
                .timeout(Duration::from_secs(10))
                .send()
                .await
            else {
                return Vec::new();
            };
            if !resp.status().is_success() {
                return Vec::new();
            }
            let Ok(bytes) = resp.bytes().await else {
                return Vec::new();
            };
            let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
                return Vec::new();
            };

            let mut found = Vec::new();
            for id in ids {
                if let Some((title, _, _)) = parse_catalog_item_metadata(&val, &id) {
                    let clean = sanitize_catalog_title(&title);
                    if !clean.is_empty() {
                        found.push(((ns.clone(), id), clean));
                    }
                }
            }
            found
        })
        .buffer_unordered(8)
        .collect::<Vec<_>>()
        .await;

    let mut resolved = HashMap::new();
    for batch in results {
        for (key, title) in batch {
            resolved.insert(key, title);
        }
    }
    resolved
}

pub async fn build_catalog_list(
    http: &Client,
    session: &EpicSession,
) -> Result<Vec<CatalogSummaryRow>> {
    let (win_assets, lib_items) = tokio::try_join!(
        fetch_platform_assets(http, session, "Windows"),
        fetch_library_items(http, session)
    )?;
    let mut rows = merge_catalog_rows(win_assets, &lib_items);
    let titles = fetch_catalog_titles_bulk(http, session, &rows).await;
    apply_resolved_titles(&mut rows, &titles);
    rows.sort_by(|a, b| {
        a.app_title
            .to_ascii_lowercase()
            .cmp(&b.app_title.to_ascii_lowercase())
            .then_with(|| a.app_name.cmp(&b.app_name))
    });
    Ok(rows)
}

pub fn parse_v2_manifest_target(asset: AssetEntry, v2_json: &Value) -> Result<ManifestTarget> {
    let elements = v2_json
        .get("elements")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            CoreError::Api("missing 'elements' in Epic assets/v2 response".to_string())
        })?;
    let first = elements
        .first()
        .ok_or_else(|| CoreError::Api("empty 'elements' in Epic assets/v2 response".to_string()))?;
    let manifests = first
        .get("manifests")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            CoreError::Api("missing 'manifests' in Epic assets/v2 response".to_string())
        })?;

    let primary = manifests
        .first()
        .ok_or_else(|| CoreError::Api("no manifest URLs returned by Epic".to_string()))?;

    let mut manifest_url = primary
        .get("uri")
        .and_then(Value::as_str)
        .ok_or_else(|| CoreError::Api("manifest entry missing 'uri'".to_string()))?
        .to_string();

    if let Some(params) = primary.get("queryParams").and_then(Value::as_array) {
        let mut sep = if manifest_url.contains('?') { '&' } else { '?' };
        for p in params {
            if let (Some(k), Some(v)) = (
                p.get("name").and_then(Value::as_str),
                p.get("value").and_then(Value::as_str),
            ) {
                manifest_url.push(sep);
                manifest_url.push_str(k);
                manifest_url.push('=');
                manifest_url.push_str(v);
                sep = '&';
            }
        }
    }

    let mut base_urls = Vec::new();
    for m in manifests {
        if let Some(uri) = m.get("uri").and_then(Value::as_str)
            && let Some(idx) = uri.find("/Builds/")
        {
            let base = &uri[..idx];
            if !base_urls.iter().any(|b| b == base) {
                base_urls.push(base.to_string());
            }
        }
    }
    if base_urls.is_empty() {
        base_urls.push("https://fastly-download.epicgames.com".to_string());
        base_urls.push("https://epicgames-download1.akamaized.net".to_string());
    }

    let cloud_dir = first
        .get("cloudDir")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| {
            manifest_url
                .find("/Builds/")
                .and_then(|start| {
                    let rest = &manifest_url[start..];
                    rest.rfind('/').map(|end| rest[..end].to_string())
                })
                .unwrap_or_else(|| format!("Builds/{}/CloudDir", asset.app_name))
        });

    Ok(ManifestTarget {
        manifest_url,
        base_urls,
        cloud_dir,
        app_name: asset.app_name,
        namespace: asset.namespace,
        catalog_item_id: asset.catalog_item_id,
        build_version: asset.build_version,
    })
}

pub async fn resolve_manifest_target(
    http: &Client,
    session: &EpicSession,
    app_name: &str,
    platform: &str,
) -> Result<ManifestTarget> {
    let assets = fetch_platform_assets(http, session, platform).await?;
    let asset = assets
        .into_iter()
        .find(|a| a.app_name == app_name)
        .ok_or_else(|| {
            CoreError::Api(format!(
                "app '{app_name}' not found in Epic account entitlements for {platform}"
            ))
        })?;

    let v2_url = format!(
        "{LAUNCHER_HOST}/launcher/api/public/assets/v2/platform/{platform}/namespace/{}/catalogItem/{}/app/{}/label/Live",
        asset.namespace, asset.catalog_item_id, asset.app_name
    );
    let resp = http
        .get(&v2_url)
        .bearer_auth(&session.access_token)
        .send()
        .await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(CoreError::Api(format!(
            "manifest v2 query failed for '{app_name}': HTTP {status}"
        )));
    }

    let bytes = resp.bytes().await?;
    let v2_json: Value = serde_json::from_slice(&bytes)?;
    parse_v2_manifest_target(asset, &v2_json)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_asset(app: &str, ns: &str, cat: &str) -> AssetEntry {
        AssetEntry {
            app_name: app.to_string(),
            namespace: ns.to_string(),
            catalog_item_id: cat.to_string(),
            build_version: "1.0.0".to_string(),
            metadata: Value::Null,
        }
    }

    #[test]
    fn merge_catalog_rows_resolves_titles_and_fallbacks() {
        let assets = vec![
            sample_asset("AppKeyMatch", "ns1", "cat1"),
            sample_asset("AppNameMatch", "ns2", "cat2"),
            sample_asset("AppNoSandbox", "ns3", "cat3"),
        ];
        let lib = vec![
            LibraryItem {
                namespace: "ns1".to_string(),
                catalog_item_id: "cat1".to_string(),
                app_name: None,
                sandbox_name: "By Namespace Key".to_string(),
                record_type: String::new(),
            },
            LibraryItem {
                namespace: "other".to_string(),
                catalog_item_id: "other".to_string(),
                app_name: Some("AppNameMatch".to_string()),
                sandbox_name: "By App Name".to_string(),
                record_type: String::new(),
            },
            LibraryItem {
                namespace: "ns3".to_string(),
                catalog_item_id: "cat3".to_string(),
                app_name: Some("AppNoSandbox".to_string()),
                sandbox_name: String::new(),
                record_type: String::new(),
            },
        ];

        let rows = merge_catalog_rows(assets, &lib);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].app_title, "By Namespace Key");
        assert_eq!(rows[1].app_title, "By App Name");
        assert_eq!(rows[2].app_title, "AppNoSandbox");
        assert!(rows[0].asset_infos.contains_key("Windows"));
    }

    #[test]
    fn parse_catalog_item_metadata_extracts_fields_or_none() {
        let json = serde_json::json!({
            "cat1": {
                "title": "Celeste",
                "developer": "Maddy Makes Games",
                "dlcItemList": [{}, {}]
            }
        });
        assert_eq!(
            parse_catalog_item_metadata(&json, "cat1"),
            Some(("Celeste".to_string(), "Maddy Makes Games".to_string(), 2))
        );
        assert_eq!(parse_catalog_item_metadata(&json, "missing"), None);
    }

    #[test]
    fn parse_v2_manifest_target_handles_params_urls_and_errors() {
        let asset = sample_asset("Hades", "ns", "cat");
        let v2 = serde_json::json!({
            "elements": [{
                "manifests": [
                    {
                        "uri": "https://cdn1.example.com/Builds/Hades/abc.manifest",
                        "queryParams": [
                            {"name": "token", "value": "xyz"},
                            {"name": "exp", "value": "999"}
                        ]
                    },
                    {
                        "uri": "https://cdn2.example.com/Builds/Hades/abc.manifest"
                    },
                    {
                        "uri": "https://cdn1.example.com/Builds/Hades/dup.manifest"
                    }
                ]
            }]
        });
        let target = parse_v2_manifest_target(asset.clone(), &v2).expect("valid v2");
        assert_eq!(
            target.manifest_url,
            "https://cdn1.example.com/Builds/Hades/abc.manifest?token=xyz&exp=999"
        );
        assert_eq!(
            target.base_urls,
            vec![
                "https://cdn1.example.com".to_string(),
                "https://cdn2.example.com".to_string()
            ]
        );
        assert_eq!(target.cloud_dir, "/Builds/Hades");

        let no_builds = serde_json::json!({
            "elements": [{
                "cloudDir": "CustomCloud",
                "manifests": [{"uri": "https://mirror.example.com/static.manifest?v=1", "queryParams": [{"name": "a", "value": "b"}]}]
            }]
        });
        let fallback_target =
            parse_v2_manifest_target(asset.clone(), &no_builds).expect("fallback");
        assert_eq!(
            fallback_target.manifest_url,
            "https://mirror.example.com/static.manifest?v=1&a=b"
        );
        assert_eq!(fallback_target.cloud_dir, "CustomCloud");
        assert_eq!(fallback_target.base_urls.len(), 2);

        let missing_elements = serde_json::json!({});
        assert!(parse_v2_manifest_target(asset, &missing_elements).is_err());
    }

    #[test]
    fn merge_catalog_rows_skips_live_placeholder_and_applies_resolved_titles() {
        let assets = vec![
            sample_asset("2a86a842f0fa", "ns_bread", "cat_bread"),
            sample_asset("43d4ef20fcb9", "ns_fire", "cat_fire"),
        ];
        let lib = vec![
            LibraryItem {
                namespace: "ns_bread".to_string(),
                catalog_item_id: "cat_bread".to_string(),
                app_name: Some("2a86a842f0fa".to_string()),
                sandbox_name: "Live".to_string(),
                record_type: "APPLICATION".to_string(),
            },
            LibraryItem {
                namespace: "ns_fire".to_string(),
                catalog_item_id: "cat_fire".to_string(),
                app_name: Some("43d4ef20fcb9".to_string()),
                sandbox_name: "Production".to_string(),
                record_type: "APPLICATION".to_string(),
            },
        ];

        let mut rows = merge_catalog_rows(assets, &lib);
        assert_eq!(rows[0].app_title, "2a86a842f0fa");
        assert_eq!(rows[1].app_title, "43d4ef20fcb9");

        let mut resolved = HashMap::new();
        resolved.insert(
            ("ns_bread".to_string(), "cat_bread".to_string()),
            "Bread\tand\nFred".to_string(),
        );
        resolved.insert(
            ("ns_fire".to_string(), "cat_fire".to_string()),
            "   \t\n ".to_string(),
        );
        apply_resolved_titles(&mut rows, &resolved);
        assert_eq!(rows[0].app_title, "Bread and Fred");
        assert_eq!(rows[1].app_title, "43d4ef20fcb9");
    }
}
