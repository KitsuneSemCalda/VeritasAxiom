//! Any text as a Datalog program: parse, solve under a small budget, query, explain.
#![no_main]

use libfuzzer_sys::fuzz_target;
use veritas_infer::{Limits, Program};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else { return };
    let Ok(program) = Program::parse(text) else { return };
    let Ok(model) = program.solve(Limits { max_steps: 20_000 }) else { return };
    for rule in program.rules().iter().take(8) {
        let head = rule.head.pred.to_string();
        let _ = model.query(&format!("{head}(A)"));
        let _ = model.query(&format!("{head}(A, B)"));
    }
    let _ = model.explain(text.lines().next().unwrap_or(""));
});
