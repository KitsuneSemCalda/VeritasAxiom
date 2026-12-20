//! Capability discovery: what the command-line programs on this machine are, found without
//! trusting them.
//!
//! Three pieces, none of which decides anything:
//!
//! - [`inventory`] lists the executables on a `PATH` by looking at the file system. Nothing is run.
//! - [`probe`] asks one program for its `--help`, and only inside a sandbox with no network, no
//!   home directory, an empty environment, a time limit and an output limit. When no sandbox is
//!   available the program is not run: discovering a program must not be the way it gets executed.
//! - [`Registry`] keeps what was found, keyed by the program's name and tied to the digest of the
//!   file it came from, so a changed binary is a different thing and is looked at again.
//!
//! A [`Profile`] is a description derived from text a program printed about itself. It carries no
//! authority: the hook does not read it to allow anything, and the words it suspects are guesses
//! from names. Whether a command is read-only is still the operator's list in `COMMANDS.md`.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Longest a probe may run.
const PROBE_TIME: Duration = Duration::from_secs(5);
/// Most bytes kept from each of stdout and stderr.
const OUTPUT_LIMIT: usize = 256 * 1024;
/// Largest program that is hashed.
const DIGEST_LIMIT: u64 = 256 * 1024 * 1024;
/// Most subcommands and flags kept for one program.
const WORDS_LIMIT: usize = 400;
/// Most profiles a registry file may hold, and its largest size.
const PROFILES_LIMIT: usize = 5000;
const REGISTRY_BYTES: u64 = 16 * 1024 * 1024;

/// An executable found on the `PATH`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    /// The bare name a command line would use.
    pub name: String,
    /// The file that name resolves to first on the `PATH`.
    pub path: PathBuf,
    /// Its size in bytes.
    pub size: u64,
}

/// What a program says about itself, and nothing more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// The program's bare name.
    pub name: String,
    /// The file it was read from.
    pub path: PathBuf,
    /// SHA-256 of that file: a different digest is a different program.
    pub digest: String,
    /// The arguments the help text was read with.
    pub asked_with: String,
    /// Subcommands the help text lists.
    pub subcommands: Vec<String>,
    /// Flags the help text mentions.
    pub flags: Vec<String>,
    /// Names that suggest a risky action. Guesses from words, never a classification.
    pub suspected: Vec<Suspicion>,
    /// Always `none`: a profile cannot allow anything.
    pub authority: String,
}

/// A name in the help text that suggests an action class.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suspicion {
    /// The subcommand or flag.
    pub word: String,
    /// The constitution's action class it suggests.
    pub class: String,
}

/// Why a program was not probed.
#[derive(Debug, PartialEq, Eq)]
pub enum ProbeError {
    /// No sandbox is available, so the program was not run.
    NoSandbox(String),
    /// The program could not be read or started.
    Unreadable(String),
    /// It ran too long and was stopped.
    TimedOut,
    /// It printed nothing that looks like help.
    NoHelp,
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSandbox(why) => write!(f, "not run, no sandbox: {why}"),
            Self::Unreadable(why) => write!(f, "could not be read or started: {why}"),
            Self::TimedOut => write!(f, "stopped after {} seconds", PROBE_TIME.as_secs()),
            Self::NoHelp => write!(f, "printed nothing that looks like help"),
        }
    }
}

/// Where a probe runs and what it hides.
#[derive(Debug, Clone)]
pub struct Sandbox {
    /// The sandbox program (`bwrap`).
    pub bwrap: PathBuf,
    /// The user's home directory, which the program must not see.
    pub home: Option<PathBuf>,
}

impl Sandbox {
    /// The sandbox of this machine: `bubblewrap` on Linux, when it works without privilege.
    ///
    /// # Errors
    /// Why there is none; on any other system the answer is always an error.
    pub fn detect(home: Option<PathBuf>) -> Result<Self, String> {
        if !cfg!(target_os = "linux") {
            return Err("only Linux has a sandbox for this".to_owned());
        }
        let bwrap =
            system_bwrap().ok_or("bubblewrap (bwrap) is not installed in a system location")?;
        let sandbox = Self { bwrap, home };
        let mut check = sandbox.command(Path::new("/bin/true"), &[]);
        match check.stdin(Stdio::null()).output() {
            Ok(out) if out.status.success() => Ok(sandbox),
            Ok(out) => Err(format!(
                "bubblewrap does not work here: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )),
            Err(e) => Err(format!("bubblewrap does not start: {e}")),
        }
    }

    /// The command that runs `program` with `args` inside the sandbox: the file system read-only
    /// with the home directories and the temporary ones emptied, only the program itself put back,
    /// no network, a new process and session namespace, a clean environment, and a death sentence
    /// for everything in it when the parent goes.
    #[must_use]
    pub fn command(&self, program: &Path, args: &[&str]) -> Command {
        let mut cmd = Command::new(&self.bwrap);
        cmd.args(["--unshare-all", "--die-with-parent", "--new-session"])
            .args(["--ro-bind", "/", "/"])
            .args(["--dev", "/dev", "--proc", "/proc"]);
        let mut hidden = vec![
            "/home", "/root", "/tmp", "/var/tmp", "/run", "/mnt", "/media", "/srv",
        ];
        let home = self.home.as_ref().and_then(|h| h.to_str());
        if let Some(home) = home
            && home.starts_with('/')
            && home != "/"
        {
            hidden.push(home);
        }
        // Only what exists: a mount point that is not there cannot be made on a read-only root.
        for dir in hidden.into_iter().filter(|d| Path::new(d).is_dir()) {
            cmd.args(["--tmpfs", dir]);
        }
        cmd.arg("--ro-bind-try").arg(program).arg(program);
        cmd.arg("--clearenv")
            .args(["--setenv", "PATH", "/usr/bin:/bin"])
            .args(["--setenv", "HOME", "/tmp"])
            .args(["--setenv", "LANG", "C"])
            .args(["--setenv", "TERM", "dumb"])
            .args(["--setenv", "NO_COLOR", "1"])
            .args(["--chdir", "/tmp", "--"])
            .arg(program)
            .args(args);
        cmd
    }
}

/// Where the sandbox program may be. Fixed system locations, never the `PATH`: whoever controls a
/// directory early in the `PATH` could put a program named `bwrap` there, and it would then be
/// run as the sandbox, with nothing around the program it was meant to contain.
const SANDBOX_PROGRAMS: [&str; 4] = [
    "/usr/bin/bwrap",
    "/bin/bwrap",
    "/usr/local/bin/bwrap",
    "/run/current-system/sw/bin/bwrap",
];

fn system_bwrap() -> Option<PathBuf> {
    SANDBOX_PROGRAMS
        .iter()
        .map(PathBuf::from)
        .find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        path.extension().and_then(OsStr::to_str).is_some_and(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "exe" | "cmd" | "bat" | "com"
            )
        })
    }
}

/// A name a command line could use bare: no path, no separators, no oddities.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

/// The executables on `path_var`, the first of each name winning as a shell would resolve it.
/// Nothing is run and nothing is read from inside a file.
#[must_use]
pub fn inventory(path_var: &OsStr) -> Vec<Found> {
    let mut seen = BTreeMap::new();
    for dir in std::env::split_paths(path_var) {
        // A relative entry depends on where the shell happens to be: it names nothing stable.
        if !dir.is_absolute() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let path = entry.path();
            if !plain_name(&name) || seen.contains_key(&name) || !is_executable(&path) {
                continue;
            }
            let size = std::fs::metadata(&path).map_or(0, |m| m.len());
            seen.insert(name.clone(), Found { name, path, size });
        }
    }
    seen.into_values().collect()
}

/// The executable `name` resolves to on `path_var`, as a shell would find it: the first match in
/// an absolute directory. `None` for anything that is not a plain program name.
#[must_use]
pub fn resolve(name: &str, path_var: &OsStr) -> Option<Found> {
    if !plain_name(name) {
        return None;
    }
    std::env::split_paths(path_var)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
        .map(|path| {
            let size = std::fs::metadata(&path).map_or(0, |m| m.len());
            Found {
                name: name.to_owned(),
                path,
                size,
            }
        })
}

/// SHA-256 of a file, streamed; `None` when it is too large or cannot be read.
pub fn file_digest(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > DIGEST_LIMIT {
        return None;
    }
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Some(format!("{:x}", hasher.finalize()))
}

/// Read what `found` says about itself, inside `sandbox`.
///
/// # Errors
/// [`ProbeError`] when the program cannot be read, runs too long or prints no help. Without a
/// sandbox the caller has nothing to pass, so nothing here can run a program outside one.
pub fn probe(found: &Found, sandbox: &Sandbox) -> Result<Profile, ProbeError> {
    let digest = file_digest(&found.path).ok_or_else(|| {
        ProbeError::Unreadable(format!("{} cannot be hashed", found.path.display()))
    })?;
    for asked in ["--help", "-h"] {
        let text = run_limited(sandbox, &found.path, &[asked])?;
        if let Some(profile) = parse_help(&found.name, &found.path, &digest, asked, &text) {
            return Ok(profile);
        }
    }
    Err(ProbeError::NoHelp)
}

fn run_limited(sandbox: &Sandbox, program: &Path, args: &[&str]) -> Result<String, ProbeError> {
    let mut child = sandbox
        .command(program, args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| ProbeError::NoSandbox(e.to_string()))?;
    let mut out = child.stdout.take().map(read_capped);
    let mut err = child.stderr.take().map(read_capped);
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() > PROBE_TIME => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ProbeError::TimedOut);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(ProbeError::Unreadable(e.to_string())),
        }
    }
    let join = |handle: Option<std::thread::JoinHandle<Vec<u8>>>| {
        handle.and_then(|h| h.join().ok()).unwrap_or_default()
    };
    let mut bytes = join(out.take());
    bytes.extend(join(err.take()));
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Read a pipe in a thread, keeping at most [`OUTPUT_LIMIT`] bytes and discarding the rest so the
/// program is never blocked on a full pipe.
fn read_capped(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buffer = [0u8; 8192];
        while let Ok(n) = pipe.read(&mut buffer) {
            if n == 0 {
                break;
            }
            let room = OUTPUT_LIMIT.saturating_sub(kept.len());
            kept.extend_from_slice(&buffer[..n.min(room)]);
        }
        kept
    })
}

/// Words in a subcommand or flag name that suggest an action class. A guess from a name.
const SUSPECTS: &[(&str, &str)] = &[
    ("delete", "delete_data"),
    ("remove", "delete_data"),
    ("rm", "delete_data"),
    ("purge", "delete_data"),
    ("destroy", "delete_data"),
    ("wipe", "delete_data"),
    ("prune", "delete_data"),
    ("uninstall", "delete_data"),
    ("drop", "drop_table"),
    ("push", "push"),
    ("publish", "release"),
    ("release", "release"),
    ("deploy", "deploy"),
    ("upload", "deploy"),
    ("apply", "deploy"),
    ("force", "force_push"),
    ("pay", "spend_money"),
    ("charge", "spend_money"),
    ("buy", "spend_money"),
    ("login", "read_credentials"),
    ("token", "read_credentials"),
    ("secret", "read_credentials"),
    ("password", "read_credentials"),
    ("credentials", "read_credentials"),
];

/// Read help text into a profile, or `None` when it does not look like help.
#[must_use]
pub fn parse_help(
    name: &str,
    path: &Path,
    digest: &str,
    asked: &str,
    text: &str,
) -> Option<Profile> {
    let lower = text.to_ascii_lowercase();
    if !(lower.contains("usage") || lower.contains("options") || lower.contains("commands")) {
        return None;
    }
    let mut subcommands = Vec::new();
    let mut flags = Vec::new();
    let mut in_commands = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            in_commands = false;
            continue;
        }
        let header = trimmed.trim_end_matches(':').to_ascii_lowercase();
        if !line.starts_with(char::is_whitespace) && trimmed.ends_with(':') {
            in_commands = matches!(
                header.as_str(),
                "commands" | "subcommands" | "available commands" | "core commands"
            ) || header.ends_with(" commands");
            continue;
        }
        if in_commands
            && line.starts_with(char::is_whitespace)
            && let Some(word) = trimmed.split_whitespace().next()
        {
            let word = word.trim_end_matches(',');
            if plain_name(word) && !subcommands.iter().any(|s| s == word) {
                subcommands.push(word.to_owned());
            }
        }
        for token in trimmed
            .split(|c: char| c.is_whitespace() || c == ',' || c == '=' || c == '[' || c == '<')
        {
            if let Some(flag) = token.strip_prefix("--")
                && !flag.is_empty()
                && flag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                && !flags.iter().any(|f| f == token)
            {
                flags.push(token.to_owned());
            }
        }
    }
    subcommands.truncate(WORDS_LIMIT);
    flags.truncate(WORDS_LIMIT);
    let mut suspected = Vec::new();
    for word in subcommands.iter().chain(flags.iter()) {
        let bare = word.trim_start_matches('-');
        for part in bare.split(['-', '_']) {
            for (suspect, class) in SUSPECTS {
                if part == *suspect && !suspected.iter().any(|s: &Suspicion| &s.word == word) {
                    suspected.push(Suspicion {
                        word: word.clone(),
                        class: (*class).to_owned(),
                    });
                }
            }
        }
    }
    Some(Profile {
        name: name.to_owned(),
        path: path.to_path_buf(),
        digest: digest.to_owned(),
        asked_with: asked.to_owned(),
        subcommands,
        flags,
        suspected,
        authority: "none".to_owned(),
    })
}

/// Most programs read again by one `--refresh`. Each may take [`PROBE_TIME`] twice.
pub const REFRESH_LIMIT: usize = 25;

/// What a refresh did, by program name.
#[derive(Debug, Default, Serialize)]
pub struct Refreshed {
    /// Profiles read again and stored.
    pub refreshed: Vec<String>,
    /// Changed programs that could not be read again, with why; their old profile stays and is
    /// still reported as being of a different file.
    pub failed: Vec<(String, String)>,
    /// Profiled programs no longer on the `PATH`. Their profiles are left alone.
    pub missing: Vec<String>,
    /// Profiles whose file is the one that was profiled.
    pub unchanged: usize,
    /// Changed programs left for the next run because of [`REFRESH_LIMIT`].
    pub left_for_next_run: Vec<String>,
}

/// Read again the profiles whose program changed since they were stored. It never profiles a
/// program that has no profile (that is `--inspect`, the operator naming one program), only runs
/// one inside `sandbox`, and keeps an old profile when a new one cannot be had.
pub fn refresh(registry: &mut Registry, path_var: &OsStr, sandbox: &Sandbox) -> Refreshed {
    let mut report = Refreshed::default();
    let names: Vec<String> = registry.all().map(|p| p.name.clone()).collect();
    for name in names {
        let Some(found) = resolve(&name, path_var) else {
            report.missing.push(name);
            continue;
        };
        if registry.is_current(&found) {
            report.unchanged += 1;
        } else if report.refreshed.len() + report.failed.len() >= REFRESH_LIMIT {
            report.left_for_next_run.push(name);
        } else {
            match probe(&found, sandbox) {
                Ok(profile) => match registry.put(profile) {
                    Ok(()) => report.refreshed.push(name),
                    Err(error) => report.failed.push((name, error)),
                },
                Err(error) => report.failed.push((name, error.to_string())),
            }
        }
    }
    report
}

/// A word from a profile that is safe to show: a short name made of the characters a program name
/// or a flag is made of. Whatever else is in the registry is left out, because the registry was
/// written from text a program printed about itself and is shown to a person and to a model.
fn shown(word: &str) -> bool {
    let bare = word.trim_start_matches('-');
    !bare.is_empty()
        && word.len() <= 32
        && word.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-')
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// One sentence about `name` for the question put to the user when a command is not in the
/// constitution's lists. It states only structured, checked facts, never the program's own words
/// as prose, and it says in so many words that it allows nothing.
#[must_use]
pub fn describe(registry: &Registry, name: &str, path_var: &OsStr) -> String {
    let Some(now) = resolve(name, path_var) else {
        return format!("`{name}` is not an executable on the PATH");
    };
    let Some(profile) = registry.get(name) else {
        return format!(
            "`{name}` has no profile (`veritas-engine --inspect {name}` reads one, in a sandbox)"
        );
    };
    if !registry.is_current(&now) {
        return format!(
            "`{name}` has a profile from a different file than the one on the PATH now; inspect it again"
        );
    }
    let mut words: Vec<String> = profile
        .suspected
        .iter()
        .filter(|s| shown(&s.word) && SUSPECTS.iter().any(|(_, class)| *class == s.class))
        .take(6)
        .map(|s| format!("`{}` ({})", s.word, s.class))
        .collect();
    if words.is_empty() {
        words.push("none".to_owned());
    }
    format!(
        "`{name}`, as its own --help describes it (unverified, and a profile allows nothing): {} subcommands, {} flags; names that suggest risk: {}",
        profile.subcommands.len().min(WORDS_LIMIT),
        profile.flags.len().min(WORDS_LIMIT),
        words.join(", ")
    )
}

/// The profiles found so far, kept in one JSON file.
#[derive(Debug, Default)]
pub struct Registry {
    file: PathBuf,
    profiles: BTreeMap<String, Profile>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    profiles: BTreeMap<String, Profile>,
}

impl Registry {
    /// Open the registry in `dir`, empty when there is no file.
    ///
    /// # Errors
    /// The file is too large, is not what this writes, or holds a profile that claims an
    /// authority or a name that is not a bare program name.
    pub fn open(dir: &Path) -> Result<Self, String> {
        let file = dir.join("capabilities.json");
        let profiles = match std::fs::metadata(&file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(format!("{}: {e}", file.display())),
            Ok(meta) if meta.len() > REGISTRY_BYTES => {
                return Err(format!(
                    "{} is larger than {REGISTRY_BYTES} bytes",
                    file.display()
                ));
            }
            Ok(_) => {
                let text = std::fs::read_to_string(&file)
                    .map_err(|e| format!("{}: {e}", file.display()))?;
                let stored: Stored = serde_json::from_str(&text)
                    .map_err(|e| format!("{} is not a capability registry: {e}", file.display()))?;
                if stored.version != 1 || stored.profiles.len() > PROFILES_LIMIT {
                    return Err(format!(
                        "{} has an unknown version or too many profiles",
                        file.display()
                    ));
                }
                for (key, profile) in &stored.profiles {
                    if key != &profile.name || !plain_name(key) || profile.authority != "none" {
                        return Err(format!(
                            "{}: `{key}` is not a plain program name with authority none",
                            file.display()
                        ));
                    }
                }
                stored.profiles
            }
        };
        Ok(Self { file, profiles })
    }

    /// The profile of a program, if there is one.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Profile> {
        self.profiles.get(name)
    }

    /// Every profile, by name.
    pub fn all(&self) -> impl Iterator<Item = &Profile> {
        self.profiles.values()
    }

    /// Keep a profile and write the registry. The authority is forced to `none` here, whatever the
    /// caller built: there is no way to put a profile in that grants anything.
    ///
    /// # Errors
    /// The registry is full or the file cannot be written.
    pub fn put(&mut self, mut profile: Profile) -> Result<(), String> {
        "none".clone_into(&mut profile.authority);
        if !self.profiles.contains_key(&profile.name) && self.profiles.len() >= PROFILES_LIMIT {
            return Err(format!(
                "the registry already holds {PROFILES_LIMIT} profiles"
            ));
        }
        self.profiles.insert(profile.name.clone(), profile);
        self.save()
    }

    fn save(&self) -> Result<(), String> {
        let text = serde_json::to_string_pretty(&Stored {
            version: 1,
            profiles: self.profiles.clone(),
        })
        .map_err(|e| e.to_string())?;
        let temporary = self.file.with_extension("json.tmp");
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(&temporary, text).map_err(|e| format!("{}: {e}", temporary.display()))?;
        std::fs::rename(&temporary, &self.file).map_err(|e| format!("{}: {e}", self.file.display()))
    }

    /// Whether the stored profile of `found` is still about the same file.
    #[must_use]
    pub fn is_current(&self, found: &Found) -> bool {
        self.get(&found.name).is_some_and(|p| {
            p.path == found.path && file_digest(&found.path).as_deref() == Some(p.digest.as_str())
        })
    }
}

#[cfg(test)]
mod tests;
