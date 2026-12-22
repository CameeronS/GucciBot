//! What the journal says about the bots. Never what anyone said, only what happened.

use log::{Level, info, log};

use crate::view::{Act, Phase, View};

/// What the user did, by name only: the rest can hold their words.
pub fn act(act: &Act) {
    if let Some(name) = name(act) {
        info!("The user: {name}");
    }
}

/// None for what happens all the time.
fn name(act: &Act) -> Option<String> {
    if matches!(act, Act::Type { .. } | Act::Look { .. }) {
        return None;
    }
    Some(format!("{act:?}").chars().take_while(|it| it.is_alphanumeric()).collect())
}

/// What's different on the screens.
pub fn changes(before: &View, now: &View) {
    for (level, what) in between(before, now) {
        log!(level, "{what}");
    }
}

fn between(before: &View, now: &View) -> Vec<(Level, String)> {
    let mut all = vec![];
    if stage(&before.phase) != stage(&now.phase) {
        let level = if matches!(now.phase, Phase::Broken(_)) { Level::Error } else { Level::Info };
        all.push((level, stage(&now.phase)));
    }
    let mut shown = |before: &Option<String>, now: &Option<String>| {
        if let Some(problem) = now.as_ref().filter(|_| before != now) {
            all.push((Level::Warn, format!("Told the user: {problem}")));
        }
    };
    shown(&before.problem, &now.problem);
    shown(&before.draft.problem, &now.draft.problem);
    shown(&before.connection_problem, &now.connection_problem);
    #[cfg(feature = "direct")]
    shown(&before.agents.problem, &now.agents.problem);
    let mut switched = |before: bool, now: bool, on: &str, off: &str| {
        if before != now {
            all.push((Level::Info, if now { on } else { off }.into()));
        }
    };
    switched(before.is_hands_free, now.is_hands_free, "A call starts", "The call ends");
    switched(before.is_connected, now.is_connected, "Connected to T3 Code directly", "No direct connection to T3 Code");
    #[cfg(feature = "direct")]
    {
        if before.agents.runner != now.agents.runner {
            all.push((Level::Info, format!("Bots run with {:?}", now.agents.runner)));
        }
        if let Some(found) = now.agents.found.as_ref().filter(|_| before.agents.found != now.agents.found) {
            all.push((Level::Info, format!("Found {found}")));
        }
    }
    all
}

/// The phase, without how far a download is.
fn stage(phase: &Phase) -> String {
    match phase {
        Phase::Loading(what) => what.split(|it: char| it.is_ascii_digit()).next().unwrap_or_default().trim_end().into(),
        Phase::Broken(why) => format!("Broken: {why}"),
        phase => format!("{phase:?}"),
    }
}

#[cfg(test)]
mod tests {
    use guccibot_core::roster::{Profile, Roster};

    use super::*;

    fn view() -> View {
        View::new(Roster::new(Profile::new("Max", "Alfie")))
    }

    #[test]
    fn it_never_says_what_the_user_wrote() {
        let secret = || "my secret".to_string();
        assert_eq!(name(&Act::Type { bot: secret(), text: secret() }), None);
        assert_eq!(name(&Act::AddRule { id: secret(), text: secret() }).as_deref(), Some("AddRule"));
        assert_eq!(name(&Act::StartCall).as_deref(), Some("StartCall"));
        #[cfg(feature = "direct")]
        {
            use crate::view::{Runner, Standing};
            let code = Act::GiveCode { runner: Runner::Claude, code: secret() };
            assert_eq!(name(&code).as_deref(), Some("GiveCode"));
            let mut signing_in = view();
            let standing = Standing::SigningIn { page: Some(secret()), takes_code: true };
            signing_in.agents.stand(Runner::Claude, standing);
            assert_eq!(between(&view(), &signing_in), []);
        }

        let mut now = view();
        (now.draft.text, now.draft.dictation) = (secret(), Some(secret()));
        assert_eq!(between(&view(), &now), []);
    }

    #[test]
    fn a_download_is_one_line() {
        let loading = |what: &str| View { phase: Phase::Loading(what.into()), ..view() };
        let (few, more) =
            (loading("Getting speech recognition… 3% of 490 MB"), loading("Getting speech recognition… 4% of 490 MB"));
        assert_eq!(between(&view(), &few), [(Level::Info, "Getting speech recognition…".into())]);
        assert_eq!(between(&few, &more), []);
    }

    #[test]
    fn what_went_wrong_stands_out() {
        let broken = View { phase: Phase::Broken("No T3 Code.".into()), ..view() };
        assert_eq!(between(&view(), &broken), [(Level::Error, "Broken: No T3 Code.".into())]);
        let told = View { problem: Some("Error 503.".into()), is_hands_free: true, ..view() };
        let lines = [(Level::Warn, "Told the user: Error 503.".into()), (Level::Info, "A call starts".into())];
        assert_eq!(between(&view(), &told), lines);
        assert_eq!(between(&told, &told), []);
    }
}
