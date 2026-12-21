//! Headless GucciBot node daemon: HTTP/SSE JSON-RPC server, sync ledger host, and managed `cloudflared` tunnel.

pub mod config;
pub mod server;
pub mod tunnel;
