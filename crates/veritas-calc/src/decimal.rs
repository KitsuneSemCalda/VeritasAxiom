//! Exact decimal numbers: an `i128` mantissa and a decimal scale.

use std::cmp::Ordering;
use std::fmt;

use crate::CalcError;

/// Most decimal places a value may carry.
pub const MAX_SCALE: u32 = 18;

/// How to round a discarded fraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rounding {
    /// Ties go away from zero.
    HalfUp,
    /// Ties go to the even neighbour (banker's rounding).
    HalfEven,
    /// Toward zero (truncate).
    Down,
    /// Toward negative infinity.
    Floor,
    /// Toward positive infinity.
    Ceil,
}

impl Rounding {
    /// Parse `half_up`, `half_even`, `down`, `floor` or `ceil`.
    ///
    /// # Errors
    /// [`CalcError::Parse`] for anything else.
    pub fn parse(text: &str) -> Result<Self, CalcError> {
        match text {
            "half_up" => Ok(Self::HalfUp),
            "half_even" => Ok(Self::HalfEven),
            "down" => Ok(Self::Down),
            "floor" => Ok(Self::Floor),
            "ceil" => Ok(Self::Ceil),
            _ => Err(CalcError::Parse {
                what: "rounding mode (half_up, half_even, down, floor, ceil)",
                text: text.to_owned(),
            }),
        }
    }
}

/// An exact decimal: `mantissa / 10^scale`. Equality of value ignores trailing zeros; use
/// [`Decimal::compare`], not `==`, to compare numbers (`1.10` and `1.1` are the same number).
#[derive(Debug, Clone, Copy)]
pub struct Decimal {
    mantissa: i128,
    scale: u32,
}

fn pow10(n: u32) -> Result<i128, CalcError> {
    10i128.checked_pow(n).ok_or(CalcError::Overflow)
}

/// `n / d` rounded by `mode`; `d` must be non-zero.
pub(crate) fn div_round(n: i128, d: i128, mode: Rounding) -> Result<i128, CalcError> {
    let (q, r) = (n.checked_div(d).ok_or(CalcError::Overflow)?, n % d);
    if r == 0 || mode == Rounding::Down {
        return Ok(q);
    }
    let sign = if (n < 0) != (d < 0) { -1 } else { 1 };
    // `q` is truncated toward zero, so the remainder is on the side of `sign`.
    match mode {
        Rounding::Floor => {
            return if sign < 0 {
                q.checked_sub(1).ok_or(CalcError::Overflow)
            } else {
                Ok(q)
            };
        }
        Rounding::Ceil => {
            return if sign > 0 {
                q.checked_add(1).ok_or(CalcError::Overflow)
            } else {
                Ok(q)
            };
        }
        _ => {}
    }
    // |r| < |d| <= 2^127, so doubling stays inside u128.
    let twice = r.unsigned_abs() * 2;
    let divisor = d.unsigned_abs();
    let away = match twice.cmp(&divisor) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => mode == Rounding::HalfUp || q % 2 != 0,
    };
    if away {
        q.checked_add(sign).ok_or(CalcError::Overflow)
    } else {
        Ok(q)
    }
}

impl Decimal {
    /// `mantissa / 10^scale`.
    ///
    /// # Errors
    /// [`CalcError::ScaleTooLarge`] when `scale` exceeds [`MAX_SCALE`].
    pub fn new(mantissa: i128, scale: u32) -> Result<Self, CalcError> {
        if scale > MAX_SCALE {
            return Err(CalcError::ScaleTooLarge);
        }
        Ok(Self { mantissa, scale })
    }

    /// An integer.
    #[must_use]
    pub fn from_i64(value: i64) -> Self {
        Self {
            mantissa: i128::from(value),
            scale: 0,
        }
    }

    /// The unscaled value.
    #[must_use]
    pub fn mantissa(self) -> i128 {
        self.mantissa
    }

    /// Number of decimal places carried.
    #[must_use]
    pub fn scale(self) -> u32 {
        self.scale
    }

    /// Parse `-?digits[.digits]`: no sign `+`, no exponent, no spaces, no separators.
    ///
    /// # Errors
    /// [`CalcError::Parse`], [`CalcError::ScaleTooLarge`] or [`CalcError::Overflow`].
    pub fn parse(text: &str) -> Result<Self, CalcError> {
        let bad = || CalcError::Parse {
            what: "decimal",
            text: text.to_owned(),
        };
        let (negative, body) = text
            .strip_prefix('-')
            .map_or((false, text), |rest| (true, rest));
        let (int, frac) = body.split_once('.').map_or((body, ""), |(i, f)| (i, f));
        let digits_only = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        if int.is_empty()
            || !digits_only(int)
            || !digits_only(frac)
            || (body.contains('.') && frac.is_empty())
        {
            return Err(bad());
        }
        let scale = u32::try_from(frac.len()).map_err(|_| CalcError::ScaleTooLarge)?;
        if scale > MAX_SCALE {
            return Err(CalcError::ScaleTooLarge);
        }
        let magnitude: i128 = format!("{int}{frac}")
            .parse()
            .map_err(|_| CalcError::Overflow)?;
        Ok(Self {
            mantissa: if negative { -magnitude } else { magnitude },
            scale,
        })
    }

    fn aligned(self, other: Self) -> Result<(i128, i128, u32), CalcError> {
        let scale = self.scale.max(other.scale);
        let lift = |d: Self| {
            d.mantissa
                .checked_mul(pow10(scale - d.scale)?)
                .ok_or(CalcError::Overflow)
        };
        Ok((lift(self)?, lift(other)?, scale))
    }

    /// Exact sum; the result carries the larger scale.
    ///
    /// # Errors
    /// [`CalcError::Overflow`].
    pub fn checked_add(self, other: Self) -> Result<Self, CalcError> {
        let (a, b, scale) = self.aligned(other)?;
        Ok(Self {
            mantissa: a.checked_add(b).ok_or(CalcError::Overflow)?,
            scale,
        })
    }

    /// Exact difference; the result carries the larger scale.
    ///
    /// # Errors
    /// [`CalcError::Overflow`].
    pub fn checked_sub(self, other: Self) -> Result<Self, CalcError> {
        let (a, b, scale) = self.aligned(other)?;
        Ok(Self {
            mantissa: a.checked_sub(b).ok_or(CalcError::Overflow)?,
            scale,
        })
    }

    /// Exact product; scales add.
    ///
    /// # Errors
    /// [`CalcError::Overflow`], or [`CalcError::ScaleTooLarge`] when the scales add past
    /// [`MAX_SCALE`] (round an operand first).
    pub fn checked_mul(self, other: Self) -> Result<Self, CalcError> {
        Self::new(
            self.mantissa
                .checked_mul(other.mantissa)
                .ok_or(CalcError::Overflow)?,
            self.scale + other.scale,
        )
    }

    /// Quotient rounded to `scale` places.
    ///
    /// # Errors
    /// [`CalcError::DivisionByZero`], [`CalcError::Overflow`] or [`CalcError::ScaleTooLarge`].
    pub fn div(self, other: Self, scale: u32, mode: Rounding) -> Result<Self, CalcError> {
        if other.mantissa == 0 {
            return Err(CalcError::DivisionByZero);
        }
        if scale > MAX_SCALE {
            return Err(CalcError::ScaleTooLarge);
        }
        let numerator = self
            .mantissa
            .checked_mul(pow10(other.scale + scale)?)
            .ok_or(CalcError::Overflow)?;
        let denominator = other
            .mantissa
            .checked_mul(pow10(self.scale)?)
            .ok_or(CalcError::Overflow)?;
        Ok(Self {
            mantissa: div_round(numerator, denominator, mode)?,
            scale,
        })
    }

    /// Re-express with exactly `scale` places, rounding when places are dropped.
    ///
    /// # Errors
    /// [`CalcError::ScaleTooLarge`] or [`CalcError::Overflow`].
    pub fn round(self, scale: u32, mode: Rounding) -> Result<Self, CalcError> {
        if scale > MAX_SCALE {
            return Err(CalcError::ScaleTooLarge);
        }
        let mantissa = if scale >= self.scale {
            self.mantissa
                .checked_mul(pow10(scale - self.scale)?)
                .ok_or(CalcError::Overflow)?
        } else {
            div_round(self.mantissa, pow10(self.scale - scale)?, mode)?
        };
        Ok(Self { mantissa, scale })
    }

    /// Numeric comparison, independent of scale.
    ///
    /// # Errors
    /// [`CalcError::Overflow`] when aligning the scales does not fit.
    pub fn compare(self, other: Self) -> Result<Ordering, CalcError> {
        let (a, b, _) = self.aligned(other)?;
        Ok(a.cmp(&b))
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.mantissa < 0 { "-" } else { "" };
        let digits = self.mantissa.unsigned_abs().to_string();
        let scale = self.scale as usize;
        if scale == 0 {
            return write!(f, "{sign}{digits}");
        }
        let padded = format!("{digits:0>width$}", width = scale + 1);
        let (int, frac) = padded.split_at(padded.len() - scale);
        write!(f, "{sign}{int}.{frac}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Decimal {
        Decimal::parse(text).unwrap()
    }

    #[test]
    fn parses_and_prints_round_trip() {
        for text in [
            "0",
            "1.10",
            "-3",
            "-0.05",
            "123456789012345678.123456789012345678",
            "0.000000000000000001",
        ] {
            assert_eq!(d(text).to_string(), text, "{text}");
        }
        assert_eq!(d("-0.00").to_string(), "0.00");
    }

    #[test]
    fn rejects_everything_that_is_not_plain_decimal() {
        for text in [
            "", "-", "+1", "1e5", ".5", "1.", " 1", "1 ", "1,5", "1_000", "--1", "0x10", "١٢",
        ] {
            assert!(Decimal::parse(text).is_err(), "{text:?} must be refused");
        }
        assert_eq!(
            Decimal::parse("0.0000000000000000001").unwrap_err(),
            CalcError::ScaleTooLarge
        );
        assert_eq!(
            Decimal::parse(&"9".repeat(40)).unwrap_err(),
            CalcError::Overflow
        );
    }

    #[test]
    fn addition_is_exact_where_floats_are_not() {
        assert_eq!(d("0.1").checked_add(d("0.2")).unwrap().to_string(), "0.3");
        assert_eq!(d("1.10").checked_add(d("2.2")).unwrap().to_string(), "3.30");
        assert_eq!(d("1").checked_sub(d("0.001")).unwrap().to_string(), "0.999");
    }

    #[test]
    fn multiplication_adds_scales_and_refuses_to_lose_digits() {
        assert_eq!(
            d("1.5").checked_mul(d("2.25")).unwrap().to_string(),
            "3.375"
        );
        assert_eq!(
            d("0.0000000001")
                .checked_mul(d("0.0000000001"))
                .unwrap_err(),
            CalcError::ScaleTooLarge
        );
        assert_eq!(
            Decimal::new(i128::MAX, 0)
                .unwrap()
                .checked_mul(d("2"))
                .unwrap_err(),
            CalcError::Overflow
        );
    }

    #[test]
    fn division_rounds_as_asked() {
        assert_eq!(
            d("1").div(d("3"), 4, Rounding::HalfUp).unwrap().to_string(),
            "0.3333"
        );
        assert_eq!(
            d("2").div(d("3"), 4, Rounding::HalfUp).unwrap().to_string(),
            "0.6667"
        );
        assert_eq!(
            d("2").div(d("3"), 4, Rounding::Down).unwrap().to_string(),
            "0.6666"
        );
        assert_eq!(
            d("-2")
                .div(d("3"), 0, Rounding::HalfUp)
                .unwrap()
                .to_string(),
            "-1"
        );
        assert_eq!(
            d("5")
                .div(d("-2"), 0, Rounding::HalfUp)
                .unwrap()
                .to_string(),
            "-3"
        );
        assert_eq!(
            d("5")
                .div(d("2"), 0, Rounding::HalfEven)
                .unwrap()
                .to_string(),
            "2"
        );
        assert_eq!(
            d("7")
                .div(d("2"), 0, Rounding::HalfEven)
                .unwrap()
                .to_string(),
            "4"
        );
        assert_eq!(
            d("1").div(d("0.0"), 2, Rounding::Down).unwrap_err(),
            CalcError::DivisionByZero
        );
    }

    #[test]
    fn rounding_to_fewer_places() {
        assert_eq!(
            d("2.675").round(2, Rounding::HalfUp).unwrap().to_string(),
            "2.68"
        );
        assert_eq!(
            d("2.675").round(2, Rounding::HalfEven).unwrap().to_string(),
            "2.68"
        );
        assert_eq!(
            d("2.665").round(2, Rounding::HalfEven).unwrap().to_string(),
            "2.66"
        );
        assert_eq!(
            d("-2.675").round(2, Rounding::HalfUp).unwrap().to_string(),
            "-2.68"
        );
        assert_eq!(
            d("-2.679").round(2, Rounding::Down).unwrap().to_string(),
            "-2.67"
        );
        assert_eq!(
            d("2.5").round(3, Rounding::Down).unwrap().to_string(),
            "2.500"
        );
        assert_eq!(
            d("1").round(19, Rounding::Down).unwrap_err(),
            CalcError::ScaleTooLarge
        );
    }

    #[test]
    fn comparison_ignores_scale() {
        assert_eq!(d("1.10").compare(d("1.1")).unwrap(), Ordering::Equal);
        assert_eq!(d("-1").compare(d("-0.5")).unwrap(), Ordering::Less);
        assert_eq!(d("10").compare(d("9.99")).unwrap(), Ordering::Greater);
    }

    #[test]
    fn results_never_wrap() {
        let big = Decimal::new(i128::MAX, 0).unwrap();
        assert_eq!(big.checked_add(d("1")).unwrap_err(), CalcError::Overflow);
        assert_eq!(
            Decimal::new(i128::MIN, 0)
                .unwrap()
                .checked_sub(d("1"))
                .unwrap_err(),
            CalcError::Overflow
        );
        assert_eq!(big.checked_add(d("0.1")).unwrap_err(), CalcError::Overflow);
    }
}
