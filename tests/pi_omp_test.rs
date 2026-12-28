//! Pi and Oh My Pi discovery and linking, run through the CLI in temporary homes.

mod common;

use common::{db_with_installed_skill, skill_md};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

const AGENTS: [(&str, &str); 2] = [(".pi", ".pi/agent"), (".omp", ".omp/agent")];

fn cli(home: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_skillshub"))
        .env("SKILLSHUB_TEST_HOME", home)
        // Keep the developer's own configuration out of discovery.
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("LOCALAPPDATA")
        .env("PI_CODING_AGENT_DIR", home.join("overridden-agent"))
        .current_dir(home)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn skill(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("SKILL.md"), skill_md(name, "Test skill")).unwrap();
    path
}

#[test]
fn absent_agents_are_not_detected_or_created() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    // The parent directories and an override are not enough.
    for dir in [".pi", ".omp", "overridden-agent"] {
        fs::create_dir(home.join(dir)).unwrap();
    }

    for command in ["agents", "link"] {
        let output = cli(home, &[command]);
        assert!(output.contains("No coding agents found"), "{output}");
        assert!(output.contains(".pi, .omp"), "{output}");
    }
    for (_, dir) in AGENTS {
        assert!(!home.join(dir).exists());
    }
    assert!(!home.join("overridden-agent/skills").exists());
}

#[test]
fn each_agent_is_detected_on_its_own() {
    for (index, (name, dir)) in AGENTS.into_iter().enumerate() {
        let (_, other_dir) = AGENTS[1 - index];
        let temp = TempDir::new().unwrap();
        let home = temp.path();
        fs::create_dir_all(home.join(dir)).unwrap();

        let output = cli(home, &["agents"]);
        assert!(output.contains(&format!("{dir}/skills")), "{output}");
        assert!(!output.contains(other_dir), "{output}");
        assert!(!home.join(dir).join("skills").exists());

        let output = cli(home, &["link"]);
        assert!(output.contains(&format!("{name} (linked 0)")), "{output}");
        assert!(home.join(dir).join("skills").is_dir());
        assert!(!home.join(other_dir).exists());
    }
}

#[cfg(unix)]
#[test]
fn repeated_linking_reaches_both_agents_and_keeps_user_skills() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    let installed = home.join(".skillshub/skills/example/tap");
    let managed = skill(&installed, "managed");
    skill(&installed, "own-dir");
    skill(&installed, "own-link");
    // Tracked as installed, so the user's copy is not picked up as an external skill.
    let db = db_with_installed_skill("example/tap", "own-dir");
    fs::write(home.join(".skillshub/db.json"), db).unwrap();
    let checkout = skill(&home.join("checkout"), "own-link");
    // Pi has user skills already; Oh My Pi has no skills directory yet.
    let pi = home.join(".pi/agent/skills");
    let omp = home.join(".omp/agent/skills");
    fs::create_dir_all(home.join(".omp/agent")).unwrap();
    let own_dir = pi.join("own-dir");
    fs::create_dir_all(&own_dir).unwrap();
    fs::write(own_dir.join("SKILL.md"), "user content").unwrap();
    std::os::unix::fs::symlink(&checkout, pi.join("own-link")).unwrap();

    for _ in 0..2 {
        let output = cli(home, &["link"]);
        assert!(output.contains(".pi (linked 1, skipped 2)"), "{output}");
        assert!(output.contains(".omp (linked 3)"), "{output}");
        for root in [&pi, &omp] {
            assert_eq!(fs::read_link(root.join("managed")).unwrap(), managed);
            assert_eq!(fs::read_dir(root).unwrap().count(), 3);
        }
        assert!(!own_dir.is_symlink());
        assert_eq!(fs::read_to_string(own_dir.join("SKILL.md")).unwrap(), "user content");
        assert_eq!(fs::read_link(pi.join("own-link")).unwrap(), checkout);
    }

    let output = cli(home, &["agents"]);
    for (_, dir) in AGENTS {
        assert!(output.contains(&format!("{dir}/skills")), "{output}");
    }
}

#[cfg(unix)]
#[test]
fn external_skills_are_shared_without_duplicating_the_shared_store() {
    let temp = TempDir::new().unwrap();
    let home = temp.path();
    skill(&home.join(".agents/skills"), "shared");
    let local = skill(&home.join(".pi/agent/skills"), "pi-local");
    fs::create_dir_all(home.join(".omp/agent")).unwrap();

    cli(home, &["link"]);

    assert_eq!(
        fs::read_link(home.join(".omp/agent/skills/pi-local")).unwrap(),
        local.canonicalize().unwrap()
    );
    for (_, dir) in AGENTS {
        assert!(fs::symlink_metadata(home.join(dir).join("skills/shared")).is_err());
    }
}

#[test]
fn project_scan_uses_project_paths_only() {
    let temp = TempDir::new().unwrap();
    let project = temp.path().join("project");
    for (name, dir) in AGENTS {
        skill(&project.join(name).join("skills"), "project-skill");
        skill(&project.join(dir).join("skills"), "user-path-skill");
    }

    let output = cli(temp.path(), &["external", "scan", "--project", "project"]);
    for (name, _) in AGENTS {
        let expected = Path::new(name).join("skills").join("project-skill");
        assert!(output.contains(&expected.display().to_string()), "{output}");
    }
    assert!(!output.contains("user-path-skill"), "{output}");
}
