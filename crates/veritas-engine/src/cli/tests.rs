use std::path::PathBuf;

use super::{Command, Paths, parse, resolve};
use crate::install::Agent;

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

#[test]
fn a_flag_first_command_line_is_not_a_subcommand() {
    assert!(
        parse(&words("--constitution c --manifest m --check"))
            .unwrap()
            .is_none()
    );
    assert!(parse(&[]).unwrap().is_none());
}

#[test]
fn run_takes_an_agent_wrapper_flags_and_native_arguments_after_a_double_dash() {
    let cli = parse(&words(
        "run --yolo --no-autowire claude -- --model x --resume",
    ))
    .unwrap()
    .unwrap();
    let Command::Run {
        agent,
        yolo,
        autowire,
        ai_memory,
        native,
        ..
    } = cli.command
    else {
        panic!("not run");
    };
    assert_eq!(agent, Agent::ClaudeCode);
    assert!(yolo && !autowire && ai_memory);
    assert_eq!(native, words("--model x --resume"));
    let cli = parse(&words("run codex --no-ai-memory")).unwrap().unwrap();
    let Command::Run {
        autowire,
        ai_memory,
        yolo,
        native,
        ..
    } = cli.command
    else {
        panic!()
    };
    assert!(autowire && !ai_memory && !yolo && native.is_empty());
}

/// `ai-memory run` has its own options (a second session in the same checkout needs `--new`); the
/// wrapper hands them on in order and does not interpret them.
#[test]
fn run_passes_ai_memorys_own_options_on_in_order() {
    let cli = parse(&words(
        "run --new side --fresh codex --workspace w --project p -- --x",
    ))
    .unwrap()
    .unwrap();
    let Command::Run {
        ai_memory_args,
        native,
        ..
    } = cli.command
    else {
        panic!()
    };
    assert_eq!(
        ai_memory_args,
        words("--new side --fresh --workspace w --project p")
    );
    assert_eq!(native, words("--x"));
    assert!(
        parse(&words("run codex --new")).is_err(),
        "a value is needed"
    );
    // They are meaningless without ai-memory, and meaningless outside `run`.
    assert!(parse(&words("run codex --no-ai-memory --new x")).is_err());
    assert!(parse(&words("install codex --new x")).is_err());
}

#[test]
fn install_uninstall_and_doctor_name_their_agent() {
    assert!(matches!(
        parse(&words("install codex")).unwrap().unwrap().command,
        Command::Install(Agent::Codex)
    ));
    assert!(matches!(
        parse(&words("uninstall claude-code"))
            .unwrap()
            .unwrap()
            .command,
        Command::Uninstall(Agent::ClaudeCode)
    ));
    assert!(matches!(
        parse(&words("doctor")).unwrap().unwrap().command,
        Command::Doctor(None)
    ));
    assert!(matches!(
        parse(&words("doctor codex")).unwrap().unwrap().command,
        Command::Doctor(Some(Agent::Codex))
    ));
}

#[test]
fn path_flags_are_read_for_every_subcommand() {
    let cli = parse(&words(
        "install codex --constitution /c --manifest /m --state /s",
    ))
    .unwrap()
    .unwrap();
    assert_eq!(cli.constitution, Some(PathBuf::from("/c")));
    assert_eq!(cli.manifest, Some(PathBuf::from("/m")));
    assert_eq!(cli.state, Some(PathBuf::from("/s")));
}

#[test]
fn a_malformed_subcommand_is_an_error_not_a_guess() {
    for line in [
        "run",                          // no agent
        "run cursor",                   // unknown agent
        "run claude codex",             // two agents
        "run claude --fast",            // unknown flag
        "install",                      // no agent
        "install codex --yolo",         // wrapper flag on a command that has none
        "uninstall codex extra",        // stray word
        "doctor codex claude-code",     // two agents
        "install codex --constitution", // flag without a value
    ] {
        assert!(parse(&words(line)).is_err(), "{line} was accepted");
    }
}

fn tree() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(home.join(".config/veritas")).unwrap();
    std::fs::write(home.join(".config/veritas/MANIFEST.sha256"), "x").unwrap();
    let project = dir.path().join("work/repo/src");
    std::fs::create_dir_all(&project).unwrap();
    (dir, home, project)
}

fn env_of(pairs: Vec<(&'static str, String)>) -> impl Fn(&str) -> Option<String> {
    move |name| {
        pairs
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.clone())
    }
}

/// A flag beats the environment, the environment beats the default.
#[test]
fn paths_come_from_flags_then_environment_then_defaults() {
    let (dir, home, project) = tree();
    let flag_c = dir.path().join("flag-c");
    let env_c = dir.path().join("env-c");
    let found = dir.path().join("work/repo/constitution");
    for d in [&flag_c, &env_c, &found] {
        std::fs::create_dir_all(d).unwrap();
    }
    let env_m = dir.path().join("env-m");
    std::fs::write(&env_m, "x").unwrap();
    let env = env_of(vec![
        ("VERITAS_CONSTITUTION", env_c.to_string_lossy().into_owned()),
        ("VERITAS_MANIFEST", env_m.to_string_lossy().into_owned()),
    ]);
    let flags = Paths {
        constitution: Some(flag_c.clone()),
        manifest: None,
        state: None,
    };
    let got = resolve(&flags, &env, &home, &project, None).unwrap();
    assert_eq!(got.0, flag_c);
    assert_eq!(got.1, env_m);
    let got = resolve(&Paths::default(), &env, &home, &project, None).unwrap();
    assert_eq!(got.0, env_c);
    // No flag, no environment: the manifest is where the operator keeps it, and the constitution is
    // the nearest `constitution/` above the working directory.
    let got = resolve(&Paths::default(), &env_of(vec![]), &home, &project, None).unwrap();
    assert_eq!(got.0, found);
    assert_eq!(got.1, home.join(".config/veritas/MANIFEST.sha256"));
}

#[test]
fn a_missing_path_is_named_not_invented() {
    let (_dir, home, project) = tree();
    let err = resolve(&Paths::default(), &env_of(vec![]), &home, &project, None).unwrap_err();
    assert!(
        err.contains("constitution") && err.contains("VERITAS_CONSTITUTION"),
        "{err}"
    );
    let flags = Paths {
        constitution: Some(project.clone()),
        manifest: Some(home.join("nope")),
        state: None,
    };
    let err = resolve(&flags, &env_of(vec![]), &home, &project, None).unwrap_err();
    assert!(err.contains("manifest") && err.contains("nope"), "{err}");
    // A path given explicitly is never replaced by a default that happens to exist.
    let flags = Paths {
        constitution: Some(home.join("typo")),
        manifest: None,
        state: None,
    };
    assert!(resolve(&flags, &env_of(vec![]), &home, &project, None).is_err());
}

/// The manifest must stay outside the constitution tree that it vouches for.
#[test]
fn a_manifest_inside_the_constitution_is_refused() {
    let (_dir, home, project) = tree();
    let constitution = home.join(".config/veritas");
    let flags = Paths {
        constitution: Some(constitution),
        manifest: None,
        state: None,
    };
    let err = resolve(&flags, &env_of(vec![]), &home, &project, None).unwrap_err();
    assert!(err.contains("outside"), "{err}");
}

/// With no flag and no variable, the installed copy wins over a constitution found in the project,
/// so a checkout's tree is never what the hooks guard by accident; `install` asks for the source.
#[test]
fn the_installed_copy_is_preferred_to_the_one_found_in_the_project() {
    let (dir, home, project) = tree();
    let found = dir.path().join("work/repo/constitution");
    let installed = dir.path().join("share/veritas-axiom/constitution");
    for d in [&found, &installed] {
        std::fs::create_dir_all(d).unwrap();
    }
    let none = env_of(vec![]);
    let got = resolve(&Paths::default(), &none, &home, &project, Some(&installed)).unwrap();
    assert_eq!(got.0, installed);
    let got = resolve(&Paths::default(), &none, &home, &project, None).unwrap();
    assert_eq!(got.0, found, "install wants the source");
    // An installed path that does not exist yet falls back to the project's.
    let missing = dir.path().join("nowhere");
    let got = resolve(&Paths::default(), &none, &home, &project, Some(&missing)).unwrap();
    assert_eq!(got.0, found);
}

#[cfg(unix)]
#[test]
fn the_data_directory_follows_xdg_and_ignores_a_relative_value() {
    use super::data_dir;
    let home = PathBuf::from("/home/u");
    assert_eq!(
        data_dir(&env_of(vec![]), &home),
        PathBuf::from("/home/u/.local/share/veritas-axiom")
    );
    let xdg = env_of(vec![("XDG_DATA_HOME", "/data".to_owned())]);
    assert_eq!(data_dir(&xdg, &home), PathBuf::from("/data/veritas-axiom"));
    let relative = env_of(vec![("XDG_DATA_HOME", "relative".to_owned())]);
    assert_eq!(
        data_dir(&relative, &home),
        PathBuf::from("/home/u/.local/share/veritas-axiom")
    );
}

/// Windows keeps it under `LOCALAPPDATA`, and ignores a relative value there too.
#[cfg(windows)]
#[test]
fn the_data_directory_follows_localappdata_and_ignores_a_relative_value() {
    use super::data_dir;
    let home = PathBuf::from(r"C:\Users\u");
    let set = env_of(vec![("LOCALAPPDATA", r"C:\Data".to_owned())]);
    assert_eq!(
        data_dir(&set, &home),
        PathBuf::from(r"C:\Data").join("veritas-axiom")
    );
    let relative = env_of(vec![("LOCALAPPDATA", "relative".to_owned())]);
    assert_eq!(
        data_dir(&relative, &home),
        home.join("AppData/Local").join("veritas-axiom")
    );
}
