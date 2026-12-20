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

use super::{Bots, Earlier, Line, Setup, State};
use crate::view::View;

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
    fn reports(&self, id: &str) -> PathBuf {
        self.support.join("rounds").join(format!("{id}.jsonl"))
    }

    pub(in crate::bot) fn forget_reports(&self, id: &str) {
        _ = fs::remove_file(self.reports(id));
    }

    fn append_report(&self, id: &str, report: &Report) -> io::Result<()> {
        fs::create_dir_all(self.support.join("rounds"))?;
        let mut data = serde_json::to_vec(report)?;
        data.push(b'\n');
        OpenOptions::new().create(true).append(true).open(self.reports(id))?.write_all(&data)
    }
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
        let report = Report {
            at: round.last.and_then(|ms| Timestamp::from_millisecond(ms).ok()).unwrap_or_else(Timestamp::now),
            name: format!("{status} · {}", round.name),
            text: format!("{action}\n\n{text}"),
        };
        let state = &mut *self.change();
        if let Err(error) = self.setup.append_report(id, &report) {
            state.view.problem = Some(format!("Couldn’t save the round report in chat. {error}"));
        }
        if let Some(reports) = state.pages.get_mut(id).and_then(|pages| pages.reports.as_mut()) {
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
        let Some(lines) = view.lines_for(&id) else { return };
        let reports = self.pages.entry(id.clone()).or_default().reports.get_or_insert_with(|| {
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
