use std::path::{Path, PathBuf};

use super::install_constitution;
use crate::install::Applied;

/// A constitution tree with a manifest outside it, and an empty data directory.
fn site() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("repo/constitution");
    std::fs::create_dir_all(source.join("sub")).unwrap();
    std::fs::write(source.join("RULES.md"), "# rules\n").unwrap();
    std::fs::write(source.join("sub/MORE.md"), "# more\n").unwrap();
    let manifest = dir.path().join("MANIFEST.sha256");
    std::fs::write(
        &manifest,
        veritas_constitution::generate_manifest(&source).unwrap(),
    )
    .unwrap();
    let data = dir.path().join("data/veritas-axiom");
    (dir, source, manifest, data)
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|r| {
            r.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[test]
fn the_tree_is_copied_exactly_and_loads_against_the_operators_manifest() {
    let (_dir, source, manifest, data) = site();
    let (copy, change) = install_constitution(&source, &manifest, &data).unwrap();
    // Canonical (a temporary directory is behind a link on macOS and gets a `\\?\` prefix on Windows).
    assert_eq!(copy, data.join("constitution").canonicalize().unwrap());
    assert_eq!(change, Applied::Written { backup: None });
    assert_eq!(
        std::fs::read_to_string(copy.join("sub/MORE.md")).unwrap(),
        "# more\n"
    );
    veritas_constitution::Constitution::load(&copy, &manifest).unwrap();
    assert_eq!(
        names(&data),
        vec!["constitution"],
        "temporary files left behind"
    );
}

#[test]
fn installing_what_is_already_installed_touches_nothing() {
    let (_dir, source, manifest, data) = site();
    install_constitution(&source, &manifest, &data).unwrap();
    let before = std::fs::metadata(data.join("constitution/RULES.md"))
        .unwrap()
        .modified()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    let (_, change) = install_constitution(&source, &manifest, &data).unwrap();
    assert_eq!(change, Applied::Unchanged);
    assert_eq!(
        std::fs::metadata(data.join("constitution/RULES.md"))
            .unwrap()
            .modified()
            .unwrap(),
        before
    );
    // The installed copy as its own source (what `run` resolves) is also a no-op.
    let (_, change) = install_constitution(&data.join("constitution"), &manifest, &data).unwrap();
    assert_eq!(change, Applied::Unchanged);
    assert_eq!(names(&data), vec!["constitution"]);
}

/// A newer constitution replaces the copy, and the one it replaced is kept beside it.
#[test]
fn a_changed_constitution_replaces_the_copy_and_keeps_the_previous_one() {
    let (_dir, source, manifest, data) = site();
    install_constitution(&source, &manifest, &data).unwrap();
    std::fs::write(source.join("RULES.md"), "# rules v2\n").unwrap();
    std::fs::write(
        &manifest,
        veritas_constitution::generate_manifest(&source).unwrap(),
    )
    .unwrap();
    let (copy, change) = install_constitution(&source, &manifest, &data).unwrap();
    let Applied::Written {
        backup: Some(previous),
    } = change
    else {
        panic!("{change:?}")
    };
    assert_eq!(
        std::fs::read_to_string(copy.join("RULES.md")).unwrap(),
        "# rules v2\n"
    );
    assert_eq!(
        std::fs::read_to_string(previous.join("RULES.md")).unwrap(),
        "# rules\n"
    );
    assert_eq!(names(&data).len(), 2);
}

/// The manifest is the operator's. A tree that does not match it is never installed, and the copy
/// already there stays as it was.
#[test]
fn a_tree_that_does_not_match_the_manifest_is_refused_and_changes_nothing() {
    let (_dir, source, manifest, data) = site();
    install_constitution(&source, &manifest, &data).unwrap();
    std::fs::write(source.join("RULES.md"), "# tampered\n").unwrap();
    assert!(install_constitution(&source, &manifest, &data).is_err());
    assert_eq!(
        std::fs::read_to_string(data.join("constitution/RULES.md")).unwrap(),
        "# rules\n"
    );
    assert_eq!(names(&data), vec!["constitution"]);
    // And a fresh data directory is not even created.
    let fresh = data.parent().unwrap().join("fresh");
    assert!(install_constitution(&source, &manifest, &fresh).is_err());
    assert!(!fresh.exists());
}

#[cfg(unix)]
#[test]
fn a_link_in_the_source_is_refused_and_nothing_is_left_behind() {
    let (_dir, source, manifest, data) = site();
    std::os::unix::fs::symlink("/etc/hostname", source.join("LINK.md")).unwrap();
    assert!(install_constitution(&source, &manifest, &data).is_err());
    assert!(names(&data).is_empty() && !data.join("constitution").exists());
}

/// The path handed back goes into the hooks, and everything that later compares against it
/// (`doctor`, the manifest path) is canonical. On macOS `/var` is a link to `/private/var`, so a
/// path that is not canonical made `doctor` call a fresh install stale.
#[cfg(unix)]
#[test]
fn the_path_handed_back_is_canonical_even_when_the_data_directory_is_behind_a_link() {
    let (dir, source, manifest, _) = site();
    let real = dir.path().join("real-share");
    std::fs::create_dir_all(&real).unwrap();
    let link = dir.path().join("link-share");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let (copy, _) = install_constitution(&source, &manifest, &link.join("veritas-axiom")).unwrap();
    assert_eq!(copy, copy.canonicalize().unwrap(), "{}", copy.display());
    assert!(
        copy.starts_with(real.canonicalize().unwrap()),
        "{}",
        copy.display()
    );
    // The no-change path answers the same way.
    let (again, change) =
        install_constitution(&source, &manifest, &link.join("veritas-axiom")).unwrap();
    assert_eq!((again, change), (copy, crate::install::Applied::Unchanged));
}
