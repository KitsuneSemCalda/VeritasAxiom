//! The two shapes of name the engine accepts, in one place.
//!
//! A [`Symbol`] is a lowercase word that can stand in a Datalog atom without carrying syntax into
//! it: axes, states, origins, kinds, actions, measurement names. A [`Label`] is any text that
//! names an entity or an evidence id: wider, but never empty, long, or holding a control
//! character. A skill name is a different domain (a directory name, `-` allowed) and keeps its
//! own check in `skills.rs`.

use std::fmt;
use std::str::FromStr;

/// Longest [`Symbol`].
pub const SYMBOL_MAX: usize = 64;
/// Longest [`Label`].
pub const LABEL_MAX: usize = 128;

/// Whether `text` is a symbol: `[a-z][a-z0-9_]*`, at most [`SYMBOL_MAX`] bytes.
#[must_use]
pub fn is_symbol(text: &str) -> bool {
    text.len() <= SYMBOL_MAX
        && text.starts_with(|c: char| c.is_ascii_lowercase())
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Whether `text` is a label: not empty, at most [`LABEL_MAX`] bytes, no control character.
#[must_use]
pub fn is_label(text: &str) -> bool {
    !text.is_empty() && text.len() <= LABEL_MAX && !text.chars().any(char::is_control)
}

/// Why a name was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    /// Not a lowercase word of letters, digits and `_` (at most 64).
    #[error("not a symbol: a lowercase name of letters, digits and `_`, at most {SYMBOL_MAX}")]
    Symbol,
    /// Empty, too long or with a control character.
    #[error("not a label: not empty, at most {LABEL_MAX} bytes, no control character")]
    Label,
}

macro_rules! name_type {
    ($(#[$doc:meta])* $name:ident, $check:ident, $error:expr) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            /// The text.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<&str> for $name {
            type Error = NameError;
            fn try_from(text: &str) -> Result<Self, NameError> {
                if $check(text) {
                    Ok(Self(text.to_owned()))
                } else {
                    Err($error)
                }
            }
        }

        impl TryFrom<String> for $name {
            type Error = NameError;
            fn try_from(text: String) -> Result<Self, NameError> {
                if $check(&text) {
                    Ok(Self(text))
                } else {
                    Err($error)
                }
            }
        }

        impl FromStr for $name {
            type Err = NameError;
            fn from_str(text: &str) -> Result<Self, NameError> {
                Self::try_from(text)
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

name_type!(
    /// A lowercase word that is safe to put in a Datalog atom.
    Symbol,
    is_symbol,
    NameError::Symbol
);
name_type!(
    /// The name of an entity or an evidence id.
    Label,
    is_label,
    NameError::Label
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_symbol_is_a_lowercase_word() {
        for ok in ["a", "verified", "step_2", &"a".repeat(SYMBOL_MAX)] {
            assert!(Symbol::try_from(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "A",
            "1a",
            "_a",
            "a-b",
            "a b",
            "a)",
            "é",
            &"a".repeat(SYMBOL_MAX + 1),
        ] {
            assert_eq!(Symbol::try_from(bad), Err(NameError::Symbol), "{bad:?}");
        }
    }

    #[test]
    fn a_label_is_wider_but_has_no_control_characters() {
        for ok in [
            "c1",
            "obs:tests_passed:abc",
            "src/a.rs",
            "é",
            &"x".repeat(LABEL_MAX),
        ] {
            assert!(Label::try_from(ok).is_ok(), "{ok}");
        }
        for bad in ["", "a\nb", "a\u{0}", "\t", &"x".repeat(LABEL_MAX + 1)] {
            assert_eq!(Label::try_from(bad), Err(NameError::Label), "{bad:?}");
        }
    }

    /// Every symbol is a label, and the text is kept as it came.
    #[test]
    fn symbols_are_labels_and_round_trip() {
        for text in ["a", "verification", "x_9"] {
            let symbol: Symbol = text.parse().unwrap();
            assert!(is_label(symbol.as_str()));
            assert_eq!(symbol.to_string(), text);
            assert_eq!(symbol.as_ref(), text);
        }
    }

    /// The checks that were duplicated in three files, kept here as the oracle: the shared ones
    /// accept exactly what they accepted.
    mod same_as_before {
        use super::*;
        use proptest::prelude::*;

        fn old_symbol(text: &str) -> bool {
            !text.is_empty()
                && text.len() <= 64
                && text.starts_with(|c: char| c.is_ascii_lowercase())
                && text
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        }

        fn old_label(text: &str) -> bool {
            !text.is_empty() && text.len() <= 128 && !text.chars().any(char::is_control)
        }

        proptest! {
            #[test]
            fn symbols(text in "[a-z0-9_A-Z \\n:-]{0,70}") {
                prop_assert_eq!(is_symbol(&text), old_symbol(&text));
            }

            #[test]
            fn labels(text in "\\PC{0,3}|[ -~\\t\\n]{0,140}") {
                prop_assert_eq!(is_label(&text), old_label(&text));
            }
        }
    }
}
