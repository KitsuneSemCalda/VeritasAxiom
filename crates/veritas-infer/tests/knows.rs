//! A predicate the program never mentions is told apart from one that is merely empty.

use veritas_infer::{Limits, Program};

#[test]
fn a_model_tells_an_unknown_predicate_from_an_empty_one() {
    let program = Program::parse("a(1). b(X) :- a(X), c(X).").unwrap();
    let model = program.solve(Limits::default()).unwrap();
    assert!(model.query("b(X)").unwrap().is_empty());
    assert!(model.knows("b") && model.knows("a") && model.knows("c"));
    assert!(!model.knows("d"));
    assert!(model.query("d(X)").unwrap().is_empty());
    assert!(program.knows("a") && !program.knows("d"));
}
