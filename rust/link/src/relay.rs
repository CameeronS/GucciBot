use std::{
    collections::HashMap,
    fmt,
    str::FromStr,
    sync::{Arc, OnceLock},
    time::Duration,
};

use futures_util::{SinkExt, StreamExt, stream::SplitSink};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{Method, Request, StatusCode, body::Bytes, client::conn::http1, header};
use hyper_util::rt::TokioIo;
use log::debug;
use rustls::{ClientConfig, RootCertStore, crypto::ring, pki_types::ServerName};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    sync::{mpsc, watch},
    time::{Instant, sleep_until, timeout},
};
use tokio_rustls::TlsConnector;
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config,
    tungstenite::{self, Message, client::IntoClientRequest, protocol::WebSocketConfig},
};
use url::{Host, Url};

use crate::{
    Error, Result,
    keys::{HomeId, Keys},
    noise::MOST,
    pipe::{Carrier, Pipe},
};

/// GucciBot's own relay, such as `Some("https://guccibot-relay.example.workers.dev")`. There's none yet, so only
/// devices on the home's network reach it, unless the home is given another relay when it starts.
pub const RELAY: Option<&str> = None;

const DIAL_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(20);
/// The relay answers a home's ping without waking up.
const PING_EVERY: Duration = Duration::from_secs(20);
const GONE_AFTER: Duration = Duration::from_secs(45);
/// The same after a wake.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);
/// Once a code is used, the device still gets the answer that waits for it.
const EMPTY_WITHIN: Duration = Duration::from_secs(10);

/// A mail may have to be sent for the answer.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(20);
const MOST_IN_AN_ANSWER: usize = 256 * 1024;

/// Why the relay closes a home's socket, as in `relay/src/index.mjs`.
pub const REPLACED: u16 = 4001;
const TOO_MANY_TRIES: u16 = 4029;

/// The address of a relay: `https://…`, or `http://` for one on this computer.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Relay(Url);

impl Relay {
    /// GucciBot's own, once there is one.
    pub fn standard() -> Option<Self> {
        RELAY.map(|address| address.parse().expect("RELAY is an address"))
    }

    fn socket(&self, path: &str) -> Url {
        let mut url = self.0.clone();
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).expect("one web scheme can replace another");
        url.set_path(path);
        url
    }

    /// The host, and the port when it isn't the usual one, which is what the relay sees itself called.
    pub(crate) fn name(&self) -> &str {
        &self.0[url::Position::BeforeHost..url::Position::AfterPort]
    }
}

impl FromStr for Relay {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let url = Url::parse(text.trim()).map_err(|_| Error::NotARelay)?;
        let is_here = match url.host().ok_or(Error::NotARelay)? {
            Host::Domain(name) => name == "localhost",
            Host::Ipv4(ip) => ip.is_loopback(),
            Host::Ipv6(ip) => ip.is_loopback(),
        };
        let is_safe = url.scheme() == "https" || (url.scheme() == "http" && is_here);
        let is_plain = url.path() == "/" && url.query().is_none() && url.username().is_empty() && url.password().is_none();
        if is_safe && is_plain { Ok(Self(url)) } else { Err(Error::NotARelay) }
    }
}

impl TryFrom<String> for Relay {
    type Error = Error;

    fn try_from(text: String) -> Result<Self> {
        text.parse()
    }
}

impl From<Relay> for String {
    fn from(relay: Relay) -> String {
        relay.to_string()
    }
}

impl fmt::Display for Relay {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.0.as_str().trim_end_matches('/'))
    }
}

impl fmt::Debug for Relay {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Relay({self})")
    }
}

pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// To a home. Whether it's really that one only shows in the handshake.
pub async fn to_home(relay: &Relay, home: &HomeId) -> Result<Pipe> {
    Ok(pipe(dial(relay, &format!("/v1/device/{home}"), None).await?))
}

/// To whoever shows a code.
pub async fn to_room(relay: &Relay, room: &str) -> Result<Pipe> {
    let socket = dial(relay, &format!("/v1/join/{room}"), None).await;
    Ok(pipe(socket.map_err(|error| if error == Error::Unreachable { Error::NoSuchCode } else { error })?))
}

/// Takes the home's place, for which the relay wants proof that we have its key.
pub async fn as_home(relay: &Relay, keys: &Keys) -> Result<Hub> {
    let mut socket = dial(relay, &format!("/v1/home/{}", keys.home_id()), None).await?;
    let prove = async {
        let challenge = loop {
            match socket.next().await {
                Some(Ok(Message::Binary(challenge))) => break challenge,
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return Err(Error::RelayUnreachable),
            }
        };
        // The relay's name is part of it, so a relay can't use our answer at another one.
        let said = [format!("guccibot-relay 1 home {}\n", relay.name()).as_bytes(), &challenge].concat();
        socket.send(Message::Binary(keys.sign_for_relay(&said).into())).await.map_err(|_| Error::RelayUnreachable)
    };
    timeout(DIAL_TIMEOUT, prove).await.map_err(|_| Error::RelayUnreachable)??;
    Hub::ready(socket).await
}

/// Waits in a code's room. Nothing when another home has it, which calls for another code.
pub async fn in_room(relay: &Relay, room: &str) -> Result<Option<Hub>> {
    match dial(relay, &format!("/v1/host/{room}"), None).await {
        Ok(socket) => Hub::ready(socket).await.map(Some),
        Err(Error::CodeOver) => Ok(None),
        Err(error) => Err(error),
    }
}

pub async fn dial(relay: &Relay, path: &str, token: Option<&str>) -> Result<Socket> {
    // The relay can't make us keep more than a message of the size it may pass on.
    let most = MOST + 4;
    let config = WebSocketConfig::default().max_message_size(Some(most)).max_frame_size(Some(most));
    let connector = Connector::Rustls(tls());
    let mut request = relay.socket(path).as_str().into_client_request().map_err(|_| Error::RelayUnreachable)?;
    if let Some(token) = token {
        request.headers_mut().insert(header::AUTHORIZATION, bearer(token)?);
    }
    let connecting = connect_async_tls_with_config(request, Some(config), true, Some(connector));
    match timeout(DIAL_TIMEOUT, connecting).await {
        Ok(Ok((socket, _))) => Ok(socket),
        Ok(Err(tungstenite::Error::Http(answer))) => Err(match answer.status().as_u16() {
            401 => Error::SignedOut,
            404 => Error::Unreachable,
            409 => Error::CodeOver,
            429 => Error::TooManyTries,
            _ => Error::RelayUnreachable,
        }),
        _ => Err(Error::RelayUnreachable),
    }
}

fn bearer(token: &str) -> Result<header::HeaderValue> {
    let mut value = header::HeaderValue::try_from(format!("Bearer {token}")).map_err(|_| Error::SignedOut)?;
    value.set_sensitive(true);
    Ok(value)
}

/// Asks the relay's account part something. Nothing when the answer isn't JSON, as from a relay without one.
pub async fn ask(relay: &Relay, method: Method, path: &str, token: Option<&str>, body: Option<Value>) -> Result<Option<Value>> {
    let mut request = Request::builder().method(method).uri(path).header(header::HOST, relay.name());
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, bearer(token)?);
    }
    if body.is_some() {
        request = request.header(header::CONTENT_TYPE, "application/json");
    }
    let body = body.map(|body| Bytes::from(body.to_string())).unwrap_or_default();
    let request = request.body(Full::new(body)).map_err(|_| Error::AccountUnreachable)?;
    let answer = async {
        let url = &relay.0;
        let host = url.host_str()?.trim_matches(['[', ']']);
        let socket = TcpStream::connect((host, url.port_or_known_default()?)).await.ok()?;
        if url.scheme() == "https" {
            let name = ServerName::try_from(host.to_string()).ok()?;
            exchange(TlsConnector::from(tls()).connect(name, socket).await.ok()?, request).await
        } else {
            exchange(socket, request).await
        }
    };
    let (status, body) = timeout(ANSWER_TIMEOUT, answer).await.ok().flatten().ok_or(Error::AccountUnreachable)?;
    if status.is_server_error() && body.is_none() { Err(Error::AccountUnreachable) } else { Ok(body) }
}

async fn exchange(
    socket: impl AsyncRead + AsyncWrite + Unpin + Send + 'static, request: Request<Full<Bytes>>,
) -> Option<(StatusCode, Option<Value>)> {
    let (mut sender, connection) = http1::handshake(TokioIo::new(socket)).await.ok()?;
    let connection = tokio::spawn(connection);
    let answer = async {
        let answer = sender.send_request(request).await.ok()?;
        let status = answer.status();
        let body = Limited::new(answer.into_body(), MOST_IN_AN_ANSWER).collect().await.ok()?.to_bytes();
        Some((status, serde_json::from_slice(&body).ok()))
    };
    let answer = answer.await;
    connection.abort();
    answer
}

/// Chosen here, as the app has another library for TLS too and rustls won't pick one.
fn tls() -> Arc<ClientConfig> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    let config = CONFIG.get_or_init(|| {
        let roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        #[expect(deprecated, reason = "the other one needs more to build for Windows and phones, and what's inside is encrypted")]
        let builder = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()));
        let builder = builder.with_safe_default_protocol_versions().expect("ring has them");
        Arc::new(builder.with_root_certificates(roots).with_no_client_auth())
    });
    config.clone()
}

fn pipe(socket: Socket) -> Pipe {
    let (sink, stream) = socket.split();
    let sink = sink.with(async |message: Vec<u8>| Ok::<_, tungstenite::Error>(Message::Binary(message.into())));
    let stream = stream.filter_map(async |message| match message {
        Ok(Message::Binary(bytes)) => Some(Some(bytes.to_vec())),
        Ok(Message::Close(_)) | Err(_) => Some(None),
        Ok(_) => None,
    });
    Pipe::over(Box::pin(sink), Box::pin(stream))
}

/// Why a home isn't at the relay anymore.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Left {
    Lost,
    /// Another one with the same key took our place.
    Replaced,
    /// The relay closed a code's room.
    TriedTooOften,
    /// We hung up.
    Done,
}

/// The home's one socket at the relay, for all its devices. `relay/src/index.mjs` says what goes over it.
pub struct Hub {
    sink: SplitSink<Socket, Message>,
    stream: futures_util::stream::SplitStream<Socket>,
}

/// What the relay says of a device.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Notice {
    Ready(bool),
    Open(u32),
    Closed(u32),
}

/// From one device's pipe. Nothing when we hung up on it.
type Outgoing = (u32, Option<Vec<u8>>);

impl Hub {
    async fn ready(socket: Socket) -> Result<Self> {
        let (sink, mut stream) = socket.split();
        let ready = async {
            loop {
                match stream.next().await {
                    Some(Ok(Message::Text(text))) => {
                        let is_ready = matches!(serde_json::from_str(&text), Ok(Notice::Ready(true)));
                        break if is_ready { Ok(()) } else { Err(Error::RelayUnreachable) };
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    _ => break Err(Error::RelayUnreachable),
                }
            }
        };
        timeout(DIAL_TIMEOUT, ready).await.map_err(|_| Error::RelayUnreachable)??;
        Ok(Self { sink, stream })
    }

    /// Hands over a pipe for each device that comes. When the other end of `stay` goes away, it
    /// leaves once the last of them is gone. `woken` makes it find out whether the relay is still there.
    pub async fn run(self, arrive: impl Fn(Pipe), mut stay: watch::Receiver<()>, mut woken: watch::Receiver<u64>) -> Left {
        let Self { sink, mut stream } = self;
        let (out, outgoing) = mpsc::channel::<Outgoing>(256);
        let (pings, to_ping) = mpsc::channel(4);
        let mut writer = tokio::spawn(write(sink, outgoing, to_ping));
        let mut guests: HashMap<u32, mpsc::Sender<Vec<u8>>> = HashMap::new();
        let mut gone_at = Instant::now() + GONE_AFTER;
        let mut ping_at = Instant::now() + PING_EVERY;
        let mut leave_by = None;
        let left = loop {
            guests.retain(|_, guest| !guest.is_closed());
            if leave_by.is_some_and(|by| guests.is_empty() || Instant::now() >= by) {
                break Left::Done;
            }
            // Only while we're leaving does a guest that goes by itself matter at once.
            let look_again = Instant::now() + Duration::from_millis(100);
            tokio::select! {
                message = stream.next() => {
                    match message {
                        Some(Ok(Message::Binary(message))) => {
                            let Some((number, message)) = message.split_first_chunk() else { continue };
                            let number = u32::from_be_bytes(*number);
                            // A device that sends more than a link may have on its way isn't one of ours.
                            if guests.get(&number).is_some_and(|guest| guest.try_send(message.to_vec()).is_err()) {
                                guests.remove(&number);
                            }
                        }
                        // Nothing else shows that the relay hears us too.
                        Some(Ok(Message::Text(text))) if text == "pong" => gone_at = Instant::now() + GONE_AFTER,
                        Some(Ok(Message::Text(text))) => match serde_json::from_str(&text) {
                            Ok(Notice::Open(number)) => {
                                let (pipe, Carrier { out: from_pipe, into }) = Pipe::new();
                                guests.insert(number, into);
                                tokio::spawn(forward(number, from_pipe, out.clone()));
                                arrive(pipe);
                            }
                            Ok(Notice::Closed(number)) => _ = guests.remove(&number),
                            Ok(Notice::Ready(_)) | Err(_) => {}
                        },
                        Some(Ok(Message::Close(frame))) => break match frame.map(|frame| frame.code.into()) {
                            Some(REPLACED) => Left::Replaced,
                            Some(TOO_MANY_TRIES) => Left::TriedTooOften,
                            _ => Left::Lost,
                        },
                        Some(Ok(_)) => {}
                        Some(Err(_)) | None => break Left::Lost,
                    }
                }
                () = sleep_until(gone_at) => break Left::Lost,
                () = sleep_until(ping_at) => {
                    ping_at = Instant::now() + PING_EVERY;
                    let _ = pings.try_send(());
                }
                Ok(()) = woken.changed() => {
                    gone_at = gone_at.min(Instant::now() + ANSWER_WITHIN);
                    let _ = pings.try_send(());
                }
                Err(_) = stay.changed(), if leave_by.is_none() => leave_by = Some(Instant::now() + EMPTY_WITHIN),
                () = sleep_until(look_again), if leave_by.is_some() => {}
                _ = &mut writer => break Left::Lost,
            }
        };
        debug!("Left the relay: {left:?}.");
        if left == Left::Done {
            // It ends by itself once it wrote what's left.
            drop((out, pings));
            let _ = timeout(ANSWER_WITHIN, &mut writer).await;
        }
        writer.abort();
        left
    }
}

/// Takes one pipe's messages to the socket that all of them share.
async fn forward(number: u32, mut from_pipe: mpsc::Receiver<Vec<u8>>, out: mpsc::Sender<Outgoing>) {
    while let Some(message) = from_pipe.recv().await {
        if out.send((number, Some(message))).await.is_err() {
            return;
        }
    }
    let _ = out.send((number, None)).await;
}

async fn write(mut sink: SplitSink<Socket, Message>, mut outgoing: mpsc::Receiver<Outgoing>, mut pings: mpsc::Receiver<()>) {
    loop {
        let message = tokio::select! {
            Some((number, message)) = outgoing.recv() => match message {
                Some(message) => Message::Binary([&number.to_be_bytes()[..], &message].concat().into()),
                None => Message::Text(json!({"close": number}).to_string().into()),
            },
            Some(()) = pings.recv() => Message::Text("ping".into()),
            else => {
                let _ = sink.close().await;
                return;
            }
        };
        if !matches!(timeout(WRITE_TIMEOUT, sink.send(message)).await, Ok(Ok(()))) {
            return;
        }
    }
}
