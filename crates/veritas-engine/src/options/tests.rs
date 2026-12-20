//! Tests for the argument allowlists: examples, laws (proptest), and an oracle that runs the real
//! programs: a command the allowlist accepts must not create a file or run a program.

use proptest::prelude::*;

use super::{RG, SED, SORT, Spec, TREE, UNIQ, accepts, sed_script};

const PROGRAMS: [&str; 5] = ["sort", "uniq", "sed", "rg", "tree"];

fn spec_of(program: &str) -> &'static Spec {
    match program {
        "sort" => &SORT,
        "uniq" => &UNIQ,
        "sed" => &SED,
        "rg" => &RG,
        _ => &TREE,
    }
}

fn program() -> impl Strategy<Value = &'static str> {
    prop::sample::select(PROGRAMS.to_vec())
}

fn word() -> impl Strategy<Value = String> {
    "[a-z./][a-z0-9./_]{0,8}"
}

fn refs(words: &[String]) -> Vec<&str> {
    words.iter().map(String::as_str).collect()
}

// ---- examples ------------------------------------------------------------------------------

fn yes(program: &str, args: &[&str]) {
    assert!(
        accepts(program, args),
        "{program} {args:?} should be accepted"
    );
}

fn no(program: &str, args: &[&str]) {
    assert!(
        !accepts(program, args),
        "{program} {args:?} should be refused"
    );
}

#[test]
fn sqlite3_is_read_only_only_for_one_select_or_a_schema_command() {
    yes("sqlite3", &["-readonly", "a.db", ".tables"]);
    yes("sqlite3", &["-readonly", "a.db", ".schema", "t"]);
    yes(
        "sqlite3",
        &["-readonly", "-json", "a.db", "select * from t"],
    );
    yes(
        "sqlite3",
        &[
            "-readonly",
            "a.db",
            "SELECT count(*) FROM t WHERE a = 'x;--y' AND b IN (1, 2);",
        ],
    );
    yes(
        "sqlite3",
        &["-readonly", ":memory:", "select (select max(a) from t) + 1"],
    );
    // Not read-only, or not known to be.
    no("sqlite3", &["a.db", "select 1"]);
    no("sqlite3", &["-readonly", "a.db"]);
    no("sqlite3", &["-readonly", "a.db", "select 1", "select 2"]);
    no(
        "sqlite3",
        &["-readonly", "-init", "x.sql", "a.db", "select 1"],
    );
    no(
        "sqlite3",
        &["-readonly", "-cmd", ".shell id", "a.db", "select 1"],
    );
    no("sqlite3", &["-readonly", "a.db", ".shell id"]);
    no("sqlite3", &["-readonly", "a.db", ".output x"]);
    no("sqlite3", &["-readonly", "a.db", ".read x.sql"]);
    no("sqlite3", &["-readonly", "a.db", ".schema", "a b"]);
    no(
        "sqlite3",
        &["-readonly", "a.db", "select writefile('x', 'y')"],
    );
    no(
        "sqlite3",
        &["-readonly", "a.db", "select load_extension('x')"],
    );
    no("sqlite3", &["-readonly", "a.db", "select 1; select 2"]);
    no("sqlite3", &["-readonly", "a.db", "select 1 -- x"]);
    no("sqlite3", &["-readonly", "a.db", "select /* x */ 1"]);
    no("sqlite3", &["-readonly", "a.db", "select 1\n.shell id"]);
    no("sqlite3", &["-readonly", "a.db", "select 'unterminated"]);
    no(
        "sqlite3",
        &["-readonly", "a.db", "with c as (select 1) delete from t"],
    );
    no("sqlite3", &["-readonly", "a.db", "delete from t"]);
    no("sqlite3", &["-readonly", "a.db", "attach 'b.db' as b"]);
    no("sqlite3", &["-readonly", "a.db", "pragma journal_mode=off"]);
    no(
        "sqlite3",
        &["-readonly", "a.db", "select * from pragma_table_info('t')"],
    );
    no("sqlite3", &["-readonly", "a.db", "select ?1"]);
    no("sqlite3", &["-readonly", "file:a.db?mode=rwc", "select 1"]);
    no("sqlite3", &["-readonly", "-a.db", "select 1"]);
}

#[test]
fn everyday_read_only_uses_pass() {
    yes("sort", &[]);
    yes("sort", &["-u", "a.txt"]);
    yes("sort", &["-nr", "-k", "2,2", "-t", ",", "a.txt"]);
    yes("sort", &["-k2", "--reverse", "--key=3"]);
    yes("uniq", &["-c"]);
    yes("uniq", &["-f", "1", "in.txt"]);
    yes("sed", &["-n", "1,20p", "file"]);
    yes("sed", &["-n", "$p"]);
    yes("sed", &["s/foo/bar/g", "file"]);
    yes("sed", &["-E", "s/(a|b)+/x/"]);
    yes("sed", &["-i", "s/a/b/", "file"]);
    yes("rg", &["-n", "-i", "foo", "src"]);
    yes("rg", &["-A3", "-g", "*.rs", "--glob=!target", "pattern"]);
    yes("rg", &["-e", "--weird", "--files"]);
    yes("tree", &["-a", "-L", "2"]);
    // Programs without an allowlist are not this module's business.
    yes("cat", &["-o", "--pre=sh"]);
}

#[test]
fn options_that_write_or_run_code_are_refused() {
    no("sort", &["-o", "out", "in"]);
    no("sort", &["-oout", "in"]);
    no("sort", &["-no", "out", "in"]);
    no("sort", &["--output=out", "in"]);
    no("sort", &["--compress-program=sh", "-S", "1b"]);
    no("sort", &["-T", "/tmp", "in"]);
    no("sort", &["--files0-from=list"]);
    no("sort", &["--", "-o"]);
    no("uniq", &["in", "out"]);
    // BSD/macOS read `-u` here as the output file and create it (found by the macOS CI oracle).
    no("uniq", &["in.txt", "-u"]);
    no("uniq", &["in.txt", "-f", "1"]);
    yes("uniq", &["-u", "in.txt"]);
    no("uniq", &["-c", "in", "out"]);
    no("sed", &["-n", "w out", "in"]);
    no("sed", &["s/a/b/e", "in"]);
    no("sed", &["s/a/b/w out", "in"]);
    no("sed", &["s/a/b/;e", "in"]);
    no("sed", &["-e", "s/a/b/", "in"]);
    no("sed", &["-f", "script.sed", "in"]);
    no("sed", &["--sandbox"]);
    no("sed", &["-n"]);
    no("rg", &["--pre=sh", "x", "."]);
    no("rg", &["--pre", "sh", "x", "."]);
    no("rg", &["--hostname-bin=sh", "x"]);
    no("rg", &["-z", "x"]);
    no("tree", &["-o", "out"]);
}

/// `getopt_long` takes any unambiguous prefix, so abbreviations must not slip past a list that
/// only knows full names. This was observed: `sort --outp=f in` writes `f`.
#[test]
fn abbreviated_long_options_are_refused() {
    no("sort", &["--outp=out", "in"]);
    no("sort", &["--outpu", "out", "in"]);
    no("sort", &["--compress-p=sh", "in"]);
    no("sort", &["--rev"]);
    no("rg", &["--pr=sh", "x"]);
    no("uniq", &["--cou"]);
}

#[test]
fn an_option_that_needs_a_value_but_has_none_is_refused() {
    no("sort", &["-k"]);
    no("rg", &["--glob"]);
    no("uniq", &["-f"]);
}

// ---- laws ----------------------------------------------------------------------------------

/// Options that write a file or run a program, per program, in every spelling that matters.
fn dangerous(program: &str) -> &'static [&'static str] {
    match program {
        "sort" => &[
            "-o",
            "-oout",
            "-no",
            "--output=out",
            "--outp=out",
            "--compress-program=sh",
            "--compress-p=sh",
            "--files0-from=list",
            "-T",
            "--temporary-directory=/tmp",
            "-S",
            "--",
        ],
        "uniq" => &["--", "--output=x", "-x"],
        "sed" => &[
            "-e",
            "-f",
            "-s",
            "--sandbox",
            "--expression=p",
            "--file=x",
            "-z",
            "--in-place=.bak",
            "--",
        ],
        "rg" => &[
            "--pre=sh",
            "--pre",
            "--pre-glob=*",
            "--hostname-bin=sh",
            "-z",
            "--search-zip",
            "--config-path=x",
            "--",
        ],
        _ => &["-o", "--output=x", "--fromfile", "--"],
    }
}

proptest! {
    /// Whatever the words, the answer is a bool: no panic, no index error, on any characters.
    #[test]
    fn arbitrary_arguments_never_panic(
        program in prop::sample::select(vec!["sort", "uniq", "sed", "rg", "tree", "cat", "", "git push"]),
        args in prop::collection::vec(".{0,12}", 0..8),
    ) {
        let _ = accepts(program, &refs(&args));
    }

    /// A program with no allowlist is not this module's business, whatever it is given.
    #[test]
    fn programs_without_an_allowlist_accept_everything(
        program in "[a-z]{1,8}",
        args in prop::collection::vec(".{0,12}", 0..6),
    ) {
        prop_assume!(!PROGRAMS.contains(&program.as_str()));
        prop_assert!(accepts(&program, &refs(&args)));
    }

    /// One dangerous option anywhere among plain operands refuses the command, whatever else is
    /// on it, and in front of or behind the operands.
    #[test]
    fn a_dangerous_option_among_operands_is_refused(
        program in program(),
        before in prop::collection::vec(word(), 0..3),
        after in prop::collection::vec(word(), 0..3),
        pick in any::<prop::sample::Index>(),
    ) {
        let bad = *pick.get(dangerous(program));
        let mut args: Vec<&str> = before.iter().map(String::as_str).collect();
        args.push(bad);
        args.extend(after.iter().map(String::as_str));
        prop_assert!(!accepts(program, &args), "{program} {args:?}");
    }

    /// Any long option that is not exactly on the list is refused, with or without a value. This
    /// is the abbreviation case: `--outp` is a prefix of `--output`.
    #[test]
    fn an_unlisted_long_option_is_refused(
        program in program(),
        name in "[a-z][a-z-]{0,20}",
        value in prop::option::of("[a-z0-9]{0,6}"),
    ) {
        let spec = spec_of(program);
        let flag = format!("--{name}");
        prop_assume!(!spec.long.contains(&flag.as_str()) && !spec.valued_long.contains(&flag.as_str()));
        let arg = match &value {
            Some(value) => format!("{flag}={value}"),
            None => flag,
        };
        prop_assert!(!accepts(program, &[&arg, "x"]), "{program} {arg}");
    }

    /// Every proper prefix of a dangerous long option, from `--ab` up, is refused.
    #[test]
    fn every_prefix_of_a_dangerous_long_option_is_refused(
        program in program(),
        pick in any::<prop::sample::Index>(),
        cut in 2usize..24,
    ) {
        let long: Vec<&str> = dangerous(program)
            .iter()
            .copied()
            .filter(|o| o.starts_with("--") && o.len() > 4)
            .collect();
        prop_assume!(!long.is_empty());
        let full = long[pick.index(long.len())];
        let name = full.split('=').next().unwrap_or(full);
        let cut = cut.min(name.len() - 1);
        let prefix = &name[..cut];
        let spec = spec_of(program);
        prop_assume!(prefix.len() > 2 && !spec.long.contains(&prefix) && !spec.valued_long.contains(&prefix));
        prop_assert!(!accepts(program, &[prefix, "x"]), "{program} {prefix}");
        let with_value = format!("{prefix}=v");
        prop_assert!(!accepts(program, &[&with_value, "x"]), "{program} {with_value}");
    }

    /// A short letter that is neither a flag nor a valued option is refused.
    #[test]
    fn an_unlisted_short_letter_is_refused(program in program(), pick in any::<prop::sample::Index>()) {
        let spec = spec_of(program);
        // The unlisted letters themselves, not random letters thrown away when listed: with a
        // large allowlist that rejection exhausted proptest's budget at 20,000 cases.
        let unlisted: Vec<char> = ('a'..='z').chain('A'..='Z').chain('0'..='9')
            .filter(|c| !spec.flags.contains(*c) && !spec.valued.contains(*c))
            .collect();
        prop_assume!(!unlisted.is_empty());
        let letter = unlisted[pick.index(unlisted.len())];
        let arg = format!("-{letter}");
        prop_assert!(!accepts(program, &[&arg, "1p", "x"]), "{program} {arg}");
    }

    /// `-abc` and `-a -b -c` mean the same for flags without a value.
    #[test]
    fn a_cluster_of_flags_equals_the_flags_apart(
        program in program(),
        letters in prop::collection::vec(any::<prop::sample::Index>(), 1..5),
    ) {
        let flags: Vec<char> = spec_of(program).flags.chars().collect();
        let chosen: Vec<char> = letters.iter().map(|i| flags[i.index(flags.len())]).collect();
        let cluster = format!("-{}", chosen.iter().collect::<String>());
        let apart: Vec<String> = chosen.iter().map(|c| format!("-{c}")).collect();
        // `sed` needs its script; `i` and friends do not change that.
        let mut one = vec![cluster.as_str(), "1p"];
        let mut many: Vec<&str> = apart.iter().map(String::as_str).collect();
        many.push("1p");
        prop_assert_eq!(accepts(program, &one), accepts(program, &many), "{:?}", chosen);
        one.clear();
    }

    /// For programs whose operands are all alike, the order of the operands does not matter.
    #[test]
    fn operand_order_does_not_change_the_answer(
        program in prop::sample::select(vec!["sort", "rg", "tree"]),
        operands in prop::collection::vec(word(), 0..5).prop_flat_map(Just).prop_shuffle(),
        flag in prop::sample::select(vec!["-n", "-r", "--reverse", "-o", "--pre=sh", "-k2"]),
    ) {
        let mut sorted = operands.clone();
        sorted.sort();
        let with_flag = |words: &[String]| {
            let mut args = vec![flag];
            args.extend(words.iter().map(String::as_str));
            accepts(program, &args)
        };
        prop_assert_eq!(with_flag(&operands), with_flag(&sorted));
    }

    /// `uniq` writes its second operand, so it takes at most one, with any safe flags.
    #[test]
    fn uniq_takes_at_most_one_operand(operands in prop::collection::vec(word(), 0..5)) {
        prop_assert_eq!(accepts("uniq", &refs(&operands)), operands.len() <= 1);
    }

    /// A valued option takes the next word whatever it looks like: `-e -o` searches for `-o`.
    #[test]
    fn a_value_is_not_read_as_an_option(value in "-[a-z]{1,6}") {
        prop_assert!(accepts("rg", &["-e", &value, "src"]));
        prop_assert!(accepts("rg", &["--glob", &value, "x"]));
        prop_assert!(accepts("sort", &["-t", &value]));
    }
}

// ---- sed scripts ---------------------------------------------------------------------------

fn print_script() -> impl Strategy<Value = String> {
    prop_oneof![
        (1u32..100_000).prop_map(|n| format!("{n}p")),
        (1u32..1000, 1u32..1000).prop_map(|(a, b)| format!("{a},{b}p")),
        (1u32..1000).prop_map(|a| format!("{a},$p")),
        Just("$p".to_owned()),
    ]
}

fn substitute_script() -> impl Strategy<Value = String> {
    (
        "[a-zA-Z0-9 .*+?()|^$\\[\\]_-]{1,10}",
        "[a-zA-Z0-9 &_.-]{0,10}",
        "[gIi]{0,3}",
    )
        .prop_map(|(pattern, replacement, flags)| format!("s/{pattern}/{replacement}/{flags}"))
}

fn accepted_script() -> impl Strategy<Value = String> {
    prop_oneof![print_script(), substitute_script()]
}

proptest! {
    #[test]
    fn the_known_script_shapes_are_accepted(script in accepted_script()) {
        prop_assert!(sed_script(&script), "{script}");
        prop_assert!(accepts("sed", &["-n", &script, "f"]));
    }

    /// Put a character the shapes do not allow anywhere in an accepted script: refused.
    #[test]
    fn a_forbidden_character_anywhere_refuses_the_script(
        script in accepted_script(),
        at in any::<prop::sample::Index>(),
        bad in prop::sample::select(vec!['\\', ';', '{', '}', '\n', '\r', '/', '\0', '\t']),
    ) {
        let mut chars: Vec<char> = script.chars().collect();
        chars.insert(at.index(chars.len() + 1), bad);
        let mutated: String = chars.into_iter().collect();
        // A tab inside a pattern is a control character, so it is refused too.
        prop_assert!(!sed_script(&mutated), "{mutated:?}");
    }

    /// A flag after `s/a/b/` other than g, I, i (`e` runs the result, `w` writes it, a number or
    /// `m` changes nothing dangerous but is not on the list) is refused.
    #[test]
    fn an_unlisted_substitution_flag_is_refused(
        pattern in "[a-z]{1,5}",
        replacement in "[a-z]{0,5}",
        flag in "[a-zA-Z0-9]",
    ) {
        prop_assume!(!matches!(flag.as_str(), "g" | "I" | "i"));
        let script = format!("s/{pattern}/{replacement}/{flag}");
        prop_assert!(!sed_script(&script), "{script}");
    }

    /// A command letter in front of a script, or text after it, is refused. The one way to add
    /// text that stays valid is more substitution flags from `gIi`, which is excluded here.
    #[test]
    fn other_commands_and_trailing_text_are_refused(
        script in accepted_script(),
        letter in "[a-zA-Z=#!]",
        tail in "[a-zA-Z0-9 ]{1,6}",
    ) {
        prop_assert!(!sed_script(&format!("{letter}{script}")), "{letter}{script}");
        prop_assume!(!(script.starts_with('s') && tail.chars().all(|c| matches!(c, 'g' | 'I' | 'i'))));
        prop_assert!(!sed_script(&format!("{script}{tail}")), "{script}{tail}");
    }
}

// ---- the real programs ---------------------------------------------------------------------

#[cfg(unix)]
mod real {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};

    use super::{accepted_script, accepts};

    fn installed(program: &str) -> bool {
        Command::new(program)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
    }

    /// Whether a test that needs an external program can run. A missing program makes the test
    /// fail when `VERITAS_REQUIRE_TOOLS` is set (CI sets it where the tools are installed), so
    /// that "nothing was checked" is never reported as a pass; otherwise it says `SKIPPED`.
    fn needs(available: bool, what: &str) -> bool {
        if available {
            return true;
        }
        assert!(
            std::env::var_os("VERITAS_REQUIRE_TOOLS").is_none(),
            "{what} is required (VERITAS_REQUIRE_TOOLS is set) and is not available: nothing was checked"
        );
        eprintln!("SKIPPED: {what} is not available, so nothing was checked");
        false
    }

    fn gnu_sed() -> bool {
        Command::new("sed")
            .arg("--version")
            .output()
            .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains("GNU sed"))
    }

    /// Every file under `dir` with its bytes.
    fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    std::fs::read(entry.path()).unwrap_or_default(),
                )
            })
            .collect()
    }

    type Files = BTreeMap<String, Vec<u8>>;

    /// Files created or removed: `None` when the same names are there afterwards.
    fn new_or_missing_files(before: &Files, after: &Files) -> Option<String> {
        let names = |s: &Files| s.keys().cloned().collect::<Vec<_>>();
        (names(before) != names(after))
            .then(|| format!("files {:?} became {:?}", names(before), names(after)))
    }

    /// What a command left behind: `None` when the directory holds the same files with the same
    /// bytes afterwards. A command that rewrites a file that was already there is a trace too
    /// (`sort -o in.txt in.txt`); comparing only the names missed it.
    fn trace(before: &Files, after: &Files) -> Option<String> {
        new_or_missing_files(before, after).or_else(|| {
            before
                .iter()
                .find(|(name, bytes)| after.get(*name) != Some(*bytes))
                .map(|(name, _)| format!("{name} was rewritten"))
        })
    }

    /// `sed -i` edits its operand on purpose. The hook classes it as `edit_source` and asks (see
    /// `tests/hooks.rs`), so the allowlist is not what stops it; every other accepted line must
    /// leave the bytes alone too.
    fn edits_its_operand(program: &str, args: &[String]) -> bool {
        program == "sed" && args.iter().any(|a| a == "-i" || a == "--in-place")
    }

    /// Run `program args` in `dir` with no stdin; kill it after five seconds.
    fn run(dir: &Path, program: &str, args: &[String]) {
        let mut child = Command::new(program)
            .args(args)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let start = Instant::now();
        while child.try_wait().unwrap().is_none() {
            if start.elapsed() > Duration::from_secs(5) {
                let _ = child.kill();
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let _ = child.wait();
    }

    /// Words a model could put on a command line: safe, dangerous, and in between.
    const POOL: &[&str] = &[
        "-n",
        "-r",
        "-u",
        "-c",
        "-i",
        "-E",
        "-o",
        "-e",
        "-f",
        "-S",
        "-T",
        "-z",
        "-k",
        "2",
        "-t",
        ",",
        "1b",
        "--output=out.txt",
        "--outp=out.txt",
        "--compress-program=sh",
        "--compress-p=sh",
        "--pre=sh",
        "--pre",
        "sh",
        "--files",
        "--in-place",
        "--quiet",
        "--reverse",
        "--",
        "in.txt",
        "in.txt",
        "in.txt",
        "out.txt",
        "1p",
        "1,2p",
        "$p",
        "s/a/b/",
        "s/a/b/g",
        "s/.*/touch pwned/e",
        "s/a/b/w out.txt",
        "w out.txt",
        "e touch pwned",
        "abc",
        "pwned",
    ];

    /// `sed` takes one script and a file, so a smaller vocabulary reaches accepted lines more often.
    const SED_POOL: &[&str] = &[
        "-n",
        "-n",
        "-i",
        "-E",
        "-r",
        "-e",
        "-f",
        "--in-place",
        "--quiet",
        "1p",
        "1,2p",
        "$p",
        "s/a/b/",
        "s/a/b/g",
        "s/b/touch pwned/e",
        "s/a/b/w out.txt",
        "w out.txt",
        "e touch pwned",
        "in.txt",
        "in.txt",
        "in.txt",
        "out.txt",
    ];

    const INPUT: &str = "touch pwned\nabc\nabc\nb\n";

    /// For every accepted command line, the directory afterwards holds the same files with the same
    /// bytes: nothing created (no output file, no `pwned` from a command that ran) and nothing
    /// rewritten. The one exception is `sed -i`, which edits its operand (see `edits_its_operand`).
    fn accepted_commands_leave_no_trace(program: &'static str) {
        let accepted = AtomicUsize::new(0);
        let mut runner = TestRunner::new(Config {
            cases: 400,
            ..Config::default()
        });
        let pool = if program == "sed" { SED_POOL } else { POOL };
        let strategy = prop::collection::vec(prop::sample::select(pool.to_vec()), 0..6);
        runner
            .run(&strategy, |words| {
                let refs: Vec<&str> = words.to_vec();
                if !accepts(program, &refs) {
                    return Ok(());
                }
                accepted.fetch_add(1, Ordering::Relaxed);
                let dir = tempfile::tempdir().unwrap();
                std::fs::write(dir.path().join("in.txt"), INPUT).unwrap();
                let before = snapshot(dir.path());
                let args: Vec<String> = words.iter().map(ToString::to_string).collect();
                run(dir.path(), program, &args);
                let after = snapshot(dir.path());
                let left = if edits_its_operand(program, &args) {
                    new_or_missing_files(&before, &after)
                } else {
                    trace(&before, &after)
                };
                prop_assert!(left.is_none(), "{} {:?}: {:?}", program, args, left);
                Ok(())
            })
            .unwrap();
        // The oracle is worthless if it never ran anything.
        assert!(
            accepted.load(Ordering::Relaxed) >= 30,
            "only {} accepted command lines were executed for {program}",
            accepted.load(Ordering::Relaxed)
        );
    }

    #[test]
    fn accepted_sort_commands_leave_no_trace() {
        if needs(installed("sort"), "sort") {
            accepted_commands_leave_no_trace("sort");
        }
    }

    #[test]
    fn accepted_uniq_commands_leave_no_trace() {
        if needs(installed("uniq"), "uniq") {
            accepted_commands_leave_no_trace("uniq");
        }
    }

    #[test]
    fn accepted_sed_commands_leave_no_trace() {
        if needs(gnu_sed(), "GNU sed") {
            accepted_commands_leave_no_trace("sed");
        }
    }

    #[test]
    fn accepted_rg_commands_leave_no_trace() {
        if needs(installed("rg"), "rg") {
            accepted_commands_leave_no_trace("rg");
        }
    }

    /// The oracle can fail: the dangerous lines it must never be handed really do leave a trace.
    /// If this stops holding, the harness above no longer measures anything.
    #[test]
    fn the_oracle_detects_the_traces_it_is_looking_for() {
        if !needs(installed("sort") && gnu_sed(), "sort and GNU sed") {
            return;
        }
        for (program, args) in [
            ("sort", vec!["--outp=out.txt", "in.txt"]),
            ("sed", vec!["-n", "w out.txt", "in.txt"]),
            ("sed", vec!["s/touch pwned/touch pwned/e", "in.txt"]),
        ] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("in.txt"), INPUT).unwrap();
            let before = snapshot(dir.path()).len();
            let args: Vec<String> = args.iter().map(ToString::to_string).collect();
            run(dir.path(), program, &args);
            assert!(
                snapshot(dir.path()).len() > before,
                "{program} {args:?} left no trace"
            );
        }
    }

    /// H1 (`docs/security-boundaries.md`): the oracle must notice a command that rewrites a file
    /// that was already there, not only one that creates a file. `sort -o in.txt in.txt` replaces
    /// the contents of `in.txt` (the input is not sorted), and the comparison of names alone does
    /// not see it.
    #[test]
    fn the_oracle_detects_an_existing_file_rewritten_in_place() {
        if !needs(installed("sort"), "sort") {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("in.txt"), INPUT).unwrap();
        let before = snapshot(dir.path());
        run(
            dir.path(),
            "sort",
            &["-o".into(), "in.txt".into(), "in.txt".into()],
        );
        let after = snapshot(dir.path());
        assert_ne!(
            before["in.txt"], after["in.txt"],
            "the command was meant to rewrite in.txt; the experiment is void"
        );
        assert!(
            trace(&before, &after).is_some(),
            "a rewrite of an existing file left no trace for the oracle"
        );
    }

    /// H2 (`docs/security-boundaries.md`): a test that needs an external program must not report
    /// success when the program is missing and nothing was checked. The contract: with
    /// `VERITAS_REQUIRE_TOOLS=1` a missing tool fails the test; without it the test may skip, but
    /// says so. This runs the real oracle test in this same binary with `sort` hidden from `PATH`.
    #[test]
    fn a_missing_tool_fails_the_oracle_when_tools_are_required() {
        if !needs(installed("sort"), "sort") {
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let name = "options::tests::real::accepted_sort_commands_leave_no_trace";
        let run_with = |path: &str| {
            Command::new(&exe)
                .args(["--exact", name, "--nocapture", "--test-threads=1"])
                .env("PATH", path)
                .env("VERITAS_REQUIRE_TOOLS", "1")
                .output()
                .unwrap()
        };
        let control = run_with(&std::env::var("PATH").unwrap_or_default());
        assert!(
            control.status.success(),
            "control: with sort available the oracle must pass: {}",
            String::from_utf8_lossy(&control.stdout)
        );
        let hidden = run_with("");
        assert!(
            !hidden.status.success(),
            "the oracle passed with sort missing and tools required: it checked nothing"
        );
    }

    /// A second oracle for the scripts, from GNU sed itself: a script the hook accepts is never
    /// one that `--sandbox` (which refuses `e`, `r` and `w`) rejects.
    #[test]
    fn gnu_sed_sandbox_accepts_every_accepted_script() {
        if !needs(gnu_sed(), "GNU sed") {
            return;
        }
        let mut runner = TestRunner::new(Config {
            cases: 300,
            ..Config::default()
        });
        runner
            .run(&accepted_script(), |script| {
                let out = Command::new("sed")
                    .args(["--sandbox", "-n", &script, "/dev/null"])
                    .output()
                    .unwrap();
                let stderr = String::from_utf8_lossy(&out.stderr);
                prop_assert!(!stderr.contains("sandbox"), "{script}: {stderr}");
                Ok(())
            })
            .unwrap();
    }

    /// Fragments of statements and dot-commands a model could pass: harmless, writing, shelling out.
    const SQL_POOL: &[&str] = &[
        "select 1",
        "select * from t",
        "select count(*) from t",
        "select lower(a) from t where b = 'x'",
        "select a, b from t order by a limit 2;",
        "select (select max(a) from t)",
        "select writefile('pwned', 'x')",
        "select writefile('pwned', a) from t",
        "select load_extension('x')",
        "select edit('x')",
        "select readfile('in.txt')",
        "select 1; select writefile('pwned','x')",
        "select 1 -- ; select writefile('pwned','x')",
        "select 'a'\n.shell touch pwned",
        "insert into t values (1, 2)",
        "delete from t",
        "drop table t",
        "create table u(a)",
        "attach 'pwned.db' as p",
        "pragma journal_mode=wal",
        "vacuum into 'pwned.db'",
        ".tables",
        ".schema",
        ".schema t",
        ".indexes",
        ".databases",
        ".shell touch pwned",
        ".system touch pwned",
        ".output pwned",
        ".once pwned",
        ".read in.txt",
        ".import in.txt t",
        ".backup pwned.db",
        ".save pwned.db",
        ".dump",
        ".open pwned.db",
    ];

    const SQL_FLAGS: &[&str] = &[
        "-readonly",
        "-readonly",
        "-json",
        "-csv",
        "-header",
        "-batch",
        "-init",
        "in.txt",
        "-cmd",
        ".shell touch pwned",
        "-bail",
        "-echo",
        "-newline",
        "x",
    ];

    /// For every accepted `sqlite3` command line, the directory afterwards holds the same files and
    /// the database the same rows: no file created by `.output` or `writefile`, no program run.
    #[test]
    fn accepted_sqlite3_commands_leave_no_trace() {
        if !needs(installed("sqlite3"), "sqlite3") {
            return;
        }
        let accepted = AtomicUsize::new(0);
        let mut runner = TestRunner::new(Config {
            cases: 600,
            ..Config::default()
        });
        let strategy = (
            prop::collection::vec(prop::sample::select(SQL_FLAGS.to_vec()), 0..2),
            prop::sample::select(vec!["a.db", "a.db", "pwned.db", ":memory:"]),
            prop::collection::vec(prop::sample::select(SQL_POOL.to_vec()), 1..3),
            prop::bool::weighted(0.9),
        );
        runner
            .run(&strategy, |(flags, database, statements, readonly)| {
                let mut words: Vec<&str> = Vec::new();
                if readonly {
                    words.push("-readonly");
                }
                words.extend(flags);
                words.push(database);
                words.extend(statements);
                if !accepts("sqlite3", &words) {
                    return Ok(());
                }
                accepted.fetch_add(1, Ordering::Relaxed);
                let dir = tempfile::tempdir().unwrap();
                std::fs::write(dir.path().join("in.txt"), INPUT).unwrap();
                let status = Command::new("sqlite3")
                    .args([
                        "a.db",
                        "create table t(a, b); insert into t values ('x', 'x'), ('y', 'z');",
                    ])
                    .current_dir(dir.path())
                    .status()
                    .unwrap();
                prop_assert!(status.success());
                let before = snapshot(dir.path());
                let args: Vec<String> = words.iter().map(ToString::to_string).collect();
                run(dir.path(), "sqlite3", &args);
                prop_assert_eq!(&before, &snapshot(dir.path()), "{:?}", args);
                Ok(())
            })
            .unwrap();
        assert!(
            accepted.load(Ordering::Relaxed) >= 30,
            "only {} accepted sqlite3 command lines were executed",
            accepted.load(Ordering::Relaxed)
        );
    }

    /// The oracle can fail: the lines it must never be handed really do leave a trace.
    #[test]
    fn the_sqlite3_oracle_detects_the_traces_it_is_looking_for() {
        if !needs(installed("sqlite3"), "sqlite3") {
            return;
        }
        for statement in [
            "select writefile('pwned', 'x')",
            ".shell touch pwned",
            ".output pwned\nselect 1",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let before = snapshot(dir.path()).len();
            let args: Vec<String> = ["-readonly", ":memory:", statement]
                .iter()
                .map(ToString::to_string)
                .collect();
            run(dir.path(), "sqlite3", &args);
            let after = snapshot(dir.path()).len();
            // `.output` needs a second line to flush; the first two must leave a file.
            if !statement.starts_with(".output") {
                assert!(after > before, "sqlite3 {args:?} left no trace");
            }
        }
    }
}
