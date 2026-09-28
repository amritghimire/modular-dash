//! Run a child process with a deadline and bounded captured output. The child is killed when
//! the deadline passes, when either stream exceeds its limit, or when the caller's future is
//! dropped, so a request can never leave an orphan behind or buffer unlimited output.

use std::{process::Stdio, time::Duration};

use tokio::{io::AsyncReadExt, process::Command};

#[cfg(unix)]
struct GroupKill(Option<u32>);

#[cfg(unix)]
impl GroupKill {
    fn kill(&mut self) {
        if let Some(pid) = self.0.take() {
            // The child is the leader of a new process group. A negative PID reaches its workers.
            unsafe { libc::kill(-(pid as i32), libc::SIGKILL) };
        }
    }
}

#[cfg(unix)]
impl Drop for GroupKill {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(target_os = "linux")]
fn set_child_oom_score() -> std::io::Result<()> {
    const PATH: &[u8] = b"/proc/self/oom_score_adj\0";
    const SCORE: &[u8] = b"500";
    // pre_exec runs after fork: only async-signal-safe libc calls are allowed here.
    let fd = unsafe { libc::open(PATH.as_ptr().cast(), libc::O_WRONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let written = unsafe { libc::write(fd, SCORE.as_ptr().cast(), SCORE.len()) };
    let error = if written == SCORE.len() as isize {
        None
    } else {
        Some(std::io::Error::last_os_error())
    };
    unsafe { libc::close(fd) };
    error.map_or(Ok(()), Err)
}

pub async fn run_bounded(
    cmd: &mut Command,
    name: &str,
    timeout: Duration,
    stdout_limit: usize,
    stderr_limit: usize,
) -> anyhow::Result<(Vec<u8>, Vec<u8>, std::process::ExitStatus)> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    {
        cmd.process_group(0);
        #[cfg(target_os = "linux")]
        unsafe {
            cmd.pre_exec(set_child_oom_score);
        }
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| anyhow::anyhow!("failed to spawn {name} (is the binary on PATH?): {e}"))?;
    #[cfg(unix)]
    let mut group = GroupKill(child.id());
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");

    let result = tokio::time::timeout(timeout, async {
        tokio::try_join!(
            read_bounded(stdout, stdout_limit, name, "stdout"),
            read_bounded(stderr, stderr_limit, name, "stderr"),
            async { child.wait().await.map_err(anyhow::Error::from) },
        )
    })
    .await;

    match result {
        Ok(Ok(output)) => {
            #[cfg(unix)]
            group.kill();
            Ok(output)
        }
        Ok(Err(error)) => {
            #[cfg(unix)]
            group.kill();
            let _ = child.start_kill();
            let _ = child.wait().await;
            Err(error)
        }
        Err(_) => {
            #[cfg(unix)]
            group.kill();
            let _ = child.start_kill();
            let _ = child.wait().await;
            anyhow::bail!("{name} timed out after {timeout:?}")
        }
    }
}

async fn read_bounded(
    mut stream: impl tokio::io::AsyncRead + Unpin,
    limit: usize,
    name: &str,
    stream_name: &str,
) -> anyhow::Result<Vec<u8>> {
    let mut output = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let count = stream.read(&mut chunk).await?;
        if count == 0 {
            return Ok(output);
        }
        if count > limit - output.len() {
            anyhow::bail!("{name} {stream_name} exceeded {limit} bytes");
        }
        output.extend_from_slice(&chunk[..count]);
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
        std::env::temp_dir().join(format!("bounded-child-{}-{nanos}.pid", std::process::id()))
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
        .expect("child survived request");
    }

    #[tokio::test]
    async fn timeout_kills_and_reaps_child() {
        let path = pid_file();
        let result = run_bounded(
            &mut sleeping_child(&path),
            "sleeper",
            Duration::from_secs(1),
            1024,
            1024,
        )
        .await;
        assert!(result.unwrap_err().to_string().contains("sleeper timed out after 1s"));
        assert_child_stopped(child_pid(&path).await).await;
        tokio::fs::remove_file(path).await.unwrap();
    }

    #[tokio::test]
    async fn cancelled_request_kills_child() {
        let path = pid_file();
        let child_path = path.clone();
        let task = tokio::spawn(async move {
            run_bounded(
                &mut sleeping_child(&child_path),
                "sleeper",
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
        let error = run_bounded(&mut cmd, "printer", Duration::from_secs(2), 8, 1024)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("printer stdout exceeded 8 bytes"));
        assert_child_stopped(child_pid(&path).await).await;
        tokio::fs::remove_file(path).await.unwrap();
    }

    fn grandchild(path: &std::path::Path) -> Command {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 30 & echo $! > \"$1\"; wait", "sh"])
            .arg(path);
        cmd
    }

    #[tokio::test]
    async fn timeout_kills_grandchild() {
        let path = pid_file();
        let result = run_bounded(
            &mut grandchild(&path),
            "grandchild",
            Duration::from_millis(200),
            1024,
            1024,
        )
        .await;
        assert!(result.unwrap_err().to_string().contains("timed out"));
        assert_child_stopped(child_pid(&path).await).await;
        tokio::fs::remove_file(path).await.unwrap();
    }

    #[tokio::test]
    async fn cancelled_request_kills_grandchild() {
        let path = pid_file();
        let child_path = path.clone();
        let task = tokio::spawn(async move {
            run_bounded(
                &mut grandchild(&child_path),
                "grandchild",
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

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn child_has_higher_oom_score() {
        let path = pid_file();
        let child_path = path.clone();
        let task = tokio::spawn(async move {
            run_bounded(
                &mut sleeping_child(&child_path),
                "sleeper",
                Duration::from_secs(30),
                1024,
                1024,
            )
            .await
        });
        let pid = child_pid(&path).await;
        let score = tokio::fs::read_to_string(format!("/proc/{pid}/oom_score_adj"))
            .await
            .unwrap();
        assert_eq!(score.trim(), "500");
        task.abort();
        let _ = task.await;
        tokio::fs::remove_file(path).await.unwrap();
    }
}
