//! Whether the research an agent recorded has the shape the constitution asks for before new
//! behavior is built (`constitution/RESEARCH.md`).
//!
//! The server reads its own knowledge store. It does not read a source and cannot tell whether one
//! is good: it counts the recorded `src:` evidence that is still standing and checks that nothing
//! recorded is in open conflict. A pass means the record has that shape, never that it is right.

use serde_json::{Value as Json, json};
use veritas_infer::{Model, TaskFact};

use crate::decide::column;
use crate::store::Store;

/// Prefix of the entities that record a source.
pub(crate) const SOURCE_PREFIX: &str = "src:";

/// The research check for one moment of the store.
pub(crate) struct Research {
    /// Sources that count.
    pub(crate) sources: Vec<String>,
    /// Sources that are recorded and do not count, with why.
    pub(crate) not_counted: Vec<(String, String)>,
    pub(crate) needed: usize,
    pub(crate) open_conflicts: Vec<crate::names::ConflictId>,
}

impl Research {
    pub(crate) fn ok(&self) -> bool {
        self.sources.len() >= self.needed && self.open_conflicts.is_empty()
    }

    pub(crate) fn report(&self) -> Json {
        let mut report = json!({
            "recorded_sources": self.sources,
            "needed": self.needed,
            "not_counted": self.not_counted.iter()
                .map(|(s, why)| json!({"source": s, "why": why})).collect::<Vec<_>>(),
            "open_conflicts": self.open_conflicts,
            "satisfied": self.ok(),
            "meaning": "the record has the shape the constitution asks for; the server cannot \
                        read the sources or tell whether they are right",
        });
        if !self.ok() {
            report["what_to_do"] = json!(format!(
                "record at least {} sources as evidence entities named `src:<name>` (declare \
                 kind `evidence`, then step them to supported with where each came from: the \
                 document, its version or date, the passage), and settle any conflict between \
                 them; then plan again",
                self.needed
            ));
        }
        report
    }

    /// The fact `decide` reads, only when the check holds.
    pub(crate) fn fact(&self) -> Option<TaskFact> {
        self.ok()
            .then(|| {
                TaskFact::computed("observed_evidence(research_recorded)", "store:research").ok()
            })
            .flatten()
    }
}

/// The statement a source makes to say which question it answers.
pub(crate) fn source_statement(question: &str) -> String {
    format!("source_for(\"{question}\")")
}

/// A question is one line of plain text, so that it has a single spelling inside a statement.
pub(crate) fn question_ok(question: &str) -> bool {
    !question.trim().is_empty()
        && question.len() <= 200
        && !question
            .chars()
            .any(|c| c == '"' || c == '\\' || c.is_control())
}

/// `None` when the constitution asks for no research (no `research_min_sources` fact).
///
/// Research answers a question. With a `question`, only the sources whose statement is
/// `source_for("<question>")` count: what was found out for another question does not satisfy this
/// one. Without a question only unscoped sources (no statement) count, so a source recorded for a
/// question is never reused for a request that names none.
pub(crate) fn assess(model: &Model, store: &Store, question: Option<&str>) -> Option<Research> {
    let needed: usize = column(model, "research_min_sources(N)", "N")
        .first()?
        .parse()
        .ok()?;
    let allowed = column(model, "premise_admissible(V)", "V");
    let mut sources = Vec::new();
    let mut not_counted = Vec::new();
    for (entity, kind) in store.graph.entities() {
        if kind != "evidence" || !entity.starts_with(SOURCE_PREFIX) {
            continue;
        }
        let at = |axis| store.ledger.state(model, entity, axis).unwrap_or_default();
        let (verification, standing, freshness) =
            (at("verification"), at("standing"), at("freshness"));
        let stated = store.graph.statement_of(entity);
        let out_of_scope = match (question, stated) {
            (Some(q), Some(text)) if text == source_statement(q) => None,
            (Some(q), Some(text)) if text.starts_with("source_for(") => Some(format!(
                "it was recorded for another question ({text}), not {q:?}"
            )),
            (Some(q), _) => Some(format!(
                "it does not state that it answers {q:?}: declare it with the statement `{}`",
                source_statement(q)
            )),
            (None, None) => None,
            (None, Some(text)) => Some(format!(
                "it was recorded for a question ({text}) and this request names none: pass \
                 `question`"
            )),
        };
        let why = if let Some(reason) = out_of_scope {
            Some(reason)
        } else if standing != "open" {
            Some(format!("it is {standing}"))
        } else if freshness != "current" {
            Some("it is stale: revalidate it".to_owned())
        } else if !allowed.contains(&verification) {
            Some(format!(
                "it is only {verification}: attach where it came from and step it to supported"
            ))
        } else {
            None
        };
        match why {
            None => sources.push(entity.to_owned()),
            Some(why) => not_counted.push((entity.to_owned(), why)),
        }
    }
    let open_conflicts = store
        .graph
        .assess(model, &store.ledger)
        .open_conflicts
        .into_iter()
        .filter(|id| {
            store.graph.conflicts().iter().any(|c| {
                &c.id == id
                    && (c.a.as_str().starts_with(SOURCE_PREFIX)
                        || c.b.as_str().starts_with(SOURCE_PREFIX))
            })
        })
        .collect();
    Some(Research {
        sources,
        not_counted,
        needed,
        open_conflicts,
    })
}
