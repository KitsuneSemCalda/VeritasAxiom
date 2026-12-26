use std::path::PathBuf;

use serde_json::{Value as Json, json};
use veritas_infer::{Limits, Model, Program};

use super::{DIR, evaluate_stored, list, promote, read_one, render, run};

fn model() -> Model {
    Program::parse("risk(X) :- danger(X).\ndanger(fire).\n")
        .unwrap()
        .solve(Limits::default())
        .unwrap()
}

fn example(id: &str, atom: &str) -> Json {
    json!({"id": id, "atom": atom, "source": "test"})
}

fn grandparent_dataset() -> String {
    let parents = [
        ("a", "b"),
        ("b", "c"),
        ("c", "d"),
        ("d", "e"),
        ("f", "g"),
        ("g", "h"),
        ("h", "i"),
    ];
    let background: Vec<String> = parents
        .iter()
        .map(|(x, y)| format!("parent({x}, {y})"))
        .collect();
    let positives = [("a", "c"), ("b", "d"), ("c", "e"), ("f", "h"), ("g", "i")];
    let negatives = [("a", "b"), ("e", "a"), ("a", "e"), ("c", "b"), ("f", "g")];
    json!({
        "background": background,
        "positives": positives.iter().enumerate()
            .map(|(i, (x, y))| example(&format!("p{i}"), &format!("grandparent({x}, {y})")))
            .collect::<Vec<_>>(),
        "negatives": negatives.iter().enumerate()
            .map(|(i, (x, y))| example(&format!("n{i}"), &format!("grandparent({x}, {y})")))
            .collect::<Vec<_>>(),
    })
    .to_string()
}

struct Dir {
    root: tempfile::TempDir,
}

impl Dir {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
        }
    }
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.root.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
    fn state(&self) -> PathBuf {
        self.root.path().join("state")
    }
}

const BIAS: &str = r#"{"target": {"pred": "grandparent", "arity": 2},
                       "body": [{"pred": "parent", "arity": 2}],
                       "holdout_one_in": 0}"#;

#[test]
fn a_run_writes_one_report_named_by_its_id_and_the_list_checks_it() {
    let d = Dir::new();
    let data = d.file("data.json", &grandparent_dataset());
    let bias = d.file("bias.json", BIAS);
    let report = run(&model(), &data, &bias, &d.state()).unwrap();
    assert_eq!(report.hypothesis.len(), 1, "{:?}", report.hypothesis);
    let listed = list(&d.state());
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["valid"], true);
    assert_eq!(listed[0]["id"], report.id());
    assert!(
        d.state()
            .join(DIR)
            .join(format!("{}.json", report.id()))
            .is_file()
    );
}

#[test]
fn the_same_run_twice_is_one_report() {
    let d = Dir::new();
    let data = d.file("data.json", &grandparent_dataset());
    let bias = d.file("bias.json", BIAS);
    let first = run(&model(), &data, &bias, &d.state()).unwrap().id();
    let second = run(&model(), &data, &bias, &d.state()).unwrap().id();
    assert_eq!(first, second);
    assert_eq!(list(&d.state()).len(), 1);
}

#[test]
fn a_bias_file_cannot_set_the_reserved_list() {
    let d = Dir::new();
    let data = d.file("data.json", &grandparent_dataset());
    let bias = d.file(
        "bias.json",
        r#"{"target": {"pred": "grandparent", "arity": 2},
            "body": [{"pred": "parent", "arity": 2}], "reserved": []}"#,
    );
    let error = run(&model(), &data, &bias, &d.state()).unwrap_err();
    assert!(error.contains("reserved"), "{error}");
    assert!(
        !d.state().exists(),
        "a refused run must leave the state alone"
    );
}

/// Examples about one unary predicate, over a background that explains them.
fn unary_dataset(name: &str) -> String {
    let positives = ["a", "b", "c", "d"];
    let negatives = ["e", "f", "g"];
    json!({
        "background": ["parent(a, x)", "parent(b, x)", "parent(c, x)", "parent(d, x)"],
        "positives": positives.iter().map(|p| example(&format!("p{p}"), &format!("{name}({p})"))).collect::<Vec<_>>(),
        "negatives": negatives.iter().map(|n| example(&format!("n{n}"), &format!("{name}({n})"))).collect::<Vec<_>>(),
    })
    .to_string()
}

fn unary_bias(name: &str) -> String {
    format!(
        r#"{{"target": {{"pred": "{name}", "arity": 1}},
            "body": [{{"pred": "parent", "arity": 2}}], "holdout_one_in": 0}}"#
    )
}

#[test]
fn a_target_the_constitution_already_uses_is_refused() {
    let d = Dir::new();
    // The control: the same data under a name the constitution does not use is learned.
    let (data, bias) = (
        d.file("free.json", &unary_dataset("hazard")),
        d.file("free-bias.json", &unary_bias("hazard")),
    );
    run(&model(), &data, &bias, &d.state()).unwrap();
    let stored = list(&d.state()).len();
    // `risk` is a head and `danger` a fact of the constitution.
    for name in ["risk", "danger"] {
        let data = d.file("data.json", &unary_dataset(name));
        let bias = d.file("bias.json", &unary_bias(name));
        let error = run(&model(), &data, &bias, &d.state()).unwrap_err();
        assert!(error.contains(name), "{name}: {error}");
    }
    assert_eq!(
        list(&d.state()).len(),
        stored,
        "a refused run wrote a report"
    );
}

#[test]
fn a_report_edited_after_it_was_written_is_listed_as_invalid() {
    let d = Dir::new();
    let data = d.file("data.json", &grandparent_dataset());
    let bias = d.file("bias.json", BIAS);
    let id = run(&model(), &data, &bias, &d.state()).unwrap().id();
    let path = d.state().join(DIR).join(format!("{id}.json"));
    let mut value: Json = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let canonical = value["canonical"]
        .as_str()
        .unwrap()
        .replace("clause", "clauze");
    value["canonical"] = Json::String(canonical);
    std::fs::write(&path, value.to_string()).unwrap();
    let listed = list(&d.state());
    assert_eq!(listed[0]["valid"], false, "{listed:?}");
}

#[test]
fn a_report_under_another_name_is_listed_as_invalid() {
    let d = Dir::new();
    let data = d.file("data.json", &grandparent_dataset());
    let bias = d.file("bias.json", BIAS);
    let id = run(&model(), &data, &bias, &d.state()).unwrap().id();
    let dir = d.state().join(DIR);
    std::fs::rename(dir.join(format!("{id}.json")), dir.join("renamed.json")).unwrap();
    assert_eq!(list(&d.state())[0]["valid"], false);
}

#[test]
fn a_file_too_large_or_with_unknown_fields_is_refused() {
    let d = Dir::new();
    let bias = d.file("bias.json", BIAS);
    let big = d.file("big.json", &" ".repeat(5 * 1024 * 1024));
    let error = run(&model(), &big, &bias, &d.state()).unwrap_err();
    assert!(error.contains("larger"), "{error}");
    let data = d.file("data.json", &grandparent_dataset());
    let odd = d.file(
        "odd.json",
        r#"{"target": {"pred": "g", "arity": 2}, "body": [{"pred": "parent", "arity": 2}], "surprise": 1}"#,
    );
    assert!(run(&model(), &data, &odd, &d.state()).is_err());
    assert!(!d.state().exists());
}

#[test]
fn listing_a_state_without_reports_is_empty() {
    let d = Dir::new();
    assert!(list(&d.state()).is_empty());
}

fn learned(d: &Dir) -> String {
    let data = d.file("data.json", &grandparent_dataset());
    let bias = d.file("bias.json", BIAS);
    run(&model(), &data, &bias, &d.state()).unwrap().id()
}

#[test]
fn a_proposal_is_a_veritas_block_and_a_patch_that_git_accepts() {
    let d = Dir::new();
    let id = learned(&d);
    let proposal = promote(&model(), &d.state(), &id).unwrap();
    let markdown = std::fs::read_to_string(&proposal.markdown).unwrap();
    assert!(markdown.contains("```veritas\ngrandparent("), "{markdown}");
    assert!(markdown.contains("Not in force"));
    // The block is a program the engine would accept.
    let block = markdown
        .split("```veritas\n")
        .nth(1)
        .unwrap()
        .split("```")
        .next()
        .unwrap();
    veritas_infer::Program::parse(block).unwrap();
    // The oracle: git itself says the patch creates the file, in a repository with a constitution/.
    if std::process::Command::new("git")
        .arg("--version")
        .output()
        .is_ok()
    {
        let repo = d.root.path().join("repo");
        std::fs::create_dir_all(repo.join("constitution")).unwrap();
        let git = |args: &[&str]| {
            // No line-ending conversion: the property under test is the patch's bytes, and a
            // Windows git with core.autocrlf=true would write the new file with CRLF.
            std::process::Command::new("git")
                .current_dir(&repo)
                .args(["-c", "core.autocrlf=false", "-c", "core.eol=lf"])
                .args(args)
                .output()
                .unwrap()
        };
        assert!(git(&["init", "-q"]).status.success());
        let patch = proposal.patch.to_str().unwrap();
        let out = git(&["apply", "--check", patch]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(git(&["apply", patch]).status.success());
        let created = repo
            .join("constitution")
            .join(format!("LEARNED_{}.md", &id[..12]));
        assert_eq!(std::fs::read_to_string(created).unwrap(), markdown);
    }
}

#[test]
fn only_a_64_hex_id_names_a_report() {
    let d = Dir::new();
    let id = learned(&d);
    for bad in [
        "",
        "../learned/x",
        &id[..12],
        &id.to_uppercase(),
        &format!("{id}/.."),
    ] {
        assert!(promote(&model(), &d.state(), bad).is_err(), "{bad}");
    }
    assert!(!d.state().join("proposals").exists());
}

#[test]
fn a_report_that_fails_its_id_check_is_not_promoted() {
    let d = Dir::new();
    let id = learned(&d);
    let path = d.state().join(DIR).join(format!("{id}.json"));
    let mut value: Json = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let forged = value["canonical"]
        .as_str()
        .unwrap()
        .replace("parent(", "parent_(");
    value["canonical"] = Json::String(forged);
    std::fs::write(&path, value.to_string()).unwrap();
    let error = promote(&model(), &d.state(), &id).unwrap_err();
    assert!(error.contains("not a valid"), "{error}");
    assert!(!d.state().join("proposals").exists());
}

/// LR-4: a stored report whose hash is consistent (anyone who can write the state directory can
/// make one) but whose clause is not the engine's own canonical single-line text is not promoted:
/// the proposal carries what the engine wrote, never the writer's spelling of it.
#[test]
fn a_consistent_report_with_a_clause_that_is_not_canonical_is_not_promoted() {
    use sha2::{Digest, Sha256};
    let d = Dir::new();
    let id = learned(&d);
    let dir = d.state().join(DIR);
    let path = dir.join(format!("{id}.json"));
    let mut value: Json = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let canonical = value["canonical"].as_str().unwrap().to_owned();
    let honest = "grandparent(V0, V1) :- parent(V0, V2), parent(V2, V1).";
    let spelled = "grandparent(V0,V1):-parent(V0,V2),parent(V2,V1).";
    assert!(canonical.contains(honest), "{canonical}");
    // Control: the parser accepts the other spelling, so only the canonical check can refuse it.
    assert!(veritas_learn::Clause::parse(spelled).is_ok());
    let forged = canonical.replace(honest, spelled);
    let forged_id: String = Sha256::digest(forged.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    value["canonical"] = Json::String(forged);
    value["id"] = Json::String(forged_id.clone());
    std::fs::write(dir.join(format!("{forged_id}.json")), value.to_string()).unwrap();
    // The forgery passes the integrity check, so the refusal below is the canonical-form check's.
    assert_eq!(read_one(&dir, &format!("{forged_id}.json"))["valid"], true);
    let error = promote(&model(), &d.state(), &forged_id).unwrap_err();
    assert!(error.contains("canonical"), "{error}");
    assert!(!d.state().join("proposals").exists());
    // Control: the honest report still promotes.
    assert!(promote(&model(), &d.state(), &id).is_ok());
}

#[test]
fn a_head_the_constitution_has_since_defined_is_refused() {
    let d = Dir::new();
    let id = learned(&d);
    let later = Program::parse("grandparent(x, y).\n")
        .unwrap()
        .solve(Limits::default())
        .unwrap();
    let error = promote(&later, &d.state(), &id).unwrap_err();
    assert!(error.contains("grandparent"), "{error}");
    assert!(!d.state().join("proposals").exists());
}

#[test]
fn a_report_with_no_clause_proposes_nothing() {
    let d = Dir::new();
    let data = d.file("data.json", &grandparent_dataset());
    let bias = d.file(
        "bias.json",
        r#"{"target": {"pred": "grandparent", "arity": 2},
            "body": [{"pred": "parent", "arity": 2}], "min_support": 50, "holdout_one_in": 0}"#,
    );
    let id = run(&model(), &data, &bias, &d.state()).unwrap().id();
    let error = promote(&model(), &d.state(), &id).unwrap_err();
    assert!(error.contains("no clause"), "{error}");
}

#[test]
fn a_clause_cannot_close_the_fence_and_put_text_outside_the_block() {
    let clauses = vec!["p(X) :- q(X, \"```\\n# injected\").".to_owned()];
    let text = render(&"a".repeat(64), &clauses, false);
    let fence = text.lines().last().unwrap();
    assert!(fence.len() > 3 && fence.chars().all(|c| c == '`'), "{text}");
    // Every line that is only backticks is the opening or the closing fence, nothing else.
    let opens = text
        .lines()
        .filter(|l| l.starts_with(fence) && l.ends_with("veritas"))
        .count();
    let closes = text.lines().filter(|l| *l == fence).count();
    assert_eq!((opens, closes), (1, 1), "{text}");
}

/// P4: the stored summary says what the canonical text says, and the canonical text says what the
/// search was allowed to build and to spend, what it dropped and why, and where the examples came from.
#[test]
fn a_stored_report_says_its_restrictions_budget_rejections_and_sources() {
    let d = Dir::new();
    let id = learned(&d);
    let file = d.state().join(DIR).join(format!("{id}.json"));
    let stored: Json = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let canonical = stored["canonical"].as_str().unwrap();
    let s = &stored["summary"];
    assert!(canonical.starts_with("veritas-learn report v3\n"));
    // Restrictions: the bias values, not only their hash, and the hash is of exactly these.
    let restrictions: Vec<&str> = s["restrictions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(
        restrictions.contains(&"target\tgrandparent\t2"),
        "{restrictions:?}"
    );
    assert!(
        restrictions.iter().any(|l| l.starts_with("limits\t3\t4\t")),
        "{restrictions:?}"
    );
    for line in &restrictions {
        assert!(
            canonical.contains(&format!("\nrestriction\t{line}\n")),
            "{line}"
        );
    }
    // Budget: the limits the run used (the defaults here), equal in both forms.
    let b = &s["budget"];
    assert_eq!(
        (
            b["max_candidates"].as_u64(),
            b["max_evaluations"].as_u64(),
            b["max_steps"].as_u64()
        ),
        (Some(20_000), Some(5_000), Some(100_000))
    );
    assert!(canonical.contains("\nbudget\t20000\t5000\t100000\n"));
    // Rejections by reason, equal in both forms.
    let r = &s["rejected"];
    let line = format!(
        "\nrejected\t{}\t{}\t{}\t{}\n",
        r["below_min_support"],
        r["over_max_false_positives"],
        r["not_judged_out_of_steps"],
        r["refused_by_the_evaluator"]
    );
    assert!(canonical.contains(&line), "{line} not in {canonical}");
    assert!(r["over_max_false_positives"].as_u64().unwrap() > 0);
    // Origin: the label the fixture gave its examples, with the counts.
    assert_eq!(
        s["sources"],
        json!([{"source": "test", "positives": 5, "negatives": 5}])
    );
    assert!(canonical.contains("\nsource\ttest\t5\t5\n"));
}

/// A report written before format v2 is still a valid stored report and still promotes: its id is the
/// hash of its own text, and `promote` reads only the `clause` and `search` lines.
#[test]
fn a_report_stored_in_the_v1_format_still_lists_as_valid_and_promotes() {
    use sha2::{Digest, Sha256};
    let d = Dir::new();
    let canonical = "veritas-learn report v1\n\
        dataset\t0000000000000000000000000000000000000000000000000000000000000000\n\
        bias\t1111111111111111111111111111111111111111111111111111111111111111\n\
        learner\t0.1.5\n\
        examples\t5\t5\t0\t0\n\
        clause\tfalse\t5\t0\tgrandparent(V0, V1) :- parent(V0, V2), parent(V2, V1).\n\
        train\t5\t0\t0\t5\n\
        holdout\t0\t0\t0\t0\n\
        search\t200\t200\t0\tfalse\n";
    let id: String = Sha256::digest(canonical.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let dir = d.state().join(DIR);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(format!("{id}.json")),
        json!({"version": 1, "id": id, "canonical": canonical, "summary": {}}).to_string(),
    )
    .unwrap();
    let listed = list(&d.state());
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["valid"], true, "{listed:?}");
    let proposal = promote(&model(), &d.state(), &id).unwrap();
    let markdown = std::fs::read_to_string(proposal.markdown).unwrap();
    assert!(markdown.contains("grandparent(V0, V1) :- parent(V0, V2), parent(V2, V1)."));
    // `search` says the budget held, so the proposal does not claim it ran out.
    assert!(!markdown.contains("ran out of budget"), "{markdown}");
}

// ---- P4: independent evaluation of a stored report ---------------------------------------------

fn tree(dir: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let bytes = std::fs::read(&p).unwrap();
                out.push(format!("{}:{}", p.display(), bytes.len()));
            }
        }
    }
    out.sort();
    out
}

/// A family the learner never saw, with one parent edge that makes a naive rule wrong.
fn other_family(positives: &[&str], negatives: &[&str]) -> String {
    json!({
        "background": ["parent(x, y)", "parent(y, z)", "parent(z, w)", "parent(q, r)"],
        "positives": positives.iter().enumerate().map(|(i, a)| example(&format!("o{i}"), a)).collect::<Vec<_>>(),
        "negatives": negatives.iter().enumerate().map(|(i, a)| example(&format!("m{i}"), a)).collect::<Vec<_>>(),
    })
    .to_string()
}

#[test]
fn a_stored_hypothesis_is_measured_on_another_dataset_and_nothing_is_written() {
    let d = Dir::new();
    let id = learned(&d);
    let other = d.file(
        "other.json",
        &other_family(
            &["grandparent(x, z)", "grandparent(y, w)"],
            &["grandparent(x, y)", "grandparent(q, r)"],
        ),
    );
    let before = tree(d.root.path());
    let got = evaluate_stored(&model(), &d.state(), &id, &other).unwrap();
    assert_eq!(
        tree(d.root.path()),
        before,
        "an evaluation must write nothing"
    );
    assert_eq!(got["same_dataset"], false);
    assert_eq!(got["examples"], json!({"positives": 2, "negatives": 2}));
    assert_eq!(
        got["metrics"],
        json!({"true_positives": 2, "false_positives": 0, "false_negatives": 0, "true_negatives": 2, "precision": {"num": 2, "den": 2}, "recall": {"num": 2, "den": 2}})
    );
    assert_eq!(
        got["clauses"],
        json!(["grandparent(V0, V1) :- parent(V0, V2), parent(V2, V1)."])
    );
}

#[test]
fn a_rule_that_does_not_carry_over_is_measured_as_wrong_not_as_fine() {
    let d = Dir::new();
    let id = learned(&d);
    // The rule derives grandparent(x, z) here, but this dataset says it is false, and says a
    // grandparent it can derive from no chain is true.
    let other = d.file(
        "other.json",
        &other_family(&["grandparent(q, w)"], &["grandparent(x, z)"]),
    );
    let got = evaluate_stored(&model(), &d.state(), &id, &other).unwrap();
    assert_eq!(
        got["metrics"],
        json!({"true_positives": 0, "false_positives": 1, "false_negatives": 1, "true_negatives": 0, "precision": {"num": 0, "den": 1}, "recall": {"num": 0, "den": 1}})
    );
}

#[test]
fn the_training_dataset_is_marked_as_the_same_and_its_numbers_are_not_independent() {
    let d = Dir::new();
    let id = learned(&d);
    let again = d.file("again.json", &grandparent_dataset());
    let got = evaluate_stored(&model(), &d.state(), &id, &again).unwrap();
    assert_eq!(got["same_dataset"], true);
    // A dataset with one more example is another version, even though almost all of it is the same.
    let mut value: Json = serde_json::from_str(&grandparent_dataset()).unwrap();
    value["positives"]
        .as_array_mut()
        .unwrap()
        .push(example("extra", "grandparent(a, c)"));
    let nearly = d.file("nearly.json", &value.to_string());
    let got = evaluate_stored(&model(), &d.state(), &id, &nearly).unwrap();
    assert_eq!(got["same_dataset"], false);
}

#[test]
fn a_report_that_cannot_be_trusted_is_not_evaluated() {
    let d = Dir::new();
    let id = learned(&d);
    let other = d.file(
        "other.json",
        &other_family(&["grandparent(x, z)"], &["grandparent(x, y)"]),
    );
    // Not a report id, a report that does not exist, a text that no longer hashes to its id.
    assert!(evaluate_stored(&model(), &d.state(), "../../etc", &other).is_err());
    assert!(evaluate_stored(&model(), &d.state(), &"0".repeat(64), &other).is_err());
    let path = d.state().join(DIR).join(format!("{id}.json"));
    let mut value: Json = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let edited = value["canonical"]
        .as_str()
        .unwrap()
        .replace("parent(V2, V1)", "parent(V1, V2)");
    value["canonical"] = Json::String(edited);
    std::fs::write(&path, value.to_string()).unwrap();
    let error = evaluate_stored(&model(), &d.state(), &id, &other).unwrap_err();
    assert!(error.contains("not a valid stored report"), "{error}");
}

#[test]
fn a_head_the_constitution_now_defines_is_not_evaluated_either() {
    let d = Dir::new();
    let id = learned(&d);
    let other = d.file(
        "other.json",
        &other_family(&["grandparent(x, z)"], &["grandparent(x, y)"]),
    );
    let later = Program::parse("grandparent(x, y).\n")
        .unwrap()
        .solve(Limits::default())
        .unwrap();
    let error = evaluate_stored(&later, &d.state(), &id, &other).unwrap_err();
    assert!(error.contains("grandparent"), "{error}");
}

#[test]
fn a_dataset_the_hypothesis_cannot_apply_to_is_refused_by_name_not_read_as_covering_nothing() {
    let d = Dir::new();
    let id = learned(&d);
    // `parent` has arity 3 here: the rule could never match, and zero coverage would hide that.
    let wrong = d.file(
        "wrong.json",
        &json!({
            "background": ["parent(x, y, z)"],
            "positives": [example("o1", "grandparent(x, z)")],
            "negatives": [example("o2", "grandparent(x, y)")],
        })
        .to_string(),
    );
    let error = evaluate_stored(&model(), &d.state(), &id, &wrong).unwrap_err();
    assert!(error.to_lowercase().contains("arity"), "{error}");
    // The examples are about `grandparent` with three arguments, the rule derives two: that is the
    // learner's own check (the background case above is the inference engine's).
    let wrong = d.file(
        "wrong3.json",
        &json!({
            "background": ["parent(x, y)", "parent(y, z)"],
            "positives": [example("o1", "grandparent(x, z, w)")],
            "negatives": [example("o2", "grandparent(x, y, w)")],
        })
        .to_string(),
    );
    let error = evaluate_stored(&model(), &d.state(), &id, &wrong).unwrap_err();
    assert!(error.contains("grandparent"), "{error}");
}

#[test]
fn a_report_with_no_clause_has_nothing_to_evaluate() {
    let d = Dir::new();
    let data = d.file("data.json", &grandparent_dataset());
    let bias = d.file(
        "bias.json",
        r#"{"target": {"pred": "grandparent", "arity": 2},
            "body": [{"pred": "parent", "arity": 2}], "min_support": 50, "holdout_one_in": 0}"#,
    );
    let id = run(&model(), &data, &bias, &d.state()).unwrap().id();
    let error = evaluate_stored(&model(), &d.state(), &id, &data).unwrap_err();
    assert!(error.contains("nothing to evaluate"), "{error}");
}

#[test]
fn a_stored_report_gives_the_usage_the_quality_and_the_size_and_keeps_the_clock_apart() {
    let d = Dir::new();
    let id = learned(&d);
    let file = d.state().join(DIR).join(format!("{id}.json"));
    let stored: Json = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let s = &stored["summary"];
    // Inputs, size, per-stage usage and the two ratios, each also readable from the canonical text.
    let canonical = stored["canonical"].as_str().unwrap();
    assert_eq!(s["background"].as_str().unwrap().len(), 64);
    assert!(canonical.contains(&format!(
        "background\t{}",
        s["background"].as_str().unwrap()
    )));
    assert_eq!(s["complexity"]["clauses"], 1);
    assert_eq!(s["complexity"]["body_literals"], 2);
    let stages = &s["stages"];
    let spent: u64 = ["base", "recursive", "pruning", "rescoring"]
        .iter()
        .map(|k| stages[k].as_u64().unwrap())
        .sum();
    assert_eq!(spent, s["evaluated"].as_u64().unwrap());
    let train = &s["train"];
    assert_eq!(train["precision"], json!({"num": 5, "den": 5}));
    assert_eq!(train["recall"], json!({"num": 5, "den": 5}));
    // No example in the held-out part: precision and recall have no value, and say so with null
    // instead of 0 or 1.
    assert!(s["holdout"]["precision"].is_null() && s["holdout"]["recall"].is_null());
    // The clock and the engine's version are beside the summary, not in it and not in the id.
    assert!(stored["runtime"]["millis"].is_u64());
    assert_eq!(stored["runtime"]["engine"], env!("CARGO_PKG_VERSION"));
    assert!(!canonical.contains("millis") && s.get("runtime").is_none());
    // Rewriting the same report with another duration changes nothing the id covers: the file is
    // still the one named by its id.
    let again = learned(&d);
    assert_eq!(again, id);
    assert_eq!(list(&d.state())[0]["valid"], true);
}
