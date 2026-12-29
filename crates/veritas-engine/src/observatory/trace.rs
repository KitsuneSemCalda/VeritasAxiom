//! From an event to the decision it belongs to, and from there to what the decision rested on:
//! the timeline, one decision, the inventory, the health of each crate and the kept replays.
//!
//! Everything here is a join by a name another module wrote (the request id, the decision id, an
//! entity's name). Nothing is inferred: what has no counterpart is said to have none.

use std::collections::BTreeMap;

use serde_json::{Value as Json, json};
use veritas_knowledge::activity::{self, Component, Event, Outcome};

use super::{Observatory, limit, param};
use crate::decisions::Entry;
use crate::explanation::Explanation;
use crate::feedback::Link;

const PAGE_DEFAULT: usize = 100;
const PAGE_MAX: usize = 500;
const HISTORY: usize = 20_000;
const NO_EXPLANATION: &str = "no explanation was kept with this decision (it is older than \
    explanations, or its explanation was rotated away); it is not rebuilt from today's rules, \
    which may be different";

/// `d` and twelve hex digits.
pub(super) fn decision_id_ok(id: &str) -> bool {
    id.len() == 13
        && id.starts_with('d')
        && id[1..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn name_of<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// One line of the timeline.
struct Row {
    at: u64,
    component: String,
    operation: String,
    outcome: String,
    risk: String,
    id: Option<String>,
    shown: Json,
}

impl Observatory<'_> {
    fn history(&self) -> (Vec<Entry>, BTreeMap<String, Explanation>) {
        let Some(dir) = self.state.as_deref() else {
            return (Vec::new(), BTreeMap::new());
        };
        let why = crate::explanation::read(dir, HISTORY)
            .into_iter()
            .map(|e| (e.decision.clone(), e))
            .collect();
        (crate::decisions::read(dir, HISTORY), why)
    }

    fn activity(&self) -> Result<activity::Read, String> {
        let dir = self
            .log
            .as_deref()
            .ok_or("the Observatory was started without an activity log (--log <dir>)")?;
        activity::read(dir)
    }

    /// Log events and decisions together, newest first, a page at a time. `until` is the time the
    /// first page was read: with it, lines written meanwhile do not shift the pages that follow.
    pub(super) fn timeline(&self, query: &str) -> Json {
        let number = |name| param(query, name).and_then(|v| v.parse::<u64>().ok());
        let (entries, why) = self.history();
        let (events, log_error, skipped) = match self.activity() {
            Ok(read) => (read.events, None, read.skipped),
            Err(error) => (Vec::new(), Some(error), 0),
        };
        let decided: BTreeMap<&str, (String, &Entry)> = entries
            .iter()
            .filter_map(|e| Some((e.request_id()?, (e.id(), e))))
            .collect();
        let risk_of = |id: &str| why.get(id).map_or("unrecorded", |w| w.risk()).to_owned();
        let mut rows: Vec<Row> = events
            .iter()
            .map(|e| {
                let decision = decided.get(e.id.as_str());
                Row {
                    at: e.at,
                    component: e.component.name().to_owned(),
                    operation: name_of(&e.operation),
                    outcome: name_of(&e.outcome),
                    risk: decision.map_or_else(|| "none".to_owned(), |(id, _)| risk_of(id)),
                    id: Some(e.id.clone()),
                    shown: json!({
                        "source": "log", "duration_us": e.duration_us, "calls": e.calls,
                        "code": e.code, "decision": decision.map(|(id, _)| id),
                    }),
                }
            })
            .collect();
        rows.extend(entries.iter().map(|e| {
            let id = e.id();
            Row {
                at: e.at.saturating_mul(1000),
                component: Component::VeritasEngine.name().to_owned(),
                operation: format!("decision_{}", e.source),
                outcome: e.decision.clone(),
                risk: risk_of(&id),
                id: e.request_id().map(str::to_owned),
                shown: json!({"source": "decision", "tool": e.tool, "decision": id}),
            }
        }));
        let newest = rows.iter().map(|r| r.at).max().unwrap_or(0);
        let until = number("until").unwrap_or(newest);
        let from = number("from").unwrap_or(0);
        let to = number("to").unwrap_or(u64::MAX).min(until);
        let wants = |name: &str, value: &str| {
            param(query, name).is_none_or(|want| want.is_empty() || want == value)
        };
        rows.retain(|r| {
            (from..=to).contains(&r.at)
                && wants("crate", &r.component)
                && wants("operation", &r.operation)
                && wants("outcome", &r.outcome)
                && wants("risk", &r.risk)
                && param(query, "id").is_none_or(|want| r.id.as_deref() == Some(&*want))
        });
        rows.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
        let total = rows.len();
        let offset = usize::try_from(number("offset").unwrap_or(0)).unwrap_or(usize::MAX);
        let page: Vec<Json> = rows
            .into_iter()
            .skip(offset)
            .take(limit(query, PAGE_DEFAULT, PAGE_MAX))
            .map(|r| {
                let mut row = r.shown;
                row["at"] = json!(r.at);
                row["crate"] = json!(r.component);
                row["operation"] = json!(r.operation);
                row["outcome"] = json!(r.outcome);
                row["risk"] = json!(r.risk);
                row["id"] = json!(r.id);
                row
            })
            .collect();
        let next = offset.saturating_add(page.len());
        json!({
            "total": total, "offset": offset, "shown": page.len(), "until": until,
            "next": (next < total).then_some(next),
            "rows": page, "log_error": log_error, "log_lines_skipped": skipped,
        })
    }

    /// One decision with everything recorded about it, each part from its own record.
    pub(super) fn decision(&self, id: &str) -> Json {
        let Some(dir) = self.state.as_deref() else {
            return json!({"error": "the Observatory was started without a state directory"});
        };
        let (entries, why) = self.history();
        let Some(entry) = entries.iter().find(|e| e.id() == id) else {
            return json!({"error": "no such decision in the record; it may have been rotated away"});
        };
        let outcomes = crate::feedback::read(dir);
        let after = match crate::feedback::link(&entries, &outcomes).remove(id) {
            Some(Link::Matched(o)) => json!({"found": true, "ran": o.ran, "at": o.at}),
            Some(Link::Ambiguous) => {
                json!({"found": false, "why": "more than one decision or outcome has this id"})
            }
            Some(Link::NoOutcome) => {
                json!({"found": false, "why": "nothing was seen after it: refused, not approved, or not reported"})
            }
            _ => {
                json!({"found": false, "why": "the harness named no call, so nothing can be matched"})
            }
        };
        let (events, log_error): (Vec<Event>, _) = match (self.activity(), entry.request_id()) {
            (Ok(read), Some(request)) => (
                read.events
                    .into_iter()
                    .filter(|e| e.id == request)
                    .collect(),
                None,
            ),
            (Ok(_), None) => (
                Vec::new(),
                Some("this decision has no request id, so no log line can be its own".to_owned()),
            ),
            (Err(error), _) => (Vec::new(), Some(error)),
        };
        let store = self.store().ok();
        let consulted: Vec<Json> = entry
            .consulted
            .iter()
            .map(|name| {
                json!({
                    "name": name,
                    "in_ledger": store.as_ref().is_some_and(|s| s.graph.kind_of(name).is_some()),
                    // What the hooks watched is a premise; a profile was only printed in a question.
                    "role": if name.starts_with("obs:") { "premise" } else { "shown_only" },
                })
            })
            .collect();
        let explanation = why.get(id);
        json!({
            "id": id,
            "entry": entry,
            "risk": explanation.map_or("unrecorded", |w| w.risk()),
            "explanation": explanation,
            "explanation_missing": explanation.is_none().then_some(NO_EXPLANATION),
            "same_constitution_as_today": explanation
                .map(|w| w.constitution == self.version.as_str()),
            "proof": explanation.map(|w| if w.assumed_absent.is_empty() {
                "checked: accepted by the independent checker"
            } else {
                "conditional: accepted by the independent checker, and the absences it lists were confirmed only by the model that produced it"
            }),
            "consulted": consulted,
            "after": after,
            "human_answer": "unknown: the harness does not tell the hook what the person answered",
            "events": events,
            "log_error": log_error,
        })
    }

    /// What there is: crates, rules, skills, library entries, capabilities and learned reports, each
    /// with what the ledger and the decisions have about it.
    pub(super) fn inventory(&self, query: &str) -> Json {
        let mut items: Vec<(&'static str, String, String, Vec<String>, usize)> = Vec::new();
        let mut unavailable: BTreeMap<&'static str, String> = BTreeMap::new();
        let (entries, why) = self.history();

        for component in Component::ALL {
            items.push((
                "crate",
                component.name().to_owned(),
                String::new(),
                Vec::new(),
                0,
            ));
        }
        match self.activity() {
            Ok(read) => {
                for item in &mut items {
                    let calls: u64 = read
                        .events
                        .iter()
                        .filter(|e| e.component.name() == item.1)
                        .map(|e| u64::from(e.calls))
                        .sum();
                    item.2 = format!("{calls} calls in the log");
                }
            }
            Err(error) => {
                unavailable.insert("activity log", error);
            }
        }
        let mut uses: BTreeMap<&str, usize> = BTreeMap::new();
        for explanation in why.values() {
            for rule in &explanation.rules {
                *uses.entry(rule).or_default() += 1;
            }
        }
        for at in 0..self.model.rules().len() {
            let Some(text) = self.model.rule_text(at) else {
                continue;
            };
            let text = crate::explanation::short(&text);
            let used = uses.get(text.as_str()).copied().unwrap_or(0);
            items.push(("rule", text, String::new(), Vec::new(), used));
        }
        match self.skills.as_deref() {
            Some(dir) if dir.is_dir() => {
                let library = crate::skills::SkillLibrary::new(dir.to_owned(), dir.to_owned());
                for name in library.sizes().into_keys() {
                    let detail = library
                        .load(&name)
                        .and_then(|l| l.description)
                        .unwrap_or_default();
                    let used = why
                        .values()
                        .filter(|w| w.skill.as_deref() == Some(&name))
                        .count();
                    items.push(("skill", name, detail, Vec::new(), used));
                }
            }
            Some(_) => {
                unavailable.insert("skills", "the skills directory cannot be read".to_owned());
            }
            None => {
                unavailable.insert("skills", "started without --skills".to_owned());
            }
        }
        match self.library.as_deref().map(veritas_library::read_approved) {
            Some(Ok((approved, problems))) => {
                for entry in approved {
                    items.push(("library", entry.name, entry.title, Vec::new(), 0));
                }
                if !problems.is_empty() {
                    unavailable.insert(
                        "library entries",
                        format!("{} files are not valid entries", problems.len()),
                    );
                }
            }
            Some(Err(_)) => {
                unavailable.insert("library", "the library cannot be read".to_owned());
            }
            None => {
                unavailable.insert("library", "started without --library".to_owned());
            }
        }
        match self.registry() {
            Ok(registry) => {
                for p in registry.all() {
                    let entity = format!("cap:{}", p.name);
                    let used = entries
                        .iter()
                        .filter(|e| e.consulted.contains(&entity))
                        .count();
                    let detail = format!(
                        "{} subcommands, {} flags; a profile allows nothing",
                        p.subcommands.len(),
                        p.flags.len()
                    );
                    items.push(("capability", p.name.clone(), detail, vec![entity], used));
                }
            }
            Err(error) => {
                unavailable.insert("capabilities", error);
            }
        }
        if let Some(dir) = self.state.as_deref() {
            for report in crate::learned::list(dir) {
                if let Some(id) = report["id"].as_str() {
                    items.push((
                        "learned",
                        id.to_owned(),
                        "a candidate for the operator; no decision reads it".to_owned(),
                        vec![format!("learned:{id}")],
                        0,
                    ));
                }
            }
        }
        // Only the entities the ledger has now are links.
        match self.store() {
            Ok(store) => {
                for item in &mut items {
                    item.3.retain(|name| store.graph.kind_of(name).is_some());
                }
            }
            Err(error) => {
                unavailable.insert("ledger", error);
                for item in &mut items {
                    item.3.clear();
                }
            }
        }
        let words = param(query, "q").unwrap_or_default().to_lowercase();
        let kind = param(query, "kind").unwrap_or_default();
        items.retain(|(k, name, detail, _, _)| {
            (kind.is_empty() || kind == *k)
                && words
                    .split_whitespace()
                    .all(|w| name.to_lowercase().contains(w) || detail.to_lowercase().contains(w))
        });
        let total = items.len();
        let offset = param(query, "offset")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        let page: Vec<Json> = items
            .into_iter()
            .skip(offset)
            .take(limit(query, PAGE_DEFAULT, PAGE_MAX))
            .map(|(kind, name, detail, entities, decisions)| {
                json!({"kind": kind, "name": name, "detail": detail,
                       "entities": entities, "decisions": decisions})
            })
            .collect();
        let next = offset.saturating_add(page.len());
        json!({"total": total, "offset": offset, "next": (next < total).then_some(next),
               "items": page, "unavailable": unavailable})
    }

    /// Per crate and operation: how many calls, how they ended and how long they took.
    pub(super) fn health(&self) -> Json {
        let read = match self.activity() {
            Ok(read) => read,
            Err(error) => return json!({"error": error}),
        };
        let mut groups: BTreeMap<(Component, activity::Operation), Vec<&Event>> = BTreeMap::new();
        for event in &read.events {
            groups
                .entry((event.component, event.operation))
                .or_default()
                .push(event);
        }
        let rows: Vec<Json> = groups
            .into_iter()
            .map(|((component, operation), events)| {
                let calls = |want: Outcome| -> u64 {
                    events
                        .iter()
                        .filter(|e| e.outcome == want)
                        .map(|e| u64::from(e.calls))
                        .sum()
                };
                // A line can stand for several calls: its mean is what one of them took.
                let mut each: Vec<u64> = events
                    .iter()
                    .map(|e| e.duration_us / u64::from(e.calls.max(1)))
                    .collect();
                each.sort_unstable();
                let at = |percent: usize| each[(each.len() - 1) * percent / 100];
                json!({
                    "crate": component.name(), "operation": operation,
                    "ok": calls(Outcome::Ok), "refused": calls(Outcome::Refused),
                    "errors": calls(Outcome::Error),
                    "median_us": at(50), "p95_us": at(95), "max_us": at(100),
                    "last": events.iter().map(|e| e.at).max(),
                })
            })
            .collect();
        json!({
            "rows": rows,
            "silent": read.missing.iter().map(|c| c.name()).collect::<Vec<_>>(),
            "lines_skipped": read.skipped,
            "meaning": "what the kept log files hold; older lines were rotated away",
        })
    }

    pub(super) fn interventions(&self) -> Json {
        self.state.as_deref().map_or_else(
            || json!({"error": "no state directory"}),
            crate::interventions::of_state,
        )
    }

    pub(super) fn replays(&self) -> Json {
        let Some(dir) = self.state.as_deref() else {
            return json!({"error": "no state directory"});
        };
        json!({
            "meaning": "what a proposed rule would have changed on reviewed cases, tried offline; nothing was applied. Cases of the test partition are counted and not shown",
            "replays": crate::replay::list(dir),
        })
    }
}
