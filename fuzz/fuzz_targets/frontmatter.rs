//! Untrusted YAML frontmatter: never a panic, never an unbounded expansion.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = veritas_docs::frontmatter_yaml::parse(text);
    }
});
