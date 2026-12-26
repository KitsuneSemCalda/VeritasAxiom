use std::path::PathBuf;

use serde_json::{Value as Json, json};
use veritas_infer::{Limits, Model, Program};

use super::{DIR, list, promote, read_one, render, run};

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
