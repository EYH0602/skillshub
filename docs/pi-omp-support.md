# Pi and Oh My Pi support

**Date**: 2026-12-27
**Status**: Implemented in 1.8.0

Skillshub detects [Pi](https://github.com/earendil-works/pi) and [Oh My Pi](https://github.com/can1357/oh-my-pi) and links skills into both.

| Agent    | ID     | Required directory | User skills           | Project skills |
| -------- | ------ | ------------------ | --------------------- | -------------- |
| Pi       | `.pi`  | `~/.pi/agent`      | `~/.pi/agent/skills`  | `.pi/skills`   |
| Oh My Pi | `.omp` | `~/.omp/agent`     | `~/.omp/agent/skills` | `.omp/skills`  |

## Behavior

- An agent is detected only if its `agent` directory exists. `~/.pi` or `~/.omp` alone is not enough.
- Discovery creates nothing. `skillshub link` creates a missing `skills` directory in a detected agent.
- Linking follows the same rules as for other agents. Repeated runs refresh managed links and leave the user's own directories and links alone.
- `agents`, global external scans, `uninstall` and `clean` use the same discovered paths.
- `external scan --project` reads the project paths. It never reads `.pi/agent/skills` or `.omp/agent/skills` in a project.

Skillshub uses only the default user paths. Both agents can move their directory with `PI_CODING_AGENT_DIR`; Skillshub ignores this variable. Because both agents read it, its value does not say which agent the directory belongs to.

## Shared store

Both agents load `~/.agents/skills` by default, so `link` does not add links for skills from that store. Skillshub does not read agent settings: if you turn off that source in Oh My Pi, its shared skills are not linked separately.

## Implementation

`USER_AGENTS` in `src/agent.rs` holds the two user paths. `KNOWN_AGENTS` also drives project scans, so adding them there would make those scans read the wrong directories. `external_scan_project` lists the project paths explicitly.

## Path verification

The paths were checked on 2026-12-27 with Pi 1.12.0 and Oh My Pi 19.8.15, using a temporary home and project. Each agent's own resource loader found a symlinked user skill, a project skill and a skill in `~/.agents/skills`.

`tests/pi_omp_test.rs` covers detection, linking, external skills and project scans in temporary homes.
