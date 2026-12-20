use serde_json::{Value, json};

use super::{HookState, Setup, apply, diagnose, merge_settings};

fn setup() -> Setup {
    Setup {
        binary: "/opt/v/veritas-engine".into(),
        constitution: "/home/u/c".into(),
        manifest: "/home/u/.config/veritas/MANIFEST.sha256".into(),
        state: Some("/home/u/.local/state/veritas".into()),
        library: Some("/home/u/lib".into()),
    }
}

fn commands(settings: &Value, event: &str) -> Vec<String> {
    settings["hooks"][event]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|e| e["hooks"].as_array().unwrap())
        .map(|h| h["command"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_four_events_run_the_binary_with_the_same_paths_and_state() {
    let hooks = setup().hooks().unwrap();
    for (event, flag) in [
        ("PreToolUse", "pre-tool-use"),
        ("PostToolUse", "post-tool-use"),
        ("UserPromptSubmit", "user-prompt-submit"),
        ("Stop", "stop"),
    ] {
        let [command] = commands(&hooks, event).try_into().unwrap();
        // The command is quoted for the shell it runs in: double quotes on Windows.
        let q = if cfg!(windows) { '"' } else { '\'' };
        assert!(
            command.starts_with(&format!(
                "{q}/opt/v/veritas-engine{q} --constitution {q}/home/u/c{q} --manifest "
            )),
            "{command}"
        );
        assert!(
            command.contains(&format!("--state {q}/home/u/.local/state/veritas{q}")),
            "{command}"
        );
        assert!(command.ends_with(&format!(" --hook {flag}")), "{command}");
    }
    let mcp = setup().mcp();
    assert_eq!(mcp["mcpServers"]["veritas-engine"]["args"][4], "--state");
    assert_eq!(mcp["mcpServers"]["veritas-engine"]["args"][6], "--library");
}

#[cfg(unix)]
#[test]
fn a_quote_in_a_path_cannot_end_the_word() {
    let mut s = setup();
    s.constitution = "/home/u/it's".into();
    let command = &commands(&s.hooks().unwrap(), "Stop")[0];
    assert!(command.contains(r"'/home/u/it'\''s'"), "{command}");
    s.constitution = "/home/u/a\nb".into();
    assert!(s.hooks().is_err());
}

#[test]
fn merging_keeps_other_tools_and_replaces_only_its_own_entries() {
    let other = json!({"hooks": [{"type": "command", "command": "ai-memory-hook.sh"}]});
    let stale = json!({"hooks": [{"type": "command", "command": "/old/veritas-engine --constitution x --hook stop"}]});
    let existing = json!({
        "theme": "dark",
        "hooks": {"Stop": [other.clone(), stale], "SessionStart": [other.clone()]}
    });
    let ours = setup().hooks().unwrap();
    let merged = merge_settings(existing, &ours).unwrap();
    assert_eq!(merged["theme"], "dark");
    assert_eq!(merged["hooks"]["SessionStart"], json!([other.clone()]));
    let stop = commands(&merged, "Stop");
    assert_eq!(stop.len(), 2, "{stop:?}");
    assert_eq!(stop[0], "ai-memory-hook.sh");
    assert!(stop[1].contains("/opt/v/veritas-engine"));
    // Twice is the same as once.
    assert_eq!(merge_settings(merged.clone(), &ours).unwrap(), merged);
}

#[test]
fn a_settings_file_of_the_wrong_shape_is_refused_not_overwritten() {
    let ours = setup().hooks().unwrap();
    assert!(merge_settings(json!([]), &ours).is_err());
    assert!(merge_settings(json!({"hooks": []}), &ours).is_err());
    assert!(merge_settings(json!({"hooks": {"Stop": {}}}), &ours).is_err());
}

#[test]
fn apply_writes_a_backup_creates_a_missing_file_and_refuses_bad_json() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    apply(&path, &setup()).unwrap();
    assert!(!dir.path().join("settings.json.bak").exists());
    let first = std::fs::read_to_string(&path).unwrap();
    apply(&path, &setup()).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), first);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("settings.json.bak")).unwrap(),
        first
    );

    std::fs::write(&path, "{ not json").unwrap();
    assert!(apply(&path, &setup()).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");
    assert!(!dir.path().join("settings.json.veritas-tmp").exists());
}

#[test]
fn diagnose_tells_installed_missing_and_stale_apart() {
    let all = |settings: &Value| {
        diagnose(settings, &setup())
            .into_iter()
            .map(|(_, state)| state)
            .collect::<Vec<_>>()
    };
    assert_eq!(all(&json!({})), vec![HookState::Missing; 4]);
    let installed = merge_settings(json!({}), &setup().hooks().unwrap()).unwrap();
    assert_eq!(all(&installed), vec![HookState::Installed; 4]);
    // Another tool's hook is not ours, so it does not count either way.
    let other = json!({"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "x.sh"}]}]}});
    assert_eq!(all(&other)[3], HookState::Missing);
    // The same hooks for a manifest that moved are stale, and say which command.
    let mut moved = setup();
    moved.manifest = "/elsewhere/MANIFEST.sha256".into();
    let stale = merge_settings(json!({}), &moved.hooks().unwrap()).unwrap();
    let states = all(&stale);
    assert!(
        matches!(&states[0], HookState::Stale(c) if c.contains("/elsewhere/")),
        "{states:?}"
    );
    // A duplicate entry is not "installed": it would run twice.
    let mut twice = installed.clone();
    let entry = twice["hooks"]["Stop"][0].clone();
    twice["hooks"]["Stop"].as_array_mut().unwrap().push(entry);
    assert!(matches!(all(&twice)[3], HookState::Stale(_)));
}
