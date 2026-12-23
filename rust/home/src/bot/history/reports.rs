use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::PathBuf,
};

use guccibot_core::{
    brain::{Kind, PAGE_BYTES, PAGE_TURNS},
    handoff::in_order,
    rounds::{Round, Source},
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{Bots, Earlier, Line, Setup, State, write_whole};
use crate::view::View;

const MAX_UNSEEN_REPORTS: usize = 10;
const MAX_UNSEEN_BYTES: usize = 12_000;

#[derive(Serialize, Deserialize)]
struct Seen {
    thread: String,
    offset: u64,
}

#[derive(Serialize, Deserialize)]
struct Report {
    at: Timestamp,
    name: String,
    text: String,
}

impl Report {
    fn line(self, last: &mut u64) -> Line {
        *last += 1;
        Line {
            id: *last,
            created_at: Some(self.at.to_string()),
            kind: Kind::News(self.name),
            text: self.text,
            image_count: 0,
            images: vec![],
        }
    }
}

impl Setup {
    pub(in crate::bot) fn reports(&self, id: &str) -> PathBuf {
        self.support.join("rounds").join(format!("{id}.jsonl"))
    }

    pub(in crate::bot) fn seen(&self, id: &str) -> PathBuf {
        self.support.join("rounds").join(format!("{id}.seen"))
    }

    pub(in crate::bot) fn forget_reports(&self, id: &str) {
        _ = fs::remove_file(self.reports(id));
        _ = fs::remove_file(self.seen(id));
    }

    pub(in crate::bot) fn unseen_reports(&self, id: &str, thread: Option<&str>) -> (Vec<String>, u64) {
        let Ok(mut file) = File::open(self.reports(id)) else { return (vec![], 0) };
        let Ok(meta) = file.metadata() else { return (vec![], 0) };
        let file_len = meta.len();
        if file_len == 0 {
            return (vec![], 0);
        }
        let seen = fs::read(self.seen(id)).ok().and_then(|data| serde_json::from_slice::<Seen>(&data).ok());
        let (start, skip_first) = match seen {
            Some(seen) if thread.is_some_and(|t| t == seen.thread) && seen.offset <= file_len => {
                if seen.offset == file_len {
                    return (vec![], 0);
                }
                (seen.offset, false)
            }
            _ => {
                let start = file_len.saturating_sub(PAGE_BYTES as u64);
                (start, start > 0)
            }
        };
        if file.seek(SeekFrom::Start(start)).is_err() {
            return (vec![], 0);
        }
        let mut data = vec![0; (file_len - start) as usize];
        if file.read_exact(&mut data).is_err() {
            return (vec![], 0);
        }
        let mut rows = data.split_inclusive(|&byte| byte == b'\n');
        if skip_first {
            rows.next();
        }
        let mut picked = vec![];
        let mut bytes = 0usize;
        for row in rows.rev() {
            let Ok(report) = serde_json::from_slice::<Report>(row) else { continue };
            let formatted = format!("- {} | {}\n{}", report.at, report.name, report.text);
            let next_bytes = bytes + formatted.len() + if picked.is_empty() { 0 } else { 2 };
            if !picked.is_empty() && (picked.len() == MAX_UNSEEN_REPORTS || next_bytes > MAX_UNSEEN_BYTES) {
                break;
            }
            bytes = next_bytes;
            picked.push(formatted);
        }
        picked.reverse();
        (picked, file_len)
    }

    pub(in crate::bot) fn mark_reports_seen(&self, id: &str, thread: &str, offset: u64) {
        if let Ok(data) = serde_json::to_vec(&Seen { thread: thread.into(), offset })
            && let Err(error) = write_whole(&self.seen(id), &data)
        {
            log::warn!("Couldn’t save seen round reports: {error}");
        }
    }

    fn append_report(&self, id: &str, report: &Report) -> io::Result<()> {
        fs::create_dir_all(self.support.join("rounds"))?;
        let mut data = serde_json::to_vec(report)?;
        data.push(b'\n');
        OpenOptions::new().create(true).append(true).open(self.reports(id))?.write_all(&data)
    }
}

/// The reports of a bot from two homes, one of which began with a copy of the other's.
#[cfg(feature = "direct")]
pub(in crate::bot) fn unite(here: &str, there: &str) -> String {
    if there.starts_with(here) {
        return there.into();
    }
    let known: std::collections::HashSet<_> = here.lines().collect();
    let mut all: Vec<_> = here.lines().chain(there.lines().filter(|line| !known.contains(line))).collect();
    let when = |line: &&str| serde_json::from_str::<Report>(line).ok().map(|report| report.at);
    all.sort_by_cached_key(when);
    all.into_iter().map(|line| format!("{line}\n")).collect()
}

impl Bots {
    pub(in crate::bot) fn record_round(&self, id: &str, round: &Round, failed: bool) {
        let action = match &round.source {
            Source::Activity => "Bot activity",
            Source::PullRequests => "Linked pull requests",
            Source::Watched => "Watched threads",
            Source::Usage => "Plan usage",
            Source::Task(task) => task,
        };
        let status = if failed { "Round failed" } else { "Round" };
        let mut text = round.result.chars().take(4000).collect::<String>();
        if round.result.chars().nth(4000).is_some() {
            text.push('…');
        }
        if failed && let Some(attempt) = round.history.first() {
            let recent = attempt.diagnostics.iter().rev().take(4).rev().cloned().collect::<Vec<_>>();
            text.push_str(&format!("\n\nOutcome: {:?}", attempt.outcome));
            if !recent.is_empty() {
                text.push_str(&format!("\nRecent activity: {}", recent.join(" · ")));
            }
        }
        let report = Report {
            at: round.last.and_then(|ms| Timestamp::from_millisecond(ms).ok()).unwrap_or_else(Timestamp::now),
            name: format!("{status} · {}", round.name),
            text: format!("{action}\n\n{text}"),
        };
        let state = &mut *self.change();
        if let Err(error) = self.setup.append_report(id, &report) {
            self.problem_everywhere(format!("Couldn’t save the round report in chat. {error}"));
        }
        if let Some(reports) = state.chats.get_mut(id).and_then(|chat| chat.pages.reports.as_mut()) {
            reports.lines.push(report.line(&mut state.last_line));
        }
    }
}

#[derive(Default)]
pub(super) struct Reports {
    lines: Vec<Line>,
    before: u64,
}

impl Reports {
    pub(super) fn earlier(&self) -> Option<Earlier> {
        (self.before > 0).then_some(Earlier::Ready)
    }

    pub(super) fn load_earlier(&mut self, setup: &Setup, id: &str, last: &mut u64) {
        if self.before > 0
            && let Err(error) = self.read(setup, id, last, Some(self.before))
        {
            log::warn!("Couldn’t load earlier round reports: {error}");
        }
    }

    fn read(&mut self, setup: &Setup, id: &str, last: &mut u64, before: Option<u64>) -> io::Result<()> {
        let mut file = File::open(setup.reports(id))?;
        let end = before.unwrap_or(file.metadata()?.len());
        let start = end.saturating_sub(PAGE_BYTES as u64);
        file.seek(SeekFrom::Start(start))?;
        let mut data = vec![0; (end - start) as usize];
        file.read_exact(&mut data)?;
        let mut earlier = vec![];
        let mut offset = end;
        for row in data.split_inclusive(|&byte| byte == b'\n').rev() {
            if offset - row.len() as u64 == start && start > 0 {
                break;
            }
            offset -= row.len() as u64;
            if let Ok(report) = serde_json::from_slice::<Report>(row) {
                earlier.push(report.line(last));
                if earlier.len() == PAGE_TURNS {
                    break;
                }
            }
        }
        // A corrupt line can span a whole page. Skip that fragment so Load earlier still advances.
        self.before = if offset == end { start } else { offset };
        self.lines.splice(..0, earlier.into_iter().rev());
        Ok(())
    }
}

impl State {
    pub(in crate::bot) fn show_reports(&mut self, setup: &Setup, view: &mut View) {
        let id = view.shown().id.clone();
        let Some(lines) = view.shown_lines() else { return };
        let reports = self.chats.entry(id.clone()).or_default().pages.reports.get_or_insert_with(|| {
            let mut reports = Reports::default();
            if let Err(error) = reports.read(setup, &id, &mut self.last_line, None)
                && error.kind() != io::ErrorKind::NotFound
            {
                log::warn!("Couldn’t load round reports: {error}");
            }
            reports
        });
        if !reports.lines.is_empty() {
            let dated = |line: Line| (line.created_at.clone(), line);
            *lines = in_order(vec![lines.drain(..).map(dated).collect(), reports.lines.iter().cloned().map(dated).collect()]);
            view.round_history = reports
                .lines
                .iter()
                .rev()
                .take(20)
                .filter_map(|line| {
                    let Kind::News(task) = &line.kind else { return None };
                    Some(crate::view::RoundReport {
                        when: line.created_at.clone()?,
                        task: task.clone(),
                        result: line.text.clone(),
                    })
                })
                .collect();
        }
    }
}
