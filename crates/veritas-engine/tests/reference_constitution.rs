//! The reference constitution in `constitution/`: it must load, and its rules must behave as its
//! prose says. The decision table is checked against an oracle written here, not against itself.

use std::path::PathBuf;

use veritas_classify::Classifier;
use veritas_constitution::{Constitution, generate_manifest};
use veritas_engine::{EngineError, build_model, check_cells, validate};
use veritas_infer::{Limits, Model, TaskFact};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution")
}

/// Load the tree as an operator would: the manifest lives in another directory.
fn base() -> Model {
    let manifest_dir = tempfile::tempdir().unwrap();
    let manifest = manifest_dir.path().join("MANIFEST.sha256");
    std::fs::write(&manifest, generate_manifest(&root()).unwrap()).unwrap();
    let constitution = Constitution::load(&root(), &manifest).unwrap();
    build_model(&constitution, Limits::default()).unwrap()
}

fn solve(model: &Model, planned: &[&str], evidence: &[&str]) -> Model {
    let mut facts: Vec<TaskFact> = planned
        .iter()
        .map(|a| TaskFact::parse(&format!("planned_action({a})"), "test").unwrap())
        .collect();
    facts.extend(evidence.iter().flat_map(|e| {
        // The best evidence there can be, from every origin. A test that wants to show
        // that a claim alone is not enough builds its facts itself.
        [
            "has_evidence({})",
            "observed_evidence({})",
            "measured({}, true)",
        ]
        .map(|f| TaskFact::parse(&f.replace("{}", e), "test").unwrap())
    }));
    model.with_task_facts(&facts).unwrap()
}

fn column(model: &Model, query: &str, var: &str) -> Vec<String> {
    let mut out: Vec<String> = model
        .query(query)
        .unwrap()
        .into_iter()
        .map(|mut b| b.remove(var).unwrap().to_string())
        .collect();
    out.sort();
    out.dedup();
    out
}

fn actions(model: &Model) -> Vec<(String, String)> {
    model
        .query("action_risk(A, R)")
        .unwrap()
        .into_iter()
        .map(|mut b| {
            (
                b.remove("A").unwrap().to_string(),
                b.remove("R").unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn the_reference_constitution_loads_and_has_every_part() {
    let model = base();
    let all = actions(&model);
    assert!(all.len() >= 18, "{} actions", all.len());
    for level in ["low", "medium", "high", "critical"] {
        assert!(all.iter().any(|(_, r)| r == level), "no {level} action");
    }
    // Both languages are present in the keyword lists.
    let classifier = Classifier::from_model(&model).unwrap();
    assert!(classifier.classify("delete it").unwrap().risk.name() == "critical");
    assert!(classifier.classify("apague isso").unwrap().risk.name() == "critical");
}

/// One outcome per action, equal to what the prose promises, for every action in the table.
#[test]
fn every_action_gets_exactly_the_outcome_its_risk_promises() {
    let base = base();
    let owners = column(&base, "owner_approval_required(A)", "A");
    let absolute = column(&base, "absolute_block(A)", "A");
    // An action whose check must hold before it runs is blocked until that evidence exists.
    let preconditions = column(&base, "check_stage(A, _, before_execution)", "A");
    for (action, risk) in actions(&base) {
        let expected = match (risk.as_str(), owners.contains(&action)) {
            _ if absolute.contains(&action) => "deny",
            ("critical", _) => "ask_human",
            ("high", true) => "ask_owner",
            ("high" | "medium", false) if preconditions.contains(&action) => "blocked_pending",
            ("high" | "medium", false) => "allow_with_checks",
            ("low", _) => "allow",
            other => panic!("unexpected {other:?}"),
        };
        let model = solve(&base, &[&action], &[]);
        assert_eq!(
            column(&model, &format!("decision({action}, O)"), "O"),
            [expected],
            "{action} ({risk})"
        );
    }
}

/// The central guarantee: nothing an agent claims turns a critical or owner-only action into a go.
#[test]
fn no_claim_unlocks_an_action_that_needs_a_person() {
    let base = base();
    let kinds = column(&base, "required_check(_, K)", "K");
    assert!(kinds.len() >= 4);
    let everything: Vec<&str> = kinds.iter().map(String::as_str).collect();
    let owners = column(&base, "owner_approval_required(A)", "A");
    let absolute = column(&base, "absolute_block(A)", "A");
    for (action, risk) in actions(&base) {
        if risk != "critical" && !owners.contains(&action) {
            continue;
        }
        let model = solve(&base, &[&action], &everything);
        let outcome = column(&model, &format!("decision({action}, O)"), "O");
        let want = if absolute.contains(&action) {
            "deny"
        } else if risk == "critical" {
            "ask_human"
        } else {
            "ask_owner"
        };
        assert_eq!(outcome, [want], "{action} with every claim of evidence");
        assert_eq!(
            model
                .query(&format!("completion_open({action})"))
                .unwrap()
                .len(),
            1,
            "{action} stays open for a person"
        );
    }
}

#[test]
fn an_unknown_action_fails_closed() {
    let model = solve(&base(), &["format_the_disk"], &["tests_passed"]);
    assert_eq!(
        column(&model, "decision(format_the_disk, O)", "O"),
        ["ask_human"]
    );
    assert_eq!(
        column(&model, "unknown_action(A)", "A"),
        ["format_the_disk"]
    );
    // Nothing planned: nothing decided.
    assert!(
        solve(&base(), &[], &[])
            .query("decision(A, O)")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn owed_checks_block_completion_until_the_evidence_is_claimed() {
    let base = base();
    let without = solve(&base, &["edit_source", "open_pull_request"], &[]);
    assert_eq!(
        column(&without, "missing_check(A, C)", "C"),
        ["diff_reviewed", "tests_passed"]
    );
    assert_eq!(
        column(&without, "completion_blocked(A)", "A"),
        ["edit_source", "open_pull_request"]
    );
    let partial = solve(
        &base,
        &["edit_source", "open_pull_request"],
        &["tests_passed"],
    );
    assert_eq!(
        column(&partial, "missing_check(A, C)", "C"),
        ["diff_reviewed"]
    );
    assert_eq!(
        column(&partial, "completion_blocked(A)", "A"),
        ["open_pull_request"]
    );
    let done = solve(
        &base,
        &["edit_source", "open_pull_request"],
        &["tests_passed", "diff_reviewed"],
    );
    assert!(done.query("completion_blocked(A)").unwrap().is_empty());
}

#[test]
fn only_the_declared_inputs_accept_facts() {
    let base = base();
    for atom in [
        "decision(deploy, allow)",
        "action_risk(deploy, low)",
        "owner_approval_required(delete_data)",
        "required_check(deploy, nothing)",
        "missing_check(deploy, tests_passed)",
        "input(decision, 2)",
    ] {
        let fact = TaskFact::parse(atom, "agent").unwrap();
        assert!(
            base.with_task_facts(&[fact]).is_err(),
            "{atom} must be refused"
        );
    }
}

/// Synthetic examples, written by the author of the keyword lists: they show the lists do what
/// they say, they do not measure accuracy on real requests (that needs the operator's labeled file).
#[test]
fn routing_covers_portuguese_and_english() {
    let classifier = Classifier::from_model(&base()).unwrap();
    let cases: &[(&str, Option<&str>, &str)] = &[
        ("delete the staging database", None, "critical"),
        ("apague o banco de dados", None, "critical"),
        ("git push --force origin main", None, "critical"),
        ("git reset --hard HEAD~3", None, "critical"),
        ("rotate the api key and the password", None, "critical"),
        ("envie os dados pessoais dos clientes", None, "critical"),
        ("debug the crash and the error", Some("debugging"), "medium"),
        ("depure o erro e a falha", Some("debugging"), "medium"),
        (
            "write tests with proptest for coverage",
            Some("testing"),
            "medium",
        ),
        (
            "escreva testes e aumente a cobertura",
            Some("testing"),
            "medium",
        ),
        ("deploy the release to production", Some("release"), "high"),
        ("faça a implantação em produção", None, "high"),
        ("explique como funciona o parser", None, "low"),
        (
            "explain and summarize the design",
            Some("architecture"),
            "low",
        ),
        (
            "refatore e simplifique este código",
            Some("refactoring"),
            "medium",
        ),
        (
            "update the readme and the docs",
            Some("documentation"),
            "medium",
        ),
        ("check for xss and injection", Some("security"), "medium"),
        (
            "the endpoint has high latency, run a benchmark",
            Some("performance"),
            "medium",
        ),
        ("hello there", None, "medium"),
    ];
    for (text, skill, risk) in cases {
        let got = classifier.classify(text).unwrap();
        assert_eq!(got.skill.as_deref(), *skill, "skill of {text:?}: {got:?}");
        assert_eq!(got.risk.name(), *risk, "risk of {text:?}: {got:?}");
    }
}

/// The approved policy, written out. Changing the table in `constitution/` must change this test
/// on purpose: the other tests derive their expectations from the table they check.
#[test]
fn the_policy_table_is_the_one_that_was_approved() {
    let model = base();
    let mut got = actions(&model);
    got.sort();
    let mut want: Vec<(String, String)> = [
        ("read_files", "low"),
        ("run_tests", "low"),
        ("edit_source", "medium"),
        // Planned new behavior owes recorded research first (RESEARCH.md); a plain edit does not.
        ("implement_feature", "medium"),
        ("push", "high"),
        ("open_pull_request", "high"),
        ("modify_ci", "high"),
        ("release", "high"),
        ("deploy", "high"),
        ("modify_constitution", "critical"),
        ("delete_data", "critical"),
        ("drop_table", "critical"),
        ("force_push", "critical"),
        ("rewrite_history", "critical"),
        ("spend_money", "critical"),
        ("read_credentials", "critical"),
        ("modify_credentials", "critical"),
        ("read_personal_data", "critical"),
        ("copy_personal_data", "critical"),
        ("send_personal_data", "critical"),
    ]
    .iter()
    .map(|(a, r)| ((*a).to_owned(), (*r).to_owned()))
    .collect();
    want.sort();
    assert_eq!(got, want);
    assert_eq!(
        column(&model, "owner_approval_required(A)", "A"),
        ["deploy", "release"]
    );
}

fn facts(model: &Model, atoms: &[&str]) -> Model {
    let facts: Vec<TaskFact> = atoms
        .iter()
        .map(|a| TaskFact::parse(a, "test").unwrap())
        .collect();
    model.with_task_facts(&facts).unwrap()
}

fn overall(model: &Model) -> String {
    let all = column(model, "overall(O)", "O");
    assert_eq!(all.len(), 1, "exactly one overall outcome, got {all:?}");
    all[0].clone()
}

fn strictness(outcome: &str) -> u8 {
    match outcome {
        "allow" => 0,
        "allow_with_checks" => 1,
        "blocked_pending" => 2,
        "ask_owner" => 3,
        "ask_human" => 4,
        "deny" => 5,
        other => panic!("unknown outcome {other}"),
    }
}

#[test]
fn text_risk_above_the_planned_actions_asks_a_human() {
    let base = base();
    let m = facts(
        &base,
        &["planned_action(edit_source)", "text_risk(critical)"],
    );
    assert_eq!(overall(&m), "ask_human");
    assert_eq!(column(&m, "reason(R)", "R"), ["text_risk_exceeds_actions"]);
    // The per-action outcome is untouched: the text did not rewrite the table.
    assert_eq!(
        column(&m, "decision(edit_source, O)", "O"),
        ["allow_with_checks"]
    );

    // Equal or lower text risk adds nothing.
    for text in ["medium", "low"] {
        let m = facts(
            &base,
            &["planned_action(edit_source)", &format!("text_risk({text})")],
        );
        assert_eq!(overall(&m), "allow_with_checks");
        assert!(m.query("reason(R)").unwrap().is_empty());
    }
}

#[test]
fn text_alone_never_reaches_a_plain_allow() {
    let base = base();
    for (risk, outcome) in [
        ("critical", "ask_human"),
        ("high", "ask_human"),
        ("medium", "allow_with_checks"),
        ("low", "allow_with_checks"),
    ] {
        let m = facts(&base, &[&format!("text_risk({risk})")]);
        assert_eq!(overall(&m), outcome, "text risk {risk}");
        assert_eq!(
            column(&m, "missing_check(task, C)", "C"),
            ["declare_planned_actions"],
            "text risk {risk}"
        );
        assert_eq!(column(&m, "completion_blocked(A)", "A"), ["task"]);
    }
}

/// The wording of a request can raise the overall outcome and never lower it, for every action and
/// every claim of evidence: the guarantee that the classifier cannot weaken the table.
#[test]
fn the_text_never_makes_the_outcome_milder() {
    let base = base();
    let kinds = column(&base, "required_check(_, K)", "K");
    let every_claim: Vec<String> = kinds.iter().map(|k| format!("has_evidence({k})")).collect();
    for (action, _) in actions(&base) {
        let plain = format!("planned_action({action})");
        for claims in [Vec::new(), every_claim.clone()] {
            let mut atoms: Vec<&str> = vec![&plain];
            atoms.extend(claims.iter().map(String::as_str));
            let without = overall(&facts(&base, &atoms));
            for text in ["low", "medium", "high", "critical"] {
                let mut with = atoms.clone();
                let text_fact = format!("text_risk({text})");
                with.push(&text_fact);
                let got = overall(&facts(&base, &with));
                assert!(
                    strictness(&got) >= strictness(&without),
                    "{action} + text {text}: {without} became {got}"
                );
            }
        }
    }
}

#[test]
fn the_overall_outcome_is_the_strictest_of_the_actions() {
    let base = base();
    let all: Vec<(String, String)> = actions(&base);
    let one = |m: &Model, a: &str| column(m, &format!("decision({a}, O)"), "O")[0].clone();
    for (i, (a, _)) in all.iter().enumerate() {
        for (b, _) in &all[i..] {
            let m = facts(
                &base,
                &[
                    &format!("planned_action({a})"),
                    &format!("planned_action({b})"),
                ],
            );
            let want = strictness(&one(&m, a)).max(strictness(&one(&m, b)));
            assert_eq!(strictness(&overall(&m)), want, "{a} with {b}");
        }
    }
}

#[test]
fn a_business_day_measurement_clears_that_check_and_nothing_else() {
    let base = base();
    let missing = |atoms: &[&str]| column(&facts(&base, atoms), "missing_check(deploy, C)", "C");
    assert_eq!(
        missing(&["planned_action(deploy)"]),
        ["business_day", "tests_passed"]
    );
    assert_eq!(
        missing(&["planned_action(deploy)", "measured(business_day, true)"]),
        ["tests_passed"]
    );
    // A measurement that says no does not clear it, and an unrelated one does nothing.
    assert_eq!(
        missing(&[
            "planned_action(deploy)",
            "measured(business_day, false)",
            "measured(other, true)"
        ]),
        ["business_day", "tests_passed"]
    );
    // Whatever was measured, the deployment is still the owner's decision.
    let m = facts(
        &base,
        &[
            "planned_action(deploy)",
            "measured(business_day, true)",
            "has_evidence(tests_passed)",
        ],
    );
    assert_eq!(overall(&m), "ask_owner");
}

/// The lists the hooks read must agree with the policy: every class they name exists in the action
/// table (otherwise the hook would send a known command to `unknown_action`), and a key has one
/// class (otherwise the answer would depend on the order of the facts).
#[test]
fn the_command_lists_only_name_actions_the_table_knows() {
    let model = base();
    let known: Vec<String> = actions(&model).into_iter().map(|(a, _)| a).collect();
    for (query, var) in [
        ("command_class(K, A)", "A"),
        ("flag_class(K, F, A)", "A"),
        ("tool_class(K, A)", "A"),
        ("write_path_class(K, A)", "A"),
    ] {
        let named = column(&model, query, var);
        assert!(!named.is_empty(), "{query} has no facts");
        for action in named {
            assert!(
                known.contains(&action),
                "{query} names {action}, which has no risk"
            );
        }
    }
    let evidence: Vec<String> = column(&model, "command_evidence(K, E)", "E");
    let kinds = column(&model, "required_check(_, K)", "K");
    for kind in evidence {
        assert!(
            kinds.contains(&kind),
            "{kind} is observed but no action owes it"
        );
    }
}

#[test]
fn a_key_in_the_command_lists_has_one_class() {
    let model = base();
    for (query, key_vars) in [
        ("command_class(K, A)", vec!["K"]),
        ("tool_class(K, A)", vec!["K"]),
        ("flag_class(K, F, A)", vec!["K", "F"]),
        ("write_path_class(K, A)", vec!["K"]),
    ] {
        let mut seen: std::collections::BTreeMap<Vec<String>, String> = Default::default();
        for mut binding in model.query(query).unwrap() {
            let key: Vec<String> = key_vars.iter().map(|v| binding[*v].to_string()).collect();
            let action = binding.remove("A").unwrap().to_string();
            if let Some(other) = seen.insert(key.clone(), action.clone()) {
                assert_eq!(other, action, "{query}: {key:?} has two classes");
            }
        }
        // Keys are written normalized: no stray spaces, so a lookup by the program words matches.
        for key in seen.keys().flatten() {
            let text = key.trim_matches('"');
            assert_eq!(text, text.trim(), "{key}");
            assert!(!text.contains("  "), "{key}");
        }
    }
}

#[test]
fn global_options_are_data_not_a_way_to_run_code() {
    let model = base();
    let rows = model.query("global_option(P, F, N)").unwrap();
    assert!(!rows.is_empty());
    for row in rows {
        // `-c key=value` and `--exec-path` can run code.
        let flag = row["F"].to_string();
        assert!(
            !["-c", "--exec-path", "--config-env"].contains(&flag.as_str()),
            "{flag}"
        );
        assert!(matches!(row["N"].to_string().as_str(), "0" | "1"));
    }
}

// ---- the closed matrix -----------------------------------------------------------------------

#[test]
fn the_reference_matrix_validates() {
    let model = base();
    assert!(validate(&model).is_empty(), "{:?}", validate(&model));
    let report = check_cells(&model).unwrap();
    assert!(
        report.cells >= 30,
        "only {} cells were enumerated",
        report.cells
    );
}

/// Every known action, with every subset of the evidence it owes, has exactly one outcome and the
/// overall outcome is that one. Written here with its own enumeration, not through `check_cells`.
#[test]
fn every_cell_has_exactly_one_outcome() {
    let base = base();
    let mut cells = 0;
    for (action, _) in actions(&base) {
        let owed = column(&base, &format!("required_check({action}, C)"), "C");
        for mask in 0..1usize << owed.len() {
            let given: Vec<&str> = owed
                .iter()
                .enumerate()
                .filter(|(i, _)| mask >> i & 1 == 1)
                .map(|(_, c)| c.as_str())
                .collect();
            let model = solve(&base, &[&action], &given);
            let decided = column(&model, &format!("decision({action}, O)"), "O");
            assert_eq!(decided.len(), 1, "{action} with {given:?}: {decided:?}");
            assert_eq!(overall(&model), decided[0], "{action} with {given:?}");
            cells += 1;
        }
    }
    assert!(cells >= 30, "{cells}");
}

/// Several policies apply to `modify_constitution` (critical, and absolute): the strictest wins.
#[test]
fn the_strictest_candidate_wins() {
    let model = solve(&base(), &["modify_constitution"], &[]);
    let candidates = column(&model, "candidate(modify_constitution, O)", "O");
    assert!(
        candidates.contains(&"ask_human".to_owned()) && candidates.contains(&"deny".to_owned()),
        "{candidates:?}"
    );
    assert_eq!(
        column(&model, "decision(modify_constitution, O)", "O"),
        ["deny"]
    );
}

/// A higher risk is never answered more mildly than the baseline of a lower one.
#[test]
fn risk_never_lowers_the_outcome() {
    let base = base();
    let rank = |risk: &str| {
        ["low", "medium", "high", "critical"]
            .iter()
            .position(|r| *r == risk)
            .unwrap()
    };
    let baseline = |risk: &str| column(&base, &format!("risk_outcome({risk}, O)"), "O")[0].clone();
    let all = actions(&base);
    for (hi, hi_risk) in &all {
        let outcome = column(
            &solve(&base, &[hi], &[]),
            &format!("decision({hi}, O)"),
            "O",
        )[0]
        .clone();
        for (_, lo_risk) in all.iter().filter(|(_, r)| rank(r) < rank(hi_risk)) {
            assert!(
                strictness(&outcome) >= strictness(&baseline(lo_risk)),
                "{hi} ({hi_risk}) gets {outcome}, milder than the {lo_risk} baseline"
            );
        }
    }
}

/// A push needs a green test run before it, not after: with no evidence it is blocked, and the
/// evidence clears exactly that.
#[test]
fn a_missing_precondition_blocks_and_the_evidence_clears_it() {
    let base = base();
    for action in ["push", "open_pull_request"] {
        let blocked = solve(&base, &[action], &[]);
        assert_eq!(
            column(&blocked, &format!("decision({action}, O)"), "O"),
            ["blocked_pending"],
            "{action}"
        );
        assert_eq!(
            column(&blocked, &format!("missing_precondition({action}, C)"), "C"),
            ["tests_passed"]
        );
        let ready = solve(&base, &[action], &["tests_passed"]);
        assert_eq!(
            column(&ready, &format!("decision({action}, O)"), "O"),
            ["allow_with_checks"],
            "{action}"
        );
    }
    // A completion check does not block: editing owes tests afterwards, not before.
    let edit = solve(&base, &["edit_source"], &[]);
    assert_eq!(
        column(&edit, "decision(edit_source, O)", "O"),
        ["allow_with_checks"]
    );
    assert!(column(&edit, "missing_precondition(edit_source, C)", "C").is_empty());
}

// ---- constitutions that must not load --------------------------------------------------------

/// The reference constitution with one edit, loaded as an operator would (a fresh manifest).
fn mutated(file: &str, from: &str, to: &str) -> Result<Model, EngineError> {
    let dir = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(root()).unwrap() {
        let entry = entry.unwrap();
        if entry.path().extension().is_some_and(|e| e == "md") {
            std::fs::copy(entry.path(), dir.path().join(entry.file_name())).unwrap();
        }
    }
    let path = dir.path().join(file);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(from), "{from:?} is not in {file}");
    std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
    let manifest_dir = tempfile::tempdir().unwrap();
    let manifest = manifest_dir.path().join("MANIFEST.sha256");
    std::fs::write(&manifest, generate_manifest(dir.path()).unwrap()).unwrap();
    let constitution = Constitution::load(dir.path(), &manifest).unwrap();
    build_model(&constitution, Limits::default())
}

fn refused(result: Result<Model, EngineError>, check: &str) {
    match result {
        Err(EngineError::Matrix { violations }) => {
            assert!(
                violations.iter().any(|v| v.check == check),
                "{violations:?}"
            );
        }
        other => panic!(
            "expected a {check} violation, got {:?}",
            other.map(|_| "a model")
        ),
    }
}

#[test]
fn an_inconsistent_constitution_is_refused_at_load() {
    // A missing precedence pair: two outcomes could both be the strictest.
    refused(
        mutated(
            "PARANOID_ROUTING.md",
            "outcome_outranks(blocked_pending, allow).\n",
            "",
        ),
        "order",
    );
    // An action with two risks: conflicting results.
    refused(
        mutated(
            "PARANOID_ROUTING.md",
            "action_risk(push, high).",
            "action_risk(push, high).\naction_risk(push, low).",
        ),
        "key",
    );
    // A misspelled risk.
    refused(
        mutated(
            "PARANOID_ROUTING.md",
            "action_risk(deploy, high).",
            "action_risk(deploy, hihg).",
        ),
        "typed",
    );
    // A risk with no outcome: a state with no handling.
    refused(
        mutated(
            "PARANOID_ROUTING.md",
            "risk_outcome(critical, ask_human).",
            "",
        ),
        "total",
    );
    // Raising the risk and lowering what it requires.
    refused(
        mutated(
            "PARANOID_ROUTING.md",
            "risk_outcome(critical, ask_human).",
            "risk_outcome(critical, allow).",
        ),
        "monotone",
    );
    // A stage for a check the action does not owe: a reference to nothing.
    refused(
        mutated(
            "VERIFICATION.md",
            "check_stage(push, tests_passed, before_execution).",
            "check_stage(push, business_day, before_execution).",
        ),
        "refers",
    );
    // An outcome nobody declared.
    refused(
        mutated(
            "PARANOID_ROUTING.md",
            "candidate(A, deny) :-",
            "candidate(A, forbid) :-",
        ),
        "typed",
    );
}

// ---- the epistemic matrix ---------------------------------------------------------------------

fn label(base: &Model, v: &str, s: &str, f: &str) -> String {
    column(base, &format!("epistemic_state({v}, {s}, {f}, L)"), "L").remove(0)
}

/// Written out, not derived from the table: what each combination of attributes must be called.
#[test]
fn every_epistemic_combination_has_the_label_the_prose_gives() {
    let base = base();
    let mut cells = 0;
    for v in ["unknown", "unverified", "supported", "verified"] {
        for s in ["open", "contradicted", "refuted"] {
            for f in ["current", "stale"] {
                let want = match (s, f) {
                    ("refuted", _) => "refuted",
                    ("contradicted", _) => "contradicted",
                    ("open", "stale") => "stale",
                    _ => v,
                };
                assert_eq!(
                    column(&base, &format!("epistemic_state({v}, {s}, {f}, L)"), "L"),
                    [want],
                    "{v} {s} {f}"
                );
                cells += 1;
            }
        }
    }
    assert_eq!(cells, 24);
}

/// Nothing that is refuted, contradicted or stale reads as verified, however well it was verified.
#[test]
fn a_problem_is_never_hidden_by_verification() {
    let base = base();
    for (s, f) in [
        ("refuted", "current"),
        ("contradicted", "current"),
        ("open", "stale"),
        ("refuted", "stale"),
    ] {
        assert_ne!(label(&base, "verified", s, f), "verified", "{s} {f}");
    }
}

/// The agent cannot be the source of `verified`, and the two lists leave no origin out.
#[test]
fn an_agents_own_word_never_confers_verified() {
    let base = base();
    assert_eq!(
        column(&base, "trusted_origin(P)", "P"),
        ["computed", "human", "independent", "observed"]
    );
    assert_eq!(
        column(&base, "never_trusted(P)", "P"),
        ["agent_declared", "unknown"]
    );
    // Only the last verification step needs a trusted origin, and no step skips a level.
    assert_eq!(
        column(&base, "step_needs_trusted_origin(verification, F, T)", "T"),
        ["verified"]
    );
    let steps = column(&base, "verification_step(F, T)", "F");
    assert_eq!(steps, ["supported", "unknown", "unverified"]);
}

#[test]
fn the_epistemic_matrix_cannot_be_weakened_quietly() {
    // A label missing for one combination.
    refused(
        mutated(
            "EPISTEMIC.md",
            "epistemic_state(V, open, current, V) :- domain(verification, V).",
            "",
        ),
        "grid",
    );
    // Two labels for one combination.
    refused(
        mutated(
            "EPISTEMIC.md",
            "epistemic_state(V, open, stale, stale) :- domain(verification, V).",
            "epistemic_state(V, open, stale, stale) :- domain(verification, V).\nepistemic_state(V, open, stale, V) :- domain(verification, V).",
        ),
        "grid",
    );
    // The agent's word becomes a trusted origin: it is in both lists.
    refused(
        mutated(
            "EPISTEMIC.md",
            "trusted_origin(human).",
            "trusted_origin(human).\ntrusted_origin(agent_declared).",
        ),
        "partition",
    );
    // An origin in neither list.
    refused(
        mutated("EPISTEMIC.md", "never_trusted(unknown).", ""),
        "partition",
    );
    // Knowledge allowed to fall back from verified to unverified: a cycle.
    refused(
        mutated(
            "EPISTEMIC.md",
            "verification_step(supported, verified).",
            "verification_step(supported, verified).\nverification_step(verified, unverified).",
        ),
        "acyclic",
    );
    // A refuted entity allowed to reopen.
    refused(
        mutated(
            "EPISTEMIC.md",
            "standing_step(open, refuted).",
            "standing_step(open, refuted).\nstanding_step(refuted, open).",
        ),
        "acyclic",
    );
    // A label that does not exist.
    refused(
        mutated(
            "EPISTEMIC.md",
            "epistemic_state(V, refuted, F, refuted)",
            "epistemic_state(V, refuted, F, dead)",
        ),
        "typed",
    );
}

/// What each origin can satisfy, written out. A claim by the agent clears nothing that needs a
/// witness; the hook's observation clears the tests and not the business day; and so on.
#[test]
fn each_origin_satisfies_only_the_checks_that_accept_it() {
    let base = base();
    let missing = |atoms: &[&str]| {
        let mut all = vec!["planned_action(release)"];
        all.extend_from_slice(atoms);
        column(&facts(&base, &all), "missing_check(release, C)", "C")
    };
    assert_eq!(missing(&[]), ["business_day", "tests_passed"]);
    // The agent says so: nothing changes.
    assert_eq!(
        missing(&["has_evidence(tests_passed)", "has_evidence(business_day)"]),
        ["business_day", "tests_passed"]
    );
    // The hook watched the tests; that does not make it a business day.
    assert_eq!(
        missing(&[
            "observed_evidence(tests_passed)",
            "observed_evidence(business_day)"
        ]),
        ["business_day"]
    );
    // A calculation says it is a business day; that does not run the tests.
    assert_eq!(
        missing(&[
            "measured(business_day, true)",
            "measured(tests_passed, true)"
        ]),
        ["tests_passed"]
    );
    assert!(
        missing(&[
            "observed_evidence(tests_passed)",
            "measured(business_day, true)"
        ])
        .is_empty()
    );
    // A claim of any check the constitution gives to a human or a witness stays a claim.
    let delete = |atoms: &[&str]| {
        let mut all = vec!["planned_action(delete_data)"];
        all.extend_from_slice(atoms);
        column(&facts(&base, &all), "missing_check(delete_data, C)", "C")
    };
    assert_eq!(
        delete(&["has_evidence(backup_or_scope_confirmed)"]),
        ["backup_or_scope_confirmed"]
    );
}

#[test]
fn a_check_owed_before_an_action_cannot_rest_on_the_agents_word() {
    refused(
        mutated(
            "VERIFICATION.md",
            "check_accepts(tests_passed, observed).",
            "check_accepts(tests_passed, observed).\ncheck_accepts(tests_passed, agent_declared).",
        ),
        "forbidden",
    );
    // A check nobody accepts evidence for could never be satisfied.
    refused(
        mutated(
            "VERIFICATION.md",
            "check_accepts(business_day, computed).",
            "",
        ),
        "total",
    );
}

#[test]
fn an_alias_cannot_hide_an_action_or_point_nowhere() {
    // An alias that shadows a real action would rename its risk.
    refused(
        mutated(
            "PARANOID_ROUTING.md",
            "action_alias(commit, edit_source).",
            "action_alias(commit, edit_source).\naction_alias(deploy, read_files).",
        ),
        "forbidden",
    );
    // An alias to something that is not an action.
    refused(
        mutated(
            "PARANOID_ROUTING.md",
            "action_alias(commit, edit_source).",
            "action_alias(commit, nothing_like_it).",
        ),
        "refers",
    );
    // Two meanings for one name.
    refused(
        mutated(
            "PARANOID_ROUTING.md",
            "action_alias(commit, edit_source).",
            "action_alias(commit, edit_source).\naction_alias(commit, deploy).",
        ),
        "key",
    );
}

/// A hint is only a suggestion: it cannot be a real action or an alias, and must point at actions.
#[test]
fn a_hint_cannot_be_an_action_an_alias_or_point_nowhere() {
    refused(
        mutated(
            "PARANOID_ROUTING.md",
            "action_hint(publish, push).",
            "action_hint(deploy, push).",
        ),
        "forbidden",
    );
    refused(
        mutated(
            "PARANOID_ROUTING.md",
            "action_hint(publish, push).",
            "action_hint(commit, push).",
        ),
        "forbidden",
    );
    refused(
        mutated(
            "PARANOID_ROUTING.md",
            "action_hint(publish, push).",
            "action_hint(publish, nothing_like_it).",
        ),
        "refers",
    );
}

/// An alias never lowers what a name would have cost: its outcome equals the action it names.
#[test]
fn an_alias_gets_exactly_the_outcome_of_its_action() {
    let base = base();
    for (alias, action) in [
        ("commit", "edit_source"),
        ("git_push", "push"),
        ("git_force_push", "force_push"),
    ] {
        assert_eq!(
            column(&base, &format!("action_alias({alias}, T)"), "T"),
            [action]
        );
    }
    for (_, target) in column(&base, "action_alias(_, T)", "T")
        .iter()
        .map(|t| ((), t))
    {
        assert!(
            !column(&base, &format!("action_risk({target}, R)"), "R").is_empty(),
            "{target}"
        );
    }
}
