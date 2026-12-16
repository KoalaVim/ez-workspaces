## MODIFIED Requirements

### Requirement: List repos
The system SHALL list all registered repositories with their names, paths, and current branches. The list SHALL support filtering by label. The list SHALL support a `--json` flag that outputs a JSON array of repo objects with fields: `id`, `name`, `path`, `is_git`, `default_branch`, `remote_url`, `labels`, `last_accessed`, `branch`, `sessions`. `last_accessed` SHALL be the repo's last-accessed time, or its registration time when it was never accessed. `branch` SHALL be the branch of the repo's main checkout, or null when it is detached or not a git repository. `sessions` SHALL be the number of sessions the repo has. The list SHALL support `--sort lru` (most recently accessed first) and `--sort alpha` (by name), and `--limit <n>` applied after sorting. Without `--sort` the order SHALL be the registration order.

#### Scenario: List all repos
- **WHEN** user runs `ez repo list`
- **THEN** system displays all registered repos with name, path, and branch

#### Scenario: Filter by label
- **WHEN** user runs `ez repo list --label backend`
- **THEN** system displays only repos that carry the `backend` label

#### Scenario: JSON repo list
- **WHEN** user runs `ez repo list --json`
- **THEN** system outputs a JSON array of all registered repos with structured fields

#### Scenario: JSON repo list with label filter
- **WHEN** user runs `ez repo list --json --label backend`
- **THEN** system outputs a JSON array of repos matching the label filter

#### Scenario: Most recently used first
- **WHEN** repo `api` was accessed after repo `web` and user runs `ez repo list --json --sort lru`
- **THEN** `api` comes before `web`, and each object carries its `last_accessed`

#### Scenario: Limit
- **WHEN** user runs `ez repo list --json --sort lru --limit 5` with 26 repos registered
- **THEN** system outputs the 5 most recently accessed repos

#### Scenario: Branch and session count
- **WHEN** repo `api`'s main checkout is on `feat-x` and it has 3 sessions
- **THEN** its object has `"branch": "feat-x"` and `"sessions": 3`

#### Scenario: Unknown sort
- **WHEN** user runs `ez repo list --sort newest`
- **THEN** system exits nonzero and names the valid values

## ADDED Requirements

### Requirement: List workspace projects
The system SHALL provide `ez workspace list`, which lists the project directories under the configured workspace roots. A directory containing a `.git` entry SHALL be a project and SHALL NOT be descended into. The walk SHALL go at most `--depth <n>` levels below each root (default 2), SHALL skip hidden directories, and SHALL NOT follow symlinks. With `--json` the output SHALL be a JSON array of objects with fields `root`, `path`, `name`, `is_git`, `repo_id`, where `repo_id` is the id of the registered repo at that path or null. A directory that is a registered session worktree SHALL be left out. `--unregistered` SHALL keep only projects with no registered repo. The command SHALL NOT run git.

#### Scenario: Registered and unregistered projects
- **WHEN** root `~/workspace` holds the registered repo `api` and an unregistered git checkout `scratch`, and user runs `ez workspace list --json`
- **THEN** system outputs both, `api` with its repo id and `scratch` with `"repo_id": null`

#### Scenario: Only unregistered
- **WHEN** user runs `ez workspace list --json --unregistered` in the same setup
- **THEN** system outputs only `scratch`

#### Scenario: Nested checkout
- **WHEN** project `api` contains a vendored checkout `api/vendor/lib` with its own `.git`
- **THEN** `api` is listed and `api/vendor/lib` is not

#### Scenario: No roots
- **WHEN** no workspace root is configured and user runs `ez workspace list --json`
- **THEN** system outputs `[]`

### Requirement: List repo branches
The system SHALL provide `ez repo branches [-r <repo>]`, which lists a repository's local branches and the branches that exist only on `origin`, most recently committed first. With `--json` the output SHALL be a JSON array of objects with fields `name`, `committed_at`, `is_default`, `current`, `remote_only`, `checkout`, `session`. `checkout` SHALL be the path of the worktree that has the branch checked out, or null. `session` SHALL be the name of the ez session at that worktree, or null. The list SHALL be cut to `--limit <n>` (default 50). The command SHALL NOT fetch, and SHALL run at most two git commands. A repository that is not git SHALL give an empty list.

#### Scenario: Branch with a session
- **WHEN** session `feat-x` of repo `api` has a worktree on branch `feat-x` and user runs `ez repo branches -r api --json`
- **THEN** the `feat-x` object has that worktree's path as `checkout` and `"session": "feat-x"`

#### Scenario: Branch without a checkout
- **WHEN** branch `old-idea` exists locally with no worktree
- **THEN** its object has `"checkout": null` and `"session": null`

#### Scenario: Remote-only branch
- **WHEN** `origin/pr-42` exists and no local branch `pr-42` does
- **THEN** the list includes `pr-42` with `"remote_only": true`

#### Scenario: Order
- **WHEN** `feat-x` was committed to after `main`
- **THEN** `feat-x` comes before `main`

#### Scenario: Not a git repo
- **WHEN** user runs `ez repo branches -r notes --json` for a registered non-git directory
- **THEN** system outputs `[]`

### Requirement: Machine-readable add
`ez add` SHALL support a `--json` flag. With it, the system SHALL register the path without prompting and print the registered entry as one JSON object in the shape of a `ez repo list --json` item, with `already_registered` false. When the path is already registered, the system SHALL print the existing entry with `already_registered` true and exit successfully. Nothing but that object SHALL be written to stdout. Without `--json`, adding a registered repo SHALL still fail with `RepoAlreadyRegistered`.

#### Scenario: Add a new repo as JSON
- **WHEN** user runs `ez add ~/code/scratch --json` for an unregistered git checkout
- **THEN** system registers it and prints its entry with `"already_registered": false`

#### Scenario: Add a registered repo as JSON
- **WHEN** user runs `ez add ~/code/api --json` and `api` is registered
- **THEN** system prints the existing entry with `"already_registered": true` and exits 0

#### Scenario: A path that does not exist
- **WHEN** user runs `ez add ~/nowhere --json`
- **THEN** system exits nonzero with a one-line error on stderr and prints nothing on stdout

### Requirement: Touch a repo
The system SHALL provide `ez repo touch <repo>`, which sets the repo's `last_accessed` to the current time, for callers that open a repo without the interactive browser. It SHALL accept a repo name, id or path, and SHALL fail for a repo that is not registered.

#### Scenario: Touch moves a repo to the top
- **WHEN** user runs `ez repo touch web` and then `ez repo list --json --sort lru`
- **THEN** `web` is first

#### Scenario: Unknown repo
- **WHEN** user runs `ez repo touch nope`
- **THEN** system exits nonzero and says the repo is not registered
