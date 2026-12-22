//! The token of an internal connection, which reaches only the pages the user picked for it in Notion.

use reqwest::StatusCode;
use serde_json::Value;

use super::oauth;

/// Every call to Notion's own API names the version it was written for.
pub(super) const VERSION: &str = "2026-12-01";

const REFUSED: &str = "Notion doesn't accept that token. Copy it from Notion again and paste it here.";
const BUSY: &str = "Notion isn't answering right now, so nothing was saved. Try again in a minute.";
const UNREACHABLE: &str = "I couldn't reach Notion, so nothing was saved. Check your internet connection and try again.";

/// Whether Notion accepts it, and the name of the workspace it's for.
pub(super) async fn check(rest: &str, token: &str) -> Result<Option<String>, String> {
    let request = oauth::client()?.get(format!("{rest}/users/me")).header("Notion-Version", VERSION).bearer_auth(token);
    let response = request.send().await.map_err(|_| UNREACHABLE)?;
    match response.status() {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(REFUSED.into()),
        status if !status.is_success() => return Err(BUSY.into()),
        _ => {}
    }
    let user: Value = response.json().await.map_err(|_| BUSY)?;
    Ok(user["bot"]["workspace_name"].as_str().map(String::from))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, http::HeaderMap, routing::get};
    use serde_json::json;

    async fn asked(status: u16, answer: Value) -> Result<Option<String>, String> {
        let route = get(move |headers: HeaderMap| async move {
            assert_eq!(headers["Notion-Version"], VERSION);
            assert_eq!(headers["Authorization"], "Bearer mock-token");
            (StatusCode::from_u16(status).unwrap(), Json(answer))
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let rest = format!("http://{}/v1", listener.local_addr().unwrap());
        let router = Router::new().route("/v1/users/me", route);
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        check(&rest, "mock-token").await
    }

    #[tokio::test]
    async fn a_good_token_tells_its_workspace_and_others_say_why_not() {
        let bot = |bot: Value| json!({"object": "user", "type": "bot", "bot": bot});
        assert_eq!(asked(200, bot(json!({"workspace_name": "Ada's Notion"}))).await, Ok(Some("Ada's Notion".into())));
        assert_eq!(asked(200, bot(json!({"workspace_name": null}))).await, Ok(None));
        assert_eq!(asked(200, bot(json!({}))).await, Ok(None));
        assert_eq!(asked(401, json!({"message": "mock-token is invalid"})).await, Err(REFUSED.into()));
        for status in [429, 500, 503] {
            assert_eq!(asked(status, json!({"message": "private"})).await, Err(BUSY.into()));
        }
    }

    #[tokio::test]
    async fn without_notion_it_is_not_the_token() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let rest = format!("http://{}/v1", listener.local_addr().unwrap());
        drop(listener);
        assert_eq!(check(&rest, "mock-token").await, Err(UNREACHABLE.into()));
    }
}
