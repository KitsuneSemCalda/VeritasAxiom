//! Integration tests: several types of the crate working together through `call`, the same
//! string-in, string-out entry point the MCP tool uses.

use veritas_calc::{CalcError, FUNCTIONS, call};

fn run(function: &str, args: &[&str]) -> Result<Vec<String>, CalcError> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    call(function, &args)
}

fn one(function: &str, args: &[&str]) -> String {
    run(function, args).unwrap().remove(0)
}

#[test]
fn every_advertised_function_is_known_to_the_dispatcher() {
    for (name, _) in FUNCTIONS {
        // No arguments never succeeds, but it must fail for a reason other than "unknown".
        if let Err(CalcError::UnknownFunction(f)) = run(name, &[]) {
            panic!("{f} is listed but not dispatched");
        }
    }
}

#[test]
fn an_unlisted_function_is_unknown() {
    assert!(matches!(
        run("decimal.pow", &["2", "3"]),
        Err(CalcError::UnknownFunction(_))
    ));
    assert!(matches!(run("", &[]), Err(CalcError::UnknownFunction(_))));
}

#[test]
fn the_function_table_has_no_duplicates() {
    let mut names: Vec<&str> = FUNCTIONS.iter().map(|(n, _)| *n).collect();
    names.sort_unstable();
    let before = names.len();
    names.dedup();
    assert_eq!(before, names.len());
}

#[test]
fn wrong_argument_counts_are_arity_errors() {
    assert!(matches!(
        run("decimal.add", &["1"]),
        Err(CalcError::Arity { .. })
    ));
    assert!(matches!(
        run("decimal.add", &["1", "2", "3"]),
        Err(CalcError::Arity { .. })
    ));
    assert!(matches!(
        run("date.weekday", &[]),
        Err(CalcError::Arity { .. })
    ));
}

#[test]
fn decimal_results_feed_rational_and_back() {
    // 0.1 + 0.2 in decimals, then compared as rationals with 3/10: exactly equal.
    let sum = one("decimal.add", &["0.1", "0.2"]);
    assert_eq!(one("rational.cmp", &[&sum, "3/10"]), "0");
    // 1/3 to four places, then compared as decimals with the rounded literal.
    let third = one("rational.to_decimal", &["1/3", "4", "half_up"]);
    assert_eq!(third, "0.3333");
    assert_eq!(one("decimal.cmp", &[&third, "0.3333"]), "0");
}

#[test]
fn list_functions_agree_with_pairwise_arithmetic() {
    let items = ["19.99", "5.01", "0.50", "100"];
    let total = one("list.sum", &items);
    let folded = items.iter().fold("0".to_owned(), |acc, item| {
        one("decimal.add", &[&acc, item])
    });
    assert_eq!(one("decimal.cmp", &[&total, &folded]), "0");
    assert_eq!(one("list.count", &items), "4");
    assert_eq!(one("list.max", &items), "100");
    assert_eq!(one("list.min", &items), "0.50");
    assert_eq!(one("list.between", &["5.01", "5", "6"]), "true");
    assert_eq!(one("list.between", &["7", "5", "6"]), "false");
}

#[test]
fn empty_lists_have_no_extremes_and_no_average() {
    assert!(run("list.min", &[]).is_err());
    assert!(run("list.max", &[]).is_err());
    assert!(run("list.avg", &["2", "half_up"]).is_err());
}

#[test]
fn money_allocation_parts_add_back_to_the_total_through_dispatch() {
    let parts = run("money.allocate", &["10.00 USD", "1", "1", "1"]).unwrap();
    assert_eq!(parts.len(), 3);
    let mut acc = "0.00 USD".to_owned();
    for part in &parts {
        acc = one("money.add", &[&acc, part]);
    }
    assert_eq!(acc, "10.00 USD");
}

#[test]
fn dates_compose_across_add_days_weekday_and_business_days() {
    let due = one("date.add_days", &["2024-02-27", "3"]);
    assert_eq!(due, "2024-03-01");
    assert_eq!(one("date.weekday", &[&due]), "friday");
    assert_eq!(one("date.days_between", &["2024-02-27", &due]), "3");
    // The next business day after a Friday is Monday; a Monday holiday pushes it to Tuesday.
    assert_eq!(one("date.add_business_days", &[&due, "1"]), "2024-03-04");
    assert_eq!(
        one("date.add_business_days", &[&due, "1", "2024-03-04"]),
        "2024-03-05"
    );
}

#[test]
fn integer_family_is_consistent_between_checked_wrapping_and_fits() {
    for (a, b) in [("200", "100"), ("1", "2"), ("255", "1")] {
        let fits = one("int.fits", &["u8", &one("decimal.add", &[a, b])]) == "true";
        assert_eq!(run("int.add", &["u8", a, b]).is_ok(), fits, "{a}+{b}");
    }
    assert_eq!(one("int.wrapping_mul", &["u8", "16", "16"]), "0");
}

#[test]
fn timebase_conversion_round_trips_when_the_ratio_is_exact() {
    let ms = one("time.rescale", &["90000", "1/90000", "1/1000", "floor"]);
    assert_eq!(ms, "1000");
    assert_eq!(
        one("time.rescale", &[&ms, "1/1000", "1/90000", "floor"]),
        "90000"
    );
}
