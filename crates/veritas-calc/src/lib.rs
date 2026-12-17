//! Pure, deterministic calculations for rules that must not be left to a language model:
//! exact decimal arithmetic, money in a named currency, calendar dates and aggregates.
//!
//! No IO, no clock, no floating point, no locale, no time zones. Every operation either returns
//! an exact result or an error; nothing wraps, saturates or rounds unless the caller asks for a
//! rounding mode. Every operation is bounded by the size of its input (lists and business-day
//! counts have explicit caps), so no step budget is needed until an expression language exists.
//!
//! [`call`] is the string-in, string-out entry point used by the MCP tool.

mod date;
mod decimal;
mod dispatch;
mod money;

pub use date::{Date, Weekday};
pub use decimal::{Decimal, MAX_SCALE, Rounding};
pub use dispatch::{FUNCTIONS, call};
pub use money::{Currency, Money};

use thiserror::Error;

/// Why a calculation was refused.
#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum CalcError {
    /// An argument is not valid text for its type.
    #[error("cannot parse {what}: {text:?}")]
    Parse {
        /// The type being parsed.
        what: &'static str,
        /// The offending text.
        text: String,
    },
    /// The exact result does not fit.
    #[error("arithmetic overflow")]
    Overflow,
    /// Division by zero.
    #[error("division by zero")]
    DivisionByZero,
    /// A result would need more than [`MAX_SCALE`] decimal places; round an operand first.
    #[error("result would need more than {MAX_SCALE} decimal places")]
    ScaleTooLarge,
    /// Two money values with different currencies.
    #[error("currency mismatch: {0} and {1}")]
    CurrencyMismatch(String, String),
    /// An argument is outside its allowed range.
    #[error("{0}")]
    OutOfRange(&'static str),
    /// Wrong number of arguments.
    #[error("{function} takes {expected} arguments")]
    Arity {
        /// Function name.
        function: String,
        /// Description of the expected count.
        expected: &'static str,
    },
    /// No such function.
    #[error("unknown function {0:?}")]
    UnknownFunction(String),
}
