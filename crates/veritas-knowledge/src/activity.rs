//! An activity log for the operator: which crate did what, for how long, and how it ended.
//!
//! One file per workspace crate, `<crate>.jsonl`, in a directory the operator provides. The two
//! servers write all of them: they time the library calls at their own boundary, so the pure crates
//! need neither a file nor a clock. The events of one request share an opaque id, which is also on
//! the request's entry in the record of decisions.
//!
//! What a line may hold is closed by type: a crate, an operation, a level, an outcome and a code are
//! enums, the times and the count are numbers and the id is `x` and sixteen hex digits. There is
//! no field for a prompt, an argument, a path, a token, a session or a fact, so none can be logged
//! by mistake, and a line with anything else in it is not read back.
//!
//! Logging never decides anything. Events are held in memory while a request runs and written once
//! it has its answer; a directory that is missing, a link, writable by everyone, locked or full
//! costs the lines and one message on stderr, and never the answer or the exit code.

use std::cell::RefCell;
use std::fs::{File, OpenOptions};
use std::hash::{BuildHasher as _, Hasher as _};
use std::io::{Read as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Where the log lives when the operator names no other directory. It is used only if it already
/// exists: the servers run unprivileged and never create it.
pub const DEFAULT_DIR: &str = "/var/log/VeritasAxiom";
/// Size at which a file is rotated.
pub const ROTATE_BYTES: u64 = 1024 * 1024;
/// Rotated files kept beside the current one (`<crate>.jsonl.1` is the newest).
pub const KEPT: usize = 3;
/// How long a request waits for another process to finish writing before it gives up its lines.
const LOCK_WAIT: Duration = Duration::from_millis(100);
const LINE_LIMIT: usize = 512;

/// A workspace crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[allow(missing_docs)]
pub enum Component {
    VeritasCalc,
    VeritasClassify,
    VeritasConstitution,
    VeritasDocs,
    VeritasEngine,
    VeritasInfer,
    VeritasKnowledge,
    VeritasLearn,
    VeritasLibrary,
    VeritasProof,
}

impl Component {
    /// Every crate, in name order.
    pub const ALL: [Self; 10] = [
        Self::VeritasCalc,
        Self::VeritasClassify,
        Self::VeritasConstitution,
        Self::VeritasDocs,
        Self::VeritasEngine,
        Self::VeritasInfer,
        Self::VeritasKnowledge,
        Self::VeritasLearn,
        Self::VeritasLibrary,
        Self::VeritasProof,
    ];

    /// The crate's name, which is also its file's.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::VeritasCalc => "veritas-calc",
            Self::VeritasClassify => "veritas-classify",
            Self::VeritasConstitution => "veritas-constitution",
            Self::VeritasDocs => "veritas-docs",
            Self::VeritasEngine => "veritas-engine",
            Self::VeritasInfer => "veritas-infer",
            Self::VeritasKnowledge => "veritas-knowledge",
            Self::VeritasLearn => "veritas-learn",
            Self::VeritasLibrary => "veritas-library",
            Self::VeritasProof => "veritas-proof",
        }
    }
}

/// What was done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    /// A server or hook process loading what it needs.
    Start,
    /// A command the operator ran.
    Command,
    /// A hook event: before a tool call.
    HookPreToolUse,
    /// A hook event: after a tool call.
    HookPostToolUse,
    /// A hook event: a prompt was sent.
    HookUserPromptSubmit,
    /// A hook event: the agent wants to stop.
    HookStop,
    /// The `infer` tool.
    Infer,
    /// The `infer_explain` tool.
    InferExplain,
    /// The `route` tool.
    Route,
    /// The `decide` tool, or the decision inside a hook.
    Decide,
    /// The `knowledge` tool.
    Knowledge,
    /// The `calc` tool, or a calculation inside another operation.
    Calc,
    /// Reading the constitution.
    ConstitutionGet,
    /// Verifying the constitution against its manifest.
    ConstitutionLoad,
    /// Checking a directory tree for links. Timed with the call that contains it.
    TreeCheck,
    /// A confined write. Timed with the call that contains it.
    ConfinedWrite,
    /// Opening the library.
    LibraryOpen,
    /// Searching the library.
    LibraryQuery,
    /// Reading a library entry.
    SkillGet,
    /// Proposing a library entry.
    LibraryWrite,
    /// Solving rules.
    Solve,
    /// Explaining a fact.
    Explain,
    /// Checking a proof.
    Verify,
    /// Classifying a text.
    Classify,
    /// Searching for rules.
    Learn,
}

/// How it ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// It gave its answer.
    Ok,
    /// The input was refused.
    Refused,
    /// It failed.
    Error,
}

/// Why it did not end well.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// The caller's input.
    InvalidInput,
    /// Something this server was not started with.
    NotConfigured,
    /// The constitution, its manifest or its rules.
    Integrity,
    /// The proof was refused.
    ProofRejected,
    /// A failure of the server.
    Internal,
    /// It never reached its end.
    Incomplete,
}

/// How much attention a line asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Nothing to look at.
    Info,
    /// A refusal.
    Warn,
    /// A failure.
    Error,
}

/// One line. Calls of one request that share crate, operation and ending are one line with a count
/// and the sum of their durations, so a request writes a bounded number of lines however often it
/// calls a library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    /// Milliseconds since the epoch, when the first of the calls began.
    pub at: u64,
    /// Level, from the outcome.
    pub level: Level,
    /// The crate.
    #[serde(rename = "crate")]
    pub component: Component,
    /// The operation.
    pub operation: Operation,
    /// Microseconds, summed over `calls`.
    pub duration_us: u64,
    /// How many calls.
    pub calls: u32,
    /// How they ended.
    pub outcome: Outcome,
    /// Why, unless they ended well.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<Code>,
    /// The request's opaque id.
    pub id: String,
}

/// Whether `id` has the only shape an id may have.
#[must_use]
pub fn id_ok(id: &str) -> bool {
    id.len() == 17
        && id.starts_with('x')
        && id[1..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn new_id() -> String {
    // The keys of `RandomState` are random per thread and step on every use: opaque, and derived
    // from nothing about the request.
    let mut hasher = std::hash::RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.write_u64(now_ms());
    format!("x{:016x}", hasher.finish())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn micros(d: Duration) -> u64 {
    u64::try_from(d.as_micros()).unwrap_or(u64::MAX)
}

struct Open {
    id: String,
    events: Vec<Event>,
}

thread_local! {
    static CURRENT: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// The id of the request running on this thread, if one is.
#[must_use]
pub fn current_id() -> Option<String> {
    CURRENT.with_borrow(|c| c.as_ref().map(|o| o.id.clone()))
}

/// Give the running request the id its decision is recorded under. Anything that is not shaped like
/// an id is ignored.
pub fn adopt_id(id: &str) {
    if id_ok(id) {
        CURRENT.with_borrow_mut(|c| {
            if let Some(open) = c {
                id.clone_into(&mut open.id);
            }
        });
    }
}

fn add(
    at: u64,
    spent: Duration,
    component: Component,
    operation: Operation,
    end: Result<(), (Outcome, Code)>,
) {
    let (outcome, code) = match end {
        Ok(()) => (Outcome::Ok, None),
        Err((outcome, code)) => (outcome, Some(code)),
    };
    CURRENT.with_borrow_mut(|c| {
        let Some(open) = c else { return };
        if let Some(same) = open.events.iter_mut().find(|e| {
            (e.component, e.operation, e.outcome, e.code) == (component, operation, outcome, code)
        }) {
            same.calls = same.calls.saturating_add(1);
            same.duration_us = same.duration_us.saturating_add(micros(spent));
            return;
        }
        open.events.push(Event {
            at,
            level: match outcome {
                Outcome::Ok => Level::Info,
                Outcome::Refused => Level::Warn,
                Outcome::Error => Level::Error,
            },
            component,
            operation,
            duration_us: micros(spent),
            calls: 1,
            outcome,
            code,
            id: String::new(),
        });
    });
}

/// Time one library call inside the running request. Outside a request, or with logging off, it is
/// the call and nothing else. An error is logged as `refused` with [`Code::InvalidInput`] and as an
/// `error` with any other code; `on_error` chooses the code, and nothing else of the error is kept.
///
/// # Errors
/// Whatever `f` returns.
pub fn call<T, E>(
    component: Component,
    operation: Operation,
    on_error: impl FnOnce(&E) -> Code,
    f: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    let (at, started) = (now_ms(), Instant::now());
    let result = f();
    let end = result.as_ref().map(|_| ()).map_err(|e| ending(on_error(e)));
    add(at, started.elapsed(), component, operation, end);
    result
}

/// As [`call`], for one that cannot fail.
pub fn time<T>(component: Component, operation: Operation, f: impl FnOnce() -> T) -> T {
    let (at, started) = (now_ms(), Instant::now());
    let result = f();
    add(at, started.elapsed(), component, operation, Ok(()));
    result
}

/// Log a call that happened inside another library and so could not be timed on its own: it gets the
/// time since `started`, which is that of the call that contained it.
pub fn note(component: Component, operation: Operation, started: Instant, end: Result<(), Code>) {
    let spent = started.elapsed();
    let at = now_ms().saturating_sub(u64::try_from(spent.as_millis()).unwrap_or(u64::MAX));
    add(at, spent, component, operation, end.map_err(ending));
}

fn ending(code: Code) -> (Outcome, Code) {
    let outcome = if code == Code::InvalidInput {
        Outcome::Refused
    } else {
        Outcome::Error
    };
    (outcome, code)
}

/// A request being logged on this thread. Dropped without [`Request::finish`], it is written as an
/// error that never reached its end.
#[derive(Debug)]
pub struct Request {
    log: Option<Log>,
    component: Component,
    operation: Operation,
    at: u64,
    started: Instant,
    outer: bool,
    done: bool,
    // The events are in this thread's local storage.
    _here: std::marker::PhantomData<*const ()>,
}

impl Request {
    /// Begin a request. Inside another one (the engine serving a tool of the knowledge server) it
    /// becomes one more event of that one.
    #[must_use]
    pub fn begin(log: Option<&Log>, component: Component, operation: Operation) -> Self {
        let outer = CURRENT.with_borrow_mut(|c| {
            let outer = c.is_none();
            if outer {
                *c = Some(Open {
                    id: new_id(),
                    events: Vec::new(),
                });
            }
            outer
        });
        Self {
            log: log.cloned(),
            component,
            operation,
            at: now_ms(),
            started: Instant::now(),
            outer,
            done: false,
            _here: std::marker::PhantomData,
        }
    }

    /// End it, with the code of what went wrong if something did.
    pub fn finish(mut self, end: Result<(), Code>) {
        self.close(end.map_err(ending));
    }

    fn close(&mut self, end: Result<(), (Outcome, Code)>) {
        if std::mem::replace(&mut self.done, true) {
            return;
        }
        add(
            self.at,
            self.started.elapsed(),
            self.component,
            self.operation,
            end,
        );
        if !self.outer {
            return;
        }
        let Some(open) = CURRENT.with_borrow_mut(Option::take) else {
            return;
        };
        if let Some(log) = &self.log {
            log.write(&open.id, open.events);
        }
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        self.close(Err((Outcome::Error, Code::Incomplete)));
    }
}

/// The directory the log is written to.
#[derive(Debug, Clone)]
pub struct Log {
    dir: PathBuf,
}

impl Log {
    /// Log to `dir`. Nothing is created or checked until there is something to write.
    #[must_use]
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// The directory.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The default directory, when the operator has provided it.
    #[must_use]
    pub fn default_dir() -> Option<Self> {
        let dir = Path::new(DEFAULT_DIR);
        std::fs::symlink_metadata(dir)
            .is_ok_and(|m| m.is_dir())
            .then(|| Self::new(dir.to_owned()))
    }

    fn write(&self, id: &str, events: Vec<Event>) {
        static SAID: AtomicBool = AtomicBool::new(false);
        // The reason names no path and nothing of the request; once per process is enough.
        if let Err(why) = self.try_write(id, events)
            && !SAID.swap(true, Ordering::Relaxed)
        {
            let _ = writeln!(
                std::io::stderr(),
                "veritas: activity not logged: {why} (said once; decisions do not depend on it)"
            );
        }
    }

    /// Write the events of one request.
    ///
    /// # Errors
    /// Why the lines were lost. Files already written keep their lines.
    pub fn try_write(&self, id: &str, mut events: Vec<Event>) -> Result<(), String> {
        directory_ok(&self.dir)?;
        let _lock = self.lock()?;
        events.sort_by_key(|e| e.component);
        for group in events.chunk_by_mut(|a, b| a.component == b.component) {
            let mut lines = String::new();
            for event in group.iter_mut() {
                id.clone_into(&mut event.id);
                lines.push_str(&serde_json::to_string(event).map_err(|_| "a line")?);
                lines.push('\n');
            }
            let path = self
                .dir
                .join(format!("{}.jsonl", group[0].component.name()));
            rotate(&path)?;
            let mut file = open_regular(&path, true)?;
            append(&mut file, lines.as_bytes())?;
        }
        Ok(())
    }

    fn lock(&self) -> Result<File, String> {
        let file = open_regular(&self.dir.join("activity.lock"), true)?;
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(std::fs::TryLockError::WouldBlock) if started.elapsed() < LOCK_WAIT => {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    return Err("another process kept the log busy".to_owned());
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(io("the lock", &e)),
            }
        }
    }
}

/// The kind of an I/O error and never its text, which can hold a path.
fn io(what: &str, e: &std::io::Error) -> String {
    format!("{what}: {:?}", e.kind())
}

fn directory_ok(dir: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(dir).map_err(|e| io("the log directory", &e))?;
    if !meta.is_dir() {
        return Err("the log directory is not a plain directory".to_owned());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        // Anyone could put a link where a log file goes.
        if meta.permissions().mode() & 0o002 != 0 {
            return Err("the log directory is writable by everyone".to_owned());
        }
    }
    Ok(())
}

/// Open a file that is a regular file and not a link. On Unix the open file is compared with what
/// the name is, so a link put there in between is refused too.
fn open_regular(path: &Path, write: bool) -> Result<File, String> {
    let plain = |meta: &std::fs::Metadata| {
        meta.is_file()
            .then_some(())
            .ok_or_else(|| "a log file is not a regular file".to_owned())
    };
    match std::fs::symlink_metadata(path) {
        Ok(meta) => plain(&meta)?,
        Err(e) if write && e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(io("a log file", &e)),
    }
    let mut options = OpenOptions::new();
    options.read(true);
    if write {
        // Not append mode: Windows cannot shorten a file through an append handle.
        options.write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
    }
    let file = options.open(path).map_err(|e| io("a log file", &e))?;
    let named = std::fs::symlink_metadata(path).map_err(|e| io("a log file", &e))?;
    plain(&named)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let opened = file.metadata().map_err(|e| io("a log file", &e))?;
        if (opened.dev(), opened.ino()) != (named.dev(), named.ino()) {
            return Err("a log file changed while it was opened".to_owned());
        }
    }
    Ok(file)
}

fn rotated(path: &Path, n: usize) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{n}"));
    PathBuf::from(name)
}

/// Move a full file aside. Renaming over the oldest one is what ends its retention.
fn rotate(path: &Path) -> Result<(), String> {
    if !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() >= ROTATE_BYTES) {
        return Ok(());
    }
    for n in (1..KEPT).rev() {
        let from = rotated(path, n);
        if std::fs::symlink_metadata(&from).is_ok() {
            std::fs::rename(&from, rotated(path, n + 1)).map_err(|e| io("rotation", &e))?;
        }
    }
    std::fs::rename(path, rotated(path, 1)).map_err(|e| io("rotation", &e))
}

/// What `append` needs of a file, so a test can give it one that is full.
trait Target: std::io::Write + std::io::Seek {
    fn cut(&mut self, len: u64) -> std::io::Result<()>;
}

impl Target for File {
    fn cut(&mut self, len: u64) -> std::io::Result<()> {
        self.set_len(len)
    }
}

/// Add whole lines at the end, or nothing: a write that stops half way is cut back.
fn append(file: &mut impl Target, lines: &[u8]) -> Result<(), String> {
    let end = file
        .seek(SeekFrom::End(0))
        .map_err(|e| io("a log file", &e))?;
    file.write_all(lines).map_err(|e| {
        let _ = file.cut(end);
        io("a write", &e)
    })
}

/// What reading a log found.
#[derive(Debug, Default)]
pub struct Read {
    /// The events, oldest first.
    pub events: Vec<Event>,
    /// Crates with no file yet.
    pub missing: Vec<Component>,
    /// Lines that are not an event, or files that could not be read.
    pub skipped: usize,
}

/// Read every crate's file and its rotated ones. Only the fixed names are opened, never a link, and
/// never more than a full file and one request's lines of each.
///
/// # Errors
/// When the directory cannot be used.
pub fn read(dir: &Path) -> Result<Read, String> {
    directory_ok(dir)?;
    let mut out = Read::default();
    for component in Component::ALL {
        let path = dir.join(format!("{}.jsonl", component.name()));
        let mut any = false;
        for file in (1..=KEPT)
            .rev()
            .map(|n| rotated(&path, n))
            .chain([path.clone()])
        {
            if std::fs::symlink_metadata(&file).is_err() {
                continue;
            }
            any = true;
            let mut bytes = Vec::new();
            let Ok(opened) = open_regular(&file, false) else {
                out.skipped += 1;
                continue;
            };
            if opened
                .take(ROTATE_BYTES + 64 * 1024)
                .read_to_end(&mut bytes)
                .is_err()
            {
                out.skipped += 1;
                continue;
            }
            for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
                match serde_json::from_slice::<Event>(line) {
                    Ok(event)
                        if line.len() <= LINE_LIMIT
                            && event.component == component
                            && id_ok(&event.id) =>
                    {
                        out.events.push(event);
                    }
                    _ => out.skipped += 1,
                }
            }
        }
        if !any {
            out.missing.push(component);
        }
    }
    out.events.sort_by_key(|e| e.at);
    Ok(out)
}

#[cfg(test)]
#[path = "activity_tests.rs"]
mod tests;
