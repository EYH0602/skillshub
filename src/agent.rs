use std::path::{Component, Path, PathBuf};
use tabled::Tabled;

use crate::paths::get_home_dir;

/// Home-relative agent paths, also used for project scans: (name, agent_dir, skills_subdir).
pub const KNOWN_AGENTS: &[(&str, &str, &str)] = &[
    (".claude", ".claude", "skills"),
    (".codex", ".codex", "skills"),
    (".opencode", ".opencode", "skills"),
    (".aider", ".aider", "skills"),
    (".cursor", ".cursor", "skills"),
    (".continue", ".continue", "skills"),
    (".trae", ".trae", "skills"),
    (".kimi", ".kimi", "skills"),
    (".openclaw", ".openclaw", "skills"),
    (".zeroclaw", ".zeroclaw", "skills"),
    (".kiro", ".kiro", "steering"),
    (".gemini", ".gemini", "skills"),
    (".copilot", ".copilot", "skills"),
    (".junie", ".junie", "skills"),
    (".augment", ".augment", "skills"),
    (".warp", ".warp", "skills"),
    (".cline", ".cline", "skills"),
    (".antigravity", ".gemini/config", "skills"),
];

/// User paths that differ from the agent's project directory, so not used for project scans.
const USER_AGENTS: &[(&str, &str, &str)] = &[(".pi", ".pi/agent", "skills"), (".omp", ".omp/agent", "skills")];

const CRUSH_NAME: &str = ".crush";

fn is_within_test_home(path: &Path, home: &Path) -> bool {
    if !path.starts_with(home) || path.components().any(|part| part == Component::ParentDir) {
        return false;
    }

    match path.canonicalize() {
        Ok(path) => home.canonicalize().is_ok_and(|home| path.starts_with(home)),
        // A missing override inside the fixture stays selected, just as in production.
        Err(err) => err.kind() == std::io::ErrorKind::NotFound,
    }
}

fn crush_config_dir(home: Option<&Path>) -> Option<PathBuf> {
    #[cfg(windows)]
    let (env_var, relative_default) = ("LOCALAPPDATA", r"AppData\Local\crush");
    #[cfg(not(windows))]
    let (env_var, relative_default) = ("XDG_CONFIG_HOME", ".config/crush");

    if let Some(mut config_dir) = std::env::var_os(env_var)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        config_dir.push("crush");
        // An inherited override must not reach the real home during fixture runs.
        if std::env::var("SKILLSHUB_TEST_HOME").is_err()
            || home.is_some_and(|home| is_within_test_home(&config_dir, home))
        {
            return Some(config_dir);
        }
    }

    home.map(|path| path.join(relative_default))
}

/// Discovered agent info
pub struct AgentInfo {
    pub name: &'static str,
    pub path: PathBuf,
    pub skills_subdir: &'static str,
}

/// Table row for displaying agents
#[derive(Tabled)]
pub struct AgentRow {
    #[tabled(rename = "Agent")]
    pub name: String,
    #[tabled(rename = "Status")]
    pub status: String,
    #[tabled(rename = "Skills")]
    pub skills: String,
    #[tabled(rename = "Path")]
    pub path: String,
}

/// Include absent destinations so refresh can distinguish missing paths from I/O errors.
pub fn agent_candidates() -> Vec<AgentInfo> {
    let mut agents = Vec::new();
    let home = get_home_dir();

    if let Some(home) = &home {
        for (name, agent_dir, skills_subdir) in KNOWN_AGENTS.iter().chain(USER_AGENTS) {
            agents.push(AgentInfo {
                name,
                path: home.join(agent_dir),
                skills_subdir,
            });
        }
    }

    // Crush's user skills directory is platform-specific, not a project scan path.
    if let Some(path) = crush_config_dir(home.as_deref()) {
        agents.push(AgentInfo {
            name: CRUSH_NAME,
            path,
            skills_subdir: "skills",
        });
    }

    agents
}

pub fn discover_agents() -> Vec<AgentInfo> {
    agent_candidates()
        .into_iter()
        .filter(|agent| {
            agent.path.is_dir()
                || (agent.name == ".antigravity"
                    && agent
                        .path
                        .parent()
                        .is_some_and(|root| root.join("antigravity-cli").is_dir()))
        })
        .collect()
}

fn known_names() -> impl Iterator<Item = &'static str> {
    KNOWN_AGENTS
        .iter()
        .chain(USER_AGENTS)
        .map(|(name, _, _)| *name)
        .chain(std::iter::once(CRUSH_NAME))
}

pub fn canonical_agent_name(input: &str) -> Option<&'static str> {
    known_names().find(|name| *name == input || name.strip_prefix('.') == Some(input))
}

pub fn known_agent_names() -> String {
    known_names().collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_known_agents_have_skills_subdir() {
        for (name, agent, subdir) in KNOWN_AGENTS.iter().chain(USER_AGENTS) {
            assert!(!name.is_empty());
            assert!(!agent.is_empty());
            assert!(!subdir.is_empty());
        }
    }

    #[test]
    fn test_known_agent_names() {
        let names = known_agent_names();
        assert!(names.contains(".claude"));
        assert!(names.contains(".codex"));
        assert!(names.contains(".opencode"));
        assert!(names.contains(".trae"));
        assert!(names.contains(".kimi"));
        assert!(names.contains(".openclaw"));
        assert!(names.contains(".zeroclaw"));
        assert!(names.contains(".kiro"));
        assert!(names.contains(".gemini"));
        assert!(names.contains(".copilot"));
        assert!(names.contains(".junie"));
        assert!(names.contains(".augment"));
        assert!(names.contains(".warp"));
        assert!(names.contains(".cline"));
        assert!(names.contains(".antigravity"));
        assert!(names.contains(".pi"));
        assert!(names.contains(".omp"));
        assert!(names.contains(".crush"));
    }

    #[test]
    fn accepts_only_known_agent_names_with_optional_dot() {
        for name in known_names() {
            assert_eq!(canonical_agent_name(name), Some(name));
            assert_eq!(canonical_agent_name(&name[1..]), Some(name));
        }
        for invalid in ["", "..cursor", "unknown", "pi/agent"] {
            assert_eq!(canonical_agent_name(invalid), None);
        }
    }

    #[test]
    fn test_known_agent_names_format() {
        let names = known_agent_names();
        // Should be comma-separated
        assert!(names.contains(", "));
    }

    #[test]
    fn test_discover_agents_returns_vec() {
        let agents = discover_agents();
        for agent in agents {
            assert!(!agent.skills_subdir.is_empty());
            assert!(agent.path.exists());
        }
    }
}
