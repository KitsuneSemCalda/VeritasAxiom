//! Money: a decimal amount with a three-letter currency code.
//!
//! The code is only checked to be three uppercase ASCII letters; there is no currency table, so
//! the number of minor-unit digits is whatever scale the caller writes (`10.00 BRL`, `10 JPY`).

use std::fmt;

use crate::{CalcError, Decimal};

/// Most parts one allocation may produce.
pub const MAX_PARTS: usize = 1_000;

/// A three-letter uppercase currency code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Currency(String);

impl Currency {
    /// Validate a code such as `BRL`.
    ///
    /// # Errors
    /// [`CalcError::Parse`] unless it is exactly three uppercase ASCII letters.
    pub fn parse(text: &str) -> Result<Self, CalcError> {
        if text.len() == 3 && text.bytes().all(|b| b.is_ascii_uppercase()) {
            Ok(Self(text.to_owned()))
        } else {
            Err(CalcError::Parse {
                what: "currency code",
                text: text.to_owned(),
            })
        }
    }

    /// The code.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An amount in one currency.
#[derive(Debug, Clone)]
pub struct Money {
    amount: Decimal,
    currency: Currency,
}

impl Money {
    /// Combine an amount and a currency.
    #[must_use]
    pub fn new(amount: Decimal, currency: Currency) -> Self {
        Self { amount, currency }
    }

    /// Parse `<decimal> <CODE>` separated by exactly one space.
    ///
    /// # Errors
    /// [`CalcError::Parse`] and the errors of [`Decimal::parse`].
    pub fn parse(text: &str) -> Result<Self, CalcError> {
        let (amount, code) = text.split_once(' ').ok_or_else(|| CalcError::Parse {
            what: "money (`<amount> <CODE>`)",
            text: text.to_owned(),
        })?;
        Ok(Self::new(Decimal::parse(amount)?, Currency::parse(code)?))
    }

    /// The amount.
    #[must_use]
    pub fn amount(&self) -> Decimal {
        self.amount
    }

    /// The currency.
    #[must_use]
    pub fn currency(&self) -> &Currency {
        &self.currency
    }

    fn same_currency(&self, other: &Self) -> Result<(), CalcError> {
        if self.currency == other.currency {
            Ok(())
        } else {
            Err(CalcError::CurrencyMismatch(
                self.currency.0.clone(),
                other.currency.0.clone(),
            ))
        }
    }

    /// Sum of two amounts in the same currency.
    ///
    /// # Errors
    /// [`CalcError::CurrencyMismatch`] or [`CalcError::Overflow`].
    pub fn checked_add(&self, other: &Self) -> Result<Self, CalcError> {
        self.same_currency(other)?;
        Ok(Self::new(
            self.amount.checked_add(other.amount)?,
            self.currency.clone(),
        ))
    }

    /// Difference of two amounts in the same currency.
    ///
    /// # Errors
    /// [`CalcError::CurrencyMismatch`] or [`CalcError::Overflow`].
    pub fn checked_sub(&self, other: &Self) -> Result<Self, CalcError> {
        self.same_currency(other)?;
        Ok(Self::new(
            self.amount.checked_sub(other.amount)?,
            self.currency.clone(),
        ))
    }

    /// Split into `ratios.len()` parts proportional to `ratios`, in the smallest unit of this
    /// amount's scale, so that the parts always add up to exactly the total. Leftover units go one
    /// each to the first parts, in order.
    ///
    /// # Errors
    /// [`CalcError::OutOfRange`] for no parts, more than [`MAX_PARTS`], or ratios that sum to
    /// zero; [`CalcError::Overflow`] when an intermediate product does not fit.
    pub fn allocate(&self, ratios: &[u64]) -> Result<Vec<Self>, CalcError> {
        if ratios.is_empty() || ratios.len() > MAX_PARTS {
            return Err(CalcError::OutOfRange(
                "allocate takes between 1 and 1000 ratios",
            ));
        }
        let total: u128 = ratios.iter().map(|&r| u128::from(r)).sum();
        if total == 0 {
            return Err(CalcError::OutOfRange(
                "allocate ratios must not all be zero",
            ));
        }
        let negative = self.amount.mantissa() < 0;
        let units = self.amount.mantissa().unsigned_abs();
        let mut shares = Vec::with_capacity(ratios.len());
        let mut given: u128 = 0;
        for &ratio in ratios {
            let share = units
                .checked_mul(u128::from(ratio))
                .ok_or(CalcError::Overflow)?
                / total;
            given += share;
            shares.push(share);
        }
        // Each floor loses less than one unit, and only parts with a non-zero ratio lose any, so the
        // remainder is smaller than the number of such parts. A zero ratio never receives money.
        let mut leftover = units - given;
        for (share, &ratio) in shares.iter_mut().zip(ratios) {
            if leftover == 0 {
                break;
            }
            if ratio > 0 {
                *share += 1;
                leftover -= 1;
            }
        }
        shares
            .into_iter()
            .map(|share| {
                let signed = i128::try_from(share).map_err(|_| CalcError::Overflow)?;
                let mantissa = if negative { -signed } else { signed };
                Ok(Self::new(
                    Decimal::new(mantissa, self.amount.scale())?,
                    self.currency.clone(),
                ))
            })
            .collect()
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.amount, self.currency.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(text: &str) -> Money {
        Money::parse(text).unwrap()
    }

    #[test]
    fn parses_prints_and_adds() {
        assert_eq!(
            m("10.00 BRL")
                .checked_add(&m("5.5 BRL"))
                .unwrap()
                .to_string(),
            "15.50 BRL"
        );
        assert_eq!(
            m("10.00 BRL")
                .checked_sub(&m("12 BRL"))
                .unwrap()
                .to_string(),
            "-2.00 BRL"
        );
    }

    #[test]
    fn different_currencies_never_mix() {
        assert_eq!(
            m("1.00 BRL").checked_add(&m("1.00 USD")).unwrap_err(),
            CalcError::CurrencyMismatch("BRL".into(), "USD".into())
        );
        assert!(m("1.00 BRL").checked_sub(&m("1.00 USD")).is_err());
    }

    #[test]
    fn malformed_money_is_refused() {
        for text in [
            "10.00",
            "10.00BRL",
            "10.00  BRL",
            "10.00 brl",
            "10.00 BRLX",
            " 10.00 BRL",
            "x BRL",
            "10.00 B1L",
        ] {
            assert!(Money::parse(text).is_err(), "{text:?} must be refused");
        }
    }

    #[test]
    fn allocation_never_loses_or_creates_a_cent() {
        let parts = m("100.00 BRL").allocate(&[1, 1, 1]).unwrap();
        let shown: Vec<_> = parts.iter().map(ToString::to_string).collect();
        assert_eq!(shown, ["33.34 BRL", "33.33 BRL", "33.33 BRL"]);
        assert_eq!(
            m("0.05 USD").allocate(&[70, 30]).unwrap()[0].to_string(),
            "0.04 USD"
        );
        assert_eq!(
            m("-100.00 BRL").allocate(&[1, 1, 1]).unwrap()[0].to_string(),
            "-33.34 BRL"
        );
        assert_eq!(
            m("5 JPY").allocate(&[0, 1]).unwrap()[0].to_string(),
            "0 JPY"
        );
    }

    #[test]
    fn a_zero_ratio_part_never_receives_the_leftover_unit() {
        let parts = m("0.01 BRL").allocate(&[0, 1, 1]).unwrap();
        let shown: Vec<_> = parts.iter().map(ToString::to_string).collect();
        assert_eq!(shown, ["0.00 BRL", "0.01 BRL", "0.00 BRL"]);
        let parts = m("0.05 BRL").allocate(&[0, 1, 1, 0]).unwrap();
        let shown: Vec<_> = parts.iter().map(ToString::to_string).collect();
        assert_eq!(shown, ["0.00 BRL", "0.03 BRL", "0.02 BRL", "0.00 BRL"]);
    }

    #[test]
    fn allocation_sums_back_to_the_total_for_many_inputs() {
        for cents in [0i128, 1, 2, 99, 100, 101, 12_345, 99_999_999] {
            for ratios in [
                vec![1u64],
                vec![1, 1],
                vec![3, 7],
                vec![1, 1, 1, 1, 1, 1, 1],
                vec![0, 5, 0, 9],
                vec![u64::MAX, 1],
            ] {
                for sign in [1i128, -1] {
                    let total = Money::new(
                        Decimal::new(cents * sign, 2).unwrap(),
                        Currency::parse("EUR").unwrap(),
                    );
                    let parts = total.allocate(&ratios).unwrap();
                    let sum: i128 = parts.iter().map(|p| p.amount().mantissa()).sum();
                    assert_eq!(sum, cents * sign, "{cents} {ratios:?}");
                    assert_eq!(parts.len(), ratios.len());
                    for (part, ratio) in parts.iter().zip(&ratios) {
                        assert!(*ratio > 0 || part.amount().mantissa() == 0, "{ratios:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn allocation_refuses_bad_inputs() {
        assert!(m("1.00 BRL").allocate(&[]).is_err());
        assert!(m("1.00 BRL").allocate(&[0, 0]).is_err());
        assert!(m("1.00 BRL").allocate(&vec![1; MAX_PARTS + 1]).is_err());
        let huge = Money::new(
            Decimal::new(i128::MAX, 0).unwrap(),
            Currency::parse("BRL").unwrap(),
        );
        // The product 2^127 * 3 does not fit in u128, so this is refused rather than wrapped.
        assert_eq!(huge.allocate(&[3, 1]).unwrap_err(), CalcError::Overflow);
        // ...while one that fits still adds up exactly.
        let parts = huge.allocate(&[2, 1]).unwrap();
        let sum: i128 = parts.iter().map(|p| p.amount().mantissa()).sum();
        assert_eq!(sum, i128::MAX);
    }
}
