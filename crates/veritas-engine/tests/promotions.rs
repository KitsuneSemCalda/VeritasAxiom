//! The report of promotion candidates: what the operator is asked about most, counted by the shape
//! of the command and never by its arguments. It is a list to read; nothing here allows anything.

#![cfg(unix)]

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use veritas_constitution::generate_manifest;
use veritas_engine::capability::{Registry, file_digest, parse_help};
use veritas_engine::promotion::{MIN_COUNT, shape};

const SECRET: &str = "hunter2-S3CRET-token";

fn constitution() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../constitution")
        .canonicalize()
        .unwrap()
}

struct Rig {
    _dir: tempfile::TempDir,
    manifest: PathBuf,
    state: PathBuf,
    cwd: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("MANIFEST.sha256");
        std::fs::write(&manifest, generate_manifest(&constitution()).unwrap()).unwrap();
        let (state, cwd) = (dir.path().join("state"), dir.path().join("project"));
        std::fs::create_dir_all(&cwd).unwrap();
        Self {
            cwd: cwd.canonicalize().unwrap(),
            state,
            manifest,
            _dir: dir,
        }
    }

    fn engine(&self, extra: &[&str], stdin: Option<&str>) -> (i32, String, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_veritas-engine"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .arg("--constitution")
            .arg(constitution())
            .arg("--manifest")
            .arg(&self.manifest)
            .arg("--state")
            .arg(&self.state)
            .args(extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.unwrap_or("").as_bytes());
        let out = child.wait_with_output().unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    }

    fn ask(&self, command: &str) -> Option<Value> {
        let payload = json!({"hook_event_name": "PreToolUse", "session_id": "s", "cwd": self.cwd,
            "tool_name": "Bash", "tool_input": {"command": command}});
        let (code, out, _) = self.engine(&["--hook", "pre-tool-use"], Some(&payload.to_string()));
        assert_eq!(code, 0);
        (!out.trim().is_empty()).then(|| serde_json::from_str(&out).unwrap())
    }

    fn report(&self) -> Value {
        let (code, out, err) = self.engine(&["--promotions"], None);
        assert_eq!(code, 0, "{err}");
        serde_json::from_str(&out).unwrap()
    }

    fn everything_on_disk(&self) -> String {
        std::fs::read_dir(&self.state)
            .map(|d| {
                d.flatten()
                    .map(|e| std::fs::read_to_string(e.path()).unwrap_or_default())
                    .collect::<String>()
            })
            .unwrap_or_default()
    }
}

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

#[test]
fn a_shape_keeps_names_and_drops_arguments_and_values() {
    let cases = [
        (
            "tool --token=abc --verbose file.txt",
            "tool --token --verbose",
        ),
        ("tool -pPASSWORD", "tool"), // a value glued to a short option
        ("tool -la -v --", "tool -v"),
        ("tool -- --real", "tool --real"),
        ("tool b --b --a --a", "tool --a --b"),
        ("tool a/b/c ~/secret $HOME", "tool"),
    ];
    for (line, want) in cases {
        assert_eq!(shape(&words(line), None).as_deref(), Some(want), "{line}");
    }
    assert_eq!(
        shape(&words(&format!("tool -p{SECRET} -x")), None).as_deref(),
        Some("tool -x")
    );
    assert_eq!(shape(&words("../x --a"), None), None);
    assert_eq!(shape(&words("--flag"), None), None);
    assert_eq!(shape(&[], None), None);
    let flags: String = (0..20).map(|n| format!(" --f{n:02}")).collect();
    let kept = shape(&words(&format!("tool{flags}")), None).unwrap();
    assert_eq!(kept.split(' ').count(), 1 + 8, "{kept}");
    // One long word is one flag name, and a name over the limit is not a plain name.
    assert_eq!(
        shape(&words(&format!("tool --{}", "a".repeat(40))), None).as_deref(),
        Some("tool")
    );
}

#[test]
fn only_a_subcommand_the_profile_lists_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("tool");
    std::fs::write(&program, "x").unwrap();
    let digest = file_digest(&program).unwrap();
    let profile = parse_help(
        "tool",
        &program,
        &digest,
        "--help",
        "usage: tool\n\nCommands:\n  build  compile\n",
    )
    .unwrap();
    assert_eq!(
        shape(&words("tool build --x"), Some(&profile)).as_deref(),
        Some("tool build --x")
    );
    // A positional that is not a listed subcommand may be a name, a path or a key.
    assert_eq!(
        shape(&words(&format!("tool {SECRET} --x")), Some(&profile)).as_deref(),
        Some("tool --x")
    );
}

#[test]
fn asking_repeatedly_makes_a_candidate_and_no_secret_reaches_the_disk() {
    let rig = Rig::new();
    for _ in 0..MIN_COUNT {
        let answer = rig.ask(&format!("mytool --token={SECRET} deploy {SECRET}"));
        assert!(answer.is_some(), "an unlisted program must be asked about");
    }
    rig.ask("othertool --x");
    let report = rig.report();
    let found = report["candidates"].as_array().unwrap();
    assert_eq!(found.len(), 1, "{report}");
    assert_eq!(found[0]["shape"], "mytool --token");
    assert_eq!(found[0]["asked"], MIN_COUNT);
    assert!(
        report["meaning"]
            .as_str()
            .unwrap()
            .contains("not how many were approved")
    );
    assert!(
        !rig.everything_on_disk().contains(SECRET),
        "a secret reached the state directory"
    );
    assert!(!report.to_string().contains(SECRET));
}

#[test]
fn a_compound_line_counts_each_unlisted_program_and_ignores_listed_ones() {
    let rig = Rig::new();
    for _ in 0..MIN_COUNT {
        rig.ask("ls && alpha --a ; beta --b");
    }
    let report = rig.report();
    let shapes: Vec<&str> = report["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["shape"].as_str().unwrap())
        .collect();
    assert_eq!(shapes, ["alpha --a", "beta --b"]);
}

#[test]
fn counting_changes_no_answer_and_a_listed_command_is_not_counted() {
    let rig = Rig::new();
    let first = rig.ask("mytool --x").unwrap();
    for _ in 0..10 {
        let again = rig.ask("mytool --x").unwrap();
        assert_eq!(again, first, "the answer depends on how often it was asked");
    }
    for _ in 0..5 {
        assert!(rig.ask("ls").is_none());
    }
    assert!(
        rig.report()["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["shape"] != "ls")
    );
}

#[test]
fn a_damaged_or_forged_book_gives_an_empty_report_and_the_hook_still_asks() {
    let rig = Rig::new();
    rig.ask("mytool --x");
    let file = rig.state.join("invocations.json");
    for bad in [
        "{ broken",
        "{\"version\":2,\"shapes\":{\"forged\":{\"count\":9,\"first\":1,\"last\":1}}}",
        &"x".repeat(3 * 1024 * 1024),
    ] {
        std::fs::write(&file, bad).unwrap();
        assert_eq!(rig.report()["candidates"].as_array().unwrap().len(), 0);
        assert!(
            rig.ask("mytool --x").is_some(),
            "a damaged book silenced the question"
        );
    }
}

#[test]
fn the_book_is_bounded() {
    let rig = Rig::new();
    let many: String = (0..2100)
        .map(|n| format!("\"p{n}\":{{\"count\":3,\"first\":1,\"last\":1}}"))
        .collect::<Vec<_>>()
        .join(",");
    std::fs::create_dir_all(&rig.state).unwrap();
    std::fs::write(
        rig.state.join("invocations.json"),
        format!("{{\"version\":1,\"shapes\":{{{many}}}}}"),
    )
    .unwrap();
    rig.ask("brand-new-program --x");
    let after = std::fs::read_to_string(rig.state.join("invocations.json")).unwrap();
    assert!(
        !after.contains("brand-new-program"),
        "a full book took a new shape"
    );
    let _ = Registry::open(&rig.state);
}

#[test]
fn promotions_needs_a_state_directory_and_cannot_be_combined() {
    let rig = Rig::new();
    let (code, _, err) = rig.engine(&["--no-state", "--promotions"], None);
    assert_ne!(code, 0);
    assert!(err.contains("state"), "{err}");
    let (code, _, err) = rig.engine(&["--promotions", "--scan"], None);
    assert_ne!(code, 0);
    assert!(err.contains("cannot be combined"), "{err}");
}
