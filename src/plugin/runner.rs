use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::error::{EzError, Result};

use super::model::PluginManifest;
use super::protocol::{HookRequest, HookResponse};

#[cfg(windows)]
fn find_bash() -> crate::error::Result<std::path::PathBuf> {
    static BASH_PATH: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

    if let Some(path) = BASH_PATH.get() {
        log::debug!("find_bash: cached {}", path.display());
        return Ok(path.clone());
    }

    log::debug!("find_bash: probing PATH for bash");
    if Command::new("bash")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
    {
        let path = std::path::PathBuf::from("bash");
        log::debug!("find_bash: found bash on PATH");
        let _ = BASH_PATH.set(path.clone());
        return Ok(path);
    }

    for candidate in [
        r"C:\Program Files\Git\usr\bin\bash.exe",
        r"C:\Program Files (x86)\Git\usr\bin\bash.exe",
    ] {
        log::debug!("find_bash: checking {}", candidate);
        let path = std::path::Path::new(candidate);
        if path.exists() {
            let path = path.to_path_buf();
            log::debug!("find_bash: found {}", path.display());
            let _ = BASH_PATH.set(path.clone());
            return Ok(path);
        }
    }

    log::debug!("find_bash: bash not found");
    Err(EzError::BashNotFound)
}

#[cfg(unix)]
fn find_bash() -> crate::error::Result<std::path::PathBuf> {
    Ok(std::path::PathBuf::from("sh"))
}

/// A `Command` for the bash plugins run under. A bash found by absolute path (Git for Windows'
/// `usrinash.exe`, when no bash is on PATH) gets its own folder first on PATH: started
/// directly, outside a Git Bash session, it would find none of its tools (`cat`, `sed`, ...).
fn bash_command() -> Result<Command> {
    let bash = find_bash()?;
    let mut cmd = Command::new(&bash);
    if let Some(dir) = bash.parent().filter(|d| !d.as_os_str().is_empty()) {
        let mut paths = vec![dir.to_path_buf()];
        if let Some(path) = std::env::var_os("PATH") {
            paths.extend(std::env::split_paths(&path));
        }
        if let Ok(joined) = std::env::join_paths(paths) {
            cmd.env("PATH", joined);
        }
    }
    Ok(cmd)
}

/// Execute a plugin with the given request and return its response.
pub fn execute(
    manifest: &PluginManifest,
    plugin_dir: &std::path::Path,
    request: &HookRequest,
    timeout_secs: u64,
) -> Result<HookResponse> {
    let executable = plugin_dir.join(&manifest.executable);

    if !executable.exists() {
        return Err(EzError::PluginNotFound(format!(
            "Plugin executable not found: {}",
            executable.display()
        )));
    }

    let request_json = serde_json::to_string(request)?;

    log::debug!(
        "plugin [{}]: executing {} hook={}",
        manifest.name,
        executable.display(),
        request.hook
    );
    log::debug!("plugin [{}]: request={}", manifest.name, request_json);

    #[cfg(unix)]
    let mut cmd = Command::new(&executable);
    #[cfg(windows)]
    let mut cmd = {
        let mut c = bash_command()?;
        c.arg(&executable);
        c
    };
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    // Expose ez paths so plugins can read repo/session metadata
    if let Ok(config_dir) = crate::paths::config_dir() {
        cmd.env("EZ_CONFIG_DIR", config_dir);
    }
    // Keep nested `ez` calls on the same data dir (matters with EZ_DATA_DIR set)
    if let Ok(data_dir) = crate::paths::data_dir() {
        cmd.env("EZ_DATA_DIR", data_dir);
    }

    // Expose the running binary so plugins can shell out to ez. `ez` in PATH is
    // not reliable: in an interactive shell it resolves to the wrapper function,
    // and plugins run under a non-interactive shell.
    if let Ok(exe) = std::env::current_exe() {
        cmd.env("EZ_BIN", exe);
    }

    // In --debug mode, give each plugin invocation its own log file so the
    // plugin can write rich diagnostics without polluting stderr/stdout.
    // Plugins should append to $EZ_PLUGIN_DEBUG_LOG only when it's set.
    if std::env::var_os("EZ_DEBUG").is_some() {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let log_path = std::env::temp_dir().join(format!(
            "ez-plugin-{}-{}-{}-{}.log",
            manifest.name,
            request.hook,
            std::process::id(),
            ts,
        ));
        log::debug!(
            "plugin [{}]: debug log -> {}",
            manifest.name,
            log_path.display()
        );
        cmd.env("EZ_PLUGIN_DEBUG_LOG", &log_path);
    }

    super::progress::report(&manifest.name);
    let mut child = cmd
        .spawn()
        .map_err(|e| EzError::PluginFailed(manifest.name.clone(), e.to_string()))?;

    // Write request to stdin
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(request_json.as_bytes())
            .map_err(|e| EzError::PluginFailed(manifest.name.clone(), e.to_string()))?;
    }

    // Stream stderr in real-time with [plugin:name] prefix
    let stderr_handle = child.stderr.take();
    let plugin_name_for_stderr = manifest.name.clone();
    let stderr_thread = std::thread::spawn(move || {
        use std::io::BufRead;
        let mut collected = String::new();
        if let Some(stderr) = stderr_handle {
            let reader = std::io::BufReader::new(stderr);
            for line in reader.lines().map_while(|l| l.ok()) {
                if !line.is_empty() {
                    super::progress::report(&format!("{plugin_name_for_stderr}: {line}"));
                    eprintln!("[plugin:{}] {}", plugin_name_for_stderr, line);
                    collected.push_str(&line);
                    collected.push('\n');
                }
            }
        }
        collected
    });

    // Wait with timeout (only stdout left to capture)
    let output = wait_with_timeout(&mut child, Duration::from_secs(timeout_secs))
        .map_err(|_| EzError::PluginTimeout(manifest.name.clone(), timeout_secs))?;

    let stderr_str = stderr_thread.join().unwrap_or_default();
    let stdout_str = String::from_utf8_lossy(&output.stdout);

    log::debug!(
        "plugin [{}]: exit={} stdout={:?} stderr={:?}",
        manifest.name,
        output.status,
        stdout_str,
        stderr_str
    );

    if !output.status.success() {
        let mut detail = format!("exited with status {}", output.status);
        if !stdout_str.is_empty() {
            detail.push_str(&format!("\n  stdout: {}", stdout_str.trim()));
        }
        if !stderr_str.is_empty() {
            detail.push_str(&format!("\n  stderr: {}", stderr_str.trim()));
        }
        return Err(EzError::PluginFailed(manifest.name.clone(), detail));
    }

    // Plugins may print non-JSON output (e.g. git progress) before the JSON response.
    // Extract the first valid JSON object from stdout.
    let json_str = extract_json(&stdout_str).ok_or_else(|| {
        EzError::PluginFailed(
            manifest.name.clone(),
            format!("no JSON found in stdout:\n  {}", stdout_str.trim()),
        )
    })?;

    let response: HookResponse = serde_json::from_str(json_str).map_err(|e| {
        EzError::PluginFailed(
            manifest.name.clone(),
            format!("invalid JSON response: {e}\n  raw: {json_str}"),
        )
    })?;

    log::debug!(
        "plugin [{}]: response success={} error={:?}",
        manifest.name,
        response.success,
        response.error
    );

    if !response.success {
        if let Some(err) = &response.error {
            return Err(EzError::PluginFailed(manifest.name.clone(), err.clone()));
        }
    }

    Ok(response)
}

/// Extract the first JSON object from a string that may contain non-JSON preamble.
fn extract_json(s: &str) -> Option<&str> {
    let start = s.find('{')?;
    let bytes = &s.as_bytes()[start..];
    let mut depth = 0;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&s[start..start + i + 1]);
                }
            }
            _ => {}
        }
    }
    None
}

fn wait_with_timeout(
    child: &mut std::process::Child,
    timeout: Duration,
) -> std::result::Result<std::process::Output, ()> {
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_status)) => {
                // Process exited, collect output
                let stdout = child
                    .stdout
                    .take()
                    .map(|mut s| {
                        let mut buf = Vec::new();
                        std::io::Read::read_to_end(&mut s, &mut buf).ok();
                        buf
                    })
                    .unwrap_or_default();

                let stderr = child
                    .stderr
                    .take()
                    .map(|mut s| {
                        let mut buf = Vec::new();
                        std::io::Read::read_to_end(&mut s, &mut buf).ok();
                        buf
                    })
                    .unwrap_or_default();

                return Ok(std::process::Output {
                    status: _status,
                    stdout,
                    stderr,
                });
            }
            Ok(None) => {
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    return Err(());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => return Err(()),
        }
    }
}

/// Run one command in bash, with the terminal's stdin (`tmux attach` needs it).
#[cfg(unix)]
fn run_in_bash(cmd: &str) -> Result<std::process::ExitStatus> {
    bash_command()?
        .args(["-c", cmd])
        .status()
        .map_err(|e| EzError::PluginFailed("shell".into(), e.to_string()))
}

/// On Windows the command goes in a script file, not `bash -c <cmd>`: MSYS bash re-parses its
/// Windows command line, collapsing the backslashes and quotes of a command quoted for bash
/// (`printf %q` JSON with Windows paths reached `herdr-app` as invalid JSON).
#[cfg(windows)]
fn run_in_bash(cmd: &str) -> Result<std::process::ExitStatus> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let script = std::env::temp_dir().join(format!(
        "ez-shell-{}-{}.sh",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&script, format!("{cmd}
"))?;
    let status = bash_command()?
        .arg(&script)
        .status()
        .map_err(|e| EzError::PluginFailed("shell".into(), e.to_string()));
    let _ = std::fs::remove_file(&script);
    status
}

/// Execute shell commands returned by a plugin.
pub fn run_shell_commands(commands: &[String]) -> Result<()> {
    for cmd in commands {
        let status = run_in_bash(cmd)?;

        if !status.success() {
            eprintln!("Warning: shell command failed: {cmd}");
        }
    }
    Ok(())
}
