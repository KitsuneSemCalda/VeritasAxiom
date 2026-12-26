//! Knowledge to inference to knowledge, over the real binary and a store that survives restarts:
//! statements, admissibility, derivation under the constitution's rules, an independently checked
//! proof, conclusions kept with their justifications, and what happens when a premise is lost.

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use std::ffi::OsString;
use std::path::PathBuf;

use common::Server;
use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");

struct Site {
    _manifest: tempfile::TempDir,
    store: tempfile::TempDir,
    constitution: PathBuf,
}

impl Site {
    fn new() -> Self {
        let constitution = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
        Self::with(constitution)
    }

    fn with(constitution: PathBuf) -> Self {
        Self {
            _manifest: tempfile::tempdir().unwrap(),
            store: tempfile::tempdir().unwrap(),
            constitution,
        }
    }

    fn args(&self) -> Vec<OsString> {
        let manifest = self._manifest.path().join("MANIFEST.sha256");
        std::fs::write(
            &manifest,
            veritas_constitution::generate_manifest(&self.constitution).unwrap(),
        )
        .unwrap();
        vec![
            "--constitution".into(),
            self.constitution.clone().into(),
            "--manifest".into(),
            manifest.into(),
            "--epistemic".into(),
            self.store.path().into(),
        ]
    }

    fn server(&self) -> Server {
        Server::start(EXE, &self.args())
    }
}

fn call(server: &mut Server, arguments: Value) -> Value {
    let out = server.tool("knowledge", arguments);
    assert!(out.is_ok(), "{}", out.text());
    out.json()
}

fn refused(server: &mut Server, arguments: Value) -> String {
    match server.tool("knowledge", arguments) {
        common::Outcome::Ok(text) => panic!("expected a refusal, got {text}"),
        common::Outcome::ToolError(text) | common::Outcome::Rpc(text) => text,
    }
}

/// A premise: declared with its statement and given evidence, so it is `supported`.
fn premise(server: &mut Server, entity: &str, statement: &str) {
    call(
        server,
        json!({"op": "declare", "entity": entity, "kind": "claim", "statement": statement}),
    );
    let proof = format!("ev-{entity}");
    call(
        server,
        json!({"op": "declare", "entity": proof, "kind": "evidence"}),
    );
    for (to, evidence) in [("unverified", json!([])), ("supported", json!([proof]))] {
        call(
            server,
            json!({"op": "step", "entity": entity, "kind": "claim", "axis": "verification",
                   "to": to, "rule": "reading", "evidence": evidence, "justification": "read it"}),
        );
    }
}

fn derive(server: &mut Server, query: &str) -> Value {
    call(server, json!({"op": "derive", "query": query}))
}

fn facts(answer: &Value) -> Vec<String> {
    let mut out: Vec<String> = answer["derived"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["fact"].as_str().unwrap().to_owned())
        .collect();
    out.sort();
    out
}

fn chain(server: &mut Server) {
    premise(server, "p-changed", "changed(a)");
    premise(server, "p-b-on-a", "depends_on(b, a)");
    premise(server, "p-c-on-b", "depends_on(c, b)");
}

#[test]
fn a_conclusion_is_derived_checked_kept_and_found_by_the_next_session() {
    let site = Site::new();
    let mut server = site.server();
    chain(&mut server);
    let answer = derive(&mut server, "affected(X)");
    assert_eq!(
        facts(&answer),
        ["affected(a)", "affected(b)", "affected(c)"]
    );
    let c = answer["derived"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["fact"] == "affected(c)")
        .unwrap();
    assert_eq!(c["proof_checked"], true);
    assert_eq!(c["new"], true);
    assert_eq!(c["premises"], json!(["p-b-on-a", "p-c-on-b", "p-changed"]));
    let entity = c["entity"].as_str().unwrap().to_owned();
    drop(server);

    // Another session, no premises restated.
    let mut next = site.server();
    let state = call(&mut next, json!({"op": "state", "entity": entity}));
    assert_eq!(state["statement"], "affected(c)");
    assert_eq!(state["kind"], "conclusion");
    assert_eq!(state["support"], "valid");
    assert_eq!(state["label"], "supported");
    assert_eq!(state["history"][0]["origin"], "computed");
    let why = &state["justifications"][0];
    assert_eq!(
        why["premises"],
        json!(["p-b-on-a", "p-c-on-b", "p-changed"])
    );
    assert!(why["rule"].as_str().unwrap().starts_with("datalog@"));
    let listed = call(&mut next, json!({"op": "premises"}));
    let kept: Vec<&str> = listed["retained_conclusions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["statement"].as_str().unwrap())
        .collect();
    assert!(kept.contains(&"affected(c)"), "{listed}");
    // Asking again finds the same conclusions and keeps them, not duplicates.
    let again = derive(&mut next, "affected(c)");
    assert_eq!(again["derived"][0]["new"], false);
    assert_eq!(again["derived"][0]["entity"], entity.as_str());
    // A new premise extends what follows without restating the old ones.
    premise(&mut next, "p-d-on-c", "depends_on(d, c)");
    assert!(facts(&derive(&mut next, "affected(X)")).contains(&"affected(d)".to_owned()));
}

#[test]
fn losing_a_premise_loses_the_conclusion_it_alone_supported() {
    let site = Site::new();
    let mut server = site.server();
    chain(&mut server);
    derive(&mut server, "affected(X)");
    let stale = json!({"op": "step", "entity": "p-b-on-a", "kind": "claim", "axis": "freshness",
        "to": "stale", "rule": "file_changed", "evidence": ["tree-2"], "justification": "edited"});
    call(&mut server, stale);
    call(&mut server, json!({"op": "maintain"}));
    let owed = call(&mut server, json!({"op": "owed"}));
    let to_revalidate = owed["revalidate"].to_string();
    assert!(
        to_revalidate.contains("p-b-on-a") && to_revalidate.contains("d:"),
        "{owed}"
    );
    // The lost conclusion is no longer a premise, and deriving no longer finds it.
    let after = derive(&mut server, "affected(X)");
    assert_eq!(facts(&after), ["affected(a)"]);
    assert!(
        after["excluded"].to_string().contains("stale"),
        "the stale premise is reported: {after}"
    );
}

#[test]
fn a_conclusion_with_another_way_to_hold_survives_the_loss_of_one_premise() {
    let site = Site::new();
    let mut server = site.server();
    chain(&mut server);
    premise(&mut server, "p-changed-z", "changed(z)");
    premise(&mut server, "p-c-on-z", "depends_on(c, z)");
    let answer = derive(&mut server, "affected(c)");
    let c = &answer["derived"][0];
    assert_eq!(c["alternatives"].as_array().unwrap().len(), 1, "{answer}");
    let entity = c["entity"].as_str().unwrap().to_owned();
    let state = call(&mut server, json!({"op": "state", "entity": entity}));
    assert_eq!(state["justifications"].as_array().unwrap().len(), 2);

    // Lose the first path: the conclusion stands, the intermediate fact does not.
    call(
        &mut server,
        json!({"op": "step", "entity": "p-b-on-a", "kind": "claim", "axis": "freshness",
               "to": "stale", "rule": "file_changed", "evidence": ["t"], "justification": "edited"}),
    );
    call(&mut server, json!({"op": "maintain"}));
    let state = call(&mut server, json!({"op": "state", "entity": entity}));
    assert_eq!(state["support"], "valid", "{state}");
    // Lose the second as well: now it goes.
    call(
        &mut server,
        json!({"op": "step", "entity": "p-c-on-z", "kind": "claim", "axis": "freshness",
               "to": "stale", "rule": "file_changed", "evidence": ["t2"], "justification": "edited"}),
    );
    call(&mut server, json!({"op": "maintain"}));
    let state = call(&mut server, json!({"op": "state", "entity": entity}));
    assert_eq!(state["support"], "invalid", "{state}");
}

#[test]
fn what_is_not_established_is_neither_used_nor_taken_as_false() {
    let site = Site::new();
    let mut server = site.server();
    chain(&mut server);
    // A claim nobody has evidence for; a statement the rules do not read; a refuted one.
    call(
        &mut server,
        json!({"op": "declare", "entity": "hunch", "kind": "claim", "statement": "depends_on(e, c)"}),
    );
    premise(&mut server, "odd", "weather(sunny)");
    premise(&mut server, "wrong", "depends_on(f, c)");
    for (to, evidence) in [
        ("contradicted", json!(["test"])),
        ("refuted", json!(["test"])),
    ] {
        call(
            &mut server,
            json!({"op": "step", "entity": "wrong", "kind": "claim", "axis": "standing",
                   "to": to, "rule": "disproved", "evidence": evidence, "justification": "no"}),
        );
    }
    let answer = derive(&mut server, "affected(X)");
    assert_eq!(
        facts(&answer),
        ["affected(a)", "affected(b)", "affected(c)"]
    );
    let excluded = answer["excluded"].to_string();
    assert!(
        excluded.contains("hunch") && excluded.contains("not treated as false"),
        "{excluded}"
    );
    assert!(
        excluded.contains("odd") && excluded.contains("not declared as an input"),
        "{excluded}"
    );
    assert!(excluded.contains("wrong"), "{excluded}");

    // Nothing was promoted: the premises are as they were, the claim is still unknown.
    let hunch = call(&mut server, json!({"op": "state", "entity": "hunch"}));
    assert_eq!(hunch["label"], "unknown");
    let premise_state = call(&mut server, json!({"op": "state", "entity": "p-changed"}));
    assert_eq!(premise_state["label"], "supported");
    // And the agent cannot raise one to verified by saying so, even citing real evidence.
    call(
        &mut server,
        json!({"op": "declare", "entity": "me", "kind": "evidence"}),
    );
    let text = refused(
        &mut server,
        json!({"op": "step", "entity": "p-changed", "kind": "claim", "axis": "verification",
               "to": "verified", "rule": "reading", "evidence": ["me"], "justification": "trust me"}),
    );
    assert!(
        text.contains("trusted") || text.contains("origin"),
        "{text}"
    );
}

#[test]
fn a_statement_is_one_ground_atom_set_once_on_an_entity_that_can_carry_one() {
    let site = Site::new();
    let mut server = site.server();
    for statement in [
        "depends_on(X, a)",
        "not an atom",
        "a(b). c(d)",
        &format!("p({})", "x".repeat(600)),
    ] {
        refused(
            &mut server,
            json!({"op": "declare", "entity": "e", "kind": "claim", "statement": statement}),
        );
    }
    call(
        &mut server,
        json!({"op": "declare", "entity": "e", "kind": "claim", "statement": "changed(a)"}),
    );
    // The same claim again is fine; a different claim is a different entity.
    call(
        &mut server,
        json!({"op": "declare", "entity": "e", "kind": "claim", "statement": "changed(a)"}),
    );
    let text = refused(
        &mut server,
        json!({"op": "declare", "entity": "e", "kind": "claim", "statement": "changed(b)"}),
    );
    assert!(text.contains("different entity"), "{text}");
    refused(
        &mut server,
        json!({"op": "declare", "entity": "r", "kind": "rule", "statement": "changed(a)"}),
    );
    refused(
        &mut server,
        json!({"op": "declare", "entity": "n".repeat(60), "kind": "claim", "statement": "changed(a)"}),
    );
}

#[test]
fn a_conclusion_made_under_other_rules_is_not_reused_until_derived_again() {
    let site = Site::new();
    let mut server = site.server();
    chain(&mut server);
    derive(&mut server, "affected(X)");
    drop(server);

    // The operator edits the constitution: a copy with one more line, a new manifest.
    let copy = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(&site.constitution).unwrap() {
        let path = entry.unwrap().path();
        std::fs::copy(&path, copy.path().join(path.file_name().unwrap())).unwrap();
    }
    let knowledge = copy.path().join("KNOWLEDGE.md");
    let mut text = std::fs::read_to_string(&knowledge).unwrap();
    text.push_str("\nA note added later.\n");
    std::fs::write(&knowledge, text).unwrap();
    let edited = Site {
        _manifest: tempfile::tempdir().unwrap(),
        store: tempfile::tempdir().unwrap(),
        constitution: copy.path().to_path_buf(),
    };
    // Same store, new constitution version.
    let mut args = edited.args();
    let position = args.iter().position(|a| a == "--epistemic").unwrap();
    args[position + 1] = site.store.path().into();
    let mut server = Server::start(EXE, &args);
    let listed = call(&mut server, json!({"op": "premises"}));
    assert!(
        listed["excluded"].to_string().contains("another version"),
        "{listed}"
    );
    assert!(
        listed["retained_conclusions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // Deriving again under the new rules restores them.
    let again = derive(&mut server, "affected(X)");
    assert_eq!(facts(&again).len(), 3);
}

/// After the constitution changes, deriving again must leave the conclusion admissible under the
/// new version, also after a restart: the justification made under the old rules cannot stand in
/// for one made under the new rules.
#[test]
fn a_conclusion_derived_again_after_a_constitution_change_is_admissible_again() {
    let site = Site::new();
    let mut server = site.server();
    chain(&mut server);
    derive(&mut server, "affected(X)");
    drop(server);

    let copy = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(&site.constitution).unwrap() {
        let path = entry.unwrap().path();
        std::fs::copy(&path, copy.path().join(path.file_name().unwrap())).unwrap();
    }
    let knowledge = copy.path().join("KNOWLEDGE.md");
    let mut text = std::fs::read_to_string(&knowledge).unwrap();
    text.push_str("\nA note added later.\n");
    std::fs::write(&knowledge, text).unwrap();
    let edited = Site {
        _manifest: tempfile::tempdir().unwrap(),
        store: tempfile::tempdir().unwrap(),
        constitution: copy.path().to_path_buf(),
    };
    let mut args = edited.args();
    let position = args.iter().position(|a| a == "--epistemic").unwrap();
    args[position + 1] = site.store.path().into();

    let mut server = Server::start(EXE, &args);
    derive(&mut server, "affected(X)");
    let listed = call(&mut server, json!({"op": "premises"}));
    assert_eq!(
        listed["retained_conclusions"].as_array().unwrap().len(),
        3,
        "after deriving again under the new rules: {listed}"
    );
    drop(server);

    let mut server = Server::start(EXE, &args);
    let listed = call(&mut server, json!({"op": "premises"}));
    assert_eq!(
        listed["retained_conclusions"].as_array().unwrap().len(),
        3,
        "after a restart: {listed}"
    );
}

/// An agent's own `justify` must not launder a claim nobody supported into a premise: whatever the
/// engine did not derive itself has to be at least `supported`, however it was justified.
#[test]
fn a_justification_the_agent_wrote_does_not_make_an_unsupported_claim_a_premise() {
    let site = Site::new();
    let mut server = site.server();
    chain(&mut server);
    // `k0` is declared and nothing more; `k1` carries a statement and is "justified" by k0.
    call(
        &mut server,
        json!({"op": "declare", "entity": "k0", "kind": "claim"}),
    );
    call(
        &mut server,
        json!({"op": "declare", "entity": "k1", "kind": "claim", "statement": "depends_on(z, c)"}),
    );
    call(
        &mut server,
        json!({"op": "justify", "id": "j1", "conclusion": "k1", "premises": ["k0"], "rule": "because"}),
    );
    let premises = call(&mut server, json!({"op": "premises"}));
    let admitted: Vec<&str> = premises["admissible"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["entity"].as_str().unwrap())
        .collect();
    assert!(!admitted.contains(&"k1"), "{premises}");
    assert!(
        premises["excluded"].to_string().contains("k1"),
        "{premises}"
    );
    // And the conclusion built on it does not appear.
    let answer = derive(&mut server, "affected(X)");
    assert!(!facts(&answer).iter().any(|f| f.contains('z')), "{answer}");
}

// ---- negation: a conclusion that rested on an absence --------------------------------------

/// The reference constitution plus one block with a rule that uses negation over an input.
fn site_with_negation() -> Site {
    site_with_block(
        "input(neg_item, 1).\ninput(neg_blocked, 1).\ninput(neg_override, 1).\n\
         neg_clear(X) :- neg_item(X), not neg_blocked(X).\nneg_clear(X) :- neg_override(X).\n",
    )
}

/// The reference constitution plus one `veritas` block.
fn site_with_block(block: &str) -> Site {
    let dir = tempfile::tempdir().unwrap();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    for entry in std::fs::read_dir(&source).unwrap() {
        let entry = entry.unwrap();
        if entry.path().extension().is_some_and(|e| e == "md") {
            std::fs::copy(entry.path(), dir.path().join(entry.file_name())).unwrap();
        }
    }
    std::fs::write(
        dir.path().join("NEGATION.md"),
        format!("# Negation\n\n```veritas\n{block}```\n"),
    )
    .unwrap();
    let path = dir.path().to_path_buf();
    // The directory has to outlive the site: leak it for the test process.
    std::mem::forget(dir);
    Site::with(path)
}

#[test]
fn a_conclusion_that_rested_on_an_absence_is_lost_when_the_absent_thing_appears() {
    let site = site_with_negation();
    let mut server = site.server();
    premise(&mut server, "p-cand", "neg_item(a)");
    let first = derive(&mut server, "neg_clear(X)");
    assert_eq!(facts(&first), ["neg_clear(a)"]);
    let entity = first["derived"][0]["entity"].as_str().unwrap().to_owned();
    assert_eq!(
        call(&mut server, json!({"op": "state", "entity": entity}))["support"],
        "valid"
    );

    // Now the thing whose absence the conclusion needed is asserted and supported.
    premise(&mut server, "p-blocked", "neg_blocked(a)");
    call(&mut server, json!({"op": "maintain"}));

    let state = call(&mut server, json!({"op": "state", "entity": entity}));
    assert_ne!(
        state["support"], "valid",
        "neg_clear(a) still counts as valid although neg_blocked(a) now holds: {state}"
    );
    let listed = call(&mut server, json!({"op": "premises"}));
    assert!(
        !listed["retained_conclusions"]
            .to_string()
            .contains("neg_clear(a)"),
        "a conclusion that no longer follows is offered as retained knowledge: {listed}"
    );
    assert!(
        !facts(&derive(&mut server, "neg_clear(X)")).contains(&"neg_clear(a)".to_owned()),
        "neg_clear(a) is derived again with neg_blocked(a) in the store"
    );
}

/// The checker cannot see whether a negated premise is really absent: the engine confirms it
/// against the model that produced the proof. A kept conclusion says which absences it rests on,
/// so nobody reads `proof_checked` as independent evidence that those things do not hold.
#[test]
fn a_kept_conclusion_lists_the_absences_only_its_own_model_confirmed() {
    let site = site_with_negation();
    let mut server = site.server();
    premise(&mut server, "p-cand", "neg_item(a)");
    let negated = derive(&mut server, "neg_clear(X)");
    assert_eq!(
        negated["derived"][0]["negations_assumed"],
        json!(["neg_blocked(a)"])
    );
    assert_eq!(negated["derived"][0]["proof_checked"], true);

    // A conclusion whose proof has no negated premise assumes nothing.
    chain(&mut server);
    let positive = derive(&mut server, "affected(X)");
    for kept in positive["derived"].as_array().unwrap() {
        assert_eq!(kept["negations_assumed"], json!([]), "{kept}");
    }
}

fn support_of(server: &mut Server, entity: &str) -> String {
    call(server, json!({"op": "state", "entity": entity}))["support"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_conclusion_that_still_follows_another_way_is_kept_when_the_absence_ends() {
    let site = site_with_negation();
    let mut server = site.server();
    premise(&mut server, "p-cand", "neg_item(a)");
    premise(&mut server, "p-override", "neg_override(a)");
    let first = derive(&mut server, "neg_clear(X)");
    let entity = first["derived"][0]["entity"].as_str().unwrap().to_owned();
    premise(&mut server, "p-blocked", "neg_blocked(a)");
    call(&mut server, json!({"op": "maintain"}));
    // neg_clear(a) still follows from the override, so it is not lost.
    assert_eq!(support_of(&mut server, &entity), "valid");
    assert!(facts(&derive(&mut server, "neg_clear(X)")).contains(&"neg_clear(a)".to_owned()));
}

#[test]
fn the_loss_survives_a_restart_and_what_rested_on_the_conclusion_is_lost_too() {
    let site = site_with_negation();
    let mut server = site.server();
    premise(&mut server, "p-cand", "neg_item(a)");
    let first = derive(&mut server, "neg_clear(X)");
    let entity = first["derived"][0]["entity"].as_str().unwrap().to_owned();
    // A report an agent justified by the conclusion.
    call(
        &mut server,
        json!({"op": "declare", "entity": "report", "kind": "claim"}),
    );
    call(
        &mut server,
        json!({"op": "justify", "id": "j-report", "conclusion": "report",
               "premises": [entity], "rule": "reading"}),
    );
    premise(&mut server, "p-blocked", "neg_blocked(a)");
    drop(server);

    // A new process: the first thing it is asked is about the dependent, not the conclusion.
    let mut next = site.server();
    assert_ne!(support_of(&mut next, "report"), "valid");
    assert_ne!(support_of(&mut next, &entity), "valid");
    let listed = call(&mut next, json!({"op": "premises"}));
    assert!(
        !listed["retained_conclusions"]
            .to_string()
            .contains("neg_clear(a)"),
        "{listed}"
    );
}

#[test]
fn an_absence_that_ends_again_lets_the_conclusion_be_derived_and_trusted_again() {
    let site = site_with_negation();
    let mut server = site.server();
    premise(&mut server, "p-cand", "neg_item(a)");
    derive(&mut server, "neg_clear(X)");
    premise(&mut server, "p-blocked", "neg_blocked(a)");
    assert!(facts(&derive(&mut server, "neg_clear(X)")).is_empty());
    // The blocking claim is withdrawn (made stale): the conclusion follows again.
    call(
        &mut server,
        json!({"op": "step", "entity": "p-blocked", "kind": "claim", "axis": "freshness",
               "to": "stale", "rule": "file_changed", "evidence": ["tree-9"],
               "justification": "the blocker was removed"}),
    );
    let again = derive(&mut server, "neg_clear(X)");
    assert_eq!(facts(&again), ["neg_clear(a)"]);
    let entity = again["derived"][0]["entity"].as_str().unwrap().to_owned();
    assert_eq!(support_of(&mut server, &entity), "valid");
}

/// Leaving a premise out can make a negated condition true. A way to the fact that only exists in
/// the world without that premise is not a way to it in the world that has it.
#[test]
fn an_alternative_proof_must_hold_with_every_original_fact_present() {
    let site = site_with_block(
        "input(nz_a, 1).\ninput(nz_c, 1).\ninput(nz_d, 1).\nnz_b(X) :- nz_d(X).\n\
         nz_r(X) :- nz_c(X), nz_d(X).\nnz_r(X) :- nz_a(X), not nz_b(X).\n",
    );
    let mut server = site.server();
    premise(&mut server, "p-a", "nz_a(x)");
    premise(&mut server, "p-c", "nz_c(x)");
    premise(&mut server, "p-d", "nz_d(x)");
    let answer = derive(&mut server, "nz_r(X)");
    assert_eq!(facts(&answer), ["nz_r(x)"]);
    let kept = &answer["derived"][0];
    assert_eq!(kept["premises"], json!(["p-c", "p-d"]), "{answer}");
    assert_eq!(
        kept["alternatives"],
        json!([]),
        "an alternative that needs nz_d to be absent was offered while nz_d(x) holds: {answer}"
    );
}

/// The control: an alternative whose negated condition also holds with every fact present stays.
#[test]
fn an_alternative_proof_resting_on_a_true_absence_is_kept() {
    let site = site_with_block(
        "input(ny_a, 1).\ninput(ny_c, 1).\ninput(ny_b, 1).\n\
         ny_r(X) :- ny_c(X).\nny_r(X) :- ny_a(X), not ny_b(X).\n",
    );
    let mut server = site.server();
    premise(&mut server, "p-a", "ny_a(x)");
    premise(&mut server, "p-c", "ny_c(x)");
    let answer = derive(&mut server, "ny_r(X)");
    let kept = &answer["derived"][0];
    let mut all = vec![kept["premises"].clone()];
    all.extend(kept["alternatives"].as_array().unwrap().iter().cloned());
    all.sort_by_key(ToString::to_string);
    assert_eq!(all, [json!(["p-a"]), json!(["p-c"])], "{answer}");
    assert_eq!(kept["alternatives_exhaustive"], json!(false), "{answer}");
}

/// `derive` keeps at most 20 answers per call. They are a display cap, not a budget: 20 are all of
/// them, 21 are cut at 20 and the reply says so.
#[test]
fn derive_keeps_twenty_answers_and_says_when_there_were_more() {
    for (total, truncated) in [(20, false), (21, true)] {
        let site = site_with_block("input(cp_a, 1).\ncp_r(X) :- cp_a(X).\n");
        let mut server = site.server();
        for i in 0..total {
            premise(&mut server, &format!("p-{i}"), &format!("cp_a(x{i})"));
        }
        let answer = derive(&mut server, "cp_r(X)");
        assert_eq!(answer["derived"].as_array().unwrap().len(), 20, "{total}");
        assert_eq!(answer["truncated"], json!(truncated), "{total} answers");
    }
}

/// A conclusion with `n` premises, each of which has its own other way to it: the rule written
/// first uses all of them, and the rule for premise `i` uses every premise but that one.
fn all_but_one(n: usize) -> String {
    let all: Vec<String> = (0..n).map(|i| format!("ac_a{i}(X)")).collect();
    let mut block: String = (0..n).map(|i| format!("input(ac_a{i}, 1).\n")).collect();
    block.push_str(&format!("ac_r(X) :- {}.\n", all.join(", ")));
    for left_out in 0..n {
        let rest: Vec<&str> = all
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != left_out)
            .map(|(_, a)| a.as_str())
            .collect();
        block.push_str(&format!("ac_r(X) :- {}.\n", rest.join(", ")));
    }
    block
}

/// The search for other ways to a conclusion stops at 5 alternatives. It says so when it stopped
/// with premises left to try: 5 premises give 5 alternatives and a complete search, 6 give the same
/// 5 and `alternatives_search_cut`. A list that was cut never reads as every way there is.
#[test]
fn the_alternative_search_says_when_it_stopped_at_its_bound() {
    for (premises, cut) in [(5usize, false), (6, true), (7, true)] {
        let site = site_with_block(&all_but_one(premises));
        let mut server = site.server();
        for i in 0..premises {
            premise(&mut server, &format!("p-{i}"), &format!("ac_a{i}(x)"));
        }
        let answer = derive(&mut server, "ac_r(X)");
        let kept = &answer["derived"][0];
        assert_eq!(kept["premises"].as_array().unwrap().len(), premises);
        assert_eq!(
            kept["alternatives"].as_array().unwrap().len(),
            5,
            "{premises} premises: {answer}"
        );
        assert_eq!(
            kept["alternatives_search_cut"],
            json!(cut),
            "{premises} premises: {answer}"
        );
        assert_eq!(kept["alternatives_exhaustive"], json!(false), "{answer}");
    }
}
