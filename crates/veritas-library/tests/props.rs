//! Property tests for the library: random operation sequences against a simple model, and exact
//! round trips of awkward text through the file format and the index.

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use veritas_library::{Entry, Kind, Library, LibraryError, Proposal};

const NAMES: usize = 6;
const WORDS: usize = 5;

#[derive(Clone, Debug)]
enum Op {
    Write { name: usize, words: Vec<usize> },
    Promote(usize),
    Search(Vec<usize>),
    Get(usize),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => (0..NAMES, proptest::collection::vec(0..WORDS, 1..4))
            .prop_map(|(name, words)| Op::Write { name, words }),
        2 => (0..NAMES).prop_map(Op::Promote),
        3 => proptest::collection::vec(0..WORDS, 1..3).prop_map(Op::Search),
        2 => (0..NAMES).prop_map(Op::Get),
    ]
}

fn name(n: usize) -> String {
    format!("entry-{n}")
}

fn text(words: &[usize]) -> String {
    words
        .iter()
        .map(|w| format!("w{w}"))
        .collect::<Vec<_>>()
        .join(" ")
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 120, failure_persistence: None, ..ProptestConfig::default() })]

    /// Whatever the order of writes, approvals, searches and reads: a proposal is invisible until
    /// promoted, a name is never reused, and search finds exactly the approved entries that
    /// contain every query word.
    #[test]
    fn the_library_behaves_like_its_model(ops in proptest::collection::vec(op(), 1..40)) {
        let temp = tempfile::tempdir().unwrap();
        let library = Library::open(temp.path(), "model").unwrap();
        let mut pending: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut approved: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for op in ops {
            match op {
                Op::Write { name: n, words } => {
                    let result = library.write_pending(Proposal {
                        name: name(n),
                        title: format!("Title {n}"),
                        kind: Kind::Note,
                        body: text(&words),
                        declared_by: None,
                    });
                    if pending.contains_key(&n) || approved.contains_key(&n) {
                        prop_assert!(matches!(result, Err(LibraryError::Exists(_))), "{result:?}");
                    } else {
                        prop_assert!(result.is_ok(), "{result:?}");
                        pending.insert(n, words);
                    }
                }
                Op::Promote(n) => {
                    if let Some(words) = pending.remove(&n) {
                        std::fs::create_dir_all(temp.path().join("entries")).unwrap();
                        std::fs::rename(
                            temp.path().join(format!("pending/{}.md", name(n))),
                            temp.path().join(format!("entries/{}.md", name(n))),
                        ).unwrap();
                        approved.insert(n, words);
                    }
                }
                Op::Search(words) => {
                    let query = text(&words);
                    let got: BTreeSet<String> = library.search(&query, None, 20).unwrap()
                        .into_iter().map(|h| h.name).collect();
                    let want: BTreeSet<String> = approved.iter()
                        .filter(|(_, body)| words.iter().all(|w| body.contains(w)))
                        .map(|(n, _)| name(*n)).collect();
                    prop_assert_eq!(got, want, "query {:?}", query);
                }
                Op::Get(n) => {
                    let got = library.get(&name(n));
                    match approved.get(&n) {
                        Some(words) => prop_assert_eq!(got.unwrap().body, text(words)),
                        None => prop_assert!(matches!(got, Err(LibraryError::NotFound(_))), "{got:?}"),
                    }
                }
            }
        }
        prop_assert_eq!(library.len().unwrap(), approved.len());
        prop_assert!(library.problems().unwrap().is_empty());
    }

    /// A pending proposal never shows up in any search, whatever it contains.
    #[test]
    fn pending_text_is_never_searchable(body in "[a-z ]{1,60}", query in "[a-z]{1,8}") {
        let temp = tempfile::tempdir().unwrap();
        let library = Library::open(temp.path(), "model").unwrap();
        prop_assume!(!body.trim().is_empty());
        library.write_pending(Proposal {
            name: "draft".into(), title: "Draft".into(), kind: Kind::Skill, body: body.clone(), declared_by: None,
        }).unwrap();
        prop_assert!(library.search(&query, None, 20).unwrap().is_empty());
        prop_assert!(library.search(&body, None, 20).map_or(true, |hits| hits.is_empty()));
        prop_assert!(library.get("draft").is_err());
    }

    /// Titles, labels and bodies survive the file format and the index unchanged.
    #[test]
    fn awkward_text_round_trips(
        title in "\\PC{1,60}".prop_filter("one line", |t| !t.trim().is_empty() && !t.contains(['\u{2028}', '\u{2029}'])),
        label in proptest::option::of("\\PC{1,30}".prop_filter("one line", |t| !t.trim().is_empty() && !t.contains(['\u{2028}', '\u{2029}']))),
        body in "(\\PC|\\n|\\r\\n){1,120}".prop_filter("not blank", |b| !b.trim().is_empty()),
        kind in prop_oneof![Just(Kind::Skill), Just(Kind::Note)],
    ) {
        let temp = tempfile::tempdir().unwrap();
        let library = Library::open(temp.path(), "claude-code").unwrap();
        library.write_pending(Proposal {
            name: "odd".into(), title: title.clone(), kind, body: body.clone(), declared_by: label.clone(),
        }).unwrap();
        std::fs::create_dir_all(temp.path().join("entries")).unwrap();
        std::fs::rename(temp.path().join("pending/odd.md"), temp.path().join("entries/odd.md")).unwrap();
        let entry = library.get("odd").unwrap();
        prop_assert_eq!(entry.title, title);
        prop_assert_eq!(entry.kind, kind);
        prop_assert_eq!(entry.declared_by, label);
        prop_assert_eq!(entry.body, body);
        prop_assert_eq!(entry.author.as_deref(), Some("claude-code"));
    }

    #[test]
    fn arbitrary_queries_never_panic_and_only_fail_as_invalid(query in "\\PC{0,120}") {
        let temp = tempfile::tempdir().unwrap();
        let library = Library::open(temp.path(), "model").unwrap();
        match library.search(&query, None, 5) {
            Ok(_) | Err(LibraryError::Invalid(_)) => {}
            Err(other) => prop_assert!(false, "unexpected failure {other}"),
        }
    }

    /// Anything the parser accepts survives rendering and parsing again unchanged.
    #[test]
    fn accepted_entries_round_trip_through_render(
        title in "[a-zA-Z0-9 :#'\\\\\"\\-]{1,30}", body in "(\\PC|\\n){0,80}",
        author in proptest::option::of("[a-z]{1,10}"),
        created in proptest::option::of(any::<u64>()),
        kind in prop_oneof![Just("skill"), Just("note")],
    ) {
        prop_assume!(!title.trim().is_empty());
        let header = format!(
            "---\ntitle: {}\nkind: {kind}\n{}{}---\n",
            serde_json::Value::String(title),
            author.map(|a| format!("author: {a}\n")).unwrap_or_default(),
            created.map(|c| format!("created_unix: {c}\n")).unwrap_or_default(),
        );
        let entry = Entry::parse("round-trip", &format!("{header}{body}")).unwrap();
        let again = Entry::parse("round-trip", &entry.render()).unwrap();
        prop_assert_eq!(entry, again);
    }

    #[test]
    fn arbitrary_entry_files_never_panic(text in "(---\\n)?\\PC{0,200}") {
        let _ = Entry::parse("x", &text);
        let _ = Entry::parse("x", &format!("---\n{text}\n---\nbody"));
    }

    #[test]
    fn arbitrary_proposals_are_accepted_or_refused_cleanly(
        name in "\\PC{0,70}", title in "\\PC{0,250}", body in "\\PC{0,200}",
    ) {
        let temp = tempfile::tempdir().unwrap();
        let library = Library::open(temp.path(), "model").unwrap();
        let result = library.write_pending(Proposal {
            name, title, kind: Kind::Note, body, declared_by: None,
        });
        if let Err(error) = result {
            prop_assert!(matches!(error, LibraryError::Invalid(_)), "{error}");
        }
        // Whatever happened, nothing exists outside pending/ and the index folder.
        let top: BTreeSet<String> = std::fs::read_dir(temp.path()).unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        prop_assert!(top.is_subset(&BTreeSet::from([".index".to_owned(), "pending".to_owned(), "entries".to_owned()])), "{top:?}");
    }
}

/// A blank title is refused when reading a file, as it is when writing one.
#[test]
fn a_blank_title_is_not_an_entry() {
    for title in ["\"\"", "\"   \""] {
        let text = format!("---\ntitle: {title}\nkind: note\n---\nbody");
        assert!(Entry::parse("blank", &text).is_err(), "{title}");
    }
}
