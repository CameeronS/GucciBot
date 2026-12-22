//! Cross-machine environments, HMAC-SHA256 request authentication, pairing via Connect, and SSE event payloads.

use std::{
    fmt,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{Error, Result, client::Snapshot, rounds::Outcome};

/// HTTP header carrying the caller's environment identifier.
pub const HEADER_ENV: &str = "X-Gucci-Env";
/// HTTP header carrying the Unix timestamp (seconds) when the request was signed.
pub const HEADER_TS: &str = "X-Gucci-Ts";
/// HTTP header carrying a per-request nonce.
pub const HEADER_NONCE: &str = "X-Gucci-Nonce";
/// HTTP header carrying the HMAC-SHA256 signature.
pub const HEADER_SIG: &str = "X-Gucci-Sig";
/// Maximum allowed clock skew in seconds when verifying signed requests.
pub const MAX_CLOCK_SKEW_SECS: i64 = 300;
/// How long another computer has for an answer. Without a limit, one that's asleep would keep the user waiting.
pub(crate) const PATIENCE: Duration = Duration::from_secs(15);

const NOT_CONNECT: &str = "That address isn't a Connect server. Check it and try again.";

/// Why a linked computer can't be used now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trouble {
    Unreachable,
    /// It's there, but doesn't accept the secret.
    Refused,
}

impl From<&Error> for Trouble {
    fn from(error: &Error) -> Self {
        if matches!(error, Error::Refused(_)) { Self::Refused } else { Self::Unreachable }
    }
}

/// Another of the user's machines, including the shared secret used to authenticate requests.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Environment {
    pub id: String,
    pub name: String,
    pub url: String,
    pub secret: String,
    #[serde(default)]
    pub runners: Vec<String>,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub last_seen: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u32>,
    /// Only as of now, so it isn't saved.
    #[serde(skip)]
    pub trouble: Option<Trouble>,
}

/// Leaves out the secret.
impl fmt::Debug for Environment {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.summary().fmt(f)
    }
}

impl Environment {
    /// Public view of this environment with its secret omitted, safe to send to the UI.
    pub fn summary(&self) -> EnvironmentSummary {
        EnvironmentSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            url: self.url.clone(),
            runners: self.runners.clone(),
            online: self.online,
            last_seen: self.last_seen,
            latency_ms: self.latency_ms,
            trouble: self.trouble,
        }
    }
}

/// Public view of an [`Environment`] with its secret excluded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentSummary {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub runners: Vec<String>,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub last_seen: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u32>,
    /// None while it works, and until the app has looked.
    #[serde(default)]
    pub trouble: Option<Trouble>,
}

impl From<&Environment> for EnvironmentSummary {
    fn from(env: &Environment) -> Self {
        env.summary()
    }
}

impl From<Environment> for EnvironmentSummary {
    fn from(env: Environment) -> Self {
        env.summary()
    }
}

/// RFC 2104 HMAC-SHA256 using `sha2::Sha256`.
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let digest = Sha256::digest(key);
        key_block[..digest.len()].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    outer.finalize().into()
}

/// Lowercase hexadecimal SHA-256 digest of `data`.
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    encode_hex(&digest)
}

/// Constant-time byte slice comparison.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex_32(input: &str) -> Option<[u8; 32]> {
    let bytes = input.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let nibble = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    let (pairs, _) = bytes.as_chunks::<2>();
    let mut out = [0u8; 32];
    for (slot, pair) in out.iter_mut().zip(pairs) {
        *slot = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(out)
}

fn decode_signature(sig: &str) -> Option<[u8; 32]> {
    if let Some(hex) = decode_hex_32(sig) {
        return Some(hex);
    }
    let decoded = STANDARD.decode(sig).ok()?;
    decoded.try_into().ok()
}

fn unix_now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn canonical_payload(method: &str, path: &str, ts: i64, nonce: &str, body: &[u8]) -> String {
    let method = method.to_ascii_uppercase();
    let body_hash = sha256_hex(body);
    format!("{method}\n{path}\n{ts}\n{nonce}\n{body_hash}")
}

/// Headers produced by [`Auth::sign`] and verified by [`Auth::verify`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedHeaders {
    pub env: String,
    pub ts: i64,
    pub nonce: String,
    pub sig: String,
}

/// HMAC-SHA256 request signer and verifier for cross-machine requests.
#[derive(Clone)]
pub struct Auth {
    env_id: String,
    secret: String,
}

/// Leaves out the secret.
impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Auth").field("env_id", &self.env_id).finish_non_exhaustive()
    }
}

impl Auth {
    pub fn new(env_id: impl Into<String>, secret: impl Into<String>) -> Self {
        Self { env_id: env_id.into(), secret: secret.into() }
    }

    pub fn env_id(&self) -> &str {
        &self.env_id
    }

    /// Signs a request using the current Unix timestamp and a random nonce.
    pub fn sign(&self, method: &str, path: &str, body: &[u8]) -> SignedHeaders {
        let ts = unix_now_secs();
        let nonce = Uuid::new_v4().to_string();
        self.sign_at(method, path, ts, &nonce, body)
    }

    /// Signs a request with an explicit timestamp and nonce (useful for deterministic tests).
    pub fn sign_at(&self, method: &str, path: &str, ts: i64, nonce: &str, body: &[u8]) -> SignedHeaders {
        let payload = canonical_payload(method, path, ts, nonce, body);
        let mac = hmac_sha256(self.secret.as_bytes(), payload.as_bytes());
        SignedHeaders { env: self.env_id.clone(), ts, nonce: nonce.into(), sig: encode_hex(&mac) }
    }

    /// Verifies signed headers against the current Unix timestamp (±300s).
    pub fn verify(&self, method: &str, path: &str, body: &[u8], headers: &SignedHeaders) -> Result<()> {
        self.verify_at(method, path, body, headers, unix_now_secs())
    }

    /// Verifies signed headers against an explicit `now_secs` timestamp (±300s).
    pub fn verify_at(&self, method: &str, path: &str, body: &[u8], headers: &SignedHeaders, now_secs: i64) -> Result<()> {
        if headers.env != self.env_id {
            return Err(Error::new("Request environment does not match."));
        }
        Self::verify_secret(&self.secret, method, path, body, headers.ts, &headers.nonce, &headers.sig, now_secs)
    }

    /// Verifies a signature directly against a known secret, timestamp, nonce, and `now_secs`.
    #[allow(clippy::too_many_arguments)]
    pub fn verify_secret(
        secret: &str, method: &str, path: &str, body: &[u8], ts: i64, nonce: &str, sig: &str, now_secs: i64,
    ) -> Result<()> {
        if nonce.is_empty() {
            return Err(Error::new("Request is missing its nonce."));
        }
        if (now_secs - ts).abs() > MAX_CLOCK_SKEW_SECS {
            return Err(Error::new("Request timestamp is outside the allowed window."));
        }
        let Some(provided) = decode_signature(sig) else {
            return Err(Error::new("Request signature is malformed."));
        };
        let payload = canonical_payload(method, path, ts, nonce, body);
        let expected = hmac_sha256(secret.as_bytes(), payload.as_bytes());
        if !constant_time_eq(&expected, &provided) {
            return Err(Error::new("Request signature is invalid."));
        }
        Ok(())
    }

    /// Attaches signed headers to a `reqwest::RequestBuilder`.
    pub(crate) fn apply(
        &self, builder: reqwest::RequestBuilder, method: &str, path: &str, body: &[u8],
    ) -> reqwest::RequestBuilder {
        let signed = self.sign(method, path, body);
        builder
            .header(HEADER_ENV, signed.env)
            .header(HEADER_TS, signed.ts.to_string())
            .header(HEADER_NONCE, signed.nonce)
            .header(HEADER_SIG, signed.sig)
    }
}

/// Short-lived pairing code issued by the Connect directory Worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairCode {
    pub code: String,
    pub expires_at: i64,
}

/// Peer metadata returned by the Connect directory Worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerInfo {
    pub environment_id: String,
    pub name: String,
    pub tunnel_url: String,
    #[serde(default)]
    pub runners: Vec<String>,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub last_seen: i64,
    /// Ephemeral tunnel auth secret returned once on `/pair/claim`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
}

/// Registration payload sent to `/pair/create` and `/pair/claim`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairRequest {
    pub environment_id: String,
    pub name: String,
    pub tunnel_url: String,
    pub secret_hash: String,
    /// Ephemeral tunnel auth secret sent on `/pair/create` and deleted immediately when claimed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    #[serde(default)]
    pub runners: Vec<String>,
}

/// Heartbeat payload sent to `/env/heartbeat`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeartbeatRequest {
    pub environment_id: String,
    pub tunnel_url: String,
    #[serde(default)]
    pub runners: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Deserialize)]
struct ClaimResponse {
    peer: PeerInfo,
}

#[derive(Deserialize)]
struct PeersResponse {
    #[serde(default)]
    peers: Vec<PeerInfo>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PeerList {
    Wrapped(PeersResponse),
    Plain(Vec<PeerInfo>),
}

/// HTTP client for the lightweight `connect/` pairing & directory Worker.
#[derive(Debug, Clone)]
pub struct ConnectClient {
    base_url: String,
    http: reqwest::Client,
    auth: Auth,
}

impl ConnectClient {
    pub fn new(base_url: impl Into<String>, auth: Auth) -> Self {
        Self::with_client(base_url, auth, reqwest::Client::new())
    }

    pub fn with_client(base_url: impl Into<String>, auth: Auth, http: reqwest::Client) -> Self {
        let base_url = base_url.into().trim_end_matches('/').to_string();
        Self { base_url, http, auth }
    }

    pub async fn create_pair(&self, request: &PairRequest) -> Result<PairCode> {
        let body = serde_json::to_vec(request).map_err(|err| Error::new(format!("Couldn't encode pair request: {err}")))?;
        self.post_json("/pair/create", body, false).await
    }

    pub async fn claim_pair(&self, code: &str, request: &PairRequest) -> Result<PeerInfo> {
        let payload = json!({
            "code": code,
            "environmentId": request.environment_id,
            "name": request.name,
            "tunnelUrl": request.tunnel_url,
            "secretHash": request.secret_hash,
            "runners": request.runners,
        });
        let body = serde_json::to_vec(&payload).map_err(|err| Error::new(format!("Couldn't encode claim request: {err}")))?;
        let response: ClaimResponse = self.post_json("/pair/claim", body, false).await?;
        Ok(response.peer)
    }

    pub async fn heartbeat(&self, request: &HeartbeatRequest) -> Result<Vec<PeerInfo>> {
        let body = serde_json::to_vec(request).map_err(|err| Error::new(format!("Couldn't encode heartbeat: {err}")))?;
        let response: PeersResponse = self.post_json("/env/heartbeat", body, true).await?;
        Ok(response.peers)
    }

    pub async fn list_peers(&self, environment_id: &str) -> Result<Vec<PeerInfo>> {
        let encoded = percent_encoding::utf8_percent_encode(environment_id, percent_encoding::NON_ALPHANUMERIC);
        let path = format!("/env/list?environmentId={encoded}");
        let url = format!("{}{path}", self.base_url);
        let builder = self.auth.apply(self.http.get(&url), "GET", &path, b"");
        Ok(match read_reply::<PeerList>(builder).await? {
            PeerList::Wrapped(wrapped) => wrapped.peers,
            PeerList::Plain(peers) => peers,
        })
    }

    pub async fn unlink(&self, environment_id: &str, peer_environment_id: &str) -> Result<()> {
        let payload = json!({
            "environmentId": environment_id,
            "peerEnvironmentId": peer_environment_id,
        });
        let body = serde_json::to_vec(&payload).map_err(|err| Error::new(format!("Couldn't encode unlink request: {err}")))?;
        let _: serde_json::Value = self.post_json("/env/unlink", body, true).await?;
        Ok(())
    }

    async fn post_json<T: serde::de::DeserializeOwned>(&self, path: &str, body: Vec<u8>, signed: bool) -> Result<T> {
        let url = format!("{}{path}", self.base_url);
        let mut builder = self.http.post(&url).header("Content-Type", "application/json");
        if signed {
            builder = self.auth.apply(builder, "POST", path, &body);
        }
        read_reply(builder.body(body)).await
    }
}

async fn read_reply<T: serde::de::DeserializeOwned>(request: reqwest::RequestBuilder) -> Result<T> {
    let unreachable = |error: reqwest::Error| {
        // Its own words have the address in them.
        Error::Unreachable(if error.is_builder() {
            NOT_CONNECT.into()
        } else {
            "I couldn't reach the Connect server. Check its address and your internet connection, then try again.".into()
        })
    };
    let response = request.timeout(PATIENCE).send().await.map_err(unreachable)?;
    let status = response.status();
    let bytes = response.bytes().await.map_err(unreachable)?;
    if !status.is_success() {
        return Err(connect_http_error(status.as_u16(), &bytes));
    }
    serde_json::from_slice(&bytes).map_err(|_| Error::new(NOT_CONNECT))
}

/// Any other server can be behind the address, so what it says itself is only looked at, never shown.
fn connect_http_error(status: u16, body: &[u8]) -> Error {
    let said = serde_json::from_slice::<serde_json::Value>(body).ok();
    let said = said.as_ref().and_then(|said| said["error"].as_str()).unwrap_or_default();
    match status {
        400 if said.contains("with itself") => {
            Error::new("That code is from this computer. Get one on the computer you want to link.")
        }
        401 | 403 => Error::Refused("The Connect server doesn't know this computer any more. Pair it again.".into()),
        404 | 410 if said.starts_with("Pairing") => {
            Error::new("That code is wrong or has run out. Get a new one on the other computer.")
        }
        404 | 405 => Error::new(NOT_CONNECT),
        502..=504 => Error::Unreachable("The Connect server isn't available right now. Try again in a moment.".into()),
        _ => Error::new(format!("The Connect server couldn't do that (error {status}). Try again in a moment.")),
    }
}

/// Real-time events streamed from a remote GucciBot instance over SSE (`GET /v1/events`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum RemoteEvent {
    ProviderEvent {
        #[serde(rename = "threadId")]
        thread_id: String,
        snapshot: serde_json::Value,
    },
    SyncChanged {
        machine: String,
        clock: i64,
    },
    RoundEvent {
        #[serde(rename = "botId")]
        bot_id: String,
        #[serde(rename = "roundId")]
        round_id: String,
        outcome: Outcome,
    },
    ApprovalRequested {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "threadId")]
        thread_id: String,
        summary: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    SecretRequested {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "botId")]
        bot_id: String,
        name: String,
        why: String,
    },
    Ping,
}

impl RemoteEvent {
    /// Parses the snapshot payload of a [`RemoteEvent::ProviderEvent`] into a [`Snapshot`].
    pub fn snapshot(&self) -> Option<Result<Snapshot>> {
        match self {
            Self::ProviderEvent { snapshot, .. } => {
                Some(serde_json::from_value(snapshot.clone()).map_err(|err| Error::no_answer(format!("Invalid snapshot: {err}"))))
            }
            _ => None,
        }
    }
}
