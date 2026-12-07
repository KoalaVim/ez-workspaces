use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct EzConfig {
    /// Workspace root directories to browse (e.g. ["~/workspace/personal", "~/workspace/work"])
    #[serde(default)]
    pub workspace_roots: Vec<String>,

    /// Default shell for session enter
    #[serde(default)]
    pub default_shell: Option<String>,

    /// Editor for config editing
    #[serde(default)]
    pub editor: Option<String>,

    /// Interactive selector configuration
    #[serde(default)]
    pub selector: SelectorConfig,

    /// fzf-specific configuration
    #[serde(default)]
    pub fzf: FzfConfig,

    /// Keybindings for session actions
    #[serde(default)]
    pub keybinds: KeybindsConfig,

    /// Plugin configuration
    #[serde(default)]
    pub plugins: PluginsConfig,

    /// Plugin execution timeout in seconds
    #[serde(default = "default_plugin_timeout")]
    pub plugin_timeout: u64,

    /// Default selection type for the interactive browser (`tree`, `workspace`,
    /// `repo`, `owner`, `label`). Overridden by `--select-by` on the CLI.
    #[serde(default = "default_select_by")]
    pub default_select_by: String,

    /// Per-plugin user-facing settings. Keyed by plugin name.
    /// Example in config.toml:
    ///   [plugin_settings.tmux]
    ///   auto_attach = true
    #[serde(default)]
    pub plugin_settings: HashMap<String, HashMap<String, toml::Value>>,

    /// Which name builder modes to offer when creating a new session
    /// interactively. When more than one mode is configured, the user picks
    /// which one to use; when only one is configured, it's used directly.
    #[serde(default = "default_name_builder_modes")]
    pub name_builder_modes: Vec<NameBuilderMode>,

    /// Stages used to build new session names interactively. Each stage
    /// becomes a separate prompt (with choices, "(none)", custom text, and a
    /// back keybind). After all configured stages, an additional final
    /// free-text prompt is always shown for the descriptive part. The parts
    /// are joined with "-"; "(none)" stages contribute nothing.
    /// Skipped entirely when a name is passed on the CLI or when creating
    /// the default ("main") session.
    #[serde(default = "default_session_name_stages")]
    pub session_name_stages: Vec<SessionNameStage>,

    /// Action to perform when a session is accepted (Enter in the picker or `ez session enter`).
    /// `"cd"` (default): cd into the session's worktree.
    /// A session plugin-bind label/name such as `"tmux"`: run that bind's hook instead.
    /// Overridden per-invocation by `--on-enter <ACTION>`.
    #[serde(default = "default_on_enter")]
    pub on_enter: String,

    /// Action to perform right after a session is created (picker Alt-n or `ez session new`).
    /// `"none"` (default): do nothing after creation.
    /// `"cd"`: cd into the new session's worktree.
    /// A session plugin-bind label/name such as `"tmux"`: attach/create its tmux session.
    /// Overridden per-invocation by `--on-create <ACTION>`.
    #[serde(default = "default_on_create")]
    pub on_create: String,

    /// Default sort mode for the interactive browser (`"alpha"` or `"lru"`).
    #[serde(default = "default_sort")]
    pub default_sort: String,

    /// Whether to copy Cursor IDE conversations when renaming a session.
    #[serde(default)]
    pub copy_cursor_conversations: bool,

    /// Command used to open session note files (default: "$EDITOR").
    /// "$EDITOR" is resolved from the environment at runtime.
    #[serde(default = "default_note_open_command")]
    pub note_open_command: String,

    /// Settings for the native TUI backend (`selector.backend = "native"`).
    #[serde(default)]
    pub native: NativeConfig,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SessionNameStage {
    /// Prompt label shown to the user.
    pub name: String,
    /// Stage kind: "choice" shows an fzf list (with `(custom)` and `(none)`
    /// sentinels); "text" goes straight to a free-text prompt.
    #[serde(default)]
    pub kind: StageKind,
    /// Pickable choices for `kind = "choice"` stages. Ignored for `text`.
    /// May be empty — the user can still pick `(custom)` or `(none)`.
    #[serde(default)]
    pub choices: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NameBuilderMode {
    FullName,
    BuildFromParts,
    GitHubPr,
    JiraUrl,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StageKind {
    #[default]
    Choice,
    /// Free-text input. Empty input is treated like `(none)` — the part is
    /// skipped. Ctrl-P still goes back to the previous stage.
    Text,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SelectorConfig {
    /// Selector backend: "native" (default) or "fzf"
    #[serde(default = "default_selector_backend")]
    pub backend: String,

    /// Extra fzf flags (deprecated, use [fzf] section)
    #[serde(default)]
    pub fzf_opts: Option<String>,
}

/// Accepted values for `selector.backend`.
pub const SELECTOR_BACKENDS: [&str; 2] = ["native", "fzf"];

/// Parsed `selector.backend`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectorBackend {
    Fzf,
    Native,
}

impl SelectorBackend {
    /// Parse a backend name; the error lists the accepted values.
    pub fn parse(s: &str) -> Result<Self, crate::error::EzError> {
        match s {
            "fzf" => Ok(Self::Fzf),
            "native" => Ok(Self::Native),
            other => Err(crate::error::EzError::Config(format!(
                "Unknown selector backend '{other}'. Accepted values: {}",
                SELECTOR_BACKENDS.join(", ")
            ))),
        }
    }
}

/// `[native]` section: options of the native TUI backend.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct NativeConfig {
    /// Preview pane width as a percentage of the screen (default: 50).
    #[serde(default = "default_native_preview_ratio")]
    pub preview_ratio: u16,

    /// Draw the last-seen rows immediately on start (default: true).
    #[serde(default = "default_native_snapshot")]
    pub snapshot: bool,
}

impl Default for NativeConfig {
    fn default() -> Self {
        Self {
            preview_ratio: default_native_preview_ratio(),
            snapshot: default_native_snapshot(),
        }
    }
}

fn default_native_preview_ratio() -> u16 {
    50
}

fn default_native_snapshot() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FzfConfig {
    /// fzf height (e.g. "90%", "100%", "20")
    #[serde(default = "default_fzf_height")]
    pub height: String,

    /// Extra fzf flags
    #[serde(default)]
    pub extra_opts: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct KeybindsConfig {
    /// Create new child session (default: "alt-n")
    #[serde(default = "default_bind_new")]
    pub new_session: String,

    /// Delete session (default: "alt-d")
    #[serde(default = "default_bind_delete")]
    pub delete_session: String,

    /// Rename session (default: "alt-r")
    #[serde(default = "default_bind_rename")]
    pub rename_session: String,

    /// Switch to tree view (default: "ctrl-t")
    #[serde(default = "default_bind_view_tree")]
    pub view_tree: String,

    /// Switch to workspace view (default: "ctrl-w")
    #[serde(default = "default_bind_view_workspace")]
    pub view_workspace: String,

    /// Switch to repo view (default: "ctrl-e"; ctrl-r reserved by fzf history)
    #[serde(default = "default_bind_view_repo")]
    pub view_repo: String,

    /// Switch to owner view (default: "ctrl-o")
    #[serde(default = "default_bind_view_owner")]
    pub view_owner: String,

    /// Switch to label view (default: "ctrl-g"; ctrl-l reserved by terminal clear)
    #[serde(default = "default_bind_view_label")]
    pub view_label: String,

    /// Switch to the next view tab, wrapping around (default: "tab")
    #[serde(default = "default_bind_view_next")]
    pub view_next: String,

    /// Switch to the previous view tab, wrapping around (default: "btab" i.e. Shift-Tab)
    #[serde(default = "default_bind_view_prev")]
    pub view_prev: String,

    /// Edit labels on the selected item (default: "alt-l")
    #[serde(default = "default_bind_edit_labels")]
    pub edit_labels: String,

    /// Cd into session worktree (default: "alt-c")
    #[serde(default = "default_bind_cd_session")]
    pub cd_session: String,

    /// Create new bare session (default: "alt-N" i.e. Alt-Shift-N)
    #[serde(default = "default_bind_new_bare")]
    pub new_bare_session: String,

    /// Toggle sort mode between Alpha and LRU (default: "ctrl-s")
    #[serde(default = "default_bind_sort_toggle")]
    pub sort_toggle: String,

    /// Create session from dirty changes (default: "alt-s")
    #[serde(default = "default_bind_from_dirty")]
    pub session_from_dirty: String,

    /// Clone a repo into the browsed directory (default: "alt-a")
    #[serde(default = "default_bind_clone_repo")]
    pub clone_repo: String,

    /// Remove repo from the repo view (default: "alt-d")
    #[serde(default = "default_bind_remove_repo")]
    pub remove_repo: String,

    /// Open session note README in editor (default: "alt-i")
    #[serde(default = "default_bind_note_open")]
    pub note_open: String,

    /// Cd into session notes directory (default: "alt-I" i.e. Alt-Shift-I)
    #[serde(default = "default_bind_note_cd")]
    pub note_cd: String,

    /// Copy the selected session/worktree or repo path to the clipboard (default: "alt-y")
    #[serde(default = "default_bind_copy_path")]
    pub copy_path: String,

    /// Second key for `copy_path` (default: "ctrl-y")
    #[serde(default = "default_bind_copy_path_alt")]
    pub copy_path_alt: String,

    /// Switch to the global browser view from the session picker (default: "ctrl-a")
    #[serde(default = "default_bind_view_all")]
    pub view_all: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct PluginsConfig {
    /// List of enabled plugin names
    #[serde(default)]
    pub enabled: Vec<String>,

    /// Override default plugin directory
    #[serde(default)]
    pub plugin_dir: Option<PathBuf>,
}

impl Default for EzConfig {
    fn default() -> Self {
        Self {
            workspace_roots: Vec::new(),
            default_shell: None,
            editor: None,
            selector: SelectorConfig::default(),
            fzf: FzfConfig::default(),
            keybinds: KeybindsConfig::default(),
            plugins: PluginsConfig::default(),
            plugin_timeout: default_plugin_timeout(),
            default_select_by: default_select_by(),
            plugin_settings: HashMap::new(),
            name_builder_modes: default_name_builder_modes(),
            session_name_stages: default_session_name_stages(),
            on_enter: default_on_enter(),
            on_create: default_on_create(),
            default_sort: default_sort(),
            copy_cursor_conversations: false,
            note_open_command: default_note_open_command(),
            native: NativeConfig::default(),
        }
    }
}

impl Default for SelectorConfig {
    fn default() -> Self {
        Self {
            backend: default_selector_backend(),
            fzf_opts: None,
        }
    }
}

impl Default for FzfConfig {
    fn default() -> Self {
        Self {
            height: default_fzf_height(),
            extra_opts: None,
        }
    }
}

impl Default for KeybindsConfig {
    fn default() -> Self {
        Self {
            new_session: default_bind_new(),
            delete_session: default_bind_delete(),
            rename_session: default_bind_rename(),
            view_tree: default_bind_view_tree(),
            view_workspace: default_bind_view_workspace(),
            view_repo: default_bind_view_repo(),
            view_owner: default_bind_view_owner(),
            view_label: default_bind_view_label(),
            view_next: default_bind_view_next(),
            view_prev: default_bind_view_prev(),
            edit_labels: default_bind_edit_labels(),
            cd_session: default_bind_cd_session(),
            new_bare_session: default_bind_new_bare(),
            sort_toggle: default_bind_sort_toggle(),
            session_from_dirty: default_bind_from_dirty(),
            clone_repo: default_bind_clone_repo(),
            remove_repo: default_bind_remove_repo(),
            note_open: default_bind_note_open(),
            note_cd: default_bind_note_cd(),
            copy_path: default_bind_copy_path(),
            copy_path_alt: default_bind_copy_path_alt(),
            view_all: default_bind_view_all(),
        }
    }
}

fn default_selector_backend() -> String {
    "native".into()
}

fn default_fzf_height() -> String {
    "100%".into()
}

fn default_bind_new() -> String {
    "alt-n".into()
}

fn default_bind_delete() -> String {
    "alt-d".into()
}

fn default_bind_rename() -> String {
    "alt-r".into()
}

fn default_bind_view_tree() -> String {
    "ctrl-t".into()
}

fn default_bind_view_workspace() -> String {
    "ctrl-w".into()
}

fn default_bind_view_repo() -> String {
    "ctrl-e".into()
}

fn default_bind_view_owner() -> String {
    "ctrl-o".into()
}

fn default_bind_view_label() -> String {
    "ctrl-g".into()
}

fn default_bind_view_next() -> String {
    "tab".into()
}

fn default_bind_view_prev() -> String {
    "btab".into()
}

fn default_bind_edit_labels() -> String {
    "alt-l".into()
}

fn default_bind_cd_session() -> String {
    "ctrl-d".into()
}

fn default_bind_sort_toggle() -> String {
    "ctrl-s".into()
}

fn default_bind_new_bare() -> String {
    "alt-N".into()
}

fn default_bind_from_dirty() -> String {
    "alt-s".into()
}

fn default_bind_clone_repo() -> String {
    "alt-a".into()
}

fn default_bind_remove_repo() -> String {
    "alt-d".into()
}

fn default_bind_note_open() -> String {
    "alt-i".into()
}

fn default_bind_note_cd() -> String {
    "alt-I".into()
}

fn default_bind_copy_path() -> String {
    "alt-y".into()
}

fn default_bind_copy_path_alt() -> String {
    "ctrl-y".into()
}

impl KeybindsConfig {
    /// Map a secondary key to the primary key string of its action, so
    /// handlers comparing against the primary binding also see the alias.
    pub fn canonical<'a>(&'a self, key: &'a str) -> &'a str {
        if key == self.copy_path_alt {
            &self.copy_path
        } else {
            key
        }
    }
}

fn default_bind_view_all() -> String {
    "ctrl-a".into()
}

fn default_note_open_command() -> String {
    "$EDITOR".into()
}

fn default_plugin_timeout() -> u64 {
    30
}

fn default_select_by() -> String {
    "workspace".into()
}

fn default_on_enter() -> String {
    "cd".into()
}

fn default_on_create() -> String {
    "none".into()
}

fn default_sort() -> String {
    "lru".into()
}

fn default_session_name_stages() -> Vec<SessionNameStage> {
    vec![
        SessionNameStage {
            name: "prefix".into(),
            kind: StageKind::Choice,
            choices: vec!["feat".into(), "fix".into(), "chore".into()],
        },
        SessionNameStage {
            name: "ticket-prefix".into(),
            kind: StageKind::Choice,
            choices: Vec::new(),
        },
        SessionNameStage {
            name: "ticket-number".into(),
            kind: StageKind::Text,
            choices: Vec::new(),
        },
    ]
}

fn default_name_builder_modes() -> Vec<NameBuilderMode> {
    vec![
        NameBuilderMode::FullName,
        NameBuilderMode::BuildFromParts,
        NameBuilderMode::GitHubPr,
        NameBuilderMode::JiraUrl,
    ]
}
