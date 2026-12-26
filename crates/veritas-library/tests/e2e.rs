//! End-to-end scenarios: the life of a skill from an agent's proposal to another agent's search,
//! across library restarts, a lost index and concurrent callers.

use std::sync::Arc;

use veritas_library::{Kind, Library, LibraryError, Proposal};

fn proposal(name: &str, title: &str, body: &str) -> Proposal {
    Proposal {
        name: name.to_owned(),
        title: title.to_owned(),
        kind: Kind::Skill,
        body: body.to_owned(),
        declared_by: Some("planner".to_owned()),
    }
}

/// What the operator does: read the proposal, then move it into `entries/`.
fn operator_approves(root: &std::path::Path, name: &str) -> String {
    let from = root.join("pending").join(format!("{name}.md"));
    let reviewed = std::fs::read_to_string(&from).unwrap();
    std::fs::create_dir_all(root.join("entries")).unwrap();
    std::fs::rename(&from, root.join("entries").join(format!("{name}.md"))).unwrap();
    reviewed
}

#[test]
fn propose_review_approve_search_get_across_restarts() {
    let dir = tempfile::tempdir().unwrap();

    // Agent A proposes a skill. Agent B, searching at the same moment, sees nothing.
    let agent_a = Library::open(dir.path(), "agent-a").unwrap();
    let agent_b = Library::open(dir.path(), "agent-b").unwrap();
    agent_a
        .write_pending(proposal(
            "safe-migration",
            "Safe database migration",
            "1. Back up.\n2. Run the migration in a transaction.\n3. Verify counts.\n",
        ))
        .unwrap();
    assert!(agent_b.search("migration", None, 5).unwrap().is_empty());
    assert!(agent_b.get("safe-migration").is_err());

    // The operator reviews the file as written, then approves it.
    let reviewed = operator_approves(dir.path(), "safe-migration");
    assert!(reviewed.contains("author: \"agent-a\""));
    assert!(reviewed.contains("Run the migration in a transaction"));

    // Both live instances see it without a restart.
    for lib in [&agent_a, &agent_b] {
        let hits = lib
            .search("transaction migration", Some(Kind::Skill), 5)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "safe-migration");
        assert_eq!(hits[0].title, "Safe database migration");
    }

    // A fresh process sees the same thing and the stamp survived.
    drop(agent_a);
    drop(agent_b);
    let restarted = Library::open(dir.path(), "agent-c").unwrap();
    let entry = restarted.get("safe-migration").unwrap();
    assert_eq!(
        entry.author.as_deref(),
        Some("agent-a"),
        "the stamp is the proposer's, not the reader's"
    );
    assert_eq!(entry.declared_by.as_deref(), Some("planner"));
    assert!(entry.body.contains("Verify counts"));

    // The name is now taken in `entries/`, so it cannot be proposed again.
    assert!(matches!(
        restarted.write_pending(proposal("safe-migration", "Again", "again")),
        Err(LibraryError::Exists(_))
    ));
}

#[test]
fn losing_the_index_loses_nothing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("entries")).unwrap();
    for (name, body) in [("one", "first body"), ("two", "second body")] {
        std::fs::write(
            dir.path().join("entries").join(format!("{name}.md")),
            format!("---\ntitle: {name}\nkind: note\n---\n{body}"),
        )
        .unwrap();
    }
    drop(Library::open(dir.path(), "a").unwrap());
    std::fs::remove_dir_all(dir.path().join(".index")).unwrap();

    let lib = Library::open(dir.path(), "a").unwrap();
    assert_eq!(lib.len().unwrap(), 2);
    assert_eq!(lib.search("second", None, 5).unwrap()[0].name, "two");
}

#[test]
fn a_corrupt_index_file_stops_the_library_until_the_cache_is_deleted() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("entries")).unwrap();
    std::fs::write(
        dir.path().join("entries/real.md"),
        "---\ntitle: Real\nkind: note\n---\ngenuine content",
    )
    .unwrap();
    drop(Library::open(dir.path(), "a").unwrap());
    std::fs::write(
        dir.path().join(".index/index.sqlite"),
        b"this is not sqlite",
    )
    .unwrap();
    // It refuses to open rather than serve from a file it cannot read...
    assert!(matches!(
        Library::open(dir.path(), "a"),
        Err(LibraryError::Index(_))
    ));
    // ...and deleting the cache, which is only a cache, brings everything back.
    std::fs::remove_dir_all(dir.path().join(".index")).unwrap();
    let lib = Library::open(dir.path(), "a").unwrap();
    assert_eq!(lib.search("genuine", None, 5).unwrap()[0].name, "real");
}
#[cfg(unix)]
#[test]
fn a_symbolic_link_in_the_tree_makes_the_library_refuse_to_open() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(
        outside.path().join("secret.md"),
        "---\ntitle: S\nkind: note\n---\nsecret",
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("entries")).unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("secret.md"),
        dir.path().join("entries/secret.md"),
    )
    .unwrap();
    assert!(matches!(
        Library::open(dir.path(), "a"),
        Err(LibraryError::Docs(_))
    ));
}

#[cfg(unix)]
#[test]
fn the_root_itself_may_not_be_a_link() {
    let real = tempfile::tempdir().unwrap();
    let holder = tempfile::tempdir().unwrap();
    let link = holder.path().join("lib");
    std::os::unix::fs::symlink(real.path(), &link).unwrap();
    assert!(Library::open(&link, "a").is_err());
}

#[test]
fn many_threads_searching_and_proposing_at_once_stay_consistent() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("entries")).unwrap();
    std::fs::write(
        dir.path().join("entries/base.md"),
        "---\ntitle: Base\nkind: note\n---\nshared searchable text",
    )
    .unwrap();
    let lib = Arc::new(Library::open(dir.path(), "multi").unwrap());

    let mut handles = Vec::new();
    for t in 0..8 {
        let lib = Arc::clone(&lib);
        handles.push(std::thread::spawn(move || {
            for n in 0..10 {
                let hits = lib.search("searchable", None, 5).unwrap();
                assert_eq!(hits.len(), 1);
                lib.write_pending(proposal(&format!("t{t}-n{n}"), "T", "body"))
                    .unwrap();
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(
        std::fs::read_dir(dir.path().join("pending"))
            .unwrap()
            .count(),
        80
    );
    assert_eq!(lib.len().unwrap(), 1);
}

#[test]
fn proposals_racing_for_one_name_leave_one_whole_file() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Arc::new(Library::open(dir.path(), "racer").unwrap());
    let results: Vec<_> = (0..6)
        .map(|n| {
            let lib = Arc::clone(&lib);
            std::thread::spawn(move || {
                lib.write_pending(proposal("same", "T", &format!("body {n}")))
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|h| h.join().unwrap())
        .collect();
    let winners: Vec<usize> = results
        .iter()
        .enumerate()
        .filter_map(|(n, r)| r.is_ok().then_some(n))
        .collect();
    assert_eq!(winners.len(), 1, "exactly one proposal takes the name");
    assert!(
        results
            .iter()
            .all(|r| r.is_ok() || matches!(r, Err(LibraryError::Exists(_))))
    );
    // The file is the winner's, entire: its frontmatter, then its body and nothing of the others.
    let text = std::fs::read_to_string(dir.path().join("pending/same.md")).unwrap();
    assert!(text.starts_with("---\n"), "{text}");
    assert!(text.ends_with(&format!("body {}", winners[0])), "{text}");
    assert_eq!(text.matches("body ").count(), 1, "{text}");
}
