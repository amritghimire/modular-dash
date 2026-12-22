//! Bounded downloads and child-process extraction for PDFs and captions. Every request gets
//! its own temporary directory that is removed when the request ends, however it ends.

use std::path::PathBuf;
use std::time::Duration;

use modular_dash_plugins::child_process::run_bounded;
pub use modular_dash_plugins::work_dir::WorkDir;
use modular_dash_plugins::yt_dlp;
use tokio::process::Command;

pub const MAX_PAGE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_PDF_BYTES: usize = 25 * 1024 * 1024;
pub const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_VTT_BYTES: usize = 16 * 1024 * 1024;
const MAX_LOG_BYTES: usize = 256 * 1024;
const PDF_TIMEOUT: Duration = Duration::from_secs(60);
const CAPTION_TIMEOUT: Duration = Duration::from_secs(120);

pub async fn download(response: reqwest::Response, limit: usize) -> Result<Vec<u8>, String> {
    if response.content_length().is_some_and(|len| len > limit as u64) {
        return Err(format!("Response is larger than {} MB.", limit / (1024 * 1024)));
    }
    let mut response = response;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if chunk.len() > limit - body.len() {
            return Err(format!("Response is larger than {} MB.", limit / (1024 * 1024)));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub async fn download_text(response: reqwest::Response, limit: usize) -> Result<String, String> {
    download(response, limit)
        .await
        .map(|body| String::from_utf8_lossy(&body).into_owned())
}

async fn run_extractor(
    cmd: &mut Command,
    name: &str,
    timeout: Duration,
    stdout_limit: usize,
) -> Result<(Vec<u8>, Vec<u8>, std::process::ExitStatus), String> {
    run_bounded(cmd, name, timeout, stdout_limit, MAX_LOG_BYTES)
        .await
        .map_err(|e| e.to_string())
}

/// Extract text from a PDF with `pdftotext`, bounded by `MAX_TEXT_BYTES` and `PDF_TIMEOUT`.
pub async fn pdf_text(
    pdf: &[u8],
    prefix: &str,
    max_pages: Option<u32>,
    layout: bool,
) -> Result<String, String> {
    if pdf.len() > MAX_PDF_BYTES {
        return Err("The PDF is too large to analyze.".into());
    }
    let dir = WorkDir::create(prefix).map_err(|_| "Couldn't write the PDF temporarily.")?;
    let path = dir.path().join("input.pdf");
    tokio::fs::write(&path, pdf)
        .await
        .map_err(|_| "Couldn't write the PDF temporarily.")?;
    let mut cmd = Command::new("pdftotext");
    cmd.arg("-q");
    if let Some(pages) = max_pages {
        cmd.arg("-l").arg(pages.to_string());
    }
    if layout {
        cmd.arg("-layout");
    }
    cmd.arg(&path).arg("-");
    let (stdout, _, status) = run_extractor(&mut cmd, "pdftotext", PDF_TIMEOUT, MAX_TEXT_BYTES)
        .await
        .map_err(|e| {
            if e.contains("failed to spawn") {
                format!("pdftotext unavailable: {e}")
            } else {
                format!("pdftotext failed: {e}")
            }
        })?;
    if !status.success() {
        return Err("pdftotext couldn't read this PDF.".into());
    }
    Ok(String::from_utf8_lossy(&stdout).into_owned())
}

/// Fetch a YouTube video's captions (Nepali preferred, then English) with `yt-dlp` and return
/// the raw WebVTT. `id` must already be validated as `[A-Za-z0-9_-]{6,}`; the URL is rebuilt
/// from it so the child never sees a user-supplied host.
pub async fn youtube_vtt(id: &str) -> Result<String, String> {
    let canonical = format!("https://www.youtube.com/watch?v={id}");
    let dir = WorkDir::create("captions").map_err(|_| "Couldn't create a caption directory.")?;
    let out_tmpl = dir.path().join("s.%(ext)s");
    let mut cmd = Command::new("yt-dlp");
    cmd.args([
        "--skip-download",
        "--write-auto-subs",
        "--write-subs",
        "--sub-langs",
        "ne.*,en.*,en",
        "--sub-format",
        "vtt",
        "--no-playlist",
        "--no-warnings",
    ]);
    yt_dlp::add_access_args(&mut cmd, dir.path());
    cmd.arg("-o").arg(&out_tmpl).arg(&canonical);
    let (_, stderr, _) = run_extractor(&mut cmd, "yt-dlp", CAPTION_TIMEOUT, MAX_LOG_BYTES)
        .await
        .map_err(|e| {
            if e.contains("failed to spawn") {
                format!("yt-dlp unavailable: {e}")
            } else {
                format!("yt-dlp failed: {e}")
            }
        })?;
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir.path())
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("vtt"))
        .collect();
    files.sort_by_key(|p| {
        let s = p.to_string_lossy().to_lowercase();
        if s.contains(".ne") {
            0
        } else if s.contains(".en") {
            1
        } else {
            2
        }
    });
    let Some(file) = files.first() else {
        if yt_dlp::bot_check(&stderr) {
            return Err(yt_dlp::BOT_CHECK_MESSAGE.into());
        }
        return Err(format!(
            "No captions available for this session yet. {}",
            String::from_utf8_lossy(&stderr)
                .chars()
                .take(160)
                .collect::<String>()
        ));
    };
    let size = tokio::fs::metadata(file)
        .await
        .map(|m| m.len())
        .map_err(|_| "Couldn't read the captions file.")?;
    if size > MAX_VTT_BYTES as u64 {
        return Err("The captions file is too large to analyze.".into());
    }
    tokio::fs::read_to_string(file)
        .await
        .map_err(|_| "Couldn't read the captions file.".into())
}

/// Fetch a video's existing Nepali captions as plain text from Supadata.
pub async fn supadata_transcript(id: &str, key: &str) -> Result<String, String> {
    let response = reqwest::Client::new()
        .get("https://api.supadata.ai/v1/transcript")
        .query(&[
            ("url", format!("https://www.youtube.com/watch?v={id}").as_str()),
            ("lang", "ne"),
            ("text", "true"),
            // Never "auto": AI transcription costs 2 credits a minute of the 100 free a month.
            ("mode", "native"),
        ])
        .header("x-api-key", key)
        .timeout(CAPTION_TIMEOUT)
        .send()
        .await
        .map_err(|e| format!("Supadata, the backup caption service, didn't answer: {e}"))?;
    let status = response.status();
    let body = download(response, MAX_TEXT_BYTES).await?;
    supadata_text(status, &body)
}

fn supadata_text(status: reqwest::StatusCode, body: &[u8]) -> Result<String, String> {
    match status.as_u16() {
        200 => serde_json::from_slice::<serde_json::Value>(body)
            .ok()
            .and_then(|v| v["content"].as_str().map(str::to_string))
            .ok_or_else(|| "Supadata sent a transcript this server couldn't read.".into()),
        202 => Err("Supadata is still preparing the captions. Try again in a few minutes.".into()),
        206 => Err("No captions available for this session yet.".into()),
        401 => Err("Supadata rejected the API key. Check SUPADATA_API_KEY.".into()),
        code => Err(format!(
            "Supadata returned an error (HTTP {code}). The monthly free credits may be used up."
        )),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn response(body: Vec<u8>) -> reqwest::Response {
        reqwest::Response::from(http::Response::new(body))
    }

    fn leftover_dirs(prefix: &str) -> Vec<PathBuf> {
        let marker = format!("nepal-glance-{prefix}-");
        std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&marker)))
            .collect()
    }

    fn pdftotext_available() -> bool {
        std::process::Command::new("pdftotext").arg("-v").output().is_ok()
    }

    #[test]
    fn supadata_replies_become_text_or_a_reason() {
        let read = |code: u16, body: &str| {
            supadata_text(reqwest::StatusCode::from_u16(code).unwrap(), body.as_bytes())
        };
        assert_eq!(read(200, r#"{"lang":"ne","content":"सभामुख"}"#).unwrap(), "सभामुख");
        assert!(read(200, r#"{"content":[]}"#).is_err());
        assert!(read(202, r#"{"jobId":"x"}"#).unwrap_err().contains("still preparing"));
        assert!(read(206, "{}").unwrap_err().contains("No captions"));
        assert!(read(401, "{}").unwrap_err().contains("SUPADATA_API_KEY"));
        assert!(read(429, "{}").unwrap_err().contains("429"));
    }

    #[tokio::test]
    #[ignore = "needs SUPADATA_API_KEY and spends one credit"]
    async fn supadata_returns_a_real_sitting() {
        let key = std::env::var("SUPADATA_API_KEY").unwrap();
        let text = supadata_transcript("FGHHjkCbL1U", key.trim()).await.unwrap();
        assert!(text.contains("सभामुख") && text.chars().count() > 100_000);
    }

    #[tokio::test]
    async fn downloads_stop_once_the_limit_is_passed() {
        assert_eq!(download(response(vec![1; 16]), 16).await.unwrap().len(), 16);
        let error = download(response(vec![1; 17]), 16).await.unwrap_err();
        assert!(error.contains("larger than"), "{error}");
        let text = download_text(response(b"<html>ok".to_vec()), 16).await.unwrap();
        assert_eq!(text, "<html>ok");
    }

    #[test]
    fn work_dirs_are_unique_and_removed_on_drop() {
        let first = WorkDir::create("test-dir").unwrap();
        let second = WorkDir::create("test-dir").unwrap();
        assert_ne!(first.path(), second.path());
        assert!(first.path().is_dir() && second.path().is_dir());
        let (first_path, second_path) = (first.path().to_path_buf(), second.path().to_path_buf());
        drop(first);
        assert!(!first_path.exists() && second_path.is_dir());
        drop(second);
        assert!(!second_path.exists());
        assert!(leftover_dirs("test-dir").is_empty());
    }

    #[tokio::test]
    async fn parallel_malformed_pdfs_fail_and_clean_up() {
        if !pdftotext_available() {
            return;
        }
        let garbage = b"%PDF-1.7 this is not really a pdf".to_vec();
        let (a, b) = tokio::join!(
            pdf_text(&garbage, "test-pdf", Some(20), false),
            pdf_text(&garbage, "test-pdf", None, true)
        );
        assert_eq!(a.unwrap_err(), "pdftotext couldn't read this PDF.");
        assert_eq!(b.unwrap_err(), "pdftotext couldn't read this PDF.");
        assert!(leftover_dirs("test-pdf").is_empty());
    }

    #[tokio::test]
    async fn oversized_pdfs_are_refused_before_touching_disk() {
        let error = pdf_text(&vec![0; MAX_PDF_BYTES + 1], "test-big", None, false)
            .await
            .unwrap_err();
        assert_eq!(error, "The PDF is too large to analyze.");
        assert!(leftover_dirs("test-big").is_empty());
    }

    #[tokio::test]
    async fn slow_extractors_time_out_and_their_directory_is_removed() {
        let dir = WorkDir::create("test-slow").unwrap();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 30"]).current_dir(dir.path());
        let error = run_extractor(&mut cmd, "sleeper", Duration::from_millis(200), 1024)
            .await
            .unwrap_err();
        assert!(error.contains("sleeper timed out"), "{error}");
        let path = dir.path().to_path_buf();
        drop(dir);
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn cancelled_extraction_removes_its_directory() {
        let task = tokio::spawn(async {
            let dir = WorkDir::create("test-cancel").unwrap();
            let path = dir.path().to_path_buf();
            let mut cmd = Command::new("sh");
            cmd.args(["-c", "sleep 30"]);
            let _ = run_extractor(&mut cmd, "sleeper", Duration::from_secs(30), 1024).await;
            path
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(leftover_dirs("test-cancel").len(), 1);
        task.abort();
        let _ = task.await;
        assert!(leftover_dirs("test-cancel").is_empty());
    }
}
