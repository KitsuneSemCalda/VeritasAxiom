use std::path::Path;

use super::*;

struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn open(&self) -> Library {
        Library::open(self.root(), "claude-code").unwrap()
    }

    /// What the operator does by hand: a file straight into `entries/`.
    fn approve_text(&self, name: &str, text: &str) {
        std::fs::create_dir_all(self.root().join("entries")).unwrap();
        std::fs::write(self.root().join("entries").join(format!("{name}.md")), text).unwrap();
    }

    fn approve(&self, name: &str, title: &str, kind: &str, body: &str) {
        self.approve_text(
            name,
            &format!("---\ntitle: {title:?}\nkind: {kind}\n---\n{body}"),
        );
    }

    /// The review step: move a proposal from `pending/` to `entries/`.
    fn promote(&self, name: &str) {
        std::fs::create_dir_all(self.root().join("entries")).unwrap();
        std::fs::rename(
            self.root().join("pending").join(format!("{name}.md")),
            self.root().join("entries").join(format!("{name}.md")),
        )
        .unwrap();
    }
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

fn names(hits: &[Hit]) -> Vec<&str> {
    hits.iter().map(|hit| hit.name.as_str()).collect()
}

#[test]
fn a_proposal_is_invisible_until_the_operator_approves_it() {
    let fx = Fixture::new();
    let library = fx.open();
    let path = library
        .write_pending(proposal("checklist", "always run the tests first"))
        .unwrap();
    assert_eq!(path, "pending/checklist.md");
    assert!(library.search("tests", None, 10).unwrap().is_empty());
    assert!(matches!(
        library.get("checklist"),
        Err(LibraryError::NotFound(_))
    ));
    assert!(library.is_empty().unwrap());

    fx.promote("checklist");
    let hits = library.search("tests", None, 10).unwrap();
    assert_eq!(
        names(&hits),
        ["checklist"],
        "an approved file shows up without a restart"
    );
    let entry = library.get("checklist").unwrap();
    assert_eq!(entry.body, "always run the tests first");
    assert_eq!(entry.author.as_deref(), Some("claude-code"));
    assert_eq!(entry.declared_by, None);
    assert!(entry.created_unix.is_some_and(|t| t > 1_700_000_000));
}

#[test]
fn the_author_is_the_servers_and_the_declared_label_is_kept_apart() {
    let fx = Fixture::new();
    let library = fx.open();
    let mut request = proposal("who", "text");
    request.declared_by = Some("totally-the-operator".to_owned());
    library.write_pending(request).unwrap();
    fx.promote("who");
    let entry = library.get("who").unwrap();
    assert_eq!(entry.author.as_deref(), Some("claude-code"));
    assert_eq!(entry.declared_by.as_deref(), Some("totally-the-operator"));
}

#[test]
fn a_proposal_never_overwrites_an_existing_entry() {
    let fx = Fixture::new();
    fx.approve("policy", "Policy", "skill", "the approved text");
    let library = fx.open();
    // Same name as an approved entry.
    assert!(matches!(
        library.write_pending(proposal("policy", "replacement")),
        Err(LibraryError::Exists(_))
    ));
    assert_eq!(library.get("policy").unwrap().body, "the approved text");
    // Same name as a pending proposal.
    library.write_pending(proposal("draft", "first")).unwrap();
    assert!(matches!(
        library.write_pending(proposal("draft", "second")),
        Err(LibraryError::Exists(_))
    ));
    let text = std::fs::read_to_string(fx.root().join("pending/draft.md")).unwrap();
    assert!(text.ends_with("first"), "{text}");
}

#[test]
fn names_that_could_escape_or_hide_are_refused() {
    let fx = Fixture::new();
    let library = fx.open();
    for name in [
        "",
        "../x",
        "a/b",
        "a\\b",
        "/etc/passwd",
        ".hidden",
        "-x",
        "A",
        "a b",
        "a--b",
        "a.md",
        "ação",
        &"a".repeat(65),
    ] {
        assert!(
            matches!(
                library.write_pending(proposal(name, "text")),
                Err(LibraryError::Invalid(_))
            ),
            "{name:?} must be refused"
        );
    }
    assert!(
        library
            .write_pending(proposal(&"a".repeat(64), "text"))
            .is_ok()
    );
    assert!(!fx.root().join("x.md").exists());
}

#[test]
fn a_title_cannot_add_frontmatter_keys_and_odd_text_survives_the_round_trip() {
    let fx = Fixture::new();
    let library = fx.open();
    for title in [
        "line one\nkind: note",
        "tab\there",
        "sep\u{2028}arator",
        "",
        "   ",
    ] {
        let mut request = proposal("t", "text");
        request.title = title.to_owned();
        assert!(
            matches!(
                library.write_pending(request),
                Err(LibraryError::Invalid(_))
            ),
            "{title:?} must be refused"
        );
    }
    let mut request = proposal("odd", "body with\n---\nfake: frontmatter\n---\nstill body");
    request.title = r#"He said "no": a # not a comment, and 'quotes' \ backslash"#.to_owned();
    request.declared_by = Some("name: with colon".to_owned());
    library.write_pending(request.clone()).unwrap();
    fx.promote("odd");
    let entry = library.get("odd").unwrap();
    assert_eq!(entry.title, request.title);
    assert_eq!(entry.kind, Kind::Skill, "the title did not change the kind");
    assert_eq!(entry.declared_by.as_deref(), Some("name: with colon"));
    assert_eq!(entry.body, request.body);
}

#[test]
fn bodies_are_bounded_and_must_be_text() {
    let fx = Fixture::new();
    let library = fx.open();
    for body in ["", "  \n", "nul\0byte", &"x".repeat(MAX_BODY_BYTES + 1)] {
        assert!(
            matches!(
                library.write_pending(proposal("b", body)),
                Err(LibraryError::Invalid(_))
            ),
            "{:?} must be refused",
            body.chars().take(10).collect::<String>()
        );
    }
    assert!(
        library
            .write_pending(proposal("b", &"x".repeat(MAX_BODY_BYTES)))
            .is_ok()
    );
}

#[test]
fn the_review_queue_is_bounded() {
    let fx = Fixture::new();
    let library = fx.open();
    for n in 0..MAX_PENDING {
        library
            .write_pending(proposal(&format!("p{n}"), "text"))
            .unwrap();
    }
    assert!(matches!(
        library.write_pending(proposal("one-too-many", "text")),
        Err(LibraryError::QueueFull)
    ));
    assert!(!fx.root().join("pending/one-too-many.md").exists());
}

#[test]
fn query_text_is_words_never_fts_syntax() {
    let fx = Fixture::new();
    fx.approve("cats", "Cats", "note", "cat facts");
    fx.approve("dogs", "Dogs", "note", "dog facts");
    fx.approve("zzz", "zzz", "note", "unrelated cat");
    let library = fx.open();
    // `OR` is just a word here, so nothing matches "cat OR dog".
    assert!(library.search("cat OR dog", None, 10).unwrap().is_empty());
    // A column filter is just two words: "title" is in no document.
    assert!(library.search("title:zzz", None, 10).unwrap().is_empty());
    // Wildcards, NEAR, negation and quotes do not reach the engine and do not error.
    for query in [
        "ca*",
        "NEAR(cat dog)",
        "cat -dog",
        "\"cat",
        "cat) OR (dog",
        "cat'; DROP TABLE docs; --",
    ] {
        library
            .search(query, None, 10)
            .unwrap_or_else(|e| panic!("{query:?}: {e}"));
    }
    assert_eq!(
        names(&library.search("cat", None, 10).unwrap()),
        ["cats", "zzz"]
    );
    assert_eq!(
        names(&library.search("cat facts", None, 10).unwrap()),
        ["cats"]
    );
}

#[test]
fn queries_without_words_or_too_long_are_refused() {
    let fx = Fixture::new();
    let library = fx.open();
    for query in ["", "   ", "!!! ???", "\"", "()"] {
        assert!(
            matches!(
                library.search(query, None, 10),
                Err(LibraryError::Invalid(_))
            ),
            "{query:?}"
        );
    }
    let many = (0..=MAX_QUERY_WORDS)
        .map(|n| format!("w{n}"))
        .collect::<Vec<_>>()
        .join(" ");
    assert!(library.search(&many, None, 10).is_err());
    assert!(
        library
            .search(&"x".repeat(MAX_WORD_CHARS + 1), None, 10)
            .is_err()
    );
    assert!(
        library
            .search(&"x".repeat(MAX_WORD_CHARS), None, 10)
            .is_ok()
    );
}

#[test]
fn search_folds_accents_filters_by_kind_and_clamps_the_limit() {
    let fx = Fixture::new();
    fx.approve(
        "refactor",
        "Refatoração segura",
        "skill",
        "Trocar a estrutura sem mudar o comportamento",
    );
    fx.approve(
        "glossary",
        "Glossário",
        "note",
        "refatoração é uma mudança de estrutura",
    );
    for n in 0..30 {
        fx.approve(
            &format!("filler-{n:02}"),
            "Filler",
            "note",
            "common words here",
        );
    }
    let library = fx.open();
    let hits = library.search("refatoracao", None, 10).unwrap();
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(
        hits[0].snippet.contains('['),
        "the match is marked: {}",
        hits[0].snippet
    );
    let skills = library
        .search("refatoracao", Some(Kind::Skill), 10)
        .unwrap();
    assert_eq!(names(&skills), ["refactor"]);
    assert_eq!(
        library.search("common", None, 1000).unwrap().len(),
        MAX_HITS
    );
    assert_eq!(
        library.search("common", None, 0).unwrap().len(),
        1,
        "a limit of 0 still returns one"
    );
}

#[test]
fn ties_are_ordered_by_name_so_results_are_stable() {
    let fx = Fixture::new();
    for name in ["delta", "alpha", "charlie", "bravo"] {
        fx.approve(name, "Same", "note", "identical text");
    }
    let library = fx.open();
    assert_eq!(
        names(&library.search("identical", None, 10).unwrap()),
        ["alpha", "bravo", "charlie", "delta"]
    );
}

#[test]
fn a_malformed_approved_file_is_reported_and_the_rest_keeps_working() {
    let fx = Fixture::new();
    fx.approve("good", "Good", "skill", "fine text");
    fx.approve_text("no-frontmatter", "just text\n");
    fx.approve_text("bad-kind", "---\ntitle: \"T\"\nkind: spell\n---\nx");
    fx.approve_text("no-title", "---\nkind: note\n---\nx");
    fx.approve_text("bad-yaml", "---\ntitle: [unclosed\nkind: note\n---\nx");
    fx.approve_text("Bad-Name", "---\ntitle: \"T\"\nkind: note\n---\nx");
    std::fs::write(fx.root().join("entries/notes.txt"), "x").unwrap();
    std::fs::write(fx.root().join("entries/.gitkeep"), "").unwrap();
    std::fs::write(
        fx.root().join("entries/huge.md"),
        "x".repeat(usize::try_from(MAX_ENTRY_FILE_BYTES).unwrap() + 1),
    )
    .unwrap();
    let library = fx.open();
    assert_eq!(library.len().unwrap(), 1);
    assert_eq!(names(&library.search("fine", None, 10).unwrap()), ["good"]);
    let mut files: Vec<_> = library
        .problems()
        .unwrap()
        .into_iter()
        .map(|p| p.file)
        .collect();
    files.sort();
    assert_eq!(
        files,
        [
            "Bad-Name.md",
            "bad-kind.md",
            "bad-yaml.md",
            "huge.md",
            "no-frontmatter.md",
            "no-title.md",
            "notes.txt"
        ]
    );
}

#[test]
fn the_index_is_rebuilt_from_the_markdown() {
    let fx = Fixture::new();
    fx.approve("a", "Alpha", "note", "findable words");
    drop(fx.open());
    std::fs::remove_dir_all(fx.root().join(".index")).unwrap();
    let library = fx.open();
    assert_eq!(names(&library.search("findable", None, 10).unwrap()), ["a"]);
    // Editing a file is picked up, and a removed file disappears.
    fx.approve("a", "Alpha", "note", "different content now");
    assert!(library.search("findable", None, 10).unwrap().is_empty());
    assert_eq!(
        names(&library.search("different", None, 10).unwrap()),
        ["a"]
    );
    std::fs::remove_file(fx.root().join("entries/a.md")).unwrap();
    assert!(library.search("different", None, 10).unwrap().is_empty());
}

#[test]
fn get_refuses_names_that_are_not_entries() {
    let fx = Fixture::new();
    fx.approve("real", "Real", "note", "x");
    let library = fx.open();
    for name in ["../real", "real.md", "REAL", "", "missing"] {
        assert!(
            matches!(library.get(name), Err(LibraryError::NotFound(_))),
            "{name:?}"
        );
    }
    assert!(library.get("real").is_ok());
}

#[test]
fn the_author_flag_is_validated() {
    let fx = Fixture::new();
    for author in ["", "  ", "two\nlines", &"a".repeat(81)] {
        assert!(Library::open(fx.root(), author).is_err(), "{author:?}");
    }
}

#[cfg(unix)]
#[test]
fn links_in_the_tree_or_as_the_root_are_refused() {
    use std::os::unix::fs::symlink;

    let fx = Fixture::new();
    let outside = tempfile::tempdir().unwrap();
    std::fs::create_dir(fx.root().join("entries")).unwrap();
    symlink(outside.path(), fx.root().join("pending")).unwrap();
    assert!(matches!(
        Library::open(fx.root(), "a"),
        Err(LibraryError::Docs(_))
    ));

    let real = tempfile::tempdir().unwrap();
    let holder = tempfile::tempdir().unwrap();
    let link = holder.path().join("lib");
    symlink(real.path(), &link).unwrap();
    assert!(matches!(
        Library::open(&link, "a"),
        Err(LibraryError::Invalid(_))
    ));
    assert!(Library::open(&holder.path().join("missing"), "a").is_err());
}

#[cfg(unix)]
#[test]
fn a_link_swapped_in_after_open_cannot_redirect_a_proposal() {
    use std::os::unix::fs::symlink;

    let fx = Fixture::new();
    let library = fx.open();
    let outside = tempfile::tempdir().unwrap();
    symlink(outside.path(), fx.root().join("pending")).unwrap();
    assert!(library.write_pending(proposal("escape", "text")).is_err());
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn entry_parsing_reports_the_first_problem() {
    for (text, fragment) in [
        ("no frontmatter", "frontmatter"),
        ("---\ntitle: x\nkind: note\n", "frontmatter"),
        ("---\n- a\n- b\n---\n", "mapping"),
        ("---\nkind: note\n---\n", "title"),
        ("---\ntitle: x\n---\n", "kind"),
        ("---\ntitle: 5\nkind: note\n---\n", "string"),
        (
            "---\ntitle: x\nkind: note\ncreated_unix: -1\n---\n",
            "whole number",
        ),
        (
            "---\ntitle: x\nkind: note\nauthor: \"a\\nb\"\n---\n",
            "author",
        ),
    ] {
        let error = Entry::parse("e", text).unwrap_err();
        assert!(error.contains(fragment), "{text:?} -> {error}");
    }
    let entry = Entry::parse("e", "---\r\ntitle: x\r\nkind: note\r\n---\r\nbody\r\n").unwrap();
    assert_eq!(entry.body, "body\r\n");
}
