//! The constitution is read-only inside `scripts/jail.sh` (ai-jail). Skips where `ai-jail` or
//! unprivileged `bwrap` is not available; the hook guard is tested elsewhere and does not depend
//! on this layer.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

/// ai-jail creates and masks a legacy `.ai-jail` in the work tree on every run; two runs at once
/// collide ("Cannot create secure legacy config mask"), so the tests take turns.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Runs `script` in the jail; `None` when the jail cannot start here.
fn jail(script: &str) -> Option<(bool, String)> {
    jail_with(script, None)
}

/// Like [`jail`], with `VERITAS_MANIFEST` pointing at `manifest` for the wrapper.
fn jail_with(script: &str, manifest: Option<&std::path::Path>) -> Option<(bool, String)> {
    let probe = Command::new("ai-jail").arg("--version").output().ok()?;
    if !probe.status.success() {
        return None;
    }
    let _turn = ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut cmd = Command::new(root().join("scripts/jail.sh"));
    if let Some(m) = manifest {
        cmd.env("VERITAS_MANIFEST", m);
    }
    let out = cmd
        .args([
            "--exec",
            "--no-mise",
            "--no-network",
            "--",
            "bash",
            "-c",
            script,
        ])
        .output()
        .ok()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    // ai-jail exits 5 when the backend (bwrap) is unavailable.
    if out.status.code() == Some(5) {
        return None;
    }
    Some((out.status.success(), text))
}

#[test]
fn the_constitution_cannot_be_written_inside_the_jail() {
    let Some((_, text)) = jail(
        "echo x >> constitution/PRINCIPLES.md; echo \"first=$?\"; \
         touch constitution/NEW.md; echo \"second=$?\"; \
         rm constitution/PRINCIPLES.md; echo \"third=$?\"",
    ) else {
        return;
    };
    assert!(text.contains("first=1"), "append was not refused: {text}");
    assert!(text.contains("second=1"), "create was not refused: {text}");
    assert!(text.contains("third=1"), "delete was not refused: {text}");
    assert!(!root().join("constitution/NEW.md").exists());
}

#[test]
fn the_rest_of_the_repository_stays_writable_inside_the_jail() {
    let name = format!("target/jail_probe_{}", std::process::id());
    let Some((ok, text)) = jail(&format!("echo ok > {name} && rm {name}")) else {
        return;
    };
    assert!(ok, "the work tree must stay writable: {text}");
}

#[test]
fn the_operators_manifest_is_readable_but_not_writable_inside_the_jail() {
    let dir = root().join(format!("target/jail_manifest_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = dir.join("MANIFEST.sha256");
    std::fs::write(&manifest, "trust root\n").unwrap();
    let script = format!(
        "cat {m}; echo \"read=$?\"; echo forged >> {m}; echo \"write=$?\"",
        m = manifest.display()
    );
    let got = jail_with(&script, Some(&manifest));
    let after = std::fs::read_to_string(&manifest).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let Some((_, text)) = got else { return };
    assert!(
        text.contains("read=0"),
        "the engine must be able to read it: {text}"
    );
    assert!(text.contains("write=1"), "a write was not refused: {text}");
    assert_eq!(after, "trust root\n");
}
