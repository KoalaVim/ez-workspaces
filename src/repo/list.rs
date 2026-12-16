//! `ez repo list` and the JSON shape of one repo, shared with `ez add --json`.

use chrono::{DateTime, Utc};
use colored::Colorize;

use super::model::{RepoEntry, RepoMeta};
use super::store;
use crate::error::Result;

/// How `ez repo list` orders repos. `None` keeps the registration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListSort {
    Lru,
    Alpha,
}

impl ListSort {
    /// Parse a `--sort` value; clap restricts it to `lru` and `alpha`.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "lru" => Some(Self::Lru),
            "alpha" => Some(Self::Alpha),
            _ => None,
        }
    }
}

/// When the repo was last used: `last_accessed`, else its registration time.
fn last_accessed(repo: &RepoEntry, meta: &RepoMeta) -> DateTime<Utc> {
    meta.last_accessed
        .as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or(repo.registered_at)
}

/// Number of sessions the repo has. A repo with no session file yet counts its
/// default session, which ez creates on first use.
fn session_count(repo_id: &str) -> usize {
    crate::session::store::load_sessions(repo_id)
        .map(|t| t.sessions.len())
        .unwrap_or(0)
        .max(1)
}

/// One repo as `ez repo list --json` prints it. `branch` is the main
/// checkout's branch (`None` when detached or not git), read by the caller.
pub fn repo_json(repo: &RepoEntry, meta: &RepoMeta, branch: Option<&str>) -> serde_json::Value {
    serde_json::json!({
        "id": repo.id,
        "name": repo.name,
        "path": repo.path.display().to_string(),
        "is_git": repo.is_git,
        "default_branch": meta.default_branch,
        "remote_url": meta.remote_url,
        "labels": meta.labels,
        "last_accessed": last_accessed(repo, meta).to_rfc3339(),
        "branch": branch,
        "sessions": session_count(&repo.id),
    })
}

/// The branch of each repo's main checkout, one git call per git repo, in parallel.
pub fn read_branches(repos: &[&RepoEntry]) -> Vec<Option<String>> {
    std::thread::scope(|s| {
        let handles: Vec<_> = repos
            .iter()
            .map(|r| {
                s.spawn(move || {
                    if r.is_git {
                        crate::browser::git::get_branch(&r.path)
                    } else {
                        None
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or(None))
            .collect()
    })
}

/// `ez repo list [--label l] [--json] [--sort lru|alpha] [--limit n]`.
pub fn list_repos(
    label_filter: Option<&str>,
    json: bool,
    sort: Option<ListSort>,
    limit: Option<usize>,
) -> Result<()> {
    let index = store::load_index()?;
    if index.repos.is_empty() {
        if json {
            println!("[]");
        } else {
            println!(
                "{}",
                "No repositories registered. Use `ez add` or `ez clone` to get started.".yellow()
            );
        }
        return Ok(());
    }

    let mut rows: Vec<(&RepoEntry, RepoMeta)> = index
        .repos
        .iter()
        .map(|r| (r, store::load_repo_meta(&r.id).unwrap_or_default()))
        .filter(|(_, meta)| label_filter.is_none_or(|want| meta.labels.iter().any(|l| l == want)))
        .collect();
    match sort {
        Some(ListSort::Lru) => {
            rows.sort_by_key(|(r, meta)| std::cmp::Reverse(last_accessed(r, meta)))
        }
        Some(ListSort::Alpha) => rows.sort_by_key(|(r, _)| r.name.to_lowercase()),
        None => {}
    }
    if let Some(n) = limit {
        rows.truncate(n);
    }
    log::debug!(
        "list_repos: {} repos after filter/sort/limit ({sort:?}, {limit:?})",
        rows.len()
    );

    if json {
        let entries: Vec<&RepoEntry> = rows.iter().map(|(r, _)| *r).collect();
        let branches = read_branches(&entries);
        let items: Vec<serde_json::Value> = rows
            .iter()
            .zip(branches.iter())
            .map(|((r, meta), branch)| repo_json(r, meta, branch.as_deref()))
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&items).unwrap_or_else(|_| "[]".into())
        );
        return Ok(());
    }

    for (repo, meta) in &rows {
        let labels_display = if label_filter.is_none() && !meta.labels.is_empty() {
            format!("  {}", meta.labels.join(", ").magenta())
        } else {
            String::new()
        };
        println!(
            "{:<25} {}{}",
            repo.name.cyan(),
            repo.path.display(),
            labels_display
        );
    }

    if rows.is_empty() {
        if let Some(want) = label_filter {
            println!("{} {}", "No repos with label".yellow(), want.bold());
        }
    }
    Ok(())
}

/// Record that the repo was just used (`ez repo touch`, and browsing into it).
pub fn touch_last_accessed(repo_entry: &RepoEntry) -> Result<()> {
    let mut meta = store::load_repo_meta(&repo_entry.id)?;
    meta.last_accessed = Some(Utc::now().to_rfc3339());
    store::save_repo_meta(&repo_entry.id, &meta)?;
    log::debug!(
        "touch_last_accessed: updated last_accessed for repo '{}'",
        repo_entry.id
    );
    Ok(())
}
