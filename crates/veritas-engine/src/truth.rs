//! Truth maintenance over the epistemic ledger.
//!
//! A conclusion rests on one or more justifications; a justification is a set of premises. A
//! conclusion is *supported* while at least one of its justifications has every premise valid, and
//! *valid* when it is also not stale, refuted or contradicted in the ledger. A premise with no
//! justification of its own is valid while the ledger has nothing against it.
//!
//! Valid means "nothing has invalidated it", not "true": an entity nobody ever examined is valid
//! here, and an entity absent from the graph is `Unknown`, never `false`. Support is the least
//! fixpoint from the premises up, so a ring of conclusions that justify each other holds nothing
//! up (the usual circular-support error).
//!
//! No IO, and nothing here chooses a state: the effect of lost support and of a conflict are
//! `invalidation_effect/2` and `conflict_effect/2` in the constitution, and each is applied
//! through [`Ledger::apply`], so it is a recorded, allowed step like any other.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use veritas_infer::Model;

use crate::decide::column;
use crate::epistemic::{Ledger, Record, Refusal, Request};

/// Most justifications and conflicts a graph holds.
pub const MAX_EDGES: usize = 10_000;

/// One way a conclusion can be justified.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Justification {
    /// Its name, unique in the graph.
    pub id: JustificationId,
    /// What it supports.
    pub conclusion: EntityId,
    /// What it rests on: evidence, claims, rules, axioms or other conclusions.
    pub premises: Vec<EntityId>,
    /// The rule or procedure that connects them.
    pub rule: String,
    /// Made by the Datalog engine's own `derive`, which is the only caller that sets it. The
    /// `justify` operation an agent calls always makes it false, whatever `rule` says: a rule name
    /// is text the agent writes and cannot be what decides who produced a justification.
    #[serde(default)]
    pub engine: bool,
}

/// Two entities that cannot both stand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    /// Its name, unique in the graph.
    pub id: ConflictId,
    /// One side.
    pub a: EntityId,
    /// The other.
    pub b: EntityId,
}

/// What can be said about an entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    /// Not in the graph: nothing is known, which is not a finding that it is false.
    Unknown,
    /// In the graph and valid.
    Valid,
    /// In the graph and not valid.
    Invalid,
}

/// The dependency graph.
#[derive(Debug, Default, Clone)]
pub struct Graph {
    kinds: BTreeMap<EntityId, String>,
    justifications: Vec<Justification>,
    conflicts: Vec<Conflict>,
    /// The formal content of an entity: one ground atom the logic engine may use as a premise.
    statements: BTreeMap<EntityId, String>,
}

/// Longest entity name that can carry a statement: the engine labels each fact it is given with
/// `knowledge:<entity>`, and a label is at most 64 characters.
pub const MAX_STATEMENT_ENTITY: usize = 48;
/// Longest statement, in bytes.
pub const MAX_STATEMENT: usize = 512;

/// What a state of the ledger means for the graph.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Assessment {
    /// Every entity in the graph that is valid.
    pub valid: BTreeSet<EntityId>,
    /// Derived entities the ledger still calls fine but that no justification supports.
    pub unsupported: BTreeSet<EntityId>,
    /// Conflicts whose two sides are both valid.
    pub open_conflicts: Vec<ConflictId>,
}

/// The effect a change would have, before it is made.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Consequences {
    /// Entities that stop being valid.
    pub lost: BTreeSet<EntityId>,
    /// Derived entities that lost a justification and are still supported by another.
    pub kept: BTreeSet<EntityId>,
    /// Conflicts that become open.
    pub conflicts: Vec<ConflictId>,
}

use crate::names::{
    ConflictId, ConstitutionVersion, EntityId, EvidenceId, JustificationId, is_label as name_ok,
};

impl Graph {
    /// An empty graph.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Say what kind an entity is. An entity can be declared again only with the same kind.
    ///
    /// # Errors
    /// [`Refusal::Unknown`] for a bad name or a different kind than before.
    pub fn declare(&mut self, entity: &str, kind: &str) -> Result<(), Refusal> {
        let (Ok(id), true) = (EntityId::try_from(entity), name_ok(kind)) else {
            return Err(Refusal::Unknown(
                "a name is empty, long or has a control character".into(),
            ));
        };
        match self.kinds.get(entity) {
            Some(old) if old != kind => Err(Refusal::Unknown(format!(
                "{entity} is a {old}, not a {kind}"
            ))),
            _ => {
                self.kinds.insert(id, kind.to_owned());
                Ok(())
            }
        }
    }

    /// Give an entity its formal content, once: a ground atom such as `depends_on(a, b)`. Changing
    /// what is claimed is a new entity, so the history of the old one stays true.
    ///
    /// # Errors
    /// [`Refusal`] for an undeclared entity, a kind that cannot be a premise (a rule, a proof or a
    /// contradiction), a name or text too long, text that is not one ground atom, or a second
    /// statement that differs from the first.
    pub fn set_statement(&mut self, entity: &str, text: &str) -> Result<(), Refusal> {
        let kind = self
            .kinds
            .get(entity)
            .ok_or_else(|| Refusal::Unknown(format!("{entity} is not declared")))?;
        if matches!(kind.as_str(), "rule" | "proof" | "contradiction") {
            return Err(Refusal::Unknown(format!("a {kind} carries no statement")));
        }
        if entity.len() > MAX_STATEMENT_ENTITY || text.len() > MAX_STATEMENT {
            return Err(Refusal::Unknown(format!(
                "a statement needs an entity name of at most {MAX_STATEMENT_ENTITY} characters \
                 and a text of at most {MAX_STATEMENT}"
            )));
        }
        veritas_infer::TaskFact::parse(text, "check")
            .map_err(|e| Refusal::Unknown(format!("not one ground atom: {e}")))?;
        match self.statements.get(entity) {
            Some(old) if old != text => Err(Refusal::Unknown(format!(
                "{entity} already states {old}; a different claim is a different entity"
            ))),
            _ => {
                self.statements.insert(
                    EntityId::try_from(entity).map_err(|e| Refusal::Unknown(e.to_string()))?,
                    text.to_owned(),
                );
                Ok(())
            }
        }
    }

    /// The statement of an entity, when it has one.
    #[must_use]
    pub fn statement_of(&self, entity: &str) -> Option<&str> {
        self.statements.get(entity).map(String::as_str)
    }

    /// Every statement, by entity.
    pub fn statements(&self) -> impl Iterator<Item = (&str, &str)> {
        self.statements
            .iter()
            .map(|(e, t)| (e.as_str(), t.as_str()))
    }

    /// [`Graph::justify`] unless this very justification is already there: recording the same
    /// thing twice is not an error and not a second justification.
    pub fn justify_once(&mut self, j: Justification) -> Result<(), Refusal> {
        if self.justifications.iter().any(|old| old.id == j.id) {
            return Ok(());
        }
        self.justify(j)
    }

    /// Add a justification. The conclusion and every premise must be declared.
    ///
    /// # Errors
    /// [`Refusal`] for an undeclared entity, a repeated id, no premises, a conclusion that is its
    /// own premise, or too many edges.
    pub fn justify(&mut self, j: Justification) -> Result<(), Refusal> {
        if j.rule.trim().is_empty() {
            return Err(Refusal::Missing("an id and a rule".into()));
        }
        if j.premises.is_empty() {
            return Err(Refusal::Missing(format!(
                "{} has no premises: that is an assertion, not a justification",
                j.id
            )));
        }
        if self.justifications.iter().any(|x| x.id == j.id) {
            return Err(Refusal::Unknown(format!(
                "{} is already a justification",
                j.id
            )));
        }
        for e in j.premises.iter().chain([&j.conclusion]) {
            if !self.kinds.contains_key(e) {
                return Err(Refusal::Unknown(format!("{e} was never declared")));
            }
        }
        if j.premises.contains(&j.conclusion) {
            return Err(Refusal::Unknown(format!(
                "{} supports itself",
                j.conclusion
            )));
        }
        if self.justifications.len() + self.conflicts.len() >= MAX_EDGES {
            return Err(Refusal::Unknown(format!("more than {MAX_EDGES} edges")));
        }
        self.justifications.push(j);
        Ok(())
    }

    /// Say that two entities cannot both stand.
    ///
    /// # Errors
    /// [`Refusal`] for an undeclared entity, a repeated id, the same entity twice or too many edges.
    pub fn conflict(&mut self, c: Conflict) -> Result<(), Refusal> {
        if c.a == c.b {
            return Err(Refusal::Unknown(
                "a conflict needs an id and two different entities".into(),
            ));
        }
        if self.conflicts.iter().any(|x| x.id == c.id) {
            return Err(Refusal::Unknown(format!("{} is already a conflict", c.id)));
        }
        for e in [&c.a, &c.b] {
            if !self.kinds.contains_key(e) {
                return Err(Refusal::Unknown(format!("{e} was never declared")));
            }
        }
        if self.justifications.len() + self.conflicts.len() >= MAX_EDGES {
            return Err(Refusal::Unknown(format!("more than {MAX_EDGES} edges")));
        }
        self.conflicts.push(c);
        Ok(())
    }

    /// The kind an entity was declared with.
    #[must_use]
    pub fn kind_of(&self, entity: &str) -> Option<&str> {
        self.kinds.get(entity).map(String::as_str)
    }

    /// Every declared entity with its kind, by name.
    pub fn entities(&self) -> impl Iterator<Item = (&str, &str)> {
        self.kinds.iter().map(|(e, k)| (e.as_str(), k.as_str()))
    }

    /// Every justification, in the order added.
    #[must_use]
    pub fn justifications(&self) -> &[Justification] {
        &self.justifications
    }

    /// Every conflict, in the order added.
    #[must_use]
    pub fn conflicts(&self) -> &[Conflict] {
        &self.conflicts
    }

    /// What the graph says about one entity under a ledger.
    #[must_use]
    pub fn support(&self, model: &Model, ledger: &Ledger, entity: &str) -> Support {
        if !self.kinds.contains_key(entity) {
            return Support::Unknown;
        }
        if self.assess(model, ledger).valid.contains(entity) {
            Support::Valid
        } else {
            Support::Invalid
        }
    }

    /// Whether the ledger has nothing against an entity on its own.
    fn clean(model: &Model, ledger: &Ledger, entity: &str) -> bool {
        let at = |axis| ledger.state(model, entity, axis);
        at("standing").as_deref() == Some("open") && at("freshness").as_deref() == Some("current")
    }

    /// Compute validity from the ledger: least fixpoint from the premises up.
    #[must_use]
    pub fn assess(&self, model: &Model, ledger: &Ledger) -> Assessment {
        let derived: BTreeSet<&str> = self
            .justifications
            .iter()
            .map(|j| j.conclusion.as_str())
            .collect();
        let clean: BTreeMap<&str, bool> = self
            .kinds
            .keys()
            .map(|e| (e.as_str(), Self::clean(model, ledger, e.as_str())))
            .collect();
        let mut valid: BTreeSet<&str> = clean
            .iter()
            .filter(|(e, ok)| **ok && !derived.contains(**e))
            .map(|(e, _)| *e)
            .collect();
        // Worklist: a justification fires when its last premise becomes valid. Linear in the
        // size of the graph, whatever order the justifications were added in.
        let mut missing: Vec<usize> = Vec::with_capacity(self.justifications.len());
        let mut used_by: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (index, j) in self.justifications.iter().enumerate() {
            let premises: BTreeSet<&str> = j.premises.iter().map(EntityId::as_str).collect();
            missing.push(premises.len());
            for p in premises {
                used_by.entry(p).or_default().push(index);
            }
        }
        let mut queue: Vec<&str> = valid.iter().copied().collect();
        while let Some(premise) = queue.pop() {
            for &index in used_by.get(premise).map_or(&[][..], Vec::as_slice) {
                missing[index] -= 1;
                let conclusion = self.justifications[index].conclusion.as_str();
                if missing[index] == 0 && clean[conclusion] && valid.insert(conclusion) {
                    queue.push(conclusion);
                }
            }
        }
        let unsupported = derived
            .iter()
            .filter(|c| clean[**c] && !valid.contains(**c))
            .filter_map(|c| EntityId::try_from(*c).ok())
            .collect();
        let open_conflicts = self
            .conflicts
            .iter()
            .filter(|c| valid.contains(c.a.as_str()) && valid.contains(c.b.as_str()))
            .map(|c| c.id.clone())
            .collect();
        Assessment {
            valid: valid
                .into_iter()
                .filter_map(|e| EntityId::try_from(e).ok())
                .collect(),
            unsupported,
            open_conflicts,
        }
    }

    /// What a step would do, without doing it.
    ///
    /// # Errors
    /// The refusal the ledger would give for the step itself.
    pub fn what_if(
        &self,
        model: &Model,
        ledger: &Ledger,
        request: Request,
    ) -> Result<Consequences, Refusal> {
        let before = self.assess(model, ledger);
        let mut trial = ledger.clone();
        let what_if = ConstitutionVersion::try_from("what-if")?;
        trial.apply(model, &what_if, request.clone())?;
        let after = self.assess(model, &trial);
        let lost: BTreeSet<EntityId> = before.valid.difference(&after.valid).cloned().collect();
        // A derived entity that had a justification using something now lost, and is still valid.
        let kept = self
            .justifications
            .iter()
            .filter(|j| {
                j.premises.iter().any(|p| lost.contains(p)) && after.valid.contains(&j.conclusion)
            })
            .map(|j| j.conclusion.clone())
            .collect();
        let conflicts = after
            .open_conflicts
            .into_iter()
            .filter(|c| !before.open_conflicts.contains(c))
            .collect();
        Ok(Consequences {
            lost,
            kept,
            conflicts,
        })
    }

    /// Record, through the ledger, what the current state implies: a derived entity with no
    /// support goes stale, and both sides of a conflict between valid entities are contradicted.
    /// Repeats until nothing more follows. Returns the records added.
    ///
    /// # Errors
    /// The refusal of the ledger if the constitution does not declare or allow an effect.
    pub fn maintain(
        &self,
        model: &Model,
        constitution: &ConstitutionVersion,
        ledger: &mut Ledger,
    ) -> Result<Vec<Record>, Refusal> {
        let effect = |pred: &str, axis: &str| {
            column(model, &format!("{pred}({axis}, V)"), "V")
                .into_iter()
                .next()
        };
        let (Some(stale), Some(contradicted)) = (
            effect("invalidation_effect", "freshness"),
            effect("conflict_effect", "standing"),
        ) else {
            return Err(Refusal::Missing(
                "invalidation_effect and conflict_effect".into(),
            ));
        };
        let mut added = Vec::new();
        for _ in 0..=self.kinds.len() {
            let report = self.assess(model, ledger);
            let mut requests = Vec::new();
            for entity in &report.unsupported {
                let lost: Vec<EvidenceId> = self
                    .justifications
                    .iter()
                    .filter(|j| &j.conclusion == entity)
                    .flat_map(|j| j.premises.iter())
                    .filter(|p| !report.valid.contains(*p))
                    .cloned()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .map(EvidenceId::from)
                    .collect();
                requests.push(self.request(
                    entity,
                    "freshness",
                    &stale,
                    lost,
                    "no justification has every premise valid",
                ));
            }
            for id in &report.open_conflicts {
                if let Some(c) = self.conflicts.iter().find(|c| &c.id == id) {
                    // A conflict is an incompatibility to investigate, not a way to knock out
                    // what the server itself computed or observed: when exactly one side is the
                    // server's, the other side is the one put in question.
                    let protected = (
                        server_made(ledger, c.a.as_str()),
                        server_made(ledger, c.b.as_str()),
                    );
                    for (side, safe) in [(&c.a, protected.0), (&c.b, protected.1)] {
                        if safe && !(protected.0 && protected.1) {
                            continue;
                        }
                        requests.push(self.request(
                            side,
                            "standing",
                            &contradicted,
                            vec![c.id.clone().into()],
                            "two valid entities conflict",
                        ));
                    }
                }
            }
            if requests.is_empty() {
                break;
            }
            for request in requests {
                added.push(ledger.apply(model, constitution, request)?.clone());
            }
        }
        Ok(added)
    }

    fn request(
        &self,
        entity: &EntityId,
        axis: &str,
        to: &str,
        evidence: Vec<EvidenceId>,
        why: &str,
    ) -> Request {
        Request {
            entity: entity.clone(),
            kind: self.kinds.get(entity).cloned().unwrap_or_default(),
            axis: axis.to_owned(),
            to: to.to_owned(),
            rule: "truth_maintenance".to_owned(),
            evidence,
            origin: "computed".to_owned(),
            authority: None,
            justification: why.to_owned(),
        }
    }
}

/// Whether the server itself recorded this entity's support: a calculation it ran, a run the hooks
/// saw, or what the operator attested. What an agent declared or the engine derived from agent
/// premises is not.
fn server_made(ledger: &Ledger, entity: &str) -> bool {
    ledger.history(entity).any(|r| {
        r.request.axis == "verification"
            && match r.request.origin.as_str() {
                "observed" | "human" => true,
                "computed" => r.request.rule == "veritas_calc",
                _ => false,
            }
    })
}
