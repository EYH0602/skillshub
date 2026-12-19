# Skill dependencies

**Date**: 2026-12-18
**Status**: Implemented

## Why

A skill can depend on other skills: a report-writing skill may tell the agent to use a plain-language skill. When that is said only in the skill's body text, installing the skill on another machine installs neither dependency, and nothing reports it. The declaration below is what `skillshub` reads.

## Declaration

```yaml
---
name: report-writer
description: Use when asked to write a report.
metadata:
  skillshub-requires: |-
    - anthropics/skills/pdf
    - EYH0602/skillshub/using-skillshub
---
```

The value is a string that holds a YAML list, written as a `|-` block. The [Agent Skills specification](https://agentskills.io/specification) defines `metadata` as a map from strings to strings and has no dependency field, so a real list or a top-level key would not conform. The `skillshub-` prefix avoids a clash with a future meaning of `requires`.

Rules (`src/registry/deps/declaration.rs`):

- Each entry is exactly `owner/repo/skill`, using ASCII letters, digits, `-`, `_` and `.`. Bare names are not accepted, because any tap could satisfy them. `@commit` is not accepted.
- Duplicates and self-references are ignored.
- A real YAML list under the key is accepted with a warning that suggests `|-`.
- These are errors, never treated as "no dependencies": a value that is not a list, a folded block (`>`) that joined the lines, a bad entry, the key at the top level of the frontmatter, and, when the key is present, frontmatter that is invalid YAML or has no closing `---`.
- A symlinked `SKILL.md` is refused.

## Install

`install`, `install-all`, `tap install-all`, `tap add --install` and `star-list --install` share one installer (`src/registry/deps/install.rs`).

1. **Walk** (`resolve` in `src/registry/deps.rs`). Starting at the requested skill, follow every requirement. Read the installed copy of a skill if there is one, otherwise the bundled directory or the tap clone. A visited set ends cycles. A requirement is met only by the same `owner/repo/skill`. The walk fails on an installed skill whose `SKILL.md` is gone, and prints the commands that repair it.
2. **Missing taps.** If stdin and stdout are terminals, list each missing tap with its URL and the skills that need it, ask once (default no), add them without installing their other skills, and walk again. Otherwise fail and print the `skillshub tap add` commands. A required skill that belongs to `owner/gists` cannot be added this way: run `skillshub add <gist-url>` first. A tap name that differs only in letter case from a configured one is an error, and the requested skill's own tap is never added.
3. **Name check.** Agent links use the bare skill name, compared without regard to case. If the skill has dependencies, fail when a new skill would share a name with another skill in the set or an installed one. If it has none, fail only when it would take the name of an installed skill that another skill requires.
4. **Copy**, dependencies first, saving each skill as it is installed.

Nothing is copied unless the walk and the name check succeed. The walk may clone a configured tap, and a confirmed tap stays added even if a later step fails. If a copy fails, the skills already copied stay installed and linked, the requested skill is not installed, and running the command again resumes. There is no rollback, so inside a dependency cycle one skill can be left installed without the other; `doctor` reports it.

`install` on an installed skill installs whatever it requires that is missing. `install --no-deps` skips the walk, the prompts and the name check.

A skill installed only because another needs it is recorded with `installed_as_dependency` in `db.json`. Naming it in `install`, `add` or a tap-wide install clears the mark. Nothing acts on the mark yet.

In a bulk install, one skill's failure is printed and the rest continue; Ctrl-C at a prompt ends the command. A declined tap, or one that could not be added, is not asked about or cloned again during that run, including across the repositories of one `star-list --install`.

## Reports, warnings and `doctor`

The messages are built in `src/registry/deps/report.rs`.

| Command | Behaviour |
|---|---|
| `add <url>`, `add <gist-url>` | Report what the added skills are missing, with `skillshub install <skill>`. Warn about name clashes between new and required skills. Install no dependencies. |
| `update` | Report what every targeted skill is missing, including skills already up to date. |
| `tap update --install-new` | Report and warn as `add` does, for the newly installed skills. |
| `uninstall`, `prune`, `update --prune`, `tap update --prune`, `tap remove` | Warn "`X` is required by `A`", once per command. Skills removed by the same command are not listed. Never block. |
| `prune --dry-run` | Show the same warnings for what would be removed. |
| `tui` delete flows | Show the warnings before asking for confirmation. |
| `doctor` | Count each unreadable declaration, each missing dependency and each name clash that involves a required skill. |
| `project sync` | Does not read declarations. |

A removal check cannot see what a skill with an unreadable declaration requires, so each removal also names the remaining installed skills whose declarations cannot be read.

After `--prune`, the report leaves out the skills just removed: they are gone from their source, so `install` could not bring them back.

## Security and limits

A dependency puts third-party instructions, and possibly scripts, into the agent's context, and one skill can bring in a chain of them. Entries are full ASCII names, a new tap needs confirmation on a terminal, the install list is printed with who requires each entry, and installing only copies files, skipping symlinks.

- Skills from taps you have already added install without a prompt.
- Content is not pinned. A dependency gets what its tap clone has checked out; the installed commit is recorded.
- The terminal confirmation prevents accidental additions, not deliberate ones: a coding agent can run the printed `tap add` commands itself.
- Skillshub only makes sure dependencies are installed. The skill text must still tell the agent to use them.
- A skill that skillshub does not manage, already in an agent directory under the same name, is not detected by the name check. Linking skips it.

## Not built

- `update` installing newly declared dependencies.
- Removing dependencies that nothing requires anymore.
- A completeness check in `project sync`, which first needs a rule for matching `owner/repo/skill` to a `skillshub.yaml` entry.
- Version constraints.
