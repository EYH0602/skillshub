# Git-Based Tap Management

## Overview

Skillshub uses local git clones for all tap operations (add, update, install, update skills). This replaces the original GitHub API-based approach (tarball downloads, Tree API) with a simpler, faster, and rate-limit-free workflow.

**Gist taps and star list imports** still use the GitHub API.

## Architecture

```
tap add owner/repo
  → git clone --depth 1 → ~/.skillshub/taps/owner/repo/
  → walk filesystem for SKILL.md files (walkdir crate)
  → cache registry in db.json

tap update
  → git pull --ff-only (or delete + re-clone on failure)
  → re-discover skills from local clone
  → compare with the previous cached registry and save the refreshed registry

install owner/repo/skill
  → ensure_clone (verify clone health, re-clone if needed)
  → copy skill files from taps/ to skills/

update (skill)
  → pull_or_reclone tap clone
  → compare HEAD SHA
  → copy updated files
```

## Local Git sources

`tap add --local <DIR> --name <owner/repo>` resolves the directory to an absolute path before storing it. `db.json` stores that path in `url` and marks it with `source_kind: "local_git"`. Older tap entries without `source_kind` still load; only those entries use the URL to distinguish a gist from a GitHub repository.

Skillshub creates a separate shallow clone under `~/.skillshub/taps/<owner>/<repo>/` using Git's file transport. `--branch` selects the source branch and `--install` installs the discovered skills. The clone reads commits, so staged changes and other uncommitted edits in the source worktree are invisible. Refreshes and prune checks use the same clone without contacting GitHub. If fetching or scanning fails, Skillshub keeps the installed skills.

The source repository and its Git metadata must be separate from the resolved managed storage. `~/.skillshub` can be a symlink to another location, but local taps reject symlinks below that root and leave untracked install directories alone. Removing the tap deletes only its managed clone and, by default, its installed copies.

### Directory Layout

```
~/.skillshub/
├── db.json                     # Database (taps, installed skills, external skills)
├── taps/                       # Shallow git clones of tap repositories
│   └── owner/
│       └── repo/
│           ├── .git/
│           └── skills/
│               └── skill-name/
│                   └── SKILL.md
└── skills/                     # Installed skills (copied from taps/)
    └── owner/
        └── repo/
            └── skill-name/
                └── SKILL.md
```

### How does a refresh decide which skills to install?

`tap update <tap> --install-new` uses the added names from the registry comparison, checks them against the installed records, and copies the remaining skills from the clone just scanned. A cache with no skills is a valid baseline; an absent cache is not. A failed refresh leaves the cache and installed skills alone. Gist taps have no Git clone to refresh and are skipped.

`--prune` checks installed skill names against the full refreshed registry, independent of the comparison that supplies new installs. The refresh, copies, and removals update the same database before it is saved. After saving, the command links once if any installs succeeded. A failed copy still advances the cache, so retry it with `skillshub install <tap>/<skill>`. For the default tap, that command prefers bundled files when present and uses the Git clone for skills found only upstream.

## Key Components

### `src/registry/git.rs`

- **`check_git()`** — Pre-flight check that git is installed. Called before any git operation.
- **`git_clone()`** — Shallow clone (`--depth 1`) with optional branch. Uses `.status()` to stream git's progress output.
- **`git_pull()`** — Fast-forward only pull.
- **`ensure_clone()`** — Validates an existing clone (`.git` exists, `rev-parse HEAD` succeeds, the configured `remote.origin.url` matches before any `insteadOf` rewrite, branch matches). Deletes and re-clones if any check fails.
- **`pull_or_reclone()`** — Attempts `git pull --ff-only`; on failure (force-push, diverged), deletes and re-clones. Clones are disposable caches.
- **`git_head_sha()`** — Returns the short HEAD commit SHA.

### `src/registry/tap.rs`

- **`discover_skills_from_local()`** — Walks a local clone using `walkdir` crate, finding all `SKILL.md` files. Skips `.git`, `node_modules`, `target`, `test`, `tests`, `examples`, `fixtures`, `vendor`, `benchmark`, and dot-prefixed directories. Warns on malformed frontmatter and on [conflicting skill copies](#duplicate-skill-names); frontmatter that is not valid YAML is parsed leniently with a warning (see `lenient-frontmatter.md`).
- **`add_tap()`** — Clones repo, discovers skills, caches registry.
- **`update_single_tap()`** — Pulls/re-clones, re-discovers, diffs old vs new registry.

### `src/registry/duplicates.rs`

Chooses between same-name copies in one tap and decides whether to report the others. See [Duplicate skill names](#duplicate-skill-names).

### `src/registry/skill.rs`

- **`install_from_clone()`** — Ensures clone exists, validates path containment (prevents directory traversal), copies with cleanup on failure.
- **`add_skill_from_url()`** — Ensures clone, copies from clone (replaces API tarball download).

### `src/commands/doctor.rs`

Diagnostic checks: git health, clone integrity, installed skill files, orphan clone detection.

## Duplicate Skill Names

When several `SKILL.md` files in a tap declare the same name, one is used, in this order: `skills/<name>/SKILL.md`, `skill/<name>/SKILL.md`, the root `SKILL.md`, then other paths alphabetically. There is one exception: if that copy lacks a file the skill refers to, and a copy with an identical `SKILL.md` and no conflicting files has it, the complete copy is used, so that the skill works once installed. When the `SKILL.md` files differ, the order always applies and the warning says if the copy used lacks a file.

The other copies are dropped without a warning only if they are interchangeable with the one used:

- `SKILL.md` is byte-identical.
- Companion files that exist in both copies have the same content and executable bit. Symlinks count as missing, because installs skip them.
- Two copies in subdirectories contain the same files.
- A copy in a subdirectory has no files that the root lacks, and does not refer to a file that only the root has. Other root files, such as a README or CI scripts, are ignored. References are found by searching the skill's text for file and directory names, so ordinary words can match and cause an unnecessary warning, and a file described only in general terms is not recognized.
- If the skill contains code, the root has no additional files in or below the directory of that code, because code can load them without naming them.
- The skill does not refer to a path outside its own directory, such as `../shared/guide.md`.

Otherwise the scan warns with the tap, the copy kept, the copy skipped and the reason.

## Breaking Changes (from 0.2.x)

- **`@commit` specifier** produces a hard error for non-gist taps. Shallow clones cannot checkout arbitrary commits.
- **Private repos** require `git` to authenticate on its own (previously used `GITHUB_TOKEN`). Clones always use `https://github.com/...`, so use an HTTPS credential helper or an `insteadOf` rewrite to SSH. See [Private repositories](../README.md#private-repositories).
- **`git` is a hard requirement.** `check_git()` runs before any git operation.

## What Still Uses the GitHub API

- Gist skill discovery and installation (`discover_skills_from_gist`, `fetch_gist`)
- Star list imports (`fetch_star_list_repos` via GraphQL)
- Gist tap discovery in `add_tap` (`discover_skills_from_repo`)

## Dependencies

- **Added:** `walkdir` (recursive directory scanning)
- **Removed from production:** `flate2`, `tar` (tarball extraction)
- **Kept:** `reqwest` (gist API, star-list GraphQL)
