//! End-to-end scenarios: a document store that writes through confinement and reads frontmatter
//! back, including the attacks it exists to stop.

use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use veritas_docs::{frontmatter_yaml, validate_tree, write_confined};

fn split(text: &str) -> (&str, &str) {
    let rest = text.strip_prefix("---\n").unwrap();
    let end = rest.find("\n---\n").unwrap();
    (&rest[..end + 1], &rest[end + 5..])
}

#[test]
fn write_a_document_read_it_back_and_parse_its_frontmatter() {
    let dir = tempfile::tempdir().unwrap();
    let doc = "---\ntitle: \"Release checklist\"\ntags:\n  - ops\n  - release\npriority: 2\n---\n# Body\n\ntext\n";
    write_confined(
        dir.path(),
        Path::new("notes/2026/release.md"),
        doc.as_bytes(),
    )
    .unwrap();
    validate_tree(dir.path()).unwrap();

    let text = std::fs::read_to_string(dir.path().join("notes/2026/release.md")).unwrap();
    let (front, body) = split(&text);
    let meta = frontmatter_yaml::parse(front).unwrap();
    assert_eq!(
        meta,
        json!({"title": "Release checklist", "tags": ["ops", "release"], "priority": 2})
    );
    assert_eq!(body, "# Body\n\ntext\n");
}

#[test]
fn an_attacker_planting_a_link_after_the_fact_is_caught_by_validation() {
    let dir = tempfile::tempdir().unwrap();
    write_confined(dir.path(), Path::new("a/ok.md"), b"fine").unwrap();
    validate_tree(dir.path()).unwrap();

    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("target"), "secret").unwrap();
        std::fs::remove_dir_all(dir.path().join("a")).unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("a")).unwrap();
        assert!(validate_tree(dir.path()).is_err());
        assert!(write_confined(dir.path(), Path::new("a/ok.md"), b"pwn").is_err());
        assert_eq!(
            std::fs::read_to_string(outside.path().join("target")).unwrap(),
            "secret"
        );
        assert!(!outside.path().join("ok.md").exists());
    }
}

#[test]
fn concurrent_writers_never_produce_a_torn_file() {
    let dir = tempfile::tempdir().unwrap();
    let root = Arc::new(dir.path().to_path_buf());
    let payloads: Vec<Vec<u8>> = (0..8u8).map(|n| vec![b'a' + n; 64 * 1024]).collect();
    let handles: Vec<_> = payloads
        .iter()
        .cloned()
        .map(|payload| {
            let root = Arc::clone(&root);
            std::thread::spawn(move || {
                for _ in 0..25 {
                    match write_confined(&root, Path::new("shared.bin"), &payload) {
                        Ok(()) => {}
                        // Windows refuses to replace a file another writer is replacing at the
                        // same moment (ERROR_ACCESS_DENIED, deliberately not retried: see
                        // atomic.rs). The write fails whole; what must never happen is a torn
                        // file, and the checks below hold that either way.
                        Err(veritas_docs::DocsError::Persist(e))
                            if cfg!(windows)
                                && e.error.kind() == std::io::ErrorKind::PermissionDenied => {}
                        Err(e) => panic!("{e:?}"),
                    }
                }
            })
        })
        .collect();
    // A reader running meanwhile always sees one whole payload, never a mixture.
    let reader_root = Arc::clone(&root);
    let reader = std::thread::spawn(move || {
        let mut seen = 0;
        for _ in 0..200 {
            if let Ok(bytes) = std::fs::read(reader_root.join("shared.bin")) {
                assert_eq!(bytes.len(), 64 * 1024, "short read: a torn write");
                assert!(bytes.iter().all(|b| *b == bytes[0]), "mixed contents");
                seen += 1;
            }
        }
        seen
    });
    for h in handles {
        h.join().unwrap();
    }
    reader.join().unwrap();
    let last = std::fs::read(dir.path().join("shared.bin")).unwrap();
    assert!(payloads.contains(&last));
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        1,
        "no stray temporary file"
    );
}

#[test]
fn hostile_frontmatter_is_refused_but_the_neighbouring_document_still_loads() {
    let dir = tempfile::tempdir().unwrap();
    let bomb = {
        let mut text = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
        for n in 1..9 {
            let items = vec![format!("*a{}", n - 1); 10].join(", ");
            text.push_str(&format!("a{n}: &a{n} [{items}]\n"));
        }
        text
    };
    write_confined(
        dir.path(),
        Path::new("bomb.md"),
        format!("---\n{bomb}---\nbody").as_bytes(),
    )
    .unwrap();
    write_confined(
        dir.path(),
        Path::new("good.md"),
        b"---\ntitle: Good\n---\nbody",
    )
    .unwrap();

    let parse_file = |name: &str| {
        let text = std::fs::read_to_string(dir.path().join(name)).unwrap();
        let (front, _) = split(&text);
        frontmatter_yaml::parse(front)
    };
    assert!(parse_file("bomb.md").is_err());
    assert_eq!(parse_file("good.md").unwrap()["title"], json!("Good"));
}
