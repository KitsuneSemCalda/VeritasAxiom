//! Lexer and parser for the clause syntax.

use crate::{Atom, InferError, Literal, Rule, Term, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Ident(String),
    Var(String),
    Int(i64),
    Str(String),
    Not,
    LParen,
    RParen,
    Comma,
    Dot,
    Implies,
}

struct Lexed {
    token: Token,
    line: usize,
}

fn syntax(line: usize, message: impl Into<String>) -> InferError {
    InferError::Syntax {
        line,
        message: message.into(),
    }
}

fn lex(source: &str) -> Result<Vec<Lexed>, InferError> {
    let chars: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut line = 1;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\n' => {
                line += 1;
                i += 1;
            }
            c if c.is_whitespace() => i += 1,
            '%' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '(' | ')' | ',' | '.' => {
                let token = match c {
                    '(' => Token::LParen,
                    ')' => Token::RParen,
                    ',' => Token::Comma,
                    _ => Token::Dot,
                };
                tokens.push(Lexed { token, line });
                i += 1;
            }
            ':' if chars.get(i + 1) == Some(&'-') => {
                tokens.push(Lexed {
                    token: Token::Implies,
                    line,
                });
                i += 2;
            }
            '"' => {
                let start = line;
                let mut text = String::new();
                i += 1;
                loop {
                    match chars.get(i) {
                        None => return Err(syntax(start, "unterminated string")),
                        Some('"') => break,
                        Some('\\') => {
                            i += 1;
                            match chars.get(i) {
                                Some('n') => text.push('\n'),
                                Some('"') => text.push('"'),
                                Some('\\') => text.push('\\'),
                                // The other escapes `Value`'s `Display` (Rust's `{:?}`) can emit,
                                // so rendered rules parse back to the same rules.
                                Some('t') => text.push('\t'),
                                Some('r') => text.push('\r'),
                                Some('0') => text.push('\0'),
                                Some('u') => {
                                    let (ch, next) =
                                        unicode_escape(&chars, i + 1).ok_or_else(|| {
                                            syntax(line, "bad \\u{...} escape in string")
                                        })?;
                                    text.push(ch);
                                    i = next;
                                }
                                _ => return Err(syntax(line, "unknown escape in string")),
                            }
                        }
                        Some(&ch) => {
                            if ch == '\n' {
                                line += 1;
                            }
                            text.push(ch);
                        }
                    }
                    i += 1;
                }
                i += 1;
                tokens.push(Lexed {
                    token: Token::Str(text),
                    line: start,
                });
            }
            c if c.is_ascii_digit()
                || (c == '-' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) =>
            {
                let start = i;
                i += 1;
                while chars.get(i).is_some_and(char::is_ascii_digit) {
                    i += 1;
                }
                let text: String = chars[start..i].iter().collect();
                let value = text
                    .parse::<i64>()
                    .map_err(|_| syntax(line, format!("integer {text} is out of range")))?;
                tokens.push(Lexed {
                    token: Token::Int(value),
                    line,
                });
            }
            c if c.is_alphabetic() || c == '_' => {
                let start = i;
                while chars
                    .get(i)
                    .is_some_and(|ch| ch.is_alphanumeric() || *ch == '_')
                {
                    i += 1;
                }
                let text: String = chars[start..i].iter().collect();
                let token = if text == "not" {
                    Token::Not
                } else if c.is_uppercase() || c == '_' {
                    Token::Var(text)
                } else {
                    Token::Ident(text)
                };
                tokens.push(Lexed { token, line });
            }
            other => return Err(syntax(line, format!("unexpected character `{other}`"))),
        }
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Lexed>,
    pos: usize,
    anonymous: usize,
    last_line: usize,
}

impl Parser {
    fn new(source: &str) -> Result<Self, InferError> {
        let tokens = lex(source)?;
        let last_line = tokens.last().map_or(1, |t| t.line);
        Ok(Self {
            tokens,
            pos: 0,
            anonymous: 0,
            last_line,
        })
    }

    fn line(&self) -> usize {
        self.tokens.get(self.pos).map_or(self.last_line, |t| t.line)
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos).map(|t| &t.token)
    }

    fn eat(&mut self, token: &Token) -> bool {
        if self.peek() == Some(token) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, token: &Token, what: &str) -> Result<(), InferError> {
        if self.eat(token) {
            Ok(())
        } else {
            Err(syntax(self.line(), format!("expected {what}")))
        }
    }

    fn term(&mut self) -> Result<Term, InferError> {
        let line = self.line();
        let token = self
            .peek()
            .cloned()
            .ok_or_else(|| syntax(line, "expected a term"))?;
        self.pos += 1;
        Ok(match token {
            Token::Ident(name) => Term::Const(Value::Sym(name)),
            Token::Int(n) => Term::Const(Value::Int(n)),
            Token::Str(s) => Term::Const(Value::Str(s)),
            Token::Var(name) if name == "_" => {
                self.anonymous += 1;
                Term::Var(format!("_#{}", self.anonymous))
            }
            Token::Var(name) => Term::Var(name),
            _ => return Err(syntax(line, "expected a term")),
        })
    }

    fn atom(&mut self) -> Result<Atom, InferError> {
        let line = self.line();
        let Some(Token::Ident(pred)) = self.peek().cloned() else {
            return Err(syntax(line, "expected a predicate name"));
        };
        self.pos += 1;
        let mut args = Vec::new();
        if self.eat(&Token::LParen) {
            loop {
                args.push(self.term()?);
                if !self.eat(&Token::Comma) {
                    break;
                }
            }
            self.expect(&Token::RParen, "`)`")?;
        }
        Ok(Atom { pred, args })
    }

    fn rule(&mut self) -> Result<Rule, InferError> {
        let head = self.atom()?;
        let mut body = Vec::new();
        if self.eat(&Token::Implies) {
            loop {
                let negated = self.eat(&Token::Not);
                body.push(Literal {
                    atom: self.atom()?,
                    negated,
                });
                if !self.eat(&Token::Comma) {
                    break;
                }
            }
        }
        self.expect(&Token::Dot, "`.` at the end of the clause")?;
        Ok(Rule { head, body })
    }
}

pub(crate) fn parse_program(source: &str) -> Result<Vec<Rule>, InferError> {
    let mut parser = Parser::new(source)?;
    let mut rules = Vec::new();
    while parser.peek().is_some() {
        rules.push(parser.rule()?);
    }
    Ok(rules)
}

/// Parse a single atom, with an optional trailing `.`, for [`crate::Model::query`].
///
/// # Errors
/// [`InferError::Syntax`] when `source` is not exactly one atom.
pub fn parse_query_atom(source: &str) -> Result<Atom, InferError> {
    let mut parser = Parser::new(source)?;
    let atom = parser.atom()?;
    parser.eat(&Token::Dot);
    if parser.peek().is_some() {
        return Err(syntax(parser.line(), "expected a single atom"));
    }
    Ok(atom)
}

/// Parse `{hex}` at `at` (just after `\u`): the character and the index of its closing brace.
fn unicode_escape(chars: &[char], at: usize) -> Option<(char, usize)> {
    if chars.get(at) != Some(&'{') {
        return None;
    }
    let mut value: u32 = 0;
    let mut digits = 0;
    let mut i = at + 1;
    while let Some(c) = chars.get(i) {
        if *c == '}' {
            return (digits > 0)
                .then_some(())
                .and(char::from_u32(value))
                .map(|ch| (ch, i));
        }
        digits += 1;
        if digits > 6 {
            return None;
        }
        value = value * 16 + c.to_digit(16)?;
        i += 1;
    }
    None
}
