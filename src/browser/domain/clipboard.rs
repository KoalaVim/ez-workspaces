//! Copy a path to the system clipboard (the `copy_path` action).

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use colored::Colorize;

use super::{Effect, Level};

/// Clipboard commands tried in order; the first one that runs wins.
const CLIPBOARD_CMDS: &[&[&str]] = &[
    &["pbcopy"],
    &["wl-copy"],
    &["xclip", "-selection", "clipboard"],
    &["xsel", "--clipboard", "--input"],
];

/// Copy `path` to the clipboard and report the outcome.
pub(crate) fn copy_path(path: &Path) -> Vec<Effect> {
    let text = path.to_string_lossy();
    match copy_text(&text) {
        Ok(()) => vec![Effect::Notify(
            format!("{} {}", "Copied:".green(), text.bold()),
            Level::Info,
        )],
        Err(e) => vec![Effect::Notify(
            format!("{} {}", "Copy failed:".red(), e),
            Level::Error,
        )],
    }
}

fn copy_text(text: &str) -> std::result::Result<(), String> {
    for cmd in CLIPBOARD_CMDS {
        match pipe_into(cmd, text) {
            Ok(true) => return Ok(()),
            Ok(false) => return Err(format!("{} exited with an error", cmd[0])),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", cmd[0])),
        }
    }
    Err("no clipboard tool found (pbcopy, wl-copy, xclip or xsel)".into())
}

/// Run `cmd` with `text` on stdin; `Ok(success)` once it ran.
fn pipe_into(cmd: &[&str], text: &str) -> std::io::Result<bool> {
    let mut child = Command::new(cmd[0])
        .args(&cmd[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes())?;
    }
    Ok(child.wait()?.success())
}
