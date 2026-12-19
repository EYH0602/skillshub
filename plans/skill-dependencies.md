# Plan: skill dependencies

Status: proposal, waiting for human review. Nothing is implemented.

## Problem

A skill cannot declare the skills it needs in a form a tool can read. `write-doc` (in a private tap) requires `ARA-Labs/plain-language-skill/plain-language` and `blader/humanizer/humanizer`, but says so only in its body text. Installing `write-doc` on another machine installs neither, and nothing reports it.

## Scope

v1:

- Read a dependency declaration from `SKILL.md`. Entries are full `owner/repo/skill` names only, because a bare name could be satisfied by any tap.
- `install` also installs everything the skill needs, directly or indirectly. This is a graph walk with a visited set. There are no version constraints and no solver.
- A missing tap is listed and added only after confirmation. A non-interactive run fails and prints the commands to run.
- Two skills with the same bare name are an error when a dependency is involved, because agent links use the bare name.
- `doctor` reports missing dependencies. `uninstall` warns when another installed skill still requires the target.
- Add the declaration to `write-doc`, in its own repository.

Later: `update`, `prune`, autoremove, and a completeness check in `project sync`.

## Declaration format

### Recommendation

A string under `metadata` that itself holds a YAML list, written as a block scalar (`|-`):

```yaml
---
name: write-doc
description: Use when asked to draft, write, or create a doc, ...
metadata:
  skillshub-requires: |-
    - ARA-Labs/plain-language-skill/plain-language
    - blader/humanizer/humanizer
---
```

It reads as a YAML list and stays within the Agent Skills spec. The [specification](https://agentskills.io/specification) allows only `name`, `description`, `license`, `compatibility`, `metadata` and `allowed-tools`, defines `metadata` as a map from string keys to string values, and has no dependency field. It also recommends "reasonably unique" metadata key names, hence the `skillshub-` prefix: if another tool or a later spec gives plain `requires` a different meaning, skillshub will not misread it.

### Options compared

Checked with `skills-ref` 0.1.0 (the reference validator, agentskills commit `83021e2`, strictyaml 1.7.3) and with the current `parse_frontmatter` from `src/skill.rs`. The test fixtures used the key `requires`; the recommended block with `skillshub-requires` was also validated on a copy of `write-doc`.

| Option | `skills-ref validate` | `skills-ref read-properties` | Verdict |
|---|---|---|---|
| Real list under `metadata` (block style) | passes | value becomes the Python repr `"['o/r/one', 'o/r/two']"` | Rejected: breaks the string-to-string rule, and tools built on `skills-ref` get a mangled value |
| Real list under `metadata` (`[a, b]` style) | fails, flow style is disallowed | fails | Rejected |
| Top-level `requires` list | fails: `Unexpected fields in frontmatter: requires` | field is dropped | Rejected: non-conformant, and may collide with a future spec field |
| **Block-scalar string holding a YAML list** | passes | string preserved as written | **Recommended** |
| Space-separated string | passes | preserved | Rejected: awkward to read and edit |
| Sidecar file (e.g. `skillshub-deps.yaml`) | passes, the validator does not read it | not included | Rejected: see below |

A sidecar allows a real list, but it splits one declaration off from `SKILL.md`, and `add <gist-url>` writes only `SKILL.md`, so gist skills would lose it. There is precedent: the Codex source reads tool dependencies from `agents/openai.yaml`.

Other readers: current skillshub parses all the frontmatter variants above without error and ignores the key. The Codex frontmatter parser (`codex-rs/skills/src/parser.rs`, commit `a4b1d18`, read but not run) takes only `short-description` from `metadata` and does not reject unknown keys. Claude Code was not checked.

The cost of the recommendation is a second YAML parse, and editors will not highlight or check the inner list.

### Upstream state

No upstream decision to follow yet:

- [#100](https://github.com/agentskills/agentskills/issues/100) (open) asks for dependencies. Commenters raise prompt injection and the lack of a central naming authority. Some contributors suggest solving this at the distribution layer instead of in `SKILL.md`.
- [#110](https://github.com/agentskills/agentskills/issues/110) (open RFC) proposes a top-level `requires` list of `{skill, version}`.
- [#485](https://github.com/agentskills/agentskills/issues/485) (open) proposes top-level `dependencies.tools`. It is about tools, not skills.
- [PR #524](https://github.com/agentskills/agentskills/pull/524) (open, not merged) documents that there is no dependency mechanism and nothing auto-installs.

### Parsing rules

- The value must be a string that parses as a YAML sequence of strings.
- Each item is exactly three segments, `owner/repo/skill`, using ASCII letters, digits, `-`, `_` and `.`. `owner/repo` must pass `is_valid_repo_id` and `skill` must pass `is_safe_skill_name`. `@commit` is rejected.
- Duplicates and self-references are ignored.
- These are errors, never silently skipped: a real list (the message says to add `|-`), a space-separated string, a bad item, and the key at the top level instead of under `metadata`.
- The lenient frontmatter fallback drops all of `metadata` (checked: an unquoted `: ` in `description` is enough to trigger it). If the fallback is used and the frontmatter has a `skillshub-requires:` line, report "invalid YAML, cannot read dependencies" instead of treating the skill as having none. Listing and linking keep working; installing it fails.

## Install behaviour

### Resolve first, then install

New module `src/registry/deps.rs` (`registry/skill.rs` is already over 1,800 lines).

1. Walk from the requested skill. Read each `SKILL.md` from the installed copy if the skill is installed, otherwise from the tap clone at the registry path (bundled directory for bundled default-tap skills). Apply the same containment check as `copy_skill_from_clone` and refuse a symlinked `SKILL.md`.
2. A requirement is met only by the exact same `owner/repo/skill`. Installed dependencies are not reinstalled, but their own requirements are still walked.
3. A visited set ends cycles. The result is ordered dependencies first.
4. If a skill is not in its tap's cached registry, fail, name the skill that requires it, and suggest `skillshub tap update <tap>`.

Nothing is copied into the install directory until the whole walk and the name check succeed. The walk may clone a tap, which installs nothing.

`install` on an already-installed skill now also installs its missing dependencies. This is the repair command that `doctor` prints.

### Missing taps

- Interactive (stdin and stdout are terminals, as in `tui`): list each missing tap with its `https://github.com/owner/repo` URL and the skill that requires it, then ask once, default no. Add each with `add_tap(.., install = false)`, reload `db.json` (`add_tap` saves its own copy), and walk again. A newly read skill may name further taps, which are asked about the same way.
- Non-interactive: change nothing and fail with one `skillshub tap add owner/repo` line per tap, then the `install` command to rerun. Deeper missing taps only show up on the next run.
- `owner/gists/skill` cannot be added with `tap add`. It is satisfied only if already installed; otherwise fail and say to use `skillshub add <gist-url>`.
- A tap already registered under that name counts as present, including a local tap.

### Name clashes

The check runs before anything is copied and names both skills.

- If the requested skill declares dependencies: fail when a skill in the dependency set shares its bare name with another skill in the set or with an installed skill from elsewhere.
- If it declares none: fail only when the clashing installed skill is required by another installed skill.
- All other clashes keep today's behaviour (a warning at link time).

A skill that skillshub does not manage, already sitting in an agent directory under the same name, is not covered: linking skips it as it does today.

### Partial failure

Skills are installed dependencies first and saved one at a time, as `install_skill_internal` does now. On a copy error, stop, link what was installed, and list it. The requested skill is not installed without its dependencies, and rerunning resumes. There is no rollback. Inside a dependency cycle one member can end up installed without the other; `doctor` reports it.

### Commit pins

Entries cannot pin a commit, since git taps already reject `install x@commit`. A dependency gets whatever its tap clone has checked out, and the installed commit is recorded as today.

### Which commands

| Command | v1 |
|---|---|
| `install` | full dependency install |
| `install-all`, `tap install-all`, `tap add --install`, `star-list --install` | full dependency install for each skill (they share `install_all_from_tap_internal`); one skill's failure is printed and the rest continue |
| `add <url>`, `add <gist>`, `update`, `tap update --install-new` | report missing dependencies and print the `skillshub install <skill>` command that fixes them |
| `project sync` | unchanged |

## Uninstall and doctor

- `uninstall`, the TUI uninstall confirmation and `tap remove` warn: "`X` is required by `A`". They do not block. Skills being removed in the same operation are not listed as dependents.
- `doctor` reads each installed `SKILL.md` and counts as issues: invalid declarations, and each missing dependency with the command `skillshub install <dependent>`.

## Security

A dependency pulls third-party instructions, and possibly scripts, into the agent's context. One skill can bring in a whole chain.

v1 protections:

- Full names only, ASCII only, so no bare-name hijacking or look-alike characters in the prompt.
- A new tap needs confirmation and is never added by a non-interactive run.
- The full install list is printed, with who requires each entry, before copying.
- Installing only copies files and skips symlinks (`copy_dir_contents`).

Limits to state in the docs:

- Skills from taps you already added install without a prompt.
- Content is not pinned.
- The confirmation requires a terminal, but a coding agent can run the printed `tap add` commands itself. It prevents accidental additions, not deliberate ones.

## Implementation steps

1. `src/skill.rs`: add `required_skills(content) -> Result<Vec<SkillId>>` with the parsing rules above. Make `is_valid_repo_id` `pub(crate)` so it can be reused.
2. `src/registry/deps.rs`: `resolve` (ordered plan plus missing taps, no side effects beyond cloning configured taps), the name-clash check, `missing_dependencies`, `dependents_of`.
3. `deps.rs` and `registry/skill.rs`: `install_with_dependencies`, taking the confirm and tap-add functions as arguments so tests need no terminal or network. Call it from `install_skill` and `install_all_from_tap_internal`.
4. Add the missing-dependency report to the `add`, `update` and `--install-new` paths.
5. Add the dependent warning to `uninstall_skill`, `remove_tap` (once for the whole set) and `commands/tui.rs`.
6. Add the dependency check to `commands/doctor.rs`.
7. Update `README.md`, `docs/cli-reference.md`, `CLAUDE.md` and `CHANGELOG.md`. Rewrite this plan as `docs/skill-dependencies.md` and delete it.
8. In the `write-doc` repository (separate change): add the block shown above and run `skills-ref validate`. After pushing, on an existing machine run `skillshub tap update <tap>`, `skillshub update <tap>/write-doc`, `skillshub install <tap>/write-doc`.

## Tests

Unit tests, with `SKILLSHUB_TEST_HOME` and `#[serial]` where they touch state:

- Parsing: valid block; no declaration; each error case in the parsing rules; lenient fallback with and without the key.
- Resolve: direct, transitive, diamond, cycle; installed dependency with a missing dependency of its own; unknown skill; missing tap; gist name.
- Clashes: within the set; against an installed skill; plain install over a required skill; unrelated clash still allowed.
- Install: dependencies first; copy failure leaves the requested skill uninstalled; already-installed skill gets missing dependencies; declined confirmation changes nothing; accepted confirmation adds the tap and continues.
- `dependents_of` excludes skills in the removal set.

Integration tests in `tests/dependencies_test.rs`, using local Git taps as `tests/local_tap_test.rs` does (no network): closure install and agent links; non-interactive missing tap fails and installs nothing; `install-all` with one broken declaration; `doctor` output; `uninstall` warning.

Finish with `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test --all-features`.

## Later phase

- `update`: install newly declared dependencies, with the same confirmations.
- `prune` and `--prune`: warn about dependents.
- Autoremove: needs to know which skills were installed only as dependencies.
- `project sync` completeness check, with no auto-install. `skillshub.yaml` entries have a bare `name`, `source`, `directory` and `revision`, so it first needs a rule for matching `owner/repo/skill` to an entry.

## Open questions

1. Key name: `metadata.skillshub-requires` (recommended) or the shorter `metadata.requires`?
2. Should a real YAML list under the key also be accepted? Recommended: no, one format, with an error that shows the fix.
3. Should v1 record in `db.json` that a skill was installed as a dependency? Recommended: yes. It is one optional field, and autoremove cannot reconstruct it later.
4. Should every bare-name clash become an error, including between skills with no dependencies? Recommended: no, that changes current behaviour.
5. Should `add` install dependencies instead of only reporting them?
6. Is a `--yes` flag wanted for adding taps in scripts? Recommended: not in v1.
