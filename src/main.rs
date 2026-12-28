mod agent;
mod cli;
mod commands;
mod paths;
mod registry;
mod skill;
mod util;

use anyhow::Result;
use clap::{CommandFactory, Parser};
use clap_complete::{generate, Shell as ClapShell};

use cli::{CleanCommands, Cli, Commands, ExternalCommands, Shell, TapCommands};
use commands::{
    clean_all, clean_cache, clean_links, external_forget, external_list, external_scan, external_scan_project,
    link_to_agents, run_project, run_tui, show_agents,
};
use registry::{
    add_skill_from_url, add_tap, import_star_list, install_all, install_all_from_tap, install_skill, list_skills,
    list_taps, migrate_old_installations, needs_migration, prune_skills, remove_tap, search_skills, show_skill_info,
    uninstall_skill, update_skill, update_tap, UpdateSelection,
};

fn main() -> Result<()> {
    let cli = Cli::parse();

    // Project discovery must not trigger a global database migration.
    if let Commands::External(ExternalCommands::Scan { project: Some(project) }) = &cli.command {
        return external_scan_project(project);
    }

    // Validate local sources before migrating anything under managed storage.
    if let Commands::Tap(TapCommands::Add {
        local: Some(path),
        name: Some(name),
        branch,
        install,
        ..
    }) = &cli.command
    {
        return registry::tap::add_local_tap(path, name, branch.as_deref(), *install);
    }

    // Project commands avoid global state; agent commands must not move legacy skills.
    if !matches!(
        cli.command,
        Commands::Migrate | Commands::Project(_) | Commands::Agents { .. }
    ) && needs_migration()?
    {
        migrate_old_installations()?;
    }

    match cli.command {
        Commands::InstallAll => install_all()?,
        Commands::Install { name, no_deps } => install_skill(&name, no_deps)?,
        Commands::Add { url } => add_skill_from_url(&url)?,
        Commands::Uninstall { name } => uninstall_skill(&name)?,
        Commands::Update { name, prune } => update_skill(
            match name {
                Some(n) => UpdateSelection::Selected(vec![n]),
                None => UpdateSelection::All,
            },
            prune,
        )?,
        Commands::Prune { name, dry_run } => prune_skills(name.as_deref(), dry_run)?,
        Commands::List => list_skills()?,
        Commands::Search { query } => search_skills(&query)?,
        Commands::Info { name } => show_skill_info(&name)?,
        Commands::Link => link_to_agents()?,
        Commands::Agents { all, action } => show_agents(all, action)?,
        Commands::Tap(tap_cmd) => match tap_cmd {
            TapCommands::Add {
                url, install, branch, ..
            } => {
                add_tap(
                    &url.expect("clap requires a URL for non-local taps"),
                    branch.as_deref(),
                    install,
                )?;
            }
            TapCommands::Remove { name, keep_skills } => remove_tap(&name, keep_skills)?,
            TapCommands::List => list_taps()?,
            TapCommands::Update {
                name,
                prune,
                install_new,
            } => update_tap(name.as_deref(), prune, install_new)?,
            TapCommands::InstallAll { name } => install_all_from_tap(&name)?,
        },
        Commands::Project(project_cmd) => run_project(project_cmd)?,
        Commands::External(ext_cmd) => match ext_cmd {
            ExternalCommands::List => external_list()?,
            ExternalCommands::Scan { .. } => external_scan()?,
            ExternalCommands::Forget { name } => external_forget(&name)?,
        },
        Commands::Clean(clean_cmd) => match clean_cmd {
            CleanCommands::Cache => clean_cache()?,
            CleanCommands::Links { remove_skills } => clean_links(remove_skills)?,
            CleanCommands::All { confirm } => clean_all(confirm)?,
        },
        Commands::StarList { url, install } => import_star_list(&url, install)?,
        Commands::Doctor => {
            commands::doctor::run_doctor()?;
        }
        Commands::Migrate => migrate_old_installations()?,
        Commands::Completions { shell } => {
            let clap_shell = match shell {
                Shell::Bash => ClapShell::Bash,
                Shell::Zsh => ClapShell::Zsh,
                Shell::Fish => ClapShell::Fish,
            };
            let mut cmd = Cli::command();
            generate(clap_shell, &mut cmd, "skillshub", &mut std::io::stdout());
        }
        Commands::Tui => run_tui()?,
    }

    Ok(())
}
