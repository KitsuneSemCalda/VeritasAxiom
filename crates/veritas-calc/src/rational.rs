//! Exact rational numbers and timebases: `n/d` in lowest terms with an `i128` numerator and a
//! positive `i128` denominator. A frame rate of 29.97 is exactly `30000/1001` and no decimal holds
//! it; a tick count in one timebase becomes a tick count in another with a stated rounding mode.

use std::cmp::Ordering;
use std::fmt;

use crate::CalcError;
use crate::decimal::{Decimal, MAX_SCALE, Rounding, div_round};

/// A rational number in lowest terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rational {
    n: i128,
    d: i128,
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Rational {
    /// `n / d` reduced.
    ///
    /// # Errors
    /// [`CalcError::DivisionByZero`] for `d == 0`, [`CalcError::Overflow`] if it does not fit.
    pub fn new(n: i128, d: i128) -> Result<Self, CalcError> {
        if d == 0 {
            return Err(CalcError::DivisionByZero);
        }
        let g = i128::try_from(gcd(n.unsigned_abs(), d.unsigned_abs()))
            .map_err(|_| CalcError::Overflow)?;
        let g = if g == 0 { 1 } else { g };
        let (mut n, mut d) = (n / g, d / g);
        if d < 0 {
            n = n.checked_neg().ok_or(CalcError::Overflow)?;
            d = d.checked_neg().ok_or(CalcError::Overflow)?;
        }
        Ok(Self { n, d })
    }

    /// Parse `a/b`, an integer, or a decimal such as `29.97`.
    ///
    /// # Errors
    /// [`CalcError::Parse`] and the errors of [`Rational::new`].
    pub fn parse(text: &str) -> Result<Self, CalcError> {
        match text.split_once('/') {
            Some((a, b)) => {
                let int = |t: &str| {
                    t.parse::<i128>().map_err(|_| CalcError::Parse {
                        what: "rational (a/b, an integer or a decimal)",
                        text: text.to_owned(),
                    })
                };
                Self::new(int(a)?, int(b)?)
            }
            None => {
                let d = Decimal::parse(text)?;
                Self::new(
                    d.mantissa(),
                    10i128.checked_pow(d.scale()).ok_or(CalcError::Overflow)?,
                )
            }
        }
    }

    /// Numerator and denominator.
    #[must_use]
    pub fn parts(self) -> (i128, i128) {
        (self.n, self.d)
    }

    /// `self + other`.
    ///
    /// # Errors
    /// [`CalcError::Overflow`].
    pub fn checked_add(self, other: Self) -> Result<Self, CalcError> {
        let n = self
            .n
            .checked_mul(other.d)
            .and_then(|a| other.n.checked_mul(self.d).and_then(|b| a.checked_add(b)))
            .ok_or(CalcError::Overflow)?;
        Self::new(n, self.d.checked_mul(other.d).ok_or(CalcError::Overflow)?)
    }

    /// `self - other`.
    ///
    /// # Errors
    /// [`CalcError::Overflow`].
    pub fn checked_sub(self, other: Self) -> Result<Self, CalcError> {
        self.checked_add(Self {
            n: other.n.checked_neg().ok_or(CalcError::Overflow)?,
            d: other.d,
        })
    }

    /// `self * other`.
    ///
    /// # Errors
    /// [`CalcError::Overflow`].
    pub fn checked_mul(self, other: Self) -> Result<Self, CalcError> {
        // Cross-reduce first so products that cancel do not overflow.
        let g1 = i128::try_from(gcd(self.n.unsigned_abs(), other.d.unsigned_abs()))
            .map_err(|_| CalcError::Overflow)?
            .max(1);
        let g2 = i128::try_from(gcd(other.n.unsigned_abs(), self.d.unsigned_abs()))
            .map_err(|_| CalcError::Overflow)?
            .max(1);
        let n = (self.n / g1)
            .checked_mul(other.n / g2)
            .ok_or(CalcError::Overflow)?;
        let d = (self.d / g2)
            .checked_mul(other.d / g1)
            .ok_or(CalcError::Overflow)?;
        Self::new(n, d)
    }

    /// `self / other`.
    ///
    /// # Errors
    /// [`CalcError::DivisionByZero`], [`CalcError::Overflow`].
    pub fn checked_div(self, other: Self) -> Result<Self, CalcError> {
        if other.n == 0 {
            return Err(CalcError::DivisionByZero);
        }
        self.checked_mul(
            Self {
                n: other.d,
                d: other.n,
            }
            .normalized()?,
        )
    }

    fn normalized(self) -> Result<Self, CalcError> {
        Self::new(self.n, self.d)
    }

    /// Compare exactly.
    ///
    /// # Errors
    /// [`CalcError::Overflow`] when the cross products do not fit.
    pub fn compare(self, other: Self) -> Result<Ordering, CalcError> {
        let a = self.n.checked_mul(other.d).ok_or(CalcError::Overflow)?;
        let b = other.n.checked_mul(self.d).ok_or(CalcError::Overflow)?;
        Ok(a.cmp(&b))
    }

    /// The nearest integer by `mode`.
    ///
    /// # Errors
    /// [`CalcError::Overflow`].
    pub fn round(self, mode: Rounding) -> Result<i128, CalcError> {
        div_round(self.n, self.d, mode)
    }

    /// As a decimal with `scale` places.
    ///
    /// # Errors
    /// [`CalcError::ScaleTooLarge`], [`CalcError::Overflow`].
    pub fn to_decimal(self, scale: u32, mode: Rounding) -> Result<Decimal, CalcError> {
        if scale > MAX_SCALE {
            return Err(CalcError::ScaleTooLarge);
        }
        let factor = 10i128.checked_pow(scale).ok_or(CalcError::Overflow)?;
        let scaled = self.n.checked_mul(factor).ok_or(CalcError::Overflow)?;
        Decimal::new(div_round(scaled, self.d, mode)?, scale)
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.d == 1 {
            write!(f, "{}", self.n)
        } else {
            write!(f, "{}/{}", self.n, self.d)
        }
    }
}

/// `ticks` counted in timebase `from` (seconds per tick, e.g. `1/90000`), as a whole number of
/// ticks of timebase `to`, rounded by `mode`. The product is exact; only the last step rounds.
///
/// # Errors
/// [`CalcError::OutOfRange`] for a timebase that is not positive, and arithmetic errors.
pub fn rescale(
    ticks: i128,
    from: Rational,
    to: Rational,
    mode: Rounding,
) -> Result<i128, CalcError> {
    if from.n <= 0 || to.n <= 0 {
        return Err(CalcError::OutOfRange("a timebase must be positive"));
    }
    Rational::new(ticks, 1)?
        .checked_mul(from)?
        .checked_div(to)?
        .round(mode)
}
