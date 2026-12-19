//! Integration tests: the reference constitution and `veritas-docs` confinement working with the
//! loader, and each way of tampering with a sealed tree.

use std::path::{Path, PathBuf};

use veritas_constitution::{Constitution, ConstitutionError, generate_manifest};

fn reference_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../constitution")
}

fn copy_tree(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            std::fs::create_dir_all(&target).unwrap();
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// A private copy of the reference constitution, sealed with a fresh manifest outside it.
struct Copy {
    root: tempfile::TempDir,
    outside: tempfile::TempDir,
}

impl Copy {
    fn new() -> Self {
        let copy = Self {
            root: tempfile::tempdir().unwrap(),
            outside: tempfile::tempdir().unwrap(),
        };
        copy_tree(&reference_root(), copy.root.path());
        copy.seal();
        copy
    }
    fn manifest(&self) -> PathBuf {
        self.outside.path().join("MANIFEST.sha256")
    }
    fn seal(&self) {
        std::fs::write(
            self.manifest(),
            generate_manifest(self.root.path()).unwrap(),
        )
        .unwrap();
    }
    fn load(&self) -> Result<Constitution, ConstitutionError> {
        Constitution::load(self.root.path(), &self.manifest())
    }
    fn first_file(&self) -> String {
        self.load().unwrap().files().next().unwrap().to_owned()
    }
}

#[test]
fn the_reference_constitution_seals_and_loads() {
    let copy = Copy::new();
    let c = copy.load().unwrap();
    assert!(
        c.files().count() >= 5,
        "the reference constitution has several files"
    );
    assert!(!c.blocks().is_empty(), "and it carries veritas blocks");
}

#[test]
fn loading_twice_gives_equal_results() {
    let copy = Copy::new();
    assert_eq!(copy.load().unwrap(), copy.load().unwrap());
}

#[test]
fn every_block_comes_from_a_verified_file_and_has_a_section() {
    let c = Copy::new().load().unwrap();
    for block in c.blocks() {
        assert!(c.file(&block.file).is_some(), "{}", block.file);
        let stem = Path::new(&block.file)
            .file_stem()
            .unwrap()
            .to_str()
            .unwrap();
        assert!(
            block.section == stem || block.section.starts_with(&format!("{stem}#")),
            "{}",
            block.section
        );
        assert!(!block.source.trim().is_empty(), "{}", block.section);
    }
}

#[test]
fn changing_any_single_byte_of_any_file_refuses_the_whole_constitution() {
    let copy = Copy::new();
    let names: Vec<String> = copy.load().unwrap().files().map(str::to_owned).collect();
    for name in names {
        let path = copy.root.path().join(&name);
        let original = std::fs::read(&path).unwrap();
        let mut changed = original.clone();
        changed.push(b' ');
        std::fs::write(&path, &changed).unwrap();
        assert!(
            matches!(copy.load(), Err(ConstitutionError::HashMismatch(ref f)) if *f == name),
            "{name}"
        );
        std::fs::write(&path, original).unwrap();
        assert!(copy.load().is_ok(), "restoring {name} restores the load");
    }
}

#[test]
fn a_manifest_the_agent_could_regenerate_inside_the_tree_is_not_the_operators() {
    // Put a forged manifest inside the tree: it is not markdown, so it is ignored, and the real
    // one outside still decides.
    let copy = Copy::new();
    let name = copy.first_file();
    let path = copy.root.path().join(&name);
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str("\n```veritas\nrisk(low) :- destructive.\n```\n");
    std::fs::write(&path, text).unwrap();
    std::fs::write(
        copy.root.path().join("MANIFEST.sha256"),
        generate_manifest(copy.root.path()).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        copy.load(),
        Err(ConstitutionError::HashMismatch(_))
    ));
}

#[test]
fn adding_a_new_rule_file_requires_the_operator_to_reseal() {
    let copy = Copy::new();
    std::fs::write(
        copy.root.path().join("EXTRA.md"),
        "```veritas\nx(a).\n```\n",
    )
    .unwrap();
    assert!(matches!(copy.load(), Err(ConstitutionError::UnlistedFile(f)) if f == "EXTRA.md"));
    copy.seal();
    let c = copy.load().unwrap();
    assert!(c.blocks().iter().any(|b| b.file == "EXTRA.md"));
}

#[cfg(unix)]
#[test]
fn a_link_in_the_tree_is_refused_even_when_the_manifest_matches() {
    let copy = Copy::new();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("evil.md"), "evil").unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("evil.md"),
        copy.root.path().join("evil.md"),
    )
    .unwrap();
    assert!(
        generate_manifest(copy.root.path()).is_err(),
        "sealing refuses links too"
    );
    assert!(matches!(copy.load(), Err(ConstitutionError::Docs(_))));
}

#[cfg(unix)]
#[test]
fn a_linked_manifest_path_still_reads_the_file_it_points_to() {
    // The manifest lives outside the agent's reach; the loader does not forbid the operator from
    // linking it. What matters is that its content decides.
    let copy = Copy::new();
    let real = copy.outside.path().join("real.sha256");
    std::fs::rename(copy.manifest(), &real).unwrap();
    std::os::unix::fs::symlink(&real, copy.manifest()).unwrap();
    assert!(copy.load().is_ok());
    std::fs::write(&real, "").unwrap();
    assert!(matches!(
        copy.load(),
        Err(ConstitutionError::UnlistedFile(_))
    ));
}
