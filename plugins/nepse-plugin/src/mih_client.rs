//! Thin wrapper around the standalone `mih` binary. Runs `mih prepare … --json`
//! as a subprocess and deserializes the report. The binary is embedded in the
//! image (see the Dockerfile `mih-builder` stage) and must be on PATH.

use std::{process::Stdio, time::Duration};

use tokio::{io::AsyncReadExt, process::Command};

use crate::models::{IntelligenceReport, MarketPulse};

const MIH_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_STDOUT_BYTES: usize = 8 * 1024 * 1024;
const MAX_STDERR_BYTES: usize = 256 * 1024;

/// Invoke `mih <args> --json` and parse the resulting IntelligenceReport.
/// `provider_mode` is forwarded as `MIH_PROVIDER_MODE` ("live" or "demo").
pub async fn run_mih(args: &[&str], provider_mode: &str) -> anyhow::Result<IntelligenceReport> {
    run_mih_json(args, provider_mode, &[]).await
}

/// As `run_mih`, with extra environment for the subprocess. Used to hand `mih`
/// the index history it cannot fetch for itself.
pub async fn run_mih_with_env(
    args: &[&str],
    provider_mode: &str,
    env: &[(&str, String)],
) -> anyhow::Result<IntelligenceReport> {
    run_mih_json(args, provider_mode, env).await
}

/// Run any `mih` subcommand and hand back the raw JSON.
///
/// `backtest` and `store status` do not produce an `IntelligenceReport`, so they cannot go
/// through `run_mih`.
pub async fn run_mih_value(
    args: &[&str],
    provider_mode: &str,
) -> anyhow::Result<serde_json::Value> {
    run_mih_json(args, provider_mode, &[]).await
}

/// Invoke `mih prepare pulse --json` and parse the MarketPulse payload.
pub async fn run_mih_pulse(provider_mode: &str) -> anyhow::Result<MarketPulse> {
    run_mih_json(&["prepare", "pulse", "--json"], provider_mode, &[]).await
}

async fn run_mih_json<T: serde::de::DeserializeOwned>(
    args: &[&str],
    provider_mode: &str,
    env: &[(&str, String)],
) -> anyhow::Result<T> {
    let mut cmd = Command::new("mih");
    cmd.args(args).env("MIH_PROVIDER_MODE", provider_mode);
    for (key, value) in env {
        cmd.env(key, value);
    }

    // trim / rebalance / --deep fetch per-holding history (rate-limited to
    // 0.5 req/s), so a book of ~20+ names needs far longer than the default.
    let slow = args
        .iter()
        .any(|a| *a == "--deep" || *a == "trim" || *a == "rebalance" || *a == "backtest");
    let timeout = if slow {
        Duration::from_secs(300)
    } else {
        MIH_TIMEOUT
    };
    let (stdout, stderr, status) =
        run_command(&mut cmd, timeout, MAX_STDOUT_BYTES, MAX_STDERR_BYTES).await?;

    if !status.success() {
        anyhow::bail!(
            "mih {:?} exited with {}: {}",
            args,
            status,
            String::from_utf8_lossy(&stderr).trim()
        );
    }

    serde_json::from_slice::<T>(&stdout).map_err(|e| {
        // MIH exits 0 and prints a plain-English line for some refusals ("Unknown signal
        // 'x'. Available: ..."), which is genuinely the most useful thing to show. Reporting
        // only the parse failure hid that guidance behind a message about JSON.
        let stdout = String::from_utf8_lossy(&stdout);
        let first = stdout
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim();
        if !first.is_empty() && !first.starts_with(['{', '[']) {
            anyhow::anyhow!("{first}")
        } else {
            anyhow::anyhow!("failed to parse mih JSON output: {e}")
        }
    })
}

async fn run_command(
    cmd: &mut Command,
    timeout: Duration,
    stdout_limit: usize,
    stderr_limit: usize,
) -> anyhow::Result<(Vec<u8>, Vec<u8>, std::process::ExitStatus)> {
    // Dropping this future on request cancellation must stop the child too.
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| anyhow::anyhow!("failed to spawn mih (is the binary on PATH?): {e}"))?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");

    let result = tokio::time::timeout(timeout, async {
        tokio::try_join!(
            read_bounded(stdout, stdout_limit, "stdout"),
            read_bounded(stderr, stderr_limit, "stderr"),
            async { child.wait().await.map_err(anyhow::Error::from) },
        )
    })
    .await;

    match result {
        Ok(Ok(output)) => Ok(output),
        Ok(Err(error)) => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            Err(error)
        }
        Err(_) => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            anyhow::bail!("mih timed out after {timeout:?}")
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{path::PathBuf, time::SystemTime};

    fn pid_file() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("mih-child-{}-{nanos}.pid", std::process::id()))
    }

    fn sleeping_child(path: &std::path::Path) -> Command {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo $$ > \"$1\"; exec sleep 30", "sh"])
            .arg(path);
        cmd
    }

    async fn child_pid(path: &std::path::Path) -> u32 {
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Ok(contents) = tokio::fs::read_to_string(path).await {
                    return contents.trim().parse().unwrap();
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("child did not write its PID")
    }

    async fn assert_child_stopped(pid: u32) {
        tokio::time::timeout(Duration::from_secs(2), async {
            while std::process::Command::new("kill")
                .args(["-0", &pid.to_string()])
                .output()
                .unwrap()
                .status
                .success()
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("mih child survived request");
    }

    #[tokio::test]
    async fn timeout_kills_and_reaps_child() {
        let path = pid_file();
        let result = run_command(
            &mut sleeping_child(&path),
            Duration::from_secs(1),
            1024,
            1024,
        )
        .await;
        assert!(result.unwrap_err().to_string().contains("1s"));
        assert_child_stopped(child_pid(&path).await).await;
        tokio::fs::remove_file(path).await.unwrap();
    }

    #[tokio::test]
    async fn cancelled_request_kills_child() {
        let path = pid_file();
        let child_path = path.clone();
        let task = tokio::spawn(async move {
            run_command(
                &mut sleeping_child(&child_path),
                Duration::from_secs(30),
                1024,
                1024,
            )
            .await
        });
        let pid = child_pid(&path).await;
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert_child_stopped(pid).await;
        tokio::fs::remove_file(path).await.unwrap();
    }

    #[tokio::test]
    async fn output_limit_kills_child() {
        let path = pid_file();
        let mut cmd = Command::new("sh");
        cmd.args([
            "-c",
            "echo $$ > \"$1\"; printf 123456789; exec sleep 30",
            "sh",
        ])
        .arg(&path);
        let error = run_command(&mut cmd, Duration::from_secs(2), 8, 1024)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("stdout exceeded 8 bytes"));
        assert_child_stopped(child_pid(&path).await).await;
        tokio::fs::remove_file(path).await.unwrap();
    }
}

async fn read_bounded(
    mut stream: impl tokio::io::AsyncRead + Unpin,
    limit: usize,
    name: &str,
) -> anyhow::Result<Vec<u8>> {
    let mut output = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let count = stream.read(&mut chunk).await?;
        if count == 0 {
            return Ok(output);
        }
        if count > limit - output.len() {
            anyhow::bail!("mih {name} exceeded {limit} bytes");
        }
        output.extend_from_slice(&chunk[..count]);
    }
}
