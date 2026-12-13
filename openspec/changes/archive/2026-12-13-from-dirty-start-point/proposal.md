# Proposal

## Why

`ez session from-dirty` always forks the new branch from the current session's HEAD. When the current branch was already merged, uncommitted follow-up work lands on a stale base and the user has to rebase by hand. Letting the user name the start point moves the changes straight onto, for example, fresh `origin/main`.

## What Changes

- New `--start-point <ref>` flag on `ez session from-dirty`. The new session's branch starts from that commit or ref instead of the current HEAD.
- Without the flag, behavior is unchanged: the branch starts at the current session's HEAD.
- An `origin/<ref>` start point is fetched before the worktree is created (existing git-worktree plugin behavior for `ez_start_point`).
- If the stash does not apply cleanly on the new base, the changes stay in `git stash list` (existing stash-pop failure path).
- The browser keybind (`alt-s`) is unchanged and keeps using the current HEAD.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `session-from-dirty`: the "Same-commit branch base" requirement becomes the default, overridable by an explicit start point from the CLI.

## Impact

- `src/cli.rs`: `SessionCommand::FromDirty` gains `start_point`.
- `src/session/mod.rs`: dispatch passes the flag through.
- `src/session/from_dirty.rs`: `session_from_dirty` and `session_from_dirty_inner` take the start point and fall back to HEAD.
- `src/browser/domain/actions.rs`: browser caller passes `None`.
- `docs/user-guide.md`: documents the flag.
- No plugin changes: the git-worktree plugin already honors and fetches `ez_start_point`.
