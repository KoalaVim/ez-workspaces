use assert_cmd::Command;

fn ez(home: &std::path::Path) -> Command {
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

fn git(dir: &std::path::Path, args: &[&str]) {
    let ok = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

#[test]
fn session_new_json_creates_without_prompting_and_prints_the_session() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    // Off main, so the base-branch prompt is asked: --json must answer it, not hang on stdin.
    git(&repo, &["checkout", "-q", "-b", "wip"]);

    ez(home.path())
        .args(["plugin", "enable", "git-worktree"])
        .assert()
        .success();
    ez(home.path()).arg("add").arg(&repo).assert().success();

    let out = ez(home.path())
        .args(["session", "new", "my-feat", "-r", "repo", "--json"])
        // "n" would start from origin/main if it were read; the default (yes, from wip) must win.
        .write_stdin("n\n")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).expect("stdout is one JSON object");
    assert_eq!(v["name"], "my-feat");
    assert_eq!(v["repo"]["name"], "repo");
    let path = std::path::PathBuf::from(v["path"].as_str().expect("path"));
    assert!(path.is_dir(), "worktree {path:?} exists");
    assert_eq!(v["env"]["ez_start_point"], "wip");

    // -r takes a path too: the repo's, or one of its worktrees'.
    for at in [repo.clone(), path.clone()] {
        let out = ez(home.path())
            .args(["session", "list", "--json", "-r"])
            .arg(&at)
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        let list: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert!(
            list.as_array()
                .unwrap()
                .iter()
                .any(|s| s["name"] == "my-feat"),
            "-r {at:?} lists my-feat"
        );
    }
}

#[test]
fn session_new_json_needs_a_name() {
    let home = tempfile::tempdir().unwrap();
    ez(home.path())
        .args(["session", "new", "--json"])
        .assert()
        .failure();
}
