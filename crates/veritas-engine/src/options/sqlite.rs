//! `sqlite3` as a read-only program: only a read-only database, one `SELECT` made of known
//! words and functions, or one of a few schema dot-commands.
//!
//! The same command line reads or writes depending on its SQL, and the shell can run programs
//! (`.shell`) and write files (`.output`, `writefile()`, which works even on a read-only
//! database). So nothing here is a denylist: every word outside a quoted string must be on a list,
//! and anything unknown makes the caller treat the command as unknown, which asks.

/// Flags that only change how rows are printed.
const FORMAT_FLAGS: &[&str] = &[
    "-json",
    "-csv",
    "-header",
    "-noheader",
    "-column",
    "-line",
    "-list",
    "-markdown",
    "-table",
    "-box",
    "-html",
    "-quote",
    "-tabs",
    "-ascii",
    "-batch",
];

/// Schema dot-commands: no shell, no file. Each may take one plain name.
const DOT_COMMANDS: &[&str] = &[
    ".tables",
    ".schema",
    ".indexes",
    ".databases",
    ".fullschema",
];

/// Functions that compute on their arguments and touch nothing else. `writefile`, `readfile`,
/// `edit`, `load_extension` and `fts3_tokenizer` are deliberately absent.
const FUNCTIONS: &[&str] = &[
    "count",
    "sum",
    "total",
    "min",
    "max",
    "avg",
    "abs",
    "round",
    "length",
    "lower",
    "upper",
    "substr",
    "substring",
    "instr",
    "replace",
    "trim",
    "ltrim",
    "rtrim",
    "coalesce",
    "ifnull",
    "nullif",
    "typeof",
    "quote",
    "hex",
    "date",
    "time",
    "datetime",
    "julianday",
    "strftime",
    "cast",
    "in",
    "exists",
    "like",
    "glob",
    "group_concat",
    "iif",
    "printf",
    "format",
];

/// Words of the SELECT grammar that may be followed by a parenthesis without being a call.
const KEYWORDS: &[&str] = &[
    "select", "from", "where", "and", "or", "not", "on", "when", "then", "else", "having", "by",
    "union", "all", "distinct", "join", "values", "as", "case", "between", "limit", "offset",
];

/// Whether `args` of `sqlite3` open a database read-only and run one thing that cannot write or
/// run a program.
pub(super) fn accepts(args: &[&str]) -> bool {
    let mut readonly = false;
    let mut at = 0;
    while let Some(&word) = args.get(at) {
        if word == "-readonly" {
            readonly = true;
        } else if !FORMAT_FLAGS.contains(&word) {
            break;
        }
        at += 1;
    }
    // `.schema t` unquoted arrives as two words; quoted, as one.
    let (database, statement) = match &args[at..] {
        [database, statement] => (database, (*statement).to_owned()),
        [database, command, name] if command.starts_with('.') => {
            (database, format!("{command} {name}"))
        }
        _ => return false,
    };
    readonly && plain_database(database) && (dot_command(&statement) || select(&statement))
}

/// A path or `:memory:`; a `file:` URI can carry `mode=rwc`, and a dash is an option.
fn plain_database(word: &str) -> bool {
    !word.is_empty()
        && !word.starts_with(['-', '.'])
        && !word.to_ascii_lowercase().starts_with("file:")
        && !word.chars().any(char::is_control)
}

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '%')
}

fn dot_command(statement: &str) -> bool {
    let mut words = statement.split(' ');
    let Some(command) = words.next() else {
        return false;
    };
    DOT_COMMANDS.contains(&command)
        && words.clone().count() <= 1
        && words.all(|name| !name.is_empty() && name.chars().all(name_char))
}

/// One `SELECT` statement, an optional final `;`, nothing outside quotes but words, numbers and
/// plain operators, and every word followed by `(` a listed function.
fn select(statement: &str) -> bool {
    if statement.chars().any(char::is_control) {
        return false;
    }
    let statement = statement.trim();
    let statement = statement.strip_suffix(';').unwrap_or(statement);
    let bytes: Vec<char> = statement.chars().collect();
    let mut at = 0;
    let mut first = true;
    while at < bytes.len() {
        let c = bytes[at];
        match c {
            ' ' => at += 1,
            // A quoted string or identifier ends at its closing quote; a doubled quote is data.
            '\'' | '"' | '`' => {
                at += 1;
                loop {
                    match bytes.get(at) {
                        None => return false,
                        Some(&q) if q == c => {
                            at += 1;
                            if bytes.get(at) == Some(&c) {
                                at += 1;
                            } else {
                                break;
                            }
                        }
                        Some(_) => at += 1,
                    }
                }
                first = false;
            }
            '[' => match bytes[at..].iter().position(|&q| q == ']') {
                Some(end) => {
                    at += end + 1;
                    first = false;
                }
                None => return false,
            },
            c if c.is_ascii_alphabetic() || c == '_' => {
                let start = at;
                while bytes.get(at).is_some_and(|&c| name_char(c) && c != '%') {
                    at += 1;
                }
                let word: String = bytes[start..at].iter().collect::<String>().to_lowercase();
                if first && word != "select" {
                    return false;
                }
                first = false;
                let next = bytes[at..].iter().find(|&&c| c != ' ');
                if next == Some(&'(')
                    && !FUNCTIONS.contains(&word.as_str())
                    && !KEYWORDS.contains(&word.as_str())
                {
                    return false;
                }
            }
            c if c.is_ascii_digit() => {
                if first {
                    return false;
                }
                while bytes
                    .get(at)
                    .is_some_and(|&c| c.is_ascii_alphanumeric() || c == '.')
                {
                    at += 1;
                }
            }
            // Comments (`--`, `/*`) can hide a second statement from this reading.
            '-' if bytes.get(at + 1) == Some(&'-') => return false,
            '/' if bytes.get(at + 1) == Some(&'*') => return false,
            '=' | '<' | '>' | '!' | ',' | '.' | '*' | '(' | ')' | '+' | '-' | '/' | '%' | '|' => {
                if first {
                    return false;
                }
                at += 1;
            }
            _ => return false,
        }
    }
    !first
}
