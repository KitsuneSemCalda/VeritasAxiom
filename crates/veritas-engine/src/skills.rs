//! The approved skill library on disk: `<dir>/<name>/SKILL.md`, the standard layout, no extra
//! fields required. The directory is the operator's: it is read here, never written, and it is a
//! protected path for the hooks. What a skill says is methodology; it is returned with the hash
//! of the bytes that were read so a caller can tell which text it was given.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Most bytes of one skill that are ever returned or counted.
pub(crate) const MAX_SKILL_BYTES: usize = 32 * 1024;
/// Most skill directories looked at.
const MAX_SKILLS: usize = 1_000;
/// Most project entries read as markers.
const MAX_MARKERS: usize = 200;

/// A skill's text as it was read.
#[derive(Debug, Clone)]
pub(crate) struct Loaded {
    pub(crate) content: String,
    pub(crate) sha256: String,
    pub(crate) bytes: usize,
    pub(crate) truncated: bool,
    pub(crate) description: Option<String>,
}

/// Where skills live and the project they are chosen for.
#[derive(Debug, Clone)]
pub(crate) struct SkillLibrary {
    dir: PathBuf,
    project: PathBuf,
}

/// A skill name is a plain directory name: nothing that can climb out of the library.
pub(crate) fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

impl SkillLibrary {
    pub(crate) fn new(dir: PathBuf, project: PathBuf) -> Self {
        Self { dir, project }
    }

    /// Skill names that exist, with the size that counts against the budget.
    pub(crate) fn sizes(&self) -> BTreeMap<String, usize> {
        let mut out = BTreeMap::new();
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return out;
        };
        for entry in entries.flatten().take(MAX_SKILLS) {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !name_ok(&name) {
                continue;
            }
            if let Some(len) = skill_file(&entry.path()) {
                out.insert(name, len.min(MAX_SKILL_BYTES));
            }
        }
        out
    }

    /// Read one skill. `None` when it is absent, a link, or not text.
    pub(crate) fn load(&self, name: &str) -> Option<Loaded> {
        if !name_ok(name) {
            return None;
        }
        let file = self.dir.join(name).join("SKILL.md");
        skill_file(&self.dir.join(name))?;
        let bytes = std::fs::read(&file).ok()?;
        let truncated = bytes.len() > MAX_SKILL_BYTES;
        let shown = &bytes[..bytes.len().min(MAX_SKILL_BYTES)];
        // Cut at a character boundary, not in the middle of one.
        let content = String::from_utf8_lossy(shown)
            .trim_end_matches('\u{FFFD}')
            .to_owned();
        let sha256 = format!("{:x}", Sha256::digest(&bytes));
        let description = description_of(&content);
        Some(Loaded {
            bytes: content.len(),
            content,
            sha256,
            truncated,
            description,
        })
    }

    /// File names at the top of the project: the markers a skill rule may match.
    pub(crate) fn markers(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.project)
            .into_iter()
            .flatten()
            .flatten()
            .take(MAX_MARKERS)
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort();
        names
    }
}

/// The size of `dir/SKILL.md` when it is a regular file inside a regular directory (a link, to
/// anywhere, is refused: the library is what the operator put there).
fn skill_file(dir: &Path) -> Option<usize> {
    let dir_meta = std::fs::symlink_metadata(dir).ok()?;
    if !dir_meta.is_dir() {
        return None;
    }
    let meta = std::fs::symlink_metadata(dir.join("SKILL.md")).ok()?;
    (meta.is_file()).then(|| usize::try_from(meta.len()).unwrap_or(usize::MAX))
}

/// The `description:` of the frontmatter, when there is one on a single line.
fn description_of(content: &str) -> Option<String> {
    let rest = content.strip_prefix("---")?;
    let end = rest.find("\n---")?;
    rest[..end].lines().find_map(|line| {
        line.strip_prefix("description:")
            .map(|v| v.trim().trim_matches(['"', '\'']).to_owned())
            .filter(|v| !v.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> (tempfile::TempDir, SkillLibrary) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        for (name, text) in [
            (
                "alpha",
                "---\nname: alpha\ndescription: does alpha\n---\nbody",
            ),
            ("beta", "no frontmatter at all"),
        ] {
            std::fs::create_dir_all(root.join(name)).unwrap();
            std::fs::write(root.join(name).join("SKILL.md"), text).unwrap();
        }
        std::fs::create_dir_all(root.join("empty")).unwrap();
        let lib = SkillLibrary::new(root.clone(), root);
        (dir, lib)
    }

    #[test]
    fn standard_skills_are_listed_and_read_with_their_hash() {
        let (_keep, lib) = library();
        let sizes = lib.sizes();
        assert_eq!(sizes.keys().collect::<Vec<_>>(), ["alpha", "beta"]);
        let alpha = lib.load("alpha").unwrap();
        assert_eq!(alpha.description.as_deref(), Some("does alpha"));
        assert!(alpha.content.ends_with("body") && !alpha.truncated);
        assert_eq!(alpha.sha256.len(), 64);
        assert_eq!(lib.load("beta").unwrap().description, None);
        assert!(lib.load("empty").is_none() && lib.load("nope").is_none());
    }

    #[test]
    fn names_that_climb_or_are_not_plain_are_never_read() {
        let (_keep, lib) = library();
        for bad in ["..", "../alpha", "a/b", "", "Alpha", "a b", &"x".repeat(65)] {
            assert!(lib.load(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn an_oversized_skill_is_cut_and_says_so() {
        let (keep, lib) = library();
        std::fs::write(
            keep.path().join("alpha").join("SKILL.md"),
            "x".repeat(MAX_SKILL_BYTES + 10),
        )
        .unwrap();
        let got = lib.load("alpha").unwrap();
        assert!(got.truncated && got.bytes == MAX_SKILL_BYTES);
        assert_eq!(lib.sizes()["alpha"], MAX_SKILL_BYTES);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_library_is_not_followed() {
        let (keep, lib) = library();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("SKILL.md"), "secret").unwrap();
        std::os::unix::fs::symlink(outside.path(), keep.path().join("linked")).unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("SKILL.md"),
            keep.path().join("beta").join("SKILL.md.link"),
        )
        .unwrap();
        std::fs::remove_file(keep.path().join("beta").join("SKILL.md")).unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("SKILL.md"),
            keep.path().join("beta").join("SKILL.md"),
        )
        .unwrap();
        assert!(lib.load("linked").is_none());
        assert!(lib.load("beta").is_none());
        assert!(!lib.sizes().contains_key("linked") && !lib.sizes().contains_key("beta"));
    }
}
