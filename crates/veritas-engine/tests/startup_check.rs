//! Edits to a copy of the reference constitution that the startup check (`build_model`, `validate`,
//! `check_cells`, the same as `veritas-engine --check`) must refuse. The constitution itself is the
//! operator's and is protected by its manifest; this is what the check adds on top of that.

use std::path::PathBuf;

use veritas_constitution::{Constitution, generate_manifest};
use veritas_engine::{build_model, check_cells, validate};
use veritas_infer::Limits;

/// The reference constitution with `file` rewritten by `edit`, checked as the server checks it at
/// startup. `Ok` when it loads and every check passes, `Err` with what failed.
fn check_edited(file: &str, edit: impl Fn(&str) -> String) -> Result<(), String> {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    let copy = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(&source).unwrap() {
        let entry = entry.unwrap();
        if entry.path().extension().is_some_and(|e| e == "md") {
            let text = std::fs::read_to_string(entry.path()).unwrap();
            let text = if entry.file_name() == file {
                edit(&text)
            } else {
                text
            };
            std::fs::write(copy.path().join(entry.file_name()), text).unwrap();
        }
    }
    let manifest_dir = tempfile::tempdir().unwrap();
    let manifest = manifest_dir.path().join("MANIFEST.sha256");
    std::fs::write(&manifest, generate_manifest(copy.path()).unwrap()).unwrap();
    let constitution = Constitution::load(copy.path(), &manifest).map_err(|e| e.to_string())?;
    let model = build_model(&constitution, Limits::default()).map_err(|e| e.to_string())?;
    let found = validate(&model);
    if !found.is_empty() {
        return Err(format!("{found:?}"));
    }
    check_cells(&model)
        .map(|_| ())
        .map_err(|v| format!("{v:?}"))
}

#[test]
fn the_reference_constitution_passes_the_startup_check() {
    check_edited("EPISTEMIC.md", str::to_owned).unwrap();
}

#[test]
fn an_axis_without_a_starting_state_is_refused() {
    for axis_line in [
        "initial_state(verification, unknown).",
        "initial_state(standing, open).",
        "initial_state(freshness, current).",
    ] {
        let result = check_edited("EPISTEMIC.md", |text| {
            assert!(text.contains(axis_line), "{axis_line}");
            text.replacen(axis_line, "", 1)
        });
        assert!(result.is_err(), "loaded without `{axis_line}`");
    }
}

#[test]
fn an_axis_with_two_starting_states_is_refused() {
    let result = check_edited("EPISTEMIC.md", |text| {
        text.replacen(
            "initial_state(freshness, current).",
            "initial_state(freshness, current).\ninitial_state(freshness, stale).",
            1,
        )
    });
    assert!(
        result.is_err(),
        "two starting states for freshness were accepted"
    );
}

#[test]
fn a_starting_state_outside_the_axis_domain_is_refused() {
    let result = check_edited("EPISTEMIC.md", |text| {
        text.replacen(
            "initial_state(freshness, current).",
            "initial_state(freshness, elsewhere).",
            1,
        )
    });
    assert!(
        result.is_err(),
        "a starting state outside the domain was accepted"
    );
}

/// An action that owes a check and has no evidence for it is missing that check. If the rule that
/// derives this goes, the decision still says `allow_with_checks` but nothing is ever owed, and no
/// hook asks for anything.
#[test]
fn a_constitution_in_which_owed_checks_are_never_missing_is_refused() {
    let rule = "missing_check(A, Check) :- planned_action(A), required_check(A, Check), not check_done(Check).";
    let result = check_edited("VERIFICATION.md", |text| {
        assert!(text.contains(rule), "the rule moved");
        text.replacen(rule, "", 1)
    });
    assert!(
        result.is_err(),
        "loaded although no owed check can be missing"
    );
}
