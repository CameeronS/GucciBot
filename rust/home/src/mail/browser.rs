use std::time::Duration;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::{StreamExt, stream::FuturesUnordered};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::{sleep, timeout},
};
use url::{Url, form_urlencoded};
use uuid::Uuid;

use super::{Trouble, hush};

const PATIENCE: Duration = Duration::from_secs(300);

/// Waits for the user to finish signing in in the browser. Dropping it closes the port.
pub struct Browser {
    listener: TcpListener,
    /// Proves to the service that whoever brings the code also asked for it.
    verifier: String,
    /// Comes back with the browser, so no other page can slip in an answer.
    state: String,
}

/// What a token can be had for.
pub struct Code {
    pub code: String,
    pub verifier: String,
}

hush!(Browser, Code);

impl Browser {
    pub async fn wait() -> Result<Self, Trouble> {
        let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|_| Trouble::NoPort)?;
        Ok(Self { listener, verifier: random(), state: random() })
    }

    pub fn port(&self) -> Result<u16, Trouble> {
        Ok(self.listener.local_addr().map_err(|_| Trouble::NoPort)?.port())
    }

    /// The page to open in the browser.
    pub fn page(&self, sign_in: &Url, client: &str, redirect: &str, scopes: &str, more: &[(&str, &str)]) -> Url {
        let mut page = sign_in.clone();
        page.query_pairs_mut()
            .extend_pairs([
                ("response_type", "code"),
                ("client_id", client),
                ("redirect_uri", redirect),
                ("scope", scopes),
                ("state", &self.state),
                ("code_challenge", &URL_SAFE_NO_PAD.encode(Sha256::digest(&self.verifier))),
                ("code_challenge_method", "S256"),
            ])
            .extend_pairs(more);
        page
    }

    /// Waits for the user, at most five minutes.
    pub async fn finish(self) -> Result<Code, Trouble> {
        let code = timeout(PATIENCE, self.code()).await.map_err(|_| Trouble::TooLate)??;
        Ok(Code { code, verifier: self.verifier })
    }

    /// What the browser brings back from the service.
    async fn code(&self) -> Result<String, Trouble> {
        // A browser may open connections it doesn't use yet, so none of them may hold up the next.
        let mut browsers = FuturesUnordered::new();
        loop {
            tokio::select! {
                browser = self.listener.accept(), if browsers.len() < 16 => match browser {
                    Ok((browser, _)) => browsers.push(timeout(Duration::from_secs(5), self.greet(browser))),
                    Err(_) => sleep(Duration::from_millis(100)).await,
                },
                Some(heard) = browsers.next() => if let Ok(Some(heard)) = heard {
                    return heard;
                }
            }
        }
    }

    /// Answers one request of the browser. Gives what it says if it comes from the service's page.
    async fn greet(&self, browser: TcpStream) -> Option<Result<String, Trouble>> {
        let mut browser = BufReader::new(browser).take(16_384);
        let mut request = String::new();
        // All of it, since closing with a part unread would cut the browser off before it has the page.
        while !request.ends_with("\r\n\r\n") {
            if browser.read_line(&mut request).await.ok()? == 0 {
                return None;
            }
        }
        let heard = self.hear(&request);
        let (status, words) = match heard {
            Some(_) => ("200 OK", "You can close this tab and go back to GucciBot."),
            None => ("404 Not Found", "Nothing here."),
        };
        let page = format!(
            "<!doctype html><meta charset=utf-8><title>GucciBot</title><body style='font:18px system-ui;padding:3em'>{words}"
        );
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        let mut browser = browser.into_inner();
        _ = browser.write_all(reply.as_bytes()).await;
        _ = browser.shutdown().await;
        heard
    }

    fn hear(&self, request: &str) -> Option<Result<String, Trouble>> {
        let query = request.strip_prefix("GET /?")?.split(' ').next()?;
        let field = |name| form_urlencoded::parse(query.as_bytes()).find(|(it, _)| it == name).map(|(_, value)| value);
        if field("state")? != self.state {
            return None;
        }
        match (field("code"), field("error")) {
            (Some(code), None) => Some(Ok(code.into())),
            (_, Some(error)) if error == "access_denied" => Some(Err(Trouble::Declined)),
            (_, Some(_)) => Some(Err(Trouble::Refused)),
            (None, None) => None,
        }
    }
}

/// 32 random bytes, less the few bits that mark a UUID.
fn random() -> String {
    URL_SAFE_NO_PAD.encode([Uuid::new_v4().into_bytes(), Uuid::new_v4().into_bytes()].concat())
}
