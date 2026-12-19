//! Opens T3Bot when the user logs in, as one of the Mac's Login Items. macOS keeps the choice, and the user can also
//! change it in System Settings, so it's asked for each time and never saved here.

use std::path::Path;

use objc2::{class, msg_send, rc::Retained, runtime::NSObject};
use objc2_foundation::{NSBundle, NSError};

use crate::swift::DOMAIN;

const APPROVE: &str = "macOS is keeping T3Bot from opening at login. Allow it in System Settings > General > Login Items.";
const MOVE: &str = "Move T3Bot to the Applications folder and open it from there, so it can open at login.";
const NOT_AN_APP: &str = "Only the T3Bot app can open at login, not its program on its own.";

/// Whether T3Bot opens at login. Not while the user has it turned off in System Settings.
pub fn enabled() -> bool {
    is_app(&Running::now()) && MainApp::new().state() == State::On
}

/// Makes T3Bot open at login, or no longer. An error is for the user to read.
pub fn set(enabled: bool) -> Result<(), String> {
    let running = Running::now();
    if !is_app(&running) {
        return if enabled { Err(NOT_AN_APP.into()) } else { Ok(()) };
    }
    if enabled && is_translocated(&running.bundle) {
        return Err(MOVE.into());
    }
    switch(&MainApp::new(), enabled)
}

/// What macOS takes this process for.
struct Running {
    bundle: String,
    identifier: Option<String>,
}

impl Running {
    fn now() -> Self {
        let bundle = NSBundle::mainBundle();
        Self { bundle: bundle.bundlePath().to_string(), identifier: bundle.bundleIdentifier().map(|it| it.to_string()) }
    }
}

/// A program on its own, such as `cargo run` makes, is no app to open at login.
fn is_app(running: &Running) -> bool {
    Path::new(&running.bundle).extension().is_some_and(|it| it == "app") && running.identifier.as_deref() == Some(DOMAIN)
}

/// Whether macOS runs a freshly downloaded app from a hidden copy, which is gone by the next login.
fn is_translocated(bundle: &str) -> bool {
    Path::new(bundle).components().any(|it| it.as_os_str() == "AppTranslocation")
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Off,
    On,
    /// Added, but the user turned it off in System Settings. Only they can turn it back on, there.
    Blocked,
}

trait LoginItem {
    fn state(&self) -> State;
    fn add(&self) -> Result<(), String>;
    fn remove(&self) -> Result<(), String>;
}

/// Adding what's there and removing what isn't are errors to macOS, so what counts is how things are afterwards.
fn switch(item: &impl LoginItem, enabled: bool) -> Result<(), String> {
    let before = item.state();
    if enabled {
        let added = if before == State::Off { item.add() } else { Ok(()) };
        match item.state() {
            State::On => Ok(()),
            State::Blocked => Err(APPROVE.into()),
            State::Off => added,
        }
    } else if before == State::Off {
        Ok(())
    } else {
        item.remove().or_else(|error| if item.state() == State::Off { Ok(()) } else { Err(error) })
    }
}

#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

/// The `SMAppService` for the app itself.
struct MainApp(Retained<NSObject>);

impl MainApp {
    fn new() -> Self {
        // SAFETY: A class property that's never nil, since macOS 13.
        Self(unsafe { msg_send![class!(SMAppService), mainAppService] })
    }
}

impl LoginItem for MainApp {
    fn state(&self) -> State {
        // SAFETY: An NSInteger property.
        let status: isize = unsafe { msg_send![&*self.0, status] };
        state(status)
    }

    fn add(&self) -> Result<(), String> {
        // SAFETY: Takes only where to put an error, and returns whether it worked.
        let added: Result<(), Retained<NSError>> = unsafe { msg_send![&*self.0, registerAndReturnError: _] };
        added.map_err(|error| format!("Couldn't make T3Bot open at login: {}", error.localizedDescription()))
    }

    fn remove(&self) -> Result<(), String> {
        // SAFETY: As in `add`.
        let removed: Result<(), Retained<NSError>> = unsafe { msg_send![&*self.0, unregisterAndReturnError: _] };
        removed.map_err(|error| format!("Couldn't stop T3Bot from opening at login: {}", error.localizedDescription()))
    }
}

/// From an `SMAppServiceStatus`. An app that was never added may be "not found" (3) rather than "not registered" (0).
fn state(status: isize) -> State {
    match status {
        1 => State::On,
        2 => State::Blocked,
        _ => State::Off,
    }
}

/// Nothing here adds or removes a real login item: the tests run outside an app, and use a stand-in.
#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use objc2::{
        runtime::{AnyObject, Bool},
        sel,
    };

    use super::*;

    struct Fake {
        state: Cell<State>,
        /// What adding or removing leads to, and whether macOS calls it an error.
        then: (State, Result<(), String>),
        calls: RefCell<Vec<&'static str>>,
    }

    impl Fake {
        fn new(state: State, then: State, result: Result<(), &str>) -> Self {
            Self { state: state.into(), then: (then, result.map_err(Into::into)), calls: RefCell::default() }
        }

        fn change(&self, call: &'static str) -> Result<(), String> {
            self.calls.borrow_mut().push(call);
            self.state.set(self.then.0);
            self.then.1.clone()
        }
    }

    impl LoginItem for Fake {
        fn state(&self) -> State {
            self.state.get()
        }

        fn add(&self) -> Result<(), String> {
            self.change("add")
        }

        fn remove(&self) -> Result<(), String> {
            self.change("remove")
        }
    }

    #[track_caller]
    fn check(item: Fake, enabled: bool, expected: Result<(), &str>, calls: &[&str]) {
        assert_eq!(switch(&item, enabled), expected.map_err(String::from));
        assert_eq!(*item.calls.borrow(), calls);
    }

    #[test]
    fn turns_on_and_off() {
        check(Fake::new(State::Off, State::On, Ok(())), true, Ok(()), &["add"]);
        check(Fake::new(State::On, State::Off, Ok(())), false, Ok(()), &["remove"]);
    }

    #[test]
    fn leaves_what_is_already_right_alone() {
        check(Fake::new(State::On, State::On, Err("already there")), true, Ok(()), &[]);
        check(Fake::new(State::Off, State::Off, Err("not there")), false, Ok(()), &[]);
    }

    #[test]
    fn asks_for_approval_when_the_user_turned_it_off_in_system_settings() {
        check(Fake::new(State::Blocked, State::Blocked, Ok(())), true, Err(APPROVE), &[]);
        check(Fake::new(State::Off, State::Blocked, Ok(())), true, Err(APPROVE), &["add"]);
        check(Fake::new(State::Off, State::Blocked, Err("denied")), true, Err(APPROVE), &["add"]);
        check(Fake::new(State::Blocked, State::Off, Ok(())), false, Ok(()), &["remove"]);
    }

    #[test]
    fn passes_on_errors_unless_it_worked_out_anyway() {
        check(Fake::new(State::Off, State::Off, Err("bad signature")), true, Err("bad signature"), &["add"]);
        check(Fake::new(State::On, State::On, Err("unavailable")), false, Err("unavailable"), &["remove"]);
        check(Fake::new(State::Off, State::On, Err("already there")), true, Ok(()), &["add"]);
        check(Fake::new(State::On, State::Off, Err("not there")), false, Ok(()), &["remove"]);
    }

    #[test]
    fn reads_what_macos_says() {
        assert_eq!([0, 1, 2, 3].map(state), [State::Off, State::On, State::Blocked, State::Off]);
    }

    #[test]
    fn only_the_app_itself_opens_at_login() {
        let is_app = |bundle: &str, identifier: Option<&str>| {
            is_app(&Running { bundle: bundle.into(), identifier: identifier.map(Into::into) })
        };
        assert!(is_app("/Applications/T3Bot.app", Some(DOMAIN)));
        assert!(!is_app("/repo/rust/target/debug", Some(DOMAIN)));
        assert!(!is_app("/repo/rust/target/debug", None));
        assert!(!is_app("/Applications/Other.app", Some("com.example.other")));
    }

    #[test]
    fn knows_the_copy_macos_runs_a_download_from() {
        assert!(is_translocated("/private/var/folders/ab/cd/T/AppTranslocation/1234/d/T3Bot.app"));
        assert!(!is_translocated("/Applications/T3Bot.app"));
    }

    #[test]
    fn stays_off_outside_the_app() {
        assert!(!is_app(&Running::now()), "these tests must not run as the app");
        assert!(!enabled());
        assert_eq!(set(true), Err(NOT_AN_APP.into()));
        assert_eq!(set(false), Ok(()));
    }

    /// Looks the methods up without calling them.
    #[test]
    fn macos_has_the_methods_used() {
        let service = class!(SMAppService);
        service.metaclass().verify_sel::<(), *mut AnyObject>(sel!(mainAppService)).unwrap();
        service.verify_sel::<(), isize>(sel!(status)).unwrap();
        service.verify_sel::<(*mut *mut NSError,), Bool>(sel!(registerAndReturnError:)).unwrap();
        service.verify_sel::<(*mut *mut NSError,), Bool>(sel!(unregisterAndReturnError:)).unwrap();
    }
}
