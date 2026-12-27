use serde_json::{Value, json};

use super::{
    Agent, Applied, Homes, HookState, Setup, apply, diagnose, doctor, install, merge_settings,
    merge_toml_block, remove_toml_block, uninstall,
};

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
        // The Codex pre-tool and stop hooks are MCP calls: they name no command.
        .filter_map(|h| h["command"].as_str().map(str::to_owned))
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

#[test]
fn codex_mcp_hook_blocks_failure_and_replaces_old_pre_tool_hook() {
    let old = setup().hooks().unwrap();
    let merged = merge_settings(old, &setup().codex_hooks().unwrap()).unwrap();
    let hook = &merged["hooks"]["PreToolUse"][0]["hooks"][0];
    assert_eq!(hook["type"], "mcp_tool");
    assert_eq!(hook["server"], "veritas-hook");
    assert_eq!(hook["tool"], "codex_pre_tool_use");
    assert_eq!(hook["onFailure"], "block");
    assert_eq!(hook["input"]["payload"]["tool_input"], "${tool_input}");
    let stop = &merged["hooks"]["Stop"][0]["hooks"][0];
    assert_eq!(stop["tool"], "codex_stop");
    // Never `block`: a Stop that fails must not trap the session.
    assert_eq!(stop["onFailure"], "continue");
    // Without this flag Codex calls the hook again after every block, with no end.
    assert_eq!(
        stop["input"]["payload"]["stop_hook_active"],
        "${stop_hook_active}"
    );
    assert!(
        super::diagnose_for(&merged, &setup(), Agent::Codex)
            .iter()
            .all(|(_, state)| *state == HookState::Installed)
    );
    assert_eq!(
        merge_settings(merged.clone(), &setup().codex_hooks().unwrap()).unwrap(),
        merged
    );
    let removed = super::remove_ours(merged).unwrap();
    assert!(removed.get("hooks").is_none());
}

#[test]
fn codex_install_does_not_change_hooks_when_mcp_configuration_conflicts() {
    let dir = tempfile::tempdir().unwrap();
    let home = homes(dir.path(), Some("cx"));
    let codex = dir.path().join("cx");
    std::fs::create_dir_all(&codex).unwrap();
    let original = "{\"hooks\": {}}\n";
    std::fs::write(codex.join("hooks.json"), original).unwrap();
    std::fs::write(
        codex.join("config.toml"),
        "[mcp_servers.veritas-hook]\ncommand = \"mine\"\n",
    )
    .unwrap();
    assert!(install(Agent::Codex, &setup(), &home).is_err());
    assert_eq!(
        std::fs::read_to_string(codex.join("hooks.json")).unwrap(),
        original
    );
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
    // The same install again writes nothing and makes no backup (see
    // `installing_what_is_already_installed_touches_nothing`).
    assert_eq!(apply(&path, &setup()).unwrap(), Applied::Unchanged);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), first);

    std::fs::write(&path, "{ not json").unwrap();
    assert!(apply(&path, &setup()).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");
    assert!(siblings(dir.path(), "settings.json").is_empty());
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

/// Every file in `dir` except `skip`, with its contents.
fn siblings(dir: &std::path::Path, skip: &str) -> Vec<(String, String)> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| e.file_name() != skip)
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read_to_string(e.path()).unwrap_or_default(),
            )
        })
        .collect()
}

/// The `.bak` of a second run held the first run's merged file, so the operator's original was gone
/// after two installs. A change must leave a backup of the file as it was before that change, and
/// the backups of earlier changes must stay.
#[test]
fn the_operators_original_file_survives_a_second_install() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let original = "{\n  \"model\": \"opus\",\n  \"note\": \"mine\"\n}\n";
    std::fs::write(&path, original).unwrap();
    apply(&path, &setup()).unwrap();
    // A second install with other paths changes the file again.
    let mut other = setup();
    other.state = Some("/home/u/other-state".into());
    apply(&path, &other).unwrap();
    let kept = siblings(dir.path(), "settings.json");
    assert!(
        kept.iter().any(|(_, text)| text == original),
        "the original file is in no backup: {:?}",
        kept.iter().map(|(name, _)| name).collect::<Vec<_>>()
    );
}

/// Running the same install again changes nothing, so it writes nothing and makes no backup.
#[test]
fn installing_what_is_already_installed_touches_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    apply(&path, &setup()).unwrap();
    let before = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    apply(&path, &setup()).unwrap();
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        before
    );
    assert!(
        siblings(dir.path(), "settings.json").is_empty(),
        "a redundant run left files behind"
    );
}

fn homes(dir: &std::path::Path, codex_home: Option<&str>) -> Homes {
    Homes {
        home: dir.to_path_buf(),
        codex_home: codex_home.map(|c| dir.join(c)),
    }
}

/// `CODEX_HOME` moves Codex's whole configuration directory: hooks written under `~/.codex` would
/// never be read by a Codex started with it set, and the install would look successful.
#[test]
fn codex_files_follow_codex_home_and_claude_files_do_not() {
    let dir = tempfile::tempdir().unwrap();
    let plain = homes(dir.path(), None);
    assert_eq!(
        plain.hooks_file(Agent::Codex),
        dir.path().join(".codex/hooks.json")
    );
    assert_eq!(
        plain.mcp_file(Agent::Codex),
        Some(dir.path().join(".codex/config.toml"))
    );
    let moved = homes(dir.path(), Some("elsewhere"));
    assert_eq!(
        moved.hooks_file(Agent::Codex),
        dir.path().join("elsewhere/hooks.json")
    );
    assert_eq!(
        moved.mcp_file(Agent::Codex),
        Some(dir.path().join("elsewhere/config.toml"))
    );
    assert_eq!(
        moved.hooks_file(Agent::ClaudeCode),
        dir.path().join(".claude/settings.json")
    );
    assert_eq!(moved.mcp_file(Agent::ClaudeCode), None);
    assert!(Agent::parse("codex").is_ok() && Agent::parse("cursor").is_err());
    assert_eq!(Agent::parse("claude"), Agent::parse("claude-code"));
}

const OPERATOR_TOML: &str = "# my notes\nmodel = \"gpt\"  # keep this comment\n\n[mcp_servers.other]\nurl = \"http://x\"\nnote = \"kept as written\"\n";

/// The file is never parsed: what the operator wrote, secrets and comments included, comes back
/// byte for byte, and the block is replaced in place on the next run.
#[test]
fn the_toml_block_leaves_the_rest_of_the_file_byte_for_byte() {
    assert!(!setup().mcp_toml().contains("[mcp_servers.veritas-hook]"));
    let block = setup().codex_mcp_toml(std::path::Path::new("/home/u/.codex"));
    assert!(block.contains("\"--guard-codex-home\", \"/home/u/.codex\""));
    let merged = merge_toml_block(OPERATOR_TOML, &block).unwrap();
    assert!(merged.starts_with(OPERATOR_TOML));
    assert!(merged.contains("[mcp_servers.veritas-engine]"));
    assert!(merged.contains("[mcp_servers.veritas-hook]"));
    assert_eq!(
        merge_toml_block(&merged, &block).unwrap(),
        merged,
        "idempotent"
    );
    // A changed setup replaces the block, once.
    let mut other = setup();
    other.state = Some("/home/u/s".into());
    let again = merge_toml_block(
        &merged,
        &other.codex_mcp_toml(std::path::Path::new("/home/u/.codex")),
    )
    .unwrap();
    assert_eq!(again.matches("[mcp_servers.veritas-engine]").count(), 1);
    assert!(again.contains("/home/u/s") && again.starts_with(OPERATOR_TOML));
    assert_eq!(remove_toml_block(&again).unwrap(), OPERATOR_TOML);
    assert_eq!(remove_toml_block(OPERATOR_TOML).unwrap(), OPERATOR_TOML);
}

/// Two definitions of one table are invalid TOML, and a half-removed block must not be guessed at.
#[test]
fn a_toml_file_the_block_cannot_safely_join_is_refused() {
    for hand_written in [
        "[mcp_servers.veritas-engine]\ncommand = \"x\"\n",
        "[mcp_servers.\"veritas-engine\"]\ncommand = \"x\"\n",
        "[mcp_servers.veritas-hook]\ncommand = \"x\"\n",
        "[mcp_servers.\"veritas-hook\"]\ncommand = \"x\"\n",
    ] {
        assert!(
            merge_toml_block(
                hand_written,
                &setup().codex_mcp_toml(std::path::Path::new("/home/u/.codex"))
            )
            .is_err()
        );
    }
    let block = setup().codex_mcp_toml(std::path::Path::new("/home/u/.codex"));
    assert!(merge_toml_block(&format!("{block}\n[mcp_servers.veritas-hook]\n"), &block).is_err());
    let mut half = block.replace("# <<< veritas-engine <<<\n", "");
    half.insert_str(0, "a = 1\n");
    assert!(merge_toml_block(&half, &block).is_err());
    assert!(remove_toml_block(&half).is_err());
}

#[test]
fn the_toml_entry_survives_hostile_path_text() {
    let mut hostile = setup();
    hostile.constitution = "/tmp/a\"b\\c\nd".into();
    let block = hostile.codex_mcp_toml(std::path::Path::new("/home/u/.codex"));
    assert!(!block.contains("a\"b"), "quote not escaped: {block}");
    assert_eq!(
        block.lines().count(),
        9,
        "a newline in a path made a line: {block}"
    );
}

/// install writes the hooks (and for Codex the MCP block) under the right home; uninstall removes
/// exactly those and leaves the operator's content; both leave a backup of what they replaced.
#[test]
fn install_then_uninstall_restores_what_the_operator_had() {
    let dir = tempfile::tempdir().unwrap();
    let h = homes(dir.path(), Some("cx"));
    let codex = dir.path().join("cx");
    std::fs::create_dir_all(&codex).unwrap();
    let other_hooks = "{\n  \"hooks\": {\n    \"Stop\": [\n      {\"hooks\": [{\"type\": \"command\", \"command\": \"other-tool stop\"}]}\n    ]\n  }\n}\n";
    std::fs::write(codex.join("hooks.json"), other_hooks).unwrap();
    std::fs::write(codex.join("config.toml"), OPERATOR_TOML).unwrap();

    let reports = install(Agent::Codex, &setup(), &h).unwrap();
    assert_eq!(reports.len(), 2);
    assert!(
        reports
            .iter()
            .all(|r| matches!(r.change, Applied::Written { backup: Some(_) }))
    );
    let hooks: Value =
        serde_json::from_str(&std::fs::read_to_string(codex.join("hooks.json")).unwrap()).unwrap();
    assert_eq!(
        hooks["hooks"]["Stop"].as_array().unwrap().len(),
        2,
        "other tool's hook kept, ours added"
    );
    assert_eq!(commands(&hooks, "Stop"), ["other-tool stop"]);
    assert!(
        std::fs::read_to_string(codex.join("config.toml"))
            .unwrap()
            .contains("veritas-engine")
    );
    assert!(
        !dir.path().join(".codex").exists(),
        "wrote under ~/.codex despite CODEX_HOME"
    );
    // Again: nothing to do.
    assert!(
        install(Agent::Codex, &setup(), &h)
            .unwrap()
            .iter()
            .all(|r| r.change == Applied::Unchanged)
    );

    uninstall(Agent::Codex, &h).unwrap();
    let hooks: Value =
        serde_json::from_str(&std::fs::read_to_string(codex.join("hooks.json")).unwrap()).unwrap();
    assert_eq!(commands(&hooks, "Stop"), vec!["other-tool stop".to_owned()]);
    assert!(
        hooks["hooks"].get("PreToolUse").is_none(),
        "empty events are removed"
    );
    assert_eq!(
        std::fs::read_to_string(codex.join("config.toml")).unwrap(),
        OPERATOR_TOML
    );
    assert!(
        uninstall(Agent::Codex, &h)
            .unwrap()
            .iter()
            .all(|r| r.change == Applied::Unchanged)
    );
}

#[test]
fn uninstalling_where_nothing_was_installed_creates_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let reports = uninstall(Agent::ClaudeCode, &homes(dir.path(), None)).unwrap();
    assert!(reports.iter().all(|r| r.change == Applied::Unchanged));
    assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
}

#[cfg(unix)]
#[test]
fn a_backup_of_a_settings_file_is_owner_only_and_the_target_keeps_its_mode() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, "{}\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
    let Applied::Written {
        backup: Some(backup),
    } = apply(&path, &setup()).unwrap()
    else {
        panic!("expected a write with a backup");
    };
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&backup), 0o600);
    assert_eq!(mode(&path), 0o640);
}

/// A symbolic link to a dotfiles repository stays a link; the file it points to is replaced.
#[cfg(unix)]
#[test]
fn a_symlinked_settings_file_stays_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real.json");
    let link = dir.path().join("settings.json");
    std::fs::write(&real, "{}\n").unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    apply(&link, &setup()).unwrap();
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(
        std::fs::read_to_string(&real)
            .unwrap()
            .contains("veritas-engine")
    );
}

#[test]
fn doctor_reads_each_agents_own_files_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let h = homes(dir.path(), Some("cx"));
    let states = |agent| -> Vec<(String, bool)> {
        doctor(agent, &setup(), &h)
            .unwrap()
            .into_iter()
            .map(|(name, s)| (name, s == HookState::Installed))
            .collect()
    };
    assert!(
        states(Agent::Codex).iter().all(|(_, ok)| !ok),
        "nothing installed yet"
    );
    assert_eq!(
        states(Agent::Codex).len(),
        5,
        "four events and the MCP block"
    );
    assert_eq!(
        states(Agent::ClaudeCode).len(),
        4,
        "Claude Code has no MCP file here"
    );
    assert!(
        std::fs::read_dir(dir.path()).unwrap().next().is_none(),
        "doctor wrote a file"
    );

    install(Agent::Codex, &setup(), &h).unwrap();
    assert!(states(Agent::Codex).iter().all(|(_, ok)| *ok));
    assert!(
        states(Agent::ClaudeCode).iter().all(|(_, ok)| !ok),
        "the other agent is separate"
    );

    // A block that no longer matches (the state directory moved) is stale, not installed.
    let mut moved = setup();
    moved.state = Some("/elsewhere".into());
    let stale = doctor(Agent::Codex, &moved, &h).unwrap();
    // The MCP hooks (pre-tool, stop) hold no state path: the server's own block does.
    assert_eq!(stale[0].1, HookState::Installed);
    assert_eq!(stale[3].1, HookState::Installed);
    assert!(
        stale[1..3]
            .iter()
            .all(|(_, s)| matches!(s, HookState::Stale(_))),
        "{stale:?}"
    );
}

/// The operator's own setup had both: every message came twice and every call was recorded twice.
#[test]
fn hooks_installed_again_in_the_project_are_found_from_any_folder_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("settings.json");
    let project = dir.path().join("project");
    let inner = project.join("src");
    std::fs::create_dir_all(project.join(".claude")).unwrap();
    std::fs::create_dir_all(&inner).unwrap();
    let local = project.join(".claude/settings.local.json");
    let hook = |command: &str| {
        json!({"hooks": {"Stop": [{"hooks": [{"type": "command", "command": command}]}]}})
            .to_string()
    };
    std::fs::write(&local, hook("some-other-tool")).unwrap();
    assert!(super::also_installed_in(&inner, &home).is_empty());
    std::fs::write(&local, hook("'/x/veritas-engine' --hook stop")).unwrap();
    assert_eq!(super::also_installed_in(&inner, &home), vec![local.clone()]);
    // The file being checked is not a second place.
    assert!(super::also_installed_in(&inner, &local).is_empty());
}
