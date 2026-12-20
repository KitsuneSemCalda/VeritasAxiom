//! Unit tests: manifest generation and parsing, block extraction and section ids, one rule each.

use std::path::Path;

use tempfile::TempDir;
use veritas_constitution::{Constitution, ConstitutionError, generate_manifest};

/// A tree of files plus a manifest kept in a separate directory.
struct Tree {
    root: TempDir,
    outside: TempDir,
}

impl Tree {
    fn new(files: &[(&str, &str)]) -> Self {
        let tree = Self {
            root: tempfile::tempdir().unwrap(),
            outside: tempfile::tempdir().unwrap(),
        };
        for (path, text) in files {
            let full = tree.root.path().join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, text).unwrap();
        }
        tree.seal();
        tree
    }

    fn manifest(&self) -> std::path::PathBuf {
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

    fn blocks(&self) -> Vec<(String, String)> {
        self.load()
            .unwrap()
            .blocks()
            .iter()
            .map(|b| (b.section.clone(), b.source.clone()))
            .collect()
    }
}

fn with_manifest_text(text: &str) -> Result<Constitution, ConstitutionError> {
    let tree = Tree::new(&[("a.md", "x")]);
    std::fs::write(tree.manifest(), text).unwrap();
    tree.load()
}

const ZERO: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[test]
fn generate_manifest_lists_markdown_files_sorted_in_sha256sum_format() {
    let tree = Tree::new(&[
        ("b.md", "bee"),
        ("a.md", "ay"),
        ("sub/c.md", "sea"),
        ("ignored.txt", "no"),
    ]);
    let manifest = generate_manifest(tree.root.path()).unwrap();
    let lines: Vec<&str> = manifest.lines().collect();
    assert_eq!(lines.len(), 3);
    assert!(
        lines[0].ends_with("  a.md")
            && lines[1].ends_with("  b.md")
            && lines[2].ends_with("  sub/c.md")
    );
    for line in lines {
        let (hash, _) = line.split_once("  ").unwrap();
        assert_eq!(hash.len(), 64);
        assert!(
            hash.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
    }
}

#[test]
fn the_manifest_hash_is_the_real_sha256() {
    // sha256("abc")
    let tree = Tree::new(&[("a.md", "abc")]);
    assert_eq!(
        generate_manifest(tree.root.path()).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  a.md\n"
    );
}

#[test]
fn an_empty_tree_has_an_empty_manifest_and_loads_empty() {
    let tree = Tree::new(&[]);
    assert_eq!(generate_manifest(tree.root.path()).unwrap(), "");
    let c = tree.load().unwrap();
    assert_eq!(c.files().count(), 0);
    assert!(c.blocks().is_empty());
}

#[test]
fn file_and_files_expose_only_verified_text() {
    let tree = Tree::new(&[("a.md", "alpha"), ("d/b.md", "beta")]);
    let c = tree.load().unwrap();
    assert_eq!(c.files().collect::<Vec<_>>(), ["a.md", "d/b.md"]);
    assert_eq!(c.file("d/b.md"), Some("beta"));
    assert_eq!(c.file("missing.md"), None);
    assert_eq!(c.file("../a.md"), None);
}

#[test]
fn a_missing_manifest_is_its_own_error() {
    let tree = Tree::new(&[("a.md", "x")]);
    std::fs::remove_file(tree.manifest()).unwrap();
    assert!(matches!(
        tree.load(),
        Err(ConstitutionError::ManifestMissing(_))
    ));
}

#[test]
fn malformed_manifest_lines_are_refused_with_their_line_number() {
    let good = format!("{ZERO}  a.md");
    for (text, line) in [
        ("garbage".to_owned(), 1),
        (format!("{good}\nnot-a-hash  b.md"), 2),
        (format!("{good}\n{}  b.md", "A".repeat(64)), 2),
        (format!("{good}\n{ZERO} b.md"), 2),
        (format!("{good}\n{}  b.md", &ZERO[..63]), 2),
        (format!("{ZERO}  ../a.md"), 1),
        (format!("{ZERO}  /etc/passwd"), 1),
        (format!("{ZERO}  ./a.md"), 1),
        (format!("{ZERO}  a//b.md"), 1),
        (format!("{ZERO}  a\\b.md"), 1),
        (format!("{good}\n{good}"), 2),
    ] {
        match with_manifest_text(&text) {
            Err(ConstitutionError::ManifestMalformed { line: got, .. }) => {
                assert_eq!(got, line, "{text:?}");
            }
            other => panic!("{text:?}: {other:?}"),
        }
    }
}

#[test]
fn blank_manifest_lines_are_ignored() {
    let tree = Tree::new(&[("a.md", "x")]);
    let manifest = std::fs::read_to_string(tree.manifest()).unwrap();
    std::fs::write(tree.manifest(), format!("\n\n{manifest}\n   \n")).unwrap();
    assert!(tree.load().is_ok());
}

#[test]
fn a_changed_file_is_a_hash_mismatch() {
    let tree = Tree::new(&[("a.md", "x")]);
    std::fs::write(tree.root.path().join("a.md"), "y").unwrap();
    assert!(matches!(tree.load(), Err(ConstitutionError::HashMismatch(f)) if f == "a.md"));
}

#[test]
fn a_listed_file_that_is_gone_and_a_markdown_file_nobody_listed_are_both_refused() {
    let tree = Tree::new(&[("a.md", "x"), ("b.md", "y")]);
    std::fs::remove_file(tree.root.path().join("b.md")).unwrap();
    assert!(matches!(tree.load(), Err(ConstitutionError::ListedFileMissing(f)) if f == "b.md"));
    std::fs::write(tree.root.path().join("b.md"), "y").unwrap();
    std::fs::write(tree.root.path().join("sneaky.md"), "z").unwrap();
    assert!(matches!(tree.load(), Err(ConstitutionError::UnlistedFile(f)) if f == "sneaky.md"));
}

#[test]
fn non_markdown_files_are_neither_listed_nor_required() {
    let tree = Tree::new(&[("a.md", "x"), ("notes.txt", "t")]);
    std::fs::write(tree.root.path().join("later.txt"), "more").unwrap();
    assert!(tree.load().is_ok());
}

#[test]
fn a_file_that_is_not_utf8_is_refused_even_when_its_hash_matches() {
    let tree = Tree::new(&[("a.md", "x")]);
    std::fs::write(tree.root.path().join("a.md"), [0xff, 0xfe, 0x41]).unwrap();
    tree.seal();
    assert!(matches!(tree.load(), Err(ConstitutionError::NotUtf8(f)) if f == "a.md"));
}

#[test]
fn only_veritas_blocks_are_extracted_and_their_text_is_verbatim() {
    let tree = Tree::new(&[(
        "p.md",
        "```rust\nfn ignored() {}\n```\n\n```veritas\nfact(a).\n  indented(b).\n```\n\n```text\nignored\n```\n",
    )]);
    assert_eq!(
        tree.blocks(),
        [("p".to_owned(), "fact(a).\n  indented(b).\n".to_owned())]
    );
}

#[test]
fn a_block_belongs_to_the_nearest_preceding_heading() {
    let tree = Tree::new(&[(
        "rules.md",
        "```veritas\nbefore(a).\n```\n# Top Level\n```veritas\none(a).\n```\n## Second: Part (2)\n```veritas\ntwo(a).\n```\n# Top Level\n```veritas\nthree(a).\n```\n",
    )]);
    let sections: Vec<String> = tree.blocks().into_iter().map(|(s, _)| s).collect();
    assert_eq!(
        sections,
        [
            "rules",
            "rules#top-level",
            "rules#second-part-2",
            "rules#top-level"
        ]
    );
}

#[test]
fn the_section_uses_the_file_stem_even_in_a_subdirectory() {
    let tree = Tree::new(&[("deep/er/policy.md", "# Gate\n```veritas\nx(a).\n```\n")]);
    let c = tree.load().unwrap();
    assert_eq!(c.blocks()[0].section, "policy#gate");
    assert_eq!(c.blocks()[0].file, "deep/er/policy.md");
}

#[test]
fn a_heading_inside_a_code_fence_does_not_start_a_section() {
    let tree = Tree::new(&[(
        "a.md",
        "# Real\n```text\n# Fake\n```\n```veritas\nx(a).\n```\n",
    )]);
    assert_eq!(tree.blocks()[0].0, "a#real");
}

#[test]
fn tilde_fences_and_longer_fences_follow_commonmark() {
    let tree = Tree::new(&[(
        "a.md",
        "~~~veritas\ntilde(a).\n~~~\n\n````veritas\ninner ``` stays text\n````\n",
    )]);
    assert_eq!(
        tree.blocks(),
        [
            ("a".to_owned(), "tilde(a).\n".to_owned()),
            ("a".to_owned(), "inner ``` stays text\n".to_owned())
        ]
    );
}

#[test]
fn a_veritas_fence_inside_another_fence_is_not_a_block() {
    let tree = Tree::new(&[("a.md", "````markdown\n```veritas\nquoted(a).\n```\n````\n")]);
    assert!(tree.blocks().is_empty());
}

#[test]
fn an_unterminated_block_names_its_opening_line() {
    let tree = Tree::new(&[("a.md", "text\n\n```veritas\nnever closed(a).\n")]);
    assert!(matches!(
        tree.load(),
        Err(ConstitutionError::UnterminatedBlock { line: 3, .. })
    ));
}

#[test]
fn a_missing_root_is_an_error() {
    let tree = Tree::new(&[]);
    assert!(Constitution::load(Path::new("/definitely/not/here"), &tree.manifest()).is_err());
}
