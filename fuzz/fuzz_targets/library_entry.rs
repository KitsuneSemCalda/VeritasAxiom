//! A library file: if it parses, rendering and parsing again must give the same entry.
#![no_main]

use libfuzzer_sys::fuzz_target;
use veritas_library::Entry;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else { return };
    if let Ok(entry) = Entry::parse("fuzz", text) {
        let again = Entry::parse("fuzz", &entry.render()).expect("a rendered entry must parse");
        assert_eq!(entry, again);
    }
});
