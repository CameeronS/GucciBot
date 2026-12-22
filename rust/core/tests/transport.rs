//! The direct connection, the `t3` command, the sign-in and the pictures that go along.

mod support;

use std::{
    io::Cursor,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use guccibot_core::{
    Error,
    chat_image::{ChatImage, MAX_COUNT},
    client::T3Client,
    connection::{Mode, T3Connection},
    orders::ThreadRef,
    sign_in::{self, T3Credential},
};
use image::{
    ImageDecoder, ImageEncoder, ImageReader, RgbImage, RgbaImage,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use jiff::Timestamp;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use support::{Request, TestServer, image};
use tokio::{io::AsyncWriteExt, net::TcpStream};
use url::{Url, form_urlencoded};

type Answer = Option<(u16, &'static str, String)>;
const JSON: &str = "application/json";
const EVENTS: &str = "text/event-stream";

fn far(id: &str) -> ThreadRef {
    ThreadRef { id: id.into(), environment: Some("other".into()) }
}

fn result(output: Value) -> String {
    json!({"result": {"structuredContent": output}}).to_string()
}

async fn until(done: impl Fn() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("waited too long");
}

fn discarded(server: &TestServer) -> Vec<Value> {
    server.calls("t3_attachment_discard").iter().map(|call| call.args()["attachmentId"].clone()).collect()
}

// MARK: Connection

#[tokio::test]
async fn failed_upload_discards_the_batch_without_sending_the_caption() {
    let server = TestServer::start().await;
    let images = [image("one"), image("fail")];
    let error = server.connection().send("chat", "My caption", None, Mode::Queue, &images).await.unwrap_err();
    assert_eq!(error, Error::new("T3 Code couldn’t upload fail.png."));
    until(|| discarded(&server).len() == 2).await;
    assert_eq!(discarded(&server), ["one.png", "fail.png"]);
    assert!(server.sends().is_empty());
}

#[tokio::test]
async fn unsupported_image_destinations_fail_before_upload() {
    let server = TestServer::start().await;
    let images = [image("one")];
    let connection = server.connection();
    assert!(connection.send("chat", "Hello", Some("other"), Mode::Queue, &images).await.is_err());
    let many = vec![image("one"); MAX_COUNT + 1];
    let error = connection.send("chat", "Hello", None, Mode::Queue, &many).await.unwrap_err();
    assert_eq!(error.to_string(), "Attach up to 8 images at once.");
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn failed_send_reports_the_reason() {
    let server = TestServer::start().await;
    let error = server.connection().send("unavailable", "Test", None, Mode::Queue, &[]).await.unwrap_err();
    assert_eq!(error, Error::new("T3 Code said: The thread is unavailable."));
}

/// A thread that doesn't exist is worth telling the bot about. Anything else may pass, so it isn't.
#[tokio::test]
async fn missing_thread_is_told_apart_from_a_transient_failure() {
    let connection = TestServer::start().await.connection();
    let gone = connection.send("gone:placeholder", "Hi", None, Mode::Auto, &[]).await.unwrap_err();
    assert_eq!(gone, Error::MissingThread("T3 Code said: Thread gone:placeholder is no longer available.".into()));
    assert!(matches!(connection.show("gone", 1, None).await, Err(Error::MissingThread(_))));
    let offline = connection.show("offline", 1, None).await.unwrap_err();
    assert_eq!(offline, Error::new("T3 Code answered with error 503."));
}

#[tokio::test]
async fn a_message_with_images_is_one_signed_turn() {
    let server = TestServer::start().await;
    let images = [image("one.jpeg"), image("two")];
    let started = server.connection().send("chat", "Compare", None, Mode::Queue, &images).await.unwrap();
    assert_eq!((started.thread_id.as_str(), started.run_id.as_deref()), ("chat", Some("turn")));
    let uploads: Vec<_> = server.requests().into_iter().filter(|call| call.target.starts_with("/upload")).collect();
    assert_eq!(uploads.len(), 2);
    for (upload, image) in uploads.iter().zip(&images) {
        assert_eq!(upload.body[..], image.data[..]);
        assert_eq!(upload.target, format!("/upload/{}?signed=true", image.name));
        assert_eq!((upload.content_type.as_deref(), upload.token.as_deref()), (Some("image/png"), None));
    }
    let sends = server.sends();
    assert_eq!((sends.len(), sends[0].tool().as_str()), (1, "t3_thread_send_attachments"));
    let args = sends[0].args();
    let size = images[0].data.len();
    let attachment = |name| json!({"type": "image", "id": name, "name": name, "mimeType": "image/png", "sizeBytes": size});
    assert_eq!(args["attachments"], json!([attachment("one.png"), attachment("two.png")]));
    assert_eq!((&args["threadId"], &args["message"]), (&json!("chat"), &json!("Compare")));
    assert!(discarded(&server).is_empty());
}

#[tokio::test]
async fn tools_get_the_arguments_they_know() {
    let server = TestServer::start().await;
    let mut client = T3Client::new(std::env::current_exe().ok()).unwrap();
    client.connection = Some(server.connection());
    client.send("chat", "Stop", true, &[]).await.unwrap();
    client.send("chat", "Later", false, &[]).await.unwrap();
    client.tell(&far("chat"), "Now", &[]).await.unwrap();
    let sent: Vec<_> = server.sends().iter().map(Request::args).collect();
    assert_eq!(
        sent,
        [
            json!({"threadId": "chat", "message": "Stop", "mode": "restart"}),
            json!({"threadId": "chat", "message": "Later", "mode": "queue"}),
            json!({"threadId": "chat", "message": "Now", "mode": "auto", "environmentId": "other"}),
        ]
    );
    let seen = client.show(&far("chat"), 5).await.unwrap();
    assert_eq!(seen.thread.status, "completed");
    let seen: Vec<_> = seen.messages.iter().map(|message| (message.role.as_str(), message.text.as_str())).collect();
    assert_eq!(seen, [("user", "Now"), ("assistant", "Received.")]);
    assert_eq!(
        server.calls("t3_thread_read")[0].args(),
        json!({"threadId": "chat", "limit": 5, "runLimit": 10, "maxCharsPerItem": 20_000, "environmentId": "other"})
    );
    server.connection().organize("chat", "archive").await.unwrap();
    assert_eq!(server.calls("t3_thread_organize")[0].args(), json!({"threadId": "chat", "action": "archive"}));
}

#[tokio::test]
async fn without_the_program_only_a_connection_reaches_t3_code() {
    let mut client = T3Client::absent();
    assert!(!client.is_installed());
    let missing = client.send("chat", "Hi", false, &[]).await.unwrap_err();
    assert_eq!(missing, Error::new("T3 Code isn't installed on this computer."));

    let server = TestServer::start().await;
    client.connection = Some(server.connection());
    client.send("chat", "Hi", false, &[]).await.unwrap();
    assert_eq!(server.sends()[0].args()["message"], "Hi");
}

#[tokio::test]
async fn calls_arriving_together_open_one_session() {
    let server = TestServer::start().await;
    let connection = server.connection();
    let calls = (0..5).map(|_| connection.call::<Value>("anything", json!({})));
    assert!(futures_util::future::join_all(calls).await.iter().all(Result::is_ok));
    let methods: Vec<_> = server.requests().iter().map(Request::method).collect();
    assert_eq!(methods[..2], ["initialize", "notifications/initialized"]);
    assert_eq!(methods[2..], ["tools/call"; 5]);
    let requests = server.requests();
    assert!(requests.iter().all(|call| call.token.as_deref() == Some("Bearer test")));
    assert_eq!(requests[0].session, None);
    assert!(requests[1..].iter().all(|call| call.session.as_deref() == Some("test")));
    assert_eq!(requests[1].json().get("id"), None);
}

/// The first caller may lose interest while the others still wait for the session it asked for.
#[tokio::test]
async fn opening_outlives_the_call_that_asked_for_it() {
    let server = TestServer::start().await;
    let connection = server.connection();
    tokio::select! {
        biased;
        _ = connection.call::<Value>("given up", json!({})) => panic!("it can't be done yet"),
        () = std::future::ready(()) => {}
    }
    connection.call::<Value>("anything", json!({})).await.unwrap();
    let opened = server.requests().iter().filter(|call| call.method() == "initialize").count();
    assert_eq!((opened, server.calls("given up").len()), (1, 0));
}

#[tokio::test]
async fn an_ended_session_is_reopened_once() {
    for (times, status, works) in [(1, 404, true), (1, 400, true), (2, 404, false)] {
        let refused = AtomicUsize::new(0);
        let server = TestServer::scripted(move |call| {
            (call.tool() == "anything" && refused.fetch_add(1, SeqCst) < times).then(|| (status, JSON, String::new()))
        })
        .await;
        let answer = server.connection().call::<Value>("anything", json!({})).await;
        assert_eq!(answer.is_ok(), works);
        let opened = server.requests().iter().filter(|call| call.method() == "initialize").count();
        assert_eq!((opened, server.calls("anything").len()), (2, 2));
    }
}

#[tokio::test]
async fn an_event_stream_may_carry_progress_first() {
    let server = TestServer::scripted(|call| {
        let progress = json!({"method": "notifications/progress", "params": {"progress": 1}});
        let answer = match call.tool().as_str() {
            "good" => result(json!({"text": "Grüße"})),
            "bad" => json!({"error": {"message": "No such tool"}}).to_string(),
            _ => return None,
        };
        let late = result(json!({"text": "too late"}));
        let events = format!(": hi\r\n\r\nevent: message\r\ndata: {progress}\r\n\r\ndata:{answer}\n\ndata: {late}\n\n");
        Some((200, EVENTS, events))
    })
    .await;
    let connection = server.connection();
    assert_eq!(connection.call::<Value>("good", json!({})).await, Ok(json!({"text": "Grüße"})));
    assert_eq!(connection.call::<Value>("bad", json!({})).await, Err(Error::new("T3 Code said: No such tool")));
}

/// T3 Code may keep the stream open after the answer.
#[tokio::test]
async fn reading_stops_at_the_answer() {
    use axum::{Router, body::Body, response::Response};
    use futures_util::{StreamExt, stream};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let app = Router::new().fallback(async || {
        // One event in two pieces, split inside a letter.
        let event = format!("data: {}\n\n", result(json!("ü"))).into_bytes();
        let middle = event.iter().position(|byte| !byte.is_ascii()).unwrap() + 1;
        let parts = [event[..middle].to_vec(), event[middle..].to_vec()].map(Ok::<_, std::io::Error>);
        let body = Body::from_stream(stream::iter(parts).chain(stream::pending()));
        Response::builder().header("content-type", EVENTS).body(body).unwrap()
    });
    tokio::spawn(async move { axum::serve(listener, app).await });
    let connection = T3Connection::new(&origin, "test");
    let answer = connection.call::<String>("anything", json!({}));
    assert_eq!(tokio::time::timeout(Duration::from_secs(5), answer).await.unwrap(), Ok("ü".into()));
}

/// What Swift makes of these characters, which JSON allows inside text.
#[tokio::test]
async fn unusual_line_ends_are_lost_as_in_swift() {
    let server = TestServer::scripted(|call| match call.tool().as_str() {
        "plain" => Some((200, JSON, result(json!("a\u{2028}b\u{85}c")))),
        "stream" => Some((200, EVENTS, format!("data: {}\n\n", result(json!("a\u{2028}b"))))),
        _ => None,
    })
    .await;
    let connection = server.connection();
    assert_eq!(connection.call::<String>("plain", json!({})).await, Ok("abc".into()));
    assert_eq!(
        connection.call::<String>("stream", json!({})).await,
        Err(Error::NoAnswer("T3 Code gave an answer I couldn't read.".into()))
    );
}

#[tokio::test]
async fn failures_come_in_plain_words() {
    let server = TestServer::scripted(|call| match call.tool().as_str() {
        "signed out" => Some((401, JSON, String::new())),
        "odd" => Some((200, JSON, "<html>".into())),
        "silent" => Some((200, JSON, json!({"result": {}}).to_string())),
        "long" => {
            let text = "é".repeat(400);
            Some((200, JSON, json!({"result": {"isError": true, "content": [{"text": text}]}}).to_string()))
        }
        _ => None,
    })
    .await;
    let connection = server.connection();
    let fails = async |tool| connection.call::<Value>(tool, json!({})).await.unwrap_err();
    assert_eq!(fails("signed out").await, Error::SignedOut);
    assert_eq!(fails("odd").await, Error::NoAnswer("T3 Code gave an answer I couldn't read.".into()));
    assert_eq!(fails("silent").await, Error::new("T3 Code said: nothing useful."));
    assert_eq!(fails("long").await, Error::new(format!("T3 Code said: {}", "é".repeat(300))));

    let nobody = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let closed = T3Connection::new(&Url::parse(&format!("http://{nobody}")).unwrap(), "secret");
    let error = closed.call::<Value>("anything", json!({})).await.unwrap_err();
    assert_eq!(error, Error::NoAnswer("I couldn't reach T3 Code. Is it open?".into()));
    assert!(!format!("{closed:?}").contains("secret"));
}

#[tokio::test]
async fn images_only_go_where_t3_code_is() {
    for address in ["http://example.invalid/upload", "//127.0.0.1:1/upload", "https://127.0.0.1/upload", "http://"] {
        let server = TestServer::scripted(move |call| {
            let upload = json!({"attachmentId": "a", "relativeUrl": address});
            (call.tool() == "t3_attachment_prepare_upload").then(|| (200, JSON, result(upload)))
        })
        .await;
        let error = server.connection().send("chat", "Hi", None, Mode::Queue, &[image("one")]).await.unwrap_err();
        assert_eq!(error, Error::new("T3 Code returned an invalid upload address."));
        until(|| discarded(&server) == ["a"]).await;
    }
}

#[tokio::test]
async fn giving_up_on_a_send_discards_what_was_uploaded() {
    let server = TestServer::start().await;
    let connection = server.connection();
    let images = [image("one"), image("two"), image("three")];
    let uploading = || server.requests().iter().any(|call| call.target.starts_with("/upload/two.png"));
    tokio::select! {
        biased;
        () = async { while !uploading() { tokio::task::yield_now().await } } => {}
        _ = connection.send("chat", "Hi", None, Mode::Queue, &images) => panic!("it should have been dropped"),
    }
    until(|| discarded(&server).len() >= 2).await;
    assert_eq!(discarded(&server)[..2], ["one.png", "two.png"]);
    assert!(server.sends().is_empty());
}

// MARK: Sign-in

#[test]
fn sign_in_forms_escape_everything_unsafe() {
    assert_eq!(sign_in::form(&[("a", "x+y/z=&"), ("b", "c d")]), "a=x%2By%2Fz%3D%26&b=c%20d");
}

fn sign_in_server(call: &Request) -> Answer {
    match call.target.as_str() {
        "/oauth/mcp/register" => Some((201, JSON, json!({"client_id": "client one"}).to_string())),
        "/oauth/mcp/token" => Some((200, JSON, json!({"access_token": "secret", "expires_in": 2_592_000}).to_string())),
        _ => None,
    }
}

fn fields(text: &str) -> std::collections::HashMap<String, String> {
    form_urlencoded::parse(text.as_bytes()).into_owned().collect()
}

async fn visit(url: String) -> (u16, String) {
    let browser = reqwest::Client::builder().no_proxy().build().unwrap();
    let response = browser.get(url).header("Cookie", "x".repeat(12_000)).send().await.unwrap();
    (response.status().as_u16(), response.text().await.unwrap())
}

#[tokio::test]
async fn a_whole_sign_in() {
    let server = TestServer::scripted(sign_in_server).await;
    let page = Mutex::new(None);
    let browse = async {
        until(|| page.lock().unwrap().is_some()).await;
        let page: Url = page.lock().unwrap().clone().unwrap();
        let asked = fields(page.query().unwrap());
        let redirect = &asked["redirect_uri"];
        assert!(redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/callback"));
        let address = Url::parse(redirect).unwrap();

        // A connection the browser opens and doesn't use, its favicon, and another page that guesses.
        let mut idle = TcpStream::connect((address.host_str().unwrap(), address.port().unwrap())).await.unwrap();
        idle.write_all(b"G").await.unwrap();
        assert_eq!(visit(redirect.replace("callback", "favicon.ico")).await.0, 404);
        visit(format!("{redirect}?code=stolen&state=guess")).await;
        visit(format!("{redirect}?code=stolen")).await;
        let (status, text) = visit(format!("{redirect}?code=a%2Bb+c&state={}&code=second", asked["state"])).await;
        assert!(status == 200 && text.contains("All set."));
        asked
    };
    let open = |url: &Url| *page.lock().unwrap() = Some(url.clone());
    let (signed_in, asked) = tokio::join!(sign_in::run(&server.origin, open), browse);
    let signed_in = signed_in.unwrap();

    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    let register = json!({
        "client_name": "GucciBot", "redirect_uris": [asked["redirect_uri"]], "token_endpoint_auth_method": "none",
    });
    assert_eq!(requests[0].json(), register);
    assert_eq!(requests[1].content_type.as_deref(), Some("application/x-www-form-urlencoded"));
    let body = std::str::from_utf8(&requests[1].body).unwrap();
    let sent = fields(body);
    let resource = server.origin.join("mcp").unwrap().to_string();
    for (name, value) in [
        ("grant_type", "authorization_code"),
        ("code", "a+b+c"),
        ("redirect_uri", &asked["redirect_uri"]),
        ("client_id", "client one"),
        ("resource", &resource),
    ] {
        assert_eq!(sent[name], value);
    }
    assert_eq!((asked["response_type"].as_str(), asked["code_challenge_method"].as_str()), ("code", "S256"));
    assert_eq!((asked["client_id"].as_str(), &asked["resource"]), ("client one", &resource));
    assert_eq!(asked["code_challenge"], URL_SAFE_NO_PAD.encode(Sha256::digest(&sent["code_verifier"])));
    assert!(sent["code_verifier"].len() == 43 && sent["code_verifier"] != asked["state"]);

    let saved = serde_json::to_value(&signed_in).unwrap();
    assert_eq!(saved["token"], "secret");
    let lasts = saved["expires"].as_f64().unwrap() + 978_307_200.0 - Timestamp::now().as_second() as f64;
    assert!((2_591_990.0..=2_592_001.0).contains(&lasts));
    assert!(!format!("{signed_in:?}").contains("secret"));
}

#[tokio::test]
async fn a_refused_sign_in_says_why() {
    let server = TestServer::scripted(sign_in_server).await;
    for (answer, words) in
        [("error=access_denied", "You didn't approve GucciBot."), ("error=server_error", "T3 Code didn't approve GucciBot.")]
    {
        let open = |url: &Url| {
            let asked = fields(url.query().unwrap());
            tokio::spawn(visit(format!("{}?{answer}&state={}", asked["redirect_uri"], asked["state"])));
        };
        assert_eq!(sign_in::run(&server.origin, open).await, Err(Error::new(words)));
    }
    let refusing = TestServer::scripted(|_| Some((500, JSON, String::new()))).await;
    let error = sign_in::run(&refusing.origin, |_| panic!("nothing to show")).await;
    assert_eq!(error, Err(Error::new("T3 Code refused the sign-in.")));
}

fn credential(expires: f64) -> T3Credential {
    serde_json::from_value(json!({"token": "secret", "expires": expires})).unwrap()
}

#[test]
fn a_saved_sign_in_opens_until_it_expires() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("not there yet").join("connection.json");
    assert_eq!(T3Credential::load(&file), None);
    let now = Timestamp::now().as_second() as f64 - 978_307_200.0;
    let fresh = credential(now + 60.5);
    for _ in 0..2 {
        fresh.save(&file).unwrap();
        assert_eq!(T3Credential::load(&file).as_ref(), Some(&fresh));
    }
    let saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved, json!({"token": "secret", "expires": now + 60.5}));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert!(!T3Credential::saved(&file).unwrap().has_expired());
    credential(now - 1.0).save(&file).unwrap();
    assert_eq!(T3Credential::load(&file), None);
    assert!(T3Credential::saved(&file).unwrap().has_expired());
    std::fs::write(&file, "{").unwrap();
    assert_eq!(T3Credential::load(&file), None);
    assert_eq!(T3Credential::saved(&file), None);
}

#[test]
fn the_server_is_where_t3_code_says() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(sign_in::local_server(home.path()), None);
    std::fs::create_dir(home.path().join("userdata")).unwrap();
    std::fs::write(home.path().join("userdata/server-runtime.json"), r#"{"pid": 1, "port": 4321}"#).unwrap();
    assert_eq!(sign_in::local_server(home.path()).unwrap().as_str(), "http://127.0.0.1:4321/");
}

// MARK: The t3 command

#[cfg(unix)]
fn fake_t3(folder: &std::path::Path, script: &str) -> T3Client {
    use std::os::unix::fs::PermissionsExt;
    let file = folder.join("t3");
    std::fs::write(&file, format!("#!/bin/sh\ncd '{}'\n{script}\n", folder.display())).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    T3Client::new(Some(file)).unwrap()
}

#[cfg(unix)]
#[tokio::test]
async fn the_command_gets_its_arguments_and_the_message() {
    let folder = tempfile::tempdir().unwrap();
    let script = r#"printf '%s\n' "$@" > args; cat > message; echo '{"threadId": "t", "runId": null, "more": 1}'"#;
    let client = fake_t3(folder.path(), script);
    let read = |name| std::fs::read_to_string(folder.path().join(name)).unwrap();
    // More than a pipe holds.
    let message = format!("Hi $HOME \"you\"\n{}", "é".repeat(200_000));
    let started = client.send("thread one", &message, true, &[]).await.unwrap();
    assert_eq!((started.thread_id.as_str(), started.run_id), ("t", None));
    assert_eq!(read("args"), "thread\nsend\nthread one\n-\n--json\n");
    assert!(read("message") == message);

    client.add_project("/a b", "My app").await.unwrap();
    assert_eq!((read("args").as_str(), read("message").as_str()), ("project\nadd\n/a b\n--title\nMy app\n", ""));

    let near = ThreadRef { id: "t".into(), environment: None };
    let odd = client.show(&near, 3).await.unwrap_err();
    assert_eq!(odd, Error::NoAnswer("T3 Code gave an answer I couldn't read.".into()));
    assert_eq!(read("args"), "thread\nshow\nt\n--messages\n3\n--json\n");

    client.tell(&near, "Now", &[]).await.unwrap();
    assert_eq!(read("message"), "Now");
    for refused in [client.tell(&far("t"), "Now", &[]).await, client.show(&far("t"), 3).await.map(drop)] {
        assert!(refused.unwrap_err().to_string().starts_with("I need the direct connection"));
    }
    let images = client.send("t", "Hi", false, &[image("one")]).await.unwrap_err();
    assert_eq!(images, Error::new("Connect to T3 Code in Plugins to send images."));
}

#[cfg(unix)]
#[tokio::test]
async fn a_failing_command_says_why() {
    let folder = tempfile::tempdir().unwrap();
    // It doesn't read what it is sent, and fills both pipes.
    let client = fake_t3(folder.path(), "yes out | head -n 100000; yes err | head -n 100000 >&2; echo ' No way. ' >&2; exit 3");
    let error = client.send("t", &"x".repeat(1_000_000), false, &[]).await.unwrap_err().to_string();
    let said = error.strip_prefix("T3 Code said: ").unwrap();
    assert_eq!(said.chars().count(), 300);
    assert!(said.ends_with("out\nout"));

    let client = fake_t3(folder.path(), "echo; echo ' No way. ' >&2; exit 3");
    let error = client.add_project("/a", "b").await.unwrap_err();
    assert_eq!(error, Error::new("T3 Code said: No way."));
}

#[cfg(unix)]
#[tokio::test]
async fn a_command_nobody_waits_for_still_finishes() {
    let folder = tempfile::tempdir().unwrap();
    let client = fake_t3(folder.path(), "touch started; sleep 0.3; touch finished");
    tokio::select! {
        _ = client.add_project("/a", "b") => panic!("it should still be running"),
        () = until(|| folder.path().join("started").exists()) => {}
    }
    until(|| folder.path().join("finished").exists()).await;
}

#[test]
fn a_given_command_that_cannot_run_is_an_error() {
    let folder = tempfile::tempdir().unwrap();
    let chosen = T3Client::new(Some(folder.path().into()));
    assert!(chosen.is_err(), "nor is another one used in its place");
}

// MARK: Pictures

fn encoded(picture: impl Into<image::DynamicImage>, format: image::ImageFormat) -> Vec<u8> {
    let mut data = Cursor::new(vec![]);
    picture.into().write_to(&mut data, format).unwrap();
    data.into_inner()
}

/// Noise, so it stays big.
fn noise(seed: &mut u32) -> u8 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 24) as u8
}

#[test]
fn supported_pictures_stay_as_they_are() {
    use image::ImageFormat::{Gif, Jpeg, Png, WebP};
    for (format, suffix) in [(Png, "png"), (Jpeg, "jpeg"), (Gif, "gif"), (WebP, "webp")] {
        let data = encoded(RgbImage::new(3, 2), format);
        let kept = ChatImage::new(&data, "my photo.heic").unwrap();
        assert_eq!((kept.name, kept.mime_type), (format!("my photo.{suffix}"), format.to_mime_type()));
        assert_eq!(kept.data[..], data[..]);
    }
    for data in [&b"hello"[..], b"", &encoded(RgbImage::new(3, 2), Png)[..20]] {
        let error = ChatImage::new(data, "a.png").unwrap_err();
        assert_eq!(error, Error::new("I couldn’t open a.png as an image."));
    }
}

/// Checked against what Foundation makes of them.
#[test]
fn pictures_keep_their_name() {
    let long = "👩‍👩‍👧".repeat(130);
    for (name, base) in [
        ("a/b.tar.gz", "b.tar"),
        ("", "Image"),
        (".png", ".png"),
        ("foo.", "foo."),
        ("my.v2 final", "my.v2 final"),
        ("a..png", "a."),
        (&long, &"👩‍👩‍👧".repeat(120)),
    ] {
        assert_eq!(image(name).name, format!("{base}.png"));
    }
}

#[test]
fn other_pictures_become_png() {
    let picture = RgbImage::from_fn(4, 3, |x, y| image::Rgb([x as u8 * 60, y as u8 * 80, 9]));
    for format in [image::ImageFormat::Bmp, image::ImageFormat::Tiff] {
        let made = ChatImage::new(&encoded(picture.clone(), format), "Scan.bmp").unwrap();
        assert_eq!((made.name.as_str(), made.mime_type), ("Scan.png", "image/png"));
        assert_eq!(image::load_from_memory(&made.data).unwrap().to_rgb8(), picture);
    }
}

#[test]
fn big_pictures_are_turned_upright_and_scaled() {
    let picture = RgbImage::from_fn(3400, 1100, |x, y| image::Rgb(if x < 300 && y < 300 { [255, 0, 0] } else { [0; 3] }));
    let profile = [&[0; 16][..], b"RGB ", &[0; 108]].concat();
    let mut data = vec![];
    let mut writer = PngEncoder::new_with_quality(&mut data, CompressionType::Uncompressed, FilterType::NoFilter);
    // Lying on its side: orientation 6.
    let exif = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
    writer.set_exif_metadata(exif.to_vec()).unwrap();
    writer.set_icc_profile(profile.clone()).unwrap();
    picture.write_with_encoder(writer).unwrap();
    assert!(data.len() > 10 * 1024 * 1024);

    let made = ChatImage::new(&data, "wide.png").unwrap();
    assert_eq!((made.name.as_str(), made.mime_type), ("wide.png", "image/png"));
    let reader = ImageReader::new(Cursor::new(&made.data)).with_guessed_format().unwrap();
    assert_eq!(reader.into_decoder().unwrap().icc_profile().unwrap(), Some(profile));
    let upright = image::load_from_memory(&made.data).unwrap().to_rgb8();
    assert_eq!(upright.dimensions(), (1035, 3200));
    assert_eq!(upright.get_pixel(1000, 30).0, [255, 0, 0]);
    assert_eq!(upright.get_pixel(30, 30).0, [0; 3]);
}

#[test]
fn a_picture_too_big_for_png_becomes_jpeg() {
    let mut seed = 1;
    // The top is clear, and what can be seen through it is white.
    let picture = RgbaImage::from_fn(2000, 2000, |_, y| {
        let grain = [noise(&mut seed), noise(&mut seed), noise(&mut seed)];
        image::Rgba([grain[0], grain[1], grain[2], if y < 100 { 0 } else { 255 }])
    });
    let made = ChatImage::new(&encoded(picture, image::ImageFormat::Tiff), "noise.tiff").unwrap();
    assert_eq!((made.name.as_str(), made.mime_type), ("noise.jpg", "image/jpeg"));
    let seen = image::load_from_memory(&made.data).unwrap().to_rgb8();
    assert_eq!((seen.dimensions(), seen.get_pixel(50, 50).0), ((2000, 2000), [255; 3]));
}
