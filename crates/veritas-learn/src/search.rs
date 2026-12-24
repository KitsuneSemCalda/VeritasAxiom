//! The search: sequential covering over a bounded, canonically ordered set of candidates.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use sha2::{Digest, Sha256};
use veritas_infer::InferError;

use crate::bias::{Bias, SearchLimits};
use crate::clause::Clause;
use crate::dataset::{Dataset, Example};
use crate::error::LearnError;
use crate::eval::evaluate;
use crate::report::{LearnedClause, Report, SearchStats};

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
        exhausted: truncated,
    };
    let mut kept: Vec<Candidate> = Vec::new();
    for text in &texts {
        if stats.evaluated >= limits.max_evaluations {
            stats.exhausted = true;
            break;
        }
        let Ok(clause) = Clause::parse(text) else {
            stats.skipped += 1;
            continue;
        };
        stats.evaluated += 1;
        match evaluate(&train, std::slice::from_ref(&clause), limits.solve) {
            Ok(coverage) => {
                let positives: Vec<usize> = coverage
                    .positives()
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &c)| c.then_some(i))
                    .collect();
                let negatives = coverage.negatives().iter().filter(|&&c| c).count();
                if positives.len() >= bias.min_support && negatives <= bias.max_false_positives {
                    kept.push(Candidate {
                        clause,
                        positives,
                        negatives,
                    });
                }
            }
            Err(LearnError::Infer(InferError::BudgetExceeded { .. })) => {
                // Not judged: it may have been a good rule.
                stats.skipped += 1;
                stats.exhausted = true;
            }
            Err(_) => stats.skipped += 1,
        }
    }

    let chosen = cover(&kept, train.positives().len());
    let hypothesis: Vec<LearnedClause> = chosen
        .iter()
        .map(|&i| LearnedClause {
            clause: kept[i].clause.clone(),
            positives: kept[i].positives.len(),
            negatives: kept[i].negatives,
        })
        .collect();
    let clauses: Vec<Clause> = hypothesis.iter().map(|l| l.clause.clone()).collect();
    Ok(Report {
        dataset: dataset.version(),
        bias_digest: bias.digest(),
        learner: env!("CARGO_PKG_VERSION"),
        train_examples: (train.positives().len(), train.negatives().len()),
        holdout_examples: (holdout.positives().len(), holdout.negatives().len()),
        train: evaluate(&train, &clauses, limits.solve)?.metrics(),
        holdout: evaluate(&holdout, &clauses, limits.solve)?.metrics(),
        hypothesis,
        search: stats,
    })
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

fn check_dataset(dataset: &Dataset, bias: &Bias) -> Result<(), LearnError> {
    let target = &bias.target;
    if dataset.background().iter().any(|f| f.pred() == target.pred) {
        return Err(LearnError::TargetDefined(target.pred.clone()));
    }
    for example in dataset.positives().iter().chain(dataset.negatives()) {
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
        )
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
    let keys: Vec<(usize, bool)> = (0..bias.body.len())
        .flat_map(|p| std::iter::once((p, false)).chain(bias.negation.then_some((p, true))))
        .collect();
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for length in 1..=bias.max_body {
        let mut generator = Generator {
            bias,
            keys: &keys,
            length,
            cap,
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
            let arity = self.bias.body[key.0].arity;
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

    fn finish(&mut self, chosen: &[Literal]) {
        let positive: BTreeSet<usize> = chosen
            .iter()
            .filter(|((_, negated), _)| !negated)
            .flat_map(|(_, args)| args.iter().copied())
            .collect();
        let head = self.bias.target.arity;
        let bound = |v: usize| positive.contains(&v);
        if !(0..head).all(bound)
            || chosen
                .iter()
                .any(|((_, negated), args)| *negated && !args.iter().all(|&v| bound(v)))
            || (self.bias.linked && !linked(head, chosen))
        {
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
                self.bias.body[*p].pred,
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
