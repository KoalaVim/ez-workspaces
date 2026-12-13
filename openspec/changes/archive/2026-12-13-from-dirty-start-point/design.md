# Design

## Context

See proposal.md - Why. `session_from_dirty_inner` stashes the changes, then calls `create_child_session_with_start_point`, which records the start point as the `ez_start_point` session env var before running `OnSessionCreate` hooks. The git-worktree plugin already reads that override (`resolve_start_point_with_override`): it fetches `origin/<ref>` overrides, and `verify_override_start_point` fails the create when the ref does not resolve. PR checkout (`name_builder.rs`) and the default-branch prompt (`base.rs`) use the same override.

## Goals / Non-Goals

**Goals:**
- Pass a user-chosen start point through the existing `ez_start_point` override.

**Non-Goals:**
- A start-point prompt in the browser `alt-s` flow.
- Rebasing or 3-way merging the changes onto the new base beyond what `git stash pop` does.

## Decisions

- **Reuse `ez_start_point`, not a new mechanism.** `session_from_dirty_inner` already passes HEAD's SHA into it; the flag only replaces that value (`start_point_arg.unwrap_or(&head_commit)`). Fetching and the unresolved-ref error come from the plugin for free. Alternative: resolve or fetch the ref in Rust before creating — duplicates plugin logic.
- **Resolve local refs in the current worktree, leave `origin/...` to the plugin.** The plugin runs git in the main checkout, so `HEAD~1` would mean the main checkout's HEAD. ez resolves non-`origin/` refs to a SHA in the session's worktree before stashing (a bad ref fails with nothing moved). `origin/...` refs pass through so the plugin fetches them; an unresolvable one fails inside the plugin and triggers the existing rollback (`git stash pop` in the original worktree).
- **Refuse when the branch already exists.** The plugin checks out an existing local branch as is, or tracks `origin/<name>`, ignoring the start point; the recreate prompt would delete the branch before the start point is verified. With `--start-point`, ez errors before stashing when either branch exists.
- **`Option<&str>` parameter, not an options struct.** Matches the function's existing one-arg-per-flag shape; `session_from_dirty` now has 8 params, so it carries `#[allow(clippy::too_many_arguments)]` with a comment saying why.
- **Browser passes `None`.** Keeps the keybind behavior and spec unchanged.

## Risks / Trade-offs

- [Stash conflicts on a distant base] → `git stash pop` leaves conflict markers and keeps the stash; the existing warning says so and the user resolves in the new worktree.
- [Non-git-worktree plugins ignore `ez_start_point`] → same limitation as PR checkout today; out of scope.
