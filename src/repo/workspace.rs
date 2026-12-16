//! `ez workspace list`: the project folders under the configured workspace
//! roots, each marked with the repo it is registered as. Runs no git: only the
//! file system and the index.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use colored::Colorize;

use super::model::RepoIndex;
use super::store;
use crate::error::Result;
use crate::paths;

/// One project folder under a workspace root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub root: PathBuf,
    pub path: PathBuf,
    pub name: String,
    pub is_git: bool,
    pub repo_id: Option<String>,
}

impl Project {
    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "root": self.root.display().to_string(),
            "path": self.path.display().to_string(),
            "name": self.name,
            "is_git": self.is_git,
            "repo_id": self.repo_id,
        })
    }
}

/// Registered repo paths (to their ids) and registered session worktree paths.
struct Known {
    repos: HashMap<PathBuf, String>,
    worktrees: HashSet<PathBuf>,
}

impl Known {
    fn load(index: &RepoIndex) -> Self {
        let repos: HashMap<PathBuf, String> = index
            .repos
            .iter()
            .map(|r| (r.path.clone(), r.id.clone()))
            .collect();
        let mut worktrees = HashSet::new();
        for repo in &index.repos {
            let Ok(tree) = crate::session::store::load_sessions(&repo.id) else {
                continue;
            };
            for path in tree.sessions.iter().filter_map(|s| s.path.as_ref()) {
                if !repos.contains_key(path) {
                    worktrees.insert(path.clone());
                }
            }
        }
        Known { repos, worktrees }
    }
}

/// Walk `root` up to `depth` levels. A directory with a `.git` entry, or one
/// registered as a (non-git) repo, is a project and is not descended into.
/// Hidden directories and symlinks are skipped. Sorted by path.
fn walk_root(root: &Path, depth: usize, known: &Known) -> Vec<Project> {
    let mut out = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    while let Some((dir, level)) = stack.pop() {
        if level >= depth {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            log::debug!("workspace walk: cannot read {}", dir.display());
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_dir() || file_type.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let is_git = path.join(".git").exists();
            let repo_id = known.repos.get(&path).cloned();
            if is_git || repo_id.is_some() {
                if repo_id.is_none() && known.worktrees.contains(&path) {
                    log::trace!("workspace walk: skip session worktree {}", path.display());
                    continue;
                }
                out.push(Project {
                    root: root.to_path_buf(),
                    path,
                    name,
                    is_git,
                    repo_id,
                });
            } else {
                stack.push((path, level + 1));
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// The projects under `roots` (config order, then by path).
pub fn collect(roots: &[String], depth: usize, unregistered: bool) -> Result<Vec<Project>> {
    let index = store::load_index()?;
    let known = Known::load(&index);
    let mut projects = Vec::new();
    for root in roots {
        // Registered paths are canonical; resolve the root once so the paths
        // built under it compare equal (children are never symlinks).
        let root = paths::normalize(&paths::expand_tilde(root));
        let found = walk_root(&root, depth, &known);
        log::debug!(
            "workspace list: {} projects under {}",
            found.len(),
            root.display()
        );
        projects.extend(found);
    }
    if unregistered {
        projects.retain(|p| p.repo_id.is_none());
    }
    Ok(projects)
}

/// `ez workspace list [--json] [--unregistered] [--depth n]`.
pub fn list_workspace(json: bool, unregistered: bool, depth: usize) -> Result<()> {
    let config = crate::config::load()?;
    let projects = collect(&config.workspace_roots, depth, unregistered)?;
    if json {
        let items: Vec<serde_json::Value> = projects.iter().map(Project::to_json).collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&items).unwrap_or_else(|_| "[]".into())
        );
        return Ok(());
    }
    if config.workspace_roots.is_empty() {
        println!(
            "{}",
            "No workspace roots configured. Use `ez config add-root <path>`.".yellow()
        );
        return Ok(());
    }
    for p in &projects {
        let path = paths::collapse_tilde(&p.path.to_string_lossy());
        let mark = if p.repo_id.is_some() {
            format!("  {}", "registered".dimmed())
        } else {
            String::new()
        };
        println!("{:<25} {}{}", p.name.cyan(), path, mark);
    }
    Ok(())
}
