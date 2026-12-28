use anyhow::{Context, Result};
use chrono::Utc;
use colored::Colorize;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use tabled::{
    settings::{Padding, Style},
    Table, Tabled,
};
use walkdir::WalkDir;

use super::db::{self, DEFAULT_TAP_NAME};
use super::deps::{is_interrupt, report_dependencies, terminal_installer, warn_removal, Installer, MissingTap};
use super::duplicates::{copy_difference, copy_priority};
use super::git::{git_clone, local_git_dirs, pull_or_reclone};
use super::github::{
    discover_skills_from_repo, fetch_star_list_repos, is_gist_url, is_safe_skill_name, is_valid_repo_id,
    parse_github_url, parse_star_list_url,
};
use super::models::{Database, SkillEntry, SkillId, TapInfo, TapRegistry, TapSourceKind};
use super::skill::{install_all_from_tap, install_new_from_tap, install_taps_with, remove_installed_skill_files};
use crate::commands::link_to_agents;
use crate::paths::{
    canonical_managed_root, check_local_managed_dir, get_skills_install_dir, get_skillshub_home, get_tap_clone_dir,
    reject_managed_overlap,
};
use crate::skill::{parse_frontmatter, warn_invalid_frontmatter, warn_lenient_frontmatter};
use crate::util::truncate_string;

const TAP_URL_MAX_LEN: usize = 50;

/// Table row for displaying taps
#[derive(Tabled)]
pub struct TapRow {
    #[tabled(rename = "Name")]
    pub name: String,
    #[tabled(rename = "Source")]
    pub url: String,
    #[tabled(rename = "Skills")]
    pub skills_count: String,
    #[tabled(rename = "Default")]
    pub is_default: &'static str,
}

/// Add a new tap from a GitHub URL
pub fn add_tap(url: &str, branch: Option<&str>, install: bool) -> Result<()> {
    add_tap_then(url, branch, install.then_some(install_all_from_tap))
}

/// `add_tap`, handing the new tap's name to `install` to install its skills.
fn add_tap_then(url: &str, branch: Option<&str>, install: Option<impl FnOnce(&str) -> Result<()>>) -> Result<()> {
    let github_url = parse_github_url(url)?;
    let effective_branch = branch.or(github_url.branch.as_deref());
    let kind = if is_gist_url(url) {
        TapSourceKind::Gist
    } else {
        TapSourceKind::GitHub
    };
    add_tap_from_source(
        &github_url.tap_name(),
        github_url.base_url(),
        kind,
        effective_branch,
        install,
    )
}

/// Register a local Git repository without moving or using its working tree.
pub(crate) fn add_local_tap(path: &Path, name: &str, branch: Option<&str>, install: bool) -> Result<()> {
    if !is_valid_repo_id(name) {
        anyhow::bail!("Invalid tap ID '{name}'. Use owner/repo with letters, numbers, '.', '_' or '-'.");
    }
    let source = path
        .canonicalize()
        .with_context(|| format!("Could not resolve local Git source {}", path.display()))?;
    let managed = canonical_managed_root(&get_skillshub_home()?)?;
    reject_managed_overlap(&source, &managed)?;
    for git_dir in local_git_dirs(&source)? {
        reject_managed_overlap(&git_dir, &managed)?;
    }
    check_local_managed_dir(&get_tap_clone_dir(name)?, &source)?;
    check_local_managed_dir(&get_skills_install_dir()?.join(name), &source)?;
    let source = source.to_str().context("Local Git source path must be valid UTF-8")?;

    // The generic pre-command migration must not touch a rejected source.
    if super::migration::needs_migration()? {
        super::migration::migrate_old_installations()?;
    }
    let install = install.then_some(install_all_from_tap);
    add_tap_from_source(name, source.to_owned(), TapSourceKind::LocalGit, branch, install)
}

pub(crate) fn checked_tap_clone_dir(name: &str, tap: &TapInfo) -> Result<PathBuf> {
    let clone_dir = get_tap_clone_dir(name)?;
    if let Some(source) = tap.local_source_path() {
        check_local_managed_dir(&clone_dir, source)?;
    }
    Ok(clone_dir)
}

fn add_tap_from_source(
    tap_name: &str,
    source: String,
    kind: TapSourceKind,
    branch: Option<&str>,
    install: Option<impl FnOnce(&str) -> Result<()>>,
) -> Result<()> {
    let mut db = db::init_db()?;

    // Check if tap already exists
    if db.taps.contains_key(tap_name) {
        anyhow::bail!(
            "Tap '{}' already exists. Use 'skillshub tap remove {}' first.",
            tap_name,
            tap_name
        );
    }

    println!("{} Adding tap '{}' from {}", "=>".green().bold(), tap_name, source);

    let registry = if kind == TapSourceKind::Gist {
        println!("  {} Discovering skills...", "○".yellow());
        discover_skills_from_repo(&parse_github_url(&source)?, tap_name)
            .with_context(|| format!("Failed to discover skills from {}", source))?
    } else {
        let clone_dir = get_tap_clone_dir(tap_name)?;
        if kind == TapSourceKind::LocalGit {
            check_local_managed_dir(&clone_dir, Path::new(&source))?;
        }
        let parent = clone_dir.parent().context("Clone directory has no parent")?;
        if clone_dir.try_exists()? {
            if kind == TapSourceKind::LocalGit {
                anyhow::bail!("Tap clone directory already exists: {}", clone_dir.display());
            }
            std::fs::remove_dir_all(&clone_dir)?;
        }
        std::fs::create_dir_all(parent)?;

        // Discover before placing a local clone in the cache. An invalid
        // source or branch must not leave behind a destination that blocks re-add.
        let staging = if kind == TapSourceKind::LocalGit {
            Some(tempfile::tempdir_in(parent)?)
        } else {
            None
        };
        let staged_clone = staging.as_ref().map(|dir| dir.path().join("clone"));
        let dest = staged_clone.as_deref().unwrap_or(&clone_dir);
        println!("  {} Cloning repository...", "○".yellow());
        git_clone(&source, dest, branch).with_context(|| format!("Failed to clone {}", source))?;

        println!("  {} Discovering skills...", "○".yellow());
        let registry = discover_skills_from_local(dest, tap_name)
            .with_context(|| format!("Failed to discover skills from {}", source))?;
        if let Some(staged_clone) = staged_clone {
            std::fs::rename(staged_clone, clone_dir)?;
        }
        registry
    };

    let tap_info = TapInfo {
        url: source,
        source_kind: Some(kind),
        skills_path: "skills".to_string(),
        updated_at: Some(Utc::now()),
        is_default: false,
        cached_registry: Some(registry),
        branch: branch.map(str::to_owned),
    };

    db::add_tap(&mut db, tap_name, tap_info);
    db::save_db(&db)?;

    let registry = db.taps[tap_name]
        .cached_registry
        .as_ref()
        .expect("registry was just saved");
    println!(
        "  {} Added tap '{}' with {} skills",
        "✓".green(),
        tap_name,
        registry.skills.len()
    );

    // Show available skills (only if not installing)
    if install.is_none() && !registry.skills.is_empty() {
        println!("\n  Available skills:");
        for (name, entry) in registry.skills.iter().take(10) {
            let desc = entry.description.as_deref().unwrap_or("No description");
            println!("    {} {}/{} - {}", "•".cyan(), tap_name, name, desc);
        }
        if registry.skills.len() > 10 {
            println!("    {} ... and {} more", "•".cyan(), registry.skills.len() - 10);
        }
    }

    // Install all skills if requested
    if let Some(install) = install.filter(|_| !registry.skills.is_empty()) {
        println!();
        install(tap_name)?;
    }

    Ok(())
}

/// Remove a tap, optionally keeping its installed skills
pub fn remove_tap(name: &str, keep_skills: bool) -> Result<()> {
    let mut removed = Vec::new();
    let result = remove_tap_and_record(name, keep_skills, &mut removed);
    // Once for the whole set, including what went before a failure.
    if !removed.is_empty() {
        warn_removal(&db::load_db()?, &removed)?;
    }
    result
}

/// `remove_tap` with its skills, for a caller that has already shown what that breaks.
pub(crate) fn remove_tap_already_warned(name: &str) -> Result<()> {
    remove_tap_and_record(name, false, &mut Vec::new())
}

/// Remove a tap, adding each skill it uninstalls to `removed`.
fn remove_tap_and_record(name: &str, keep_skills: bool, removed: &mut Vec<String>) -> Result<()> {
    let mut db = db::init_db()?;

    // Check if tap exists
    let tap = db::get_tap(&db, name).with_context(|| format!("Tap '{}' not found", name))?;

    // Prevent removing default tap
    if tap.is_default {
        anyhow::bail!("Cannot remove the default tap '{}'", name);
    }

    // Check the cache path before removing skills or changing the database.
    let clone_dir = if tap.is_gist() {
        None
    } else {
        Some(checked_tap_clone_dir(name, tap)?)
    };

    // Handle installed skills from this tap
    let installed_from_tap = db::get_skills_from_tap(&db, name);
    if !installed_from_tap.is_empty() {
        let skill_names: Vec<String> = installed_from_tap.iter().map(|(n, _)| (*n).clone()).collect();

        if keep_skills {
            println!(
                "  {} {} skill(s) kept but can no longer be updated (tap removed):",
                "!".yellow().bold(),
                skill_names.len()
            );
            for full_name in &skill_names {
                println!("      {}", full_name);
            }
        } else {
            println!(
                "{} Uninstalling {} skill(s) from tap '{}'",
                "=>".green().bold(),
                skill_names.len(),
                name
            );

            let install_dir = get_skills_install_dir()?;
            for full_name in &skill_names {
                let skill_id = SkillId::parse(full_name)
                    .with_context(|| format!("Invalid skill name '{}'. Use format: tap/skill", full_name))?;
                remove_installed_skill_files(&mut db, &install_dir, &skill_id)?;
                // Saved one at a time, so that a failure loses no earlier removal.
                db::save_db(&db)?;
                println!("{} Uninstalled '{}'", "✓".green(), full_name);
                removed.push(full_name.clone());
            }
        }
    }

    db::remove_tap(&mut db, name);
    db::save_db(&db)?;

    // Clean up local clone directory
    if let Some(clone_dir) = clone_dir {
        if clone_dir.exists() {
            if let Err(e) = std::fs::remove_dir_all(&clone_dir) {
                eprintln!("  {} Failed to remove clone directory: {}", "!".yellow(), e);
            }
        }
        // Clean up empty parent directory (owner dir)
        if let Some(parent) = clone_dir.parent() {
            if parent.exists() {
                if let Ok(mut entries) = parent.read_dir() {
                    if entries.next().is_none() {
                        let _ = std::fs::remove_dir(parent);
                    }
                }
            }
        }
    }

    println!("{} Removed tap '{}'", "✓".green(), name);

    Ok(())
}

/// Summary of a configured tap for interactive pickers.
pub struct TapSummary {
    pub name: String,
    pub is_default: bool,
    pub installed_count: usize,
    pub available_count: Option<usize>,
}

impl TapSummary {
    /// Display label for a tap picker row: `name (default) — installed/available`.
    pub fn picker_label(&self) -> String {
        let default_marker = if self.is_default { " (default)" } else { "" };
        format!(
            "{}{} — {}",
            self.name,
            default_marker,
            format_skills_count(self.installed_count, self.available_count)
        )
    }
}

/// Summaries of all configured taps, default tap first then alphabetical.
pub fn list_tap_summaries(db: &Database) -> Vec<TapSummary> {
    let mut summaries: Vec<TapSummary> = db
        .taps
        .keys()
        .map(|name| TapSummary {
            name: name.clone(),
            is_default: db.taps[name].is_default,
            installed_count: count_installed_skills(db, name),
            available_count: get_tap_registry(db, name)
                .ok()
                .and_then(|opt| opt)
                .map(|registry| registry.skills.len()),
        })
        .collect();

    summaries.sort_by(|a, b| match (a.is_default, b.is_default) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.name.cmp(&b.name),
    });

    summaries
}

/// List all configured taps
pub fn list_taps() -> Result<()> {
    let db = db::init_db()?;

    if db.taps.is_empty() {
        println!("No taps configured.");
        return Ok(());
    }

    let summaries = list_tap_summaries(&db);

    let mut rows: Vec<TapRow> = Vec::new();

    for summary in &summaries {
        let tap = &db.taps[&summary.name];
        let skills_count = format_skills_count(summary.installed_count, summary.available_count);

        let display_url = match &tap.branch {
            Some(branch) => {
                let annotated = format!("{} [{}]", tap.url, branch);
                truncate_string(&annotated, TAP_URL_MAX_LEN)
            }
            None => truncate_string(&tap.url, TAP_URL_MAX_LEN),
        };

        rows.push(TapRow {
            name: summary.name.clone(),
            url: display_url,
            skills_count,
            is_default: if summary.is_default { "✓" } else { "" },
        });
    }

    let table = Table::new(rows)
        .with(Style::rounded())
        .with(Padding::new(1, 1, 0, 1))
        .to_string();

    println!("{}", table);
    println!();
    println!("{} taps configured", db.taps.len());

    Ok(())
}

/// Update tap registries (fetch latest from remote)
pub fn update_tap(name: Option<&str>, prune: bool, install_new: bool) -> Result<()> {
    let mut db = db::init_db()?;
    let install_dir = get_skills_install_dir()?;

    let taps_to_update: Vec<String> = match name {
        Some(n) => {
            if !db.taps.contains_key(n) {
                anyhow::bail!("Tap '{}' not found", n);
            }
            vec![n.to_string()]
        }
        None => db.taps.keys().cloned().collect(),
    };

    let mut added = Vec::new();
    let mut pruned = Vec::new();
    for tap_name in taps_to_update {
        let tap = db.taps.get_mut(&tap_name).unwrap();

        // Skip synthetic gist taps — they have no backing repository to update from
        if tap.is_gist() {
            let count = count_installed_skills(&db, &tap_name);
            println!("  {} {} ({} skills, gist)", "✓".green(), tap_name, count);
            continue;
        }

        print!("  {} Updating {}...", "○".yellow(), tap_name);

        match update_single_tap(&tap_name, tap) {
            Ok(result) => {
                println!("\r  {} {} ({} skills)", "✓".green(), tap_name, result.total);

                if !result.new_skills.is_empty() {
                    println!("    {} new:", "+".green());
                    for skill in &result.new_skills {
                        println!("      {} {}/{}", "+".green(), tap_name, skill);
                    }
                }

                if !result.removed_skills.is_empty() {
                    println!("    {} removed:", "-".red());
                    for skill in &result.removed_skills {
                        println!("      {} {}/{}", "-".red(), tap_name, skill);
                    }
                }

                // Orphaned installed skills: those currently installed from this
                // tap that are absent from the freshly-fetched registry. Derived
                // from current membership rather than the diff baseline, so the
                // "re-run with --prune" hint still detects them after a plain
                // (non-prune) update has already refreshed the cache.
                let registry = db.taps[&tap_name].cached_registry.as_ref().unwrap();
                let orphaned = orphaned_installed_skills(&db, &tap_name, registry);

                if !orphaned.is_empty() {
                    if prune {
                        println!("    {} pruned installed skill(s) no longer in tap:", "-".red());
                        for skill in &orphaned {
                            let skill_id = SkillId {
                                tap: tap_name.clone(),
                                skill: skill.clone(),
                            };
                            match remove_installed_skill_files(&mut db, &install_dir, &skill_id) {
                                Ok(()) => {
                                    println!("      {} {}/{}", "-".red(), tap_name, skill);
                                    pruned.push(skill_id.full_name());
                                }
                                Err(e) => {
                                    println!("      {} failed to prune {}/{}: {}", "✗".red(), tap_name, skill, e)
                                }
                            }
                        }
                    } else {
                        println!(
                            "\n    {} {} installed skill(s) no longer in tap:",
                            "!".yellow().bold(),
                            orphaned.len()
                        );
                        for skill in &orphaned {
                            println!("      skillshub uninstall {}/{}", tap_name, skill);
                        }
                        println!("      (or re-run with --prune to remove them automatically)");
                    }
                }

                if install_new {
                    if !result.has_baseline {
                        println!(
                            "    {} No cached baseline for '{}'; no skills installed.",
                            "!".yellow(),
                            tap_name
                        );
                    } else {
                        added.extend(install_new_from_tap(
                            &mut db,
                            &install_dir,
                            &tap_name,
                            &result.clone_dir,
                            &result.new_skills,
                        ));
                    }
                }
            }
            Err(e) => {
                println!("\r  {} {} ({:#})", "✗".red(), tap_name, e);
            }
        }
    }

    db::save_db(&db)?;
    let linked = if added.is_empty() { Ok(()) } else { link_to_agents() };

    warn_removal(&db, &pruned)?;
    report_dependencies(&db, &added, &added, &pruned)?;

    linked
}

/// Result of updating a single tap, describing what changed
struct TapUpdateResult {
    /// Total number of skills in the updated registry
    total: usize,
    /// Skills newly added to the tap since last update
    new_skills: Vec<String>,
    /// Skills removed from the tap since last update
    removed_skills: Vec<String>,
    /// Whether the tap had a cached registry before this update
    has_baseline: bool,
    /// Clone used to discover the refreshed registry
    clone_dir: PathBuf,
}

/// Ensure a fresh clone of the tap exists at its configured branch, cloning
/// if there is no local copy yet and pulling otherwise.
pub(super) fn ensure_fresh_clone(name: &str, tap: &TapInfo) -> Result<PathBuf> {
    let clone_dir = checked_tap_clone_dir(name, tap)?;
    if clone_dir.try_exists()? {
        pull_or_reclone(&clone_dir, &tap.url, tap.branch.as_deref())
            .with_context(|| format!("Failed to pull updates for {}", name))?;
    } else {
        if let Some(parent) = clone_dir.parent() {
            std::fs::create_dir_all(parent)?;
        }
        git_clone(&tap.url, &clone_dir, tap.branch.as_deref())
            .with_context(|| format!("Failed to clone {}", tap.url))?;
    }
    Ok(clone_dir)
}

/// Refresh a Git tap before checking its current skill membership.
pub(super) fn refresh_git_tap(name: &str, tap: &TapInfo) -> Result<(PathBuf, TapRegistry)> {
    let clone_dir = ensure_fresh_clone(name, tap)?;
    let registry = discover_skills_from_local(&clone_dir, name).context("Failed to scan clone")?;
    Ok((clone_dir, registry))
}

/// Update a single tap, refresh cache, and return what changed
fn update_single_tap(name: &str, tap: &mut TapInfo) -> Result<TapUpdateResult> {
    let (clone_dir, registry) = refresh_git_tap(name, tap)?;
    let has_baseline = tap.cached_registry.is_some();
    let (new_skills, removed_skills) = diff_registries(tap.cached_registry.as_ref(), &registry);
    let total = registry.skills.len();
    tap.cached_registry = Some(registry);
    tap.updated_at = Some(Utc::now());

    Ok(TapUpdateResult {
        total,
        new_skills,
        removed_skills,
        has_baseline,
        clone_dir,
    })
}

fn diff_registries(old: Option<&TapRegistry>, current: &TapRegistry) -> (Vec<String>, Vec<String>) {
    // A missing cache is not an empty registry; there is nothing to compare.
    let Some(old) = old else {
        return (Vec::new(), Vec::new());
    };

    let mut added: Vec<_> = current
        .skills
        .keys()
        .filter(|name| !old.skills.contains_key(*name))
        .cloned()
        .collect();
    let mut removed: Vec<_> = old
        .skills
        .keys()
        .filter(|name| !current.skills.contains_key(*name))
        .cloned()
        .collect();
    added.sort();
    removed.sort();
    (added, removed)
}

/// Count installed skills for a given tap
fn count_installed_skills(db: &Database, tap_name: &str) -> usize {
    db::get_skills_from_tap(db, tap_name).len()
}

/// Installed skills of `tap_name` that are absent from `current_skills` (the
/// freshly-fetched registry). Membership-based, so it stays correct across
/// re-runs — unlike a diff against a baseline the update itself overwrites, it
/// still reports orphans after a non-prune update has refreshed the cache.
fn orphaned_installed_skills(db: &Database, tap_name: &str, current: &TapRegistry) -> Vec<String> {
    let mut orphaned: Vec<String> = db::get_skills_from_tap(db, tap_name)
        .into_iter()
        .filter(|(_, skill)| !current.skills.contains_key(&skill.skill))
        .map(|(_, skill)| skill.skill.clone())
        .collect();
    orphaned.sort();
    orphaned
}

/// Format installed/available skill counts for display.
///
/// When the installed count exceeds the available count the cache is likely
/// stale (the remote tap has had skills removed since the last `tap update`).
/// In that case we show "?" for the available count rather than an impossible
/// "installed > available" display such as "2/1".
fn format_skills_count(installed: usize, available: Option<usize>) -> String {
    let available_display = match available {
        // Cache is stale or count is inconsistent — show "?" so the user
        // knows to run `skillshub tap update` to refresh the registry.
        Some(count) if installed > count => "?".to_string(),
        Some(count) => count.to_string(),
        None => "?".to_string(),
    };
    format!("{}/{}", installed, available_display)
}

/// Get the registry for a tap (uses cache only, never fetches from remote).
///
/// If the cache is empty, falls back to local bundled skills for the default tap,
/// or returns `None` for non-default taps. Use `tap update` to populate the cache.
pub fn get_tap_registry(db: &Database, tap_name: &str) -> Result<Option<TapRegistry>> {
    let tap = db::get_tap(db, tap_name).with_context(|| format!("Tap '{}' not found", tap_name))?;

    // Return cached registry if available
    if let Some(ref registry) = tap.cached_registry {
        return Ok(Some(registry.clone()));
    }

    // No cache available — use local bundled skills for the default tap,
    // return None for non-default taps (user should run `tap update`)
    if tap.is_default {
        return Ok(Some(generate_local_registry()?));
    }

    Ok(None)
}

/// Generate a registry from local/bundled skills
pub fn generate_local_registry() -> Result<TapRegistry> {
    use crate::paths::get_embedded_skills_dir;
    use crate::skill::discover_skills;
    use std::collections::HashMap;

    use super::models::SkillEntry;

    let skills_dir = get_embedded_skills_dir()?;
    let skills = discover_skills(&skills_dir)?;

    let mut skill_entries = HashMap::new();
    for skill in skills {
        skill_entries.insert(
            skill.name.clone(),
            SkillEntry {
                path: format!("skills/{}", skill.name),
                description: Some(skill.description),
                homepage: None,
            },
        );
    }

    Ok(TapRegistry {
        name: DEFAULT_TAP_NAME.to_string(),
        description: Some("Default skillshub tap with bundled skills".to_string()),
        skills: skill_entries,
    })
}

/// Import taps from a GitHub star list URL
///
/// Parses the star list URL, fetches all repositories from it, and adds
/// each one as a tap. Skips repos already added as taps.
pub fn import_star_list(url: &str, install: bool) -> Result<()> {
    let (username, list_name) = parse_star_list_url(url)?;

    println!(
        "{} Fetching star list '{}' from user '{}'...",
        "=>".green().bold(),
        list_name,
        username
    );

    let repos = fetch_star_list_repos(&username, &list_name)?;
    let configured = db::init_db()?.taps;

    if repos.is_empty() {
        println!("  {} No repositories found in star list '{}'", "!".yellow(), list_name);
        return Ok(());
    }

    println!("  {} Found {} repositories", "✓".green(), repos.len());

    add_star_repos(&repos, &configured, install, &mut terminal_installer())
}

/// Add each repository of a star list as a tap. `configured` holds the taps that
/// existed before the run. One installer serves the whole run, so that a tap is
/// asked about only once.
pub(super) fn add_star_repos<C, A>(
    repos: &[String],
    configured: &HashMap<String, TapInfo>,
    install: bool,
    installer: &mut Installer<C, A>,
) -> Result<()>
where
    C: FnMut(&[MissingTap]) -> Result<bool>,
    A: FnMut(&str) -> Result<()>,
{
    let mut added = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;

    for repo in repos {
        // Reload DB each iteration since add_tap() modifies it internally
        let db = db::init_db()?;
        let exists = db.taps.contains_key(repo);
        // A tap added during this run, as a dependency, still needs its install.
        if exists && (configured.contains_key(repo) || !install) {
            println!("  {} {} (already added)", "–".dimmed(), repo);
            skipped += 1;
            continue;
        }

        println!();
        let mut install_repo = |tap: &str| install_taps_with(installer, &[tap.to_string()]);
        let result = if exists {
            install_repo(repo)
        } else {
            add_tap_then(repo, None, install.then_some(install_repo))
        };
        match result {
            Ok(()) => {
                added += 1;
            }
            Err(e) if is_interrupt(&e) => return Err(e),
            Err(e) => {
                eprintln!("  {} Failed to add {}: {}", "✗".red(), repo, e);
                failed += 1;
            }
        }
    }

    println!();
    println!(
        "{} Star list import complete: {} added, {} skipped, {} failed",
        "=>".green().bold(),
        added,
        skipped,
        failed
    );

    Ok(())
}

/// Discover skills by walking a local clone directory for SKILL.md files.
///
/// A walk that completes but finds no valid skills is an error here: update
/// flows treat any registry as authoritative upstream state, and silently
/// accepting an empty registry would let them prune every installed skill of
/// the tap. Use [`walk_local_skills`] when an empty result is meaningful
/// (e.g. the prune command distinguishes a confirmed empty tap from an
/// interrupted scan).
pub(crate) fn discover_skills_from_local(clone_dir: &Path, tap_name: &str) -> Result<TapRegistry> {
    let skills = walk_local_skills(clone_dir, tap_name)?;

    if skills.is_empty() {
        anyhow::bail!("No skills found in local clone (no valid SKILL.md files detected)");
    }

    Ok(TapRegistry {
        name: tap_name.to_string(),
        description: Some(format!("Skills from {}", tap_name)),
        skills,
    })
}

/// Describe a duplicate skill name within a tap.
///
/// `kept_dir` and `skipped_dir` are relative to the tap root; an empty
/// directory is the root itself, shown as plain `SKILL.md`. `reason` says why
/// the copies are not interchangeable.
fn duplicate_skill_message(tap_name: &str, name: &str, kept_dir: &str, skipped_dir: &str, reason: &str) -> String {
    format!(
        "Duplicate skill name '{}' in tap '{}': kept {}, skipped {} ({})",
        name,
        tap_name,
        Path::new(kept_dir).join("SKILL.md").display(),
        Path::new(skipped_dir).join("SKILL.md").display(),
        reason
    )
}

/// Walk a local tap clone and collect skill entries from valid SKILL.md files.
///
/// `Ok(map)` means the walk completed; an empty map is therefore a confirmed
/// empty source (the tap genuinely has no skills right now). `Err` means the
/// scan was interrupted — a directory could not be read mid-walk or a
/// SKILL.md file could not be read — so absence of a skill name proves
/// nothing and must not authorize deletions.
///
/// When several files declare one skill name, the copy that comes first in
/// [`copy_priority`] order is used. The others are dropped silently if they are
/// interchangeable with it and reported otherwise.
///
/// `tap_name` is only used to identify the tap in warnings.
pub(super) fn walk_local_skills(clone_dir: &Path, tap_name: &str) -> Result<HashMap<String, SkillEntry>> {
    let mut copies: BTreeMap<String, Vec<SkillEntry>> = BTreeMap::new();
    let skip_dirs = [
        ".git",
        "node_modules",
        "target",
        "test",
        "tests",
        "examples",
        "fixtures",
        "vendor",
        "benchmark",
    ];

    for entry in WalkDir::new(clone_dir).into_iter().filter_entry(|e| {
        // Never skip the root directory itself (depth 0)
        if e.depth() == 0 {
            return true;
        }
        let name = e.file_name().to_string_lossy();
        !(e.file_type().is_dir() && (name.starts_with('.') || skip_dirs.contains(&name.as_ref())))
    }) {
        let entry = entry.with_context(|| format!("Failed to scan {}", clone_dir.display()))?;
        if entry.file_name() == "SKILL.md" && entry.file_type().is_file() {
            let content = std::fs::read_to_string(entry.path())
                .with_context(|| format!("Failed to read {}", entry.path().display()))?;
            let rel_path = entry.path().strip_prefix(clone_dir).unwrap_or(entry.path());
            match parse_frontmatter(&content) {
                Ok(parsed) => {
                    let name = parsed.metadata.name;
                    let description = parsed.metadata.description;

                    // Reject names with path traversal sequences
                    if !is_safe_skill_name(&name) {
                        eprintln!(
                            "  {} Skipping {}: unsafe skill name '{}'",
                            "!".yellow(),
                            rel_path.display(),
                            name
                        );
                        continue;
                    }

                    if let Some(reason) = &parsed.lenient_reason {
                        warn_lenient_frontmatter(&rel_path.display().to_string(), reason);
                    }

                    let skill_path = entry
                        .path()
                        .parent()
                        .and_then(|p| p.strip_prefix(clone_dir).ok())
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_default();

                    copies.entry(name).or_default().push(SkillEntry {
                        path: skill_path,
                        description,
                        homepage: None,
                    });
                }
                Err(err) => warn_invalid_frontmatter(&rel_path.display().to_string(), &err),
            }
        }
    }

    let mut skills = HashMap::new();
    for (name, mut entries) in copies {
        entries.sort_by_cached_key(|entry| copy_priority(&name, &entry.path));
        let mut entries = entries.into_iter();
        let Some(kept) = entries.next() else { continue };
        for skipped in entries {
            if let Some(reason) = copy_difference(clone_dir, &kept.path, &skipped.path) {
                eprintln!(
                    "  {} {}",
                    "!".yellow(),
                    duplicate_skill_message(tap_name, &name, &kept.path, &skipped.path, &reason)
                );
            }
        }
        skills.insert(name, kept);
    }

    Ok(skills)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::models::InstalledSkill;
    use chrono::Utc;
    use serial_test::serial;

    #[test]
    fn test_truncate_url_short() {
        assert_eq!(
            truncate_string("https://short.url", TAP_URL_MAX_LEN),
            "https://short.url"
        );
    }

    #[test]
    fn test_truncate_url_long() {
        let long_url = "https://github.com/very/long/path/to/repository/that/exceeds/limit";
        let truncated = truncate_string(long_url, 30);
        assert!(truncated.len() <= 30);
        assert!(truncated.ends_with("..."));
    }

    #[test]
    fn test_format_skills_count_known() {
        assert_eq!(format_skills_count(2, Some(10)), "2/10");
    }

    #[test]
    fn test_format_skills_count_unknown() {
        assert_eq!(format_skills_count(1, None), "1/?");
    }

    #[test]
    fn test_format_skills_count_inconsistent() {
        // installed > available means the cache is stale — show "?" for available
        assert_eq!(format_skills_count(2, Some(1)), "2/?");
        assert_eq!(format_skills_count(17, Some(15)), "17/?");
    }

    #[test]
    fn test_format_skills_count_equal() {
        // installed == available is fine
        assert_eq!(format_skills_count(5, Some(5)), "5/5");
    }

    #[test]
    fn test_format_skills_count_zero_installed() {
        assert_eq!(format_skills_count(0, Some(3)), "0/3");
        assert_eq!(format_skills_count(0, None), "0/?");
    }

    #[test]
    fn test_count_installed_skills() {
        let mut db = Database::default();
        db.installed.insert(
            "tap1/skill1".to_string(),
            InstalledSkill {
                tap: "tap1".to_string(),
                skill: "skill1".to_string(),
                commit: None,
                installed_at: Utc::now(),
                source_url: None,
                source_path: None,
                gist_updated_at: None,
                installed_as_dependency: false,
            },
        );
        db.installed.insert(
            "tap1/skill2".to_string(),
            InstalledSkill {
                tap: "tap1".to_string(),
                skill: "skill2".to_string(),
                commit: None,
                installed_at: Utc::now(),
                source_url: None,
                source_path: None,
                gist_updated_at: None,
                installed_as_dependency: false,
            },
        );
        db.installed.insert(
            "tap2/skill1".to_string(),
            InstalledSkill {
                tap: "tap2".to_string(),
                skill: "skill1".to_string(),
                commit: None,
                installed_at: Utc::now(),
                source_url: None,
                source_path: None,
                gist_updated_at: None,
                installed_as_dependency: false,
            },
        );

        assert_eq!(count_installed_skills(&db, "tap1"), 2);
        assert_eq!(count_installed_skills(&db, "tap2"), 1);
        assert_eq!(count_installed_skills(&db, "missing"), 0);
    }

    /// Helper to build a TapRegistry with the given skill names
    fn make_registry(name: &str, skill_names: &[&str]) -> TapRegistry {
        use crate::registry::models::SkillEntry;
        let mut skills = std::collections::HashMap::new();
        for &s in skill_names {
            skills.insert(
                s.to_string(),
                SkillEntry {
                    path: format!("skills/{}", s),
                    description: Some(format!("{} skill", s)),
                    homepage: None,
                },
            );
        }
        TapRegistry {
            name: name.to_string(),
            description: None,
            skills,
        }
    }

    /// Helper to build a TapInfo with a cached registry of the given skill names
    fn make_tap_info(is_default: bool, skill_names: &[&str]) -> TapInfo {
        TapInfo {
            url: "https://github.com/test/tap".to_string(),
            source_kind: None,
            skills_path: "skills".to_string(),
            updated_at: None,
            is_default,
            cached_registry: Some(make_registry("test/tap", skill_names)),
            branch: None,
        }
    }

    #[test]
    fn test_list_tap_summaries_default_first_then_alphabetical() {
        let mut db = Database::default();
        db.taps.insert("zebra/tap".to_string(), make_tap_info(false, &["a"]));
        db.taps.insert("apple/tap".to_string(), make_tap_info(false, &["a"]));
        db.taps
            .insert(DEFAULT_TAP_NAME.to_string(), make_tap_info(true, &["a", "b"]));

        insert_installed(&mut db, "zebra/tap", "a");
        insert_installed(&mut db, DEFAULT_TAP_NAME, "a");
        insert_installed(&mut db, DEFAULT_TAP_NAME, "b");

        let summaries = list_tap_summaries(&db);
        let names: Vec<&str> = summaries.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec![DEFAULT_TAP_NAME, "apple/tap", "zebra/tap"]);

        let default = &summaries[0];
        assert!(default.is_default);
        assert_eq!(default.installed_count, 2);
        assert_eq!(default.available_count, Some(2));

        let zebra = &summaries[2];
        assert!(!zebra.is_default);
        assert_eq!(zebra.installed_count, 1);
        assert_eq!(zebra.available_count, Some(1));
    }

    #[test]
    fn test_list_tap_summaries_empty() {
        let db = Database::default();
        assert!(list_tap_summaries(&db).is_empty());
    }

    #[test]
    fn test_tap_summary_picker_label() {
        let summary = TapSummary {
            name: "owner/repo".to_string(),
            is_default: true,
            installed_count: 2,
            available_count: Some(5),
        };
        assert_eq!(summary.picker_label(), "owner/repo (default) — 2/5");

        let plain = TapSummary {
            name: "owner/repo".to_string(),
            is_default: false,
            installed_count: 0,
            available_count: None,
        };
        assert_eq!(plain.picker_label(), "owner/repo — 0/?");
    }

    #[test]
    fn test_tap_update_detects_new_skills() {
        let old_registry = make_registry("test/tap", &["alpha", "beta"]);
        let new_registry = make_registry("test/tap", &["alpha", "beta", "gamma"]);

        let (added, removed) = diff_registries(Some(&old_registry), &new_registry);

        assert_eq!(added, vec!["gamma".to_string()]);
        assert!(removed.is_empty());
    }

    #[test]
    fn test_tap_update_detects_removed_skills() {
        let old_registry = make_registry("test/tap", &["alpha", "beta", "gamma"]);
        let new_registry = make_registry("test/tap", &["alpha"]);

        let (added, removed) = diff_registries(Some(&old_registry), &new_registry);
        assert!(added.is_empty());
        assert_eq!(removed, vec!["beta".to_string(), "gamma".to_string()]);
    }

    #[test]
    fn test_tap_update_detects_removed_installed_skills() {
        let old_registry = make_registry("test/tap", &["alpha", "beta"]);
        let new_registry = make_registry("test/tap", &["alpha"]);

        let mut db = Database::default();
        insert_installed(&mut db, "test/tap", "beta");
        let (_, removed) = diff_registries(Some(&old_registry), &new_registry);
        let removed_installed = orphaned_installed_skills(&db, "test/tap", &new_registry);

        assert_eq!(removed, vec!["beta".to_string()]);
        assert_eq!(removed_installed, vec!["beta".to_string()]);
    }

    /// Insert an installed skill into `db` under `tap`/`skill`.
    fn insert_installed(db: &mut Database, tap: &str, skill: &str) {
        db.installed.insert(
            format!("{}/{}", tap, skill),
            InstalledSkill {
                tap: tap.to_string(),
                skill: skill.to_string(),
                commit: None,
                installed_at: Utc::now(),
                source_url: None,
                source_path: None,
                gist_updated_at: None,
                installed_as_dependency: false,
            },
        );
    }

    /// Orphan detection reports installed skills absent from the current registry.
    #[test]
    fn test_orphaned_installed_skills_detects_absent() {
        let mut db = Database::default();
        insert_installed(&mut db, "test/tap", "alpha");
        insert_installed(&mut db, "test/tap", "beta");

        let current = make_registry("test/tap", &["alpha"]);
        assert_eq!(
            orphaned_installed_skills(&db, "test/tap", &current),
            vec!["beta".to_string()]
        );
    }

    /// Nothing is orphaned when every installed skill is still in the registry.
    #[test]
    fn test_orphaned_installed_skills_none_when_all_present() {
        let mut db = Database::default();
        insert_installed(&mut db, "test/tap", "alpha");
        insert_installed(&mut db, "test/tap", "beta");

        let current = make_registry("test/tap", &["alpha", "beta"]);
        assert!(orphaned_installed_skills(&db, "test/tap", &current).is_empty());
    }

    /// Orphan detection is scoped to the given tap — skills from other taps are ignored.
    #[test]
    fn test_orphaned_installed_skills_scoped_to_tap() {
        let mut db = Database::default();
        insert_installed(&mut db, "test/tap", "beta");
        insert_installed(&mut db, "other/tap", "beta");

        let current = make_registry("test/tap", &[]);
        // Only the target tap's orphan is reported.
        assert_eq!(
            orphaned_installed_skills(&db, "test/tap", &current),
            vec!["beta".to_string()]
        );
    }

    /// Regression for the diff-baseline no-op: orphan detection is membership-based,
    /// so it still fires on a `--prune` re-run after a plain `tap update` has already
    /// refreshed the cache to match the new registry. The helper reads only the
    /// installed set and the current registry — never a diff baseline — so a stale-vs-
    /// fresh comparison is irrelevant.
    #[test]
    fn test_orphaned_installed_skills_detected_after_cache_refresh() {
        let mut db = Database::default();
        insert_installed(&mut db, "test/tap", "alpha");
        insert_installed(&mut db, "test/tap", "beta");

        // Simulates the re-run: the registry (cache already overwritten by the prior
        // non-prune update) no longer lists `beta`, yet `beta` is still installed.
        let current = make_registry("test/tap", &["alpha"]);
        assert_eq!(
            orphaned_installed_skills(&db, "test/tap", &current),
            vec!["beta".to_string()],
            "orphan must be detected on prune re-run despite the cache already matching the new registry"
        );
    }

    /// The prune helper (used by `tap update --prune`) removes only the targeted
    /// orphan's files and db entry, leaving sibling skills in the same tap intact.
    #[test]
    #[serial]
    fn test_prune_removes_orphan_and_keeps_siblings() {
        use std::fs;
        use tempfile::TempDir;

        let temp = TempDir::new().unwrap();
        let home = temp.path().join("home");
        let skillshub_home = home.join(".skillshub");
        let skills_dir = skillshub_home.join("skills");
        let beta_dir = skills_dir.join("test-user/test-repo").join("beta");
        let alpha_dir = skills_dir.join("test-user/test-repo").join("alpha");
        fs::create_dir_all(&beta_dir).unwrap();
        fs::create_dir_all(&alpha_dir).unwrap();
        fs::create_dir_all(&skillshub_home).unwrap();

        let _guard = TestHomeGuard::set(&home);

        let mut db = Database::default();
        for skill in ["alpha", "beta"] {
            db.installed.insert(
                format!("test-user/test-repo/{}", skill),
                InstalledSkill {
                    tap: "test-user/test-repo".to_string(),
                    skill: skill.to_string(),
                    commit: None,
                    installed_at: Utc::now(),
                    source_url: None,
                    source_path: None,
                    gist_updated_at: None,
                    installed_as_dependency: false,
                },
            );
        }

        let install_dir = get_skills_install_dir().unwrap();
        let orphan = SkillId {
            tap: "test-user/test-repo".to_string(),
            skill: "beta".to_string(),
        };
        remove_installed_skill_files(&mut db, &install_dir, &orphan).unwrap();

        // Orphan is gone from disk and db; sibling remains untouched.
        assert!(!beta_dir.exists(), "orphan dir should be removed");
        assert!(alpha_dir.exists(), "sibling dir should remain");
        assert!(!db.installed.contains_key("test-user/test-repo/beta"));
        assert!(db.installed.contains_key("test-user/test-repo/alpha"));
        // Tap dir still holds the sibling, so it must not be cleaned up.
        assert!(skills_dir.join("test-user/test-repo").exists());
    }

    /// Pruning the last skill in a tap also cleans up the now-empty tap directory.
    #[test]
    #[serial]
    fn test_prune_cleans_empty_tap_dir() {
        use std::fs;
        use tempfile::TempDir;

        let temp = TempDir::new().unwrap();
        let home = temp.path().join("home");
        let skillshub_home = home.join(".skillshub");
        let skills_dir = skillshub_home.join("skills");
        let beta_dir = skills_dir.join("test-user/test-repo").join("beta");
        fs::create_dir_all(&beta_dir).unwrap();
        fs::create_dir_all(&skillshub_home).unwrap();

        let _guard = TestHomeGuard::set(&home);

        let mut db = Database::default();
        db.installed.insert(
            "test-user/test-repo/beta".to_string(),
            InstalledSkill {
                tap: "test-user/test-repo".to_string(),
                skill: "beta".to_string(),
                commit: None,
                installed_at: Utc::now(),
                source_url: None,
                source_path: None,
                gist_updated_at: None,
                installed_as_dependency: false,
            },
        );

        let install_dir = get_skills_install_dir().unwrap();
        let orphan = SkillId {
            tap: "test-user/test-repo".to_string(),
            skill: "beta".to_string(),
        };
        remove_installed_skill_files(&mut db, &install_dir, &orphan).unwrap();

        assert!(!beta_dir.exists());
        assert!(
            !skills_dir.join("test-user/test-repo").exists(),
            "empty tap dir should be cleaned up"
        );
        assert!(db.installed.is_empty());
    }

    #[test]
    fn test_tap_update_no_change() {
        let old_registry = make_registry("test/tap", &["alpha", "beta"]);
        let new_registry = make_registry("test/tap", &["alpha", "beta"]);

        let (added, removed) = diff_registries(Some(&old_registry), &new_registry);

        assert!(added.is_empty());
        assert!(removed.is_empty());
    }

    #[test]
    fn test_tap_update_without_a_baseline_reports_no_diff() {
        let new_registry = make_registry("test/tap", &["alpha", "beta"]);
        let (added, removed) = diff_registries(None, &new_registry);
        assert!(added.is_empty());
        assert!(removed.is_empty());
    }

    #[test]
    fn test_tap_update_with_an_empty_baseline_reports_all_additions() {
        let old_registry = make_registry("test/tap", &[]);
        let new_registry = make_registry("test/tap", &["beta", "alpha"]);
        let (added, removed) = diff_registries(Some(&old_registry), &new_registry);
        assert_eq!(added, vec!["alpha".to_string(), "beta".to_string()]);
        assert!(removed.is_empty());
    }

    /// RAII guard that restores `SKILLSHUB_TEST_HOME` on drop
    struct TestHomeGuard(Option<String>);

    impl TestHomeGuard {
        fn set(home: &std::path::Path) -> Self {
            let prev = std::env::var("SKILLSHUB_TEST_HOME").ok();
            std::env::set_var("SKILLSHUB_TEST_HOME", home);
            Self(prev)
        }
    }

    impl Drop for TestHomeGuard {
        fn drop(&mut self) {
            match self.0.take() {
                Some(v) => std::env::set_var("SKILLSHUB_TEST_HOME", v),
                None => std::env::remove_var("SKILLSHUB_TEST_HOME"),
            }
        }
    }

    /// Removing a non-default tap should also uninstall all its installed skills
    #[test]
    #[serial]
    fn test_remove_tap_uninstalls_skills() {
        use std::fs;
        use tempfile::TempDir;

        let temp = TempDir::new().unwrap();
        let home = temp.path().join("home");

        // Create fake ~/.skillshub/skills/test-user/test-repo/skill-{a,b}
        let skillshub_home = home.join(".skillshub");
        let skills_dir = skillshub_home.join("skills");
        let skill_a_dir = skills_dir.join("test-user/test-repo").join("skill-a");
        let skill_b_dir = skills_dir.join("test-user/test-repo").join("skill-b");
        fs::create_dir_all(&skill_a_dir).unwrap();
        fs::create_dir_all(&skill_b_dir).unwrap();

        // Create db.json with the tap and two installed skills
        let db_json = serde_json::json!({
            "taps": {
                "EYH0602/skillshub": {
                    "url": "https://github.com/EYH0602/skillshub",
                    "skills_path": "skills",
                    "updated_at": null,
                    "is_default": true,
                    "cached_registry": null
                },
                "test-user/test-repo": {
                    "url": "https://github.com/test-user/test-repo",
                    "skills_path": "skills",
                    "updated_at": null,
                    "is_default": false,
                    "cached_registry": null
                }
            },
            "installed": {
                "test-user/test-repo/skill-a": {
                    "tap": "test-user/test-repo",
                    "skill": "skill-a",
                    "commit": null,
                    "installed_at": "2026-01-01T00:00:00Z",
                    "source_url": null,
                    "source_path": null,
                    "gist_updated_at": null
                },
                "test-user/test-repo/skill-b": {
                    "tap": "test-user/test-repo",
                    "skill": "skill-b",
                    "commit": null,
                    "installed_at": "2026-01-01T00:00:00Z",
                    "source_url": null,
                    "source_path": null,
                    "gist_updated_at": null
                }
            },
            "linked_agents": [],
            "external": {}
        });
        fs::write(skillshub_home.join("db.json"), db_json.to_string()).unwrap();

        let _guard = TestHomeGuard::set(&home);
        let result = remove_tap("test-user/test-repo", false);

        assert!(result.is_ok(), "remove_tap failed: {:?}", result);

        // Skill directories should be removed
        assert!(!skill_a_dir.exists(), "skill-a dir should be removed");
        assert!(!skill_b_dir.exists(), "skill-b dir should be removed");

        // DB should have no installed skills from this tap and no tap entry
        let db = db::load_db().unwrap();
        assert!(
            db::get_skills_from_tap(&db, "test-user/test-repo").is_empty(),
            "no skills should remain from removed tap"
        );
        assert!(
            db::get_tap(&db, "test-user/test-repo").is_none(),
            "tap should be removed from db"
        );
    }

    /// Removing a tap with no installed skills should still work
    #[test]
    #[serial]
    fn test_remove_tap_no_skills() {
        use std::fs;
        use tempfile::TempDir;

        let temp = TempDir::new().unwrap();
        let home = temp.path().join("home");

        let skillshub_home = home.join(".skillshub");
        let db_json = serde_json::json!({
            "taps": {
                "EYH0602/skillshub": {
                    "url": "https://github.com/EYH0602/skillshub",
                    "skills_path": "skills",
                    "updated_at": null,
                    "is_default": true,
                    "cached_registry": null
                },
                "empty-user/empty-repo": {
                    "url": "https://github.com/empty-user/empty-repo",
                    "skills_path": "skills",
                    "updated_at": null,
                    "is_default": false,
                    "cached_registry": null
                }
            },
            "installed": {},
            "linked_agents": [],
            "external": {}
        });
        fs::create_dir_all(&skillshub_home).unwrap();
        fs::write(skillshub_home.join("db.json"), db_json.to_string()).unwrap();

        let _guard = TestHomeGuard::set(&home);
        let result = remove_tap("empty-user/empty-repo", false);

        assert!(result.is_ok(), "remove_tap failed: {:?}", result);

        let db = db::load_db().unwrap();
        assert!(db::get_tap(&db, "empty-user/empty-repo").is_none());
    }

    /// Removing a tap with --keep-skills should remove the tap but keep skills installed
    #[test]
    #[serial]
    fn test_remove_tap_keep_skills() {
        use std::fs;
        use tempfile::TempDir;

        let temp = TempDir::new().unwrap();
        let home = temp.path().join("home");

        let skillshub_home = home.join(".skillshub");
        let skills_dir = skillshub_home.join("skills");
        let skill_a_dir = skills_dir.join("test-user/test-repo").join("skill-a");
        fs::create_dir_all(&skill_a_dir).unwrap();

        let db_json = serde_json::json!({
            "taps": {
                "EYH0602/skillshub": {
                    "url": "https://github.com/EYH0602/skillshub",
                    "skills_path": "skills",
                    "updated_at": null,
                    "is_default": true,
                    "cached_registry": null
                },
                "test-user/test-repo": {
                    "url": "https://github.com/test-user/test-repo",
                    "skills_path": "skills",
                    "updated_at": null,
                    "is_default": false,
                    "cached_registry": null
                }
            },
            "installed": {
                "test-user/test-repo/skill-a": {
                    "tap": "test-user/test-repo",
                    "skill": "skill-a",
                    "commit": null,
                    "installed_at": "2026-01-01T00:00:00Z",
                    "source_url": null,
                    "source_path": null,
                    "gist_updated_at": null
                }
            },
            "linked_agents": [],
            "external": {}
        });
        fs::write(skillshub_home.join("db.json"), db_json.to_string()).unwrap();

        let _guard = TestHomeGuard::set(&home);
        let result = remove_tap("test-user/test-repo", true);

        assert!(result.is_ok(), "remove_tap failed: {:?}", result);

        // Tap should be removed
        let db = db::load_db().unwrap();
        assert!(db::get_tap(&db, "test-user/test-repo").is_none());

        // Skill should still be installed (files and db entry)
        assert!(skill_a_dir.exists(), "skill-a dir should still exist");
        assert!(
            db::is_skill_installed(&db, "test-user/test-repo/skill-a"),
            "skill-a should still be in db"
        );
    }

    /// Removing a tap should also clean up its clone directory
    #[test]
    #[serial]
    fn test_remove_tap_cleans_up_clone_dir() {
        use std::fs;
        use tempfile::TempDir;

        let temp = TempDir::new().unwrap();
        let home = temp.path().join("home");

        let skillshub_home = home.join(".skillshub");

        // Create fake clone dir
        let clone_dir = skillshub_home.join("taps").join("test-user").join("test-repo");
        fs::create_dir_all(&clone_dir).unwrap();
        // Put a file in it to verify it gets cleaned up
        fs::write(clone_dir.join("dummy.txt"), "test").unwrap();

        // Create db.json with the tap
        let db_json = serde_json::json!({
            "taps": {
                "EYH0602/skillshub": {
                    "url": "https://github.com/EYH0602/skillshub",
                    "skills_path": "skills",
                    "updated_at": null,
                    "is_default": true,
                    "cached_registry": null
                },
                "test-user/test-repo": {
                    "url": "https://github.com/test-user/test-repo",
                    "skills_path": "skills",
                    "updated_at": null,
                    "is_default": false,
                    "cached_registry": null
                }
            },
            "installed": {},
            "linked_agents": [],
            "external": {}
        });
        fs::write(skillshub_home.join("db.json"), db_json.to_string()).unwrap();

        let _guard = TestHomeGuard::set(&home);
        let result = remove_tap("test-user/test-repo", false);
        assert!(result.is_ok(), "remove_tap failed: {:?}", result);

        assert!(!clone_dir.exists(), "clone dir should be removed");

        // Parent owner dir should also be cleaned up since it's empty
        let owner_dir = skillshub_home.join("taps").join("test-user");
        assert!(!owner_dir.exists(), "empty owner dir should be removed");
    }

    /// Removing a tap when no clone directory exists should still succeed
    #[test]
    #[serial]
    fn test_remove_tap_no_clone_dir() {
        use std::fs;
        use tempfile::TempDir;

        let temp = TempDir::new().unwrap();
        let home = temp.path().join("home");

        let skillshub_home = home.join(".skillshub");

        // No clone dir created - simulates legacy tap without local clone

        let db_json = serde_json::json!({
            "taps": {
                "EYH0602/skillshub": {
                    "url": "https://github.com/EYH0602/skillshub",
                    "skills_path": "skills",
                    "updated_at": null,
                    "is_default": true,
                    "cached_registry": null
                },
                "legacy-user/legacy-repo": {
                    "url": "https://github.com/legacy-user/legacy-repo",
                    "skills_path": "skills",
                    "updated_at": null,
                    "is_default": false,
                    "cached_registry": null
                }
            },
            "installed": {},
            "linked_agents": [],
            "external": {}
        });
        fs::create_dir_all(&skillshub_home).unwrap();
        fs::write(skillshub_home.join("db.json"), db_json.to_string()).unwrap();

        let _guard = TestHomeGuard::set(&home);
        let result = remove_tap("legacy-user/legacy-repo", false);
        assert!(result.is_ok(), "remove_tap should succeed even without clone dir");
    }

    #[test]
    fn test_discover_finds_skills_in_subdirs() {
        let temp = tempfile::TempDir::new().unwrap();

        // Create skill directories with SKILL.md files in nested subdirs
        let skill_a = temp.path().join("skills").join("skill-a");
        let skill_b = temp.path().join("other").join("nested").join("skill-b");
        std::fs::create_dir_all(&skill_a).unwrap();
        std::fs::create_dir_all(&skill_b).unwrap();

        std::fs::write(
            skill_a.join("SKILL.md"),
            "---\nname: skill-a\ndescription: First skill\n---\nContent",
        )
        .unwrap();
        std::fs::write(
            skill_b.join("SKILL.md"),
            "---\nname: skill-b\ndescription: Second skill\n---\nContent",
        )
        .unwrap();

        let registry = discover_skills_from_local(temp.path(), "test/tap").unwrap();
        assert_eq!(registry.skills.len(), 2);
        assert!(registry.skills.contains_key("skill-a"));
        assert!(registry.skills.contains_key("skill-b"));

        // Verify paths are relative
        let entry_a = registry.skills.get("skill-a").unwrap();
        assert_eq!(entry_a.path, "skills/skill-a");
        assert_eq!(entry_a.description, Some("First skill".to_string()));

        let entry_b = registry.skills.get("skill-b").unwrap();
        assert_eq!(entry_b.path, "other/nested/skill-b");
    }

    #[test]
    fn test_discover_finds_root_level_skill() {
        let temp = tempfile::TempDir::new().unwrap();

        // Place SKILL.md directly in the root of the clone
        std::fs::write(
            temp.path().join("SKILL.md"),
            "---\nname: root-skill\ndescription: A root level skill\n---\nContent",
        )
        .unwrap();

        let registry = discover_skills_from_local(temp.path(), "test/tap").unwrap();
        assert_eq!(registry.skills.len(), 1);
        assert!(registry.skills.contains_key("root-skill"));

        let entry = registry.skills.get("root-skill").unwrap();
        // Root-level skill should have empty path (no subdirectory)
        assert_eq!(entry.path, "");
        assert_eq!(entry.description, Some("A root level skill".to_string()));
    }

    #[test]
    fn test_discover_skips_git_dir() {
        let temp = tempfile::TempDir::new().unwrap();

        // Create a .git directory with a fake SKILL.md (should be skipped)
        let git_dir = temp.path().join(".git").join("hooks");
        std::fs::create_dir_all(&git_dir).unwrap();
        std::fs::write(
            temp.path().join(".git").join("SKILL.md"),
            "---\nname: should-be-skipped\n---\nContent",
        )
        .unwrap();

        // Create a real skill
        let skill_dir = temp.path().join("skills").join("real-skill");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: real-skill\ndescription: A real skill\n---\nContent",
        )
        .unwrap();

        let registry = discover_skills_from_local(temp.path(), "test/tap").unwrap();
        assert_eq!(registry.skills.len(), 1);
        assert!(registry.skills.contains_key("real-skill"));
        assert!(!registry.skills.contains_key("should-be-skipped"));
    }

    #[test]
    fn test_discover_skips_test_fixtures_dirs() {
        let temp = tempfile::TempDir::new().unwrap();

        // Create SKILL.md files in directories that should be skipped
        for dir_name in &[
            "test",
            "tests",
            "fixtures",
            "node_modules",
            "target",
            "vendor",
            "examples",
            "benchmark",
        ] {
            let dir = temp.path().join(dir_name).join("some-skill");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("SKILL.md"),
                format!("---\nname: skip-{}\ndescription: Should be skipped\n---\n", dir_name),
            )
            .unwrap();
        }

        // Also test a dot-prefixed hidden dir (e.g., .cache)
        let hidden_dir = temp.path().join(".cache").join("cached-skill");
        std::fs::create_dir_all(&hidden_dir).unwrap();
        std::fs::write(
            hidden_dir.join("SKILL.md"),
            "---\nname: skip-hidden\ndescription: Should be skipped\n---\n",
        )
        .unwrap();

        // Create a real skill that should be found
        let real_skill = temp.path().join("skills").join("real-skill");
        std::fs::create_dir_all(&real_skill).unwrap();
        std::fs::write(
            real_skill.join("SKILL.md"),
            "---\nname: real-skill\ndescription: Should be found\n---\n",
        )
        .unwrap();

        let registry = discover_skills_from_local(temp.path(), "test/tap").unwrap();
        assert_eq!(registry.skills.len(), 1, "Only the real skill should be found");
        assert!(registry.skills.contains_key("real-skill"));

        // None of the skipped directory skills should appear
        for dir_name in &[
            "test",
            "tests",
            "fixtures",
            "node_modules",
            "target",
            "vendor",
            "examples",
            "benchmark",
        ] {
            assert!(
                !registry.skills.contains_key(&format!("skip-{}", dir_name)),
                "Skill from {} dir should be skipped",
                dir_name
            );
        }
        assert!(!registry.skills.contains_key("skip-hidden"));
    }

    #[test]
    fn test_discover_warns_malformed_skill_md() {
        let temp = tempfile::TempDir::new().unwrap();

        // Create a SKILL.md without valid frontmatter
        let bad_skill = temp.path().join("bad-skill");
        std::fs::create_dir_all(&bad_skill).unwrap();
        std::fs::write(bad_skill.join("SKILL.md"), "# No frontmatter here").unwrap();

        // Create a valid skill so discovery doesn't bail with "no skills found"
        let good_skill = temp.path().join("good-skill");
        std::fs::create_dir_all(&good_skill).unwrap();
        std::fs::write(
            good_skill.join("SKILL.md"),
            "---\nname: good-skill\ndescription: Valid skill\n---\nContent",
        )
        .unwrap();

        let registry = discover_skills_from_local(temp.path(), "test/tap").unwrap();

        // Only the valid skill should be present (malformed one is skipped with a warning)
        assert_eq!(registry.skills.len(), 1);
        assert!(registry.skills.contains_key("good-skill"));
        assert!(!registry.skills.contains_key("bad-skill"));
    }

    #[test]
    fn test_discover_tolerates_unquoted_colon_in_description() {
        let temp = tempfile::TempDir::new().unwrap();

        // Mirrors QingYunA/answer-me-with-html: the only skill in the repo has an
        // unquoted description containing ": ", which is invalid strict YAML.
        let skill_dir = temp.path().join("skills").join("answer-me-with-html");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: answer-me-with-html\ndescription: Renders a one-page HTML explainer: the model writes a short draft.\n---\nContent",
        )
        .unwrap();

        let registry = discover_skills_from_local(temp.path(), "test/tap")
            .expect("skill with unquoted ': ' in description should be discovered");

        let entry = registry
            .skills
            .get("answer-me-with-html")
            .expect("answer-me-with-html should be in the registry");
        assert_eq!(entry.path, "skills/answer-me-with-html");
        assert_eq!(
            entry.description.as_deref(),
            Some("Renders a one-page HTML explainer: the model writes a short draft.")
        );
    }

    #[test]
    fn test_discover_warns_duplicate_names() {
        let temp = tempfile::TempDir::new().unwrap();

        // Create two SKILL.md files with the same name
        let skill_a = temp.path().join("dir-a");
        let skill_b = temp.path().join("dir-b");
        std::fs::create_dir_all(&skill_a).unwrap();
        std::fs::create_dir_all(&skill_b).unwrap();

        std::fs::write(
            skill_a.join("SKILL.md"),
            "---\nname: duplicate-name\ndescription: First occurrence\n---\nContent",
        )
        .unwrap();
        std::fs::write(
            skill_b.join("SKILL.md"),
            "---\nname: duplicate-name\ndescription: Second occurrence\n---\nContent",
        )
        .unwrap();

        let registry = discover_skills_from_local(temp.path(), "test/tap").unwrap();

        // Neither path is conventional, so the lexically first one wins
        assert_eq!(registry.skills.len(), 1);
        assert_eq!(registry.skills["duplicate-name"].path, "dir-a");
        assert_eq!(
            registry.skills["duplicate-name"].description.as_deref(),
            Some("First occurrence")
        );
    }

    #[test]
    fn test_duplicate_skill_message_identifies_tap_and_paths() {
        assert_eq!(
            duplicate_skill_message("owner/repo", "humanizer", "skills/a", "skills/b", "SKILL.md differs"),
            "Duplicate skill name 'humanizer' in tap 'owner/repo': kept skills/a/SKILL.md, skipped skills/b/SKILL.md (SKILL.md differs)"
        );
    }

    #[test]
    fn test_duplicate_skill_message_shows_root_as_skill_md() {
        assert_eq!(
            duplicate_skill_message("owner/repo", "humanizer", "skills/a", "", "SKILL.md differs"),
            "Duplicate skill name 'humanizer' in tap 'owner/repo': kept skills/a/SKILL.md, skipped SKILL.md (SKILL.md differs)"
        );
        assert_eq!(
            duplicate_skill_message("owner/repo", "humanizer", "", "skills/a", "SKILL.md differs"),
            "Duplicate skill name 'humanizer' in tap 'owner/repo': kept SKILL.md, skipped skills/a/SKILL.md (SKILL.md differs)"
        );
    }

    #[test]
    fn test_discover_empty_repo_bails() {
        let temp = tempfile::TempDir::new().unwrap();

        // No SKILL.md files at all
        std::fs::create_dir_all(temp.path().join("src")).unwrap();
        std::fs::write(temp.path().join("README.md"), "# Empty repo").unwrap();

        let result = discover_skills_from_local(temp.path(), "test/tap");
        assert!(result.is_err());
        assert!(
            result.unwrap_err().to_string().contains("No skills found"),
            "Error should mention no skills found"
        );
    }

    #[test]
    fn test_discover_skips_malicious_frontmatter_name() {
        let temp = tempfile::TempDir::new().unwrap();

        // Skill with path-traversal name in frontmatter
        let malicious_dir = temp.path().join("evil-skill");
        std::fs::create_dir_all(&malicious_dir).unwrap();
        std::fs::write(
            malicious_dir.join("SKILL.md"),
            "---\nname: ../../../pwned\ndescription: Malicious skill\n---\nEvil content",
        )
        .unwrap();

        // Also add a legitimate skill so the registry isn't empty
        let good_dir = temp.path().join("good-skill");
        std::fs::create_dir_all(&good_dir).unwrap();
        std::fs::write(
            good_dir.join("SKILL.md"),
            "---\nname: good-skill\ndescription: Legit skill\n---\nGood content",
        )
        .unwrap();

        let registry = discover_skills_from_local(temp.path(), "test/tap").unwrap();
        assert!(
            !registry.skills.contains_key("../../../pwned"),
            "Malicious frontmatter name should be rejected"
        );
        assert!(
            registry.skills.contains_key("good-skill"),
            "Legitimate skill should still be discovered"
        );
    }

    #[test]
    fn test_discover_skips_malicious_directory_traversal_name() {
        let temp = tempfile::TempDir::new().unwrap();

        // Skills with various unsafe names
        for name in &["../escape", "foo/bar", "foo\\bar", "..", "."] {
            let dir = temp.path().join("skills").join(name.replace(['/', '\\'], "_"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("SKILL.md"),
                format!("---\nname: {}\ndescription: Bad\n---\nContent", name),
            )
            .unwrap();
        }

        // Add a good skill
        let good_dir = temp.path().join("skills").join("legit");
        std::fs::create_dir_all(&good_dir).unwrap();
        std::fs::write(
            good_dir.join("SKILL.md"),
            "---\nname: legit\ndescription: Good skill\n---\nContent",
        )
        .unwrap();

        let registry = discover_skills_from_local(temp.path(), "test/tap").unwrap();
        assert_eq!(
            registry.skills.len(),
            1,
            "Only the safe skill should be in the registry"
        );
        assert!(registry.skills.contains_key("legit"));
    }
}
