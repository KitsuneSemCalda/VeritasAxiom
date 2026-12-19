//! String-in, string-out dispatch for the MCP tool.

use std::cmp::Ordering;

use crate::{CalcError, Date, Decimal, Money, Op, Rational, Rounding, Width, int, rescale};

/// Most items one list function accepts.
pub const MAX_LIST: usize = 10_000;

/// Every function [`call`] accepts, with its argument shape.
pub const FUNCTIONS: &[(&str, &str)] = &[
    ("decimal.add", "a b"),
    ("decimal.sub", "a b"),
    ("decimal.mul", "a b"),
    ("decimal.div", "a b scale mode"),
    ("decimal.round", "a scale mode"),
    ("decimal.cmp", "a b  -> -1, 0 or 1"),
    ("list.sum", "a..."),
    ("list.count", "a..."),
    ("list.min", "a..."),
    ("list.max", "a..."),
    ("list.avg", "scale mode a..."),
    ("list.between", "x low high  -> true or false, inclusive"),
    ("money.add", "'<amount> <CODE>' '<amount> <CODE>'"),
    ("money.sub", "'<amount> <CODE>' '<amount> <CODE>'"),
    (
        "money.allocate",
        "'<amount> <CODE>' ratio...  -> one part per ratio",
    ),
    (
        "rational.add",
        "a b  (a/b, an integer or a decimal)  -> n/d in lowest terms",
    ),
    ("rational.sub", "a b"),
    ("rational.mul", "a b"),
    ("rational.div", "a b"),
    ("rational.cmp", "a b  -> -1, 0 or 1"),
    ("rational.round", "a mode  -> a whole number"),
    ("rational.to_decimal", "a scale mode"),
    (
        "time.rescale",
        "ticks from to mode  (timebases are seconds per tick, such as 1/90000 or 1001/30000)  -> ticks",
    ),
    (
        "int.add",
        "type a b  (checked: an error when the result does not fit the type)",
    ),
    ("int.sub", "type a b"),
    ("int.mul", "type a b"),
    (
        "int.wrapping_add",
        "type a b  (two's complement wrap into the type)",
    ),
    ("int.wrapping_sub", "type a b"),
    ("int.wrapping_mul", "type a b"),
    ("int.fits", "type a  -> true or false"),
    ("int.mod", "a m  (never negative)"),
    ("int.pow_mod", "base exp m  (0 < m <= 2^63)"),
    ("int.align_up", "value align  (power of two)"),
    ("int.align_down", "value align"),
    ("date.add_days", "date n"),
    (
        "date.add_months",
        "date n  (day clamped to the end of a shorter month)",
    ),
    ("date.days_between", "from to"),
    ("date.weekday", "date"),
    ("date.is_business_day", "date holiday...  -> true or false"),
    ("date.add_business_days", "date n holiday..."),
];

fn arity(function: &str, args: &[String], expected: usize) -> Result<(), CalcError> {
    if args.len() == expected {
        Ok(())
    } else {
        Err(CalcError::Arity {
            function: function.to_owned(),
            expected: match expected {
                1 => "exactly 1",
                2 => "exactly 2",
                3 => "exactly 3",
                _ => "exactly 4",
            },
        })
    }
}

fn at_least(function: &str, args: &[String], minimum: usize) -> Result<(), CalcError> {
    if args.len() >= minimum {
        Ok(())
    } else {
        Err(CalcError::Arity {
            function: function.to_owned(),
            expected: "more",
        })
    }
}

fn int(text: &str) -> Result<i64, CalcError> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CalcError::Parse {
            what: "integer",
            text: text.to_owned(),
        });
    }
    text.parse().map_err(|_| CalcError::Overflow)
}

fn scale(text: &str) -> Result<u32, CalcError> {
    u32::try_from(int(text)?).map_err(|_| CalcError::OutOfRange("scale must not be negative"))
}

fn decimals(args: &[String]) -> Result<Vec<Decimal>, CalcError> {
    if args.len() > MAX_LIST {
        return Err(CalcError::OutOfRange("lists are capped at 10000 items"));
    }
    args.iter().map(|text| Decimal::parse(text)).collect()
}

fn dates(args: &[String]) -> Result<Vec<Date>, CalcError> {
    if args.len() > MAX_LIST {
        return Err(CalcError::OutOfRange("lists are capped at 10000 items"));
    }
    args.iter().map(|text| Date::parse(text)).collect()
}

fn sum(items: &[Decimal]) -> Result<Decimal, CalcError> {
    items
        .iter()
        .try_fold(Decimal::from_i64(0), |acc, item| acc.checked_add(*item))
}

fn extreme(items: &[Decimal], keep: Ordering) -> Result<Decimal, CalcError> {
    let (first, rest) = items
        .split_first()
        .ok_or(CalcError::OutOfRange("the list is empty"))?;
    rest.iter().try_fold(*first, |best, item| {
        Ok(if item.compare(best)? == keep {
            *item
        } else {
            best
        })
    })
}

/// Run `function` on text arguments and return the result lines (one for scalar results).
///
/// # Errors
/// [`CalcError::UnknownFunction`], [`CalcError::Arity`], or the error of the calculation itself.
pub fn call(function: &str, args: &[String]) -> Result<Vec<String>, CalcError> {
    let one = |text: String| Ok(vec![text]);
    match function {
        "decimal.add" | "decimal.sub" | "decimal.mul" | "decimal.cmp" => {
            arity(function, args, 2)?;
            let (a, b) = (Decimal::parse(&args[0])?, Decimal::parse(&args[1])?);
            match function {
                "decimal.add" => one(a.checked_add(b)?.to_string()),
                "decimal.sub" => one(a.checked_sub(b)?.to_string()),
                "decimal.mul" => one(a.checked_mul(b)?.to_string()),
                _ => one((a.compare(b)? as i8).to_string()),
            }
        }
        "decimal.div" => {
            arity(function, args, 4)?;
            let result = Decimal::parse(&args[0])?.div(
                Decimal::parse(&args[1])?,
                scale(&args[2])?,
                Rounding::parse(&args[3])?,
            )?;
            one(result.to_string())
        }
        "decimal.round" => {
            arity(function, args, 3)?;
            let result =
                Decimal::parse(&args[0])?.round(scale(&args[1])?, Rounding::parse(&args[2])?)?;
            one(result.to_string())
        }
        "rational.add" | "rational.sub" | "rational.mul" | "rational.div" | "rational.cmp" => {
            arity(function, args, 2)?;
            let (a, b) = (Rational::parse(&args[0])?, Rational::parse(&args[1])?);
            match function {
                "rational.add" => one(a.checked_add(b)?.to_string()),
                "rational.sub" => one(a.checked_sub(b)?.to_string()),
                "rational.mul" => one(a.checked_mul(b)?.to_string()),
                "rational.div" => one(a.checked_div(b)?.to_string()),
                _ => one((a.compare(b)? as i8).to_string()),
            }
        }
        "rational.round" => {
            arity(function, args, 2)?;
            one(Rational::parse(&args[0])?
                .round(Rounding::parse(&args[1])?)?
                .to_string())
        }
        "rational.to_decimal" => {
            arity(function, args, 3)?;
            let value = Rational::parse(&args[0])?
                .to_decimal(scale(&args[1])?, Rounding::parse(&args[2])?)?;
            one(value.to_string())
        }
        "time.rescale" => {
            arity(function, args, 4)?;
            let ticks = int::parse(&args[0])?;
            let (from, to) = (Rational::parse(&args[1])?, Rational::parse(&args[2])?);
            one(rescale(ticks, from, to, Rounding::parse(&args[3])?)?.to_string())
        }
        "int.add" | "int.sub" | "int.mul" | "int.wrapping_add" | "int.wrapping_sub"
        | "int.wrapping_mul" => {
            arity(function, args, 3)?;
            let width = Width::parse(&args[0])?;
            let (a, b) = (
                int::operand(width, &args[1])?,
                int::operand(width, &args[2])?,
            );
            let op = match function
                .trim_start_matches("int.")
                .trim_start_matches("wrapping_")
            {
                "add" => Op::Add,
                "sub" => Op::Sub,
                _ => Op::Mul,
            };
            let result = if function.starts_with("int.wrapping_") {
                int::wrapping(width, op, a, b)
            } else {
                int::checked(width, op, a, b)?
            };
            one(result.to_string())
        }
        "int.fits" => {
            arity(function, args, 2)?;
            one(Width::parse(&args[0])?
                .fits(int::parse(&args[1])?)
                .to_string())
        }
        "int.mod" => {
            arity(function, args, 2)?;
            one(int::modulo(int::parse(&args[0])?, int::parse(&args[1])?)?.to_string())
        }
        "int.pow_mod" => {
            arity(function, args, 3)?;
            let (b, e, m) = (
                int::parse(&args[0])?,
                int::parse(&args[1])?,
                int::parse(&args[2])?,
            );
            one(int::pow_mod(b, e, m)?.to_string())
        }
        "int.align_up" | "int.align_down" => {
            arity(function, args, 2)?;
            let (v, a) = (int::parse(&args[0])?, int::parse(&args[1])?);
            one(if function == "int.align_up" {
                int::align_up(v, a)?
            } else {
                int::align_down(v, a)?
            }
            .to_string())
        }
        "list.sum" => one(sum(&decimals(args)?)?.to_string()),
        "list.count" => one(decimals(args)?.len().to_string()),
        "list.min" => one(extreme(&decimals(args)?, Ordering::Less)?.to_string()),
        "list.max" => one(extreme(&decimals(args)?, Ordering::Greater)?.to_string()),
        "list.avg" => {
            at_least(function, args, 3)?;
            let items = decimals(&args[2..])?;
            let count = i64::try_from(items.len()).map_err(|_| CalcError::Overflow)?;
            let result = sum(&items)?.div(
                Decimal::from_i64(count),
                scale(&args[0])?,
                Rounding::parse(&args[1])?,
            )?;
            one(result.to_string())
        }
        "list.between" => {
            arity(function, args, 3)?;
            let (x, low, high) = (
                Decimal::parse(&args[0])?,
                Decimal::parse(&args[1])?,
                Decimal::parse(&args[2])?,
            );
            if low.compare(high)? == Ordering::Greater {
                return Err(CalcError::OutOfRange("low must not exceed high"));
            }
            one(
                (x.compare(low)? != Ordering::Less && x.compare(high)? != Ordering::Greater)
                    .to_string(),
            )
        }
        "money.add" | "money.sub" => {
            arity(function, args, 2)?;
            let (a, b) = (Money::parse(&args[0])?, Money::parse(&args[1])?);
            one(if function == "money.add" {
                a.checked_add(&b)?
            } else {
                a.checked_sub(&b)?
            }
            .to_string())
        }
        "money.allocate" => {
            at_least(function, args, 2)?;
            let ratios: Vec<u64> = args[1..]
                .iter()
                .map(|text| {
                    text.parse::<u64>().map_err(|_| CalcError::Parse {
                        what: "ratio (non-negative integer)",
                        text: text.clone(),
                    })
                })
                .collect::<Result<_, _>>()?;
            Ok(Money::parse(&args[0])?
                .allocate(&ratios)?
                .iter()
                .map(ToString::to_string)
                .collect())
        }
        "date.add_days" | "date.add_months" => {
            arity(function, args, 2)?;
            let (date, n) = (Date::parse(&args[0])?, int(&args[1])?);
            one(if function == "date.add_days" {
                date.add_days(n)?
            } else {
                date.add_months(n)?
            }
            .to_string())
        }
        "date.days_between" => {
            arity(function, args, 2)?;
            one(Date::parse(&args[0])?
                .days_until(Date::parse(&args[1])?)
                .to_string())
        }
        "date.weekday" => {
            arity(function, args, 1)?;
            one(Date::parse(&args[0])?.weekday().name().to_owned())
        }
        "date.is_business_day" => {
            at_least(function, args, 1)?;
            let holidays = dates(&args[1..])?;
            one(Date::parse(&args[0])?
                .is_business_day(&holidays)
                .to_string())
        }
        "date.add_business_days" => {
            at_least(function, args, 2)?;
            let holidays = dates(&args[2..])?;
            one(Date::parse(&args[0])?
                .add_business_days(int(&args[1])?, &holidays)?
                .to_string())
        }
        other => Err(CalcError::UnknownFunction(other.to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(function: &str, args: &[&str]) -> Result<Vec<String>, CalcError> {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        call(function, &args)
    }

    fn ok(function: &str, args: &[&str]) -> String {
        run(function, args).unwrap().join(",")
    }

    #[test]
    fn decimal_functions() {
        assert_eq!(ok("decimal.add", &["0.1", "0.2"]), "0.3");
        assert_eq!(ok("decimal.mul", &["1.5", "2"]), "3.0");
        assert_eq!(ok("decimal.div", &["1", "3", "4", "half_up"]), "0.3333");
        assert_eq!(ok("decimal.round", &["2.675", "2", "half_even"]), "2.68");
        assert_eq!(ok("decimal.cmp", &["1.10", "1.1"]), "0");
        assert_eq!(ok("decimal.cmp", &["1", "2"]), "-1");
        assert_eq!(ok("decimal.cmp", &["3", "2"]), "1");
    }

    #[test]
    fn list_functions() {
        assert_eq!(ok("list.sum", &["0.1", "0.2", "0.3"]), "0.6");
        assert_eq!(ok("list.sum", &[]), "0");
        assert_eq!(ok("list.count", &["1", "2"]), "2");
        assert_eq!(ok("list.min", &["3", "-1.5", "2"]), "-1.5");
        assert_eq!(ok("list.max", &["3", "-1.5", "2.0"]), "3");
        assert_eq!(ok("list.avg", &["2", "half_up", "1", "2", "2"]), "1.67");
        assert_eq!(ok("list.between", &["5", "5", "10"]), "true");
        assert_eq!(ok("list.between", &["10.01", "5", "10"]), "false");
        assert!(run("list.min", &[]).is_err());
        assert!(run("list.avg", &["2", "half_up"]).is_err());
        assert!(run("list.between", &["1", "10", "5"]).is_err());
    }

    #[test]
    fn money_and_date_functions() {
        assert_eq!(ok("money.add", &["1.10 BRL", "2.20 BRL"]), "3.30 BRL");
        assert_eq!(
            ok("money.allocate", &["100.00 BRL", "1", "1", "1"]),
            "33.34 BRL,33.33 BRL,33.33 BRL"
        );
        assert_eq!(ok("date.add_days", &["2024-02-28", "2"]), "2024-03-01");
        assert_eq!(ok("date.add_months", &["2024-01-31", "1"]), "2024-02-29");
        assert_eq!(
            ok("date.days_between", &["2024-01-01", "2024-12-31"]),
            "365"
        );
        assert_eq!(ok("date.weekday", &["2024-12-25"]), "wednesday");
        assert_eq!(
            ok("date.is_business_day", &["2024-12-25", "2024-12-25"]),
            "false"
        );
        assert_eq!(
            ok("date.add_business_days", &["2024-12-20", "2", "2024-12-23"]),
            "2024-12-25"
        );
    }

    #[test]
    fn bad_calls_are_errors_not_panics() {
        assert!(matches!(
            run("nope", &[]),
            Err(CalcError::UnknownFunction(_))
        ));
        assert!(matches!(
            run("decimal.add", &["1"]),
            Err(CalcError::Arity { .. })
        ));
        assert!(matches!(
            run("decimal.add", &["1", "2", "3"]),
            Err(CalcError::Arity { .. })
        ));
        assert!(run("decimal.div", &["1", "0", "2", "down"]).is_err());
        assert!(run("decimal.div", &["1", "3", "-1", "down"]).is_err());
        assert!(run("decimal.div", &["1", "3", "2", "up"]).is_err());
        assert!(run("date.add_days", &["2024-01-01", "1.5"]).is_err());
        assert!(run("date.add_days", &["2024-01-01", ""]).is_err());
        assert!(run("money.allocate", &["1.00 BRL", "-1"]).is_err());
        assert!(run("money.allocate", &["1.00 BRL"]).is_err());
        assert!(run("date.add_business_days", &["2024-01-01", "10001"]).is_err());
    }

    #[test]
    fn every_listed_function_is_dispatched() {
        for (name, _) in FUNCTIONS {
            assert!(
                !matches!(run(name, &[]), Err(CalcError::UnknownFunction(_))),
                "{name} is listed but not handled"
            );
        }
    }

    #[test]
    fn oversized_lists_are_refused() {
        let args = vec!["1".to_owned(); MAX_LIST + 1];
        assert!(call("list.sum", &args).is_err());
        assert!(call("list.sum", &args[..MAX_LIST]).is_ok());
    }
}
