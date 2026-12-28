//! Same-name `SKILL.md` copies within one tap.
//!
//! Some repositories ship one skill at several paths, usually at the root and
//! in `skills/<name>/`. One copy is used; the others are dropped silently when
//! that loses nothing, and reported otherwise.

use anyhow::{Context, Result};
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

const SKILL_FILE: &str = "SKILL.md";

/// Directories the skill format reserves for companion files.
const COMPANION_DIRS: [&str; 3] = ["scripts", "references", "assets"];

/// Extensions of files that can be used without naming the extension, as in
/// `python -m helper` or `from helper import x`.
const CODE_EXTENSIONS: [&str; 9] = ["py", "sh", "js", "mjs", "cjs", "ts", "rb", "pl", "ps1"];

/// Sort key that decides which copy of `name` is used: `skills/<name>`, then
/// `skill/<name>`, then the tap root, then other directories lexically.
pub(super) fn copy_priority(name: &str, dir: &str) -> (u8, String) {
    let path = Path::new(dir);
    let rank = if path == Path::new("skills").join(name) {
        0
    } else if path == Path::new("skill").join(name) {
        1
    } else if dir.is_empty() {
        2
    } else {
        3
    };
    (rank, dir.to_string())
}

/// Why the `skipped` copy cannot be dropped silently, or `None` when the two
/// copies are interchangeable. Directories are relative to `clone_dir`.
pub(super) fn copy_difference(clone_dir: &Path, kept: &str, skipped: &str) -> Option<String> {
    compare_copies(clone_dir, kept, skipped)
        .unwrap_or_else(|err| Some(format!("the copies could not be compared: {:#}", err)))
}

fn compare_copies(clone_dir: &Path, kept: &str, skipped: &str) -> Result<Option<String>> {
    let kept_root = clone_dir.join(kept);
    let skipped_root = clone_dir.join(skipped);
    if !same_entry(&kept_root.join(SKILL_FILE), &skipped_root.join(SKILL_FILE))? {
        return Ok(Some("SKILL.md differs".to_string()));
    }

    let kept_files = companion_files(&kept_root, &skipped_root)?;
    let skipped_files = companion_files(&skipped_root, &kept_root)?;

    for (relative, kept_path) in &kept_files {
        if let Some(skipped_path) = skipped_files.get(relative) {
            if !same_entry(kept_path, skipped_path)? {
                return Ok(Some(format!("{} differs", relative.display())));
            }
        }
    }

    // The tap root also holds repository files (README, CI, tests), so a file
    // found only there counts only if the skill refers to it. Any other
    // directory belongs to the skill, so every file in it counts.
    let references = if kept.is_empty() {
        References::read(&skipped_root, &skipped_files)?
    } else {
        References::read(&kept_root, &kept_files)?
    };
    let missing = |dir: &str, files: &BTreeMap<PathBuf, PathBuf>, others: &BTreeMap<PathBuf, PathBuf>| {
        files
            .keys()
            .find(|file| !others.contains_key(*file) && (!dir.is_empty() || references.mentions(file)))
            .map(|file| file.display().to_string())
    };
    if let Some(file) = missing(skipped, &skipped_files, &kept_files) {
        return Ok(Some(format!("the kept copy has no {}", file)));
    }
    if let Some(file) = missing(kept, &kept_files, &skipped_files) {
        return Ok(Some(format!("the skipped copy has no {}", file)));
    }

    // Relative paths that leave the skill directory resolve differently from
    // each location.
    Ok(references
        .outside
        .map(|path| format!("the skill refers to {}, outside its directory", path)))
}

/// Files and symlinks of the skill in `root`, keyed by relative path, without
/// its `SKILL.md`, `.git`, and the `other` copy when that is nested in `root`.
fn companion_files(root: &Path, other: &Path) -> Result<BTreeMap<PathBuf, PathBuf>> {
    let mut files = BTreeMap::new();
    let walk = WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || (e.file_name() != ".git" && e.path() != other));
    for entry in walk {
        let entry = entry?;
        let relative = entry.path().strip_prefix(root)?;
        if !entry.file_type().is_dir() && relative != Path::new(SKILL_FILE) {
            files.insert(relative.to_path_buf(), entry.path().to_path_buf());
        }
    }
    Ok(files)
}

/// Compare type, executable bit and content. Symlinks are not followed.
fn same_entry(a: &Path, b: &Path) -> Result<bool> {
    let metadata = |path: &Path| fs::symlink_metadata(path).with_context(|| format!("cannot read {}", path.display()));
    let (a_meta, b_meta) = (metadata(a)?, metadata(b)?);
    if a_meta.file_type() != b_meta.file_type() {
        return Ok(false);
    }
    if a_meta.is_symlink() {
        return Ok(fs::read_link(a)? == fs::read_link(b)?);
    }
    Ok(a_meta.len() == b_meta.len() && is_executable(&a_meta) == is_executable(&b_meta) && read(a)? == read(b)?)
}

#[cfg(unix)]
fn is_executable(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_metadata: &fs::Metadata) -> bool {
    false
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}

/// What the text of a skill refers to. Matching errs towards finding a
/// reference, since a false match only costs a warning.
struct References {
    /// Lowercase text of the skill's files
    text: String,
    /// Words of the text, in original case and in lowercase
    words: HashSet<String>,
    /// Lowercase words used as part of a path, quoted, or called a directory
    path_words: HashSet<String>,
    /// First relative path that leaves the skill directory
    outside: Option<String>,
}

impl References {
    fn read(root: &Path, files: &BTreeMap<PathBuf, PathBuf>) -> Result<Self> {
        let mut references = Self {
            text: String::new(),
            words: HashSet::new(),
            path_words: HashSet::new(),
            outside: None,
        };
        references.add(Path::new(SKILL_FILE), &read(&root.join(SKILL_FILE))?);
        for (relative, path) in files {
            if !fs::symlink_metadata(path)?.is_symlink() {
                references.add(relative, &read(path)?);
            }
        }
        Ok(references)
    }

    fn add(&mut self, file: &Path, content: &[u8]) {
        let text = String::from_utf8_lossy(content).replace("%20", " ").replace('\\', "/");
        let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '-';

        let mut end = 0;
        while let Some(start) = text[end..].find(is_word).map(|i| end + i) {
            end = text[start..].find(|c| !is_word(c)).map_or(text.len(), |i| start + i);
            let word = &text[start..end];
            let before = text[..start].chars().next_back();
            let after = text[end..].chars().next();
            let quoted = matches!(before, Some('`' | '"' | '\'')) && before == after;
            let following = text[end..].trim_start_matches(['`', '"', '\'', '*', ' ']);
            if before == Some('/')
                || after == Some('/')
                || quoted
                || following.starts_with("director")
                || following.starts_with("folder")
            {
                self.path_words.insert(word.to_lowercase());
            }
            self.words.insert(word.to_string());
            self.words.insert(word.to_lowercase());
        }

        if self.outside.is_none() {
            let depth = file.components().count() as i32 - 1;
            self.outside = text
                .split(|c: char| !(is_word(c) || c == '.' || c == '/'))
                .find(|path| leaves_directory(path, depth))
                .map(str::to_string);
        }

        self.text.push_str(&text.to_lowercase());
        self.text.push('\n');
    }

    fn mentions(&self, relative: &Path) -> bool {
        let in_mentioned_dir =
            relative
                .parent()
                .into_iter()
                .flat_map(Path::components)
                .any(|component| match component {
                    Component::Normal(dir) => self.mentions_dir(&dir.to_string_lossy().to_lowercase()),
                    _ => false,
                });
        in_mentioned_dir || self.mentions_file(relative)
    }

    fn mentions_dir(&self, dir: &str) -> bool {
        // "run the script" is enough for scripts/, but words such as
        // "examples" or "tests" are too common to mean a directory.
        if COMPANION_DIRS.contains(&dir) {
            return self.words.contains(dir) || self.words.contains(dir.trim_end_matches('s'));
        }
        if is_plain_word(dir) {
            self.path_words.contains(dir)
        } else {
            self.text.contains(dir)
        }
    }

    fn mentions_file(&self, relative: &Path) -> bool {
        let Some(name) = relative.file_name().map(OsStr::to_string_lossy) else {
            return false;
        };
        // Skills commonly mention SKILL.md itself; another skill's file is
        // recognized by its directory.
        if name == SKILL_FILE {
            return false;
        }
        if is_plain_word(&name) {
            // Case-sensitive, so `license: MIT` does not refer to LICENSE
            return self.words.contains(name.as_ref());
        }
        let is_code = relative
            .extension()
            .is_some_and(|ext| CODE_EXTENSIONS.iter().any(|code| ext.eq_ignore_ascii_case(code)));
        let stem = relative.file_stem().map(|stem| stem.to_string_lossy().to_lowercase());
        self.text.contains(&name.to_lowercase()) || (is_code && stem.is_some_and(|stem| self.words.contains(&stem)))
    }
}

fn is_plain_word(name: &str) -> bool {
    name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

/// Whether `path`, relative to a directory `depth` levels below the skill
/// directory, passes through a directory above the skill.
fn leaves_directory(path: &str, mut depth: i32) -> bool {
    path.split('/').any(|component| {
        match component {
            "" | "." => {}
            ".." => depth -= 1,
            _ => depth += 1,
        }
        depth < 0
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    const NESTED: &str = "skills/demo";

    fn tap(files: &[(&str, &str)]) -> TempDir {
        let temp = TempDir::new().unwrap();
        for (path, content) in files {
            let path = temp.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        temp
    }

    /// Compare a root copy and a nested copy that share the `body` text.
    fn root_difference(body: &str, extra: &[(&str, &str)]) -> Option<String> {
        let mut files = vec![("SKILL.md", body), ("skills/demo/SKILL.md", body)];
        files.extend_from_slice(extra);
        let temp = tap(&files);
        let difference = copy_difference(temp.path(), NESTED, "");
        // Which copy is kept must not decide whether they are interchangeable
        assert_eq!(difference.is_some(), copy_difference(temp.path(), "", NESTED).is_some());
        difference
    }

    #[test]
    fn priority_prefers_conventional_paths_then_root_then_lexical() {
        let mut dirs = vec!["b/demo", "", "a/demo", "skill/demo", "skills/other", "skills/demo"];
        dirs.sort_by_key(|dir| copy_priority("demo", dir));
        assert_eq!(
            dirs,
            ["skills/demo", "skill/demo", "", "a/demo", "b/demo", "skills/other"]
        );
    }

    #[test]
    fn unmentioned_repository_files_do_not_matter() {
        let difference = root_difference(
            "license: MIT\nExamples illustrate phrasing. It tests well.",
            &[
                ("LICENSE", "MIT"),
                ("README.md", "readme, see ../other"),
                ("assets/logo.svg", "logo"),
                ("scripts/validate-package.py", "ci"),
                ("examples/one.md", "example"),
                ("tests/edits.md", "test"),
                ("skill/demo/SKILL.md", "third copy"),
            ],
        );
        assert_eq!(difference, None);
    }

    #[test]
    fn root_files_the_skill_refers_to_matter() {
        for (body, file) in [
            ("Run scripts/run.py", "scripts/run.py"),
            ("Run the bundled script", "scripts/run.py"),
            ("Read every reference", "references/guide.md"),
            ("Use the assets", "assets/logo.svg"),
            ("Read guide.md first", "docs/guide.md"),
            ("Read Guide.md first", "guide.md"),
            ("See `templates`", "templates/a.txt"),
            ("Look in the templates folder", "templates/a.txt"),
            ("Open templates\\a.txt", "templates/a.txt"),
            ("See [guide](my%20guide.md)", "my guide.md"),
            ("Run python -m helper", "helper.py"),
            ("Follow LICENSE", "LICENSE"),
        ] {
            assert_eq!(
                root_difference(body, &[(file, "content")]),
                Some(format!("the kept copy has no {file}")),
                "{body}"
            );
        }
    }

    #[test]
    fn root_files_needed_by_a_companion_file_matter() {
        assert_eq!(
            root_difference(
                "Run run.py",
                &[
                    ("run.py", "import helper"),
                    ("skills/demo/run.py", "import helper"),
                    ("helper.py", "pass"),
                ],
            ),
            Some("the kept copy has no helper.py".to_string())
        );
    }

    #[test]
    fn shared_companion_files_must_match_the_root() {
        let nested = ("skills/demo/scripts/run.py", "one");
        assert_eq!(
            root_difference("Run scripts/run.py", &[nested, ("scripts/run.py", "one")]),
            None
        );
        assert_eq!(
            root_difference("Run scripts/run.py", &[nested, ("scripts/run.py", "two")]),
            Some("scripts/run.py differs".to_string())
        );
        assert_eq!(
            root_difference("Body", &[nested]),
            Some("the skipped copy has no scripts/run.py".to_string())
        );
    }

    #[test]
    fn nested_copies_need_equal_trees() {
        let base = [("a/SKILL.md", "Body"), ("b/SKILL.md", "Body"), ("a/data.txt", "x")];
        let difference = |extra: &[(&str, &str)]| {
            let temp = tap(&[&base, extra].concat());
            copy_difference(temp.path(), "a", "b")
        };
        assert_eq!(difference(&[("b/data.txt", "x")]), None);
        assert_eq!(difference(&[("b/data.txt", "y")]).unwrap(), "data.txt differs");
        assert_eq!(difference(&[]).unwrap(), "the skipped copy has no data.txt");
        assert_eq!(
            difference(&[("b/data.txt", "x"), ("b/more.txt", "x")]).unwrap(),
            "the kept copy has no more.txt"
        );
        assert_eq!(difference(&[("b/SKILL.md", "Other")]).unwrap(), "SKILL.md differs");
    }

    #[test]
    fn relative_paths_matter_only_outside_the_skill() {
        assert_eq!(
            root_difference("Read ../shared/guide.md", &[]).unwrap(),
            "the skill refers to ../shared/guide.md, outside its directory"
        );
        let difference = |path: &str| {
            let temp = tap(&[
                ("a/SKILL.md", "Body"),
                ("b/SKILL.md", "Body"),
                ("a/docs/x.md", path),
                ("b/docs/x.md", path),
            ]);
            copy_difference(temp.path(), "a", "b")
        };
        assert_eq!(difference("See ../data.txt ... and 1..10"), None);
        assert!(difference("See ../../data.txt").is_some());
    }

    #[test]
    #[cfg(unix)]
    fn executable_bits_and_symlinks_are_compared() {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let temp = tap(&[
            ("a/SKILL.md", "Body"),
            ("b/SKILL.md", "Body"),
            ("a/run", "x"),
            ("b/run", "x"),
        ]);
        let run = temp.path().join("a/run");
        fs::set_permissions(&run, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(copy_difference(temp.path(), "a", "b").unwrap(), "run differs");

        // Installs skip symlinks, so a link is not equal to the file it names
        fs::remove_file(&run).unwrap();
        symlink("../b/run", &run).unwrap();
        assert_eq!(copy_difference(temp.path(), "a", "b").unwrap(), "run differs");
    }

    #[test]
    fn unreadable_copy_is_reported() {
        let temp = tap(&[("a/SKILL.md", "Body")]);
        assert!(copy_difference(temp.path(), "a", "gone")
            .unwrap()
            .starts_with("the copies could not be compared: cannot read "));
    }
}
