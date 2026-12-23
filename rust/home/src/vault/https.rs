//! A grant fixes the entire request. Only the response body can go back to a bot.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use guccibot_core::vault::{Auth, Grant, Secret, redact};
use percent_encoding::percent_decode_str;
use reqwest::{Client, Url, header::HeaderValue, redirect, retry};

const INVALID: &str = "Enter an exact HTTPS URL such as https://api.example.com/feed, without credentials, port or fragment.";
const FAILED: &str = "The Vault request failed.";
const SHOWN: usize = 64 * 1024;
const LIMIT: usize = 4 * 1024 * 1024;
const LARGE: &str = "The Vault response exceeds 4 MiB.";

pub(crate) fn validate(url: &str) -> Result<(), String> {
    destination(url).map(drop)
}

fn destination(text: &str) -> Result<Url, String> {
    if text.len() > 2048
        || !text.bytes().all(|b| b.is_ascii_graphic())
        || percent_decode_str(text).any(|b| b.is_ascii_control() || b == b'\\')
    {
        return Err(INVALID.into());
    }
    let violation = std::cell::Cell::new(false);
    let url = Url::options().syntax_violation_callback(Some(&|_| violation.set(true))).parse(text).map_err(|_| INVALID)?;
    let host = url.domain().ok_or(INVALID)?;
    // Require the spelling shown for approval to survive parsing unchanged. This also excludes
    // empty userinfo, explicit :443, path traversal and alternate spellings of a host.
    if violation.get()
        || url.as_str() != text
        || url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
        || host.len() > 253
        || !host.contains('.')
        || !host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err(INVALID.into());
    }
    Ok(url)
}

#[cfg_attr(not(feature = "direct"), expect(dead_code))]
pub(crate) async fn get(grant: &Grant, secret: Secret, folder: Option<&Path>) -> Result<String, String> {
    let url = destination(&grant.url)?;
    #[cfg(all(test, unix))]
    let url = if url.as_str() == "https://news.example.test/feed" {
        let addr = TEST_ORIGIN.lock().unwrap().ok_or(FAILED)?;
        Url::parse(&format!("http://{addr}/feed")).unwrap()
    } else {
        url
    };
    request(url, grant, secret, folder).await
}

fn spill_output(folder: &Path, redacted: &str) -> std::io::Result<PathBuf> {
    let dir = folder.join(".guccibot");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("output-{}.txt", uuid::Uuid::new_v4()));
    #[cfg(unix)]
    {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
        file.write_all(redacted.as_bytes())?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&path, redacted.as_bytes())?;
    }
    Ok(path)
}

async fn request(url: Url, grant: &Grant, secret: Secret, folder: Option<&Path>) -> Result<String, String> {
    let value = secret.reveal();
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("This secret can't be used as an HTTP credential.".into());
    }
    let (name, mut header) = match grant.auth {
        Auth::Bearer => ("authorization", HeaderValue::from_str(&format!("Bearer {value}")).map_err(|_| FAILED)?),
        Auth::ApiKey => ("x-api-key", HeaderValue::from_str(value).map_err(|_| FAILED)?),
    };
    header.set_sensitive(true);

    let client = Client::builder()
        .user_agent("GucciBot")
        .https_only(!cfg!(test))
        .no_proxy()
        .redirect(redirect::Policy::none())
        .retry(retry::never())
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| FAILED)?;
    let mut response = client.get(url).header(name, header).send().await.map_err(|_| FAILED)?;
    if !response.status().is_success() {
        return Err(format!("The Vault request returned HTTP {}.", response.status().as_u16()));
    }

    // Reject oversized replies whole. A credential could straddle any chunk or cutoff.
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| FAILED)? {
        if chunk.len() > LIMIT - bytes.len() {
            return Err(LARGE.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let body = std::str::from_utf8(&bytes).map_err(|_| "The Vault response isn't UTF-8 text.")?;
    let credentials = [(grant.name.clone(), secret)];
    let text = redact(body, &credentials);
    // The marker itself could contain a short credential.
    if text.contains(credentials[0].1.reveal()) {
        return Err(FAILED.into());
    }
    if text.len() > LIMIT {
        return Err(LARGE.into());
    }
    if text.len() <= SHOWN {
        return Ok(text);
    }
    let end = (0..=SHOWN).rev().find(|at| text.is_char_boundary(*at)).unwrap_or_default();
    let total = text.len();
    let note = match folder.and_then(|dir| spill_output(dir, &text).ok()) {
        Some(path) => format!(
            "[Output truncated after {} KB. Full redacted output ({total} bytes) saved to: {}]",
            SHOWN / 1024,
            path.display()
        ),
        None => format!("[Output truncated after {} KB. Full redacted output was {total} bytes.]", SHOWN / 1024),
    };
    Ok(format!("{}\n{note}", &text[..end]))
}

#[cfg(all(test, unix))]
static TEST_ORIGIN: std::sync::Mutex<Option<std::net::SocketAddr>> = std::sync::Mutex::new(None);

/// The bot integration test crosses runtimes. Only its exact example address uses this server.
#[cfg(all(test, unix))]
#[cfg_attr(not(feature = "direct"), expect(dead_code))]
pub(crate) fn test_origin(addr: std::net::SocketAddr) -> impl Drop {
    struct Origin;
    impl Drop for Origin {
        fn drop(&mut self) {
            *TEST_ORIGIN.lock().unwrap() = None;
        }
    }
    assert!(addr.ip().is_loopback());
    assert!(TEST_ORIGIN.lock().unwrap().replace(addr).is_none());
    Origin
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router,
        http::{HeaderMap, StatusCode},
        routing::get as route,
    };
    use guccibot_core::vault::SecretName;

    const FEED: &str = "https://news.example.test/feed";

    fn grant(auth: Auth) -> Grant {
        Grant { id: "test".into(), name: SecretName::parse("NEWS").unwrap(), url: FEED.into(), auth }
    }

    async fn server(router: Router) -> Url {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Url::parse(&format!("http://{addr}/feed")).unwrap()
    }

    #[test]
    fn only_a_literal_canonical_https_destination() {
        assert_eq!(validate(FEED), Ok(()));
        assert_eq!(validate("https://news.example.test/feed?q=one%20two&n=5"), Ok(()));
        for url in [
            "http://example.test/",
            "file:///tmp/feed",
            "HTTPS://example.test/feed",
            "https://ExAmple.test/",
            "https://news.éxample.test/",
            "https://foo..test/",
            "https://example.test./",
            "https://*.example.test/",
            "https://localhost/",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://2130706433/",
            "https://example.test@evil.test/",
            "https://:password@example.test/",
            "https://@example.test/",
            "https://example.test:443/",
            "https://example.test:8443/",
            "https://example.test/#",
            "https://example.test/feed#here",
            "https://example.test/a/../b",
            "https://example.test/%2e%2e/b",
            "https://example.test/%zz",
            "https://example.test/?q=%",
            "https://example.test/%00",
            "https://example.test/%7f",
            "https://example.test/%5C",
            "https://example.test/?q=%0d%0Aheader",
            "https://example.test/\r\nheader",
            "https://example.test\\@evil.test/",
            " https://example.test/",
            &format!("{FEED}{}", "x".repeat(2048)),
        ] {
            assert_eq!(validate(url), Err(INVALID.into()), "{url:?}");
        }
    }

    #[tokio::test]
    async fn only_the_chosen_header_is_sent_and_every_echo_is_redacted() {
        let app = Router::new().route(
            "/feed",
            route(|headers: HeaderMap| async move {
                let bearer = headers.get("authorization");
                let key = headers.get("x-api-key");
                assert_ne!(bearer.is_some(), key.is_some());
                let value = bearer.or(key).unwrap().to_str().unwrap();
                format!("{value}, again {value}")
            }),
        );
        let url = server(app).await;
        for (auth, echoed) in [(Auth::Bearer, "Bearer [secret NEWS]"), (Auth::ApiKey, "[secret NEWS]")] {
            let result = request(url.clone(), &grant(auth), Secret::new("fake-token".into()), None).await;
            assert_eq!(result, Ok(format!("{echoed}, again {echoed}")));
        }
        let error = request(url, &grant(Auth::ApiKey), Secret::new("fake-token\r\nmore: header".into()), None).await.unwrap_err();
        assert!(!error.contains("fake-token"));
    }

    #[tokio::test]
    async fn even_a_same_origin_redirect_stops_and_does_not_expose_the_response() {
        let app = Router::new()
            .route(
                "/feed",
                route(|| async { (StatusCode::TEMPORARY_REDIRECT, [("location", "/next?fake-token")], "fake-token") }),
            )
            .route("/next", route(|| async { "followed" }));
        let result = request(server(app).await, &grant(Auth::ApiKey), Secret::new("fake-token".into()), None).await;
        assert_eq!(result, Err("The Vault request returned HTTP 307.".into()));
    }

    #[tokio::test]
    async fn the_cap_applies_to_the_whole_reply_before_and_after_redaction() {
        for body in [".".repeat(LIMIT - 1) + "fake-token", "fake-token".repeat(LIMIT / 10)] {
            let app = Router::new().route("/feed", route(|| async move { body }));
            let result = request(server(app).await, &grant(Auth::Bearer), Secret::new("fake-token".into()), None).await;
            assert_eq!(result, Err(LARGE.into()));
        }
    }

    #[tokio::test]
    async fn oversized_redacted_reply_spills_to_file_and_reports_path() {
        let dir = tempfile::tempdir().unwrap();
        let body = format!("{}fake-token{}", "x".repeat(SHOWN), "y".repeat(64));
        let app = Router::new().route("/feed", route(|| async move { body }));
        let result =
            request(server(app).await, &grant(Auth::Bearer), Secret::new("fake-token".into()), Some(dir.path())).await.unwrap();
        assert!(!result.contains("fake-token"));
        let marker = "saved to: ";
        let start = result.find(marker).expect("spillover path reported") + marker.len();
        let path = Path::new(result[start..].trim_end_matches(']'));
        let saved = std::fs::read_to_string(path).unwrap();
        assert!(!saved.contains("fake-token"));
        assert!(saved.contains("[secret NEWS]"));
        assert!(result.contains(&format!("({} bytes)", saved.len())));
    }
}
