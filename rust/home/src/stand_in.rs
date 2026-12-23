//! Where a debug build finds the services on the web and keeps their secrets while it's being verified, so a test copy of
//! the app never reaches a real account or a secret of the installed one. Set `GUCCIBOT_STAND_IN` to the address of
//! `.agents/skills/verify-guccibot/scripts/stand-in.mjs`. A release has none of this.

#[cfg(debug_assertions)]
fn origin() -> Option<url::Url> {
    let origin = std::env::var("GUCCIBOT_STAND_IN").ok()?;
    let origin = url::Url::parse(&origin).ok().filter(|it| it.scheme() == "http" && it.host_str() == Some("127.0.0.1"));
    // Without it, a test would go on with the real accounts and secrets.
    Some(origin.expect("GUCCIBOT_STAND_IN is an address such as http://127.0.0.1:4000"))
}

#[cfg(not(debug_assertions))]
fn origin() -> Option<url::Url> {
    None
}

pub fn is_on() -> bool {
    origin().is_some()
}

/// Whether this copy leaves the microphone and the network alone, so the system asks its user nothing. Set
/// `GUCCIBOT_STAND_IN_ALONE` for that.
pub fn is_alone() -> bool {
    is_on() && std::env::var_os("GUCCIBOT_STAND_IN_ALONE").is_some()
}

/// The address of a service, with no slash at the end: `real`, or the stand-in's page called `name`.
pub fn address(name: &str, real: &str) -> String {
    origin().map_or_else(|| real.into(), |origin| format!("{origin}{name}"))
}

/// The service that a secret of the app's own is kept under, such as `dev.guccibot.app.gmail`. Two copies that are verified
/// beside each other have names of their own with `GUCCIBOT_STAND_IN_NAME`.
pub fn secret(kind: &str) -> String {
    // A test never finds a real one.
    let owner = if cfg!(test) { Some("dev.guccibot.test".into()) } else { identifier() };
    format!("{}.{kind}", owner.as_deref().unwrap_or("dev.guccibot.app"))
}

/// What a copy that's being verified is called to the system. None for the user's own app.
pub fn identifier() -> Option<String> {
    is_on().then(|| match std::env::var("GUCCIBOT_STAND_IN_NAME") {
        Ok(name) => format!("dev.guccibot.verify.{name}"),
        Err(_) => "dev.guccibot.verify".into(),
    })
}

/// What this computer is called to others, so the real name isn't in the pictures of a verification.
pub fn computer() -> Option<String> {
    origin().and_then(|_| std::env::var("GUCCIBOT_STAND_IN_COMPUTER").ok())
}

/// What the user picks in a file dialog, which only the system can click through: this file, or the first one in this
/// folder, so what's picked can change while the app runs.
pub fn file() -> Option<std::path::PathBuf> {
    let mut file = std::path::PathBuf::from(origin().and_then(|_| std::env::var_os("GUCCIBOT_STAND_IN_FILE"))?);
    while file.is_dir() {
        file = std::fs::read_dir(&file).ok()?.next()?.ok()?.path();
    }
    Some(file)
}

/// Opens a page in the user's browser, or has the stand-in visit it.
pub fn open(page: &str) -> Result<(), &'static str> {
    const FAILED: &str = "I couldn't open your browser.";
    let Some(mut visit) = origin() else { return open::that_detached(page).map_err(|_| FAILED) };
    visit.set_path("browser");
    visit.query_pairs_mut().append_pair("page", page);
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async { _ = reqwest::get(visit).await })
    });
    Ok(())
}
