//! Filesystem confinement for the constitution and library trees.
//!
//! Symbolic links and Windows reparse points are refused everywhere inside a root, so a
//! write cannot be redirected outside it. The check and the later write are separate
//! syscalls, so a racing local process could still swap a directory for a link in between;
//! this guards against links already present, not against a hostile process on the same host.

use std::path::{Component, Path};

use crate::atomic::write_atomic;
use crate::error::{DocsError, DocsResult};

/// Atomically write `bytes` to `relative` under `root`, creating missing directories.
///
/// `relative` must be a normalized relative path (no `..`, no root, no empty path). Every
/// existing component, including the final target, must be an ordinary file or directory.
///
/// # Errors
/// [`DocsError::Confinement`] for a link or an escaping path; I/O errors otherwise.
pub fn write_confined(root: &Path, relative: &Path, bytes: &[u8]) -> DocsResult<()> {
    validate_relative(relative)?;
    inspect_root(root)?;
    let components: Vec<_> = relative.components().collect();
    let mut current = root.to_path_buf();
    for component in &components[..components.len() - 1] {
        current.push(component.as_os_str());
        // lgtm [rust/path-injection]
        match std::fs::symlink_metadata(&current) {
            Ok(metadata) => require_directory(&current, &metadata)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir(&current)?; // lgtm [rust/path-injection]
                inspect_created_directory(&current)?;
            }
            Err(error) => return Err(error.into()),
        }
    }
    let target = root.join(relative);
    inspect_final(&target)?;
    write_atomic(&target, bytes)
}

/// Validate a whole tree: no symbolic links or reparse points anywhere under `root`.
///
/// Strict: an entry that cannot be listed or inspected (permission denied, removed mid-walk) is an
/// error, not skipped, because a tree that cannot be fully inspected is not verified. An absent
/// `root` is accepted (nothing to confine).
///
/// # Errors
/// [`DocsError::Confinement`] for a link, an I/O error if any entry cannot be inspected.
pub fn validate_tree(root: &Path) -> DocsResult<()> {
    walk_tree(root, false)
}

/// Walk `root` and refuse any symbolic link or reparse point.
///
/// Time is linear in the number of entries (one `read_dir` per directory and one `lstat` per
/// entry); auxiliary space is the stack of directories still to visit.
///
/// With `tolerate_churn`, entries that vanish or become unreadable mid-walk are skipped (concurrent
/// writers on Windows); links that are observed are still refused.
fn walk_tree(root: &Path, tolerate_churn: bool) -> DocsResult<()> {
    // lgtm [rust/path-injection]
    match std::fs::symlink_metadata(root) {
        Ok(metadata) => require_directory(root, &metadata)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        // lgtm [rust/path-injection]
        let entries = match std::fs::read_dir(&directory) {
            Ok(entries) => entries,
            // The directory vanished after the walk observed it (concurrent
            // commits churn lock and temp files); an absent directory hides
            // nothing that was observed. Same tolerance as the absent root.
            Err(error) if tolerate_churn && error.kind() == std::io::ErrorKind::NotFound => {
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                // The directory went away mid-listing; the rest of it is
                // as unobserved as the part already read. On Windows the
                // same churn surfaces as sharing violations or
                // delete-pending handles instead of NotFound.
                Err(error) if tolerate_churn && is_transient_churn(&error) => break,
                Err(error) => return Err(error.into()),
            };
            let path = entry.path();
            // Vanish-tolerant, never link-tolerant: an entry unstatable by
            // the time it is probed — deleted outright, or held and
            // rename-replaced by a concurrent commit under Windows sharing
            // semantics — was not observed, so there is nothing to refuse;
            // every entry that IS stat-able must pass the link-like check
            // below.
            // lgtm [rust/path-injection]
            let metadata = match std::fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) if tolerate_churn && is_transient_churn(&error) => continue,
                Err(error) => return Err(error.into()),
            };
            if is_link_like(&metadata) {
                return Err(confined(&path));
            }
            if metadata.is_dir() {
                stack.push(path);
            }
        }
    }
    Ok(())
}

/// Whether metadata identifies a symbolic link or Windows reparse point.
#[must_use]
pub(crate) fn is_link_like(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

/// Whether a walk-probe error is concurrent-writer churn rather than a
/// verdict about the tree.
///
/// Windows rename semantics give the vanish race a second shape: the
/// atomic writer rename-replaces files and a concurrent writer holds
/// lock and temp files, so a stat on an already-listed entry can
/// fail with a sharing violation (`PermissionDenied`) or
/// `ERROR_DELETE_PENDING` for a path that exists again — or does not —
/// an instant later. Like NotFound, neither says anything stable enough
/// to act on, so the walk skips the entry; any entry that does stat
/// still faces the link-like refusal.
fn is_transient_churn(error: &std::io::Error) -> bool {
    // ERROR_DELETE_PENDING: std maps sharing violations to
    // PermissionDenied but leaves this one an unmapped raw code.
    const ERROR_DELETE_PENDING: i32 = 303;
    error.kind() == std::io::ErrorKind::NotFound
        || error.kind() == std::io::ErrorKind::PermissionDenied
        || error.raw_os_error() == Some(ERROR_DELETE_PENDING)
}

fn inspect_root(root: &Path) -> DocsResult<()> {
    let metadata = std::fs::symlink_metadata(root)?; // lgtm [rust/path-injection]
    require_directory(root, &metadata)
}

fn inspect_final(path: &Path) -> DocsResult<()> {
    // lgtm [rust/path-injection]
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if is_link_like(&metadata) => Err(confined(path)),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn inspect_created_directory(path: &Path) -> DocsResult<()> {
    let metadata = std::fs::symlink_metadata(path)?; // lgtm [rust/path-injection]
    require_directory(path, &metadata)
}

fn require_directory(path: &Path, metadata: &std::fs::Metadata) -> DocsResult<()> {
    if is_link_like(metadata) {
        return Err(confined(path));
    }
    if !metadata.is_dir() {
        return Err(DocsError::Io(std::io::Error::new(
            std::io::ErrorKind::NotADirectory,
            format!("path component is not a directory: {}", path.display()),
        )));
    }
    Ok(())
}

fn validate_relative(relative: &Path) -> DocsResult<()> {
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(DocsError::Confinement {
            path: relative.to_path_buf(),
            reason: "path is not a normalized relative path",
        });
    }
    Ok(())
}

fn confined(path: &Path) -> DocsError {
    DocsError::Confinement {
        path: path.to_path_buf(),
        reason: "symbolic links and reparse points are not allowed inside the confined tree",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_metadata_helper_accepts_regular_entries() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(!is_link_like(&std::fs::symlink_metadata(file).unwrap()));
    }

    #[cfg(unix)]
    #[test]
    fn link_metadata_helper_rejects_dangling_links() {
        let temp = tempfile::tempdir().unwrap();
        let link = temp.path().join("link");
        std::os::unix::fs::symlink(temp.path().join("missing"), &link).unwrap();
        assert!(is_link_like(&std::fs::symlink_metadata(link).unwrap()));
    }

    #[cfg(unix)]
    fn link_directory(target: &Path, link: &Path) -> bool {
        std::os::unix::fs::symlink(target, link).unwrap();
        true
    }

    #[cfg(windows)]
    fn link_directory(target: &Path, link: &Path) -> bool {
        match std::os::windows::fs::symlink_dir(target, link) {
            Ok(()) => true,
            Err(error) if error.raw_os_error() == Some(1314) => {
                eprintln!("skipping link assertion: Windows privilege unavailable");
                false
            }
            Err(error) => panic!("failed to create directory link: {error}"),
        }
    }

    /// A walk beside create/delete churn (a concurrent commit's `.git`
    /// lock and temp files, an atomic writer's temp renames) must not
    /// fail on an entry that vanishes between read_dir and stat — while
    /// a link the walk does observe is still refused, and the walk runs
    /// clean once the churn stops.
    #[test]
    fn tree_walks_skip_entries_that_vanish_but_still_refuse_observed_links() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("wiki");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("page.md"), b"x").unwrap();
        let scratch = root.join("scratch");
        let stop = Arc::new(AtomicBool::new(false));
        let racer = {
            let scratch = scratch.clone();
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let _ = std::fs::write(&scratch, b"churn");
                    let _ = std::fs::remove_file(&scratch);
                }
            })
        };
        for _ in 0..200 {
            walk_tree(&root, true).unwrap();
        }
        stop.store(true, Ordering::Relaxed);
        racer.join().unwrap();
        let _ = std::fs::remove_file(&scratch);

        // Churn settled: a plain walk over the now-stable tree must
        // succeed, proving the skip tolerance above leaves no lingering
        // failure behind on the next walk.
        walk_tree(&root, true).unwrap();

        #[cfg(any(unix, windows))]
        {
            let outside = temp.path().join("outside");
            std::fs::create_dir(&outside).unwrap();
            if link_directory(&outside, &root.join("escape")) {
                assert!(matches!(
                    walk_tree(&root, true),
                    Err(DocsError::Confinement { .. })
                ));
            }
        }
    }

    /// Vanish tolerance is for read_dir race entries only: a direct
    /// target's own semantics are unchanged — absent stays acceptable
    /// (nothing to confine), an observed link stays refused.
    #[test]
    fn direct_targets_keep_their_own_absence_and_link_semantics() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("wiki");
        std::fs::create_dir_all(&root).unwrap();
        let absent = root.join("absent.md");
        assert!(inspect_final(&absent).is_ok());

        std::fs::write(&absent, b"x").unwrap();
        assert!(inspect_final(&absent).is_ok());

        #[cfg(any(unix, windows))]
        {
            let outside = temp.path().join("outside");
            std::fs::create_dir(&outside).unwrap();
            let linked = root.join("linked.md");
            if link_directory(&outside, &linked) {
                assert!(matches!(
                    inspect_final(&linked),
                    Err(DocsError::Confinement { .. })
                ));
            }
        }
    }

    #[test]
    fn write_confined_writes_inside_the_root() {
        let temp = tempfile::tempdir().unwrap();
        write_confined(temp.path(), Path::new("rules/core.md"), b"ok").unwrap();
        assert_eq!(
            std::fs::read(temp.path().join("rules/core.md")).unwrap(),
            b"ok"
        );
    }

    #[test]
    fn write_confined_refuses_paths_that_leave_the_root() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        std::fs::create_dir(&root).unwrap();
        for bad in ["../escape.md", "/abs.md", "a/../../escape.md", ""] {
            assert!(
                write_confined(&root, Path::new(bad), b"x").is_err(),
                "{bad:?} must be refused"
            );
        }
        assert!(!temp.path().join("escape.md").exists());
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn write_confined_refuses_a_symlinked_directory_and_leaves_the_outside_untouched() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let outside = temp.path().join("outside");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&outside).unwrap();
        if !link_directory(&outside, &root.join("link")) {
            return;
        }
        let result = write_confined(&root, Path::new("link/x.md"), b"x");
        assert!(
            matches!(result, Err(DocsError::Confinement { .. })),
            "{result:?}"
        );
        assert!(!outside.join("x.md").exists(), "the write escaped the root");
        // Control: a regular sibling directory still accepts the write.
        write_confined(&root, Path::new("real/x.md"), b"x").unwrap();
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn write_confined_refuses_a_symlinked_target_file() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let outside = temp.path().join("outside");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&outside).unwrap();
        if !link_directory(&outside, &root.join("link.md")) {
            return;
        }
        assert!(matches!(
            write_confined(&root, Path::new("link.md"), b"x"),
            Err(DocsError::Confinement { .. })
        ));
    }

    #[test]
    fn validate_tree_accepts_a_plain_directory_without_git() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("a.md"), b"x").unwrap();
        validate_tree(temp.path()).unwrap();
    }
}

#[cfg(all(test, unix))]
mod strict_tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn an_entry_that_cannot_be_inspected_is_refused_in_strict_mode_and_skipped_when_tolerated() {
        let temp = tempfile::tempdir().unwrap();
        let locked = temp.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::write(locked.join("a.md"), b"x").unwrap();
        // Listable but not searchable: the names can be read, `lstat` on them fails.
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o444)).unwrap();
        // Root can stat anything; the guard only means something for an unprivileged user.
        let inspectable = std::fs::symlink_metadata(locked.join("a.md")).is_ok();
        let strict = validate_tree(temp.path());
        let tolerant = walk_tree(temp.path(), true);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        if !inspectable {
            assert!(strict.is_err(), "an uninspectable directory must not pass");
            assert!(tolerant.is_ok());
        }
    }
}
