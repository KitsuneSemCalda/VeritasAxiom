//! The subcommand form of the command line: `run`, `install`, `uninstall` and `doctor`, in the
//! shape of `ai-memory run` and `ai-memory install-hooks`. Parsing and the choice of paths are pure
//! functions; launching and file writes are in `main.rs` and `install.rs`. The flag form
//! (`--constitution ... --hook stop`) is untouched: hooks and MCP entries installed earlier keep
//! working.

use std::path::{Path, PathBuf};

use crate::install::Agent;

/// What the operator asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Make sure the agent is wired, then launch it.
    Run {
        /// The agent to launch.
        agent: Agent,
        /// Ask the agent to skip its own permission prompts (`ai-memory run --yolo`).
        yolo: bool,
        /// Install what is missing before launching (off with `--no-autowire`).
        autowire: bool,
        /// Launch through `ai-memory run` when it is installed (off with `--no-ai-memory`).
        ai_memory: bool,
        /// Options of `ai-memory run` itself (`--new`, `--workstream`, `--fresh`, ...), in order.
        ai_memory_args: Vec<String>,
        /// Arguments after `--`, handed to the agent byte for byte.
        native: Vec<String>,
    },
    /// Write the agent's hooks (and for Codex the MCP block).
    Install(Agent),
    /// Remove what `Install` wrote.
    Uninstall(Agent),
    /// Report what is wired, for one agent or both.
    Doctor(Option<Agent>),
}

/// Paths named on the command line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Paths {
    /// `--constitution`.
    pub constitution: Option<PathBuf>,
    /// `--manifest`.
    pub manifest: Option<PathBuf>,
    /// `--state`.
    pub state: Option<PathBuf>,
}

/// A parsed subcommand line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cli {
    /// The command.
    pub command: Command,
    /// `--constitution`, if given.
    pub constitution: Option<PathBuf>,
    /// `--manifest`, if given.
    pub manifest: Option<PathBuf>,
    /// `--state`, if given.
    pub state: Option<PathBuf>,
}

impl Cli {
    /// The paths given as flags.
    #[must_use]
    pub fn paths(&self) -> Paths {
        Paths {
            constitution: self.constitution.clone(),
            manifest: self.manifest.clone(),
            state: self.state.clone(),
        }
    }
}

/// `Ok(None)` when the first word is not a subcommand (the flag form applies).
///
/// # Errors
/// A subcommand with a missing, unknown or extra word or flag: nothing is guessed.
pub fn parse(args: &[String]) -> Result<Option<Cli>, String> {
    let Some(first) = args.first() else {
        return Ok(None);
    };
    if !["run", "install", "uninstall", "doctor"].contains(&first.as_str()) {
        return Ok(None);
    }
    let (mut agent, mut yolo, mut no_autowire, mut no_ai_memory) = (None, false, false, false);
    let mut paths = Paths::default();
    let mut native = Vec::new();
    let mut ai_memory_args: Vec<String> = Vec::new();
    let mut rest = args[1..].iter();
    while let Some(word) = rest.next() {
        let mut value = |flag: &str| {
            rest.next()
                .map(PathBuf::from)
                .ok_or_else(|| format!("`{flag}` needs a value"))
        };
        match word.as_str() {
            "--" if first == "run" => {
                native = rest.by_ref().cloned().collect();
            }
            "--yolo" | "--no-autowire" | "--no-ai-memory" if first != "run" => {
                return Err(format!("`{word}` belongs to `run`, not `{first}`"));
            }
            "--fresh" if first == "run" => ai_memory_args.push(word.clone()),
            "--new" | "--workstream" | "--workspace" | "--project" | "--data-dir" | "--config"
            | "--executable"
                if first == "run" =>
            {
                let value = rest
                    .next()
                    .ok_or_else(|| format!("`{word}` needs a value"))?;
                ai_memory_args.push(word.clone());
                ai_memory_args.push(value.clone());
            }
            "--yolo" => yolo = true,
            "--no-autowire" => no_autowire = true,
            "--no-ai-memory" => no_ai_memory = true,
            "--constitution" => paths.constitution = Some(value("--constitution")?),
            "--manifest" => paths.manifest = Some(value("--manifest")?),
            "--state" => paths.state = Some(value("--state")?),
            flag if flag.starts_with('-') => {
                return Err(format!("unknown flag `{flag}` for `{first}`"));
            }
            name => {
                if agent.replace(Agent::parse(name)?).is_some() {
                    return Err(format!("`{first}` takes one agent; got a second: `{name}`"));
                }
            }
        }
    }
    let need = |agent: Option<Agent>| {
        agent.ok_or_else(|| format!("`{first}` needs an agent: claude-code or codex"))
    };
    if no_ai_memory && !ai_memory_args.is_empty() {
        return Err(
            "`--no-ai-memory` and the options of `ai-memory run` contradict each other".to_owned(),
        );
    }
    let command = match first.as_str() {
        "run" => Command::Run {
            agent: need(agent)?,
            yolo,
            autowire: !no_autowire,
            ai_memory: !no_ai_memory,
            ai_memory_args,
            native,
        },
        "install" => Command::Install(need(agent)?),
        "uninstall" => Command::Uninstall(need(agent)?),
        _ => Command::Doctor(agent),
    };
    Ok(Some(Cli {
        command,
        constitution: paths.constitution,
        manifest: paths.manifest,
        state: paths.state,
    }))
}

/// Where `install` puts its copy of the constitution: `$XDG_DATA_HOME/veritas-axiom`, else
/// `~/.local/share/veritas-axiom` (`%LOCALAPPDATA%\veritas-axiom` on Windows).
#[must_use]
pub fn data_dir(env: &dyn Fn(&str) -> Option<String>, home: &Path) -> PathBuf {
    let absolute = |name: &str| env(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let base = if cfg!(windows) {
        absolute("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData/Local"))
    } else {
        absolute("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"))
    };
    base.join("veritas-axiom")
}

/// The constitution directory and the manifest file to use: a flag, else `VERITAS_CONSTITUTION` /
/// `VERITAS_MANIFEST`, else (for the constitution) `installed` when it exists, else the nearest
/// `constitution/` directory at or above `cwd`; the manifest defaults to the one in
/// `~/.config/veritas`. `install` passes `installed: None`, since it wants the source to copy. A path named by flag or variable is never replaced by a default;
/// one that does not exist is an error that names it. Whatever is chosen must still load against
/// its manifest, and the manifest must not sit inside the tree it vouches for.
///
/// # Errors
/// A path that does not exist, none found, or a manifest inside the constitution.
pub fn resolve(
    flags: &Paths,
    env: &dyn Fn(&str) -> Option<String>,
    home: &Path,
    cwd: &Path,
    installed: Option<&Path>,
) -> Result<(PathBuf, PathBuf), String> {
    let from_env = |name: &str| env(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let constitution = match flags
        .constitution
        .clone()
        .or_else(|| from_env("VERITAS_CONSTITUTION"))
    {
        Some(dir) if dir.is_dir() => dir,
        Some(dir) => return Err(format!("constitution {} is not a directory", dir.display())),
        None => installed
            .filter(|dir| dir.is_dir())
            .map(Path::to_path_buf)
            .or_else(|| {
                cwd.ancestors()
                    .map(|d| d.join("constitution"))
                    .find(|d| d.is_dir())
            })
            .ok_or("no constitution found: pass --constitution, set VERITAS_CONSTITUTION, run `veritas-engine install <agent>` once, or run inside a project that has a constitution/ directory")?,
    };
    let manifest = match flags
        .manifest
        .clone()
        .or_else(|| from_env("VERITAS_MANIFEST"))
    {
        Some(file) if file.is_file() => file,
        Some(file) => return Err(format!("manifest {} is not a file", file.display())),
        None => {
            let default = home.join(".config/veritas/MANIFEST.sha256");
            if default.is_file() {
                default
            } else {
                return Err(format!(
                    "no manifest found: pass --manifest, set VERITAS_MANIFEST, or create {}",
                    default.display()
                ));
            }
        }
    };
    let inside = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a.starts_with(b),
        _ => false,
    };
    if inside(&manifest, &constitution) {
        return Err(format!(
            "manifest {} is inside the constitution tree; it must live outside it, or an agent \
             that can edit the tree could rewrite the manifest too",
            manifest.display()
        ));
    }
    Ok((constitution, manifest))
}

#[cfg(test)]
mod tests;
