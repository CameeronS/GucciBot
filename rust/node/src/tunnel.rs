//! Managed `cloudflared` tunnel supervisor with exponential backoff and live URL publishing.

use std::{process::Stdio, time::Duration};

use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
    sync::{oneshot, watch},
    task::JoinHandle,
    time::{Instant, sleep},
};

const INITIAL_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(60);
const HEALTHY_RUN_THRESHOLD: Duration = Duration::from_secs(30);

/// How `guccibot-node` exposes its local HTTP/SSE port to remote peers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TunnelMode {
    /// Localhost only; do not spawn `cloudflared`.
    None,
    /// Ephemeral Cloudflare quick tunnel (`https://*.trycloudflare.com`).
    Quick,
    /// Persistent Cloudflare named tunnel authenticated with a tunnel token.
    Named { token: String },
}

/// Handle to a running (or disabled) tunnel supervisor task.
pub struct TunnelHandle {
    url_rx: watch::Receiver<Option<String>>,
    stop_tx: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
}

impl TunnelHandle {
    /// Returns a watch receiver whose value updates whenever the live tunnel URL changes.
    pub fn url_rx(&self) -> watch::Receiver<Option<String>> {
        self.url_rx.clone()
    }

    /// Returns the most recently observed tunnel URL, if any.
    pub fn current_url(&self) -> Option<String> {
        self.url_rx.borrow().clone()
    }

    /// Stops the tunnel supervisor and terminates any running `cloudflared` child process.
    pub async fn stop(mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for TunnelHandle {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// Spawns a supervised `cloudflared` tunnel pointing at `http://127.0.0.1:<local_port>`.
pub fn spawn_tunnel(mode: TunnelMode, local_port: u16) -> TunnelHandle {
    let (url_tx, url_rx) = watch::channel(None);
    if matches!(mode, TunnelMode::None) {
        return TunnelHandle { url_rx, stop_tx: None, task: None };
    }
    let (stop_tx, stop_rx) = oneshot::channel();
    let task = tokio::spawn(supervise_tunnel(mode, local_port, url_tx, stop_rx));
    TunnelHandle { url_rx, stop_tx: Some(stop_tx), task: Some(task) }
}

/// Extracts a `https://<subdomain>.trycloudflare.com` URL from a `cloudflared` stderr line.
pub fn parse_quick_tunnel_url(line: &str) -> Option<String> {
    const PREFIX: &str = "https://";
    const SUFFIX: &str = ".trycloudflare.com";

    let mut rest = line;
    while let Some(start) = rest.find(PREFIX) {
        let candidate = &rest[start..];
        let end = candidate
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, ':' | '/' | '.' | '-' | '_')))
            .unwrap_or(candidate.len());
        let url = candidate[..end].trim_end_matches('/');
        if let Some(host) = url.strip_prefix(PREFIX)
            && !host.contains('/')
            && let Some(sub) = host.strip_suffix(SUFFIX)
            && !sub.is_empty()
            && !sub.starts_with('-')
            && !sub.ends_with('-')
            && sub.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Some(url.to_string());
        }
        rest = &candidate[PREFIX.len()..];
    }
    None
}

async fn supervise_tunnel(
    mode: TunnelMode, local_port: u16, url_tx: watch::Sender<Option<String>>, mut stop_rx: oneshot::Receiver<()>,
) {
    let mut backoff = INITIAL_BACKOFF;

    loop {
        if stop_rx.try_recv().is_ok() {
            break;
        }

        let started_at = Instant::now();
        let mut cmd = build_command(&mode, local_port);
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);

        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) => {
                log::error!("Failed to spawn cloudflared: {err}. Retrying in {}s.", backoff.as_secs());
                tokio::select! {
                    _ = &mut stop_rx => break,
                    _ = sleep(backoff) => {}
                }
                backoff = (backoff * 2).min(MAX_BACKOFF);
                continue;
            }
        };

        let stderr = child.stderr.take();
        let is_quick = matches!(mode, TunnelMode::Quick);
        let url_tx_reader = url_tx.clone();
        let reader_task = stderr.map(|stderr| {
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if is_quick && let Some(url) = parse_quick_tunnel_url(&line) {
                        log::info!("Cloudflare quick tunnel ready: {url}");
                        let _ = url_tx_reader.send(Some(url));
                    } else {
                        log::debug!("cloudflared: {line}");
                    }
                }
            })
        });

        let stopped = tokio::select! {
            _ = &mut stop_rx => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                true
            }
            status = child.wait() => {
                match status {
                    Ok(code) => log::warn!("cloudflared exited with status {code}"),
                    Err(err) => log::warn!("cloudflared wait failed: {err}"),
                }
                false
            }
        };

        if let Some(reader) = reader_task {
            let _ = reader.await;
        }

        if is_quick {
            let _ = url_tx.send(None);
        }

        if stopped {
            break;
        }

        if started_at.elapsed() >= HEALTHY_RUN_THRESHOLD {
            backoff = INITIAL_BACKOFF;
        }
        log::info!("Restarting cloudflared in {}s...", backoff.as_secs());
        tokio::select! {
            _ = &mut stop_rx => break,
            _ = sleep(backoff) => {}
        }
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

fn build_command(mode: &TunnelMode, local_port: u16) -> Command {
    let mut cmd = Command::new("cloudflared");
    match mode {
        TunnelMode::None => {}
        TunnelMode::Quick => {
            cmd.args(["tunnel", "--url", &format!("http://127.0.0.1:{local_port}"), "--no-autoupdate"]);
        }
        TunnelMode::Named { token } => {
            cmd.args(["tunnel", "run", "--token", token]);
        }
    }
    cmd
}
