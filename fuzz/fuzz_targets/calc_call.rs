//! The first byte picks a function (or an unknown one); the rest, split on NUL, are its arguments.
#![no_main]

use libfuzzer_sys::fuzz_target;
use veritas_calc::{FUNCTIONS, call};

fuzz_target!(|data: &[u8]| {
    let Some((first, rest)) = data.split_first() else { return };
    let function = FUNCTIONS
        .get(usize::from(*first) % (FUNCTIONS.len() + 1))
        .map_or("not.a.function", |(name, _)| *name);
    let args: Vec<String> = rest
        .split(|b| *b == 0)
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect();
    let _ = call(function, &args);
});
