//! Where the constitution lives once installed: a copy under the data directory
//! (`~/.local/share/veritas-axiom/constitution`), so the hooks and the MCP entry do not depend on
//! a project checkout. The manifest stays where the operator keeps it. A tree is copied only if it
//! already matches that manifest, the copy is checked against it again before it replaces anything,
//! and the copy it replaces is kept beside it.

use std::path::{Path, PathBuf};

use veritas_constitution::Constitution;

use crate::install::Applied;

/// Entries in one tree; more is not a constitution.
const MAX_ENTRIES: usize = 10_000;
/// Directory depth.
const MAX_DEPTH: usize = 16;

/// The files of a tree, relative, sorted. A link or anything that is neither a file nor a directory
/// is an error, not skipped: the constitution loader refuses links too, so a copy that dropped one
/// would not be the tree the operator vouched for.
fn files_of(root: &Path) -> Result<Vec<PathBuf>, String> {
    fn walk(dir: &Path, rel: &Path, depth: usize, out: &mut Vec<PathBuf>) -> Result<(), String> {
        if depth > MAX_DEPTH {
            return Err(format!(
                "{} is nested deeper than {MAX_DEPTH}",
                dir.display()
            ));
        }
        for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            let rel = rel.join(entry.file_name());
            if kind.is_dir() {
                walk(&entry.path(), &rel, depth + 1, out)?;
            } else if kind.is_file() {
                out.push(rel);
            } else {
                return Err(format!(
                    "{} is a link or special file",
                    entry.path().display()
                ));
            }
            if out.len() > MAX_ENTRIES {
                return Err(format!("more than {MAX_ENTRIES} files"));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, Path::new(""), 0, &mut out)?;
    out.sort();
    Ok(out)
}

fn same_tree(a: &Path, b: &Path) -> Result<bool, String> {
    let (left, right) = (files_of(a)?, files_of(b)?);
    if left != right {
        return Ok(false);
    }
    for file in left {
        let (x, y) = (std::fs::read(a.join(&file)), std::fs::read(b.join(&file)));
        match (x, y) {
            (Ok(x), Ok(y)) if x == y => {}
            _ => return Ok(false),
        }
    }
    Ok(true)
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    for file in files_of(from)? {
        let target = to.join(&file);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::copy(from.join(&file), &target)
            .map_err(|e| format!("{}: {e}", target.display()))?;
    }
    // An empty tree has no files to create its directory.
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))
}

/// Put a copy of `source` in `<data_dir>/constitution` and return that path.
///
/// `source` must load against `manifest` first, and the copy must load against it again before it
/// takes the place of the previous one; the previous copy is renamed to
/// `constitution.previous-<unix time>`. A tree already identical to the installed one, or the
/// installed copy itself, changes nothing. On any failure the installed copy is as it was and no
/// temporary directory is left.
///
/// # Errors
/// The tree does not match the manifest, holds a link, or cannot be read or written.
pub fn install_constitution(
    source: &Path,
    manifest: &Path,
    data_dir: &Path,
) -> Result<(PathBuf, Applied), String> {
    Constitution::load(source, manifest)
        .map_err(|e| format!("{} does not load: {e}", source.display()))?;
    let installed = data_dir.join("constitution");
    // The path goes into the hooks and is compared with canonical paths later, so it is canonical.
    let canonical = |path: &Path| {
        path.canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))
    };
    if let (Ok(a), Ok(b)) = (source.canonicalize(), installed.canonicalize())
        && a == b
    {
        return Ok((b, Applied::Unchanged));
    }
    if installed.is_dir() && same_tree(source, &installed)? {
        return Ok((canonical(&installed)?, Applied::Unchanged));
    }
    std::fs::create_dir_all(data_dir).map_err(|e| format!("{}: {e}", data_dir.display()))?;
    let staging = data_dir.join(format!("constitution.new-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    let built = copy_tree(source, &staging).and_then(|()| {
        Constitution::load(&staging, manifest)
            .map(|_| ())
            .map_err(|e| format!("the copy does not load: {e}"))
    });
    if let Err(error) = built {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(error);
    }
    let previous = if installed.exists() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut target = data_dir.join(format!("constitution.previous-{stamp}"));
        let mut n = 0;
        while target.exists() {
            n += 1;
            target = data_dir.join(format!("constitution.previous-{stamp}-{n}"));
        }
        if let Err(e) = std::fs::rename(&installed, &target) {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(format!("{}: {e}", installed.display()));
        }
        Some(target)
    } else {
        None
    };
    if let Err(e) = std::fs::rename(&staging, &installed) {
        if let Some(previous) = &previous {
            let _ = std::fs::rename(previous, &installed);
        }
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!("{}: {e}", installed.display()));
    }
    Ok((
        canonical(&installed)?,
        Applied::Written { backup: previous },
    ))
}

#[cfg(test)]
mod tests;
