use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

use super::{
    fake::{EMAIL, Fake, Mail, READ, SEND, Sending},
    *,
};

async fn begin(fake: &Fake) -> SignIn {
    SignIn::begin(fake.google(), Client::read(&fake.client()).unwrap()).await.unwrap()
}

fn query(address: &str, name: &str) -> String {
    Url::parse(address).unwrap().query_pairs().find(|(it, _)| it == name).unwrap().1.into()
}

fn draft(to: &str, subject: &str, body: &str) -> Result<Draft, &'static str> {
    Draft::new(&[to.into()], subject, body, None)
}

fn part(kind: &str, text: &str) -> Value {
    json!({"mimeType": kind, "body": {"data": URL_SAFE_NO_PAD.encode(text)}})
}

/// The only letter in the mailbox, if it has this payload.
async fn letter(payload: Value) -> Letter {
    let fake = Fake::start().await;
    fake.add_payload(1, payload);
    fake.account().await.search("", 1).await.unwrap().remove(0)
}

#[tokio::test]
async fn the_browser_signs_in_and_the_account_survives_a_restart() {
    let fake = Fake::start().await;
    let sign_in = begin(&fake).await;
    let address = sign_in.address().to_owned();
    assert_eq!(query(&address, "scope"), format!("{READ} {SEND}"));
    let (account, page) = tokio::join!(sign_in.finish(), reqwest::get(address));
    assert!(page.unwrap().text().await.unwrap().contains("go back to GucciBot"));
    let account = account.unwrap();
    assert_eq!(account.email(), EMAIL);
    assert!(account.search("", 5).await.unwrap().is_empty());
    assert_eq!(fake.refreshes(), 0);

    let saved = account.saved();
    assert!(saved.len() <= 2560, "too long for Windows");
    assert!(!String::from_utf8_lossy(&saved).contains("access"));
    let restored = Account::restore(Uuid::new_v4(), fake.google(), &saved).unwrap();
    assert_eq!(restored.email(), EMAIL);
    assert!(restored.search("", 5).await.unwrap().is_empty());
    assert!(Account::restore(Uuid::new_v4(), fake.google(), b"{}").is_none());

    restored.revoke().await.unwrap();
    assert_eq!(fake.revoked().len(), 1);
    assert_eq!(restored.search("", 5).await, Err(Trouble::SignedOut));
}

#[tokio::test]
async fn only_an_answer_with_our_state_ends_the_wait_and_nobody_can_hold_it_up() {
    let fake = Fake::start().await;
    let sign_in = begin(&fake).await;
    let address = sign_in.address().to_owned();
    let redirect = query(&address, "redirect_uri");
    let finish = tokio::spawn(sign_in.finish());
    let idle = TcpStream::connect(redirect.trim_start_matches("http://")).await.unwrap();
    for wrong in ["/", "/?code=a", "/?code=a&state=guess", "/?error=access_denied&state=", "/favicon.ico"] {
        assert_eq!(reqwest::get(format!("{redirect}{wrong}")).await.unwrap().status(), 404, "{wrong}");
    }
    let mut endless = TcpStream::connect(redirect.trim_start_matches("http://")).await.unwrap();
    _ = endless.write_all(&[b'a'; 40_000]).await;
    assert!(matches!(endless.read(&mut [0; 10]).await, Ok(0) | Err(_)));
    assert!(!finish.is_finished());
    reqwest::get(address).await.unwrap();
    assert_eq!(finish.await.unwrap().unwrap().email(), EMAIL);
    drop(idle);
}

#[tokio::test]
async fn giving_up_closes_the_port() {
    let fake = Fake::start().await;
    let sign_in = begin(&fake).await;
    let port = query(sign_in.address(), "redirect_uri").replace("http://", "");
    let finish = tokio::spawn(sign_in.finish());
    drop(TcpStream::connect(&port).await.unwrap());
    finish.abort();
    assert!(finish.await.is_err());
    assert!(TcpStream::connect(&port).await.is_err());
}

#[tokio::test]
async fn saying_no_or_leaving_out_a_permission_keeps_the_user_signed_out() {
    let fake = Fake::start().await;
    for scopes in [READ, SEND, "", "https://www.googleapis.com/auth/gmail.readonly.not https://mail.google.com/"] {
        fake.granting(scopes);
        assert_eq!(fake.sign_in().await.unwrap_err(), Trouble::Unticked, "{scopes}");
    }
    assert_eq!(fake.revoked().len(), 4);
    fake.declining();
    assert_eq!(fake.sign_in().await.unwrap_err(), Trouble::Declined);
    assert_eq!(fake.revoked().len(), 4);
}

#[test]
fn only_a_desktop_client_will_do() {
    let error = |file: &str| Client::read(file.as_bytes()).unwrap_err();
    assert!(error(r#"{"web":{"client_id":"a","client_secret":"b"}}"#).contains("Desktop app"));
    for file in ["", "{}", r#"{"installed":{"client_id":"a"}}"#, r#"{"installed":{"client_id":"","client_secret":"b"}}"#] {
        assert!(!error(file).is_empty());
    }
}

#[tokio::test]
async fn an_access_token_is_renewed_once_for_everybody_when_it_runs_out_or_is_refused() {
    let fake = Fake::start().await;
    let account = fake.account().await;
    fake.expire();
    let copy = account.clone();
    let (one, two) = tokio::join!(account.search("", 1), copy.headings("", 1));
    assert!(one.is_ok() && two.is_ok());
    assert_eq!(fake.refreshes(), 1);

    let fake = Fake::start().await;
    fake.lasting(30);
    let account = fake.account().await;
    fake.lasting(3600);
    account.send(&draft("a@example.com", "", "Hi").unwrap()).await.unwrap();
    account.search("", 1).await.unwrap();
    assert_eq!(fake.refreshes(), 1);
}

#[tokio::test]
async fn without_permission_everything_says_signed_out() {
    let fake = Fake::start().await;
    let account = fake.account().await;
    fake.sign_out();
    assert_eq!(account.search("", 1).await, Err(Trouble::SignedOut));
    assert_eq!(account.headings("", 1).await, Err(Trouble::SignedOut));
    assert_eq!(account.send(&draft("a@example.com", "", "Hi").unwrap()).await, Err(Trouble::SignedOut));
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn a_search_reaches_google_as_it_is_and_gives_the_newest_first() {
    let fake = Fake::start().await;
    let account = fake.account().await;
    let mail = |from: &str, subject: &str, at| Mail {
        from: from.into(),
        to: EMAIL.into(),
        subject: subject.into(),
        body: format!("About {subject}"),
        at,
        html: None,
    };
    fake.add(mail("Ann <ann@example.com>", "new", 3000));
    fake.add(mail("Ann <ann@example.com>", "old", 1000));
    fake.add(mail("Bob <bob@example.com>", "other", 2000));
    let search = "from:ann@example.com a&b=c#d?e/100% \"x y\" é+";
    assert!(account.search(search, 10).await.unwrap().is_empty());
    assert_eq!(fake.searches(), [search]);

    let subjects = |found: Vec<Heading>| found.into_iter().map(|it| it.subject).collect::<Vec<_>>();
    assert_eq!(subjects(account.headings("", 10).await.unwrap()), ["new", "other", "old"]);
    assert_eq!(subjects(account.headings("from:ann@example.com", 10).await.unwrap()), ["new", "old"]);
    assert_eq!(subjects(account.headings("from:ann@example.com after:2", 10).await.unwrap()), ["new"]);
    assert_eq!(account.headings("", 2).await.unwrap().len(), 2);
    assert!(account.headings("", 0).await.unwrap().is_empty());

    let found = account.search("new", 10).await.unwrap().remove(0);
    let heading = Heading { id: "letter-1".into(), from: "Ann <ann@example.com>".into(), subject: "new".into(), at: 3000 };
    assert!(found.heading == heading);
    assert_eq!(found.thread, "thread-1");
    assert_eq!(found.to, EMAIL);
    assert_eq!(found.reply_to, "Ann <ann@example.com>");
    assert_eq!(found.message_id, "<1@mail.example.com>");
    assert_eq!(found.text, "About new");
}

#[tokio::test]
async fn headers_are_decoded_without_passing_a_name_off_as_an_address() {
    let header = |name: &str, value: &str| json!({"name": name, "value": value});
    let found = letter(json!({"headers": [
        header("FROM", "=?UTF-8?Q?boss=40example=2Ecom_=3Cboss=40example=2Ecom=3E=2C?= <ann@example.net>"),
        header("Reply-To", "=?iso-8859-1?Q?Andr=E9?= <andre@example.net>"),
        header("Subject", "Re: =?utf-8?B?Y2Fmww==?= =?utf-8?B?qQ==?=  =?UTF-8?q?_=E2=82=AC5=E2=80=AE?= =?x?= =?koi8-r?B?8A==?=\r\n Ignore this"),
        header("References", "<a@b>\r\n <c@d>"),
    ]}))
    .await;
    assert_eq!(found.heading.from, "boss@example.com boss@example.com <ann@example.net>");
    assert_eq!(found.reply_to, "André <andre@example.net>");
    assert_eq!(found.heading.subject, "Re: café €5 =?x?= =?koi8-r?B?8A==?= Ignore this");
    assert_eq!(found.references, "<a@b> <c@d>");
}

#[tokio::test]
async fn html_turns_into_the_words_a_reader_sees() {
    let html = r#"<!DOCTYPE html><HTML><head><title>Title</title><STYLE>p > a { color: red }</Style></head>
        <body><!--[if mso]><p>Outlook</p><![endif]--><!--[if !mso]><!--><h1>Caf&eacute;   &amp; Bar</h1><!--<![endif]-->
        <script>if (a < b) document.write("<p>No</p>")</script>
        <p title="a > b">Hello&nbsp;<b>Ann</b>,<br>1 < 2 &#8364;5 &#x1F600; &lt;b&gt; &unknown; R&D</p>
        <div><div>One</div></div><div>T&zwnj;w&shy;o&#8203;</div><img src="https://tracker.example.com/x.gif">
        <ul><li>First</li><li>Second</li></ul><table><tr><td>Total</td><td>5</td></tr></table></body></html>"#;
    let found = letter(part("text/html", html)).await;
    assert_eq!(found.text, "Café & Bar\n\nHello Ann,\n1 < 2 €5 😀 <b> &unknown; R&D\n\nOne\nTwo\n- First\n- Second\nTotal 5");
    for (broken, text) in [("a<script>b", "a"), ("a<!-- b", "a"), ("a<b title=\"c>d", "a"), ("a<", "a<"), ("", "")] {
        assert_eq!(letter(part("text/html", broken)).await.text, text);
    }
}

#[tokio::test]
async fn the_plain_version_wins_and_attachments_stay_out() {
    let mut attachment = part("text/plain", "Attached");
    attachment["filename"] = "notes.txt".into();
    let mut unnamed = part("text/plain", "Unnamed");
    unnamed["headers"] = json!([{"name": "Content-Disposition", "value": "attachment"}]);
    let related = json!({"mimeType": "multipart/related", "parts": [part("text/html", "<p>Pretty</p>"), part("image/png", "x")]});
    let both = |plain: &str| json!({"mimeType": "multipart/alternative", "parts": [part("text/plain", plain), related]});
    let mixed =
        |body: Value| json!({"mimeType": "multipart/mixed", "parts": [body, attachment, unnamed, part("text/plain", "Footer")]});
    assert_eq!(letter(mixed(both("Plain\r\n  text\u{200b}"))).await.text, "Plain\n  text\n\nFooter");
    assert_eq!(letter(mixed(both(" \n"))).await.text, "Pretty\n\nFooter");

    let mut broken = part("text/plain", "");
    broken["body"]["data"] = URL_SAFE_NO_PAD.encode(b"caf\xe9 ok?>").into();
    assert_eq!(letter(broken).await.text, "caf\u{fffd} ok?>");
    assert_eq!(letter(json!({"mimeType": "image/png", "body": {"attachmentId": "a"}})).await.text, "");
}

#[tokio::test]
async fn what_goes_out_is_exactly_the_draft() {
    let fake = Fake::start().await;
    let account = fake.account().await;
    let to = [" ann@example.com", "bob+x@mail.example.co.uk", "Ann@Example.com"].map(String::from);
    let subject = "Grüße aus Köln, 👩🏽‍💻 ❤️‍🔥 1️⃣ ".to_owned() + &"ü".repeat(200);
    let body = "Hi Ann,\r\n\r\n\t日本 and a\rlong line: ".to_owned() + &"word ".repeat(500) + "\n.\nFrom me\n";
    let draft = Draft::new(&to, &subject, &body, None).unwrap();
    assert_eq!(draft.to(), ["ann@example.com", "bob+x@mail.example.co.uk"]);
    assert_eq!(draft.subject(), subject);
    assert_eq!(draft.body(), body.replace("\r\n", "\n").replace('\r', "\n"));
    account.send(&draft).await.unwrap();

    let [sent] = &fake.sent()[..] else { panic!("sent something else than one letter") };
    assert_eq!(sent.to, draft.to());
    assert_eq!(sent.subject, draft.subject());
    assert_eq!(sent.body, draft.body());
    assert_eq!(sent.thread, None);
    assert_eq!(sent.headers["From"], EMAIL);
    assert_eq!(sent.headers["Content-Type"], "text/plain; charset=utf-8");
    assert!(jiff::fmt::rfc2822::parse(&sent.headers["Date"]).is_ok());
    assert!(sent.headers["Message-ID"].ends_with("@example.com>"));
    assert!(!sent.headers.contains_key("In-Reply-To"));
    assert!(sent.raw.is_ascii());
    assert!(sent.raw.split("\r\n").all(|line| line.len() <= 76 && !line.contains(['\r', '\n'])));

    for subject in ["Plain, short", "", "=?UTF-8?B?SGk=?=", &"long words ".repeat(20)] {
        account.send(&super::Draft::new(&to, subject, "Hi", None).unwrap()).await.unwrap();
        assert_eq!(fake.sent().last().unwrap().subject, subject.trim());
    }
}

#[tokio::test]
async fn a_reply_joins_the_conversation_and_a_hostile_letter_adds_no_headers() {
    let fake = Fake::start().await;
    let account = fake.account().await;
    let heading = Heading { id: "1".into(), from: "a@example.com".into(), subject: "Hi".into(), at: 0 };
    let mut letter = Letter {
        heading,
        thread: "thread-7".into(),
        to: EMAIL.into(),
        reply_to: "a@example.com".into(),
        message_id: "<three@x>".into(),
        references: "<one@x>\r\n\t<two@x>".into(),
        text: String::new(),
    };
    let to = ["a@example.com".to_owned()];
    account.send(&Draft::new(&to, "Re: Hi", "Yes", Some(&letter)).unwrap()).await.unwrap();
    let sent = fake.sent().remove(0);
    assert_eq!(sent.thread.as_deref(), Some("thread-7"));
    assert_eq!(sent.headers["In-Reply-To"], "<three@x>");
    assert_eq!(sent.headers["References"], "<one@x> <two@x> <three@x>");

    letter.message_id = "<a@x\r\nBcc: evil@example.com>".into();
    letter.references = format!("junk\r\nBcc: evil@example.com\r\n\r\nBody <ok@x> <b c@x> <é@x> <{}@x>", "a".repeat(2000));
    account.send(&Draft::new(&to, "Re: Hi", "Yes", Some(&letter)).unwrap()).await.unwrap();
    let sent = fake.sent().remove(1);
    assert_eq!(sent.to, to);
    assert_eq!(sent.body, "Yes");
    assert_eq!(sent.headers["References"], "<ok@x>");
    assert!(!sent.raw.contains("evil") && !sent.headers.contains_key("In-Reply-To"));
}

#[test]
fn a_draft_only_takes_what_the_user_can_see_and_mail_can_carry() {
    let long = "a".repeat(65) + "@example.com";
    for to in [
        "",
        "ann",
        "ann@",
        "@example.com",
        "ann@localhost",
        "ann@example",
        "ann@-a.com",
        "ann@a..com",
        "ann@a.com.",
        "ann@1.2.3.4",
        "Ann <ann@example.com>",
        "<ann@example.com>",
        "ann@example.com, bob@example.com",
        "ann@example.com\r\nBcc: bob@example.com",
        "a nn@example.com",
        "ann@b@example.com",
        "änn@example.com",
        "ann@exämple.com",
        ".ann@example.com",
        "a..n@example.com",
        "\"ann\"@example.com",
        "ann@[127.0.0.1]",
        "=?utf-8?q?bob=40example.net=3E=2C=3C?=ann@example.com",
        &long,
    ] {
        assert!(draft(to, "Hi", "Hi").is_err(), "{to}");
    }
    let people = |count| (0..count).map(|it| format!("p{it}@example.com")).collect::<Vec<_>>();
    assert!(Draft::new(&people(10), "", "Hi", None).is_ok());
    assert!(Draft::new(&people(11), "", "Hi", None).is_err());
    assert!(Draft::new(&[], "", "Hi", None).is_err());

    let to = "ann@example.com";
    for subject in ["a\nb", "a\rBcc: x@example.com", "a\tb", "a\0b", &"ü".repeat(251)] {
        assert!(draft(to, subject, "Hi").is_err(), "{subject:?}");
    }
    for body in ["", " \n\t", &"é".repeat(51_201)] {
        assert!(draft(to, "Hi", body).is_err());
    }
    for hidden in [
        "\u{202e}",
        "\u{2066}",
        "\u{200f}",
        "\u{61c}",
        "\u{200b}",
        "\u{200c}",
        "\u{200d}",
        "\u{2060}",
        "\u{feff}",
        "\u{ad}",
        "\u{e0041}",
        "\u{e0101}",
        "\u{fe0f}",
        "\u{fe01}",
        "\u{2028}",
        "\u{34f}",
        "\u{3164}",
        "\u{7}",
        "\u{85}",
    ] {
        let text = format!("a{hidden}b");
        assert!(draft(to, &text, "Hi").is_err(), "{hidden:?} in a subject");
        assert!(draft(to, "Hi", &text).is_err(), "{hidden:?} in a body");
    }
    assert!(draft(to, "Hi", "😀\u{200d}a").is_err());
    assert!(draft(to, "Hi", "😀\u{fe0f}\u{fe0f}").is_err());
    assert!(draft(to, "家族 👨‍👩‍👧 ✈️", "שלום, مرحبا\n\tتم\u{a0}👍🏽").is_ok());
}

#[tokio::test]
async fn a_letter_goes_out_at_most_once_whatever_google_answers() {
    let fake = Fake::start().await;
    let account = fake.account().await;
    let draft = draft("ann@example.com", "Hi", "Hi").unwrap();
    for (sending, outcome) in [
        (Sending::Accept, Ok(())),
        (Sending::Refuse, Err(Trouble::Refused)),
        (Sending::Break, Err(Trouble::NoAnswer)),
        (Sending::Drop, Err(Trouble::NoAnswer)),
    ] {
        fake.sending(sending);
        let before = fake.sent().len();
        assert_eq!(account.send(&draft).await, outcome);
        assert_eq!(fake.sent().len(), before + 1);
    }
    fake.sending(Sending::Accept);
    fake.expire();
    let before = fake.sent().len();
    account.send(&draft).await.unwrap();
    assert_eq!(fake.sent().len(), before + 1);

    // Offline it surely stayed here, whichever of the two requests fails.
    let nowhere = Url::parse("http://127.0.0.1:1/").unwrap();
    let no_token = Google { token: nowhere.clone(), ..fake.google() };
    let no_mail = Google { mail: nowhere, ..fake.google() };
    for google in [no_token, no_mail] {
        let offline = Account::restore(Uuid::new_v4(), google, &account.saved()).unwrap();
        assert_eq!(offline.send(&draft).await, Err(Trouble::Unreachable));
    }
    assert_eq!(fake.sent().len(), before + 1);
}

#[tokio::test]
async fn nothing_private_shows_in_a_log() {
    let fake = Fake::start().await;
    let client = Client::read(&fake.client()).unwrap();
    let sign_in = begin(&fake).await;
    let account = fake.account().await;
    let mail = Mail { from: "ann@example.com".into(), subject: "private".into(), body: "private".into(), ..Default::default() };
    fake.add(mail);
    let letter = account.search("", 1).await.unwrap().remove(0);
    let draft = Draft::new(&["ann@example.com".into()], "private", "private", Some(&letter)).unwrap();
    let log = format!("{client:?} {sign_in:?} {account:?} {letter:?} {:?} {draft:?}", letter.heading);
    for secret in ["fake", "example", "private", "state"] {
        assert!(!log.contains(secret), "{log}");
    }
}
