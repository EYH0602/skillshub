# Pi and Oh My Pi support (1.7.3)

## Background

`skillshub link` only targets discovered agents. Neither Pi nor Oh My Pi is registered, so neither receives managed skills directly.

## Proposal

Discover `.pi` via `~/.pi/agent` and `.omp` via `~/.omp/agent`. Link into each agent's `skills/` subdirectory using the existing link logic. Require the agent directory, not an existing skills directory. Keep project scans separate from these user paths and verify project conventions before registering project paths.

## Steps

1. Verify default paths and register both agents in `src/agent.rs`. Check `agents`, external discovery and link consumers.
2. Add isolated tests for absent agents, individual and simultaneous discovery, missing skills directories, and repeated linking without overwriting user skills.
3. Update README.md, CLAUDE.md and relevant docs. Bump Cargo.toml and Cargo.lock from 1.7.2 to 1.7.3.
4. Run formatting checks and `cargo test`, then move the completed design to `docs/` and remove this plan.
