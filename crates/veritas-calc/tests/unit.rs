//! Unit tests: one type or function at a time, through the public API.

use std::cmp::Ordering;

use veritas_calc::{
    CalcError, Currency, Date, Decimal, MAX_SCALE, Money, Rational, Rounding, Weekday, Width,
};

fn dec(text: &str) -> Decimal {
    Decimal::parse(text).unwrap()
}

#[test]
fn decimal_parse_keeps_scale_and_prints_it_back() {
    assert_eq!(dec("1.50").to_string(), "1.50");
    assert_eq!(dec("1.50").scale(), 2);
    assert_eq!(dec("1.50").mantissa(), 150);
    assert_eq!(dec("-0.05").to_string(), "-0.05");
    assert_eq!(dec("7").scale(), 0);
}

#[test]
fn decimal_rejects_text_that_is_not_a_number() {
    for bad in ["", "abc", "1.2.3", "1e5", "--1", "1,5", " 1", "0x10"] {
        assert!(
            matches!(Decimal::parse(bad), Err(CalcError::Parse { .. })),
            "{bad:?}"
        );
    }
}

#[test]
fn decimal_arithmetic_is_exact() {
    // The classic float failure: 0.1 + 0.2.
    assert_eq!(
        dec("0.1").checked_add(dec("0.2")).unwrap().to_string(),
        "0.3"
    );
    assert_eq!(
        dec("0.3").checked_sub(dec("0.1")).unwrap().to_string(),
        "0.2"
    );
    assert_eq!(
        dec("1.5").checked_mul(dec("1.5")).unwrap().to_string(),
        "2.25"
    );
}

#[test]
fn decimal_division_needs_a_scale_and_a_nonzero_divisor() {
    assert_eq!(
        dec("1")
            .div(dec("3"), 4, Rounding::HalfUp)
            .unwrap()
            .to_string(),
        "0.3333"
    );
    assert_eq!(
        dec("2")
            .div(dec("3"), 4, Rounding::HalfUp)
            .unwrap()
            .to_string(),
        "0.6667"
    );
    assert!(matches!(
        dec("1").div(dec("0"), 2, Rounding::HalfUp),
        Err(CalcError::DivisionByZero)
    ));
}

#[test]
fn every_rounding_mode_on_ties_and_negatives() {
    let r = |text: &str, mode| dec(text).round(0, mode).unwrap().to_string();
    assert_eq!(r("2.5", Rounding::HalfUp), "3");
    assert_eq!(r("2.5", Rounding::HalfEven), "2");
    assert_eq!(r("3.5", Rounding::HalfEven), "4");
    assert_eq!(r("-2.5", Rounding::HalfUp), "-3");
    assert_eq!(r("-2.7", Rounding::Down), "-2");
    assert_eq!(r("-2.1", Rounding::Floor), "-3");
    assert_eq!(r("2.1", Rounding::Ceil), "3");
    assert_eq!(r("-2.9", Rounding::Ceil), "-2");
}

#[test]
fn rounding_names_parse_and_unknown_names_are_refused() {
    assert_eq!(Rounding::parse("half_even").unwrap(), Rounding::HalfEven);
    assert!(Rounding::parse("banker").is_err());
}

#[test]
fn decimal_compare_ignores_trailing_zeros() {
    assert_eq!(dec("1.0").compare(dec("1.00")).unwrap(), Ordering::Equal);
    assert_eq!(dec("-1").compare(dec("0.001")).unwrap(), Ordering::Less);
}

#[test]
fn decimal_refuses_more_places_than_the_maximum() {
    let too_many = format!("0.{}", "1".repeat(MAX_SCALE as usize + 1));
    assert!(Decimal::parse(&too_many).is_err());
    assert!(Decimal::new(1, MAX_SCALE + 1).is_err());
}

#[test]
fn decimal_overflow_is_an_error_not_a_wrap() {
    let big = Decimal::new(i128::MAX / 2 + 1, 0).unwrap();
    assert!(matches!(big.checked_add(big), Err(CalcError::Overflow)));
}

#[test]
fn rational_is_kept_in_lowest_terms() {
    assert_eq!(Rational::new(6, 8).unwrap().parts(), (3, 4));
    assert_eq!(Rational::new(1, -2).unwrap().parts(), (-1, 2));
    assert_eq!(Rational::new(1, 0), Err(CalcError::DivisionByZero));
}

#[test]
fn rational_arithmetic_and_rounding() {
    let r = |text| Rational::parse(text).unwrap();
    assert_eq!(r("1/3").checked_add(r("1/6")).unwrap().parts(), (1, 2));
    assert_eq!(r("1/2").checked_mul(r("2/3")).unwrap().parts(), (1, 3));
    assert_eq!(r("1/2").checked_div(r("0")), Err(CalcError::DivisionByZero));
    assert_eq!(r("7/2").round(Rounding::Floor).unwrap(), 3);
    assert_eq!(r("-7/2").round(Rounding::Floor).unwrap(), -4);
    assert_eq!(r("-7/2").round(Rounding::Ceil).unwrap(), -3);
    assert_eq!(r("1/3").compare(r("2/6")).unwrap(), Ordering::Equal);
}

#[test]
fn rescale_converts_between_timebases() {
    let tb = |t| Rational::parse(t).unwrap();
    // 90 000 ticks of a 90 kHz clock is one second, which is 1000 ms.
    assert_eq!(
        veritas_calc::rescale(90_000, tb("1/90000"), tb("1/1000"), Rounding::Floor).unwrap(),
        1000
    );
    // Negative timestamps floor toward negative infinity.
    assert_eq!(
        veritas_calc::rescale(-1, tb("1/90000"), tb("1/1000"), Rounding::Floor).unwrap(),
        -1
    );
}

#[test]
fn money_requires_the_same_currency() {
    let a = Money::parse("10.00 USD").unwrap();
    let b = Money::parse("2.50 USD").unwrap();
    let c = Money::parse("2.50 EUR").unwrap();
    assert_eq!(a.checked_add(&b).unwrap().to_string(), "12.50 USD");
    assert_eq!(a.checked_sub(&b).unwrap().to_string(), "7.50 USD");
    assert!(matches!(
        a.checked_add(&c),
        Err(CalcError::CurrencyMismatch(..))
    ));
}

#[test]
fn currency_codes_are_three_uppercase_letters() {
    assert!(Currency::parse("USD").is_ok());
    for bad in ["usd", "US", "USDX", "U5D", ""] {
        assert!(Currency::parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn allocation_never_loses_or_creates_a_cent() {
    let total = Money::parse("100.00 USD").unwrap();
    let parts = total.allocate(&[1, 1, 1]).unwrap();
    assert_eq!(parts.len(), 3);
    let sum = parts
        .iter()
        .try_fold(Money::parse("0.00 USD").unwrap(), |acc, p| {
            acc.checked_add(p)
        })
        .unwrap();
    assert_eq!(sum.to_string(), total.to_string());
    assert!(total.allocate(&[]).is_err());
    assert!(total.allocate(&[0, 0]).is_err());
}

#[test]
fn dates_parse_only_real_calendar_days() {
    assert!(Date::parse("2024-02-29").is_ok());
    for bad in [
        "2023-02-29",
        "2024-13-01",
        "2024-00-10",
        "2024-1-1",
        "10000-01-01",
        "garbage",
    ] {
        assert!(Date::parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn date_weekday_is_known_for_fixed_days() {
    assert_eq!(
        Date::parse("1970-01-01").unwrap().weekday(),
        Weekday::Thursday
    );
    assert_eq!(
        Date::parse("2000-01-01").unwrap().weekday(),
        Weekday::Saturday
    );
    assert_eq!(Weekday::Sunday.name(), "sunday");
}

#[test]
fn adding_months_clamps_to_the_end_of_a_shorter_month() {
    let d = Date::parse("2024-01-31").unwrap();
    assert_eq!(d.add_months(1).unwrap().to_string(), "2024-02-29");
    assert_eq!(
        Date::parse("2023-01-31")
            .unwrap()
            .add_months(1)
            .unwrap()
            .to_string(),
        "2023-02-28"
    );
    assert_eq!(d.add_months(-2).unwrap().to_string(), "2023-11-30");
}

#[test]
fn date_difference_and_day_arithmetic_agree() {
    let a = Date::parse("2024-02-28").unwrap();
    let b = a.add_days(2).unwrap();
    assert_eq!(b.to_string(), "2024-03-01");
    assert_eq!(a.days_until(b), 2);
    assert_eq!(b.days_until(a), -2);
}

#[test]
fn business_days_skip_weekends_and_holidays() {
    let friday = Date::parse("2024-03-01").unwrap();
    assert_eq!(friday.weekday(), Weekday::Friday);
    assert_eq!(
        friday.add_business_days(1, &[]).unwrap().to_string(),
        "2024-03-04"
    );
    let holiday = Date::parse("2024-03-04").unwrap();
    assert_eq!(
        friday.add_business_days(1, &[holiday]).unwrap().to_string(),
        "2024-03-05"
    );
    assert!(!holiday.is_business_day(&[holiday]));
    assert!(!Date::parse("2024-03-02").unwrap().is_business_day(&[]));
}

#[test]
fn integer_widths_know_their_range() {
    let w = Width::parse("u8").unwrap();
    assert!(w.fits(255) && !w.fits(256) && !w.fits(-1));
    assert_eq!(w.wrap(256), 0);
    assert_eq!(w.wrap(-1), 255);
    let s = Width::parse("i8").unwrap();
    assert_eq!((s.min(), s.max()), (-128, 127));
    assert_eq!(s.wrap(128), -128);
    assert!(Width::parse("i7").is_err());
}

fn int_call(function: &str, args: &[&str]) -> Result<String, CalcError> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    veritas_calc::call(function, &args).map(|mut v| v.remove(0))
}

#[test]
fn modular_helpers_never_return_negatives() {
    assert_eq!(int_call("int.mod", &["-1", "5"]).unwrap(), "4");
    assert_eq!(int_call("int.pow_mod", &["2", "10", "1000"]).unwrap(), "24");
    assert!(matches!(
        int_call("int.mod", &["1", "0"]),
        Err(CalcError::OutOfRange(_))
    ));
    assert_eq!(int_call("int.align_up", &["13", "8"]).unwrap(), "16");
    assert_eq!(int_call("int.align_up", &["16", "8"]).unwrap(), "16");
    assert_eq!(int_call("int.align_down", &["15", "8"]).unwrap(), "8");
    assert!(int_call("int.align_up", &["5", "6"]).is_err());
}

#[test]
fn checked_integers_error_and_wrapping_integers_wrap() {
    assert!(int_call("int.add", &["u8", "200", "100"]).is_err());
    assert_eq!(
        int_call("int.wrapping_add", &["u8", "200", "100"]).unwrap(),
        "44"
    );
    assert_eq!(int_call("int.add", &["i8", "100", "27"]).unwrap(), "127");
    assert_eq!(int_call("int.fits", &["i8", "128"]).unwrap(), "false");
}
