//! Timing of candidate evaluation and of a whole search.
//!
//! `cargo run --release -p veritas-learn --example bench_learn`
//!
//! Median of a few runs with `std::time`; numbers depend on the machine, so compare runs on the
//! same one. The first table is how the cost of measuring one clause grows with the number of
//! examples (it should grow in proportion); the second is a search over a growing dataset.

use std::time::{Duration, Instant};

use veritas_infer::Limits;
use veritas_learn::{Bias, Clause, Dataset, Example, Fact, SearchLimits, evaluate, learn};

const RUNS: usize = 7;

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

fn time<T>(mut work: impl FnMut() -> T) -> Duration {
    median(
        (0..RUNS)
            .map(|_| {
                let t = Instant::now();
                std::hint::black_box(work());
                t.elapsed()
            })
            .collect(),
    )
}

fn items(n: usize) -> Dataset {
    let background = (0..n)
        .map(|i| Fact::parse(&format!("item({i})")).expect("fact"))
        .collect();
    let positives = (0..n)
        .map(|i| Example::new(&format!("p{i}"), &format!("chosen({i})"), "bench").expect("example"))
        .collect();
    Dataset::new(background, positives, vec![]).expect("dataset")
}

/// `grandparent` over a forest of chains of four people, one pair of examples per chain.
fn families(chains: usize) -> Dataset {
    let mut background = Vec::new();
    let (mut positives, mut negatives) = (Vec::new(), Vec::new());
    for c in 0..chains {
        for (a, b) in [(0, 1), (1, 2), (2, 3)] {
            background.push(Fact::parse(&format!("parent(f{c}p{a}, f{c}p{b})")).expect("fact"));
        }
        positives.push(
            Example::new(
                &format!("p{c}"),
                &format!("grandparent(f{c}p0, f{c}p2)"),
                "bench",
            )
            .expect("example"),
        );
        negatives.push(
            Example::new(
                &format!("n{c}"),
                &format!("grandparent(f{c}p0, f{c}p1)"),
                "bench",
            )
            .expect("example"),
        );
    }
    Dataset::new(background, positives, negatives).expect("dataset")
}

/// `ancestor` over a chain of `len` edges: every pair in order is positive, every other negative.
fn ancestors(len: usize) -> Dataset {
    let background = (0..len)
        .map(|i| Fact::parse(&format!("parent(n{i}, n{})", i + 1)).expect("fact"))
        .collect();
    let (mut positives, mut negatives) = (Vec::new(), Vec::new());
    for from in 0..=len {
        for to in 0..=len {
            let e = Example::new(
                &format!("e{from}x{to}"),
                &format!("ancestor(n{from}, n{to})"),
                "bench",
            )
            .expect("example");
            if from < to {
                positives.push(e);
            } else {
                negatives.push(e);
            }
        }
    }
    Dataset::new(background, positives, negatives).expect("dataset")
}

fn main() {
    let clause = Clause::parse("chosen(X) :- item(X).").expect("clause");
    let limits = Limits {
        max_steps: 100_000_000,
    };
    println!("{:<46} {:>12}", "evaluate one clause, examples", "median");
    for n in [1_000, 2_000, 4_000, 8_000] {
        let data = items(n);
        let t = time(|| evaluate(&data, std::slice::from_ref(&clause), limits).expect("evaluates"));
        println!("{n:<46} {t:>12.2?}");
    }
    println!();
    println!(
        "{:<40} {:>12} {:>9} {:>10} {:>8} {:>10}  stages (base recursive pruning rescoring whole)",
        "search for grandparent, chains",
        "median",
        "generated",
        "evaluated",
        "skipped",
        "exhausted"
    );
    let bias = Bias::new(("grandparent", 2), &[("parent", 2)]);
    for chains in [10, 50, 200] {
        let data = families(chains);
        let mut stats = None;
        let t = time(|| {
            let report = learn(&data, &bias, &SearchLimits::default()).expect("learns");
            stats = Some(report.search);
            report
        });
        let s = stats.expect("ran");
        let g = s.stages;
        println!(
            "{chains:<40} {t:>12.2?} {:>9} {:>10} {:>8} {:>10}  {} {} {} {} {}",
            s.generated,
            s.evaluated,
            s.skipped,
            s.exhausted,
            g.base,
            g.recursive,
            g.pruning,
            g.rescoring,
            g.whole
        );
    }
    println!();
    println!(
        "{:<40} {:>12} {:>9} {:>10} {:>8} {:>10}  stages (base recursive pruning rescoring whole)",
        "search for ancestor (recursion), edges",
        "median",
        "generated",
        "evaluated",
        "skipped",
        "exhausted"
    );
    let mut bias = Bias::new(("ancestor", 2), &[("parent", 2)]);
    bias.max_body = 2;
    bias.recursion = true;
    for len in [6, 10, 14] {
        let data = ancestors(len);
        let mut stats = None;
        let t = time(|| {
            let report = learn(&data, &bias, &SearchLimits::default()).expect("learns");
            stats = Some((report.search, report.hypothesis.len(), report.train));
            report
        });
        let (s, clauses, m) = stats.expect("ran");
        let g = s.stages;
        println!(
            "{len:<40} {t:>12.2?} {:>9} {:>10} {:>8} {:>10}  {} {} {} {} {}  {clauses} clauses, {}/{} positives",
            s.generated,
            s.evaluated,
            s.skipped,
            s.exhausted,
            g.base,
            g.recursive,
            g.pruning,
            g.rescoring,
            g.whole,
            m.true_positives,
            m.true_positives + m.false_negatives
        );
    }
}
