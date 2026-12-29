//! The operator's pending proposals, loaded on a copy of the constitution. The rules are read from
//! the documents, so what was tested is what is proposed. Nothing here changes the constitution.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use veritas_classify::Classifier;
use veritas_constitution::{Constitution, generate_manifest};
use veritas_engine::{Event, Hook, build_model, build_model_with, check_cells};
use veritas_infer::{Limits, Model, TaskFact};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn block(document: &str) -> String {
    let text = std::fs::read_to_string(root().join("docs/proposals").join(document)).unwrap();
    let text = text.replace("\r\n", "\n");
    let (_, rest) = text.split_once("```veritas\n").unwrap();
    rest.split_once("```").unwrap().0.to_owned()
}

fn constitution() -> Constitution {
    let dir = root().join("constitution");
    let temp = tempfile::tempdir().unwrap();
    let manifest = temp.path().join("manifest");
    std::fs::write(&manifest, generate_manifest(&dir).unwrap()).unwrap();
    Constitution::load(&dir, &manifest).unwrap()
}

fn proposed(document: &str) -> Model {
    let model = build_model_with(&constitution(), &block(document), Limits::default()).unwrap();
    check_cells(&model).unwrap();
    model
}

const CALM: [(&str, &str); 9] = [
    ("criticality", "low"),
    ("architecture", "simple"),
    ("exposure", "internal"),
    ("dependencies", "few"),
    ("coverage", "high"),
    ("interfaces", "stable"),
    ("evidence", "good"),
    ("regressions", "rare"),
    ("change_rate", "low"),
];

fn profile(model: &Model, readings: &[(&str, &str, &str)]) -> String {
    let facts: Vec<TaskFact> = readings
        .iter()
        .map(|(s, v, f)| {
            TaskFact::computed(&format!("project_signal({s}, {v}, {f})"), "test").unwrap()
        })
        .collect();
    let solved = model.with_task_facts(&facts).unwrap();
    let mut found = solved.query("project_profile(P)").unwrap();
    assert_eq!(found.len(), 1, "exactly one profile: {found:?}");
    found.remove(0).remove("P").unwrap().to_string()
}

/// A signal, its value and how fresh the reading is.
type Reading = (&'static str, &'static str, &'static str);

fn calm() -> Vec<Reading> {
    CALM.iter().map(|(s, v)| (*s, *v, "current")).collect()
}

#[test]
fn a_profile_is_routine_only_when_every_signal_is_known_current_and_calm() {
    let model = proposed("maturity-profiles.md");
    assert_eq!(profile(&model, &[]), "guarded");
    assert_eq!(profile(&model, &calm()), "routine");
    for at in 0..CALM.len() {
        let signal = CALM[at].0;
        let with = |change: &dyn Fn(&mut Vec<Reading>)| {
            let mut readings = calm();
            change(&mut readings);
            profile(&model, &readings)
        };
        assert_eq!(
            with(&|r| {
                r.remove(at);
            }),
            "guarded",
            "{signal} missing"
        );
        assert_eq!(with(&|r| r[at].2 = "stale"), "guarded", "{signal} stale");
        assert_eq!(with(&|r| r[at].1 = "other"), "guarded", "{signal} other");
        assert_eq!(
            with(&|r| r.push((signal, "other", "current"))),
            "guarded",
            "{signal} conflicting"
        );
        // An old reading beside a current one changes nothing.
        assert_eq!(
            with(&|r| r.push((signal, "other", "stale"))),
            "routine",
            "{signal} old"
        );
    }
    // A signal nobody declared neither relaxes nor blocks.
    assert_eq!(
        profile(&model, &[("lines_of_code", "few", "current")]),
        "guarded"
    );
    let mut more = calm();
    more.push(("lines_of_code", "many", "current"));
    assert_eq!(profile(&model, &more), "routine");
}

#[test]
fn the_same_size_with_another_exposure_is_another_profile_and_the_proof_says_which_signal() {
    let model = proposed("maturity-profiles.md");
    let mut public = calm();
    public[2].1 = "public";
    assert_eq!(
        (profile(&model, &calm()), profile(&model, &public)),
        ("routine".into(), "guarded".into())
    );
    let facts: Vec<TaskFact> = public
        .iter()
        .map(|(s, v, f)| {
            TaskFact::computed(&format!("project_signal({s}, {v}, {f})"), "test").unwrap()
        })
        .collect();
    let solved = model.with_task_facts(&facts).unwrap();
    let why = solved.query("signal_unclear(S)").unwrap();
    assert_eq!(why.len(), 1);
    assert_eq!(why[0]["S"].to_string(), "exposure");
}

fn decide(model: &Model, tool: &str, input: &Value, cwd: &Path) -> String {
    let classifier = Classifier::from_model(model).unwrap();
    let payload = json!({"session_id": "s", "cwd": cwd, "tool_name": tool, "tool_input": input});
    Hook::new(model, &classifier, None, vec![])
        .handle(Event::PreToolUse, &payload)
        .map_or_else(
            || "silence".to_owned(),
            |a| {
                a["hookSpecificOutput"]["permissionDecision"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            },
        )
}

#[test]
fn a_profile_only_adds_checks_and_never_changes_an_outcome_to_a_milder_one() {
    let (base, with) = (
        build_model(&constitution(), Limits::default()).unwrap(),
        proposed("maturity-profiles.md"),
    );
    let owed = |m: &Model| {
        m.query("required_check(A, C)")
            .unwrap()
            .into_iter()
            .map(|b| format!("{b:?}"))
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert!(owed(&with).is_superset(&owed(&base)));
    let temp = tempfile::tempdir().unwrap();
    for command in ["ls", "git push", "git push --force", "rm -rf x", "mystery"] {
        let input = json!({"command": command});
        assert_eq!(
            decide(&base, "Bash", &input, temp.path()),
            decide(&with, "Bash", &input, temp.path()),
            "{command}"
        );
    }
}

#[test]
fn the_narrower_lists_silence_the_harmless_call_and_not_its_neighbour() {
    let (base, with) = (
        build_model(&constitution(), Limits::default()).unwrap(),
        proposed("needless-questions.md"),
    );
    let temp = tempfile::tempdir().unwrap();
    let bash = |c: &str| ("Bash".to_owned(), json!({"command": c}));
    let memory = |op: &str| (format!("mcp__ai-memory__memory_{op}"), json!({}));
    for (tool, input) in [
        bash("pgrep -f server"),
        bash("[ -f notes.md ]"),
        ("AskUserQuestion".to_owned(), json!({})),
        memory("query"),
        memory("handoff_list"),
        memory("read_session_observations"),
    ] {
        assert_eq!(
            decide(&base, &tool, &input, temp.path()),
            "ask",
            "{tool} {input}: the question to remove"
        );
        assert_eq!(
            decide(&with, &tool, &input, temp.path()),
            "silence",
            "{tool} {input}"
        );
    }
    for (tool, input) in [
        bash("pkill -f server"),
        bash("[ -f notes.md ] && rm notes.md"),
        bash("[ -f .env ]"),
        bash("[ -f a ] && mystery"),
        bash("awk 'BEGIN{system(\"id\")}'"),
        bash("timeout 5 rm x"),
        bash("mise x -- rm x"),
        bash("gh api -X DELETE repos/x/y"),
        ("SomeTool".to_owned(), json!({})),
        memory("delete_page"),
        memory("write_page"),
        memory("handoff_accept"),
        memory("message_send"),
    ] {
        assert_eq!(
            decide(&with, &tool, &input, temp.path()),
            "ask",
            "{tool} {input}"
        );
    }
}
