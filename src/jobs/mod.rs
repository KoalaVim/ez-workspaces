//! Background jobs: session create/delete hook work that runs in a detached
//! `ez job run <id>` process, so it neither freezes the browser nor depends
//! on it staying open.
//!
//! A job is a JSON record at `<data_dir>/jobs/<id>.json` (plus `<id>.log`
//! with the process's stdout/stderr). The job process is the only writer of
//! its record while it runs; browsers read the records to draw placeholder
//! rows, and remove them once a finished job has been reported (done) or
//! dismissed (failed).

mod run;

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::{EzError, Result};
use crate::paths;
use crate::session::model::Session;

pub use run::run;

/// What a job does.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum JobKind {
    /// Run `OnSessionCreate` for a prepared (not yet saved) session, save it,
    /// then run the `on_create` bind (unless it is `cd`/`none`).
    Create {
        session: Box<Session>,
        /// `on_create` to use instead of the configured one (CLI `--on-create`).
        #[serde(default)]
        on_create: Option<String>,
    },
    /// Run `OnSessionDelete` for sessions whose records are already removed
    /// (deepest first), then their post-exit commands inline.
    Delete { sessions: Vec<Session> },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Running,
    Done,
    Failed,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Job {
    pub id: String,
    pub repo_id: String,
    /// The session being created or deleted (for display and placement).
    pub session_id: String,
    pub session_name: String,
    pub parent_id: Option<String>,
    pub kind: JobKind,
    pub status: JobStatus,
    /// Latest progress line ("kv: forking env: main → blink...").
    #[serde(default)]
    pub stage: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub pid: Option<u32>,
    pub started_at: DateTime<Utc>,
    #[serde(default)]
    pub finished_at: Option<DateTime<Utc>>,
}

impl Job {
    pub fn new(repo_id: &str, session: &Session, kind: JobKind) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            repo_id: repo_id.to_string(),
            session_id: session.id.clone(),
            session_name: session.name.clone(),
            parent_id: session.parent_id.clone(),
            kind,
            status: JobStatus::Running,
            stage: String::new(),
            error: None,
            pid: None,
            started_at: Utc::now(),
            finished_at: None,
        }
    }

    pub fn is_create(&self) -> bool {
        matches!(self.kind, JobKind::Create { .. })
    }

    /// The status as seen from outside: a running record whose process is
    /// gone (crash, kill, reboot) counts as failed.
    pub fn effective_status(&self) -> JobStatus {
        match (self.status, self.pid) {
            (JobStatus::Running, Some(pid)) if !crate::daemon::is_process_alive(pid) => {
                JobStatus::Failed
            }
            (status, _) => status,
        }
    }

    /// Error text for a failed job (including one whose process died).
    pub fn failure(&self) -> String {
        self.error
            .clone()
            .unwrap_or_else(|| "job process exited unexpectedly".to_string())
    }

    /// One line for a failed job: the last thing the failing plugin said
    /// (its stderr ends the error text), else the error itself. git's
    /// trailing `hint:` lines are advice, not the error, so they are skipped.
    pub fn failure_summary(&self) -> String {
        let full = self.failure();
        let last = full
            .lines()
            .map(str::trim)
            .rfind(|l| !l.is_empty() && !l.starts_with("hint:"))
            .unwrap_or_default();
        let last = last.strip_prefix("stderr:").map(str::trim).unwrap_or(last);
        if last.is_empty() {
            full
        } else {
            last.to_string()
        }
    }

    pub fn log_path(&self) -> Result<PathBuf> {
        log_path(&self.id)
    }
}

/// `ez job list`: every job record, oldest first. A failed job's `error` is its
/// one-line summary; `status` is the effective one (a dead running job is failed).
/// The JSON also names the folder the records live in, so a caller can watch it.
pub fn print_list(json: bool) -> Result<()> {
    use colored::Colorize;
    let mut jobs = list(None);
    jobs.sort_by_key(|j| j.started_at);
    if json {
        let repos = crate::repo::store::load_index().ok();
        let items: Vec<serde_json::Value> = jobs
            .iter()
            .map(|j| {
                let status = j.effective_status();
                // The session's checkout once its create has saved it (null before, and for deletes).
                let path = crate::session::store::load_sessions(&j.repo_id)
                    .ok()
                    .and_then(|t| t.find_by_id(&j.session_id).and_then(|s| s.path.clone()));
                serde_json::json!({
                    "id": j.id,
                    "repo_id": j.repo_id,
                    "repo_path": repos
                        .as_ref()
                        .and_then(|i| i.find_by_name_or_id(&j.repo_id))
                        .map(|r| r.path.display().to_string()),
                    "path": path.map(|p| p.display().to_string()),
                    "session_name": j.session_name,
                    "kind": if j.is_create() { "create" } else { "delete" },
                    "status": status,
                    "stage": j.stage,
                    "error": (status == JobStatus::Failed).then(|| j.failure_summary()),
                    "log": j.log_path().ok().map(|p| p.display().to_string()),
                    "started_at": j.started_at,
                    "finished_at": j.finished_at,
                })
            })
            .collect();
        let out = serde_json::json!({ "dir": jobs_dir()?.display().to_string(), "jobs": items });
        println!(
            "{}",
            serde_json::to_string_pretty(&out).unwrap_or_else(|_| "{}".into())
        );
        return Ok(());
    }
    if jobs.is_empty() {
        println!("{}", "No background jobs.".dimmed());
    }
    for j in &jobs {
        let kind = if j.is_create() { "create" } else { "delete" };
        let status = match j.effective_status() {
            JobStatus::Running => "running".yellow(),
            JobStatus::Done => "done".green(),
            JobStatus::Failed => "failed".red(),
        };
        println!(
            "{status} {kind} {} {}",
            j.session_name.bold(),
            j.repo_id.dimmed()
        );
        if j.effective_status() == JobStatus::Failed {
            println!("  {}", j.failure_summary().red());
        }
    }
    Ok(())
}

fn jobs_dir() -> Result<PathBuf> {
    Ok(paths::data_dir()?.join("jobs"))
}

fn record_path(id: &str) -> Result<PathBuf> {
    Ok(jobs_dir()?.join(format!("{id}.json")))
}

pub fn log_path(id: &str) -> Result<PathBuf> {
    Ok(jobs_dir()?.join(format!("{id}.log")))
}

/// Write the record atomically (readers never see a torn file).
pub fn save(job: &Job) -> Result<()> {
    save_in(&jobs_dir()?, job)
}

fn save_in(dir: &std::path::Path, job: &Job) -> Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(format!("{}.json", job.id));
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    fs::write(&tmp, serde_json::to_vec_pretty(job)?)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn load(id: &str) -> Result<Job> {
    let path = record_path(id)?;
    let bytes = fs::read(&path).map_err(|e| EzError::Config(format!("job {id}: {e}")))?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// All job records, oldest first; `repo_id` narrows them to one repo.
pub fn list(repo_id: Option<&str>) -> Vec<Job> {
    match jobs_dir() {
        Ok(dir) => list_in(&dir, repo_id),
        Err(_) => Vec::new(),
    }
}

fn list_in(dir: &std::path::Path, repo_id: Option<&str>) -> Vec<Job> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut jobs: Vec<Job> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| serde_json::from_slice::<Job>(&fs::read(p).ok()?).ok())
        .filter(|j| repo_id.is_none_or(|r| j.repo_id == r))
        .collect();
    jobs.sort_by_key(|j| j.started_at);
    jobs
}

/// Forget a finished job: remove its record and log.
pub fn remove(id: &str) {
    for path in [record_path(id), log_path(id)].into_iter().flatten() {
        let _ = fs::remove_file(path);
    }
}

/// Names of sessions that running create jobs of `repo_id` will add.
pub fn pending_names(repo_id: &str) -> Vec<String> {
    running_create_names(list(Some(repo_id)))
}

fn running_create_names(jobs: Vec<Job>) -> Vec<String> {
    jobs.into_iter()
        .filter(|j| j.is_create() && j.effective_status() == JobStatus::Running)
        .map(|j| j.session_name)
        .collect()
}

/// Save `job` and start `ez job run <id>` detached from this process (own
/// session, no terminal), with output going to the job log.
pub fn spawn(job: &Job) -> Result<()> {
    save(job)?;
    let log = fs::File::create(job.log_path()?)?;
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    if std::env::var_os("EZ_DEBUG").is_some() {
        cmd.arg("--debug");
    }
    cmd.args(["job", "run", &job.id])
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        // The browser's own wrapper files must not be touched by the job.
        .env_remove("EZ_CD_FILE")
        .env_remove("EZ_POST_CMD_FILE");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid is async-signal-safe; called between fork and exec.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    let mut child = cmd.spawn()?;
    log::debug!(
        "jobs: spawned job {} ({:?} '{}') as pid {}",
        job.id,
        job.kind_label(),
        job.session_name,
        child.id()
    );
    // Reap the child if it ends while this process is still alive (no zombie).
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

impl Job {
    /// "create" / "delete", for messages.
    pub fn verb(&self) -> &'static str {
        self.kind_label()
    }

    fn kind_label(&self) -> &'static str {
        match self.kind {
            JobKind::Create { .. } => "create",
            JobKind::Delete { .. } => "delete",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn session(name: &str) -> Session {
        Session {
            id: format!("id-{name}"),
            name: name.into(),
            parent_id: Some("root".into()),
            path: None,
            env: HashMap::new(),
            plugin_state: HashMap::new(),
            labels: Vec::new(),
            created_at: Utc::now(),
            is_default: false,
            bare: false,
            last_accessed: None,
        }
    }

    #[test]
    fn records_round_trip_and_filter_by_repo() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();

        let s = session("blink");
        let a = Job::new(
            "repo-a",
            &s,
            JobKind::Create {
                session: Box::new(s.clone()),
                on_create: None,
            },
        );
        let b = Job::new(
            "repo-b",
            &s,
            JobKind::Delete {
                sessions: vec![s.clone()],
            },
        );
        save_in(dir, &a).unwrap();
        save_in(dir, &b).unwrap();

        assert_eq!(list_in(dir, None).len(), 2);
        let only_a = list_in(dir, Some("repo-a"));
        assert_eq!(only_a.len(), 1);
        assert_eq!(only_a[0].session_name, "blink");
        assert!(only_a[0].is_create());
        assert_eq!(running_create_names(only_a), vec!["blink".to_string()]);
        assert!(
            running_create_names(list_in(dir, Some("repo-b"))).is_empty(),
            "delete jobs add no names"
        );
    }

    #[test]
    fn failure_summary_prefers_the_plugin_last_words() {
        let s = session("x");
        let mut job = Job::new("r", &s, JobKind::Delete { sessions: vec![] });
        job.error = Some(
            "Plugin 'kv' failed: exited with status 1\n  stderr: step one\nboom: cannot fork"
                .into(),
        );
        assert_eq!(job.failure_summary(), "boom: cannot fork");
        job.error = Some("Plugin 'kv' timed out after 30s".into());
        assert_eq!(job.failure_summary(), "Plugin 'kv' timed out after 30s");
        job.error = None;
        assert_eq!(job.failure_summary(), "job process exited unexpectedly");
        job.error = Some(
            "Plugin 'git-worktree' failed: Preparing worktree\nfatal: 'a..b' is not a valid branch name\nhint: See 'git help check-ref-format'\nhint: Disable this message"
                .into(),
        );
        assert_eq!(
            job.failure_summary(),
            "fatal: 'a..b' is not a valid branch name"
        );
    }

    #[test]
    fn dead_process_counts_as_failed() {
        let s = session("x");
        let mut job = Job::new("r", &s, JobKind::Delete { sessions: vec![] });
        job.pid = Some(i32::MAX as u32);
        assert_eq!(job.effective_status(), JobStatus::Failed);
        job.pid = Some(std::process::id());
        assert_eq!(job.effective_status(), JobStatus::Running);
    }
}
