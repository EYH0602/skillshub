//! Questions about the installed skills: what is missing, what depends on what,
//! and which names clash.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;

use anyhow::{bail, Result};

use super::declaration::{parse_declaration, read_skill_md};
use super::DependencyPlan;
use crate::paths::get_skills_install_dir;
use crate::registry::models::{Database, SkillId};

/// `dependent` declares that it requires `dependency`. Both are full names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requirement {
    pub dependent: String,
    pub dependency: String,
}

/// An installed skill whose declaration cannot be read.
#[derive(Debug)]
pub struct InvalidDeclaration {
    pub skill: String,
    pub reason: String,
}

#[derive(Debug, Default)]
pub struct DependencyReport {
    pub missing: Vec<Requirement>,
    pub invalid: Vec<InvalidDeclaration>,
}

/// What removing a set of skills does to the skills that stay.
#[derive(Debug, Default)]
pub struct Dependents {
    /// Requirements that the removal breaks, ordered by dependency
    pub broken: Vec<Requirement>,
    /// Staying skills whose requirements are unknown
    pub unreadable: Vec<InvalidDeclaration>,
}

fn installed_names(db: &Database) -> Vec<&String> {
    let mut names: Vec<&String> = db.installed.keys().collect();
    names.sort();
    names
}

/// Every requirement declared by an installed skill, met or not.
fn installed_requirements(db: &Database) -> Result<(Vec<Requirement>, Vec<InvalidDeclaration>)> {
    let install_dir = get_skills_install_dir()?;
    let mut requirements = Vec::new();
    let mut invalid = Vec::new();

    for name in installed_names(db) {
        let installed = &db.installed[name];
        let skill_dir = install_dir.join(&installed.tap).join(&installed.skill);
        // A missing file is a broken install, which `doctor` reports on its own.
        if fs::symlink_metadata(skill_dir.join("SKILL.md")).is_err_and(|e| e.kind() == ErrorKind::NotFound) {
            continue;
        }
        match read_skill_md(&skill_dir).and_then(|content| parse_declaration(&content)) {
            Ok(declaration) => requirements.extend(
                declaration
                    .requires
                    .iter()
                    .map(SkillId::full_name)
                    .filter(|dependency| dependency != name)
                    .map(|dependency| Requirement {
                        dependent: name.clone(),
                        dependency,
                    }),
            ),
            Err(err) => invalid.push(InvalidDeclaration {
                skill: name.clone(),
                reason: format!("{err:#}"),
            }),
        }
    }
    Ok((requirements, invalid))
}

/// Requirements of installed skills that are not installed.
pub fn missing_dependencies(db: &Database) -> Result<DependencyReport> {
    let (mut missing, invalid) = installed_requirements(db)?;
    missing.retain(|r| !db.installed.contains_key(&r.dependency));
    Ok(DependencyReport { missing, invalid })
}

/// What removing `removal` does to the other installed skills. `db` may be the
/// state from before or after the removal.
///
/// `removal` needs full `owner/repo/skill` names; a bare name matches nothing.
pub fn dependents_of(db: &Database, removal: &[String]) -> Result<Dependents> {
    let (mut broken, mut unreadable) = installed_requirements(db)?;
    broken.retain(|r| removal.contains(&r.dependency) && !removal.contains(&r.dependent));
    broken.sort_by(|a, b| (&a.dependency, &a.dependent).cmp(&(&b.dependency, &b.dependent)));
    unreadable.retain(|u| !removal.contains(&u.skill));
    Ok(Dependents { broken, unreadable })
}

/// Whether two different skills would get the same agent link.
fn links_collide(a: &str, b: &str) -> bool {
    let bare = |name: &str| name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase();
    // Case is ignored because the default macOS filesystem ignores it.
    a != b && bare(a) == bare(b)
}

/// Fail if installing `plan` would create a name clash that involves a dependency.
/// Two skills that are both installed already are left alone.
///
/// Call this before copying, once `plan.missing_taps` is empty.
pub fn check_name_clashes(db: &Database, plan: &DependencyPlan) -> Result<()> {
    let set: Vec<String> = plan.skills.iter().map(|s| s.id.full_name()).collect();

    if plan.has_dependencies() {
        let installed = installed_names(db);
        for (index, name) in set.iter().enumerate() {
            let mut others = set[index + 1..].iter().chain(installed.iter().copied());
            let is_new = |name: &String| !db.installed.contains_key(name);
            if let Some(other) = others.find(|other| links_collide(name, other) && (is_new(name) || is_new(other))) {
                bail!("Skill name clash: '{name}' and '{other}' would share one agent link");
            }
        }
    } else if let Some(requested) = set.last().filter(|name| !db.installed.contains_key(*name)) {
        // Reading every installed SKILL.md is only needed when a name is taken.
        if !db.installed.keys().any(|other| links_collide(requested, other)) {
            return Ok(());
        }
        let (requirements, _) = installed_requirements(db)?;
        if let Some(r) = requirements
            .iter()
            .find(|r| db.installed.contains_key(&r.dependency) && links_collide(requested, &r.dependency))
        {
            bail!(
                "Skill name clash: '{requested}' and '{}' (required by '{}') would share one agent link",
                r.dependency,
                r.dependent
            );
        }
    }
    Ok(())
}

/// Two installed skills sharing an agent link, at least one of them required.
#[derive(Debug)]
pub struct NameClash {
    pub required: String,
    pub required_by: Vec<String>,
    pub other: String,
}

/// Existing clashes that involve a required skill, each pair listed once.
pub fn required_name_clashes(db: &Database) -> Result<Vec<NameClash>> {
    let mut required: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for r in installed_requirements(db)?.0 {
        if db.installed.contains_key(&r.dependency) {
            required.entry(r.dependency).or_default().push(r.dependent);
        }
    }

    let installed = installed_names(db);
    let mut clashes = Vec::new();
    for (name, required_by) in &required {
        for &other in installed.iter().filter(|other| links_collide(name, other)) {
            // A pair of two required skills was already listed under the first.
            if required.contains_key(other) && other < name {
                continue;
            }
            clashes.push(NameClash {
                required: name.clone(),
                required_by: required_by.clone(),
                other: other.clone(),
            });
        }
    }
    Ok(clashes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::deps::tests::{md, pair, Home};
    use serial_test::serial;

    #[test]
    #[serial]
    fn clashes_within_the_dependency_set_fail() {
        let mut home = Home::new();
        home.tap("o/r", &[("app", &["x/y/pdf", "o/r/pdf"]), ("pdf", &[])]);
        home.tap("x/y", &[("pdf", &[])]);

        let error = home.clashes("o/r/app").unwrap_err().to_string();
        assert!(error.contains("'x/y/pdf' and 'o/r/pdf'"), "{error}");
    }

    #[test]
    #[serial]
    fn a_dependency_clashing_with_an_installed_skill_fails() {
        let mut home = Home::new();
        home.tap("o/r", &[("app", &["o/r/pdf"]), ("pdf", &[])]);
        home.install("x/y/PDF", &[]);

        let error = home.clashes("o/r/app").unwrap_err().to_string();
        assert!(error.contains("'o/r/pdf' and 'x/y/PDF'"), "{error}");
    }

    #[test]
    #[serial]
    fn without_dependencies_only_a_required_skill_blocks() {
        let mut home = Home::new();
        home.tap("o/r", &[("pdf", &[])]);
        home.install("x/y/pdf", &[]);
        home.clashes("o/r/pdf").unwrap();

        home.install("x/y/report", &["x/y/pdf"]);
        let error = home.clashes("o/r/pdf").unwrap_err().to_string();
        assert!(error.contains("'o/r/pdf' and 'x/y/pdf'"), "{error}");
        assert!(error.contains("required by 'x/y/report'"), "{error}");
    }

    #[test]
    #[serial]
    fn clashes_outside_the_dependency_set_stay_allowed() {
        let mut home = Home::new();
        home.tap("o/r", &[("app", &["o/r/base"]), ("base", &[])]);
        home.install("o/r/base", &[]);
        home.install("a/b/other", &[]);
        home.install("c/d/other", &[]);

        home.clashes("o/r/app").unwrap();
    }

    #[test]
    #[serial]
    fn two_installed_skills_do_not_block_an_install() {
        let mut home = Home::new();
        home.tap("o/r", &[("app", &["o/r/pdf", "o/r/new"]), ("new", &[])]);
        home.install("o/r/pdf", &[]);
        home.install("x/y/pdf", &[]);

        home.clashes("o/r/app").unwrap();
        assert_eq!(required_name_clashes(&home.db).unwrap().len(), 0);

        home.install("x/y/report", &["o/r/pdf"]);
        home.clashes("o/r/app").unwrap();
        assert_eq!(required_name_clashes(&home.db).unwrap().len(), 1);
    }

    #[test]
    #[serial]
    fn lists_existing_clashes_with_a_required_skill_once() {
        let mut home = Home::new();
        home.install("a/b/pdf", &[]);
        home.install("c/d/pdf", &[]);
        home.install("a/b/doc", &[]);
        home.install("c/d/doc", &[]);
        home.install("e/f/unrelated", &[]);
        home.install("g/h/unrelated", &[]);
        home.install("x/y/app", &["a/b/pdf", "c/d/pdf", "c/d/doc"]);

        let clashes: Vec<(String, String)> = required_name_clashes(&home.db)
            .unwrap()
            .into_iter()
            .map(|c| (c.required, c.other))
            .collect();
        let expected = [("a/b/pdf", "c/d/pdf"), ("c/d/doc", "a/b/doc")];
        assert_eq!(clashes, expected.map(|(a, b)| (a.to_string(), b.to_string())));
    }

    #[test]
    #[serial]
    fn reports_missing_dependencies_despite_a_broken_skill() {
        let mut home = Home::new();
        home.install("o/r/app", &["o/r/here", "o/r/gone"]);
        home.install("o/r/here", &["x/y/far"]);
        home.install_content("o/r/broken", &md("metadata:\n  skillshub-requires: nope"));

        let report = missing_dependencies(&home.db).unwrap();
        assert_eq!(
            report.missing,
            [pair("o/r/app", "o/r/gone"), pair("o/r/here", "x/y/far")]
        );
        assert_eq!(report.invalid.len(), 1);
        assert_eq!(report.invalid[0].skill, "o/r/broken");
    }

    #[test]
    #[serial]
    fn dependents_exclude_the_removal_set() {
        let mut home = Home::new();
        home.install("o/r/base", &[]);
        home.install("o/r/mid", &["o/r/base"]);
        home.install("x/y/app", &["o/r/mid", "o/r/base"]);

        let removal = ["o/r/mid".to_string(), "o/r/base".to_string()];
        assert_eq!(
            dependents_of(&home.db, &removal).unwrap().broken,
            [pair("x/y/app", "o/r/base"), pair("x/y/app", "o/r/mid")]
        );
        assert!(dependents_of(&home.db, &["x/y/app".to_string()])
            .unwrap()
            .broken
            .is_empty());
    }

    #[test]
    #[serial]
    fn dependents_name_the_staying_skills_they_cannot_read() {
        let mut home = Home::new();
        home.install("o/r/base", &[]);
        home.install_content("o/r/stays", &md("metadata:\n  skillshub-requires: nope"));
        home.install_content("o/r/goes", &md("metadata:\n  skillshub-requires: nope"));

        let removal = ["o/r/base".to_string(), "o/r/goes".to_string()];
        let found = dependents_of(&home.db, &removal).unwrap();
        let unreadable: Vec<&str> = found.unreadable.iter().map(|u| u.skill.as_str()).collect();
        assert_eq!(unreadable, ["o/r/stays"]);
    }
}
