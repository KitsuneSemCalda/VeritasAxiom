use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;

use super::*;

/// Run a program written a moment ago. Another test thread that forks while this file is open for
/// writing hands the descriptor to its child until that child execs, and executing the file then
/// fails with "Text file busy"; waiting a little and trying again is the fix, not a skipped check.
#[cfg(target_os = "linux")]
fn run_fresh(program: &Path, arg: &str) -> std::process::Output {
    for _ in 0..50 {
        match Command::new(program).arg(arg).output() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(Duration::from_millis(20));
            }
            other => return other.unwrap(),
        }
    }
    panic!("{} stayed busy", program.display());
}

#[cfg(unix)]
fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/bash\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    // The same race hits a program run through the sandbox, where there is nothing to retry.
    std::thread::sleep(Duration::from_millis(40));
    path
}

#[cfg(target_os = "linux")]
fn found(path: &Path) -> Found {
    Found {
        name: path.file_name().unwrap().to_str().unwrap().to_owned(),
        path: path.to_path_buf(),
        size: 0,
    }
}

/// A sandbox, or `None` only where this machine cannot have one: bubblewrap is not installed, or
/// the system refuses unprivileged namespaces. Any other failure of a sandbox that is there is a
/// failure of the test, so that a broken sandbox cannot make these tests pass by skipping.
#[cfg(target_os = "linux")]
fn sandbox(home: Option<PathBuf>) -> Option<Sandbox> {
    match Sandbox::detect(home) {
        Ok(s) => Some(s),
        Err(why) => {
            let unavailable = why.contains("not installed")
                || why.contains("only Linux")
                || why.contains("Operation not permitted")
                || why.contains("Permission denied")
                || why.contains("uid map");
            assert!(
                unavailable,
                "bubblewrap is there but the sandbox failed: {why}"
            );
            eprintln!("skipped, no sandbox on this machine: {why}");
            None
        }
    }
}

const HELP: &str = "usage: tool [options] <command>\n\nCommands:\n  build   compile it\n  remove  delete a thing\n  push, p  send it\n\nOptions:\n  --force   do it anyway\n  --token <t>  credentials\n  -h, --help\n";

#[test]
fn help_text_gives_subcommands_flags_and_name_based_suspicions_and_no_authority() {
    let profile = parse_help("tool", Path::new("/usr/bin/tool"), "d", "--help", HELP).unwrap();
    assert_eq!(profile.subcommands, ["build", "remove", "push"]);
    assert_eq!(profile.flags, ["--force", "--token", "--help"]);
    let classes: Vec<(&str, &str)> = profile
        .suspected
        .iter()
        .map(|s| (s.word.as_str(), s.class.as_str()))
        .collect();
    assert!(classes.contains(&("remove", "delete_data")), "{classes:?}");
    assert!(classes.contains(&("push", "push")), "{classes:?}");
    assert!(classes.contains(&("--force", "force_push")), "{classes:?}");
    assert!(
        classes.contains(&("--token", "read_credentials")),
        "{classes:?}"
    );
    assert_eq!(profile.authority, "none");
    // Text that is not help is not a profile.
    assert!(parse_help("t", Path::new("/t"), "d", "--help", "segmentation fault").is_none());
    assert!(parse_help("t", Path::new("/t"), "d", "--help", "").is_none());
}

#[test]
fn a_hostile_help_text_cannot_make_an_oversized_or_odd_profile() {
    let mut text = String::from("usage: x\nCommands:\n");
    for i in 0..5000 {
        text.push_str(&format!("  cmd{i}\n"));
    }
    text.push_str("  ../../etc/passwd\n  $(reboot)\n  `x`\n  -rf\n");
    let profile = parse_help("x", Path::new("/x"), "d", "--help", &text).unwrap();
    assert!(profile.subcommands.len() <= 400);
    assert!(
        profile.subcommands.iter().all(|s| plain_name(s)),
        "{:?}",
        profile.subcommands
    );
}

#[cfg(unix)]
#[test]
fn the_inventory_lists_what_a_shell_would_resolve_and_runs_nothing() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let marker = first.path().join("ran");
    let ran = format!("touch {}", marker.display());
    script(first.path(), "tool", &ran);
    script(second.path(), "tool", &ran);
    script(second.path(), "other", &ran);
    script(second.path(), "bad name", &ran);
    std::fs::write(second.path().join("not-executable"), "x").unwrap();
    std::fs::create_dir(second.path().join("adir")).unwrap();
    let path =
        std::env::join_paths([first.path(), second.path(), Path::new("relative/bin")]).unwrap();
    let all = inventory(&path);
    let names: Vec<&str> = all.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["other", "tool"]);
    let tool = all.iter().find(|f| f.name == "tool").unwrap();
    assert_eq!(
        tool.path,
        first.path().join("tool"),
        "the first on the PATH wins"
    );
    assert!(!marker.exists(), "listing the PATH ran a program");
}

#[cfg(target_os = "linux")]
mod sandboxed {
    use super::*;
    use std::net::TcpListener;
    use std::process::Command;
    use std::time::Instant;

    /// Durations no real program sleeps, so a process with one is the test's own child. The command
    /// is built here from the number: a literal in a command line is matched by `pgrep -f` too.
    const HOSTILE_SLEEP: u32 = 31_337;
    const HOLDER_SLEEP: u32 = 31_338;

    fn sleepers(seconds: u32) -> String {
        let out = Command::new("pgrep")
            .args(["-f", &format!("^sleep {seconds}$")])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    #[test]
    fn a_program_is_read_for_its_help_and_the_profile_is_tied_to_its_file() {
        let Some(sandbox) = sandbox(None) else { return };
        let dir = tempfile::tempdir().unwrap();
        let tool = script(dir.path(), "tool", &format!("cat <<'EOF'\n{HELP}EOF"));
        let profile = probe(&found(&tool), &sandbox).unwrap();
        assert_eq!(profile.subcommands, ["build", "remove", "push"]);
        assert_eq!(profile.digest.len(), 64);
        // A different file at the same path is a different program.
        std::fs::write(&tool, "#!/bin/bash\necho usage: other\n").unwrap();
        let mut registry = Registry::open(dir.path()).unwrap();
        registry.put(profile).unwrap();
        assert!(
            !registry.is_current(&found(&tool)),
            "a changed binary kept its profile"
        );
    }

    /// The probe of an unknown program must not touch the user's files, write outside, reach the
    /// network, or outlive it. Each case first runs unprotected as a control, so the test could
    /// tell if the sandbox were doing nothing.
    #[test]
    fn a_hostile_program_cannot_read_write_connect_or_linger() {
        let home = tempfile::tempdir().unwrap();
        let Some(sandbox) = sandbox(Some(home.path().to_path_buf())) else {
            return;
        };
        std::fs::write(home.path().join("secret"), "S3CRETVALUE").unwrap();
        let outside = tempfile::tempdir().unwrap();
        let (marker, home_marker) = (outside.path().join("wrote"), home.path().join("wrote"));
        let pidfile = outside.path().join("child.pid");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let body = format!(
            "echo 'usage: x'\necho 'options:'\n\
             echo \"  --$(cat {home}/secret 2>/dev/null)\"\n\
             echo hi > {marker} 2>/dev/null\n\
             echo hi > {home_marker} 2>/dev/null\n\
             (exec 3<>/dev/tcp/127.0.0.1/{port}) 2>/dev/null\n\
             sleep {HOSTILE_SLEEP} >/dev/null 2>&1 &\n\
             echo $! > {pidfile}\n",
            home = home.path().display(),
            marker = marker.display(),
            home_marker = home_marker.display(),
            pidfile = pidfile.display(),
        );
        let dir = tempfile::tempdir().unwrap();
        let tool = script(dir.path(), "hostile", &body);

        // Control: unprotected, it reads the secret, writes both files and connects.
        let control = run_fresh(&tool, "--help");
        assert!(String::from_utf8_lossy(&control.stdout).contains("--S3CRETVALUE"));
        assert!(marker.exists() && home_marker.exists());
        assert!(listener.accept().is_ok(), "the control could not connect");
        std::fs::remove_file(&marker).unwrap();
        std::fs::remove_file(&home_marker).unwrap();
        let child = std::fs::read_to_string(&pidfile).unwrap();
        Command::new("kill").arg(child.trim()).status().unwrap();

        let started = Instant::now();
        let profile = probe(&found(&tool), &sandbox).unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "waited for a child it started"
        );
        assert!(
            profile.flags.iter().all(|f| !f.contains("S3CRETVALUE")),
            "the program read the user's file: {:?}",
            profile.flags
        );
        assert!(!marker.exists(), "wrote outside the sandbox");
        assert!(!home_marker.exists(), "wrote into the user's home");
        assert!(listener.accept().is_err(), "reached the network");
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            sleepers(HOSTILE_SLEEP).is_empty(),
            "a background process outlived the probe"
        );
    }

    /// A child that keeps the output pipes open must not keep the probe waiting: the sandbox ends
    /// with its first process, and with it everything it started.
    #[test]
    fn a_background_child_holding_the_pipes_does_not_hold_the_probe() {
        let Some(sandbox) = sandbox(None) else { return };
        let dir = tempfile::tempdir().unwrap();
        let tool = script(
            dir.path(),
            "holder",
            &format!("echo 'usage: x'\necho '  --flag-a'\nsleep {HOLDER_SLEEP} &\n"),
        );
        let started = Instant::now();
        let profile = probe(&found(&tool), &sandbox).unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the probe waited for the child"
        );
        assert_eq!(profile.flags, ["--flag-a"]);
        std::thread::sleep(Duration::from_millis(300));
        assert!(sleepers(HOLDER_SLEEP).is_empty(), "it outlived the probe");
    }

    #[test]
    fn a_program_that_never_ends_is_stopped_and_one_that_floods_is_capped() {
        let Some(sandbox) = sandbox(None) else { return };
        let dir = tempfile::tempdir().unwrap();
        let forever = script(dir.path(), "forever", "echo usage: x\nsleep 600");
        let started = Instant::now();
        assert_eq!(probe(&found(&forever), &sandbox), Err(ProbeError::TimedOut));
        assert!(started.elapsed() < Duration::from_secs(12));

        let flood = script(
            dir.path(),
            "flood",
            "head -c 50000000 /dev/zero | tr '\\0' x",
        );
        let started = Instant::now();
        assert_eq!(probe(&found(&flood), &sandbox), Err(ProbeError::NoHelp));
        assert!(started.elapsed() < Duration::from_secs(12));
    }

    #[test]
    fn without_a_sandbox_the_program_is_not_run() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("ran");
        let tool = script(
            dir.path(),
            "tool",
            &format!("touch {}\necho usage: x", marker.display()),
        );
        // Control: run by hand, it leaves the marker.
        run_fresh(&tool, "--help");
        assert!(marker.exists());
        std::fs::remove_file(&marker).unwrap();

        let missing = Sandbox {
            bwrap: PathBuf::from("/nonexistent/bwrap"),
            home: None,
        };
        let result = probe(&found(&tool), &missing);
        assert!(
            matches!(result, Err(ProbeError::NoSandbox(_))),
            "{result:?}"
        );
        assert!(
            !marker.exists(),
            "the program ran although there was no sandbox"
        );
    }

    #[test]
    fn the_sandbox_command_clears_the_environment_and_hides_the_home() {
        let home = tempfile::tempdir().unwrap();
        let sandbox = Sandbox {
            bwrap: PathBuf::from("bwrap"),
            home: Some(home.path().to_path_buf()),
        };
        let cmd = sandbox.command(Path::new("/opt/x/tool"), &["--help"]);
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        for needed in [
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--clearenv",
        ] {
            assert!(
                args.iter().any(|a| a == needed),
                "{needed} missing from {args:?}"
            );
        }
        let hidden: Vec<&str> = args
            .windows(2)
            .filter(|w| w[0] == "--tmpfs")
            .map(|w| w[1].as_str())
            .collect();
        let home = home.path().to_str().unwrap();
        for dir in ["/home", "/tmp", home] {
            assert!(hidden.contains(&dir), "{dir} is not hidden: {hidden:?}");
        }
        assert_eq!(args.last().map(String::as_str), Some("--help"));
    }
}

#[test]
fn the_registry_survives_a_restart_refuses_forged_files_and_never_stores_authority() {
    let dir = tempfile::tempdir().unwrap();
    let mut profile =
        parse_help("tool", Path::new("/usr/bin/tool"), "abc", "--help", HELP).unwrap();
    profile.authority = "allow".to_owned();
    let mut registry = Registry::open(dir.path()).unwrap();
    registry.put(profile).unwrap();
    assert_eq!(registry.get("tool").unwrap().authority, "none");
    let again = Registry::open(dir.path()).unwrap();
    assert_eq!(again.get("tool"), registry.get("tool"));

    // A file edited by hand to grant something, to name a path, or that is not a registry at all.
    let file = dir.path().join("capabilities.json");
    let good = std::fs::read_to_string(&file).unwrap();
    for forged in [
        good.replace("\"authority\": \"none\"", "\"authority\": \"allow\""),
        good.replace("\"tool\": {", "\"../tool\": {"),
        "{ not json".to_owned(),
        r#"{"version":2,"profiles":{}}"#.to_owned(),
    ] {
        std::fs::write(&file, forged).unwrap();
        assert!(Registry::open(dir.path()).is_err());
    }
    std::fs::write(&file, vec![b' '; (REGISTRY_BYTES + 1) as usize]).unwrap();
    assert!(Registry::open(dir.path()).is_err());
}
