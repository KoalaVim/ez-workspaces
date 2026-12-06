//! Background jobs in the browser: a poller thread watches the job records,
//! session lists show them as rows, finished jobs are reported once.

use std::collections::HashSet;
use std::sync::mpsc::Sender;
use std::time::Duration;

use super::{App, Msg};
use crate::browser::domain::accept::shell_escape;
use crate::browser::domain::session_rows::merge_job_rows;
use crate::browser::domain::{Level as Severity, Row, RowKind};
use crate::browser::selector::{InteractiveSelector as _, SelectItem};
use crate::browser::tui::effects::Release as _;
use crate::browser::tui::event::Flow;
use crate::browser::tui::level::Level;
use crate::error::Result;
use crate::jobs::{self, Job, JobStatus};

/// How often the job records are read.
const POLL: Duration = Duration::from_millis(250);

/// Watch the job records and send [`Msg::Jobs`] whenever any of them changed
/// (status, stage, or a job appeared/vanished). Ends with the browser.
pub(super) fn start_poller(tx: Sender<Msg>) {
    let spawned = std::thread::Builder::new()
        .name("ez-jobs".into())
        .spawn(move || {
            let mut last: Option<Vec<(String, JobStatus, String)>> = None;
            loop {
                let list = jobs::list(None);
                let sig: Vec<_> = list
                    .iter()
                    .map(|j| (j.id.clone(), j.effective_status(), j.stage.clone()))
                    .collect();
                if last.as_ref() != Some(&sig) {
                    if tx.send(Msg::Jobs(list)).is_err() {
                        return;
                    }
                    last = Some(sig);
                }
                std::thread::sleep(POLL);
            }
        });
    if let Err(e) = spawned {
        log::warn!("tui: could not start the job poller: {e}");
    }
}

/// Jobs state kept by the app.
#[derive(Default)]
pub(super) struct Jobs {
    /// Unfinished (running or failed) jobs of every repo.
    pub list: Vec<Job>,
    /// Failed jobs already reported, so each failure is announced once.
    reported: HashSet<String>,
}

impl Jobs {
    pub(super) fn of_repo(&self, repo_id: &str) -> Vec<Job> {
        self.list
            .iter()
            .filter(|j| j.repo_id == repo_id)
            .cloned()
            .collect()
    }
}

impl App {
    /// Rows of a session list with this repo's job rows merged in.
    pub(super) fn with_job_rows(&self, level: &Level, rows: Vec<Row>) -> Vec<Row> {
        match (&level.repo, level.is_sessions()) {
            (Some(repo), true) => merge_job_rows(rows, &self.jobs.of_repo(&repo.id)),
            _ => rows,
        }
    }

    /// True while a job of the visible session list runs (spinner animates).
    pub(super) fn jobs_running(&self) -> bool {
        let level = self.nav.top();
        level.is_sessions()
            && level.list.rows().iter().any(|r| {
                matches!(&r.kind, RowKind::Job(j) if j.effective_status() == JobStatus::Running)
            })
    }

    /// New job records arrived from the poller.
    pub(super) fn on_jobs(&mut self, list: Vec<Job>) {
        let mut finished = false;
        let mut notices: Vec<(String, Severity)> = Vec::new();
        let mut open: Vec<Job> = Vec::new();
        for job in list {
            match job.effective_status() {
                JobStatus::Done => {
                    let text = if job.is_create() {
                        format!("{} is ready", job.session_name)
                    } else {
                        format!("{} deleted", job.session_name)
                    };
                    notices.push((text, Severity::Info));
                    jobs::remove(&job.id);
                    finished = true;
                }
                JobStatus::Failed => {
                    if self.jobs.reported.insert(job.id.clone()) {
                        notices.push((
                            format!(
                                "{} {} failed: {}",
                                job.session_name,
                                job.verb(),
                                job.failure_summary()
                            ),
                            Severity::Error,
                        ));
                    }
                    open.push(job);
                }
                JobStatus::Running => open.push(job),
            }
        }
        log::debug!("tui: jobs update: {} open, finished {finished}", open.len());
        self.jobs.list = open;
        if let Some((_, severity)) = notices.last() {
            let text: Vec<&str> = notices.iter().map(|(t, _)| t.as_str()).collect();
            self.notice = Some((text.join("  "), *severity));
        }
        if finished {
            // The new session row (or the deletion) comes from the store.
            self.refresh();
        } else {
            self.remerge_job_rows();
        }
    }

    /// Swap the job rows of every session list for the current ones.
    fn remerge_job_rows(&mut self) {
        let ids: Vec<u64> = self
            .nav
            .iter()
            .filter(|l| l.is_sessions())
            .map(|l| l.id)
            .collect();
        for id in ids {
            let Some(level) = self.nav.iter().find(|l| l.id == id) else {
                continue;
            };
            let rows = self.with_job_rows(level, level.list.rows().to_vec());
            let on_job = matches!(
                level.list.selected().map(|r| &r.kind),
                Some(RowKind::Job(_))
            );
            if let Some(level) = self.nav.iter_mut().find(|l| l.id == id) {
                level.list.set_rows(rows);
            }
            if on_job {
                // The preview shows the job log: let it re-render.
                self.data_gen += 1;
            }
        }
    }

    /// Enter on a job row: wait for a running one, offer log/dismiss for a failed one.
    pub(super) fn job_selected(&mut self, job: &Job) -> Result<Flow> {
        if job.effective_status() == JobStatus::Running {
            let verb = if job.is_create() {
                "created"
            } else {
                "deleted"
            };
            self.notice = Some((
                format!("{} is still being {verb}…", job.session_name),
                Severity::Warn,
            ));
            return Ok(Flow::Continue);
        }
        self.freeze_frame()?;
        let items = [
            SelectItem {
                display: "Show log".into(),
                value: "log".into(),
            },
            SelectItem {
                display: "Dismiss".into(),
                value: "dismiss".into(),
            },
        ];
        let prompt = format!("{} failed", job.session_name);
        match self.selector.select_one(&items, &prompt, None)? {
            Some(0) => self.show_job_log(job)?,
            Some(1) => self.dismiss_job(job),
            _ => {}
        }
        Ok(Flow::Continue)
    }

    /// Open the job log in the pager (the terminal is handed over meanwhile).
    fn show_job_log(&mut self, job: &Job) -> Result<()> {
        let path = job.log_path()?;
        let pager = std::env::var("PAGER")
            .ok()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| "less -R +G".into());
        let cmd = format!("{pager} {}", shell_escape(&path.to_string_lossy()));
        log::debug!("tui: showing job log with `{cmd}`");
        let mut result = Ok(());
        self.shared.run_released(&mut || {
            result = crate::plugin::runner::run_shell_commands(std::slice::from_ref(&cmd));
        })?;
        result
    }

    /// Forget a failed job and drop its row.
    pub(super) fn dismiss_job(&mut self, job: &Job) {
        log::debug!("tui: dismissing job {}", job.id);
        jobs::remove(&job.id);
        self.jobs.list.retain(|j| j.id != job.id);
        self.jobs.reported.remove(&job.id);
        self.remerge_job_rows();
    }
}
