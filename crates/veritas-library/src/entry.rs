//! One library entry: a markdown file with a small frontmatter block.
//!
//! ```text
//! ---
//! title: "Refactoring checklist"
//! kind: skill
//! author: "claude-code"        # stamped by the server on agent writes, absent on operator files
//! declared_by: "reviewer-bot"  # a free label the agent chose: never verified
//! created_unix: 1765000000
//! ---
//! body...
//! ```

use serde_json::Value;
use veritas_docs::frontmatter_yaml;

use crate::LibraryError;

/// Longest title, in characters.
pub const MAX_TITLE_CHARS: usize = 200;
/// Longest `author` or `declared_by`, in characters.
pub const MAX_LABEL_CHARS: usize = 80;
/// Longest entry name, in bytes.
pub const MAX_NAME_BYTES: usize = 64;

/// What an entry is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A procedure an agent may be told to follow.
    Skill,
    /// Reference material.
    Note,
}

impl Kind {
    /// Parse `skill` or `note`.
    ///
    /// # Errors
    /// [`LibraryError::Invalid`] naming the text.
    pub fn parse(text: &str) -> Result<Self, LibraryError> {
        match text {
            "skill" => Ok(Self::Skill),
            "note" => Ok(Self::Note),
            other => Err(LibraryError::Invalid(format!(
                "kind `{other}` must be `skill` or `note`"
            ))),
        }
    }

    /// Lowercase name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Skill => "skill",
            Self::Note => "note",
        }
    }
}

/// A parsed entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// File stem, also the id.
    pub name: String,
    /// Human title.
    pub title: String,
    /// Skill or note.
    pub kind: Kind,
    /// Who wrote it through the server (a server flag, not an identity proof). `None` for a file
    /// the operator wrote by hand.
    pub author: Option<String>,
    /// A label the writing agent chose. Never verified.
    pub declared_by: Option<String>,
    /// Server clock at write time, seconds since the Unix epoch.
    pub created_unix: Option<u64>,
    /// The markdown after the frontmatter.
    pub body: String,
}

/// `[a-z0-9][a-z0-9-]*`, at most [`MAX_NAME_BYTES`], no `--`: it becomes a file name.
///
/// # Errors
/// [`LibraryError::Invalid`] describing the rule.
pub fn validate_name(name: &str) -> Result<(), LibraryError> {
    let ok = !name.is_empty()
        && name.len() <= MAX_NAME_BYTES
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.contains("--");
    if ok {
        Ok(())
    } else {
        Err(LibraryError::Invalid(format!(
            "name must be 1-{MAX_NAME_BYTES} characters of a-z, 0-9 and single `-`, starting with a letter or digit"
        )))
    }
}

/// A single-line text field: no control characters and none of the Unicode line separators that
/// some YAML readers treat as line breaks.
///
/// # Errors
/// [`LibraryError::Invalid`] naming the field.
pub fn validate_line(field: &str, text: &str, max_chars: usize) -> Result<(), LibraryError> {
    let bad = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    if text.trim().is_empty() || text.chars().count() > max_chars || text.chars().any(bad) {
        return Err(LibraryError::Invalid(format!(
            "{field} must be 1-{max_chars} characters on one line, without control characters"
        )));
    }
    Ok(())
}

/// Split `---` delimited frontmatter from the rest.
fn split_frontmatter(text: &str) -> Option<(&str, &str)> {
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))?;
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']) == "---" {
            return Some((&rest[..offset], &rest[offset + line.len()..]));
        }
        offset += line.len();
    }
    None
}

fn text_field(meta: &serde_json::Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match meta.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("`{key}` must be a string")),
    }
}

impl Entry {
    /// Parse the text of `<name>.md`.
    ///
    /// # Errors
    /// A message naming the first problem: missing or malformed frontmatter, a missing title, an
    /// unknown kind, a field that breaks the single-line rule.
    pub fn parse(name: &str, text: &str) -> Result<Self, String> {
        let (front, body) =
            split_frontmatter(text).ok_or("missing `---` frontmatter at the top of the file")?;
        let Value::Object(meta) = frontmatter_yaml::parse(front)? else {
            return Err("frontmatter must be a mapping".to_owned());
        };
        let title = text_field(&meta, "title")?.ok_or("`title` is required")?;
        validate_line("title", &title, MAX_TITLE_CHARS).map_err(|e| e.to_string())?;
        let kind = text_field(&meta, "kind")?.ok_or("`kind` is required")?;
        let kind = Kind::parse(&kind).map_err(|e| e.to_string())?;
        let author = text_field(&meta, "author")?;
        let declared_by = text_field(&meta, "declared_by")?;
        for (field, value) in [("author", &author), ("declared_by", &declared_by)] {
            if let Some(value) = value {
                validate_line(field, value, MAX_LABEL_CHARS).map_err(|e| e.to_string())?;
            }
        }
        let created_unix = match meta.get("created_unix") {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .ok_or("`created_unix` must be a whole number")?,
            ),
        };
        Ok(Self {
            name: name.to_owned(),
            title,
            kind,
            author,
            declared_by,
            created_unix,
            body: body.to_owned(),
        })
    }

    /// The file text. Strings are written as JSON, which is valid YAML, so a title with quotes,
    /// colons or `#` cannot change the structure of the block.
    #[must_use]
    pub fn render(&self) -> String {
        let quoted = |text: &str| Value::String(text.to_owned()).to_string();
        let mut out = format!(
            "---\ntitle: {}\nkind: {}\n",
            quoted(&self.title),
            self.kind.name()
        );
        if let Some(author) = &self.author {
            out.push_str(&format!("author: {}\n", quoted(author)));
        }
        if let Some(label) = &self.declared_by {
            out.push_str(&format!("declared_by: {}\n", quoted(label)));
        }
        if let Some(created) = self.created_unix {
            out.push_str(&format!("created_unix: {created}\n"));
        }
        out.push_str("---\n");
        out.push_str(&self.body);
        out
    }
}
