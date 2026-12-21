//! CLI entrypoint for `guccibot-node` headless daemon.

use std::{
    env,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::Duration,
};

use guccibot_core::{
    client::T3Client,
    direct::{
        antigravity::Antigravity,
        claude::Claude,
        codex::Codex,
        search_path,
        threads::{Direct, Limits},
    },
    environments::{Auth, ConnectClient, HeartbeatRequest, PairRequest, sha256_hex},
    provider::Provider,
};
use guccibot_node::{
    config::{DEFAULT_PORT, NodeIdentity, default_data_dir, load_or_create_ledger},
    server::{NodeStateBuilder, start_server},
    tunnel::{TunnelMode, spawn_tunnel},
};
use jiff::Timestamp;
use tokio::time::sleep;

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);

enum Command {
    Serve { port: u16, data_dir: PathBuf, name: Option<String>, connect_url: Option<String>, tunnel: TunnelMode },
    Pair { data_dir: PathBuf, connect_url: Option<String>, tunnel_url: Option<String> },
    Status { data_dir: PathBuf },
    Help,
    Version,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let command = match parse_args(&args) {
        Ok(cmd) => cmd,
        Err(msg) => {
            eprintln!("error: {msg}\n");
            print_usage();
            return ExitCode::from(2);
        }
    };

    let result = match command {
        Command::Serve { port, data_dir, name, connect_url, tunnel } => {
            run_serve(port, data_dir, name, connect_url, tunnel).await
        }
        Command::Pair { data_dir, connect_url, tunnel_url } => run_pair(data_dir, connect_url, tunnel_url).await,
        Command::Status { data_dir } => run_status(data_dir).await,
        Command::Help => {
            print_usage();
            Ok(())
        }
        Command::Version => {
            println!("guccibot-node {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn parse_args(args: &[String]) -> Result<Command, String> {
    let Some(sub) = args.first().map(String::as_str) else {
        return Ok(Command::Help);
    };
    match sub {
        "-h" | "--help" | "help" => Ok(Command::Help),
        "-V" | "--version" | "version" => Ok(Command::Version),
        "serve" => parse_serve(&args[1..]),
        "pair" => parse_pair(&args[1..]),
        "status" => parse_status(&args[1..]),
        other => Err(format!("unknown subcommand `{other}`")),
    }
}

fn parse_serve(args: &[String]) -> Result<Command, String> {
    let mut port = DEFAULT_PORT;
    let mut data_dir = default_data_dir();
    let mut name = None;
    let mut connect_url = None;
    let mut tunnel_kind = "none".to_string();
    let mut tunnel_token = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--port" => {
                let val = next_arg(args, &mut i, "--port")?;
                port = val.parse::<u16>().map_err(|_| format!("invalid port `{val}`"))?;
            }
            "--data-dir" => {
                data_dir = PathBuf::from(next_arg(args, &mut i, "--data-dir")?);
            }
            "--name" => {
                name = Some(next_arg(args, &mut i, "--name")?);
            }
            "--connect-url" => {
                connect_url = Some(next_arg(args, &mut i, "--connect-url")?);
            }
            "--tunnel" => {
                tunnel_kind = next_arg(args, &mut i, "--tunnel")?;
            }
            "--tunnel-token" => {
                tunnel_token = Some(next_arg(args, &mut i, "--tunnel-token")?);
            }
            "-h" | "--help" => return Ok(Command::Help),
            other => return Err(format!("unknown flag `{other}` for `serve`")),
        }
        i += 1;
    }

    let tunnel = if let Some(token) = tunnel_token.filter(|t| !t.trim().is_empty()) {
        TunnelMode::Named { token }
    } else {
        match tunnel_kind.as_str() {
            "none" => TunnelMode::None,
            "quick" => TunnelMode::Quick,
            other => return Err(format!("invalid --tunnel value `{other}` (expected `quick` or `none`)")),
        }
    };

    Ok(Command::Serve { port, data_dir, name, connect_url, tunnel })
}

fn parse_pair(args: &[String]) -> Result<Command, String> {
    let mut data_dir = default_data_dir();
    let mut connect_url = None;
    let mut tunnel_url = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" => {
                data_dir = PathBuf::from(next_arg(args, &mut i, "--data-dir")?);
            }
            "--connect-url" => {
                connect_url = Some(next_arg(args, &mut i, "--connect-url")?);
            }
            "--tunnel-url" => {
                tunnel_url = Some(next_arg(args, &mut i, "--tunnel-url")?);
            }
            "-h" | "--help" => return Ok(Command::Help),
            other => return Err(format!("unknown flag `{other}` for `pair`")),
        }
        i += 1;
    }

    Ok(Command::Pair { data_dir, connect_url, tunnel_url })
}

fn parse_status(args: &[String]) -> Result<Command, String> {
    let mut data_dir = default_data_dir();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" => {
                data_dir = PathBuf::from(next_arg(args, &mut i, "--data-dir")?);
            }
            "-h" | "--help" => return Ok(Command::Help),
            other => return Err(format!("unknown flag `{other}` for `status`")),
        }
        i += 1;
    }
    Ok(Command::Status { data_dir })
}

fn next_arg(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index).cloned().ok_or_else(|| format!("missing value for `{flag}`"))
}

fn print_usage() {
    eprintln!(
        "\
guccibot-node {} — Headless GucciBot daemon

USAGE:
    guccibot-node serve [OPTIONS]
    guccibot-node pair [OPTIONS]
    guccibot-node status [OPTIONS]

SERVE OPTIONS:
    --port <u16>                Local bind port (default: {DEFAULT_PORT}, 0 for ephemeral)
    --data-dir <path>           State directory (default: platform data dir)
    --name <label>              Display name for this computer
    --connect-url <url>         Connect directory Worker URL for heartbeats
    --tunnel <quick|none>       Cloudflare tunnel mode (default: none)
    --tunnel-token <token>      Cloudflare named tunnel token (overrides --tunnel)

PAIR OPTIONS:
    --connect-url <url>         Connect directory Worker URL (required if not saved)
    --data-dir <path>           State directory
    --tunnel-url <url>          Public tunnel URL to advertise (default: local URL)

STATUS OPTIONS:
    --data-dir <path>           State directory",
        env!("CARGO_PKG_VERSION")
    );
}

// MARK: Subcommand implementations

async fn run_serve(
    port: u16, data_dir: PathBuf, name: Option<String>, connect_url: Option<String>, tunnel_mode: TunnelMode,
) -> Result<(), String> {
    let mut identity =
        NodeIdentity::load_or_create(&data_dir, name).map_err(|err| format!("failed to load node identity: {err}"))?;
    if let Some(url) = connect_url {
        identity.connect_url = Some(url);
    }

    let ledger = load_or_create_ledger(&data_dir, &identity.id).map_err(|err| format!("failed to load ledger: {err}"))?;
    let (provider, runners) = build_local_provider(&data_dir).await?;

    let state = NodeStateBuilder::new(identity.id.clone(), identity.name.clone(), identity.secret.clone(), provider, ledger)
        .runners(runners.clone())
        .data_dir(data_dir.clone())
        .build();

    let bind_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    let server = start_server(bind_addr, state).await.map_err(|err| format!("failed to bind {bind_addr}: {err}"))?;
    let bound_port = server.addr().port();

    identity.port = bound_port;
    identity.save(&data_dir).map_err(|err| format!("failed to save node identity: {err}"))?;

    println!("guccibot-node {} listening on {}", env!("CARGO_PKG_VERSION"), server.url());
    println!("  environment id: {}", identity.id);
    println!("  name:           {}", identity.name);
    println!("  data dir:       {}", data_dir.display());
    println!("  runners:        {}", if runners.is_empty() { "(none detected)".to_string() } else { runners.join(", ") });

    let tunnel = spawn_tunnel(tunnel_mode, bound_port);
    let mut url_rx = tunnel.url_rx();

    let tunnel_tracker = {
        let data_dir = data_dir.clone();
        let mut stored_identity = identity.clone();
        let mut tracker_rx = tunnel.url_rx();
        tokio::spawn(async move {
            loop {
                if let Some(live_url) = tracker_rx.borrow().clone()
                    && stored_identity.tunnel_url.as_deref() != Some(live_url.as_str())
                {
                    println!("  tunnel url:     {live_url}");
                    stored_identity.tunnel_url = Some(live_url);
                    let _ = stored_identity.save(&data_dir);
                }
                if tracker_rx.changed().await.is_err() {
                    break;
                }
            }
        })
    };

    let heartbeat_task = identity.connect_url.clone().map(|connect_url| {
        let data_dir = data_dir.clone();
        let identity = identity.clone();
        let runners = runners.clone();
        let local_url = server.url();
        tokio::spawn(async move {
            let client = ConnectClient::new(connect_url, Auth::new(identity.id.clone(), identity.secret.clone()));
            let mut stored_identity = identity;
            loop {
                let advertised_url = url_rx.borrow().clone().unwrap_or_else(|| local_url.clone());
                let req = HeartbeatRequest {
                    environment_id: stored_identity.id.clone(),
                    tunnel_url: advertised_url,
                    runners: runners.clone(),
                    name: Some(stored_identity.name.clone()),
                };
                match client.heartbeat(&req).await {
                    Ok(peers) => {
                        stored_identity.peers = peers;
                        let _ = stored_identity.save(&data_dir);
                    }
                    Err(err) => {
                        log::warn!("Connect heartbeat failed: {err}");
                    }
                }
                tokio::select! {
                    _ = sleep(HEARTBEAT_INTERVAL) => {}
                    changed = url_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                    }
                }
            }
        })
    });

    wait_for_shutdown_signal().await;
    println!("\nShutting down guccibot-node...");

    tunnel_tracker.abort();
    if let Some(task) = heartbeat_task {
        task.abort();
    }
    tunnel.stop().await;
    server.shutdown().await.map_err(|err| format!("server shutdown error: {err}"))?;
    Ok(())
}

async fn run_pair(data_dir: PathBuf, connect_url: Option<String>, tunnel_url: Option<String>) -> Result<(), String> {
    let mut identity =
        NodeIdentity::load_or_create(&data_dir, None).map_err(|err| format!("failed to load node identity: {err}"))?;
    let connect_url = connect_url
        .or_else(|| identity.connect_url.clone())
        .ok_or_else(|| "missing --connect-url (pass it explicitly or run `serve --connect-url` first)".to_string())?;
    identity.connect_url = Some(connect_url.clone());
    identity.save(&data_dir).map_err(|err| format!("failed to save node identity: {err}"))?;

    let runners = detect_runners().await;
    let advertised_url =
        tunnel_url.or_else(|| identity.tunnel_url.clone()).unwrap_or_else(|| format!("http://127.0.0.1:{}", identity.port));
    let client = ConnectClient::new(connect_url, Auth::new(identity.id.clone(), identity.secret.clone()));
    let pair = client
        .create_pair(&PairRequest {
            environment_id: identity.id.clone(),
            name: identity.name.clone(),
            tunnel_url: advertised_url.clone(),
            secret_hash: sha256_hex(identity.secret.as_bytes()),
            secret: Some(identity.secret.clone()),
            runners,
        })
        .await
        .map_err(|err| err.to_string())?;

    let expiry = Timestamp::from_second(pair.expires_at).map(|ts| ts.to_string()).unwrap_or_else(|_| pair.expires_at.to_string());
    println!("Pairing code: {}", pair.code);
    println!("Tunnel URL:   {advertised_url}");
    println!("Expires at:   {expiry}");
    Ok(())
}

async fn run_status(data_dir: PathBuf) -> Result<(), String> {
    let identity = match NodeIdentity::load(&data_dir) {
        Ok(id) => id,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            println!("No guccibot-node identity found in {}", data_dir.display());
            println!("Run `guccibot-node serve` to initialize this node.");
            return Ok(());
        }
        Err(err) => return Err(format!("failed to read node identity: {err}")),
    };

    println!("Environment ID: {}", identity.id);
    println!("Name:           {}", identity.name);
    println!("Data dir:       {}", data_dir.display());
    println!("Local port:     {}", identity.port);
    println!("Connect URL:    {}", identity.connect_url.as_deref().unwrap_or("(not configured)"));

    if identity.peers.is_empty() {
        println!("Paired peers:   (none)");
    } else {
        println!("Paired peers ({}):", identity.peers.len());
        for peer in &identity.peers {
            let state = if peer.online { "online" } else { "offline" };
            println!("  - {} ({}) [{}] {}", peer.name, peer.environment_id, state, peer.tunnel_url);
        }
    }

    let health_url = format!("http://127.0.0.1:{}/health", identity.port);
    let client = reqwest::Client::builder().timeout(Duration::from_secs(2)).build().map_err(|e| e.to_string())?;
    match client.get(&health_url).send().await {
        Ok(resp) if resp.status().is_success() => println!("Local server:   healthy ({health_url})"),
        Ok(resp) => println!("Local server:   unhealthy (HTTP {} from {health_url})", resp.status().as_u16()),
        Err(_) => println!("Local server:   not running ({health_url})"),
    }

    Ok(())
}

async fn build_local_provider(data_dir: &Path) -> Result<(Arc<dyn Provider>, Vec<String>), String> {
    // `Direct` only invokes `t3` for non-direct threads; on headless Linux VMs without T3 Code installed,
    // fall back to the current executable path as a placeholder so Direct agents still run natively.
    let t3 = T3Client::new(None)
        .or_else(|_| T3Client::new(env::current_exe().ok()))
        .map_err(|err| format!("failed to initialize local provider: {err}"))?;
    let direct = Direct::idle(t3, &data_dir.join("direct"), Limits::default());
    let path = search_path().await;
    let mut runners = Vec::new();

    if let Ok(claude) = Claude::new(None, path.clone()) {
        direct.use_agent(Arc::new(claude));
        runners.push("claude".to_string());
    }
    if let Ok(codex) = Codex::new(None, path.clone()) {
        direct.use_agent(Arc::new(codex));
        runners.push("codex".to_string());
    }
    if let Ok(ag) = Antigravity::new(None, path) {
        direct.use_agent(Arc::new(ag));
        runners.push("antigravity".to_string());
    }

    Ok((direct, runners))
}

async fn detect_runners() -> Vec<String> {
    let path = search_path().await;
    let mut runners = Vec::new();
    if Claude::new(None, path.clone()).is_ok() {
        runners.push("claude".to_string());
    }
    if Codex::new(None, path.clone()).is_ok() {
        runners.push("codex".to_string());
    }
    if Antigravity::new(None, path).is_ok() {
        runners.push("antigravity".to_string());
    }
    runners
}

async fn wait_for_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut sigterm = signal(SignalKind::terminate()).ok();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = async {
                if let Some(ref mut s) = sigterm {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
