use anyhow::{Context, Result};
use std::path::{Component, Path, PathBuf};

/// Get home directory - supports test override via SKILLSHUB_TEST_HOME env var
pub fn get_home_dir() -> Option<PathBuf> {
    std::env::var("SKILLSHUB_TEST_HOME")
        .ok()
        .map(PathBuf::from)
        .or_else(dirs::home_dir)
}

/// Get the skillshub home directory (~/.skillshub)
pub fn get_skillshub_home() -> Result<PathBuf> {
    let home = get_home_dir().context("Could not determine home directory")?;
    Ok(home.join(".skillshub"))
}

/// Get the skills installation directory (~/.skillshub/skills)
pub fn get_skills_install_dir() -> Result<PathBuf> {
    Ok(get_skillshub_home()?.join("skills"))
}

/// Get the taps clone directory (~/.skillshub/taps)
pub fn get_taps_clone_dir() -> Result<PathBuf> {
    Ok(get_skillshub_home()?.join("taps"))
}

/// Get the clone directory for a specific tap (~/.skillshub/taps/owner/repo)
pub fn get_tap_clone_dir(tap_name: &str) -> Result<PathBuf> {
    let valid_component = |part: &str| {
        !part.contains(['/', '\\']) && matches!(Path::new(part).components().next(), Some(Component::Normal(_)))
    };
    let valid = match tap_name.split_once('/') {
        Some((owner, repo)) => valid_component(owner) && valid_component(repo),
        None => valid_component(tap_name), // Legacy taps can have a single component.
    };
    if !valid {
        anyhow::bail!("Invalid tap ID: {tap_name}");
    }
    Ok(crate::registry::git::tap_clone_path(&get_taps_clone_dir()?, tap_name))
}

/// Resolve the managed root even before the directory has been created.
pub(crate) fn canonical_managed_root(root: &Path) -> Result<PathBuf> {
    match root.canonicalize() {
        Ok(path) => Ok(path),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound && !root.is_symlink() => Ok(root
            .parent()
            .context("Missing home directory")?
            .canonicalize()?
            .join(".skillshub")),
        Err(err) => Err(err).with_context(|| format!("Failed to resolve {}", root.display())),
    }
}

/// Local sources may neither be in managed storage nor contain it.
pub(crate) fn reject_managed_overlap(source: &Path, managed: &Path) -> Result<()> {
    if source.starts_with(managed) || managed.starts_with(source) {
        anyhow::bail!("Local Git source overlaps managed storage: {}", source.display());
    }
    Ok(())
}

/// Only local taps need these checks. The managed root itself may be relocated
/// with a symlink; no descendant may point back outside that resolved root.
pub(crate) fn check_local_managed_dir(path: &Path, source: &Path) -> Result<()> {
    if !source.is_absolute() {
        anyhow::bail!("Local Git source path is not absolute: {}", source.display());
    }
    let root = get_skillshub_home()?;
    let relative = path.strip_prefix(&root).context("Path is outside managed storage")?;
    let mut current = canonical_managed_root(&root)?;
    reject_managed_overlap(source, &current)?;
    match source.canonicalize() {
        Ok(resolved) => reject_managed_overlap(&resolved, &current)?,
        // A cached install or explicit removal does not require a live source.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err).with_context(|| format!("Failed to resolve {}", source.display())),
    }
    for component in relative.components() {
        let Component::Normal(part) = component else {
            anyhow::bail!("Invalid managed path: {}", path.display());
        };
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => anyhow::bail!("Managed path is not a real directory: {}", current.display()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err).with_context(|| format!("Failed to inspect {}", current.display())),
        }
    }
    Ok(())
}

/// Check if a directory looks like a valid skillshub skills directory
/// (contains at least one subdirectory with a SKILL.md file)
fn is_valid_skills_dir(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let skill_md = entry.path().join("SKILL.md");
            if skill_md.exists() {
                return true;
            }
        }
    }
    false
}

/// Get the embedded skills directory (relative to the binary or from cargo package)
pub fn get_embedded_skills_dir() -> Result<PathBuf> {
    // First, try to find skills relative to the current executable
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            // Check if we're running from the development directory (target/debug or target/release)
            let dev_skills = exe_dir.join("../../skills");
            if is_valid_skills_dir(&dev_skills) {
                return Ok(dev_skills.canonicalize()?);
            }

            // Check for skills in the same directory as the binary
            let local_skills = exe_dir.join("skills");
            if is_valid_skills_dir(&local_skills) {
                return Ok(local_skills);
            }
        }
    }

    // Try current working directory
    let cwd_skills = std::env::current_dir()?.join("skills");
    if is_valid_skills_dir(&cwd_skills) {
        return Ok(cwd_skills);
    }

    // Fallback: check if running from cargo run in the project directory
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let cargo_skills = PathBuf::from(manifest_dir).join("skills");
    if is_valid_skills_dir(&cargo_skills) {
        return Ok(cargo_skills);
    }

    anyhow::bail!("Could not find skills source directory. Run this command from the skillshub repository.")
}

/// Display a path with ~ substituted for home directory
pub fn display_path_with_tilde(path: &Path) -> String {
    if let Some(home) = get_home_dir() {
        if let Ok(stripped) = path.strip_prefix(&home) {
            return format!("~/{}", stripped.display());
        }
    }
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serial_test::serial;

    #[test]
    #[serial]
    fn test_get_home_dir_uses_env_override() {
        // Save original value
        let original = std::env::var("SKILLSHUB_TEST_HOME").ok();

        // Set test override
        std::env::set_var("SKILLSHUB_TEST_HOME", "/test/home");
        let home = get_home_dir().unwrap();
        assert_eq!(home, PathBuf::from("/test/home"));

        // Restore original value
        match original {
            Some(val) => std::env::set_var("SKILLSHUB_TEST_HOME", val),
            None => std::env::remove_var("SKILLSHUB_TEST_HOME"),
        }
    }

    #[test]
    #[serial]
    fn test_get_skillshub_home() {
        let home = get_skillshub_home().unwrap();
        assert!(home.ends_with(".skillshub"));
    }

    #[test]
    #[serial]
    fn test_get_skills_install_dir() {
        let dir = get_skills_install_dir().unwrap();
        assert!(dir.ends_with("skills"));
        assert!(dir.parent().unwrap().ends_with(".skillshub"));
    }

    #[test]
    #[serial]
    fn test_get_taps_clone_dir() {
        let dir = get_taps_clone_dir().unwrap();
        assert!(dir.ends_with("taps"));
        assert!(dir.parent().unwrap().ends_with(".skillshub"));
    }

    #[test]
    #[serial]
    fn test_get_tap_clone_dir() {
        let dir = get_tap_clone_dir("owner/repo").unwrap();
        assert!(dir.ends_with("owner/repo"));
        assert!(dir.parent().unwrap().parent().unwrap().ends_with("taps"));
    }

    #[test]
    #[serial]
    fn test_display_path_with_tilde_home_path() {
        if let Some(home) = dirs::home_dir() {
            let test_path = home.join("some/nested/path");
            let display = display_path_with_tilde(&test_path);
            assert_eq!(display, "~/some/nested/path");
        }
    }

    #[test]
    #[serial]
    fn test_display_path_with_tilde_non_home_path() {
        let test_path = PathBuf::from("/usr/local/bin");
        let display = display_path_with_tilde(&test_path);
        assert_eq!(display, "/usr/local/bin");
    }
}
