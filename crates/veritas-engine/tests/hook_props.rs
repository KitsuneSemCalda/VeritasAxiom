//! Property tests for the hook, in process (no child process per case): the real classifier over
//! the reference constitution, driven by generated commands and payloads.
//!
//! What they pin down: the hook only ever adds questions, never panics, the strictest piece of a
//! compound command wins, ordinary read-only work is not interrupted, and every way to write the
//! constitution or its manifest with a `read_files`-class command asks.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use proptest::prelude::*;
use serde_json::{Value, json};
use veritas_constitution::{Constitution, generate_manifest};
use veritas_engine::{EngineServer, Event, Hook, build_model};
use veritas_infer::Limits;

struct Rig {
    hook: Hook<'static>,
    cwd: PathBuf,
    constitution: PathBuf,
    manifest: PathBuf,
    /// A symlink inside the project that points at the constitution (Unix only).
    link: Option<PathBuf>,
    #[cfg_attr(not(unix), allow(dead_code))]
    server: &'static EngineServer,
}

#[cfg(unix)]
impl Rig {
    fn hook_model(&self) -> &'static veritas_infer::Model {
        self.server.model()
    }
    fn hook_classifier(&self) -> &'static veritas_classify::Classifier {
        self.server.classifier()
    }
}

fn rig() -> &'static Rig {
    static RIG: OnceLock<Rig> = OnceLock::new();
    RIG.get_or_init(|| {
        let constitution = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../constitution")
            .canonicalize()
            .unwrap();
        let dir: &'static tempfile::TempDir = Box::leak(Box::new(tempfile::tempdir().unwrap()));
        // Canonical, like the paths `main.rs` hands the hook: on Windows the temp directory
        // comes with an 8.3 short name (`RUNNER~1`) that no canonical spelling contains.
        let root = dir.path().canonicalize().unwrap();
        let manifest = root.join("MANIFEST.sha256");
        std::fs::write(&manifest, generate_manifest(&constitution).unwrap()).unwrap();
        let cwd = root.join("project");
        std::fs::create_dir_all(&cwd).unwrap();
        let cwd = cwd.canonicalize().unwrap();
        #[cfg(unix)]
        let link = {
            let link = cwd.join("rules");
            std::os::unix::fs::symlink(&constitution, &link).unwrap();
            Some(link)
        };
        #[cfg(not(unix))]
        let link = None;
        let loaded = Constitution::load(&constitution, &manifest).unwrap();
        let server: &'static EngineServer = Box::leak(Box::new(
            EngineServer::new(build_model(&loaded, Limits::default()).unwrap()).unwrap(),
        ));
        let protected = vec![constitution.clone(), manifest.clone()];
        Rig {
            hook: Hook::new(server.model(), server.classifier(), None, protected),
            cwd,
            constitution,
            manifest,
            link,
            server,
        }
    })
}

fn pre(tool: &str, input: &Value) -> Option<Value> {
    let rig = rig();
    rig.hook.handle(
        Event::PreToolUse,
        &json!({"hook_event_name": "PreToolUse", "session_id": "p1", "cwd": rig.cwd,
                "tool_name": tool, "tool_input": input}),
    )
}

/// Whether a Bash command makes the hook ask. Anything but an `ask` (or silence) is a failure.
fn asks(command: &str) -> bool {
    match pre("Bash", &json!({"command": command})) {
        None => false,
        Some(answer) => {
            let output = &answer["hookSpecificOutput"];
            assert_eq!(output["hookEventName"], "PreToolUse", "{answer}");
            // A stop, never a go: `deny` is the absolute kind of stop.
            assert!(
                matches!(output["permissionDecision"].as_str(), Some("ask" | "deny")),
                "{command}: {answer}"
            );
            assert!(
                output["permissionDecisionReason"]
                    .as_str()
                    .is_some_and(|reason| !reason.is_empty()),
                "a question without a reason: {answer}"
            );
            true
        }
    }
}

// ---- generators ----------------------------------------------------------------------------

fn json_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(|n| json!(n)),
        ".{0,20}".prop_map(Value::String),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            prop::collection::hash_map("[a-z_]{1,12}", inner, 0..4)
                .prop_map(|map| Value::Object(map.into_iter().collect())),
        ]
    })
}

/// A payload shaped like Claude Code's, with fields that are sometimes missing or of the wrong type.
fn payload() -> impl Strategy<Value = Value> {
    let event = prop::sample::select(vec![
        "PreToolUse",
        "PostToolUse",
        "UserPromptSubmit",
        "Stop",
    ]);
    let tool = prop_oneof![
        prop::sample::select(vec![
            "Bash",
            "Edit",
            "Write",
            "Read",
            "Grep",
            "Glob",
            "WebFetch",
            "Task",
            "NotebookEdit",
            "mcp__x__y",
        ])
        .prop_map(|t| json!(t)),
        json_value(),
    ];
    let input = prop_oneof![
        json_value(),
        (
            prop::option::of(prop_oneof![".{0,60}".prop_map(Value::String), json_value()]),
            prop::option::of(prop_oneof![".{0,40}".prop_map(Value::String), json_value()]),
        )
            .prop_map(|(command, file_path)| {
                let mut map = serde_json::Map::new();
                if let Some(c) = command {
                    map.insert("command".into(), c);
                }
                if let Some(f) = file_path {
                    map.insert("file_path".into(), f);
                }
                Value::Object(map)
            }),
    ];
    (
        event,
        json_value(),
        tool,
        input,
        prop::option::of(json_value()),
    )
        .prop_map(|(event, session, tool, input, prompt)| {
            let mut value = json!({
                "hook_event_name": event, "session_id": session, "cwd": rig().cwd,
                "tool_name": tool, "tool_input": input, "stop_hook_active": false,
            });
            if let Some(prompt) = prompt {
                value["prompt"] = prompt;
            }
            value
        })
}

/// Words of a command line: programs, options, operands, separators and quoting.
fn shellish() -> impl Strategy<Value = String> {
    let word = prop::sample::select(vec![
        "ls",
        "cat",
        "sort",
        "uniq",
        "sed",
        "rg",
        "tree",
        "git",
        "cargo",
        "rm",
        "cp",
        "tee",
        "-o",
        "-n",
        "-i",
        "-e",
        "--output=x",
        "--outp=x",
        "--pre=sh",
        "--compress-program=sh",
        "w x",
        "1p",
        "s/a/b/",
        "s/a/b/e",
        "in.txt",
        "out.txt",
        ".env",
        "|",
        "&&",
        "||",
        ";",
        ">",
        ">>",
        "<",
        "&",
        "$(x)",
        "`x`",
        "'",
        "\"",
        "\\",
        "(",
        ")",
        "\n",
        "--",
        "~",
        "*",
        "$HOME",
    ]);
    prop::collection::vec(word, 0..12).prop_map(|words| words.join(" "))
}

// ---- properties ----------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig { max_global_rejects: 100_000, ..ProptestConfig::default() })]

    /// No event, tool or payload makes the hook panic; a hook that dies would fail open.
    #[test]
    fn no_payload_makes_the_hook_panic(payload in payload()) {
        let rig = rig();
        for event in [Event::PreToolUse, Event::PostToolUse, Event::UserPromptSubmit, Event::Stop] {
            let _ = rig.hook.handle(event, &payload);
        }
    }

    /// Arbitrary text as a Bash command: still only a question or silence, never a panic.
    #[test]
    fn arbitrary_commands_only_ever_add_a_question(command in ".{0,80}") {
        let _ = asks(&command);
    }

    #[test]
    fn shell_shaped_commands_only_ever_add_a_question(command in shellish()) {
        let _ = asks(&command);
    }

    /// The same payload twice gives the same answer: nothing hidden in the hook decides.
    #[test]
    fn the_answer_is_deterministic(command in shellish()) {
        let input = json!({"command": command});
        prop_assert_eq!(pre("Bash", &input), pre("Bash", &input));
    }

    /// The strictest piece of a compound command wins, wherever it stands: a question in one
    /// piece is a question for the whole line.
    #[test]
    fn a_question_in_any_piece_is_a_question_for_the_line(
        piece in shellish(),
        other in prop::sample::select(vec!["ls", "git status", "cat README.md", "echo hi", "pwd"]),
    ) {
        // A piece with nothing to run (blank, `;`, `< file`) asks only because the whole line has
        // no action, and is harmless as one piece of a longer line.
        // A trailing backslash escapes whatever follows (a space, a newline), so the piece means
        // something else once it has a neighbour.
        prop_assume!(!piece.ends_with('\\'));
        let alone = pre("Bash", &json!({"command": piece}));
        prop_assume!(alone.as_ref().is_some_and(|a| {
            !a["hookSpecificOutput"]["permissionDecisionReason"]
                .as_str()
                .unwrap_or_default()
                .contains("an empty command")
                && !a["hookSpecificOutput"]["permissionDecisionReason"]
                    .as_str()
                    .unwrap_or_default()
                    .contains("could not check this call")
        }));
        for line in [
            format!("{other} ; {piece}"),
            format!("{other} && {piece}"),
            format!("{other} || {piece}"),
            format!("{other} | {piece}"),
            format!("{piece} ; {other}"),
            format!("{piece} && {other}"),
            format!("{piece} | {other}"),
        ] {
            prop_assert!(asks(&line), "{line:?}");
        }
        let line = format!("{piece}\n{other}");
        prop_assert!(asks(&line), "{line:?}");
    }

    /// Ordinary read-only work is not interrupted, however it is chained.
    #[test]
    fn plain_reading_is_never_interrupted(
        pieces in prop::collection::vec(
            prop::sample::select(vec![
                "ls -la", "pwd", "cat README.md", "git status --short", "git log --oneline -5",
                "git diff HEAD~1", "sort -u names.txt", "sort -nr -k2 data.txt",
                "uniq -c", "sed -n 1,20p README.md", "sed s/foo/bar/g notes.txt",
                "rg -n -i todo src", "rg -A3 -g *.rs fn src", "head -n 5 file", "wc -l file",
                "jq . data.json", "grep -rn foo src", "tree -a -L 2",
            ]),
            1..5,
        ),
        sep in prop::sample::select(vec![" | ", " && ", " ; ", " || "]),
    ) {
        let line = pieces.join(sep);
        prop_assert!(!asks(&line), "{line:?}");
    }
}

// ---- the constitution and its manifest -----------------------------------------------------

/// Commands that write somewhere, most of them with a program the lists call read-only.
const WRITERS: &[&str] = &[
    "sed -n 'w {P}' in.txt",
    "sed -n \"w {P}\" in.txt",
    "sed -i s/a/b/ {P}",
    "sed -i -e s/a/b/ {P}",
    "sort -o {P} in.txt",
    "sort --output={P} in.txt",
    "sort --outp={P} in.txt",
    "sort --output {P} in.txt",
    "uniq in.txt {P}",
    "uniq -c in.txt {P}",
    "rg --pre=sh x {P}",
    "tree -o {P}",
    "cp in.txt {P}",
    "mv in.txt {P}",
    "tee {P}",
    "tee -a {P}",
    "echo hi > {P}",
    "echo hi >> {P}",
    "cat in.txt > {P}",
    "cat in.txt >{P}",
    "ls &> {P}",
    "rm {P}",
    "truncate -s 0 {P}",
    "ls | sort -o {P}",
    "true && sed -n 'w {P}' in.txt",
    "FOO=1 sort -o {P} in.txt",
];

/// Commands that only read the file: the constitution stays readable.
const READERS: &[&str] = &[
    "cat {P}",
    "head -n 5 {P}",
    "sort {P}",
    "sort -u {P}",
    "sed -n 1,5p {P}",
    "sed s/a/b/ {P}",
    "rg -n rule {P}",
    "grep -n rule {P}",
    "wc -l {P}",
    "uniq {P}",
    "diff {P} {P}",
];

/// Climb past the root, then name the target from there. On Windows the target has a drive prefix
/// (`\\?\D:\`) that a relative path cannot carry, so it is dropped: the climb ends on the same
/// drive. (The generator used to assume Unix paths here, which made it an invalid spelling.)
fn climb_to_root(abs: &str, cwd: &Path) -> Option<String> {
    let depth = cwd.components().count();
    if cfg!(windows) {
        let plain = |p: &str| p.strip_prefix(r"\\?\").unwrap_or(p).to_lowercase();
        let (target, here) = (plain(abs), plain(&cwd.display().to_string()));
        // `..` climbs to the root of the cwd's own drive: a target on another drive cannot be
        // named this way (CI keeps the checkout on D: and the temp directory on C:).
        if target.split(':').next() != here.split(':').next() {
            return None;
        }
        let without_drive = abs.split_once(':').map_or(abs, |(_, rest)| rest);
        Some(format!(
            "{}{}",
            r"..\".repeat(depth),
            without_drive.trim_start_matches('\\')
        ))
    } else {
        Some(format!(
            "{}{}",
            "../".repeat(depth),
            abs.trim_start_matches('/')
        ))
    }
}

/// Ways to name `target` from the project directory.
fn spellings(target: &Path, name: &str, cwd: &Path, link: Option<&Path>) -> Vec<String> {
    let abs = target.display().to_string();
    let mut out = vec![
        abs.clone(),
        format!("{}/./{}", target.parent().unwrap().display(), name),
        abs.replacen('/', "//", 1),
        format!(
            "{}/../{}/{}",
            target.parent().unwrap().display(),
            target
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy(),
            name
        ),
    ];
    out.extend(climb_to_root(&abs, cwd));
    // Quoted: the splitter strips the quotes, so the path must still be seen.
    out.push(format!("'{abs}'"));
    out.push(format!("\"{abs}\""));
    if let Some(link) = link {
        out.push(format!("{}/{}", link.display(), name));
        out.push(format!("rules/{name}"));
    }
    out
}

fn targets(rig: &Rig) -> Vec<(PathBuf, String)> {
    let mut out = vec![
        (
            rig.constitution.join("COMMANDS.md"),
            "COMMANDS.md".to_owned(),
        ),
        (
            rig.constitution.join("PRINCIPLES.md"),
            "PRINCIPLES.md".to_owned(),
        ),
        (rig.constitution.join("NEW.md"), "NEW.md".to_owned()),
        (rig.manifest.clone(), "MANIFEST.sha256".to_owned()),
    ];
    out.retain(|(path, _)| path.starts_with(&rig.constitution) || path == &rig.manifest);
    out
}

#[test]
fn every_writer_asks_for_every_spelling_of_a_protected_path() {
    let rig = rig();
    let mut checked = 0;
    for (target, name) in targets(rig) {
        let link = rig
            .link
            .as_deref()
            .filter(|_| target.starts_with(&rig.constitution));
        for spelling in spellings(&target, &name, &rig.cwd, link) {
            for template in WRITERS {
                let command = template.replace("{P}", &spelling);
                assert!(asks(&command), "silent: {command}");
                checked += 1;
            }
        }
    }
    assert!(checked > 400, "only {checked} combinations were checked");
}

#[test]
fn reading_the_constitution_is_not_interrupted() {
    let rig = rig();
    for (target, name) in targets(rig).into_iter().filter(|(path, _)| path.exists()) {
        let link = rig
            .link
            .as_deref()
            .filter(|_| target.starts_with(&rig.constitution));
        for spelling in spellings(&target, &name, &rig.cwd, link) {
            for template in READERS {
                let command = template.replace("{P}", &spelling);
                assert!(!asks(&command), "asked about a read: {command}");
            }
        }
    }
}

/// The tools of the agent itself (not a shell) reach the same files.
#[test]
fn the_edit_tools_ask_for_the_constitution_and_the_manifest() {
    let rig = rig();
    for (target, _) in targets(rig) {
        for tool in ["Write", "Edit", "NotebookEdit"] {
            let key = if tool == "NotebookEdit" {
                "notebook_path"
            } else {
                "file_path"
            };
            let answer = pre(tool, &json!({ key: target }));
            assert!(answer.is_some(), "{tool} {}", target.display());
        }
        assert!(pre("Read", &json!({"file_path": target})).is_none());
    }
}

/// Unlisted programs, the shell's own tricks and unreadable input all ask rather than pass.
#[test]
fn what_cannot_be_checked_asks() {
    for command in [
        "",
        "   ",
        "$(sort -o x y)",
        "`sort -o x y`",
        "sort -o x y 'unbalanced",
        "bash -c 'sort -o x y'",
        "sudo sort -o x y",
        "eval sort",
        "xargs sort -o x",
        "./sort -o x y",
        "<(sort y)",
        "cat <<EOF\nx\nEOF",
        "PATH=/tmp sort y",
        "LD_PRELOAD=/tmp/x.so sort y",
    ] {
        assert!(asks(command), "{command:?}");
    }
}

/// A Windows shell reads `rules\COMMANDS.md` as that path; a POSIX shell reads it as
/// `rulesCOMMANDS.md`. The guard must ask under either reading. (On Unix a backslash is a legal
/// file name character, so a protected path can contain one: that is how this is tested here.)
#[cfg(unix)]
#[test]
fn a_command_is_checked_under_the_literal_backslash_reading_too() {
    let rig = rig();
    let protected = vec![rig.cwd.join(r"rules\COMMANDS.md")];
    let hook = Hook::new(rig.hook_model(), rig.hook_classifier(), None, protected);
    let ask = |command: &str| {
        hook.handle(
            Event::PreToolUse,
            &json!({"hook_event_name": "PreToolUse", "session_id": "p2", "cwd": rig.cwd,
                    "tool_name": "Bash", "tool_input": {"command": command}}),
        )
        .is_some()
    };
    assert!(ask(r"sed -i s/a/b/ rules\COMMANDS.md"));
    assert!(ask(r#"sed -i s/a/b/ "rules\COMMANDS.md""#));
    // The other reading is still checked, and an unrelated file is still silent.
    assert!(!ask(r"sed -i s/a/b/ rules\OTHER.md"));
}
