//! JSON queries for launchers (the herdr desktop app's "New space" dialog):
//! `repo list --sort/--limit`, `workspace list`, `repo branches`, `add --json`,
//! `repo touch`.

use std::path::{Path, PathBuf};

use assert_cmd::Command;
use predicates::prelude::PredicateBooleanExt;
use serde_json::Value;

fn ez(home: &Path) -> Command {
    let mut cmd = Command::cargo_bin("ez").unwrap();
    cmd.env("HOME", home)
        .env("EZ_CONFIG_DIR", home.join("cfg"))
        .env("EZ_DATA_DIR", home.join("data"))
        .env("EZ_NO_DAEMON", "1")
        .env_remove("HERDR_APP_HOME")
        .env_remove("HC_TERMINAL_ID")
        .env_remove("TMUX");
    cmd
}

fn git_at(dir: &Path, args: &[&str], date: Option<&str>) {
    let mut cmd = std::process::Command::new("git");
    cmd.args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t");
    if let Some(d) = date {
        cmd.env("GIT_COMMITTER_DATE", d).env("GIT_AUTHOR_DATE", d);
    }
    assert!(cmd.status().unwrap().success(), "git {args:?}");
}

fn git(dir: &Path, args: &[&str]) {
    git_at(dir, args, None);
}

/// A canonical temp home (macOS temp dirs sit behind a `/var` symlink).
fn home() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(tmp.path()).unwrap();
    (tmp, base)
}

fn git_repo(path: &Path) {
    std::fs::create_dir_all(path).unwrap();
    git(path, &["init", "-q", "-b", "main"]);
    git_at(
        path,
        &["commit", "-q", "--allow-empty", "-m", "init"],
        Some("2026-01-01T00:00:00Z"),
    );
}

fn json_out(cmd: &mut Command) -> Value {
    let out = cmd.assert().success().get_output().stdout.clone();
    serde_json::from_slice(&out).expect("stdout is one JSON value")
}

fn names(v: &Value, key: &str) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x[key].as_str().unwrap().to_string())
        .collect()
}

// --- repo list --------------------------------------------------------------

#[test]
fn repo_list_json_carries_recency_branch_and_sessions() {
    let (_t, home) = home();
    let api = home.join("api");
    git_repo(&api);
    git(&api, &["checkout", "-q", "-b", "feat-x"]);
    let notes = home.join("notes");
    std::fs::create_dir(&notes).unwrap();
    ez(&home).arg("add").arg(&api).assert().success();
    ez(&home).arg("add").arg(&notes).assert().success();

    let v = json_out(ez(&home).args(["repo", "list", "--json"]));
    let items = v.as_array().unwrap();
    assert_eq!(names(&v, "name"), ["api", "notes"], "registration order");
    let api_item = &items[0];
    for key in [
        "id",
        "name",
        "path",
        "is_git",
        "default_branch",
        "remote_url",
        "labels",
        "last_accessed",
        "branch",
        "sessions",
    ] {
        assert!(api_item.get(key).is_some(), "missing {key}");
    }
    assert_eq!(api_item["branch"], "feat-x");
    assert_eq!(api_item["sessions"], 1, "the default session counts");
    assert!(api_item["last_accessed"].as_str().unwrap().contains('T'));
    assert_eq!(
        items[1]["branch"],
        Value::Null,
        "non-git repo has no branch"
    );
}

#[test]
fn repo_list_sort_limit_and_touch() {
    let (_t, home) = home();
    for name in ["web", "api", "cli"] {
        let p = home.join(name);
        std::fs::create_dir(&p).unwrap();
        ez(&home).arg("add").arg(&p).assert().success();
    }
    // Registered later = more recent when never accessed.
    let v = json_out(ez(&home).args(["repo", "list", "--json", "--sort", "lru"]));
    assert_eq!(names(&v, "name"), ["cli", "api", "web"]);

    let v = json_out(ez(&home).args(["repo", "list", "--json", "--sort", "alpha"]));
    assert_eq!(names(&v, "name"), ["api", "cli", "web"]);

    ez(&home).args(["repo", "touch", "web"]).assert().success();
    let v = json_out(ez(&home).args(["repo", "list", "--json", "--sort", "lru", "--limit", "2"]));
    assert_eq!(names(&v, "name"), ["web", "cli"]);

    // The text list follows the same flags.
    let out = ez(&home)
        .args([
            "--no-color",
            "repo",
            "list",
            "--sort",
            "alpha",
            "--limit",
            "1",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(out).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.starts_with("api"));
}

#[test]
fn repo_list_unknown_sort_fails_naming_the_values() {
    let (_t, home) = home();
    ez(&home)
        .args(["repo", "list", "--sort", "newest"])
        .assert()
        .failure()
        .stderr(predicates::str::contains("lru").and(predicates::str::contains("alpha")));
}

#[test]
fn repo_touch_unknown_repo_fails() {
    let (_t, home) = home();
    ez(&home)
        .args(["repo", "touch", "nope"])
        .assert()
        .failure()
        .stderr(predicates::str::contains("nope"));
}

// --- workspace list ---------------------------------------------------------

#[test]
fn workspace_list_marks_registered_and_skips_nested_hidden_and_worktrees() {
    let (_t, home) = home();
    let root = home.join("ws");
    let api = root.join("api");
    git_repo(&api);
    git_repo(&api.join("vendor").join("lib")); // nested: not descended into
    git_repo(&root.join("scratch"));
    git_repo(&root.join(".hidden").join("x"));
    git_repo(&root.join("group").join("deep"));
    std::fs::create_dir_all(root.join("plain")).unwrap(); // not a project
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("scratch"), root.join("link")).unwrap();
    ez(&home).arg("add").arg(&api).assert().success();
    // A registered session worktree under the root belongs to its repo.
    git(&api, &["worktree", "add", "-q", "-b", "wt", "../wt"]);
    ez(&home)
        .args(["session", "register"])
        .arg(root.join("wt"))
        .args(["-n", "wt", "-r", "api"])
        .assert()
        .success();
    ez(&home)
        .args(["config", "add-root"])
        .arg(&root)
        .assert()
        .success();

    let v = json_out(ez(&home).args(["workspace", "list", "--json"]));
    assert_eq!(names(&v, "name"), ["api", "deep", "scratch"]);
    let api_item = &v[0];
    let repos = json_out(ez(&home).args(["repo", "list", "--json"]));
    assert_eq!(api_item["repo_id"], repos[0]["id"]);
    assert_eq!(api_item["root"], root.display().to_string());
    assert_eq!(api_item["path"], api.display().to_string());
    assert_eq!(api_item["is_git"], true);
    assert_eq!(v[2]["repo_id"], Value::Null);

    let v = json_out(ez(&home).args(["workspace", "list", "--json", "--unregistered"]));
    assert_eq!(names(&v, "name"), ["deep", "scratch"]);

    let v = json_out(ez(&home).args(["workspace", "list", "--json", "--depth", "1"]));
    assert_eq!(names(&v, "name"), ["api", "scratch"]);
}

#[test]
fn workspace_list_without_roots_is_empty() {
    let (_t, home) = home();
    let v = json_out(ez(&home).args(["workspace", "list", "--json"]));
    assert_eq!(v, serde_json::json!([]));
}

// --- repo branches ----------------------------------------------------------

#[test]
fn repo_branches_json_joins_worktrees_sessions_and_origin() {
    let (_t, home) = home();
    let origin = home.join("origin");
    git_repo(&origin);
    git(&origin, &["branch", "pr-42"]);
    let api = home.join("api");
    git(&home, &["clone", "-q", "origin", "api"]);
    git(&api, &["branch", "old-idea"]);
    git(&api, &["checkout", "-q", "-b", "feat-x"]);
    git_at(
        &api,
        &["commit", "-q", "--allow-empty", "-m", "x"],
        Some("2026-03-01T00:00:00Z"),
    );
    git(&api, &["checkout", "-q", "-b", "loose"]);
    git_at(
        &api,
        &["commit", "-q", "--allow-empty", "-m", "l"],
        Some("2026-02-01T00:00:00Z"),
    );
    git(&api, &["checkout", "-q", "main"]);
    git(&api, &["worktree", "add", "-q", "../wt-feat", "feat-x"]);
    git(&api, &["worktree", "add", "-q", "../wt-loose", "loose"]);
    ez(&home).arg("add").arg(&api).assert().success();
    ez(&home)
        .args(["session", "register"])
        .arg(home.join("wt-feat"))
        .args(["-n", "feat-x", "-r", "api"])
        .assert()
        .success();

    // Count git processes through a wrapper on PATH.
    let real_git = String::from_utf8(
        std::process::Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let bin = home.join("bin");
    std::fs::create_dir(&bin).unwrap();
    let log = home.join("git-calls.log");
    let wrapper = bin.join("git");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
            log.display(),
            real_git.trim()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());

    let v = json_out(
        ez(&home)
            .env("PATH", path)
            .args(["repo", "branches", "-r", "api", "--json"]),
    );
    let calls = std::fs::read_to_string(&log).unwrap();
    assert_eq!(calls.lines().count(), 2, "git calls: {calls}");

    assert_eq!(
        names(&v, "name"),
        ["feat-x", "loose", "main", "old-idea", "pr-42"]
    );
    let by = |n: &str| {
        v.as_array()
            .unwrap()
            .iter()
            .find(|b| b["name"] == n)
            .unwrap()
            .clone()
    };
    let feat = by("feat-x");
    assert_eq!(feat["checkout"], home.join("wt-feat").display().to_string());
    assert_eq!(feat["session"], "feat-x");
    assert_eq!(feat["current"], false);
    let loose = by("loose");
    assert_eq!(
        loose["checkout"],
        home.join("wt-loose").display().to_string()
    );
    assert_eq!(loose["session"], Value::Null);
    let main = by("main");
    assert_eq!(main["current"], true);
    assert_eq!(main["is_default"], true);
    let old = by("old-idea");
    assert_eq!(old["checkout"], Value::Null);
    assert_eq!(old["session"], Value::Null);
    assert_eq!(old["remote_only"], false);
    let pr = by("pr-42");
    assert_eq!(pr["remote_only"], true);
    assert!(pr["committed_at"].as_str().is_some());

    let v = json_out(ez(&home).args(["repo", "branches", "-r", "api", "--json", "--limit", "1"]));
    assert_eq!(names(&v, "name"), ["feat-x"]);
}

#[test]
fn repo_branches_of_a_non_git_repo_is_empty() {
    let (_t, home) = home();
    let notes = home.join("notes");
    std::fs::create_dir(&notes).unwrap();
    ez(&home).arg("add").arg(&notes).assert().success();
    let v = json_out(ez(&home).args(["repo", "branches", "-r", "notes", "--json"]));
    assert_eq!(v, serde_json::json!([]));
}

// --- add --json -------------------------------------------------------------

#[test]
fn add_json_registers_and_is_idempotent() {
    let (_t, home) = home();
    let scratch = home.join("scratch");
    git_repo(&scratch);

    let v = json_out(ez(&home).arg("add").arg(&scratch).arg("--json"));
    assert_eq!(v["name"], "scratch");
    assert_eq!(v["branch"], "main");
    assert_eq!(v["already_registered"], false);
    assert!(v.get("last_accessed").is_some() && v.get("sessions").is_some());

    let again = json_out(ez(&home).arg("add").arg(&scratch).arg("--json"));
    assert_eq!(again["already_registered"], true);
    assert_eq!(again["id"], v["id"]);

    // Without --json a registered repo is still an error.
    ez(&home)
        .arg("add")
        .arg(&scratch)
        .assert()
        .failure()
        .stderr(predicates::str::contains("already registered"));
}

#[test]
fn add_json_missing_path_fails_with_nothing_on_stdout() {
    let (_t, home) = home();
    let out = ez(&home)
        .arg("add")
        .arg(home.join("nowhere"))
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    assert!(out.stdout.is_empty());
    let err = String::from_utf8(out.stderr).unwrap();
    assert_eq!(err.trim().lines().count(), 1, "one-line error: {err}");
}
