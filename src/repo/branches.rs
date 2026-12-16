//! `ez repo branches`: a repo's local branches plus the ones only on `origin`,
//! newest commit first, each with its worktree and ez session. Exactly two git
//! calls: one `for-each-ref`, one `worktree list --porcelain`. No fetch.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use colored::Colorize;

use super::model::RepoEntry;
use crate::error::{EzError, Result};
use crate::paths;

/// One branch as `ez repo branches --json` prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub committed_at: Option<DateTime<Utc>>,
    pub is_default: bool,
    pub current: bool,
    pub remote_only: bool,
    pub checkout: Option<PathBuf>,
    pub session: Option<String>,
}

impl Branch {
    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "committed_at": self.committed_at.map(|d| d.to_rfc3339()),
            "is_default": self.is_default,
            "current": self.current,
            "remote_only": self.remote_only,
            "checkout": self.checkout.as_ref().map(|p| p.display().to_string()),
            "session": self.session,
        })
    }
}

/// A ref from `for-each-ref`: full refname, commit time, symref target.
struct RefLine {
    refname: String,
    committed_at: Option<DateTime<Utc>>,
    symref: String,
}

const REF_FORMAT: &str = "--format=%(refname)%09%(committerdate:iso-strict)%09%(symref)";

fn parse_refs(output: &str) -> Vec<RefLine> {
    output
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let refname = parts.next()?.to_string();
            let committed_at = parts
                .next()
                .and_then(|d| DateTime::parse_from_rfc3339(d).ok())
                .map(|d| d.with_timezone(&Utc));
            let symref = parts.next().unwrap_or("").to_string();
            Some(RefLine {
                refname,
                committed_at,
                symref,
            })
        })
        .collect()
}

fn git_stdout(path: &Path, args: &[&str]) -> Result<String> {
    log::debug!("repo branches: git {args:?} in {}", path.display());
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(path)
        .output()?;
    if !out.status.success() {
        return Err(EzError::Git(format!(
            "git {} failed: {}",
            args.first().unwrap_or(&""),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// The repo's branches, newest commit first, cut to `limit`.
pub fn collect(repo: &RepoEntry, limit: usize) -> Result<Vec<Branch>> {
    if !repo.is_git || !repo.path.join(".git").exists() {
        return Ok(Vec::new());
    }
    let refs = parse_refs(&git_stdout(
        &repo.path,
        &[
            "for-each-ref",
            REF_FORMAT,
            "refs/heads",
            "refs/remotes/origin",
        ],
    )?);
    let mut worktrees = crate::session::parse_worktree_list_porcelain(&git_stdout(
        &repo.path,
        &["worktree", "list", "--porcelain"],
    )?);
    // The first entry is the main checkout. In a submodule git reports its
    // gitdir (`.git/modules/...`) there, so use the repo's own path.
    if let Some(main) = worktrees.first_mut() {
        main.path = repo.path.clone();
    }

    // The main checkout is listed first; its branch is the "current" one.
    let current = worktrees
        .first()
        .filter(|w| !w.detached)
        .and_then(|w| w.branch.clone());
    let checkouts: HashMap<String, PathBuf> = worktrees
        .iter()
        .filter(|w| !w.detached)
        .filter_map(|w| Some((w.branch.clone()?, w.path.clone())))
        .collect();

    let tree = crate::session::store::load_sessions(&repo.id).unwrap_or_default();
    let sessions: HashMap<PathBuf, String> = tree
        .sessions
        .iter()
        .filter_map(|s| Some((paths::normalize(s.path.as_ref()?), s.name.clone())))
        .collect();

    let meta = super::store::load_repo_meta(&repo.id).unwrap_or_default();
    let origin_head = refs
        .iter()
        .find(|r| r.refname == "refs/remotes/origin/HEAD")
        .and_then(|r| r.symref.strip_prefix("refs/remotes/origin/"))
        .map(str::to_string);
    let default = meta.default_branch.or(origin_head);

    let local: HashSet<&str> = refs
        .iter()
        .filter_map(|r| r.refname.strip_prefix("refs/heads/"))
        .collect();

    let mut branches: Vec<Branch> = refs
        .iter()
        .filter(|r| r.symref.is_empty())
        .filter_map(|r| {
            let (name, remote_only) = if let Some(n) = r.refname.strip_prefix("refs/heads/") {
                (n, false)
            } else {
                let n = r.refname.strip_prefix("refs/remotes/origin/")?;
                if local.contains(n) {
                    return None;
                }
                (n, true)
            };
            let checkout = checkouts.get(name).cloned();
            let session = checkout
                .as_ref()
                .and_then(|c| sessions.get(&paths::normalize(c)).cloned());
            Some(Branch {
                name: name.to_string(),
                committed_at: r.committed_at,
                is_default: default.as_deref() == Some(name),
                current: current.as_deref() == Some(name),
                remote_only,
                checkout,
                session,
            })
        })
        .collect();
    branches.sort_by(|a, b| {
        b.committed_at
            .cmp(&a.committed_at)
            .then_with(|| a.name.cmp(&b.name))
    });
    branches.truncate(limit);
    Ok(branches)
}

/// `ez repo branches [-r repo] [--json] [--limit n]`.
pub fn list_branches(repo_arg: Option<&str>, json: bool, limit: usize) -> Result<()> {
    let repo = super::resolve_repo(repo_arg)?;
    let branches = collect(&repo, limit)?;
    if json {
        let items: Vec<serde_json::Value> = branches.iter().map(Branch::to_json).collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&items).unwrap_or_else(|_| "[]".into())
        );
        return Ok(());
    }
    if branches.is_empty() {
        println!("{}", "No branches.".dimmed());
        return Ok(());
    }
    for b in &branches {
        let mark = if b.current { "*" } else { " " };
        let padded = format!("{:<40}", b.name);
        let name = if b.current {
            padded.green().bold().to_string()
        } else {
            padded.cyan().to_string()
        };
        let mut extra = Vec::new();
        if b.is_default {
            extra.push("default".dimmed().to_string());
        }
        if b.remote_only {
            extra.push("origin".yellow().to_string());
        }
        if let Some(s) = &b.session {
            extra.push(format!("session {}", s.bold()));
        } else if let Some(c) = &b.checkout {
            extra.push(
                paths::collapse_tilde(&c.to_string_lossy())
                    .dimmed()
                    .to_string(),
            );
        }
        println!("{mark} {name} {}", extra.join("  "));
    }
    Ok(())
}
