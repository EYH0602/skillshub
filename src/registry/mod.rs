pub mod db;
pub mod deps;
mod duplicates;
pub mod git;
pub mod github;
pub mod migration;
pub mod models;
pub mod prune;
pub mod skill;
pub mod tap;

pub use migration::{migrate_old_installations, needs_migration};
pub use prune::prune_skills;
pub use skill::{
    add_skill_from_url, install_all, install_all_from_tap, install_skill, list_skills, search_skills, show_skill_info,
    uninstall_skill, update_skill, UpdateSelection,
};
pub use tap::{add_tap, import_star_list, list_taps, remove_tap, update_tap};
