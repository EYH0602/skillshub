# AGENTS.md - Project Context for Coding Agents

## Project Purpose

Skillshub is a package manager for AI coding agent skills - like Homebrew for skills.
It provides a CLI to install, manage, and link reusable skills to various coding agents.

For architecture, CLI reference, supported agents, and skill/tap formats, see `docs/`.

`agents refresh` reconciles live managed links without migrating skills or changing agent files. Keep directory detection separate from the saved `ignored_agents` preference: `agents --all` and refresh include ignored agents, while `link` skips them as sources and destinations. Explicit cleanup still sees all detected agents. See [Agent status and preferences](docs/agent-refresh-ignore.md).

Global external discovery reads `~/.agents/skills` and agent directories. `external scan --project <DIR>` only reports project skills; it must not open or migrate the global database. See [External skill discovery](docs/external-skill-discovery.md).

Crush (`.crush`) uses a platform-specific user directory. Discover it separately from the home-relative agent paths used by project scans. Do not use Claude, project `.crush` directories, or `CRUSH_SKILLS_DIR` as substitutes. See [Supported agents](docs/architecture.md#supported-agents).

Pi (`.pi`) and Oh My Pi (`.omp`) use `~/.pi/agent` and `~/.omp/agent`. Keep these in `USER_AGENTS`, not `KNOWN_AGENTS`: their project skills are in `.pi/skills` and `.omp/skills`. See [Pi and Oh My Pi support](docs/pi-omp-support.md).

`install` also installs what `metadata.skillshub-requires` in SKILL.md names (`--no-deps` skips this) and asks before adding a tap. `add`, `update` and `--install-new` only report missing dependencies; removals only warn; `doctor` reports problems. The code is in `src/registry/deps/`. See [Skill dependencies](docs/skill-dependencies.md).

`tap add --local <DIR> --name <owner/repo>` saves an absolute source path and uses a separate managed clone. Local taps read commits from the selected branch, never uncommitted worktree edits. See [Git-based taps](docs/git-based-taps.md#local-git-sources).

`project sync` installs pins from the Git repository root's `skillshub.yaml` into `.agents/skills`. `project list` reports only installed skills this project manages. Both bypass global migration and never link to agents. See [Project skills](docs/project-skills.md).

The release workflow updates the formula in `EYH0602/homebrew-tap` with `scripts/homebrew_formula.py` (Python standard library only). If you change release targets or archive names, update the script and its tests too. See [Homebrew release](docs/homebrew-release.md).

## Development

- Rust 2021 edition, MSRV 1.85 (bound by transitive deps, e.g. `clap_complete` and `unicode-segmentation` via `inquire`/`crossterm`)
- `git` is a required runtime dependency (used for tap cloning and updates)
- `clap_complete` is used to generate shell completion scripts (bash, zsh, fish)
- `inquire` powers the interactive `skillshub tui` (tap-centric: tap list → tap view → skill uninstall/update; tap deletion supported); the top-level tap list uses `crossterm` directly so `d`/`Delete`/`Backspace` deletes the focused tap
- Always update `README.md` and `CLAUDE.md` when you introduce new features or libraries.
- Always write unit tests for new features.
- Always test your code after implementation.
- Use `pre-commit install --install-hooks` to enable local git hooks.

### Building

```bash
cargo build              # Debug build
cargo build --release    # Release build
cargo run -- list        # Run directly
```

### Testing locally

```bash
cargo run -- tap list
cargo run -- tap add owner/repo --branch dev
cargo run -- tap add --local /path/to/skills-repo --name local/my-skills --branch dev --install
cargo run -- list
cargo run -- install EYH0602/skillshub/using-skillshub
cargo run -- install --no-deps EYH0602/skillshub/using-skillshub
cargo run -- update --prune
cargo run -- tap update --prune
cargo run -- tap update owner/repo --install-new
cargo run -- prune
cargo run -- prune owner/repo --dry-run
cargo run -- link
cargo run -- agents
cargo run -- external list
cargo run -- external scan
cargo run -- external scan --project .
cargo run -- project list
cargo run -- doctor
cargo run -- tui
cargo run -- completions bash
python3 -m unittest discover -s scripts   # Homebrew formula generator
```

`tap update <tap> --install-new` compares the refreshed registry with the previous cache. With no cache it installs nothing. The refresh advances the cache even if an install fails; retry with `skillshub install <tap>/<skill>`. Use `tap install-all <tap>` for all missing skills.

### Planning

Use `plans/` for planning out your work.

- When adding a new feature, ALWAYS first create a plan in `plans/` and ask for review from the human developer before implementation.
- Include the problem background, proposed solution, and implementation steps in your plan.
- Commit the plan to the repo and ask for review before implementation.
- After the plan is fully implemented, rewrite it as a design doc in `docs/`, and remove it from `plans/`.

### Scratch Space

Do not create ad-hoc files at repo root.
- Use `.agents/sandbox/` for throwaway exploration that will not be committed.
- Use `.agents/accomplished/` for recording completed tasks and summaries.
