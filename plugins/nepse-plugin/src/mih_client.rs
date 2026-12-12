//! Thin wrapper around the standalone `mih` binary. Runs `mih prepare … --json`
//! as a subprocess and deserializes the report. The binary is embedded in the
//! image (see the Dockerfile `mih-builder` stage) and must be on PATH.

use std::time::Duration;

use modular_dash_plugins::child_process::run_bounded;
use modular_dash_plugins::work_limits::MihPermit;
use tokio::process::Command;

use crate::models::{IntelligenceReport, MarketPulse};

const MIH_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_STDOUT_BYTES: usize = 8 * 1024 * 1024;
const MAX_STDERR_BYTES: usize = 256 * 1024;

/// Invoke `mih <args> --json` and parse the resulting IntelligenceReport.
/// `provider_mode` is forwarded as `MIH_PROVIDER_MODE` ("live" or "demo").
pub async fn run_mih(permit: &MihPermit, args: &[&str], provider_mode: &str) -> anyhow::Result<IntelligenceReport> {
    run_mih_json(permit, args, provider_mode, &[]).await
}

/// As `run_mih`, with extra environment for the subprocess. Used to hand `mih`
/// the index history it cannot fetch for itself.
pub async fn run_mih_with_env(
    permit: &MihPermit,
    args: &[&str],
    provider_mode: &str,
    env: &[(&str, String)],
) -> anyhow::Result<IntelligenceReport> {
    run_mih_json(permit, args, provider_mode, env).await
}

/// Run any `mih` subcommand and hand back the raw JSON.
///
/// `backtest` and `store status` do not produce an `IntelligenceReport`, so they cannot go
/// through `run_mih`.
pub async fn run_mih_value(
    permit: &MihPermit,
    args: &[&str],
    provider_mode: &str,
) -> anyhow::Result<serde_json::Value> {
    run_mih_json(permit, args, provider_mode, &[]).await
}

/// Invoke `mih prepare pulse --json` and parse the MarketPulse payload.
pub async fn run_mih_pulse(permit: &MihPermit, provider_mode: &str) -> anyhow::Result<MarketPulse> {
    run_mih_json(permit, &["prepare", "pulse", "--json"], provider_mode, &[]).await
}

async fn run_mih_json<T: serde::de::DeserializeOwned>(
    _permit: &MihPermit,
    args: &[&str],
    provider_mode: &str,
    env: &[(&str, String)],
) -> anyhow::Result<T> {
    let timeout = timeout_for(args);
    let mut cmd = Command::new("mih");
    cmd.args(args).env("MIH_PROVIDER_MODE", provider_mode);
    for (key, value) in env {
        cmd.env(key, value);
    }

    let (stdout, stderr, status) =
        run_bounded(&mut cmd, "mih", timeout, MAX_STDOUT_BYTES, MAX_STDERR_BYTES).await?;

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

fn timeout_for(args: &[&str]) -> Duration {
    // The daily store sync walks every stored symbol at Merolagani's 0.5 req/s.
    if args.starts_with(&["store", "sync"]) {
        return Duration::from_secs(900);
    }
    // trim / rebalance / --deep fetch per-holding history (rate-limited to
    // 0.5 req/s), so a book of ~20+ names needs far longer than the default.
    // `prepare stock` downloads the whole-market floorsheet (~150 pages) when MIH's 15-minute
    // copy is stale. From the VM that alone passed 60 s, and a killed run saves no copy, so every
    // later stock timed out too.
    let slow = args
        .iter()
        .any(|a| *a == "--deep" || *a == "trim" || *a == "rebalance" || *a == "monthly" || *a == "backtest" || *a == "holding-snapshot")
        || args.starts_with(&["prepare", "stock"]);
    if slow {
        Duration::from_secs(300)
    } else {
        MIH_TIMEOUT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_sync_gets_the_longest_budget() {
        assert_eq!(timeout_for(&["store", "sync", "--days", "10"]), Duration::from_secs(900));
        assert_eq!(timeout_for(&["prepare", "rebalance", "--json"]), Duration::from_secs(300));
        assert_eq!(timeout_for(&["prepare", "monthly", "--topup", "30000"]), Duration::from_secs(300));
        assert_eq!(timeout_for(&["prepare", "eod", "--json"]), MIH_TIMEOUT);
        assert_eq!(timeout_for(&["store", "status", "--json"]), MIH_TIMEOUT);
    }
}
