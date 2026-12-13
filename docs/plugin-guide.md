# Plugin Guide

## Overview

Plugins are external executables that hook into ez-workspaces lifecycle events. They receive a JSON request on stdin and return a JSON response on stdout. Any language works — shell, Python, Go, Rust, etc.

## Plugin Structure

```
~/.config/ez/plugins/my-plugin/
  manifest.toml       # Plugin metadata
  my-plugin-exec      # Executable (any language)
```

### manifest.toml

```toml
name = "my-plugin"
version = "0.1.0"
description = "What this plugin does"
hooks = ["on_session_create", "on_session_delete", "on_session_enter", "on_view", "on_view_select"]
executable = "my-plugin-exec"

# Register a custom view (appears as a keybind in the browser)
[[views]]
name = "my-view"
key = "ctrl-a"
label = "my view"
contexts = ["session", "repo", "owner", "workspace", "tree", "label"]

# Register action keybinds on selected items
[[binds]]
key = "alt-x"
name = "my_action"
label = "do something"
contexts = ["session"]

# Declare user-facing configuration options
[[config_schema]]
name = "auto_run"
type = "bool"
default = false
description = "Run automatically on session enter"
```

## Available Hooks

| Hook | When | Session in payload? |
|------|------|---------------------|
| `on_session_create` | After session metadata created | Yes |
| `on_session_delete` | Before session metadata removed | Yes |
| `on_session_enter` | User enters a session | Yes |
| `on_session_exit` | User exits a session | Yes |
| `on_session_rename` | Session renamed | Yes |
| `on_session_sync` | User requests sync | Yes |
| `on_repo_clone` | After repo cloned + registered | No |
| `on_repo_remove` | Before repo unregistered | No |
| `on_plugin_init` | Plugin enabled | No |
| `on_plugin_deinit` | Plugin disabled | No |
| `on_view` | User switches to plugin view | No |
| `on_view_select` | User selects item in plugin view | No |
| `on_name_resolve` | Name builder requests name resolution from a URL | No |

## JSON Protocol

### Request (stdin)

```json
{
  "hook": "on_session_create",
  "repo": {
    "id": "personal-my-repo",
    "path": "/home/user/workspace/personal/my-repo",
    "remote_url": "git@github.com:user/my-repo.git",
    "default_branch": "main"
  },
  "session": {
    "id": "uuid-here",
    "name": "feature-auth",
    "parent_id": null,
    "path": null,
    "env": {},
    "plugin_state": {},
    "is_default": false
  },
  "config": {
    "plugin_state": {},
    "user_config": {}
  },
  "view_context": null,
  "bind_context": null
}
```

- `session` is `null` for repo-level hooks and view hooks
- `session.start_point` mirrors `ez_start_point` from the session env when set (PR checkout sets `origin/<headRefName>`, session-from-dirty sets HEAD's SHA, or the `--start-point` value: an `origin/...` ref as given, any other ref resolved to a SHA in the current session, and accepting the base-branch prompt sets the default checkout's local branch name); the bundled git-worktree plugin fetches an `origin/...` start point from the remote before branching from it, since the ref may not exist in the local clone yet
- `config.plugin_state` carries this plugin's per-repo state from previous invocations
- `config.user_config` carries user-facing settings from `[plugin_settings.<name>]` in config.toml
- `view_context` is present for `on_view` and `on_view_select` hooks (contains `view_name`, `selected_value`, `selected_display`)
- `bind_context` is present for `on_bind` hooks (contains `name`, `key`, `view`, `selected_value`, `selected_display`, and `background: true` when a background job rather than a key press runs the bind — e.g. the `on_create` navigation after a background session create; use it to open the session without stealing focus)
- `name_resolve_context` is present for `on_name_resolve` hooks (contains `raw_url`, `candidate_name`)

### Response (stdout)

```json
{
  "success": true,
  "error": null,
  "session_mutations": {
    "path": "/path/to/worktree",
    "env": { "MY_VAR": "value" },
    "plugin_state": { "my_key": "my_value" }
  },
  "repo_mutations": {
    "plugin_state": { "repo_key": "repo_value" }
  },
  "shell_commands": ["echo 'hello'"],
  "post_shell_commands": ["tmux switch-client -t mysession"],
  "cd_target": "/path/to/directory",
  "keep_cwd": false,
  "view_items": [
    { "display": "  Item 1", "value": "item-1" },
    { "display": "  Item 2", "value": "item-2" }
  ],
  "view_prompt": "my items",
  "view_preview_cmd": "cat {1}/README.md"
}
```

- All fields except `success` are optional
- `session_mutations` and `repo_mutations` use patch semantics (only included fields are merged)
- `shell_commands` are executed inside ez (before exit)
- `post_shell_commands` are executed in the user's shell *after* ez exits — use for commands that need the terminal (e.g., `tmux switch-client`)
- `cd_target` overrides the directory the shell wrapper will `cd` into
- `keep_cwd: true` says the plugin already navigated the user (e.g. focused a workspace in its own multiplexer), so ez must leave the invoking shell's directory alone. It suppresses the cd that `on_enter`/`on_create` would otherwise write into the session's worktree; an explicit `cd_target` still wins. Set it only when the shell that ran `ez` keeps running where it is — a plugin that attaches a multiplexer *in that terminal* should leave it unset, so the cd still applies after detach
- `view_items`, `view_prompt`, `view_preview_cmd` are returned by `on_view` hooks to provide items for plugin views
- `resolved_name` is returned by `on_name_resolve` hooks to provide the resolved name (e.g. a branch name derived from a PR URL)
- `error` is a string message if `success` is false
- Plugins have a 30-second timeout by default (configurable via `plugin_timeout` in config)

## Plugin Views

Plugins can register custom views that appear as keybinds alongside the built-in views (Tree, Workspace, Repo, Owner, Label). When the user presses the view key, ez calls the plugin's `on_view` hook, renders the returned items in fzf, and calls `on_view_select` when the user picks one.

### View flow

1. User presses the plugin's view key (e.g., `Ctrl-a`)
2. ez calls the plugin with `on_view` hook
3. Plugin returns `view_items` (display + value pairs), optional `view_prompt` and `view_preview_cmd`
4. ez renders items in fzf with all view-switch keys active
5. User selects an item (or switches to another view)
6. ez calls the plugin with `on_view_select` hook, passing the selected item in `view_context`
7. Plugin returns `post_shell_commands` and/or `cd_target` (or `keep_cwd` to suppress ez's own cd)
8. ez writes post commands and exits; the shell wrapper executes them

### Conflict resolution

If a plugin view key conflicts with a core keybind (e.g., `ctrl-t` is already used by Tree view), the core keybind wins and the plugin view is skipped. A warning is logged in debug mode. Choose a non-conflicting key or let users remap core keybinds in `[keybinds]`.

## Name Resolution (`OnNameResolve`)

The `on_name_resolve` hook fires during the interactive name builder when a mode needs to resolve a URL into a session name. Currently used by the **GitHub PR** mode: after the user pastes a PR URL, ez extracts `pr<number>` as a candidate name, then calls enabled plugins with `on_name_resolve` to optionally resolve a better name (e.g. the PR's branch name).

### Flow

1. User pastes a URL in the name builder (e.g. `https://github.com/user/repo/pull/42`)
2. ez parses the URL and derives a `candidate_name` (e.g. `pr42`)
3. ez calls all enabled plugins that handle `on_name_resolve`
4. The plugin receives `name_resolve_context` with `raw_url` and `candidate_name`
5. If the plugin returns `resolved_name`, ez uses it as the session name
6. If the plugin fails or times out, ez falls back to `candidate_name`

### Request context

```json
{
  "hook": "on_name_resolve",
  "name_resolve_context": {
    "raw_url": "https://github.com/user/repo/pull/42",
    "candidate_name": "pr42"
  }
}
```

### Response

```json
{
  "success": true,
  "resolved_name": "fix-typo-in-readme"
}
```

### Example: resolve GitHub PR branch name (bash)

```bash
case "$HOOK" in
    on_name_resolve)
        RAW_URL=$(echo "$REQUEST" | jq -r '.name_resolve_context.raw_url // empty')
        if echo "$RAW_URL" | grep -q 'github\.com'; then
            BRANCH=$(gh pr view "$RAW_URL" --json headRefName -q '.headRefName' 2>/dev/null)
            if [ -n "$BRANCH" ]; then
                echo "{\"success\": true, \"resolved_name\": \"$BRANCH\"}"
            else
                echo '{"success": true}'
            fi
        else
            echo '{"success": true}'
        fi
        ;;
esac
```

## Plugin Configuration

Plugins can declare user-facing configuration options via `[[config_schema]]` in the manifest. Users set these in `config.toml`:

```toml
[plugin_settings.my-plugin]
auto_run = true
custom_path = "/usr/local/bin/my-tool"
```

The plugin receives these values in `config.user_config` on every hook invocation.

## Plugin Environment

ez sets these variables in the plugin process:

| Variable | Value |
|---|---|
| `EZ_CONFIG_DIR` | Config directory (repos, sessions, plugins live here) |
| `EZ_BIN` | Absolute path of the running `ez` binary |
| `EZ_DEBUG` | Set when ez runs with `--debug` |
| `EZ_PLUGIN_DEBUG_LOG` | Per-invocation log file, only set under `--debug` |

Use `"$EZ_BIN"` rather than `ez` when shelling out — in an interactive shell `ez` is the wrapper *function* from `ez init-shell`, which plugins (running under a non-interactive shell) cannot see:

```bash
"$EZ_BIN" session list --all --json    # every repo's sessions in one call
"$EZ_BIN" repo list --json
```

### Error Handling

- For `on_session_enter`/`on_session_exit`: plugin errors are warnings (non-fatal)
- For `on_session_create`/`on_session_delete`: plugin errors abort the operation
- stderr output is logged as diagnostics

## Example: Minimal Plugin (bash)

```bash
#!/usr/bin/env bash
set -euo pipefail

REQUEST=$(cat)
HOOK=$(echo "$REQUEST" | jq -r '.hook')
SESSION_NAME=$(echo "$REQUEST" | jq -r '.session.name // empty')

case "$HOOK" in
    on_session_create)
        echo "Creating session: $SESSION_NAME" >&2
        echo '{"success": true}'
        ;;
    *)
        echo '{"success": true}'
        ;;
esac
```

## Example: Python Plugin

```python
#!/usr/bin/env python3
import json, sys

request = json.load(sys.stdin)
hook = request["hook"]
session = request.get("session", {})

if hook == "on_session_enter":
    response = {
        "success": True,
        "session_mutations": {
            "env": {"MY_PROJECT_SESSION": session.get("name", "")}
        }
    }
else:
    response = {"success": True}

json.dump(response, sys.stdout)
```

## Installing a Plugin

1. Place the plugin directory under `~/.config/ez/plugins/`
2. Ensure the executable has execute permissions
3. Enable it: `ez plugin enable my-plugin`
