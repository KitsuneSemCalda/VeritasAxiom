//! A conservative splitter for shell command lines.
//!
//! It exists so a hook can look at each simple command of `a && b | c > f`. It does not try to be
//! a shell: whatever it does not fully understand (command substitution, here-documents,
//! subshells, unbalanced quotes) is an error, and the caller treats an error as "unknown".

/// One simple command: its words with quotes removed, and what it redirects to or from.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Simple {
    /// The program and its arguments.
    pub words: Vec<String>,
    /// Files written by redirections (`> f`, `>> f`, `&> f`), never `/dev/null` or a fd copy.
    pub writes: Vec<String>,
    /// Files read by redirections (`< f`).
    pub reads: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Pending {
    Read,
    Write,
    /// `>&x`: a file when `x` is a name, a descriptor copy when it is a number or `-`.
    WriteOrCopy,
}

struct Builder {
    out: Vec<Simple>,
    simple: Simple,
    word: String,
    has_word: bool,
    /// The word is a Windows path (`C:\x`, `\\?\C:\x`, `\\host\share`): its backslashes are
    /// separators, not escapes, so the protected-path check sees the name that will be written.
    windows_path: bool,
    pending: Option<Pending>,
}

impl Builder {
    fn new() -> Self {
        Self {
            out: Vec::new(),
            simple: Simple::default(),
            word: String::new(),
            has_word: false,
            windows_path: false,
            pending: None,
        }
    }

    fn flush_word(&mut self) {
        self.windows_path = false;
        if !self.has_word {
            return;
        }
        let word = std::mem::take(&mut self.word);
        self.has_word = false;
        match self.pending.take() {
            None => self.simple.words.push(word),
            Some(Pending::Read) => self.simple.reads.push(word),
            Some(Pending::Write) => push_write(&mut self.simple, word),
            Some(Pending::WriteOrCopy) => {
                if word != "-" && !word.chars().all(|c| c.is_ascii_digit()) {
                    push_write(&mut self.simple, word);
                }
            }
        }
    }

    fn end_command(&mut self) -> Result<(), &'static str> {
        self.flush_word();
        if self.pending.is_some() {
            return Err("a redirection has no target");
        }
        let simple = std::mem::take(&mut self.simple);
        if !(simple.words.is_empty() && simple.writes.is_empty() && simple.reads.is_empty()) {
            self.out.push(simple);
        }
        Ok(())
    }

    /// A redirection starts: a word made only of digits just before it names a descriptor.
    fn start_redirect(&mut self, pending: Pending) -> Result<(), &'static str> {
        if self.pending.is_some() {
            return Err("two redirections in a row");
        }
        if self.has_word && self.word.chars().all(|c| c.is_ascii_digit()) {
            self.word.clear();
            self.has_word = false;
        } else {
            self.flush_word();
        }
        self.pending = Some(pending);
        Ok(())
    }
}

fn push_write(simple: &mut Simple, target: String) {
    if target != "/dev/null" {
        simple.writes.push(target);
    }
}

/// `C:` and nothing else: the start of a drive-letter path.
fn is_drive(word: &str) -> bool {
    matches!(word.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic())
}

/// Split `command` into simple commands.
///
/// # Errors
/// A static description of what the splitter will not interpret.
pub(crate) fn split(command: &str) -> Result<Vec<Simple>, &'static str> {
    let mut b = Builder::new();
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() != Some(&'\n')
                && (b.windows_path
                    || (!b.has_word && chars.peek() == Some(&'\\'))
                    || is_drive(&b.word)) =>
            {
                b.windows_path = true;
                b.word.push('\\');
                b.has_word = true;
            }
            '\\' => match chars.next() {
                Some('\n') => {}
                Some(next) => {
                    b.word.push(next);
                    b.has_word = true;
                }
                None => return Err("a trailing backslash"),
            },
            '\'' => {
                b.has_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(inner) => b.word.push(inner),
                        None => return Err("an unbalanced quote"),
                    }
                }
            }
            '"' => {
                b.has_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('`') => return Err("command substitution"),
                        Some('$') if chars.peek() == Some(&'(') => {
                            return Err("command substitution");
                        }
                        Some('\\')
                            if chars.peek() != Some(&'\n')
                                && (b.windows_path
                                    || (b.word.is_empty() && chars.peek() == Some(&'\\'))
                                    || is_drive(&b.word)) =>
                        {
                            b.windows_path = true;
                            b.word.push('\\');
                        }
                        Some('\\') => match chars.next() {
                            Some(escaped @ ('"' | '\\' | '$' | '`')) => b.word.push(escaped),
                            Some('\n') => {}
                            Some(other) => {
                                b.word.push('\\');
                                b.word.push(other);
                            }
                            None => return Err("an unbalanced quote"),
                        },
                        Some(inner) => b.word.push(inner),
                        None => return Err("an unbalanced quote"),
                    }
                }
            }
            '`' => return Err("command substitution"),
            '$' => {
                if chars.peek() == Some(&'(') {
                    return Err("command substitution");
                }
                b.word.push('$');
                b.has_word = true;
            }
            // A group runs the same commands, so each is classified on its own. `$(`, `<(` and
            // `>(` never get here: they are refused where they start.
            '(' | ')' => b.end_command()?,
            ' ' | '\t' | '\r' => b.flush_word(),
            '\n' | ';' => b.end_command()?,
            '|' => {
                if matches!(chars.peek(), Some('|' | '&')) {
                    chars.next();
                }
                b.end_command()?;
            }
            '&' => match chars.peek() {
                Some('&') => {
                    chars.next();
                    b.end_command()?;
                }
                Some('>') => {
                    chars.next();
                    if chars.peek() == Some(&'>') {
                        chars.next();
                    }
                    b.start_redirect(Pending::Write)?;
                }
                _ => b.end_command()?,
            },
            '<' => match chars.peek() {
                Some('<') => return Err("a here-document"),
                Some('(') => return Err("process substitution"),
                _ => b.start_redirect(Pending::Read)?,
            },
            '>' => match chars.peek() {
                Some('(') => return Err("process substitution"),
                Some('>' | '|') => {
                    chars.next();
                    b.start_redirect(Pending::Write)?;
                }
                Some('&') => {
                    chars.next();
                    b.start_redirect(Pending::WriteOrCopy)?;
                }
                _ => b.start_redirect(Pending::Write)?,
            },
            '#' if !b.has_word => {
                for skipped in chars.by_ref() {
                    if skipped == '\n' {
                        b.end_command()?;
                        break;
                    }
                }
            }
            other => {
                b.word.push(other);
                b.has_word = true;
            }
        }
    }
    b.end_command()?;
    Ok(b.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(command: &str) -> Vec<Vec<String>> {
        split(command)
            .unwrap()
            .into_iter()
            .map(|simple| simple.words)
            .collect()
    }

    fn assert_words(command: &str, expected: &[&[&str]]) {
        let want: Vec<Vec<String>> = expected
            .iter()
            .map(|simple| simple.iter().map(ToString::to_string).collect())
            .collect();
        assert_eq!(words(command), want, "{command:?}");
    }

    #[test]
    fn windows_paths_keep_their_backslashes() {
        assert_words(
            r"sed -i s/a/b/ \\?\D:\a\b\COMMANDS.md",
            &[&["sed", "-i", "s/a/b/", r"\\?\D:\a\b\COMMANDS.md"]],
        );
        assert_words(r"rm D:\a\b.md", &[&["rm", r"D:\a\b.md"]]);
        assert_words(r"rm \\host\share\x", &[&["rm", r"\\host\share\x"]]);
        assert_words(
            r#"sed -i x "\\?\D:\a\C.md""#,
            &[&["sed", "-i", "x", r"\\?\D:\a\C.md"]],
        );
        assert_words(r#"rm "D:\a\b.md""#, &[&["rm", r"D:\a\b.md"]]);
        // Anywhere else a backslash still escapes.
        assert_words(r#"echo "a\"b""#, &[&["echo", "a\"b"]]);
        assert_words(r"echo a\ b", &[&["echo", "a b"]]);
        assert_words(r"echo \$x", &[&["echo", "$x"]]);
    }

    #[test]
    fn splits_on_every_separator() {
        assert_words(
            "a 1 && b 2 || c; d | e & f\ng",
            &[
                &["a", "1"],
                &["b", "2"],
                &["c"],
                &["d"],
                &["e"],
                &["f"],
                &["g"],
            ],
        );
        assert_words("a |& b", &[&["a"], &["b"]]);
        assert_words("", &[]);
        assert_words(";;  ;", &[]);
    }

    #[test]
    fn quotes_group_words_and_hide_separators() {
        assert_words(
            r#"echo "a && b" 'c; d' e\ f"#,
            &[&["echo", "a && b", "c; d", "e f"]],
        );
        assert_words(r#"echo "" x"#, &[&["echo", "", "x"]]);
        assert_words(r#"echo "say \"hi\"""#, &[&["echo", "say \"hi\""]]);
        assert_words("echo a\\\nb", &[&["echo", "ab"]]);
        assert_words("echo a # rm -rf /\nls", &[&["echo", "a"], &["ls"]]);
        assert_words("echo a#b", &[&["echo", "a#b"]]);
    }

    #[test]
    fn redirections_are_writes_and_reads() {
        let s = &split("cat a > out.txt 2>&1 < in.txt").unwrap()[0];
        assert_eq!(s.words, ["cat", "a"]);
        assert_eq!(s.writes, ["out.txt"]);
        assert_eq!(s.reads, ["in.txt"]);
        let s = &split("cmd >> log 2> err &> all >| forced").unwrap()[0];
        assert_eq!(s.writes, ["log", "err", "all", "forced"]);
        // Output thrown away or a descriptor copy writes nothing.
        let s = &split("cmd > /dev/null 2>/dev/null 2>&1 >&2 >&-").unwrap()[0];
        assert!(s.writes.is_empty(), "{s:?}");
        // `>&name` is a file.
        assert_eq!(split("cmd >&out").unwrap()[0].writes, ["out"]);
        // A redirect with no program is still a write.
        let only = split("> f").unwrap();
        assert!(only[0].words.is_empty());
        assert_eq!(only[0].writes, ["f"]);
        // Digits that are part of a word are not a descriptor.
        assert_words("echo 2 > f", &[&["echo", "2"]]);
    }

    #[test]
    fn what_it_cannot_follow_is_an_error() {
        for command in [
            "echo $(rm -rf /)",
            "echo `id`",
            "echo \"$(id)\"",
            "echo \"`id`\"",
            "cat <<EOF\nx\nEOF",
            "cat <<< hi",
            "diff <(a) <(b)",
            "tee >(cat)",
            "echo 'unterminated",
            "echo \"unterminated",
            "echo trailing\\",
            "cmd >",
            "cmd > ; ls",
            "cmd > > f",
            "echo $((1+2))",
        ] {
            assert!(split(command).is_err(), "{command:?} must be refused");
        }
    }

    #[test]
    fn a_group_is_flattened_into_its_commands() {
        assert_words(
            "(cd x && ls) || echo no",
            &[&["cd", "x"], &["ls"], &["echo", "no"]],
        );
        assert_words("(rm -rf x)", &[&["rm", "-rf", "x"]]);
        assert_words("((a))", &[&["a"]]);
        assert_words("a; (b; (c))", &[&["a"], &["b"], &["c"]]);
        // A redirection after a group still counts as a write.
        assert_eq!(split("(ls) > out").unwrap().last().unwrap().writes, ["out"]);
    }

    #[test]
    fn variables_and_globs_are_plain_words() {
        assert_words("ls $HOME/*.rs ${X}", &[&["ls", "$HOME/*.rs", "${X}"]]);
    }
}
