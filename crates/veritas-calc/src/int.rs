//! Fixed-width integers, modular arithmetic and alignment, exact.
//!
//! Values are computed in `i128`, which holds the exact result of any operation on two 64-bit
//! operands, then either checked against the width (an overflow is an error) or reduced into it
//! the way two's complement hardware does (`wrapping_*`). Nothing saturates and nothing is
//! implicit: the caller names the width, so a result that would have wrapped on a `u32` counter
//! is not silently correct on a wider type.

use crate::CalcError;

/// A fixed integer width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Width {
    /// `i8`.
    I8,
    /// `i16`.
    I16,
    /// `i32`.
    I32,
    /// `i64`.
    I64,
    /// `u8`.
    U8,
    /// `u16`.
    U16,
    /// `u32`.
    U32,
    /// `u64`.
    U64,
}

impl Width {
    /// Parse `i8`..`i64` or `u8`..`u64`.
    ///
    /// # Errors
    /// [`CalcError::Parse`].
    pub fn parse(text: &str) -> Result<Self, CalcError> {
        Ok(match text {
            "i8" => Self::I8,
            "i16" => Self::I16,
            "i32" => Self::I32,
            "i64" => Self::I64,
            "u8" => Self::U8,
            "u16" => Self::U16,
            "u32" => Self::U32,
            "u64" => Self::U64,
            _ => {
                return Err(CalcError::Parse {
                    what: "integer type (i8 i16 i32 i64 u8 u16 u32 u64)",
                    text: text.to_owned(),
                });
            }
        })
    }

    fn bits(self) -> u32 {
        match self {
            Self::I8 | Self::U8 => 8,
            Self::I16 | Self::U16 => 16,
            Self::I32 | Self::U32 => 32,
            Self::I64 | Self::U64 => 64,
        }
    }

    fn signed(self) -> bool {
        matches!(self, Self::I8 | Self::I16 | Self::I32 | Self::I64)
    }

    /// Smallest value.
    #[must_use]
    pub fn min(self) -> i128 {
        if self.signed() {
            -(1i128 << (self.bits() - 1))
        } else {
            0
        }
    }

    /// Largest value.
    #[must_use]
    pub fn max(self) -> i128 {
        if self.signed() {
            (1i128 << (self.bits() - 1)) - 1
        } else {
            (1i128 << self.bits()) - 1
        }
    }

    /// Whether `value` is representable.
    #[must_use]
    pub fn fits(self, value: i128) -> bool {
        (self.min()..=self.max()).contains(&value)
    }

    /// `value` reduced into the width the way hardware does (modulo 2^bits, two's complement).
    #[must_use]
    pub fn wrap(self, value: i128) -> i128 {
        let modulus = 1i128 << self.bits();
        let low = value.rem_euclid(modulus);
        if self.signed() && low > self.max() {
            low - modulus
        } else {
            low
        }
    }
}

/// An integer of any size that `i128` holds.
///
/// # Errors
/// [`CalcError::Parse`], [`CalcError::Overflow`].
pub fn parse(text: &str) -> Result<i128, CalcError> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(CalcError::Parse {
            what: "integer",
            text: text.to_owned(),
        });
    }
    text.parse().map_err(|_| CalcError::Overflow)
}

/// An operand of `width`: it has to be in range, or the question is about another type.
///
/// # Errors
/// [`CalcError::OutOfRange`] naming nothing but the fact, [`CalcError::Parse`].
pub fn operand(width: Width, text: &str) -> Result<i128, CalcError> {
    let value = parse(text)?;
    if width.fits(value) {
        Ok(value)
    } else {
        Err(CalcError::OutOfRange(
            "the operand does not fit the integer type",
        ))
    }
}

/// The arithmetic operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Addition.
    Add,
    /// Subtraction.
    Sub,
    /// Multiplication.
    Mul,
}

fn exact(op: Op, a: i128, b: i128) -> Result<i128, CalcError> {
    match op {
        Op::Add => a.checked_add(b),
        Op::Sub => a.checked_sub(b),
        Op::Mul => a.checked_mul(b),
    }
    .ok_or(CalcError::Overflow)
}

/// `a op b`, an error when the result does not fit `width`.
///
/// # Errors
/// [`CalcError::Overflow`].
pub fn checked(width: Width, op: Op, a: i128, b: i128) -> Result<i128, CalcError> {
    let result = exact(op, a, b)?;
    if width.fits(result) {
        Ok(result)
    } else {
        Err(CalcError::Overflow)
    }
}

/// `a op b` reduced into `width`.
///
/// Computed with `i128` wrapping operations: the low 64 bits of an `i128` result are the same as
/// those of the exact result, and only they survive the reduction, so even `u64 * u64` (whose exact
/// value does not fit `i128`) is right.
#[must_use]
pub fn wrapping(width: Width, op: Op, a: i128, b: i128) -> i128 {
    width.wrap(match op {
        Op::Add => a.wrapping_add(b),
        Op::Sub => a.wrapping_sub(b),
        Op::Mul => a.wrapping_mul(b),
    })
}

/// `a mod m` in `0..m` (Euclidean: never negative).
///
/// # Errors
/// [`CalcError::OutOfRange`] unless `m > 0`.
pub fn modulo(a: i128, m: i128) -> Result<i128, CalcError> {
    if m <= 0 {
        return Err(CalcError::OutOfRange("the modulus must be positive"));
    }
    Ok(a.rem_euclid(m))
}

/// `base^exp mod m` for `exp >= 0` and `0 < m <= 2^63`, by repeated squaring.
///
/// # Errors
/// [`CalcError::OutOfRange`].
pub fn pow_mod(base: i128, exp: i128, m: i128) -> Result<i128, CalcError> {
    if m <= 0 || m > (1i128 << 63) {
        return Err(CalcError::OutOfRange("the modulus must be in 1..=2^63"));
    }
    if exp < 0 {
        return Err(CalcError::OutOfRange("the exponent must not be negative"));
    }
    let (mut result, mut b, mut e) = (1 % m, base.rem_euclid(m), exp);
    while e > 0 {
        if e & 1 == 1 {
            result = result * b % m;
        }
        b = b * b % m;
        e >>= 1;
    }
    Ok(result)
}

fn alignment(align: i128) -> Result<i128, CalcError> {
    if align > 0 && align & (align - 1) == 0 {
        Ok(align)
    } else {
        Err(CalcError::OutOfRange(
            "the alignment must be a power of two",
        ))
    }
}

/// The smallest multiple of `align` that is `>= value` (`value >= 0`), and fits a `u64`.
///
/// # Errors
/// [`CalcError::OutOfRange`], [`CalcError::Overflow`].
pub fn align_up(value: i128, align: i128) -> Result<i128, CalcError> {
    let align = alignment(align)?;
    if value < 0 {
        return Err(CalcError::OutOfRange("the value must not be negative"));
    }
    let up = value.checked_add(align - 1).ok_or(CalcError::Overflow)? & !(align - 1);
    if Width::U64.fits(up) {
        Ok(up)
    } else {
        Err(CalcError::Overflow)
    }
}

/// The largest multiple of `align` that is `<= value` (`value >= 0`).
///
/// # Errors
/// [`CalcError::OutOfRange`].
pub fn align_down(value: i128, align: i128) -> Result<i128, CalcError> {
    let align = alignment(align)?;
    if value < 0 {
        return Err(CalcError::OutOfRange("the value must not be negative"));
    }
    Ok(value & !(align - 1))
}
