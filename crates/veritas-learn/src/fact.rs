//! A ground atom in one canonical spelling, and the labels that travel with examples.

use std::fmt::Write as _;

use veritas_infer::{Atom, Term, Value, parse_query_atom};

use crate::error::LearnError;

/// Longest canonical fact, in bytes.
pub const MAX_FACT_BYTES: usize = 512;
/// Longest label, in characters. The same bound `veritas-infer` puts on the source of a task fact.
pub const MAX_LABEL_CHARS: usize = 64;

/// A ground atom such as `parent(alice, bob)`, with its canonical text.
///
/// It is built only by parsing: a variable, a second atom, a trailing clause or a string the
/// canonical form cannot spell is refused here, so nothing downstream splices free text into a
/// program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    atom: Atom,
    text: String,
}

impl Fact {
    /// Parse one ground atom, with or without a trailing `.`.
    ///
    /// # Errors
    /// [`LearnError::BadFact`] for anything that is not exactly one ground atom,
    /// [`LearnError::TooLarge`] over [`MAX_FACT_BYTES`].
    pub fn parse(input: &str) -> Result<Self, LearnError> {
        let bad = |reason: &str| LearnError::BadFact {
            text: input.chars().take(80).collect(),
            reason: reason.to_owned(),
        };
        if input.len() > MAX_FACT_BYTES {
            return Err(LearnError::TooLarge {
                what: "a fact",
                limit: MAX_FACT_BYTES,
            });
        }
        let atom = parse_query_atom(input).map_err(|error| bad(&error.to_string()))?;
        if atom.args.iter().any(|term| matches!(term, Term::Var(_))) {
            return Err(bad("it has a variable"));
        }
        let text = render_atom(&atom).ok_or_else(|| bad("a string has a control character"))?;
        if text.len() > MAX_FACT_BYTES {
            return Err(LearnError::TooLarge {
                what: "a fact",
                limit: MAX_FACT_BYTES,
            });
        }
        // The canonical text is what gets hashed and later parsed into programs: it must mean the
        // same atom.
        match parse_query_atom(&text) {
            Ok(back) if back == atom => Ok(Self { atom, text }),
            _ => Err(bad("it does not survive being written out")),
        }
    }

    /// The canonical text, `pred(arg, ...)`, without a trailing `.`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The atom, for building programs.
    #[must_use]
    pub fn atom(&self) -> &Atom {
        &self.atom
    }

    /// The predicate name.
    #[must_use]
    pub fn pred(&self) -> &str {
        &self.atom.pred
    }
}

/// `pred(a, b)`, strings escaped the way the parser reads them. `None` when a string holds a
/// control character other than a newline, which the parser has no escape for. An anonymous
/// variable (`_#n` after parsing) is written `_` again.
pub(crate) fn render_atom(atom: &Atom) -> Option<String> {
    let mut out = atom.pred.clone();
    if atom.args.is_empty() {
        return Some(out);
    }
    out.push('(');
    for (i, term) in atom.args.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        match term {
            Term::Const(Value::Sym(s)) => out.push_str(s),
            Term::Const(Value::Int(n)) => {
                let _ = write!(out, "{n}");
            }
            Term::Const(Value::Str(s)) => {
                out.push('"');
                for c in s.chars() {
                    match c {
                        '"' => out.push_str("\\\""),
                        '\\' => out.push_str("\\\\"),
                        '\n' => out.push_str("\\n"),
                        c if c.is_control() => return None,
                        c => out.push(c),
                    }
                }
                out.push('"');
            }
            Term::Var(name) if name.starts_with("_#") => out.push('_'),
            Term::Var(name) => out.push_str(name),
        }
    }
    out.push(')');
    Some(out)
}

/// A short label: an example id or the source of a claim. The library cannot verify it; it is kept
/// so a report can say which claim came from where, and is never used to weigh an example.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Label(String);

impl Label {
    /// Check and wrap a label.
    ///
    /// # Errors
    /// [`LearnError::BadLabel`] when it is empty or blank, over [`MAX_LABEL_CHARS`] characters, or
    /// holds a control character.
    pub fn new(what: &'static str, text: &str) -> Result<Self, LearnError> {
        if text.trim().is_empty()
            || text.chars().count() > MAX_LABEL_CHARS
            || text.chars().any(char::is_control)
        {
            return Err(LearnError::BadLabel {
                what,
                max: MAX_LABEL_CHARS,
            });
        }
        Ok(Self(text.to_owned()))
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
