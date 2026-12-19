//! Unit tests: names, lines, kinds and the entry file format, one rule per test.

use veritas_library::{Entry, Kind, LibraryError, validate_line, validate_name};

#[test]
fn kinds_parse_and_print_their_lowercase_names() {
    assert_eq!(Kind::parse("skill").unwrap(), Kind::Skill);
    assert_eq!(Kind::parse("note").unwrap(), Kind::Note);
    assert_eq!(Kind::Skill.name(), "skill");
    assert_eq!(Kind::Note.name(), "note");
    for bad in ["Skill", "", "skills", " note"] {
        assert!(
            matches!(Kind::parse(bad), Err(LibraryError::Invalid(_))),
            "{bad:?}"
        );
    }
}

#[test]
fn names_become_safe_file_stems() {
    for good in ["a", "0", "refactor-checklist", "v2-notes", &"a".repeat(64)] {
        assert!(validate_name(good).is_ok(), "{good}");
    }
    for bad in [
        "",
        "-a",
        "A",
        "a b",
        "a_b",
        "a--b",
        "a/b",
        "../x",
        ".hidden",
        "a.md",
        "ação",
        "a\0b",
        &"a".repeat(65),
    ] {
        assert!(validate_name(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn a_line_field_is_one_visible_line_of_bounded_length() {
    assert!(validate_line("title", "A fine title", 20).is_ok());
    assert!(validate_line("title", "", 20).is_err());
    assert!(validate_line("title", "   ", 20).is_err());
    assert!(validate_line("title", "two\nlines", 20).is_err());
    assert!(validate_line("title", "tab\there", 20).is_err());
    assert!(validate_line("title", "sep\u{2028}arator", 20).is_err());
    assert!(validate_line("title", "sep\u{2029}arator", 20).is_err());
    assert!(validate_line("title", &"x".repeat(21), 20).is_err());
    assert!(
        validate_line("title", &"é".repeat(20), 20).is_ok(),
        "limits count characters"
    );
}

#[test]
fn the_error_names_the_field() {
    let message = validate_line("declared_by", "", 10)
        .unwrap_err()
        .to_string();
    assert!(message.contains("declared_by"), "{message}");
}

#[test]
fn an_entry_parses_its_frontmatter_and_keeps_the_body_verbatim() {
    let text = "---\ntitle: \"Checklist\"\nkind: skill\nauthor: \"bot\"\ndeclared_by: \"me\"\ncreated_unix: 1765000000\n---\n# Steps\n\n1. one\n";
    let entry = Entry::parse("checklist", text).unwrap();
    assert_eq!(entry.name, "checklist");
    assert_eq!(entry.title, "Checklist");
    assert_eq!(entry.kind, Kind::Skill);
    assert_eq!(entry.author.as_deref(), Some("bot"));
    assert_eq!(entry.declared_by.as_deref(), Some("me"));
    assert_eq!(entry.created_unix, Some(1_765_000_000));
    assert_eq!(entry.body, "# Steps\n\n1. one\n");
}

#[test]
fn optional_fields_may_be_absent() {
    let entry = Entry::parse("n", "---\ntitle: T\nkind: note\n---\nbody").unwrap();
    assert!(entry.author.is_none() && entry.declared_by.is_none() && entry.created_unix.is_none());
}

#[test]
fn an_entry_without_required_parts_is_refused_with_a_reason() {
    for (text, needle) in [
        ("no frontmatter", "frontmatter"),
        ("---\ntitle: T\n---\nbody", "kind"),
        ("---\nkind: note\n---\nbody", "title"),
        ("---\ntitle: T\nkind: poem\n---\nbody", "kind"),
        (
            "---\ntitle: T\nkind: note\ncreated_unix: soon\n---\nb",
            "created_unix",
        ),
        ("---\ntitle: 7\nkind: note\n---\nb", "title"),
        ("---\n- a\n- b\n---\nb", "mapping"),
        ("---\ntitle: T\nkind: note\n", "frontmatter"),
    ] {
        let reason = Entry::parse("n", text).unwrap_err();
        assert!(reason.contains(needle), "{text:?} -> {reason}");
    }
}

#[test]
fn rendering_then_parsing_gives_the_same_entry() {
    let entry = Entry {
        name: "round-trip".into(),
        title: "Quotes \" and: colons # hashes".into(),
        kind: Kind::Note,
        author: Some("claude-code".into()),
        declared_by: Some("a: b".into()),
        created_unix: Some(42),
        body: "line one\n---\nline three\n".into(),
    };
    let again = Entry::parse("round-trip", &entry.render()).unwrap();
    assert_eq!(again, entry);
}

#[test]
fn windows_line_endings_in_the_frontmatter_are_accepted() {
    let entry = Entry::parse("n", "---\r\ntitle: T\r\nkind: note\r\n---\r\nbody").unwrap();
    assert_eq!(entry.title, "T");
}
