## Why

The herdr desktop app is getting a "New space" dialog (dotfiles change `herdr-app-new-space-popup`) that lists projects and branches for a person to click. It uses ez as its data backend, the way its resume dialog uses `fr --json`: it runs an ez command, reads JSON, and draws. ez already answers part of it (`ez repo list --json`, `ez session new --json`), but a caller without a terminal still cannot ask ez four things, and the app's worktree dialog has grown its own JavaScript copies of them:

- which repos were used most recently, and what branch each is on;
- which projects sit under the workspace roots but are not registered yet;
- which branches a repo has, and which of them already have a worktree or a session;
- to register a repo, or mark one as used, without a prompt and with a result it can read.

## What Changes

- `ez repo list --json` gains `last_accessed`, `branch` (what the repo's main checkout is on) and `sessions` (how many it has), and `ez repo list` gains `--sort lru|alpha` and `--limit <n>`.
- New `ez workspace list --json`: the project folders under the configured workspace roots, each marked with the repo it is registered as, if any. `--unregistered` keeps only the others.
- New `ez repo branches [-r <repo>] --json`: a repo's branches, most recently committed first, each with its checkout path and ez session when it has one.
- `ez add <path> --json`: registers without prompting and prints the entry; a repo that is already registered prints its entry and succeeds.
- New `ez repo touch <repo>`: records that the repo was just used, for callers that open a repo without the browser.

Nothing here changes what ez prints without `--json`, except the two new `repo list` flags.

## Capabilities

### New Capabilities
<!-- none -->

### Modified Capabilities
- `repo-management`: the JSON repo list carries recency, branch and session count and can be sorted and limited; adds the workspace listing, the branch listing, machine-readable `add`, and `repo touch`.

## Impact

- `src/cli.rs`: `RepoCommand::List { sort, limit }`, `RepoCommand::Branches`, `RepoCommand::Touch`, `Command::Workspace { List }`, `Command::Add { json }`.
- `src/repo/mod.rs` (`list_repos`, `add_repo`), a new `src/repo/branches.rs` and `src/repo/workspace.rs` to keep files under 500 lines.
- `src/browser/session_loop.rs` `touch_last_accessed` moves to `repo/` so the CLI and the browser share it.
- `README.md`, `docs/user-guide.md`, `AGENTS.md`.
- Callers: the herdr-app `new-space` mod; later the `ez-worktree` mod and the Raycast extension can drop their own git reading.
