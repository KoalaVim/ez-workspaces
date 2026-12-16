## 1. Repo list

- [x] 1.1 Add `sort: Option<String>` (`lru`, `alpha`) and `limit: Option<usize>` to `RepoCommand::List` in `src/cli.rs`; reject other sort values with a clear error
- [x] 1.2 In `list_repos`, add `last_accessed` (falling back to `registered_at`), `branch` and `sessions` to the JSON items; read branches in parallel with one git call per repo
- [x] 1.3 Apply `--sort` and `--limit` to both the JSON and the text list; without `--sort` keep the index order
- [x] 1.4 Tests: the JSON shape with the new fields, `--sort lru` order, `--limit`, a non-git repo has `branch: null`, an unknown sort value fails

## 2. Workspace list

- [x] 2.1 Add `Command::Workspace { command: WorkspaceCommand }` with `List { json, unregistered, depth }` in `src/cli.rs` and dispatch it in `src/main.rs`
- [x] 2.2 Add `src/repo/workspace.rs`: walk the workspace roots to the depth, stop at `.git`, skip hidden directories and symlinks, mark `repo_id` from the index, leave out registered session worktrees
- [x] 2.3 Text output for `ez workspace list` without `--json` (name, path, a dim mark for registered ones)
- [x] 2.4 Tests on a temporary root (`EZ_CONFIG_DIR` / `EZ_DATA_DIR`): a registered repo, an unregistered repo, a nested project not descended into, a hidden directory, `--unregistered`, `--depth 1`, no roots configured gives `[]`

## 3. Repo branches

- [x] 3.1 Add `RepoCommand::Branches { repo, json, limit }` in `src/cli.rs`
- [x] 3.2 Add `src/repo/branches.rs`: one `for-each-ref` over local and `origin` refs, one `worktree list --porcelain` (reuse `parse_worktree_list_porcelain`), join with the session tree; build `name`, `committed_at`, `is_default`, `current`, `remote_only`, `checkout`, `session`
- [x] 3.3 Sort newest first and apply `--limit` (default 50); a non-git repo prints `[]`; text output without `--json`
- [x] 3.4 Tests on a temporary repo: a branch with a session worktree, a branch with an unmanaged worktree, a remote-only branch, the current and default marks, the order, exactly two git calls

## 4. Add and touch

- [x] 4.1 Add `json: bool` to `Command::Add`; in `add_repo` print the entry in the list's shape with `already_registered`, return the existing entry with exit 0 when it is registered, and keep plugin output off stdout
- [x] 4.2 Move `touch_last_accessed` from `src/browser/session_loop.rs` to `src/repo/` and use it from the browser; add `RepoCommand::Touch { name }`
- [x] 4.3 Tests: `add --json` for a new repo, for a registered one, for a path that does not exist; `repo touch` moves the repo to the top of `repo list --json --sort lru`; plain `add` on a registered repo still fails

## 5. Checks and documentation

- [x] 5.1 `make check` passes with zero warnings; each new file is under 500 lines
- [x] 5.2 Time `ez repo list --json --sort lru`, `ez workspace list --json` and `ez repo branches --json` on the real config and record the numbers in the change; each under 100 ms
- [x] 5.3 Update `README.md` and `docs/user-guide.md` with the new commands and flags and their JSON shapes
- [x] 5.4 Update `AGENTS.md` (repo module, the new files, who calls these) and `docs/design.md` if the module diagram changes
- [x] 5.5 Regenerate shell completions if they are checked in

## Notes

- Timings (5.2), release build on the real config (26 repos, 49 workspace projects), median of 5 runs: `ez repo list --json --sort lru` 48 ms, `ez workspace list --json` 6 ms, `ez repo branches -r ez-workspaces --json` 22 ms (`-r KoalaVim` 31 ms).
- 5.5: shell completions are generated at runtime (`ez completions <shell>`), none are checked in.
- `sessions` counts a repo with no session file as 1: ez creates the default session on first use (`ensure_default_session`); nothing is written.
- `workspace list` also lists a registered non-git repo under a root as a project (`is_git: false`); otherwise a project is a folder with a `.git` entry. The roots themselves are not listed.
- `repo branches`: `is_default` is the repo's recorded `default_branch`, else `origin/HEAD`'s target (read from the same `for-each-ref`). The main checkout's path is the repo's path (git reports the gitdir for a submodule), so the default session maps to it. `committed_at` is RFC 3339 in UTC.
- `src/cli.rs` was already over 500 lines (550) before this change; it is now 606.
