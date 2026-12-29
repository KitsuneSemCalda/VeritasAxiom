//! The configuration that connects `veritas-engine` to an agent: the four hooks (Claude Code's
//! `settings.json`, Codex's `hooks.json`, same shape) and the MCP server entry. Merging replaces
//! this program's own entries and leaves everything else as it was, so running it twice gives the
//! same file. A file is written only when its content changes, atomically, after a backup named
//! `<file>.bak-<unix time>` that no later run overwrites. The design follows what `ai-memory`
//! does for its own `--apply`; no code was taken from it.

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

    /// Codex uses MCP elicitation for approvals; the pre-tool hook must block if it fails, the
    /// stop hook must not.
    ///
    /// # Errors
    /// A path cannot be represented in the remaining command hooks.
    pub fn codex_hooks(&self) -> Result<Value, String> {
        let mut hooks = self.hooks()?;
        hooks["hooks"]["PreToolUse"] = json!([{"hooks": [{
            "type": "mcp_tool", "server": "veritas-hook", "tool": "codex_pre_tool_use",
            "onFailure": "block",
            "input": {"payload": {"tool_name": "${tool_name}", "tool_input": "${tool_input}",
                "cwd": "${cwd}", "session_id": "${session_id}"}}
        }]}]);
        // `onFailure: continue`: a Stop that fails must not trap the session in a block it cannot
        // lift. `stop_hook_active` is what lets the hook let go after one block.
        hooks["hooks"]["Stop"] = json!([{"hooks": [{
            "type": "mcp_tool", "server": "veritas-hook", "tool": "codex_stop",
            "onFailure": "continue",
            "input": {"payload": {"session_id": "${session_id}", "cwd": "${cwd}",
                "stop_hook_active": "${stop_hook_active}"}}
        }]}]);
        Ok(hooks)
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
                || (hook["type"] == "mcp_tool"
                    && (hook["server"] == "veritas-hook" || hook["server"] == "veritas-engine")
                    && (hook["tool"] == "codex_pre_tool_use" || hook["tool"] == "codex_stop"))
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
    diagnose_for(settings, setup, Agent::ClaudeCode)
}

/// Diagnose the hooks installed for the specified agent.
#[must_use]
pub fn diagnose_for(
    settings: &Value,
    setup: &Setup,
    agent: Agent,
) -> Vec<(&'static str, HookState)> {
    let wanted = match agent {
        Agent::ClaudeCode => setup.hooks(),
        Agent::Codex => setup.codex_hooks(),
    }
    .ok();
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

/// What a write did to a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    /// The file already held exactly this; nothing was written and no backup was made.
    Unchanged,
    /// The file was written; `backup` is where its previous content went (`None` if it was new).
    Written {
        /// The copy of the file as it was before this write.
        backup: Option<PathBuf>,
    },
}

/// Write `new` to `path` if it differs from what is there: copy the old file to
/// `<path>.bak-<unix time>` (owner-only on Unix, never over an existing backup), write a sibling
/// temporary file, flush it and rename it over the target, keeping the target's permissions. A
/// symbolic link is followed, so the file it points to is the one replaced.
///
/// # Errors
/// The file cannot be read, backed up or written; on failure the old file is still there.
pub fn write_if_changed(path: &Path, new: &str) -> Result<Applied, String> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let old = match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if old.as_deref() == Some(new.as_bytes()) {
        return Ok(Applied::Unchanged);
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let backup = match &old {
        Some(bytes) => Some(write_backup(&path, bytes)?),
        None => None,
    };
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".veritas-tmp-{}", std::process::id()));
    let temporary = PathBuf::from(temporary);
    let result = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(new.as_bytes())?;
        file.sync_all()?;
        if let Ok(meta) = std::fs::metadata(&path) {
            std::fs::set_permissions(&temporary, meta.permissions())?;
        }
        std::fs::rename(&temporary, &path)
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("write {}: {e}", path.display()));
    }
    Ok(Applied::Written { backup })
}

/// `<path>.bak-<unix time>`, created exclusively (a clash within the same second takes `-1`, `-2`)
/// and owner-only on Unix: a settings file can hold credentials.
fn write_backup(path: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    use std::io::Write;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    for attempt in 0..1000 {
        let mut name = path.as_os_str().to_owned();
        name.push(if attempt == 0 {
            format!(".bak-{stamp}")
        } else {
            format!(".bak-{stamp}-{attempt}")
        });
        let backup = PathBuf::from(name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        match options.open(&backup) {
            Ok(mut file) => {
                file.write_all(bytes)
                    .and_then(|()| file.sync_all())
                    .map_err(|e| format!("backup {}: {e}", backup.display()))?;
                return Ok(backup);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("backup {}: {e}", backup.display())),
        }
    }
    Err(format!("no free backup name next to {}", path.display()))
}

/// The file's JSON, `{}` when it is absent or empty.
fn read_json(path: &Path) -> Result<Value, String> {
    match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(json!({})),
        Ok(text) => serde_json::from_str(&text)
            .map_err(|e| format!("{} is not valid JSON: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn pretty(value: &Value) -> Result<String, String> {
    serde_json::to_string_pretty(value)
        .map(|text| format!("{text}\n"))
        .map_err(|e| e.to_string())
}

/// Install the hooks into the settings file at `path` (created if missing). Nothing is written
/// when the file already holds them.
///
/// # Errors
/// The file cannot be read, parsed, backed up or written, or has an unexpected shape.
pub fn apply(path: &Path, setup: &Setup) -> Result<Applied, String> {
    let merged = merge_settings(read_json(path)?, &setup.hooks()?)?;
    write_if_changed(path, &pretty(&merged)?)
}

/// `settings` without this program's hook entries; an event left with no entries, and a `hooks`
/// object left empty, are removed. Everything else is untouched.
///
/// # Errors
/// `settings` is not a JSON object, or its `hooks` is not an object of arrays.
pub fn remove_ours(mut settings: Value) -> Result<Value, String> {
    let root = settings
        .as_object_mut()
        .ok_or("the settings file is not a JSON object")?;
    let Some(hooks) = root.get_mut("hooks") else {
        return Ok(settings);
    };
    let events = hooks
        .as_object_mut()
        .ok_or("`hooks` in the settings file is not an object")?;
    for (event, list) in events.iter_mut() {
        let list = list
            .as_array_mut()
            .ok_or_else(|| format!("`hooks.{event}` in the settings file is not an array"))?;
        list.retain(|entry| !is_ours(entry));
    }
    events.retain(|_, list| list.as_array().is_some_and(|l| !l.is_empty()));
    if events.is_empty() {
        root.remove("hooks");
    }
    Ok(settings)
}

/// Remove this program's hooks from the settings file at `path`. A file that does not exist is left
/// alone.
///
/// # Errors
/// The file cannot be read, parsed, backed up or written, or has an unexpected shape.
pub fn remove(path: &Path) -> Result<Applied, String> {
    if !path.exists() {
        return Ok(Applied::Unchanged);
    }
    let cleaned = remove_ours(read_json(path)?)?;
    write_if_changed(path, &pretty(&cleaned)?)
}

/// An agent this program can configure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    /// Claude Code: hooks in `~/.claude/settings.json`; the MCP entry is `.mcp.json` or
    /// `claude mcp add`, which this program prints and does not write.
    ClaudeCode,
    /// Codex CLI: hooks in `$CODEX_HOME/hooks.json`, the MCP entry in `$CODEX_HOME/config.toml`.
    Codex,
}

impl Agent {
    /// `claude-code` or `codex`.
    ///
    /// # Errors
    /// Any other name.
    pub fn parse(name: &str) -> Result<Self, String> {
        match name {
            "claude-code" | "claude" => Ok(Self::ClaudeCode),
            "codex" => Ok(Self::Codex),
            other => Err(format!(
                "unknown agent `{other}`; expected `claude-code` (or `claude`) or `codex`"
            )),
        }
    }

    /// The name `--agent` takes.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
        }
    }
}

/// Where each agent keeps its files. `codex_home` is the value of `CODEX_HOME`, which moves the whole
/// Codex configuration directory: hooks written under `~/.codex` would never be read by a Codex
/// started with it set.
#[derive(Debug, Clone)]
pub struct Homes {
    /// The user's home directory.
    pub home: PathBuf,
    /// `CODEX_HOME`, when set and not empty.
    pub codex_home: Option<PathBuf>,
}

impl Homes {
    /// From the environment (`HOME`, or `USERPROFILE` on Windows, and `CODEX_HOME`).
    ///
    /// # Errors
    /// No home directory is set.
    pub fn from_env() -> Result<Self, String> {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
            .ok_or("neither HOME nor USERPROFILE is set")?;
        let codex_home = std::env::var_os("CODEX_HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from);
        Ok(Self { home, codex_home })
    }

    fn codex_dir(&self) -> PathBuf {
        self.codex_home
            .clone()
            .unwrap_or_else(|| self.home.join(".codex"))
    }

    /// The agent's hooks file.
    #[must_use]
    pub fn hooks_file(&self, agent: Agent) -> PathBuf {
        match agent {
            Agent::ClaudeCode => self.home.join(".claude").join("settings.json"),
            Agent::Codex => self.codex_dir().join("hooks.json"),
        }
    }

    /// The file holding the MCP entry, for the agents that have one this program writes.
    #[must_use]
    pub fn mcp_file(&self, agent: Agent) -> Option<PathBuf> {
        match agent {
            Agent::ClaudeCode => None,
            Agent::Codex => Some(self.codex_dir().join("config.toml")),
        }
    }
}

const TOML_BEGIN: &str =
    "# >>> veritas-engine (managed by `veritas-engine --install`; edits inside are replaced) >>>";
const TOML_END: &str = "# <<< veritas-engine <<<";

/// A TOML basic string. JSON's escapes are TOML's.
fn toml_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned())
}

impl Setup {
    /// The original single-server MCP entry as a managed TOML block.
    #[must_use]
    pub fn mcp_toml(&self) -> String {
        let args: Vec<String> = self.mcp()["mcpServers"]["veritas-engine"]["args"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(toml_string)
            .collect();
        format!(
            "{TOML_BEGIN}\n[mcp_servers.veritas-engine]\ncommand = {}\nargs = [{}]\n{TOML_END}\n",
            toml_string(&self.binary.to_string_lossy()),
            args.join(", ")
        )
    }

    /// The two Codex servers: normal MCP and the isolated approval hook.
    fn codex_mcp_toml(&self, codex_home: &Path) -> String {
        let args: Vec<String> = self.mcp()["mcpServers"]["veritas-engine"]["args"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(toml_string)
            .collect();
        let mut hook_args = vec![
            toml_string("--constitution"),
            toml_string(&self.constitution.to_string_lossy()),
            toml_string("--manifest"),
            toml_string(&self.manifest.to_string_lossy()),
        ];
        if let Some(state) = &self.state {
            hook_args.extend([
                toml_string("--state"),
                toml_string(&state.to_string_lossy()),
            ]);
        }
        hook_args.extend([
            toml_string("--guard-codex-home"),
            toml_string(&codex_home.to_string_lossy()),
        ]);
        format!(
            "{TOML_BEGIN}\n[mcp_servers.veritas-engine]\ncommand = {}\nargs = [{}]\n\n[mcp_servers.veritas-hook]\ncommand = {}\nargs = [{}, \"--codex-hook-server\"]\n{TOML_END}\n",
            toml_string(&self.binary.to_string_lossy()),
            args.join(", "),
            toml_string(&self.binary.to_string_lossy()),
            hook_args.join(", ")
        )
    }
}

/// Whether a line opens the table this program registers, however the key is quoted.
fn opens_our_table(line: &str) -> bool {
    let line = line.trim();
    [
        "[mcp_servers.veritas-engine]",
        "[mcp_servers.\"veritas-engine\"]",
        "[mcp_servers.'veritas-engine']",
        "[mcp_servers.veritas-hook]",
        "[mcp_servers.\"veritas-hook\"]",
        "[mcp_servers.'veritas-hook']",
    ]
    .iter()
    .any(|table| line.starts_with(table))
}

/// The managed block's byte range, or `None`; an unpaired marker is an error.
fn block_range(text: &str) -> Result<Option<(usize, usize)>, String> {
    match (text.find(TOML_BEGIN), text.find(TOML_END)) {
        (None, None) => Ok(None),
        (Some(begin), Some(end)) if begin < end => {
            let end = text[end..]
                .find('\n')
                .map_or(text.len(), |newline| end + newline + 1);
            Ok(Some((begin, end)))
        }
        _ => Err("the managed block's markers are not a begin line followed by an end line; fix or remove them by hand".to_owned()),
    }
}

/// `config.toml` text with the managed block installed or replaced. Everything outside the block
/// is returned byte for byte; the file is never parsed, so a comment or a value in it cannot be
/// lost or read.
///
/// # Errors
/// The file defines `[mcp_servers.veritas-engine]` outside the block (a second definition would make
/// the file invalid TOML), or the block's markers are unpaired.
pub fn merge_toml_block(existing: &str, block: &str) -> Result<String, String> {
    if let Some((begin, end)) = block_range(existing)? {
        if existing[..begin]
            .lines()
            .chain(existing[end..].lines())
            .any(opens_our_table)
        {
            return Err(
                "config.toml defines a Veritas MCP table outside the managed block".to_owned(),
            );
        }
        return Ok(format!("{}{block}{}", &existing[..begin], &existing[end..]));
    }
    if existing.lines().any(opens_our_table) {
        return Err(
            "config.toml already defines [mcp_servers.veritas-engine] outside the managed block; \
                    remove that table or move it into the block, then run again"
                .to_owned(),
        );
    }
    let mut out = existing.to_owned();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(block);
    Ok(out)
}

/// `config.toml` text without the managed block (and the blank line that separated it).
///
/// # Errors
/// The block's markers are unpaired.
pub fn remove_toml_block(existing: &str) -> Result<String, String> {
    let Some((begin, end)) = block_range(existing)? else {
        return Ok(existing.to_owned());
    };
    let before = existing[..begin].trim_end_matches('\n');
    let after = existing[end..].trim_start_matches('\n');
    Ok(match (before.is_empty(), after.is_empty()) {
        (true, true) => String::new(),
        (true, false) => after.to_owned(),
        (false, true) => format!("{before}\n"),
        (false, false) => format!("{before}\n\n{after}"),
    })
}

/// One file an install or uninstall looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallReport {
    /// The file.
    pub file: PathBuf,
    /// What happened to it.
    pub change: Applied,
}

/// Install the hooks, and for Codex the MCP entry, into the agent's own files.
///
/// # Errors
/// A file cannot be read, parsed or written, or has an unexpected shape; files done before it stay
/// done, each with its own backup.
pub fn install(agent: Agent, setup: &Setup, homes: &Homes) -> Result<Vec<InstallReport>, String> {
    let mut reports = Vec::new();
    if agent == Agent::Codex && !homes.codex_dir().is_absolute() {
        return Err("CODEX_HOME must be an absolute path".to_owned());
    }
    // Validate both files before replacing either. The Codex hook depends on its MCP entry.
    let mcp = homes
        .mcp_file(agent)
        .map(|file| {
            let existing = read_text(&file)?;
            let merged = merge_toml_block(&existing, &setup.codex_mcp_toml(&homes.codex_dir()))?;
            Ok::<_, String>((file, merged))
        })
        .transpose()?;
    let file = homes.hooks_file(agent);
    reports.push(InstallReport {
        change: match agent {
            Agent::ClaudeCode => apply(&file, setup)?,
            Agent::Codex => {
                let merged = merge_settings(read_json(&file)?, &setup.codex_hooks()?)?;
                write_if_changed(&file, &pretty(&merged)?)?
            }
        },
        file,
    });
    if let Some((file, merged)) = mcp {
        reports.push(InstallReport {
            change: write_if_changed(&file, &merged)?,
            file,
        });
    }
    Ok(reports)
}

/// Remove what [`install`] put into the agent's files.
///
/// # Errors
/// A file cannot be read, parsed or written, or has an unexpected shape.
pub fn uninstall(agent: Agent, homes: &Homes) -> Result<Vec<InstallReport>, String> {
    let mut reports = Vec::new();
    let file = homes.hooks_file(agent);
    reports.push(InstallReport {
        change: remove(&file)?,
        file,
    });
    if let Some(file) = homes.mcp_file(agent) {
        let change = if file.exists() {
            write_if_changed(&file, &remove_toml_block(&read_text(&file)?)?)?
        } else {
            Applied::Unchanged
        };
        reports.push(InstallReport { file, change });
    }
    Ok(reports)
}

/// What an agent's own files hold, one line per thing install would write: each hook event, and for
/// Codex the MCP block. Nothing is written.
///
/// # Errors
/// A file exists but cannot be read or parsed.
pub fn doctor(
    agent: Agent,
    setup: &Setup,
    homes: &Homes,
) -> Result<Vec<(String, HookState)>, String> {
    let mut lines: Vec<(String, HookState)> =
        diagnose_for(&read_json(&homes.hooks_file(agent))?, setup, agent)
            .into_iter()
            .map(|(event, state)| (event.to_owned(), state))
            .collect();
    if let Some(file) = homes.mcp_file(agent) {
        let text = read_text(&file)?;
        let state = match block_range(&text)? {
            None => HookState::Missing,
            Some((begin, end)) if text[begin..end] == setup.codex_mcp_toml(&homes.codex_dir()) => {
                HookState::Installed
            }
            Some(_) => {
                HookState::Stale("the block differs from what install would write".to_owned())
            }
        };
        lines.push(("mcp server".to_owned(), state));
    }
    Ok(lines)
}

/// Claude Code settings of the project `dir` is in that also hold this program's hooks, besides
/// `installed`. The client runs every one, so each call is judged, asked about and recorded twice.
#[must_use]
pub fn also_installed_in(dir: &Path, installed: &Path) -> Vec<PathBuf> {
    dir.ancestors()
        .flat_map(|d| {
            ["settings.json", "settings.local.json"].map(|name| d.join(".claude").join(name))
        })
        .filter(|file| file != installed)
        .filter(|file| {
            read_json(file).is_ok_and(|settings| {
                EVENTS.iter().any(|(event, _)| {
                    settings["hooks"][*event]
                        .as_array()
                        .is_some_and(|entries| entries.iter().any(is_ours))
                })
            })
        })
        .collect()
}

fn read_text(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

#[cfg(test)]
mod tests;
