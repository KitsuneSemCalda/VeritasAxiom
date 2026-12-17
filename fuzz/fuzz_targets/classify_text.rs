//! Any request text against a fixed rule set.
#![no_main]

use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use veritas_classify::Classifier;
use veritas_infer::{Limits, Program};

const RULES: &str = "keyword(refactor, skill, refactoring). keyword(bug, skill, debugging). \
keyword(deploy, risk, high). keyword(delete, risk, critical). keyword(\"drop table\", risk, critical).";

fn classifier() -> &'static Classifier {
    static CLASSIFIER: OnceLock<Classifier> = OnceLock::new();
    CLASSIFIER.get_or_init(|| {
        let model = Program::parse(RULES).unwrap().solve(Limits::default()).unwrap();
        Classifier::from_model(&model).unwrap()
    })
}

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = classifier().classify(text);
    }
});
