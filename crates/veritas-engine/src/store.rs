//! The epistemic state a server holds: the ledger and the dependency graph, optionally kept in a
//! file so it survives a restart.
//!
//! One JSON line per event: `{"graph": ...}` for a declaration, justification or conflict, and
//! `{"step": ...}` for a ledger record. Every line also carries `seq`, `prev` and `hash`: one hash
//! chain over the whole file, graph events and steps alike, so a line that is dropped, moved or
//! edited is found on the next start (a ledger record keeps its own chain as well). The chain is
//! integrity, not authenticity: whoever can rewrite the whole file can rebuild it, and cutting the
//! newest lines off leaves a chain that still holds. A change is applied to copies, written, and
//! only then kept, so a failed write leaves memory and disk as they were. On start the file is
//! replayed through the same checks as a live call: a corrupt or forged file refuses the server.
//!
//! A last line without its newline is an append that was cut short: no caller was told it
//! happened, so the writer drops it on start (and reports how many bytes). A change of several
//! lines can be cut between two of them; what remains is a valid prefix of the chain.
//! A file written before lines were sealed is read, sealed with an atomic rewrite and from then on
//! protected.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use veritas_infer::Model;

use crate::epistemic::{Ledger, Record, Refusal, hex};
use crate::names::ConstitutionVersion;
use crate::truth::{Conflict, Graph, Justification};

/// Why the epistemic file could not be opened, read or written.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The file system refused; `what` says to what.
    #[error("{what} {}: {source}", path.display())]
    Io {
        /// What was being done.
        what: &'static str,
        /// The file or directory.
        path: PathBuf,
        /// The operating system's answer.
        source: std::io::Error,
    },
    /// Another server holds the lock on the directory.
    #[error("{} is in use by another veritas-engine", .0.display())]
    InUse(PathBuf),
    /// A line is not a record, or breaks the chain of the file.
    #[error("line {line}: {message}")]
    Corrupt {
        /// 1-based line number.
        line: usize,
        /// What is wrong with it.
        message: String,
    },
    /// A line is well formed and chained but the rules do not allow it today.
    #[error("line {line}: {source}")]
    Replay {
        /// 1-based line number.
        line: usize,
        /// The refusal.
        source: Refusal,
    },
    /// The recorded steps do not replay against the current constitution.
    #[error("{0}")]
    History(Refusal),
    /// The change itself was refused; nothing was written.
    #[error("{0}")]
    Refused(Refusal),
    /// A line could not be put into JSON.
    #[error("could not encode a line: {0}")]
    Encode(#[from] serde_json::Error),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Event {
    Declare { entity: String, kind: String },
    Statement { entity: String, text: String },
    Justify(Justification),
    Conflict(Conflict),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line {
    Graph(Event),
    Step(Box<Record>),
}

/// A line with its place in the chain.
#[derive(Serialize, Deserialize)]
struct Sealed {
    seq: u64,
    prev: String,
    hash: String,
    #[serde(flatten)]
    line: Line,
}

/// What a line's hash covers: its position, the hash before it and its own content.
/// Length of the bytes up to and including the last newline: what a writer finished.
fn complete_prefix(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |end| end + 1)
}

/// Decode a finished prefix; invalid UTF-8 inside it is corruption, not a torn write.
fn decode<'a>(bytes: &'a [u8], file: &Path) -> Result<&'a str, StoreError> {
    std::str::from_utf8(bytes).map_err(|e| StoreError::Io {
        what: "read",
        path: file.to_owned(),
        source: std::io::Error::new(std::io::ErrorKind::InvalidData, e),
    })
}

fn seal_hash(seq: u64, prev: &str, line: &Line) -> Result<String, StoreError> {
    let body = serde_json::to_string(line)?;
    let mut hasher = Sha256::new();
    hasher.update(seq.to_be_bytes());
    hasher.update((prev.len() as u64).to_be_bytes());
    hasher.update(prev.as_bytes());
    hasher.update(body.as_bytes());
    Ok(hex(&hasher.finalize()))
}

/// The JSON line for `line` at the tip of a chain, which moves to it.
fn seal_line(next_seq: &mut u64, tip: &mut String, line: Line) -> Result<String, StoreError> {
    let hash = seal_hash(*next_seq, tip, &line)?;
    let sealed = Sealed {
        seq: *next_seq,
        prev: std::mem::replace(tip, hash.clone()),
        hash,
        line,
    };
    *next_seq += 1;
    Ok(serde_json::to_string(&sealed)? + "\n")
}

/// Ledger, graph and where they live.
#[derive(Debug, Clone)]
pub struct Store {
    /// The history of steps.
    pub ledger: Ledger,
    /// What depends on what.
    pub graph: Graph,
    /// The fingerprint of the constitution steps are recorded under.
    pub version: ConstitutionVersion,
    /// Bytes of an unfinished last line that [`Store::open`] dropped; 0 when the file was whole.
    pub recovered_bytes: usize,
    /// The position and hash the next line chains to.
    next_seq: u64,
    tip: String,
    file: Option<PathBuf>,
    /// Held for as long as the store lives; the operating system releases it on exit.
    _lock: Option<std::sync::Arc<std::fs::File>>,
}

impl Store {
    /// A store that lives in memory only.
    #[must_use]
    pub fn ephemeral(version: ConstitutionVersion) -> Self {
        Self {
            ledger: Ledger::new(),
            graph: Graph::new(),
            version,
            recovered_bytes: 0,
            next_seq: 0,
            tip: String::new(),
            file: None,
            _lock: None,
        }
    }

    /// Open (or create) the store in `dir`, replaying what is there against the current rules.
    ///
    /// # Errors
    /// A message when the file cannot be read or does not replay.
    pub fn open(
        model: &Model,
        version: ConstitutionVersion,
        dir: &Path,
    ) -> Result<Self, StoreError> {
        let file = dir.join("epistemic.jsonl");
        // One writer: two servers appending to one chain would break it for both.
        let io = |what, path: &Path| {
            let path = path.to_owned();
            move |source| StoreError::Io { what, path, source }
        };
        std::fs::create_dir_all(dir).map_err(io("create", dir))?;
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("epistemic.lock"))
            .map_err(io("open the lock in", dir))?;
        lock.try_lock()
            .map_err(|_| StoreError::InUse(dir.to_owned()))?;
        let mut store = Self::ephemeral(version);
        store.file = Some(file.clone());
        store._lock = Some(std::sync::Arc::new(lock));
        let bytes = match std::fs::read(&file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(io("read", &file)(e)),
        };
        // Cut in bytes: a write torn inside a multi-byte character is not valid UTF-8 yet.
        let whole = complete_prefix(&bytes);
        if whole < bytes.len() {
            store.recovered_bytes = bytes.len() - whole;
            let cut = std::fs::OpenOptions::new()
                .write(true)
                .open(&file)
                .and_then(|f| f.set_len(whole as u64).and_then(|()| f.sync_all()));
            cut.map_err(io("drop the unfinished last line of", &file))?;
        }
        let text = decode(&bytes[..whole], &file)?;
        let sealed = store.load(model, text)?;
        if !sealed && !text.is_empty() {
            store.rewrite_sealed(text)?;
        }
        Ok(store)
    }

    /// Read the store in `dir` without owning it: no lock, nothing created, nothing written. For a
    /// viewer that must work while a server holds the store. A last line that has no newline yet
    /// is a write in progress and is not read. The file is replayed through the same checks as
    /// [`Store::open`], so a chain that does not hold, or a step today's rules do not allow, is an
    /// error here too.
    ///
    /// # Errors
    /// A message when the file cannot be read or does not replay.
    pub fn open_read_only(
        model: &Model,
        version: ConstitutionVersion,
        dir: &Path,
    ) -> Result<Self, StoreError> {
        let file = dir.join("epistemic.jsonl");
        let bytes = match std::fs::read(&file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(source) => {
                return Err(StoreError::Io {
                    what: "read",
                    path: file,
                    source,
                });
            }
        };
        let complete = decode(&bytes[..complete_prefix(&bytes)], &file)?;
        let mut store = Self::ephemeral(version);
        store.load(model, complete)?;
        Ok(store)
    }

    /// Replay `text`; true when its lines were sealed, false for a file from before the seal.
    fn load(&mut self, model: &Model, text: &str) -> Result<bool, StoreError> {
        let sealed = text
            .lines()
            .next()
            .is_some_and(|first| serde_json::from_str::<Sealed>(first).is_ok());
        let mut steps = String::new();
        for (n, raw) in text.lines().enumerate() {
            let corrupt = |message: String| StoreError::Corrupt {
                line: n + 1,
                message,
            };
            let line = if sealed {
                let s: Sealed = serde_json::from_str(raw).map_err(|e| corrupt(e.to_string()))?;
                if s.seq != self.next_seq
                    || s.prev != self.tip
                    || s.hash != seal_hash(s.seq, &s.prev, &s.line)?
                {
                    return Err(corrupt("breaks the chain of the file".into()));
                }
                self.next_seq += 1;
                self.tip = s.hash;
                s.line
            } else {
                serde_json::from_str::<Line>(raw).map_err(|e| corrupt(e.to_string()))?
            };
            match line {
                Line::Graph(event) => self.replay(event).map_err(|source| StoreError::Replay {
                    line: n + 1,
                    source,
                })?,
                Line::Step(record) => {
                    steps.push_str(&serde_json::to_string(&*record)?);
                    steps.push('\n');
                }
            }
        }
        self.ledger = Ledger::from_jsonl(model, &steps).map_err(StoreError::History)?;
        Ok(sealed)
    }

    /// Seal a file written before lines were: the same lines, chained, put in place atomically.
    fn rewrite_sealed(&mut self, text: &str) -> Result<(), StoreError> {
        let Some(file) = self.file.clone() else {
            return Ok(());
        };
        let mut out = String::new();
        let (mut seq, mut tip) = (0, String::new());
        for raw in text.lines() {
            let line: Line = serde_json::from_str(raw)?;
            out.push_str(&seal_line(&mut seq, &mut tip, line)?);
        }
        let temp = file.with_extension("jsonl.tmp");
        let io = |source| StoreError::Io {
            what: "seal",
            path: file.clone(),
            source,
        };
        let mut handle = std::fs::File::create(&temp).map_err(io)?;
        handle
            .write_all(out.as_bytes())
            .and_then(|()| handle.sync_all())
            .map_err(io)?;
        std::fs::rename(&temp, &file).map_err(io)?;
        (self.next_seq, self.tip) = (seq, tip);
        Ok(())
    }

    fn replay(&mut self, event: Event) -> Result<(), Refusal> {
        match event {
            Event::Declare { entity, kind } => self.graph.declare(&entity, &kind),
            Event::Statement { entity, text } => self.graph.set_statement(&entity, &text),
            Event::Justify(j) => self.graph.justify(j),
            Event::Conflict(c) => self.graph.conflict(c),
        }
    }

    /// Whether changes are written to a file.
    #[must_use]
    pub fn is_persisted(&self) -> bool {
        self.file.is_some()
    }

    /// Add a justification.
    ///
    /// # Errors
    /// [`StoreError::Refused`], or the write failing.
    pub fn justify(&mut self, j: Justification) -> Result<(), StoreError> {
        self.change(|s| s.replay(Event::Justify(j)))
    }

    /// Add a conflict.
    ///
    /// # Errors
    /// [`StoreError::Refused`], or the write failing.
    pub fn conflict(&mut self, c: Conflict) -> Result<(), StoreError> {
        self.change(|s| s.replay(Event::Conflict(c)))
    }

    /// Run `change` on a copy that records its own lines; keep it only if it and the write succeed.
    ///
    /// # Errors
    /// [`StoreError::Refused`] when `change` is refused, or the write failing; memory and file are
    /// as they were in both cases.
    pub fn change(
        &mut self,
        change: impl FnOnce(&mut Self) -> Result<(), Refusal>,
    ) -> Result<(), StoreError> {
        let mut trial = self.clone();
        change(&mut trial).map_err(StoreError::Refused)?;
        let mut lines = String::new();
        for line in trial.new_lines(self) {
            lines.push_str(&seal_line(&mut trial.next_seq, &mut trial.tip, line)?);
        }
        self.write(&lines)?;
        *self = trial;
        Ok(())
    }

    /// What `trial` has that `old` does not, as lines: graph events first, then steps.
    fn new_lines(&self, old: &Self) -> Vec<Line> {
        let mut out = Vec::new();
        out.extend(
            self.graph
                .entities()
                .filter(|(e, _)| old.graph.kind_of(e).is_none())
                .map(|(e, k)| {
                    Line::Graph(Event::Declare {
                        entity: e.to_owned(),
                        kind: k.to_owned(),
                    })
                }),
        );
        out.extend(
            self.graph
                .statements()
                .filter(|(e, _)| old.graph.statement_of(e).is_none())
                .map(|(e, t)| {
                    Line::Graph(Event::Statement {
                        entity: e.to_owned(),
                        text: t.to_owned(),
                    })
                }),
        );
        out.extend(
            self.graph.justifications()[old.graph.justifications().len()..]
                .iter()
                .cloned()
                .map(|j| Line::Graph(Event::Justify(j))),
        );
        out.extend(
            self.graph.conflicts()[old.graph.conflicts().len()..]
                .iter()
                .cloned()
                .map(|c| Line::Graph(Event::Conflict(c))),
        );
        out.extend(
            self.ledger.records()[old.ledger.records().len()..]
                .iter()
                .cloned()
                .map(|r| Line::Step(Box::new(r))),
        );
        out
    }

    /// Append `lines` and make them durable. A write that fails part way is cut back to where the
    /// file was, so the next change does not land after a fragment.
    fn write(&self, lines: &str) -> Result<(), StoreError> {
        self.write_via(lines, |handle, bytes| {
            handle.write_all(bytes).and_then(|()| handle.sync_data())
        })
    }

    /// [`Store::write`] with the append itself passed in, so a test can cut it short.
    fn write_via(
        &self,
        lines: &str,
        append: impl FnOnce(&mut std::fs::File, &[u8]) -> std::io::Result<()>,
    ) -> Result<(), StoreError> {
        let (Some(file), false) = (&self.file, lines.is_empty()) else {
            return Ok(());
        };
        let io = |what, source| StoreError::Io {
            what,
            path: file.clone(),
            source,
        };
        let mut handle = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)
            .map_err(|e| io("open for appending", e))?;
        let before = handle.metadata().map_err(|e| io("measure", e))?.len();
        let written = append(&mut handle, lines.as_bytes());
        if let Err(source) = written {
            // A handle opened for appending cannot be cut back on Windows (it holds append access
            // but not write access, so SetEndOfFile answers "Access is denied", os error 5). Cut
            // through a second handle opened for writing; it is the same file on every platform.
            drop(handle);
            std::fs::OpenOptions::new()
                .write(true)
                .open(file)
                .and_then(|cutter| {
                    cutter.set_len(before)?;
                    cutter.sync_data()
                })
                .map_err(|e| io("undo a partial write to", e))?;
            return Err(io("write", source));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
