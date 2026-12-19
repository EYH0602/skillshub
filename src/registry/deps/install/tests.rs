use std::collections::HashMap;
use std::fs;

use super::*;
use crate::paths::get_skills_install_dir;
use crate::registry::db::{get_db_path, load_db, save_db};
use crate::registry::deps::tests::Home;
use crate::registry::models::{TapInfo, TapSourceKind};
use crate::registry::skill::add_skill_from_url;
use crate::registry::tap::add_star_repos;
use serial_test::serial;

fn refuse_tap(tap: &str) -> Result<()> {
    panic!("unexpected tap add: {tap}")
}

/// An installer without a terminal.
fn headless() -> Installer<ConfirmFn, AddTapFn> {
    Installer::new(None, refuse_tap as AddTapFn)
}

fn home(skills: &[(&str, &[&str])]) -> Home {
    let mut home = Home::new();
    home.tap("o/r", skills);
    save_db(&home.db).unwrap();
    home
}

/// `app` requires `mid`, which requires `base`.
fn chain() -> Home {
    home(&[("app", &["o/r/mid"]), ("mid", &["o/r/base"]), ("base", &[])])
}

/// Recorded skills as `(full name, installed as a dependency)`, sorted.
fn recorded() -> Vec<(String, bool)> {
    let mut skills: Vec<(String, bool)> = load_db()
        .unwrap()
        .installed
        .into_iter()
        .map(|(name, skill)| (name, skill.installed_as_dependency))
        .collect();
    skills.sort();
    skills
}

fn flags(expected: &[(&str, bool)]) -> Vec<(String, bool)> {
    expected.iter().map(|(name, flag)| (name.to_string(), *flag)).collect()
}

#[test]
#[serial]
fn installs_dependencies_first_and_records_why() {
    let _home = chain();
    let mut installer = headless();
    installer.install_requested("o/r/app", false).unwrap();

    assert_eq!(installer.installed, ["o/r/base", "o/r/mid", "o/r/app"]);
    assert_eq!(
        recorded(),
        flags(&[("o/r/app", false), ("o/r/base", true), ("o/r/mid", true)])
    );
    let db = fs::read_to_string(get_db_path().unwrap()).unwrap();
    assert_eq!(db.matches("installed_as_dependency").count(), 2, "omitted when false");
}

#[test]
#[serial]
fn a_copy_failure_leaves_the_requested_skill_uninstalled() {
    let _home = chain();
    let blocker = get_skills_install_dir().unwrap().join("o/r/mid");
    fs::create_dir_all(blocker.parent().unwrap()).unwrap();
    fs::write(&blocker, "not a directory").unwrap();

    let mut installer = headless();
    let error = installer.install_requested("o/r/app", false).unwrap_err();
    assert!(
        format!("{error:#}").contains("Failed to install 'o/r/mid'"),
        "{error:#}"
    );
    assert_eq!(installer.installed, ["o/r/base"]);
    assert_eq!(recorded(), flags(&[("o/r/base", true)]));

    // Rerunning resumes.
    fs::remove_file(blocker).unwrap();
    let mut installer = headless();
    installer.install_requested("o/r/app", false).unwrap();
    assert_eq!(installer.installed, ["o/r/mid", "o/r/app"]);
}

#[test]
#[serial]
fn installing_an_installed_skill_repairs_its_dependencies() {
    let _home = chain();
    headless().install_requested("o/r/app", true).unwrap();
    assert_eq!(recorded(), flags(&[("o/r/app", false)]));

    let mut installer = headless();
    installer.install_requested("o/r/app", false).unwrap();
    assert_eq!(installer.installed, ["o/r/base", "o/r/mid"]);
}

#[test]
#[serial]
fn no_deps_skips_the_walk() {
    let _home = home(&[("app", &["x/y/one"])]);
    let mut installer = Installer::new(
        Some(|_: &[MissingTap]| -> Result<bool> { panic!("no prompt expected") }),
        refuse_tap,
    );
    installer.install_requested("o/r/app", true).unwrap();
    assert_eq!(installer.installed, ["o/r/app"]);
}

#[test]
#[serial]
fn naming_a_dependency_clears_its_mark() {
    let _home = chain();
    headless().install_requested("o/r/app", false).unwrap();

    headless().install_requested("o/r/base", false).unwrap();
    add_skill_from_url("https://github.com/o/r/tree/main/skills/mid").unwrap();

    assert_eq!(
        recorded(),
        flags(&[("o/r/app", false), ("o/r/base", false), ("o/r/mid", false)])
    );
}

#[test]
#[serial]
fn a_pinned_commit_installs_no_dependency() {
    let _home = chain();
    let error = headless().install_requested("o/r/app@abc1234", false).unwrap_err();
    assert_eq!(error.to_string(), UNSUPPORTED_PIN);
    assert!(recorded().is_empty());
}

#[test]
#[serial]
fn a_name_clash_installs_nothing() {
    let mut home = chain();
    home.install("x/y/base", &[]);
    save_db(&home.db).unwrap();

    let error = headless().install_requested("o/r/app", false).unwrap_err();
    assert!(error.to_string().contains("name clash"), "{error}");
    assert_eq!(recorded(), flags(&[("x/y/base", false)]));
}

#[test]
#[serial]
fn without_consent_nothing_changes() {
    let _home = home(&[("app", &["x/y/one"])]);
    load_db().unwrap();
    db::init_db().unwrap();
    let before = fs::read_to_string(get_db_path().unwrap()).unwrap();

    let declined = Installer::new(Some(|_: &[MissingTap]| Ok(false)), refuse_tap).install_requested("o/r/app", false);
    let headless = headless().install_requested("o/r/app", false);

    for result in [declined, headless] {
        let error = result.unwrap_err().to_string();
        assert!(error.contains("required by o/r/app"), "{error}");
        assert!(
            error.ends_with("\n  skillshub tap add x/y\n  skillshub install o/r/app"),
            "{error}"
        );
    }
    assert_eq!(fs::read_to_string(get_db_path().unwrap()).unwrap(), before);
    assert!(!get_skills_install_dir().unwrap().exists());
}

#[test]
#[serial]
fn confirmed_taps_are_added_until_the_walk_is_complete() {
    let mut home = Home::new();
    home.tap("o/r", &[("app", &["x/y/one"])]);
    home.tap("x/y", &[("one", &["z/w/two"])]);
    home.tap("z/w", &[("two", &[])]);
    let hidden: HashMap<String, TapInfo> = ["x/y", "z/w"]
        .map(|name| (name.to_string(), home.db.taps.remove(name).unwrap()))
        .into();
    save_db(&home.db).unwrap();

    let mut asked = Vec::new();
    let mut installer = Installer::new(
        Some(|missing: &[MissingTap]| {
            asked.extend(missing.iter().map(|m| m.tap.clone()));
            Ok(true)
        }),
        |tap: &str| {
            let mut db = load_db()?;
            db.taps.insert(tap.to_string(), hidden[tap].clone());
            save_db(&db)
        },
    );
    installer.install_requested("o/r/app", false).unwrap();

    assert_eq!(installer.installed, ["z/w/two", "x/y/one", "o/r/app"]);
    assert_eq!(asked, ["x/y", "z/w"]);
}

#[test]
#[serial]
fn a_bulk_install_asks_once_about_a_declined_tap_and_continues() {
    let _home = home(&[("a", &["x/y/one"]), ("b", &["x/y/one"]), ("c", &[])]);
    let mut asked = 0;
    let mut installer = Installer::new(
        Some(|_: &[MissingTap]| {
            asked += 1;
            Ok(false)
        }),
        refuse_tap,
    );
    installer.install_taps(&["o/r".to_string()]).unwrap();

    assert_eq!(installer.installed, ["o/r/c"]);
    assert_eq!(asked, 1);
}

#[test]
#[serial]
fn a_tap_that_could_not_be_added_is_not_asked_about_again() {
    let _home = home(&[("a", &["x/y/one"]), ("b", &["x/y/one"]), ("c", &[])]);
    let (mut asked, mut added) = (0, 0);
    let mut installer = Installer::new(
        Some(|_: &[MissingTap]| {
            asked += 1;
            Ok(true)
        }),
        |_: &str| {
            added += 1;
            bail!("no such repository")
        },
    );
    installer.install_taps(&["o/r".to_string()]).unwrap();
    let error = installer.install_requested("o/r/b", false).unwrap_err();

    assert_eq!(installer.installed, ["o/r/c"]);
    assert_eq!((asked, added), (1, 1));
    assert!(
        format!("{error:#}").contains("Failed to add tap 'x/y': no such repository"),
        "{error:#}"
    );
}

#[test]
#[serial]
fn a_bulk_install_marks_only_skills_outside_the_taps() {
    let mut home = Home::new();
    home.tap(
        "o/r",
        &[("app", &["o/r/zed", "x/y/base"]), ("zed", &[]), ("old", &["x/y/more"])],
    );
    home.tap("x/y", &[("base", &[]), ("more", &[])]);
    save_db(&home.db).unwrap();
    headless().install_requested("o/r/old", true).unwrap();

    let mut installer = headless();
    installer.install_taps(&["o/r".to_string()]).unwrap();

    // `more` comes from the already-installed `old`.
    assert_eq!(installer.installed, ["o/r/zed", "x/y/base", "o/r/app", "x/y/more"]);
    assert_eq!(
        recorded(),
        flags(&[
            ("o/r/app", false),
            ("o/r/old", false),
            ("o/r/zed", false),
            ("x/y/base", true),
            ("x/y/more", true),
        ])
    );
}

#[test]
#[serial]
fn a_gist_tap_only_gets_missing_dependencies() {
    let mut home = Home::new();
    home.tap("o/r", &[("base", &[])]);
    let mut gists = home.db.taps["o/r"].clone();
    gists.url = "https://gist.github.com/me".to_string();
    gists.source_kind = Some(TapSourceKind::Gist);
    gists.cached_registry = None;
    home.db.taps.insert("me/gists".to_string(), gists);
    home.install("me/gists/note", &["o/r/base"]);
    save_db(&home.db).unwrap();

    let mut installer = headless();
    installer.install_taps(&["me/gists".to_string()]).unwrap();
    assert_eq!(installer.installed, ["o/r/base"]);
}

#[test]
#[serial]
fn installing_a_tap_claims_a_member_pulled_in_earlier() {
    let mut home = Home::new();
    home.tap("a/a", &[("x", &["b/b/y"])]);
    home.tap("b/b", &[("y", &[])]);
    save_db(&home.db).unwrap();
    headless().install_requested("a/a/x", false).unwrap();
    assert_eq!(recorded(), flags(&[("a/a/x", false), ("b/b/y", true)]));

    headless().install_taps(&["b/b".to_string()]).unwrap();
    assert_eq!(recorded(), flags(&[("a/a/x", false), ("b/b/y", false)]));
}

#[test]
#[serial]
fn a_star_list_claims_a_dependency_whose_tap_comes_later() {
    let mut home = Home::new();
    home.tap("a/a", &[("x", &["b/b/y"])]);
    home.tap("b/b", &[("y", &[])]);
    let later = home.db.taps.remove("b/b").unwrap();
    save_db(&home.db).unwrap();

    let mut installer = Installer::new(Some(|_: &[MissingTap]| Ok(true)), |tap: &str| {
        let mut db = load_db()?;
        db.taps.insert(tap.to_string(), later.clone());
        save_db(&db)
    });
    // Neither tap counts as configured before the run, so neither is skipped.
    let repos = ["a/a".to_string(), "b/b".to_string()];
    add_star_repos(&repos, &HashMap::new(), true, &mut installer).unwrap();

    assert_eq!(installer.installed, ["b/b/y", "a/a/x"]);
    assert_eq!(recorded(), flags(&[("a/a/x", false), ("b/b/y", false)]));
}

#[test]
#[serial]
fn a_star_list_asks_about_a_declined_tap_once() {
    let mut home = Home::new();
    home.tap("a/a", &[("x", &["c/c/z"])]);
    home.tap("b/b", &[("y", &["c/c/z"])]);
    save_db(&home.db).unwrap();
    let mut asked = 0;
    let mut installer = Installer::new(
        Some(|_: &[MissingTap]| {
            asked += 1;
            Ok(false)
        }),
        refuse_tap,
    );

    let repos = ["a/a".to_string(), "b/b".to_string()];
    add_star_repos(&repos, &HashMap::new(), true, &mut installer).unwrap();

    assert!(installer.installed.is_empty());
    assert_eq!(asked, 1);
}

#[test]
#[serial]
fn ctrl_c_at_a_prompt_ends_a_bulk_install() {
    let _home = home(&[("a", &["x/y/one"]), ("b", &[])]);
    let mut installer = Installer::new(
        Some(|_: &[MissingTap]| Err(InquireError::OperationInterrupted.into())),
        refuse_tap,
    );

    let error = installer.install_taps(&["o/r".to_string()]).unwrap_err();
    assert!(is_interrupt(&error), "{error:#}");
    assert!(installer.installed.is_empty(), "`b` is not reached");
}
