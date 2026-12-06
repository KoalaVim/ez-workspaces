//! Row builder for the per-repo session list.

use std::collections::HashSet;

use colored::Colorize;

use crate::jobs::{Job, JobStatus};
use crate::repo::model::RepoEntry;
use crate::session::tree::{format_session_tree_line, TreeNode};
use crate::session::WorktreeInfo;

use super::super::format::{format_branch_indicator, format_last_accessed, format_pr_indicator};
use super::super::git::BranchCache;
use super::{Row, RowKind};

/// Value of the non-selectable "Not Registered" separator row.
const HEADER_VALUE: &str = "__header__";
/// Prefix of the value of unmanaged worktree rows (followed by the path).
const UNMANAGED_PREFIX: &str = "__unmanaged__:";

/// Managed sessions (one row per `rendered` node, in order) followed by a
/// header and the unmanaged worktrees, if any.
pub(crate) fn session_rows(
    repo_entry: &RepoEntry,
    rendered: &[TreeNode<'_>],
    worktree_info: &WorktreeInfo,
    attached: &HashSet<String>,
    branch_cache: &BranchCache,
) -> Vec<Row> {
    let mut rows: Vec<Row> = rendered
        .iter()
        .map(|node| {
            let prefix = format_session_tree_line(node).dimmed().to_string();
            let marker = if node.session.is_default {
                " ★".yellow().to_string()
            } else {
                String::new()
            };
            let bare_indicator = if node.session.bare {
                " [bare]".dimmed().to_string()
            } else {
                String::new()
            };
            let labels = if node.session.labels.is_empty() {
                String::new()
            } else {
                format!(" [{}]", node.session.labels.join(","))
                    .magenta()
                    .to_string()
            };
            let session_path = node.session.path.as_deref().unwrap_or(&repo_entry.path);
            let branch = worktree_info
                .get_branch_for_path(session_path)
                .or_else(|| branch_cache.get_branch(session_path));
            log::debug!(
                "session_rows: session '{}' branch={:?}",
                node.session.name,
                branch
            );
            let branch_indicator = format_branch_indicator(branch.as_deref());
            let pr_indicator = format_pr_indicator(&node.session.env);
            let last_used = node
                .session
                .last_accessed
                .as_ref()
                .map(|ts| {
                    format!(" ({})", format_last_accessed(ts))
                        .dimmed()
                        .to_string()
                })
                .unwrap_or_default();
            let name_colored = if attached.contains(&node.session.id) {
                node.session.name.bold().blue()
            } else {
                node.session.name.bold().yellow()
            };
            Row {
                display: format!(
                    "{}{}{}{}{}{}{}{}",
                    prefix,
                    name_colored,
                    branch_indicator,
                    marker,
                    bare_indicator,
                    pr_indicator,
                    labels,
                    last_used
                ),
                value: node.session.id.clone(),
                kind: RowKind::Session {
                    repo: repo_entry.clone(),
                    session: Box::new(node.session.clone()),
                    target_dir: node
                        .session
                        .path
                        .as_ref()
                        .cloned()
                        .unwrap_or_else(|| repo_entry.path.clone()),
                },
            }
        })
        .collect();

    let unmanaged = &worktree_info.unmanaged;
    if !unmanaged.is_empty() {
        rows.push(Row {
            display: format!("{}", "── Not Registered ──────────────────────".dimmed()),
            value: HEADER_VALUE.to_string(),
            kind: RowKind::Header,
        });
        for wt in unmanaged {
            let name = wt.branch.as_deref().unwrap_or("(detached)");
            rows.push(Row {
                display: format!(
                    "  {} {}",
                    name.dimmed(),
                    format!("→ {}", wt.path.display()).dimmed()
                ),
                value: format!("{UNMANAGED_PREFIX}{}", wt.path.display()),
                kind: RowKind::UnmanagedWorktree {
                    path: wt.path.clone(),
                    branch: wt.branch.clone(),
                },
            });
        }
    }
    rows
}

/// Prefix of the value of background-job rows (followed by the job id).
pub(crate) const JOB_PREFIX: &str = "__job__:";
/// Placeholder glyph of a running job; the native list swaps it for the
/// current spinner frame when drawing.
pub(crate) const JOB_SPIN: &str = "⠋";

/// `rows` with one row per job: under the parent session when it is listed,
/// otherwise at the end of the managed sessions. Old job rows are replaced.
pub(crate) fn merge_job_rows(rows: Vec<Row>, jobs: &[Job]) -> Vec<Row> {
    let mut rows: Vec<Row> = rows
        .into_iter()
        .filter(|r| !matches!(r.kind, RowKind::Job(_)))
        .collect();
    for job in jobs {
        let under_parent = job.parent_id.as_ref().and_then(|pid| {
            rows.iter().position(
                |r| matches!(&r.kind, RowKind::Session { session, .. } if &session.id == pid),
            )
        });
        let pos = match under_parent {
            Some(p) => {
                let mut q = p + 1;
                while q < rows.len() && matches!(rows[q].kind, RowKind::Job(_)) {
                    q += 1;
                }
                q
            }
            None => rows
                .iter()
                .position(|r| matches!(r.kind, RowKind::Header))
                .unwrap_or(rows.len()),
        };
        rows.insert(pos, job_row(job));
    }
    rows
}

fn job_row(job: &Job) -> Row {
    let verb = if job.is_create() {
        "creating"
    } else {
        "deleting"
    };
    // `verb` is the progressive form for running rows; failures use `Job::verb`.
    let display = match job.effective_status() {
        JobStatus::Running => {
            let stage = if job.stage.is_empty() {
                format!("{verb}…")
            } else {
                format!("{verb} · {}", one_line(&job.stage, 60))
            };
            format!(
                "  {} {}  {}",
                JOB_SPIN.cyan(),
                job.session_name.bold().dimmed(),
                stage.dimmed()
            )
        }
        JobStatus::Failed => format!(
            "  {} {}  {}  {}",
            "✗".red().bold(),
            job.session_name.bold().red(),
            format!(
                "{} failed: {}",
                job.verb(),
                one_line(&job.failure_summary(), 60)
            )
            .red(),
            "(enter: log / dismiss)".dimmed()
        ),
        JobStatus::Done => format!(
            "  {} {}  {}",
            "✓".green(),
            job.session_name.bold(),
            "done".dimmed()
        ),
    };
    Row {
        display,
        value: format!("{JOB_PREFIX}{}", job.id),
        kind: RowKind::Job(Box::new(job.clone())),
    }
}

/// First line of `text`, cut to `max` characters.
fn one_line(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    if line.chars().count() > max {
        let cut: String = line.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    } else {
        line.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::JobKind;
    use crate::session::model::Session;
    use std::collections::HashMap;

    fn session(id: &str, parent: Option<&str>) -> Session {
        Session {
            id: id.into(),
            name: id.into(),
            parent_id: parent.map(Into::into),
            path: None,
            env: HashMap::new(),
            plugin_state: HashMap::new(),
            labels: Vec::new(),
            created_at: chrono::Utc::now(),
            is_default: parent.is_none(),
            bare: false,
            last_accessed: None,
        }
    }

    fn session_row(s: &Session) -> Row {
        Row {
            display: s.name.clone(),
            value: s.id.clone(),
            kind: RowKind::Session {
                repo: RepoEntry {
                    id: "r".into(),
                    name: "r".into(),
                    path: "/r".into(),
                    registered_at: chrono::Utc::now(),
                    is_git: true,
                },
                session: Box::new(s.clone()),
                target_dir: "/r".into(),
            },
        }
    }

    fn create_job(name: &str, parent: &str) -> Job {
        let s = session(name, Some(parent));
        Job::new(
            "r",
            &s,
            JobKind::Create {
                session: Box::new(s.clone()),
                on_create: None,
            },
        )
    }

    #[test]
    fn job_rows_go_under_their_parent_and_replace_old_ones() {
        let main = session("main", None);
        let other = session("other", Some("main"));
        let rows = vec![session_row(&main), session_row(&other)];
        let jobs = [create_job("a", "main"), create_job("b", "main")];

        let merged = merge_job_rows(rows, &jobs);
        let values: Vec<&str> = merged.iter().map(|r| r.value.as_str()).collect();
        assert_eq!(values[0], "main");
        assert!(values[1].starts_with(JOB_PREFIX) && merged[1].display.contains('a'));
        assert!(values[2].starts_with(JOB_PREFIX) && merged[2].display.contains('b'));
        assert_eq!(values[3], "other");

        // Re-merging with fewer jobs drops the stale rows.
        let again = merge_job_rows(merged, &jobs[1..]);
        assert_eq!(again.len(), 3);
    }

    #[test]
    fn orphan_job_rows_go_before_the_unmanaged_header() {
        let rows = vec![
            session_row(&session("main", None)),
            Row {
                display: "──".into(),
                value: "__header__".into(),
                kind: RowKind::Header,
            },
        ];
        let merged = merge_job_rows(rows, &[create_job("x", "gone")]);
        assert!(matches!(merged[1].kind, RowKind::Job(_)));
        assert!(matches!(merged[2].kind, RowKind::Header));
    }
}
