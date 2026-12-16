use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "ez", about = "Workspace and session manager", version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Write the target directory to this file instead of printing it (used by shell wrapper)
    #[arg(long, hide = true, global = true)]
    pub cd_file: Option<PathBuf>,

    /// Write post-exit shell commands to this file (sourced by shell wrapper after ez exits)
    #[arg(long, hide = true, global = true)]
    pub post_cmd_file: Option<PathBuf>,

    /// Disable colored output
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Enable debug logging (writes to a temp file, prints path on exit)
    #[arg(long, global = true)]
    pub debug: bool,

    /// Jump directly to a workspace root (skips root selection)
    #[arg(long, short)]
    pub workspace: Option<String>,

    /// Jump directly to a repo's session picker (skips root + directory selection)
    #[arg(long, short)]
    pub repo: Option<PathBuf>,

    /// Start the browser by a specific selection type (overrides `default_select_by` in config).
    /// Built-in: tree, workspace, repo, owner, label. Plugins can register additional views.
    #[arg(long, value_name = "MODE")]
    pub select_by: Option<String>,

    /// Show the full browser instead of auto-detecting the current repo
    #[arg(long, short)]
    pub all: bool,

    /// Action to perform when a session is accepted (Enter in the browser, or `ez session enter`).
    /// Overrides `on_enter` in config.
    /// "cd" (default): cd into the session's worktree.
    /// A session plugin-bind label/name such as "tmux": run that bind instead.
    #[arg(long, value_name = "ACTION")]
    pub on_enter: Option<String>,

    /// Action to perform right after a session is created (picker Alt-n, or `ez session new`).
    /// Overrides `on_create` in config.
    /// "none" (default): do nothing. "cd": cd into the new worktree.
    /// A session plugin-bind label/name such as "tmux": attach/create its tmux session.
    #[arg(long, value_name = "ACTION")]
    pub on_create: Option<String>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Clone a repository and register it
    Clone {
        /// Git URL to clone
        url: String,
        /// Local path to clone into
        path: Option<PathBuf>,
    },

    /// Register an existing repository
    Add {
        /// Path to the repository (default: current directory)
        path: Option<PathBuf>,
        /// Print the registered entry as JSON (`repo list --json`'s shape plus
        /// `already_registered`); a repo that is already registered succeeds
        #[arg(long)]
        json: bool,
    },

    /// Remove (unregister) a repository
    Remove {
        /// Repo name, ID, or path
        name: String,
        /// Also delete all session metadata and plugin state
        #[arg(long)]
        purge: bool,
    },

    /// Session management
    #[command(alias = "s")]
    Session {
        #[command(subcommand)]
        command: SessionCommand,
    },

    /// Repository management
    #[command(alias = "r")]
    Repo {
        #[command(subcommand)]
        command: RepoCommand,
    },

    /// Project folders under the configured workspace roots
    Workspace {
        #[command(subcommand)]
        command: WorkspaceCommand,
    },

    /// Plugin management
    Plugin {
        #[command(subcommand)]
        command: PluginCommand,
    },

    /// Configuration management
    Config {
        #[command(subcommand)]
        command: Option<ConfigCommand>,
    },

    /// Cd to the path of the current session's worktree.
    /// Resolves the current session from tmux user options, the zellij session
    /// name, or the working directory, then writes its path to --cd-file
    /// (or prints it).
    CdToSession,

    /// Initialize shell integration (prints shell function to eval)
    InitShell {
        /// Shell type: bash, zsh, fish, pwsh
        #[arg(default_value = "zsh")]
        shell: String,
    },

    /// Generate shell completions
    Completions {
        /// Shell to generate completions for
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },

    /// Preview helper for fzf (hidden)
    #[command(hide = true)]
    Preview {
        path: PathBuf,
        /// Show session action keybinds in preview
        #[arg(long, hide = true)]
        session_actions: bool,
        /// Session ID for session-specific preview
        #[arg(long, hide = true)]
        session_id: Option<String>,
    },

    /// Manage the background daemon (PR status updates, etc.)
    Daemon {
        #[command(subcommand)]
        command: DaemonCommand,
    },

    /// Background session create/delete jobs (`session new -b`, the native picker)
    Job {
        #[command(subcommand)]
        command: JobCommand,
    },
}

#[derive(Subcommand)]
pub enum JobCommand {
    /// Run a queued job to completion (spawned detached by the browser)
    #[command(hide = true)]
    Run {
        /// Job id
        id: String,
    },
    /// List background jobs that are running or not yet reported
    #[command(alias = "ls")]
    List {
        /// Output as JSON: {dir, jobs: [{id, repo_id, repo_path, path, session_name, kind, status, stage, error, log, started_at, finished_at}]}
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
pub enum DaemonCommand {
    /// Start the daemon in the background
    Start,

    /// Stop the running daemon
    Stop,

    /// Show whether the daemon is running
    Status,

    /// Run the daemon loop in the foreground (internal, used by `start`)
    #[command(hide = true)]
    Run,
}

#[derive(Subcommand)]
pub enum SessionCommand {
    /// Create a new session
    #[command(alias = "n")]
    New {
        /// Session name (prompted if omitted)
        name: Option<String>,
        /// Parent session name (creates a child session)
        #[arg(long, short)]
        parent: Option<String>,
        /// Repository name or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
        /// Force interactive name builder even when a name is provided
        #[arg(long, short)]
        interactive: bool,
        /// Create a bare session (no worktree, skips git-worktree plugin)
        #[arg(long)]
        bare: bool,
        /// Run the plugin hooks (worktree, env fork, ...) and the on_create
        /// action in a detached background job, then return immediately
        #[arg(long, short)]
        background: bool,
        /// Print the created session as JSON and never prompt: each yes/no
        /// question takes its default. In the foreground the on_create action
        /// is skipped; with --background the job runs it and the JSON describes
        /// the job. For callers without a terminal, such as the herdr desktop app
        #[arg(long, requires = "name", conflicts_with = "interactive")]
        json: bool,
    },

    /// List sessions for a repository
    #[command(alias = "ls")]
    List {
        /// Repository name or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
        /// Show as flat list instead of tree
        #[arg(long)]
        flat: bool,
        /// Output as JSON array
        #[arg(long)]
        json: bool,
        /// List sessions for every registered repo (cannot be combined with --repo).
        /// With --json, emits one object per repo: {id, name, path, sessions}.
        #[arg(long)]
        all: bool,
    },

    /// Register an existing git worktree as a session
    Register {
        /// Path inside the existing worktree (default: current directory)
        path: Option<PathBuf>,
        /// Session name (default: current branch name)
        #[arg(long, short)]
        name: Option<String>,
        /// Parent session name
        #[arg(long, short)]
        parent: Option<String>,
        /// Repository name or path (default: detected from worktree)
        #[arg(long, short)]
        repo: Option<String>,
    },

    /// Delete a session
    #[command(alias = "rm")]
    Delete {
        /// Session name (default: detect current session and prompt)
        name: Option<String>,
        /// Repository name or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
        /// Delete children and dirty worktrees without prompting
        #[arg(long)]
        force: bool,
        /// Run the plugin teardown hooks in a detached background job and
        /// return as soon as the session records are removed
        #[arg(long, short)]
        background: bool,
    },

    /// Enter a session
    Enter {
        /// Session name
        name: String,
        /// Repository name or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
    },

    /// Exit the current session
    Exit,

    /// Rename a session
    Rename {
        /// Current session name
        name: String,
        /// New name
        new_name: String,
        /// Repository name or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
    },

    /// Create a session from current dirty changes
    FromDirty {
        /// Session name
        name: String,
        /// Repository name or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
        /// Parent session name (default: current session)
        #[arg(long, short)]
        parent: Option<String>,
    },

    /// Manage labels on a session
    Label {
        #[command(subcommand)]
        command: SessionLabelCommand,
    },

    /// Session notes (open, cd, path)
    Note {
        #[command(subcommand)]
        command: SessionNoteCommand,
    },

    /// Manage environment variables on a session
    Env {
        #[command(subcommand)]
        command: SessionEnvCommand,
    },
}

#[derive(Subcommand)]
pub enum SessionNoteCommand {
    /// Open the session's README.md in the configured editor
    Open {
        /// Session name (default: detect current session)
        #[arg(long, short)]
        name: Option<String>,
        /// Repository name or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
    },

    /// Cd into the session's notes directory
    Cd {
        /// Session name (default: detect current session)
        #[arg(long, short)]
        name: Option<String>,
        /// Repository name or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
    },

    /// Print the notes directory path (for scripting)
    Path {
        /// Session name (default: detect current session)
        #[arg(long, short)]
        name: Option<String>,
        /// Repository name or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum RepoCommand {
    /// List registered repositories
    #[command(alias = "ls")]
    List {
        /// Only show repos carrying this label
        #[arg(long)]
        label: Option<String>,
        /// Output as JSON array: [{id, name, path, is_git, default_branch,
        /// remote_url, labels, last_accessed, branch, sessions}]
        #[arg(long)]
        json: bool,
        /// Order: lru (most recently accessed first) or alpha (by name).
        /// Default: registration order
        #[arg(long, value_parser = ["lru", "alpha"])]
        sort: Option<String>,
        /// Show at most this many repos (applied after sorting)
        #[arg(long)]
        limit: Option<usize>,
    },

    /// List a repository's branches, most recently committed first
    #[command(alias = "br")]
    Branches {
        /// Repository name, ID or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
        /// Output as JSON array: [{name, committed_at, is_default, current,
        /// remote_only, checkout, session}]
        #[arg(long)]
        json: bool,
        /// Show at most this many branches
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },

    /// Record that a repository was just used (moves it up in `--sort lru`)
    Touch {
        /// Repo name, ID or path
        name: String,
    },

    /// Unregister a repository
    #[command(alias = "rm")]
    Remove {
        /// Repo name or path
        name: String,
        /// Also delete all session metadata and plugin state
        #[arg(long)]
        purge: bool,
    },

    /// Manage labels on a repository
    Label {
        #[command(subcommand)]
        command: LabelCommand,
    },
}

#[derive(Subcommand)]
pub enum WorkspaceCommand {
    /// List the project folders under the workspace roots
    #[command(alias = "ls")]
    List {
        /// Output as JSON array: [{root, path, name, is_git, repo_id}]
        #[arg(long)]
        json: bool,
        /// Only projects that are not registered repos
        #[arg(long)]
        unregistered: bool,
        /// How many levels below each root to look
        #[arg(long, default_value_t = 2)]
        depth: usize,
    },
}

#[derive(Subcommand)]
pub enum LabelCommand {
    /// Add one or more labels
    Add {
        /// Repo name or path
        target: String,
        /// Labels to add (space-separated)
        #[arg(required = true)]
        labels: Vec<String>,
    },

    /// Remove one or more labels
    #[command(alias = "rm")]
    Remove {
        /// Repo name or path
        target: String,
        /// Labels to remove (space-separated)
        #[arg(required = true)]
        labels: Vec<String>,
    },

    /// List labels on a target, or group entries by label when no target is given
    #[command(alias = "ls")]
    List {
        /// Optional repo name or path — omit to list all labels across repos
        target: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum SessionEnvCommand {
    /// Set an environment variable on a session
    Set {
        /// Environment variable name
        key: String,
        /// Environment variable value
        value: String,
        /// Session name (default: detect current session)
        #[arg(long, short)]
        session: Option<String>,
        /// Repository name or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
    },

    /// List environment variables on a session
    List {
        /// Session name (default: detect current session)
        #[arg(long, short)]
        session: Option<String>,
        /// Repository name or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
        /// Output as JSON object
        #[arg(long)]
        json: bool,
    },

    /// Remove an environment variable from a session
    Unset {
        /// Environment variable name
        key: String,
        /// Session name (default: detect current session)
        #[arg(long, short)]
        session: Option<String>,
        /// Repository name or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum SessionLabelCommand {
    /// Add one or more labels to a session
    Add {
        /// Session name
        name: String,
        /// Labels to add (space-separated)
        #[arg(required = true)]
        labels: Vec<String>,
        /// Repository name or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
    },

    /// Remove one or more labels from a session
    #[command(alias = "rm")]
    Remove {
        /// Session name
        name: String,
        /// Labels to remove (space-separated)
        #[arg(required = true)]
        labels: Vec<String>,
        /// Repository name or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
    },

    /// List labels for a session, or group sessions by label when no name is given
    #[command(alias = "ls")]
    List {
        /// Optional session name — omit to list all session labels in the repo
        name: Option<String>,
        /// Repository name or path (default: current repo)
        #[arg(long, short)]
        repo: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum PluginCommand {
    /// List available plugins
    #[command(alias = "ls")]
    List,

    /// Enable a plugin
    Enable {
        /// Plugin name
        name: String,
    },

    /// Disable a plugin
    Disable {
        /// Plugin name
        name: String,
    },
}

#[derive(Subcommand)]
pub enum ConfigCommand {
    /// Interactive guided setup
    Init,

    /// Show current configuration
    Show,

    /// Open config in editor
    Edit,

    /// Add a workspace root directory
    AddRoot {
        /// Path to add as a workspace root
        path: String,
    },

    /// Remove a workspace root directory
    RemoveRoot {
        /// Path to remove
        path: String,
    },

    /// Set a configuration value
    Set {
        /// Key to set (e.g. "selector.backend", "plugin_timeout")
        key: String,
        /// Value to set
        value: String,
    },

    /// Get a configuration value
    Get {
        /// Key to get
        key: String,
    },
}
