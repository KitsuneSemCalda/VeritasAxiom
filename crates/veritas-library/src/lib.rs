//! The knowledge library: markdown entries that agents may search, read and propose.
//!
//! ```text
//! <root>/entries/<name>.md   approved: searchable, served by `get`; written by the operator
//! <root>/pending/<name>.md   proposed by an agent through `write_pending`: never served
//! <root>/.index/index.sqlite rebuildable FTS5 cache
//! ```
//!
//! An agent can only create files under `pending/`. An entry becomes visible when the operator
//! moves it into `entries/`, outside the agent's reach, which is the review step: text an agent
//! wrote never reaches another agent as a skill without a human in between. File permissions on
//! `entries/` are a second layer and are the operator's to set.
//!
//! Markdown is the source of truth. The SQLite index is rebuilt at open and whenever the file
//! names, sizes or modification times under `entries/` change, so an approved file shows up on the
//! next call without a restart. One `Mutex` serializes every index write; the files themselves are
//! never rewritten by this crate once approved.
//!
//! Known limits: the existence check before a pending write and the write itself are not one
//! atomic step, so two server processes sharing a directory could race (one process is the
//! supported setup); the directory walk and the writes share the confinement race documented in
//! `veritas-docs`; and `author` is a server flag, not an authenticated identity.

mod entry;
mod index;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;
use veritas_docs::DocsError;

pub use entry::{Entry, Kind, validate_line, validate_name};
use index::Index;
pub use index::{MAX_QUERY_WORDS, MAX_WORD_CHARS};

/// Largest body an agent may propose, in bytes.
pub const MAX_BODY_BYTES: usize = 64 * 1024;
/// Largest entry file the library will read, in bytes.
pub const MAX_ENTRY_FILE_BYTES: u64 = 256 * 1024;
/// Most approved entries.
pub const MAX_ENTRIES: usize = 10_000;
/// Most proposals waiting for review: a full queue refuses new ones.
pub const MAX_PENDING: usize = 200;
/// Most hits one search returns.
pub const MAX_HITS: usize = 20;

/// Why a library operation failed.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum LibraryError {
    /// The input breaks a rule (name, title, kind, query, size).
    #[error("{0}")]
    Invalid(String),
    /// An entry with that name already exists, approved or pending. Nothing is overwritten.
    #[error("an entry named `{0}` already exists")]
    Exists(String),
    /// No approved entry has that name.
    #[error("no approved entry named `{0}`")]
    NotFound(String),
    /// The review queue holds [`MAX_PENDING`] proposals.
    #[error("{MAX_PENDING} proposals are already waiting for review")]
    QueueFull,
    /// More than [`MAX_ENTRIES`] approved entries.
    #[error("the library holds more than {MAX_ENTRIES} entries")]
    TooManyEntries,
    /// A confinement or write failure.
    #[error(transparent)]
    Docs(#[from] DocsError),
    /// A SQLite failure.
    #[error("index: {0}")]
    Index(#[from] rusqlite::Error),
    /// A filesystem failure.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// A search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// Entry name.
    pub name: String,
    /// Entry title.
    pub title: String,
    /// `skill` or `note`.
    pub kind: String,
    /// A fragment of the body with the matched words in `[brackets]`.
    pub snippet: String,
}

/// An approved file that could not be loaded. The rest of the library keeps working.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// File name under `entries/`.
    pub file: String,
    /// What is wrong with it.
    pub reason: String,
}

/// What an agent proposes. The author is not a field: the server stamps it.
#[derive(Debug, Clone)]
pub struct Proposal {
    /// Becomes `pending/<name>.md`.
    pub name: String,
    /// Single-line title.
    pub title: String,
    /// Skill or note.
    pub kind: Kind,
    /// Markdown body.
    pub body: String,
    /// An optional label the agent chose for itself, kept as unverified.
    pub declared_by: Option<String>,
}

type Stamp = (String, u64, u128);

struct State {
    index: Index,
    entries: BTreeMap<String, Entry>,
    problems: Vec<Problem>,
    stamps: Option<Vec<Stamp>>,
}

/// A library rooted at a directory.
pub struct Library {
    root: PathBuf,
    author: String,
    state: Mutex<State>,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library")
            .field("root", &self.root)
            .field("author", &self.author)
            .finish_non_exhaustive()
    }
}

fn nanos(time: SystemTime) -> u128 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos())
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn stamps(dir: &Path) -> Result<Vec<Stamp>, LibraryError> {
    let reader = match std::fs::read_dir(dir) {
        Ok(reader) => reader,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut out = Vec::new();
    for item in reader {
        let item = item?;
        let metadata = std::fs::symlink_metadata(item.path())?;
        let modified = metadata.modified().map_or(0, nanos);
        out.push((
            item.file_name().to_string_lossy().into_owned(),
            metadata.len(),
            modified,
        ));
    }
    out.sort();
    Ok(out)
}

fn load(dir: &Path) -> Result<(BTreeMap<String, Entry>, Vec<Problem>), LibraryError> {
    let mut entries = BTreeMap::new();
    let mut problems = Vec::new();
    let reader = match std::fs::read_dir(dir) {
        Ok(reader) => reader,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((entries, problems));
        }
        Err(error) => return Err(error.into()),
    };
    let mut files: Vec<_> = reader.collect::<Result<_, _>>()?;
    files.sort_by_key(std::fs::DirEntry::file_name);
    for item in files {
        let file = item.file_name().to_string_lossy().into_owned();
        if file.starts_with('.') {
            continue;
        }
        let mut problem = |reason: &str| {
            problems.push(Problem {
                file: file.clone(),
                reason: reason.to_owned(),
            });
        };
        let metadata = std::fs::symlink_metadata(item.path())?;
        if !metadata.is_file() {
            problem("not a regular file (links and folders are not read)");
            continue;
        }
        let Some(name) = file.strip_suffix(".md") else {
            problem("not a `.md` file");
            continue;
        };
        if let Err(error) = validate_name(name) {
            problem(&error.to_string());
            continue;
        }
        if metadata.len() > MAX_ENTRY_FILE_BYTES {
            problem(&format!("larger than {MAX_ENTRY_FILE_BYTES} bytes"));
            continue;
        }
        let text = match std::fs::read_to_string(item.path()) {
            Ok(text) => text,
            Err(error) => {
                problem(&format!("unreadable: {error}"));
                continue;
            }
        };
        match Entry::parse(name, &text) {
            Ok(entry) => {
                if entries.len() >= MAX_ENTRIES {
                    return Err(LibraryError::TooManyEntries);
                }
                entries.insert(name.to_owned(), entry);
            }
            Err(reason) => problem(&reason),
        }
    }
    Ok((entries, problems))
}

/// The approved entries at `root` and the files that were skipped, without an index: nothing is
/// created or written, for a reader that must leave the library as it found it.
///
/// # Errors
/// [`LibraryError::Invalid`] when `root` is not a plain directory, [`LibraryError::Docs`] for a
/// symbolic link anywhere in the tree, and I/O errors.
pub fn read_approved(root: &Path) -> Result<(Vec<Entry>, Vec<Problem>), LibraryError> {
    if !std::fs::symlink_metadata(root)?.is_dir() {
        return Err(LibraryError::Invalid(
            "the library is not a plain directory".to_owned(),
        ));
    }
    veritas_docs::validate_tree(root)?;
    let (entries, problems) = load(&root.join("entries"))?;
    Ok((entries.into_values().collect(), problems))
}

impl Library {
    /// Open the library at `root`, which must already be a directory, and build the index.
    /// `author` is stamped on every proposal.
    ///
    /// # Errors
    /// [`LibraryError::Invalid`] for a bad `author` or a `root` that is not a plain directory;
    /// [`LibraryError::Docs`] for a symbolic link anywhere in the tree; SQLite and I/O errors.
    pub fn open(root: &Path, author: &str) -> Result<Self, LibraryError> {
        validate_line("author", author, entry::MAX_LABEL_CHARS)?;
        let metadata = std::fs::symlink_metadata(root)?;
        if !metadata.is_dir() {
            return Err(LibraryError::Invalid(format!(
                "`{}` is not a directory (a link is not accepted)",
                root.display()
            )));
        }
        veritas_docs::validate_tree(root)?;
        let index_dir = root.join(".index");
        std::fs::create_dir_all(&index_dir)?;
        let library = Self {
            root: root.to_path_buf(),
            author: author.to_owned(),
            state: Mutex::new(State {
                index: Index::open(&index_dir.join("index.sqlite"))?,
                entries: BTreeMap::new(),
                problems: Vec::new(),
                stamps: None,
            }),
        };
        library.with_fresh_state(|_| Ok(()))?;
        Ok(library)
    }

    /// Run `f` on the state after reloading it if `entries/` changed on disk.
    fn with_fresh_state<T>(
        &self,
        f: impl FnOnce(&State) -> Result<T, LibraryError>,
    ) -> Result<T, LibraryError> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = self.root.join("entries");
        let current = stamps(&dir)?;
        if state.stamps.as_ref() != Some(&current) {
            let (entries, problems) = load(&dir)?;
            state.index.rebuild(&entries)?;
            state.entries = entries;
            state.problems = problems;
            state.stamps = Some(current);
        }
        f(&state)
    }

    /// Search approved entries for all of the words in `query`, best match first.
    ///
    /// # Errors
    /// [`LibraryError::Invalid`] for an empty, long or all-punctuation query.
    pub fn search(
        &self,
        query: &str,
        kind: Option<Kind>,
        limit: usize,
    ) -> Result<Vec<Hit>, LibraryError> {
        let expression = index::match_expression(query)?;
        self.with_fresh_state(|state| {
            state
                .index
                .search(&expression, kind, limit.clamp(1, MAX_HITS))
        })
    }

    /// An approved entry in full.
    ///
    /// # Errors
    /// [`LibraryError::NotFound`], also for a name that is not valid.
    pub fn get(&self, name: &str) -> Result<Entry, LibraryError> {
        self.with_fresh_state(|state| {
            state
                .entries
                .get(name)
                .cloned()
                .ok_or_else(|| LibraryError::NotFound(name.to_owned()))
        })
    }

    /// Approved files that were skipped, with the reason.
    ///
    /// # Errors
    /// Index or I/O errors while reloading.
    pub fn problems(&self) -> Result<Vec<Problem>, LibraryError> {
        self.with_fresh_state(|state| Ok(state.problems.clone()))
    }

    /// Number of approved entries.
    ///
    /// # Errors
    /// Index or I/O errors while reloading.
    pub fn len(&self) -> Result<usize, LibraryError> {
        self.with_fresh_state(|state| Ok(state.entries.len()))
    }

    /// Whether there are no approved entries.
    ///
    /// # Errors
    /// Index or I/O errors while reloading.
    pub fn is_empty(&self) -> Result<bool, LibraryError> {
        Ok(self.len()? == 0)
    }

    /// Queue `proposal` for review as `pending/<name>.md`. Nothing existing is overwritten and the
    /// proposal is not visible to `search` or `get` until the operator moves it to `entries/`.
    /// Returns the path relative to the library root.
    ///
    /// # Errors
    /// [`LibraryError::Invalid`] for a bad field, [`LibraryError::Exists`] when the name is taken,
    /// [`LibraryError::QueueFull`], and write errors.
    pub fn write_pending(&self, proposal: Proposal) -> Result<String, LibraryError> {
        validate_name(&proposal.name)?;
        validate_line("title", &proposal.title, entry::MAX_TITLE_CHARS)?;
        if let Some(label) = &proposal.declared_by {
            validate_line("declared_by", label, entry::MAX_LABEL_CHARS)?;
        }
        if proposal.body.trim().is_empty()
            || proposal.body.len() > MAX_BODY_BYTES
            || proposal.body.contains('\0')
        {
            return Err(LibraryError::Invalid(format!(
                "body must be 1-{MAX_BODY_BYTES} bytes of text without NUL"
            )));
        }
        let file = format!("{}.md", proposal.name);
        let relative = Path::new("pending").join(&file);
        // Held across the checks and the write so two proposals in this process cannot both pass.
        let _guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let taken = |path: PathBuf| std::fs::symlink_metadata(path).is_ok();
        if taken(self.root.join("entries").join(&file)) || taken(self.root.join(&relative)) {
            return Err(LibraryError::Exists(proposal.name));
        }
        let queued = match std::fs::read_dir(self.root.join("pending")) {
            Ok(reader) => reader.count(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
            Err(error) => return Err(error.into()),
        };
        if queued >= MAX_PENDING {
            return Err(LibraryError::QueueFull);
        }
        let entry = Entry {
            name: proposal.name,
            title: proposal.title,
            kind: proposal.kind,
            author: Some(self.author.clone()),
            declared_by: proposal.declared_by,
            created_unix: Some(now_unix()),
            body: proposal.body,
        };
        veritas_docs::write_confined(&self.root, &relative, entry.render().as_bytes())?;
        Ok(relative.to_string_lossy().replace('\\', "/"))
    }
}

#[cfg(test)]
mod tests;
