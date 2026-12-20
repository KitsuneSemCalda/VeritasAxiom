//! The configuration that connects `veritas-engine` to Claude Code: the four hooks for
//! `settings.json` and the MCP server entry. Pure data in, JSON out; the only file the binary
//! writes is the settings file the operator names, after copying it to `<file>.bak`.
//!
//! Merging replaces this program's own hook entries and leaves everything else (other tools'
//! hooks, other settings) as it was, so running it twice gives the same file.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// The four Claude Code events the engine answers, as the settings file names them.
const EVENTS: [(&str, &str); 4] = [
    ("PreToolUse", "pre-tool-use"),
    ("PostToolUse", "post-tool-use"),
    ("UserPromptSubmit", "user-prompt-submit"),
    ("Stop", "stop"),
];

/// What the generated commands start: the program and the paths it is given.
#[derive(Debug, Clone)]
pub struct Setup {
    /// The `veritas-engine` executable, absolute.
    pub binary: PathBuf,
    /// The constitution directory, absolute.
    pub constitution: PathBuf,
    /// The manifest file, absolute and outside the constitution tree.
    pub manifest: PathBuf,
    /// The evidence directory shared by hooks and server; `None` leaves the default.
    pub state: Option<PathBuf>,
    /// The knowledge library directory for the MCP entry; `None` serves only the constitution text.
    pub library: Option<PathBuf>,
}

/// A word for a shell: single quotes on POSIX, double quotes on Windows. A name that cannot be
/// quoted without ambiguity is an error rather than a guess.
fn quote(path: &Path) -> Result<String, String> {
    let text = path
        .to_str()
        .ok_or_else(|| format!("{} is not valid UTF-8", path.display()))?;
    if text.chars().any(char::is_control) {
        return Err(format!("{text:?} has a control character"));
    }
    if cfg!(windows) {
        if text.contains('"') {
            return Err(format!("{text:?} has a double quote"));
        }
        Ok(format!("\"{text}\""))
    } else {
        Ok(format!("'{}'", text.replace('\'', "'\\''")))
    }
}

impl Setup {
    fn arguments(&self) -> Result<String, String> {
        let mut out = format!(
            "--constitution {} --manifest {}",
            quote(&self.constitution)?,
            quote(&self.manifest)?
        );
        if let Some(state) = &self.state {
            out.push_str(&format!(" --state {}", quote(state)?));
        }
        Ok(out)
    }

    /// The `hooks` block for `settings.json`.
    ///
    /// # Errors
    /// A path that cannot be put on a command line.
    pub fn hooks(&self) -> Result<Value, String> {
        let arguments = self.arguments()?;
        let binary = quote(&self.binary)?;
        let mut hooks = serde_json::Map::new();
        for (name, flag) in EVENTS {
            hooks.insert(
                name.to_owned(),
                json!([{"hooks": [{
                    "type": "command",
                    "command": format!("{binary} {arguments} --hook {flag}"),
                }]}]),
            );
        }
        Ok(json!({ "hooks": hooks }))
    }

    /// The MCP server entry (`.mcp.json` or `~/.claude.json`).
    #[must_use]
    pub fn mcp(&self) -> Value {
        let mut args = vec![
            "--constitution".to_owned(),
            self.constitution.to_string_lossy().into_owned(),
            "--manifest".to_owned(),
            self.manifest.to_string_lossy().into_owned(),
        ];
        if let Some(state) = &self.state {
            args.push("--state".to_owned());
            args.push(state.to_string_lossy().into_owned());
        }
        if let Some(library) = &self.library {
            args.push("--library".to_owned());
            args.push(library.to_string_lossy().into_owned());
        }
        json!({"mcpServers": {"veritas-engine": {
            "command": self.binary.to_string_lossy(),
            "args": args,
        }}})
    }
}

/// Whether a hook entry runs `veritas-engine --hook`: those are replaced on every merge.
fn is_ours(entry: &Value) -> bool {
    entry["hooks"].as_array().is_some_and(|hooks| {
        hooks.iter().any(|hook| {
            hook["command"]
                .as_str()
                .is_some_and(|c| c.contains("veritas-engine") && c.contains(" --hook "))
        })
    })
}

/// `settings` with this program's hooks installed: its own earlier entries replaced, everything
/// else untouched.
///
/// # Errors
/// `settings` is not a JSON object, or its `hooks` is not an object of arrays.
pub fn merge_settings(mut settings: Value, ours: &Value) -> Result<Value, String> {
    let root = settings
        .as_object_mut()
        .ok_or("the settings file is not a JSON object")?;
    let hooks = root
        .entry("hooks")
        .or_insert_with(|| Value::Object(serde_json::Map::new()))
        .as_object_mut()
        .ok_or("`hooks` in the settings file is not an object")?;
    let ours = ours["hooks"]
        .as_object()
        .ok_or("internal: generated hooks are not an object")?;
    for (event, entries) in ours {
        let list = hooks
            .entry(event.clone())
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .ok_or_else(|| format!("`hooks.{event}` in the settings file is not an array"))?;
        list.retain(|entry| !is_ours(entry));
        list.extend(entries.as_array().into_iter().flatten().cloned());
    }
    Ok(settings)
}

/// What a settings file holds for one event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookState {
    /// This program's hook is there, exactly as `--print-config` would write it.
    Installed,
    /// No `veritas-engine --hook` entry for the event.
    Missing,
    /// An entry is there but differs (another binary, constitution, manifest or state path).
    Stale(String),
}

/// For each event, whether `settings` holds the hook `setup` would install.
#[must_use]
pub fn diagnose(settings: &Value, setup: &Setup) -> Vec<(&'static str, HookState)> {
    let wanted = setup.hooks().ok();
    EVENTS
        .iter()
        .map(|(event, _)| {
            let ours: Vec<&Value> = settings["hooks"][*event]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|entry| is_ours(entry))
                .collect();
            let want = wanted.as_ref().map(|w| &w["hooks"][*event][0]);
            let state = match (ours.as_slice(), want) {
                ([], _) => HookState::Missing,
                ([only], Some(want)) if *only == want => HookState::Installed,
                (found, _) => HookState::Stale(
                    found[0]["hooks"][0]["command"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                ),
            };
            (*event, state)
        })
        .collect()
}

/// Install the hooks into the settings file at `path` (created if missing), after copying an
/// existing file to `<path>.bak`.
///
/// # Errors
/// The file cannot be read, parsed, backed up or written, or has an unexpected shape.
pub fn apply(path: &Path, setup: &Setup) -> Result<(), String> {
    let existing = match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => json!({}),
        Ok(text) => serde_json::from_str(&text)
            .map_err(|e| format!("{} is not valid JSON: {e}", path.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let merged = merge_settings(existing, &setup.hooks()?)?;
    if path.exists() {
        let mut backup = path.as_os_str().to_owned();
        backup.push(".bak");
        std::fs::copy(path, &backup).map_err(|e| format!("backup: {e}"))?;
    }
    let text = serde_json::to_string_pretty(&merged).map_err(|e| e.to_string())?;
    // Write beside the target and rename, so a crash leaves the old file.
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".veritas-tmp");
    std::fs::write(&temporary, format!("{text}\n")).map_err(|e| format!("write: {e}"))?;
    std::fs::rename(&temporary, path).map_err(|e| format!("rename: {e}"))
}

#[cfg(test)]
mod tests;
