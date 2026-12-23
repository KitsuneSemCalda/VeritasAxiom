//! Timing of the path a real call takes: load the reference constitution, solve it, then answer
//! with per-call facts.
//!
//! `cargo run --release -p veritas-engine --example bench_constitution`
//!
//! The synthetic workloads in `veritas-infer`'s `bench` example say how the evaluator scales; this
//! one says whether the constitution itself costs anything worth optimizing. Median of a few runs
//! with `std::time`; compare runs on the same machine.

use std::path::Path;
use std::time::{Duration, Instant};

use veritas_constitution::{Constitution, generate_manifest};
use veritas_infer::{Limits, TaskFact};

const RUNS: usize = 21;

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

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    // The operator's manifest is never committed; this one lives in a temp directory.
    let manifest_dir = tempfile::tempdir().expect("temp dir");
    let manifest = manifest_dir.path().join("MANIFEST.sha256");
    std::fs::write(&manifest, generate_manifest(&root).expect("manifest")).expect("write");
    let limits = Limits::default();

    println!("{:<46} {:>12}", "step", "median");
    let load = time(|| Constitution::load(&root, &manifest).expect("loads"));
    println!("{:<46} {load:>12.2?}", "load and verify the constitution");
    let constitution = Constitution::load(&root, &manifest).expect("loads");
    let build = time(|| veritas_engine::build_model(&constitution, limits).expect("builds"));
    println!(
        "{:<46} {build:>12.2?}",
        "parse, solve and validate every block"
    );

    let model = veritas_engine::build_model(&constitution, limits).expect("builds");
    let facts = [
        TaskFact::parse("planned_action(edit_file)", "bench").expect("fact"),
        TaskFact::parse("has_evidence(tests_passed)", "bench").expect("fact"),
    ];
    // A refused fact would make the timing below measure an early exit.
    let solved = model
        .with_task_facts(&facts)
        .expect("the per-call facts are accepted");
    assert!(
        !solved.query("planned_action(A)").expect("query").is_empty(),
        "the per-call fact is visible"
    );
    let with = time(|| model.with_task_facts(&facts));
    println!("{:<46} {with:>12.2?}", "re-solve with two per-call facts");
    let query = time(|| solved.query("planned_action(A)"));
    println!("{:<46} {query:>12.2?}", "query one predicate");
}
