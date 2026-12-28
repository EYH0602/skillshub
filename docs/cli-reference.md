# CLI Reference

## Adding Skills from URLs
```bash
skillshub add <github-url>                  # Add skill directly from GitHub URL
skillshub add <gist-url>                    # Add skill(s) from a GitHub Gist
```

## Skill Management
```bash
skillshub list                              # List all available skills
skillshub search <query>                    # Search skills across all taps
skillshub install <owner/repo/skill>        # Install a skill and the skills it requires
skillshub install --no-deps <owner/repo/skill>  # Install only this skill
skillshub uninstall <owner/repo/skill>      # Remove installed skill
skillshub update [owner/repo/skill]         # Update skill(s) to latest
skillshub update --prune                     # Update all, uninstalling skills removed upstream
skillshub prune [owner/repo]                 # Uninstall skills whose source no longer lists them
skillshub prune owner/repo --dry-run         # Preview what prune would remove
skillshub info <owner/repo/skill>            # Show skill details
skillshub install-all                       # Install all from all added taps
```

`update` keeps installed copies of skills that disappear upstream unless you pass `--prune`. Pruning removes the local install and tries to remove its matching agent symlinks, just like `uninstall`.

`prune` only removes; it never updates or installs anything else. It checks each source that still has installed skills — refreshing the tap's clone or fetching the gist — and uninstalls a skill only when the source confirms it is gone. Sources it cannot verify (failed pull, fetch, or scan) keep their skills, skills from removed taps (`tap remove --keep-skills`) are always kept, and any failed check or removal makes the command exit nonzero. Use it when cleanup is the only goal; see [Pruning Orphaned Skills](prune-orphaned-skills.md#behavior) and [Prune Command](prune-command.md).

## Skill Dependencies

A skill declares what it needs in `SKILL.md`, one full `owner/repo/skill` name per line:

```yaml
metadata:
  skillshub-requires: |-
    - anthropics/skills/pdf
```

| Command | What it does about dependencies |
|---|---|
| `install`, `install-all`, `tap install-all`, `tap add --install`, `star-list --install` | Installs everything required, dependencies first. `install --no-deps` turns this off. |
| `add`, `update`, `tap update --install-new` | Reports missing dependencies and the `skillshub install` command that fixes them. `add` and `--install-new` also warn about name clashes with required skills. |
| `uninstall`, `prune`, `update --prune`, `tap update --prune`, `tap remove`, TUI deletes | Warns when a remaining skill requires a removed one, and names remaining skills whose declarations cannot be read. Never blocks. |
| `doctor` | Counts unreadable declarations, missing dependencies and name clashes with required skills as issues. |
| `project sync` | Ignores dependencies. |

Before adding a tap that a dependency needs, `install` asks on the terminal (default no). Without a terminal it installs nothing and prints the `skillshub tap add` commands. That confirmation prevents accidental additions, not a coding agent that runs the printed commands itself. Skills from taps you have already added install without a prompt, and dependency content is not pinned. Skillshub only installs dependencies: the skill's instructions must still tell the agent to use them.

See [Skill dependencies](skill-dependencies.md) for the declaration rules.

## Project Skills

```bash
skillshub project sync                      # Apply the repository-root skillshub.yaml
skillshub project list                      # List installed project skills managed by Skillshub
```

Run either command inside a Git working tree. Sync installs into `.agents/skills`, replaces or removes only Skillshub-owned entries, and leaves the global installation untouched. See [Project skills](project-skills.md) for the manifest and ownership rules.

## Interactive TUI
```bash
skillshub tui                               # Interactive, tap-centric skill manager
```

`skillshub tui` is organized around taps:

1. **Tap list** (top level): `↑/↓` or `j/k` to move, `Enter` to enter the focused tap, `d`, `Delete`, or `Backspace` to delete the focused tap (uninstalls all its skills after a `y/N` confirm; the default tap cannot be deleted), plus trailing `Update everything` and `Quit` rows.
2. **Tap view**: `View/manage skills` or `Delete this tap…` (same deletion flow, reachable from inside the tap too).
3. **Skill list**: multi-select the tap's skills (space to toggle, type to filter; installed ones are pre-checked), then choose `Uninstall selected` or `Update selected`.

Both delete flows show which remaining skills require the ones being removed before asking for confirmation.

Requires a terminal (TTY); use the subcommands above in scripts. `Esc` cancels the current prompt and backs up one level (at the tap list it exits); `q` quits from the tap list only — inside the inquire prompts it is a filter keystroke. `Ctrl-C` exits.

Confirmation friction scales with blast radius: scoped deletes (uninstalling skills, deleting a tap) use a `y/N` confirm defaulting to No, while full-state deletion (`clean all`) requires typing `yes`. The difference is intentional.

## Star List Import
```bash
skillshub star-list <url>                   # Add all repos from a star list as taps
skillshub star-list <url> --install         # Also install all skills from each tap
```

Requires `GH_TOKEN` or `GITHUB_TOKEN` (GraphQL API requires authentication).
`GH_TOKEN` is checked first, matching the `gh` CLI.

## Tap Management

The default tap is `EYH0602/skillshub` (bundled).

```bash
skillshub tap list                          # List configured taps
skillshub tap add <owner/repo>              # Add a tap (defaults to GitHub)
skillshub tap add <github-url>              # Add a tap with full URL
skillshub tap add <owner/repo> --install    # Add tap and install all skills
skillshub tap remove <owner/repo>           # Remove a tap and uninstall its skills
skillshub tap remove <owner/repo> --keep-skills  # Remove tap but keep skills installed
skillshub tap update [owner/repo]           # Refresh tap registry
skillshub tap update <owner/repo> --install-new  # Install skills added since the last cached registry
skillshub tap update --prune                 # Refresh, uninstalling installed skills no longer in the tap
skillshub tap install-all <owner/repo>      # Install every missing skill from a tap
```

`tap update` refreshes the registry without changing installed copies by default. Pass `--prune` to uninstall skills missing from the refreshed registry. See [Pruning Orphaned Skills](prune-orphaned-skills.md#behavior) for what counts as a removal.

`--install-new` requires a tap name. It installs only skills found in the refreshed registry that were absent from the previous cache and are not already installed. The first refresh without a cache establishes a baseline and installs nothing. A plain refresh advances the baseline too. Since the new cache is saved even if an install fails, retry that skill with `skillshub install <owner/repo/skill>`. To install older missing skills too, use `tap install-all <owner/repo>`. Gist taps are skipped, and a failed refresh triggers neither installation nor pruning.

## Agent Management
```bash
skillshub link                              # Link skills to detected agents
skillshub agents                            # Show detected, non-ignored agents
skillshub agents --all                      # Include ignored and missing ignored agents
skillshub agents refresh                    # Recheck managed links without changing files in agent directories
skillshub agents ignore cursor              # Hide and skip Cursor during linking
skillshub agents unignore .cursor           # Enable future linking without creating links now
```

## External Skills Management
```bash
skillshub external list                     # List discovered external skills
skillshub external scan                     # Scan for external skills
skillshub external scan --project <DIR>     # Report project skills without changing global state
skillshub external forget <name>            # Stop tracking an external skill
```

Agent names accept an optional leading dot. Detection uses configuration directories, not executables. `refresh` updates [saved link status](agent-refresh-ignore.md); it does not hide leftover directories. Ignoring an agent affects linking, not explicit scans or cleanup.

Global discovery checks `~/.agents/skills` and recognized agent directories. `link` shares global external skills without replacing existing entries or duplicating shared-store skills for agents that can read them directly. Project scans report skills in `<DIR>/.agents/skills` and supported project agent directories. They do not write to the database or create links. See [External skill discovery](external-skill-discovery.md) for ownership and cleanup rules.

## Cleanup
```bash
skillshub clean cache                       # Clear cached registry data from taps
skillshub clean links                       # Remove all skillshub-managed symlinks
skillshub clean links --remove-skills       # Remove symlinks AND delete all installed skills
skillshub clean all                         # Full uninstall: remove all skillshub state
skillshub clean all --confirm               # Skip interactive confirmation prompt
```

## Migration
```bash
skillshub migrate                           # Migrate old-style installations
```
