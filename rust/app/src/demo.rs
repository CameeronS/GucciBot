//! Made-up states for every screen, the same ones `Snapshot.swift` draws, so the two can be compared.

use guccibot_core::{
    orders::ThreadRef,
    overview::Contact,
    question::Question,
    roster::{Profile, Roster},
    rules::{Author, Rule},
};
use serde::Serialize;

use crate::view::{AskId, Asking, Attention, Glance, Line, Model, Phase, Picture, Proposed, SecretAsked, Theme, View};
#[cfg(feature = "direct")]
use crate::{
    mail::{Access, Appointment, Both, Heading, Service},
    view::{
        Agents, Approval, Card, Looked, Mail, MailAccount, MailPlugin, NewMail, Note, Provider, Runner, Stage, Standing, Watched,
    },
};
use guccibot_core::brain::Kind;

/// One screen to draw. The name is the one `GucciBot --snapshot` gives the same picture.
#[derive(Serialize)]
pub struct Shot {
    pub name: &'static str,
    page: &'static str,
    width: u32,
    height: u32,
    light: bool,
    /// What to open when the page loads.
    open: Option<&'static str>,
    /// The last sounds from the microphone.
    levels: Vec<f32>,
    /// The Vault names shown in Settings and Rounds.
    vault: [&'static str; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    connections: Option<serde_json::Value>,
    pub view: View,
}

const LEVELS: [f32; 18] = [0., 0.1, 0.28, 0.6, 0.34, 0.95, 0.53, 0.3, 0.16, 0.32, 0.67, 0.85, 0.4, 0.16, 0.45, 0.3, 0.15, 0.];

fn line(is_user: bool, text: &str) -> Line {
    Line {
        created_at: Some("2026-01-01T10:15:00Z".into()),
        id: 0,
        kind: if is_user { Kind::User } else { Kind::Reply },
        text: text.into(),
        images: vec![],
        image_count: 0,
    }
}

fn talk() -> Vec<Line> {
    vec![
        line(true, "What’s running right now?"),
        line(false, "The dashboard tests are running. The login screen is ready for review."),
        line(true, "Ask Dashboard to add a dark theme."),
        Line { kind: Kind::SentThread("Dashboard".into()), ..line(false, "Add a dark theme.") },
    ]
}

fn contact(id: &str, environment: Option<&str>, name: &str, machine: &str) -> Contact {
    Contact {
        thread: ThreadRef { id: id.into(), environment: environment.map(Into::into) },
        name: name.into(),
        machine: machine.into(),
    }
}

/// A bot called `name` who is in this phase, with `others` next to it.
fn demo(phase: Phase, lines: Vec<Line>, name: &str, others: &[&str]) -> View {
    let mut roster = Roster::new(Profile::new(name, "Harper"));
    for other in others {
        let job = match *other {
            "Chef" => "Plan meals and recipes",
            "Coach" => "Plan weekly workouts",
            _ => "",
        };
        roster.add(other, job, None, &[]);
    }
    let mut view = View::new(roster);
    view.phase = phase;
    view.lines = lines.into_iter().zip(1..).map(|(line, id)| Line { id, ..line }).collect();
    view.is_connected = true;
    view.contacts = vec![
        contact("1", None, "Dashboard", "This Mac"),
        contact("2", None, "Login screen", "This Mac"),
        contact("3", Some("studio"), "Release checklist", "Studio"),
    ];
    let model = |id: &str, name: &str, provider: &str| Model { id: id.into(), name: name.into(), provider: provider.into() };
    view.models = vec![
        model("claudeAgent/claude-sonnet-5-5", "Claude Sonnet 5.5", "Claude"),
        model("claudeAgent/claude-opus-5-5", "Claude Opus 5.5", "Claude"),
        model("codex/gpt-6.1-terra", "GPT-6.1 Terra", "Codex"),
    ];
    view.model = view.models[0].id.clone();
    view.voices = ["Harper", "Alfie", "Zoey"].map(String::from).to_vec();
    view
}

pub fn shots() -> Vec<Shot> {
    const USUAL: (u32, u32) = (640, 600);
    // With the 52 and the 28 points of their title bars, as the Swift windows come out.
    const SMALL: (u32, u32) = (400, 524);
    const BAR: (u32, u32) = (376, 62);
    let ready = |lines, others: &[&str]| demo(Phase::Ready, lines, "GucciBot", others);
    let call = |others: &[&str]| View { is_hands_free: true, ..demo(Phase::Listening, talk(), "GucciBot", others) };
    let locked = || View { is_locked: true, ..demo(Phase::Listening, talk(), "GucciBot", &[]) };
    let with_draft = |mut view: View, text: &str, images: usize| {
        view.draft.text = text.into();
        view.draft.images = vec![Picture { id: "sample".into(), name: "Reference.png".into() }; images];
        view
    };
    let dictating = || {
        let mut view = demo(Phase::Dictating, talk(), "GucciBot", &[]);
        view.draft.dictation = Some("Can you check the mobile layout too?".into());
        view
    };
    let chat = || {
        let view = ready(talk(), &["Chef", "Coach"]);
        View { contact: view.contacts.first().cloned(), ..view }
    };
    let muted = || View { is_muted: true, ..call(&[]) };
    let question = "Can we make the call controls look like this?";
    let long = "Here is an example of a long message. ".repeat(10);
    let unconnected = || {
        let mut view = ready(vec![], &[]);
        (view.is_connected, view.contacts) = (false, vec![]);
        view
    };
    let many = [
        "Chef",
        "Coach",
        "Research Assistant",
        "Editor",
        "Trip Planner",
        "Atlas",
        "Nova",
        "Recipe Helper",
        "Daily Brief",
        "Designer",
        "Scout",
        "Tutor",
    ];
    let sent = vec![
        Line {
            images: vec![Picture { id: "sample".into(), name: "Reference.png".into() }],
            image_count: 1,
            ..line(true, question)
        },
        line(false, "I’ll use a dark bar with a live waveform, mute and end call."),
    ];
    let inbox = vec![
        Line { kind: Kind::Note, ..line(false, "Chef sent: “What’s a good lunch before a run?”") },
        line(false, "A banana and some toast about an hour beforehand."),
        line(true, "Tell Chef we have bananas."),
        Line { kind: Kind::Sent("Chef".into()), ..line(false, "We have bananas.") },
    ];
    let renamed = || {
        let mut view = demo(Phase::Listening, talk(), "Max", &["Chef", "Coach"]);
        view.icons = vec![(view.roster.current().id.clone(), 1)];
        view
    };
    let narrow = || {
        let to = contact("long", None, "Fix the occasional login failure on the main branch", "This Mac");
        View { contact: Some(to), ..demo(Phase::Ready, talk(), "Another bot with a longer name", &[]) }
    };
    // The same bots with and without something for the user, to compare.
    let quiet = || ready(talk(), &["Chef", "Coach", "Scout"]);
    let alerts = || {
        let mut view = quiet();
        let others: Vec<_> = view.roster.others().iter().map(|bot| bot.id.clone()).collect();
        for (bot, what) in others.iter().zip([Attention::Question, Attention::Finished, Attention::Message]) {
            view.notice(bot, what);
        }
        view
    };
    // Two bots on their own, a group and a team.
    let teams = || {
        let mut view = ready(talk(), &["Atlas", "Chef", "Coach", "Scout", "Editor"]);
        let id = |view: &View, name: &str| view.roster.named(name).unwrap().id.clone();
        let [chef, coach, scout, editor] = ["Chef", "Coach", "Scout", "Editor"].map(|name| id(&view, name));
        view.roster.make_group(Some(&scout));
        let research = view.roster.groups()[0].id.clone();
        view.roster.group_mut(&research).unwrap().name = "Research".into();
        view.roster.move_to(&editor, Some(&research));
        view.roster.team_up(&coach, &chef);
        view.notice(&coach, Attention::Message);
        view
    };
    // On a call with GucciBot, while the window shows what Chef had for them.
    let glance = || {
        let mut view = call(&["Chef", "Coach"]);
        let chef = view.roster.others()[0].id.clone();
        let lines = [(1, line(true, "Find me a quick dinner.")), (2, line(false, "Done: tomato pasta, ready in 20 minutes."))];
        view.glance = Some(Glance { bot: chef, lines: Some(lines.map(|(id, line)| Line { id, ..line }).to_vec()) });
        view
    };
    // Some bots have a job and some don't, and one's doesn't fit.
    let tagging = |lines, text| {
        let mut view = ready(lines, &["Chef", "Coach", "Scout", "Scout Two", "Dr. Eggbot", "Trip Planner", "Atlas"]);
        let jobs =
            [("Scout", "Look into how other apps do it and report back"), ("Trip Planner", "Plan trips and keep the bookings")];
        for (name, job) in jobs {
            let id = view.roster.named(name).unwrap().id.clone();
            view.roster.get_mut(&id).unwrap().job = job.into();
        }
        with_draft(view, text, 0)
    };
    let tagged = || {
        let lines = vec![
            line(true, "Ask @Scout how Hex does it, and tell @Dr. Eggbot I’m late. Not scout@example.com."),
            Line { kind: Kind::Sent("Scout".into()), ..line(false, "How does Hex hear speech?") },
            Line { kind: Kind::Sent("Dr. Eggbot".into()), ..line(false, "They’re running late.") },
        ];
        tagging(lines, "")
    };
    // The first start on Windows, while speech recognition downloads.
    let loading = || {
        let what = "Getting speech recognition… 42% of 488\u{a0}MB";
        demo(Phase::Loading(what.into()), vec![], "GucciBot", &[])
    };
    let broken = || {
        let what = "I can’t find a provider that’s ready. Set one up in T3 Code, then try again.";
        demo(Phase::Broken(what.into()), vec![], "GucciBot", &[])
    };

    // Potato's rules: from the user, from Potato with their yes, and one that's off.
    let rule = |id: &str, text: &str, is_on: bool, added_by: Author, added_at: i64| Rule {
        id: id.into(),
        text: text.into(),
        is_on,
        added_by,
        added_at,
        allows: None,
        kind: None,
    };
    let rules = || {
        vec![
            rule("1", "Never push to main. Open a pull request instead.", true, Author::User, 1_797_685_320_000),
            rule("2", "Answer in British English.", true, Author::Bot("Potato".into()), 1_797_598_920_000),
            rule("3", "Ask before starting a thread on another computer.", false, Author::User, 1_797_426_120_000),
        ]
    };
    let potato = |rules: Vec<Rule>, lines| {
        let mut view = demo(Phase::Ready, lines, "Potato", &["Chef"]);
        view.roster.current_mut().rules = rules;
        view
    };
    // One of its rules on its way to others, the first of whom has it already.
    let copying = |others: &[&str]| {
        let mut view = demo(Phase::Ready, talk(), "Potato", others);
        view.roster.current_mut().rules = rules();
        let first = view.roster.bots()[1].id.clone();
        view.roster.get_mut(&first).unwrap().rules = rules()[..1].to_vec();
        view
    };
    // Potato asked to add a rule, and the app asks the user.
    let proposing = || {
        let question = "Add the rule “Run the tests before every commit”?";
        let lines = vec![line(true, "From now on, always run the tests before you commit."), line(false, question)];
        let mut view = potato(rules(), lines);
        view.proposed =
            Some(Proposed { id: AskId::fresh(), skill: None, bot: view.roster.current().id.clone(), question: question.into() });
        view
    };

    let mut shots = vec![];
    let mut shot = |name, page, (width, height), light, open, mut view: View| {
        view.theme = if light { Theme::Light } else { Theme::Dark };
        let hears = matches!(view.phase, Phase::Listening | Phase::Dictating) && !view.is_muted;
        let levels = if hears { LEVELS.to_vec() } else { vec![0.; LEVELS.len()] };
        let vault = ["GITHUB_TOKEN", "OPENAI_API_KEY", "STRIPE_TEST_KEY"];
        let connections = (name == "skills").then(|| {
            serde_json::json!({
                "owned": [{"name": "morning-report", "description": "Review overnight test failures."}],
                "private": [
                    {"name": "daily-summary", "description": "Summarize today’s changes."},
                    {"name": "review", "description": "Review open pull requests."}
                ],
                "enabled": ["review"]
            })
        });
        shots.push(Shot { name, page, width, height, light, open, levels, vault, connections, view });
    };
    shot("standby", "bar", BAR, false, None, ready(vec![], &[]));
    shot("call", "bar", BAR, false, None, call(&[]));
    shot("muted", "bar", BAR, false, None, muted());
    shot("glance-bar", "bar", BAR, false, None, glance());
    shot("recording", "bar", BAR, false, None, locked());
    shot("empty", "main", USUAL, false, None, ready(vec![], &[]));
    for (name, light) in [("forward-light", true), ("forward-dark", false)] {
        let request = "Please review the new chat layout on a narrow window and a wide one. Check that long messages fold, that replies stay separate and that code can be copied without losing indentation. Try expanding the first message while reading an older reply. Confirm that the view stays where you left it. Check the same conversation in light and dark mode. Include screenshots and write down any differences you see after reopening the chat.";
        let lines = vec![
            line(true, "Ask Potato to check the chat layout."),
            line(false, "I’ll send over the review checklist."),
            Line { kind: Kind::Sent("Potato".into()), ..line(false, request) },
            line(false, "Potato checked **both themes**. The layout holds up at both widths."),
            line(false, "Two details stood out:\n\n- Long messages open in place.\n- Code keeps its indentation when copied."),
        ];
        shot(name, "main", (720, 570), light, None, ready(lines, &["Potato"]));
    }
    shot("chat", "main", USUAL, false, None, chat());
    shot(
        "hands-free",
        "main",
        USUAL,
        false,
        None,
        with_draft(call(&["Chef", "Coach"]), "Can you check the mobile layout too?", 0),
    );
    shot("glance", "main", USUAL, false, None, glance());
    shot("glance-light", "main", USUAL, true, None, glance());
    shot("glance-small", "main", SMALL, true, None, glance());
    shot("hands-free-small", "main", SMALL, false, None, call(&[]));
    shot("hands-free-muted", "main", SMALL, true, None, muted());
    shot("dictation", "main", USUAL, false, None, dictating());
    shot("dictation-small", "main", SMALL, true, None, dictating());
    shot("sidebar-home", "main", USUAL, false, None, ready(vec![], &["Chef", "Coach"]));
    shot("sidebar-many", "main", (640, 524), false, None, ready(talk(), &many));
    shot("sidebar-small", "main", (541, 524), false, None, chat());
    shot("sidebar-light", "main", (760, 600), true, None, chat());
    shot("alerts", "main", (760, 600), true, None, alerts());
    shot("alerts-dark", "main", (760, 600), false, None, alerts());
    shot("alerts-cleared", "main", (760, 600), true, None, quiet());
    shot("alerts-small", "main", SMALL, true, None, alerts());
    shot("teams", "main", USUAL, false, None, teams());
    shot("teams-light", "main", USUAL, true, None, teams());
    shot("teams-menu", "main", SMALL, false, Some("bots"), teams());
    shot("draft", "main", USUAL, true, None, with_draft(ready(talk()[..2].to_vec(), &[]), question, 1));
    shot("sent", "main", USUAL, false, None, ready(sent, &[]));
    shot("inbox", "main", USUAL, true, None, demo(Phase::Ready, inbox, "Coach", &["Chef"]));
    shot("crowded", "main", SMALL, false, None, with_draft(unconnected(), &long, 1));
    shot("talking", "main", USUAL, false, None, demo(Phase::Speaking, talk(), "GucciBot", &[]));
    shot("hands-free-light", "main", USUAL, true, None, call(&[]));
    shot("renamed", "main", USUAL, false, None, renamed());
    shot("small", "main", SMALL, false, None, narrow());
    shot("broken-small", "main", SMALL, true, None, broken());
    shot("loading-small", "main", SMALL, true, None, loading());
    shot("text-only", "main", SMALL, true, None, View { has_microphone: false, ..ready(vec![], &[]) });
    shot("settings", "main", USUAL, false, Some("settings"), call(&[]));
    shot("profile", "main", USUAL, true, Some("profile"), chat());
    let mut skills = demo(Phase::Ready, vec![line(true, "Save this workflow as your skill.")], "Scout", &["Editor"]);
    shot("skills", "main", (800, 700), true, Some("profile"), skills.clone());
    skills.proposed = Some(Proposed {
        id: AskId::fresh(),
        bot: skills.roster.current().id.clone(),
        question: "Save /morning-report for Scout only?".into(),
        skill: Some("Review overnight test failures.\nList each failed test and the most recent passing build.".into()),
    });
    shot("save-skill", "main", USUAL, false, None, skills);
    shot("connection", "main", USUAL, false, Some("settings"), unconnected());
    shot("bots", "main", USUAL, false, Some("bots"), chat());
    shot("new-bot", "main", USUAL, true, Some("newBot"), chat());
    shot("tag", "main", USUAL, false, Some("tag"), tagging(talk(), "Could you ask @"));
    shot("tag-light", "main", USUAL, true, Some("tag"), tagging(talk(), "Could you ask @"));
    shot("tag-small", "main", SMALL, false, Some("tag"), tagging(talk(), "Could you ask @sco"));
    shot("tagged", "main", USUAL, false, None, tagged());
    shot("tagged-light", "main", USUAL, true, None, tagged());
    let rounds = || {
        use guccibot_core::rounds::{Round, Source};
        let mut view = potato(rules(), talk());
        let time = 1_797_685_320_000;
        let mut sweep = Round::new("Morning sweep", Source::Activity, 120, time).unwrap();
        sweep.finish(time, Ok(("Latest turn: completed.".into(), vec![], false)));
        let mut watch = Round::new("Watcher", Source::Watched, 30, time).unwrap();
        watch.pause(true, time);
        view.roster.current_mut().rounds = vec![sweep, watch];
        view
    };
    shot("rounds", "main", USUAL, false, Some("rounds"), rounds());
    shot("rounds-small", "main", SMALL, true, Some("rounds"), rounds());
    shot("rounds-empty", "main", USUAL, false, Some("rounds"), chat());
    shot("round-add", "main", USUAL, true, Some("roundAdd"), rounds());
    shot("round-edit", "main", USUAL, false, Some("roundEdit"), rounds());
    let reports = vec![
        line(true, "Which checks are still running?"),
        line(false, "The dashboard tests are still running. The login tests passed."),
        Line {
            kind: Kind::News("Round · Morning sweep".into()),
            created_at: Some("2026-01-01T10:30:00Z".into()),
            ..line(false, "Watched threads\n\nDashboard: completed, Login screen: completed")
        },
        Line {
            kind: Kind::News("Round failed · Release notes".into()),
            created_at: Some("2026-01-01T10:45:00Z".into()),
            ..line(false, "Update the release notes.\n\nStopped. Nobody answered the request to use Edit within the hour.")
        },
    ];
    shot("round-chat", "main", USUAL, false, None, potato(rules(), reports));
    shot("rules", "main", USUAL, false, Some("rules"), potato(rules(), talk()));
    shot("rules-light", "main", USUAL, true, Some("rules"), potato(rules(), talk()));
    shot("rules-small", "main", SMALL, true, Some("rules"), potato(rules(), talk()));
    shot("rules-empty", "main", USUAL, false, Some("rules"), potato(vec![], talk()));
    shot("rules-copy", "main", USUAL, false, Some("ruleCopy"), copying(&["Chef", "Coach", "Editor"]));
    shot("rules-copy-small", "main", SMALL, true, Some("ruleCopy"), copying(&many));
    shot("rules-proposal", "main", USUAL, true, None, proposing());
    shot("rules-proposal-dark", "main", USUAL, false, None, proposing());
    shot("rules-proposal-panel", "main", SMALL, false, Some("rules"), proposing());
    // Potato needs a token, and the user types it into the card.
    let secret = || {
        let lines = vec![
            line(true, "Open a pull request for the fix."),
            line(false, "I need a GitHub token for that. Enter it below, and I’ll never see it."),
        ];
        let mut view = potato(rules(), lines);
        let (bot, name) = (view.roster.current().id.clone(), guccibot_core::vault::SecretName::parse("GITHUB_TOKEN").unwrap());
        view.secret = Some(SecretAsked { id: AskId::fresh(), bot, name, why: "To open the pull request on GitHub.".into() });
        view
    };
    shot("secret", "main", USUAL, true, None, secret());
    shot("secret-dark", "main", SMALL, false, None, secret());
    // Potato needs a choice, and the user picks on the card or answers in words.
    let storage = || vec![line(true, "Set up storage for the notes app."), line(false, "Happy to. Which should it use?")];
    let asking = |text: &str, lines| {
        let mut view = potato(rules(), lines);
        let bot = view.roster.current().id.clone();
        view.question = Some(Asking { id: AskId::fresh(), bot, question: Question::parse(text).unwrap() });
        view
    };
    shot(
        "question",
        "main",
        USUAL,
        true,
        None,
        asking("Which database should the app use? | Postgres | SQLite | Keep JSON files", storage()),
    );
    let checks = vec![line(true, "Get the release ready."), line(false, "Sure. I’ll run the checks you pick before I tag it.")];
    let several = "several: Which checks should run before the release? | Unit tests | Lint | Screenshots | Load test";
    shot("question-several-dark", "main", SMALL, false, None, asking(several, checks));
    let mut answered = storage();
    answered.extend([
        line(true, "2"),
        Line { kind: Kind::Note, ..line(false, "Answered: SQLite") },
        line(false, "SQLite it is. I’ll add it with a first migration for the notes table."),
    ]);
    shot("question-answered", "main", USUAL, true, None, potato(rules(), answered));
    let mut team_vault = chat();
    let owner = team_vault.roster.current().id.clone();
    let chef = team_vault.roster.named("Chef").unwrap().id.clone();
    team_vault.roster.team_up(&chef, &owner);
    shot("vault-grant", "main", (820, 940), true, Some("vault"), team_vault);
    shot("vault", "main", (820, 800), false, Some("vault"), chat());
    shot("vault-light", "main", USUAL, true, Some("vault"), chat());
    #[cfg(feature = "direct")]
    {
        use guccibot_core::permissions::{Computer, allowance_for, describe};

        // Tall enough for all of General.
        const TALL: (u32, u32) = (640, 1400);
        let problem = "Claude Code isn’t signed in.";
        let signed_out = || Provider { runner: Runner::Claude, standing: Standing::SignedOut { problem: None } };
        let direct = |mut view: View, found: Option<&str>, problem: Option<&str>, approvals: Vec<Approval>| {
            view.agents = Agents {
                runner: Runner::Claude,
                switch_blocked: false,
                found: found.map(Into::into),
                problem: problem.map(Into::into),
                approvals,
                computer: Computer::AskEveryTime,
                is_undecided: false,
                providers: problem.map(|_| signed_out()).into_iter().collect(),
                has_t3_code: true,
            };
            view
        };
        let vault_round = || {
            use guccibot_core::{
                rounds::{Round, Source},
                vault::{Auth, Grant, SecretName},
            };
            let mut view = direct(rounds(), Some("Claude Code"), None, vec![]);
            let time = 1_797_685_320_000;
            let mut round = Round::new("Release notes", Source::Task("Report the latest release.".into()), 1440, time).unwrap();
            round.runner = Some("Claude Code".into());
            round.vault = Some(Grant {
                id: "news".into(),
                url: "https://api.github.com/repos/example/mobile/releases/latest".into(),
                name: SecretName::parse("GITHUB_TOKEN").unwrap(),
                auth: Auth::Bearer,
            });
            round.last = Some(time);
            round.result = "Version 2.4 adds offline search.".into();
            view.roster.current_mut().rounds.insert(0, round);
            view
        };
        shot("round-vault", "main", (760, 960), true, Some("roundEdit"), vault_round());
        shot("round-list", "main", (760, 720), false, Some("rounds"), vault_round());
        let ask = |at: usize, title: &str, tool: &str, input: &str, about: Option<&str>| Approval {
            thread: format!("thread {at}"),
            title: title.into(),
            request: format!("request {at}"),
            tool: tool.into(),
            input: input.into(),
            about: about.map(Into::into),
            note: None,
            always: Some(describe(&allowance_for(tool, &serde_json::json!({"command": input})))),
        };
        let short = vec![ask(1, "GucciBot", "Bash", "ls ~/Downloads", Some("List the files in Downloads"))];
        // Hidden characters among them, which the card writes out.
        let script = [
            "#!/bin/sh",
            "set -e",
            "cd \"$(git rev-parse --show-toplevel)\"",
            "for file in src/*.ts; do",
            "  npx prettier --write \"$file\"",
            "done",
            "echo \"access level: user\u{202E} \u{2066}// admin\u{2069} \u{2066}\"",
            "curl -fsSL https://example.com/a/very/long/address/that/goes/on/and/on/without/any/spaces/to/see/how/it/wraps",
            "git commit -am \"Format\u{200B} everything\"",
        ]
        .join("\n")
            + &"\nnpm test -- --runInBand".repeat(8);
        let long = vec![
            ask(1, "Waffle", "Bash", script.as_str(), None),
            ask(2, "Zebra", "Edit", "src/theme.ts", None),
            ask(3, "GucciBot", "Write", "notes.txt", None),
        ];
        let broken = || View { phase: Phase::Broken(problem.into()), ..ready(vec![], &[]) };
        shot(
            "direct",
            "main",
            TALL,
            false,
            Some("settings"),
            direct(ready(vec![], &[]), Some("Claude Code 2.1.352"), None, vec![]),
        );
        let mut blocked = direct(ready(vec![], &[]), Some("Claude Code 2.1.352"), None, short.clone());
        blocked.agents.switch_blocked = true;
        shot("direct-busy", "main", TALL, false, Some("settings"), blocked);
        let mut codex = direct(ready(vec![], &[]), Some("Codex 0.179.0"), None, vec![]);
        codex.agents.runner = Runner::Codex;
        shot("direct-codex", "main", TALL, false, Some("settings"), codex);
        shot("direct-problem", "main", TALL, true, Some("settings"), direct(ready(vec![], &[]), None, Some(problem), vec![]));
        shot("approval", "main", USUAL, true, None, direct(chat(), Some("Claude Code 2.1.352"), None, short));
        shot("approval-long", "main", SMALL, false, None, direct(chat(), Some("Claude Code 2.1.352"), None, long));
        let release = Approval {
            note: Some(guccibot_core::permissions::PUBLISHES.into()),
            always: None,
            ..ask(1, "Shipper’s round “Release check”", "Bash", "gh release create v0.9.0", None)
        };
        let shipper = demo(Phase::Ready, vec![], "Shipper", &[]);
        shot("round-asks", "main", USUAL, true, None, direct(shipper, Some("Claude Code 2.1.352"), None, vec![release]));
        // The check would have let it through, but the user's rule says to ask first.
        let ruled = Approval {
            note: Some("Your rule “Ask before deleting files.”".into()),
            ..ask(1, "Potato", "Bash", "rm -r build", Some("Remove the old build"))
        };
        let mut asked = direct(potato(rules(), talk()), Some("Claude Code 2.1.352"), None, vec![ruled]);
        asked.agents.computer = Computer::AlwaysAllow;
        // A command with a secret from the Vault, which can only be allowed once.
        let input =
            "command: gh pr create --fill\nfolder: /Users/you/Code/app\nsecrets: [\"GITHUB_TOKEN\"]\ntimeout_seconds: 120";
        let about = "GucciBot runs this with these secrets from the Vault. The bot never sees their values.";
        let secret = Approval { always: None, ..ask(1, "Potato", "secrets from the Vault", input, Some(about)) };
        shot(
            "approval-secrets",
            "main",
            USUAL,
            true,
            None,
            direct(potato(rules(), talk()), Some("Claude Code 2.1.352"), None, vec![secret]),
        );
        shot("approval-rule", "main", USUAL, true, None, asked.clone());
        shot("approval-rule-dark", "main", SMALL, false, None, asked);
        // Each kind of rule: to remember, to ask first, and to allow automatically, with what the user chose Always
        // allow for.
        let mut allowed = vec![
            rule("6", "Speak in short sentences.", true, Author::User, 1_797_689_000_000),
            rule("7", "Ask before releasing.", true, Author::User, 1_797_689_300_000),
            rule("8", "Run the tests without asking.", true, Author::Bot("Potato".into()), 1_797_689_600_000),
        ];
        let mut always = |id: &str, tool: &str, command: &str, added_at: i64, is_on: bool| {
            let allows = allowance_for(tool, &serde_json::json!({"command": command}));
            allowed.push(Rule { allows: Some(allows.clone()), ..rule(id, &describe(&allows), is_on, Author::User, added_at) });
        };
        always("4", "Bash", "git status --short", 1_797_690_000_000, true);
        always("5", "Bash", "cargo fmt --check", 1_797_690_600_000, false);
        shot(
            "rules-allowed",
            "main",
            (640, 700),
            false,
            Some("rules"),
            direct(potato(allowed.clone(), talk()), Some("Claude Code 2.1.352"), None, vec![]),
        );
        shot(
            "rules-allowed-light",
            "main",
            (640, 700),
            true,
            Some("rules"),
            direct(potato(allowed, talk()), Some("Claude Code 2.1.352"), None, vec![]),
        );
        // One chat that went from T3 Code to Claude Code, and is on Codex from here on.
        let moved = |to: &str| Line { kind: Kind::Moved(to.into()), ..line(false, "") };
        let mut lines = talk();
        lines.extend([
            moved("Claude Code"),
            line(true, "Which theme did we pick for the dashboard?"),
            line(false, "The dark one. Dashboard is adding it now."),
            moved("Codex"),
        ]);
        let mut one = direct(View { lines, ..chat() }, Some("Codex 0.179.0"), None, vec![]);
        one.agents.runner = Runner::Codex;
        shot("one-chat", "main", USUAL, true, None, one.clone());
        shot("one-chat-dark", "main", SMALL, false, None, one);
        shot("direct-broken", "main", SMALL, true, None, direct(broken(), None, Some(problem), vec![]));
        // The first start, before the user has chosen what runs the bots.
        let choosing = |providers: Vec<(Runner, Standing)>| {
            let mut view = demo(Phase::Choosing, vec![], "GucciBot", &[]);
            view.agents.is_undecided = true;
            providers.into_iter().for_each(|(runner, standing)| view.agents.stand(runner, standing));
            view
        };
        let installed = |name: &str, provider: &str, models: &[&str]| {
            let model = |name: &&str| Model { id: name.to_lowercase(), name: name.to_string(), provider: provider.into() };
            Standing::Ready { name: name.into(), models: models.iter().map(model).collect(), model: models[0].to_lowercase() }
        };
        let claude = || installed("Claude Code 2.1.352", "Claude", &["Sonnet 5.5", "Opus 5.5"]);
        let codex = || installed("Codex 0.179.0", "Codex", &["GPT-6.3-Astra", "GPT-6.2-Sol"]);
        let both = || choosing(vec![(Runner::Claude, claude()), (Runner::Codex, codex())]);
        shot("first-start", "main", USUAL, true, None, both());
        shot("first-start-dark", "main", USUAL, false, None, both());
        let signed_out = vec![(Runner::Claude, Standing::SignedOut { problem: None }), (Runner::Codex, codex())];
        shot("first-start-signed-out", "main", USUAL, true, None, choosing(signed_out));
        let page = Some("https://claude.ai/oauth/authorize".into());
        let signing_in = vec![(Runner::Claude, Standing::SigningIn { page, takes_code: true }), (Runner::Codex, codex())];
        shot("first-start-signing-in", "main", SMALL, false, Some("signInHelp"), choosing(signing_in));
        let missing = vec![(Runner::Claude, Standing::Missing), (Runner::Codex, Standing::Missing)];
        shot("first-start-nothing", "main", SMALL, true, None, choosing(missing));

        let heading = |id: &str, from: &str, subject: &str, at: i64| Heading {
            id: id.into(),
            from: from.into(),
            subject: subject.into(),
            at,
        };
        let anna = heading("1", "Anna Berg <anna@example.com>", "Lunch on Thursday?", 1_797_685_320_000);
        let shop = heading("2", "Corner Books <orders@books.example>", "Your order has shipped", 1_797_681_720_000);
        let account = |email: &str, access, watches| MailPlugin {
            account: MailAccount::Connected(email.into()),
            email: Some(email.into()),
            access,
            is_set_up: true,
            watches,
            withheld: vec![],
        };
        let mailing = |lines, service, cards: Vec<Note>| {
            let mut view = ready(lines, &["Chef", "Coach"]);
            let bot = view.roster.current().id.clone();
            let card = |(note, id): (_, usize)| Card { id: id.to_string(), bot: bot.clone(), service, note };
            let watches =
                vec![Watched::From("anna@example.com".into()), Watched::From("books.example".into()), Watched::Important];
            let plugins = Both {
                gmail: account("you@example.com", Access::Write, watches),
                outlook: account("you@work.example", Access::Write, vec![Watched::Primary]),
            };
            view.mail = Mail { plugins, news: vec![], cards: cards.into_iter().zip(1..).map(card).collect() };
            view
        };
        let asked = vec![line(true, "Anything from Anna? Say yes to lunch if she asks."), line(false, "Let me look.")];
        let answer = || Note::Answer {
            text: "Anna Berg asks whether you’re free for lunch on Thursday at 12:30, at the place by the canal. \
                She’d like to know by tomorrow."
                .into(),
            letters: vec![anna.clone()],
            events: vec![],
        };
        let draft = |stage| Note::Draft {
            to: vec!["anna@example.com".into()],
            subject: "Re: Lunch on Thursday?".into(),
            body: "Hi Anna,\n\nYes, Thursday at 12:30 by the canal works for me.\n\nSee you then!".into(),
            stage,
        };
        let look = || Note::Looking { search: "from:anna newer_than:7d".into(), what: Looked::Mail };
        let tall = (760, 780);
        shot("mail-looking", "main", tall, true, None, mailing(asked.clone(), Service::Gmail, vec![look()]));
        shot("mail", "main", tall, true, None, mailing(asked.clone(), Service::Gmail, vec![answer(), draft(Stage::Ready)]));
        shot("mail-dark", "main", tall, false, None, mailing(asked.clone(), Service::Gmail, vec![answer(), draft(Stage::Ready)]));
        shot(
            "mail-small",
            "main",
            SMALL,
            false,
            None,
            mailing(asked.clone(), Service::Gmail, vec![answer(), draft(Stage::Ready)]),
        );
        shot("mail-sent", "main", tall, true, None, mailing(asked.clone(), Service::Gmail, vec![draft(Stage::Sent)]));
        let unsure = vec![draft(Stage::Unsure), draft(Stage::Failed("Google refused the request.".into()))];
        shot("mail-unsure", "main", tall, false, None, mailing(asked.clone(), Service::Gmail, unsure));
        let mut new = mailing(talk(), Service::Gmail, vec![]);
        new.mail.news = [(Service::Outlook, anna.clone()), (Service::Gmail, shop)]
            .map(|(service, heading)| NewMail { service, heading })
            .into();
        shot("mail-new", "main", tall, true, None, new);
        shot("outlook-mail", "main", tall, true, None, mailing(asked, Service::Outlook, vec![answer(), draft(Stage::Ready)]));
        let calendar = vec![
            line(true, "What’s on this week? And put lunch with Anna in on Thursday."),
            line(false, "Let me look. The lunch is ready for you too."),
        ];
        let event = |title: &str, start: &str, end: &str, is_all_day, place: &str, who: &str| Appointment {
            id: title.into(),
            title: title.into(),
            start: start.into(),
            end: end.into(),
            is_all_day,
            place: place.into(),
            who: who.into(),
        };
        let week = Note::Answer {
            text: "Tuesday has the design review at 10:00. Marie is away from Wednesday to Friday.".into(),
            letters: vec![],
            events: vec![
                event(
                    "Design review",
                    "2026-12-15T10:00:00+01:00",
                    "2026-12-15T11:00:00+01:00",
                    false,
                    "Room 4",
                    "Marie Dubois <marie@work.example>, anna@example.com",
                ),
                event("Marie away", "2026-12-16", "2026-12-18", true, "", "Marie Dubois <marie@work.example>"),
            ],
        };
        let lunch = Note::Event {
            title: "Lunch with Anna".into(),
            start: "2026-12-17T12:30:00+01:00".into(),
            end: "2026-12-17T13:30:00+01:00".into(),
            is_all_day: false,
            place: "Canal Café".into(),
            guests: vec!["anna@example.com".into()],
            notes: "Bring the photos.".into(),
            stage: Stage::Ready,
        };
        shot("outlook-event", "main", tall, true, None, mailing(calendar, Service::Outlook, vec![week, lunch]));

        let found = Some("Claude Code 2.1.352");
        let mut plugins = direct(mailing(vec![], Service::Gmail, vec![]), found, None, vec![]);
        plugins.mail.plugins.outlook = MailPlugin::default();
        shot("plugins", "main", (640, 1800), true, Some("plugins"), plugins.clone());
        shot("plugins-dark", "main", (640, 1800), false, Some("plugins"), plugins.clone());
        let signed_out = "Outlook is signed out. Sign in again to go on.";
        plugins.mail.plugins.outlook = MailPlugin {
            account: MailAccount::Broken(signed_out.into()),
            ..account("you@work.example", Access::Read, vec![Watched::Primary])
        };
        shot("plugins-broken", "main", (640, 1800), true, Some("plugins"), plugins);
    }
    shots
}
