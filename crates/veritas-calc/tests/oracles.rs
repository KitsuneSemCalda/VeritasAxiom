//! The calculation engine as an independent source of test oracles.
//!
//! Part one: known answers for the situations that made these functions necessary (video
//! timebases, sequence-number wraparound, alignment, durable counters). Part two: properties
//! checked against oracles that share no code with the engine: Rust's own integer types and plain
//! cross-multiplication.

use proptest::prelude::*;
use veritas_calc::{CalcError, call};

fn calc(function: &str, args: &[&str]) -> Result<String, CalcError> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    call(function, &args).map(|mut out| out.remove(0))
}

fn ok(function: &str, args: &[&str]) -> String {
    calc(function, args).unwrap_or_else(|e| panic!("{function} {args:?}: {e}"))
}

// ---- multimedia: timestamps and frame rates ------------------------------------------------------

#[test]
fn ntsc_frame_rate_is_exact_and_no_decimal_holds_it() {
    // 29.97 fps is 30000/1001. Ten minutes at 90 kHz ticks is 54,000,000 ticks.
    assert_eq!(ok("rational.div", &["30000", "1001"]), "30000/1001");
    let frame = "1001/30000"; // seconds per frame
    assert_eq!(
        ok("time.rescale", &["54000000", "1/90000", frame, "floor"]),
        "17982"
    );
    assert_eq!(
        ok("time.rescale", &["54000000", "1/90000", frame, "ceil"]),
        "17983"
    );
    // One frame is exactly 3003 ticks of a 90 kHz clock, both ways.
    assert_eq!(
        ok("time.rescale", &["1", frame, "1/90000", "half_even"]),
        "3003"
    );
    assert_eq!(
        ok("time.rescale", &["3003", "1/90000", frame, "half_even"]),
        "1"
    );
    // Rounding is a decision the caller states: one 90 kHz tick in milliseconds.
    for (mode, want) in [
        ("floor", "0"),
        ("down", "0"),
        ("half_up", "0"),
        ("ceil", "1"),
    ] {
        assert_eq!(
            ok("time.rescale", &["1", "1/90000", "1/1000", mode]),
            want,
            "{mode}"
        );
    }
    // Negative timestamps (a stream that starts before zero) round by the same rules.
    assert_eq!(
        ok("time.rescale", &["-1", "1/90000", "1/1000", "floor"]),
        "-1"
    );
    assert_eq!(
        ok("time.rescale", &["-1", "1/90000", "1/1000", "down"]),
        "0"
    );
    // The decimal 29.97 is not the rate (it is slightly lower), so 600 s of it is 17982 frames
    // exactly and 600 s of 30000/1001 is not a whole number.
    assert_eq!(ok("rational.mul", &["29.97", "600"]), "17982");
    assert_eq!(ok("rational.cmp", &["29.97", "30000/1001"]), "-1");
    assert_eq!(
        ok("rational.to_decimal", &["30000/1001", "5", "half_up"]),
        "29.97003"
    );
}

#[test]
fn timebases_must_be_positive_and_zero_denominators_are_errors() {
    assert!(calc("time.rescale", &["1", "0/1", "1/1000", "floor"]).is_err());
    assert!(calc("time.rescale", &["1", "1/90000", "-1/1000", "floor"]).is_err());
    assert_eq!(
        calc("rational.div", &["1", "0"]),
        Err(CalcError::DivisionByZero)
    );
    assert!(calc("rational.add", &["1/0", "1"]).is_err());
}

// ---- concurrency and OS resources: wraparound, rings, alignment --------------------------------------

#[test]
fn sequence_numbers_wrap_only_where_the_caller_says_so() {
    assert_eq!(ok("int.wrapping_add", &["u32", "4294967295", "1"]), "0");
    assert_eq!(
        calc("int.add", &["u32", "4294967295", "1"]),
        Err(CalcError::Overflow)
    );
    assert_eq!(ok("int.wrapping_sub", &["u32", "0", "1"]), "4294967295");
    assert_eq!(ok("int.wrapping_sub", &["i8", "-128", "1"]), "127");
    assert_eq!(ok("int.wrapping_mul", &["u8", "16", "16"]), "0");
    assert_eq!(
        ok("int.wrapping_add", &["i64", "9223372036854775807", "1"]),
        "-9223372036854775808"
    );
    // The same sum is fine one width up: the type is part of the question.
    assert_eq!(ok("int.add", &["u64", "4294967295", "1"]), "4294967296");
    assert_eq!(ok("int.fits", &["i64", "9223372036854775808"]), "false");
    // An operand outside its own type is refused, not silently wrapped.
    assert!(calc("int.add", &["u8", "256", "0"]).is_err());
    assert!(calc("int.add", &["u8", "-1", "0"]).is_err());
}

#[test]
fn ring_buffer_indices_are_never_negative_and_alignment_rounds_the_right_way() {
    assert_eq!(ok("int.mod", &["-1", "8"]), "7");
    assert_eq!(ok("int.mod", &["-9", "8"]), "7");
    assert_eq!(ok("int.mod", &["17", "8"]), "1");
    assert!(calc("int.mod", &["1", "0"]).is_err() && calc("int.mod", &["1", "-3"]).is_err());
    assert_eq!(ok("int.align_up", &["4097", "4096"]), "8192");
    assert_eq!(ok("int.align_up", &["4096", "4096"]), "4096");
    assert_eq!(ok("int.align_up", &["0", "4096"]), "0");
    assert_eq!(ok("int.align_down", &["8191", "4096"]), "4096");
    assert!(
        calc("int.align_up", &["1", "3"]).is_err(),
        "not a power of two"
    );
    assert!(calc("int.align_up", &["-1", "8"]).is_err());
    // The next page past the end of the address space does not exist.
    assert_eq!(
        calc("int.align_up", &["18446744073709551615", "4096"]),
        Err(CalcError::Overflow)
    );
    assert_eq!(ok("int.pow_mod", &["3", "200", "13"]), "9");
    assert_eq!(ok("int.pow_mod", &["2", "0", "1"]), "0");
}

// ---- durability: counters at their limits ---------------------------------------------------------------

#[test]
fn a_log_sequence_number_at_its_limit_is_an_error_not_a_wrap() {
    assert_eq!(
        calc("int.add", &["u64", "18446744073709551615", "1"]),
        Err(CalcError::Overflow)
    );
    assert_eq!(
        ok("int.add", &["u64", "18446744073709551614", "1"]),
        "18446744073709551615"
    );
    assert_eq!(
        calc("int.sub", &["u64", "0", "1"]),
        Err(CalcError::Overflow)
    );
    assert_eq!(ok("int.mul", &["i32", "46340", "46340"]), "2147395600");
    assert_eq!(
        calc("int.mul", &["i32", "46341", "46341"]),
        Err(CalcError::Overflow)
    );
}

// ---- financial (synthetic): invariants a ledger must keep ---------------------------------------------------

#[test]
fn an_allocation_loses_no_cent_and_a_third_stays_exact() {
    let parts = call(
        "money.allocate",
        &["100.00 USD".into(), "1".into(), "1".into(), "1".into()],
    )
    .unwrap();
    assert_eq!(parts, ["33.34 USD", "33.33 USD", "33.33 USD"]);
    assert_eq!(ok("rational.add", &["1/3", "1/3"]), "2/3");
    assert_eq!(ok("rational.mul", &["3", "1/3"]), "1");
    assert_eq!(
        ok("rational.to_decimal", &["1/3", "4", "half_up"]),
        "0.3333"
    );
    assert_eq!(ok("rational.round", &["5/2", "half_even"]), "2");
    assert_eq!(ok("rational.round", &["-5/2", "floor"]), "-3");
    assert_eq!(ok("rational.round", &["-5/2", "ceil"]), "-2");
}

// ---- properties against independent oracles ------------------------------------------------------------------

macro_rules! width_properties {
    ($($name:ident: $ty:ty, $text:literal;)*) => {$(
        proptest! {
            /// Rust's own integer types are the oracle for every width.
            #[test]
            fn $name(a in any::<$ty>(), b in any::<$ty>()) {
                let (sa, sb) = (a.to_string(), b.to_string());
                let t = $text;
                prop_assert_eq!(ok("int.wrapping_add", &[t, &sa, &sb]), a.wrapping_add(b).to_string());
                prop_assert_eq!(ok("int.wrapping_sub", &[t, &sa, &sb]), a.wrapping_sub(b).to_string());
                prop_assert_eq!(ok("int.wrapping_mul", &[t, &sa, &sb]), a.wrapping_mul(b).to_string());
                for (name, native) in [
                    ("int.add", a.checked_add(b)),
                    ("int.sub", a.checked_sub(b)),
                    ("int.mul", a.checked_mul(b)),
                ] {
                    match native {
                        Some(v) => prop_assert_eq!(ok(name, &[t, &sa, &sb]), v.to_string()),
                        None => prop_assert_eq!(calc(name, &[t, &sa, &sb]), Err(CalcError::Overflow)),
                    }
                }
                prop_assert_eq!(ok("int.fits", &[t, &sa]), "true");
            }
        }
    )*};
}

width_properties! {
    i8_matches_the_language: i8, "i8";
    i16_matches_the_language: i16, "i16";
    i32_matches_the_language: i32, "i32";
    i64_matches_the_language: i64, "i64";
    u8_matches_the_language: u8, "u8";
    u16_matches_the_language: u16, "u16";
    u32_matches_the_language: u32, "u32";
    u64_matches_the_language: u64, "u64";
}

proptest! {
    #[test]
    fn modulo_is_in_range_and_congruent(a in any::<i64>(), m in 1i64..=i64::MAX) {
        let r: i128 = ok("int.mod", &[&a.to_string(), &m.to_string()]).parse().unwrap();
        prop_assert!((0..i128::from(m)).contains(&r));
        prop_assert_eq!((i128::from(a) - r) % i128::from(m), 0);
    }

    #[test]
    fn pow_mod_matches_repeated_multiplication(base in 0u64..1000, exp in 0u32..40, m in 1u64..100_000) {
        let mut naive: u128 = 1 % u128::from(m);
        for _ in 0..exp { naive = naive * u128::from(base) % u128::from(m); }
        prop_assert_eq!(ok("int.pow_mod", &[&base.to_string(), &exp.to_string(), &m.to_string()]), naive.to_string());
    }

    #[test]
    fn alignment_matches_the_division_formula(value in 0u64..(u64::MAX / 2), shift in 0u32..40) {
        let align = 1u64 << shift;
        let up: u128 = ok("int.align_up", &[&value.to_string(), &align.to_string()]).parse().unwrap();
        let formula = u128::from(value).div_ceil(u128::from(align)) * u128::from(align);
        prop_assert_eq!(up, formula);
        let down: u128 = ok("int.align_down", &[&value.to_string(), &align.to_string()]).parse().unwrap();
        prop_assert_eq!(down, u128::from(value) / u128::from(align) * u128::from(align));
    }

    /// Cross-multiplication is the oracle for comparison; the reduced form is the oracle for sums.
    #[test]
    fn rational_comparison_and_sums_agree_with_cross_multiplication(
        an in -1_000_000i64..1_000_000, ad in 1i64..1_000_000,
        bn in -1_000_000i64..1_000_000, bd in 1i64..1_000_000,
    ) {
        let (a, b) = (format!("{an}/{ad}"), format!("{bn}/{bd}"));
        let want = (i128::from(an) * i128::from(bd)).cmp(&(i128::from(bn) * i128::from(ad)));
        prop_assert_eq!(ok("rational.cmp", &[&a, &b]), (want as i8).to_string());
        // (a + b) - b == a, as a value.
        let sum = ok("rational.add", &[&a, &b]);
        let back = ok("rational.sub", &[&sum, &b]);
        prop_assert_eq!(ok("rational.cmp", &[&back, &a]), "0");
        // The sum equals the naive numerator over the naive denominator.
        let naive_n = i128::from(an) * i128::from(bd) + i128::from(bn) * i128::from(ad);
        let naive_d = i128::from(ad) * i128::from(bd);
        let naive = format!("{naive_n}/{naive_d}");
        prop_assert_eq!(ok("rational.cmp", &[&sum, &naive]), "0");
        // Multiplication and division are inverses for a non-zero divisor.
        if bn != 0 {
            let product = ok("rational.mul", &[&a, &b]);
            prop_assert_eq!(ok("rational.cmp", &[&ok("rational.div", &[&product, &b]), &a]), "0");
        }
    }

    #[test]
    fn rational_results_are_always_in_lowest_terms(n in -100_000i64..100_000, d in 1i64..100_000) {
        let text = ok("rational.add", &[&format!("{n}/{d}"), "0"]);
        let (rn, rd) = text.split_once('/').map_or((text.as_str(), "1"), |p| p);
        let (rn, rd): (i128, i128) = (rn.parse().unwrap(), rd.parse().unwrap());
        let (mut x, mut y) = (rn.unsigned_abs(), rd.unsigned_abs());
        while y != 0 { (x, y) = (y, x % y); }
        prop_assert!(rd > 0 && (x == 1 || rn == 0), "{text}");
    }

    /// Going to a timebase `k` times finer is multiplication by `k`, exact in every rounding mode.
    #[test]
    fn rescaling_to_a_finer_timebase_is_exact(
        ticks in -1_000_000i64..1_000_000,
        k in 1i64..1000,
        mode in prop::sample::select(vec!["floor", "ceil", "down", "half_up", "half_even"]),
    ) {
        let finer = format!("1/{}", 1000 * k);
        let got = ok("time.rescale", &[&ticks.to_string(), "1/1000", &finer, mode]);
        prop_assert_eq!(got, (i128::from(ticks) * i128::from(k)).to_string());
    }

    /// Floor and ceil bracket every other mode, and differ by at most one tick.
    #[test]
    fn floor_and_ceil_bracket_the_rounding_modes(
        ticks in -1_000_000i64..1_000_000,
        num in 1i64..500, den in 1i64..500,
        mode in prop::sample::select(vec!["down", "half_up", "half_even"]),
    ) {
        let to = format!("{num}/{den}");
        let value = |m: &str| -> i128 { ok("time.rescale", &[&ticks.to_string(), "1/90000", &to, m]).parse().unwrap() };
        let (lo, hi, mid) = (value("floor"), value("ceil"), value(mode));
        prop_assert!(lo <= mid && mid <= hi && hi - lo <= 1, "{lo} {mid} {hi}");
    }
}
