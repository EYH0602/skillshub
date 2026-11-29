# Project skills
**Date:** 2026-11-28

## TL;DR

Commit `skillshub.yaml` to share an exact set of skills with everyone who works on a Git repository. Run `skillshub project sync` to install the pinned files in `.agents/skills`, and `skillshub project list` to see what Skillshub manages there. Neither command touches global installs, agent links, or another project.

## Problem

Updating a global skill can change the instructions an agent uses across every project. A project manifest lets a team review changes to those instructions in the same way it reviews changes to code dependencies.

## Constraints

Both commands find the Git working tree root, including when run in a subdirectory. They refuse to run outside a Git working tree. They manage the shared `.agents/skills` directory only. They do not create per-agent folders, configure agents, or run automatically.

## Proposed approach

Put this `skillshub.yaml` at the root of the consuming project:

```yaml
skills:
  - name: using-skillshub
    source: https://github.com/EYH0602/skillshub.git
    directory: skills/using-skillshub
    revision: "993e8cc3b97b89a389b9e84df6204a91f654b2d1"
```

`name` is the destination folder name. Start it with a lowercase letter or digit, and use only lowercase letters, digits, hyphens, or underscores. Names must be unique. `source` is an `https://`, `ssh://`, or `file://` Git URL, or an absolute local repository path. Configure private-source credentials in Git rather than putting secrets in the manifest. `directory` is relative to the source repository root and uses forward slashes. Use `.` if `SKILL.md` is at the source root. `revision` is the full commit ID from `git rev-parse HEAD`, not a branch, tag, or abbreviated ID. Keep that commit reachable from a branch or tag at the source so teammates can fetch it.

```bash
skillshub project sync
skillshub project list
```

Sync makes a temporary full Git clone of each source within the consuming project. It stages regular files from the specified commit before it changes any installed skill. Each directory needs a regular `SKILL.md`. Sync copies the bytes stored in Git and preserves executable bits on Unix. It skips symlinks and submodules, and it never executes the skill scripts. If a pin cannot be resolved, sync leaves previous installs and the inventory in place instead of substituting the branch tip.

The generated `.agents/.skillshub-project.json` inventory and each installed directory's `.skillshub-project-owner` file together identify managed skills. List reads this ownership information without fetching anything and prints names, full revisions, sources, and source directories in name order. Sync can replace or remove a directory only if both records agree, and refuses to write at any unmanaged destination that already exists. If you replace an installed directory manually, do not copy its ownership file. Remove a manifest entry and sync to uninstall it, or set `skills: []` to uninstall all managed skills. A missing manifest is an error, not a request to uninstall.

## Alternatives considered

Links to the global store would save disk space, but global updates and uninstalls would change or break project installs. Cloning only the source branch tip would save time on the first sync, but it would not reliably provide older commits.

## Tradeoffs

Sync fetches full sources each time. It uses temporary disk space and requires access to the pinned sources, even when the manifest has not changed. Treat installed directories as generated files: sync replaces managed copies, including any edits within them. It rejects symlinks in the manifest path and at project install roots. If a sync is interrupted and leaves `.agents/.skillshub-project.lock`, check that no sync is still running, then remove the empty lock directory before retrying. A leftover `.agents/.skillshub-project-*` directory may contain backup copies of project skills under `previous/`.

## Migration

Existing global installs and manually managed project skills do not move or change. If an unmanaged folder conflicts with a manifest name, choose a different name or move the existing folder before syncing. An agent must already read `.agents/skills` to use the installed skills.

## Next Steps

Commit `skillshub.yaml` and ignore the generated inventory, temporary project state, and each managed skill directory. For the example above, add these lines to the project's `.gitignore`:

```gitignore
/.agents/.skillshub-project.json
/.agents/.skillshub-project.lock/
/.agents/.skillshub-project-*/
/.agents/skills/using-skillshub/
```
