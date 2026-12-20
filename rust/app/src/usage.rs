use std::{fs, io, path::Path};

use guccibot_core::place;
use jiff::Timestamp;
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
    const ERROR: &str = "Couldn’t read T3 Code usage.";
    tauri::async_runtime::spawn_blocking(|| read(&place::t3_home().join("caches"))).await.map_err(|_| ERROR)?.map_err(|_| ERROR)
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
