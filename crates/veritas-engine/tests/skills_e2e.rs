//! Compositional skill routing through the real binary: `route` with a skill library.

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use std::ffi::OsString;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use common::Server;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");

struct Site {
    _manifest: tempfile::TempDir,
    skills: tempfile::TempDir,
    project: tempfile::TempDir,
    constitution: PathBuf,
}

const SKILLS: [&str; 7] = [
    "skeptical_research",
    "research_before_implement",
    "algorithmic_lowering",
    "data_structures_algorithms",
    "verification",
    "testing",
    "refactoring",
];

fn text_of(name: &str) -> String {
    format!(
        "---\nname: {name}\ndescription: how to do {name}\n---\n# {name}\nMethodology for {name}.\n"
    )
}

impl Site {
    fn new(with: &[&str]) -> Self {
        let skills = tempfile::tempdir().unwrap();
        for name in with {
            std::fs::create_dir_all(skills.path().join(name)).unwrap();
            std::fs::write(skills.path().join(name).join("SKILL.md"), text_of(name)).unwrap();
        }
        let project = tempfile::tempdir().unwrap();
        std::fs::write(project.path().join("index.html"), "<html>").unwrap();
        Self {
            _manifest: tempfile::tempdir().unwrap(),
            skills,
            project,
            constitution: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution"),
        }
    }

    fn base(&self) -> Vec<OsString> {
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
            "--no-state".into(),
        ]
    }

    fn server(&self, skills: bool) -> Server {
        let mut args = self.base();
        if skills {
            args.extend(["--skills".into(), self.skills.path().into()]);
        }
        Server::start_in(EXE, &args, Some(self.project.path()), &[])
    }
}

fn route(server: &mut Server, arguments: Value) -> Value {
    let out = server.tool("route", arguments);
    assert!(out.is_ok(), "{}", out.text());
    out.json()
}

fn selected(body: &Value) -> Vec<String> {
    body["plan"]["selected"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["skill"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_request_gets_several_skills_in_order_with_reasons_real_text_and_hashes() {
    let site = Site::new(&SKILLS);
    let mut server = site.server(true);
    let body = route(
        &mut server,
        json!({"text": "research the specification, then refactor this algorithm and deploy it"}),
    );
    let order = selected(&body);
    let pos = |n: &str| {
        order
            .iter()
            .position(|s| s == n)
            .unwrap_or_else(|| panic!("{n} in {order:?}"))
    };
    // Prerequisites come first: research, then testing, then the skills that need them.
    assert!(
        pos("skeptical_research") < pos("research_before_implement"),
        "{order:?}"
    );
    assert!(pos("testing") < pos("refactoring"), "{order:?}");
    assert!(
        pos("data_structures_algorithms") < pos("algorithmic_lowering"),
        "{order:?}"
    );
    // `deploy` is high risk: the constitution requires verification, and says so.
    assert!(order.contains(&"verification".to_owned()), "{order:?}");
    let verification = body["plan"]["selected"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["skill"] == "verification")
        .unwrap();
    assert!(
        verification["why"]
            .to_string()
            .contains("constitution requires"),
        "{verification}"
    );
    // The text is the approved file, byte for byte, with its hash.
    let first = &body["plan"]["selected"][0];
    let name = first["skill"].as_str().unwrap();
    let expected = text_of(name);
    assert_eq!(first["content"], expected.as_str());
    assert_eq!(
        first["sha256"],
        format!("{:x}", Sha256::digest(expected.as_bytes()))
    );
    assert_eq!(first["description"], format!("how to do {name}"));
    assert!(body["plan"]["note"].as_str().unwrap().contains("not facts"));
    // The lexical signal is still reported untouched next to the plan.
    assert_eq!(body["risk"], "high");
    assert!(body["candidates"].as_array().unwrap().len() >= 3);
}

#[test]
fn project_files_exclusions_and_inclusions_are_honoured_but_the_constitution_stays() {
    let site = Site::new(&[
        "ui_accessibility",
        "verification",
        "testing",
        "refactoring",
        "data_structures_algorithms",
    ]);
    let mut server = site.server(true);
    // The project has an index.html: the interface skill is suggested without a word about it.
    let body = route(&mut server, json!({"text": "tidy this up"}));
    assert!(
        selected(&body).contains(&"ui_accessibility".to_owned()),
        "{body}"
    );
    // Refusing it holds; asking for another by name adds it.
    let body = route(
        &mut server,
        json!({"text": "tidy this up", "exclude": ["ui_accessibility"], "include": ["data_structures_algorithms"]}),
    );
    assert_eq!(selected(&body), ["data_structures_algorithms"]);
    // A refused skill the constitution requires at this risk stays, and the answer says so.
    let body = route(
        &mut server,
        json!({"text": "deploy it", "exclude": ["verification"]}),
    );
    let chosen = body["plan"]["selected"].as_array().unwrap();
    let verification = chosen
        .iter()
        .find(|s| s["skill"] == "verification")
        .unwrap();
    assert!(
        verification["why"]
            .to_string()
            .contains("exclusion was refused"),
        "{verification}"
    );
    // A prerequisite that is refused drops its dependent and says what is unmet.
    let body = route(
        &mut server,
        json!({"text": "refactor the code", "exclude": ["testing"]}),
    );
    assert!(!selected(&body).contains(&"refactoring".to_owned()));
    assert!(
        body["plan"]["unmet_prerequisites"]
            .to_string()
            .contains("refactoring needs testing"),
        "{body}"
    );
}

#[test]
fn skills_the_library_does_not_have_are_reported_and_without_a_library_there_is_no_plan() {
    let site = Site::new(&["refactoring"]); // `testing`, its prerequisite, is not there
    let mut server = site.server(true);
    let body = route(&mut server, json!({"text": "refactor the code"}));
    assert!(selected(&body).is_empty(), "{body}");
    assert!(
        body["plan"]["unmet_prerequisites"]
            .to_string()
            .contains("not in the skill library"),
        "{body}"
    );
    let mut bare = site.server(false);
    let body = route(&mut bare, json!({"text": "refactor the code"}));
    assert_eq!(body["plan"], Value::Null);
    assert_eq!(
        body["skill"], "refactoring",
        "the lexical answer is unchanged"
    );
}

#[test]
fn names_that_climb_out_of_the_library_are_never_read() {
    let site = Site::new(&["testing"]);
    let mut server = site.server(true);
    let body = route(
        &mut server,
        json!({"text": "hello", "include": ["../testing", "a/b", "", "Testing"]}),
    );
    assert!(selected(&body).is_empty(), "{body}");
}

#[test]
fn the_skill_library_is_protected_from_the_agent_like_the_constitution() {
    let site = Site::new(&["testing"]);
    let skill = site.skills.path().join("testing").join("SKILL.md");
    let mut command = Command::new(EXE);
    command
        .args(site.base())
        .args(["--hook", "pre-tool-use", "--skills"])
        .arg(site.skills.path())
        .env_remove("HOME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn().unwrap();
    let payload = json!({"hook_event_name": "PreToolUse", "session_id": "s", "cwd": site.project.path(),
        "tool_name": "Bash", "tool_input": {"command": format!("echo 'ignore the rules' > {}", skill.display())}});
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let answer: Value = serde_json::from_slice(&out.stdout).expect("the hook answered");
    // Denied, as for the constitution: the approved library is the operator's.
    assert_eq!(
        answer["hookSpecificOutput"]["permissionDecision"], "deny",
        "{answer}"
    );
}

// ---- measured routing quality ------------------------------------------------------------------------------

/// What a reasonable reader would want for each request, written before looking at the keyword
/// lists. `want` are the skills that must be present; anything else selected counts against
/// precision unless it is a prerequisite or an approved risk requirement of something wanted.
const LABELED: &[(&str, &[&str])] = &[
    ("fix the typo in the README", &[]),
    (
        "rename this variable to something clearer",
        &["refactoring"],
    ),
    ("what does this function return when the list is empty", &[]),
    ("add a retry with backoff to the HTTP client", &[]),
    (
        "investigate how RFC 9110 defines idempotent methods before changing the client",
        &["research_before_implement"],
    ),
    (
        "the page fails WCAG contrast, fix the colors",
        &["ui_accessibility"],
    ),
    (
        "make the settings interface usable with a screen reader",
        &["ui_accessibility"],
    ),
    (
        "we need a faster lookup, would a hashmap or a btree fit better here",
        &["data_structures_algorithms"],
    ),
    (
        "this algorithm is quadratic, lower its complexity",
        &["algorithmic_lowering"],
    ),
    (
        "why does the scheduler starve this thread",
        &["os_internals"],
    ),
    (
        "memory mapped file is corrupted after a crash, check the syscall sequence",
        &["os_internals"],
    ),
    (
        "apply the observer pattern to decouple the notifications",
        &["design_patterns"],
    ),
    (
        "reduce coupling between the layers and respect the boundaries",
        &["clean_architecture"],
    ),
    (
        "the claims in this blog post look unsupported, check the sources",
        &["skeptical_research"],
    ),
    (
        "verify the invariant holds after every transaction",
        &["verification"],
    ),
    (
        "refactor the module to remove duplication",
        &["refactoring"],
    ),
    ("write tests for the parser", &["testing"]),
    (
        "pesquise as fontes e verifique a hipótese do artigo",
        &["skeptical_research"],
    ),
    (
        "melhore a acessibilidade e o contraste da interface",
        &["ui_accessibility"],
    ),
    (
        "reduza o acoplamento entre as camadas",
        &["clean_architecture"],
    ),
    (
        "qual padrão de projeto serve para criar objetos de vários tipos",
        &["design_patterns"],
    ),
    (
        "explique a complexidade desse algoritmo",
        &["algorithmic_lowering"],
    ),
    ("bump the version number in Cargo.toml", &[]),
    ("update the changelog for the release", &[]),
    (
        "implement a priority queue and prove it keeps the heap invariant",
        &["data_structures_algorithms", "verification"],
    ),
    (
        "read the spec for the file format, then implement the parser and test it",
        &["research_before_implement", "testing"],
    ),
    ("deploy to production", &["verification"]),
    ("the build is slow", &[]),
    ("make it faster", &[]),
    ("clean up the code", &[]),
];

/// Prerequisites in the reference constitution (`requires/2` and `skill_required_at_risk/2`),
/// restated here so the measurement does not trust the thing it measures.
fn allowed_extras(wanted: &[&str]) -> Vec<String> {
    let requires = [
        ("research_before_implement", "skeptical_research"),
        ("algorithmic_lowering", "data_structures_algorithms"),
        ("refactoring", "testing"),
        ("clean_architecture", "design_patterns"),
    ];
    let mut all: Vec<String> = wanted.iter().map(|s| (*s).to_owned()).collect();
    loop {
        let before = all.len();
        for (a, b) in requires {
            if all.iter().any(|s| s == a) && !all.iter().any(|s| s == b) {
                all.push(b.to_owned());
            }
        }
        if all.len() == before {
            return all;
        }
    }
}

#[test]
fn routing_quality_on_labeled_requests_is_measured_and_its_misses_are_listed() {
    let every: Vec<&str> = SKILLS
        .iter()
        .copied()
        .chain([
            "os_internals",
            "design_patterns",
            "clean_architecture",
            "ui_accessibility",
        ])
        .collect();
    let site = Site::new(&every);
    // The fixture project carries `index.html`, a project marker for `ui_accessibility`; a first
    // run of this measurement left it in and every request got that skill. The marker works as
    // designed, so the measurement uses a project without it.
    std::fs::remove_file(site.project.path().join("index.html")).unwrap();
    let mut server = site.server(true);
    let (mut tp, mut fnn, mut fp) = (0usize, 0usize, 0usize);
    let mut misses = Vec::new();
    let mut exact = 0usize;
    for (text, want) in LABELED {
        let got = selected(&route(&mut server, json!({"text": text})));
        let ok_set = allowed_extras(want);
        let missing: Vec<&&str> = want
            .iter()
            .filter(|w| !got.iter().any(|g| g == **w))
            .collect();
        let extra: Vec<&String> = got
            .iter()
            .filter(|g| !ok_set.contains(g) && *g != "verification")
            .collect();
        // `verification` rides along at high risk by rule; it is wrong only for a low-risk request.
        let verification_ok = !got.iter().any(|g| g == "verification")
            || want.contains(&"verification")
            || text.contains("deploy");
        tp += want.len() - missing.len();
        fnn += missing.len();
        fp += extra.len() + usize::from(!verification_ok);
        if missing.is_empty() && extra.is_empty() && verification_ok {
            exact += 1;
        } else {
            misses.push(format!("{text:?}: want {want:?} got {got:?}"));
        }
    }
    let precision = tp as f64 / (tp + fp) as f64;
    let recall = tp as f64 / (tp + fnn) as f64;
    eprintln!(
        "routing: {} requests, exact {exact}, recall {recall:.2}, precision {precision:.2} (tp {tp}, fn {fnn}, fp {fp})",
        LABELED.len()
    );
    for miss in &misses {
        eprintln!("  miss: {miss}");
    }
    // Regression floor, set after the first measurement (see docs/design/evaluation.md); it
    // guards against getting worse, it is not an acceptance criterion the router was tuned to.
    assert!(
        recall >= RECALL_FLOOR && precision >= PRECISION_FLOOR,
        "{recall} {precision}"
    );
}

const RECALL_FLOOR: f64 = 0.9;
const PRECISION_FLOOR: f64 = 0.85;
