pub mod bundled;
pub mod model;
pub mod progress;
pub mod protocol;
pub mod runner;

use std::collections::{HashMap, HashSet};
use std::fs;

use colored::Colorize;

use crate::cli::PluginCommand;
use crate::config::model::EzConfig;
use crate::error::{EzError, Result};
use crate::paths;
use crate::repo::model::{RepoEntry, RepoMeta};
use crate::session::model::{Session, SessionTree};
use model::{HookType, PluginManifest};
use protocol::{
    HookRequest, HookResponse, NameResolveContext, PluginConfig, RenameContext, RepoInfo,
    SessionInfo, ViewContext,
};

/// Dispatch plugin subcommands.
pub fn dispatch(command: PluginCommand) -> Result<()> {
    match command {
        PluginCommand::List => list_plugins(),
        PluginCommand::Enable { name } => enable_plugin(&name),
        PluginCommand::Disable { name } => disable_plugin(&name),
    }
}

fn list_plugins() -> Result<()> {
    let config = crate::config::load()?;
    let plugins_dir = resolve_plugins_dir(&config)?;
    bundled::ensure_bundled_plugins(&plugins_dir)?;

    let entries = fs::read_dir(&plugins_dir)?;
    let mut rows: Vec<(String, bool, String)> = Vec::new();

    for entry in entries.flatten() {
        if entry.file_type()?.is_dir() {
            let manifest_path = entry.path().join("manifest.toml");
            if manifest_path.exists() {
                if let Ok(contents) = fs::read_to_string(&manifest_path) {
                    if let Ok(manifest) = toml::from_str::<PluginManifest>(&contents) {
                        let enabled = config.plugins.enabled.contains(&manifest.name);
                        rows.push((manifest.name, enabled, manifest.description));
                    }
                }
            }
        }
    }

    if rows.is_empty() {
        println!(
            "{} {}",
            "No plugins found in".yellow(),
            plugins_dir.display()
        );
        return Ok(());
    }

    let status_label = |enabled: bool| if enabled { "enabled" } else { "disabled" };
    let name_w = rows.iter().map(|(n, _, _)| n.len()).max().unwrap().max(4);
    let status_w = 8; // "disabled" is the longest status string

    println!(
        "{:<name_w$}   {:<status_w$}   {}",
        "Name".bold(),
        "Status".bold(),
        "Description".bold(),
    );
    println!(
        "{}   {}   {}",
        "─".repeat(name_w),
        "─".repeat(status_w),
        "─".repeat(11),
    );

    for (name, enabled, description) in &rows {
        let status = if *enabled {
            format!("{:<status_w$}", status_label(true).green())
        } else {
            format!("{:<status_w$}", status_label(false).dimmed())
        };
        println!("{:<name_w$}   {}   {}", name.cyan(), status, description);
    }

    Ok(())
}

fn enable_plugin(name: &str) -> Result<()> {
    let mut config = crate::config::load()?;
    if config.plugins.enabled.contains(&name.to_string()) {
        println!(
            "{}",
            format!("Plugin '{name}' is already enabled.").yellow()
        );
        return Ok(());
    }

    // Ensure bundled plugins are extracted
    let plugins_dir = resolve_plugins_dir(&config)?;
    bundled::ensure_bundled_plugins(&plugins_dir)?;
    let plugin_dir = plugins_dir.join(name);
    if !plugin_dir.join("manifest.toml").exists() {
        return Err(EzError::PluginNotFound(name.into()));
    }

    config.plugins.enabled.push(name.to_string());
    crate::config::save(&config)?;
    println!("{} {name}", "Enabled plugin:".green());
    Ok(())
}

fn disable_plugin(name: &str) -> Result<()> {
    let mut config = crate::config::load()?;
    config.plugins.enabled.retain(|n| n != name);
    crate::config::save(&config)?;
    println!("{} {name}", "Disabled plugin:".green());
    Ok(())
}

/// Run hooks on all enabled plugins for a given event.
/// Returns any `post_shell_commands` collected from plugin responses.
pub fn run_hooks(
    hook: HookType,
    repo_entry: &RepoEntry,
    repo_meta: &RepoMeta,
    session: Option<&Session>,
    config: &EzConfig,
    tree: &mut SessionTree,
) -> Result<Vec<String>> {
    let plugins_dir = resolve_plugins_dir(config)?;
    bundled::ensure_bundled_plugins(&plugins_dir)?;

    log::debug!(
        "run_hooks: hook={:?} repo={} enabled_plugins={:?}",
        hook,
        repo_entry.name,
        config.plugins.enabled
    );

    // Load manifests for all enabled plugins that handle this hook, then
    // sort so plugins that mutate session.path run first. This ensures
    // downstream plugins (e.g. tmux) see the resolved worktree path set by
    // earlier plugins (e.g. git-worktree).
    let mut plugins: Vec<(String, PluginManifest)> = Vec::new();
    for plugin_name in &config.plugins.enabled {
        let manifest_path = plugins_dir.join(plugin_name).join("manifest.toml");
        if !manifest_path.exists() {
            log::debug!(
                "plugin [{}]: manifest not found at {}",
                plugin_name,
                manifest_path.display()
            );
            continue;
        }
        let manifest_contents = fs::read_to_string(&manifest_path)?;
        let manifest: PluginManifest = toml::from_str(&manifest_contents)?;
        if !manifest.hooks.contains(&hook) {
            log::debug!(
                "plugin [{}]: skipping, does not handle {:?}",
                plugin_name,
                hook
            );
            continue;
        }
        plugins.push((plugin_name.clone(), manifest));
    }
    // Sort: path-mutators first, higher priority first within that group.
    plugins.sort_by_key(|(_, m)| (!m.mutates_session_path, std::cmp::Reverse(m.priority)));
    log::debug!(
        "hook={:?} plugin order: {:?}",
        hook,
        plugins
            .iter()
            .map(|(n, m)| format!("{}(mutates_path={})", n, m.mutates_session_path))
            .collect::<Vec<_>>()
    );

    let hook_start = std::time::Instant::now();
    let mut collected_post_commands: Vec<String> = Vec::new();

    for (plugin_name, manifest) in &plugins {
        let plugin_dir = plugins_dir.join(plugin_name);

        log::debug!("plugin [{}]: running {:?} hook", plugin_name, hook);

        // Refresh session from tree so this plugin sees mutations applied by
        // earlier plugins in this hook batch (e.g. git-worktree sets
        // session.path, which tmux then needs to start its session in the
        // worktree dir rather than the repo root).
        let current_session = session.and_then(|s| tree.find_by_id(&s.id)).or(session);
        log::debug!(
            "plugin [{}]: input session.path={:?}",
            plugin_name,
            current_session.and_then(|s| s.path.as_ref())
        );
        let request = build_request(
            &hook,
            repo_entry,
            repo_meta,
            current_session,
            tree,
            plugin_name,
            config,
        );

        let plugin_start = std::time::Instant::now();
        match runner::execute(manifest, &plugin_dir, &request, config.plugin_timeout) {
            Ok(response) => {
                let elapsed_ms = plugin_start.elapsed().as_millis();
                if elapsed_ms >= 100 {
                    eprintln!(
                        "{}",
                        format!("[plugin:{}] done ({}ms)", plugin_name, elapsed_ms).dimmed()
                    );
                }
                log::debug!(
                    "plugin [{}]: response success={} mutations.path={:?}",
                    plugin_name,
                    response.success,
                    response
                        .session_mutations
                        .as_ref()
                        .and_then(|m| m.path.as_ref())
                );
                // Apply session mutations
                if let (Some(mutations), Some(sess)) = (&response.session_mutations, session) {
                    if let Some(s) = tree.sessions.iter_mut().find(|s| s.id == sess.id) {
                        if let Some(path) = &mutations.path {
                            s.path = Some(path.clone());
                            log::debug!(
                                "plugin [{}]: applied path mutation; session.path={:?}",
                                plugin_name,
                                s.path
                            );
                        }
                        for (k, v) in &mutations.env {
                            s.env.insert(k.clone(), v.clone());
                            std::env::set_var(k, v);
                            log::debug!(
                                "plugin [{}]: propagated env {}={} to process",
                                plugin_name,
                                k,
                                v
                            );
                        }
                        s.plugin_state.extend(
                            mutations
                                .plugin_state
                                .iter()
                                .map(|(k, v)| (k.clone(), v.clone())),
                        );
                    }
                }

                // Execute shell commands
                if !response.shell_commands.is_empty() {
                    runner::run_shell_commands(&response.shell_commands)?;
                }
                collected_post_commands.extend(response.post_shell_commands);
            }
            Err(e) => {
                eprintln!(
                    "{}",
                    format!(
                        "[plugin:{}] failed ({}ms)",
                        plugin_name,
                        plugin_start.elapsed().as_millis()
                    )
                    .red()
                );
                // For enter/exit hooks, warn but don't abort
                match hook {
                    HookType::OnSessionEnter | HookType::OnSessionExit => {
                        eprintln!("Warning: {e}");
                    }
                    _ => return Err(e),
                }
            }
        }
    }

    let total = hook_start.elapsed();
    if total.as_millis() >= 500 {
        eprintln!(
            "{}",
            format!("plugins completed in {}ms", total.as_millis()).dimmed()
        );
    }

    Ok(collected_post_commands)
}

/// Run hooks with a rename context attached to the request.
/// Used by session rename to pass old/new names and paths to plugins.
pub fn run_hooks_with_rename(
    hook: HookType,
    repo_entry: &RepoEntry,
    repo_meta: &RepoMeta,
    session: Option<&Session>,
    config: &EzConfig,
    tree: &mut SessionTree,
    rename_context: Option<RenameContext>,
) -> Result<()> {
    let plugins_dir = resolve_plugins_dir(config)?;
    bundled::ensure_bundled_plugins(&plugins_dir)?;

    log::debug!(
        "run_hooks_with_rename: hook={:?} repo={} rename_context={:?}",
        hook,
        repo_entry.name,
        rename_context
    );

    let mut plugins: Vec<(String, PluginManifest)> = Vec::new();
    for plugin_name in &config.plugins.enabled {
        let manifest_path = plugins_dir.join(plugin_name).join("manifest.toml");
        if !manifest_path.exists() {
            continue;
        }
        let manifest_contents = fs::read_to_string(&manifest_path)?;
        let manifest: PluginManifest = toml::from_str(&manifest_contents)?;
        if !manifest.hooks.contains(&hook) {
            continue;
        }
        plugins.push((plugin_name.clone(), manifest));
    }
    plugins.sort_by_key(|(_, m)| (!m.mutates_session_path, std::cmp::Reverse(m.priority)));

    for (plugin_name, manifest) in &plugins {
        let plugin_dir = plugins_dir.join(plugin_name);
        let current_session = session.and_then(|s| tree.find_by_id(&s.id)).or(session);
        let mut request = build_request(
            &hook,
            repo_entry,
            repo_meta,
            current_session,
            tree,
            plugin_name,
            config,
        );
        request.rename_context = rename_context.clone();

        match runner::execute(manifest, &plugin_dir, &request, config.plugin_timeout) {
            Ok(response) => {
                log::debug!(
                    "run_hooks_with_rename: plugin [{}] response success={}",
                    plugin_name,
                    response.success
                );
            }
            Err(e) => {
                log::debug!(
                    "run_hooks_with_rename: plugin [{}] error: {}",
                    plugin_name,
                    e
                );
            }
        }
    }

    Ok(())
}

fn build_request(
    hook: &HookType,
    repo_entry: &RepoEntry,
    repo_meta: &RepoMeta,
    session: Option<&Session>,
    tree: &SessionTree,
    plugin_name: &str,
    config: &EzConfig,
) -> HookRequest {
    let repo_info = RepoInfo {
        id: repo_entry.id.clone(),
        path: repo_entry.path.clone(),
        remote_url: repo_meta.remote_url.clone(),
        default_branch: repo_meta.default_branch.clone(),
        is_git: repo_entry.is_git,
    };

    let session_info = session.map(|s| {
        let parent = s.parent_id.as_ref().and_then(|pid| tree.find_by_id(pid));
        SessionInfo {
            id: s.id.clone(),
            name: s.name.clone(),
            parent_id: s.parent_id.clone(),
            parent_name: parent.map(|p| p.name.clone()),
            parent_is_default: parent.map(|p| p.is_default),
            path: s.path.clone(),
            env: s.env.clone(),
            plugin_state: s.plugin_state.clone(),
            is_default: s.is_default,
            start_point: s.env.get("ez_start_point").cloned(),
        }
    });

    let user_config = config
        .plugin_settings
        .get(plugin_name)
        .cloned()
        .unwrap_or_default();

    let plugin_config = PluginConfig {
        plugin_state: repo_meta
            .plugin_state
            .get(plugin_name)
            .and_then(|v| {
                if let toml::Value::Table(t) = v {
                    Some(t.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                } else {
                    None
                }
            })
            .unwrap_or_default(),
        user_config,
    };

    let sessions_info = if *hook == HookType::OnAttachedSessions {
        tree.sessions
            .iter()
            .map(|s| {
                let parent = s.parent_id.as_ref().and_then(|pid| tree.find_by_id(pid));
                SessionInfo {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    parent_id: s.parent_id.clone(),
                    parent_name: parent.map(|p| p.name.clone()),
                    parent_is_default: parent.map(|p| p.is_default),
                    path: s.path.clone(),
                    env: s.env.clone(),
                    plugin_state: s.plugin_state.clone(),
                    is_default: s.is_default,
                    start_point: None,
                }
            })
            .collect()
    } else {
        Vec::new()
    };

    HookRequest {
        hook: hook.clone(),
        repo: repo_info,
        session: session_info,
        config: plugin_config,
        bind_context: None,
        view_context: None,
        name_resolve_context: None,
        rename_context: None,
        sessions: sessions_info,
    }
}

/// Run the OnAttachedSessions hook across enabled plugins and return the
/// union of all session IDs reported as attached.
pub fn get_attached_sessions(
    repo_entry: &RepoEntry,
    repo_meta: &RepoMeta,
    tree: &SessionTree,
    config: &EzConfig,
) -> HashSet<String> {
    let mut attached = HashSet::new();

    let plugins_dir = match resolve_plugins_dir(config) {
        Ok(d) => d,
        Err(_) => return attached,
    };
    let _ = bundled::ensure_bundled_plugins(&plugins_dir);

    let mut jobs = Vec::new();
    for plugin_name in &config.plugins.enabled {
        let manifest_path = plugins_dir.join(plugin_name).join("manifest.toml");
        if !manifest_path.exists() {
            continue;
        }
        let manifest: PluginManifest = match fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
        {
            Some(m) => m,
            None => continue,
        };
        if !manifest.hooks.contains(&HookType::OnAttachedSessions) {
            continue;
        }
        let request = build_request(
            &HookType::OnAttachedSessions,
            repo_entry,
            repo_meta,
            None,
            tree,
            plugin_name,
            config,
        );
        jobs.push((
            plugin_name,
            manifest,
            plugins_dir.join(plugin_name),
            request,
        ));
    }

    // Hooks are independent subprocesses: run them side by side.
    std::thread::scope(|s| {
        let handles: Vec<_> = jobs
            .iter()
            .map(|(name, manifest, dir, request)| {
                let handle =
                    s.spawn(move || runner::execute(manifest, dir, request, config.plugin_timeout));
                (name, handle)
            })
            .collect();
        for (name, handle) in handles {
            match handle.join() {
                Ok(Ok(response)) => attached.extend(response.attached_sessions),
                Ok(Err(e)) => {
                    log::debug!("plugin [{}]: OnAttachedSessions failed: {}", name, e)
                }
                Err(_) => log::debug!("plugin [{}]: OnAttachedSessions panicked", name),
            }
        }
    });
    attached
}

fn resolve_plugins_dir(config: &EzConfig) -> Result<std::path::PathBuf> {
    if let Some(dir) = &config.plugins.plugin_dir {
        Ok(dir.clone())
    } else {
        paths::plugins_dir()
    }
}

/// Info about a plugin view collected from manifests, used by the browser.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PluginViewInfo {
    pub view_name: String,
    pub plugin_name: String,
    pub key: String,
    pub label: String,
}

/// Look up a plugin view by name across all enabled plugins.
/// Used by `--select-by` and `default_select_by` to resolve plugin view names.
pub fn find_plugin_view(name: &str, config: &EzConfig) -> Result<Option<PluginViewInfo>> {
    let plugins_dir = resolve_plugins_dir(config)?;
    bundled::ensure_bundled_plugins(&plugins_dir)?;

    for plugin_name in &config.plugins.enabled {
        let manifest_path = plugins_dir.join(plugin_name).join("manifest.toml");
        if !manifest_path.exists() {
            continue;
        }
        let manifest_contents = fs::read_to_string(&manifest_path)?;
        let manifest: PluginManifest = toml::from_str(&manifest_contents)?;

        for view in &manifest.views {
            if view.name == name {
                return Ok(Some(PluginViewInfo {
                    view_name: view.name.clone(),
                    plugin_name: plugin_name.clone(),
                    key: view.key.clone(),
                    label: view.label.clone(),
                }));
            }
        }
    }

    Ok(None)
}

/// Collect all plugin views from enabled plugins for a given context.
/// Returns (key, label, plugin_name, view_name) tuples.
/// Filters out views whose key conflicts with a core keybind.
pub fn collect_plugin_views(context: &str, config: &EzConfig) -> Result<Vec<PluginViewInfo>> {
    let plugins_dir = resolve_plugins_dir(config)?;
    bundled::ensure_bundled_plugins(&plugins_dir)?;

    let core_keys = core_keybind_keys(config);
    let mut views = Vec::new();

    for plugin_name in &config.plugins.enabled {
        let manifest_path = plugins_dir.join(plugin_name).join("manifest.toml");
        if !manifest_path.exists() {
            continue;
        }
        let manifest_contents = fs::read_to_string(&manifest_path)?;
        let manifest: PluginManifest = toml::from_str(&manifest_contents)?;

        for view in &manifest.views {
            if !view.contexts.iter().any(|c| c == context) {
                continue;
            }
            if core_keys.contains(&view.key.as_str()) {
                log::debug!(
                    "plugin [{}]: view '{}' key '{}' conflicts with core keybind, skipping",
                    plugin_name,
                    view.name,
                    view.key
                );
                continue;
            }
            views.push(PluginViewInfo {
                view_name: view.name.clone(),
                plugin_name: plugin_name.clone(),
                key: view.key.clone(),
                label: view.label.clone(),
            });
        }
    }

    Ok(views)
}

/// Execute a plugin's OnView hook and return the response (contains view_items).
pub fn run_view_hook(
    plugin_name: &str,
    view_name: &str,
    config: &EzConfig,
) -> Result<HookResponse> {
    let plugins_dir = resolve_plugins_dir(config)?;
    let plugin_dir = plugins_dir.join(plugin_name);
    let manifest_path = plugin_dir.join("manifest.toml");
    let manifest_contents = fs::read_to_string(&manifest_path)?;
    let manifest: PluginManifest = toml::from_str(&manifest_contents)?;

    // Build a minimal request — OnView doesn't need repo/session context.
    let user_config = config
        .plugin_settings
        .get(plugin_name)
        .cloned()
        .unwrap_or_default();

    let request = HookRequest {
        hook: HookType::OnView,
        repo: RepoInfo {
            id: String::new(),
            path: std::path::PathBuf::new(),
            remote_url: None,
            default_branch: None,
            is_git: true,
        },
        session: None,
        config: PluginConfig {
            plugin_state: HashMap::new(),
            user_config,
        },
        bind_context: None,
        view_context: Some(ViewContext {
            view_name: view_name.to_string(),
            selected_value: None,
            selected_display: None,
        }),
        name_resolve_context: None,
        rename_context: None,
        sessions: Vec::new(),
    };

    runner::execute(&manifest, &plugin_dir, &request, config.plugin_timeout)
}

/// Execute a plugin's OnViewSelect hook and return the response.
pub fn run_view_select_hook(
    plugin_name: &str,
    view_name: &str,
    selected_value: &str,
    selected_display: &str,
    config: &EzConfig,
) -> Result<HookResponse> {
    let plugins_dir = resolve_plugins_dir(config)?;
    let plugin_dir = plugins_dir.join(plugin_name);
    let manifest_path = plugin_dir.join("manifest.toml");
    let manifest_contents = fs::read_to_string(&manifest_path)?;
    let manifest: PluginManifest = toml::from_str(&manifest_contents)?;

    let user_config = config
        .plugin_settings
        .get(plugin_name)
        .cloned()
        .unwrap_or_default();

    let request = HookRequest {
        hook: HookType::OnViewSelect,
        repo: RepoInfo {
            id: String::new(),
            path: std::path::PathBuf::new(),
            remote_url: None,
            default_branch: None,
            is_git: true,
        },
        session: None,
        config: PluginConfig {
            plugin_state: HashMap::new(),
            user_config,
        },
        bind_context: None,
        view_context: Some(ViewContext {
            view_name: view_name.to_string(),
            selected_value: Some(selected_value.to_string()),
            selected_display: Some(selected_display.to_string()),
        }),
        name_resolve_context: None,
        rename_context: None,
        sessions: Vec::new(),
    };

    runner::execute(&manifest, &plugin_dir, &request, config.plugin_timeout)
}

/// Execute OnNameResolve hook across enabled plugins.
/// Returns the first `resolved_name` from a plugin that provides one.
/// On timeout or failure, logs the error and returns `None`.
#[allow(dead_code)] // Public API for plugin-based name resolution (Jira, custom URLs)
pub fn run_name_resolve_hook(
    raw_url: &str,
    candidate_name: &str,
    config: &EzConfig,
) -> Option<String> {
    let plugins_dir = match resolve_plugins_dir(config) {
        Ok(d) => d,
        Err(e) => {
            log::debug!("run_name_resolve_hook: failed to resolve plugins dir: {e}");
            return None;
        }
    };
    if let Err(e) = bundled::ensure_bundled_plugins(&plugins_dir) {
        log::debug!("run_name_resolve_hook: failed to ensure bundled plugins: {e}");
        return None;
    }

    for plugin_name in &config.plugins.enabled {
        let manifest_path = plugins_dir.join(plugin_name).join("manifest.toml");
        if !manifest_path.exists() {
            continue;
        }
        let manifest_contents = match fs::read_to_string(&manifest_path) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let manifest: PluginManifest = match toml::from_str(&manifest_contents) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if !manifest.hooks.contains(&HookType::OnNameResolve) {
            continue;
        }

        let plugin_dir = plugins_dir.join(plugin_name);
        let user_config = config
            .plugin_settings
            .get(plugin_name.as_str())
            .cloned()
            .unwrap_or_default();

        let request = HookRequest {
            hook: HookType::OnNameResolve,
            repo: RepoInfo {
                id: String::new(),
                path: std::path::PathBuf::new(),
                remote_url: None,
                default_branch: None,
                is_git: true,
            },
            session: None,
            config: PluginConfig {
                plugin_state: HashMap::new(),
                user_config,
            },
            bind_context: None,
            view_context: None,
            name_resolve_context: Some(NameResolveContext {
                raw_url: raw_url.to_string(),
                candidate_name: candidate_name.to_string(),
            }),
            rename_context: None,
            sessions: Vec::new(),
        };

        log::debug!("run_name_resolve_hook: invoking plugin [{}]", plugin_name);

        match runner::execute(&manifest, &plugin_dir, &request, config.plugin_timeout) {
            Ok(response) => {
                if let Some(name) = response.resolved_name {
                    if !name.trim().is_empty() {
                        log::debug!(
                            "run_name_resolve_hook: plugin [{}] resolved name: {}",
                            plugin_name,
                            name
                        );
                        return Some(name.trim().to_string());
                    }
                }
            }
            Err(e) => {
                log::debug!(
                    "run_name_resolve_hook: plugin [{}] failed: {}",
                    plugin_name,
                    e
                );
            }
        }
    }

    None
}

/// Info about a plugin action bind collected from manifests.
#[derive(Clone, Debug)]
pub struct PluginBindInfo {
    pub bind_name: String,
    pub plugin_name: String,
    pub key: String,
    pub label: String,
    pub description: Option<String>,
}

/// Collect all plugin action binds from enabled plugins for a given context.
/// Filters out binds whose key conflicts with a core keybind.
pub fn collect_plugin_binds(context: &str, config: &EzConfig) -> Result<Vec<PluginBindInfo>> {
    let plugins_dir = resolve_plugins_dir(config)?;
    bundled::ensure_bundled_plugins(&plugins_dir)?;

    let core_keys = core_keybind_keys(config);
    let mut binds = Vec::new();

    for plugin_name in &config.plugins.enabled {
        let manifest_path = plugins_dir.join(plugin_name).join("manifest.toml");
        if !manifest_path.exists() {
            continue;
        }
        let manifest_contents = fs::read_to_string(&manifest_path)?;
        let manifest: PluginManifest = toml::from_str(&manifest_contents)?;

        for bind in &manifest.binds {
            if !bind.contexts.iter().any(|c| c == context) {
                continue;
            }
            if core_keys.contains(&bind.key.as_str()) {
                log::debug!(
                    "plugin [{}]: bind '{}' key '{}' conflicts with core keybind, skipping",
                    plugin_name,
                    bind.name,
                    bind.key
                );
                continue;
            }
            binds.push(PluginBindInfo {
                bind_name: bind.name.clone(),
                plugin_name: plugin_name.clone(),
                key: bind.key.clone(),
                label: bind.label.clone(),
                description: bind.description.clone(),
            });
        }
    }

    Ok(binds)
}

/// Execute a plugin's OnBind hook and return the response.
/// The bind protocol keeps these fields explicit at call sites.
#[allow(clippy::too_many_arguments)]
pub fn run_bind_hook(
    plugin_name: &str,
    bind_name: &str,
    key: &str,
    view: &str,
    selected_value: &str,
    selected_display: &str,
    repo_entry: &RepoEntry,
    session: Option<&Session>,
    config: &EzConfig,
) -> Result<HookResponse> {
    let target = BindTarget {
        plugin_name,
        bind_name,
        key,
        view,
        selected_value,
        selected_display,
    };
    run_bind_hook_as(&target, repo_entry, session, config, false)
}

/// Which bind to run and on what (see [`run_bind_hook`]).
#[derive(Clone, Copy)]
pub struct BindTarget<'a> {
    pub plugin_name: &'a str,
    pub bind_name: &'a str,
    pub key: &'a str,
    pub view: &'a str,
    pub selected_value: &'a str,
    pub selected_display: &'a str,
}

/// [`run_bind_hook`], marking the request as background-triggered when
/// `background` is set (see [`protocol::BindContext::background`]).
pub fn run_bind_hook_as(
    target: &BindTarget<'_>,
    repo_entry: &RepoEntry,
    session: Option<&Session>,
    config: &EzConfig,
    background: bool,
) -> Result<HookResponse> {
    let BindTarget {
        plugin_name,
        bind_name,
        key,
        view,
        selected_value,
        selected_display,
    } = *target;
    let plugins_dir = resolve_plugins_dir(config)?;
    let plugin_dir = plugins_dir.join(plugin_name);
    let manifest_path = plugin_dir.join("manifest.toml");
    let manifest_contents = fs::read_to_string(&manifest_path)?;
    let manifest: PluginManifest = toml::from_str(&manifest_contents)?;

    let repo_meta = crate::repo::store::load_repo_meta(&repo_entry.id).unwrap_or_default();
    let tree = crate::session::store::load_sessions(&repo_entry.id).unwrap_or_default();
    let mut request = build_request(
        &HookType::OnBind,
        repo_entry,
        &repo_meta,
        session,
        &tree,
        plugin_name,
        config,
    );
    request.bind_context = Some(protocol::BindContext {
        name: bind_name.to_string(),
        key: key.to_string(),
        view: view.to_string(),
        selected_value: selected_value.to_string(),
        selected_display: selected_display.to_string(),
        background,
    });

    runner::execute(&manifest, &plugin_dir, &request, config.plugin_timeout)
}

/// Collect all core keybind keys for conflict detection.
fn core_keybind_keys(config: &EzConfig) -> Vec<&str> {
    let kb = &config.keybinds;
    vec![
        kb.view_tree.as_str(),
        kb.view_workspace.as_str(),
        kb.view_repo.as_str(),
        kb.view_owner.as_str(),
        kb.view_label.as_str(),
        kb.new_session.as_str(),
        kb.delete_session.as_str(),
        kb.rename_session.as_str(),
        kb.edit_labels.as_str(),
        kb.session_from_dirty.as_str(),
    ]
}
