//! What the operator is asked about most, as a report to read.
//!
//! Every time the hook asks about a program the constitution's lists do not cover, the *shape* of
//! the invocation is counted: the program, a subcommand its profile knows, and the names of the
//! flags. Arguments and flag values are never recorded, since a command line carries secrets
//! (`--token=...`, `-pPASSWORD`, a path, a key). The counts are of questions asked, not of
//! approvals: the hook cannot tell what was answered. Nothing here is read by a decision; the
//! report is a list of candidates for the operator, who edits the constitution or does not.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::capability::Profile;

const FILE: &str = "invocations.json";
/// Most shapes kept. A full file still counts the shapes it has.
const SHAPES_LIMIT: usize = 2000;
/// Longest shape kept, and most flags in one.
const SHAPE_BYTES: usize = 160;
const FLAGS_LIMIT: usize = 8;
const FILE_LIMIT: u64 = 2 * 1024 * 1024;
/// How many times a shape must be asked before it is a candidate.
pub const MIN_COUNT: u64 = 3;

/// How often one shape was asked about, and when (seconds since the epoch).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Tally {
    /// Times the hook asked about it.
    pub count: u64,
    /// First time.
    pub first: u64,
    /// Last time.
    pub last: u64,
}

#[derive(Serialize, Deserialize, Default)]
struct Book {
    version: u32,
    shapes: BTreeMap<String, Tally>,
}

fn plain(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= 32
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Whether a word that starts with `-` is only a flag's name. `--long` is. `-x` is. `-pSECRET` is
/// not: a short option with letters after it is a cluster (`-la`) or a value glued on, and the two
/// cannot be told apart, so it is dropped.
fn flag_name(word: &str) -> bool {
    word.starts_with("--") && word.len() > 2 || word.len() == 2 && word != "--"
}

/// The shape of one command, from its words: `program [subcommand] [--flag ...]`. Positional
/// words are dropped unless the profile lists them as a subcommand; a flag keeps its name and
/// loses anything after `=`; a word that is not a plain name is dropped. `None` when the program
/// itself is not a plain name.
#[must_use]
pub fn shape(words: &[String], profile: Option<&Profile>) -> Option<String> {
    let (program, rest) = words.split_first()?;
    if !plain(program) || program.starts_with('-') {
        return None;
    }
    let mut out = vec![program.clone()];
    let subcommand = rest
        .iter()
        .find(|w| !w.starts_with('-'))
        .filter(|w| profile.is_some_and(|p| p.subcommands.iter().any(|s| s == *w)));
    out.extend(subcommand.cloned());
    let mut flags: Vec<String> = rest
        .iter()
        .filter(|w| w.starts_with('-'))
        .map(|w| w.split_once('=').map_or(w.as_str(), |(name, _)| name))
        .filter(|name| plain(name) && flag_name(name))
        .map(str::to_owned)
        .collect();
    flags.sort();
    flags.dedup();
    out.extend(flags.into_iter().take(FLAGS_LIMIT));
    let text = out.join(" ");
    (text.len() <= SHAPE_BYTES).then_some(text)
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn read(dir: &Path) -> Book {
    let path = dir.join(FILE);
    let Ok(meta) = std::fs::metadata(&path) else {
        return Book::default();
    };
    if meta.len() > FILE_LIMIT {
        return Book::default();
    }
    let Some(book) = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Book>(&bytes).ok())
    else {
        return Book::default();
    };
    if book.version != 1 {
        return Book::default();
    }
    book
}

/// Count one question about `shape`. Best effort: a failure here must never change what the hook
/// answers, so it is reported to the caller and the caller ignores it.
///
/// # Errors
/// When the state directory or the file cannot be used.
pub fn record(dir: &Path, shape: &str) -> Result<(), String> {
    let io = |what: &str, e: std::io::Error| format!("{what}: {e}");
    std::fs::create_dir_all(dir).map_err(|e| io("state directory", e))?;
    let lock = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(dir.join("invocations.lock"))
        .map_err(|e| io("lock file", e))?;
    lock.lock().map_err(|e| io("lock", e))?;
    let mut book = read(dir);
    book.version = 1;
    let at = now();
    if let Some(tally) = book.shapes.get_mut(shape) {
        tally.count = tally.count.saturating_add(1);
        tally.last = at;
    } else if book.shapes.len() < SHAPES_LIMIT {
        book.shapes.insert(
            shape.to_owned(),
            Tally {
                count: 1,
                first: at,
                last: at,
            },
        );
    }
    let text = serde_json::to_string(&book).map_err(|e| e.to_string())?;
    let temp = dir.join("invocations.tmp");
    std::fs::write(&temp, text).map_err(|e| io("write", e))?;
    std::fs::rename(&temp, dir.join(FILE)).map_err(|e| io("rename", e))
}

/// The shapes asked at least [`MIN_COUNT`] times, most asked first.
#[must_use]
pub fn candidates(dir: &Path) -> Vec<(String, Tally)> {
    let mut list: Vec<(String, Tally)> = read(dir)
        .shapes
        .into_iter()
        .filter(|(_, tally)| tally.count >= MIN_COUNT)
        .collect();
    list.sort_by(|a, b| b.1.count.cmp(&a.1.count).then_with(|| a.0.cmp(&b.0)));
    list
}
