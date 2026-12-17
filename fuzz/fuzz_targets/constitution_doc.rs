//! A constitution file with a valid manifest: block extraction never panics, and every block
//! source it returns came from inside the file.
#![no_main]

use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use veritas_constitution::{Constitution, generate_manifest};

fn dirs() -> &'static (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    static DIRS: OnceLock<(tempfile::TempDir, std::path::PathBuf, std::path::PathBuf)> = OnceLock::new();
    DIRS.get_or_init(|| {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("tree");
        std::fs::create_dir(&root).unwrap();
        let manifest = temp.path().join("MANIFEST");
        (temp, root, manifest)
    })
}

fuzz_target!(|data: &[u8]| {
    let (_keep, root, manifest) = dirs();
    std::fs::write(root.join("doc.md"), data).unwrap();
    std::fs::write(manifest, generate_manifest(root).unwrap()).unwrap();
    if let Ok(constitution) = Constitution::load(root, manifest) {
        let text = String::from_utf8_lossy(data);
        for block in constitution.blocks() {
            // Lines are rejoined with `\n`, so compare line by line instead of as one slice.
            for line in block.source.lines() {
                assert!(text.contains(line), "block line {line:?} is not in the document");
            }
        }
    }
});
