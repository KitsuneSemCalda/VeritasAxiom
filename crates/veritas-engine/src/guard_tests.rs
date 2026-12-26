use super::*;

fn env(home: &Path) -> Environment {
    Environment {
        home: Some(home.to_owned()),
        ..Environment::default()
    }
}

fn guarded(env: &Environment, flag: Option<&Path>) -> Vec<PathBuf> {
    guarded_paths(Path::new("/nowhere/MANIFEST.sha256"), flag, env).0
}

#[test]
fn what_could_switch_the_hook_off_is_guarded_under_the_home() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let got = guarded(&env(home), None);
    for tail in [
        ".claude/settings.json",
        ".claude/settings.local.json",
        ".claude/hooks",
        ".codex/hooks.json",
        ".local/bin/veritas-engine",
        ".cargo/bin/veritas-engine",
        ".local/share/ai-memory/hooks",
    ] {
        assert!(
            got.contains(&home.join(tail)),
            "{tail} is not guarded: {got:?}"
        );
    }
}

#[test]
fn the_codex_home_flag_and_variable_each_guard_their_config() {
    let dir = tempfile::tempdir().unwrap();
    let (flag, var) = (dir.path().join("flag"), dir.path().join("var"));
    let mut e = env(&dir.path().join("home"));
    e.codex_home = Some(var.clone());
    let got = guarded(&e, Some(&flag));
    for base in [&flag, &var] {
        assert!(got.contains(&base.join("hooks.json")), "{got:?}");
        assert!(got.contains(&base.join("config.toml")), "{got:?}");
    }
    // An empty CODEX_HOME names nothing: it must not guard the current directory's files.
    e.codex_home = Some(PathBuf::new());
    let got = guarded(&e, None);
    assert!(!got.iter().any(|p| p.ends_with("config.toml")), "{got:?}");
}

#[test]
fn the_memory_hooks_follow_the_memory_tools_own_data_directory_rules() {
    let dir = tempfile::tempdir().unwrap();
    let (data, xdg) = (dir.path().join("data"), dir.path().join("xdg"));
    let mut e = env(&dir.path().join("home"));
    e.xdg_data_home = Some(xdg.clone());
    assert!(guarded(&e, None).contains(&xdg.join("ai-memory").join("hooks")));
    // Its own variable wins over XDG, and the default under home is then not the one guarded.
    e.ai_memory_data_dir = Some(data.clone());
    let got = guarded(&e, None);
    assert!(got.contains(&data.join("hooks")));
    assert!(!got.contains(&xdg.join("ai-memory").join("hooks")));
}

#[test]
fn a_relative_path_is_never_guarded_and_the_running_engine_is() {
    // A relative entry would match against whatever directory the hook happens to run in.
    let mut e = env(Path::new("relative/home"));
    e.current_exe = Some(PathBuf::from("relative/veritas-engine"));
    assert!(guarded(&e, None).is_empty());
    let dir = tempfile::tempdir().unwrap();
    e.current_exe = Some(dir.path().join("veritas-engine"));
    assert_eq!(guarded(&e, None), vec![dir.path().join("veritas-engine")]);
}

#[test]
fn the_manifest_is_kept_where_it_is_by_its_path_and_its_real_path() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("MANIFEST.sha256");
    std::fs::write(&manifest, "").unwrap();
    let (_, kept) = guarded_paths(&manifest, None, &Environment::default());
    assert!(kept.contains(&manifest));
    assert!(kept.contains(&manifest.canonicalize().unwrap()));
    let (_, kept) = guarded_paths(
        Path::new("relative/MANIFEST"),
        None,
        &Environment::default(),
    );
    assert!(kept.is_empty());
}

#[cfg(unix)]
#[test]
fn protection_covers_the_real_path_behind_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir_all(real.join("constitution")).unwrap();
    std::fs::create_dir_all(real.join("state")).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let (c, s) = (link.join("constitution"), link.join("state"));
    let m = link.join("MANIFEST.sha256");
    std::fs::write(&m, "").unwrap();
    let got = protected_paths(&c, &m, None, Some(&s));
    for p in [&c, &m, &s] {
        assert!(got.contains(p), "{p:?} missing: {got:?}");
    }
    for p in [
        real.join("constitution"),
        real.join("MANIFEST.sha256"),
        real.join("state"),
    ] {
        assert!(
            got.contains(&p.canonicalize().unwrap()),
            "{p:?} missing: {got:?}"
        );
    }
}

#[test]
fn nothing_is_added_for_a_skills_or_state_directory_that_was_not_given() {
    let got = protected_paths(Path::new("/c"), Path::new("/m"), None, None);
    assert_eq!(got, vec![PathBuf::from("/c"), PathBuf::from("/m")]);
}

#[cfg(unix)]
#[test]
fn the_manifest_behind_a_link_is_kept_under_its_real_path_too() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(real.join("MANIFEST.sha256"), "").unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let named = link.join("MANIFEST.sha256");
    let (_, kept) = guarded_paths(&named, None, &Environment::default());
    assert!(kept.contains(&named));
    assert!(kept.contains(&real.join("MANIFEST.sha256").canonicalize().unwrap()));
    assert_ne!(named, real.join("MANIFEST.sha256").canonicalize().unwrap());
}
