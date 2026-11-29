mod git;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use tempfile::{NamedTempFile, TempDir};

use crate::cli::ProjectCommands;

const MANIFEST: &str = "skillshub.yaml";
const INVENTORY: &str = ".skillshub-project.json";
const OWNER_MARKER: &str = ".skillshub-project-owner";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    skills: Vec<Skill>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Skill {
    name: String,
    source: String,
    directory: String,
    revision: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    generation: String,
    skills: Vec<Skill>,
}

pub fn run_project(command: ProjectCommands) -> Result<()> {
    let root = git::project_root()?;
    let agents = root.join(".agents");
    let skills = agents.join("skills");
    check_directory(&agents)?;
    check_directory(&skills)?;

    match command {
        ProjectCommands::Sync => sync(&root, &agents, &skills),
        ProjectCommands::List => {
            let inventory = read_inventory(&agents)?;
            let owned = owned_skills(&skills, inventory.as_ref())?;
            if owned.is_empty() {
                println!("No managed project skills installed.");
            } else if let Some(inventory) = &inventory {
                for skill in &inventory.skills {
                    if owned.contains(skill.name.as_str()) {
                        println!(
                            "{}\t{}\t{}\t{}",
                            skill.name, skill.revision, skill.source, skill.directory
                        );
                    }
                }
            }
            Ok(())
        }
    }
}

fn sync(root: &Path, agents: &Path, skills_dir: &Path) -> Result<()> {
    let path = root.join(MANIFEST);
    let file = open_regular_file(&path)?.with_context(|| format!("Create {MANIFEST} at the repository root"))?;
    let Manifest { mut skills } = serde_yaml::from_reader(file).with_context(|| format!("Reading {MANIFEST}"))?;
    validate_skills(&mut skills).with_context(|| format!("Invalid {MANIFEST}"))?;

    fs::create_dir_all(agents)?;
    let _lock = SyncLock::acquire(agents)?;
    let inventory = read_inventory(agents)?;
    let owned = owned_skills(skills_dir, inventory.as_ref())?;
    for skill in &skills {
        if !owned.contains(skill.name.as_str()) {
            check_vacant(&skills_dir.join(&skill.name))?;
        }
    }

    let stage = tempfile::Builder::new()
        .prefix(".skillshub-project-")
        .rand_bytes(16)
        .tempdir_in(agents)?;
    let generation = stage.path().file_name().unwrap().to_str().unwrap().to_owned();
    let prepared = stage.path().join("prepared");
    fs::create_dir(&prepared)?;
    prepare_skills(stage.path(), &prepared, &generation, &skills)?;

    // Fetching may take time. Recheck destinations and ownership before moving any files.
    check_directory(agents)?;
    check_directory(skills_dir)?;
    let inventory = read_inventory(agents)?;
    let owned = owned_skills(skills_dir, inventory.as_ref())?;

    let next = Inventory { generation, skills };
    let mut pending = NamedTempFile::new_in(stage.path())?;
    serde_json::to_writer_pretty(&mut pending, &next)?;
    pending.write_all(b"\n")?;
    fs::create_dir_all(skills_dir)?;
    publish(
        stage,
        pending,
        skills_dir,
        &agents.join(INVENTORY),
        &owned,
        &next.skills,
    )?;
    println!("Synced {} project skills in .agents/skills.", next.skills.len());
    Ok(())
}

fn prepare_skills(stage: &Path, prepared: &Path, generation: &str, skills: &[Skill]) -> Result<()> {
    let mut by_source = BTreeMap::<&str, Vec<&Skill>>::new();
    for skill in skills {
        by_source.entry(&skill.source).or_default().push(skill);
    }
    for (source, skills) in by_source {
        let clone = git::clone_source(stage, source)?;
        for skill in skills {
            let dest = prepared.join(&skill.name);
            fs::create_dir(&dest)?;
            git::materialize(clone.path(), source, &skill.revision, &skill.directory, &dest)
                .with_context(|| format!("Preparing project skill {} at {}", skill.name, skill.revision))?;
            let mut marker = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dest.join(OWNER_MARKER))
                .with_context(|| format!("{OWNER_MARKER} is reserved in project skill {}", skill.name))?;
            write!(marker, "{generation}/{}", skill.name)?;
        }
    }
    Ok(())
}

fn publish(
    stage: TempDir,
    pending: NamedTempFile,
    dir: &Path,
    inventory: &Path,
    owned: &BTreeSet<&str>,
    desired: &[Skill],
) -> Result<()> {
    let backup = stage.path().join("previous");
    let prepared = stage.path().join("prepared");
    fs::create_dir(&backup)?;
    let mut moved = Vec::new();
    let mut installed = Vec::new();
    let result = (|| -> Result<()> {
        for &name in owned {
            move_entry(&dir.join(name), &backup.join(name))?;
            moved.push(name);
        }
        for skill in desired {
            let name = skill.name.as_str();
            let dest = dir.join(name);
            check_vacant(&dest)?;
            move_entry(&prepared.join(name), &dest)?;
            installed.push(name);
        }
        pending
            .persist(inventory)
            .context("Saving the project skill inventory")?;
        Ok(())
    })();

    if let Err(error) = result {
        let rollback = (|| -> Result<()> {
            for name in installed.into_iter().rev() {
                move_entry(&dir.join(name), &prepared.join(name))?;
            }
            for name in moved.into_iter().rev() {
                let dest = dir.join(name);
                check_vacant(&dest)?;
                move_entry(&backup.join(name), &dest)?;
            }
            Ok(())
        })();
        if let Err(rollback) = rollback {
            let saved = stage.keep();
            return Err(error.context(format!(
                "Could not restore previous skills ({rollback:#}); backups are in {}",
                saved.display()
            )));
        }
        return Err(error);
    }
    Ok(())
}

fn move_entry(from: &Path, to: &Path) -> Result<()> {
    fs::rename(from, to).with_context(|| format!("Moving {} to {}", from.display(), to.display()))
}

fn validate_skills(skills: &mut [Skill]) -> Result<()> {
    for skill in skills.iter_mut() {
        let name = &skill.name;
        ensure!(
            name.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
                && portable_component(name),
            "Invalid project skill name {name:?}; use lowercase letters, digits, hyphens, and underscores"
        );
        ensure!(
            matches!(skill.revision.len(), 40 | 64) && skill.revision.bytes().all(|b| b.is_ascii_hexdigit()),
            "Skill {name} needs a full Git commit ID, not a branch, tag, or abbreviated revision"
        );
        skill.revision.make_ascii_lowercase();
        ensure!(
            skill.directory == "." || portable_path(&skill.directory),
            "Skill {name} needs a directory relative to the Git source root"
        );
        git::transport(&skill.source).with_context(|| format!("Invalid Git source for skill {name}"))?;
    }
    skills.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    for pair in skills.windows(2) {
        ensure!(pair[0].name != pair[1].name, "Duplicate project skill {}", pair[0].name);
    }
    Ok(())
}

fn portable_path(path: &str) -> bool {
    path.split('/').all(portable_component)
}

fn portable_component(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.eq_ignore_ascii_case(".git")
        || name.chars().any(|c| c.is_control() || ":\\<>\"|?*".contains(c))
    {
        return false;
    }
    // Avoid Win32 device paths, including when a filename extension is present.
    let stem = name.split('.').next().unwrap().trim_end_matches(' ');
    !["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"]
        .iter()
        .any(|device| stem.eq_ignore_ascii_case(device))
        && !stem.get(..3).is_some_and(|prefix| {
            (prefix.eq_ignore_ascii_case("COM") || prefix.eq_ignore_ascii_case("LPT"))
                && matches!(
                    &stem[3..],
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
        })
}

fn read_inventory(agents: &Path) -> Result<Option<Inventory>> {
    let path = agents.join(INVENTORY);
    let Some(file) = open_regular_file(&path)? else {
        return Ok(None);
    };
    let mut inventory: Inventory = serde_json::from_reader(file).with_context(|| format!("Reading {INVENTORY}"))?;
    validate_skills(&mut inventory.skills).with_context(|| format!("Invalid {INVENTORY}"))?;
    Ok(Some(inventory))
}

fn owned_skills<'a>(dir: &Path, inventory: Option<&'a Inventory>) -> Result<BTreeSet<&'a str>> {
    let mut owned = BTreeSet::new();
    if let Some(inventory) = inventory {
        for skill in &inventory.skills {
            let path = dir.join(&skill.name);
            if metadata(&path)?.is_some_and(|metadata| metadata.is_dir())
                && metadata(&path.join(OWNER_MARKER))?.is_some_and(|metadata| metadata.is_file())
                && fs::read(path.join(OWNER_MARKER))? == format!("{}/{}", inventory.generation, skill.name).as_bytes()
            {
                owned.insert(skill.name.as_str());
            }
        }
    }
    Ok(owned)
}

fn metadata(path: &Path) -> Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("Checking {}", path.display())),
    }
}

fn open_regular_file(path: &Path) -> Result<Option<File>> {
    let Some(metadata) = metadata(path)? else {
        return Ok(None);
    };
    ensure!(
        metadata.is_file(),
        "Expected a regular file, not a symlink: {}",
        path.display()
    );
    Ok(Some(
        File::open(path).with_context(|| format!("Opening {}", path.display()))?,
    ))
}

fn check_directory(path: &Path) -> Result<()> {
    if let Some(metadata) = metadata(path)? {
        ensure!(
            metadata.is_dir(),
            "Expected a real directory, not a symlink: {}",
            path.display()
        );
    }
    Ok(())
}

fn check_vacant(path: &Path) -> Result<()> {
    ensure!(
        metadata(path)?.is_none(),
        "Unmanaged project skill conflicts with {}",
        path.display()
    );
    Ok(())
}

struct SyncLock(PathBuf);

impl SyncLock {
    fn acquire(agents: &Path) -> Result<Self> {
        let path = agents.join(".skillshub-project.lock");
        match fs::create_dir(&path) {
            Ok(()) => Ok(Self(path)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                bail!("Another project sync is active or left a lock at {}", path.display());
            }
            Err(error) => Err(error).with_context(|| format!("Locking project at {}", path.display())),
        }
    }
}

impl Drop for SyncLock {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::portable_path;

    #[test]
    fn portable_paths_reject_escaping_and_device_names() {
        assert!(portable_path("skills/team review/SKILL.md"));
        for path in [
            "/absolute",
            "skills//review",
            "skills/./review",
            "skills/../review",
            "skills/.GiT/config",
            "C:/review",
            "skills\\review",
            "skills/review:stream",
            "skills/review. ",
            "skills/NUL.txt",
            "skills/COM¹",
        ] {
            assert!(!portable_path(path), "accepted unsafe path {path:?}");
        }
    }
}
