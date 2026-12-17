//! Property tests for the calculation engine: it never panics, agrees with plain integer
//! arithmetic, and keeps its algebraic laws. Failing cases are shrunk and saved by proptest.

use proptest::prelude::*;
use veritas_calc::{FUNCTIONS, call};

fn run(function: &str, args: &[String]) -> Result<Vec<String>, veritas_calc::CalcError> {
    call(function, args)
}

fn one(function: &str, args: &[String]) -> String {
    run(function, args).unwrap().remove(0)
}

/// Micro-units (6 decimals) rendered as a decimal string, the oracle's number format.
fn micro(units: i128) -> String {
    let sign = if units < 0 { "-" } else { "" };
    let abs = units.unsigned_abs();
    format!("{sign}{}.{:06}", abs / 1_000_000, abs % 1_000_000)
}

fn s(text: &str) -> String {
    text.to_owned()
}

/// Text that looks like numbers, dates and words, plus junk, to reach deep parser states.
fn tokenish() -> impl Strategy<Value = String> {
    prop_oneof![
        "-?[0-9]{1,40}(\\.[0-9]{1,25})?",
        "-?[0-9]{1,5}-[0-9]{1,2}-[0-9]{1,2}",
        "[0-9]{1,12}(\\.[0-9]{1,4})? [A-Z]{3}",
        "[a-z_]{1,10}",
        "\\PC{0,12}",
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..ProptestConfig::default() })]

    /// No function ever panics, whatever the name and arguments.
    #[test]
    fn nothing_panics(
        function in prop_oneof![
            proptest::sample::select(FUNCTIONS.iter().map(|(name, _)| (*name).to_owned()).collect::<Vec<_>>()),
            "\\PC{0,20}",
        ],
        args in proptest::collection::vec(tokenish(), 0..7),
    ) {
        let _ = run(&function, &args);
    }

    /// The tool stays responsive on very large lists and long numbers.
    #[test]
    fn long_inputs_are_refused_or_computed(
        digits in "[0-9]{1,200}",
        count in 0usize..300,
    ) {
        let args: Vec<String> = std::iter::repeat_n(digits.clone(), count).collect();
        let _ = run("list.sum", &args);
        let _ = run("decimal.mul", &[digits.clone(), digits]);
    }

    #[test]
    fn addition_matches_integer_arithmetic(a in -10i128.pow(15)..10i128.pow(15), b in -10i128.pow(15)..10i128.pow(15)) {
        let (x, y) = (micro(a), micro(b));
        let sum = one("decimal.add", &[x.clone(), y.clone()]);
        prop_assert_eq!(one("decimal.cmp", &[sum, micro(a + b)]), "0");
        let diff = one("decimal.sub", &[x.clone(), y.clone()]);
        prop_assert_eq!(one("decimal.cmp", &[diff, micro(a - b)]), "0");
        // Laws: commutative, and subtracting what was added returns the start.
        prop_assert_eq!(one("decimal.cmp", &[one("decimal.add", &[y.clone(), x.clone()]), micro(a + b)]), "0");
        let back = one("decimal.sub", &[one("decimal.add", &[x.clone(), y.clone()]), y]);
        prop_assert_eq!(one("decimal.cmp", &[back, x]), "0");
    }

    #[test]
    fn multiplication_matches_integer_arithmetic(a in -10i128.pow(9)..10i128.pow(9), b in -10i128.pow(9)..10i128.pow(9)) {
        // micro * micro has 12 decimals; compare in micro-micro-units via a 12-digit render.
        let product = one("decimal.mul", &[micro(a), micro(b)]);
        let exact = a * b;
        let sign = if exact < 0 { "-" } else { "" };
        let abs = exact.unsigned_abs();
        let expected = format!("{sign}{}.{:012}", abs / 1_000_000_000_000, abs % 1_000_000_000_000);
        prop_assert_eq!(one("decimal.cmp", &[product, expected]), "0");
    }

    #[test]
    fn comparison_is_antisymmetric_and_reflexive(a in any::<i64>(), b in any::<i64>()) {
        let (x, y) = (a.to_string(), b.to_string());
        let forward: i32 = one("decimal.cmp", &[x.clone(), y.clone()]).parse().unwrap();
        let backward: i32 = one("decimal.cmp", &[y, x.clone()]).parse().unwrap();
        prop_assert_eq!(forward, -backward);
        prop_assert_eq!(one("decimal.cmp", &[x.clone(), x]), "0");
    }

    #[test]
    fn rounding_is_idempotent_and_close(units in -10i128.pow(15)..10i128.pow(15), scale in 0u32..6) {
        for mode in ["half_up", "half_even", "down"] {
            let once = one("decimal.round", &[micro(units), scale.to_string(), s(mode)]);
            let twice = one("decimal.round", &[once.clone(), scale.to_string(), s(mode)]);
            prop_assert_eq!(&once, &twice);
            // Within one unit of the target scale.
            let gap = one("decimal.sub", &[once, micro(units)]);
            let gap_micro: i128 = gap.replace('.', "").parse().unwrap();
            prop_assert!(gap_micro.abs() <= 10i128.pow(6 - scale));
        }
    }

    /// Division by a non-zero number, multiplied back, is within one rounding unit.
    #[test]
    fn division_never_panics_and_is_close(a in -10i128.pow(12)..10i128.pow(12), b in 1i128..10i128.pow(6), scale in 0u32..8) {
        let q = one("decimal.div", &[micro(a), micro(b), scale.to_string(), s("half_even")]);
        let back = one("decimal.mul", &[q, micro(b)]);
        let gap = one("decimal.sub", &[back, micro(a)]);
        // |q*b - a| <= b/2 * 10^-scale (rounding error is at most half a unit of the target scale).
        let tolerance = format!("{:.9}", (b as f64 / 1e6) * 0.5 * 10f64.powi(-(scale as i32)) + 1e-9);
        let (gap_abs, _) = gap.trim_start_matches('-').split_once('.').map_or((gap.trim_start_matches('-').to_owned(), ()), |(i, f)| (format!("{i}.{f}"), ()));
        prop_assert_eq!(one("decimal.cmp", &[gap_abs, tolerance]).parse::<i32>().unwrap() <= 0, true);
    }

    #[test]
    fn division_by_zero_is_an_error(a in any::<i64>()) {
        prop_assert!(run("decimal.div", &[a.to_string(), s("0"), s("2"), s("half_up")]).is_err());
    }

    #[test]
    fn aggregates_agree_with_each_other(values in proptest::collection::vec(-10i128.pow(9)..10i128.pow(9), 1..40)) {
        let args: Vec<String> = values.iter().map(|v| micro(*v)).collect();
        let total: i128 = values.iter().sum();
        prop_assert_eq!(one("decimal.cmp", &[one("list.sum", &args), micro(total)]), "0");
        prop_assert_eq!(one("list.count", &args), values.len().to_string());
        let (min, max) = (values.iter().min().unwrap(), values.iter().max().unwrap());
        prop_assert_eq!(one("decimal.cmp", &[one("list.min", &args), micro(*min)]), "0");
        prop_assert_eq!(one("decimal.cmp", &[one("list.max", &args), micro(*max)]), "0");
        prop_assert_eq!(one("list.between", &[micro((min + max) / 2), micro(*min), micro(*max)]), "true");
    }

    /// Allocation is exact: parts sum to the total, a zero ratio gets nothing, and each part is the
    /// floor of its share or one cent more.
    #[test]
    fn money_allocation_is_exact_and_fair(
        cents in 0i128..10i128.pow(12),
        ratios in proptest::collection::vec(0u64..1000, 1..12),
    ) {
        let total = format!("{}.{:02} BRL", cents / 100, cents % 100);
        let mut args = vec![total];
        args.extend(ratios.iter().map(u64::to_string));
        let parts = match run("money.allocate", &args) {
            Ok(parts) => parts,
            Err(_) => {
                // The only refusal for valid input: every ratio is zero.
                prop_assert!(ratios.iter().all(|r| *r == 0));
                return Ok(());
            }
        };
        prop_assert_eq!(parts.len(), ratios.len());
        let to_cents = |text: &str| -> i128 {
            let amount = text.split(' ').next().unwrap();
            amount.replace('.', "").parse().unwrap()
        };
        let got: Vec<i128> = parts.iter().map(|p| to_cents(p)).collect();
        prop_assert_eq!(got.iter().sum::<i128>(), cents);
        let weight: i128 = ratios.iter().map(|r| i128::from(*r)).sum();
        for (part, ratio) in got.iter().zip(&ratios) {
            if *ratio == 0 {
                prop_assert_eq!(*part, 0);
            }
            // Each part is the floor of its exact share or one cent more (the extra cents go to the
            // first parts in order, not to the largest remainders), so it is never off by a cent
            // or more in the other direction.
            let floor = cents * i128::from(*ratio) / weight;
            prop_assert!(*part == floor || *part == floor + 1, "part {part}, floor {floor}");
        }
    }

    #[test]
    fn dates_round_trip_and_keep_the_week(
        year in 1500i64..3000, month in 1u32..=12, day in 1u32..=28,
        days in -200_000i64..200_000,
    ) {
        let start = format!("{year:04}-{month:02}-{day:02}");
        let moved = one("date.add_days", &[start.clone(), days.to_string()]);
        prop_assert_eq!(one("date.days_between", &[start.clone(), moved.clone()]), days.to_string());
        let weekly = one("date.add_days", &[start.clone(), s("7")]);
        prop_assert_eq!(one("date.weekday", std::slice::from_ref(&start)), one("date.weekday", &[weekly]));
        // Adding months lands on a real date no later than the same day number.
        let later = one("date.add_months", &[start, (days % 400).to_string()]);
        prop_assert!(run("date.weekday", &[later]).is_ok());
    }

    #[test]
    fn business_days_are_never_weekends_or_holidays(
        year in 1990i64..2100, month in 1u32..=12, day in 1u32..=28, n in -300i64..300,
        holiday_offsets in proptest::collection::vec(0i64..400, 0..6),
    ) {
        // Zero days means "stay where you are" (as WORKDAY(date, 0) does), even on a weekend.
        prop_assume!(n != 0);
        let start = format!("{year:04}-{month:02}-{day:02}");
        let holidays: Vec<String> = holiday_offsets
            .iter()
            .map(|o| one("date.add_days", &[start.clone(), o.to_string()]))
            .collect();
        let mut args = vec![start, n.to_string()];
        args.extend(holidays.iter().cloned());
        let landed = one("date.add_business_days", &args);
        let mut check = vec![landed.clone()];
        check.extend(holidays);
        prop_assert_eq!(one("date.is_business_day", &check), "true", "landed on {}", landed);
    }
}

/// The case a property generator once hit by chance: zero business days keeps the date as given.
#[test]
fn zero_business_days_keeps_a_weekend_date() {
    let saturday = s("2041-07-20");
    assert_eq!(
        one("date.weekday", std::slice::from_ref(&saturday)),
        "saturday"
    );
    assert_eq!(
        one("date.add_business_days", &[saturday.clone(), s("0")]),
        "2041-07-20"
    );
    assert_eq!(one("date.is_business_day", &[saturday]), "false");
}
