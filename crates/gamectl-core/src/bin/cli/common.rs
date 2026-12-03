use std::io::{BufRead as _, IsTerminal as _};
use std::process::Stdio;

use reqwest::Client;

use gamectl_core::{CoreError, Result};

pub fn print_usage() {
    println!(
        "gamectl-core - MIT Native Engine for gamectl\n\n\
         Usage:\n  \
         gamectl-core scan [--json|--tsv] [--store <ALL|STEAM|GOG|EPIC|AMAZON|STANDALONE>]\n  \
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

pub fn build_http() -> Result<Client> {
    Ok(Client::builder()
        .user_agent(
            "UELauncher/14.0.8-22004686+++Portal+Release-Live Windows/10.0.19044.1.256.64bit",
        )
        .connect_timeout(std::time::Duration::from_secs(15))
        .build()?)
}

pub fn env_nonempty(name: &str) -> bool {
    std::env::var(name)
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
}

pub fn command_exists(cmd: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| {
        let candidate = dir.join(cmd);
        candidate.is_file()
    })
}

pub fn try_open_browser(url: &str) -> bool {
    if env_nonempty("GAMECTL_NO_BROWSER")
        || !std::io::stdin().is_terminal()
        || (!env_nonempty("DISPLAY") && !env_nonempty("WAYLAND_DISPLAY"))
    {
        return false;
    }
    let opener = if command_exists("xdg-open") {
        "xdg-open"
    } else if command_exists("gio") {
        "gio"
    } else {
        return false;
    };
    let mut cmd = std::process::Command::new(opener);
    if opener == "gio" {
        cmd.arg("open");
    }
    cmd.arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

#[derive(Clone, Copy)]
pub enum ClipboardTool {
    WlPaste,
    Xclip,
    Xsel,
}

pub fn detect_clipboard_tool() -> Option<ClipboardTool> {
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

pub fn read_clipboard(tool: ClipboardTool) -> Option<String> {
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

pub async fn prompt_code_with_clipboard<F>(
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

pub fn take_opt_val<'a>(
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
