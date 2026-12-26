//! Checks of the closed matrices a constitution declares (`MATRIX.md`).
//!
//! The schema is data: `domain/2`, `typed/3`, `key1/2`, `key2/3`, `total/3`, `order/2`, `refers/4`,
//! `refers2/6`, `monotone/3`, `grid3/4`, `acyclic/3` and `partition/3` and `forbidden/1` facts. Nothing here knows what a risk or an outcome is; it reads
//! the declarations from the solved model and checks the tables against them.
//!
//! Two levels, because a hook starts a process per tool call and has to stay fast:
//!
//! - [`validate`] is static and runs on every load. It looks at the facts and at the constants in
//!   rule heads, never at a task.
//! - [`check_cells`] solves the decision rules for each known action and each subset of the
//!   evidence it owes, one cell at a time (the product is never stored), and checks the invariants
//!   on the real answers. It runs when a server starts and under `--check`.
//!
//! A constitution that declares nothing is not checked: it is not governed by a matrix.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use veritas_infer::{Model, TaskFact, Term};

use crate::decide::text_of;

/// Most values an `order` domain may have: the transitivity check is cubic.
const MAX_ORDER_DOMAIN: usize = 64;
/// Most evidence subsets enumerated for one action.
const MAX_CHECKS_PER_ACTION: usize = 10;
/// An action name no constitution lists, used to probe the fail-closed path.
const PROBE_ACTION: &str = "zz_unknown_probe";

/// One broken constraint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// The kind of constraint that failed (`typed`, `key`, `total`, `order`, ...).
    pub check: &'static str,
    /// What is wrong, naming the predicate and the values.
    pub detail: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.check, self.detail)
    }
}

fn violation(check: &'static str, detail: impl Into<String>) -> Violation {
    Violation {
        check,
        detail: detail.into(),
    }
}

type Rows = Vec<Vec<String>>;

fn rows(model: &Model, pred: &str, arity: usize) -> Rows {
    let vars: Vec<String> = (0..arity).map(|i| format!("V{i}")).collect();
    let query = if arity == 0 {
        pred.to_owned()
    } else {
        format!("{pred}({})", vars.join(", "))
    };
    let mut out: Rows = model
        .query(&query)
        .unwrap_or_default()
        .into_iter()
        .map(|binding| {
            vars.iter()
                .map(|var| binding.get(var).map(text_of).unwrap_or_default())
                .collect()
        })
        .collect();
    out.sort();
    out
}

/// The arity a predicate has in the program, from its rules (heads and bodies).
fn arity_of(model: &Model, pred: &str) -> Option<usize> {
    model
        .rules()
        .iter()
        .flat_map(|rule| std::iter::once(&rule.head).chain(rule.body.iter().map(|l| &l.atom)))
        .find(|atom| atom.pred == pred)
        .map(|atom| atom.args.len())
}

struct Schema {
    domains: BTreeMap<String, BTreeSet<String>>,
}

impl Schema {
    fn read(model: &Model) -> Self {
        let mut domains: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for row in rows(model, "domain", 2) {
            domains
                .entry(row[0].clone())
                .or_default()
                .insert(row[1].clone());
        }
        Self { domains }
    }
}

fn column(rows: &Rows, index: usize) -> BTreeSet<String> {
    rows.iter()
        .filter_map(|row| row.get(index).cloned())
        .collect()
}

/// A declared column, 1-based, as an index; `None` when it is not a number in range.
fn index(text: &str, arity: usize) -> Option<usize> {
    text.parse::<usize>()
        .ok()
        .filter(|n| (1..=arity).contains(n))
        .map(|n| n - 1)
}

/// Check the declared constraints against the solved model. An empty list means they all hold.
#[must_use]
pub fn validate(model: &Model) -> Vec<Violation> {
    let schema = Schema::read(model);
    let mut found = Vec::new();
    typed(model, &schema, &mut found);
    keys(model, &mut found);
    totals(model, &schema, &mut found);
    orders(model, &schema, &mut found);
    refers(model, &mut found);
    monotone(model, &mut found);
    grids(model, &schema, &mut found);
    acyclics(model, &mut found);
    partitions(model, &schema, &mut found);
    forbidden(model, &mut found);
    initial_states(model, &schema, &mut found);
    found
}

/// The axes the ledger moves an entity along. Each needs one declared place to start.
const EPISTEMIC_AXES: [&str; 3] = ["verification", "standing", "freshness"];

/// Where an entity starts on each epistemic axis: exactly one value per axis, from that axis's
/// domain. Without it `Ledger::state` has no answer for an entity nobody has stepped, and with two
/// it takes whichever sorts last. Checked only when the constitution has an epistemic part at all.
fn initial_states(model: &Model, schema: &Schema, found: &mut Vec<Violation>) {
    let declares_transitions = ["verification_step", "standing_step", "freshness_step"]
        .iter()
        .any(|pred| model.knows(pred));
    let starts = rows(model, "initial_state", 2);
    if !declares_transitions && starts.is_empty() {
        return;
    }
    for axis in EPISTEMIC_AXES {
        let values: Vec<&String> = starts
            .iter()
            .filter(|row| row[0] == axis)
            .map(|row| &row[1])
            .collect();
        match values.as_slice() {
            [] => found.push(violation(
                "initial",
                format!("`{axis}` has no `initial_state({axis}, ...)`"),
            )),
            [only] => {
                if schema
                    .domains
                    .get(axis)
                    .is_some_and(|domain| !domain.contains(*only))
                {
                    found.push(violation(
                        "initial",
                        format!("`initial_state({axis}, {only})` is not in `domain({axis}, ...)`"),
                    ));
                }
            }
            many => found.push(violation(
                "initial",
                format!(
                    "`{axis}` has {} starting states ({}); it needs exactly one",
                    many.len(),
                    many.iter()
                        .map(|v| v.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            )),
        }
    }
}

fn typed(model: &Model, schema: &Schema, found: &mut Vec<Violation>) {
    for row in rows(model, "typed", 3) {
        let (pred, col, domain) = (&row[0], &row[1], &row[2]);
        let Some(arity) = arity_of(model, pred) else {
            found.push(violation(
                "typed",
                format!("{pred} is not a predicate of this constitution"),
            ));
            continue;
        };
        let Some(at) = index(col, arity) else {
            found.push(violation("typed", format!("{pred} has no column {col}")));
            continue;
        };
        let Some(values) = schema.domains.get(domain) else {
            found.push(violation(
                "typed",
                format!("domain {domain} is not declared (for {pred} column {col})"),
            ));
            continue;
        };
        for tuple in rows(model, pred, arity) {
            if !values.contains(&tuple[at]) {
                found.push(violation(
                    "typed",
                    format!(
                        "{pred} column {col} holds {}, which is not in domain {domain}",
                        tuple[at]
                    ),
                ));
            }
        }
        // Rules that cannot fire in the base model still name constants in their heads.
        for rule in model.rules().iter().filter(|rule| rule.head.pred == *pred) {
            if let Some(Term::Const(value)) = rule.head.args.get(at) {
                let value = text_of(value);
                if !values.contains(&value) {
                    found.push(violation(
                        "typed",
                        format!("a rule for {pred} gives {value} in column {col}, not in domain {domain}"),
                    ));
                }
            }
        }
    }
}

fn keys(model: &Model, found: &mut Vec<Violation>) {
    let one = rows(model, "key1", 2)
        .into_iter()
        .map(|r| (r[0].clone(), vec![r[1].clone()]));
    let two = rows(model, "key2", 3)
        .into_iter()
        .map(|r| (r[0].clone(), vec![r[1].clone(), r[2].clone()]));
    for (pred, key_cols) in one.chain(two) {
        let Some(arity) = arity_of(model, &pred) else {
            found.push(violation(
                "key",
                format!("{pred} is not a predicate of this constitution"),
            ));
            continue;
        };
        let at: Option<Vec<usize>> = key_cols.iter().map(|c| index(c, arity)).collect();
        let Some(at) = at else {
            found.push(violation(
                "key",
                format!("{pred} has no column {key_cols:?}"),
            ));
            continue;
        };
        let mut seen: BTreeMap<Vec<String>, Vec<String>> = BTreeMap::new();
        for tuple in rows(model, &pred, arity) {
            let key: Vec<String> = at.iter().map(|&i| tuple[i].clone()).collect();
            if let Some(first) = seen.get(&key) {
                found.push(violation(
                    "key",
                    format!(
                        "{pred} has two rows for {}: ({}) and ({})",
                        key.join(", "),
                        first.join(", "),
                        tuple.join(", ")
                    ),
                ));
            } else {
                seen.insert(key, tuple);
            }
        }
    }
}

fn totals(model: &Model, schema: &Schema, found: &mut Vec<Violation>) {
    for row in rows(model, "total", 3) {
        let (pred, col, domain) = (&row[0], &row[1], &row[2]);
        let (Some(arity), Some(values)) = (arity_of(model, pred), schema.domains.get(domain))
        else {
            found.push(violation(
                "total",
                format!("{pred} or domain {domain} does not exist"),
            ));
            continue;
        };
        let Some(at) = index(col, arity) else {
            found.push(violation("total", format!("{pred} has no column {col}")));
            continue;
        };
        let present = column(&rows(model, pred, arity), at);
        for value in values.difference(&present) {
            found.push(violation(
                "total",
                format!("{value} of domain {domain} has no row in {pred} column {col}"),
            ));
        }
    }
}

fn orders(model: &Model, schema: &Schema, found: &mut Vec<Violation>) {
    for row in rows(model, "order", 2) {
        let (pred, domain) = (&row[0], &row[1]);
        if arity_of(model, pred) != Some(2) {
            found.push(violation(
                "order",
                format!("{pred} is not a predicate of two columns"),
            ));
            continue;
        }
        let Some(values) = schema.domains.get(domain) else {
            found.push(violation(
                "order",
                format!("domain {domain} is not declared (for {pred})"),
            ));
            continue;
        };
        if values.len() > MAX_ORDER_DOMAIN {
            found.push(violation(
                "order",
                format!("domain {domain} has more than {MAX_ORDER_DOMAIN} values"),
            ));
            continue;
        }
        let pairs: BTreeSet<(String, String)> = rows(model, pred, 2)
            .into_iter()
            .map(|r| (r[0].clone(), r[1].clone()))
            .collect();
        for (a, b) in &pairs {
            if a == b {
                found.push(violation(
                    "order",
                    format!("{pred}({a}, {a}) outranks itself"),
                ));
            }
            if pairs.contains(&(b.clone(), a.clone())) && a < b {
                found.push(violation(
                    "order",
                    format!("{pred} ranks {a} and {b} each above the other"),
                ));
            }
        }
        for (a, b) in &pairs {
            for c in values {
                if pairs.contains(&(b.clone(), c.clone()))
                    && !pairs.contains(&(a.clone(), c.clone()))
                {
                    found.push(violation(
                        "order",
                        format!("{pred} is not transitive: {a} > {b} > {c}, but not {a} > {c}"),
                    ));
                }
            }
        }
        let list: Vec<&String> = values.iter().collect();
        for (i, a) in list.iter().enumerate() {
            for b in &list[i + 1..] {
                let (ab, ba) = (
                    pairs.contains(&((*a).clone(), (*b).clone())),
                    pairs.contains(&((*b).clone(), (*a).clone())),
                );
                if !ab && !ba {
                    found.push(violation("order", format!("{pred} does not rank {a} against {b}: two outcomes could both be the strictest")));
                }
            }
        }
    }
}

fn refers(model: &Model, found: &mut Vec<Violation>) {
    let one = rows(model, "refers", 4).into_iter().map(|r| {
        (
            r[0].clone(),
            vec![r[1].clone()],
            r[2].clone(),
            vec![r[3].clone()],
        )
    });
    let two = rows(model, "refers2", 6).into_iter().map(|r| {
        (
            r[0].clone(),
            vec![r[1].clone(), r[2].clone()],
            r[3].clone(),
            vec![r[4].clone(), r[5].clone()],
        )
    });
    for (from, from_cols, to, to_cols) in one.chain(two) {
        let (Some(from_arity), Some(to_arity)) = (arity_of(model, &from), arity_of(model, &to))
        else {
            found.push(violation(
                "refers",
                format!("{from} or {to} is not a predicate of this constitution"),
            ));
            continue;
        };
        let from_at: Option<Vec<usize>> = from_cols.iter().map(|c| index(c, from_arity)).collect();
        let to_at: Option<Vec<usize>> = to_cols.iter().map(|c| index(c, to_arity)).collect();
        let (Some(from_at), Some(to_at)) = (from_at, to_at) else {
            found.push(violation(
                "refers",
                format!("{from} or {to} has no such column"),
            ));
            continue;
        };
        let targets: BTreeSet<Vec<String>> = rows(model, &to, to_arity)
            .into_iter()
            .map(|t| to_at.iter().map(|&i| t[i].clone()).collect())
            .collect();
        for tuple in rows(model, &from, from_arity) {
            let value: Vec<String> = from_at.iter().map(|&i| tuple[i].clone()).collect();
            if !targets.contains(&value) {
                found.push(violation(
                    "refers",
                    format!(
                        "{from}({}) refers to {} which {to} does not have",
                        tuple.join(", "),
                        value.join(", ")
                    ),
                ));
            }
        }
    }
}

/// Most combinations a `grid3` may enumerate.
const MAX_GRID: usize = 10_000;

/// `grid3(Pred, D1, D2, D3)`: `Pred` has four columns; columns 1 to 3 range over the domains,
/// and every combination has exactly one row. Closes a decision table whose key has three parts.
fn grids(model: &Model, schema: &Schema, found: &mut Vec<Violation>) {
    for row in rows(model, "grid3", 4) {
        let (pred, doms) = (&row[0], [&row[1], &row[2], &row[3]]);
        let values: Option<Vec<&BTreeSet<String>>> =
            doms.iter().map(|d| schema.domains.get(*d)).collect();
        let (Some(values), Some(4)) = (values, arity_of(model, pred)) else {
            found.push(violation(
                "grid",
                format!("{pred} is not a predicate of four columns over declared domains"),
            ));
            continue;
        };
        if values.iter().map(|v| v.len()).product::<usize>() > MAX_GRID {
            found.push(violation(
                "grid",
                format!("{pred}: more than {MAX_GRID} cells"),
            ));
            continue;
        }
        let mut count: BTreeMap<Vec<String>, usize> = BTreeMap::new();
        for r in rows(model, pred, 4) {
            *count.entry(r[..3].to_vec()).or_default() += 1;
        }
        for a in values[0] {
            for b in values[1] {
                for c in values[2] {
                    let n = count.get(&vec![a.clone(), b.clone(), c.clone()]).copied();
                    if n != Some(1) {
                        found.push(violation(
                            "grid",
                            format!("{pred}({a}, {b}, {c}) has {} rows, not 1", n.unwrap_or(0)),
                        ));
                    }
                }
            }
        }
    }
}

/// `acyclic(Pred, From, To)`: the graph with an edge from column `From` to column `To` has no
/// cycle. Catches a transition table that lets knowledge go round and round.
fn acyclics(model: &Model, found: &mut Vec<Violation>) {
    for row in rows(model, "acyclic", 3) {
        let pred = &row[0];
        let Some(arity) = arity_of(model, pred) else {
            found.push(violation(
                "acyclic",
                format!("{pred} is not a predicate of this constitution"),
            ));
            continue;
        };
        let (Some(a), Some(b)) = (index(&row[1], arity), index(&row[2], arity)) else {
            found.push(violation("acyclic", format!("{pred} has no such column")));
            continue;
        };
        let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for r in rows(model, pred, arity) {
            edges.entry(r[a].clone()).or_default().insert(r[b].clone());
        }
        // Kahn: repeatedly remove nodes with no incoming edge; what is left lies on or after a cycle.
        let mut nodes: BTreeSet<String> = edges.keys().cloned().collect();
        nodes.extend(edges.values().flatten().cloned());
        loop {
            let targets: BTreeSet<&String> = edges
                .iter()
                .filter(|(from, _)| nodes.contains(*from))
                .flat_map(|(_, to)| to.iter())
                .collect();
            let free: Vec<String> = nodes
                .iter()
                .filter(|n| !targets.contains(n))
                .cloned()
                .collect();
            if free.is_empty() {
                break;
            }
            for n in free {
                nodes.remove(&n);
            }
        }
        if !nodes.is_empty() {
            found.push(violation(
                "acyclic",
                format!(
                    "{pred} has a cycle among {}",
                    nodes.into_iter().collect::<Vec<_>>().join(", ")
                ),
            ));
        }
    }
}

/// `partition(P, Q, Domain)`: unary `P` and `Q` are disjoint and together hold every value of the
/// domain. Catches a value that is both trusted and untrusted, or neither.
fn partitions(model: &Model, schema: &Schema, found: &mut Vec<Violation>) {
    for row in rows(model, "partition", 3) {
        let (p, q, domain) = (&row[0], &row[1], &row[2]);
        let Some(values) = schema.domains.get(domain) else {
            found.push(violation(
                "partition",
                format!("domain {domain} is not declared"),
            ));
            continue;
        };
        if arity_of(model, p) != Some(1) || arity_of(model, q) != Some(1) {
            found.push(violation(
                "partition",
                format!("{p} and {q} must be unary predicates"),
            ));
            continue;
        }
        let (a, b) = (column(&rows(model, p, 1), 0), column(&rows(model, q, 1), 0));
        for v in values {
            match (a.contains(v), b.contains(v)) {
                (true, true) => found.push(violation(
                    "partition",
                    format!("{v} is in both {p} and {q}"),
                )),
                (false, false) => found.push(violation(
                    "partition",
                    format!("{v} is in neither {p} nor {q}"),
                )),
                _ => {}
            }
        }
        for v in a.union(&b) {
            if !values.contains(v) {
                found.push(violation(
                    "partition",
                    format!("{v} is not in domain {domain}"),
                ));
            }
        }
    }
}

/// `forbidden(Pred)`: `Pred` has no row. A rule derives the bad case; this says it must not occur.
fn forbidden(model: &Model, found: &mut Vec<Violation>) {
    for row in rows(model, "forbidden", 1) {
        let pred = &row[0];
        let Some(arity) = arity_of(model, pred) else {
            found.push(violation(
                "forbidden",
                format!("{pred} is not a predicate of this constitution"),
            ));
            continue;
        };
        for r in rows(model, pred, arity) {
            found.push(violation(
                "forbidden",
                format!("{pred}({}) must not hold", r.join(", ")),
            ));
        }
    }
}

/// How strict each value of an order is: the number of values it outranks.
fn strictness(model: &Model, pred: &str) -> BTreeMap<String, usize> {
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    for row in rows(model, pred, 2) {
        *out.entry(row[0].clone()).or_default() += 1;
        out.entry(row[1].clone()).or_default();
    }
    out
}

fn monotone(model: &Model, found: &mut Vec<Violation>) {
    for row in rows(model, "monotone", 3) {
        let (risk_order, table, outcome_order) = (&row[0], &row[1], &row[2]);
        if [risk_order, table, outcome_order]
            .iter()
            .any(|pred| arity_of(model, pred) != Some(2))
        {
            found.push(violation(
                "monotone",
                format!("{risk_order}, {table} and {outcome_order} must all be predicates of two columns"),
            ));
            continue;
        }
        let outcomes: BTreeSet<(String, String)> = rows(model, outcome_order, 2)
            .into_iter()
            .map(|r| (r[0].clone(), r[1].clone()))
            .collect();
        let result: BTreeMap<String, String> = rows(model, table, 2)
            .into_iter()
            .map(|r| (r[0].clone(), r[1].clone()))
            .collect();
        for pair in rows(model, risk_order, 2) {
            let (higher, lower) = (&pair[0], &pair[1]);
            let (Some(h), Some(l)) = (result.get(higher), result.get(lower)) else {
                continue; // a missing row is `total`'s to report
            };
            if h != l && !outcomes.contains(&(h.clone(), l.clone())) {
                found.push(violation(
                    "monotone",
                    format!("{higher} outranks {lower} in {risk_order}, but {table} gives it {h}, milder than {l}"),
                ));
            }
        }
    }
}

// ---- the cells -----------------------------------------------------------------------------

/// What [`check_cells`] looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellReport {
    /// Cells solved: one per known action and subset of the evidence it owes, plus the probe.
    pub cells: usize,
}

/// A decision rule needs these inputs to be enumerated; without them there is nothing to check.
fn can_enumerate(model: &Model) -> bool {
    [
        "decision",
        "planned_action",
        "action_risk",
        "outcome_outranks",
    ]
    .iter()
    .all(|pred| arity_of(model, pred).is_some())
}

fn outcome_of(model: &Model, action: &str) -> Vec<String> {
    let query = format!("decision({action}, O)");
    let mut out: Vec<String> = model
        .query(&query)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|b| b.get("O").map(text_of))
        .collect();
    out.sort();
    out
}

fn subsets(items: &[String]) -> Vec<Vec<String>> {
    (0..1usize << items.len())
        .map(|mask| {
            items
                .iter()
                .enumerate()
                .filter(|(i, _)| (mask >> i) & 1 == 1)
                .map(|(_, item)| item.clone())
                .collect()
        })
        .collect()
}

/// Solve each cell that can differ and check the invariants on the answers.
///
/// A cell is one known action with one subset of the checks it owes claimed as evidence. The
/// product of the dimensions is never held: each cell is solved and dropped.
///
/// # Errors
/// The violations found. An empty `Ok` carries how many cells were checked.
pub fn check_cells(model: &Model) -> Result<CellReport, Vec<Violation>> {
    if !can_enumerate(model) {
        return Ok(CellReport { cells: 0 });
    }
    let strict = strictness(model, "outcome_outranks");
    let rank = |outcome: &str| strict.get(outcome).copied().unwrap_or(0);
    let needs_a_person = |outcome: &str| matches!(outcome, "ask_human" | "ask_owner" | "deny");
    let risk_of: BTreeMap<String, String> = rows(model, "action_risk", 2)
        .into_iter()
        .map(|r| (r[0].clone(), r[1].clone()))
        .collect();
    let baseline: BTreeMap<String, String> = rows(model, "risk_outcome", 2)
        .into_iter()
        .map(|r| (r[0].clone(), r[1].clone()))
        .collect();
    let inputs = column(&rows(model, "input", 2), 0);
    let owed = rows(model, "required_check", 2);
    let mut found = Vec::new();
    let mut cells = 0;
    let solve = |action: &str, evidence: &[String]| -> Result<Model, Violation> {
        let mut facts = vec![TaskFact::parse(
            &format!("planned_action({action})"),
            "matrix-check",
        )];
        // Every origin at once: the strongest evidence there can be, and the claim a stranger makes.
        for check in evidence {
            for (pred, atom) in [
                ("has_evidence", format!("has_evidence({check})")),
                ("observed_evidence", format!("observed_evidence({check})")),
                ("measured", format!("measured({check}, true)")),
            ] {
                if inputs.contains(pred) {
                    facts.push(TaskFact::parse(&atom, "matrix-check"));
                }
            }
        }
        let facts: Result<Vec<TaskFact>, _> = facts.into_iter().collect();
        facts
            .and_then(|facts| model.with_task_facts(&facts))
            .map_err(|e| violation("cells", format!("{action} could not be solved: {e}")))
    };

    for (action, risk) in &risk_of {
        let checks: Vec<String> = owed
            .iter()
            .filter(|row| &row[0] == action)
            .map(|row| row[1].clone())
            .collect();
        if checks.len() > MAX_CHECKS_PER_ACTION {
            found.push(violation(
                "cells",
                format!("{action} owes more than {MAX_CHECKS_PER_ACTION} checks"),
            ));
            continue;
        }
        // With no evidence at all, every check the action owes is missing. A constitution where
        // one is not owes it in name only. Not counted in `cells`: it is one more solve of the
        // empty subset, which the loop below also does.
        if !checks.is_empty() {
            match solve(action, &[]) {
                Ok(solved) => {
                    let missing = rows(&solved, "missing_check", 2);
                    for check in &checks {
                        if !missing.contains(&vec![action.clone(), check.clone()]) {
                            found.push(violation(
                                "cells",
                                format!(
                                    "{action} owes `{check}` but, with no evidence, it is not missing"
                                ),
                            ));
                        }
                    }
                }
                Err(v) => found.push(v),
            }
        }
        let mut by_subset: Vec<(Vec<String>, String)> = Vec::new();
        for subset in subsets(&checks) {
            cells += 1;
            let solved = match solve(action, &subset) {
                Ok(solved) => solved,
                Err(v) => {
                    found.push(v);
                    continue;
                }
            };
            let outcomes = outcome_of(&solved, action);
            let [outcome] = outcomes.as_slice() else {
                found.push(violation(
                    "cells",
                    format!(
                        "{action} with evidence {subset:?} has {} outcomes: {outcomes:?}",
                        outcomes.len()
                    ),
                ));
                continue;
            };
            let overall = rows(&solved, "overall", 1);
            if overall != vec![vec![outcome.clone()]] {
                found.push(violation("cells", format!("{action} with evidence {subset:?}: overall {overall:?} is not its decision {outcome}")));
            }
            if baseline
                .get(risk)
                .is_some_and(|base| rank(outcome) < rank(base))
            {
                found.push(violation(
                    "monotone",
                    format!("{action} ({risk}) gets {outcome}, milder than its risk baseline"),
                ));
            }
            by_subset.push((subset, outcome.clone()));
        }
        let empty = by_subset
            .iter()
            .find(|(s, _)| s.is_empty())
            .map(|(_, o)| o.clone());
        for (subset, outcome) in &by_subset {
            // Evidence only reduces: more of it never makes the outcome stricter.
            for (smaller, smaller_outcome) in &by_subset {
                if smaller.iter().all(|c| subset.contains(c))
                    && rank(outcome) > rank(smaller_outcome)
                {
                    found.push(violation("monotone", format!("{action}: evidence {subset:?} gives {outcome}, stricter than {smaller_outcome} with {smaller:?}")));
                }
            }
            // A claim never lifts what needs a person.
            if let Some(base) = &empty
                && needs_a_person(base)
                && outcome != base
            {
                found.push(violation(
                    "cells",
                    format!("{action}: evidence {subset:?} changed {base} into {outcome}"),
                ));
            }
        }
    }

    // An action nobody listed is never an automatic go.
    cells += 1;
    match solve(PROBE_ACTION, &[]) {
        Ok(solved) => {
            let outcomes = outcome_of(&solved, PROBE_ACTION);
            if !outcomes.iter().any(|o| needs_a_person(o)) || outcomes.len() != 1 {
                found.push(violation(
                    "cells",
                    format!("an unknown action gets {outcomes:?}, not a stop"),
                ));
            }
        }
        Err(v) => found.push(v),
    }

    if found.is_empty() {
        Ok(CellReport { cells })
    } else {
        Err(found)
    }
}

#[cfg(test)]
mod tests;
