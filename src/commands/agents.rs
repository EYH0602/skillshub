use anyhow::{Context, Result};
use colored::Colorize;
use std::collections::HashSet;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;
use tabled::{
    settings::{Padding, Style},
    Table,
};

use crate::agent::{agent_candidates, canonical_agent_name, discover_agents, known_agent_names, AgentInfo, AgentRow};
use crate::cli::AgentCommand;
use crate::paths::{display_path_with_tilde, get_skills_install_dir};
use crate::registry::db::{load_db, save_db};
use crate::registry::models::Database;

fn optional<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(None),
        Err(e) => Err(e),
    }
}

fn is_skill(path: &Path) -> io::Result<bool> {
    Ok(optional(fs::metadata(path.join("SKILL.md")))?.is_some_and(|m| m.is_file()))
}

// Old installations linked the whole store. Do not follow nested directory symlinks.
fn legacy_skill_count(root: &Path) -> io::Result<usize> {
    let mut count = 0;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            count += if is_skill(&entry.path())? {
                1
            } else {
                legacy_skill_count(&entry.path())?
            };
        }
    }
    Ok(count)
}

#[derive(Default)]
struct Counts {
    managed: usize,
    other: usize,
}

/// Inspect actual targets, not database names. A shared directory alias is not a managed link.
fn inspect(path: &Path, store: &Path) -> io::Result<Counts> {
    let mut counts = Counts::default();
    let Some(meta) = optional(fs::symlink_metadata(path))? else {
        return Ok(counts);
    };
    if meta.is_symlink() {
        if optional(path.canonicalize())?.as_deref() == Some(store) {
            counts.managed = legacy_skill_count(store)?;
        }
        return Ok(counts);
    }
    if !meta.is_dir() {
        return Ok(counts);
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            let Some(target) = optional(entry.path().canonicalize())? else {
                continue;
            };
            if !fs::metadata(&target)?.is_dir() {
                continue;
            }
            if target != store && target.starts_with(store) && is_skill(&target)? {
                counts.managed += 1;
                continue;
            }
        } else if !kind.is_dir() {
            continue;
        }
        counts.other += 1;
    }
    Ok(counts)
}

pub(super) fn reconcile(agent: &AgentInfo, store: &Path, linked: &mut HashSet<String>) {
    let path = agent.path.join(agent.skills_subdir);
    match inspect(&path, store) {
        Ok(counts) if counts.managed > 0 => {
            linked.insert(agent.name.to_owned());
        }
        Ok(_) => {
            linked.remove(agent.name);
        }
        Err(error) => eprintln!(
            "Warning: could not inspect {}; keeping previous status: {error}",
            path.display()
        ),
    }
}

fn refresh(db: &mut Database) -> Result<()> {
    let root = get_skills_install_dir()?;
    let store = optional(root.canonicalize())?.unwrap_or(root);
    let before = db.linked_agents.clone();
    let candidates = agent_candidates();
    db.linked_agents
        .retain(|name| candidates.iter().any(|a| a.name == name));
    for agent in &candidates {
        reconcile(agent, &store, &mut db.linked_agents);
    }
    if before != db.linked_agents {
        save_db(db)?;
    }
    for name in before.difference(&db.linked_agents) {
        println!("{name}: cleared linked status");
    }
    for name in db.linked_agents.difference(&before) {
        println!("{name}: linked");
    }
    println!("Refreshed agent status. {} linked.", db.linked_agents.len());
    Ok(())
}

fn set_ignored(db: &mut Database, input: &str, ignore: bool) -> Result<()> {
    let name = canonical_agent_name(input)
        .with_context(|| format!("Unknown agent: {input}. Expected one of: {}", known_agent_names()))?;
    let changed = if ignore {
        db.ignored_agents.insert(name.to_owned())
    } else {
        db.ignored_agents.remove(name)
    };
    if changed {
        save_db(db)?;
    }
    println!(
        "{name}: {}. Existing links unchanged.",
        if ignore { "ignored" } else { "not ignored" }
    );
    Ok(())
}

pub fn show_agents(all: bool, action: Option<AgentCommand>) -> Result<()> {
    let mut db = load_db()?;
    match action {
        Some(AgentCommand::Ignore { agent }) => return set_ignored(&mut db, &agent, true),
        Some(AgentCommand::Unignore { agent }) => return set_ignored(&mut db, &agent, false),
        Some(AgentCommand::Refresh) => return refresh(&mut db),
        None => {}
    }
    let store = get_skills_install_dir()?;
    let store = store.canonicalize().unwrap_or(store);
    let mut rows = Vec::new();
    for agent in discover_agents() {
        let ignored = db.ignored_agents.contains(agent.name);
        if ignored && !all {
            continue;
        }
        let path = agent.path.join(agent.skills_subdir);
        let linked = db.linked_agents.contains(agent.name);
        let status = if linked { "✓ linked" } else { "○ not linked" };
        let skills = if !linked {
            "-".to_string()
        } else {
            match inspect(&path, &store) {
                Ok(Counts { managed: 0, other: 0 }) => "0".to_string(),
                Ok(Counts { managed, other }) => format!("{} ({managed} managed, {other} other)", managed + other),
                Err(_) => "unknown".to_string(),
            }
        };
        rows.push(AgentRow {
            name: agent.name.to_owned(),
            status: if ignored {
                format!("ignored, {status}")
            } else {
                status.to_owned()
            },
            skills,
            path: display_path_with_tilde(&path),
        });
    }
    if all {
        let mut missing: Vec<_> = db
            .ignored_agents
            .iter()
            .filter(|name| !rows.iter().any(|row| row.name == **name))
            .collect();
        missing.sort();
        for name in missing {
            rows.push(AgentRow {
                name: name.clone(),
                status: "ignored, missing".into(),
                skills: "-".into(),
                path: "-".into(),
            });
        }
    }
    if rows.is_empty() {
        if db.ignored_agents.is_empty() {
            println!("No coding agents found.\n\nLooked for: {}", known_agent_names());
        } else {
            println!("No active agents found. Run skillshub agents --all to see ignored agents.");
        }
    } else {
        println!(
            "{}",
            Table::new(rows).with(Style::rounded()).with(Padding::new(1, 1, 0, 1))
        );
        println!(
            "\n{} Run {} to recheck link status",
            "Tip:".cyan(),
            "skillshub agents refresh".bold()
        );
    }
    Ok(())
}
