//! End-to-end scenarios: a whole realistic calculation done only through `call`, the way an agent
//! would chain the tool, with the expected answer worked out by hand.

use veritas_calc::{CalcError, call};

fn run(function: &str, args: &[&str]) -> Result<Vec<String>, CalcError> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    call(function, &args)
}

fn one(function: &str, args: &[&str]) -> String {
    run(function, args).unwrap().remove(0)
}

#[test]
fn invoice_with_tax_discount_and_split_between_partners() {
    // Three lines: 3 x 19.99, 1 x 250.00, 12 x 0.35.
    let l1 = one("decimal.mul", &["3", "19.99"]); // 59.97
    let l2 = one("decimal.mul", &["1", "250.00"]); // 250.00
    let l3 = one("decimal.mul", &["12", "0.35"]); // 4.20
    let subtotal = one("list.sum", &[&l1, &l2, &l3]);
    assert_eq!(subtotal, "314.17");

    // 10% discount, rounded half-up to cents: 31.417 -> 31.42.
    let discount = one(
        "decimal.round",
        &[&one("decimal.mul", &[&subtotal, "0.10"]), "2", "half_up"],
    );
    assert_eq!(discount, "31.42");
    let net = one("decimal.sub", &[&subtotal, &discount]);
    assert_eq!(net, "282.75");

    // 8.5% tax: 24.03375 -> 24.03.
    let tax = one(
        "decimal.round",
        &[&one("decimal.mul", &[&net, "0.085"]), "2", "half_up"],
    );
    assert_eq!(tax, "24.03");
    let total = one("decimal.add", &[&net, &tax]);
    assert_eq!(total, "306.78");

    // Split 306.78 USD between three partners in the ratio 2:1:1; no cent may vanish.
    let parts = run("money.allocate", &[&format!("{total} USD"), "2", "1", "1"]).unwrap();
    // 30678 cents split 2:1:1 is 15339 / 7669.5 / 7669.5; the leftover cent goes to the first part.
    assert_eq!(parts, ["153.40 USD", "76.69 USD", "76.69 USD"]);
    let mut acc = "0.00 USD".to_owned();
    for part in &parts {
        acc = one("money.add", &[&acc, part]);
    }
    assert_eq!(acc, "306.78 USD");
}

#[test]
fn loan_schedule_dates_never_land_on_a_weekend_or_holiday() {
    // Monthly instalments starting 2024-01-31, paid on the first business day on or after the
    // nominal date. Holiday: 2024-03-29 (a Friday).
    let holidays = ["2024-03-29"];
    let mut paid = Vec::new();
    for month in 1..=3 {
        let nominal = one("date.add_months", &["2024-01-31", &month.to_string()]);
        // "On or after": step back one day, then take one business day forward.
        let before = one("date.add_days", &[&nominal, "-1"]);
        let mut args = vec![before.as_str(), "1"];
        args.extend(holidays);
        let day = one("date.add_business_days", &args);
        let mut check = vec![day.as_str()];
        check.extend(holidays);
        assert_eq!(one("date.is_business_day", &check), "true", "{day}");
        paid.push((nominal, day));
    }
    // 2024-02-29 is a Thursday; 2024-03-31 is a Sunday, so the payment moves to Monday 04-01.
    assert_eq!(paid[0], ("2024-02-29".into(), "2024-02-29".into()));
    assert_eq!(paid[1], ("2024-03-31".into(), "2024-04-01".into()));
}

#[test]
fn video_edit_timeline_converts_between_clocks_without_drift() {
    // 30000/1001 fps video (timebase 1001/30000) against a 90 kHz clock.
    // One frame lasts 1001/30000 s = 3003 ticks of 1/90000.
    assert_eq!(
        one("time.rescale", &["1", "1001/30000", "1/90000", "floor"]),
        "3003"
    );
    // 30 000 frames is exactly 1001 seconds: no drift, whichever way it is rounded.
    for mode in ["floor", "ceil", "half_up", "half_even", "down"] {
        assert_eq!(
            one("time.rescale", &["30000", "1001/30000", "1/90000", mode]),
            "90090000",
            "{mode}"
        );
    }
    // Going back to milliseconds: a negative offset rounds toward the past with floor.
    assert_eq!(
        one("time.rescale", &["-1", "1/90000", "1/1000", "floor"]),
        "-1"
    );
    assert_eq!(
        one("time.rescale", &["-1", "1/90000", "1/1000", "ceil"]),
        "0"
    );
}

#[test]
fn binary_layout_sizes_pad_and_overflow_like_a_c_compiler_would() {
    // A struct { u8 tag; u32 value; } : tag at 0, value aligned to 4, total size aligned to 4.
    let value_offset = one("int.align_up", &["1", "4"]);
    assert_eq!(value_offset, "4");
    let end = one("decimal.add", &[&value_offset, "4"]);
    assert_eq!(one("int.align_up", &[&end, "4"]), "8");
    // A 32-bit length field: 4 GiB - 1 still fits, one more does not, and wrapping shows what a
    // careless implementation would have stored.
    assert_eq!(one("int.fits", &["u32", "4294967295"]), "true");
    assert!(run("int.add", &["u32", "4294967295", "1"]).is_err());
    assert_eq!(one("int.wrapping_add", &["u32", "4294967295", "1"]), "0");
}

#[test]
fn a_hash_ring_slot_is_stable_for_negative_and_huge_inputs() {
    assert_eq!(one("int.mod", &["-7", "5"]), "3");
    assert_eq!(one("int.mod", &["7", "5"]), "2");
    // Fermat: 2^(p-1) = 1 (mod p) for the prime p = 1_000_000_007.
    assert_eq!(one("int.pow_mod", &["2", "1000000006", "1000000007"]), "1");
}

#[test]
fn a_chain_that_goes_wrong_stops_with_a_precise_error() {
    let bad = run("decimal.div", &["1", "0", "2", "half_up"]);
    assert!(matches!(bad, Err(CalcError::DivisionByZero)));
    let bad = run("money.add", &["1.00 USD", "1.00 EUR"]);
    assert!(matches!(bad, Err(CalcError::CurrencyMismatch(..))));
    let bad = run("date.add_days", &["9999-12-31", "1"]);
    assert!(bad.is_err());
    let bad = run("decimal.add", &["1", "not-a-number"]);
    assert!(matches!(bad, Err(CalcError::Parse { .. })));
}
