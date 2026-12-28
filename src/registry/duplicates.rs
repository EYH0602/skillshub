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

/// Result of comparing the kept copy of a skill with another one.
#[derive(Default)]
struct Comparison {
    /// Why the other copy cannot be dropped silently
    differences: Vec<String>,
    /// The copies agree on everything they share, and only the other copy has
    /// all the files the skill refers to
    other_is_complete: bool,
}

/// Choose between the copies of one skill, given as directories relative to
/// `clone_dir` in [`copy_priority`] order.
///
/// The first copy is used unless it lacks a file the skill refers to and a
/// later copy with the same `SKILL.md` has it. Returns the index of the copy
/// used, and the index of every other copy that is not interchangeable with it,
/// with the reason.
pub(super) fn choose_copy(clone_dir: &Path, dirs: &[&str]) -> (usize, Vec<(usize, String)>) {
    let mut kept = 0;
    for other in 1..dirs.len() {
        if compare_copies(clone_dir, dirs[kept], dirs[other]).is_ok_and(|c| c.other_is_complete) {
            kept = other;
        }
    }
    let conflicts = (0..dirs.len())
        .filter(|other| *other != kept)
        .filter_map(|other| copy_difference(clone_dir, dirs[kept], dirs[other]).map(|reason| (other, reason)))
        .collect();
    (kept, conflicts)
}

/// Why the `skipped` copy cannot be dropped silently, or `None` when the two
/// copies are interchangeable.
fn copy_difference(clone_dir: &Path, kept: &str, skipped: &str) -> Option<String> {
    match compare_copies(clone_dir, kept, skipped) {
        Ok(comparison) if comparison.differences.is_empty() => None,
        Ok(comparison) => Some(comparison.differences.join("; ")),
        Err(err) => Some(format!("the copies could not be compared: {:#}", err)),
    }
}

fn compare_copies(clone_dir: &Path, kept: &str, skipped: &str) -> Result<Comparison> {
    let kept_root = clone_dir.join(kept);
    let skipped_root = clone_dir.join(skipped);
    let kept_files = companion_files(&kept_root, &skipped_root)?;
    let skipped_files = companion_files(&skipped_root, &kept_root)?;

    let mut differences = Vec::new();
    if !same_file(&kept_root.join(SKILL_FILE), &skipped_root.join(SKILL_FILE))? {
        differences.push("SKILL.md differs".to_string());
    } else {
        for (relative, kept_path) in &kept_files {
            if let Some(skipped_path) = skipped_files.get(relative) {
                if !same_file(kept_path, skipped_path)? {
                    differences.push(format!("{} differs", relative.display()));
                    break;
                }
            }
        }
    }
    let conflicting = !differences.is_empty();

    // The tap root also holds repository files (README, CI, tests), so a file
    // found only there counts only if the skill may use it. Any other
    // directory belongs to the skill, so every file in it counts.
    let references = if kept.is_empty() {
        References::read(&skipped_root, &skipped_files)?
    } else {
        References::read(&kept_root, &kept_files)?
    };
    let missing = |files: &BTreeMap<PathBuf, PathBuf>, others: &BTreeMap<PathBuf, PathBuf>| -> Vec<PathBuf> {
        files
            .keys()
            .filter(|file| !others.contains_key(*file))
            .cloned()
            .collect()
    };
    let missing_in_kept = missing(&skipped_files, &kept_files);
    let missing_in_skipped = missing(&kept_files, &skipped_files);
    // Name a file the skill refers to rather than one that merely differs
    let used = |files: &[PathBuf]| files.iter().find(|file| references.mentions(file)).cloned();
    let used_in_skipped = used(&missing_in_kept);
    let used_in_kept = used(&missing_in_skipped);
    let other_is_complete = !conflicting && used_in_skipped.is_some() && used_in_kept.is_none();

    let reported = |dir: &str, used: Option<PathBuf>, files: &[PathBuf]| {
        used.or_else(|| files.first().filter(|_| !dir.is_empty()).cloned())
    };
    if let Some(file) = reported(skipped, used_in_skipped, &missing_in_kept) {
        differences.push(format!("the kept copy has no {}", file.display()));
    }
    if let Some(file) = reported(kept, used_in_kept, &missing_in_skipped) {
        differences.push(format!("the skipped copy has no {}", file.display()));
    }

    // Relative paths that leave the skill directory resolve differently from
    // each location.
    if differences.is_empty() {
        if let Some(path) = references.outside {
            differences.push(format!("the skill refers to {}, outside its directory", path));
        }
    }
    Ok(Comparison {
        differences,
        other_is_complete,
    })
}

/// Files of the skill in `root`, keyed by relative path, without its
/// `SKILL.md`, `.git`, and the `other` copy when that is nested in `root`.
/// Symlinks are left out because installs skip them.
fn companion_files(root: &Path, other: &Path) -> Result<BTreeMap<PathBuf, PathBuf>> {
    let mut files = BTreeMap::new();
    let walk = WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || (e.file_name() != ".git" && e.path() != other));
    for entry in walk {
        let entry = entry?;
        let relative = entry.path().strip_prefix(root)?;
        if entry.file_type().is_file() && relative != Path::new(SKILL_FILE) {
            files.insert(relative.to_path_buf(), entry.path().to_path_buf());
        }
    }
    Ok(files)
}

/// Compare content and executable bit.
fn same_file(a: &Path, b: &Path) -> Result<bool> {
    let metadata = |path: &Path| fs::metadata(path).with_context(|| format!("cannot read {}", path.display()));
    let (a_meta, b_meta) = (metadata(a)?, metadata(b)?);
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
    /// Lowercase words of the companion files
    companion_words: HashSet<String>,
    /// Directories that hold the skill's own code
    code_dirs: Vec<PathBuf>,
    /// First relative path that leaves the skill directory
    outside: Option<String>,
}

impl References {
    fn read(root: &Path, files: &BTreeMap<PathBuf, PathBuf>) -> Result<Self> {
        let mut references = Self {
            text: String::new(),
            words: HashSet::new(),
            path_words: HashSet::new(),
            companion_words: HashSet::new(),
            code_dirs: Vec::new(),
            outside: None,
        };
        references.add(Path::new(SKILL_FILE), &read(&root.join(SKILL_FILE))?);
        for (relative, path) in files {
            let content = read(path)?;
            references.add(relative, &content);
            if is_code(relative) || content.starts_with(b"#!") || is_executable(&fs::metadata(path)?) {
                let dir = relative.parent().unwrap_or(Path::new(""));
                references.code_dirs.push(dir.to_path_buf());
            }
        }
        Ok(references)
    }

    fn add(&mut self, file: &Path, content: &[u8]) {
        let text = String::from_utf8_lossy(content).replace("%20", " ").replace('\\', "/");
        let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '-';

        let mut end = 0;
        let mut previous = "";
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
                || matches!(previous, "import" | "from" | "-m")
            {
                self.path_words.insert(word.to_lowercase());
            }
            self.words.insert(word.to_string());
            self.words.insert(word.to_lowercase());
            if file != Path::new(SKILL_FILE) {
                self.companion_words.insert(word.to_lowercase());
            }
            previous = word;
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

    /// Whether the skill may use the file at `relative`.
    fn mentions(&self, relative: &Path) -> bool {
        // Code can load files next to it without naming them, for example with
        // a glob or a package import.
        if self.code_dirs.iter().any(|dir| relative.starts_with(dir)) {
            return true;
        }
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
        if self.text.contains(&name.to_lowercase()) {
            return true;
        }
        // Names without their extension: `python -m helper`, "the style-guide",
        // or `require("./data")` in a companion file. A single common word in
        // SKILL.md is not enough for other files.
        let Some(stem) = relative.file_stem().map(|stem| stem.to_string_lossy().to_lowercase()) else {
            return false;
        };
        self.companion_words.contains(&stem)
            || (self.words.contains(&stem) && (is_code(relative) || stem.contains(['-', '_'])))
    }
}

fn is_code(file: &Path) -> bool {
    file.extension()
        .is_some_and(|ext| CODE_EXTENSIONS.iter().any(|code| ext.eq_ignore_ascii_case(code)))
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
            ("Run python -m helper", "helper/__main__.py"),
            ("Follow the style-guide", "docs/style-guide.md"),
            ("Follow LICENSE", "LICENSE"),
        ] {
            assert_eq!(
                root_difference(body, &[(file, "content")]),
                Some(format!("the kept copy has no {file}")),
                "{body}"
            );
            // The root copy is used instead, so the file stays available
            let temp = tap(&[("SKILL.md", body), ("skills/demo/SKILL.md", body), (file, "content")]);
            let (kept, conflicts) = choose_copy(temp.path(), &[NESTED, ""]);
            assert_eq!(kept, 1, "{body}");
            assert_eq!(conflicts, [(0, format!("the skipped copy has no {file}"))]);
        }
    }

    #[test]
    fn root_files_a_companion_may_load_matter() {
        // The nested copy has scripts/run.py but not what the script needs
        for (script, file) in [
            ("import helper", "scripts/helper.py"),
            ("import helper", "scripts/helper/__init__.py"),
            ("glob('*.json')", "scripts/data.json"),
            ("require('../config')", "config.json"),
            ("open(root / 'data' / name)", "data/table.csv"),
        ] {
            let temp = tap(&[
                ("SKILL.md", "Run scripts/run.py"),
                ("skills/demo/SKILL.md", "Run scripts/run.py"),
                ("scripts/run.py", script),
                ("skills/demo/scripts/run.py", script),
                (file, "content"),
                ("README.md", "repository"),
            ]);
            let (kept, conflicts) = choose_copy(temp.path(), &[NESTED, ""]);
            assert_eq!(kept, 1, "{script}");
            assert_eq!(conflicts, [(0, format!("the skipped copy has no {file}"))]);
        }
    }

    #[test]
    fn priority_holds_when_no_copy_is_clearly_better() {
        let kept = |files: &[(&str, &str)], dirs: &[&str]| {
            let (kept, conflicts) = choose_copy(tap(files).path(), dirs);
            assert_eq!(conflicts.len(), dirs.len() - 1);
            (kept, conflicts[0].1.clone())
        };
        let script = ("scripts/run.sh", "run");
        // Different SKILL.md: still says that the kept copy is incomplete
        assert_eq!(
            kept(
                &[
                    ("SKILL.md", "Other"),
                    ("skills/demo/SKILL.md", "Run scripts/run.sh"),
                    script
                ],
                &[NESTED, ""]
            ),
            (0, "SKILL.md differs; the kept copy has no scripts/run.sh".to_string())
        );
        // Each copy lacks a file of the other
        let body = "Run scripts/run.sh and read more.md";
        assert_eq!(
            kept(
                &[
                    ("SKILL.md", body),
                    ("skills/demo/SKILL.md", body),
                    script,
                    ("skills/demo/more.md", "x")
                ],
                &[NESTED, ""]
            ),
            (
                0,
                "the kept copy has no scripts/run.sh; the skipped copy has no more.md".to_string()
            )
        );
        // The missing file is not used by the skill
        assert_eq!(
            kept(
                &[("a/SKILL.md", "Body"), ("b/SKILL.md", "Body"), ("b/LICENSE", "MIT")],
                &["a", "b"]
            )
            .0,
            0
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
        assert_eq!(
            difference(&[("b/SKILL.md", "Other"), ("b/data.txt", "y")]).unwrap(),
            "SKILL.md differs"
        );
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
    fn executable_bits_are_compared_and_symlinks_count_as_missing() {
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

        // Installs skip symlinks, so a link does not provide the file it names
        fs::remove_file(&run).unwrap();
        symlink("../b/run", &run).unwrap();
        assert_eq!(
            copy_difference(temp.path(), "a", "b").unwrap(),
            "the kept copy has no run"
        );
    }

    #[test]
    fn unreadable_copy_is_reported() {
        let temp = tap(&[("a/SKILL.md", "Body")]);
        assert!(copy_difference(temp.path(), "a", "gone")
            .unwrap()
            .starts_with("the copies could not be compared: "));
    }
}
