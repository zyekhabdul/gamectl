use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

// Epic Games Launcher (launcherAppClient2) public client credentials
const EPIC_CLIENT_ID: &str = "34a02cf8f4414e29b15921876da36f9a";
const EPIC_CLIENT_SECRET: &str = "daafbccc737745039dffe53d94fc76cf";
const EPIC_OAUTH_HOST: &str = "https://account-public-service-prod03.ol.epicgames.com";

fn resolve_epic_oauth_host_from(override_val: Option<&str>) -> Result<String> {
    let Some(raw) = override_val else {
        return Ok(EPIC_OAUTH_HOST.to_string());
    };
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(EPIC_OAUTH_HOST.to_string());
    }
    let rest = trimmed.strip_prefix("http://").ok_or_else(|| {
        CoreError::InvalidInput("GAMECTL_EPIC_OAUTH_HOST must use http:// loopback".to_string())
    })?;
    if rest.contains(['/', '?', '#', '@', ' ', '\t', '\r', '\n']) {
        return Err(CoreError::InvalidInput(
            "GAMECTL_EPIC_OAUTH_HOST must not contain path, query, or userinfo".to_string(),
        ));
    }
    let port = rest
        .strip_prefix("127.0.0.1:")
        .or_else(|| rest.strip_prefix("localhost:"))
        .or_else(|| rest.strip_prefix("[::1]:"))
        .ok_or_else(|| {
            CoreError::InvalidInput(
                "GAMECTL_EPIC_OAUTH_HOST restricted to loopback (127.0.0.1/localhost/[::1])"
                    .to_string(),
            )
        })?;
    if port.is_empty() || port.parse::<u16>().is_err() {
        return Err(CoreError::InvalidInput(
            "GAMECTL_EPIC_OAUTH_HOST must specify a valid numeric port".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

fn epic_oauth_host() -> Result<String> {
    let raw = std::env::var("GAMECTL_EPIC_OAUTH_HOST").ok();
    resolve_epic_oauth_host_from(raw.as_deref())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpicSession {
    pub access_token: String,
    pub refresh_token: String,
    #[serde(default)]
    pub account_id: String,
    #[serde(default, alias = "displayName")]
    pub display_name: String,
    #[serde(default)]
    pub expires_at_unix: u64,
}

#[derive(Debug, Deserialize)]
struct OAuthTokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    account_id: Option<String>,
    #[serde(rename = "displayName")]
    display_name: Option<String>,
    expires_in: Option<u64>,
    #[serde(rename = "errorMessage")]
    error_message: Option<String>,
    error: Option<String>,
}

pub fn epic_auth_url() -> String {
    let encoded_redirect = format!(
        "https%3A%2F%2Fwww.epicgames.com%2Fid%2Fapi%2Fredirect%3FclientId%3D{EPIC_CLIENT_ID}%26responseType%3Dcode"
    );
    format!("https://www.epicgames.com/id/login?redirectUrl={encoded_redirect}")
}

pub fn extract_epic_auth_code(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::InvalidInput(
            "authorization code cannot be empty".to_string(),
        ));
    }

    let extracted = if trimmed.starts_with('{') {
        let payload: serde_json::Value = serde_json::from_str(trimmed).map_err(|e| {
            CoreError::InvalidInput(format!("invalid JSON for Epic authorization code: {e}"))
        })?;
        payload
            .get("authorizationCode")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                CoreError::InvalidInput(
                    "JSON payload has null or missing 'authorizationCode' (sign in to Epic in your browser first, then reopen the login URL)"
                        .to_string(),
                )
            })?
            .to_string()
    } else if let Some((_, query)) = trimmed.split_once('?') {
        let query_no_frag = query.split('#').next().unwrap_or(query);
        let mut found: Option<&str> = None;
        for pair in query_no_frag.split('&') {
            if let Some(val) = pair.strip_prefix("code=") {
                found = Some(val);
                break;
            }
        }
        found
            .ok_or_else(|| {
                CoreError::InvalidInput(
                    "redirect URL does not contain 'code=' query parameter".to_string(),
                )
            })?
            .trim()
            .to_string()
    } else {
        trimmed
            .trim_end_matches(',')
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .trim()
            .to_string()
    };

    if extracted.is_empty()
        || extracted
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '&' | '#' | '"' | '\''))
    {
        return Err(CoreError::InvalidInput(
            "invalid characters in Epic authorization code".to_string(),
        ));
    }
    Ok(extracted)
}

pub fn extract_epic_code_from_clipboard(clip: &str) -> Option<String> {
    let trimmed = clip.trim();
    let looks_like_epic = (trimmed.starts_with('{') && trimmed.contains("\"authorizationCode\""))
        || (trimmed.contains("localhost/launcher/authorized") && trimmed.contains("code="));
    if !looks_like_epic {
        return None;
    }
    extract_epic_auth_code(trimmed).ok()
}

pub fn default_config_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("gamectl");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home).join(".config").join("gamectl");
    }
    PathBuf::from(".config").join("gamectl")
}

pub fn session_file_path() -> PathBuf {
    if let Ok(override_path) = std::env::var("GAMECTL_EPIC_AUTH_FILE")
        && !override_path.trim().is_empty()
    {
        return PathBuf::from(override_path);
    }
    default_config_dir().join("epic_auth.json")
}

pub fn legendary_user_file_path() -> PathBuf {
    if let Ok(lpath) = std::env::var("LEGENDARY_CONFIG_PATH")
        && !lpath.trim().is_empty()
    {
        return PathBuf::from(lpath).join("user.json");
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("legendary").join("user.json");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home)
            .join(".config")
            .join("legendary")
            .join("user.json");
    }
    PathBuf::from(".config").join("legendary").join("user.json")
}

pub fn heroic_epic_paths_from(
    has_override: bool,
    xdg: Option<&str>,
    home: Option<&str>,
) -> Vec<PathBuf> {
    if has_override {
        return Vec::new();
    }
    let mut paths = Vec::new();
    if let Some(xdg_dir) = xdg.map(str::trim).filter(|s| !s.is_empty()) {
        paths.push(
            PathBuf::from(xdg_dir)
                .join("heroic")
                .join("legendaryConfig")
                .join("legendary")
                .join("user.json"),
        );
    } else if let Some(home_dir) = home.map(str::trim).filter(|s| !s.is_empty()) {
        paths.push(
            PathBuf::from(home_dir)
                .join(".config")
                .join("heroic")
                .join("legendaryConfig")
                .join("legendary")
                .join("user.json"),
        );
        paths.push(
            PathBuf::from(home_dir)
                .join(".var")
                .join("app")
                .join("com.heroicgameslauncher.hgl")
                .join("config")
                .join("heroic")
                .join("legendaryConfig")
                .join("legendary")
                .join("user.json"),
        );
    }
    paths
}

pub fn heroic_epic_user_file_paths() -> Vec<PathBuf> {
    let has_override = std::env::var("GAMECTL_EPIC_AUTH_FILE")
        .ok()
        .is_some_and(|v| !v.trim().is_empty());
    let xdg = std::env::var("XDG_CONFIG_HOME").ok();
    let home = std::env::var("HOME").ok();
    heroic_epic_paths_from(has_override, xdg.as_deref(), home.as_deref())
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn basic_auth_header() -> String {
    let raw = format!("{EPIC_CLIENT_ID}:{EPIC_CLIENT_SECRET}");
    let enc = base64::engine::general_purpose::STANDARD.encode(raw.as_bytes());
    format!("Basic {enc}")
}

pub fn load_session_from_disk() -> Option<EpicSession> {
    let mut candidates = vec![session_file_path(), legendary_user_file_path()];
    candidates.extend(heroic_epic_user_file_paths());
    for path in candidates {
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Ok(sess) = serde_json::from_str::<EpicSession>(&raw)
            && !sess.access_token.trim().is_empty()
        {
            return Some(sess);
        }
    }
    None
}

pub fn save_session_to_path(path: &Path, session: &EpicSession) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("epic_auth.json");
    let tmp = path.with_file_name(format!(".{fname}.tmp.{}", std::process::id()));
    let body = format!("{}\n", serde_json::to_string_pretty(session)?);
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut fh = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        fh.write_all(body.as_bytes())?;
        fh.flush()?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&tmp, body.as_bytes())?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn parse_oauth_token_response(
    status: reqwest::StatusCode,
    bytes: &[u8],
    fallback: Option<&EpicSession>,
) -> Result<EpicSession> {
    let payload: OAuthTokenResponse = serde_json::from_slice(bytes)?;
    if !status.is_success() {
        let msg = payload
            .error_message
            .or(payload.error)
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(if fallback.is_some() {
            CoreError::Auth(format!("token refresh failed: {msg}"))
        } else {
            CoreError::Auth(msg)
        });
    }

    let access_token = payload.access_token.ok_or_else(|| {
        CoreError::Auth(if fallback.is_some() {
            "missing access_token on refresh".to_string()
        } else {
            "missing access_token in Epic response".to_string()
        })
    })?;
    let refresh_token = match (payload.refresh_token, fallback) {
        (Some(rt), _) => rt,
        (None, Some(prev)) => prev.refresh_token.clone(),
        (None, None) => {
            return Err(CoreError::Auth(
                "missing refresh_token in Epic response".to_string(),
            ));
        }
    };

    Ok(EpicSession {
        access_token,
        refresh_token,
        account_id: payload
            .account_id
            .unwrap_or_else(|| fallback.map_or_else(String::new, |p| p.account_id.clone())),
        display_name: payload
            .display_name
            .unwrap_or_else(|| fallback.map_or_else(String::new, |p| p.display_name.clone())),
        expires_at_unix: now_unix().saturating_add(payload.expires_in.unwrap_or(7200)),
    })
}

pub async fn exchange_authorization_code(http: &Client, code: &str) -> Result<EpicSession> {
    let clean_code = extract_epic_auth_code(code)?;

    let url = format!("{}/account/api/oauth/token", epic_oauth_host()?);
    let resp = http
        .post(&url)
        .header("Authorization", basic_auth_header())
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", clean_code.as_str()),
            ("token_type", "eg1"),
        ])
        .send()
        .await?;

    let status = resp.status();
    let bytes = resp.bytes().await?;
    let session = parse_oauth_token_response(status, &bytes, None)?;
    save_session_to_path(&session_file_path(), &session)?;
    Ok(session)
}

pub async fn refresh_session(http: &Client, existing: &EpicSession) -> Result<EpicSession> {
    if existing.refresh_token.trim().is_empty() {
        return Err(CoreError::Auth(
            "no refresh_token stored; run 'gamectl epic auth'".to_string(),
        ));
    }
    let url = format!("{}/account/api/oauth/token", epic_oauth_host()?);
    let resp = http
        .post(&url)
        .header("Authorization", basic_auth_header())
        .form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", existing.refresh_token.as_str()),
            ("token_type", "eg1"),
        ])
        .send()
        .await?;

    let status = resp.status();
    let bytes = resp.bytes().await?;
    let updated = parse_oauth_token_response(status, &bytes, Some(existing))?;
    save_session_to_path(&session_file_path(), &updated)?;
    Ok(updated)
}

pub async fn ensure_valid_session(http: &Client) -> Result<EpicSession> {
    let sess = load_session_from_disk()
        .ok_or_else(|| CoreError::Auth("not authenticated; run 'gamectl epic auth'".to_string()))?;
    let now = now_unix();
    if sess.expires_at_unix > 0 && now.saturating_add(120) >= sess.expires_at_unix {
        return refresh_session(http, &sess).await;
    }
    Ok(sess)
}

pub fn status_summary_from_session(sess: Option<&EpicSession>, now: u64) -> String {
    match sess {
        Some(sess) => {
            let user = if !sess.display_name.is_empty() {
                sess.display_name.as_str()
            } else if !sess.account_id.is_empty() {
                sess.account_id.as_str()
            } else {
                "authenticated"
            };
            if sess.expires_at_unix > 0 && now >= sess.expires_at_unix {
                format!("session present (refresh needed, account: {user})")
            } else {
                format!("session present (native engine, account: {user})")
            }
        }
        None => "unconfigured (run 'gamectl epic auth')".to_string(),
    }
}

pub fn safe_status_summary() -> String {
    status_summary_from_session(load_session_from_disk().as_ref(), now_unix())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_url_and_basic_header_are_valid() {
        let url = epic_auth_url();
        assert!(url.starts_with("https://www.epicgames.com/id/login?redirectUrl=https%3A%2F%2F"));
        assert!(url.contains(EPIC_CLIENT_ID));
        assert!(url.contains("%26responseType%3Dcode"));
        assert!(!url.contains("&responseType="));
        assert_eq!(url.matches('?').count(), 1);

        let header = basic_auth_header();
        let encoded = header.strip_prefix("Basic ").expect("Basic prefix");
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .expect("valid base64");
        let creds = String::from_utf8(decoded).expect("utf8");
        assert_eq!(creds, format!("{EPIC_CLIENT_ID}:{EPIC_CLIENT_SECRET}"));
    }

    #[test]
    fn extract_epic_auth_code_handles_raw_json_quoted_and_url() {
        assert_eq!(
            extract_epic_auth_code("deadbeef1234").expect("raw"),
            "deadbeef1234"
        );
        assert_eq!(
            extract_epic_auth_code("\"deadbeef1234\",").expect("quoted"),
            "deadbeef1234"
        );
        let full_json = r#"{"warning":"do not share","redirectUrl":"https://localhost/launcher/authorized","authorizationCode":"abc123def","sid":null}"#;
        assert_eq!(
            extract_epic_auth_code(full_json).expect("json"),
            "abc123def"
        );
        let null_json = r#"{"authorizationCode":null}"#;
        assert!(matches!(
            extract_epic_auth_code(null_json),
            Err(CoreError::InvalidInput(_))
        ));
        assert_eq!(
            extract_epic_auth_code("https://localhost/launcher/authorized?code=urlcode99&x=1#frag")
                .expect("redirect url"),
            "urlcode99"
        );
        assert!(matches!(
            extract_epic_auth_code("   "),
            Err(CoreError::InvalidInput(_))
        ));
        assert!(matches!(
            extract_epic_auth_code("bad code with spaces"),
            Err(CoreError::InvalidInput(_))
        ));
    }

    #[test]
    fn save_session_writes_atomic_0600_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("nested").join("epic_auth.json");
        let sess = EpicSession {
            access_token: "tok-123".to_string(),
            refresh_token: "ref-456".to_string(),
            account_id: "acct-1".to_string(),
            display_name: "PlayerOne".to_string(),
            expires_at_unix: 9_999_999_999,
        };
        save_session_to_path(&target, &sess).expect("save session");
        assert!(target.is_file());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&target)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        let tmp_leftovers: Vec<_> = std::fs::read_dir(target.parent().expect("parent"))
            .expect("readdir")
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(tmp_leftovers.is_empty());

        let loaded: EpicSession =
            serde_json::from_str(&std::fs::read_to_string(&target).expect("read")).expect("json");
        assert_eq!(loaded.access_token, "tok-123");
        assert_eq!(loaded.display_name, "PlayerOne");
    }

    #[test]
    fn status_summary_covers_all_states() {
        assert_eq!(
            status_summary_from_session(None, 100),
            "unconfigured (run 'gamectl epic auth')"
        );

        let mut sess = EpicSession {
            access_token: "a".to_string(),
            refresh_token: "r".to_string(),
            account_id: "id-9".to_string(),
            display_name: "Alice".to_string(),
            expires_at_unix: 500,
        };
        assert_eq!(
            status_summary_from_session(Some(&sess), 100),
            "session present (native engine, account: Alice)"
        );
        assert_eq!(
            status_summary_from_session(Some(&sess), 500),
            "session present (refresh needed, account: Alice)"
        );

        sess.display_name.clear();
        assert_eq!(
            status_summary_from_session(Some(&sess), 100),
            "session present (native engine, account: id-9)"
        );

        sess.account_id.clear();
        assert_eq!(
            status_summary_from_session(Some(&sess), 100),
            "session present (native engine, account: authenticated)"
        );
    }

    #[test]
    fn parse_oauth_token_response_handles_exchange_refresh_and_errors() {
        let ok_body = br#"{"access_token":"acc1","refresh_token":"ref1","account_id":"aid","displayName":"Bob","expires_in":3600}"#;
        let parsed = parse_oauth_token_response(reqwest::StatusCode::OK, ok_body, None)
            .expect("exchange ok");
        assert_eq!(parsed.access_token, "acc1");
        assert_eq!(parsed.refresh_token, "ref1");
        assert_eq!(parsed.account_id, "aid");
        assert_eq!(parsed.display_name, "Bob");

        let refresh_body = br#"{"access_token":"acc2","expires_in":3600}"#;
        let refreshed =
            parse_oauth_token_response(reqwest::StatusCode::OK, refresh_body, Some(&parsed))
                .expect("refresh ok");
        assert_eq!(refreshed.access_token, "acc2");
        assert_eq!(refreshed.refresh_token, "ref1");
        assert_eq!(refreshed.display_name, "Bob");
        assert_eq!(refreshed.account_id, "aid");

        let err_body = br#"{"errorMessage":"invalid code"}"#;
        let err = parse_oauth_token_response(reqwest::StatusCode::BAD_REQUEST, err_body, None)
            .expect_err("should fail");
        assert!(err.to_string().contains("invalid code"));

        let no_access = br#"{"refresh_token":"ref1"}"#;
        assert!(parse_oauth_token_response(reqwest::StatusCode::OK, no_access, None).is_err());

        let no_refresh = br#"{"access_token":"acc1"}"#;
        assert!(parse_oauth_token_response(reqwest::StatusCode::OK, no_refresh, None).is_err());
    }

    #[tokio::test]
    async fn auth_input_validation_rejects_empty_code_and_refresh_token() {
        let http = Client::new();
        let code_err = exchange_authorization_code(&http, "   ")
            .await
            .expect_err("empty code must fail");
        assert!(matches!(code_err, CoreError::InvalidInput(_)));

        let sess = EpicSession {
            access_token: "acc".to_string(),
            refresh_token: "  ".to_string(),
            account_id: String::new(),
            display_name: String::new(),
            expires_at_unix: 0,
        };
        let ref_err = refresh_session(&http, &sess)
            .await
            .expect_err("empty refresh_token must fail");
        assert!(matches!(ref_err, CoreError::Auth(_)));
    }

    #[test]
    fn extract_epic_code_from_clipboard_filters_strictly() {
        let valid_json = r#"{"warning":"do not share","redirectUrl":"https://localhost/launcher/authorized?code=abc123","authorizationCode":"abc123","sid":null}"#;
        assert_eq!(
            extract_epic_code_from_clipboard(valid_json).as_deref(),
            Some("abc123")
        );
        assert_eq!(
            extract_epic_code_from_clipboard("https://localhost/launcher/authorized?code=urltok9")
                .as_deref(),
            Some("urltok9")
        );
        assert!(extract_epic_code_from_clipboard("MySuperSecretPassword!").is_none());
        assert!(extract_epic_code_from_clipboard("492817").is_none());
        assert!(extract_epic_code_from_clipboard("https://example.com/?code=steal").is_none());
        assert!(extract_epic_code_from_clipboard(r#"{"authorizationCode":null}"#).is_none());
    }

    #[test]
    fn epic_session_deserializes_heroic_display_name_and_paths() {
        let heroic_json = r#"{"access_token":"tokH","refresh_token":"refH","account_id":"aidH","displayName":"HeroicPlayer"}"#;
        let sess: EpicSession = serde_json::from_str(heroic_json).expect("heroic user.json");
        assert_eq!(sess.display_name, "HeroicPlayer");
        assert_eq!(sess.expires_at_unix, 0);

        assert!(heroic_epic_paths_from(true, Some("/tmp/xdg"), Some("/home/u")).is_empty());
        let xdg_paths = heroic_epic_paths_from(false, Some("/tmp/xdg"), Some("/home/u"));
        assert_eq!(
            xdg_paths,
            vec![PathBuf::from(
                "/tmp/xdg/heroic/legendaryConfig/legendary/user.json"
            )]
        );
        let home_paths = heroic_epic_paths_from(false, None, Some("/home/u"));
        assert_eq!(home_paths.len(), 2);
        assert_eq!(
            home_paths[0],
            PathBuf::from("/home/u/.config/heroic/legendaryConfig/legendary/user.json")
        );
        assert_eq!(
            home_paths[1],
            PathBuf::from(
                "/home/u/.var/app/com.heroicgameslauncher.hgl/config/heroic/legendaryConfig/legendary/user.json"
            )
        );
    }

    #[test]
    fn epic_oauth_host_override_enforces_loopback_only() {
        assert_eq!(
            resolve_epic_oauth_host_from(None).expect("none uses default"),
            EPIC_OAUTH_HOST
        );
        assert_eq!(
            resolve_epic_oauth_host_from(Some("  ")).expect("whitespace uses default"),
            EPIC_OAUTH_HOST
        );
        assert_eq!(
            resolve_epic_oauth_host_from(Some("http://127.0.0.1:8080/"))
                .expect("127.0.0.1 accepted"),
            "http://127.0.0.1:8080"
        );
        assert_eq!(
            resolve_epic_oauth_host_from(Some("http://localhost:9999"))
                .expect("localhost accepted"),
            "http://localhost:9999"
        );
        assert_eq!(
            resolve_epic_oauth_host_from(Some("http://[::1]:1234")).expect("ipv6 loopback"),
            "http://[::1]:1234"
        );
        for bad in [
            "https://evil.example",
            "http://evil.example:80",
            "http://127.0.0.1@evil.example:80",
            "http://127.0.0.1:8080/path",
            "http://127.0.0.1:",
            "http://127.0.0.1:abc",
        ] {
            let err = resolve_epic_oauth_host_from(Some(bad)).expect_err(bad);
            assert!(
                matches!(err, CoreError::InvalidInput(_)),
                "bad={bad}: {err}"
            );
        }
    }
}
