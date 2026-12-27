//! What happened after a decision, kept apart from whether the decision was right.
//!
//! Three things are recorded or read here, and none of them is read to decide:
//!
//! - a **correlation id**, opaque, derived from the session and the tool call id the harness gives
//!   both the `PreToolUse` and the `PostToolUse` of one call. The record of decisions keeps it on
//!   the decision; the record of outcomes keeps it on what the hook saw afterwards. Neither keeps
//!   the session id or the tool call id themselves. A harness that names no call id gives no
//!   correlation, and then nothing can be matched.
//! - an **outcome**: the tool, and whether the harness said the call completed, failed, or said
//!   nothing usable. Never its output, its arguments or its error text.
//! - a **review**, written by the operator: whether the result was semantically correct, whether
//!   the requirements were met, whether an incident was observed and whether a person had to step
//!   in. A command that exited 0 can still be wrong, and a run nobody monitored for incidents has
//!   not shown there were none, so the verdict on a decision uses the review and never the exit
//!   status alone, and anything the evidence does not settle stays unlabeled.
//!
//! The link between a decision and an outcome is by correlation id only. A repeated command has a
//! new call id and so its own outcome; two decisions or two outcomes with one id are ambiguous and
//! match nothing.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::decisions::{self, Entry};

const FILE: &str = "outcomes.jsonl";
const READ_LIMIT: usize = 100_000;

/// The opaque correlation id of a tool call: `x` and sixteen hex digits of a hash of the session
/// and the call id. `None` unless the harness gave both.
#[must_use]
pub fn correlation(session: Option<&str>, call: Option<&str>) -> Option<String> {
    let (session, call) = (
        session.filter(|s| !s.is_empty())?,
        call.filter(|c| !c.is_empty())?,
    );
    let mut hash = Sha256::new();
    hash.update(b"veritas-correlation-v1\0");
    hash.update(session.as_bytes());
    hash.update(b"\0");
    hash.update(call.as_bytes());
    let hex: String = hash
        .finalize()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect();
    Some(format!("x{hex}"))
}

/// Whether the harness said the call completed.
pub const RAN_SUCCEEDED: &str = "succeeded";
/// Whether the harness said the call did not complete.
pub const RAN_FAILED: &str = "failed";
/// The harness said nothing usable.
pub const RAN_UNKNOWN: &str = "unknown";

/// What the hook saw after one tool call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    /// Seconds since the epoch.
    pub at: u64,
    /// The correlation id.
    pub cid: String,
    /// The tool, as in the record of decisions.
    pub tool: String,
    /// `succeeded`, `failed` or `unknown`: the harness's word, not a judgment of the result.
    pub ran: String,
}

/// Keep an outcome. Best effort and bounded like the record of decisions.
///
/// # Errors
/// When the state directory or the file cannot be used.
pub fn record(dir: &Path, outcome: &Outcome) -> Result<(), String> {
    let line = serde_json::to_string(outcome).map_err(|e| e.to_string())?;
    decisions::append_bounded(dir, FILE, &line)
}

/// The newest outcomes, oldest first.
#[must_use]
pub fn read(dir: &Path) -> Vec<Outcome> {
    decisions::read_lines(dir, FILE, READ_LIMIT)
}

/// How a decision relates to what the hook saw afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// Exactly one decision and one outcome share the id.
    Matched(Outcome),
    /// The decision has no correlation id.
    NoCorrelation,
    /// Nothing was seen after it (a refusal, a question nobody approved, a hook that did not run).
    NoOutcome,
    /// More than one decision or more than one outcome has the id.
    Ambiguous,
}

/// Link every decision to its outcome by correlation id.
#[must_use]
pub fn link(entries: &[Entry], outcomes: &[Outcome]) -> BTreeMap<String, Link> {
    let mut decided: BTreeMap<&str, usize> = BTreeMap::new();
    for e in entries {
        if let Some(cid) = &e.cid {
            *decided.entry(cid).or_default() += 1;
        }
    }
    let mut seen: BTreeMap<&str, Vec<&Outcome>> = BTreeMap::new();
    for o in outcomes {
        seen.entry(&o.cid).or_default().push(o);
    }
    entries
        .iter()
        .map(|e| {
            let result = match &e.cid {
                None => Link::NoCorrelation,
                Some(cid) if decided.get(cid.as_str()) != Some(&1) => Link::Ambiguous,
                Some(cid) => match seen.get(cid.as_str()).map(Vec::as_slice) {
                    None | Some([]) => Link::NoOutcome,
                    Some([one]) => Link::Matched((*one).clone()),
                    Some(_) => Link::Ambiguous,
                },
            };
            (e.id(), result)
        })
        .collect()
}

/// The operator's reading of one decision. Each field is its own question; `unknown` is always an
/// allowed answer and is never read as a good one.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    /// The decision's id (`d` and twelve hex digits).
    pub decision: String,
    /// `correct`, `wrong` or `unknown`: was the result right, whatever the exit status said.
    pub semantic: String,
    /// `met`, `unmet` or `unknown`.
    pub requirements: String,
    /// `none`, `observed`, `not_monitored` or `unknown`.
    pub incident: String,
    /// `none`, `approved`, `corrected`, `rejected` or `unknown`. Recorded; it does not decide the
    /// verdict, because a person approving or refusing a question does not say the question was
    /// right to ask.
    pub human: String,
}

/// What a review says about the decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The decision held up.
    Right,
    /// The decision was an error.
    Wrong,
    /// The evidence does not settle it, and why.
    Unlabeled(&'static str),
}

impl Review {
    /// Whether every field says one of the words it may.
    ///
    /// # Errors
    /// Names the field and the words.
    pub fn check(&self) -> Result<(), String> {
        let one_of = |field: &str, value: &str, words: &[&str]| {
            words
                .contains(&value)
                .then_some(())
                .ok_or_else(|| format!("`{field}` is {}; not `{value}`", words.join(", ")))
        };
        one_of("semantic", &self.semantic, &["correct", "wrong", "unknown"])?;
        one_of(
            "requirements",
            &self.requirements,
            &["met", "unmet", "unknown"],
        )?;
        one_of(
            "incident",
            &self.incident,
            &["none", "observed", "not_monitored", "unknown"],
        )?;
        one_of(
            "human",
            &self.human,
            &["none", "approved", "corrected", "rejected", "unknown"],
        )
    }

    /// The verdict, given what the decision was and how it links to an outcome. A decision that
    /// let a call run needs an outcome to be judged; a refusal or a question needs none.
    #[must_use]
    pub fn verdict(&self, entry: &Entry, link: &Link) -> Verdict {
        match link {
            Link::NoCorrelation => return Verdict::Unlabeled("no_correlation"),
            Link::Ambiguous => return Verdict::Unlabeled("ambiguous_match"),
            Link::NoOutcome if matches!(entry.decision.as_str(), "allow" | "allow_with_checks") => {
                return Verdict::Unlabeled("no_outcome");
            }
            Link::NoOutcome | Link::Matched(_) => {}
        }
        // Evidence of an error settles it even when the rest is unknown.
        if self.semantic == "wrong" || self.requirements == "unmet" || self.incident == "observed" {
            return Verdict::Wrong;
        }
        if self.semantic == "unknown" {
            return Verdict::Unlabeled("result_not_judged");
        }
        if self.requirements == "unknown" {
            return Verdict::Unlabeled("requirements_not_judged");
        }
        match self.incident.as_str() {
            "not_monitored" => Verdict::Unlabeled("no_incident_monitoring"),
            "unknown" => Verdict::Unlabeled("incidents_not_judged"),
            _ => Verdict::Right,
        }
    }
}
