//! Integration tests: `Library` over a real directory: entries, the index, proposals and the
//! rules that keep them apart.

use std::path::Path;

use tempfile::TempDir;
use veritas_library::{
    Kind, Library, LibraryError, MAX_HITS, MAX_PENDING, MAX_QUERY_WORDS, Proposal,
};

fn approve(root: &Path, name: &str, title: &str, kind: &str, body: &str) {
    std::fs::create_dir_all(root.join("entries")).unwrap();
    std::fs::write(
        root.join("entries").join(format!("{name}.md")),
        format!("---\ntitle: {title:?}\nkind: {kind}\n---\n{body}"),
    )
    .unwrap();
}

fn proposal(name: &str, body: &str) -> Proposal {
    Proposal {
        name: name.to_owned(),
        title: format!("Title of {name}"),
        kind: Kind::Skill,
        body: body.to_owned(),
        declared_by: None,
    }
}

fn open(dir: &TempDir) -> Library {
    Library::open(dir.path(), "claude-code").unwrap()
}

#[test]
fn an_empty_directory_is_an_empty_library() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(&dir);
    assert!(lib.is_empty().unwrap());
    assert_eq!(lib.len().unwrap(), 0);
    assert!(lib.search("anything", None, 5).unwrap().is_empty());
    assert!(matches!(lib.get("x"), Err(LibraryError::NotFound(_))));
}

#[test]
fn opening_creates_only_the_index_directory() {
    let dir = tempfile::tempdir().unwrap();
    let _lib = open(&dir);
    assert!(dir.path().join(".index").is_dir());
    assert!(!dir.path().join("entries").exists());
    assert!(!dir.path().join("pending").exists());
}

#[test]
fn a_bad_root_or_author_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    assert!(Library::open(dir.path(), "").is_err());
    assert!(Library::open(dir.path(), "two\nlines").is_err());
    assert!(Library::open(&dir.path().join("missing"), "a").is_err());
    let file = dir.path().join("file");
    std::fs::write(&file, "x").unwrap();
    assert!(Library::open(&file, "a").is_err());
}

#[test]
fn search_finds_by_word_and_filters_by_kind() {
    let dir = tempfile::tempdir().unwrap();
    approve(
        dir.path(),
        "refactor",
        "Refactoring",
        "skill",
        "Extract the function carefully.",
    );
    approve(
        dir.path(),
        "history",
        "History of refactoring",
        "note",
        "Fowler wrote a book.",
    );
    let lib = open(&dir);
    let all = lib.search("refactoring", None, 10).unwrap();
    assert_eq!(all.len(), 2);
    let skills = lib.search("refactoring", Some(Kind::Skill), 10).unwrap();
    assert_eq!(skills.len(), 1);
    assert_eq!(skills[0].name, "refactor");
    assert_eq!(skills[0].kind, "skill");
    let body_hit = lib.search("function", None, 10).unwrap();
    assert!(
        body_hit[0].snippet.contains("[function]"),
        "{}",
        body_hit[0].snippet
    );
}

#[test]
fn every_query_word_must_match() {
    let dir = tempfile::tempdir().unwrap();
    approve(dir.path(), "a", "A", "note", "alpha beta");
    approve(dir.path(), "b", "B", "note", "alpha gamma");
    let lib = open(&dir);
    assert_eq!(lib.search("alpha", None, 10).unwrap().len(), 2);
    assert_eq!(lib.search("alpha beta", None, 10).unwrap().len(), 1);
    assert!(lib.search("beta gamma", None, 10).unwrap().is_empty());
}

#[test]
fn hostile_queries_are_refused_or_harmless() {
    let dir = tempfile::tempdir().unwrap();
    approve(dir.path(), "a", "A", "note", "alpha");
    let lib = open(&dir);
    for q in [
        "",
        "   ",
        "!!!",
        "\"\"\"",
        &"w ".repeat(MAX_QUERY_WORDS + 1),
    ] {
        assert!(
            matches!(lib.search(q, None, 5), Err(LibraryError::Invalid(_))),
            "{q:?}"
        );
    }
    // FTS operators are words, not syntax.
    for q in [
        "alpha OR beta",
        "alpha*",
        "NEAR(alpha beta)",
        "title:alpha",
        "alpha\" OR \"x",
    ] {
        let _ = lib.search(q, None, 5);
    }
}

#[test]
fn the_limit_is_clamped_to_the_range_one_to_max_hits() {
    let dir = tempfile::tempdir().unwrap();
    for n in 0..(MAX_HITS + 5) {
        approve(dir.path(), &format!("e{n}"), "T", "note", "common word");
    }
    let lib = open(&dir);
    assert_eq!(lib.search("common", None, 0).unwrap().len(), 1);
    assert_eq!(lib.search("common", None, 3).unwrap().len(), 3);
    assert_eq!(lib.search("common", None, 10_000).unwrap().len(), MAX_HITS);
}

#[test]
fn a_file_approved_while_the_library_is_open_appears_on_the_next_call() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(&dir);
    assert!(lib.is_empty().unwrap());
    approve(dir.path(), "late", "Late", "note", "arrived afterwards");
    assert_eq!(lib.len().unwrap(), 1);
    assert_eq!(lib.search("afterwards", None, 5).unwrap().len(), 1);
    std::fs::remove_file(dir.path().join("entries/late.md")).unwrap();
    assert!(lib.search("afterwards", None, 5).unwrap().is_empty());
}

#[test]
fn broken_files_are_reported_and_do_not_hide_good_ones() {
    let dir = tempfile::tempdir().unwrap();
    approve(dir.path(), "good", "Good", "note", "fine");
    let entries = dir.path().join("entries");
    std::fs::write(entries.join("no-frontmatter.md"), "plain").unwrap();
    std::fs::write(entries.join("notes.txt"), "x").unwrap();
    std::fs::write(
        entries.join("Bad_Name.md"),
        "---\ntitle: T\nkind: note\n---\nb",
    )
    .unwrap();
    std::fs::write(entries.join(".hidden.md"), "ignored").unwrap();
    std::fs::create_dir(entries.join("folder")).unwrap();
    let lib = open(&dir);
    assert_eq!(lib.len().unwrap(), 1);
    let mut files: Vec<String> = lib
        .problems()
        .unwrap()
        .into_iter()
        .map(|p| p.file)
        .collect();
    files.sort();
    assert_eq!(
        files,
        ["Bad_Name.md", "folder", "no-frontmatter.md", "notes.txt"]
    );
}

#[test]
fn a_proposal_goes_to_pending_stamped_and_stays_invisible() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(&dir);
    let mut p = proposal("idea", "A brand new procedure.");
    p.declared_by = Some("reviewer-bot".into());
    let path = lib.write_pending(p).unwrap();
    assert_eq!(path, "pending/idea.md");
    let text = std::fs::read_to_string(dir.path().join(&path)).unwrap();
    assert!(text.contains("author: \"claude-code\""), "{text}");
    assert!(text.contains("declared_by: \"reviewer-bot\""), "{text}");
    assert!(text.contains("created_unix:"), "{text}");
    assert!(lib.search("procedure", None, 5).unwrap().is_empty());
    assert!(matches!(lib.get("idea"), Err(LibraryError::NotFound(_))));
    assert_eq!(lib.len().unwrap(), 0);
}

#[test]
fn a_proposal_never_overwrites_anything() {
    let dir = tempfile::tempdir().unwrap();
    approve(dir.path(), "taken", "Taken", "note", "approved");
    let lib = open(&dir);
    assert!(matches!(
        lib.write_pending(proposal("taken", "replacement")),
        Err(LibraryError::Exists(_))
    ));
    lib.write_pending(proposal("fresh", "one")).unwrap();
    assert!(matches!(
        lib.write_pending(proposal("fresh", "two")),
        Err(LibraryError::Exists(_))
    ));
    let text = std::fs::read_to_string(dir.path().join("pending/fresh.md")).unwrap();
    assert!(text.ends_with("one"), "{text}");
    let kept = std::fs::read_to_string(dir.path().join("entries/taken.md")).unwrap();
    assert!(kept.ends_with("approved"));
}

#[test]
fn a_proposal_with_a_bad_field_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(&dir);
    let mut bad = vec![
        proposal("../escape", "x"),
        proposal("ok", ""),
        proposal("ok", "   \n"),
        proposal("ok", "nul\0inside"),
        proposal("ok", &"x".repeat(64 * 1024 + 1)),
    ];
    let mut p = proposal("ok", "body");
    p.title = "two\nlines".into();
    bad.push(p);
    let mut p = proposal("ok", "body");
    p.declared_by = Some(String::new());
    bad.push(p);
    for p in bad {
        assert!(matches!(
            lib.write_pending(p),
            Err(LibraryError::Invalid(_))
        ));
    }
    assert!(
        !dir.path().join("pending").exists()
            || std::fs::read_dir(dir.path().join("pending"))
                .unwrap()
                .count()
                == 0
    );
}

#[test]
fn a_full_review_queue_refuses_new_proposals() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(&dir);
    for n in 0..MAX_PENDING {
        lib.write_pending(proposal(&format!("p{n}"), "body"))
            .unwrap();
    }
    assert!(matches!(
        lib.write_pending(proposal("one-too-many", "body")),
        Err(LibraryError::QueueFull)
    ));
}

#[test]
fn promoting_a_proposal_makes_it_searchable() {
    let dir = tempfile::tempdir().unwrap();
    let lib = open(&dir);
    lib.write_pending(proposal("idea", "unique-token inside"))
        .unwrap();
    std::fs::create_dir_all(dir.path().join("entries")).unwrap();
    std::fs::rename(
        dir.path().join("pending/idea.md"),
        dir.path().join("entries/idea.md"),
    )
    .unwrap();
    let hits = lib.search("unique-token", None, 5).unwrap();
    assert_eq!(hits.len(), 1);
    let entry = lib.get("idea").unwrap();
    assert_eq!(entry.author.as_deref(), Some("claude-code"));
    assert_eq!(entry.body.trim(), "unique-token inside");
}
