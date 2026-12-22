//! Finds a newer GucciBot on GitHub and downloads it in the background, so updating only has to swap it in and restart.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use reqwest::{
    Client,
    header::{ETAG, LOCATION, RETRY_AFTER},
    redirect,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};
use tokio::sync::Notify;

use crate::journal;

const TIMING: Timing =
    Timing { every: Duration::from_secs(60), offline: Duration::from_secs(5), most: Duration::from_secs(5 * 60) };

#[derive(Clone, Copy)]
struct Timing {
    /// Between looks that worked.
    every: Duration,
    /// Between asking the computer whether it's back online. Also spaces out checks on repeated focus changes.
    offline: Duration,
    /// The longest that failures in a row put off the next look. The feed can ask for longer.
    most: Duration,
}

const UPDATING: &str = "to start the update the user installed";

#[derive(Clone, Serialize)]
#[serde(tag = "stage", rename_all = "camelCase")]
pub enum Stage {
    /// A build for development, which never looks for updates.
    Development,
    Idle,
    Checking,
    Current,
    Downloading {
        version: String,
        percent: Option<u64>,
    },
    Failed {
        download: bool,
        error: String,
    },
    Ready {
        version: String,
        #[serde(skip)]
        package: Arc<(Update, Vec<u8>)>,
        error: Option<String>,
    },
    Installing {
        version: String,
    },
}

struct Updates {
    stage: Mutex<Stage>,
    recheck: Arc<Notify>,
}

impl Updates {
    fn change(&self, app: &AppHandle, next: impl FnOnce(&Stage) -> Option<Stage>) -> bool {
        let mut stage = self.stage.lock().unwrap();
        let Some(new) = next(&stage) else { return false };
        *stage = new;
        _ = app.emit("update", &*stage);
        true
    }

    fn checked(&self, app: &AppHandle, error: Option<String>) {
        self.change(app, |stage| match (stage, error) {
            (Stage::Ready { .. } | Stage::Installing { .. }, _) => None,
            (_, Some(error)) => Some(Stage::Failed { download: matches!(stage, Stage::Downloading { .. }), error }),
            (Stage::Checking | Stage::Failed { .. }, None) => Some(Stage::Current),
            _ => None,
        });
    }
}

pub fn recheck(app: &AppHandle) {
    if let Some(updates) = app.try_state::<Updates>() {
        updates.recheck.notify_one();
    }
}

#[tauri::command]
pub fn check_update(app: AppHandle) {
    let Some(updates) = app.try_state::<Updates>() else { return };
    if updates.change(&app, |stage| match stage {
        Stage::Idle | Stage::Current | Stage::Failed { .. } => Some(Stage::Checking),
        _ => None,
    }) {
        updates.recheck.notify_one();
    }
}

/// Keeps looking for a newer release while the app is open. Builds for development never look.
pub fn start(app: &AppHandle) {
    if cfg!(debug_assertions) {
        return;
    }
    let config = app.config().plugins.0.get("updater");
    let Some(url) = config.and_then(|it| it["endpoints"][0].as_str()) else {
        return log::warn!("GucciBot has nowhere to look for updates");
    };
    let recheck = Arc::new(Notify::new());
    app.manage(Updates { stage: Mutex::new(Stage::Idle), recheck: recheck.clone() });
    let (feed, app) = (Feed::new(url), app.clone());
    tauri::async_runtime::spawn(async move {
        watch(feed, TIMING, recheck, is_online, |url| download(&app, url), |error| app.state::<Updates>().checked(&app, error))
            .await
    });
}

async fn download(app: &AppHandle, manifest: Option<tauri::Url>) -> Result<(), String> {
    let updates = app.state::<Updates>();
    let timeouts =
        |client: reqwest::ClientBuilder| client.connect_timeout(Duration::from_secs(10)).read_timeout(Duration::from_secs(30));
    let closing = app.clone();
    // Only Windows needs this: its installer ends the app without any of the usual events.
    let end = move || {
        journal::closing(UPDATING);
        journal::end();
        closing.cleanup_before_exit();
    };
    let check = async {
        let mut updater = app.updater_builder().configure_client(timeouts).on_before_exit(end);
        if let Some(url) = manifest {
            updater = updater.endpoints(vec![url])?;
        }
        updater.build()?.check().await
    };
    let Some(update) = check.await.map_err(|error| error.to_string())? else { return Ok(()) };
    let version = update.version.clone();
    let progress = |percent| Stage::Downloading { version: version.clone(), percent };
    if !updates.change(app, |stage| match stage {
        Stage::Installing { .. } => None,
        Stage::Ready { version: ready, .. } if ready == &version => None,
        _ => Some(progress(None)),
    }) {
        return Ok(());
    }
    let (mut received, mut last) = (0u64, None);
    let chunk = |size, total: Option<u64>| {
        received += size as u64;
        let percent = (received * 100).checked_div(total.unwrap_or_default());
        if percent != last {
            last = percent;
            updates.change(app, |_| Some(progress(percent)));
        }
    };
    let bytes = update.download(chunk, || {}).await.map_err(|error| error.to_string())?;
    log::info!("GucciBot {version} is downloaded and ready to install");
    updates.change(app, |_| Some(Stage::Ready { version, package: Arc::new((update, bytes)), error: None }));
    Ok(())
}

/// Where the updater reads which release is the latest.
struct Feed {
    client: Client,
    url: String,
}

struct Release {
    key: Option<String>,
    /// Fetch the exact version the feed pointed at, even if another release appears in the meantime.
    manifest: Option<url::Url>,
}

/// A look that didn't work.
enum Missed {
    /// The feed couldn't be reached. Trying again costs GitHub nothing, so this doesn't put the next look off.
    Unreachable(String),
    /// The feed or the download went wrong, and how long the feed asked to be left alone, if it did.
    Failed { why: String, retry_after: Option<Duration> },
}

impl Feed {
    fn new(url: &str) -> Self {
        let client = Client::builder().redirect(redirect::Policy::none()).timeout(Duration::from_secs(30)).build();
        Self { client: client.expect("an HTTP client"), url: url.into() }
    }

    /// Which release is the latest, without downloading it. GitHub answers the "latest" link with a redirect to that
    /// release's own file, so where it points changes only with a new release. A feed that answers straight away is
    /// told apart by its ETag. None when the feed gives no way to tell.
    async fn latest(&self) -> Result<Release, Missed> {
        let sent = self.client.get(&self.url).send().await;
        let response = sent.map_err(|error| Missed::Unreachable(error.to_string()))?;
        let header = |name| response.headers().get(name).and_then(|it| it.to_str().ok()).map(String::from);
        let status = response.status();
        if status.is_redirection() {
            let key = header(LOCATION);
            let manifest = key.as_ref().and_then(|it| response.url().join(it).ok());
            return Ok(Release { key, manifest });
        }
        if status.is_success() {
            return Ok(Release { key: header(ETAG), manifest: None });
        }
        let retry_after = header(RETRY_AFTER).and_then(|it| {
            if let Ok(seconds) = it.parse() {
                return Some(Duration::from_secs(seconds));
            }
            let date = std::time::SystemTime::try_from(jiff::fmt::rfc2822::parse(&it).ok()?).ok()?;
            date.duration_since(std::time::SystemTime::now()).ok()
        });
        Err(Missed::Failed { why: format!("the feed answered {status}"), retry_after })
    }
}

impl Timing {
    /// Focus, Retry and waking from sleep can shorten the wait, except for time the feed asked for.
    async fn wait(self, mut delay: Duration, retry_after: Duration, recheck: &Notify) {
        let clock = std::time::SystemTime::now();
        let started = tokio::time::Instant::now();
        let mut elapsed = Duration::ZERO;
        while elapsed < delay.max(retry_after) {
            // Some computers pause timers while asleep. A long gap between ticks means we may have just woken.
            let step = (delay.max(retry_after) - elapsed).min(self.offline);
            let requested = tokio::time::timeout(step, recheck.notified()).await.is_ok();
            let now = started.elapsed().max(clock.elapsed().unwrap_or_default());
            if requested || now.saturating_sub(elapsed) > self.offline * 2 {
                delay = delay.min(self.offline);
            }
            elapsed = now;
        }
    }
}

async fn watch<F: Future<Output = Result<(), String>>>(
    feed: Feed, timing: Timing, recheck: Arc<Notify>, is_online: impl Fn() -> bool,
    mut download: impl FnMut(Option<url::Url>) -> F, outcome: impl Fn(Option<String>),
) {
    let (mut downloaded, mut failures) = (None, 0u32);
    loop {
        let mut report = true;
        while !is_online() {
            if report {
                outcome(Some("You're offline. Updates will resume when you reconnect.".into()));
            }
            report = tokio::time::timeout(timing.offline, recheck.notified()).await.is_ok();
        }
        let looked = match feed.latest().await {
            Ok(latest) if latest.key.is_some() && latest.key == downloaded => Ok(()),
            Ok(latest) => download(latest.manifest)
                .await
                .map(|()| downloaded = latest.key)
                .map_err(|why| Missed::Failed { why, retry_after: None }),
            Err(missed) => Err(missed),
        };
        let (delay, retry_after) = match looked {
            Ok(()) => {
                outcome(None);
                failures = 0;
                (timing.every, Duration::ZERO)
            }
            Err(Missed::Unreachable(why)) => {
                log::warn!("GucciBot couldn't reach GitHub to look for an update: {why}");
                outcome(Some(why));
                (timing.offline, Duration::ZERO)
            }
            Err(Missed::Failed { why, retry_after }) => {
                log::warn!("GucciBot couldn't look for an update: {why}");
                outcome(Some(why));
                failures += 1;
                let backoff = timing.every.saturating_mul(1 << (failures - 1).min(16));
                (backoff.min(timing.most), retry_after.unwrap_or_default())
            }
        };
        timing.wait(delay, retry_after, &recheck).await;
    }
}

/// Whether the computer is on a network. Only a plain no counts as offline: Windows also says a network has no
/// internet when it merely can't reach Microsoft's test page, as behind some company firewalls.
#[cfg(windows)]
fn is_online() -> bool {
    use std::{mem, sync::OnceLock};

    use windows_sys::{
        Win32::{
            Networking::WinSock::{NL_NETWORK_CONNECTIVITY_HINT, NetworkConnectivityLevelHintNone},
            System::LibraryLoader::{GetProcAddress, LoadLibraryW},
        },
        s, w,
    };
    type Hint = unsafe extern "system" fn(*mut NL_NETWORK_CONNECTIVITY_HINT) -> u32;
    // Looked up rather than linked, as Windows 10 before version 2004 doesn't have it and wouldn't start the app.
    static HINT: OnceLock<Option<Hint>> = OnceLock::new();
    let hint = HINT.get_or_init(|| unsafe {
        let library = LoadLibraryW(w!("iphlpapi.dll"));
        let found = if library.is_null() { None } else { GetProcAddress(library, s!("GetNetworkConnectivityHint")) };
        found.map(|it| mem::transmute::<unsafe extern "system" fn() -> isize, Hint>(it))
    });
    let Some(hint) = hint else { return true };
    let mut connectivity: NL_NETWORK_CONNECTIVITY_HINT = unsafe { mem::zeroed() };
    let known = unsafe { hint(&mut connectivity) } == 0;
    !known || connectivity.ConnectivityLevel != NetworkConnectivityLevelHintNone
}

/// Whether the computer is on a network. When it can't tell, that counts as online.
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
pub fn update_state(app: AppHandle) -> Option<Stage> {
    if cfg!(debug_assertions) {
        return Some(Stage::Development);
    }
    Some(app.try_state::<Updates>()?.stage.lock().unwrap().clone())
}

/// On Windows the installer restarts the app instead.
#[tauri::command]
pub async fn install_update(app: AppHandle) {
    let Some(updates) = app.try_state::<Updates>() else { return };
    let (version, package) = {
        let mut stage = updates.stage.lock().unwrap();
        let Stage::Ready { version, package, .. } = &*stage else { return };
        let ready = (version.clone(), package.clone());
        *stage = Stage::Installing { version: version.clone() };
        _ = app.emit("update", &*stage);
        ready
    };
    log::info!("Installing GucciBot {version}");
    let (update, bytes) = &*package;
    if let Err(error) = update.install(bytes) {
        log::warn!("GucciBot couldn't update: {error}");
        updates.change(&app, |_| Some(Stage::Ready { version, package, error: Some(error.to_string()) }));
        return;
    }
    journal::closing(UPDATING);
    app.request_restart()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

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
        Timing { every: Duration::from_millis(40), offline: Duration::from_millis(40), most: Duration::from_millis(200) };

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
        let to = format!("/releases/download/v{}/latest.json", releases.latest.lock().unwrap());
        (StatusCode::FOUND, [(header::LOCATION, to)]).into_response()
    }

    struct Running {
        releases: Arc<Releases>,
        /// The latest release each time the app downloaded, as the updater would have found it.
        downloads: Arc<Mutex<Vec<String>>>,
        recheck: Arc<Notify>,
        error: Arc<Mutex<Option<String>>>,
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
        open_with(version, fails, FAST).await
    }

    async fn open_with(version: &str, fails: usize, timing: Timing) -> Running {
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
            move |manifest: Option<url::Url>| {
                let (latest, downloads, fails) = (seen.latest.lock().unwrap().clone(), downloads.clone(), fails.clone());
                async move {
                    assert_eq!(manifest.unwrap().path(), format!("/releases/download/v{latest}/latest.json"));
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
        let recheck = Arc::new(Notify::new());
        let error = Arc::new(Mutex::new(None));
        let shown = error.clone();
        let watching = tokio::spawn(watch(
            Feed::new(&url),
            timing,
            recheck.clone(),
            move || is_online.load(SeqCst),
            download,
            move |why| *shown.lock().unwrap() = why,
        ));
        Running { releases, downloads, online, recheck, error, watching }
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
        app.until("a reported failure", |app| app.error.lock().unwrap().is_some()).await;
        app.until("the download working on the third try", |app| app.downloads() == ["0.5.3"]).await;
        assert!(app.error.lock().unwrap().is_none());
    }

    #[tokio::test]
    async fn returning_to_the_app_checks_early_but_repeated_focus_changes_share_a_check() {
        let app = open_with("0.5.2", 0, Timing { every: Duration::from_secs(60), ..FAST }).await;
        app.until("the first look", |app| !app.downloads().is_empty()).await;
        app.releases.publish("0.5.3");
        for _ in 0..10 {
            app.recheck.notify_one();
        }
        app.until("finding the new release on focus", |app| app.downloads() == ["0.5.2", "0.5.3"]).await;
        tokio::time::sleep(FAST.offline * 3).await;
        let looks = app.releases.looks();
        assert_eq!(looks.len(), 2);
        assert!(looks[1] - looks[0] >= FAST.offline);
    }

    #[tokio::test]
    async fn waking_checks_early_even_without_a_focus_change() {
        let app = open_with("0.5.2", 0, Timing { every: Duration::from_secs(60), ..FAST }).await;
        app.until("the first look", |app| !app.downloads().is_empty()).await;
        app.releases.publish("0.5.3");
        // Stop this test's entire runtime, as if the computer went to sleep between checks.
        std::thread::sleep(FAST.offline * 3);
        app.until("finding the new release on wake", |app| app.downloads() == ["0.5.2", "0.5.3"]).await;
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
    async fn a_feed_that_cant_be_reached_is_tried_again_without_waiting_longer() {
        let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/latest.json", socket.local_addr().unwrap());
        let tries = Arc::new(Mutex::new(vec![]));
        let hangs_up = tries.clone();
        tokio::spawn(async move {
            while let Ok((connection, _)) = socket.accept().await {
                hangs_up.lock().unwrap().push(Instant::now());
                drop(connection);
            }
        });
        let reported = Arc::new(AtomicBool::new(false));
        let seen = reported.clone();
        let watching = tokio::spawn(watch(
            Feed::new(&url),
            FAST,
            Arc::new(Notify::new()),
            || true,
            |_| async { Ok(()) },
            move |why| seen.store(why.is_some(), SeqCst),
        ));
        tokio::time::sleep(FAST.every * 8).await;
        watching.abort();
        assert!(reported.load(SeqCst));
        let tries = tries.lock().unwrap().clone();
        assert!(tries.len() >= 5, "only {} tries", tries.len());
        assert!(tries.windows(2).all(|it| it[1] - it[0] < FAST.every * 2), "{tries:?}");
    }

    #[tokio::test]
    async fn waits_as_long_as_github_asks() {
        let app = open("0.5.2", 0).await;
        app.until("the first look", |app| !app.downloads().is_empty()).await;
        let mut busy = HeaderMap::new();
        busy.insert(header::RETRY_AFTER, "1".parse().unwrap());
        *app.releases.refusal.lock().unwrap() = Some((StatusCode::TOO_MANY_REQUESTS, busy).into_response());

        app.until("the refused look", |app| app.error.lock().unwrap().is_some()).await;
        let refused = *app.releases.looks().last().unwrap();
        app.recheck.notify_one();
        app.until("a look after the wait", |app| app.releases.looks().last() != Some(&refused)).await;
        assert!(*app.releases.looks().last().unwrap() - refused >= Duration::from_secs(1));
        app.until("the error clearing", |app| app.error.lock().unwrap().is_none()).await;
    }

    #[tokio::test]
    async fn looks_only_while_online() {
        let app = open_with("0.5.2", 0, Timing { every: Duration::from_secs(60), ..FAST }).await;
        app.until("the first look", |app| !app.downloads().is_empty()).await;
        app.online.store(false, SeqCst);
        app.recheck.notify_one();
        app.until("the offline message", |app| app.error.lock().unwrap().is_some()).await;
        let looked = app.releases.looks().len();

        app.releases.publish("0.5.3");
        tokio::time::sleep(FAST.every * 5).await;
        assert_eq!(app.releases.looks().len(), looked, "looked while offline");

        app.online.store(true, SeqCst);
        app.until("finding 0.5.3 once back online", |app| app.downloads() == ["0.5.2", "0.5.3"]).await;
        assert!(app.error.lock().unwrap().is_none());
    }
}
