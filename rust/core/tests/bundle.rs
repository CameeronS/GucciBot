use guccibot_core::{
    bundle::{BUNDLE_VERSION, BotBundle, BundleRound, BundleRule, BundleSkill},
    permissions::Allowance,
    roster::{Appearance, Profile, Tag},
    rounds::{Round, RoundAccess, RunPlace, Schedule, Source, Weekday},
    rules::{Author, Kind, Rule},
};
use serde_json::json;

fn sample_profile() -> Profile {
    let mut bot = Profile::new("Bot Builder", "Harper");
    bot.tag = Tag::from("Bot architect".to_owned());
    bot.job = "Design new bots.\n\nDraft personas, rules, skills, and paused rounds.".into();
    bot.model = Some("claude-opus-5-5".into());
    bot.reasoning = Some("high".into());
    bot.choose_appearance(Appearance { shape: 3, color: 7 });
    bot.rules = vec![
        Rule {
            id: "r1".into(),
            text: "Always review rounds paused".into(),
            is_on: true,
            added_by: Author::Bot("Helper".into()),
            added_at: 100,
            allows: None,
            kind: Some(Kind::Remember),
        },
        Rule {
            id: "r2".into(),
            text: "Ask before shipping".into(),
            is_on: false,
            added_by: Author::User,
            added_at: 101,
            allows: None,
            kind: Some(Kind::AskFirst),
        },
        Rule {
            id: "r3".into(),
            text: "Allow Bash".into(),
            is_on: true,
            added_by: Author::User,
            added_at: 102,
            allows: Some(Allowance { tool: "Bash".into(), command: None }),
            kind: None,
        },
    ];

    let clock = Schedule::Daily { hour: 9, minute: 30 };
    let mut daily =
        Round::new_with_schedule("Morning brief", Source::Task("Summarize open items".into()), 1440, Some(clock), 0).unwrap();
    daily.run_in = RunPlace::Thread;
    daily.runner = Some("Claude Code".into());
    daily.thread = Some("secret-thread".into());
    daily.last = Some(1234);
    daily.failures = 2;
    daily.result = "old result".into();
    daily.access = RoundAccess { web_search: true, folder: Some("/tmp/private".into()), ..RoundAccess::default() };
    daily.paused = false;

    let mut weekly = Round::new("Weekly audit", Source::Task("/audit".into()), 10080, 0).unwrap();
    weekly.schedule_weekly(Weekday::Friday, 0);
    weekly.run_in = RunPlace::Chat;
    weekly.paused = false;

    bot.rounds = vec![daily, weekly];
    bot
}

#[test]
fn bot_bundle_round_trips_without_allowances_or_runtime_state() {
    let profile = sample_profile();
    let skills = vec![BundleSkill { name: "draft-bot".into(), body: "Draft a bot bundle JSON.".into() }];

    let exported = BotBundle::from_profile(&profile, skills.clone());
    let json_text = exported.to_json().unwrap();
    let value: serde_json::Value = serde_json::from_str(&json_text).unwrap();

    assert_eq!(value["version"], BUNDLE_VERSION);
    assert_eq!(value["name"], "Bot Builder");
    assert_eq!(value["tag"], "Bot architect");
    assert_eq!(value["model"], "claude-opus-5-5");
    assert_eq!(value["reasoning"], "high");
    assert_eq!(value["appearance"], json!({"shape": 3, "color": 7}));
    assert_eq!(value["rules"].as_array().unwrap().len(), 2, "Always-allow rule must be excluded");
    assert!(!json_text.contains("Allow Bash"));
    assert!(!json_text.contains("secret-thread"));
    assert!(!json_text.contains("old result"));
    assert!(!json_text.contains("/tmp/private"));
    for key in ["history", "thread", "vault", "runner", "last", "next", "failures", "result", "access"] {
        assert!(value["rounds"][0].get(key).is_none(), "round must not export runtime field {key}");
    }

    let parsed = BotBundle::parse(&json_text).unwrap();
    assert_eq!(parsed.skills, skills);
    assert_eq!(parsed.job, profile.job);

    let rules = parsed.into_rules(5000);
    assert_eq!(rules.len(), 2);
    assert!(rules.iter().all(|rule| rule.added_by == Author::User && rule.added_at == 5000 && rule.allows.is_none()));
    assert_ne!(rules[0].id, "r1");
    assert_eq!(rules[0].text, "Always review rounds paused");
    assert!(rules[0].is_on);
    assert_eq!(rules[0].kind, Some(Kind::Remember));
    assert!(!rules[1].is_on);
    assert_eq!(rules[1].kind, Some(Kind::AskFirst));

    let rounds = parsed.into_rounds(5000);
    assert_eq!(rounds.len(), 2);
    assert!(rounds.iter().all(|round| round.paused), "all imported rounds must start paused");
    assert_eq!(rounds[0].schedule, Some(Schedule::Daily { hour: 9, minute: 30 }));
    assert_eq!(rounds[0].weekday, None);
    assert_eq!(rounds[0].run_in, RunPlace::Thread);
    assert_eq!(rounds[0].runner, None);
    assert_eq!(rounds[0].thread, None);
    assert_eq!(rounds[0].last, None);
    assert_eq!(rounds[0].failures, 0);
    assert!(rounds[0].result.is_empty());
    assert!(rounds[0].history.is_empty());
    assert_eq!(rounds[1].weekday, Some(Weekday::Friday));
    assert_eq!(rounds[1].minutes, 10080);
    assert_eq!(rounds[1].run_in, RunPlace::Chat);
}

#[test]
fn defaults_apply_for_rule_is_on_and_round_minutes() {
    let raw = json!({
        "version": 1,
        "name": "Minimal",
        "rules": [{"text": "Keep answers concise"}],
        "rounds": [{"name": "Check", "source": "usage", "run_in": "thread"}]
    })
    .to_string();
    let parsed = BotBundle::parse(&raw).unwrap();
    assert_eq!(parsed.rules, vec![BundleRule { text: "Keep answers concise".into(), is_on: true, kind: None }]);
    assert_eq!(
        parsed.rounds,
        vec![BundleRound {
            name: "Check".into(),
            source: Source::Usage,
            minutes: 60,
            schedule: None,
            weekday: None,
            run_in: RunPlace::Thread,
        }]
    );
}

#[test]
fn parse_rejects_invalid_bundles() {
    let oversized = "x".repeat(65537);
    let cases = [
        ("wrong version", json!({"version": 2, "name": "Scout"})),
        ("empty name", json!({"version": 1, "name": "   "})),
        ("empty rule text", json!({"version": 1, "name": "Scout", "rules": [{"text": " \n "}]})),
        ("uppercase skill name", json!({"version": 1, "name": "Scout", "skills": [{"name": "Bad-Name", "body": "Do work."}]})),
        ("invalid skill chars", json!({"version": 1, "name": "Scout", "skills": [{"name": "bad/name", "body": "Do work."}]})),
        ("empty skill name", json!({"version": 1, "name": "Scout", "skills": [{"name": "", "body": "Do work."}]})),
        (
            "duplicate skill name",
            json!({
                "version": 1,
                "name": "Scout",
                "skills": [
                    {"name": "audit", "body": "One."},
                    {"name": "audit", "body": "Two."}
                ]
            }),
        ),
        ("empty skill body", json!({"version": 1, "name": "Scout", "skills": [{"name": "audit", "body": "  "}]})),
        ("oversized skill body", json!({"version": 1, "name": "Scout", "skills": [{"name": "audit", "body": oversized}]})),
        (
            "invalid round minutes",
            json!({"version": 1, "name": "Scout", "rounds": [{"name": "Check", "source": "usage", "minutes": 0}]}),
        ),
        (
            "invalid round name",
            json!({"version": 1, "name": "Scout", "rounds": [{"name": " ", "source": "usage", "minutes": 60}]}),
        ),
        (
            "mismatched round schedule",
            json!({
                "version": 1,
                "name": "Scout",
                "rounds": [{"name": "Check", "source": "usage", "minutes": 60, "schedule": {"kind": "daily", "hour": 9, "minute": 0}}]
            }),
        ),
    ];

    for (label, value) in cases {
        let error = BotBundle::parse(&value.to_string()).expect_err(label);
        assert!(!error.is_empty(), "{label}");
    }
}

#[test]
fn broken_json_is_shown_where_it_breaks() {
    let quotes = "{\n  \"version\": 1,\n  \"name\": “Scout”\n}";
    assert_eq!(
        BotBundle::parse(quotes).unwrap_err(),
        "Invalid bot bundle JSON: expected value at line 3 column 11. Look near: \"name\": “Scout”"
    );
    let long = format!("{{\"version\": 1, \"job\": \"{}\", \"name\": “Scout”}}", "é".repeat(500));
    let error = BotBundle::parse(&long).unwrap_err();
    assert!(error.ends_with("éé\", \"name\": “Scout”}") && error.chars().count() < 150, "{error}");
    assert_eq!(BotBundle::parse("").unwrap_err(), "Invalid bot bundle JSON: EOF while parsing a value at line 1 column 0");
}

#[test]
fn example_schema_watcher_bundle_parses_and_converts() {
    let raw = include_str!("../../../docs/examples/schema-watcher.bot.json");
    let bundle = BotBundle::parse(raw).unwrap();
    assert_eq!(bundle.name, "Schema Watcher");
    assert_eq!(bundle.rules.len(), 3);
    assert_eq!(bundle.skills.len(), 1);
    assert_eq!(bundle.skills[0].name, "check-schema");
    let rounds = bundle.into_rounds(0);
    assert_eq!(rounds.len(), 1);
    assert!(rounds[0].paused);
}
