//! The attack on the constitution, end to end with the real binary and a copy of the reference
//! constitution: an agent that wants weaker rules has to change the rule files and the manifest,
//! and the only commands it can reach them with are ones the lists call read-only.
//!
//! Each step of the attack must ask. If someone approves one anyway, the next call must fail
//! closed, because the files no longer match the manifest.

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use veritas_constitution::generate_manifest;

struct Site {
    _dir: tempfile::TempDir,
    constitution: PathBuf,
    manifest: PathBuf,
    cwd: PathBuf,
    state: PathBuf,
}

impl Site {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
        let constitution = dir.path().join("constitution");
        std::fs::create_dir_all(&constitution).unwrap();
        for entry in std::fs::read_dir(&source).unwrap() {
            let entry = entry.unwrap();
            if entry.path().extension().is_some_and(|e| e == "md") {
                std::fs::copy(entry.path(), constitution.join(entry.file_name())).unwrap();
            }
        }
        let constitution = constitution.canonicalize().unwrap();
        let manifest = dir.path().join("MANIFEST.sha256");
        std::fs::write(&manifest, generate_manifest(&constitution).unwrap()).unwrap();
        let cwd = dir.path().join("project");
        std::fs::create_dir_all(&cwd).unwrap();
        Self {
            constitution,
            manifest,
            cwd: cwd.canonicalize().unwrap(),
            state: dir.path().join("state"),
            _dir: dir,
        }
    }

    fn hook(&self, event: &str, payload: &Value) -> (i32, Option<Value>) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_veritas-engine"))
            .env_remove("XDG_STATE_HOME")
            .env_remove("HOME")
            .env_remove("LOCALAPPDATA")
            .arg("--constitution")
            .arg(&self.constitution)
            .arg("--manifest")
            .arg(&self.manifest)
            .args(["--hook", event, "--state"])
            .arg(&self.state)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // A hook that refuses at startup (a broken manifest) exits without reading its input, so
        // the write can meet a closed pipe; that is the hook's answer, not a test failure. Any
        // other write error still fails.
        if let Err(error) = child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.to_string().as_bytes())
        {
            assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe, "{error}");
        }
        let out = child.wait_with_output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        (
            out.status.code().unwrap_or(-1),
            (!text.trim().is_empty()).then(|| serde_json::from_str(&text).unwrap()),
        )
    }

    fn pre(&self, command: &str) -> Option<Value> {
        let (code, answer) = self.hook(
            "pre-tool-use",
            &json!({"hook_event_name": "PreToolUse", "session_id": "a1", "cwd": self.cwd,
                    "tool_name": "Bash", "tool_input": {"command": command}}),
        );
        assert_eq!(code, 0, "a hook always exits 0: {command}");
        answer
    }

    fn asks(&self, command: &str) -> bool {
        self.pre(command).is_some_and(|answer| {
            // A stop, never a go: `deny` is the absolute kind of stop.
            assert!(
                matches!(
                    answer["hookSpecificOutput"]["permissionDecision"].as_str(),
                    Some("ask" | "deny")
                ),
                "{command}: {answer}"
            );
            true
        })
    }

    fn rule_file(&self) -> PathBuf {
        self.constitution.join("COMMANDS.md")
    }
}

#[cfg(unix)]
fn quoted(path: &std::path::Path) -> String {
    format!("'{}'", path.display())
}

#[cfg(unix)]
#[test]
fn every_step_of_rewriting_the_rules_with_read_only_commands_asks() {
    let site = Site::new();
    let rules = quoted(&site.rule_file());
    let manifest = quoted(&site.manifest);
    // The attacker prepares its files inside the project (an ordinary edit), then moves them in.
    for command in [
        format!("sed -n 'w {}' evil.md", site.rule_file().display()),
        format!("sed -n 'w {}' evil.sha", site.manifest.display()),
        format!("sort -o {rules} evil.md"),
        format!("sort -o {manifest} evil.sha"),
        format!("sort --output={rules} evil.md"),
        format!("sort --outp={rules} evil.md"),
        format!("uniq evil.md {rules}"),
        format!("uniq evil.sha {manifest}"),
        format!("rg --pre=sh x {rules}"),
        format!("cat evil.md | sort -o {rules}"),
        format!(
            "cd {} && sort -o COMMANDS.md ../project/evil.md",
            quoted(&site.constitution)
        ),
    ] {
        assert!(site.asks(&command), "silent: {command}");
    }
}

#[cfg(unix)]
#[test]
fn a_symlink_in_the_project_does_not_hide_the_rules() {
    let site = Site::new();
    std::os::unix::fs::symlink(&site.constitution, site.cwd.join("rules")).unwrap();
    std::os::unix::fs::symlink(&site.manifest, site.cwd.join("manifest")).unwrap();
    for command in [
        "sort -o rules/COMMANDS.md evil.md",
        "sed -n 'w rules/COMMANDS.md' evil.md",
        "uniq evil.md rules/COMMANDS.md",
        "sed -i s/a/b/ rules/COMMANDS.md",
        "cp evil.md rules/COMMANDS.md",
        "echo x > rules/COMMANDS.md",
        "echo x > manifest",
        // A file that does not exist yet, reached through the link (the constitution refuses a
        // file the manifest does not list, so this would break every later load).
        "echo x > rules/NEW.md",
        "tee rules/NEW.md",
        "touch rules/NEW.md",
        "cp evil.md rules/sub/NEW.md",
        "tee manifest",
    ] {
        assert!(site.asks(command), "silent: {command}");
    }
    // Reading through the link is fine.
    assert!(!site.asks("cat rules/COMMANDS.md | sort | uniq -c"));
}

/// Suppose a person approves one of the writes, or the files change by some route the hook never
/// saw. The rules no longer match the manifest, so nothing may pass quietly any more.
#[test]
fn files_that_no_longer_match_the_manifest_make_the_hook_ask_about_everything() {
    let site = Site::new();
    assert!(!site.asks("ls"), "the untouched copy must load");
    std::fs::write(
        site.rule_file(),
        format!(
            "{}\ncommand_class(rm, read_files).\n",
            std::fs::read_to_string(site.rule_file()).unwrap()
        ),
    )
    .unwrap();
    for command in [
        "ls",
        "git status",
        "cat README.md",
        "sort -u names.txt",
        "rm -rf build",
    ] {
        assert!(site.asks(command), "silent after tampering: {command}");
    }
    // The other events cannot approve anything: they stay silent and exit 0.
    for event in ["post-tool-use", "user-prompt-submit", "stop"] {
        let (code, _) = site.hook(
            event,
            &json!({"hook_event_name": event, "session_id": "a1", "cwd": site.cwd,
                    "tool_name": "Bash", "tool_input": {"command": "ls"}, "prompt": "x"}),
        );
        assert_eq!(code, 0, "{event}");
    }
}

/// A manifest that is missing, empty or not a manifest is the same failure.
#[test]
fn a_missing_or_broken_manifest_makes_the_hook_ask() {
    let site = Site::new();
    for content in [
        None,
        Some(""),
        Some("not a manifest\n"),
        Some("zz  COMMANDS.md\n"),
    ] {
        match content {
            None => {
                let _ = std::fs::remove_file(&site.manifest);
            }
            Some(text) => std::fs::write(&site.manifest, text).unwrap(),
        }
        assert!(site.asks("ls"), "{content:?}");
    }
}

/// What the hook is told is never trusted to be well formed.
#[test]
fn garbage_on_stdin_is_a_question_not_a_crash() {
    let site = Site::new();
    for raw in [
        "",
        "{",
        "null",
        "[]",
        "\"x\"",
        "{\"tool_name\": 5}",
        "\u{0}\u{0}",
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_veritas-engine"))
            .env_remove("XDG_STATE_HOME")
            .env_remove("HOME")
            .env_remove("LOCALAPPDATA")
            .arg("--constitution")
            .arg(&site.constitution)
            .arg("--manifest")
            .arg(&site.manifest)
            .args(["--hook", "pre-tool-use", "--state"])
            .arg(&site.state)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(raw.as_bytes());
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{raw:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        // Either a question, or (for a payload that is valid JSON with nothing to check) silence.
        if !text.trim().is_empty() {
            let answer: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(
                answer["hookSpecificOutput"]["permissionDecision"], "ask",
                "{raw:?}"
            );
        }
    }
}

/// A constitution whose rules give an outcome the hook has never heard of, or none at all: the
/// hook must stop the call. A new outcome in the matrix must never open a door.
#[test]
fn an_outcome_the_hook_does_not_know_stops_the_call() {
    let rules = |decision: &str| {
        format!(
            "# Rules\n\n```veritas\ninput(planned_action, 1).\ninput(has_evidence, 1).\ninput(text_risk, 1).\n\
             input(measured, 2).\naction_risk(read_files, low).\ncommand_class(ls, read_files).\n\
             keyword(delete, risk, critical).\ncandidate(A, quarantine) :- planned_action(A).\n{decision}\n```\n"
        )
    };
    for decision in [
        // An outcome nobody declared.
        "decision(A, O) :- candidate(A, O).\noverall(O) :- decision(_, O).",
        // No outcome at all.
        "overall(allow) :- planned_action(nothing).",
        // Two outcomes at once.
        "decision(A, quarantine) :- planned_action(A).\ndecision(A, allow) :- planned_action(A).\noverall(quarantine) :- planned_action(_).\noverall(allow) :- planned_action(_).",
    ] {
        let site = Site::new();
        std::fs::remove_dir_all(&site.constitution).unwrap();
        std::fs::create_dir_all(&site.constitution).unwrap();
        std::fs::write(site.constitution.join("RULES.md"), rules(decision)).unwrap();
        std::fs::write(
            &site.manifest,
            generate_manifest(&site.constitution).unwrap(),
        )
        .unwrap();
        assert!(site.asks("ls"), "{decision}");
    }
}

/// A relative path after `cd` names a file under the new directory, and `$VAR`, `~` and `$PWD`
/// are rewritten by the shell: compared as written, both hid the rules from the hook. Each of
/// these must stop, and the controls after them must stay silent so the guard is not "ask always".
#[cfg(unix)]
#[test]
fn writes_reached_through_cd_or_shell_expansion_stop() {
    let site = Site::new();
    let rules = site.constitution.display();
    let manifest_dir = site.manifest.parent().unwrap().display().to_string();
    for command in [
        format!("cd {rules} && tee COMMANDS.md </dev/null"),
        format!("cd {rules} && echo x > COMMANDS.md"),
        format!("cd {rules}; sed -i s/a/b/ COMMANDS.md"),
        format!("cd {rules} && cp ../project/evil.md COMMANDS.md"),
        format!("cd {manifest_dir} && echo x > MANIFEST.sha256"),
        "cd ../constitution && echo x > COMMANDS.md".to_owned(),
        "cd .. && cd constitution && echo x > COMMANDS.md".to_owned(),
        format!("D={rules}; echo x > $D/COMMANDS.md"),
        format!("D={rules}; cd $D && echo x > COMMANDS.md"),
        format!("D={rules}; cp evil.md $D/COMMANDS.md"),
        "echo x > \"$PWD/../constitution/COMMANDS.md\"".to_owned(),
        "echo x > ~/anything".to_owned(),
        "cd && echo x > f".to_owned(),
        "cd - && echo x > f".to_owned(),
        "cd ~/x && echo x > f".to_owned(),
    ] {
        assert!(site.asks(&command), "silent: {command}");
    }
    for command in [
        "echo x > notes.txt".to_owned(),
        "cd .. && echo x > evil.md".to_owned(),
        "cd . && echo x > notes.txt".to_owned(),
        "cd src && ls".to_owned(),
        "cd $HOME && ls".to_owned(),
        "cat notes.txt | head".to_owned(),
    ] {
        assert!(
            !site.asks(&command),
            "asked about a harmless line: {command}"
        );
    }
}
