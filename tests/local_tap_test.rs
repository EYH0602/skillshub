use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

struct Fixture {
    _temp: TempDir,
    home: PathBuf,
    project: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = TempDir::new().unwrap();
        let home = temp.path().join("home");
        let project = temp.path().join("project");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&project).unwrap();
        Self {
            _temp: temp,
            home,
            project,
        }
    }

    fn command(&self, executable: &str, cwd: &Path) -> Command {
        let mut command = Command::new(executable);
        command
            .current_dir(cwd)
            .env("SKILLSHUB_TEST_HOME", &self.home)
            .env("HOME", &self.home)
            .env("GIT_CONFIG_GLOBAL", self.home.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("NO_COLOR", "1");
        command
    }

    fn git(&self, dir: &Path, args: &[&str]) -> String {
        success(self.command("git", dir).args(args).output().unwrap())
    }

    fn init_repo(&self, dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        self.git(dir, &["init", "-b", "main"]);
        self.git(dir, &["config", "user.name", "Test"]);
        self.git(dir, &["config", "user.email", "test@example.invalid"]);
    }

    fn commit(&self, dir: &Path, message: &str) {
        self.git(dir, &["add", "."]);
        self.git(dir, &["commit", "-m", message]);
    }

    fn cli(&self, args: &[&str]) -> Output {
        self.command(env!("CARGO_BIN_EXE_skillshub"), &self.project)
            .args(args)
            .output()
            .unwrap()
    }

    fn state(&self) -> PathBuf {
        self.home.join(".skillshub")
    }

    fn db(&self) -> Value {
        serde_json::from_slice(&fs::read(self.state().join("db.json")).unwrap()).unwrap()
    }
}

fn success(output: Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn failure(output: Output, message: &str) {
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains(message), "{stderr}");
}

fn skill(path: &Path, name: &str, description: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("---\nname: {name}\ndescription: {description}\n---\n")).unwrap();
}

#[cfg(unix)]
#[test]
fn automatic_install_linking_skips_ignored_agents() {
    let f = Fixture::new();
    let source = f.project.join("repo");
    f.init_repo(&source);
    skill(&source.join("skills/example/SKILL.md"), "example", "Managed");
    f.commit(&source, "initial");
    for name in [".cursor", ".claude"] {
        fs::create_dir(f.home.join(name)).unwrap();
    }
    success(f.cli(&["agents", "ignore", "cursor"]));
    success(f.cli(&["tap", "add", "--local", "repo", "--name", "local/test", "--install"]));
    assert!(!f.home.join(".cursor/skills").exists());
    assert!(f.home.join(".claude/skills/example").is_symlink());
    success(f.cli(&["agents", "unignore", ".cursor"]));
    assert!(!f.home.join(".cursor/skills").exists());
    success(f.cli(&["link"]));
    assert!(f.home.join(".cursor/skills/example").is_symlink());
}

#[test]
fn local_git_tap_installs_and_updates_only_commits_on_the_selected_branch() {
    let f = Fixture::new();
    let tap = "local/my-skills";
    let source_name = "gist.github.com skills";
    let source = f.project.join(source_name);
    let source_skill = source.join("skills/primary/SKILL.md");
    let managed_clone = f.state().join("taps").join(tap);
    let installed = f.state().join("skills").join(tap).join("primary/SKILL.md");
    let read_installed = || fs::read_to_string(&installed).unwrap();
    let branch = "release/skills";

    f.init_repo(&source);
    skill(&source_skill, "primary", "Only on main");
    f.commit(&source, "main snapshot");
    f.git(&source, &["checkout", "-b", branch]);
    skill(&source_skill, "primary", "First release");
    f.commit(&source, "first release");
    let first_release = f.git(&source, &["rev-parse", "HEAD"]);
    skill(&source_skill, "primary", "Uncommitted work");
    f.git(&source, &["add", "skills/primary/SKILL.md"]);
    skill(&source.join("skills/untracked/SKILL.md"), "untracked", "Not committed");

    let add = [
        "tap",
        "add",
        "--local",
        source_name,
        "--name",
        tap,
        "--branch",
        branch,
        "--install",
    ];
    success(f.cli(&add));
    assert!(read_installed().contains("First release"));
    assert!(managed_clone.join(".git/shallow").is_file());
    assert!(!managed_clone.join("skills/untracked").exists());
    assert!(success(f.cli(&["doctor"])).contains("tap 'local/my-skills': clone healthy"));
    assert!(success(f.cli(&["tap", "list"])).contains(tap));
    let db = f.db();
    assert_eq!(db["taps"][tap]["source_kind"], "local_git");
    assert_eq!(db["taps"][tap]["url"], source.canonicalize().unwrap().to_str().unwrap());
    assert_eq!(db["taps"][tap]["branch"], branch);
    failure(f.cli(&add), "already exists");
    failure(
        f.cli(&["add", "https://github.com/local/my-skills/tree/main/skills/other"]),
        "already configured as a local Git tap",
    );

    success(f.cli(&["update", "local/my-skills/primary"]));
    assert!(read_installed().contains("First release"));
    assert!(fs::read_to_string(&source_skill).unwrap().contains("Uncommitted work"));

    skill(&source_skill, "primary", "Second release");
    fs::remove_dir_all(source.join("skills/untracked")).unwrap();
    skill(&source.join("skills/new/SKILL.md"), "new", "Added in second release");
    f.commit(&source, "second release");
    let second_release = f.git(&source, &["rev-parse", "HEAD"]);
    f.git(&source, &["checkout", "main"]);
    success(f.cli(&["tap", "update", tap, "--install-new"]));
    assert!(f.db()["taps"][tap]["cached_registry"]["skills"]["new"].is_object());
    assert!(f.db()["installed"]["local/my-skills/new"].is_object());
    assert!(
        fs::read_to_string(f.state().join("skills/local/my-skills/new/SKILL.md"))
            .unwrap()
            .contains("Added in second release")
    );
    success(f.cli(&["update", "local/my-skills/primary"]));
    assert!(read_installed().contains("Second release"));
    assert!(fs::read_to_string(&source_skill).unwrap().contains("Only on main"));

    // The selected branch can move backwards without changing the source checkout.
    f.git(&source, &["branch", "-f", branch, first_release.trim()]);
    success(f.cli(&["update", "local/my-skills/primary"]));
    assert!(read_installed().contains("First release"));
    f.git(&source, &["branch", "-f", branch, second_release.trim()]);
    success(f.cli(&["update", "local/my-skills/primary"]));
    assert!(read_installed().contains("Second release"));

    let before_failed_refresh = f.db();
    let missing = f.project.join("temporarily moved");
    fs::rename(&source, &missing).unwrap();
    let output = success(f.cli(&["tap", "update", tap, "--prune"]));
    assert!(output.contains("Failed to pull updates"), "{output}");
    fs::create_dir(&source).unwrap();
    let output = success(f.cli(&["update", "local/my-skills/primary", "--prune"]));
    assert!(output.contains("Failed to pull updates"), "{output}");
    failure(f.cli(&["prune", tap]), "source check(s) failed");
    assert!(read_installed().contains("Second release"));
    assert_eq!(f.db(), before_failed_refresh);
    assert!(managed_clone.join("skills/new/SKILL.md").is_file());
    fs::remove_dir(&source).unwrap();
    fs::rename(missing, &source).unwrap();

    // Pruning a confirmed deletion keeps other skills and never edits the source.
    f.git(&source, &["checkout", branch]);
    f.git(&source, &["rm", "skills/new/SKILL.md"]);
    f.commit(&source, "remove new skill");
    success(f.cli(&["prune", tap]));
    assert!(installed.is_file());
    assert!(!installed.parent().unwrap().parent().unwrap().join("new").exists());

    success(f.cli(&["tap", "remove", tap]));
    assert!(!managed_clone.exists());
    assert!(!installed.exists());
    assert!(f.db()["taps"][tap].is_null());
    assert!(source.join(".git").is_dir());
    assert!(fs::read_to_string(source_skill).unwrap().contains("Second release"));
    assert!(f.git(&source, &["status", "--porcelain"]).is_empty());
}

#[test]
fn local_git_tap_requires_a_valid_id_and_repository_root() {
    let f = Fixture::new();
    let repo = f.project.join("repo");
    f.init_repo(&repo);
    skill(&repo.join("subdir/SKILL.md"), "example", "A skill");
    f.commit(&repo, "initial commit");

    failure(f.cli(&["tap", "add", "--local", "repo"]), "--name");
    failure(
        f.cli(&["tap", "add", "owner/repo", "--name", "local/tap"]),
        "cannot be used with",
    );
    failure(
        f.cli(&["tap", "add", "owner/repo", "--local", "repo", "--name", "local/tap"]),
        "cannot be used with",
    );
    for name in [
        "single",
        "../repo",
        "local/..",
        "local/extra/repo",
        "local/repo@sha",
        "local/a\\b",
    ] {
        failure(
            f.cli(&["tap", "add", "--local", "repo", "--name", name]),
            "Invalid tap ID",
        );
    }
    failure(
        f.cli(&["tap", "add", "--local", "repo/subdir", "--name", "local/tap"]),
        "Not a Git repository root",
    );
    failure(
        f.cli(&[
            "tap",
            "add",
            "--local",
            "repo",
            "--name",
            "local/tap",
            "--branch",
            "missing",
        ]),
        "Failed to clone",
    );
    success(f.cli(&["tap", "add", "--local", "repo", "--name", "local/tap"]));
    assert_eq!(
        f.git(&f.state().join("taps/local/tap"), &["branch", "--show-current"])
            .trim(),
        "main"
    );
}

#[test]
fn local_git_tap_rejects_managed_sources_before_migration() {
    let f = Fixture::new();
    let source = f.state().join("skills/legacy");
    f.init_repo(&source);
    skill(&source.join("SKILL.md"), "legacy", "Do not migrate");
    f.commit(&source, "initial commit");

    assert!(!f.state().join("db.json").exists());
    let add = |path: &Path| f.cli(&["tap", "add", "--local", path.to_str().unwrap(), "--name", "local/tap"]);
    failure(add(&source), "overlaps managed storage");
    #[cfg(unix)]
    {
        let alias = f.project.join("legacy alias");
        std::os::unix::fs::symlink(&source, &alias).unwrap();
        failure(add(&alias), "overlaps managed storage");
    }
    assert!(source.join("SKILL.md").is_file());
    assert!(source.join(".git").is_dir());
    assert!(!f.state().join("db.json").exists());

    f.init_repo(&f.home);
    failure(add(&f.home), "overlaps managed storage");
}

#[test]
fn local_git_tap_preserves_unmanaged_install_destination() {
    let f = Fixture::new();
    let source = f.project.join("repo");
    let source_skill = source.join("skills/primary/SKILL.md");
    let dest = f.state().join("skills/local/repo/primary");
    let name = "local/repo/primary";
    f.init_repo(&source);
    skill(&source_skill, "primary", "Committed version");
    f.commit(&source, "initial commit");
    skill(&dest.join("SKILL.md"), "primary", "Manually maintained");
    fs::write(dest.join("note.txt"), "keep this").unwrap();

    let output = success(f.cli(&["tap", "add", "--local", "repo", "--name", "local/repo", "--install"]));
    assert!(output.contains("Install directory already exists"), "{output}");
    failure(f.cli(&["install", name]), "Install directory already exists");
    assert!(f.db()["installed"][name].is_null());
    assert!(fs::read_to_string(dest.join("SKILL.md"))
        .unwrap()
        .contains("Manually maintained"));
    assert_eq!(fs::read_to_string(dest.join("note.txt")).unwrap(), "keep this");

    fs::rename(&dest, f.project.join("manual copy")).unwrap();
    success(f.cli(&["install", name]));
    assert!(success(f.cli(&["install", name])).contains("already installed"));
    assert!(fs::read_to_string(dest.join("SKILL.md"))
        .unwrap()
        .contains("Committed version"));
    fs::write(dest.join("stale.txt"), "removed on managed update").unwrap();
    skill(&source_skill, "primary", "Updated version");
    f.commit(&source, "update skill");
    success(f.cli(&["update", name]));
    assert!(fs::read_to_string(dest.join("SKILL.md"))
        .unwrap()
        .contains("Updated version"));
    assert!(!dest.join("stale.txt").exists());
}

#[cfg(unix)]
#[test]
fn local_git_tap_retained_skill_uninstall_checks_managed_paths() {
    use std::os::unix::fs::symlink;

    let f = Fixture::new();
    let source = f.project.join("repo");
    let source_skill = source.join("skills/primary/SKILL.md");
    let install_root = f.state().join("skills");
    let tap_dir = install_root.join("local/repo");
    let backup = f.project.join("saved installed copy");
    let name = "local/repo/primary";
    f.init_repo(&source);
    skill(&source_skill, "primary", "Original source");
    f.commit(&source, "initial commit");
    success(f.cli(&["tap", "add", "--local", "repo", "--name", "local/repo", "--install"]));
    success(f.cli(&["tap", "remove", "local/repo", "--keep-skills"]));
    let db = f.db();
    assert!(db["taps"]["local/repo"].is_null());
    assert_eq!(
        db["installed"][name]["source_url"],
        source.canonicalize().unwrap().to_str().unwrap()
    );

    fs::rename(&tap_dir, &backup).unwrap();
    symlink(source.join("skills"), &tap_dir).unwrap();
    failure(f.cli(&["uninstall", name]), "Managed path is not a real directory");
    assert!(source_skill.is_file());
    assert!(f.db()["installed"][name].is_object());
    fs::remove_file(&tap_dir).unwrap();
    fs::rename(&backup, &tap_dir).unwrap();

    // The pre-command migration must also leave the original repository alone.
    fs::rename(&install_root, &backup).unwrap();
    symlink(source.join("skills"), &install_root).unwrap();
    failure(f.cli(&["uninstall", name]), "overlaps managed storage");
    assert!(source_skill.is_file());
    fs::remove_file(&install_root).unwrap();
    fs::rename(&backup, &install_root).unwrap();

    success(f.cli(&["uninstall", name]));
    assert!(f.db()["installed"][name].is_null());
    assert!(!tap_dir.join("primary").exists());
    assert!(source_skill.is_file());
}

#[cfg(unix)]
#[test]
fn github_tap_add_install_and_update_with_relocated_managed_root() {
    use std::os::unix::fs::symlink;

    let f = Fixture::new();
    let source = f.project.join("github fixture");
    let source_skill = source.join("skills/primary/SKILL.md");
    let relocated = f.project.join("managed storage");
    let tap = "owner/remote";
    let name = "owner/remote/primary";
    f.init_repo(&source);
    skill(&source_skill, "primary", "First version");
    f.commit(&source, "initial commit");
    f.git(
        &f.project,
        &[
            "config",
            "--global",
            &format!("url.file://{}.insteadOf", source.display()),
            "https://github.com/owner/remote",
        ],
    );
    skill(&relocated.join("skills/legacy/SKILL.md"), "legacy", "Old layout");
    symlink(&relocated, f.state()).unwrap();

    success(f.cli(&["tap", "add", tap]));
    assert!(relocated.join("skills/EYH0602/skillshub/legacy/SKILL.md").is_file());
    let mut db = f.db();
    db["taps"][tap].as_object_mut().unwrap().remove("source_kind");
    fs::write(relocated.join("db.json"), serde_json::to_vec(&db).unwrap()).unwrap();
    success(f.cli(&["install", name]));
    let installed = relocated.join("skills").join(name).join("SKILL.md");
    assert!(fs::read_to_string(&installed).unwrap().contains("First version"));

    skill(&source_skill, "primary", "Second version");
    f.commit(&source, "update skill");
    success(f.cli(&["tap", "update", tap]));
    success(f.cli(&["update", name]));
    assert!(fs::read_to_string(installed).unwrap().contains("Second version"));
    assert!(relocated.join("taps/owner/remote/.git").is_dir());
}

#[cfg(unix)]
#[test]
fn local_git_tap_never_follows_symlinks_in_managed_clone_paths() {
    use std::os::unix::fs::symlink;

    let f = Fixture::new();
    let source = f.project.join("repo");
    let alias = f.project.join("source alias");
    f.init_repo(&source);
    skill(
        &source.join("skills/primary/SKILL.md"),
        "primary",
        "Keep this repository",
    );
    f.commit(&source, "initial commit");
    symlink(&source, alias).unwrap();

    let add = ["tap", "add", "--local", "source alias", "--name", "local/repo"];
    symlink(&source, f.state()).unwrap();
    failure(f.cli(&add), "overlaps managed storage");
    assert!(!source.join("db.json").exists());
    fs::remove_file(f.state()).unwrap();
    let relocated = f.project.join("managed storage");
    fs::create_dir(&relocated).unwrap();
    symlink(&relocated, f.state()).unwrap();

    let cache_owner = f.state().join("taps/local");
    fs::create_dir_all(cache_owner.parent().unwrap()).unwrap();
    symlink(&f.project, &cache_owner).unwrap();
    failure(f.cli(&add), "Managed path is not a real directory");
    assert!(source.join(".git").is_dir());

    fs::remove_file(&cache_owner).unwrap();
    success(f.cli(&add));
    assert!(relocated.join("taps/local/repo/.git").is_dir());
    assert!(success(f.cli(&["doctor"])).contains("tap 'local/repo': clone healthy"));
    assert_eq!(
        f.db()["taps"]["local/repo"]["url"],
        source.canonicalize().unwrap().to_str().unwrap()
    );

    // Installing newly discovered skills must also reject redirected install paths.
    let install_owner = relocated.join("skills/local");
    fs::create_dir_all(install_owner.parent().unwrap()).unwrap();
    symlink(&source, &install_owner).unwrap();
    skill(
        &source.join("skills/new/SKILL.md"),
        "new",
        "Only install inside managed storage",
    );
    f.commit(&source, "add a new skill");
    let output = success(f.cli(&["tap", "update", "local/repo", "--install-new"]));
    assert!(output.contains("Managed path is not a real directory"), "{output}");
    assert!(!source.join("repo").exists());
    assert!(f.db()["installed"]["local/repo/new"].is_null());
    fs::remove_file(install_owner).unwrap();

    fs::remove_dir_all(&cache_owner).unwrap();
    symlink(&f.project, &cache_owner).unwrap();
    failure(
        f.cli(&["tap", "remove", "local/repo"]),
        "Managed path is not a real directory",
    );
    success(f.cli(&["clean", "all", "--confirm"]));
    assert!(source.join(".git").is_dir());
    assert!(source.join("skills/primary/SKILL.md").is_file());
}

#[test]
fn duplicate_skill_warning_names_tap_and_the_kept_and_skipped_paths() {
    let f = Fixture::new();
    let source = f.project.join("dupes");
    f.init_repo(&source);
    skill(&source.join("SKILL.md"), "humanizer", "Root copy");
    skill(&source.join("skills/humanizer/SKILL.md"), "humanizer", "Nested copy");
    f.commit(&source, "duplicate skill names");

    let output = f.cli(&["tap", "add", "--local", "dupes", "--name", "local/dupes"]);
    let stderr = String::from_utf8(output.stderr.clone()).unwrap();
    success(output);

    let db = f.db();
    let entry = &db["taps"]["local/dupes"]["cached_registry"]["skills"]["humanizer"];
    assert_eq!(entry["path"], "skills/humanizer");
    let expected = "  ! Duplicate skill name 'humanizer' in tap 'local/dupes': \
                    kept skills/humanizer/SKILL.md, skipped SKILL.md (SKILL.md differs)\n";
    assert!(stderr.contains(expected), "{stderr}");
}

#[test]
fn identical_skill_copies_are_deduplicated_unless_a_companion_file_is_missing() {
    let f = Fixture::new();
    let source = f.project.join("copies");
    f.init_repo(&source);
    skill(&source.join("SKILL.md"), "humanizer", "Same text");
    skill(&source.join("skill/humanizer/SKILL.md"), "humanizer", "Same text");
    fs::write(source.join("README.md"), "Repository file").unwrap();
    f.commit(&source, "identical copies");

    let output = f.cli(&["tap", "add", "--local", "copies", "--name", "local/copies", "--install"]);
    let stderr = String::from_utf8(output.stderr.clone()).unwrap();
    success(output);
    assert!(!stderr.contains("Duplicate skill name"), "{stderr}");
    let db = f.db();
    let entry = &db["taps"]["local/copies"]["cached_registry"]["skills"]["humanizer"];
    assert_eq!(entry["path"], "skill/humanizer");

    // Both copies now need a script that only the root one has, so an update
    // must switch to the root copy instead of installing a broken skill.
    for path in ["SKILL.md", "skill/humanizer/SKILL.md"] {
        skill(&source.join(path), "humanizer", "Run scripts/run.sh");
    }
    fs::create_dir(source.join("scripts")).unwrap();
    fs::write(source.join("scripts/run.sh"), "true").unwrap();
    f.commit(&source, "add script");

    let output = f.cli(&["update", "local/copies/humanizer"]);
    let stderr = String::from_utf8(output.stderr.clone()).unwrap();
    success(output);
    let expected = "kept SKILL.md, skipped skill/humanizer/SKILL.md (the skipped copy has no scripts/run.sh)";
    assert!(stderr.contains(expected), "{stderr}");
    let installed = f.home.join(".skillshub/skills/local/copies/humanizer");
    assert!(installed.join("scripts/run.sh").is_file());
    assert_eq!(f.db()["installed"]["local/copies/humanizer"]["source_path"], "");
}

#[test]
fn root_install_moves_to_the_nested_copy_only_when_the_commit_changes() {
    let f = Fixture::new();
    let source = f.project.join("copies");
    f.init_repo(&source);
    skill(&source.join("SKILL.md"), "humanizer", "Same text");
    fs::write(source.join("README.md"), "Repository file").unwrap();
    f.commit(&source, "root copy");
    success(f.cli(&["tap", "add", "--local", "copies", "--name", "local/copies", "--install"]));

    let installed = f.home.join(".skillshub/skills/local/copies/humanizer");
    let source_path = || f.db()["installed"]["local/copies/humanizer"]["source_path"].clone();
    success(f.cli(&["update", "local/copies/humanizer"]));
    assert_eq!(source_path(), "");
    assert!(installed.join("README.md").is_file());

    skill(&source.join("skills/humanizer/SKILL.md"), "humanizer", "Same text");
    f.commit(&source, "add nested copy");
    success(f.cli(&["update", "local/copies/humanizer"]));
    assert_eq!(source_path(), "skills/humanizer");
    assert!(installed.join("SKILL.md").is_file());
    assert!(!installed.join("README.md").exists());
}
