# Tasks

## 1. CLI flag and plumbing

- [x] 1.1 Add `start_point: Option<String>` (`--start-point`) to `SessionCommand::FromDirty` in `src/cli.rs`; verify `ez session from-dirty --help` lists it
- [x] 1.2 Pass it from `session::dispatch` through `session_from_dirty` to `session_from_dirty_inner`, falling back to HEAD's SHA; verify `cargo build` succeeds with no warnings in the changed files
- [x] 1.3 Pass `None` from the browser `from_dirty` action in `src/browser/domain/actions.rs`; verify Clippy reports nothing in the changed files
- [x] 1.4 With `--start-point`, refuse before stashing when a local branch or `origin/<name>` already exists; verified in a scratch repo: without the check the session silently started from the old branch, with it ez errors and the changes stay in the original worktree
- [x] 1.5 Resolve non-`origin/` start points to a SHA in the current session's worktree before stashing; verified in a scratch repo: `--start-point HEAD~1` from a session worktree started at the main checkout's HEAD~1 before, and at the session's HEAD~1 after
- [x] 1.6 In the git-worktree plugin, report a non-`origin/` start point that doesn't resolve as "Start point 'X' not found." without the fetch/PR wording; verify `bash -n` passes and `origin/nope` keeps the old message

## 2. Documentation

- [x] 2.1 Document `--start-point`, the `origin/<ref>` fetch, local-ref resolution and the existing-branch refusal in `docs/user-guide.md`
- [x] 2.2 Mention `from-dirty --start-point` in `README.md` and `--start-point` handling in the `from_dirty.rs` entry of `AGENTS.md`
- [x] 2.3 Correct `docs/plugin-guide.md`: from-dirty passes HEAD's SHA or the `--start-point` value

## 3. Integration check

- [x] 3.1 In a scratch repo, run `ez session from-dirty <name> --start-point origin/main` from a dirty session worktree; verified the new branch is at `origin/main`, the changes are in the new worktree and the original worktree is clean
- [x] 3.2 Run it with `v9.9` and `origin/nope`; verified no session is created and the changes stay in the original worktree
- [x] 3.3 Run `cargo test` and verify it passes
