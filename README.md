[![CI](https://github.com/EYH0602/skillshub/actions/workflows/ci.yml/badge.svg)](https://github.com/EYH0602/skillshub/actions/workflows/ci.yml)

# Skillshub

Skillshub is a package manager for AI coding agent skills - like Homebrew for skills.
Install skills once and link them to every detected agent so all of your agents stay in sync.

## Why Skillshub

- **Direct URL install**: Add skills directly from GitHub URLs - no registry needed
- **Tap-based registry**: Optionally organize skills into taps (like Homebrew)
- **One install, many agents**: A single skills registry in `~/.skillshub/skills`
- **One command to sync**: `skillshub link` wires skills into all detected agents
- **Version tracking**: Track which commit each skill was installed from
- **Reproducible project skills**: Commit a list of pinned skills for your Git repository
- **Clear skill format**: Each skill lives in its own folder with `SKILL.md` metadata

## Installation

### Homebrew (recommended on macOS)

Homebrew downloads a prebuilt binary and installs shell completions. You can install and upgrade Skillshub without installing Rust or compiling it locally.

```bash
brew install EYH0602/tap/skillshub
```

The formula also supports x86_64 Linux with glibc 2.39 or later (such as Ubuntu 24.04).

To upgrade an existing Homebrew installation:

```bash
brew upgrade skillshub
```

**Switching from Cargo?** Install the Homebrew version first, then remove the Cargo copy and verify which executable your shell uses:

```bash
cargo uninstall skillshub
hash -r
command -v skillshub
skillshub --version
```

Your settings, installed skills, and agent links stay in place.

### Cargo

Cargo compiles Skillshub locally and requires Rust 1.85 or later.

```bash
cargo install skillshub
```

### From Source

```bash
git clone https://github.com/EYH0602/skillshub
cd skillshub
cargo install --path .
```

## Quick Start

```bash
# Install from the default tap (bundled skill)
skillshub install EYH0602/skillshub/using-skillshub

# Or add third-party taps and install from them
skillshub tap add anthropics/skills
skillshub install anthropics/skills/frontend-design

skillshub tap add vercel-labs/agent-skills
skillshub install vercel-labs/agent-skills/vercel-deploy

# Link installed skills to every detected agent
skillshub link

# See which agents were detected
skillshub agents
```

## Commands

### Adding Skills from URLs

The easiest way to add skills is directly from GitHub URLs:

```bash
# Add a skill from any GitHub repository
skillshub add https://github.com/user/repo/tree/main/skills/my-skill

# Add a skill from a GitHub Gist
skillshub add https://gist.github.com/user/gist_id
```

Skills from repositories are organized as `owner/repo/skill-name`. Gist skills are organized as `owner/gists/skill-name`.

### Skill Management

```bash
# List all available and installed skills
skillshub list

# Search for skills
skillshub search python

# Install a skill from a tap (format: owner/repo/skill), with the skills it requires
skillshub install EYH0602/skillshub/using-skillshub
skillshub install --no-deps EYH0602/skillshub/using-skillshub   # Only this skill

# Show detailed info about a skill
skillshub info EYH0602/skillshub/using-skillshub

# Update installed skills to latest version
skillshub update                                    # Update all
skillshub update EYH0602/skillshub/using-skillshub    # Update one
skillshub update --prune                            # Also uninstall skills removed upstream

# Remove skills that no longer exist upstream (preview with --dry-run)
skillshub prune                                     # Check all installed skills
skillshub prune owner/repo                          # Check only installs from this tap

# Uninstall a skill
skillshub uninstall EYH0602/skillshub/using-skillshub

# Interactively browse taps, manage skills, or delete taps (d/Del/⌫ on a tap)
skillshub tui

# Install all skills from the default taps
skillshub install-all
```

### Skill Dependencies

A skill can name the skills it needs in its `SKILL.md` frontmatter:

```yaml
metadata:
  skillshub-requires: |-
    - anthropics/skills/pdf
    - EYH0602/skillshub/using-skillshub
```

Each line is a full `owner/repo/skill` name. The value is a block string (`|-`) holding a YAML list, so the frontmatter stays within the [Agent Skills specification](https://agentskills.io/specification).

- **Install.** `install`, `install-all`, `tap install-all`, `tap add --install` and `star-list --install` also install everything a skill requires, directly or indirectly. `install --no-deps` installs only the named skill. Running `install` on an installed skill adds whatever it requires that is missing.
- **New taps.** If a required skill is in a tap you have not added, `install` lists the taps and asks before adding them (default no). Without a terminal it installs nothing and prints the `skillshub tap add` commands.
- **Name clashes.** Agents link skills by their short name. `install` fails if a skill with dependencies, or one of them, would share that name with another skill, or if any new skill would take the name of a required one.
- **Reports.** `add`, `update` and `tap update --install-new` install no dependencies. They report what is missing and print the `skillshub install` command that fixes it. `add` and `--install-new` also warn when a new skill's name clashes with a required skill.
- **Removal.** `uninstall`, `prune`, `--prune`, `tap remove` and the TUI warn when a remaining skill requires one being removed. They do not block.
- **Check.** `skillshub doctor` reports unreadable declarations, missing dependencies and name clashes with required skills.

Limits:

- Skills from taps you have already added install without a prompt.
- Dependency content is not pinned to a commit.
- The terminal confirmation for a new tap prevents accidental additions. It does not stop a coding agent that runs the printed `tap add` commands itself.
- Skillshub only makes sure dependencies are installed. The skill's own instructions must still tell the agent to use them.

See [Skill dependencies](docs/skill-dependencies.md) for the exact rules. `project sync` does not read these declarations.

### Project Skills

To share a pinned skill set with teammates, add `skillshub.yaml` at your Git repository root and commit it:

```yaml
skills:
  - name: using-skillshub
    source: https://github.com/EYH0602/skillshub.git
    directory: skills/using-skillshub
    revision: "993e8cc3b97b89a389b9e84df6204a91f654b2d1"
```

Run either command from the root or a subdirectory:

```bash
skillshub project sync   # Install the pinned files in .agents/skills/<name>
skillshub project list   # List installed skills managed by Skillshub in this project
```

To remove a managed skill, delete its entry and sync again. Use `skills: []` to remove all managed project skills. Sync refuses to replace manually managed skills. If any pin is unavailable, sync leaves previous installs intact. These commands leave global skills, links, and other projects alone.

Only `.agents/skills` is managed. There is no automatic sync or per-agent linking. See [Project skills](docs/project-skills.md) for supported Git sources and how to keep generated files out of version control.

### Tap Management (Optional)

Taps are Git repositories containing skills. Skills are automatically discovered by scanning for folders with `SKILL.md` files - no special configuration required.

```bash
# List configured taps
skillshub tap list
# Skills column shows installed/available counts (e.g., 2/15 or 1/?)

# Add third-party taps (any GitHub repo with SKILL.md files)
skillshub tap add anthropics/skills
skillshub tap add vercel-labs/agent-skills

# Full URLs also work
skillshub tap add https://github.com/some-org/some-skills

# Add a tap and install all its skills in one command
skillshub tap add anthropics/skills --install

# Add a tap from a specific branch
skillshub tap add user/repo --branch dev

# Add skills from a Git repository on your computer
skillshub tap add --local "/path/to/my skills" --name local/my-skills --branch dev --install

# Update tap registries (re-discover skills)
skillshub tap update                        # Update all taps
skillshub tap update anthropics/skills      # Update specific tap
skillshub tap update anthropics/skills --install-new  # Install new skills found during this refresh
skillshub tap update --prune                # Also uninstall installed skills that were renamed/removed upstream

# Install every missing skill from a specific tap
skillshub tap install-all anthropics/skills

# Remove a tap (also uninstalls all its skills)
skillshub tap remove vercel-labs/agent-skills

# Remove a tap but keep its installed skills
skillshub tap remove vercel-labs/agent-skills --keep-skills
```

`--install-new` requires a tap name. It installs skills that were absent from the tap's previous cached registry and are not already installed. If there is no previous cache, the refresh saves one and installs nothing. A plain refresh also advances the cache, so it can use up the set of new skills. To retry an install that failed, run `skillshub install <tap>/<skill>`. Use `skillshub tap install-all <tap>` to install all missing skills, including older ones.

For a local tap, use an unused `owner/repo` ID. Skillshub stores the repository's absolute path and clones it into its own cache. It sees only commits on the selected branch (or the repository's default branch if you omit `--branch`), not staged or uncommitted edits. Use `skillshub tap update local/my-skills` to refresh the list of skills and `skillshub update local/my-skills/<skill>` to update an installed copy. Removing the tap leaves the source repository alone.

If a local tap skill's install folder already exists and Skillshub does not track it, move that folder before installing.

If a skill disappears from its tap, a plain update leaves the installed copy and its links in place. Use `--prune` to uninstall it. Skillshub also tries to remove matching agent symlinks. See [Pruning Orphaned Skills](docs/prune-orphaned-skills.md#behavior).

For cleanup without updating anything else, use `skillshub prune` (or `skillshub prune owner/repo`, preview with `--dry-run`): it checks each source that still has installed skills and uninstalls only skills the source confirms are gone. Sources it cannot verify keep their skills, and skills kept by `tap remove --keep-skills` are never touched. See [Prune Command](docs/prune-command.md).

### Import from GitHub Star Lists

If you curate skills taps in a GitHub star list, you can import all of them at once:

```bash
# Add all repos from a star list as taps
skillshub star-list https://github.com/stars/username/lists/skills

# Add taps and install all skills from each
skillshub star-list https://github.com/stars/username/lists/skills --install
```

This requires `GH_TOKEN` or `GITHUB_TOKEN` (the GraphQL API requires
authentication). `GH_TOKEN` takes precedence when both are set, matching the
`gh` CLI convention.

### Agent Linking

```bash
# Link installed skills to detected agents that aren't ignored
skillshub link

# Show detected agents and check their saved link status
skillshub agents
skillshub agents refresh

# Stop syncing an unused agent without deleting its files
skillshub agents ignore cursor
skillshub agents --all
skillshub agents unignore cursor
```

Skillshub detects configuration directories, not installed apps. If you uninstall Cursor but keep `~/.cursor`, `refresh` corrects the `linked` status without hiding Cursor. Use `ignore cursor` to hide it and skip it as both a source and destination during linking, including automatic linking after installation. `--all` shows ignored agents even if their directories are gone. `unignore` restores participation on the next `link`.

`linked` means at least one live link to a Skillshub-managed skill at the last check. External skills alone don't count. These agent commands never remove links, skills or configuration directories. Ignoring an agent does not exempt it from explicit cleanup. See [Agent status and preferences](docs/agent-refresh-ignore.md).

### External Skills Management

Skillshub can discover skills already on disk, including global installs from `npx skills` in `~/.agents/skills` and skills placed directly in agent directories.

```bash
# List discovered external skills
skillshub external list

# Scan for global external skills
skillshub external scan

# List project skills without adding them to the global library
skillshub external scan --project .

# Stop tracking an external skill (doesn't delete it)
skillshub external forget my-skill
```

`skillshub link` also scans for global external skills and shares them with detected agents. It leaves existing entries alone and skips extra links for agents that already read `~/.agents/skills`. Existing tracked sources keep their names; a new skill in the shared store takes precedence over a same-name agent copy.

Project scans only report local skills. They do not change global tracking or create links. Vercel still owns its installs, and `skillshub clean links` leaves links into its shared store alone. See [External skill discovery](docs/external-skill-discovery.md).

### Cleanup

```bash
# Clear cached tap registry data (forces re-fetch on next update)
skillshub clean cache

# Remove all skillshub-managed symlinks from agent directories
skillshub clean links

# Remove symlinks AND delete all installed skills
skillshub clean links --remove-skills

# Completely remove all skillshub state (full uninstall/purge)
skillshub clean all

# Skip the interactive confirmation prompt (useful for scripts/CI)
skillshub clean all --confirm
```

The `clean all` command is a full uninstall/purge: it removes all skillshub-managed symlinks from every detected agent directory, then deletes the entire `~/.skillshub/` directory (including all installed skills and the database). Without `--confirm`, it prints a summary of what will be removed and prompts you to type `yes` to proceed.

## Supported Agents

Skillshub automatically detects and links to these coding agents:

| Agent    | Directory      | Skills Path           |
| -------- | -------------- | --------------------- |
| Claude   | `~/.claude`    | `~/.claude/skills`    |
| Codex    | `~/.codex`     | `~/.codex/skills`     |
| OpenCode | `~/.opencode`  | `~/.opencode/skills`  |
| Aider    | `~/.aider`     | `~/.aider/skills`     |
| Cursor   | `~/.cursor`    | `~/.cursor/skills`    |
| Continue | `~/.continue`  | `~/.continue/skills`  |
| Trae     | `~/.trae`      | `~/.trae/skills`      |
| Kimi     | `~/.kimi`      | `~/.kimi/skills`      |
| OpenClaw | `~/.openclaw`  | `~/.openclaw/skills`  |
| ZeroClaw | `~/.zeroclaw`  | `~/.zeroclaw/skills`  |
| Kiro     | `~/.kiro`      | `~/.kiro/steering`    |
| Gemini   | `~/.gemini`    | `~/.gemini/skills`    |
| Copilot  | `~/.copilot`   | `~/.copilot/skills`   |
| Junie    | `~/.junie`     | `~/.junie/skills`     |
| Augment  | `~/.augment`   | `~/.augment/skills`   |
| Warp     | `~/.warp`      | `~/.warp/skills`      |
| Cline    | `~/.cline`     | `~/.cline/skills`     |
| Antigravity | `~/.gemini/config` | `~/.gemini/config/skills` |
| Pi       | `~/.pi/agent`  | `~/.pi/agent/skills`  |
| Oh My Pi | `~/.omp/agent` | `~/.omp/agent/skills` |
| Crush    | `~/.config/crush` (Unix default) | `~/.config/crush/skills` (Unix default) |

Skillshub detects Crush as `.crush` when its user directory already exists. On Unix, an absolute `XDG_CONFIG_HOME` sets the directory to `$XDG_CONFIG_HOME/crush`. On Windows, Skillshub uses `%LOCALAPPDATA%\crush` or falls back to `%USERPROFILE%\AppData\Local\crush`.

`skillshub link` writes to the `skills` subdirectory even if Claude is also detected. Skillshub does not use a project's `.crush/skills` directory or the `CRUSH_SKILLS_DIR` override for linking.

Skillshub detects Pi as `.pi` and Oh My Pi as `.omp` when their `agent` directories exist. It uses the default paths above and ignores `PI_CODING_AGENT_DIR`. See [Pi and Oh My Pi support](docs/pi-omp-support.md).

## GitHub API & Authentication

Tap operations (`tap add`, `tap update`, `install`, `update`) use **local git clone/pull** — no GitHub API calls and no rate limits.

The GitHub API is only used for:
- **Gist skills** (`skillshub add https://gist.github.com/...`)
- **Star list imports** (`skillshub star-list ...`)

For these operations, set `GH_TOKEN` (preferred) or `GITHUB_TOKEN` to avoid
rate limiting. When both are set, `GH_TOKEN` wins, matching the `gh` CLI:

```bash
export GH_TOKEN=your_token_here
# or
export GITHUB_TOKEN=your_token_here
```

### Private repositories

`tap add` takes a GitHub repository as `owner/repo` or `https://github.com/...`, and `add` takes the `https://github.com/...` URL of a skill folder. Neither accepts `git@` or `ssh://`, and both clone from `https://github.com/owner/repo`. Skillshub does not pass `GH_TOKEN` or `GITHUB_TOKEN` to `git`, so `git` must authenticate on its own. Choose one:

- **HTTPS:** set up a credential helper, for example with `gh auth setup-git`.
- **SSH:** have `git` rewrite GitHub HTTPS URLs to SSH. This applies to every `git` command on your machine:

  ```bash
  git config --global url."git@github.com:".insteadOf https://github.com/
  ```

- **Your own clone:** clone the repository yourself and run `skillshub tap add --local <DIR> --name owner/repo`. Skillshub reads committed changes from that clone, so pull it yourself to get upstream updates.

`project sync` sources in `skillshub.yaml` can also be `ssh://` URLs. See [Project skills](docs/project-skills.md).

## Shell Completions

Generate tab-completion scripts for your shell:

```bash
# Bash
skillshub completions bash > ~/.local/share/bash-completion/completions/skillshub

# Zsh (ensure ~/.zfunc is in your fpath)
skillshub completions zsh > ~/.zfunc/_skillshub

# Fish
skillshub completions fish > ~/.config/fish/completions/skillshub.fish
```

Completions are generated from the CLI definition, so they are always in sync with the installed version.

## Diagnostics

```bash
# Check git, tap clones, installed skills, orphan clones, and skill dependencies
skillshub doctor
```

## How It Works

1. Skills are organized by source: `~/.skillshub/skills/<owner>/<repo>/<skill>/`
2. A database at `~/.skillshub/db.json` tracks installed skills and their versions
3. Running `skillshub link` creates per-skill symlinks in each agent's skills directory
4. External skills are discovered and synced to agents that aren't ignored
5. Re-run `skillshub link` any time to keep all agents synchronized

## Skill Format

Each skill folder must contain a `SKILL.md` file with YAML frontmatter:

```yaml
---
name: skill-name
description: What this skill does
allowed-tools: Tool1, Tool2 # Optional, comma-separated or array
license: MIT                # Optional, SPDX identifier
metadata:                   # Optional nested block
  author: my-org
  version: "1.0"
  skillshub-requires: |-    # Skills this one needs
    - anthropics/skills/pdf
---

# My Skill

Instructions for the AI agent...
```

Required fields:
- `name` - The skill identifier

Optional fields:
- `description` - What this skill does and when to use it
- `allowed-tools` - Comma-separated string or YAML array of allowed tool names
- `license` - SPDX license identifier (e.g. `MIT`, `Apache-2.0`)
- `metadata.author` - Author or organization name
- `metadata.version` - Semantic version string (e.g. `"1.0"`)
- `metadata.skillshub-requires` - Skills this one needs (see [Skill Dependencies](#skill-dependencies))

The `license`, `metadata.author`, and `metadata.version` fields are displayed by `skillshub info` when present.

If the frontmatter is not valid YAML (for example, an unquoted `description` that contains `": "`), skillshub falls back to a line-based parser for `name`, `description`, and `license`, and prints a warning when the tap is added or updated. Quote such values or use a block scalar (`description: >-`) to avoid the warning.

Optional subdirectories:
- `scripts/` - Executable scripts the agent can run
- `references/` - Documentation to be loaded into context

## Creating a Tap (Optional)

Any GitHub repository can be a tap. Just add folders with `SKILL.md` files anywhere in your repo:

```
my-skills-repo/
├── skills/
│   ├── python-testing/
│   │   └── SKILL.md
│   └── code-review/
│       └── SKILL.md
├── advanced/
│   └── refactoring/
│       └── SKILL.md
└── README.md
```

All skills are automatically discovered when users add your repo:

```bash
skillshub tap add user/my-skills-repo
skillshub install user/my-skills-repo/python-testing
```

## Migration

If you have an existing installation from before the tap system was introduced, skillshub will automatically migrate your skills on the first run. You can also run migration manually:

```bash
skillshub migrate
```

## Development

```bash
# Install pre-commit (one option)
python -m pip install --user pre-commit

# Install git hooks (requires `pre-commit`)
pre-commit install --install-hooks
pre-commit install --hook-type pre-push --install-hooks

# Run all checks locally
pre-commit run --all-files
```
