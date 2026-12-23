//! The history of epistemic transitions (`EPISTEMIC.md`).
//!
//! The constitution says which steps exist and what each needs. This module applies a step only
//! if the constitution allows it and records it in an append-only chain: nothing here knows what
//! `verified` means. No IO: the caller stores the text from [`Ledger::to_jsonl`] and gives it back
//! to [`Ledger::from_jsonl`], which replays every record against the constitution, so a file that
//! was edited, reordered or filled with steps the rules do not allow is refused.
//!
//! The chain hash shows that the history was not changed after the fact. It does not show that
//! what a record says is true: that depends on the origin the caller gave, and a caller that
//! speaks for an agent must give `agent_declared`.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use veritas_constitution::Constitution;
use veritas_infer::Model;

use crate::decide::column;

/// A transition asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// The entity (a name; the same name is the same entity).
    pub entity: String,
    /// Its kind, fixed on first use.
    pub kind: String,
    /// `verification`, `standing` or `freshness`.
    pub axis: String,
    /// The value the entity should reach.
    pub to: String,
    /// The rule or procedure that justifies the step.
    pub rule: String,
    /// The evidence used, by id.
    pub evidence: Vec<String>,
    /// Where the support comes from. The caller sets this from who is asking, never from a payload.
    pub origin: String,
    /// Who answers for the step, when someone does.
    pub authority: Option<String>,
    /// Why, in words a reviewer can check.
    pub justification: String,
}

/// A transition that happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Position in the history, from 0.
    pub seq: u64,
    /// What was asked.
    #[serde(flatten)]
    pub request: Request,
    /// The value before.
    pub from: String,
    /// The version of the constitution that allowed it.
    pub constitution: String,
    /// Hash of the previous record (empty for the first).
    pub prev: String,
    /// Hash of this one.
    pub hash: String,
}

/// Why a step was not applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A name, value or axis that is not a known symbol or not in its domain.
    Unknown(String),
    /// The constitution has no such step.
    NoSuchStep(String),
    /// The step exists but something it needs is missing.
    Missing(String),
    /// A stored history that does not hold together.
    Corrupt(String),
}

impl std::error::Error for Refusal {}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, why) = match self {
            Self::Unknown(w) => ("unknown", w),
            Self::NoSuchStep(w) => ("no such step", w),
            Self::Missing(w) => ("missing", w),
            Self::Corrupt(w) => ("corrupt history", w),
        };
        write!(f, "{kind}: {why}")
    }
}

/// A short name that cannot carry Datalog syntax into a query.
fn symbol(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text.starts_with(|c: char| c.is_ascii_lowercase())
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Whether a ground query has an answer. A query that fails to parse has none.
fn holds(model: &Model, query: &str) -> bool {
    model.query(query).is_ok_and(|answers| !answers.is_empty())
}

/// A name for an entity or an evidence id: wider than a symbol, still no control characters.
fn label(text: &str) -> bool {
    !text.is_empty() && text.len() <= 128 && !text.chars().any(char::is_control)
}

/// A fingerprint of the constitution's text, to say which version allowed a step.
#[must_use]
pub fn constitution_version(constitution: &Constitution) -> String {
    let mut hasher = Sha256::new();
    let mut files: Vec<&str> = constitution.files().collect();
    files.sort_unstable();
    for name in files {
        hasher.update(name.as_bytes());
        hasher.update([0]);
        hasher.update(constitution.file(name).unwrap_or_default().as_bytes());
        hasher.update([0]);
    }
    hex(&hasher.finalize())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn digest(record: &Record) -> String {
    let mut body = record.clone();
    body.hash = String::new();
    let text = serde_json::to_string(&body).unwrap_or_default();
    hex(&Sha256::digest(text.as_bytes()))
}

/// The append-only history.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Ledger {
    records: Vec<Record>,
    /// The last value of each (entity, axis) and the kind of each entity: derived from `records`
    /// when one is pushed, so a lookup does not scan the history.
    latest: BTreeMap<(String, String), String>,
    kinds: BTreeMap<String, String>,
}

impl Ledger {
    /// An empty history.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Every record, oldest first.
    #[must_use]
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// The records of one entity, oldest first.
    pub fn history<'a>(&'a self, entity: &'a str) -> impl Iterator<Item = &'a Record> {
        self.records
            .iter()
            .filter(move |r| r.request.entity == entity)
    }

    /// Where an entity stands on an axis: its last value there, or the constitution's initial one.
    #[must_use]
    pub fn state(&self, model: &Model, entity: &str, axis: &str) -> Option<String> {
        if !symbol(axis) {
            return None;
        }
        self.latest
            .get(&(entity.to_owned(), axis.to_owned()))
            .cloned()
            .or_else(|| column(model, &format!("initial_state({axis}, V)"), "V").pop())
    }

    /// Apply a step if the constitution allows it.
    ///
    /// # Errors
    /// [`Refusal`] naming what failed. Nothing is recorded then.
    pub fn apply(
        &mut self,
        model: &Model,
        constitution: &str,
        request: Request,
    ) -> Result<&Record, Refusal> {
        let from = self.check(model, &request)?;
        let mut record = Record {
            seq: self.records.len() as u64,
            request,
            from,
            constitution: constitution.to_owned(),
            prev: self
                .records
                .last()
                .map(|r| r.hash.clone())
                .unwrap_or_default(),
            hash: String::new(),
        };
        record.hash = digest(&record);
        Ok(self.push(record))
    }

    fn push(&mut self, record: Record) -> &Record {
        let r = &record.request;
        self.latest
            .insert((r.entity.clone(), r.axis.clone()), r.to.clone());
        self.kinds
            .entry(r.entity.clone())
            .or_insert_with(|| r.kind.clone());
        self.records.push(record);
        &self.records[self.records.len() - 1]
    }

    /// Everything the constitution requires for this step; returns the value before it.
    fn check(&self, model: &Model, r: &Request) -> Result<String, Refusal> {
        for (what, value) in [
            ("axis", &r.axis),
            ("target", &r.to),
            ("origin", &r.origin),
            ("kind", &r.kind),
        ] {
            if !symbol(value) {
                return Err(Refusal::Unknown(format!("{what} {value:?} is not a name")));
            }
        }
        if !label(&r.entity) || r.evidence.iter().any(|e| !label(e)) {
            return Err(Refusal::Unknown(
                "an entity or evidence id is empty, too long or has a control character".into(),
            ));
        }
        if !holds(model, &format!("domain(kind, {})", r.kind)) {
            return Err(Refusal::Unknown(format!("{} is not a kind", r.kind)));
        }
        if !holds(model, &format!("domain(provenance, {})", r.origin)) {
            return Err(Refusal::Unknown(format!("{} is not an origin", r.origin)));
        }
        if let Some(kind) = self.kinds.get(&r.entity)
            && *kind != r.kind
        {
            return Err(Refusal::Unknown(format!(
                "{} is a {kind}, not a {}",
                r.entity, r.kind
            )));
        }
        let Some(from) = self.state(model, &r.entity, &r.axis) else {
            return Err(Refusal::Unknown(format!("{} is not an axis", r.axis)));
        };
        let step = |pred: &str| format!("{pred}({}, {from}, {})", r.axis, r.to);
        if !holds(model, &format!("{}_step({from}, {})", r.axis, r.to)) {
            return Err(Refusal::NoSuchStep(format!(
                "{} cannot go from {from} to {} on {}",
                r.entity, r.to, r.axis
            )));
        }
        if r.rule.trim().is_empty() || r.justification.trim().is_empty() {
            return Err(Refusal::Missing("a rule and a justification".into()));
        }
        if holds(model, &step("step_needs_evidence")) && r.evidence.is_empty() {
            return Err(Refusal::Missing(format!("evidence for {from} to {}", r.to)));
        }
        if holds(model, &format!("origin_needs_authority({})", r.origin))
            && r.authority.as_deref().is_none_or(|a| a.trim().is_empty())
        {
            return Err(Refusal::Missing(format!(
                "an authority for origin {}",
                r.origin
            )));
        }
        if holds(model, &step("step_needs_trusted_origin"))
            && !holds(model, &format!("trusted_origin({})", r.origin))
        {
            return Err(Refusal::Missing(format!(
                "a trusted origin for {from} to {}; {} is not one",
                r.to, r.origin
            )));
        }
        Ok(from)
    }

    /// The history as one JSON record per line.
    #[must_use]
    pub fn to_jsonl(&self) -> String {
        self.records
            .iter()
            .filter_map(|r| serde_json::to_string(r).ok())
            .map(|line| line + "\n")
            .collect()
    }

    /// Read a history back and replay it: the chain must be intact and every step must have been
    /// allowed by the constitution it names *as it is now*, in order.
    ///
    /// # Errors
    /// [`Refusal::Corrupt`] for a line that is not a record, a broken chain or a changed record;
    /// any other refusal for a step the current rules do not allow.
    pub fn from_jsonl(model: &Model, text: &str) -> Result<Self, Refusal> {
        let mut ledger = Self::new();
        for (n, line) in text.lines().enumerate() {
            let record: Record = serde_json::from_str(line)
                .map_err(|e| Refusal::Corrupt(format!("line {}: {e}", n + 1)))?;
            let expected_prev = ledger
                .records
                .last()
                .map(|r| r.hash.clone())
                .unwrap_or_default();
            if record.seq != n as u64
                || record.prev != expected_prev
                || record.hash != digest(&record)
            {
                return Err(Refusal::Corrupt(format!("line {} breaks the chain", n + 1)));
            }
            let from = ledger.check(model, &record.request)?;
            if from != record.from {
                return Err(Refusal::Corrupt(format!(
                    "line {}: from is {}, should be {from}",
                    n + 1,
                    record.from
                )));
            }
            ledger.push(record);
        }
        Ok(ledger)
    }

    /// How many entities sit on each value of an axis (a compact view for an agent).
    #[must_use]
    pub fn census(&self, model: &Model, axis: &str) -> BTreeMap<String, usize> {
        let mut out = BTreeMap::new();
        let mut seen: Vec<&str> = self
            .records
            .iter()
            .map(|r| r.request.entity.as_str())
            .collect();
        seen.sort_unstable();
        seen.dedup();
        for entity in seen {
            if let Some(value) = self.state(model, entity, axis) {
                *out.entry(value).or_default() += 1;
            }
        }
        out
    }
}
