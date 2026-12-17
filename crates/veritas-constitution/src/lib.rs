//! The constitution: markdown rule files verified against a SHA-256 manifest before use.
//!
//! Layout: a directory of `*.md` files, and a manifest in `sha256sum` format
//! (`<64 hex>  <relative path>`, one line per file) kept outside that directory, where the
//! agent cannot write it. [`Constitution::load`] fails closed:
//! a missing manifest, a hash mismatch, a listed file that is absent, a markdown file the
//! manifest does not list, a symbolic link, or a path that leaves the root all refuse the
//! whole constitution. Files are hashed from the same bytes that are parsed, so a file
//! cannot change between verification and use.
//!
//! Rules live in fenced blocks tagged `veritas`. Each block belongs to the section of the
//! nearest preceding heading, identified as `<file stem>#<heading slug>` (or `<file stem>`
//! before any heading). The clause syntax inside a block is not interpreted here.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};
use thiserror::Error;

/// Why a constitution was refused.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ConstitutionError {
    /// The manifest file is missing.
    #[error("manifest {0} is missing")]
    ManifestMissing(PathBuf),
    /// A manifest line is not `<64 hex>  <path>`, or names an unsafe path.
    #[error("manifest line {line}: {reason}")]
    ManifestMalformed {
        /// 1-based line number.
        line: usize,
        /// What is wrong with it.
        reason: &'static str,
    },
    /// A file's hash differs from the manifest.
    #[error("{0} does not match its manifest hash")]
    HashMismatch(String),
    /// The manifest lists a file that does not exist.
    #[error("{0} is listed in the manifest but missing")]
    ListedFileMissing(String),
    /// A markdown file exists that the manifest does not list.
    #[error("{0} is not listed in the manifest")]
    UnlistedFile(String),
    /// A file is not valid UTF-8.
    #[error("{0} is not valid UTF-8")]
    NotUtf8(String),
    /// A fenced block is opened and never closed.
    #[error("{file}: unterminated ```veritas block at line {line}")]
    UnterminatedBlock {
        /// File containing the block.
        file: String,
        /// 1-based line where the block opens.
        line: usize,
    },
    /// Link or path-confinement refusal, or an I/O failure.
    #[error(transparent)]
    Docs(#[from] veritas_docs::DocsError),
}

/// One ```` ```veritas ```` block and where it sits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// Section id: `<file stem>#<heading slug>`, or `<file stem>` before any heading.
    pub section: String,
    /// File the block came from, relative to the root, with `/` separators.
    pub file: String,
    /// The text between the fences.
    pub source: String,
}

/// A verified constitution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Constitution {
    files: BTreeMap<String, String>,
    blocks: Vec<Block>,
}

impl Constitution {
    /// Load and verify the constitution under `root` against the manifest at `manifest_path`.
    ///
    /// # Errors
    /// Any [`ConstitutionError`]; no partial result is ever returned.
    pub fn load(root: &Path, manifest_path: &Path) -> Result<Self, ConstitutionError> {
        veritas_docs::validate_tree(root)?;
        let manifest = match std::fs::read_to_string(manifest_path) {
            Ok(text) => parse_manifest(&text)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(ConstitutionError::ManifestMissing(manifest_path.to_owned()));
            }
            Err(error) => return Err(veritas_docs::DocsError::Io(error).into()),
        };

        let mut on_disk = BTreeSet::new();
        collect_markdown(root, root, &mut on_disk)?;
        if let Some(extra) = on_disk.iter().find(|file| !manifest.contains_key(*file)) {
            return Err(ConstitutionError::UnlistedFile(extra.clone()));
        }

        let mut files = BTreeMap::new();
        let mut blocks = Vec::new();
        for (file, expected) in &manifest {
            let bytes = match std::fs::read(root.join(file)) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return Err(ConstitutionError::ListedFileMissing(file.clone()));
                }
                Err(error) => return Err(veritas_docs::DocsError::Io(error).into()),
            };
            if &sha256_hex(&bytes) != expected {
                return Err(ConstitutionError::HashMismatch(file.clone()));
            }
            let text =
                String::from_utf8(bytes).map_err(|_| ConstitutionError::NotUtf8(file.clone()))?;
            blocks.extend(extract_blocks(file, &text)?);
            files.insert(file.clone(), text);
        }
        Ok(Self { files, blocks })
    }

    /// Text of a verified file, by its manifest path.
    #[must_use]
    pub fn file(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(String::as_str)
    }

    /// Manifest paths of every verified file, sorted.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    /// Every `veritas` block, in file then document order.
    #[must_use]
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }
}

/// Render a manifest for the markdown files under `root`, for the operator to review and commit.
///
/// # Errors
/// Link or I/O refusals while reading the tree.
pub fn generate_manifest(root: &Path) -> Result<String, ConstitutionError> {
    veritas_docs::validate_tree(root)?;
    let mut files = BTreeSet::new();
    collect_markdown(root, root, &mut files)?;
    let mut out = String::new();
    for file in files {
        let bytes = std::fs::read(root.join(&file)).map_err(veritas_docs::DocsError::Io)?;
        let _ = writeln!(out, "{}  {file}", sha256_hex(&bytes));
    }
    Ok(out)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut acc, byte| {
            let _ = write!(acc, "{byte:02x}");
            acc
        })
}

fn parse_manifest(text: &str) -> Result<BTreeMap<String, String>, ConstitutionError> {
    let mut entries = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        let line_no = index + 1;
        if line.trim().is_empty() {
            continue;
        }
        let bad = |reason| ConstitutionError::ManifestMalformed {
            line: line_no,
            reason,
        };
        let (hash, path) = line
            .split_once("  ")
            .ok_or_else(|| bad("expected `<sha256>  <path>`"))?;
        if hash.len() != 64 || !hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(bad("hash must be 64 lowercase hex digits"));
        }
        if !is_safe_relative(path) {
            return Err(bad(
                "path must be a normalized relative path with `/` separators",
            ));
        }
        if entries.insert(path.to_owned(), hash.to_owned()).is_some() {
            return Err(bad("path is listed twice"));
        }
    }
    Ok(entries)
}

fn is_safe_relative(path: &str) -> bool {
    // `Path::components` silently drops `.` segments and doubled separators, so check the raw
    // segments: anything it would normalize away could name a different file than the one hashed.
    !path.contains('\\')
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
        && Path::new(path)
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

/// Collect `*.md` files under `dir` as `/`-separated paths relative to `root`.
fn collect_markdown(
    root: &Path,
    dir: &Path,
    out: &mut BTreeSet<String>,
) -> Result<(), ConstitutionError> {
    let entries = std::fs::read_dir(dir).map_err(veritas_docs::DocsError::Io)?;
    for entry in entries {
        let entry = entry.map_err(veritas_docs::DocsError::Io)?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(veritas_docs::DocsError::Io)?;
        if file_type.is_dir() {
            collect_markdown(root, &path, out)?;
        } else if path.extension().is_some_and(|ext| ext == "md") {
            let relative = path.strip_prefix(root).unwrap_or(&path);
            let parts: Vec<_> = relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            out.insert(parts.join("/"));
        }
    }
    Ok(())
}

/// An opening or closing fence line per CommonMark: at most three spaces of indent, then three or
/// more backticks or tildes. Returns the fence character, its length and the text after it.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let mark = rest.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let length = rest.chars().take_while(|c| *c == mark).count();
    let info = &rest[length..];
    // A backtick fence's info string may not contain backticks (that would be inline code).
    (length >= 3 && !(mark == '`' && info.contains('`'))).then_some((mark, length, info))
}

/// An ATX heading (`# title`, up to six `#`, at most three spaces of indent): its title text.
fn heading(line: &str) -> Option<&str> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    let rest = line[..].get(indent..).filter(|_| indent <= 3)?;
    let hashes = rest.chars().take_while(|c| *c == '#').count();
    let title = &rest[hashes..];
    ((1..=6).contains(&hashes) && title.starts_with(' ')).then_some(title)
}

fn extract_blocks(file: &str, text: &str) -> Result<Vec<Block>, ConstitutionError> {
    let stem = Path::new(file)
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    // The open fence: its character, length and, for a `veritas` block, where it started and the
    // text collected so far.
    struct Open {
        mark: char,
        length: usize,
        veritas: Option<(usize, String)>,
    }
    let mut blocks = Vec::new();
    let mut section = stem.clone();
    let mut open: Option<Open> = None;
    for (index, line) in text.lines().enumerate() {
        let candidate = fence(line);
        if let Some(current) = open.as_mut() {
            // A closing fence uses the same character, is at least as long and carries no text.
            let closes = candidate.is_some_and(|(mark, length, info)| {
                mark == current.mark && length >= current.length && info.trim().is_empty()
            });
            if closes {
                if let Some(Open {
                    veritas: Some((_, source)),
                    ..
                }) = open.take()
                {
                    blocks.push(Block {
                        section: section.clone(),
                        file: file.to_owned(),
                        source,
                    });
                }
            } else if let Some((_, source)) = current.veritas.as_mut() {
                source.push_str(line);
                source.push('\n');
            }
            continue;
        }
        if let Some((mark, length, info)) = candidate {
            let is_veritas = info.trim() == "veritas";
            open = Some(Open {
                mark,
                length,
                veritas: is_veritas.then(|| (index + 1, String::new())),
            });
            continue;
        }
        if let Some(title) = heading(line) {
            let slug = slugify(title);
            section = if slug.is_empty() {
                stem.clone()
            } else {
                format!("{stem}#{slug}")
            };
        }
    }
    if let Some(Open {
        veritas: Some((line, _)),
        ..
    }) = open
    {
        return Err(ConstitutionError::UnterminatedBlock {
            file: file.to_owned(),
            line,
        });
    }
    Ok(blocks)
}

fn slugify(title: &str) -> String {
    let mut slug = String::new();
    for ch in title.trim().chars() {
        if ch.is_alphanumeric() {
            slug.extend(ch.to_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    slug.trim_end_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    const PRINCIPLES: &str = "# Principles\n\nIntro.\n\n```veritas\nrisk(critical) :- destructive.\n```\n\n## Paranoid routing\n\n```rust\nignored\n```\n\n```veritas\nverify(X) :- risk(X).\n```\n";

    /// A constitution tree plus a separate directory holding its manifest.
    struct Sealed {
        dir: TempDir,
        manifest_dir: TempDir,
    }

    impl Sealed {
        fn root(&self) -> &Path {
            self.dir.path()
        }
        fn manifest(&self) -> PathBuf {
            self.manifest_dir.path().join("MANIFEST.sha256")
        }
        fn load(&self) -> Result<Constitution, ConstitutionError> {
            Constitution::load(self.root(), &self.manifest())
        }
    }

    fn tree(files: &[(&str, &str)]) -> Sealed {
        let dir = TempDir::new().unwrap();
        for (path, text) in files {
            let full = dir.path().join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, text).unwrap();
        }
        let manifest_dir = TempDir::new().unwrap();
        let manifest = generate_manifest(dir.path()).unwrap();
        std::fs::write(manifest_dir.path().join("MANIFEST.sha256"), manifest).unwrap();
        Sealed { dir, manifest_dir }
    }

    #[test]
    fn a_sealed_tree_loads_and_exposes_blocks_with_section_ids() {
        let dir = tree(&[("PRINCIPLES.md", PRINCIPLES), ("sub/ROUTING.md", "# R\n")]);
        let constitution = dir.load().unwrap();
        assert_eq!(
            constitution.files().collect::<Vec<_>>(),
            ["PRINCIPLES.md", "sub/ROUTING.md"]
        );
        let sections: Vec<_> = constitution
            .blocks()
            .iter()
            .map(|b| b.section.as_str())
            .collect();
        assert_eq!(
            sections,
            ["PRINCIPLES#principles", "PRINCIPLES#paranoid-routing"]
        );
        assert_eq!(
            constitution.blocks()[0].source,
            "risk(critical) :- destructive.\n"
        );
        assert_eq!(constitution.file("PRINCIPLES.md"), Some(PRINCIPLES));
    }

    #[test]
    fn a_tampered_file_is_refused() {
        let dir = tree(&[("PRINCIPLES.md", PRINCIPLES)]);
        std::fs::write(
            dir.root().join("PRINCIPLES.md"),
            "# Principles\nrisk(low).\n",
        )
        .unwrap();
        assert!(matches!(
            dir.load(),
            Err(ConstitutionError::HashMismatch(file)) if file == "PRINCIPLES.md"
        ));
    }

    #[test]
    fn a_markdown_file_added_after_sealing_is_refused() {
        let dir = tree(&[("PRINCIPLES.md", PRINCIPLES)]);
        std::fs::write(dir.root().join("EXTRA.md"), "# extra\n").unwrap();
        assert!(matches!(
            dir.load(),
            Err(ConstitutionError::UnlistedFile(file)) if file == "EXTRA.md"
        ));
    }

    #[test]
    fn a_listed_file_that_was_deleted_is_refused() {
        let dir = tree(&[("A.md", "# a\n"), ("B.md", "# b\n")]);
        std::fs::remove_file(dir.root().join("B.md")).unwrap();
        assert!(matches!(
            dir.load(),
            Err(ConstitutionError::ListedFileMissing(file)) if file == "B.md"
        ));
    }

    #[test]
    fn a_missing_manifest_is_refused() {
        let dir = tree(&[("A.md", "# a\n")]);
        std::fs::remove_file(dir.manifest()).unwrap();
        assert!(matches!(
            dir.load(),
            Err(ConstitutionError::ManifestMissing(_))
        ));
    }

    #[test]
    fn the_manifest_inside_the_tree_is_not_trusted_as_a_manifest_location() {
        // Control for the design: a manifest the agent can rewrite proves nothing, so the loader
        // takes its path explicitly and never looks for one inside the tree.
        let dir = tree(&[("A.md", "# a\n")]);
        let result = Constitution::load(dir.root(), &dir.root().join("MANIFEST.sha256"));
        assert!(matches!(result, Err(ConstitutionError::ManifestMissing(_))));
    }

    #[test]
    fn manifest_paths_that_escape_or_repeat_are_refused() {
        let hash = "0".repeat(64);
        for line in [
            format!("{hash}  ../outside.md"),
            format!("{hash}  /etc/passwd"),
            format!("{hash}  a\\b.md"),
            format!("{hash}  a/./b.md"),
            format!("{}  A.md", "g".repeat(64)),
            format!("{hash} A.md"),
        ] {
            assert!(parse_manifest(&line).is_err(), "{line:?} must be refused");
        }
        assert!(parse_manifest(&format!("{hash}  A.md\n{hash}  A.md\n")).is_err());
        assert!(parse_manifest(&format!("{hash}  A.md\n\n")).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_inside_the_tree_is_refused() {
        let dir = tree(&[("A.md", "# a\n")]);
        let outside = TempDir::new().unwrap();
        std::fs::write(outside.path().join("evil.md"), "# evil\n").unwrap();
        std::os::unix::fs::symlink(outside.path().join("evil.md"), dir.root().join("link.md"))
            .unwrap();
        assert!(matches!(dir.load(), Err(ConstitutionError::Docs(_))));
    }

    #[test]
    fn an_unterminated_block_is_refused() {
        let dir = tree(&[("A.md", "# a\n```veritas\nrisk(low).\n")]);
        assert!(matches!(
            dir.load(),
            Err(ConstitutionError::UnterminatedBlock { line: 2, .. })
        ));
    }

    #[test]
    fn headings_inside_other_fences_do_not_change_the_section() {
        let text = "# Real\n```text\n# not a heading\n```\n```veritas\nx.\n```\n";
        let blocks = extract_blocks("F.md", text).unwrap();
        assert_eq!(blocks[0].section, "F#real");
    }

    #[test]
    fn a_block_shown_inside_a_longer_or_different_fence_is_documentation_not_a_rule() {
        let text = "# D\n\n````text\n```veritas\nfake(a).\n```\n````\n\n~~~text\n```veritas\nfake(b).\n```\n~~~\n\n```veritas\nreal(a).\n```\n";
        let blocks = extract_blocks("D.md", text).unwrap();
        assert_eq!(blocks.len(), 1, "{blocks:?}");
        assert_eq!(blocks[0].source, "real(a).\n");
    }

    #[test]
    fn a_closing_fence_must_match_the_opener() {
        // Three backticks do not close a four-backtick fence, and backticks do not close tildes.
        let text = "````veritas\nrule(a).\n```\nrule(b).\n````\n";
        assert_eq!(
            extract_blocks("F.md", text).unwrap()[0].source,
            "rule(a).\n```\nrule(b).\n"
        );
        let text = "~~~veritas\nrule(a).\n```\nrule(b).\n~~~\n";
        assert_eq!(
            extract_blocks("F.md", text).unwrap()[0].source,
            "rule(a).\n```\nrule(b).\n"
        );
        let unclosed = "````veritas\nrule(a).\n```\n";
        assert!(matches!(
            extract_blocks("F.md", unclosed),
            Err(ConstitutionError::UnterminatedBlock { line: 1, .. })
        ));
    }

    #[test]
    fn tilde_blocks_are_rules_and_indented_fences_are_not() {
        let text = "~~~veritas\nrule(a).\n~~~\n\n    ```veritas\n    code(a).\n    ```\n\n   ```veritas\n   rule(b).\n   ```\n";
        let blocks = extract_blocks("T.md", text).unwrap();
        let sources: Vec<_> = blocks.iter().map(|b| b.source.as_str()).collect();
        assert_eq!(sources, ["rule(a).\n", "   rule(b).\n"]);
    }

    #[test]
    fn a_backtick_fence_info_string_with_backticks_is_inline_code() {
        let text = "```veritas``` not a fence\n# After\n```veritas\nx.\n```\n";
        let blocks = extract_blocks("I.md", text).unwrap();
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].section, "I#after");
    }

    #[test]
    fn blocks_before_any_heading_use_the_file_stem() {
        let blocks = extract_blocks("dir/LOOP.md", "```veritas\nx.\n```\n").unwrap();
        assert_eq!(blocks[0].section, "LOOP");
    }
}
