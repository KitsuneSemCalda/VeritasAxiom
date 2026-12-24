//! Timing of the evaluator on synthetic workloads: semi-naive with a planned join order, semi-naive
//! joining in the order written, and the naive reference.
//!
//! `cargo run --release -p veritas-infer --example bench`
//!
//! No benchmark framework: median of a few runs with `std::time`, enough to see which workload is
//! slow and whether the two evaluators still agree. Numbers depend on the machine; compare runs
//! on the same one.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use veritas_infer::{Limits, Program};

const RUNS: usize = 5;

struct Workload {
    name: &'static str,
    source: String,
    /// A query whose answer count is printed, so the two evaluators can be compared.
    query: &'static str,
}

fn chain(n: usize, rule: &str) -> String {
    let mut s = String::new();
    for i in 0..n {
        let _ = writeln!(s, "edge({i}, {}).", i + 1);
    }
    s.push_str("path(X, Y) :- edge(X, Y).\n");
    s.push_str(rule);
    s
}

fn join(n: usize) -> String {
    let mut s = String::new();
    for i in 0..n {
        let _ = writeln!(s, "r({i}, {}).", i % 50);
        let _ = writeln!(s, "s({}, {i}).", i % 50);
    }
    s.push_str("j(X, Z) :- r(X, Y), s(Y, Z).\n");
    s
}

fn negation(n: usize) -> String {
    let mut s = String::new();
    for i in 0..n {
        let _ = writeln!(s, "node({i}).");
        if i % 3 != 0 {
            let _ = writeln!(s, "edge({}, {i}).", i - 1);
        }
    }
    s.push_str("reach(0).\nreach(Y) :- reach(X), edge(X, Y).\n");
    s.push_str("unreach(X) :- node(X), not reach(X).\n");
    s
}

/// A body written with two unrelated literals first and the one that joins them last.
fn product_first(n: usize) -> String {
    let mut s = String::new();
    for i in 0..n {
        let _ = writeln!(s, "a({i}). b({i}). c({i}, {i}).");
    }
    s.push_str("r(X, Y) :- a(X), b(Y), c(X, Y).\n");
    s
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

fn main() {
    let limits = Limits {
        max_steps: 2_000_000_000,
    };
    let scaling = std::env::args().any(|a| a == "--scaling");
    let sizes: &[usize] = if scaling {
        &[75, 150, 300, 600]
    } else {
        &[150]
    };
    if scaling {
        println!(
            "{:<34} {:>9} {:>12}",
            "linear chain, nodes", "answers", "semi-naive"
        );
        for &n in sizes {
            let program = Program::parse(&chain(n, "path(X, Z) :- path(X, Y), edge(Y, Z).\n"))
                .expect("parses");
            let mut times = Vec::new();
            let mut answers = 0;
            for _ in 0..3 {
                let t = Instant::now();
                let model = program.solve(limits).expect("solves");
                times.push(t.elapsed());
                answers = model.query("path(X, Y)").expect("query").len();
            }
            println!("{n:<34} {answers:>9} {:>12.2?}", median(times));
        }
        return;
    }
    let workloads = [
        Workload {
            name: "chain 150, linear recursion",
            source: chain(150, "path(X, Z) :- path(X, Y), edge(Y, Z).\n"),
            query: "path(X, Y)",
        },
        Workload {
            name: "chain 40, doubly recursive",
            source: chain(40, "path(X, Z) :- path(X, Y), path(Y, Z).\n"),
            query: "path(X, Y)",
        },
        Workload {
            name: "join 400 x 400 on 50 keys",
            source: join(400),
            query: "j(X, Z)",
        },
        Workload {
            name: "unrelated literals first, 120",
            source: product_first(120),
            query: "r(X, Y)",
        },
        Workload {
            name: "negation over reach, 600 nodes",
            source: negation(600),
            query: "unreach(X)",
        },
    ];
    println!(
        "{:<34} {:>9} {:>12} {:>12} {:>12}",
        "workload", "answers", "semi-naive", "as written", "naive"
    );
    for w in &workloads {
        let program = Program::parse(&w.source).expect("workload parses");
        let (mut fast, mut written, mut slow) = (Vec::new(), Vec::new(), Vec::new());
        let (mut fast_n, mut slow_n) = (0, 0);
        for _ in 0..RUNS {
            let t = Instant::now();
            let model = program.solve(limits).expect("semi-naive solves");
            fast.push(t.elapsed());
            fast_n = model.query(w.query).expect("query").len();
            let t = Instant::now();
            let model = program
                .solve_unplanned(limits, &[])
                .expect("written order solves");
            written.push(t.elapsed());
            assert_eq!(
                fast_n,
                model.query(w.query).expect("query").len(),
                "{}: the join orders disagree",
                w.name
            );
            let t = Instant::now();
            let model = program.solve_naive(limits, &[]).expect("naive solves");
            slow.push(t.elapsed());
            slow_n = model.query(w.query).expect("query").len();
        }
        assert_eq!(fast_n, slow_n, "{}: the evaluators disagree", w.name);
        println!(
            "{:<34} {:>9} {:>12.2?} {:>12.2?} {:>12.2?}",
            w.name,
            fast_n,
            median(fast),
            median(written),
            median(slow)
        );
    }
}
