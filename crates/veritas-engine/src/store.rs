//! The epistemic state a server holds: the ledger and the dependency graph, optionally kept in a
//! file so it survives a restart.
//!
//! One JSON line per event: `{"graph": ...}` for a declaration, justification or conflict, and
//! `{"step": ...}` for a ledger record. A change is applied to copies, written, and only then
//! kept, so a failed write leaves memory and disk as they were. On start the file is replayed
//! through the same checks as a live call: a corrupt or forged file refuses the server.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use veritas_infer::Model;

use crate::epistemic::{Ledger, Record, Refusal};
use crate::truth::{Conflict, Graph, Justification};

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

/// Ledger, graph and where they live.
#[derive(Debug, Clone)]
pub struct Store {
    /// The history of steps.
    pub ledger: Ledger,
    /// What depends on what.
    pub graph: Graph,
    /// The fingerprint of the constitution steps are recorded under.
    pub version: String,
    file: Option<PathBuf>,
    /// Held for as long as the store lives; the operating system releases it on exit.
    _lock: Option<std::sync::Arc<std::fs::File>>,
}

impl Store {
    /// A store that lives in memory only.
    #[must_use]
    pub fn ephemeral(version: String) -> Self {
        Self {
            ledger: Ledger::new(),
            graph: Graph::new(),
            version,
            file: None,
            _lock: None,
        }
    }

    /// Open (or create) the store in `dir`, replaying what is there against the current rules.
    ///
    /// # Errors
    /// A message when the file cannot be read or does not replay.
    pub fn open(model: &Model, version: String, dir: &Path) -> Result<Self, String> {
        let file = dir.join("epistemic.jsonl");
        // One writer: two servers appending to one chain would break it for both.
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("epistemic.lock"))
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        lock.try_lock()
            .map_err(|_| format!("{} is in use by another veritas-engine", dir.display()))?;
        let mut store = Self {
            ledger: Ledger::new(),
            graph: Graph::new(),
            version,
            file: Some(file.clone()),
            _lock: Some(std::sync::Arc::new(lock)),
        };
        let text = match std::fs::read_to_string(&file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        store.load(model, &text)?;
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
    pub fn open_read_only(model: &Model, version: String, dir: &Path) -> Result<Self, String> {
        let file = dir.join("epistemic.jsonl");
        let text = match std::fs::read_to_string(&file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        let complete = text.rfind('\n').map_or("", |end| &text[..=end]);
        let mut store = Self::ephemeral(version);
        store.load(model, complete)?;
        Ok(store)
    }

    fn load(&mut self, model: &Model, text: &str) -> Result<(), String> {
        let mut steps = String::new();
        for (n, line) in text.lines().enumerate() {
            match serde_json::from_str::<Line>(line).map_err(|e| format!("line {}: {e}", n + 1))? {
                Line::Graph(event) => self
                    .replay(event)
                    .map_err(|e| format!("line {}: {e}", n + 1))?,
                Line::Step(record) => {
                    let record = *record;
                    steps.push_str(&serde_json::to_string(&record).map_err(|e| e.to_string())?);
                    steps.push('\n');
                }
            }
        }
        self.ledger = Ledger::from_jsonl(model, &steps).map_err(|e| e.to_string())?;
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
    /// The refusal, or the write failing.
    pub fn justify(&mut self, j: Justification) -> Result<(), String> {
        self.change(|s| s.replay(Event::Justify(j)))
    }

    /// Add a conflict.
    ///
    /// # Errors
    /// The refusal, or the write failing.
    pub fn conflict(&mut self, c: Conflict) -> Result<(), String> {
        self.change(|s| s.replay(Event::Conflict(c)))
    }

    /// Run `change` on a copy that records its own lines; keep it only if it and the write succeed.
    pub fn change(
        &mut self,
        change: impl FnOnce(&mut Self) -> Result<(), Refusal>,
    ) -> Result<(), String> {
        let mut trial = self.clone();
        change(&mut trial).map_err(|e| e.to_string())?;
        let mut lines = String::new();
        for line in trial.new_lines(self) {
            lines.push_str(&serde_json::to_string(&line).map_err(|e| e.to_string())?);
            lines.push('\n');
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

    fn write(&self, lines: &str) -> Result<(), String> {
        let (Some(file), false) = (&self.file, lines.is_empty()) else {
            return Ok(());
        };
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)
            .and_then(|mut f| f.write_all(lines.as_bytes()).and_then(|()| f.sync_data()))
            .map_err(|e| format!("could not write {}: {e}", file.display()))
    }
}
