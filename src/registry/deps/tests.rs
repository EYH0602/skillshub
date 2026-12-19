use super::installed::Requirement;
use super::*;
use crate::paths::get_tap_clone_dir;
use crate::registry::db::DEFAULT_TAP_NAME;
use crate::registry::models::{InstalledSkill, SkillEntry, TapInfo, TapRegistry, TapSourceKind};
use chrono::Utc;
use serial_test::serial;
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

pub(super) fn md(frontmatter: &str) -> String {
    format!("---\nname: s\n{frontmatter}\n---\n# Body\n")
}

/// SKILL.md content requiring the given skills.
pub(super) fn requiring(requires: &[&str]) -> String {
    if requires.is_empty() {
        return md("description: d");
    }
    let lines: String = requires.iter().map(|r| format!("\n    - {r}")).collect();
    md(&format!("metadata:\n  skillshub-requires: |-{lines}"))
}

/// RAII guard that restores `SKILLSHUB_TEST_HOME` on drop.
struct TestHomeGuard(Option<String>);

impl TestHomeGuard {
    fn set(home: &Path) -> Self {
        let previous = std::env::var("SKILLSHUB_TEST_HOME").ok();
        std::env::set_var("SKILLSHUB_TEST_HOME", home);
        Self(previous)
    }
}

impl Drop for TestHomeGuard {
    fn drop(&mut self) {
        match self.0.take() {
            Some(value) => std::env::set_var("SKILLSHUB_TEST_HOME", value),
            None => std::env::remove_var("SKILLSHUB_TEST_HOME"),
        }
    }
}

fn write_skill(dir: &Path, content: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("SKILL.md"), content).unwrap();
}

/// Turn `dir` into a repository with everything in it committed.
fn commit_all(dir: &Path, origin: Option<&str>) {
    let git = |args: &[&str]| {
        let status = Command::new("git").args(args).current_dir(dir).status().unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    if let Some(url) = origin {
        git(&["config", "remote.origin.url", url]);
    }
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        "init",
    ]);
}

fn tap_info(url: &str, kind: TapSourceKind, skills: &[&str]) -> TapInfo {
    let skills = skills
        .iter()
        .map(|skill| {
            let entry = SkillEntry {
                path: format!("skills/{skill}"),
                description: None,
                homepage: None,
            };
            (skill.to_string(), entry)
        })
        .collect();
    TapInfo {
        url: url.to_string(),
        source_kind: Some(kind),
        skills_path: "skills".to_string(),
        updated_at: None,
        is_default: false,
        cached_registry: Some(TapRegistry {
            name: "t".to_string(),
            description: None,
            skills,
        }),
        branch: None,
    }
}

pub(super) struct Home {
    temp: TempDir,
    _guard: TestHomeGuard,
    pub(super) db: Database,
}

impl Home {
    pub(super) fn new() -> Self {
        let temp = TempDir::new().unwrap();
        let home = temp.path().join("home");
        fs::create_dir(&home).unwrap();
        let guard = TestHomeGuard::set(&home);
        Self {
            temp,
            _guard: guard,
            db: Database::default(),
        }
    }

    /// A GitHub tap whose clone already exists, so nothing is fetched.
    pub(super) fn tap(&mut self, name: &str, skills: &[(&str, &[&str])]) {
        let clone_dir = get_tap_clone_dir(name).unwrap();
        for (skill, requires) in skills {
            write_skill(&clone_dir.join("skills").join(skill), &requiring(requires));
        }
        let url = format!("https://github.com/{name}");
        commit_all(&clone_dir, Some(&url));
        let names: Vec<&str> = skills.iter().map(|(skill, _)| *skill).collect();
        self.db
            .taps
            .insert(name.to_string(), tap_info(&url, TapSourceKind::GitHub, &names));
    }

    pub(super) fn install_content(&mut self, name: &str, content: &str) {
        let id = SkillId::parse(name).unwrap();
        let dir = get_skills_install_dir().unwrap().join(&id.tap).join(&id.skill);
        write_skill(&dir, content);
        let installed = InstalledSkill {
            tap: id.tap,
            skill: id.skill,
            commit: None,
            installed_at: Utc::now(),
            source_url: None,
            source_path: None,
            gist_updated_at: None,
            installed_as_dependency: false,
        };
        self.db.installed.insert(name.to_string(), installed);
    }

    pub(super) fn install(&mut self, name: &str, requires: &[&str]) {
        self.install_content(name, &requiring(requires));
    }

    fn resolve(&self, name: &str) -> Result<DependencyPlan> {
        resolve(&self.db, &SkillId::parse(name).unwrap())
    }

    fn error(&self, name: &str) -> String {
        format!("{:#}", self.resolve(name).unwrap_err())
    }

    pub(super) fn clashes(&self, name: &str) -> Result<()> {
        check_name_clashes(&self.db, &self.resolve(name).unwrap())
    }
}

fn order(plan: &DependencyPlan) -> Vec<String> {
    plan.skills.iter().map(|s| s.id.full_name()).collect()
}

pub(super) fn pair(dependent: &str, dependency: &str) -> Requirement {
    Requirement {
        dependent: dependent.to_string(),
        dependency: dependency.to_string(),
    }
}

#[test]
#[serial]
fn resolves_a_diamond_dependencies_first() {
    let mut home = Home::new();
    home.tap(
        "o/r",
        &[
            ("app", &["o/r/left", "o/r/right", "o/r/app"]),
            ("left", &["o/r/base"]),
            ("right", &["o/r/base"]),
            ("base", &[]),
        ],
    );

    let plan = home.resolve("o/r/app").unwrap();
    assert_eq!(order(&plan), ["o/r/base", "o/r/left", "o/r/right", "o/r/app"]);
    assert_eq!(plan.skills[0].required_by, ["o/r/left", "o/r/right"]);
    assert!(plan.skills[3].required_by.is_empty(), "self-reference is dropped");
    assert!(plan.skills.iter().all(|s| !s.installed));
    assert!(plan.has_dependencies());
}

#[test]
#[serial]
fn a_cycle_ends() {
    let mut home = Home::new();
    home.tap("o/r", &[("a", &["o/r/b"]), ("b", &["o/r/a"])]);

    let plan = home.resolve("o/r/a").unwrap();
    assert_eq!(order(&plan), ["o/r/b", "o/r/a"]);
    assert_eq!(plan.skills[1].required_by, ["o/r/b"]);
}

#[test]
#[serial]
fn walks_the_installed_copy_of_an_installed_skill() {
    let mut home = Home::new();
    // The clone says `mid` needs nothing; the installed copy says otherwise.
    home.tap("o/r", &[("app", &["o/r/mid"]), ("mid", &[]), ("new", &[])]);
    home.install("o/r/mid", &["o/r/new"]);

    let plan = home.resolve("o/r/app").unwrap();
    assert_eq!(order(&plan), ["o/r/new", "o/r/mid", "o/r/app"]);
    let installed: Vec<bool> = plan.skills.iter().map(|s| s.installed).collect();
    assert_eq!(installed, [false, true, false]);
}

#[test]
#[serial]
fn an_installed_skill_without_skill_md_names_the_repair() {
    let mut home = Home::new();
    home.tap("o/r", &[("app", &["o/r/base"]), ("base", &[])]);
    home.install("o/r/base", &[]);
    fs::remove_file(get_skills_install_dir().unwrap().join("o/r/base/SKILL.md")).unwrap();

    let error = home.error("o/r/app");
    let repair = "'skillshub uninstall o/r/base' then 'skillshub install o/r/base'";
    assert!(error.contains(repair), "{error}");
}

#[test]
#[serial]
fn unknown_skill_names_its_requirer_and_the_refresh_command() {
    let mut home = Home::new();
    home.tap("o/r", &[("app", &["o/r/gone"])]);

    let error = home.error("o/r/app");
    assert!(error.contains("'o/r/gone' (required by 'o/r/app')"), "{error}");
    assert!(error.contains("skillshub tap update o/r"), "{error}");
}

#[test]
#[serial]
fn missing_taps_are_returned_with_their_requirers() {
    let mut home = Home::new();
    home.tap(
        "o/r",
        &[("app", &["o/r/mid", "x/y/one"]), ("mid", &["x/y/one", "x/y/two"])],
    );

    let plan = home.resolve("o/r/app").unwrap();
    assert_eq!(order(&plan), ["o/r/mid", "o/r/app"]);
    assert_eq!(plan.missing_taps.len(), 1);
    assert_eq!(plan.missing_taps[0].tap, "x/y");
    assert_eq!(plan.missing_taps[0].required_by, ["o/r/mid", "o/r/app"]);

    assert!(home.error("x/y/one").contains("Tap 'x/y' not found"));
}

#[test]
#[serial]
fn a_tap_that_differs_only_in_case_is_not_offered() {
    let mut home = Home::new();
    home.tap(
        "o/r",
        &[("configured", &["O/R/base"]), ("twice", &["x/y/one", "X/y/two"])],
    );

    for name in ["o/r/configured", "o/r/twice"] {
        let error = home.error(name);
        assert!(error.contains("differs only in letter case"), "{error}");
    }
}

#[test]
#[serial]
fn an_installed_skill_needs_no_tap() {
    let mut home = Home::new();
    home.tap("o/r", &[("app", &["x/y/kept", "me/gists/note"])]);
    home.install("x/y/kept", &[]);
    home.install("me/gists/note", &[]);

    let plan = home.resolve("o/r/app").unwrap();
    assert_eq!(order(&plan), ["x/y/kept", "me/gists/note", "o/r/app"]);
    assert!(plan.missing_taps.is_empty());
}

#[test]
#[serial]
fn an_uninstalled_gist_requirement_is_an_error() {
    let mut home = Home::new();
    home.tap("o/r", &[("app", &["me/gists/note"])]);
    assert!(home.error("o/r/app").contains("skillshub add <gist-url>"));

    // The same once `add <gist-url>` has configured the tap for another skill.
    let mut gists = tap_info("https://gist.github.com/me", TapSourceKind::Gist, &[]);
    gists.cached_registry = None;
    home.db.taps.insert("me/gists".to_string(), gists);
    assert!(home.error("o/r/app").contains("skillshub add <gist-url>"));
}

#[test]
#[serial]
fn an_invalid_declaration_in_a_dependency_fails_the_walk() {
    let mut home = Home::new();
    home.tap("o/r", &[("app", &["o/r/bad"]), ("bad", &["nope"])]);

    let error = home.error("o/r/app");
    assert!(
        error.contains("dependencies of 'o/r/bad' (required by 'o/r/app')"),
        "{error}"
    );
}

#[test]
#[serial]
fn clones_a_configured_local_tap() {
    let mut home = Home::new();
    let source = home.temp.path().join("source");
    write_skill(&source.join("skills/app"), &requiring(&[]));
    commit_all(&source, None);
    let source = source.canonicalize().unwrap();
    let tap = tap_info(source.to_str().unwrap(), TapSourceKind::LocalGit, &["app"]);
    home.db.taps.insert("local/tap".to_string(), tap);

    let plan = home.resolve("local/tap/app").unwrap();
    assert!(!plan.has_dependencies());
    assert!(get_tap_clone_dir("local/tap").unwrap().join(".git").is_dir());
    assert!(!get_skills_install_dir().unwrap().exists(), "nothing is installed");
}

#[test]
#[serial]
fn reads_bundled_default_tap_skills_without_a_clone() {
    let mut home = Home::new();
    let mut tap = tap_info(db::DEFAULT_TAP_URL, TapSourceKind::GitHub, &["using-skillshub"]);
    tap.is_default = true;
    home.db.taps.insert(DEFAULT_TAP_NAME.to_string(), tap);

    let plan = home.resolve("EYH0602/skillshub/using-skillshub").unwrap();
    assert_eq!(plan.skills.len(), 1);
    assert!(!get_tap_clone_dir(DEFAULT_TAP_NAME).unwrap().exists());
}

#[test]
#[serial]
fn a_registry_path_outside_the_clone_is_rejected() {
    let mut home = Home::new();
    home.tap("o/r", &[("app", &[])]);
    write_skill(&get_tap_clone_dir("o/outside").unwrap(), &requiring(&[]));
    let registry = home.db.taps.get_mut("o/r").unwrap().cached_registry.as_mut().unwrap();
    registry.skills.get_mut("app").unwrap().path = "../outside".to_string();

    assert!(home.error("o/r/app").contains("escapes clone directory"));
}

#[test]
#[serial]
fn a_skill_md_that_is_not_utf8_is_still_read() {
    let mut home = Home::new();
    home.tap("o/r", &[("app", &[]), ("base", &[])]);
    let skill_md = get_tap_clone_dir("o/r").unwrap().join("skills/app/SKILL.md");
    let mut content = requiring(&["o/r/base"]).into_bytes();
    content.extend(b"caf\xe9\n");
    fs::write(skill_md, content).unwrap();

    assert_eq!(order(&home.resolve("o/r/app").unwrap()), ["o/r/base", "o/r/app"]);
}

#[cfg(unix)]
#[test]
#[serial]
fn a_symlinked_skill_md_is_refused() {
    let mut home = Home::new();
    home.tap("o/r", &[("app", &[])]);
    let skill_md = get_tap_clone_dir("o/r").unwrap().join("skills/app/SKILL.md");
    let outside = home.temp.path().join("outside.md");
    fs::rename(&skill_md, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &skill_md).unwrap();

    assert!(home.error("o/r/app").contains("symlinked"));
}
