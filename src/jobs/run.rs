//! The job process (`ez job run <id>`): does the slow work of one job and
//! keeps its record up to date.

use std::sync::{Arc, Mutex};

use chrono::Utc;

use super::{load, save, Job, JobKind, JobStatus};
use crate::browser::domain::accept::{find_enter_bind, on_create_is_noop};
use crate::error::{EzError, Result};
use crate::plugin::{self, runner, BindTarget};
use crate::repo;
use crate::repo::model::RepoEntry;
use crate::session;
use crate::session::model::Session;

/// Run job `id` to completion. The outcome is recorded in the job record;
/// the return value only reflects failures to read or write that record.
pub fn run(id: &str) -> Result<()> {
    let mut job = load(id)?;
    job.pid = Some(std::process::id());
    job.status = JobStatus::Running;
    save(&job)?;
    log::debug!(
        "job {id}: started ({} '{}')",
        job.kind_label(),
        job.session_name
    );

    // Publish plugin progress to the record, throttled to real changes.
    let shared = Arc::new(Mutex::new(job.clone()));
    {
        let shared = Arc::clone(&shared);
        plugin::progress::set_sink(move |line| {
            let mut job = shared.lock().unwrap();
            if job.stage != line {
                job.stage = line.to_string();
                let _ = save(&job);
            }
        });
    }

    let outcome = execute(&job);
    let mut job = shared.lock().unwrap().clone();
    job.finished_at = Some(Utc::now());
    match outcome {
        Ok(()) => {
            job.status = JobStatus::Done;
            job.stage = String::new();
            eprintln!("job done");
        }
        Err(e) => {
            job.status = JobStatus::Failed;
            job.error = Some(e.to_string());
            eprintln!("job failed: {e}");
        }
    }
    log::debug!("job {id}: finished {:?} {:?}", job.status, job.error);
    save(&job)
}

fn execute(job: &Job) -> Result<()> {
    let repo_entry = repo::store::load_index()?
        .repos
        .iter()
        .find(|r| r.id == job.repo_id)
        .cloned()
        .ok_or_else(|| EzError::RepoNotFound(job.repo_id.clone()))?;
    match &job.kind {
        JobKind::Create { session, on_create } => {
            create(&repo_entry, (**session).clone(), on_create.as_deref())
        }
        JobKind::Delete { sessions } => delete(&repo_entry, sessions),
    }
}

fn create(repo_entry: &RepoEntry, session: Session, on_create: Option<&str>) -> Result<()> {
    eprintln!("creating session '{}'", session.name);
    let created = session::finish_child_session(repo_entry, session)?;
    eprintln!("session '{}' created", created.name);
    enter_after_create(repo_entry, &created, on_create);
    Ok(())
}

/// Run the `on_create` bind (e.g. open a herdr/tmux workspace) marked as
/// background-triggered. `cd` and `none` need the invoking shell, which a
/// job does not have: the browser reports the session as ready instead.
/// A failing bind does not fail the job: the session exists either way.
fn enter_after_create(repo_entry: &RepoEntry, created: &Session, on_create: Option<&str>) {
    let Ok(config) = crate::config::load() else {
        return;
    };
    let on_create = on_create.unwrap_or(config.on_create.as_str());
    if on_create_is_noop(on_create) || on_create == "cd" {
        return;
    }
    let Some(bind) = find_enter_bind(on_create, &config) else {
        log::debug!("job: on_create '{on_create}' names no session bind; nothing to run");
        return;
    };
    for (k, v) in &created.env {
        std::env::set_var(k, v);
    }
    plugin::progress::report(&format!("{}: opening", bind.plugin_name));
    let target = BindTarget {
        plugin_name: &bind.plugin_name,
        bind_name: &bind.bind_name,
        key: &bind.key,
        view: "session",
        selected_value: &created.id,
        selected_display: &created.name,
    };
    match plugin::run_bind_hook_as(&target, repo_entry, Some(created), &config, true) {
        Ok(response) => {
            let mut cmds = response.shell_commands;
            cmds.extend(response.post_shell_commands);
            if let Err(e) = runner::run_shell_commands(&cmds) {
                eprintln!("on_create commands failed: {e}");
            }
        }
        Err(e) => eprintln!("on_create bind '{on_create}' failed: {e}"),
    }
}

fn delete(repo_entry: &RepoEntry, sessions: &[Session]) -> Result<()> {
    let names: Vec<&str> = sessions.iter().map(|s| s.name.as_str()).collect();
    eprintln!("deleting {names:?}");
    let (post_cmds, errors) = session::run_delete_hooks(repo_entry, sessions)?;
    // No shell to hand post-exit commands to: run them here.
    if let Err(e) = runner::run_shell_commands(&post_cmds) {
        eprintln!("post-delete commands failed: {e}");
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(EzError::PluginFailed("delete".into(), errors.join("; ")))
    }
}
