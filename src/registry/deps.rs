//! Skill dependencies: the `metadata.skillshub-requires` declaration in SKILL.md
//! and the graph those declarations form. See `plans/skill-dependencies.md`.
//!
//! `resolve` walks what one skill needs, `install` installs it, and `installed`
//! answers questions about the skills already installed.

mod declaration;
mod install;
mod installed;

// Some re-exports have no caller until `doctor`, `uninstall` and `add` use them.
#[allow(unused_imports)]
pub use declaration::{parse_declaration, Declaration};
pub(crate) use install::{is_interrupt, link_installed, terminal_installer};
#[allow(unused_imports)]
pub use installed::{
    check_name_clashes, dependents_of, missing_dependencies, required_name_clashes, DependencyReport,
    InvalidDeclaration, NameClash, Requirement,
};

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use anyhow::{bail, Context, Result};

use super::db;
use super::git::ensure_clone;
use super::models::{Database, SkillId};
use super::skill::{bundled_skill_source, checked_skill_source};
use super::tap::{checked_tap_clone_dir, get_tap_registry};
use crate::paths::get_skills_install_dir;
use declaration::read_skill_md;

/// One skill in the dependency closure of a requested skill.
#[derive(Debug)]
pub struct PlannedSkill {
    pub id: SkillId,
    /// Full names of the skills in the plan that require this one
    pub required_by: Vec<String>,
    pub installed: bool,
}

/// A tap that is not configured, so its skills could not be read.
#[derive(Debug)]
pub struct MissingTap {
    pub tap: String,
    /// Full names of the skills that require something from this tap
    pub required_by: Vec<String>,
}

#[derive(Debug, Default)]
pub struct DependencyPlan {
    /// Dependencies first, so the requested skill is last
    pub skills: Vec<PlannedSkill>,
    /// While this is not empty, `skills` is incomplete
    pub missing_taps: Vec<MissingTap>,
    pub warnings: Vec<String>,
}

impl DependencyPlan {
    /// Whether the requested skill requires any other skill.
    pub fn has_dependencies(&self) -> bool {
        self.skills.len() > 1 || !self.missing_taps.is_empty()
    }
}

/// Walk everything `requested` needs, directly or indirectly.
///
/// Installs nothing. The only side effect is that of `ensure_clone` on a
/// configured tap: clone it if missing, re-clone it if broken.
pub fn resolve(db: &Database, requested: &SkillId) -> Result<DependencyPlan> {
    let mut walk = Walk {
        db,
        install_dir: get_skills_install_dir()?,
        clones: HashMap::new(),
        required_by: HashMap::new(),
        plan: DependencyPlan::default(),
    };
    walk.visit(requested.clone(), None)?;

    let Walk {
        mut plan,
        mut required_by,
        ..
    } = walk;
    for skill in &mut plan.skills {
        skill.required_by = required_by.remove(&skill.id.full_name()).unwrap_or_default();
    }
    Ok(plan)
}

struct Walk<'a> {
    db: &'a Database,
    install_dir: PathBuf,
    /// Clones already checked during this walk, by tap name
    clones: HashMap<String, PathBuf>,
    /// Requirers of each visited skill; its keys are the visited set
    required_by: HashMap<String, Vec<String>>,
    plan: DependencyPlan,
}

impl Walk<'_> {
    fn visit(&mut self, id: SkillId, parent: Option<&str>) -> Result<()> {
        let name = id.full_name();
        if let Some(requirers) = self.required_by.get_mut(&name) {
            requirers.extend(parent.map(str::to_owned));
            return Ok(());
        }
        let needed = parent.map(|p| format!(" (required by '{p}')")).unwrap_or_default();
        let Some(skill_dir) = self.source_dir(&id, parent, &needed)? else {
            return Ok(());
        };
        if let Some(installed) = self.db.installed.get(&name) {
            if fs::symlink_metadata(skill_dir.join("SKILL.md")).is_err_and(|e| e.kind() == ErrorKind::NotFound) {
                // Gist skills can only be added again from their URL.
                let again = match (&installed.gist_updated_at, &installed.source_url) {
                    (Some(_), Some(url)) => format!("skillshub add {url}"),
                    _ => format!("skillshub install {name}"),
                };
                bail!(
                    "SKILL.md of the installed skill '{name}'{needed} is missing. Repair it with 'skillshub uninstall {name}' then '{again}'."
                );
            }
        }
        let declaration = read_skill_md(&skill_dir)
            .and_then(|content| parse_declaration(&content))
            .with_context(|| format!("Cannot read the dependencies of '{name}'{needed}"))?;
        if let Some(warning) = declaration.warning {
            self.plan.warnings.push(format!("{name}: {warning}"));
        }

        let requirers = parent.map(str::to_owned).into_iter().collect();
        self.required_by.insert(name.clone(), requirers);
        for dependency in declaration.requires {
            if dependency.full_name() != name {
                self.visit(dependency, Some(&name))?;
            }
        }
        self.plan.skills.push(PlannedSkill {
            installed: self.db.installed.contains_key(&name),
            id,
            required_by: Vec::new(),
        });
        Ok(())
    }

    /// Directory to read a skill from, or `None` after recording a missing tap.
    fn source_dir(&mut self, id: &SkillId, parent: Option<&str>, needed: &str) -> Result<Option<PathBuf>> {
        let name = id.full_name();
        if self.db.installed.contains_key(&name) {
            return Ok(Some(self.install_dir.join(&id.tap).join(&id.skill)));
        }
        let gist_error =
            || format!("Gist skill '{name}'{needed} is not installed. Add it with 'skillshub add <gist-url>'.");

        let Some(tap) = db::get_tap(self.db, &id.tap) else {
            // `owner/gists` taps only come from `add <gist-url>`.
            if id.tap.ends_with("/gists") {
                bail!(gist_error());
            }
            let Some(parent) = parent else {
                bail!("Tap '{}' not found. Add it with 'skillshub tap add <url>'", id.tap);
            };
            // Adding it would give one repository two taps that, on a case-insensitive
            // filesystem, share their directories.
            let missing = self.plan.missing_taps.iter().map(|m| &m.tap);
            if let Some(other) = self
                .db
                .taps
                .keys()
                .chain(missing)
                .find(|other| **other != id.tap && other.eq_ignore_ascii_case(&id.tap))
            {
                bail!("Skill '{name}'{needed} differs only in letter case from tap '{other}'. Fix the declaration.");
            }
            self.record_missing_tap(&id.tap, parent);
            return Ok(None);
        };

        let registry = get_tap_registry(self.db, &id.tap)?;
        let Some(entry) = registry.as_ref().and_then(|r| r.skills.get(&id.skill)) else {
            if tap.is_gist() {
                bail!(gist_error());
            }
            if parent.is_none() {
                if registry.is_none() {
                    bail!(
                        "No cached registry for tap '{0}'. Run 'skillshub tap update {0}' first.",
                        id.tap
                    );
                }
                bail!(
                    "Skill '{1}' not found in tap '{0}'. Run 'skillshub search {1}' to find it.",
                    id.tap,
                    id.skill
                );
            }
            bail!(
                "Skill '{name}'{needed} is not in the cached registry of tap '{0}'. Run 'skillshub tap update {0}'.",
                id.tap
            );
        };

        if let Some(source) = bundled_skill_source(tap, id) {
            return Ok(Some(source));
        }
        if !self.clones.contains_key(&id.tap) {
            let clone_dir = checked_tap_clone_dir(&id.tap, tap)?;
            ensure_clone(&clone_dir, &tap.url, tap.branch.as_deref())
                .with_context(|| format!("Failed to clone tap '{}' for '{name}'{needed}", id.tap))?;
            self.clones.insert(id.tap.clone(), clone_dir);
        }
        checked_skill_source(&self.clones[&id.tap], &entry.path)
            .with_context(|| format!("Cannot read '{name}'{needed}"))
            .map(Some)
    }

    fn record_missing_tap(&mut self, tap: &str, parent: &str) {
        let missing_taps = &mut self.plan.missing_taps;
        let index = missing_taps.iter().position(|m| m.tap == tap).unwrap_or_else(|| {
            missing_taps.push(MissingTap {
                tap: tap.to_string(),
                required_by: Vec::new(),
            });
            missing_taps.len() - 1
        });
        let requirers = &mut missing_taps[index].required_by;
        if !requirers.iter().any(|r| r == parent) {
            requirers.push(parent.to_string());
        }
    }
}

#[cfg(test)]
mod tests;
