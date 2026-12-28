use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

#[cfg(unix)]
use std::os::unix::fs::symlink;

fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_skillshub"))
        .current_dir(home)
        .env("SKILLSHUB_TEST_HOME", home)
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("LOCALAPPDATA")
        .args(args)
        .output()
        .unwrap()
}

fn cli(home: &Path, args: &[&str]) -> String {
    let out = run(home, args);
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn db(home: &Path) -> Value {
    serde_json::from_slice(&fs::read(home.join(".skillshub/db.json")).unwrap()).unwrap()
}

fn seed(home: &Path, linked: &[&str]) {
    fs::create_dir_all(home.join(".skillshub")).unwrap();
    fs::write(
        home.join(".skillshub/db.json"),
        json!({"linked_agents": linked}).to_string(),
    )
    .unwrap();
}

#[test]
fn ignored_preferences_outlive_directories_and_old_databases() {
    let tmp = TempDir::new().unwrap();
    let h = tmp.path();
    seed(h, &[".cursor", ".pi"]);
    fs::create_dir(h.join(".cursor")).unwrap();
    for name in [".cursor", "cursor"] {
        cli(h, &["agents", "ignore", name]);
    }
    assert_eq!(db(h)["ignored_agents"], json!([".cursor"]));
    assert!(!cli(h, &["agents"]).contains(".cursor"));
    assert!(cli(h, &["agents", "--all"]).contains("ignored, ✓ linked"));
    fs::remove_dir(h.join(".cursor")).unwrap();
    cli(h, &["agents", "refresh"]);
    assert_eq!(db(h)["linked_agents"], json!([]));
    assert!(cli(h, &["agents", "--all"]).contains("ignored, missing"));
    assert!(!run(h, &["agents", "ignore", "not-an-agent"]).status.success());
    for name in ["cursor", ".cursor"] {
        cli(h, &["agents", "unignore", name]);
    }
    assert_eq!(db(h)["ignored_agents"], json!([]));
    assert!(!h.join(".cursor").exists());
}

#[test]
fn zero_managed_skills_and_shared_parents_do_not_imply_links() {
    let tmp = TempDir::new().unwrap();
    let h = tmp.path();
    seed(h, &[".gemini", ".antigravity"]);
    fs::create_dir_all(h.join(".gemini/antigravity-cli")).unwrap();
    cli(h, &["agents", "ignore", "gemini"]);
    cli(h, &["agents", "refresh"]);
    assert_eq!(db(h)["linked_agents"], json!([]));
    assert!(!h.join(".gemini/config").exists());
    cli(h, &["link"]);
    assert!(h.join(".gemini/config/skills").is_dir());
    assert!(!h.join(".gemini/skills").exists());
    assert_eq!(db(h)["linked_agents"], json!([]));
}

#[test]
fn invalid_database_is_never_replaced() {
    let tmp = TempDir::new().unwrap();
    let h = tmp.path();
    fs::create_dir(h.join(".skillshub")).unwrap();
    let path = h.join(".skillshub/db.json");
    fs::write(&path, "invalid").unwrap();
    for args in [&["agents", "refresh"][..], &["agents", "ignore", "pi"]] {
        assert!(!run(h, args).status.success());
        assert_eq!(fs::read_to_string(&path).unwrap(), "invalid");
    }
}

#[cfg(unix)]
fn skill(path: &Path) {
    fs::create_dir_all(path).unwrap();
    fs::write(path.join("SKILL.md"), "---\nname: example\ndescription: test\n---\n").unwrap();
}

#[cfg(unix)]
#[test]
fn refresh_checks_targets_in_both_directions_without_moving_legacy_files() {
    let tmp = TempDir::new().unwrap();
    let h = tmp.path();
    seed(h, &[".cursor", ".gemini", ".codex"]);
    let store = h.join(".skillshub/skills");
    skill(&store.join("legacy"));
    skill(&h.join(".cursor/skills/legacy"));
    skill(&h.join(".agents/skills/shared"));
    for dir in [".claude", ".codex", ".gemini/config/skills"] {
        fs::create_dir_all(h.join(dir)).unwrap();
    }
    symlink(&store, h.join(".claude/skills")).unwrap();
    symlink(h.join(".agents/skills"), h.join(".codex/skills")).unwrap();
    symlink(h.join(".agents/skills/shared"), h.join(".cursor/skills/shared")).unwrap();
    symlink(store.join("gone"), h.join(".cursor/skills/gone")).unwrap();
    let relative = "../../../.skillshub/skills/legacy";
    let link = h.join(".gemini/config/skills/legacy");
    symlink(relative, &link).unwrap();
    cli(h, &["agents", "ignore", "antigravity"]);
    for _ in 0..2 {
        cli(h, &["agents", "refresh"]);
        let mut linked = db(h)["linked_agents"].as_array().unwrap().clone();
        linked.sort_by_key(Value::to_string);
        assert_eq!(linked, vec![json!(".antigravity"), json!(".claude")]);
        assert!(store.join("legacy/SKILL.md").is_file());
        assert_eq!(fs::read_link(&link).unwrap(), Path::new(relative));
        assert!(h.join(".cursor/skills/gone").is_symlink());
        assert!(h.join(".claude/skills").is_symlink());
    }
    fs::remove_file(store.join("legacy/SKILL.md")).unwrap();
    cli(h, &["agents", "refresh"]);
    assert_eq!(db(h)["linked_agents"], json!([]));
}

#[cfg(unix)]
#[test]
fn refresh_reports_inspection_errors_without_clearing_status() {
    let tmp = TempDir::new().unwrap();
    let h = tmp.path();
    seed(h, &[".cursor", ".pi"]);
    symlink(".cursor", h.join(".cursor")).unwrap();
    let out = run(h, &["agents", "refresh"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("keeping previous status"));
    assert_eq!(db(h)["linked_agents"], json!([".cursor"]));
}

#[cfg(unix)]
#[test]
fn ignored_sources_are_not_synced_or_rediscovered_but_shared_skills_are() {
    let tmp = TempDir::new().unwrap();
    let h = tmp.path();
    skill(&h.join(".cursor/skills/cached"));
    cli(h, &["external", "scan"]);
    cli(h, &["agents", "ignore", "cursor"]);
    skill(&h.join(".cursor/skills/new"));
    skill(&h.join(".agents/skills/shared"));
    fs::create_dir(h.join(".claude")).unwrap();
    cli(h, &["link"]);
    let target = h.join(".claude/skills");
    assert!(target.join("shared").is_symlink());
    assert!(!target.join("cached").is_symlink());
    assert!(!target.join("new").is_symlink());
    assert!(db(h)["external"]["cached"].is_object());
    assert!(db(h)["external"]["new"].is_null());
    assert_eq!(db(h)["linked_agents"], json!([]));
    cli(h, &["agents", "unignore", "cursor"]);
    cli(h, &["link"]);
    assert!(target.join("cached").is_symlink());
    assert!(target.join("new").is_symlink());
}
