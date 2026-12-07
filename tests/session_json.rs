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

#[test]
fn session_new_json_background_returns_the_job_and_the_job_makes_the_worktree() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    ez(home.path())
        .args(["plugin", "enable", "git-worktree"])
        .assert()
        .success();
    ez(home.path()).arg("add").arg(&repo).assert().success();

    let out = ez(home.path())
        .args(["session", "new", "bg-feat", "--json", "--background", "-r"])
        .arg(&repo)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).expect("stdout is one JSON object");
    assert_eq!(v["name"], "bg-feat");
    assert_eq!(v["background"], true);
    assert!(v["log"].as_str().is_some_and(|l| !l.is_empty()));

    // The detached job finishes on its own: the session shows up with its worktree.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let out = ez(home.path())
            .args(["session", "list", "--json", "-r"])
            .arg(&repo)
            .output()
            .unwrap();
        let list: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        let made = list
            .as_array()
            .into_iter()
            .flatten()
            .find(|s| s["name"] == "bg-feat");
        if let Some(path) = made.and_then(|s| s["path"].as_str()) {
            if std::path::Path::new(path).is_dir() {
                break;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the job never made bg-feat"
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
    }

    // The job record now says where the checkout is, and which repo it belongs to.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let out = ez(home.path())
            .args(["job", "list", "--json"])
            .output()
            .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let job = v["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|j| j["session_name"] == "bg-feat")
            .cloned();
        if let Some(job) = job.filter(|j| j["status"] == "done") {
            let path = std::path::PathBuf::from(job["path"].as_str().expect("path"));
            assert!(path.is_dir(), "{path:?}");
            let repo_path = std::path::PathBuf::from(job["repo_path"].as_str().expect("repo_path"));
            assert_eq!(
                repo_path.canonicalize().unwrap(),
                repo.canonicalize().unwrap()
            );
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the job never finished"
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

#[test]
fn job_list_json_reports_a_failed_background_create() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    ez(home.path())
        .args(["plugin", "enable", "git-worktree"])
        .assert()
        .success();
    ez(home.path()).arg("add").arg(&repo).assert().success();

    // git refuses a branch named "bad..name", so the job's worktree hook fails.
    ez(home.path())
        .args([
            "session",
            "new",
            "bad..name",
            "--json",
            "--background",
            "-r",
        ])
        .arg(&repo)
        .assert()
        .success();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let out = ez(home.path())
            .args(["job", "list", "--json"])
            .output()
            .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("job list JSON");
        assert!(v["dir"].as_str().is_some_and(|d| d.ends_with("jobs")));
        let job = v["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|j| j["session_name"] == "bad..name")
            .cloned()
            .expect("the job is listed");
        assert_eq!(job["kind"], "create");
        if job["status"] == "failed" {
            assert!(job["error"].as_str().is_some_and(|e| !e.is_empty()));
            assert!(job["log"].as_str().is_some());
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the job never failed: {job}"
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}
