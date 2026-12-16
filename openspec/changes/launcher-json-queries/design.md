## Context

- `ez repo list --json` (`src/repo/mod.rs` `list_repos`) prints `id`, `name`, `path`, `is_git`, `default_branch`, `remote_url`, `labels` in index order. `RepoMeta.last_accessed` exists and the browser sorts by it (`default_sort`, `SortMode::Lru`), but the JSON does not carry it.
- Workspace roots are `workspace_roots` in the config. Only the interactive browser walks them (`browser/drill.rs`, `domain/rows::directory_rows`), one level at a time.
- Branch and worktree facts are read in several places (`browser/git.rs` `BranchCache`, `session::parse_worktree_list_porcelain`, `list_unmanaged_worktrees`), none reachable as one JSON answer.
- `ez add` prints colored text and fails with `RepoAlreadyRegistered` for a known repo.
- The caller is a desktop app that runs one command per question, on the local machine or over `hc exec --on <machine>`, and draws the answer. It needs each answer in well under 100 ms for a few dozen repos, and it must never meet a prompt.

## Goals / Non-Goals

**Goals:**
- Each question is one command that prints one JSON value on stdout and nothing else.
- No prompts, no color, and errors as a one-line `ez: …` on stderr with a nonzero exit, as `session new --json` does.
- Reuse the stores and helpers ez has; no new state on disk.

**Non-Goals:**
- A long-running server or a watch mode.
- Network access: none of these fetch.
- Changing the human output of existing commands.
- Remote machines: the app runs ez on the remote machine itself.

## Decisions

### D1. Extend `repo list --json` rather than add a second listing

Added fields per repo:

| Field | Value |
|-------|-------|
| `last_accessed` | `RepoMeta.last_accessed` (RFC 3339), else `registered_at` |
| `branch` | the branch the repo's main checkout is on, `null` when detached or not git |
| `sessions` | the number of sessions in its tree, the default one included |

- `--sort lru` orders by `last_accessed`, newest first; `--sort alpha` by name. Without `--sort` the order stays the index order, so today's callers see no change. `--limit <n>` cuts after sorting. Both also apply to the text list.
- `branch` is read for all repos in parallel (the existing parallel git helpers), one `git symbolic-ref --short HEAD` each. For 26 repos this must stay under 100 ms; the spec caps the whole command at one git call per repo.
- **Rejected: a new `ez repo recent --json`.** It would be the same list with one more field and a sort.

### D2. `ez workspace list --json`

```json
[ { "root": "/Users/me/workspace/work", "path": "/Users/me/workspace/work/api",
    "name": "api", "is_git": true, "repo_id": "work-api" } ]
```

- Walks each workspace root to `--depth <n>` (default 2). A directory with a `.git` entry is a project and is not descended into. Hidden directories are skipped. Symlinks are not followed.
- `repo_id` is the registered repo whose normalized path equals the project's, else `null`. A registered session worktree under a root is left out (it belongs to its repo, as "Auto-register on browse" already decides).
- `--unregistered` keeps only `repo_id: null`.
- No git is run: only the file system and the index. Order: roots in config order, then by path.
- Top level, not under `ez repo`: these are folders, most of them not repos to ez yet.

### D3. `ez repo branches --json`

```json
[ { "name": "feat-x", "committed_at": "2026-12-14T10:02:11+00:00",
    "is_default": false, "current": false, "remote_only": false,
    "checkout": "/Users/me/worktrees/api/feat-x", "session": "feat-x" } ]
```

- `-r <repo>` as elsewhere (name, id or path; default: the current repo).
- Local branches, plus branches that exist only on `origin` (`remote_only: true`, named without the `origin/` prefix). No fetch.
- `checkout` is the worktree that has the branch checked out, from `git worktree list --porcelain`; `session` is the ez session whose path is that worktree; both `null` otherwise. `current` marks the main checkout's branch, `is_default` the repo's default branch.
- Sorted by `committed_at`, newest first. `--limit <n>` (default 50).
- Exactly two git calls: one `for-each-ref` over `refs/heads` and `refs/remotes/origin` with a format string, and one `worktree list --porcelain`.
- A repo that is not git prints `[]`.

### D4. `ez add --json`

- Prints the registered entry in `repo list --json`'s shape, plus `"already_registered": false`.
- For a repo that is already registered it prints that entry with `"already_registered": true` and exits 0. Without `--json`, the `RepoAlreadyRegistered` error stays.
- Hooks (`OnRepoAdd`-time plugins) run as they do today; their output goes to stderr so stdout stays one JSON value.

### D5. `ez repo touch`

- Sets `RepoMeta.last_accessed` to now and prints nothing. `touch_last_accessed` moves from `browser/session_loop.rs` to `repo/` and both use it.
- **Rejected: bump on `repo list`.** Listing is not using.
- **Rejected: have the app write the meta file.** The store's format is ez's.

## Risks / Trade-offs

- **`branch` makes `repo list --json` run git.** → One call per repo, in parallel, and only with `--json`; the text list already shows branches.
- **A deep or huge workspace root is slow to walk.** → The depth limit, no descent into projects, and no git.
- **More JSON shapes to keep stable.** → Fields are only added; the tests pin each shape.
- **`add --json` succeeding on a known repo differs from plain `add`.** → It is what a caller that only wants "make sure it is registered" needs, and it is scoped to `--json`.
