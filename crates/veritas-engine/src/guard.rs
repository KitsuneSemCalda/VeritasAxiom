//! Which paths the hook protects and which it only asks about, as a function of explicit inputs.
//!
//! The hook, `--explain` and the Codex hook server must judge the same paths, so the policy lives
//! here once. It reads nothing from the process: the caller passes the environment
//! ([`Environment::from_process`] for the real one), which is what lets a test give it a
//! disposable home directory.

use std::path::{Path, PathBuf};

/// The parts of the process environment that decide which paths are guarded.
#[derive(Debug, Clone, Default)]
pub struct Environment {
    /// `HOME`, else `USERPROFILE`.
    pub home: Option<PathBuf>,
    /// `CODEX_HOME`.
    pub codex_home: Option<PathBuf>,
    /// `AI_MEMORY_DATA_DIR`.
    pub ai_memory_data_dir: Option<PathBuf>,
    /// `XDG_DATA_HOME`.
    pub xdg_data_home: Option<PathBuf>,
    /// The running executable.
    pub current_exe: Option<PathBuf>,
}

impl Environment {
    /// What this process sees.
    #[must_use]
    pub fn from_process() -> Self {
        let var = |name| std::env::var_os(name).map(PathBuf::from);
        Self {
            home: var("HOME").or_else(|| var("USERPROFILE")),
            codex_home: var("CODEX_HOME"),
            ai_memory_data_dir: var("AI_MEMORY_DATA_DIR"),
            xdg_data_home: var("XDG_DATA_HOME"),
            current_exe: std::env::current_exe().ok(),
        }
    }
}

/// Paths an agent must not write, for the hook and for `--explain`, which must judge the same way.
#[must_use]
pub fn protected_paths(
    constitution: &Path,
    manifest: &Path,
    skills: Option<&Path>,
    state: Option<&Path>,
) -> Vec<PathBuf> {
    let mut protected = vec![constitution.to_owned(), manifest.to_owned()];
    // The evidence files are the hook's to write: an agent that could append to them
    // could forge an observation.
    for dir in skills.into_iter().chain(state) {
        protected.push(dir.to_owned());
        protected.extend(dir.canonicalize().ok());
    }
    protected.extend(constitution.canonicalize());
    protected.extend(manifest.canonicalize());
    protected
}

/// Paths whose writing asks, for the hook and for `--explain`: what names this hook in a settings
/// file is a file the agent could use to turn it off, and so are the engine that runs, the
/// directory its manifest lives in and the hook scripts of the memory tool installed beside it.
/// The second list is what has to stay where it is: the manifest.
#[must_use]
pub fn guarded_paths(
    manifest: &Path,
    codex_home_flag: Option<&Path>,
    env: &Environment,
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut guarded: Vec<PathBuf> = Vec::new();
    if let Some(home) = &env.home {
        guarded.push(home.join(".claude").join("settings.json"));
        guarded.push(home.join(".claude").join("settings.local.json"));
        guarded.push(home.join(".claude").join("hooks"));
        guarded.push(home.join(".codex").join("hooks.json"));
        // Where the engine is installed, whichever copy is running this hook.
        guarded.push(home.join(".local").join("bin").join("veritas-engine"));
        guarded.push(home.join(".cargo").join("bin").join("veritas-engine"));
    }
    let codex_home = env
        .codex_home
        .as_deref()
        .filter(|dir| !dir.as_os_str().is_empty());
    for dir in codex_home_flag.into_iter().chain(codex_home) {
        guarded.push(dir.join("hooks.json"));
        guarded.push(dir.join("config.toml"));
    }
    // Where ai-memory keeps its hook scripts, by its own rules for the data directory.
    let memory = env.ai_memory_data_dir.clone().or_else(|| {
        env.xdg_data_home
            .as_ref()
            .map(|dir| dir.join("ai-memory"))
            .or_else(|| {
                env.home
                    .as_ref()
                    .map(|home| home.join(".local/share/ai-memory"))
            })
    });
    guarded.extend(memory.map(|dir| dir.join("hooks")));
    guarded.extend(env.current_exe.clone());
    guarded.extend(
        env.current_exe
            .as_ref()
            .and_then(|exe| exe.canonicalize().ok()),
    );
    guarded.retain(|p| p.is_absolute());
    guarded.sort();
    guarded.dedup();
    // The manifest has to stay where it is: moving it, or the directory it is in, leaves the next
    // start with nothing to check the constitution against.
    let mut kept: Vec<PathBuf> = [Some(manifest.to_owned()), manifest.canonicalize().ok()]
        .into_iter()
        .flatten()
        .filter(|p| p.is_absolute())
        .collect();
    kept.sort();
    kept.dedup();
    (guarded, kept)
}

#[cfg(test)]
#[path = "guard_tests.rs"]
mod tests;
