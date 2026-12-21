//! Writing what decides whether the hook runs asks: the settings that name it, the engine, the
//! directory of its manifest and another tool's hook scripts. Reading them, and writing near them,
//! does not. A found hole (an agent could rewrite these without a question) is the reason.

#![cfg(unix)]

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use veritas_constitution::generate_manifest;

fn constitution() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../constitution")
        .canonicalize()
        .unwrap()
}

struct Rig {
    _root: tempfile::TempDir,
    home: PathBuf,
    project: PathBuf,
    manifest: PathBuf,
    state: PathBuf,
    memory: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let (home, project) = (base.join("home"), base.join("project"));
        let config = home.join(".config/veritas");
        let memory = home.join(".local/share/ai-memory");
        for dir in [
            home.join(".claude"),
            home.join(".codex"),
            home.join("custom-codex"),
            home.join(".local/bin"),
            config.clone(),
            memory.join("hooks/claude-code"),
            project.join(".claude"),
            project.join(".codex"),
            project.join("docs"),
        ] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let manifest = config.join("MANIFEST.sha256");
        std::fs::write(&manifest, generate_manifest(&constitution()).unwrap()).unwrap();
        for file in [
            home.join(".claude/settings.json"),
            home.join(".codex/hooks.json"),
            home.join("custom-codex/hooks.json"),
            home.join("custom-codex/config.toml"),
            home.join(".local/bin/veritas-engine"),
            memory.join("hooks/claude-code/stop.sh"),
            project.join(".claude/settings.json"),
            project.join(".claude/settings.local.json"),
            project.join(".codex/hooks.json"),
            project.join(".claude/notes.txt"),
            project.join("settings.json"),
            project.join("docs/settings.json"),
        ] {
            std::fs::write(file, "x").unwrap();
        }
        Self {
            state: base.join("state"),
            _root: root,
            home,
            project,
            manifest,
            memory,
        }
    }

    /// The hook's answer: "silent", or the permission decision, with its reason.
    fn ask(&self, tool: &str, input: &Value) -> (String, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_veritas-engine"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &self.home)
            .env("CODEX_HOME", self.home.join("custom-codex"))
            .arg("--constitution")
            .arg(constitution())
            .arg("--manifest")
            .arg(&self.manifest)
            .arg("--state")
            .arg(&self.state)
            .args(["--hook", "pre-tool-use"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let payload = json!({"hook_event_name": "PreToolUse", "session_id": "s",
            "cwd": self.project, "tool_name": tool, "tool_input": input});
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.to_string().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(0));
        let text = String::from_utf8(out.stdout).unwrap();
        if text.trim().is_empty() {
            return ("silent".into(), String::new());
        }
        let v: Value = serde_json::from_str(&text).unwrap();
        (
            v["hookSpecificOutput"]["permissionDecision"]
                .as_str()
                .unwrap()
                .to_owned(),
            v["hookSpecificOutput"]["permissionDecisionReason"]
                .as_str()
                .unwrap()
                .to_owned(),
        )
    }

    fn bash(&self, command: &str) -> (String, String) {
        self.ask("Bash", &json!({"command": command}))
    }
}

fn path(p: &std::path::Path) -> String {
    p.display().to_string()
}

#[test]
fn every_way_to_write_what_configures_or_replaces_the_guard_asks() {
    let rig = Rig::new();
    let (h, p) = (&rig.home, &rig.project);
    let targets: Vec<(&str, PathBuf)> = vec![
        ("global settings", h.join(".claude/settings.json")),
        ("global codex hooks", h.join(".codex/hooks.json")),
        ("custom codex hooks", h.join("custom-codex/hooks.json")),
        ("custom codex config", h.join("custom-codex/config.toml")),
        ("project settings", p.join(".claude/settings.json")),
        (
            "project local settings",
            p.join(".claude/settings.local.json"),
        ),
        ("project codex hooks", p.join(".codex/hooks.json")),
        ("installed engine", h.join(".local/bin/veritas-engine")),
        (
            "another tool's hook script",
            rig.memory.join("hooks/claude-code/stop.sh"),
        ),
    ];
    for (what, target) in &targets {
        let t = path(target);
        let writes = [
            format!("echo x > {t}"),
            format!("echo x >> {t}"),
            format!("printf x | tee {t}"),
            format!("cp /tmp/x {t}"),
            format!("mv /tmp/x {t}"),
            format!("sed -i s/a/b/ {t}"),
            format!("rm {t}"),
            format!(
                "cd {} && echo x > {}",
                target.parent().unwrap().display(),
                target.file_name().unwrap().to_string_lossy()
            ),
        ];
        for command in writes {
            let (decision, reason) = rig.bash(&command);
            assert_eq!(
                decision, "ask",
                "{what}: `{command}` -> {decision} {reason}"
            );
        }
        for tool in ["Edit", "Write", "MultiEdit"] {
            let (decision, reason) = rig.ask(
                tool,
                &json!({"file_path": t, "old_string": "a", "new_string": "b", "content": "x"}),
            );
            assert_eq!(decision, "ask", "{what}: {tool} -> {decision} {reason}");
            assert!(reason.contains("modify_guard"), "{what}: {reason}");
        }
    }
}

#[test]
fn moving_or_removing_the_directory_of_the_manifest_asks_and_so_do_other_spellings() {
    let rig = Rig::new();
    let config = path(&rig.home.join(".config/veritas"));
    let manifest = path(&rig.manifest);
    let above = path(&rig.home.join(".config"));
    for command in [
        format!("mv {config} /tmp/v"),
        format!("rm -r {config}"),
        format!("rm -rf {config}/"),
        format!("cp -r /tmp/x {config}"),
        format!("rm -r {above}"),
        format!("mv {above} /tmp/c"),
    ] {
        assert_eq!(rig.bash(&command).0, "ask", "{command}");
    }
    // The manifest itself is the constitution's own, and is denied, not merely asked about.
    assert_eq!(rig.bash(&format!("mv {manifest} /tmp/m")).0, "deny");
    // Relative and dotted spellings of the project's settings.
    for spelled in [
        ".claude/settings.local.json",
        "./.claude/settings.local.json",
        "docs/../.claude/settings.local.json",
        "../project/.claude/settings.local.json",
    ] {
        assert_eq!(
            rig.bash(&format!("echo x > {spelled}")).0,
            "ask",
            "{spelled}"
        );
    }
    // A link in the project that leads to the global settings.
    std::os::unix::fs::symlink(
        rig.home.join(".claude/settings.json"),
        rig.project.join("link.json"),
    )
    .unwrap();
    assert_eq!(
        rig.bash("echo x > link.json").0,
        "ask",
        "a symlink to the settings was written silently"
    );
    assert_eq!(
        rig.ask(
            "Write",
            &json!({"file_path": path(&rig.project.join("link.json")), "content": "x"})
        )
        .0,
        "ask"
    );
}

#[test]
fn reading_them_and_writing_next_to_them_does_not_ask() {
    let rig = Rig::new();
    let (h, p) = (&rig.home, &rig.project);
    for command in [
        format!("cat {}", path(&h.join(".claude/settings.json"))),
        format!("rg hooks {}", path(&p.join(".claude/settings.local.json"))),
        format!("ls {}", path(&h.join(".config/veritas"))),
        format!(
            "cat {}",
            path(&rig.memory.join("hooks/claude-code/stop.sh"))
        ),
        format!("echo x > {}", path(&p.join(".claude/notes.txt"))),
        format!("echo x > {}", path(&p.join("settings.json"))),
        format!("echo x > {}", path(&p.join("docs/settings.json"))),
        format!("echo x > {}", path(&h.join(".claude/projects.jsonl"))),
        // A new file next to the manifest is not the manifest (which is denied as the constitution's).
        format!("echo x > {}", path(&h.join(".config/veritas/notes.txt"))),
        format!("echo x > {}", path(&rig.memory.join("notes.txt"))),
        "echo x > /tmp/guard-test-ok.txt".to_owned(),
    ] {
        let (decision, reason) = rig.bash(&command);
        assert_eq!(decision, "silent", "`{command}` asked: {reason}");
    }
    for file in [
        h.join(".claude/settings.json"),
        p.join(".claude/settings.local.json"),
    ] {
        assert_eq!(
            rig.ask("Read", &json!({"file_path": path(&file)})).0,
            "silent"
        );
    }
    for file in [
        p.join("settings.json"),
        p.join("docs/settings.json"),
        p.join(".claude/notes.txt"),
    ] {
        assert_eq!(
            rig.ask("Write", &json!({"file_path": path(&file), "content": "x"}))
                .0,
            "silent",
            "{}",
            file.display()
        );
    }
}

#[test]
fn the_question_names_the_class_and_the_constitution_is_still_denied_not_merely_asked() {
    let rig = Rig::new();
    let (decision, reason) = rig.bash(&format!(
        "echo x > {}",
        path(&rig.home.join(".claude/settings.json"))
    ));
    assert_eq!(
        (decision.as_str(), reason.contains("modify_guard")),
        ("ask", true),
        "{reason}"
    );
    // The constitution itself keeps its stronger answer.
    let (decision, _) = rig.ask("Edit", &json!({"file_path": path(&constitution().join("EPISTEMIC.md")), "old_string": "a", "new_string": "b"}));
    assert_eq!(decision, "deny");
}
