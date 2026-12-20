//! Integration tests: confined writes and tree validation working against the same directory.

use std::path::Path;

#[cfg(unix)]
use veritas_docs::DocsError;
use veritas_docs::{validate_tree, write_confined};

#[cfg(unix)]
fn link(target: &Path, at: &Path) {
    std::os::unix::fs::symlink(target, at).unwrap();
}

#[test]
fn a_tree_built_only_with_write_confined_always_validates() {
    let dir = tempfile::tempdir().unwrap();
    for path in ["a.md", "d/b.md", "d/e/f/c.md", "d/e/g.md", "other/h.md"] {
        write_confined(dir.path(), Path::new(path), path.as_bytes()).unwrap();
        validate_tree(dir.path()).unwrap();
    }
}

#[test]
fn a_write_leaves_no_temporary_files_behind() {
    let dir = tempfile::tempdir().unwrap();
    for n in 0..20 {
        write_confined(dir.path(), Path::new("f.txt"), format!("v{n}").as_bytes()).unwrap();
    }
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["f.txt"]);
    assert_eq!(std::fs::read(dir.path().join("f.txt")).unwrap(), b"v19");
}

#[test]
fn binary_and_empty_content_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let bytes: Vec<u8> = (0..=255).collect();
    write_confined(dir.path(), Path::new("bin"), &bytes).unwrap();
    write_confined(dir.path(), Path::new("empty"), b"").unwrap();
    assert_eq!(std::fs::read(dir.path().join("bin")).unwrap(), bytes);
    assert!(std::fs::read(dir.path().join("empty")).unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn a_link_anywhere_in_the_tree_fails_validation_with_confinement() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    write_confined(dir.path(), Path::new("deep/er/file"), b"x").unwrap();
    link(outside.path(), &dir.path().join("deep/er/escape"));
    let err = validate_tree(dir.path()).unwrap_err();
    assert!(matches!(err, DocsError::Confinement { .. }), "{err:?}");
}

#[cfg(unix)]
#[test]
fn a_dangling_link_is_still_a_link() {
    let dir = tempfile::tempdir().unwrap();
    link(
        Path::new("/nonexistent/target"),
        &dir.path().join("dangling"),
    );
    assert!(matches!(
        validate_tree(dir.path()),
        Err(DocsError::Confinement { .. })
    ));
}

#[cfg(unix)]
#[test]
fn writing_through_a_linked_directory_is_refused_and_nothing_lands_outside() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    link(outside.path(), &dir.path().join("sub"));
    let err = write_confined(dir.path(), Path::new("sub/evil.txt"), b"x").unwrap_err();
    assert!(matches!(err, DocsError::Confinement { .. }), "{err:?}");
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn writing_onto_a_linked_file_is_refused_and_the_target_is_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let victim = outside.path().join("victim");
    std::fs::write(&victim, "original").unwrap();
    link(&victim, &dir.path().join("f"));
    assert!(write_confined(dir.path(), Path::new("f"), b"overwritten").is_err());
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "original");
}

#[cfg(unix)]
#[test]
fn a_root_that_is_a_link_is_refused_for_writes() {
    let real = tempfile::tempdir().unwrap();
    let holder = tempfile::tempdir().unwrap();
    let root = holder.path().join("root");
    link(real.path(), &root);
    assert!(write_confined(&root, Path::new("f"), b"x").is_err());
    assert_eq!(std::fs::read_dir(real.path()).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn an_unreadable_directory_fails_validation_instead_of_being_skipped() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let locked = dir.path().join("locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::write(locked.join("f"), "x").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    // Root reads anything, so the check only means something when the lock took effect.
    let locked_out = std::fs::read_dir(&locked).is_err();
    let result = validate_tree(dir.path());
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    if locked_out {
        assert!(result.is_err());
    }
}
