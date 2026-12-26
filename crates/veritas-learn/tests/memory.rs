//! Peak memory of the largest search the library accepts. This file is its own test process, so
//! the process's high-water mark belongs to this one search; where the operating system does not
//! say (anything but Linux), the test only runs the search.

use std::time::Instant;

use veritas_learn::{
    Bias, Dataset, Example, Fact, MAX_BACKGROUND, MAX_EXAMPLES, SearchLimits, learn,
};

/// Peak resident memory of this process in KiB, where `/proc` says.
fn peak_kib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse().ok())
}

/// The largest dataset the format allows: a chain of `MAX_BACKGROUND` edges and the most examples
/// of each kind, about a relation (`reach`) that needs recursion to explain.
fn largest() -> Dataset {
    let background: Vec<Fact> = (0..MAX_BACKGROUND)
        .map(|i| Fact::parse(&format!("edge(n{i}, n{})", i + 1)).unwrap())
        .collect();
    let positives = (0..MAX_EXAMPLES)
        .map(|i| Example::new(&format!("p{i}"), &format!("reach(n{i}, n{})", i + 2), "t").unwrap())
        .collect();
    let negatives = (0..MAX_EXAMPLES)
        .map(|i| Example::new(&format!("n{i}"), &format!("reach(n{}, n{i})", i + 5), "t").unwrap())
        .collect();
    Dataset::new(background, positives, negatives).unwrap()
}

/// The largest dataset with a small evaluation budget: quick enough for every run, and the memory
/// is the dataset's, the models', and a few solves'.
#[test]
fn the_largest_dataset_with_a_small_budget_stays_inside_a_memory_bound() {
    run(30);
}

/// The same dataset with the library's default limits. Measured 2026-12-26 in release: 194 s, peak
/// memory 17 MB to 88 MB, ended `exhausted`. Slow, so it runs on request:
/// `cargo test --release -p veritas-learn --test memory -- --ignored --nocapture`.
#[test]
#[ignore = "takes minutes"]
fn the_largest_dataset_with_the_default_limits_stays_inside_a_memory_bound() {
    run(SearchLimits::default().max_evaluations);
}

fn run(evaluations: usize) {
    let data = largest();
    let mut bias = Bias::new(("reach", 2), &[("edge", 2)]);
    bias.max_body = 3;
    bias.max_vars = 5;
    bias.negation = true;
    bias.recursion = true;
    let limits = SearchLimits {
        max_evaluations: evaluations,
        ..SearchLimits::default()
    };
    let before = peak_kib();
    let started = Instant::now();
    let report = learn(&data, &bias, &limits);
    let took = started.elapsed();
    let after = peak_kib();
    eprintln!(
        "largest search: {took:?}; peak memory {before:?} -> {after:?} KiB; {}",
        match &report {
            Ok(r) => format!(
                "exhausted: {}, stages {:?}",
                r.search.exhausted, r.search.stages
            ),
            Err(e) => format!("typed refusal: {e}"),
        }
    );
    // Either answer is a bounded one: a report that says whether it ran out, or a typed error.
    if let (Some(before), Some(after)) = (before, after) {
        assert!(
            after < 512 * 1024,
            "peak memory went from {before} to {after} KiB"
        );
    }
}
