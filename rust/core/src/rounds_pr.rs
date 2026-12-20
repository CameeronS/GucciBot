//! T3 Code's PR watch wakes a working agent. A report can only read the links and ask GitHub for their status.
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeSet, env, path::Path, process::Stdio};
use tokio::process::Command;

use crate::{
    client::find_program,
    connection::{T3Connection, place},
    orders::ThreadRef,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    pull_requests: Vec<Link>,
    next_cursor: Option<String>,
}
#[derive(Deserialize)]
struct Link {
    host: String,
    repository: String,
    number: u64,
    state: Option<String>,
}

pub async fn check(connection: &T3Connection, threads: &[ThreadRef]) -> Result<(String, Vec<String>, bool), &'static str> {
    let mut links = BTreeSet::new();
    for thread in threads {
        let mut args = place(thread.environment.as_deref(), json!({"threadId":thread.id}));
        loop {
            let page: Page = connection
                .call("list_thread_pull_requests", args.clone())
                .await
                .inspect_err(|error| log::warn!("Couldn't read the pull requests of a thread: {error}"))
                .map_err(|_| "Could not read T3 Code pull request links.")?;
            for link in page.pull_requests {
                if link.host == "github.com"
                    && link.repository.split('/').count() == 2
                    && link
                        .repository
                        .split('/')
                        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
                {
                    links.insert((link.repository, link.number, link.state));
                }
            }
            let Some(cursor) = page.next_cursor else { break };
            args["cursor"] = cursor.into();
        }
    }
    if links.is_empty() {
        return Ok(("No GitHub pull requests linked to this bot’s work.".into(), vec![], false));
    }
    let mut rows = vec![];
    let mut problem = false;
    let mut runs = vec![];
    for (repo, number, state) in links {
        let label = format!("{repo} #{number}");
        if let Some(state @ ("merged" | "closed")) = state.as_deref() {
            rows.push(format!("{label} {state}"));
            continue;
        }
        let gh = find_program(
            None,
            "GUCCIBOT_GH",
            if cfg!(windows) { &["gh.exe"] } else { &["gh"] },
            &[],
            &env::var_os("PATH").unwrap_or_default(),
        )
        .ok_or("Install GitHub CLI to check pull requests.")?;
        let data = read(&gh, &repo, number).await.map_err(|_| "Could not read pull requests. Check GitHub CLI sign-in.")?;
        let (status, issue) = describe(&data).map_err(|_| "GitHub did not return PR status.")?;
        rows.push(format!("{label} {status}"));
        problem |= issue;
        runs.push(data["headRefOid"].to_string());
        if let Some(reviews) = data["latestReviews"].as_array() {
            runs.extend(reviews.iter().map(|r| format!("{}:{}", r["submittedAt"], r["state"])));
        }
    }
    Ok((rows.join(". "), runs, problem))
}

async fn read(gh: &Path, repo: &str, number: u64) -> Result<Value, ()> {
    let mut command = Command::new(gh);
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    let output = command
        .args([
            "pr",
            "view",
            &number.to_string(),
            "--repo",
            &format!("github.com/{repo}"),
            "--json",
            "state,mergeable,reviewDecision,statusCheckRollup,headRefOid,latestReviews",
        ])
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|error| log::warn!("Couldn't run {}: {error}", gh.display()))?;
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr);
        log::warn!("{} ended with {}: {}", gh.display(), output.status, why.trim());
        return Err(());
    }
    serde_json::from_slice(&output.stdout).map_err(|error| log::warn!("GitHub CLI's answer can't be read: {error}"))
}

fn describe(data: &Value) -> Result<(String, bool), ()> {
    match data["state"].as_str() {
        Some("MERGED") => return Ok(("merged".into(), false)),
        Some("CLOSED") => return Ok(("closed".into(), false)),
        Some("OPEN") => {}
        _ => return Err(()),
    }
    let checks = data["statusCheckRollup"].as_array().ok_or(())?;
    let failed = checks
        .iter()
        .filter(|c| {
            matches!(
                c["conclusion"].as_str().or(c["state"].as_str()),
                Some("FAILURE" | "ERROR" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED")
            )
        })
        .count();
    let mut details = vec!["open".to_string()];
    if failed > 0 {
        details.push(format!("{failed} failed checks"))
    }
    if data["mergeable"] == "CONFLICTING" {
        details.push("merge conflict".into())
    }
    if data["reviewDecision"] == "CHANGES_REQUESTED" {
        details.push("changes requested".into())
    }
    let issue = details.len() > 1;
    if failed == 0 && !checks.is_empty() {
        let pending = checks.iter().any(|c| c["state"] == "PENDING" || c.get("status").is_some_and(|s| s != "COMPLETED"));
        details.push(if pending { "checks pending" } else { "checks finished" }.into());
    }
    if data["reviewDecision"] == "APPROVED" {
        details.push("approved".into())
    }
    if let Some(reviews) = data["latestReviews"].as_array().filter(|v| !v.is_empty()) {
        details.push(format!("{} reviews", reviews.len()))
    }
    Ok((details.join(", "), issue))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rounds_report_checks_conflicts_reviews_and_merge() {
        let data = json!({"state":"OPEN","mergeable":"CONFLICTING","reviewDecision":"CHANGES_REQUESTED","statusCheckRollup":[{"state":"FAILURE"},{"conclusion":"TIMED_OUT"}]});
        assert_eq!(describe(&data), Ok(("open, 2 failed checks, merge conflict, changes requested".into(), true)));
        assert_eq!(describe(&json!({"state":"MERGED"})), Ok(("merged".into(), false)));
        assert!(describe(&Value::Null).is_err());
    }
}
