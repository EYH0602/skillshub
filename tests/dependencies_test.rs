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

    fn source_dir(&self, name: &str) -> PathBuf {
        self.temp.path().join("sources").join(name)
    }

    /// Write `(skill, requires)` pairs into the source repository `name` and commit.
    fn commit(&self, name: &str, skills: &[(&str, &str)]) -> PathBuf {
        let source = self.source_dir(name);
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
        fs::create_dir_all(&source).unwrap();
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
        source
    }

    /// Add a local tap holding `(skill, requires)` pairs.
    fn tap(&self, name: &str, skills: &[(&str, &str)]) {
        let source = self.commit(name, skills);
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

fn times(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

#[test]
fn uninstall_warns_about_what_still_requires_the_skill() {
    let f = Fixture::new();
    f.tap("local/lib", &[("base", ""), ("mid", "- local/lib/base")]);
    success(f.cli(&["install", "local/lib/mid"]));

    let stdout = success(f.cli(&["uninstall", "local/lib/base"]));
    assert_eq!(
        times(&stdout, "'local/lib/base' is required by 'local/lib/mid'"),
        1,
        "{stdout}"
    );
    assert!(f.db()["installed"].get("local/lib/base").is_none());
}

#[test]
fn tap_remove_warns_once_for_the_whole_set() {
    let f = Fixture::new();
    f.tap("local/lib", &[("base", ""), ("extra", ""), ("mid", "- local/lib/base")]);
    f.tap(
        "local/app",
        &[
            ("app", "- local/lib/mid\n    - local/lib/extra"),
            ("broken", "not-a-list"),
        ],
    );
    success(f.cli(&["install", "local/app/app"]));
    success(f.cli(&["install", "--no-deps", "local/app/broken"]));

    let stdout = success(f.cli(&["tap", "remove", "local/lib"]));
    for warning in [
        "'local/lib/extra' is required by 'local/app/app'",
        "'local/lib/mid' is required by 'local/app/app'",
        "dependency declarations of 'local/app/broken'",
    ] {
        assert_eq!(times(&stdout, warning), 1, "{warning}: {stdout}");
    }
    // `base` is only required by `mid`, which is removed with it.
    assert_eq!(times(&stdout, "is required by"), 2, "{stdout}");
}

#[test]
fn every_prune_command_warns_once() {
    let commands: [&[&str]; 3] = [&["prune"], &["update", "--prune"], &["tap", "update", "--prune"]];
    for command in commands {
        let f = Fixture::new();
        f.tap("local/lib", &[("base", ""), ("spare", "")]);
        f.tap("local/app", &[("app", "- local/lib/base")]);
        success(f.cli(&["install", "local/app/app"]));
        fs::remove_dir_all(f.source_dir("local/lib").join("skills/base")).unwrap();
        f.commit("local/lib", &[]);

        let warning = "'local/lib/base' is required by 'local/app/app'";
        let preview = success(f.cli(&["prune", "--dry-run"]));
        assert_eq!(times(&preview, warning), 1, "{preview}");
        assert!(f.db()["installed"].get("local/lib/base").is_some(), "{preview}");

        let stdout = success(f.cli(command));
        assert_eq!(times(&stdout, warning), 1, "{command:?}: {stdout}");
        // Installing could not bring back a skill that left its tap.
        assert!(!stdout.contains("skillshub install"), "{command:?}: {stdout}");
        assert!(f.db()["installed"].get("local/lib/base").is_none(), "{command:?}");
    }
}

#[test]
fn install_new_reports_missing_dependencies_and_clashes() {
    let f = Fixture::new();
    f.tap("local/lib", &[("base", ""), ("mid", "- local/lib/base"), ("spare", "")]);
    f.tap("local/app", &[("app", "")]);
    success(f.cli(&["install", "local/lib/mid"]));
    f.commit("local/app", &[("base", "- local/lib/spare")]);

    let stdout = success(f.cli(&["tap", "update", "local/app", "--install-new"]));
    assert!(
        stdout.contains(
            "'local/app/base' requires 'local/lib/spare', not installed. Run 'skillshub install local/app/base'"
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains("name clash: 'local/lib/base' (required by 'local/lib/mid') and 'local/app/base'"),
        "{stdout}"
    );
    assert!(f.db()["installed"].get("local/lib/spare").is_none());
}

#[test]
fn add_and_update_report_missing_dependencies_without_installing_them() {
    let f = Fixture::new();
    let source = f.commit("o/r", &[("app", "- x/y/one")]);
    fs::write(
        f.home.join("gitconfig"),
        format!(
            "[url \"file://{}\"]\n\tinsteadOf = https://github.com/o/r\n",
            source.display()
        ),
    )
    .unwrap();
    let report = "'o/r/app' requires 'x/y/one', not installed. Run 'skillshub install o/r/app'";

    let url = "https://github.com/o/r/tree/main/skills/app";
    for args in [&["add", url][..], &["add", url], &["update", "o/r/app"]] {
        let stdout = success(f.cli(args));
        assert_eq!(times(&stdout, report), 1, "{args:?}: {stdout}");
    }
    assert!(f.db()["taps"].get("x/y").is_none());
}

#[test]
fn doctor_reports_each_dependency_problem() {
    let f = Fixture::new();
    f.tap("local/lib", &[("base", ""), ("extra", ""), ("mid", "- local/lib/base")]);
    f.tap(
        "local/app",
        &[("app", "- local/lib/extra"), ("base", ""), ("broken", "not-a-list")],
    );
    success(f.cli(&["install", "local/lib/mid"]));
    let healthy = success(f.cli(&["doctor"]));
    assert!(healthy.contains("All checks passed!"), "{healthy}");

    for skill in ["local/app/app", "local/app/base", "local/app/broken"] {
        success(f.cli(&["install", "--no-deps", skill]));
    }
    let stdout = success(f.cli(&["doctor"]));
    for issue in [
        "skill 'local/app/broken': `metadata.skillshub-requires` must be",
        "skill 'local/app/app': requires 'local/lib/extra', which is not installed. Run 'skillshub install local/app/app'",
        "name clash: 'local/lib/base' (required by 'local/lib/mid') and 'local/app/base' would share one agent link",
        "3 issue(s) found",
    ] {
        assert!(stdout.contains(issue), "{issue}: {stdout}");
    }
}
