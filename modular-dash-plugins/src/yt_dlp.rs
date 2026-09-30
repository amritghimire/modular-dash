//! Optional access settings shared by every `yt-dlp` call. YouTube asks datacenter IPs to sign
//! in, so prod can pass a cookies file (`YTDLP_COOKIES`) and a proxy (`YTDLP_PROXY`).

use std::path::Path;

use tokio::process::Command;
use tracing::warn;

pub const BOT_CHECK_MESSAGE: &str =
    "YouTube is asking this server to sign in. Refresh the cookies file (see deploy/README.md).";

/// Add `--cookies` (a private copy in `dir`) and `--proxy` from `YTDLP_COOKIES` / `YTDLP_PROXY`.
/// yt-dlp writes the cookie jar back on exit, so it only ever sees the copy.
pub fn add_access_args(cmd: &mut Command, dir: &Path) {
    add_access_args_from(
        cmd,
        dir,
        env_value("YTDLP_COOKIES"),
        env_value("YTDLP_PROXY"),
    );
}

fn add_access_args_from(
    cmd: &mut Command,
    dir: &Path,
    cookies: Option<String>,
    proxy: Option<String>,
) {
    if let Some(source) = cookies {
        let copy = dir.join("cookies.txt");
        match std::fs::copy(&source, &copy) {
            Ok(_) => {
                cmd.arg("--cookies").arg(&copy);
            }
            Err(e) => {
                warn!("yt-dlp: can't read YTDLP_COOKIES {source}: {e}; running without cookies")
            }
        }
    }
    if let Some(proxy) = proxy {
        cmd.arg("--proxy").arg(proxy);
    }
}

fn env_value(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

pub fn bot_check(stderr: &[u8]) -> bool {
    String::from_utf8_lossy(stderr).contains("Sign in to confirm")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work_dir::WorkDir;
    use std::ffi::OsStr;

    fn args(cmd: &Command) -> Vec<&OsStr> {
        cmd.as_std().get_args().collect()
    }

    #[test]
    fn no_settings_add_no_args() {
        let dir = WorkDir::create("test-ytdlp").unwrap();
        let mut cmd = Command::new("yt-dlp");
        add_access_args_from(&mut cmd, dir.path(), None, None);
        assert!(args(&cmd).is_empty());
    }

    #[test]
    fn cookies_are_copied_into_the_work_dir() {
        let source_dir = WorkDir::create("test-ytdlp-src").unwrap();
        let source = source_dir.path().join("youtube-cookies.txt");
        std::fs::write(&source, "# Netscape HTTP Cookie File\n").unwrap();
        let dir = WorkDir::create("test-ytdlp").unwrap();
        let mut cmd = Command::new("yt-dlp");
        add_access_args_from(
            &mut cmd,
            dir.path(),
            Some(source.to_string_lossy().into_owned()),
            None,
        );
        let copy = dir.path().join("cookies.txt");
        assert_eq!(args(&cmd), vec![OsStr::new("--cookies"), copy.as_os_str()]);
        assert_eq!(
            std::fs::read_to_string(&copy).unwrap(),
            "# Netscape HTTP Cookie File\n"
        );
        std::fs::write(&copy, "rewritten by yt-dlp").unwrap();
        assert_eq!(
            std::fs::read_to_string(&source).unwrap(),
            "# Netscape HTTP Cookie File\n"
        );
    }

    #[test]
    fn missing_cookies_file_is_skipped() {
        let dir = WorkDir::create("test-ytdlp").unwrap();
        let missing = dir.path().join("missing.txt");
        let mut cmd = Command::new("yt-dlp");
        add_access_args_from(
            &mut cmd,
            dir.path(),
            Some(missing.to_string_lossy().into_owned()),
            None,
        );
        assert!(args(&cmd).is_empty());
    }

    #[test]
    fn proxy_is_passed_through() {
        let dir = WorkDir::create("test-ytdlp").unwrap();
        let mut cmd = Command::new("yt-dlp");
        add_access_args_from(
            &mut cmd,
            dir.path(),
            None,
            Some("socks5://127.0.0.1:1080".into()),
        );
        assert_eq!(args(&cmd), vec!["--proxy", "socks5://127.0.0.1:1080"]);
    }

    #[test]
    fn detects_the_sign_in_wall() {
        assert!(bot_check(
            "ERROR: [youtube] dQw4w9WgXcQ: Sign in to confirm you’re not a bot. Use --cookies-from-browser or --cookies for the authentication.".as_bytes()
        ));
        assert!(!bot_check(
            b"WARNING: [youtube] dQw4w9WgXcQ: has no automatic captions"
        ));
    }
}
