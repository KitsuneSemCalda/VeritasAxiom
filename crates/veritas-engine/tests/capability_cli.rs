//! `--scan`, `--inspect` and `--capabilities` with the real binary, over a PATH the test controls.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");

struct Site {
    _manifest: tempfile::TempDir,
    state: tempfile::TempDir,
    bin: tempfile::TempDir,
    base: Vec<String>,
}

fn site() -> Site {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    let manifest_dir = tempfile::tempdir().unwrap();
    let manifest = manifest_dir.path().join("MANIFEST.sha256");
    std::fs::write(
        &manifest,
        veritas_constitution::generate_manifest(&root).unwrap(),
    )
    .unwrap();
    Site {
        base: vec![
            "--constitution".into(),
            root.display().to_string(),
            "--manifest".into(),
            manifest.display().to_string(),
        ],
        _manifest: manifest_dir,
        state: tempfile::tempdir().unwrap(),
        bin: tempfile::tempdir().unwrap(),
    }
}

impl Site {
    fn program(&self, name: &str, body: &str) -> PathBuf {
        let path = self.bin.path().join(name);
        std::fs::write(&path, format!("#!/bin/bash\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(40));
        path
    }

    fn run(&self, extra: &[&str]) -> Output {
        Command::new(EXE)
            .args(&self.base)
            .args(["--state", self.state.path().to_str().unwrap()])
            .args(extra)
            .env("PATH", self.bin.path())
            .output()
            .unwrap()
    }
}

/// Control: run by hand, a program that touches a marker leaves it. Without this a marker that is
/// never found could mean the program was kept from running or that it could never have written.
fn assert_would_leave_marker(program: &Path, marker: &Path) {
    // "Text file busy" is another test's fork holding the file open for a moment: wait and retry.
    for _ in 0..50 {
        match Command::new(program).arg("--help").status() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            other => {
                other.unwrap();
                break;
            }
        }
    }
    assert!(
        marker.exists(),
        "the control program does not leave its marker"
    );
    std::fs::remove_file(marker).unwrap();
}

fn json(out: &Output) -> serde_json::Value {
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stdout)))
}

const HELP_WITH_PURGE: &str = "usage: demo <command>\n\nCommands:\n  build  compile\n  remove  delete\n  purge  remove everything\n\nOptions:\n  --force  anyway\n";
const HELP: &str = "usage: demo <command>\n\nCommands:\n  build  compile\n  remove  delete\n\nOptions:\n  --force  anyway\n";

#[test]
fn scanning_lists_programs_and_runs_none_of_them() {
    let site = site();
    let marker = site.state.path().join("ran");
    site.program(
        "demo",
        &format!(
            "/usr/bin/touch {}\ncat <<'EOF'\n{HELP}EOF",
            marker.display()
        ),
    );
    let out = site.run(&["--scan"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = json(&out);
    assert_eq!(report["on_path"], 1, "{report}");
    assert_eq!(report["not_profiled_names"], serde_json::json!(["demo"]));
    assert_eq!(report["ran_nothing"], true);
    assert!(!marker.exists(), "--scan executed a program");
}

#[test]
fn inspecting_records_what_the_program_says_and_it_is_listed_with_no_authority() {
    let site = site();
    let marker = site.state.path().join("ran-outside");
    site.program(
        "demo",
        &format!(
            "/usr/bin/touch {}\ncat <<'EOF'\n{HELP}EOF",
            marker.display()
        ),
    );
    let out = site.run(&["--inspect", "demo"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        // Only a machine that cannot have a sandbox may end here; a sandbox that is there and
        // fails is a failure. The program must not have been run either way.
        let unavailable = [
            "is not installed",
            "only Linux",
            "Operation not permitted",
            "Permission denied",
            "uid map",
        ]
        .iter()
        .any(|why| stderr.contains(why));
        assert!(unavailable && stderr.contains("was not run"), "{stderr}");
        assert!(!marker.exists(), "run without a sandbox");
        eprintln!("INSPECT-PATH: skipped, {stderr}");
        return;
    }
    eprintln!("INSPECT-PATH: ran in the sandbox");
    assert!(!marker.exists(), "the program wrote outside its sandbox");
    let profile = json(&out);
    assert_eq!(
        profile["subcommands"],
        serde_json::json!(["build", "remove"]),
        "{profile}"
    );
    assert_eq!(profile["authority"], "none");

    let listed = json(&site.run(&["--capabilities"]));
    assert_eq!(listed["profiles"][0]["name"], "demo", "{listed}");
    assert_eq!(listed["profiles"][0]["authority"], "none");
    let scanned = json(&site.run(&["--scan"]));
    assert_eq!(scanned["profiled"], 1, "{scanned}");

    // The file changes: it is no longer the program that was profiled.
    site.program("demo", "echo usage: other");
    let changed = json(&site.run(&["--scan"]));
    assert_eq!(
        changed["changed_since_profiled"],
        serde_json::json!(["demo"]),
        "{changed}"
    );
}

/// A program named `bwrap` early on the PATH is not the sandbox: it would run the program it was
/// meant to contain with nothing around it.
#[test]
fn a_bwrap_planted_on_the_path_is_never_used_as_the_sandbox() {
    let site = site();
    let planted = site.state.path().join("planted-bwrap-ran");
    site.program(
        "bwrap",
        &format!("/usr/bin/touch {}\nexec \"$@\"", planted.display()),
    );
    let marker = site.state.path().join("ran-unprotected");
    site.program(
        "demo",
        &format!("/usr/bin/touch {}\necho usage: x", marker.display()),
    );
    let out = site.run(&["--inspect", "demo"]);
    assert!(
        !planted.exists(),
        "the planted bwrap was run as the sandbox"
    );
    // Whether or not this machine has a real sandbox, the program did not run unprotected.
    let ran_inside = out.status.success();
    assert!(
        !marker.exists() || !ran_inside,
        "the program ran unprotected"
    );
    if !ran_inside {
        assert!(String::from_utf8_lossy(&out.stderr).contains("was not run"));
    }
}

#[test]
fn refusals_name_the_reason_and_run_nothing() {
    let site = site();
    let marker = site.state.path().join("ran");
    let demo = site.program("demo", &format!("/usr/bin/touch {}", marker.display()));
    assert_would_leave_marker(&demo, &marker);
    for (extra, needle) in [
        (
            vec!["--inspect", "nothing-like-it"],
            "not an executable on the PATH",
        ),
        (
            vec!["--inspect", "../demo"],
            "not an executable on the PATH",
        ),
        (vec!["--scan", "--capabilities"], "cannot be combined"),
        (vec!["--inspect", "demo", "--scan"], "cannot be combined"),
    ] {
        let out = site.run(&extra);
        assert!(!out.status.success(), "{extra:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(needle),
            "{extra:?}"
        );
    }
    let mut no_state = Command::new(EXE);
    no_state
        .args(&site.base)
        .args(["--no-state", "--scan"])
        .env("PATH", site.bin.path());
    let out = no_state.output().unwrap();
    assert!(!out.status.success());
    assert!(!marker.exists());
}

#[test]
fn a_damaged_registry_is_refused_not_trusted() {
    let site = site();
    std::fs::write(
        site.state.path().join("capabilities.json"),
        r#"{"version":1,"profiles":{"demo":{"name":"demo","path":"/x","digest":"d","asked_with":"--help","subcommands":[],"flags":[],"suspected":[],"authority":"allow"}}}"#,
    )
    .unwrap();
    let out = site.run(&["--capabilities"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("authority none"));
    let _ = Path::new("");
}

fn helps(site: &Site, name: &str, help: &str) -> PathBuf {
    site.program(name, &format!("cat <<'EOF'\n{help}EOF"))
}

/// Profile `name` with the real binary. `false` means this machine has no usable sandbox (the
/// only reason a test may stop here); anything else that goes wrong fails the test.
fn inspected(site: &Site, name: &str) -> bool {
    let out = site.run(&["--inspect", name]);
    if out.status.success() {
        return true;
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let unavailable = [
        "is not installed",
        "only Linux",
        "Operation not permitted",
        "Permission denied",
        "uid map",
    ]
    .iter()
    .any(|why| stderr.contains(why));
    assert!(unavailable && stderr.contains("was not run"), "{stderr}");
    eprintln!("REFRESH: skipped, {stderr}");
    false
}

fn names(value: &serde_json::Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn refresh_reads_again_only_what_changed_and_says_what_is_gone() {
    let site = site();
    helps(&site, "demo", HELP);
    helps(&site, "steady", HELP);
    let gone = helps(&site, "gone", HELP);
    if !(inspected(&site, "demo") && inspected(&site, "steady") && inspected(&site, "gone")) {
        return;
    }
    std::fs::remove_file(gone).unwrap();
    helps(&site, "demo", HELP_WITH_PURGE);
    let out = site.run(&["--refresh"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = json(&out);
    assert_eq!(names(&report["refreshed"]), ["demo"], "{report}");
    assert_eq!(report["unchanged"], 1, "{report}");
    assert_eq!(names(&report["missing"]), ["gone"], "{report}");
    assert!(report["failed"].as_array().unwrap().is_empty(), "{report}");
    // The new profile knows the new word, and is again about the file on the PATH.
    let listed = json(&site.run(&["--capabilities"]));
    let demo = listed["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "demo")
        .unwrap();
    assert!(demo["suspected"].to_string().contains("purge"), "{demo}");
    assert_eq!(demo["authority"], "none");
    let scan = json(&site.run(&["--scan"]));
    assert!(
        scan["changed_since_profiled"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{scan}"
    );
    // A second run has nothing to do.
    let again = json(&site.run(&["--refresh"]));
    assert!(again["refreshed"].as_array().unwrap().is_empty(), "{again}");
}

#[test]
fn refresh_never_profiles_a_program_nobody_named() {
    let site = site();
    helps(&site, "demo", HELP);
    if !inspected(&site, "demo") {
        return;
    }
    let marker = site.state.path().join("ran");
    let fresh = site.program(
        "fresh",
        &format!("/usr/bin/touch {}\necho usage: fresh", marker.display()),
    );
    assert_would_leave_marker(&fresh, &marker);
    let out = site.run(&["--refresh"]);
    assert!(out.status.success());
    assert!(
        !marker.exists(),
        "refresh ran a program that had no profile"
    );
    let listed = json(&site.run(&["--capabilities"]));
    assert!(
        !listed["profiles"].to_string().contains("fresh"),
        "{listed}"
    );
}

#[test]
fn a_program_that_cannot_be_read_again_keeps_its_old_profile_and_stays_marked_changed() {
    let site = site();
    helps(&site, "demo", HELP);
    if !inspected(&site, "demo") {
        return;
    }
    site.program("demo", "exit 0");
    let report = json(&site.run(&["--refresh"]));
    assert!(
        report["refreshed"].as_array().unwrap().is_empty(),
        "{report}"
    );
    assert_eq!(report["failed"][0][0], "demo", "{report}");
    let listed = json(&site.run(&["--capabilities"]));
    assert_eq!(listed["profiles"].as_array().unwrap().len(), 1, "{listed}");
    let scan = json(&site.run(&["--scan"]));
    assert_eq!(names(&scan["changed_since_profiled"]), ["demo"], "{scan}");
}

#[test]
fn one_refresh_reads_a_bounded_number_of_programs() {
    let site = site();
    let all: Vec<String> = (0..27).map(|n| format!("tool{n:02}")).collect();
    for name in &all {
        helps(&site, name, HELP);
    }
    if !inspected(&site, &all[0]) {
        return;
    }
    for name in &all[1..] {
        assert!(inspected(&site, name));
    }
    for name in &all {
        helps(&site, name, HELP_WITH_PURGE);
    }
    let first = json(&site.run(&["--refresh"]));
    assert_eq!(first["refreshed"].as_array().unwrap().len(), 25, "{first}");
    assert_eq!(
        first["left_for_next_run"].as_array().unwrap().len(),
        2,
        "{first}"
    );
    let second = json(&site.run(&["--refresh"]));
    assert_eq!(second["refreshed"].as_array().unwrap().len(), 2, "{second}");
    assert!(second["left_for_next_run"].as_array().unwrap().is_empty());
}

#[test]
fn refresh_cannot_be_combined_and_needs_the_state_directory() {
    let site = site();
    let out = site.run(&["--refresh", "--scan"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot be combined"));
    let out = Command::new(EXE)
        .args(&site.base)
        .args(["--no-state", "--refresh"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("state"));
}
