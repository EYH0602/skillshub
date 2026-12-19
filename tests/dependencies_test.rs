//! Installing skills with dependencies, from local Git taps (no network).

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

struct Fixture {
    temp: TempDir,
    home: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = TempDir::new().unwrap();
        let home = temp.path().join("home");
        // An agent directory, so that installs are linked somewhere.
        fs::create_dir_all(home.join(".claude")).unwrap();
        Self { temp, home }
    }

    fn command(&self, executable: &str, cwd: &Path) -> Command {
        let mut command = Command::new(executable);
        command
            .current_dir(cwd)
            .env("SKILLSHUB_TEST_HOME", &self.home)
            .env("HOME", &self.home)
            .env("GIT_CONFIG_GLOBAL", self.home.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("NO_COLOR", "1");
        command
    }

    fn cli(&self, args: &[&str]) -> Output {
        self.command(env!("CARGO_BIN_EXE_skillshub"), self.temp.path())
            .args(args)
            .output()
            .unwrap()
    }

    /// Add a local tap holding `(skill, requires)` pairs.
    fn tap(&self, name: &str, skills: &[(&str, &str)]) {
        let source = self.temp.path().join("sources").join(name);
        for (skill, requires) in skills {
            let dir = source.join("skills").join(skill);
            fs::create_dir_all(&dir).unwrap();
            let metadata = if requires.is_empty() {
                String::new()
            } else {
                format!("metadata:\n  skillshub-requires: |-\n    {requires}\n")
            };
            let content = format!("---\nname: {skill}\ndescription: d\n{metadata}---\n");
            fs::write(dir.join("SKILL.md"), content).unwrap();
        }
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["add", "."],
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-qm",
                "init",
            ],
        ] {
            success(self.command("git", &source).args(args).output().unwrap());
        }
        success(self.cli(&["tap", "add", "--local", source.to_str().unwrap(), "--name", name]));
    }

    fn db(&self) -> Value {
        serde_json::from_slice(&fs::read(self.home.join(".skillshub/db.json")).unwrap()).unwrap()
    }

    fn linked(&self, skill: &str) -> bool {
        let link = self.home.join(".claude/skills").join(skill);
        link.is_symlink() && link.join("SKILL.md").is_file()
    }
}

fn success(output: Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn install_pulls_in_the_closure_and_links_it() {
    let f = Fixture::new();
    f.tap("local/lib", &[("base", ""), ("mid", "- local/lib/base"), ("spare", "")]);
    f.tap("local/app", &[("app", "- local/lib/mid")]);

    let stdout = success(f.cli(&["install", "local/app/app"]));
    assert!(
        stdout.contains("local/lib/base (required by local/lib/mid)"),
        "{stdout}"
    );

    let installed = f.db()["installed"].clone();
    assert_eq!(installed.as_object().unwrap().len(), 3);
    assert_eq!(installed["local/lib/base"]["installed_as_dependency"], true);
    assert!(installed["local/app/app"].get("installed_as_dependency").is_none());
    assert!(["app", "mid", "base"].iter().all(|skill| f.linked(skill)));
    assert!(!f.linked("spare"));
}

#[test]
fn a_missing_tap_without_a_terminal_installs_nothing() {
    let f = Fixture::new();
    f.tap("local/app", &[("app", "- local/lib/base")]);

    let output = f.cli(&["install", "local/app/app"]);
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("skillshub tap add local/lib\n"), "{stderr}");
    assert!(stderr.contains("skillshub install local/app/app"), "{stderr}");
    assert!(f.db()["installed"].as_object().unwrap().is_empty());
    assert!(f.db()["taps"].get("local/lib").is_none());
    assert!(!f.linked("app"));

    success(f.cli(&["install", "--no-deps", "local/app/app"]));
    assert!(f.linked("app"));
}

#[test]
fn install_all_continues_past_a_broken_declaration() {
    let f = Fixture::new();
    f.tap(
        "local/app",
        &[("app", "- local/app/zed"), ("broken", "not-a-list"), ("zed", "")],
    );

    let stdout = success(f.cli(&["install-all"]));
    assert!(stdout.contains("✗ local/app/broken"), "{stdout}");

    let installed = f.db()["installed"].clone();
    assert!(installed.get("local/app/broken").is_none());
    assert!(installed["local/app/zed"].get("installed_as_dependency").is_none());
    assert!(f.linked("app") && f.linked("zed"));
}

#[test]
fn install_all_on_a_gist_tap_only_reports_the_skip() {
    let f = Fixture::new();
    let state = f.home.join(".skillshub");
    let note = state.join("skills/me/gists/note");
    fs::create_dir_all(&note).unwrap();
    fs::write(note.join("SKILL.md"), "---\nname: note\ndescription: d\n---\n").unwrap();
    let db = serde_json::json!({
        "taps": {"me/gists": {
            "url": "https://gist.github.com/me",
            "source_kind": "gist",
            "skills_path": "",
            "updated_at": null,
        }},
        "installed": {"me/gists/note": {
            "tap": "me/gists",
            "skill": "note",
            "commit": null,
            "installed_at": "2026-01-01T00:00:00Z",
        }},
    });
    fs::write(state.join("db.json"), db.to_string()).unwrap();

    let stdout = success(f.cli(&["tap", "install-all", "me/gists"]));
    assert!(stdout.contains("me/gists (1 skills, gist — skipped)"), "{stdout}");
    assert!(!stdout.contains("already installed"), "{stdout}");
}
