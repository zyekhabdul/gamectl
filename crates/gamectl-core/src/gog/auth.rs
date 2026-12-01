use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::auth::default_config_dir;
use crate::error::{CoreError, Result};

// Official public GOG Galaxy client OAuth2 credentials
pub const GOG_CLIENT_ID: &str = "46899977096215655";
const GOG_CLIENT_SECRET: &str = "9d85c43b1482497dbbce61f6e4aa173a433796eeae2ca8c5f6129f2dc4de46d9";
const GOG_REDIRECT_URI: &str = "https://embed.gog.com/on_login_success?origin=client";
const GOG_AUTH_HOST: &str = "https://auth.gog.com";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GogSession {
    pub access_token: String,
    pub refresh_token: String,
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub expires_at_unix: u64,
}

#[derive(Debug, Deserialize)]
struct GogOAuthTokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    user_id: Option<String>,
    expires_in: Option<u64>,
    error_description: Option<String>,
    error: Option<String>,
}

pub fn gog_auth_url() -> String {
    let encoded_redirect = "https%3A%2F%2Fembed.gog.com%2Fon_login_success%3Forigin%3Dclient";
    format!(
        "{GOG_AUTH_HOST}/auth?client_id={GOG_CLIENT_ID}&redirect_uri={encoded_redirect}&response_type=code&layout=client2"
    )
}

pub fn extract_auth_code(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Auth("empty GOG authorization code".to_string()));
    }

    let extracted = if let Some((_, query)) = trimmed.split_once('?') {
        let mut found: Option<&str> = None;
        let query_no_frag = query.split('#').next().unwrap_or(query);
        for pair in query_no_frag.split('&') {
            if let Some(val) = pair.strip_prefix("code=") {
                found = Some(val);
                break;
            }
        }
        found.ok_or_else(|| {
            CoreError::Auth("redirect URL does not contain 'code=' query parameter".to_string())
        })?
    } else {
        trimmed
    };

    let code = extracted.trim();
    if code.is_empty()
        || code
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '&' || c == '#')
    {
        return Err(CoreError::Auth(
            "invalid characters in GOG authorization code".to_string(),
        ));
    }
    Ok(code.to_string())
}

pub fn extract_gog_code_from_clipboard(clip: &str) -> Option<String> {
    let trimmed = clip.trim();
    if !(trimmed.contains("on_login_success") && trimmed.contains("code=")) {
        return None;
    }
    extract_auth_code(trimmed).ok()
}

pub fn gog_session_file_path() -> PathBuf {
    if let Ok(override_path) = std::env::var("GAMECTL_GOG_AUTH_FILE")
        && !override_path.trim().is_empty()
    {
        return PathBuf::from(override_path);
    }
    default_config_dir().join("gog_auth.json")
}

pub fn gogdl_auth_file_path() -> PathBuf {
    if let Ok(override_path) = std::env::var("GAMECTL_GOGDL_AUTH_FILE")
        && !override_path.trim().is_empty()
    {
        return PathBuf::from(override_path);
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("gogdl").join("auth.json");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home)
            .join(".config")
            .join("gogdl")
            .join("auth.json");
    }
    PathBuf::from(".config").join("gogdl").join("auth.json")
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn parse_session_json(raw: &str) -> Option<GogSession> {
    if let Ok(sess) = serde_json::from_str::<GogSession>(raw)
        && !sess.access_token.trim().is_empty()
    {
        return Some(sess);
    }

    // Compatibility with gogdl auth.json format: { "<client_id>": { access_token, refresh_token, user_id, loginTime, expires_in } }
    let root: Value = serde_json::from_str(raw).ok()?;
    let obj = root
        .get(GOG_CLIENT_ID)
        .or_else(|| root.as_object().and_then(|m| m.values().next()))?
        .as_object()?;

    let access_token = obj.get("access_token")?.as_str()?.trim().to_string();
    if access_token.is_empty() {
        return None;
    }
    let refresh_token = obj
        .get("refresh_token")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let user_id = obj
        .get("user_id")
        .and_then(|v| {
            v.as_str()
                .map(ToOwned::to_owned)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_default();
    let expires_at_unix = obj
        .get("expires_at_unix")
        .and_then(Value::as_u64)
        .unwrap_or_else(|| {
            let login_time = obj.get("loginTime").and_then(Value::as_f64).unwrap_or(0.0) as u64;
            let expires_in = obj.get("expires_in").and_then(Value::as_u64).unwrap_or(0);
            login_time.saturating_add(expires_in)
        });

    Some(GogSession {
        access_token,
        refresh_token,
        user_id,
        expires_at_unix,
    })
}

pub fn heroic_gog_paths_from(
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
                .join("gog_store")
                .join("auth.json"),
        );
    } else if let Some(home_dir) = home.map(str::trim).filter(|s| !s.is_empty()) {
        paths.push(
            PathBuf::from(home_dir)
                .join(".config")
                .join("heroic")
                .join("gog_store")
                .join("auth.json"),
        );
        paths.push(
            PathBuf::from(home_dir)
                .join(".var")
                .join("app")
                .join("com.heroicgameslauncher.hgl")
                .join("config")
                .join("heroic")
                .join("gog_store")
                .join("auth.json"),
        );
    }
    paths
}

pub fn heroic_gog_auth_file_paths() -> Vec<PathBuf> {
    let has_override = std::env::var("GAMECTL_GOG_AUTH_FILE")
        .ok()
        .is_some_and(|v| !v.trim().is_empty());
    let xdg = std::env::var("XDG_CONFIG_HOME").ok();
    let home = std::env::var("HOME").ok();
    heroic_gog_paths_from(has_override, xdg.as_deref(), home.as_deref())
}

pub fn load_gog_session_from_disk() -> Option<GogSession> {
    let mut candidates = vec![gog_session_file_path(), gogdl_auth_file_path()];
    candidates.extend(heroic_gog_auth_file_paths());
    for path in candidates {
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Some(sess) = parse_session_json(&raw)
        {
            return Some(sess);
        }
    }
    None
}

pub fn save_gog_session_to_path(path: &Path, session: &GogSession) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("gog_auth.json");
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

pub fn parse_gog_oauth_response(
    status: reqwest::StatusCode,
    bytes: &[u8],
    fallback: Option<&GogSession>,
) -> Result<GogSession> {
    let payload: GogOAuthTokenResponse = serde_json::from_slice(bytes)?;
    if !status.is_success() {
        let msg = payload
            .error_description
            .or(payload.error)
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(if fallback.is_some() {
            CoreError::Auth(format!("GOG token refresh failed: {msg}"))
        } else {
            CoreError::Auth(msg)
        });
    }

    let access_token = payload.access_token.ok_or_else(|| {
        CoreError::Auth(if fallback.is_some() {
            "missing access_token on GOG refresh".to_string()
        } else {
            "missing access_token in GOG response".to_string()
        })
    })?;
    let refresh_token = match (payload.refresh_token, fallback) {
        (Some(rt), _) => rt,
        (None, Some(prev)) => prev.refresh_token.clone(),
        (None, None) => {
            return Err(CoreError::Auth(
                "missing refresh_token in GOG response".to_string(),
            ));
        }
    };

    Ok(GogSession {
        access_token,
        refresh_token,
        user_id: payload
            .user_id
            .unwrap_or_else(|| fallback.map_or_else(String::new, |p| p.user_id.clone())),
        expires_at_unix: now_unix().saturating_add(payload.expires_in.unwrap_or(3600)),
    })
}

pub async fn exchange_gog_code(http: &Client, code_or_url: &str) -> Result<GogSession> {
    let clean_code = extract_auth_code(code_or_url)?;
    let resp = http
        .get(format!("{GOG_AUTH_HOST}/token"))
        .query(&[
            ("client_id", GOG_CLIENT_ID),
            ("client_secret", GOG_CLIENT_SECRET),
            ("grant_type", "authorization_code"),
            ("code", clean_code.as_str()),
            ("redirect_uri", GOG_REDIRECT_URI),
        ])
        .send()
        .await?;
    let status = resp.status();
    let bytes = resp.bytes().await?;
    let session = parse_gog_oauth_response(status, &bytes, None)?;
    save_gog_session_to_path(&gog_session_file_path(), &session)?;
    Ok(session)
}

pub async fn refresh_gog_session(http: &Client, session: &GogSession) -> Result<GogSession> {
    if session.refresh_token.trim().is_empty() {
        return Err(CoreError::Auth(
            "GOG session has no refresh_token; run 'gamectl gog auth'".to_string(),
        ));
    }
    let resp = http
        .get(format!("{GOG_AUTH_HOST}/token"))
        .query(&[
            ("client_id", GOG_CLIENT_ID),
            ("client_secret", GOG_CLIENT_SECRET),
            ("grant_type", "refresh_token"),
            ("refresh_token", session.refresh_token.as_str()),
        ])
        .send()
        .await?;
    let status = resp.status();
    let bytes = resp.bytes().await?;
    let updated = parse_gog_oauth_response(status, &bytes, Some(session))?;
    save_gog_session_to_path(&gog_session_file_path(), &updated)?;
    Ok(updated)
}

pub async fn ensure_valid_gog_session(http: &Client) -> Result<GogSession> {
    let sess = load_gog_session_from_disk().ok_or_else(|| {
        CoreError::Auth("GOG session not found; run 'gamectl gog auth'".to_string())
    })?;
    let now = now_unix();
    if sess.expires_at_unix > 0 && now.saturating_add(300) >= sess.expires_at_unix {
        return refresh_gog_session(http, &sess).await;
    }
    Ok(sess)
}

pub fn safe_gog_status_summary() -> String {
    match load_gog_session_from_disk() {
        Some(sess) => {
            let user = if sess.user_id.is_empty() {
                "gog_user".to_string()
            } else {
                sess.user_id
            };
            let state = if sess.expires_at_unix > 0 && now_unix() >= sess.expires_at_unix {
                "expired (refreshable)"
            } else {
                "session present"
            };
            format!("{state} (user={user})")
        }
        None => "unconfigured (run 'gamectl gog auth')".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_auth_code_handles_raw_code_and_redirect_url() {
        assert_eq!(
            extract_auth_code("  abcDEF_123-xyz  ").expect("raw code"),
            "abcDEF_123-xyz"
        );
        assert_eq!(
            extract_auth_code(
                "https://embed.gog.com/on_login_success?origin=client&code=TEST_CODE_99&foo=bar#frag"
            )
            .expect("redirect url"),
            "TEST_CODE_99"
        );
        assert!(extract_auth_code("https://embed.gog.com/on_login_success?origin=client").is_err());
        assert!(extract_auth_code("   ").is_err());
        assert!(extract_auth_code("bad code with spaces").is_err());
    }

    #[test]
    fn parse_oauth_response_and_redact_tokens_on_error() {
        let raw_ok =
            br#"{"access_token":"TOK_A","refresh_token":"TOK_R","user_id":"42","expires_in":3600}"#;
        let parsed = parse_gog_oauth_response(reqwest::StatusCode::OK, raw_ok, None)
            .expect("valid gog oauth");
        assert_eq!(parsed.access_token, "TOK_A");
        assert_eq!(parsed.refresh_token, "TOK_R");
        assert_eq!(parsed.user_id, "42");
        assert!(parsed.expires_at_unix > 0);

        let raw_err = br#"{"error":"invalid_grant","error_description":"code expired"}"#;
        let err = parse_gog_oauth_response(reqwest::StatusCode::BAD_REQUEST, raw_err, None)
            .expect_err("must reject 400");
        assert!(err.to_string().contains("code expired"));
    }

    #[test]
    fn save_and_load_gog_session_sets_private_permissions_and_parses_gogdl() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("gog_auth.json");
        let sess = GogSession {
            access_token: "SECRET_GOG_ACCESS".to_string(),
            refresh_token: "SECRET_GOG_REFRESH".to_string(),
            user_id: "987654".to_string(),
            expires_at_unix: 9_999_999_999,
        };
        save_gog_session_to_path(&path, &sess).expect("save session");
        let body = std::fs::read_to_string(&path).expect("read saved");
        let loaded = parse_session_json(&body).expect("load back");
        assert_eq!(loaded, sess);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        let gogdl_json = format!(
            r#"{{"{GOG_CLIENT_ID}":{{"access_token":"GDL_A","refresh_token":"GDL_R","user_id":555,"loginTime":1700000000,"expires_in":3600}}}}"#
        );
        let from_gogdl = parse_session_json(&gogdl_json).expect("gogdl compat");
        assert_eq!(from_gogdl.access_token, "GDL_A");
        assert_eq!(from_gogdl.refresh_token, "GDL_R");
        assert_eq!(from_gogdl.user_id, "555");
        assert_eq!(from_gogdl.expires_at_unix, 1_700_003_600);
    }

    #[test]
    fn extract_gog_code_from_clipboard_and_heroic_paths() {
        assert_eq!(
            extract_gog_code_from_clipboard(
                "https://embed.gog.com/on_login_success?origin=client&code=GOG_CLIP_42"
            )
            .as_deref(),
            Some("GOG_CLIP_42")
        );
        assert!(extract_gog_code_from_clipboard("MySuperSecretPassword!").is_none());
        assert!(extract_gog_code_from_clipboard("https://evil.test/?code=GOG_CLIP_42").is_none());

        assert!(heroic_gog_paths_from(true, Some("/tmp/xdg"), Some("/home/u")).is_empty());
        assert_eq!(
            heroic_gog_paths_from(false, Some("/tmp/xdg"), Some("/home/u")),
            vec![PathBuf::from("/tmp/xdg/heroic/gog_store/auth.json")]
        );
        let home_paths = heroic_gog_paths_from(false, None, Some("/home/u"));
        assert_eq!(home_paths.len(), 2);
        assert_eq!(
            home_paths[0],
            PathBuf::from("/home/u/.config/heroic/gog_store/auth.json")
        );
        assert_eq!(
            home_paths[1],
            PathBuf::from(
                "/home/u/.var/app/com.heroicgameslauncher.hgl/config/heroic/gog_store/auth.json"
            )
        );
    }
}
