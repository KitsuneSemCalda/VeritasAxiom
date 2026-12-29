//! How often a person was stopped, and what for, from the record of decisions.
//!
//! Three things that all look like an interruption are kept apart: an approval the constitution
//! requires (a critical action, an owner's decision, a refusal), a check the agent can meet by
//! itself (`blocked_pending`), and a question asked only because the lists do not cover the call.
//! The last are the candidates for a narrower rule. They are candidates and no more: the record
//! does not know what the person answered, and a question nobody needed looks the same as one
//! that stopped something.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{Value as Json, json};

use crate::decisions::Entry;
use crate::feedback::Link;

const TOP: usize = 25;
const READ: usize = 100_000;

/// Why a call was not covered by the lists, as one of a closed set of words: the message itself
/// can hold a word of the command, and the record of decisions keeps none.
#[must_use]
pub fn kind_of(reason: &str) -> &'static str {
    if reason.starts_with("the tool ") {
        "tool"
    } else if reason.starts_with("a command with ") {
        "shell_construct"
    } else if reason.starts_with("an assignment ") {
        "assignment"
    } else if reason.ends_with("options not known to be read-only")
        || reason.ends_with("with an option and no value")
    {
        "options"
    } else if reason.starts_with("the program ") || reason.starts_with('`') {
        "program"
    } else {
        "other"
    }
}

/// The words [`kind_of`] uses.
pub const KINDS: [&str; 6] = [
    "tool",
    "shell_construct",
    "assignment",
    "options",
    "program",
    "other",
];

fn top(counts: BTreeMap<String, usize>) -> Vec<Json> {
    let mut list: Vec<_> = counts.into_iter().collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list.into_iter()
        .take(TOP)
        .map(|(name, times)| json!({"name": name, "times": times}))
        .collect()
}

/// The report over the entries and their links to outcomes.
#[must_use]
pub fn report(entries: &[Entry], links: &BTreeMap<String, Link>) -> Json {
    let passes = |outcome: &str| matches!(outcome, "allow" | "allow_with_checks");
    // `decide` is asked by an agent; only the hook stops anybody.
    // A call two installed hooks judged has one id and is one call; the strictest answer stands for
    // it, because that is the one the person met.
    let mut by_call = BTreeMap::<&str, &Entry>::new();
    let mut calls = Vec::<&Entry>::new();
    for entry in entries.iter().filter(|e| e.source == "hook") {
        match &entry.cid {
            None => calls.push(entry),
            Some(cid) => {
                let kept = by_call.entry(cid).or_insert(entry);
                if passes(&kept.decision) && !passes(&entry.decision) {
                    *kept = entry;
                }
            }
        }
    }
    let judged_twice = entries
        .iter()
        .filter(|e| e.source == "hook" && e.cid.is_some())
        .count()
        - by_call.len();
    calls.extend(by_call.into_values());
    let mut by_kind = BTreeMap::<&str, usize>::new();
    // What happened after each kind of stop: the call ran, nothing was seen, or no link exists.
    // That is the nearest the record gets to the person's answer, and not the answer.
    let mut after = BTreeMap::<&str, [usize; 3]>::new();
    let (mut tools, mut shapes, mut reasons) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
    let mut seen = BTreeSet::new();
    let (mut repeats, mut ran, mut nothing_seen, mut unlinked) = (0, 0, 0, 0);
    let mut stopped = 0;
    for entry in &calls {
        if passes(&entry.decision) {
            continue;
        }
        stopped += 1;
        // What stopped it apart from the lists not covering it.
        let named = entry
            .per_action
            .iter()
            .filter(|(action, outcome)| action != "unlisted" && !passes(outcome));
        let kind = if named
            .clone()
            .any(|(_, outcome)| outcome != "blocked_pending")
        {
            "required_approval"
        } else if named.count() > 0 {
            "check_the_agent_can_meet"
        } else {
            "only_not_in_the_lists"
        };
        *by_kind.entry(kind).or_default() += 1;
        let slot = match links.get(&entry.id()) {
            Some(Link::Matched(_)) => 0,
            Some(Link::NoOutcome) => 1,
            _ => 2,
        };
        after.entry(kind).or_default()[slot] += 1;
        if kind != "only_not_in_the_lists" {
            continue;
        }
        if !seen.insert((&entry.session, &entry.tool, &entry.commands)) {
            repeats += 1;
        }
        *tools.entry(entry.tool.clone()).or_default() += 1;
        for shape in entry.commands.iter().collect::<BTreeSet<_>>() {
            *shapes.entry(shape.clone()).or_default() += 1;
        }
        if entry.unlisted.is_empty() {
            *reasons
                .entry("not recorded (older entry)".to_owned())
                .or_default() += 1;
        }
        for reason in entry.unlisted.iter().collect::<BTreeSet<_>>() {
            *reasons.entry(reason.clone()).or_default() += 1;
        }
        match links.get(&entry.id()) {
            Some(Link::Matched(_)) => ran += 1,
            Some(Link::NoOutcome) => nothing_seen += 1,
            _ => unlinked += 1,
        }
    }
    let of = |kind: &str| by_kind.get(kind).copied().unwrap_or(0);
    let afterwards = |kind: &str| {
        let [ran, nothing_seen, cannot_be_linked] = after.get(kind).copied().unwrap_or_default();
        json!({"ran_afterwards": ran, "nothing_seen_afterwards": nothing_seen,
               "cannot_be_linked": cannot_be_linked})
    };
    json!({
        "calls": calls.len(),
        "judged_again_by_a_second_hook": judged_twice,
        "sessions": calls.iter().map(|e| &e.session).collect::<BTreeSet<_>>().len(),
        "passed_in_silence": calls.len() - stopped,
        "stopped": stopped,
        "required_approval": of("required_approval"),
        "check_the_agent_can_meet": of("check_the_agent_can_meet"),
        "afterwards": {
            "required_approval": afterwards("required_approval"),
            "check_the_agent_can_meet": afterwards("check_the_agent_can_meet"),
            "only_not_in_the_lists": afterwards("only_not_in_the_lists"),
        },
        "only_not_in_the_lists": {
            "total": of("only_not_in_the_lists"),
            "same_tool_and_shape_again_in_the_session": repeats,
            "ran_afterwards": ran,
            "nothing_seen_afterwards": nothing_seen,
            "cannot_be_linked": unlinked,
            "by_reason": top(reasons),
            "by_tool": top(tools),
            "by_shape": top(shapes),
        },
        "meaning": "a question asked only because the lists do not cover a call is a candidate for a narrower rule, not proof of a needless one: what the person answered is not known, and a repeated question is counted, never taken as permission. Nothing here changes a decision",
    })
}

/// The report over the record in `state`.
#[must_use]
pub fn of_state(state: &Path) -> Json {
    let entries = crate::decisions::read(state, READ);
    let links = crate::feedback::link(&entries, &crate::feedback::read(state));
    report(&entries, &links)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(at: u64, decision: &str, per_action: &[(&str, &str)], cid: Option<&str>) -> Entry {
        serde_json::from_value(json!({
            "at": at, "source": "hook", "session": "s", "tool": "Bash", "commands": ["awk"],
            "actions": [], "decision": decision, "per_action": per_action, "owed": [],
            "unlisted": ["program"], "cid": cid,
        }))
        .unwrap()
    }

    #[test]
    fn a_call_two_hooks_judged_is_counted_once_by_its_strictest_answer() {
        let entries = vec![
            entry(1, "allow", &[("read_files", "allow")], Some("x1")),
            entry(1, "ask_human", &[("unlisted", "ask_human")], Some("x1")),
        ];
        let r = report(&entries, &crate::feedback::link(&entries, &[]));
        assert_eq!((&r["calls"], &r["stopped"]), (&json!(1), &json!(1)));
        assert_eq!(r["judged_again_by_a_second_hook"], 1);
    }

    #[test]
    fn mandatory_approvals_checks_and_unlisted_questions_are_never_mixed() {
        let entries = vec![
            entry(1, "allow", &[("read_files", "allow")], None),
            entry(
                2,
                "ask_human",
                &[("unlisted", "ask_human"), ("read_files", "allow")],
                Some("x1"),
            ),
            entry(3, "ask_human", &[("unlisted", "ask_human")], None),
            // Unlisted and critical at once: the approval was required anyway.
            entry(
                4,
                "ask_human",
                &[("unlisted", "ask_human"), ("delete_data", "ask_human")],
                None,
            ),
            entry(5, "blocked_pending", &[("push", "blocked_pending")], None),
            entry(
                6,
                "ask_owner",
                &[("deploy", "ask_owner"), ("push", "blocked_pending")],
                None,
            ),
            entry(7, "deny", &[("modify_constitution", "deny")], None),
        ];
        let outcome = crate::feedback::Outcome {
            at: 2,
            cid: "x1".into(),
            tool: "Bash".into(),
            ran: "succeeded".into(),
        };
        let r = report(&entries, &crate::feedback::link(&entries, &[outcome]));
        assert_eq!(
            (&r["calls"], &r["passed_in_silence"], &r["stopped"]),
            (&json!(7), &json!(1), &json!(6))
        );
        assert_eq!(r["required_approval"], 3);
        assert_eq!(r["check_the_agent_can_meet"], 1);
        let unlisted = &r["only_not_in_the_lists"];
        assert_eq!(unlisted["total"], 2);
        assert_eq!(unlisted["same_tool_and_shape_again_in_the_session"], 1);
        assert_eq!(
            (&unlisted["ran_afterwards"], &unlisted["cannot_be_linked"]),
            (&json!(1), &json!(1))
        );
        assert_eq!(
            unlisted["by_reason"],
            json!([{"name": "program", "times": 2}])
        );
    }

    #[test]
    fn what_happened_after_a_stop_is_counted_for_every_kind_of_stop() {
        let entries = vec![
            entry(1, "ask_human", &[("delete_data", "ask_human")], Some("a")),
            entry(2, "ask_human", &[("delete_data", "ask_human")], Some("b")),
            entry(3, "blocked_pending", &[("push", "blocked_pending")], None),
            entry(4, "ask_human", &[("unlisted", "ask_human")], Some("c")),
        ];
        let outcomes: Vec<_> = ["a", "c"]
            .iter()
            .map(|cid| crate::feedback::Outcome {
                at: 9,
                cid: (*cid).into(),
                tool: "Bash".into(),
                ran: "succeeded".into(),
            })
            .collect();
        let r = report(&entries, &crate::feedback::link(&entries, &outcomes));
        let after = &r["afterwards"];
        // `b` has an id and no outcome; the call without an id cannot be linked at all.
        assert_eq!(after["required_approval"]["ran_afterwards"], 1);
        assert_eq!(after["required_approval"]["nothing_seen_afterwards"], 1);
        assert_eq!(after["check_the_agent_can_meet"]["cannot_be_linked"], 1);
        assert_eq!(after["only_not_in_the_lists"]["ran_afterwards"], 1);
    }
}
