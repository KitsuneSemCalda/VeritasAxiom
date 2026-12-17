//! Any search text against a small library: an error or hits, never FTS syntax or a panic.
#![no_main]

use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use veritas_library::{Library, LibraryError};

fn library() -> &'static Library {
    static LIBRARY: OnceLock<(tempfile::TempDir, Library)> = OnceLock::new();
    &LIBRARY
        .get_or_init(|| {
            let dir = tempfile::tempdir().unwrap();
            std::fs::create_dir(dir.path().join("entries")).unwrap();
            std::fs::write(
                dir.path().join("entries/a.md"),
                "---\ntitle: \"Alpha\"\nkind: skill\n---\nrun the tests then deploy\n",
            )
            .unwrap();
            let library = Library::open(dir.path(), "fuzz").unwrap();
            (dir, library)
        })
        .1
}

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else { return };
    match library().search(text, None, 10) {
        Ok(_) | Err(LibraryError::Invalid(_)) => {}
        Err(other) => panic!("unexpected failure: {other}"),
    }
});
