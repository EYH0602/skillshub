use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

const MANIFEST: &str = "skillshub.yaml";
const INVENTORY: &str = ".agents/.skillshub-project.json";
const SKILL: &str = "skills/review/SKILL.md";

struct Fixture {
    root: TempDir,
    home: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        fs::create_dir(&home).unwrap();
        Self { root, home }
    }

    fn command(&self, executable: &str, cwd: &Path) -> Command {
        let mut command = Command::new(executable);
        command
            .current_dir(cwd)
            .env("HOME", &self.home)
            .env("SKILLSHUB_TEST_HOME", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("GIT_CONFIG_GLOBAL", self.home.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CEILING_DIRECTORIES", self.root.path())
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE");
        command
    }

    fn git(&self, cwd: &Path, args: &[&str]) -> String {
        stdout(self.command("git", cwd).args(args).output().unwrap())
    }

    fn directory(&self, name: &str) -> PathBuf {
        let path = self.root.path().join(name);
        fs::create_dir(&path).unwrap();
        path
    }

    fn repo(&self, name: &str) -> PathBuf {
        let path = self.directory(name);
        self.git(&path, &["init", "-q"]);
        path
    }

    fn commit(&self, repo: &Path, message: &str) -> String {
        self.git(repo, &["add", "-A"]);
        self.git(
            repo,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-qm",
                message,
            ],
        );
        self.git(repo, &["rev-parse", "HEAD"]).trim().to_owned()
    }

    fn source(&self) -> (PathBuf, String) {
        let source = self.repo("source repo");
        put(
            &source,
            SKILL,
            "---\nname: review\ndescription: test\n---\nOld instructions\n",
        );
        put(&source, "skills/review/references/checklist.txt", "pinned checklist\n");
        let commit = self.commit(&source, "first revision");
        (source, commit)
    }

    fn project(&self, cwd: &Path, command: &str) -> Output {
        self.command(env!("CARGO_BIN_EXE_skillshub"), cwd)
            .args(["project", command])
            .output()
            .unwrap()
    }
}

fn put(base: &Path, path: &str, content: &str) {
    let path = base.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn read(base: &Path, path: &str) -> String {
    fs::read_to_string(base.join(path)).unwrap()
}

fn manifest(project: &Path, source: &str, skills: &[(&str, &str, &str)]) {
    let entries: Vec<_> = skills
        .iter()
        .map(|(name, directory, revision)| json!({"name": name, "source": source, "directory": directory, "revision": revision}))
        .collect();
    // JSON is valid YAML and quotes absolute paths and revision strings for us.
    put(project, MANIFEST, &json!({"skills": entries}).to_string());
}

fn stdout(output: Output) -> String {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

fn failure(output: Output, message: &str) {
    assert!(
        !output.status.success(),
        "unexpected success: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(message), "expected {message:?} in {stderr:?}");
}

#[test]
fn project_sync_uses_older_pin_from_nested_cwd() {
    let fixture = Fixture::new();
    let (source, _) = fixture.source();
    put(
        &source,
        "skills/review/.gitattributes",
        "references/checklist.txt export-ignore\n",
    );
    put(&source, "skills/review/scripts/check.sh", "#!/bin/sh\nexit 0\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            source.join("skills/review/scripts/check.sh"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    let pin = fixture.commit(&source, "pin these files");
    let expected = read(&source, SKILL);
    put(&source, SKILL, "newer instructions\n");
    let latest = fixture.commit(&source, "advance branch");
    put(&source, SKILL, "uncommitted instructions\n");
    put(&source, "skills/review/untracked.txt", "untracked\n");

    let project = fixture.repo("project");
    let nested = project.join("deep/work");
    fs::create_dir_all(&nested).unwrap();
    manifest(
        &project,
        source.to_str().unwrap(),
        &[("z-review", "skills/review", &pin), ("a-review", "skills/review", &pin)],
    );

    assert_eq!(
        stdout(fixture.project(&nested, "sync")),
        "Synced 2 project skills in .agents/skills.\n"
    );
    let installed = project.join(".agents/skills/a-review");
    assert!(!installed.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(read(&installed, "SKILL.md"), expected);
    assert_eq!(read(&installed, "references/checklist.txt"), "pinned checklist\n");
    assert_eq!(read(&installed, "scripts/check.sh"), "#!/bin/sh\nexit 0\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_ne!(
            installed
                .join("scripts/check.sh")
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o111,
            0
        );
    }
    assert!(!installed.join("untracked.txt").exists());
    assert!(!nested.join(".agents").exists());
    assert!(!fixture.home.join(".skillshub").exists());
    let list = stdout(fixture.project(&nested, "list"));
    let suffix = format!("\t{pin}\t{}\tskills/review\n", source.display());
    assert_eq!(list, format!("a-review{suffix}z-review{suffix}"));

    manifest(
        &project,
        source.to_str().unwrap(),
        &[("a-review", "skills/review", &latest)],
    );
    stdout(fixture.project(&nested, "sync"));
    assert_eq!(read(&installed, "SKILL.md"), "newer instructions\n");
    assert!(!project.join(".agents/skills/z-review").exists());
}

#[test]
fn project_sync_with_missing_pin_preserves_all_installs_and_inventory() {
    let fixture = Fixture::new();
    let (source, pin) = fixture.source();
    let project = fixture.repo("project");
    let source_path = source.to_str().unwrap();
    manifest(
        &project,
        source_path,
        &[("review", "skills/review", &pin), ("retire", "skills/review", &pin)],
    );
    stdout(fixture.project(&project, "sync"));
    let installed = read(&project, ".agents/skills/review/SKILL.md");
    let inventory = read(&project, INVENTORY);

    put(&source, SKILL, "would replace the installed skill\n");
    let new_pin = fixture.commit(&source, "advance branch");
    let missing = "f".repeat(pin.len());
    manifest(
        &project,
        source_path,
        &[
            ("review", "skills/review", &new_pin),
            ("zzz-missing", "skills/review", &missing),
        ],
    );
    failure(
        fixture.project(&project, "sync"),
        &format!("Cannot fetch pinned commit {missing}"),
    );
    assert_eq!(read(&project, ".agents/skills/review/SKILL.md"), installed);
    assert_eq!(read(&project, ".agents/skills/retire/SKILL.md"), installed);
    assert!(!project.join(".agents/skills/zzz-missing").exists());
    assert_eq!(read(&project, INVENTORY), inventory);
}

#[test]
fn project_sync_keeps_two_projects_and_global_state_isolated() {
    let fixture = Fixture::new();
    let (source, pin) = fixture.source();
    let first = fixture.repo("first");
    let second = fixture.repo("second");
    let source_path = source.to_str().unwrap();
    let old = read(&source, SKILL);
    put(&source, SKILL, "second project's instructions\n");
    let new_pin = fixture.commit(&source, "second project pin");
    manifest(&first, source_path, &[("review", "skills/review", &pin)]);
    manifest(&second, source_path, &[("review", "skills/review", &new_pin)]);

    // A legacy install would trigger migration if project commands entered the global path.
    put(&fixture.home, ".skillshub/skills/review/SKILL.md", &old);
    put(&fixture.home, ".skillshub/db.json", "not a valid global database\n");
    put(&fixture.home, ".agents/skills/review/SKILL.md", "global shared skill\n");
    put(&fixture.home, ".claude/skills/review/SKILL.md", "global agent skill\n");
    stdout(fixture.project(&first, "sync"));
    assert_eq!(
        stdout(fixture.project(&second, "list")),
        "No managed project skills installed.\n"
    );
    assert!(!second.join(".agents").exists());
    stdout(fixture.project(&second, "sync"));
    assert_eq!(read(&first, ".agents/skills/review/SKILL.md"), old);
    assert_eq!(
        read(&second, ".agents/skills/review/SKILL.md"),
        "second project's instructions\n"
    );
    let second_inventory = read(&second, INVENTORY);
    manifest(&first, source_path, &[]);
    stdout(fixture.project(&first, "sync"));
    assert!(!first.join(".agents/skills/review").exists());
    assert_eq!(read(&second, INVENTORY), second_inventory);
    assert_eq!(
        read(&second, ".agents/skills/review/SKILL.md"),
        "second project's instructions\n"
    );
    assert_eq!(read(&fixture.home, ".skillshub/skills/review/SKILL.md"), old);
    assert_eq!(
        read(&fixture.home, ".skillshub/db.json"),
        "not a valid global database\n"
    );
    assert_eq!(
        read(&fixture.home, ".agents/skills/review/SKILL.md"),
        "global shared skill\n"
    );
    assert_eq!(
        read(&fixture.home, ".claude/skills/review/SKILL.md"),
        "global agent skill\n"
    );
}

#[test]
fn project_sync_never_adopts_manually_managed_directories() {
    let fixture = Fixture::new();
    let (source, pin) = fixture.source();
    let project = fixture.repo("project");
    let source = source.to_str().unwrap();
    manifest(&project, source, &[("review", "skills/review", &pin)]);
    put(&project, ".agents/skills/review/SKILL.md", "manual\n");
    let conflict = || failure(fixture.project(&project, "sync"), "Unmanaged project skill conflicts");
    conflict();
    assert_eq!(read(&project, ".agents/skills/review/SKILL.md"), "manual\n");
    assert!(!project.join(INVENTORY).exists());

    fs::remove_dir_all(project.join(".agents/skills/review")).unwrap();
    stdout(fixture.project(&project, "sync"));
    fs::remove_dir_all(project.join(".agents/skills/review")).unwrap();
    put(&project, ".agents/skills/review/SKILL.md", "manual replacement\n");
    conflict();
    assert_eq!(
        stdout(fixture.project(&project, "list")),
        "No managed project skills installed.\n"
    );
    manifest(&project, source, &[]);
    stdout(fixture.project(&project, "sync"));
    assert_eq!(read(&project, ".agents/skills/review/SKILL.md"), "manual replacement\n");
}

#[test]
fn project_commands_require_git_and_reject_unsafe_manifest_values() {
    let fixture = Fixture::new();
    let (source, pin) = fixture.source();
    let outside = fixture.directory("outside");
    failure(fixture.project(&outside, "list"), "require a Git working tree");
    failure(fixture.project(&outside, "sync"), "require a Git working tree");
    assert!(!outside.join(".agents").exists());

    let project = fixture.repo("project");
    let source = source.to_str().unwrap();
    failure(fixture.project(&project, "sync"), "Create skillshub.yaml");
    manifest(&project, source, &[("../review", "skills/review", &pin)]);
    failure(fixture.project(&project, "sync"), "Invalid project skill name");
    manifest(&project, source, &[("review", "../source repo/skills/review", &pin)]);
    failure(fixture.project(&project, "sync"), "relative to the Git source root");
    manifest(&project, source, &[("review", "skills/review", "HEAD")]);
    failure(fixture.project(&project, "sync"), "needs a full Git commit ID");
    manifest(&project, "ext::unsupported", &[("review", "skills/review", &pin)]);
    failure(fixture.project(&project, "sync"), "Invalid Git source");
    manifest(
        &project,
        source,
        &[("review", "skills/review", &pin), ("review", "skills/review", &pin)],
    );
    failure(fixture.project(&project, "sync"), "Duplicate project skill");
    assert!(!project.join(".agents").exists());
}

#[cfg(unix)]
#[test]
fn project_sync_never_follows_manifest_source_or_destination_symlinks() {
    use std::os::unix::fs::symlink;

    let fixture = Fixture::new();
    let (source, _) = fixture.source();
    let outside = fixture.directory("outside");
    put(&outside, "SKILL.md", "must stay outside\n");
    symlink(&outside, source.join("redirected-skill")).unwrap();
    symlink(outside.join("SKILL.md"), source.join("skills/review/redirected.txt")).unwrap();
    fs::create_dir(source.join("skills/invalid")).unwrap();
    symlink(outside.join("SKILL.md"), source.join("skills/invalid/SKILL.md")).unwrap();
    let pin = fixture.commit(&source, "add symlinks");
    let source = format!("file://{}", source.display());

    let project = fixture.repo("project");
    manifest(&outside, &source, &[("review", "skills/review", &pin)]);
    symlink(outside.join(MANIFEST), project.join(MANIFEST)).unwrap();
    failure(
        fixture.project(&project, "sync"),
        "Expected a regular file, not a symlink",
    );
    fs::remove_file(project.join(MANIFEST)).unwrap();
    manifest(&project, &source, &[("review", "redirected-skill", &pin)]);
    failure(fixture.project(&project, "sync"), "not a real Git directory");
    manifest(&project, &source, &[("review", "skills/invalid", &pin)]);
    failure(fixture.project(&project, "sync"), "must contain a regular SKILL.md");
    manifest(&project, &source, &[("review", "skills/review", &pin)]);
    stdout(fixture.project(&project, "sync"));
    assert_eq!(
        project
            .join(".agents/skills/review/redirected.txt")
            .symlink_metadata()
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::NotFound
    );

    for (index, level) in [".agents", ".agents/skills", ".agents/skills/review"]
        .iter()
        .enumerate()
    {
        let redirect = fixture.repo(&format!("redirect-{index}"));
        manifest(&redirect, &source, &[("review", "skills/review", &pin)]);
        let link = redirect.join(level);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(&outside, &link).unwrap();
        let message = if index == 2 {
            "Unmanaged project skill conflicts"
        } else {
            "Expected a real directory"
        };
        failure(fixture.project(&redirect, "sync"), message);
        assert_eq!(fs::read_link(&link).unwrap(), outside);
    }
    assert_eq!(read(&outside, "SKILL.md"), "must stay outside\n");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 2);
}

#[test]
fn project_sync_rejects_disallowed_git_url_rewrites() {
    let fixture = Fixture::new();
    let (_, pin) = fixture.source();
    let project = fixture.repo("project");
    let url = "https://git.example.invalid/skills.git";
    fixture.git(
        &project,
        &[
            "config",
            "--global",
            "url.unknown-project-transport::repo.insteadOf",
            url,
        ],
    );
    manifest(&project, url, &[("review", "skills/review", &pin)]);
    failure(
        fixture.project(&project, "sync"),
        "transport 'unknown-project-transport' not allowed",
    );
    assert!(!project.join(INVENTORY).exists());
}
