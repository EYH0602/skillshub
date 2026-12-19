//! Parsing of the `metadata.skillshub-requires` declaration.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde_yaml::Value;

use crate::registry::github::{is_safe_skill_name, is_valid_repo_id};
use crate::registry::models::SkillId;

const KEY: &str = "skillshub-requires";

/// What one SKILL.md declares.
#[derive(Debug, Default)]
pub struct Declaration {
    /// Required skills in declaration order, without duplicates
    pub requires: Vec<SkillId>,
    /// Set when the declaration is readable but should be rewritten
    pub warning: Option<String>,
}

/// Read the dependency declaration from SKILL.md content.
///
/// The key is read from the raw YAML, not from `SkillMetadata`, so that a
/// declaration of the wrong shape is reported as such and never dropped.
pub fn parse_declaration(content: &str) -> Result<Declaration> {
    let Some(yaml) = frontmatter(content) else {
        if content.trim_start_matches('\u{feff}').trim_start().starts_with("---") && has_key_line(content) {
            bail!("frontmatter has no closing `---`, cannot read dependencies");
        }
        return Ok(Declaration::default());
    };
    let root: Value = match serde_yaml::from_str(yaml) {
        Ok(root) => root,
        // The lenient frontmatter parser drops `metadata`, which would hide the key.
        Err(err) if has_key_line(yaml) => {
            return Err(anyhow::Error::new(err).context("invalid YAML, cannot read dependencies"));
        }
        Err(_) => return Ok(Declaration::default()),
    };
    if root.get(KEY).is_some() {
        bail!("`{KEY}` must be nested under `metadata`");
    }
    let Some(value) = root.get("metadata").and_then(|metadata| metadata.get(KEY)) else {
        return Ok(Declaration::default());
    };

    let not_a_list = || {
        format!("`metadata.{KEY}` must be a `|-` block string with one `- owner/repo/skill` line per required skill")
    };
    let (items, warning) = match value {
        Value::Sequence(items) => (
            items.clone(),
            Some(format!(
                "`metadata.{KEY}` is a YAML list; write it as a `|-` block string so other tools can read it"
            )),
        ),
        Value::String(text) => match serde_yaml::from_str(text) {
            Ok(Value::Sequence(items)) => (items, None),
            _ => bail!(not_a_list()),
        },
        _ => bail!(not_a_list()),
    };

    let mut seen = HashSet::new();
    let mut requires = Vec::new();
    for item in &items {
        let id = parse_entry(item)?;
        if seen.insert(id.full_name()) {
            requires.push(id);
        }
    }
    Ok(Declaration { requires, warning })
}

fn has_key_line(text: &str) -> bool {
    text.lines()
        .any(|line| line.trim_start().starts_with("skillshub-requires:"))
}

/// The text between the opening `---` and the closing one. A `---` at the start
/// of a line wins over one inside a value; `parse_frontmatter` accepts either.
fn frontmatter(content: &str) -> Option<&str> {
    let (_, rest) = content.split_once("---")?;
    let end = rest.find("\n---").or_else(|| rest.find("---"))?;
    Some(&rest[..end])
}

/// Parse one `owner/repo/skill` entry. Stricter than `SkillId::parse`.
fn parse_entry(item: &Value) -> Result<SkillId> {
    let Some(raw) = item.as_str() else {
        bail!("invalid `{KEY}` entry {item:?}: expected an owner/repo/skill string");
    };
    let ascii_part =
        |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    if let [owner, repo, skill] = raw.split('/').collect::<Vec<_>>()[..] {
        let tap = format!("{owner}/{repo}");
        if [owner, repo, skill].into_iter().all(ascii_part) && is_valid_repo_id(&tap) && is_safe_skill_name(skill) {
            return Ok(SkillId {
                tap,
                skill: skill.to_string(),
            });
        }
    }
    let hint = if raw.contains('@') {
        "; commit pins are not supported"
    } else if raw.contains(" - ") {
        "; a `>` block joins the lines, use `|-`"
    } else {
        ""
    };
    bail!("invalid `{KEY}` entry {raw:?}: expected owner/repo/skill using ASCII letters, digits, '-', '_', '.'{hint}")
}

/// Read `SKILL.md` from a skill directory, refusing a symlink. Bytes that are
/// not UTF-8 are replaced, so that they do not stop an install.
pub(super) fn read_skill_md(skill_dir: &Path) -> Result<String> {
    let path = skill_dir.join("SKILL.md");
    let read_error = || format!("Failed to read {}", path.display());
    if fs::symlink_metadata(&path).with_context(read_error)?.is_symlink() {
        bail!("Refusing to read symlinked {}", path.display());
    }
    let bytes = fs::read(&path).with_context(read_error)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::deps::tests::{md, requiring};

    fn declared(content: &str) -> Vec<String> {
        let declaration = parse_declaration(content).unwrap();
        declaration.requires.iter().map(SkillId::full_name).collect()
    }

    fn parse_error(frontmatter: &str) -> String {
        format!("{:#}", parse_declaration(&md(frontmatter)).unwrap_err())
    }

    #[test]
    fn parses_block_string_and_ignores_duplicates() {
        let content = requiring(&["o/r/one", "O-2/r.js/two_2", "o/r/one"]);
        assert_eq!(declared(&content), ["o/r/one", "O-2/r.js/two_2"]);
        assert!(parse_declaration(&content).unwrap().warning.is_none());
    }

    #[test]
    fn no_declaration_means_no_requirements() {
        for content in [
            "# No frontmatter".to_string(),
            md("description: d"),
            md("metadata:\n  author: me"),
            md("metadata:\n  skillshub-requires: '[]'"),
            // Lenient fallback without the key
            md("description: a: b\nmetadata:\n  author: me"),
        ] {
            assert!(declared(&content).is_empty(), "{content}");
        }
    }

    #[test]
    fn real_list_is_accepted_with_a_warning() {
        let content = md("metadata:\n  skillshub-requires:\n    - o/r/one");
        let declaration = parse_declaration(&content).unwrap();
        assert_eq!(declaration.requires[0].full_name(), "o/r/one");
        assert!(declaration.warning.unwrap().contains("|-"));
    }

    #[test]
    fn dashes_inside_a_value_do_not_end_the_frontmatter() {
        let content = md("description: a --- b\nmetadata:\n  skillshub-requires: |-\n    - o/r/one");
        assert_eq!(declared(&content), ["o/r/one"]);
    }

    #[test]
    fn a_closing_delimiter_that_does_not_start_a_line_still_counts() {
        let content = "---\nname: s\nmetadata:\n  skillshub-requires: |-\n    - o/r/one\n  ---\n";
        assert_eq!(declared(content), ["o/r/one"]);
    }

    #[test]
    fn non_list_values_are_errors() {
        for value in [
            "o/r/one o/r/two",
            "o/r/one",
            "",
            "5",
            "{a: b}",
            "|-\n    o/r/one\n    o/r/two",
        ] {
            let error = parse_error(&format!("metadata:\n  skillshub-requires: {value}"));
            assert!(error.contains("must be a `|-` block string"), "{value:?}: {error}");
        }
    }

    #[test]
    fn folded_scalar_that_joined_items_is_an_error() {
        let error = parse_error("metadata:\n  skillshub-requires: >-\n    - o/r/one\n    - o/r/two");
        assert!(error.contains("use `|-`"), "{error}");
    }

    #[test]
    fn bad_entries_are_errors() {
        for entry in [
            "r/one",
            "o/r/s/extra",
            "o//one",
            "o/r/",
            "o/r/one@abc123",
            "o/r/óne",
            "ö/r/one",
            "o/r/one two",
            "o/r/..",
            "o/r/.",
            "-o/r/one",
            "o/.r/one",
            "\"o/r/one \"",
            "7",
            "{o: r}",
        ] {
            let error = parse_error(&format!("metadata:\n  skillshub-requires: |-\n    - {entry}"));
            assert!(error.contains("invalid `skillshub-requires` entry"), "{entry}: {error}");
        }
    }

    #[test]
    fn top_level_key_is_an_error() {
        let error = parse_error("skillshub-requires: |-\n  - o/r/one");
        assert!(error.contains("under `metadata`"), "{error}");
    }

    #[test]
    fn unterminated_frontmatter_with_the_key_is_an_error() {
        let error =
            parse_declaration("---\nname: s\nmetadata:\n  skillshub-requires: |-\n    - o/r/one\n").unwrap_err();
        assert!(error.to_string().contains("no closing `---`"), "{error}");

        for content in ["---\nname: s\n", "# Usage\nskillshub-requires: |-\n"] {
            assert!(declared(content).is_empty(), "{content}");
        }
    }

    #[test]
    fn invalid_yaml_with_the_key_is_an_error() {
        let error = parse_error("description: a: b\nmetadata:\n  skillshub-requires: |-\n    - o/r/one");
        assert!(error.contains("invalid YAML, cannot read dependencies"), "{error}");
    }
}
