//! Installing skills together with what they require: walk, offer to add the
//! missing taps, check the names, then copy dependencies first.

use std::collections::{HashMap, HashSet};
use std::io::IsTerminal;

use anyhow::{bail, Context, Result};
use colored::Colorize;
use inquire::{error::InquireError, Confirm};

use super::{check_name_clashes, resolve, DependencyPlan, MissingTap};
use crate::commands::link_to_agents;
use crate::registry::db;
use crate::registry::models::{Database, SkillId};
use crate::registry::skill::{
    bundled_skill_source, install_skill_internal, mark_requested, print_if_installed, UNSUPPORTED_PIN,
};
use crate::registry::tap::{add_tap, get_tap_registry};

/// Installs the skills of one command.
pub(crate) struct Installer<C, A> {
    /// Asks whether to add the listed taps; `None` without a terminal
    confirm: Option<C>,
    add_tap: A,
    /// Full names the user asked for; any other skill is recorded as a dependency
    requested: HashSet<String>,
    /// Taps the user declined, so that a bulk install does not ask again
    declined: HashSet<String>,
    /// Why each confirmed tap could not be added, so that it is not retried
    failed: HashMap<String, String>,
    /// Full names of the skills installed so far, in order
    pub(crate) installed: Vec<String>,
}

type ConfirmFn = fn(&[MissingTap]) -> Result<bool>;
type AddTapFn = fn(&str) -> Result<()>;

/// The installer the commands use: asks on the terminal and adds GitHub taps.
pub(crate) fn terminal_installer() -> Installer<ConfirmFn, AddTapFn> {
    let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    Installer::new(interactive.then_some(ask_to_add as ConfirmFn), add_github_tap)
}

fn ask_to_add(taps: &[MissingTap]) -> Result<bool> {
    let prompt = format!("Add {} missing tap(s)?", taps.len());
    match Confirm::new(&prompt).with_default(false).prompt() {
        Ok(answer) => Ok(answer),
        Err(InquireError::OperationCanceled) => Ok(false),
        Err(err) => Err(err.into()),
    }
}

fn add_github_tap(tap: &str) -> Result<()> {
    add_tap(&format!("https://github.com/{tap}"), None, false)
}

/// Link whatever was installed, even after a failure, then return `result`.
pub(crate) fn link_installed(installed: &[String], result: Result<()>) -> Result<()> {
    if installed.is_empty() {
        return result;
    }
    let Err(err) = result else {
        return link_to_agents();
    };
    println!("{} Installed before the failure:", "=>".yellow().bold());
    for name in installed {
        println!("    {} {}", "✓".green(), name);
    }
    if let Err(link_error) = link_to_agents() {
        eprintln!("  {} Failed to link skills: {:#}", "!".red(), link_error);
    }
    Err(err)
}

impl<C, A> Installer<C, A>
where
    C: FnMut(&[MissingTap]) -> Result<bool>,
    A: FnMut(&str) -> Result<()>,
{
    pub(crate) fn new(confirm: Option<C>, add_tap: A) -> Self {
        Self {
            confirm,
            add_tap,
            requested: HashSet::new(),
            declined: HashSet::new(),
            failed: HashMap::new(),
            installed: Vec::new(),
        }
    }

    /// `skillshub install <full_name>`. On an installed skill this installs
    /// whatever it requires that is missing.
    pub(crate) fn install_requested(&mut self, full_name: &str, no_deps: bool) -> Result<()> {
        let name = parse_id(full_name)?.full_name();
        if no_deps {
            if install_skill_internal(full_name, false)? {
                self.installed.push(name.clone());
            }
        } else {
            print_if_installed(&db::init_db()?, &name);
            self.install(full_name)?;
        }

        keep_as_requested(&name)
    }

    /// Install every skill of `taps`, each with its dependencies. One skill's
    /// failure is printed and the rest continue.
    pub(crate) fn install_taps(&mut self, taps: &[String]) -> Result<()> {
        // All members count as asked for, whichever is reached first.
        let db = db::init_db()?;
        for tap in taps {
            if let Ok(Some(registry)) = get_tap_registry(&db, tap) {
                let names = registry.skills.keys().map(|skill| format!("{tap}/{skill}"));
                self.requested.extend(names);
            }
        }
        taps.iter().try_for_each(|tap| self.install_tap(tap))
    }

    fn install_tap(&mut self, tap_name: &str) -> Result<()> {
        let db = db::init_db()?;
        let is_gist = db::get_tap(&db, tap_name).is_some_and(|tap| tap.is_gist());
        let mut names: Vec<String> = if is_gist {
            // Gist skills are installed by `add`; only their dependencies can be missing.
            let installed = db::get_skills_from_tap(&db, tap_name);
            println!(
                "  {} {} ({} skills, gist — skipped)",
                "○".yellow(),
                tap_name,
                installed.len()
            );
            installed.into_iter().map(|(name, _)| name.clone()).collect()
        } else {
            let registry = get_tap_registry(&db, tap_name)
                .with_context(|| format!("Failed to get registry for tap '{tap_name}'"))?
                .with_context(|| {
                    format!("No cached registry for tap '{tap_name}'. Run 'skillshub tap update {tap_name}' first.")
                })?;
            if registry.skills.is_empty() {
                println!("No skills available in tap '{tap_name}'.");
                return Ok(());
            }
            println!(
                "{} Installing {} skills from '{}'",
                "=>".green().bold(),
                registry.skills.len(),
                tap_name
            );
            registry
                .skills
                .keys()
                .map(|skill| format!("{tap_name}/{skill}"))
                .collect()
        };
        names.sort();

        for name in names {
            // Installing a tap asks for each member, whatever first pulled it in.
            keep_as_requested(&name)?;
            // Reload: an earlier skill may have installed this one.
            if !is_gist && db::is_skill_installed(&db::init_db()?, &name) {
                println!("  {} {} (already installed)", "○".yellow(), name);
            }
            if let Err(err) = self.install(&name) {
                if is_interrupt(&err) {
                    return Err(err);
                }
                println!("  {} {} ({:#})", "✗".red(), name, err);
            }
        }
        Ok(())
    }

    /// Install `full_name` and everything it requires, dependencies first.
    /// Nothing is copied unless the whole walk and the name check succeed.
    fn install(&mut self, full_name: &str) -> Result<()> {
        let id = parse_id(full_name)?;
        let root = id.full_name();
        self.requested.insert(root.clone());

        let (db, plan) = self.plan(&id, full_name)?;
        for warning in &plan.warnings {
            println!("  {} {}", "!".yellow(), warning);
        }
        if plan.skills.iter().all(|skill| skill.installed) {
            return Ok(());
        }
        check_name_clashes(&db, &plan)?;
        if plan.has_dependencies() {
            print_plan(&root, &plan);
        }

        for skill in plan.skills.iter().filter(|skill| !skill.installed) {
            let name = skill.id.full_name();
            // Only the requested skill can carry an `@commit`.
            let spec = if name == root { full_name } else { &name };
            let mut result = install_skill_internal(spec, !self.requested.contains(&name));
            if plan.has_dependencies() {
                result = result.with_context(|| format!("Failed to install '{name}'"));
            }
            if result? {
                self.installed.push(name);
            }
        }
        Ok(())
    }

    /// Resolve `id`, adding missing taps until the walk is complete.
    fn plan(&mut self, id: &SkillId, full_name: &str) -> Result<(Database, DependencyPlan)> {
        loop {
            let db = db::init_db()?;
            let plan = resolve(&db, id)?;
            if SkillId::parse_commit(full_name).is_some() {
                reject_pin(&db, id)?;
            }
            if plan.missing_taps.is_empty() {
                return Ok((db, plan));
            }
            self.add_missing_taps(&plan.missing_taps, full_name)?;
        }
    }

    /// Ask once about `missing` and add them. Without a terminal, or when the
    /// answer is no, fail with the commands that would add them. A tap that
    /// could not be added fails at once from then on.
    fn add_missing_taps(&mut self, missing: &[MissingTap], full_name: &str) -> Result<()> {
        if let Some(cause) = missing.iter().find_map(|m| self.failed.get(&m.tap)) {
            bail!("'{full_name}' needs a tap that could not be added earlier in this run. {cause}");
        }
        let declined_before = missing.iter().any(|m| self.declined.contains(&m.tap));
        if let Some(confirm) = self.confirm.as_mut().filter(|_| !declined_before) {
            println!(
                "{} '{}' needs taps that are not configured:",
                "=>".yellow().bold(),
                full_name
            );
            for line in describe(missing) {
                println!("    {line}");
            }
            if confirm(missing)? {
                for m in missing {
                    let added = (self.add_tap)(&m.tap).with_context(|| format!("Failed to add tap '{}'", m.tap));
                    if let Err(err) = added {
                        self.failed.insert(m.tap.clone(), format!("{err:#}"));
                        return Err(err);
                    }
                }
                return Ok(());
            }
            self.declined.extend(missing.iter().map(|m| m.tap.clone()));
        }

        let commands: Vec<String> = missing.iter().map(|m| format!("skillshub tap add {}", m.tap)).collect();
        bail!(
            "'{full_name}' needs taps that are not configured:\n  {}\nAdd them, then install again:\n  {}\n  skillshub install {full_name}",
            describe(missing).join("\n  "),
            commands.join("\n  "),
        )
    }
}

/// Whether Ctrl-C was pressed at a prompt, which ends the whole command.
pub(crate) fn is_interrupt(err: &anyhow::Error) -> bool {
    matches!(err.downcast_ref(), Some(InquireError::OperationInterrupted))
}

/// Clear the dependency mark of `name`, if installed: the user asked for it.
fn keep_as_requested(name: &str) -> Result<()> {
    let mut db = db::init_db()?;
    if mark_requested(&mut db, name) {
        db::save_db(&db)?;
    }
    Ok(())
}

fn parse_id(full_name: &str) -> Result<SkillId> {
    SkillId::parse(full_name).with_context(|| format!("Invalid skill name '{full_name}'. Use format: tap/skill"))
}

/// Refuse an unsupported `@commit` before any dependency is copied.
fn reject_pin(db: &Database, id: &SkillId) -> Result<()> {
    if db.installed.contains_key(&id.full_name()) {
        return Ok(());
    }
    if db::get_tap(db, &id.tap).is_some_and(|tap| !tap.is_gist() && bundled_skill_source(tap, id).is_none()) {
        bail!(UNSUPPORTED_PIN);
    }
    Ok(())
}

fn describe(missing: &[MissingTap]) -> Vec<String> {
    missing
        .iter()
        .map(|m| {
            format!(
                "{0} (https://github.com/{0}), required by {1}",
                m.tap,
                m.required_by.join(", ")
            )
        })
        .collect()
}

fn print_plan(root: &str, plan: &DependencyPlan) {
    println!("{} '{}' and what it requires:", "=>".green().bold(), root);
    for skill in &plan.skills {
        let name = skill.id.full_name();
        let mut notes = Vec::new();
        if name == root {
            notes.push("requested".to_string());
        }
        if !skill.required_by.is_empty() {
            notes.push(format!("required by {}", skill.required_by.join(", ")));
        }
        if skill.installed {
            notes.push("already installed".to_string());
        }
        println!("    {} ({})", name, notes.join("; "));
    }
}

#[cfg(test)]
mod tests;
