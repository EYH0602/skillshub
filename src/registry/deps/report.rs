//! The messages other commands print about dependencies. Nothing here installs,
//! removes or blocks.

use std::collections::BTreeMap;

use anyhow::Result;
use colored::Colorize;

use super::installed::{dependents_of, missing_dependencies, required_name_clashes, NameClash, Requirement};
use crate::registry::models::{Database, SkillId};

/// Warn about what removing the skills `removal` breaks. `db` may be the state
/// from before or after the removal.
pub(crate) fn warn_removal(db: &Database, removal: &[String]) -> Result<()> {
    print_warnings(&removal_warnings(db, removal)?);
    Ok(())
}

/// After skills were added or updated: warn about what `affected` still needs,
/// and about clashes between the `new` skills and required ones. Dependencies
/// in `removed` are left out, because installing cannot bring them back.
pub(crate) fn report_dependencies(
    db: &Database,
    affected: &[String],
    new: &[String],
    removed: &[String],
) -> Result<()> {
    print_warnings(&missing_warnings(db, affected, removed)?);
    print_warnings(&clash_warnings(db, new)?);
    Ok(())
}

/// The dependency problems `doctor` counts, one per line.
pub(crate) fn dependency_issues(db: &Database) -> Result<Vec<String>> {
    let report = missing_dependencies(db)?;
    let mut issues: Vec<String> = report
        .invalid
        .iter()
        .map(|i| format!("skill '{}': {}", i.skill, i.reason))
        .collect();
    issues.extend(report.missing.iter().map(|r| {
        format!(
            "skill '{}': requires '{}', which is not installed. {}",
            r.dependent,
            r.dependency,
            advice(db, &r.dependent, &[&r.dependency])
        )
    }));
    issues.extend(required_name_clashes(db)?.iter().map(describe_clash));
    Ok(issues)
}

fn print_warnings(lines: &[String]) {
    for line in lines {
        println!("  {} {}", "!".yellow(), line);
    }
}

fn quoted<S: AsRef<str>>(names: &[S]) -> String {
    let names: Vec<String> = names.iter().map(|n| format!("'{}'", n.as_ref())).collect();
    names.join(", ")
}

/// The other side of each requirement, grouped under `key`.
fn group<'a>(
    requirements: impl Iterator<Item = &'a Requirement>,
    key: impl Fn(&'a Requirement) -> (&'a str, &'a str),
) -> BTreeMap<&'a str, Vec<&'a str>> {
    let mut groups: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (name, other) in requirements.map(key) {
        groups.entry(name).or_default().push(other);
    }
    groups
}

fn removal_warnings(db: &Database, removal: &[String]) -> Result<Vec<String>> {
    if removal.is_empty() {
        return Ok(Vec::new());
    }
    let found = dependents_of(db, removal)?;
    let mut lines: Vec<String> = group(found.broken.iter(), |r| (&r.dependency, &r.dependent))
        .into_iter()
        .map(|(dependency, dependents)| format!("'{dependency}' is required by {}", quoted(&dependents)))
        .collect();
    if !found.unreadable.is_empty() {
        let skills: Vec<&str> = found.unreadable.iter().map(|u| u.skill.as_str()).collect();
        lines.push(format!(
            "Could not read the dependency declarations of {}, which may require removed skills too. See 'skillshub doctor'.",
            quoted(&skills)
        ));
    }
    Ok(lines)
}

fn missing_warnings(db: &Database, affected: &[String], removed: &[String]) -> Result<Vec<String>> {
    if affected.is_empty() {
        return Ok(Vec::new());
    }
    let report = missing_dependencies(db)?;
    let missing = report
        .missing
        .iter()
        .filter(|r| affected.contains(&r.dependent) && !removed.contains(&r.dependency));
    let mut lines: Vec<String> = group(missing, |r| (&r.dependent, &r.dependency))
        .into_iter()
        .map(|(dependent, dependencies)| {
            format!(
                "'{dependent}' requires {}, not installed. {}",
                quoted(&dependencies),
                advice(db, dependent, &dependencies)
            )
        })
        .collect();
    lines.extend(
        report
            .invalid
            .iter()
            .filter(|i| affected.contains(&i.skill))
            .map(|i| format!("Could not read what '{}' requires: {}", i.skill, i.reason)),
    );
    Ok(lines)
}

/// What to do about the `dependencies` that `dependent` lacks. `install` cannot
/// fetch a skill that its configured tap no longer lists.
fn advice(db: &Database, dependent: &str, dependencies: &[&str]) -> String {
    let unlisted: Vec<&str> = dependencies
        .iter()
        .copied()
        .filter(|name| {
            SkillId::parse(name).is_some_and(|id| {
                let registry = db.taps.get(&id.tap).and_then(|tap| tap.cached_registry.as_ref());
                registry.is_some_and(|registry| !registry.skills.contains_key(&id.skill))
            })
        })
        .collect();
    if unlisted.is_empty() {
        format!("Run 'skillshub install {dependent}'")
    } else {
        format!(
            "Not listed by its tap: {}. Run 'skillshub tap update', or change the declaration",
            quoted(&unlisted)
        )
    }
}

fn describe_clash(clash: &NameClash) -> String {
    format!(
        "name clash: '{}' (required by {}) and '{}' would share one agent link",
        clash.required,
        quoted(&clash.required_by),
        clash.other
    )
}

fn clash_warnings(db: &Database, new: &[String]) -> Result<Vec<String>> {
    if new.is_empty() {
        return Ok(Vec::new());
    }
    Ok(required_name_clashes(db)?
        .iter()
        .filter(|c| new.contains(&c.required) || new.contains(&c.other))
        .map(describe_clash)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::deps::tests::{md, Home};
    use serial_test::serial;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    /// `app` and `doc` require `base`; `app` also requires the absent `gone`
    /// and `far`; `broken` cannot be read.
    fn installed() -> Home {
        let mut home = Home::new();
        home.install("o/r/base", &[]);
        home.install("o/r/app", &["o/r/base", "o/r/gone", "x/y/far"]);
        home.install("o/r/doc", &["o/r/base"]);
        home.install_content("o/r/broken", &md("metadata:\n  skillshub-requires: nope"));
        home
    }

    #[test]
    #[serial]
    fn removal_names_each_dependency_once_and_what_it_cannot_read() {
        let home = installed();

        let lines = removal_warnings(&home.db, &names(&["o/r/base"])).unwrap();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines[0], "'o/r/base' is required by 'o/r/app', 'o/r/doc'");
        assert!(lines[1].contains("declarations of 'o/r/broken'"), "{lines:?}");

        let everything = names(&["o/r/base", "o/r/app", "o/r/doc", "o/r/broken"]);
        assert!(removal_warnings(&home.db, &everything).unwrap().is_empty());
        assert!(removal_warnings(&home.db, &[]).unwrap().is_empty());
    }

    #[test]
    #[serial]
    fn missing_covers_only_affected_skills_and_recoverable_dependencies() {
        let home = installed();

        let lines = missing_warnings(&home.db, &names(&["o/r/app", "o/r/doc"]), &[]).unwrap();
        assert_eq!(
            lines,
            ["'o/r/app' requires 'o/r/gone', 'x/y/far', not installed. Run 'skillshub install o/r/app'"]
        );

        let lines = missing_warnings(&home.db, &names(&["o/r/app"]), &names(&["o/r/gone"])).unwrap();
        assert!(lines[0].starts_with("'o/r/app' requires 'x/y/far',"), "{lines:?}");

        let lines = missing_warnings(&home.db, &names(&["o/r/broken"]), &[]).unwrap();
        assert!(
            lines[0].starts_with("Could not read what 'o/r/broken' requires"),
            "{lines:?}"
        );
    }

    #[test]
    #[serial]
    fn a_dependency_its_tap_no_longer_lists_gets_no_install_hint() {
        let mut home = installed();
        home.tap("x/y", &[("other", &[])]);

        let lines = missing_warnings(&home.db, &names(&["o/r/app"]), &[]).unwrap();
        assert!(lines[0].contains("Not listed by its tap: 'x/y/far'."), "{lines:?}");
        assert!(!lines[0].contains("skillshub install"), "{lines:?}");

        let issues = dependency_issues(&home.db).unwrap();
        assert!(issues[1].ends_with("Run 'skillshub install o/r/app'"), "{issues:?}");
        assert!(issues[2].contains("Not listed by its tap: 'x/y/far'."), "{issues:?}");
    }

    #[test]
    #[serial]
    fn clash_warnings_cover_only_new_skills() {
        let mut home = installed();
        home.install("x/y/base", &[]);
        let clash =
            "name clash: 'o/r/base' (required by 'o/r/app', 'o/r/doc') and 'x/y/base' would share one agent link";

        assert_eq!(clash_warnings(&home.db, &names(&["x/y/base"])).unwrap(), [clash]);
        assert!(clash_warnings(&home.db, &names(&["o/r/doc"])).unwrap().is_empty());
    }

    #[test]
    #[serial]
    fn doctor_counts_declarations_dependencies_and_clashes() {
        let mut home = installed();
        home.install("x/y/base", &[]);

        let issues = dependency_issues(&home.db).unwrap();
        assert_eq!(issues.len(), 4, "{issues:?}");
        assert!(issues[0].starts_with("skill 'o/r/broken': "), "{issues:?}");
        assert!(issues[1].contains("requires 'o/r/gone'"), "{issues:?}");
        assert!(issues[2].contains("requires 'x/y/far'"), "{issues:?}");
        assert!(issues[2].ends_with("Run 'skillshub install o/r/app'"), "{issues:?}");
        assert!(issues[3].starts_with("name clash: "), "{issues:?}");
    }
}
