# Refresh agent link status and ignore unused agents

## Background

`skillshub agents` scans known configuration directories each time. Uninstalling an app can leave an empty directory, and shared roots such as `~/.gemini` can still be needed by another app. The table gets `linked` from `db.linked_agents`, which can outlive the links or be set after linking zero skills. Global cleanup affects unrelated agents. Users need to correct status and opt out without deleting anything.

## Proposed behavior

- `skillshub agents refresh` rescans all detected agents, including ignored ones, and reconciles the saved link set in both directions. Report changes, including missing agents. Keep ignore preferences even if no directories remain. An empty directory is still detected, but zero live managed links means **not linked**. Do not infer whether an app is installed.
- Count live symlinks to managed skill directories under Skillshub's canonical skills root, including valid relative links and the legacy whole-directory link to that root. Don't infer ownership from a matching name, a broken link, a local copy, an external skill, or shared `~/.agents/skills` visibility. Inspect each configured destination independently, not its parent. Preserve status on inspection errors and report them. Use the same criterion after `link` so zero-skill runs do not undo refresh.
- `skillshub agents ignore cursor` and `unignore .cursor` accept known names with or without the dot, even when absent. Persist a default-empty `ignored_agents` set in the existing database. Repeating a command is harmless. Reject unknown names. Neither command changes links or runs `link`.
- Omit ignored agents from the default table and skip them as destinations and discovery sources in `link`, including automatic callers. Exclude cached external sources from ignored agents during linking, without deleting their records. Keep the shared source independent. Do not change explicit cleanup or project scanning.
- `skillshub agents --all` includes ignored agents, marking ignored status separately from link status and showing absent ignored agents as missing. It is not a catalog of every supported app. Explain how to see hidden entries when none are active.
- Agent commands must not trigger legacy migration that moves files. Refresh writes only database metadata, never removes directories, skills, or links, and never silently replaces an unreadable database.

## Implementation and verification

1. Extend clap parsing and dispatch, centralize known-name validation, and add backward-compatible preferences. Test old database input, validation, repeated operations, and display.
2. Add link inspection and reconciliation. Test missing directories, zero skills, relative and stale links, unrelated same-name entries, legacy links, shared roots, unreadable data and idempotence.
3. Filter the common link path. Test ignored destinations and sources, shared skills, automatic linking, unignore, and preservation of existing files in isolated homes.
4. Update `README.md`, `CLAUDE.md` and the CLI reference. Replace this plan with a design note in `docs/`. Run formatting checks, tests and isolated CLI smoke checks. Push only the feature branch and open a non-draft PR against `EYH0602/skillshub:main` without merging.
