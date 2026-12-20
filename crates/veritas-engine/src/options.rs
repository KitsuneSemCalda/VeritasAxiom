//! Argument allowlists for commands the lists call read-only but that can write files or run
//! code through an option: `sort -o`, `sort --compress-program`, `uniq IN OUT`, `sed 's/x/y/e'`,
//! `sed 'w file'`, `rg --pre`, `tree -o`.
//!
//! A denylist of those options does not hold: GNU `getopt_long` accepts any unambiguous prefix
//! (`sort --outp=f` writes `f`), and every new release can add one. So each program here has a
//! list of the options known to be harmless, matched as whole tokens; anything else makes the
//! caller treat the command as unknown, which asks. Programs without an entry are not checked.

/// The options of one program.
struct Spec {
    /// Single-letter flags without a value; they may be clustered (`-nr`).
    flags: &'static str,
    /// Long flags without a value, exactly as written.
    long: &'static [&'static str],
    /// Single-letter options that take a value, attached (`-k2`) or as the next word.
    valued: &'static str,
    /// Long options that take a value (`--key=2` or `--key 2`).
    valued_long: &'static [&'static str],
}

const SORT: Spec = Spec {
    flags: "nrufbdihVscCgMRz",
    long: &[
        "--numeric-sort",
        "--reverse",
        "--unique",
        "--ignore-case",
        "--human-numeric-sort",
        "--version-sort",
        "--stable",
        "--zero-terminated",
        "--ignore-leading-blanks",
        "--dictionary-order",
        "--general-numeric-sort",
        "--month-sort",
    ],
    valued: "kt",
    valued_long: &["--key", "--field-separator"],
};

const UNIQ: Spec = Spec {
    flags: "cdDiuz",
    long: &[
        "--count",
        "--repeated",
        "--ignore-case",
        "--unique",
        "--zero-terminated",
    ],
    valued: "fsw",
    valued_long: &["--skip-fields", "--skip-chars", "--check-chars"],
};

const SED: Spec = Spec {
    flags: "nEri",
    long: &["--quiet", "--silent", "--regexp-extended", "--in-place"],
    valued: "",
    valued_long: &[],
};

const RG: Spec = Spec {
    flags: "nNisSwFvcloLHIhuUa",
    long: &[
        "--hidden",
        "--no-ignore",
        "--files",
        "--heading",
        "--no-heading",
        "--line-number",
        "--no-line-number",
        "--ignore-case",
        "--case-sensitive",
        "--smart-case",
        "--word-regexp",
        "--fixed-strings",
        "--invert-match",
        "--count",
        "--files-with-matches",
        "--files-without-match",
        "--only-matching",
        "--with-filename",
        "--no-filename",
        "--no-messages",
        "--column",
    ],
    valued: "egtTABCmdf",
    valued_long: &[
        "--regexp",
        "--glob",
        "--type",
        "--type-not",
        "--after-context",
        "--before-context",
        "--context",
        "--max-count",
        "--max-depth",
        "--file",
    ],
};

const TREE: Spec = Spec {
    flags: "adfiFshN",
    long: &["--dirsfirst", "--noreport"],
    valued: "LIP",
    valued_long: &[],
};

/// Whether `args` of `program` (a key of the command list, such as `sort`) use only options that
/// neither write a file nor run a program. Programs without an allowlist are accepted here.
pub(crate) fn accepts(program: &str, args: &[&str]) -> bool {
    let spec = match program {
        "sort" => &SORT,
        "uniq" => &UNIQ,
        "sed" => &SED,
        "rg" => &RG,
        "tree" => &TREE,
        "sqlite3" => return sqlite::accepts(args),
        _ => return true,
    };
    let Some(operands) = operands(spec, args) else {
        return false;
    };
    match program {
        // `uniq INPUT OUTPUT` writes OUTPUT. BSD and macOS `uniq` stop reading options at the
        // first operand, so in `uniq in.txt -u` the `-u` is the OUTPUT and the file is created
        // (GNU permutes and reads a flag). The operand is accepted only as the last word.
        "uniq" => match operands.as_slice() {
            [] => true,
            [only] => args.last() == Some(only),
            _ => false,
        },
        // The first operand is the script; only two plain shapes are known to be harmless.
        "sed" => operands.first().is_some_and(|script| sed_script(script)),
        _ => true,
    }
}

/// The words that are not options, or `None` when an option is not on the list.
fn operands<'a>(spec: &Spec, args: &[&'a str]) -> Option<Vec<&'a str>> {
    let mut operands = Vec::new();
    let mut words = args.iter().copied();
    while let Some(word) = words.next() {
        if word == "--" {
            return None;
        }
        if let Some(long) = word.strip_prefix("--") {
            let (name, attached) = match long.split_once('=') {
                Some((name, _)) => (name, true),
                None => (long, false),
            };
            let name = format!("--{name}");
            if !attached && spec.long.contains(&name.as_str()) {
                continue;
            }
            if spec.valued_long.contains(&name.as_str()) {
                if !attached {
                    words.next()?;
                }
                continue;
            }
            return None;
        }
        match word.strip_prefix('-').filter(|rest| !rest.is_empty()) {
            None => operands.push(word),
            Some(cluster) => {
                for (at, letter) in cluster.char_indices() {
                    if spec.flags.contains(letter) {
                        continue;
                    }
                    if !spec.valued.contains(letter) {
                        return None;
                    }
                    // The rest of the word is the value, or the next word is.
                    if cluster[at + letter.len_utf8()..].is_empty() {
                        words.next()?;
                    }
                    break;
                }
            }
        }
    }
    Some(operands)
}

/// `Np`, `N,Mp`, `N,$p`, `$p`, or one `s/a/b/` with flags from `gIi`, where neither part has a
/// backslash, a `;`, a brace or a line break: no `e`, `w` or `r`, and no second command.
fn sed_script(script: &str) -> bool {
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some(range) = script.strip_suffix('p') {
        return match range.split_once(',') {
            None => range == "$" || number(range),
            Some((from, to)) => number(from) && (to == "$" || number(to)),
        };
    }
    let plain = |s: &str| !s.chars().any(|c| c.is_control() || "\\;{}".contains(c));
    let parts: Vec<&str> = script.split('/').collect();
    matches!(parts.as_slice(), ["s", pattern, replacement, flags]
        if !pattern.is_empty()
            && plain(pattern)
            && plain(replacement)
            && flags.chars().all(|c| matches!(c, 'g' | 'I' | 'i')))
}

mod sqlite;

#[cfg(test)]
mod tests;
