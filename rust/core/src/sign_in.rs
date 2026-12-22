use std::{collections::HashMap, fmt, fs, io::Write, path::Path, time::Duration};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jiff::{SignedDuration, Timestamp};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use reqwest::RequestBuilder;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use url::Url;
use uuid::Uuid;

use crate::{
    Error, Result,
    connection::{T3Connection, http, unreadable, within},
    place::{self, apple_time},
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
const APPROVAL_TIMEOUT: SignedDuration = SignedDuration::from_secs(300);
const UNSAFE: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

/// T3 Code's approval for this app to connect directly. The user grants it once in the browser;
/// it lasts 30 days and can be revoked in T3 Code's Settings, Sharing & access.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct T3Credential {
    pub(crate) token: String,
    #[serde(with = "apple_time")]
    pub(crate) expires: Timestamp,
}

/// Leaves out the token.
impl fmt::Debug for T3Credential {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("T3Credential").field("expires", &self.expires).finish_non_exhaustive()
    }
}

impl T3Credential {
    /// Nothing when there is none, or it has expired.
    pub fn load(file: &Path) -> Option<Self> {
        Self::saved(file).filter(|saved| !saved.has_expired())
    }

    /// Also one that has expired.
    pub fn saved(file: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(file).ok()?).ok()
    }

    pub fn has_expired(&self) -> bool {
        self.expires <= Timestamp::now()
    }

    /// Only this user account can read the file, the way command line tools keep their sign-ins.
    pub fn save(&self, file: &Path) -> Result<()> {
        let save = || {
            fs::create_dir_all(file.parent().unwrap_or(file))?;
            _ = fs::remove_file(file);
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            options.open(file)?.write_all(&serde_json::to_vec(self)?)
        };
        save().map_err(|_| Error::new("I couldn't save the T3 Code sign-in."))
    }

    pub fn connection(&self) -> Option<T3Connection> {
        local_server(&place::t3_home()).map(|origin| T3Connection::new(&origin, &self.token))
    }
}

/// Where T3 Code, whose folder is `t3_home`, is listening on this computer.
pub fn local_server(t3_home: &Path) -> Option<Url> {
    #[derive(Deserialize)]
    struct Runtime {
        port: u16,
    }
    let file = fs::read(t3_home.join("userdata").join("server-runtime.json")).ok()?;
    let runtime: Runtime = serde_json::from_slice(&file).ok()?;
    Url::parse(&format!("http://127.0.0.1:{}", runtime.port)).ok()
}

/// Has `open` show T3 Code's approval page at `server` and waits for the answer.
pub async fn run(server: &Url, open: impl FnOnce(&Url)) -> Result<T3Credential> {
    #[derive(Deserialize)]
    struct Client {
        client_id: String,
    }
    #[derive(Deserialize)]
    struct Token {
        access_token: String,
        expires_in: f64,
    }
    let at = |path| server.join(path).expect("T3 Code has a web address");
    let cannot_listen = |_| Error::new("I couldn't wait for the browser's answer.");
    let listener = TcpListener::bind("127.0.0.1:0").await.map_err(cannot_listen)?;
    let redirect = format!("http://{}/callback", listener.local_addr().map_err(cannot_listen)?);

    let http = http();
    let register = json!({"client_name": "GucciBot", "redirect_uris": [redirect], "token_endpoint_auth_method": "none"});
    let client: Client = fetch(http.post(at("oauth/mcp/register")).json(&register)).await?;

    let (verifier, state) = (random(), random());
    let resource = at("mcp");
    let mut page = at("oauth/mcp/authorize");
    page.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &client.client_id)
        .append_pair("redirect_uri", &redirect)
        .append_pair("state", &state)
        .append_pair("code_challenge", &URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier)))
        .append_pair("code_challenge_method", "S256")
        .append_pair("resource", resource.as_str());
    open(&page);

    let answer = answer(listener, &state).await?;
    let Some(code) = answer.get("code") else {
        let refused = answer.get("error").is_some_and(|error| error == "access_denied");
        return Err(Error::new(if refused { "You didn't approve GucciBot." } else { "T3 Code didn't approve GucciBot." }));
    };
    let exchange = form(&[
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", &redirect),
        ("client_id", &client.client_id),
        ("code_verifier", &verifier),
        ("resource", resource.as_str()),
    ]);
    let request = http.post(at("oauth/mcp/token")).header("Content-Type", "application/x-www-form-urlencoded");
    let token: Token = fetch(request.body(exchange)).await?;
    let expires = SignedDuration::try_from_secs_f64(token.expires_in)
        .and_then(|lasts| Timestamp::now().checked_add(lasts))
        .map_err(|_| Error::no_answer("T3 Code gave an answer I couldn't read."))?;
    Ok(T3Credential { token: token.access_token, expires })
}

async fn fetch<T: DeserializeOwned>(request: RequestBuilder) -> Result<T> {
    let response = within(REQUEST_TIMEOUT, request.send()).await?;
    if !response.status().is_success() {
        return Err(Error::new("T3 Code refused the sign-in."));
    }
    serde_json::from_slice(&within(REQUEST_TIMEOUT, response.bytes()).await?).map_err(unreadable)
}

/// Fields of a form, escaped.
pub fn form(fields: &[(&str, &str)]) -> String {
    let fields = fields.iter().map(|(name, value)| format!("{name}={}", utf8_percent_encode(value, UNSAFE)));
    fields.collect::<Vec<_>>().join("&")
}

/// 32 random bytes, less the few bits that mark a UUID.
fn random() -> String {
    URL_SAFE_NO_PAD.encode([Uuid::new_v4().into_bytes(), Uuid::new_v4().into_bytes()].concat())
}

type Answer = HashMap<String, String>;

/// The first answer that carries our own secret, so no other page can slip one in.
async fn answer(listener: TcpListener, state: &str) -> Result<Answer> {
    let (feed, mut answers) = mpsc::unbounded_channel();
    // The clock on the wall, since the other one may stop while the computer sleeps.
    let deadline = Timestamp::now() + APPROVAL_TIMEOUT;
    while Timestamp::now() < deadline {
        tokio::select! {
            // A browser may open connections it doesn't use yet, so none of them may hold up the next.
            Ok((browser, _)) = listener.accept() => drop(tokio::spawn(greet(browser, feed.clone()))),
            Some(answer) = answers.recv() => {
                let answer: Answer = answer;
                if answer.get("state").is_some_and(|given| given == state) {
                    return Ok(answer);
                }
            }
            () = tokio::time::sleep(Duration::from_secs(1)) => {}
        }
    }
    Err(Error::new("The T3 Code approval timed out. Try connecting again."))
}

/// Answers one request of the browser, and passes on what it says if it comes back from the approval page.
async fn greet(browser: TcpStream, feed: mpsc::UnboundedSender<Answer>) {
    let mut browser = BufReader::new(browser);
    let mut line = vec![];
    _ = (&mut browser).take(16_384).read_until(b'\n', &mut line).await;
    let line = String::from_utf8_lossy(&line);
    let query = line.split_whitespace().nth(1).and_then(|target| target.strip_prefix("/callback?"));
    let (status, words) = match query {
        Some(_) => ("200 OK", "All set. You can close this tab and go back to GucciBot."),
        None => ("404 Not Found", "Nothing here."),
    };
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>GucciBot</title><body style='font:18px system-ui;padding:3em'>{words}"
    );
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    _ = browser.write_all(reply.as_bytes()).await;
    _ = browser.shutdown().await;
    if let Some(query) = query {
        let decode = |text| percent_decode_str(text).decode_utf8_lossy().into_owned();
        let mut answer = Answer::new();
        for item in query.split('&') {
            let (name, value) = item.split_once('=').unwrap_or((item, ""));
            answer.entry(decode(name)).or_insert_with(|| decode(value));
        }
        _ = feed.send(answer);
    }
    // Closing with part of the request unread would cut the browser off before it has the page.
    _ = tokio::io::copy(&mut browser, &mut tokio::io::sink()).await;
}
