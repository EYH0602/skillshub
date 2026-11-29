mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::skill_md;
use serde_json::{json, Value};
use tempfile::TempDir;

const TAP: &str = "fixture/skills";
const DEFAULT_TAP: &str = "EYH0602/skillshub";

struct Fixture {
    root: TempDir,
    home: PathBuf,
    origin: PathBuf,
}

impl Fixture {
    fn new(tap: &str) -> Self {
        let root = TempDir::new().unwrap();
        let home = root.path().join("home");
        let origin = root.path().join("origin");
        fs::create_dir_all(home.join(".skillshub")).unwrap();
        fs::create_dir(&origin).unwrap();
        let fixture = Self { root, home, origin };
        fixture.git(&["init", "--quiet"]);
        fixture.write_db(&json!({
            "taps": {
                (tap): {"url": fixture.origin, "skills_path": "skills", "is_default": tap == DEFAULT_TAP}
            }
        }));
        fixture
    }

    fn git(&self, args: &[&str]) -> String {
        let mut cmd = Command::new("git");
        cmd.current_dir(&self.origin)
            .args(["-c", "user.name=Fixture", "-c", "user.email=fixture@example.com"])
            .args(args);
        successful_stdout(isolate(&mut cmd, &self.home).output().unwrap())
    }

    fn cli(&self, args: &[&str]) -> String {
        successful_stdout(cli(&self.home, self.root.path(), args))
    }

    fn add_skill(&self, skill: &str) -> String {
        let dir = self.origin.join("skills").join(skill);
        fs::create_dir_all(&dir).unwrap();
        let content = skill_md(skill, "Upstream copy");
        fs::write(dir.join("SKILL.md"), &content).unwrap();
        content
    }

    fn commit(&self) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "--quiet", "-m", "Update fixture skills"]);
        self.git(&["rev-parse", "--short=7", "HEAD"]).trim().to_string()
    }

    fn install_dir(&self, full_name: &str) -> PathBuf {
        self.home.join(".skillshub/skills").join(full_name)
    }

    fn seed_installed(&self, db: &mut Value, tap: &str, skill: &str) -> String {
        let full_name = format!("{tap}/{skill}");
        let dir = self.install_dir(&full_name);
        fs::create_dir_all(&dir).unwrap();
        let content = skill_md(skill, "Existing installed copy");
        fs::write(dir.join("SKILL.md"), &content).unwrap();
        db["installed"][&full_name] = json!({
            "tap": tap, "skill": skill, "commit": null, "installed_at": "2026-01-01T00:00:00Z",
            "source_url": null, "source_path": null
        });
        content
    }

    fn read_db(&self) -> Value {
        serde_json::from_slice(&fs::read(self.home.join(".skillshub/db.json")).unwrap()).unwrap()
    }

    fn write_db(&self, db: &Value) {
        fs::write(self.home.join(".skillshub/db.json"), db.to_string()).unwrap();
    }
}

fn isolate<'a>(cmd: &'a mut Command, home: &Path) -> &'a mut Command {
    cmd.env("HOME", home)
        .env("SKILLSHUB_TEST_HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("GIT_CONFIG_GLOBAL", home.join(".gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
}

fn cli(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    isolate(&mut Command::new(env!("CARGO_BIN_EXE_skillshub")), home)
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap()
}

fn successful_stdout(output: Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn tap_install_new_installs_only_new_missing_skills_and_persists_prunes() {
    let fixture = Fixture::new(TAP);
    for skill in ["old-skipped", "keep-installed", "removed"] {
        fixture.add_skill(skill);
    }
    fixture.commit();
    fixture.cli(&["tap", "update", TAP]);

    let mut before = fixture.read_db();
    let kept = fixture.seed_installed(&mut before, TAP, "keep-installed");
    let already = fixture.seed_installed(&mut before, TAP, "already-present");
    fixture.seed_installed(&mut before, TAP, "removed");
    fixture.seed_installed(&mut before, "other/tap", "untouched");
    fixture.seed_installed(&mut before, TAP, "already-orphaned");
    fixture.write_db(&before);
    fs::create_dir(fixture.home.join(".claude")).unwrap();

    fs::remove_dir_all(fixture.origin.join("skills/removed")).unwrap();
    let expected = fixture.add_skill("new-skill");
    fixture.add_skill("already-present");
    let commit = fixture.commit();
    let output = fixture.cli(&["tap", "update", TAP, "--install-new", "--prune"]);
    assert_eq!(output.matches("Linking skills to").count(), 1, "{output}");
    assert!(output.contains("pruned installed skill(s)"), "{output}");

    let after = fixture.read_db();
    let installed = after["installed"].as_object().unwrap();
    assert_eq!(installed.len(), 4);
    for (name, content) in [
        ("fixture/skills/keep-installed", kept),
        ("fixture/skills/already-present", already),
    ] {
        assert_eq!(after["installed"][name], before["installed"][name]);
        assert_eq!(
            fs::read_to_string(fixture.install_dir(name).join("SKILL.md")).unwrap(),
            content
        );
    }
    assert_eq!(
        after["installed"]["other/tap/untouched"],
        before["installed"]["other/tap/untouched"]
    );
    let new_install = &after["installed"]["fixture/skills/new-skill"];
    assert_eq!(new_install["commit"], commit);
    assert_eq!(new_install["source_path"], "skills/new-skill");
    let new_dir = fixture.install_dir("fixture/skills/new-skill");
    assert_eq!(fs::read_to_string(new_dir.join("SKILL.md")).unwrap(), expected);
    #[cfg(unix)]
    assert_eq!(
        fs::read_link(fixture.home.join(".claude/skills/new-skill")).unwrap(),
        new_dir
    );
    for name in [
        "fixture/skills/old-skipped",
        "fixture/skills/removed",
        "fixture/skills/already-orphaned",
    ] {
        assert!(!installed.contains_key(name));
        assert!(!fixture.install_dir(name).exists());
    }
    let registry = &after["taps"][TAP]["cached_registry"]["skills"];
    assert!(registry["new-skill"].is_object());
    assert!(registry["old-skipped"].is_object());
    assert!(registry["removed"].is_null());
}

#[test]
fn tap_install_new_needs_a_baseline_and_plain_refresh_consumes_the_diff() {
    let fixture = Fixture::new(DEFAULT_TAP);
    fixture.add_skill("first-skill");
    fixture.commit();
    let output = fixture.cli(&["tap", "update", DEFAULT_TAP, "--install-new"]);
    assert!(output.contains("No cached baseline"), "{output}");
    let mut db = fixture.read_db();
    assert!(db["taps"][DEFAULT_TAP]["cached_registry"]["skills"]["first-skill"].is_object());
    assert_eq!(db["installed"], json!({}));
    db["taps"][TAP] = json!({"url": fixture.origin, "skills_path": "skills"});
    fixture.write_db(&db);

    fixture.add_skill("plain-refresh");
    fixture.commit();
    let output = fixture.cli(&["tap", "update"]);
    assert!(output.contains(&format!("{DEFAULT_TAP}/plain-refresh")), "{output}");
    fixture.cli(&["tap", "update", DEFAULT_TAP, "--install-new"]);
    let db = fixture.read_db();
    assert!(db["taps"][DEFAULT_TAP]["cached_registry"]["skills"]["plain-refresh"].is_object());
    assert!(db["taps"][TAP]["cached_registry"]["skills"]["plain-refresh"].is_object());
    assert_eq!(db["installed"], json!({}));
    assert!(!fixture.install_dir(DEFAULT_TAP).exists());
}

#[test]
fn tap_install_new_failed_refresh_cannot_install_or_prune() {
    let fixture = Fixture::new(TAP);
    fixture.add_skill("candidate");
    fixture.commit();
    fixture.cli(&["tap", "update", TAP]);

    // Neither the stale clone nor the stale cache is authoritative after a failed refresh.
    let mut before = fixture.read_db();
    before["taps"][TAP]["cached_registry"]["skills"] = json!({});
    let orphan = fixture.seed_installed(&mut before, TAP, "orphan");
    fixture.write_db(&before);
    let unavailable = fixture.origin.with_extension("unavailable");
    fs::rename(&fixture.origin, &unavailable).unwrap();
    let output = fixture.cli(&["tap", "update", TAP, "--install-new", "--prune"]);
    assert!(output.contains("Failed to pull updates"), "{output}");
    assert_eq!(fixture.read_db(), before);

    fs::rename(unavailable, &fixture.origin).unwrap();
    fs::remove_dir_all(fixture.origin.join("skills")).unwrap();
    fixture.commit();
    let output = fixture.cli(&["tap", "update", TAP, "--install-new", "--prune"]);
    assert!(output.contains("Failed to scan clone"), "{output}");
    assert_eq!(fixture.read_db(), before);
    assert!(!fixture.install_dir("fixture/skills/candidate").exists());
    assert_eq!(
        fs::read_to_string(fixture.install_dir("fixture/skills/orphan").join("SKILL.md")).unwrap(),
        orphan
    );
}

#[test]
fn tap_install_new_preserves_unmanaged_destinations() {
    let fixture = Fixture::new(TAP);
    fixture.add_skill("first-skill");
    fixture.commit();
    fixture.cli(&["tap", "update", TAP]);

    let full_name = "fixture/skills/manual-skill";
    let dest = fixture.install_dir(full_name);
    let manual_copy = skill_md("manual-skill", "Locally managed copy");
    fs::create_dir_all(&dest).unwrap();
    fs::write(dest.join("SKILL.md"), &manual_copy).unwrap();
    fixture.add_skill("manual-skill");

    #[cfg(unix)]
    let (dangling_link, missing_target) = {
        let link = fixture.install_dir("fixture/skills/symlink-skill");
        let target = fixture.root.path().join("missing-target");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        fixture.add_skill("symlink-skill");
        (link, target)
    };

    fixture.commit();
    let output = fixture.cli(&["tap", "update", TAP, "--install-new"]);
    assert!(
        output.contains(&format!("Install directory already exists: {}.", dest.display())),
        "{output}"
    );
    assert!(
        output.contains(&format!("Retry with 'skillshub install {full_name}'")),
        "{output}"
    );
    assert_eq!(fs::read_to_string(dest.join("SKILL.md")).unwrap(), manual_copy);
    let db = fixture.read_db();
    assert_eq!(db["installed"], json!({}));
    assert!(db["taps"][TAP]["cached_registry"]["skills"]["manual-skill"].is_object());

    #[cfg(unix)]
    {
        assert!(
            output.contains(&format!(
                "Install directory already exists: {}.",
                dangling_link.display()
            )),
            "{output}"
        );
        assert_eq!(fs::read_link(dangling_link).unwrap(), missing_target);
        assert!(!missing_target.exists());
    }
}

#[test]
fn tap_install_new_allows_explicit_retry_for_upstream_only_default_skill() {
    let fixture = Fixture::new(DEFAULT_TAP);
    fixture.add_skill("first-skill");
    fixture.commit();
    fixture.cli(&["tap", "update", DEFAULT_TAP]);

    let skill = "only-in-upstream-issue-69";
    let content = fixture.add_skill(skill);
    let commit = fixture.commit();
    let full_name = format!("{DEFAULT_TAP}/{skill}");
    let dest = fixture.install_dir(&full_name);
    fs::create_dir_all(dest.parent().unwrap()).unwrap();
    fs::write(&dest, "obstruct the install directory").unwrap();
    let output = fixture.cli(&["tap", "update", DEFAULT_TAP, "--install-new"]);
    assert!(
        output.contains(&format!("Retry with 'skillshub install {full_name}'")),
        "{output}"
    );
    let db = fixture.read_db();
    assert!(db["taps"][DEFAULT_TAP]["cached_registry"]["skills"][skill].is_object());
    assert!(db["installed"][&full_name].is_null());
    fs::remove_file(&dest).unwrap();

    fixture.cli(&["tap", "update", DEFAULT_TAP, "--install-new"]);
    assert!(!dest.exists());
    fixture.cli(&["install", &full_name]);
    assert_eq!(fs::read_to_string(dest.join("SKILL.md")).unwrap(), content);
    assert_eq!(fixture.read_db()["installed"][&full_name]["commit"], commit);
}

#[test]
fn tap_install_new_preserves_gist_skips() {
    let fixture = Fixture::new(TAP);
    let mut before = fixture.read_db();
    let gist = "fixture/gist";
    before["taps"][gist] = json!({"url": "https://gist.github.com/fixture", "skills_path": ""});
    let content = fixture.seed_installed(&mut before, gist, "gist-skill");
    fixture.write_db(&before);

    let output = fixture.cli(&["tap", "update", gist, "--install-new", "--prune"]);
    assert!(output.contains("fixture/gist (1 skills, gist)"), "{output}");
    assert!(!output.contains("No cached baseline"), "{output}");
    let after = fixture.read_db();
    let full_name = "fixture/gist/gist-skill";
    assert_eq!(after["installed"][full_name], before["installed"][full_name]);
    assert_eq!(
        fs::read_to_string(fixture.install_dir(full_name).join("SKILL.md")).unwrap(),
        content
    );
}

#[test]
fn tap_install_new_requires_a_tap_name() {
    let temp = TempDir::new().unwrap();
    let output = cli(temp.path(), temp.path(), &["tap", "update", "--install-new"]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("required arguments were not provided:"), "{stderr}");
    assert!(stderr.contains("<NAME>"), "{stderr}");
    assert!(!temp.path().join(".skillshub").exists());
}
