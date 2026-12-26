//! Evidence validity: what a record still proves, and what sets it aside.

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use super::*;

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(["-c", "user.email=t@example.com", "-c", "user.name=t", "-C"])
        .arg(dir)
        .args(args)
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    std::fs::write(dir.path().join("a.rs"), "fn a() {}").unwrap();
    std::fs::write(dir.path().join(".gitignore"), "target/\n").unwrap();
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-qm", "one"]);
    dir
}

fn run(cwd: &str, tree: Option<String>, at: u64) -> Value {
    json!({"k": "evidence", "e": "tests_passed", "cmd": "cargo test", "cwd": cwd,
           "scope": "full", "at": at, "constitution": "v1", "tree": tree})
}

fn here<'a>(cwd: &'a str, at: u64) -> Here<'a> {
    Here {
        cwd: Some(cwd),
        constitution: Some("v1"),
        now: at,
    }
}

#[test]
fn only_a_command_with_no_narrowing_words_runs_the_whole_suite() {
    assert!(runs_whole_suite(&[]));
    assert!(runs_whole_suite(&[
        "--workspace",
        "--release",
        "--no-fail-fast"
    ]));
    assert!(runs_whole_suite(&["./..."]));
    for narrowed in [
        vec!["-p", "veritas-engine"],
        vec!["--package", "x"],
        vec!["--lib"],
        vec!["--test", "hooks"],
        vec!["some_test_name"],
        vec!["--", "--ignored"],
        vec!["tests/test_one.py"],
        // A toolchain other than the pinned one, and a narrowed feature set, are not the suite the
        // constitution asks to see pass.
        vec!["+nightly", "--workspace"],
        vec!["+1.95.0", "--workspace"],
        vec!["--workspace", "--features", "x"],
        vec!["--workspace", "--no-default-features"],
        vec!["--workspace", "--target", "x86_64-pc-windows-gnu"],
    ] {
        assert!(!runs_whole_suite(&narrowed), "{narrowed:?}");
    }
}

#[test]
fn a_session_file_name_must_be_plain() {
    let dir = Path::new("/state");
    assert!(session_file(dir, "a1-b_2").is_some());
    for bad in ["", "../x", "a/b", "a b", &"x".repeat(129)] {
        assert!(session_file(dir, bad).is_none(), "{bad}");
    }
}

#[test]
fn evidence_stands_until_something_sets_it_aside() {
    let records = [run("/p", None, 100)];
    let view = session_view(&records, &here("/p", 200));
    assert_eq!(view.evidence.get("tests_passed").unwrap(), "cargo test");
    assert!(view.rejected.is_empty());
}

#[test]
fn another_directory_another_constitution_a_partial_run_and_age_each_set_it_aside() {
    let mut other_constitution = run("/p", None, 100);
    other_constitution["constitution"] = json!("v0");
    let mut partial = run("/p", None, 100);
    partial["scope"] = json!("partial");
    let cases = [
        (run("/q", None, 100), 200, "another directory"),
        (other_constitution, 200, "another version"),
        (partial, 200, "part of the suite"),
        (
            run("/p", None, 100),
            100 + EVIDENCE_TTL_SECS + 1,
            "12 hours",
        ),
    ];
    for (record, at, why) in cases {
        let view = session_view(&[record], &here("/p", at));
        assert!(view.evidence.is_empty(), "{why}");
        assert!(
            view.rejected.iter().any(|r| r.contains(why)),
            "{why}: {:?}",
            view.rejected
        );
    }
}

#[test]
fn an_edit_seen_after_the_run_clears_it_and_a_run_after_the_edit_restores_it() {
    let edit = json!({"k": "action", "c": "edit_source"});
    let view = session_view(&[run("/p", None, 1), edit.clone()], &here("/p", 2));
    assert!(view.evidence.is_empty());
    assert!(view.rejected.iter().any(|r| r.contains("edit")));
    let view = session_view(
        &[run("/p", None, 1), edit, run("/p", None, 3)],
        &here("/p", 4),
    );
    assert!(view.evidence.contains_key("tests_passed"));
}

#[test]
fn reading_and_running_tests_do_not_clear_evidence() {
    let records = [
        run("/p", None, 1),
        json!({"k": "action", "c": "read_files"}),
        json!({"k": "action", "c": "run_tests"}),
    ];
    assert!(
        session_view(&records, &here("/p", 2))
            .evidence
            .contains_key("tests_passed")
    );
}

#[test]
fn the_fingerprint_follows_content_not_commits_or_ignored_files() {
    let dir = repo();
    let before = tree_fingerprint(dir.path()).unwrap();
    // A commit that changes no file leaves the work tree as it was.
    git(
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "empty"],
    );
    assert_eq!(tree_fingerprint(dir.path()).unwrap(), before);
    // Build output is ignored.
    std::fs::create_dir_all(dir.path().join("target")).unwrap();
    std::fs::write(dir.path().join("target/out"), "x").unwrap();
    assert_eq!(tree_fingerprint(dir.path()).unwrap(), before);
    // An edit, a new file, a deletion each change it; undoing the edit restores it.
    std::fs::write(dir.path().join("a.rs"), "fn a() { 1; }").unwrap();
    let edited = tree_fingerprint(dir.path()).unwrap();
    assert_ne!(edited, before);
    std::fs::write(dir.path().join("a.rs"), "fn a() {}").unwrap();
    assert_eq!(tree_fingerprint(dir.path()).unwrap(), before);
    std::fs::write(dir.path().join("b.rs"), "").unwrap();
    assert_ne!(tree_fingerprint(dir.path()).unwrap(), before);
    std::fs::remove_file(dir.path().join("b.rs")).unwrap();
    std::fs::remove_file(dir.path().join("a.rs")).unwrap();
    assert_ne!(tree_fingerprint(dir.path()).unwrap(), before);
}

#[test]
fn a_directory_that_is_not_a_work_tree_has_no_fingerprint() {
    let dir = tempfile::tempdir().unwrap();
    assert!(tree_fingerprint(dir.path()).is_none());
}

#[test]
fn an_edit_the_hook_never_saw_invalidates_the_run() {
    let dir = repo();
    let cwd = dir.path().to_str().unwrap().to_owned();
    let tree = tree_fingerprint(dir.path());
    let records = [run(&cwd, tree, 1)];
    assert!(
        session_view(&records, &here(&cwd, 2))
            .evidence
            .contains_key("tests_passed")
    );
    // Edited by a program, a pull, an editor: no tool call, no action record.
    std::fs::write(dir.path().join("a.rs"), "fn changed() {}").unwrap();
    let view = session_view(&records, &here(&cwd, 2));
    assert!(view.evidence.is_empty());
    assert!(
        view.rejected
            .iter()
            .any(|r| r.contains("working tree changed"))
    );
}

#[test]
fn a_report_says_why_nothing_is_shared_and_what_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let none = observe(None, Some("s"), Some("/p"), Some("v1"));
    assert_eq!(none.report["shared"], false);
    assert!(
        none.report["what_to_do"]
            .as_str()
            .unwrap()
            .contains("--state")
    );
    let no_session = observe(Some(dir.path()), None, Some("/p"), Some("v1"));
    assert_eq!(no_session.report["shared"], false);
    assert!(
        no_session.report["why_not"]
            .as_str()
            .unwrap()
            .contains("session id")
    );
    let bad = observe(Some(dir.path()), Some("../x"), Some("/p"), Some("v1"));
    assert_eq!(bad.report["shared"], false);
    assert!(bad.facts.is_empty());
    let empty = observe(Some(dir.path()), Some("s"), Some("/p"), Some("v1"));
    assert_eq!(empty.report["shared"], true);
    assert!(
        empty.report["what_to_do"]
            .as_str()
            .unwrap()
            .contains("whole test suite")
    );
}

#[test]
fn a_session_past_the_cap_is_compacted_and_says_how_much_was_dropped() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..MAX_RECORDS + 5 {
        append(
            dir.path(),
            "s",
            &json!({"k": "action", "c": "read_files", "n": i}),
        )
        .unwrap();
    }
    // The file never exceeds its cap, and nothing was dropped without a count.
    assert!(read_records(dir.path(), "s").len() < MAX_RECORDS);
    let seen = observe(Some(dir.path()), Some("s"), Some("/p"), None);
    assert!(seen.report["compacted"].as_u64().unwrap() >= MAX_RECORDS as u64 - 1);
}

#[test]
fn one_directory_has_one_key_whatever_its_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().to_str().unwrap().to_owned();
    assert_eq!(dir_key(&plain), dir_key(&format!("{plain}/")));
    assert_eq!(dir_key(&plain), dir_key(&format!("{plain}/./")));
    // A directory that is not there still gets a stable key.
    let gone = format!("{plain}/missing/");
    assert_eq!(dir_key(&gone), dir_key(&format!("{plain}/missing")));
    // And a different directory a different one: the key must not collapse scopes.
    assert_ne!(dir_key(&plain), dir_key(&gone));
}

#[cfg(unix)]
#[test]
fn a_symlinked_spelling_of_the_directory_is_the_same_scope() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert_eq!(
        dir_key(real.to_str().unwrap()),
        dir_key(link.to_str().unwrap())
    );
}

// ---- the write path: compaction, concurrency, retention, failure ------------------------------

mod store {
    use super::*;
    use proptest::prelude::*;

    fn here() -> Here<'static> {
        Here {
            cwd: None,
            constitution: None,
            now: 1_000,
        }
    }

    fn record() -> impl Strategy<Value = Json> {
        prop_oneof![
            prop::sample::select(vec![
                "read_files",
                "edit_source",
                "modify_ci",
                "run_tests",
                "push"
            ])
            .prop_map(|c| json!({"k": "action", "c": c})),
            (
                prop::sample::select(vec!["tests_passed", "lint_passed"]),
                prop::sample::select(vec!["full", "partial"]),
                0u64..3,
                prop::sample::select(vec![900u64, 1u64]),
            )
                .prop_map(|(e, scope, n, at)| json!({
                    "k": "evidence", "e": e, "cmd": format!("cmd{n}"), "scope": scope,
                    "at": at
                })),
            Just(json!({"k": "noise"})),
        ]
    }

    proptest! {
        /// Compaction never changes what the session proves: the same action classes and the
        /// same evidence standing, for any history.
        #[test]
        fn compaction_preserves_what_the_session_proves(records in prop::collection::vec(record(), 0..60)) {
            let before = session_view(&records, &here());
            let after = session_view(&compact(&records), &here());
            prop_assert_eq!(before.actions, after.actions);
            prop_assert_eq!(before.evidence, after.evidence);
        }

        /// Compacting twice is compacting once.
        #[test]
        fn compaction_is_idempotent(records in prop::collection::vec(record(), 0..60)) {
            let once = compact(&records);
            let twice = compact(&once);
            prop_assert_eq!(&once, &twice);
        }
    }

    #[test]
    fn compaction_drops_evidence_an_edit_already_cleared_and_counts_it() {
        let records = vec![
            json!({"k": "evidence", "e": "tests_passed", "cmd": "old", "scope": "full", "at": 1}),
            json!({"k": "action", "c": "edit_source"}),
            json!({"k": "evidence", "e": "tests_passed", "cmd": "new", "scope": "full", "at": 1}),
        ];
        let out = compact(&records);
        let view = session_view(&out, &here());
        assert_eq!(view.evidence["tests_passed"], "new");
        assert_eq!(view.compacted, 1);
        assert!(out.iter().all(|r| r["cmd"] != "old"));
    }

    #[test]
    fn many_processes_appending_lose_nothing_and_interleave_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().to_path_buf();
        let handles: Vec<_> = (0..8)
            .map(|t| {
                let state = state.clone();
                std::thread::spawn(move || {
                    for n in 0..100 {
                        append(
                            &state,
                            "s",
                            &json!({"k": "action", "c": "read_files", "t": t, "n": n}),
                        )
                        .unwrap();
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        let text = std::fs::read_to_string(state.join("s.jsonl")).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 800);
        for line in &lines {
            serde_json::from_str::<Json>(line).expect("a whole record per line");
        }
    }

    #[test]
    fn appending_while_compacting_loses_no_new_record() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().to_path_buf();
        let filler: String = (0..MAX_RECORDS - 5)
            .map(|n| format!("{}\n", json!({"k": "action", "c": "read_files", "n": n})))
            .collect();
        std::fs::write(state.join("s.jsonl"), filler).unwrap();
        let handles: Vec<_> = (0..4)
            .map(|t| {
                let state = state.clone();
                std::thread::spawn(move || {
                    for n in 0..30 {
                        let e = json!({"k": "evidence", "e": format!("k{t}"), "cmd": format!("c{n}"),
                                       "scope": "full", "at": 1});
                        append(&state, "s", &e).unwrap();
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        let view = session_view(&read_records(&state, "s"), &here());
        // The last command of every thread survived the compaction that happened mid-run.
        for t in 0..4 {
            assert_eq!(view.evidence[&format!("k{t}")], "c29");
        }
    }

    #[test]
    fn a_failed_append_says_so() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            append(dir.path(), "bad/name", &json!({})),
            Err(AppendError::BadSession)
        );
        // The state "directory" is a file: nothing can be recorded, and the caller is told.
        let blocker = dir.path().join("file");
        std::fs::write(&blocker, "x").unwrap();
        assert!(matches!(
            append(&blocker, "s", &json!({"k": "action", "c": "x"})),
            Err(AppendError::Io(_))
        ));
    }

    #[test]
    fn old_session_files_are_pruned_and_other_files_are_not() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.jsonl", "a.lock", "keep.txt"] {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        // Everything is "from the past" relative to a far-future clock.
        prune(dir.path(), now() + 40 * 24 * 3600, 30 * 24 * 3600);
        assert!(!dir.path().join("a.jsonl").exists());
        assert!(!dir.path().join("a.lock").exists());
        assert!(dir.path().join("keep.txt").exists());
        // And a recent file stays.
        std::fs::write(dir.path().join("b.jsonl"), "x").unwrap();
        prune(dir.path(), now(), 30 * 24 * 3600);
        assert!(dir.path().join("b.jsonl").exists());
    }
}

#[test]
fn the_fingerprint_sees_an_edit_when_asked_from_a_subdirectory() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("sub/a.rs"), "one").unwrap();
    std::fs::write(root.join("top.rs"), "one").unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "c"]);
    let sub = root.join("sub");
    let before = tree_fingerprint(&sub).unwrap();
    std::fs::write(root.join("sub/a.rs"), "two").unwrap();
    assert_ne!(
        before,
        tree_fingerprint(&sub).unwrap(),
        "edit in the subdirectory"
    );
    let before = tree_fingerprint(&sub).unwrap();
    std::fs::write(root.join("top.rs"), "two").unwrap();
    assert_ne!(
        before,
        tree_fingerprint(&sub).unwrap(),
        "edit above the subdirectory"
    );
    // The same tree gives the same hash from the root and from a subdirectory.
    assert_eq!(tree_fingerprint(&root), tree_fingerprint(&sub));
}

#[test]
fn evidence_recorded_on_a_hashed_tree_is_set_aside_when_the_tree_can_no_longer_be_hashed() {
    // The record has a tree hash; the directory it is asked about is not a work tree any more
    // (or git fails, or a file is unreadable): the comparison cannot be made, so it is not passed.
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().to_str().unwrap().to_owned();
    let record = |tree: Option<&str>| {
        json!({"k": "evidence", "e": "tests_passed", "cmd": "cargo test", "scope": "full",
               "cwd": cwd, "at": 1_000, "tree": tree})
    };
    let here = Here {
        cwd: Some(&cwd),
        constitution: None,
        now: 1_000,
    };
    let hashed = session_view(&[record(Some("abc"))], &here);
    assert!(hashed.evidence.is_empty(), "{:?}", hashed.evidence);
    assert!(
        hashed
            .rejected
            .iter()
            .any(|r| r.contains("could not be compared"))
    );
    // A tree that never had a hash keeps the documented behaviour: kept, "not compared".
    let never = session_view(&[record(None)], &here);
    assert_eq!(never.evidence["tests_passed"], "cargo test");
    assert!(!never.tree_checked);
}

#[test]
fn trimming_old_evidence_keeps_the_only_record_of_a_kind() {
    let mut records = vec![
        json!({"k": "evidence", "e": "lint_passed", "cmd": "cargo clippy", "scope": "full", "at": 900}),
    ];
    records.extend((0..MAX_RECORDS).map(|n| {
        json!({"k": "evidence", "e": "tests_passed", "cmd": format!("t{n}"), "scope": "full", "at": 900})
    }));
    let compacted = compact(&records);
    assert!(compacted.len() <= MAX_RECORDS / 2 + 2);
    let view = |rs: &[Json]| {
        session_view(
            rs,
            &Here {
                cwd: None,
                constitution: None,
                now: 1_000,
            },
        )
    };
    assert_eq!(view(&records).evidence, view(&compacted).evidence);
    assert_eq!(view(&compacted).evidence["lint_passed"], "cargo clippy");
}

#[test]
fn a_run_from_a_subdirectory_counts_for_the_same_work_tree_and_another_repository_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    std::fs::create_dir_all(root.join("crates/foo")).unwrap();
    std::fs::write(root.join("crates/foo/a.rs"), "x").unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "c"]);
    let other = tempfile::tempdir().unwrap();
    let other_root = other.path().canonicalize().unwrap();
    git(&other_root, &["init", "-q"]);

    let sub = root.join("crates/foo");
    let tree = tree_fingerprint(&sub);
    let record = json!({"k": "evidence", "e": "tests_passed", "cmd": "cargo test --workspace",
        "scope": "full", "cwd": sub, "at": 1_000, "tree": tree});
    let ask = |cwd: &Path| {
        let cwd = cwd.to_str().unwrap().to_owned();
        session_view(
            std::slice::from_ref(&record),
            &Here {
                cwd: Some(&cwd),
                constitution: None,
                now: 1_000,
            },
        )
    };
    // The server starts at the repository root, the agent ran tests from a subdirectory.
    assert_eq!(
        ask(&root).evidence["tests_passed"],
        "cargo test --workspace"
    );
    assert!(ask(&other_root).evidence.is_empty());
}

#[test]
fn only_a_check_named_like_one_becomes_an_observed_entity_name() {
    let report = json!({"standing": {
        "tests_passed": "cargo test",
        "bad:name": "x",
        "Upper": "x",
        "a\nb": "x",
    }});
    let names = observed_entities(&report, None, None);
    assert_eq!(names, ["obs:tests_passed:untracked"]);
    assert!(observed_entities(&json!({"shared": false}), None, None).is_empty());
}

#[test]
fn the_tree_a_decision_checked_is_the_tree_its_record_names() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    std::fs::write(root.join("a.rs"), "x").unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "c"]);
    let cwd = root.to_str().unwrap().to_owned();
    let fresh = tree_fingerprint(&root).unwrap();
    let report = json!({"standing": {"tests_passed": "cargo test"}});

    // `session_view` keeps the fingerprint it compared with.
    let record = |tree: Option<&str>| {
        json!({"k": "evidence", "e": "tests_passed", "cmd": "cargo test", "scope": "full",
               "cwd": cwd, "at": 1_000, "tree": tree})
    };
    let here = Here {
        cwd: Some(&cwd),
        constitution: None,
        now: 1_000,
    };
    assert_eq!(
        session_view(&[record(Some(&fresh))], &here).tree,
        Some(Some(fresh.clone()))
    );
    assert_eq!(session_view(&[record(None)], &here).tree, None, "not read");

    // The names carry the tree that was read, not one read again now: an edit between the two
    // reads (or a read that failed) cannot make the record name another tree.
    let checked = Some("0123456789abcdef".to_owned());
    assert_eq!(
        observed_entities(&report, Some(&checked), Some(&cwd)),
        ["obs:tests_passed:0123456789ab"]
    );
    assert_eq!(
        observed_entities(&report, Some(&None), Some(&cwd)),
        ["obs:tests_passed:untracked"]
    );
    // Nothing was read yet: it is read here, once, for the names.
    assert_eq!(
        observed_entities(&report, None, Some(&cwd)),
        [format!("obs:tests_passed:{}", &fresh[..12])]
    );
    // Nothing stands: nothing to name, and no read.
    let empty = json!({"standing": {}});
    assert!(observed_entities(&empty, None, Some(&cwd)).is_empty());
}

/// A directory tree built from `(path, contents)` pairs.
fn tree_of(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let full = dir.path().join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }
    dir
}

const PACKAGE: &str = "[package]\nname = \"a\"\nversion = \"0.0.0\"\n";
const VIRTUAL: &str = "[workspace]\nmembers = [\"a\", \"b\"]\n";

#[test]
fn a_bare_cargo_test_is_the_whole_suite_only_where_cargo_would_run_every_crate() {
    let everything = |dir: &Path, rel: &str| cargo_runs_everything(Some(&dir.join(rel)));
    // A package with no workspace above it is the whole project.
    let alone = tree_of(&[("Cargo.toml", PACKAGE), ("src/lib.rs", "")]);
    assert!(everything(alone.path(), ""));
    assert!(everything(alone.path(), "src"));
    // The root of a virtual workspace tests every member; so does a directory under it.
    let root = tree_of(&[
        ("Cargo.toml", VIRTUAL),
        ("a/Cargo.toml", PACKAGE),
        ("b/Cargo.toml", PACKAGE),
        ("docs/readme.md", ""),
    ]);
    assert!(everything(root.path(), ""));
    assert!(everything(root.path(), "docs"));
    // A member tests itself only, wherever in it the command ran.
    assert!(!everything(root.path(), "a"));
    assert!(!everything(root.path(), "a/src"));
    // A root package that also declares members tests the root package only.
    let rooted = tree_of(&[
        (
            "Cargo.toml",
            &format!("{PACKAGE}\n[workspace]\nmembers = [\"a\"]\n"),
        ),
        ("a/Cargo.toml", PACKAGE),
    ]);
    assert!(!everything(rooted.path(), ""));
    // `default-members` narrows a virtual root.
    let narrowed = tree_of(&[
        (
            "Cargo.toml",
            &format!("{VIRTUAL}default-members = [\"a\"]\n"),
        ),
        ("a/Cargo.toml", PACKAGE),
    ]);
    assert!(!everything(narrowed.path(), ""));
}

#[test]
fn what_the_scan_cannot_be_sure_of_is_partial() {
    let empty = tree_of(&[("src/lib.rs", "")]);
    assert!(!cargo_runs_everything(Some(empty.path())), "no manifest");
    assert!(!cargo_runs_everything(None), "no directory");
    let big = tree_of(&[(
        "Cargo.toml",
        &format!("{PACKAGE}# {}\n", "x".repeat(70_000)),
    )]);
    assert!(
        !cargo_runs_everything(Some(big.path())),
        "oversized manifest"
    );
    // A header in a comment is not a header: this stays a package, not a virtual workspace.
    let commented = tree_of(&[("Cargo.toml", &format!("{PACKAGE}# [workspace]\n"))]);
    assert!(cargo_runs_everything(Some(commented.path())));
    let sneaky = tree_of(&[("Cargo.toml", "# [package]\n[workspace]\nmembers = []\n")]);
    assert!(cargo_runs_everything(Some(sneaky.path())), "virtual root");
    // A manifest above that cannot be read is not assumed to be harmless.
    let unreadable = tree_of(&[("Cargo.toml", "\u{0}"), ("a/Cargo.toml", PACKAGE)]);
    assert!(!cargo_runs_everything(Some(&unreadable.path().join("a"))));
}

#[test]
fn the_flags_and_the_place_decide_together() {
    let root = tree_of(&[
        ("Cargo.toml", VIRTUAL),
        ("a/Cargo.toml", PACKAGE),
        ("b/Cargo.toml", PACKAGE),
    ]);
    let (here, member) = (root.path(), root.path().join("a"));
    // `--workspace` is the whole suite from anywhere.
    assert!(runs_whole_suite_in(
        "cargo test",
        &["--workspace"],
        Some(&member)
    ));
    assert!(runs_whole_suite_in(
        "cargo test",
        &["--all", "--no-fail-fast"],
        Some(&member)
    ));
    // Narrowing words stay narrowing, even at the root.
    for narrowed in [
        vec!["-p", "a"],
        vec!["--workspace", "--exclude", "b"],
        vec!["--manifest-path", "a/Cargo.toml"],
        vec!["--lib"],
    ] {
        assert!(
            !runs_whole_suite_in("cargo test", &narrowed, Some(here)),
            "{narrowed:?}"
        );
    }
    // A bare `cargo test` depends on where it ran.
    assert!(runs_whole_suite_in("cargo test", &[], Some(here)));
    assert!(runs_whole_suite_in(
        "cargo test",
        &["--release"],
        Some(here)
    ));
    assert!(!runs_whole_suite_in("cargo test", &[], Some(&member)));
    assert!(!runs_whole_suite_in("cargo test", &[], None));
    // Other runners are decided by their words alone.
    assert!(runs_whole_suite_in("go test", &["./..."], None));
    assert!(!runs_whole_suite_in("pytest", &["tests/test_one.py"], None));
}
