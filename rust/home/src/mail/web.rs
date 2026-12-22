//! Requests to the services, whose errors never say what was asked.

use std::time::Duration;

use guccibot_core::sign_in::form;
use jiff::{SignedDuration, Timestamp};
use reqwest::{Client, RequestBuilder, Response, StatusCode, redirect::Policy, retry};
use serde::{Deserialize, de::DeserializeOwned};
use url::Url;

use super::Trouble;

const TIMEOUT: Duration = Duration::from_secs(30);
/// How long before an access token runs out we get the next one.
const MARGIN: SignedDuration = SignedDuration::from_secs(60);

pub fn http() -> Client {
    // A redirect could take a token elsewhere, and a retry could send a letter twice.
    let http = Client::builder().timeout(TIMEOUT).redirect(Policy::none()).retry(retry::never());
    http.build().expect("the web client has no unusual settings")
}

pub async fn answer(request: RequestBuilder) -> Result<Response, Trouble> {
    // The error itself may quote the address, and with it a search.
    request.send().await.map_err(|error| if error.is_connect() { Trouble::Unreachable } else { Trouble::NoAnswer })
}

pub fn accepted(response: Response) -> Result<Response, Trouble> {
    match response.status() {
        status if status.is_success() => Ok(response),
        StatusCode::UNAUTHORIZED => Err(Trouble::SignedOut),
        StatusCode::REQUEST_TIMEOUT => Err(Trouble::NoAnswer),
        StatusCode::TOO_MANY_REQUESTS => Err(Trouble::Busy),
        status if status.is_client_error() => Err(Trouble::Refused),
        _ => Err(Trouble::NoAnswer),
    }
}

pub async fn read<T: DeserializeOwned>(response: Response) -> Result<T, Trouble> {
    let body = accepted(response)?.bytes().await.map_err(|_| Trouble::NoAnswer)?;
    serde_json::from_slice(&body).map_err(|_| Trouble::NoAnswer)
}

/// Makes a request as the user. It only goes out a second time when the service turned the first away for its access
/// token. `token` gives one that still works, other than the refused one.
pub async fn call(
    request: RequestBuilder, token: impl AsyncFn(Option<&str>) -> Result<String, Trouble>,
) -> Result<Response, Trouble> {
    let again = request.try_clone();
    let unsent = |trouble| if trouble == Trouble::NoAnswer { Trouble::Unreachable } else { trouble };
    let first = token(None).await.map_err(unsent)?;
    let response = answer(request.bearer_auth(&first)).await?;
    match again {
        Some(again) if response.status() == StatusCode::UNAUTHORIZED => {
            let next = token(Some(&first)).await.map_err(unsent)?;
            answer(again.bearer_auth(next)).await
        }
        _ => Ok(response),
    }
}

/// What a service takes requests with. It stays in memory.
pub struct Token {
    pub text: String,
    until: Timestamp,
}

impl Token {
    pub fn is_fresh(&self) -> bool {
        self.until > Timestamp::now() + MARGIN
    }
}

/// What a service's token address hands out.
#[derive(Deserialize)]
pub struct Grant {
    pub access_token: String,
    /// In seconds.
    expires_in: u32,
    /// Left out when it's all that was asked for.
    pub scope: Option<String>,
    pub refresh_token: Option<String>,
}

impl Grant {
    pub fn token(self) -> Token {
        Token { text: self.access_token, until: Timestamp::now() + SignedDuration::from_secs(self.expires_in.into()) }
    }
}

pub async fn grant(http: &Client, address: &Url, fields: &[(&str, &str)]) -> Result<Grant, Trouble> {
    #[derive(Deserialize)]
    struct Refusal {
        error: String,
    }
    /// The user has to sign in again.
    const SIGNED_OUT: [&str; 4] = ["invalid_grant", "interaction_required", "consent_required", "login_required"];
    let response = answer(post(http, address, fields)).await?;
    if response.status() != StatusCode::BAD_REQUEST {
        return read(response).await;
    }
    let refusal = response.bytes().await.ok().and_then(|body| serde_json::from_slice::<Refusal>(&body).ok());
    Err(if refusal.is_some_and(|it| SIGNED_OUT.contains(&&*it.error)) { Trouble::SignedOut } else { Trouble::Refused })
}

pub fn post(http: &Client, address: &Url, fields: &[(&str, &str)]) -> RequestBuilder {
    http.post(address.clone()).header("Content-Type", "application/x-www-form-urlencoded").body(form(fields))
}
