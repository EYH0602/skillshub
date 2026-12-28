# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.9.0] - 2026-12-27

### Added

- `skillshub agents refresh` updates recorded link status from managed links on disk without changing any links or skills.
- `skillshub agents ignore <agent>` hides an agent and skips it during automatic linking. Use `agents unignore <agent>` to restore it or `agents --all` to see ignored and missing agents.

- Install with Homebrew: `brew install EYH0602/tap/skillshub`. Stable releases update the formula automatically. See [Homebrew release](docs/homebrew-release.md).

## [1.8.0] - 2026-12-27

### Added

- Support for Pi (`~/.pi/agent`) and Oh My Pi (`~/.omp/agent`). `skillshub agents` detects them, and `skillshub link` links skills into their `skills` subdirectories. Global external scans read the same directories. See [Pi and Oh My Pi support](docs/pi-omp-support.md).
- `skillshub external scan --project` also reports skills in `.pi/skills` and `.omp/skills`.

## [1.7.2] - 2026-12-27

### Fixed

- A tap that ships the same skill at several paths, such as `SKILL.md` and `skills/<name>/SKILL.md`, no longer causes a duplicate skill name warning when the copies are interchangeable. Copies with a different `SKILL.md`, or with different or missing companion files, are still reported, now with the reason.
- The copy used no longer depends on directory order: `skills/<name>/`, then `skill/<name>/`, then the tap root, then other paths alphabetically. If that copy lacks a file the skill refers to and another copy with the same `SKILL.md` has it, the complete copy is used.
- `skillshub update` records the new source path when a skill moved within its tap.

## [1.7.1] - 2026-12-27

### Fixed

- The duplicate skill name warning shows the tap and the relative path of both `SKILL.md` files, the one kept and the one skipped. A copy at the tap root was previously shown as an empty path.

## [1.7.0] - 2026-12-18

### Added

- Skill dependencies. A `SKILL.md` can list the skills it needs, as full `owner/repo/skill` names, in `metadata.skillshub-requires` (a `|-` block string holding a YAML list). See [Skill dependencies](docs/skill-dependencies.md).
- `install`, `install-all`, `tap install-all`, `tap add --install` and `star-list --install` also install everything a skill requires. A tap that is not configured is added only after confirmation on a terminal; otherwise the command prints the `tap add` commands. `install --no-deps` installs only the named skill.
- `add`, `update` and `tap update --install-new` report missing dependencies and the command that installs them. `add` and `--install-new` warn about name clashes with required skills.
- `uninstall`, `prune`, `--prune`, `tap remove` and the TUI delete flows warn when a remaining skill requires a removed one.
- `doctor` reports unreadable declarations, missing dependencies and name clashes with required skills.

Limits: skills from already-added taps install without a prompt; dependency content is not pinned; the terminal confirmation prevents accidental additions, not deliberate ones by an agent that runs the printed `tap add` commands; skillshub only makes sure dependencies are installed, so the skill text must still tell the agent to use them.

### Changed

- `install` fails when a skill with dependencies, or one of them, would share an agent link name with another skill, or when a new skill would take the name of a required one.

## [1.6.3] - 2026-12-18

### Fixed

- `skillshub external scan` and `skillshub link` track only directories that contain a `SKILL.md`, in agent skill directories as well as `~/.agents/skills`. Non-skill directories such as `.trash`, `synced` and `.system` are no longer linked into other agents.
- `skillshub external scan` and `skillshub link` stop tracking an external skill whose source directory disappeared, lost its `SKILL.md`, or whose name is now installed by Skillshub, and report the removed entries.

## [1.6.2] - 2026-12-18

### Security

- Update `serde_json` to 1.0.157 and `url` to 2.5.9 in the lockfile, clearing RUSTSEC-2026-0592, RUSTSEC-2026-0649, RUSTSEC-2026-0650, and RUSTSEC-2026-0659.

## [1.6.1] - 2026-12-18

### Fixed

- `skillshub install` and `skillshub add` no longer delete and re-clone a tap on every run when `git` rewrites GitHub URLs with `url.<base>.insteadOf` (for example, to use SSH for private repositories).

## [1.6.0] - 2026-11-28

### Added

- `skillshub agents` detects Crush, and `skillshub link` links skills into its user-level skills directory. ([#86](https://github.com/EYH0602/skillshub/pull/86))
- `skillshub tap update <tap> --install-new` installs only skills added since the previous registry refresh. It leaves older, uninstalled skills alone. ([#87](https://github.com/EYH0602/skillshub/pull/87))
- `skillshub project sync` installs the Git revisions pinned in a project's `skillshub.yaml` into `.agents/skills`. `skillshub project list` shows the project's managed skills. Neither command changes global installations. ([#88](https://github.com/EYH0602/skillshub/pull/88))
- `skillshub tap add --local <dir> --name <owner/repo>` uses a local Git repository as a tap. It reads committed skills without changing the source repository. ([#89](https://github.com/EYH0602/skillshub/pull/89))
- `external scan` and `link` discover global Vercel Skills installs in `~/.agents/skills`. `external scan --project <DIR>` reports project installs without linking them globally.

### Fixed

- `skillshub link` no longer stops syncing agents when an existing external skill link points to a missing source.

## [1.4.1] - 2026-11-20

### Added

- `skillshub prune [owner/repo]` uninstalls installed skills their source no longer lists, without updating anything else. `--dry-run` previews the removals; unverifiable sources keep their skills and fail the run.

### Fixed

- `skillshub update --prune` checks the upstream default tap instead of requiring a local bundle. A failed refresh keeps the installed copies.

### Security

- Update `openssl`, `rustls`, and `rustls-webpki` in the lockfile, clearing 13 published advisories affecting the bundled binaries.

## [1.4.0] - 2026-10-03

### Added

- Google Antigravity agent support (`~/.gemini/config/skills`).

### Fixed

- SKILL.md files whose frontmatter is not valid YAML (for example, an unquoted
  `description` containing `": "`) are no longer dropped. skillshub falls back
  to a lenient parser for `name`, `description` and `license` and prints a
  warning on tap add / update. When parsing fails entirely, the real YAML error
  is shown instead of "missing name field".

## [1.3.0] - 2026-08-19

### Added

- `skillshub tui`: interactive TUI mode as a tap-centric hub for managing taps
  and skills, with batch skill removal (agent symlinks cleaned up
  automatically) and tap deletion directly from the tap list.

### Fixed

- `skillshub link` now replaces dangling agent symlinks instead of leaving them
  broken.
- Upgrade reqwest to 0.12 to resolve h2 RUSTSEC-2026-0258.

## [1.2.0] - 2026-07-29

### Added

- `--prune` flag on `skillshub update` and `skillshub tap update`. Opt-in, so
  default behavior is unchanged (detect and warn only). When set, installed
  skills that no longer exist upstream are uninstalled automatically — removing
  the install directory, the `db.installed` entry, and any now-empty tap
  directory. `skillshub update --prune` covers both tap-sourced and
  gist-sourced skills. See `docs/prune-orphaned-skills.md`.

### Fixed

- `tap update --prune` no longer silently no-ops when re-run after a plain
  `tap update`. Orphan detection is now membership-based (installed skills
  absent from the current registry) instead of a diff against a baseline the
  same run overwrites, so the "re-run with --prune" hint actually works.
- `update --prune` for clone-backed taps now decides what to prune against the
  freshly pulled clone rather than a possibly-stale cache, avoiding both
  incorrect prunes and a cryptic "skill path not found in local clone" error
  when a skill was removed upstream.

## [1.1.0] - 2026-05-07

### Added

- Bundled `using-skillshub` skill in the default `EYH0602/skillshub` tap.
  Teaches AI coding agents how to drive the `skillshub` CLI: tap-vs-install-vs-link
  mental model, command decision table, common workflows (one-skill install,
  whole-tap subscribe, gist install, re-link, update, uninstall), and SKILL.md
  authoring guidance. Bundles `cli-reference.md` and `architecture.md` as
  references so the skill is self-contained after install.

### Removed

- Previously bundled skills (analyze-ci, docs-review, docstring, fuzzing,
  github-actions-templates, paper-polish, python-packaging, read-repo-references,
  senior-data-scientist, temporal-python-testing, testing-python,
  uv-package-manager, write-unit-tests). The default tap now ships a single
  focused skill; broader skill curation is intentionally moving out of this
  repo.

### Changed

- Documentation examples (`README.md`, `CLAUDE.md`, `AGENTS.md`, doc comments
  in `src/cli.rs`) now reference `EYH0602/skillshub/using-skillshub` instead
  of a non-existent `code-reviewer`, so copy-pasting examples actually works
  against the default tap.

## [1.0.4] - 2026-05-07

### Changed

- GitHub API authentication now reads `GH_TOKEN` in addition to `GITHUB_TOKEN`,
  matching the `gh` CLI convention. `GH_TOKEN` takes precedence when both are
  set. (#67)

## [1.0.3] - 2026-04-22

### Added

- Kiro CLI agent support — detects `~/.kiro/` and links skills into
  `~/.kiro/steering/` (Kiro's equivalent of `~/.claude/skills/`).
- Six additional trending coding agents: Gemini CLI, GitHub Copilot, JetBrains
  Junie, Augment Code, Warp, and Cline.

## [1.0.2] - 2026-04-22

### Fixed

- OpenCode skills path corrected from `~/.opencode/skill` to `~/.opencode/skills`
  (closes #70).

## [1.0.1] - 2026-03-24

### Fixed

- `truncate_string` no longer panics when truncation falls inside a multi-byte
  UTF-8 character (e.g. CJK text in tap names or skill descriptions). Previously
  sliced at raw byte offsets; now respects character boundaries.

## [1.0.0] - 2026-03-24

### Added

- `skillshub completions <shell>` subcommand for generating bash, zsh, and fish
  shell completion scripts (always in sync with CLI definition).
- `has_scripts` and `has_references` columns in `skillshub list` output.
- GitHub Release workflow with pre-built binaries for Linux (x86_64) and macOS
  (x86_64, aarch64) — triggered on `v*` tags.
- `cargo audit` CI job with weekly scheduled runs to detect dependency
  vulnerabilities.
- macOS CI test matrix alongside existing Linux CI.
- CI status badge in README.
- CHANGELOG.md reconstructed from git history.

### Changed

- Optimized release binary: strip symbols, LTO, single codegen unit.
- Split CI into separate lint and test jobs for faster feedback.
- Cleaned up crate metadata: added `readme`, `rust-version` (MSRV 1.74.0), and
  expanded `exclude` list for leaner published crate.
- Consistent colored output across all commands (green/yellow/red).
- `NO_COLOR` environment variable is respected for color suppression.

### Removed

- Dead code: `tarball_url()` method and its test assertion.
- Unnecessary `#[allow(dead_code)]` annotations on actively-used functions and
  serde-deserialized structs.

## [0.3.0] - 2026-03-23

### Added

- Git-based tap management: taps are now cloned and updated via `git` instead of
  the GitHub API, eliminating rate-limit issues and improving performance.
- `skillshub doctor` command for environment diagnostics (checks `git`, config,
  cloned taps).
- `--branch` flag on `tap add` to track a non-default branch; the branch choice
  is persisted in `TapInfo`.
- Git resilience helpers (`check_git`, `ensure_clone`, `pull_or_reclone`) for
  robust clone recovery.
- Broader skill discovery via `walkdir` with duplicate-path warnings.

### Changed

- `tap add` clones the repository locally before discovering skills.
- `tap update` performs `git pull` and re-scans the local clone.
- `tap remove` cleans up the clone directory on disk.
- `install` prefers the local clone over an API download.
- `update` pulls from the local clone with API fallback removed.

### Removed

- GitHub API fallback for skill installation and updates; `git` is now a hard
  runtime dependency.
- Dead API helper functions in `github.rs`; `copy_dir_contents` moved to
  `util.rs`.

## [0.2.0] - 2026-03-22

### Added

- Skill installation from GitHub Gists (`install gist:<id>`).
- `clean all` command for full uninstall/purge of skillshub data.
- `star-list` command to import taps from a GitHub user's starred repositories.
- `install-all` installs every skill from all added taps.
- License, author, and version fields in `SKILL.md` frontmatter.
- Support for Kimi, OpenClaw, and ZeroClaw agents.
- Tap update diff: shows newly added and removed skills after `tap update`.
- Auto-uninstall of skills when removing a tap (with `--keep-skills` opt-out).

### Changed

- `tap remove` now auto-uninstalls associated skills by default; pass
  `--keep-skills` to retain them.
- Docs moved from `CLAUDE.md` to `docs/` directory; `CLAUDE.md` slimmed to
  process rules only.

### Fixed

- Normalize default-tap flags and guard impossible skill counts in `tap list`.
- Install default-tap skills from local bundled directory instead of network.
- Catch `reqwest`/`system-configuration` panics in `build_client`.
- Downgrade `wiremock` to 0.5 for stable Rust compatibility.
- Address clippy warnings in `github.rs`.
- Update docs with new `SKILL.md` fields and improve `info` display order.

### Removed

- Low-quality bundled skills pruned from the default tap.

## [0.1.10] - 2026-02-04

### Added

- Exponential back-off for GitHub API rate-limit retries.

### Fixed

- Use this repository (`EYH0602/skillshub`) as the default tap instead of the
  previous hardcoded value.

## [0.1.9] - 2026-01-30

### Added

- Trae IDE agent support.

### Fixed

- Discover skills when `SKILL.md` is at the repository root.

## [0.1.8] - 2026-01-19

### Fixed

- Detect repository's default branch instead of hardcoding `main`.

## [0.1.7] - 2026-01-18

### Added

- `clean` commands for cache and symlink cleanup.

## [0.1.6] - 2026-01-18

### Added

- `tap add` accepts `owner/repo` shorthand format.
- Integration test infrastructure and first test suite.
- `cache` and `install-all` commands for bulk tap operations.
- `scan` command to detect skills already present on disk.
- `GITHUB_TOKEN` authentication for API requests.
- Auto-discovery of skills from git repositories using `owner/repo` tap naming.

### Fixed

- Remove `skill-create` command that conflicted with the default Anthropic tap.

## [0.1.0] - 2026-01-15

### Added

- Initial CLI: `install`, `uninstall`, `list`, `link`, `info` commands.
- Tap registry with `tap add`, `tap remove`, `tap list`.
- Per-skill agent linking (creates config symlinks for each supported agent).
- Anthropic skills as the default tap.
- Basic table-formatted output for skill listings.

[1.8.0]: https://github.com/EYH0602/skillshub/compare/v1.7.2...v1.8.0
[1.7.2]: https://github.com/EYH0602/skillshub/compare/v1.7.1...v1.7.2
[1.7.1]: https://github.com/EYH0602/skillshub/compare/v1.7.0...v1.7.1
[1.7.0]: https://github.com/EYH0602/skillshub/compare/v1.6.3...v1.7.0
[1.6.3]: https://github.com/EYH0602/skillshub/compare/v1.6.2...v1.6.3
[1.6.2]: https://github.com/EYH0602/skillshub/compare/v1.6.1...v1.6.2
[1.6.1]: https://github.com/EYH0602/skillshub/compare/v1.6.0...v1.6.1
[1.6.0]: https://github.com/EYH0602/skillshub/compare/v1.4.1...v1.6.0
[1.0.0]: https://github.com/EYH0602/skillshub/compare/v0.3.0...v1.0.0
[0.3.0]: https://github.com/EYH0602/skillshub/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/EYH0602/skillshub/compare/0.1.10...v0.2.0
[0.1.10]: https://github.com/EYH0602/skillshub/compare/d291d9e...0.1.10
[0.1.9]: https://github.com/EYH0602/skillshub/compare/0.1.8...d291d9e
[0.1.8]: https://github.com/EYH0602/skillshub/compare/0.1.7...0.1.8
[0.1.7]: https://github.com/EYH0602/skillshub/compare/0.1.6...0.1.7
[0.1.6]: https://github.com/EYH0602/skillshub/compare/d5bde06...0.1.6
[0.1.0]: https://github.com/EYH0602/skillshub/tree/d5bde06
