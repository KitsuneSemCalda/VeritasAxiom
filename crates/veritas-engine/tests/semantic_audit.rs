//! Audit probes for the semantics of the epistemic interface. Each test states what *should* hold;
//! a failure is a defect reproduced over the real binary, not an opinion. The real constitution is
//! used so the answers are the ones an agent would get.

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use std::ffi::OsString;
use std::path::PathBuf;

use common::{Outcome, Server};
use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");

struct Site {
    manifest: tempfile::TempDir,
    store: tempfile::TempDir,
}

impl Site {
    fn new() -> Self {
        Self {
            manifest: tempfile::tempdir().unwrap(),
            store: tempfile::tempdir().unwrap(),
        }
    }

    fn server(&self) -> Server {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
        let manifest = self.manifest.path().join("MANIFEST.sha256");
        std::fs::write(
            &manifest,
            veritas_constitution::generate_manifest(&root).unwrap(),
        )
        .unwrap();
        let args: Vec<OsString> = vec![
            "--constitution".into(),
            root.into(),
            "--manifest".into(),
            manifest.into(),
            "--epistemic".into(),
            self.store.path().into(),
        ];
        Server::start(EXE, &args)
    }
}

fn k(server: &mut Server, arguments: Value) -> Outcome {
    server.tool("knowledge", arguments)
}

fn ok(server: &mut Server, arguments: Value) -> Value {
    let out = k(server, arguments);
    assert!(out.is_ok(), "{out:?}");
    out.json()
}

fn declare(server: &mut Server, entity: &str, kind: &str, statement: Option<&str>) {
    let mut args = json!({"op": "declare", "entity": entity, "kind": kind});
    if let Some(s) = statement {
        args["statement"] = json!(s);
    }
    ok(server, args);
}

fn step(server: &mut Server, entity: &str, kind: &str, to: &str, evidence: Value) -> Outcome {
    k(
        server,
        json!({"op": "step", "entity": entity, "kind": kind, "axis": "verification", "to": to,
               "rule": "reading", "evidence": evidence, "justification": "audit"}),
    )
}

fn label(server: &mut Server, entity: &str) -> String {
    ok(server, json!({"op": "state", "entity": entity}))["verification"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// Evidence an agent declared itself: it exists, and it is all that it is.
fn own_evidence(server: &mut Server, name: &str) {
    declare(server, name, "evidence", None);
}

/// A claim an agent states, carried to `supported` the way an agent can.
fn claim_supported(server: &mut Server, entity: &str, statement: &str) {
    declare(server, entity, "claim", Some(statement));
    let proof = format!("ev-{entity}");
    own_evidence(server, &proof);
    assert!(step(server, entity, "claim", "unverified", json!([])).is_ok());
    assert!(step(server, entity, "claim", "supported", json!([proof])).is_ok());
}

/// H1. A deterministic calculation that has nothing to do with a claim does not support it; it
/// supports the claim that states exactly what it computed.
#[test]
fn an_unrelated_calculation_does_not_support_a_claim() {
    let site = Site::new();
    let mut server = site.server();
    declare(&mut server, "alg-thread-safe", "claim", None);
    let call = json!({"op": "calculate", "entity": "alg-thread-safe", "function": "decimal.add",
                      "calc_args": ["2", "2"], "expect": ["4"]});
    let out = k(&mut server, call.clone());
    assert!(
        !out.is_ok(),
        "2+2=4 supported a claim about thread safety: {out:?}"
    );
    assert_eq!(label(&mut server, "alg-thread-safe"), "unknown");

    // A claim with a statement about something else is refused the same way, naming the right one.
    declare(&mut server, "other", "claim", Some("changed(a)"));
    let mut other = call.clone();
    other["entity"] = json!("other");
    let refusal = k(&mut server, other);
    assert!(!refusal.is_ok(), "{refusal:?}");
    assert_eq!(label(&mut server, "other"), "unknown");

    // The claim that states what was computed is supported.
    declare(
        &mut server,
        "two-plus-two",
        "claim",
        Some("calc(\"decimal.add\", \"2 2\", \"4\")"),
    );
    let mut right = call;
    right["entity"] = json!("two-plus-two");
    assert!(k(&mut server, right).is_ok());
    assert_eq!(label(&mut server, "two-plus-two"), "supported");
}

/// H2. An agent cannot pass off a justification as one the engine made by naming its rule like one.
#[test]
fn a_justification_cannot_borrow_the_engines_rule_name() {
    let site = Site::new();
    let mut server = site.server();
    claim_supported(&mut server, "p-changed", "changed(a)");
    let first = ok(&mut server, json!({"op": "derive", "query": "affected(X)"}));
    let version = first["constitution"].as_str().unwrap().to_owned();
    // A claim whose text the rules do derive, never derived by the engine and never supported,
    // "justified" by the agent under the engine's own rule name.
    declare(&mut server, "forged", "claim", Some("affected(a)"));
    ok(
        &mut server,
        json!({"op": "justify", "id": "j-forged", "conclusion": "forged",
               "premises": ["p-changed"], "rule": format!("datalog@{version}:forged")}),
    );
    // The agent also carries it to `supported`, citing evidence it declared itself.
    own_evidence(&mut server, "e1");
    assert!(step(&mut server, "forged", "claim", "unverified", json!([])).is_ok());
    assert!(step(&mut server, "forged", "claim", "supported", json!(["e1"])).is_ok());
    // Every read operation still answers (a forged entry must not poison the store), and the
    // forged claim is not kept knowledge: only what `derive` itself recorded is retained.
    for op in ["state", "owed", "maintain", "premises"] {
        let mut request = json!({"op": op});
        if op == "state" {
            request["entity"] = json!("forged");
        }
        ok(&mut server, request);
    }
    let listed = ok(&mut server, json!({"op": "premises"}));
    assert!(
        !listed["retained_conclusions"]
            .to_string()
            .contains("\"forged\""),
        "a forged 'datalog@' justification made a claim retained knowledge: {listed}"
    );
    let forged = ok(&mut server, json!({"op": "state", "entity": "forged"}));
    assert_eq!(forged["kind"], "claim", "{forged}");
}

/// H3. A transition cannot cite evidence that does not exist.
#[test]
fn a_step_cannot_cite_evidence_that_does_not_exist() {
    let site = Site::new();
    let mut server = site.server();
    declare(&mut server, "c1", "claim", Some("changed(a)"));
    assert!(step(&mut server, "c1", "claim", "unverified", json!([])).is_ok());
    let out = step(
        &mut server,
        "c1",
        "claim",
        "supported",
        json!(["no-such-evidence"]),
    );
    assert!(
        !out.is_ok(),
        "supported on evidence nobody recorded: {out:?}"
    );
}

/// H4. Declaring a thing an axiom does not make it one an agent may rest conclusions on.
#[test]
fn an_agent_declared_axiom_is_not_a_premise() {
    let site = Site::new();
    let mut server = site.server();
    declare(&mut server, "ax", "axiom", Some("changed(a)"));
    own_evidence(&mut server, "ev-ax");
    let reached = [
        step(&mut server, "ax", "axiom", "unverified", json!([])),
        step(&mut server, "ax", "axiom", "supported", json!(["ev-ax"])),
    ];
    eprintln!("axiom steps accepted: {:?}", reached.map(|o| o.is_ok()));
    let listed = ok(&mut server, json!({"op": "premises"}));
    assert!(
        !listed["admissible"].to_string().contains("changed(a)"),
        "an axiom an agent declared is a premise of derivations: {listed}"
    );
}

/// H6. What an agent cited stays distinguishable from what the server computed or observed: `state`
/// lists each cited evidence with whether its relevance was checked or only declared.
#[test]
fn state_tells_checked_links_from_links_only_the_agent_declared() {
    let site = Site::new();
    let mut server = site.server();
    claim_supported(&mut server, "agent-claim", "changed(a)");
    declare(
        &mut server,
        "sum",
        "claim",
        Some("calc(\"decimal.add\", \"2 2\", \"4\")"),
    );
    ok(
        &mut server,
        json!({"op": "calculate", "entity": "sum", "function": "decimal.add",
               "calc_args": ["2", "2"], "expect": ["4"]}),
    );
    let links = |server: &mut Server, entity: &str| {
        ok(server, json!({"op": "state", "entity": entity}))["evidence_links"].clone()
    };
    let agent = links(&mut server, "agent-claim");
    assert_eq!(agent[0]["evidence"], "ev-agent-claim", "{agent}");
    assert_eq!(agent[0]["origin"], "agent_declared", "{agent}");
    assert_eq!(
        agent[0]["relevance"], "declared by the agent, not checked",
        "{agent}"
    );
    let computed = links(&mut server, "sum");
    assert_eq!(computed[0]["origin"], "computed", "{computed}");
    assert_eq!(
        computed[0]["relevance"], "checked by the server",
        "{computed}"
    );
}

fn standing(server: &mut Server, entity: &str) -> String {
    ok(server, json!({"op": "state", "entity": entity}))["standing"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// C1. An agent cannot contradict what the server computed by declaring a conflict with something
/// of its own: a conflict is a recognised incompatibility, not a way to knock out evidence.
#[test]
fn an_agent_conflict_does_not_contradict_what_the_server_computed() {
    let site = Site::new();
    let mut server = site.server();
    declare(
        &mut server,
        "sum",
        "claim",
        Some("calc(\"decimal.add\", \"2 2\", \"4\")"),
    );
    let done = ok(
        &mut server,
        json!({"op": "calculate", "entity": "sum", "function": "decimal.add",
               "calc_args": ["2", "2"], "expect": ["4"]}),
    );
    let calculation = done["recorded"].as_str().unwrap().to_owned();
    claim_supported(&mut server, "junk", "changed(a)");
    ok(
        &mut server,
        json!({"op": "conflict", "id": "k1", "a": calculation, "b": "junk"}),
    );
    ok(&mut server, json!({"op": "maintain"}));
    assert_eq!(
        standing(&mut server, &calculation),
        "open",
        "an agent's conflict contradicted the server's own calculation"
    );
    assert_eq!(standing(&mut server, "sum"), "open");
}

/// C2, a known limit and not a fix. Standing only moves forward (the constitution's matrix refuses a
/// cycle), so an entity put in question by a conflict stays `contradicted` after the other side is
/// refuted and the conflict is settled. Releasing it needs a new standing value in the
/// constitution; this test records today's behavior so a change to it is deliberate.
#[test]
fn the_survivor_of_a_settled_conflict_stays_contradicted_until_the_constitution_says_otherwise() {
    let site = Site::new();
    let mut server = site.server();
    claim_supported(&mut server, "left", "changed(a)");
    claim_supported(&mut server, "right", "changed(b)");
    ok(
        &mut server,
        json!({"op": "conflict", "id": "k2", "a": "left", "b": "right"}),
    );
    ok(&mut server, json!({"op": "maintain"}));
    own_evidence(&mut server, "ev-settles");
    ok(
        &mut server,
        json!({"op": "step", "entity": "right", "kind": "claim", "axis": "standing",
               "to": "refuted", "rule": "disproved", "evidence": ["ev-settles"],
               "justification": "the investigation"}),
    );
    ok(&mut server, json!({"op": "maintain"}));
    assert_eq!(standing(&mut server, "right"), "refuted");
    assert_eq!(standing(&mut server, "left"), "contradicted");
    // It is not used as a premise while it is contradicted, and not taken as false either.
    let listed = ok(&mut server, json!({"op": "premises"}));
    assert!(
        !listed["admissible"].to_string().contains("changed(a)"),
        "{listed}"
    );
}

// ---- epistemic operations by intent ---------------------------------------------------------

fn history_len(server: &mut Server, entity: &str) -> usize {
    ok(server, json!({"op": "state", "entity": entity}))["history"]
        .as_array()
        .unwrap()
        .len()
}

fn texts(value: &Value) -> String {
    value.to_string()
}

/// The ordinary path an agent takes, in three calls and without the state machine in view.
#[test]
fn an_agent_can_assert_support_and_explain_without_driving_the_state_machine() {
    let site = Site::new();
    let mut server = site.server();
    let asserted = ok(
        &mut server,
        json!({"op": "assert", "entity": "api-changed", "statement": "changed(api)"}),
    );
    assert_eq!(asserted["result"], "asserted", "{asserted}");
    assert_eq!(asserted["label"], "unverified", "{asserted}");
    assert!(texts(&asserted["owed"]).contains("evidence"), "{asserted}");
    assert!(texts(&asserted["next"]).contains("support"), "{asserted}");

    own_evidence(&mut server, "diff-1");
    let supported = ok(
        &mut server,
        json!({"op": "support", "entity": "api-changed", "evidence": ["diff-1"],
               "justification": "the diff touches the api module"}),
    );
    assert_eq!(supported["label"], "supported", "{supported}");
    assert_eq!(supported["evidence_used"], json!(["diff-1"]), "{supported}");
    assert_eq!(supported["affected"], json!(["api-changed"]), "{supported}");
    assert!(
        texts(&supported["limits"]).contains("declared by the agent"),
        "{supported}"
    );
    assert!(
        texts(&supported["limits"]).contains("never verify"),
        "an agent cannot verify, and the answer says so: {supported}"
    );

    let explained = ok(
        &mut server,
        json!({"op": "explain", "entity": "api-changed"}),
    );
    assert_eq!(explained["label"], "supported", "{explained}");
    assert_eq!(
        explained["state"]["evidence_links"][0]["evidence"], "diff-1",
        "{explained}"
    );
}

/// An agent states claims and hypotheses. It does not produce axioms, proofs or conclusions by
/// naming a kind, and a refusal declares nothing.
#[test]
fn assert_refuses_the_kinds_an_agent_has_no_authority_to_state() {
    let site = Site::new();
    let mut server = site.server();
    for kind in [
        "axiom",
        "proof",
        "conclusion",
        "evidence",
        "rule",
        "contradiction",
    ] {
        let out = k(
            &mut server,
            json!({"op": "assert", "entity": "x", "kind": kind, "statement": "changed(a)"}),
        );
        assert!(!out.is_ok(), "{kind} was asserted: {out:?}");
    }
    let state = ok(&mut server, json!({"op": "state", "entity": "x"}));
    assert_eq!(
        state["known"], false,
        "a refused assert declared something: {state}"
    );
}

/// A refused support leaves the entity as it was: nothing is half done.
#[test]
fn a_refused_support_leaves_no_partial_state() {
    let site = Site::new();
    let mut server = site.server();
    ok(
        &mut server,
        json!({"op": "declare", "entity": "c", "kind": "claim", "statement": "changed(a)"}),
    );
    declare(&mut server, "a-claim", "claim", Some("changed(b)"));
    let before = history_len(&mut server, "c");
    for evidence in [json!(["nobody-recorded-this"]), json!(["a-claim"])] {
        let out = k(
            &mut server,
            json!({"op": "support", "entity": "c", "evidence": evidence, "justification": "x"}),
        );
        assert!(!out.is_ok(), "{out:?}");
        assert_eq!(
            history_len(&mut server, "c"),
            before,
            "a refusal left a record"
        );
        assert_eq!(label(&mut server, "c"), "unknown");
    }
    // Nor can it be pointed at something that is not a claim or a hypothesis.
    own_evidence(&mut server, "e");
    let out = k(
        &mut server,
        json!({"op": "support", "entity": "e", "evidence": ["e"], "justification": "x"}),
    );
    assert!(!out.is_ok(), "{out:?}");
}

/// Intent operations add no way to `verified`: whatever is said, the agent stops at `supported`.
#[test]
fn no_intent_makes_an_agent_verify() {
    let site = Site::new();
    let mut server = site.server();
    ok(
        &mut server,
        json!({"op": "assert", "entity": "c", "statement": "changed(a)"}),
    );
    own_evidence(&mut server, "e");
    let done = ok(
        &mut server,
        json!({"op": "support", "entity": "c", "evidence": ["e"], "justification": "x",
               "to": "verified", "origin": "human", "authority": "the owner"}),
    );
    assert_eq!(done["state"]["verification"], "supported", "{done}");
    assert_ne!(label(&mut server, "c"), "verified");
}

/// `challenge` records the conflict and lets the rules apply it; a side the server computed is not
/// put in question by it.
#[test]
fn challenge_puts_both_agent_claims_in_question_and_spares_what_the_server_computed() {
    let site = Site::new();
    let mut server = site.server();
    claim_supported(&mut server, "left", "changed(a)");
    claim_supported(&mut server, "right", "changed(b)");
    let both = ok(
        &mut server,
        json!({"op": "challenge", "id": "k1", "a": "left", "b": "right"}),
    );
    assert_eq!(both["result"], "challenged", "{both}");
    assert_eq!(both["label"], "contradicted", "{both}");
    assert_eq!(both["other_side"]["label"], "contradicted", "{both}");
    assert!(texts(&both["owed"]).contains("investigation"), "{both}");
    assert!(texts(&both["limits"]).contains("not a proof"), "{both}");

    declare(
        &mut server,
        "sum",
        "claim",
        Some("calc(\"decimal.add\", \"2 2\", \"4\")"),
    );
    let calc = ok(
        &mut server,
        json!({"op": "calculate", "entity": "sum", "function": "decimal.add",
               "calc_args": ["2", "2"], "expect": ["4"]}),
    )["recorded"]
        .as_str()
        .unwrap()
        .to_owned();
    claim_supported(&mut server, "junk", "changed(c)");
    ok(
        &mut server,
        json!({"op": "challenge", "id": "k2", "a": calc, "b": "junk"}),
    );
    assert_eq!(standing(&mut server, &calc), "open");
    assert_eq!(standing(&mut server, "junk"), "contradicted");
}

/// `explain` reads and writes nothing, and says unknown, not false, for what it has never seen.
#[test]
fn explain_changes_nothing_and_does_not_call_the_unknown_false() {
    let site = Site::new();
    let mut server = site.server();
    claim_supported(&mut server, "c", "changed(a)");
    let before = history_len(&mut server, "c");
    let explained = ok(&mut server, json!({"op": "explain", "entity": "c"}));
    assert_eq!(explained["result"], "explained");
    assert_eq!(history_len(&mut server, "c"), before);

    let nobody = ok(&mut server, json!({"op": "explain", "entity": "nobody"}));
    assert_eq!(nobody["state"]["known"], false, "{nobody}");
    assert!(
        texts(&nobody["limits"]).contains("not the same as false"),
        "{nobody}"
    );
}

/// Found by the fuzzer. A primitive `step` records an entity that was never declared; an `assert`
/// on it then declared it and failed on the step it no longer needed, leaving the declaration
/// behind. An intent either completes or changes nothing.
#[test]
fn assert_on_an_entity_that_already_has_a_record_completes_or_changes_nothing() {
    let site = Site::new();
    let mut server = site.server();
    ok(
        &mut server,
        json!({"op": "step", "entity": "c0", "kind": "claim", "axis": "verification",
               "to": "unverified", "rule": "r", "evidence": [], "justification": "j"}),
    );
    let before = ok(&mut server, json!({"op": "state", "entity": "c0"}));
    let out = k(
        &mut server,
        json!({"op": "assert", "entity": "c0", "statement": "changed(a)"}),
    );
    let after = ok(&mut server, json!({"op": "state", "entity": "c0"}));
    if out.is_ok() {
        assert_eq!(after["kind"], "claim", "{after}");
        assert_eq!(after["verification"], "unverified", "{after}");
    } else {
        assert_eq!(
            before, after,
            "a refused assert left a declaration behind: {after}"
        );
    }
}
