//! Finds a newer T3Bot on GitHub and downloads it in the background, so updating only has to swap it in and restart.

use std::{mem, sync::Mutex, time::Duration};

use reqwest::{
    Client,
    header::{ETAG, LOCATION, RETRY_AFTER},
    redirect,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

/// How often to look while T3Bot is open, so a new release shows up within minutes rather than at the next launch.
const TIMING: Timing =
    Timing { every: Duration::from_secs(10 * 60), offline: Duration::from_secs(60), most: Duration::from_secs(4 * 60 * 60) };

#[derive(Clone, Copy)]
struct Timing {
    /// Between looks that worked.
    every: Duration,
    /// Between asking the computer whether it's back online, which costs no network.
    offline: Duration,
    /// The longest that failures in a row, or the feed asking to wait, put off the next look.
    most: Duration,
}

enum Stage {
    Looking,
    Ready { update: Box<Update>, bytes: Vec<u8> },
    Installing { version: String },
}

/// What the page sees, also as the "update" event: nothing, or this.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    version: String,
    is_installing: bool,
}

pub struct Updates(Mutex<Stage>);

impl Updates {
    fn shown(&self) -> Option<Shown> {
        match &*self.0.lock().unwrap() {
            Stage::Looking => None,
            Stage::Ready { update, .. } => Some(Shown { version: update.version.clone(), is_installing: false }),
            Stage::Installing { version } => Some(Shown { version: version.clone(), is_installing: true }),
        }
    }

    fn set(&self, app: &AppHandle, stage: Stage) {
        *self.0.lock().unwrap() = stage;
        _ = app.emit("update", self.shown());
    }

    /// Whether this version is worth downloading: it isn't the one already waiting, and nothing is being installed.
    fn wants(&self, version: &str) -> bool {
        match &*self.0.lock().unwrap() {
            Stage::Looking => true,
            Stage::Ready { update, .. } => update.version != version,
            Stage::Installing { .. } => false,
        }
    }
}

/// Keeps looking for a newer release while the app is open. Builds for development never look, and neither do ones
/// with the direct route, which the public releases would take away.
pub fn start(app: &AppHandle) {
    app.manage(Updates(Mutex::new(Stage::Looking)));
    if cfg!(any(debug_assertions, feature = "direct")) {
        return;
    }
    let config = app.config().plugins.0.get("updater");
    let Some(url) = config.and_then(|it| it["endpoints"][0].as_str()) else {
        return eprintln!("T3Bot has nowhere to look for updates");
    };
    let (feed, app) = (Feed::new(url), app.clone());
    tauri::async_runtime::spawn(watch(feed, TIMING, is_online, move || download(app.clone())));
}

/// Downloads the newest release, unless the app is already that one or has it waiting.
async fn download(app: AppHandle) -> Result<(), String> {
    let updates = app.state::<Updates>();
    let found = async {
        let Some(update) = app.updater()?.check().await? else { return Ok(None) };
        if !updates.wants(&update.version) {
            return Ok(None);
        }
        let bytes = update.download(|_, _| {}, || {}).await?;
        Ok::<_, tauri_plugin_updater::Error>(Some((update, bytes)))
    };
    if let Some((update, bytes)) = found.await.map_err(|error| error.to_string())?
        && updates.wants(&update.version)
    {
        updates.set(&app, Stage::Ready { update: update.into(), bytes });
    }
    Ok(())
}

/// Where the updater reads which release is the latest.
struct Feed {
    client: Client,
    url: String,
}

/// A look that didn't work, and how long the feed asked to be left alone, if it did.
struct Failed {
    why: String,
    retry_after: Option<Duration>,
}

impl Feed {
    fn new(url: &str) -> Self {
        let client = Client::builder().redirect(redirect::Policy::none()).timeout(Duration::from_secs(30)).build();
        Self { client: client.expect("an HTTP client"), url: url.into() }
    }

    /// Which release is the latest, without downloading it. GitHub answers the "latest" link with a redirect to that
    /// release's own file, so where it points changes only with a new release. A feed that answers straight away is
    /// told apart by its ETag. None when the feed gives no way to tell.
    async fn latest(&self) -> Result<Option<String>, Failed> {
        let sent = self.client.get(&self.url).send().await;
        let response = sent.map_err(|error| Failed { why: error.to_string(), retry_after: None })?;
        let header = |name| response.headers().get(name).and_then(|it| it.to_str().ok()).map(String::from);
        let status = response.status();
        if status.is_redirection() {
            return Ok(header(LOCATION));
        }
        if status.is_success() {
            return Ok(header(ETAG));
        }
        let retry_after = header(RETRY_AFTER).and_then(|it| it.parse().ok()).map(Duration::from_secs);
        Err(Failed { why: format!("the feed answered {status}"), retry_after })
    }
}

/// Looks at the feed whenever the computer is online, and has `download` fetch each release it hasn't fetched
/// before. One look at a time, `every` apart. A failure doubles the wait each time in a row, and the feed can ask for
/// longer, both up to `most`. While offline it waits without looking, and looks once it's back.
async fn watch<F: Future<Output = Result<(), String>>>(
    feed: Feed, timing: Timing, is_online: impl Fn() -> bool, mut download: impl FnMut() -> F,
) {
    let (mut downloaded, mut failures) = (None, 0u32);
    loop {
        while !is_online() {
            tokio::time::sleep(timing.offline).await;
        }
        let looked = match feed.latest().await {
            Ok(latest) if latest.is_some() && latest == downloaded => Ok(()),
            Ok(latest) => download().await.map(|()| downloaded = latest).map_err(|why| Failed { why, retry_after: None }),
            Err(failed) => Err(failed),
        };
        let wait = match looked {
            Ok(()) => {
                failures = 0;
                timing.every
            }
            Err(Failed { why, retry_after }) => {
                eprintln!("T3Bot couldn't look for an update: {why}");
                failures += 1;
                let backoff = timing.every.saturating_mul(1 << (failures - 1).min(16));
                backoff.max(retry_after.unwrap_or_default()).min(timing.most)
            }
        };
        tokio::time::sleep(wait).await;
    }
}

/// Whether the computer is on a network that may reach the internet. When it can't tell, that counts as online.
#[cfg(windows)]
fn is_online() -> bool {
    use windows_sys::Win32::{
        NetworkManagement::IpHelper::GetNetworkConnectivityHint,
        Networking::WinSock::{
            NL_NETWORK_CONNECTIVITY_HINT, NetworkConnectivityLevelHintLocalAccess, NetworkConnectivityLevelHintNone,
        },
    };
    let mut hint: NL_NETWORK_CONNECTIVITY_HINT = unsafe { mem::zeroed() };
    let offline = [NetworkConnectivityLevelHintNone, NetworkConnectivityLevelHintLocalAccess];
    let known = unsafe { GetNetworkConnectivityHint(&mut hint) } == 0;
    !known || !offline.contains(&hint.ConnectivityLevel)
}

/// Whether the computer is on a network that may reach the internet. When it can't tell, that counts as online.
#[cfg(target_os = "macos")]
fn is_online() -> bool {
    use system_configuration::network_reachability::{ReachabilityFlags, SCNetworkReachability};
    let internet = SCNetworkReachability::from(std::net::SocketAddr::from(([0, 0, 0, 0], 0)));
    !matches!(internet.reachability(), Ok(flags) if !flags.contains(ReachabilityFlags::REACHABLE))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn is_online() -> bool {
    true
}

#[tauri::command]
pub fn update_state(app: AppHandle) -> Option<Shown> {
    app.try_state::<Updates>()?.shown()
}

/// Puts the downloaded update in place and restarts. On Windows the installer restarts the app instead.
#[tauri::command]
pub async fn install_update(app: AppHandle) {
    let updates = app.state::<Updates>();
    let (update, bytes) = {
        let mut stage = updates.0.lock().unwrap();
        match mem::replace(&mut *stage, Stage::Looking) {
            Stage::Ready { update, bytes } => {
                *stage = Stage::Installing { version: update.version.clone() };
                (update, bytes)
            }
            other => {
                *stage = other;
                return;
            }
        }
    };
    _ = app.emit("update", updates.shown());
    if let Err(error) = update.install(&bytes) {
        eprintln!("T3Bot couldn't update: {error}");
        return updates.set(&app, Stage::Ready { update, bytes });
    }
    app.restart()
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering::SeqCst},
    };

    use axum::{
        Router,
        extract::State,
        http::{HeaderMap, StatusCode, header},
        response::{IntoResponse, Response},
        routing::get,
    };
    use tokio::{net::TcpListener, task::JoinHandle, time::Instant};

    use super::*;

    const FAST: Timing =
        Timing { every: Duration::from_millis(40), offline: Duration::from_millis(40), most: Duration::from_secs(5) };

    /// A made-up GitHub: its "latest" link redirects to the newest release's file, unless it's told to refuse.
    #[derive(Default)]
    struct Releases {
        latest: Mutex<String>,
        refusal: Mutex<Option<Response>>,
        looks: Mutex<Vec<Instant>>,
    }

    impl Releases {
        fn publish(&self, version: &str) {
            *self.latest.lock().unwrap() = version.into();
        }

        fn looks(&self) -> Vec<Instant> {
            self.looks.lock().unwrap().clone()
        }
    }

    async fn latest(State(releases): State<Arc<Releases>>) -> Response {
        releases.looks.lock().unwrap().push(Instant::now());
        if let Some(refusal) = releases.refusal.lock().unwrap().take() {
            return refusal;
        }
        let to = format!("/CameeronS/t3bot/releases/download/v{}/latest.json", releases.latest.lock().unwrap());
        (StatusCode::FOUND, [(header::LOCATION, to)]).into_response()
    }

    struct Running {
        releases: Arc<Releases>,
        /// The latest release each time the app downloaded, as the updater would have found it.
        downloads: Arc<Mutex<Vec<String>>>,
        online: Arc<AtomicBool>,
        watching: JoinHandle<()>,
    }

    impl Drop for Running {
        fn drop(&mut self) {
            self.watching.abort();
        }
    }

    /// The app, open with `version` the latest release. `fails` downloads go wrong first.
    async fn open(version: &str, fails: usize) -> Running {
        let releases = Arc::new(Releases::default());
        releases.publish(version);
        let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/CameeronS/t3bot/releases/latest/download/latest.json", socket.local_addr().unwrap());
        let feed = Router::new().route("/CameeronS/t3bot/releases/latest/download/latest.json", get(latest));
        let feed = feed.with_state(releases.clone());
        tokio::spawn(async move { axum::serve(socket, feed).await.unwrap() });

        let (downloads, online) = (Arc::new(Mutex::new(vec![])), Arc::new(AtomicBool::new(true)));
        let (seen, is_online, fails) = (releases.clone(), online.clone(), Arc::new(Mutex::new(fails)));
        let download = {
            let downloads = downloads.clone();
            move || {
                let (latest, downloads, fails) = (seen.latest.lock().unwrap().clone(), downloads.clone(), fails.clone());
                async move {
                    let mut fails = fails.lock().unwrap();
                    if *fails > 0 {
                        *fails -= 1;
                        return Err("latest.json isn't there yet".into());
                    }
                    downloads.lock().unwrap().push(latest);
                    Ok(())
                }
            }
        };
        let watching = tokio::spawn(watch(Feed::new(&url), FAST, move || is_online.load(SeqCst), download));
        Running { releases, downloads, online, watching }
    }

    impl Running {
        fn downloads(&self) -> Vec<String> {
            self.downloads.lock().unwrap().clone()
        }

        async fn until(&self, what: &str, done: impl Fn(&Self) -> bool) {
            let start = Instant::now();
            while !done(self) {
                assert!(start.elapsed() < Duration::from_secs(5), "{what} didn't happen in time");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    }

    #[tokio::test]
    async fn a_release_published_while_open_is_downloaded_without_a_restart() {
        let app = open("0.5.2", 0).await;
        app.until("the first look", |app| app.downloads() == ["0.5.2"]).await;

        app.releases.publish("0.5.3");
        app.until("finding 0.5.3", |app| app.downloads() == ["0.5.2", "0.5.3"]).await;

        // Looking again finds the same release, which it doesn't fetch twice.
        let looked = app.releases.looks().len();
        app.until("a few more looks", |app| app.releases.looks().len() >= looked + 3).await;
        assert_eq!(app.downloads(), ["0.5.2", "0.5.3"]);
    }

    #[tokio::test]
    async fn looks_one_at_a_time_and_not_more_often_than_it_should() {
        let app = open("0.5.2", 0).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        let looks = app.releases.looks();
        assert!(looks.len() <= 400 / 40 + 1, "{} looks in 400 ms", looks.len());
        assert!(looks.windows(2).all(|it| it[1] - it[0] >= FAST.every), "{looks:?}");
    }

    #[tokio::test]
    async fn a_download_that_fails_is_tried_again() {
        let app = open("0.5.3", 2).await;
        app.until("the download working on the third try", |app| app.downloads() == ["0.5.3"]).await;
    }

    #[tokio::test]
    async fn failing_looks_wait_longer_each_time() {
        let app = open("0.5.2", 0).await;
        app.until("the first look", |app| !app.downloads().is_empty()).await;
        let broken = || StatusCode::INTERNAL_SERVER_ERROR.into_response();
        for _ in 0..3 {
            let looked = app.releases.looks().len();
            *app.releases.refusal.lock().unwrap() = Some(broken());
            app.until("another look", |app| app.releases.looks().len() > looked).await;
        }
        app.until("one more look", |app| app.releases.looks().len() >= 5).await;
        let looks = app.releases.looks();
        let gaps: Vec<_> = looks.windows(2).map(|it| it[1] - it[0]).collect();
        // After the first, second and third failure in a row: one, two, then four times as long.
        for (gap, times) in gaps[1..4].iter().zip([1, 2, 4]) {
            assert!(*gap >= FAST.every * times, "{gaps:?}");
        }
    }

    #[tokio::test]
    async fn waits_as_long_as_github_asks() {
        let app = open("0.5.2", 0).await;
        app.until("the first look", |app| !app.downloads().is_empty()).await;
        let mut busy = HeaderMap::new();
        busy.insert(header::RETRY_AFTER, "1".parse().unwrap());
        *app.releases.refusal.lock().unwrap() = Some((StatusCode::TOO_MANY_REQUESTS, busy).into_response());

        app.until("the refused look", |app| app.releases.refusal.lock().unwrap().is_none()).await;
        let refused = *app.releases.looks().last().unwrap();
        app.until("a look after the wait", |app| app.releases.looks().last() != Some(&refused)).await;
        assert!(*app.releases.looks().last().unwrap() - refused >= Duration::from_secs(1));
    }

    #[tokio::test]
    async fn looks_only_while_online() {
        let app = open("0.5.2", 0).await;
        app.until("the first look", |app| !app.downloads().is_empty()).await;
        app.online.store(false, SeqCst);
        tokio::time::sleep(FAST.every * 2).await;
        let looked = app.releases.looks().len();

        app.releases.publish("0.5.3");
        tokio::time::sleep(FAST.every * 5).await;
        assert_eq!(app.releases.looks().len(), looked, "looked while offline");

        app.online.store(true, SeqCst);
        app.until("finding 0.5.3 once back online", |app| app.downloads() == ["0.5.2", "0.5.3"]).await;
    }
}
