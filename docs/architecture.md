# Architecture

```
skillshub/
├── src/
│   ├── main.rs                 # CLI entry point
│   ├── cli.rs                  # CLI command definitions (clap)
│   ├── agent.rs                # Agent detection
│   ├── skill.rs                # Skill discovery and parsing
│   ├── paths.rs                # Path utilities
│   ├── util.rs                 # General utilities (copy_dir_contents, etc.)
│   ├── commands/               # Command implementations
│   │   ├── mod.rs
│   │   ├── agents.rs           # Show detected agents
│   │   ├── clean.rs            # Clean cache and links
│   │   ├── doctor.rs           # Diagnostic checks (skillshub doctor)
│   │   ├── external.rs         # External skills management
│   │   ├── link.rs             # Link skills to agents
│   │   └── tui.rs              # Interactive tap/skill manager (skillshub tui)
│   └── registry/               # Tap-based registry system
│       ├── mod.rs
│       ├── models.rs           # Data structures (TapInfo, InstalledSkill, etc.)
│       ├── db.rs               # Database operations (~/.skillshub/db.json)
│       ├── git.rs              # Git CLI operations (clone, pull, ensure_clone)
│       ├── github.rs           # GitHub API (gists, star lists, URL parsing)
│       ├── duplicates.rs       # Same-name skill copies within a tap
│       ├── tap.rs              # Tap management + local skill discovery
│       ├── skill.rs            # Skill install/uninstall/update
│       └── migration.rs        # Old installation migration
├── skills/                     # Bundled skills (default tap)
│   └── <skill-name>/
│       ├── SKILL.md            # Skill metadata and instructions
│       ├── scripts/            # Optional executable scripts
│       └── references/         # Optional documentation
├── Cargo.toml                  # Rust package config
└── README.md                   # User documentation
```

## Data Flow

```
GitHub Tap Repository          Local Clone                 Installed Skills
┌─────────────────────┐       ┌──────────────────┐        ┌─────────────────────┐
│ any/path/           │──git──▶ ~/.skillshub/     │──copy─▶│ ~/.skillshub/       │
│   SKILL.md          │ clone │   taps/           │        │   skills/           │
│   (auto-discovered) │       │     owner/repo/   │        │     owner/repo/skill│
└─────────────────────┘       └──────────────────┘        └─────────────────────┘
                                     │                            │
                                     ▼                            │
                              ┌──────────────┐                    │
                              │ db.json      │◀───────────────────┘
                              │ - taps       │
                              │ - installed  │
                              │ - external   │
                              └──────────────┘
                                     ▲
                                     │ discovers
                              ┌──────┴──────┐
                              │ Agent dirs  │
                              │ (external   │
                              │  skills)    │
                              └─────────────┘

Local directory layout:
~/.skillshub/
├── db.json                     # Database
├── taps/                       # Cloned tap repositories
│   └── owner/
│       └── repo/               # Shallow git clone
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

## Key Concepts

- **Taps**: Git repositories containing skills (like Homebrew taps). Skills are auto-discovered by scanning for `SKILL.md` files.
- **Skills**: Reusable instruction sets for AI coding agents, defined in `SKILL.md` files
- **Database**: `~/.skillshub/db.json` tracks installed skills, their versions, and external skills
- **Installation**: Skills are copied from local tap clones to `~/.skillshub/skills/<owner>/<repo>/<skill>/`
- **Linking**: Per-skill symlinks are created from agent skill directories
- **External Skills**: Skills installed through other means (marketplace, manual) are discovered and synced

## Supported Agents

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

`KNOWN_AGENTS` in `src/agent.rs` lists home-relative paths that also apply to project scans. Crush is separate: its `.crush` ID points only to its [user skills location](https://github.com/charmbracelet/crush/blob/v0.104.0/README.md#agent-skills). On Unix, Skillshub uses `$XDG_CONFIG_HOME/crush` for a nonempty absolute `XDG_CONFIG_HOME`; otherwise it uses `~/.config/crush`. On Windows it uses `%LOCALAPPDATA%\crush`, with `%USERPROFILE%\AppData\Local\crush` as the fallback.

The selected Crush directory must already exist. Discovery creates nothing, and `link` creates the `skills` subdirectory only once the agent is detected. Project `.crush/skills` and `CRUSH_SKILLS_DIR` are outside this integration's scope.

Skillshub links skills into both Crush and Claude when both agents are present. Crush can read both locations and [removes duplicate skill names itself](https://github.com/charmbracelet/crush/blob/v0.104.0/internal/skills/skills.go#L363-L379).

Pi and Oh My Pi are listed in `USER_AGENTS`, separate from `KNOWN_AGENTS`, because their user and project paths differ. See [Pi and Oh My Pi support](pi-omp-support.md).

## Skill Format

Each skill has a `SKILL.md` with YAML frontmatter:

```yaml
---
name: skill-name
description: What this skill does
allowed-tools: Tool1, Tool2 # Optional, comma-separated or array
license: MIT                # Optional, SPDX identifier
metadata:                   # Optional nested block
  author: my-org
  version: "1.0"
---
# Skill instructions in markdown...
```

Required: `name`. Optional: `description`, `allowed-tools`, `license`, `metadata.author`, `metadata.version`.

Optional subdirectories: `scripts/` (executables), `references/` or `resources/` (documentation).

## Tap Format

Any GitHub repository can be a tap. Skills are automatically discovered by scanning for folders containing a `SKILL.md` file anywhere in the repository. No special configuration required.
