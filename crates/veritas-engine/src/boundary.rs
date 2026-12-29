//! The library calls the engine makes while it serves a request, each as an event of the activity
//! log. The libraries stay pure: the clock and the file are on this side.

use veritas_calc::CalcError;
use veritas_classify::{Classification, Classifier, ClassifyError};
use veritas_infer::{InferError, Model, TaskFact};
use veritas_knowledge::activity::{Code, Component, Operation, call};
use veritas_learn::{Bias, Dataset, LearnError, Report, SearchLimits};

/// The model with the facts of one task, solved.
pub(crate) fn with_task_facts(model: &Model, facts: &[TaskFact]) -> Result<Model, InferError> {
    call(
        Component::VeritasInfer,
        Operation::Solve,
        |_| Code::InvalidInput,
        || model.with_task_facts(facts),
    )
}

/// Classify a text.
pub(crate) fn classify(
    classifier: &Classifier,
    text: &str,
) -> Result<Classification, ClassifyError> {
    call(
        Component::VeritasClassify,
        Operation::Classify,
        |_| Code::InvalidInput,
        || classifier.classify(text),
    )
}

/// Run a calculation.
pub(crate) fn calc(function: &str, args: &[String]) -> Result<Vec<String>, CalcError> {
    call(
        Component::VeritasCalc,
        Operation::Calc,
        |_| Code::InvalidInput,
        || veritas_calc::call(function, args),
    )
}

/// Search for rules.
pub(crate) fn learn(
    dataset: &Dataset,
    bias: &Bias,
    limits: &SearchLimits,
) -> Result<Report, LearnError> {
    call(
        Component::VeritasLearn,
        Operation::Learn,
        |_| Code::InvalidInput,
        || veritas_learn::learn(dataset, bias, limits),
    )
}
