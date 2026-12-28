use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

/// Skillshub - A package manager for AI coding agent skills
#[derive(Parser)]
#[command(name = "skillshub")]
#[command(author, version, about, long_about = None)]
#[command(propagate_version = true)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Install all skills from all added taps
    InstallAll,

    /// Install a skill and the skills it requires (format: owner/repo/skill[@commit])
    Install {
        /// Full skill name (e.g., EYH0602/skillshub/using-skillshub)
        name: String,

        /// Install only this skill, not the skills it requires
        #[arg(long)]
        no_deps: bool,
    },

    /// Add a skill directly from a GitHub URL
    Add {
        /// GitHub folder URL (e.g., https://github.com/user/repo/tree/commit/path/to/skill)
        url: String,
    },

    /// Uninstall a skill (format: owner/repo/skill)
    Uninstall {
        /// Full skill name (e.g., EYH0602/skillshub/using-skillshub)
        name: String,
    },

    /// Update installed skill(s) to latest version
    Update {
        /// Full skill name to update, or omit to update all
        name: Option<String>,

        /// Uninstall installed skills that no longer exist upstream (tap or gist)
        #[arg(long)]
        prune: bool,
    },

    /// Uninstall installed skills that no longer exist upstream
    Prune {
        /// Only check installs from this tap (e.g., owner/repo)
        name: Option<String>,

        /// Show what would be removed without uninstalling anything
        #[arg(long)]
        dry_run: bool,
    },

    /// List all available skills
    List,

    /// Search for skills across all taps
    Search {
        /// Search query
        query: String,
    },

    /// Show detailed information about a skill
    Info {
        /// Full skill name (e.g., EYH0602/skillshub/using-skillshub)
        name: String,
    },

    /// Link installed skills to discovered coding agents
    Link,

    /// Show detected agents or manage their link preferences
    #[command(args_conflicts_with_subcommands = true)]
    Agents {
        /// Include ignored agents, even if no longer detected
        #[arg(long)]
        all: bool,
        #[command(subcommand)]
        action: Option<AgentCommand>,
    },

    /// Manage skill taps (repositories)
    #[command(subcommand)]
    Tap(TapCommands),

    /// Install and list pinned skills for the current Git project
    #[command(subcommand)]
    Project(ProjectCommands),

    /// Manage external skills (discovered from other sources)
    #[command(subcommand)]
    External(ExternalCommands),

    /// Clean up cache, links, or installed skills
    #[command(subcommand)]
    Clean(CleanCommands),

    /// Add all taps from a GitHub star list
    StarList {
        /// GitHub star list URL (e.g., https://github.com/stars/user/lists/list-name)
        url: String,

        /// Install all skills from each tap after adding
        #[arg(short, long)]
        install: bool,
    },

    /// Run diagnostic checks on your skillshub installation
    Doctor,

    /// Migrate old-style installations to the new registry format
    Migrate,

    /// Generate shell completion scripts
    Completions {
        /// Shell to generate completions for
        shell: Shell,
    },

    /// Interactive TUI for managing skills
    Tui,
}

/// Supported shells for completion generation
#[derive(Clone, Debug, ValueEnum)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
}

#[derive(Subcommand)]
pub enum AgentCommand {
    /// Recheck managed links without changing files in agent directories
    Refresh,
    /// Hide an agent and skip it when linking (e.g. cursor or .cursor)
    Ignore { agent: String },
    /// Include an agent again without creating links
    Unignore { agent: String },
}

#[derive(Subcommand)]
pub enum TapCommands {
    /// Add a new tap from GitHub or a local Git repository
    #[command(group(clap::ArgGroup::new("source").required(true).args(["url", "local"])))]
    Add {
        /// Repository ID or URL (e.g., owner/repo or https://github.com/owner/repo)
        url: Option<String>,

        /// Path to a local Git repository
        #[arg(long, requires = "name")]
        local: Option<PathBuf>,

        /// Unused tap ID in owner/repo format (required with --local)
        #[arg(long, requires = "local", conflicts_with = "url")]
        name: Option<String>,

        /// Install all skills from the tap after adding
        #[arg(short, long)]
        install: bool,

        /// Clone a specific branch instead of the default
        #[arg(short, long)]
        branch: Option<String>,
    },

    /// Remove a tap (uninstalls its skills by default)
    Remove {
        /// Name of the tap to remove
        name: String,

        /// Keep installed skills instead of uninstalling them
        #[arg(long)]
        keep_skills: bool,
    },

    /// List configured taps
    List,

    /// Update tap registry (fetch latest from remote)
    Update {
        /// Name of the tap to update, or omit to update all
        name: Option<String>,

        /// Uninstall installed skills that no longer exist in the updated tap
        #[arg(long)]
        prune: bool,

        /// Install skills added since the tap's last cached registry
        #[arg(long, requires = "name")]
        install_new: bool,
    },

    /// Install all skills from a specific tap
    InstallAll {
        /// Name of the tap to install from (e.g., EYH0602/skillshub)
        name: String,
    },
}

#[derive(Subcommand)]
pub enum ProjectCommands {
    /// Install pinned skills from the repository-root skillshub.yaml
    Sync,
    /// List installed skills managed by Skillshub in this project
    List,
}

#[derive(Subcommand)]
pub enum ExternalCommands {
    /// List all discovered external skills
    List,

    /// Scan for external skills
    Scan {
        /// Scan this project without changing global state
        #[arg(long, value_name = "DIR")]
        project: Option<PathBuf>,
    },

    /// Stop tracking an external skill (does not delete the skill)
    Forget {
        /// Name of the external skill to forget
        name: String,
    },
}

#[derive(Subcommand)]
pub enum CleanCommands {
    /// Clear cached registry data from taps (forces re-fetch on next update)
    Cache,

    /// Remove all skillshub-managed symlinks from agent directories
    Links {
        /// Also remove all installed skills from ~/.skillshub/skills
        #[arg(long)]
        remove_skills: bool,
    },

    /// Completely remove all skillshub-managed state (full uninstall/purge)
    All {
        /// Skip interactive confirmation prompt (useful for scripts/CI)
        #[arg(long)]
        confirm: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tap_add_github_keeps_positional_source_and_options() {
        let cli = Cli::try_parse_from(["skillshub", "tap", "add", "owner/repo", "-b", "dev", "-i"]).unwrap();
        let Commands::Tap(TapCommands::Add {
            url,
            local,
            name,
            branch,
            install,
        }) = cli.command
        else {
            panic!("expected tap add");
        };
        assert_eq!(url.as_deref(), Some("owner/repo"));
        assert!(local.is_none());
        assert!(name.is_none());
        assert_eq!(branch.as_deref(), Some("dev"));
        assert!(install);
    }
}
