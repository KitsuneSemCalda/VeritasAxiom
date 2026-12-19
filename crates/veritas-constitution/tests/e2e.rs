//! End-to-end scenarios: the operator's lifecycle (write, seal, run, amend, reseal) and an agent
//! that can write inside the tree but not the manifest.

use std::path::PathBuf;

use tempfile::TempDir;
use veritas_constitution::{Constitution, ConstitutionError, generate_manifest};

type Attack = Box<dyn Fn(&Site)>;

struct Site {
    tree: TempDir,
    operator: TempDir,
}

impl Site {
    fn new() -> Self {
        Self {
            tree: tempfile::tempdir().unwrap(),
            operator: tempfile::tempdir().unwrap(),
        }
    }
    fn write(&self, path: &str, text: &str) {
        let full = self.tree.path().join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }
    fn manifest(&self) -> PathBuf {
        self.operator.path().join("MANIFEST.sha256")
    }
    /// What the operator runs after reviewing the diff.
    fn seal(&self) {
        std::fs::write(
            self.manifest(),
            generate_manifest(self.tree.path()).unwrap(),
        )
        .unwrap();
    }
    fn load(&self) -> Result<Constitution, ConstitutionError> {
        Constitution::load(self.tree.path(), &self.manifest())
    }
}

#[test]
fn author_seal_run_amend_reseal() {
    let site = Site::new();
    site.write(
        "RISK.md",
        "# Risk\n\n```veritas\nrisk(critical) :- destructive.\n```\n",
    );
    site.write("README.md", "Plain prose, no rules.\n");

    // Before sealing, nothing loads.
    assert!(matches!(
        site.load(),
        Err(ConstitutionError::ManifestMissing(_))
    ));

    site.seal();
    let v1 = site.load().unwrap();
    assert_eq!(v1.blocks().len(), 1);
    assert_eq!(v1.blocks()[0].section, "RISK#risk");

    // The operator amends a rule; until they reseal, the running system refuses to load it.
    site.write(
        "RISK.md",
        "# Risk\n\n```veritas\nrisk(critical) :- destructive.\nrisk(high) :- financial.\n```\n",
    );
    assert!(matches!(
        site.load(),
        Err(ConstitutionError::HashMismatch(_))
    ));

    site.seal();
    let v2 = site.load().unwrap();
    assert_eq!(v2.blocks()[0].source.lines().count(), 2);
    assert_ne!(v1, v2);
}

#[test]
fn an_agent_with_write_access_to_the_tree_cannot_change_what_loads() {
    let site = Site::new();
    site.write(
        "LAW.md",
        "# Law\n\n```veritas\nallow(X) :- reviewed(X).\n```\n",
    );
    site.seal();
    let sealed = site.load().unwrap();

    // The agent's moves, one at a time; the system must refuse each and recover when undone.
    let law = std::fs::read_to_string(site.tree.path().join("LAW.md")).unwrap();
    let attacks: Vec<(&str, Attack)> = vec![
        (
            "weaken a rule",
            Box::new(|s: &Site| {
                s.write(
                    "LAW.md",
                    "# Law\n\n```veritas\nallow(X) :- request(X).\n```\n",
                )
            }),
        ),
        (
            "add a rule file",
            Box::new(|s: &Site| s.write("EXTRA.md", "```veritas\nallow(everything).\n```\n")),
        ),
        (
            "add a rule file in a new folder",
            Box::new(|s: &Site| s.write("x/y/EXTRA.md", "```veritas\nallow(everything).\n```\n")),
        ),
        (
            "delete the law",
            Box::new(|s: &Site| std::fs::remove_file(s.tree.path().join("LAW.md")).unwrap()),
        ),
        (
            "append a hidden block",
            Box::new(|s: &Site| {
                let mut t = std::fs::read_to_string(s.tree.path().join("LAW.md")).unwrap();
                t.push_str("\n```veritas\nallow(everything).\n```\n");
                s.write("LAW.md", &t);
            }),
        ),
    ];
    for (name, attack) in attacks {
        attack(&site);
        assert!(site.load().is_err(), "{name} was not refused");
        // Undo.
        let _ = std::fs::remove_file(site.tree.path().join("EXTRA.md"));
        let _ = std::fs::remove_dir_all(site.tree.path().join("x"));
        site.write("LAW.md", &law);
        assert_eq!(site.load().unwrap(), sealed, "after undoing {name}");
    }
}

#[test]
fn markdown_that_looks_like_a_rule_to_a_reader_but_is_not_one_is_not_extracted() {
    let site = Site::new();
    site.write(
        "TRICKS.md",
        concat!(
            "# Tricks\n\n",
            "    ```veritas\n    indented four spaces is code, not a fence\n    ```\n\n",
            "Inline ```veritas not a fence``` text.\n\n",
            "```veritas extra-info\nwrong info string.\n```\n\n",
            "```Veritas\nwrong case.\n```\n\n",
            "```veritas\nreal(a).\n```\n",
        ),
    );
    site.seal();
    let blocks = site.load().unwrap().blocks().to_vec();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].source, "real(a).\n");
}

#[test]
fn a_big_constitution_loads_and_keeps_every_block_in_order() {
    let site = Site::new();
    for f in 0..40 {
        let mut text = String::new();
        for b in 0..25 {
            text.push_str(&format!(
                "## Part {b}\n\n```veritas\nfact(f{f}, b{b}).\n```\n\n"
            ));
        }
        site.write(&format!("dir{}/file{f:02}.md", f % 4), &text);
    }
    site.seal();
    let c = site.load().unwrap();
    assert_eq!(c.files().count(), 40);
    assert_eq!(c.blocks().len(), 1000);
    // Files come in manifest (sorted path) order, blocks in document order within each.
    let files: Vec<&str> = c.blocks().iter().map(|b| b.file.as_str()).collect();
    let mut sorted = files.clone();
    sorted.sort_unstable();
    assert_eq!(files, sorted);
    assert_eq!(c.blocks()[1].source, "fact(f0, b1).\n");
}

#[test]
fn unicode_headings_and_file_names_survive() {
    let site = Site::new();
    site.write("princípios.md", "# Ação Rápida\n\n```veritas\nx(a).\n```\n");
    site.seal();
    let c = site.load().unwrap();
    assert_eq!(c.blocks()[0].section, "princípios#ação-rápida");
}
