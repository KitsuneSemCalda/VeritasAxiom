//! The search: sequential covering over a bounded, canonically ordered set of candidates.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use sha2::{Digest, Sha256};
use veritas_infer::InferError;

use crate::bias::{Bias, MAX_RECURSIVE_CLAUSES, SearchLimits};
use crate::clause::Clause;
use crate::dataset::{Dataset, Example};
use crate::error::LearnError;
use crate::eval::{Coverage, evaluate};
use crate::report::{Budget, LearnedClause, Report, SearchStats, Stage, Stages};

/// Search for clauses that derive the positive examples and few or none of the negative ones.
///
/// Candidates are generated for the bias's target by increasing body length, in a fixed order, and
/// each is solved once against the training examples. A candidate is kept when it derives at least
/// `min_support` positives and at most `max_false_positives` negatives; then clauses are chosen
/// greedily by how many still-uncovered positives they add, ties going to the shorter body and then
/// to the text order. Without recursion the coverage of a hypothesis is the union of its clauses'
/// coverage, which is why one solve per candidate is enough.
///
/// The held-out examples are chosen by a hash of their ids and are never seen by the search.
///
/// # Errors
/// [`LearnError::Bias`], [`LearnError::TargetReserved`] or [`LearnError::TooLarge`] for a bias or
/// limits that are refused, [`LearnError::TargetDefined`] when the background has facts for the
/// target, [`LearnError::ExampleNotTarget`] when an example is about something else,
/// [`LearnError::Infer`] when the final hypothesis cannot be measured within the budget. A search
/// that runs out of budget is not an error: the report says `exhausted`.
pub fn learn(dataset: &Dataset, bias: &Bias, limits: &SearchLimits) -> Result<Report, LearnError> {
    let bias = bias.checked()?;
    let limits = limits.checked()?;
    check_dataset(dataset, &bias)?;
    let (train, holdout) = split(dataset, bias.holdout_one_in)?;

    let (texts, truncated) = generate(&bias, limits.max_candidates);
    let mut stats = SearchStats {
        generated: texts.len(),
        evaluated: 0,
        skipped: 0,
        skipped_budget: 0,
        skipped_refused: 0,
        rejected_support: 0,
        rejected_false_positives: 0,
        rejected_constraints: 0,
        exhausted: truncated,
        stages: Stages::default(),
    };
    let mut kept: Vec<Candidate> = Vec::new();
    for text in &texts {
        if stats.evaluated >= limits.max_evaluations {
            stats.exhausted = true;
            break;
        }
        let Ok(clause) = Clause::parse(text) else {
            stats.skip_refused();
            continue;
        };
        stats.count(Stage::Base);
        match evaluate(&train, std::slice::from_ref(&clause), limits.solve) {
            Ok(coverage) => {
                let positives: Vec<usize> = coverage
                    .positives()
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &c)| c.then_some(i))
                    .collect();
                let negatives = coverage.negatives().iter().filter(|&&c| c).count();
                if coverage.violations() > 0 {
                    // A hard constraint outranks the score, and is checked first.
                    stats.rejected_constraints += 1;
                } else if negatives > bias.max_false_positives {
                    stats.rejected_false_positives += 1;
                } else if positives.len() < bias.min_support {
                    stats.rejected_support += 1;
                } else {
                    kept.push(Candidate {
                        clause,
                        positives,
                        negatives,
                    });
                }
            }
            Err(LearnError::Infer(InferError::BudgetExceeded { .. })) => {
                // Not judged: it may have been a good rule.
                stats.skip_budget();
            }
            Err(_) => stats.skip_refused(),
        }
    }

    let mut chosen = cover(&kept, train.positives().len());
    if !train.constraints().is_empty() {
        // Each clause was safe alone; together they may not be (a constraint can use `not`), so
        // the clauses are added in the order chosen, each only if the sum still violates nothing.
        let mut accepted: Vec<usize> = Vec::new();
        for &i in &chosen {
            let mut trial: Vec<Clause> = accepted.iter().map(|&a| kept[a].clause.clone()).collect();
            trial.push(kept[i].clause.clone());
            stats.count(Stage::Whole);
            if evaluate(&train, &trial, limits.solve)?.violations() > 0 {
                stats.rejected_constraints += 1;
            } else {
                accepted.push(i);
            }
        }
        chosen = accepted;
    }
    let mut hypothesis: Vec<LearnedClause> = chosen
        .iter()
        .map(|&i| LearnedClause {
            clause: kept[i].clause.clone(),
            recursive: false,
            positives: kept[i].positives.len(),
            negatives: kept[i].negatives,
        })
        .collect();
    if bias.recursion {
        add_recursive(&train, &bias, &limits, &mut hypothesis, &mut stats)?;
    }
    let clauses: Vec<Clause> = hypothesis.iter().map(|l| l.clause.clone()).collect();
    // The two measurements of the result: counted as whole-hypothesis solves, not capped.
    stats.count(Stage::Whole);
    stats.count(Stage::Whole);
    let final_train = evaluate(&train, &clauses, limits.solve)?;
    if final_train.violations() > 0 {
        return Err(LearnError::ConstraintViolated);
    }
    let train_metrics = final_train.metrics();
    let holdout_metrics = evaluate(&holdout, &clauses, limits.solve)?.metrics();
    Ok(Report {
        dataset: dataset.version(),
        background: background_digest(dataset),
        constraints: dataset.constraints().len(),
        bias_digest: bias.digest(),
        learner: env!("CARGO_PKG_VERSION"),
        train_examples: (train.positives().len(), train.negatives().len()),
        holdout_examples: (holdout.positives().len(), holdout.negatives().len()),
        train: train_metrics,
        holdout: holdout_metrics,
        hypothesis,
        search: stats,
        restrictions: bias
            .canonical()
            .lines()
            .skip(1)
            .map(str::to_owned)
            .collect(),
        budget: Budget {
            max_candidates: limits.max_candidates,
            max_evaluations: limits.max_evaluations,
            max_steps: limits.solve.max_steps,
        },
        sources: sources(dataset),
    })
}

/// Add recursive clauses to the hypothesis, one at a time.
///
/// A recursive clause derives nothing by itself, so each candidate is measured together with the
/// clauses already accepted, on the whole program. It is accepted when it adds at least
/// `min_support` positives and the hypothesis then derives no more than `max_false_positives`
/// negatives; of those, the one adding the most positives wins, ties going to the shorter body and
/// then to text order. Candidates have exactly one target literal in the body, never negated, so
/// the program stays stratified.
fn add_recursive(
    train: &Dataset,
    bias: &Bias,
    limits: &SearchLimits,
    hypothesis: &mut Vec<LearnedClause>,
    stats: &mut SearchStats,
) -> Result<(), LearnError> {
    let (texts, truncated) = generate_in(bias, limits.max_candidates, true);
    stats.generated += texts.len();
    stats.exhausted |= truncated;
    let mut candidates: Vec<Clause> = Vec::new();
    for text in &texts {
        match Clause::parse(text) {
            Ok(clause) => candidates.push(clause),
            Err(_) => stats.skip_refused(),
        }
    }
    let mut current: Vec<Clause> = hypothesis.iter().map(|l| l.clause.clone()).collect();
    stats.count(Stage::Whole);
    let mut covered = evaluate(train, &current, limits.solve)?;
    let count = |list: &[bool]| list.iter().filter(|&&c| c).count();
    while hypothesis.iter().filter(|l| l.recursive).count() < MAX_RECURSIVE_CLAUSES {
        let had_positives = count(covered.positives());
        let had_negatives = count(covered.negatives());
        let mut best: Option<(usize, usize, Coverage)> = None;
        for (at, candidate) in candidates.iter().enumerate() {
            if current.contains(candidate) {
                continue;
            }
            if stats.evaluated >= limits.max_evaluations {
                stats.exhausted = true;
                break;
            }
            stats.count(Stage::Recursive);
            let mut trial = current.clone();
            trial.push(candidate.clone());
            match evaluate(train, &trial, limits.solve) {
                Ok(now) => {
                    let gain = count(now.positives()).saturating_sub(had_positives);
                    let negatives = count(now.negatives());
                    if now.violations() > 0 {
                        stats.rejected_constraints += 1;
                    } else if negatives > bias.max_false_positives {
                        stats.rejected_false_positives += 1;
                    } else if gain < bias.min_support {
                        stats.rejected_support += 1;
                    } else if best.as_ref().is_none_or(|(_, g, _)| gain > *g) {
                        best = Some((at, gain, now));
                    }
                }
                Err(LearnError::Infer(InferError::BudgetExceeded { .. })) => stats.skip_budget(),
                Err(_) => stats.skip_refused(),
            }
        }
        let Some((at, gain, now)) = best else {
            break;
        };
        hypothesis.push(LearnedClause {
            clause: candidates[at].clone(),
            recursive: true,
            positives: gain,
            negatives: count(now.negatives()).saturating_sub(had_negatives),
        });
        current.push(candidates[at].clone());
        covered = now;
    }
    if hypothesis.iter().any(|l| l.recursive) {
        prune(train, limits, hypothesis, stats)?;
    }
    Ok(())
}

/// Drop every clause the others make redundant, then count what each one adds.
///
/// The non-recursive search keeps whatever adds positives, so it can keep a rule that the
/// recursive clause later makes unnecessary (`parent, parent` beside `parent` and a recursive
/// `ancestor`). A clause goes when the rest derive the same positives, tried in the order the
/// clauses were chosen. Negatives need no check: the target is never negated, so removing a clause
/// can only remove derived facts, never add one. The counts of what is left are recomputed in that order:
/// each clause's positives and negatives are the ones it adds to the clauses before it.
fn prune(
    train: &Dataset,
    limits: &SearchLimits,
    hypothesis: &mut Vec<LearnedClause>,
    stats: &mut SearchStats,
) -> Result<(), LearnError> {
    let count = |list: &[bool]| list.iter().filter(|&&c| c).count();
    let texts =
        |list: &[LearnedClause]| -> Vec<Clause> { list.iter().map(|l| l.clause.clone()).collect() };
    stats.count(Stage::Whole);
    let whole = evaluate(train, &texts(hypothesis), limits.solve)?;
    let mut at = 0;
    while at < hypothesis.len() && hypothesis.len() > 1 {
        if stats.evaluated >= limits.max_evaluations {
            // Pruning only removes a redundant clause: stopping leaves a correct hypothesis that
            // may be longer than needed, and the report says the search was cut short.
            stats.exhausted = true;
            break;
        }
        let mut rest = texts(hypothesis);
        rest.remove(at);
        stats.count(Stage::Pruning);
        match evaluate(train, &rest, limits.solve) {
            Ok(now) if now.positives() == whole.positives() && now.violations() == 0 => {
                hypothesis.remove(at);
            }
            Ok(_) => at += 1,
            Err(LearnError::Infer(InferError::BudgetExceeded { .. })) => {
                stats.skip_budget();
                at += 1;
            }
            Err(_) => {
                stats.skip_refused();
                at += 1;
            }
        }
    }
    let (mut before_positives, mut before_negatives) = (0, 0);
    for upto in 1..=hypothesis.len() {
        stats.count(Stage::Rescoring);
        let now = evaluate(train, &texts(&hypothesis[..upto]), limits.solve)?;
        let (positives, negatives) = (count(now.positives()), count(now.negatives()));
        hypothesis[upto - 1].positives = positives.saturating_sub(before_positives);
        hypothesis[upto - 1].negatives = negatives.saturating_sub(before_negatives);
        (before_positives, before_negatives) = (positives, negatives);
    }
    Ok(())
}

struct Candidate {
    clause: Clause,
    /// Indices into the training positives.
    positives: Vec<usize>,
    negatives: usize,
}

/// Greedy covering: the candidate adding the most uncovered positives, fewest body literals, then
/// text order; repeat until nothing adds one. `kept` is already in generation order, which is by
/// body length and then text, so the first best candidate wins ties.
fn cover(kept: &[Candidate], positives: usize) -> Vec<usize> {
    let mut covered = vec![false; positives];
    let mut chosen = Vec::new();
    loop {
        let mut best: Option<(usize, usize)> = None;
        for (i, candidate) in kept.iter().enumerate() {
            let gain = candidate.positives.iter().filter(|&&p| !covered[p]).count();
            if gain > 0 && best.is_none_or(|(_, g)| gain > g) {
                best = Some((i, gain));
            }
        }
        let Some((i, _)) = best else {
            return chosen;
        };
        for &p in &kept[i].positives {
            covered[p] = true;
        }
        chosen.push(i);
    }
}

/// SHA-256 of the background facts in their canonical order, one per line.
fn background_digest(dataset: &Dataset) -> String {
    let mut hasher = Sha256::new();
    for fact in dataset.background() {
        hasher.update(fact.as_str().as_bytes());
        hasher.update(b"\n");
    }
    crate::bias::hex(&hasher.finalize())
}

fn check_dataset(dataset: &Dataset, bias: &Bias) -> Result<(), LearnError> {
    let target = &bias.target;
    if target.pred == crate::dataset::VIOLATION
        || bias
            .body
            .iter()
            .any(|b| b.pred == crate::dataset::VIOLATION)
    {
        return Err(LearnError::Constraint(format!(
            "`{}` is the constraints' predicate and cannot be the target or a body predicate",
            crate::dataset::VIOLATION
        )));
    }
    if dataset
        .background()
        .iter()
        .any(|f| f.pred() == crate::dataset::VIOLATION)
    {
        return Err(LearnError::Constraint(
            "the background has a `violation` fact, so every hypothesis would violate".to_owned(),
        ));
    }
    if dataset.background().iter().any(|f| f.pred() == target.pred) {
        return Err(LearnError::TargetDefined(target.pred.clone()));
    }
    for example in dataset
        .positives()
        .iter()
        .chain(dataset.negatives())
        .chain(dataset.unknowns())
    {
        let atom = example.atom();
        if atom.pred() != target.pred || atom.atom().args.len() != target.arity {
            return Err(LearnError::ExampleNotTarget(atom.as_str().to_owned()));
        }
    }
    // A body predicate with another arity than the background could never match, and every
    // candidate using it would be refused one by one.
    for fact in dataset.background() {
        let arity = fact.atom().args.len();
        if let Some(b) = bias
            .body
            .iter()
            .find(|b| b.pred == fact.pred() && b.arity != arity)
        {
            return Err(LearnError::Arity {
                pred: b.pred.clone(),
                first: b.arity,
                second: arity,
            });
        }
    }
    Ok(())
}

/// Training and held-out datasets. An example is held out when the first eight bytes of the
/// SHA-256 of its id, as a number, are divisible by `one_in`. Nothing about its position or its
/// content matters, so reordering or relabeling other examples moves nothing.
pub(crate) fn split(dataset: &Dataset, one_in: usize) -> Result<(Dataset, Dataset), LearnError> {
    let held = |example: &Example| {
        let digest = Sha256::digest(example.id().as_str().as_bytes());
        let mut head = [0u8; 8];
        head.copy_from_slice(&digest[..8]);
        one_in != 0 && u64::from_be_bytes(head) % one_in as u64 == 0
    };
    let part = |keep_held: bool| {
        let pick = |list: &[Example]| -> Vec<Example> {
            list.iter()
                .filter(|e| held(e) == keep_held)
                .cloned()
                .collect()
        };
        Dataset::new(
            dataset.background().to_vec(),
            pick(dataset.positives()),
            pick(dataset.negatives()),
        )?
        .with_constraints(dataset.constraints().to_vec())
    };
    Ok((part(false)?, part(true)?))
}

/// Candidate clause texts by increasing body length, each length in a fixed depth-first order, and
/// whether the cap cut the list short.
///
/// Variables are `V0`, `V1`, ...; the head takes the first ones, and a body literal may reuse a
/// variable or introduce the next unused one, so two clauses that differ only by renaming are
/// generated once. Body literals are ordered by predicate, so permuting them does not make a new
/// candidate. A clause whose head variable or negated variable is not bound by a positive literal
/// is never generated (the evaluator would refuse it).
pub(crate) fn generate(bias: &Bias, cap: usize) -> (Vec<String>, bool) {
    generate_in(bias, cap, false)
}

/// As [`generate`]; with `recursive`, the candidates are the ones with exactly one literal of the
/// target predicate in the body, positive, and not the head itself.
pub(crate) fn generate_in(bias: &Bias, cap: usize, recursive: bool) -> (Vec<String>, bool) {
    let mut keys: Vec<(usize, bool)> = (0..bias.body.len())
        .flat_map(|p| std::iter::once((p, false)).chain(bias.negation.then_some((p, true))))
        .collect();
    if recursive {
        // The target stands after the body predicates, as the last index.
        keys.push((bias.body.len(), false));
    }
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for length in 1..=bias.max_body {
        let mut generator = Generator {
            bias,
            keys: &keys,
            length,
            cap,
            recursive,
            out: &mut out,
            seen: &mut seen,
            truncated: false,
        };
        generator.extend(&mut Vec::new(), bias.target.arity, 0);
        if generator.truncated {
            return (out, true);
        }
    }
    (out, false)
}

struct Generator<'a> {
    bias: &'a Bias,
    keys: &'a [(usize, bool)],
    length: usize,
    cap: usize,
    recursive: bool,
    out: &'a mut Vec<String>,
    /// Texts already generated: the same clause reached by two orders of its literals is one.
    seen: &'a mut BTreeSet<String>,
    truncated: bool,
}

type Literal = ((usize, bool), Vec<usize>);

impl Generator<'_> {
    fn extend(&mut self, chosen: &mut Vec<Literal>, next_new: usize, min_key: usize) {
        if self.truncated {
            return;
        }
        if chosen.len() == self.length {
            self.finish(chosen);
            return;
        }
        for k in min_key..self.keys.len() {
            let key = self.keys[k];
            let arity = self.predicate(key.0).1;
            self.args(chosen, key, k, Vec::with_capacity(arity), arity, next_new);
            if self.truncated {
                return;
            }
        }
    }

    fn args(
        &mut self,
        chosen: &mut Vec<Literal>,
        key: (usize, bool),
        key_index: usize,
        args: Vec<usize>,
        arity: usize,
        next_new: usize,
    ) {
        if args.len() == arity {
            if chosen.iter().any(|(k, a)| *k == key && *a == args) {
                return;
            }
            chosen.push((key, args));
            self.extend(chosen, next_new, key_index);
            chosen.pop();
            return;
        }
        let highest = next_new.min(self.bias.max_vars.saturating_sub(1));
        for v in 0..=highest {
            let mut next = args.clone();
            next.push(v);
            let grown = if v == next_new {
                next_new + 1
            } else {
                next_new
            };
            self.args(chosen, key, key_index, next, arity, grown);
            if self.truncated {
                return;
            }
        }
    }

    /// Whether a body is one the search may propose: every head variable and every variable of a
    /// negated literal is bound by a positive literal (the evaluator would refuse it otherwise), and,
    /// when the bias asks, the literals are linked to the head.
    fn admissible(&self, head: usize, chosen: &[Literal]) -> bool {
        let bound = |v: usize| {
            chosen
                .iter()
                .any(|((_, negated), args)| !negated && args.contains(&v))
        };
        (0..head).all(bound)
            && chosen
                .iter()
                .all(|((_, negated), args)| !negated || args.iter().all(|&v| bound(v)))
            && (!self.bias.linked || linked(head, chosen))
    }

    /// Whether some body literal can be left out without changing what the clause means: the whole
    /// body maps into the rest by a renaming of its own variables (the head's stay), so the two
    /// clauses derive the same atoms from any facts.
    ///
    /// The rest need not be a candidate itself. When a body maps into a proper part of itself, it
    /// maps onto a smallest such part (its core), and the core is safe and linked whenever the body
    /// is: the head's variables stay, a negated literal's variables are the images of bound ones, and
    /// every literal stays connected through the images. So the core is generated, and it is the
    /// clause that is kept.
    fn has_redundant_literal(&self, chosen: &[Literal]) -> bool {
        let head = self.bias.target.arity;
        (0..chosen.len()).any(|k| {
            let rest: Vec<Literal> = chosen
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != k)
                .map(|(_, l)| l.clone())
                .collect();
            maps_into(head, chosen, &rest)
        })
    }

    /// The name and arity of predicate number `p`: a body predicate, or the target.
    fn predicate(&self, p: usize) -> (&str, usize) {
        match self.bias.body.get(p) {
            Some(b) => (&b.pred, b.arity),
            None => (&self.bias.target.pred, self.bias.target.arity),
        }
    }

    fn finish(&mut self, chosen: &[Literal]) {
        if self.recursive {
            // Exactly one recursive literal, and not the head restated.
            let own = self.bias.body.len();
            let head_args: Vec<usize> = (0..self.bias.target.arity).collect();
            let mut targets = chosen.iter().filter(|((p, _), _)| *p == own);
            let first = targets.next();
            if first.is_none_or(|(_, args)| *args == head_args) || targets.next().is_some() {
                return;
            }
        }
        let head = self.bias.target.arity;
        if !self.admissible(head, chosen) || self.has_redundant_literal(chosen) {
            return;
        }
        let text = self.canonical(head, chosen);
        if self.seen.contains(&text) {
            return;
        }
        if self.out.len() >= self.cap {
            self.truncated = true;
            return;
        }
        self.seen.insert(text.clone());
        self.out.push(text);
    }

    /// The smallest text over every renaming of the body's own variables, so two clauses that
    /// differ only by those names, or by the order their literals were reached in, are one.
    fn canonical(&self, head: usize, chosen: &[Literal]) -> String {
        let own: Vec<usize> = chosen
            .iter()
            .flat_map(|(_, args)| args.iter().copied())
            .filter(|&v| v >= head)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if own.len() < 2 {
            return self.render(head, &connected_order(head, chosen));
        }
        let mut best: Option<String> = None;
        for perm in permutations(&own) {
            let renamed: Vec<Literal> = chosen
                .iter()
                .map(|(key, args)| {
                    let args = args
                        .iter()
                        .map(|&v| if v < head { v } else { perm[v - head] })
                        .collect();
                    (*key, args)
                })
                .collect();
            let text = self.render(head, &connected_order(head, &renamed));
            if best.as_ref().is_none_or(|b| text < *b) {
                best = Some(text);
            }
        }
        best.unwrap_or_default()
    }

    /// The clause text, variables numbered by first appearance: the head's first, then the body's
    /// in the order written.
    fn render(&self, head: usize, ordered: &[Literal]) -> String {
        let mut names: Vec<usize> = (0..head).collect();
        let mut name = |v: usize| -> usize {
            names.iter().position(|&n| n == v).unwrap_or_else(|| {
                names.push(v);
                names.len() - 1
            })
        };
        let vars = |args: &[usize], name: &mut dyn FnMut(usize) -> usize| {
            args.iter()
                .map(|&v| format!("V{}", name(v)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut text = format!(
            "{}({}) :- ",
            self.bias.target.pred,
            (0..head)
                .map(|v| format!("V{v}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        for (i, ((p, negated), args)) in ordered.iter().enumerate() {
            if i > 0 {
                text.push_str(", ");
            }
            let _ = write!(
                text,
                "{}{}({})",
                if *negated { "not " } else { "" },
                self.predicate(*p).0,
                vars(args, &mut name)
            );
        }
        text.push('.');
        text
    }
}

/// Whether every literal is reachable from the head: starting from the head's variables, a literal
/// that mentions a reached variable reaches all of its own.
fn linked(head: usize, chosen: &[Literal]) -> bool {
    let mut reached: BTreeSet<usize> = (0..head).collect();
    let mut joined = vec![false; chosen.len()];
    loop {
        let mut grew = false;
        for (i, (_, args)) in chosen.iter().enumerate() {
            if !joined[i] && args.iter().any(|v| reached.contains(v)) {
                joined[i] = true;
                grew = true;
                reached.extend(args.iter().copied());
            }
        }
        if !grew {
            return joined.iter().all(|&j| j);
        }
    }
}

/// The body in an order that is cheap to join: positive literals first, each after the first
/// sharing a variable with one already placed, then the negated ones. The first is the smallest
/// literal that mentions a head variable; among the rest the smallest wins, so a clause has one
/// order however its literals were reached. `veritas-infer` joins in the order written, and a
/// literal that shares no bound variable with what came before makes a cartesian product.
fn connected_order(head: usize, chosen: &[Literal]) -> Vec<Literal> {
    let mut left: Vec<&Literal> = chosen.iter().collect();
    left.sort();
    let (mut positive, negative): (Vec<&Literal>, Vec<&Literal>) =
        left.into_iter().partition(|((_, negated), _)| !negated);
    let mut ordered: Vec<Literal> = Vec::with_capacity(chosen.len());
    let mut bound: BTreeSet<usize> = BTreeSet::new();
    while !positive.is_empty() {
        let pick = if ordered.is_empty() {
            positive
                .iter()
                .position(|(_, args)| args.iter().any(|&v| v < head))
        } else {
            positive
                .iter()
                .position(|(_, args)| args.iter().any(|v| bound.contains(v)))
        }
        .or_else(|| {
            // Nothing shares a bound variable: a second component rooted at the head.
            positive
                .iter()
                .position(|(_, args)| args.iter().any(|&v| v < head))
        })
        .unwrap_or(0);
        let literal = positive.remove(pick);
        bound.extend(literal.1.iter().copied());
        ordered.push(literal.clone());
    }
    ordered.extend(negative.into_iter().cloned());
    ordered
}

/// Every ordering of `items`. Small by construction: a clause has at most [`crate::MAX_VARS`]
/// variables, and the head's are not permuted.
fn permutations(items: &[usize]) -> Vec<Vec<usize>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut all = Vec::new();
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let first = rest.remove(i);
        for mut tail in permutations(&rest) {
            tail.insert(0, first);
            all.push(tail);
        }
    }
    all
}

/// The dataset's examples counted by the `source` label they carry: (label, positives, negatives),
/// in label order.
fn sources(dataset: &Dataset) -> Vec<(String, usize, usize)> {
    let mut by: std::collections::BTreeMap<String, (usize, usize)> =
        std::collections::BTreeMap::new();
    for example in dataset.positives() {
        by.entry(example.source().as_str().to_owned())
            .or_default()
            .0 += 1;
    }
    for example in dataset.negatives() {
        by.entry(example.source().as_str().to_owned())
            .or_default()
            .1 += 1;
    }
    by.into_iter()
        .map(|(label, (p, n))| (label, p, n))
        .collect()
}

/// Whether every literal of `from` can be sent onto a literal of `into` of the same predicate and
/// sign by one renaming of the variables at or above `head` (the first `head` stay as they are).
fn maps_into(head: usize, from: &[Literal], into: &[Literal]) -> bool {
    fn go(i: usize, from: &[Literal], into: &[Literal], map: &mut Vec<(usize, usize)>) -> bool {
        let Some((key, args)) = from.get(i) else {
            return true;
        };
        'target: for (other_key, other_args) in into {
            if other_key != key || other_args.len() != args.len() {
                continue;
            }
            let mark = map.len();
            for (&a, &b) in args.iter().zip(other_args) {
                match map.iter().find(|(from_var, _)| *from_var == a) {
                    Some(&(_, to)) if to != b => {
                        map.truncate(mark);
                        continue 'target;
                    }
                    Some(_) => {}
                    None => map.push((a, b)),
                }
            }
            if go(i + 1, from, into, map) {
                return true;
            }
            map.truncate(mark);
        }
        false
    }
    let mut map: Vec<(usize, usize)> = (0..head).map(|v| (v, v)).collect();
    go(0, from, into, &mut map)
}
