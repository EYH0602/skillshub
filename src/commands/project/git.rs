use anyhow::{bail, ensure, Context, Result};
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

pub(super) fn project_root() -> Result<PathBuf> {
    let cwd = std::env::current_dir()?.canonicalize()?;
    let root =
        run(git(&cwd).args(["rev-parse", "--show-toplevel"])).context("Project commands require a Git working tree")?;
    let root = std::str::from_utf8(&root)?
        .strip_suffix('\n')
        .context("Invalid Git working tree path")?;
    let root = Path::new(root).canonicalize()?;
    ensure!(
        cwd.starts_with(&root),
        "Current directory is outside the Git working tree"
    );
    Ok(root)
}

pub(super) fn transport(source: &str) -> Result<&'static str> {
    ensure!(
        !source.chars().any(char::is_control),
        "Invalid control character in Git source"
    );
    if source.starts_with("https://") {
        Ok("https")
    } else if source.starts_with("ssh://") {
        Ok("ssh")
    } else if source.starts_with("file://") || Path::new(source).is_absolute() {
        Ok("file")
    } else {
        bail!("Use an https://, ssh://, or file:// Git URL, or an absolute local repository path")
    }
}

pub(super) fn clone_source(stage: &Path, source: &str) -> Result<TempDir> {
    let clone = tempfile::tempdir_in(stage)?;
    run(remote_git(clone.path(), source)?.args([
        "clone",
        "--bare",
        "--no-local",
        "--no-single-branch",
        "--reject-shallow",
        "--template=",
        "--",
        source,
        ".",
    ]))
    .with_context(|| format!("Cloning project Git source {source}"))?;
    Ok(clone)
}

pub(super) fn materialize(repo: &Path, source: &str, revision: &str, dir: &str, dest: &Path) -> Result<()> {
    // An annotated tag object or a SHA-256 abbreviation must not pass as an exact commit ID.
    let resolves = || -> Result<bool> {
        let query = format!("{revision}^{{commit}}");
        let output = git(repo)
            .args(["rev-parse", "--verify", "--end-of-options", &query])
            .output()?;
        Ok(output.status.success() && output.stdout.strip_suffix(b"\n") == Some(revision.as_bytes()))
    };
    if !resolves()? {
        run(remote_git(repo, source)?.args(["fetch", "--no-tags", "origin", revision]))
            .with_context(|| format!("Cannot fetch pinned commit {revision} from {source}"))?;
        ensure!(resolves()?, "Source {source} does not contain exact commit {revision}");
    }

    let tree = if dir == "." {
        format!("{revision}^{{tree}}")
    } else {
        format!("{revision}:{dir}")
    };
    let kind = run(git(repo).args(["cat-file", "-t", &tree])).with_context(|| format!("Missing directory {dir:?}"))?;
    ensure!(kind == b"tree\n", "Source path {dir:?} is not a real Git directory");
    let entries = run(git(repo).args(["ls-tree", "-rtz", "--full-tree", &tree]))?;
    let entries = std::str::from_utf8(&entries).context("Non-UTF-8 path in the source skill")?;
    copy_tree(repo, entries, dest)
}

// Copy stored Git blobs, not a checkout (which could apply filters), an archive
// (which could honor export-ignore), or any path reached through a source symlink.
fn copy_tree(repo: &Path, entries: &str, dest: &Path) -> Result<()> {
    let mut child = git(repo)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("Starting git cat-file")?;
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut header = String::new();
    let result = (|| -> Result<()> {
        let mut has_skill_file = false;
        for entry in entries.split_terminator('\0') {
            let (record, path) = entry.split_once('\t').context("Invalid Git tree entry")?;
            let (mode, oid) = record.rsplit_once(' ').context("Missing object ID in Git tree entry")?;
            if matches!(mode, "120000 blob" | "160000 commit") {
                continue; // Symlinks and submodules aren't project skill files.
            }
            ensure!(super::portable_path(path), "Unsafe Git tree path {path:?}");
            let dest = dest.join(path);
            match mode {
                "040000 tree" => fs::create_dir(&dest).with_context(|| format!("Creating {}", dest.display()))?,
                "100644 blob" | "100755 blob" => {
                    let mut options = OpenOptions::new();
                    options.write(true).create_new(true);
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::OpenOptionsExt;
                        options.mode(if mode == "100755 blob" { 0o755 } else { 0o644 });
                    }
                    let mut file = options
                        .open(&dest)
                        .with_context(|| format!("Creating {}", dest.display()))?;
                    writeln!(input, "{oid}")?;
                    header.clear();
                    output.read_line(&mut header)?;
                    let size: u64 = header
                        .strip_prefix(oid)
                        .and_then(|header| header.strip_prefix(" blob "))
                        .and_then(|size| size.strip_suffix('\n'))
                        .context("Invalid Git blob header")?
                        .parse()?;
                    let copied = io::copy(&mut output.by_ref().take(size), &mut file)?;
                    let mut separator = [0];
                    output.read_exact(&mut separator)?;
                    ensure!(copied == size && separator == [b'\n'], "Invalid Git blob contents");
                    has_skill_file |= path == "SKILL.md";
                }
                _ => bail!("Unsupported Git tree entry {mode} at {path:?}"),
            }
        }
        ensure!(
            has_skill_file,
            "Source skill directory must contain a regular SKILL.md file"
        );
        Ok(())
    })();
    drop(input);
    drop(output);
    let status = child.wait();
    result?;
    ensure!(status?.success(), "git cat-file failed");
    Ok(())
}

fn git(cwd: &Path) -> Command {
    let mut command = Command::new("git");
    command.current_dir(cwd).arg("--no-replace-objects");
    // Do not inherit Git's repository overrides, e.g. when run from a Git hook.
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_SHALLOW_FILE",
        "GIT_NAMESPACE",
        "GIT_PREFIX",
        "GIT_GRAFT_FILE",
        "GIT_QUARANTINE_PATH",
    ] {
        command.env_remove(key);
    }
    command
}

fn remote_git(cwd: &Path, source: &str) -> Result<Command> {
    let mut command = git(cwd);
    // Enforce the same allowlist after Git URL rewriting, blocking custom transports such as ext::.
    command.env("GIT_ALLOW_PROTOCOL", transport(source)?);
    Ok(command)
}

fn run(command: &mut Command) -> Result<Vec<u8>> {
    let Output { status, stdout, stderr } = command.output().context("Could not run git")?;
    ensure!(
        status.success(),
        "Git failed: {}",
        String::from_utf8_lossy(&stderr).trim()
    );
    Ok(stdout)
}

#[cfg(test)]
mod tests {
    use super::transport;

    #[test]
    fn only_explicit_git_transports_are_supported() {
        for (source, expected) in [
            ("https://git.example/skills.git", "https"),
            ("ssh://git@git.example/work/skills.git", "ssh"),
            ("file:///tmp/skills", "file"),
        ] {
            assert_eq!(transport(source).unwrap(), expected);
        }
        for source in [
            "ext::unsupported",
            "other::repo",
            "http://example.org/skills",
            "git@example.org:skills",
            "../repo",
        ] {
            assert!(transport(source).is_err(), "accepted unsupported source {source:?}");
        }
    }
}
