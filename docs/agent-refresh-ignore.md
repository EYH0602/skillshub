# Agent status and preferences

`skillshub agents` answers two questions. A row means the agent's [configuration directory](architecture.md#supported-agents) exists. `linked` records whether Skillshub found a live managed skill link at the last check. Neither confirms that an app is installed. Uninstalling an app can leave both its directory and working links behind.

## Refresh after changing files

Run `skillshub agents refresh` to check every known destination, including ignored ones. It reports added and cleared statuses and updates `linked_agents` in `~/.skillshub/db.json`. Missing destinations lose their status even when all agents are gone. A filesystem error other than a missing path produces a warning and preserves that agent's previous status. An unreadable database causes the command to fail.

A per-skill symlink must resolve to a directory containing `SKILL.md` below the canonical Skillshub skills root. Relative links work. A legacy link to the whole root counts only if the store contains a skill. Empty stores, broken links, same-name local copies, external links and access to `~/.agents/skills` alone do not count. `link` uses the same check on its destinations, even when it creates zero new links.

Refresh inspects the configured skills paths independently. For example, Gemini and Antigravity can share `~/.gemini`, but `~/.gemini/skills` and `~/.gemini/config/skills` have independent status. No agent command runs legacy skill migration or removes files.

## Opt out without removing files

`skillshub agents ignore cursor` adds `.cursor` to `ignored_agents` in the database. `skillshub agents unignore .cursor` removes it. Both accept known names with or without a leading dot, work when the agent is missing, and can be repeated. Older databases default to an empty set.

`skillshub agents --all` shows detected agents plus ignored names whose directories are missing. The ordinary list omits ignored agents. During `link`, including automatic linking after installs, ignored agents neither receive links nor supply external skills, even from cached records. The global shared store remains independent. Existing links keep working. Unignoring does not create links; run `skillshub link` to sync again.

Preferences do not change project scans, explicit external scans, uninstall or cleanup. They are not a way to protect files from `clean links` or `clean all`.
