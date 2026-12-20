use std::{fs, io, path::Path};

use guccibot_core::place;
use jiff::{Timestamp, tz::TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    instance_id: String,
    name: String,
    checked_at: Option<Timestamp>,
    note: Option<&'static str>,
    windows: Vec<Window>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    label: String,
    used_percent: f64,
    window_duration_mins: Option<u32>,
    resets_at: Option<Timestamp>,
}

#[tauri::command]
pub async fn usage() -> Result<Vec<Provider>, &'static str> {
    reports(&place::t3_home()).await
}

async fn reports(home: &Path) -> Result<Vec<Provider>, &'static str> {
    const ERROR: &str = "Couldn’t read T3 Code usage.";
    let folder = home.join("caches");
    tokio::task::spawn_blocking(move || read(&folder)).await.map_err(|_| ERROR)?.map_err(|_| ERROR)
}

pub struct Snapshot {
    pub text: String,
    pub low: Vec<String>,
}

pub async fn snapshot(home: &Path) -> Snapshot {
    match reports(home).await {
        Ok(reports) => summarize(&reports, Timestamp::now()),
        Err(message) => Snapshot { text: message.into(), low: vec![] },
    }
}

fn percentages(used: f64) -> (String, String) {
    if used > 0.0 && used < 0.1 {
        ("less than 0.1%".into(), "over 99.9%".into())
    } else if used > 99.9 && used < 100.0 {
        ("over 99.9%".into(), "less than 0.1%".into())
    } else {
        let tenths = (used * 10.0).round();
        (format!("{}%", tenths / 10.0), format!("{}%", (1000.0 - tenths) / 10.0))
    }
}

fn summarize(reports: &[Provider], now: Timestamp) -> Snapshot {
    let zone = TimeZone::system();
    let local = |time: Timestamp| time.to_zoned_datetime(zone.clone()).strftime("%Y-%m-%d %H:%M").to_string();
    let mut lines = vec![];
    let mut low = vec![];
    for (id, name) in [("claudeAgent", "Claude"), ("codex", "Codex")] {
        let Some(report) = reports.iter().find(|p| p.instance_id == id) else {
            lines.push(format!("{name} usage unavailable."));
            continue;
        };
        let checked =
            report.checked_at.map_or_else(|| "check time unavailable".into(), |t| format!("checked {} local time", local(t)));
        lines.push(format!("{name}, {checked}."));
        if let Some(note) = report.note {
            lines.push(note.into());
        }
        for window in &report.windows {
            let label = match window.label.trim().to_ascii_lowercase().as_str() {
                "session" | "5h" | "5 hours" | "5-hour" => "Session",
                "weekly" | "7d" | "7 days" | "7-day" => "Weekly",
                "daily" => "Daily",
                "monthly" => "Monthly",
                "fable" | "weekly (fable)" => "Fable",
                "sonnet" | "weekly (sonnet)" => "Sonnet",
                "opus" | "weekly (opus)" => "Opus",
                _ => "Other limit",
            };
            let reset = match window.resets_at {
                Some(t) if t <= now => {
                    lines.push(format!("{label} expired {}.", local(t)));
                    continue;
                }
                Some(t) => format!("resets {}", local(t)),
                None => "reset time unavailable".into(),
            };
            let duration = window.window_duration_mins.unwrap_or_default();
            let span = match duration {
                0 => String::new(),
                n if n % 1440 == 0 => format!(" ({} days)", n / 1440),
                n if n % 60 == 0 => format!(" ({} hours)", n / 60),
                n => format!(" ({n} minutes)"),
            };
            let (used, left) = percentages(window.used_percent);
            lines.push(format!("{label}{span}, {used} used, {left} left, {reset}."));
            if window.used_percent >= 90.0 {
                low.push(format!("{name}/{label}/{duration}"));
            }
        }
    }
    Snapshot { text: lines.join("\n"), low }
}

fn read(folder: &Path) -> io::Result<Vec<Provider>> {
    let files = match fs::read_dir(folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        result => result?,
    };
    let mut providers = Vec::new();
    for file in files.flatten() {
        let path = file.path();
        if path.extension().is_some_and(|ext| ext == "json")
            && file.file_type().is_ok_and(|kind| kind.is_file())
            && let Ok(bytes) = fs::read(path)
            && let Some(provider) = provider(&bytes)
        {
            providers.push(provider);
        }
    }
    providers.sort_by(|a, b| a.name.cmp(&b.name).then(a.instance_id.cmp(&b.instance_id)));
    Ok(providers)
}

fn provider(bytes: &[u8]) -> Option<Provider> {
    let cache: Value = serde_json::from_slice(bytes).ok()?;
    let id = cache["instanceId"].as_str()?.trim();
    if id.is_empty() || cache["enabled"] != true {
        return None;
    }
    let name = cache["displayName"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(id);
    let limits = &cache["usageLimits"];
    let checked_at = limits["checkedAt"].as_str().and_then(|date| date.parse().ok());
    let mut windows = Vec::new();
    let note = if limits["needsUsageAccess"] == true {
        Some("Allow usage access in T3 Code.")
    } else if limits["unavailable"]["reason"] == "unsupported" {
        Some("This provider doesn’t report usage.")
    } else if !limits["unavailable"].is_null() {
        Some("T3 Code couldn’t check usage.")
    } else if limits.is_null() {
        Some("No usage data available from T3 Code.")
    } else if checked_at.is_none() {
        Some("Missing or invalid check time.")
    } else {
        let rows = limits["windows"].as_array().map(Vec::as_slice).unwrap_or_default();
        for value in rows {
            if let Ok(window) = Window::deserialize(value)
                && (0.0..=100.0).contains(&window.used_percent)
                && !window.label.trim().is_empty()
            {
                windows.push(window);
            }
        }
        if limits["zeroSpendCap"] == true {
            Some("The spending limit is zero.")
        } else if windows.is_empty() {
            Some("No usage limits available.")
        } else {
            (windows.len() != rows.len()).then_some("Some limits couldn’t be read.")
        }
    };
    Some(Provider { instance_id: id.into(), name: name.into(), checked_at, note, windows })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bot_usage_only_reports_known_providers_and_safe_fields_for_current_limits() {
        let report = provider(
            br#"{
            "instanceId":"claudeAgent","displayName":"private","enabled":true,
            "usageLimits":{"checkedAt":"2026-03-04T08:30:00Z","credentialFingerprint":"private","windows":[
                {"label":"Weekly","usedPercent":94,"resetsAt":"2026-03-04T09:00:00Z"},
                {"label":"Session","usedPercent":90,"windowDurationMins":300,"resetsAt":"2026-03-04T10:00:00Z"},
                {"label":"private","usedPercent":0.01},
                {"label":"Weekly (Sonnet)","usedPercent":99.9},
                {"label":"Fable","usedPercent":99.99},
                {"label":"Broken","usedPercent":101}
            ]}
        }"#,
        )
        .unwrap();
        let custom = provider(
            br#"{
            "instanceId":"private","displayName":"Codex","enabled":true,
            "usageLimits":{"checkedAt":"2026-03-04T08:30:00Z","windows":[{"label":"Session","usedPercent":97}]}
        }"#,
        )
        .unwrap();
        let snapshot = summarize(&[report, custom], "2026-03-04T09:00:00Z".parse().unwrap());
        for expected in [
            "Claude, checked",
            "Weekly expired",
            "Session (5 hours), 90% used, 10% left, resets",
            "Other limit, less than 0.1% used, over 99.9% left, reset time unavailable",
            "Sonnet, 99.9% used, 0.1% left",
            "Fable, over 99.9% used, less than 0.1% left",
            "Some limits",
            "Codex usage unavailable",
        ] {
            assert!(snapshot.text.contains(expected), "{}", snapshot.text);
        }
        for hidden in ["94%", "97%", "private", "claudeAgent", "Broken"] {
            assert!(!snapshot.text.contains(hidden));
        }
        assert_eq!(snapshot.low, ["Claude/Session/300", "Claude/Sonnet/0", "Claude/Fable/0"]);
    }

    #[test]
    fn only_enabled_providers_and_public_usage_fields_reach_the_window() {
        let folder = tempfile::tempdir().unwrap();
        let save = |file: &str, data: &str| fs::write(folder.path().join(file), data).unwrap();
        save("unrelated.json", r#"{"enabled":true}"#);
        save("broken.json", "{");
        save("off.json", r#"{"enabled":false,"instanceId":"off"}"#);
        save("other.txt", r#"{"enabled":true,"instanceId":"other"}"#);
        save(
            "on.json",
            r#"{
            "enabled":true,"instanceId":"custom","displayName":"Example","auth":{"email":"private"},
            "checkedAt":"2026-03-04T10:00:00Z","usageLimits":{
                "credentialFingerprint":"private","checkedAt":"2026-03-04T08:00:00Z","windows":[
                    {"label":"Session","usedPercent":0.5,"windowDurationMins":300,"resetsAt":"2026-03-04T11:00:00Z"},
                    {"label":"Invalid","usedPercent":101},
                    {"label":"Broken","usedPercent":"0"},
                    {"label":"Weekly","usedPercent":100}
                ]
            }}"#,
        );
        let result = serde_json::to_value(read(folder.path()).unwrap()).unwrap();
        assert_eq!(
            result,
            json!([{
                "instanceId":"custom","name":"Example","checkedAt":"2026-03-04T08:00:00Z","note":"Some limits couldn’t be read.",
                "windows":[
                    {"label":"Session","usedPercent":0.5,"windowDurationMins":300,"resetsAt":"2026-03-04T11:00:00Z"},
                    {"label":"Weekly","usedPercent":100.0,"windowDurationMins":null,"resetsAt":null}
                ]
            }])
        );
    }

    #[test]
    fn a_provider_check_never_dates_usage_and_a_reread_picks_up_new_limits() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("codex.json");
        let mut data = json!({
            "instanceId":"codex","enabled":true,"checkedAt":"2026-03-04T08:00:00Z",
            "usageLimits":{"windows":[{"label":"Weekly","usedPercent":0}]}
        });
        for missing in [Value::Null, json!("invalid")] {
            data["usageLimits"]["checkedAt"] = missing;
            fs::write(&file, data.to_string()).unwrap();
            let reports = read(folder.path()).unwrap();
            assert!(reports[0].checked_at.is_none());
            assert!(reports[0].windows.is_empty());
            assert!(reports[0].note.is_some());
        }
        data["usageLimits"]["checkedAt"] = json!("2026-03-04T08:30:00Z");
        fs::write(&file, data.to_string()).unwrap();
        let reports = read(folder.path()).unwrap();
        assert_eq!(reports[0].windows[0].used_percent, 0.0);
        assert!(reports[0].note.is_none());
    }

    #[test]
    fn failed_checks_never_expose_the_message_or_old_percentages() {
        let report = provider(
            br#"{"enabled":true,"instanceId":"one","usageLimits":{
            "checkedAt":"2026-03-04T08:00:00Z","unavailable":{"reason":"probeFailed","message":"private"},
            "windows":[{"label":"Session","usedPercent":0}]}}"#,
        )
        .unwrap();
        assert_eq!(report.name, "one");
        assert!(report.note.is_some());
        assert!(report.windows.is_empty());
        assert!(!serde_json::to_string(&report).unwrap().contains("private"));
    }
}
