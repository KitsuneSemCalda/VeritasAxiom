//! A minimal MCP client over a child process's stdio, shared by the end-to-end tests of both
//! servers (`#[path]`-included from `veritas-engine`). Standard library only: reads happen on a
//! thread so a hung server fails the test with its stderr instead of hanging the run.

#![allow(dead_code, missing_docs)]

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub const TIMEOUT: Duration = Duration::from_secs(20);

/// What a tool call came back as.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// A successful result: the text of its first content block.
    Ok(String),
    /// A result flagged `isError`.
    ToolError(String),
    /// A JSON-RPC error response.
    Rpc(String),
}

impl Outcome {
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok(_))
    }

    /// The text of a successful call, panicking with the outcome otherwise.
    pub fn text(&self) -> &str {
        match self {
            Self::Ok(text) => text,
            other => panic!("expected success, got {other:?}"),
        }
    }

    /// The text of a successful call parsed as JSON.
    pub fn json(&self) -> Value {
        serde_json::from_str(self.text())
            .unwrap_or_else(|e| panic!("not JSON ({e}): {}", self.text()))
    }
}

pub struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    stderr: Arc<Mutex<String>>,
    readers: Vec<std::thread::JoinHandle<()>>,
    next_id: u64,
}

impl Server {
    /// Start the process without any handshake.
    pub fn spawn(exe: &str, args: &[OsString]) -> Self {
        Self::spawn_in(exe, args, None, &[])
    }

    /// Start the process in `cwd` with `env` set. The harness's session id is removed from the
    /// environment first, so a test sees only what it sets.
    pub fn spawn_in(
        exe: &str,
        args: &[OsString],
        cwd: Option<&Path>,
        env: &[(&str, &str)],
    ) -> Self {
        let mut command = Command::new(exe);
        command
            .args(args)
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("XDG_STATE_HOME")
            .env_remove("HOME")
            .env_remove("LOCALAPPDATA");
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        for (name, value) in env {
            command.env(name, value);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| panic!("cannot start {exe}: {e}"));
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        let out_reader = std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { return };
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        let stderr = Arc::new(Mutex::new(String::new()));
        let mut pipe = child.stderr.take().unwrap();
        let sink = Arc::clone(&stderr);
        let err_reader = std::thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            while let Ok(n) = pipe.read(&mut buffer) {
                if n == 0 {
                    return;
                }
                let mut text = sink.lock().unwrap();
                if text.len() < 1 << 20 {
                    text.push_str(&String::from_utf8_lossy(&buffer[..n]));
                }
            }
        });
        let stdin = child.stdin.take();
        Self {
            child,
            stdin,
            lines,
            stderr,
            readers: vec![out_reader, err_reader],
            next_id: 0,
        }
    }

    /// Start and complete the MCP handshake.
    pub fn start(exe: &str, args: &[OsString]) -> Self {
        Self::start_in(exe, args, None, &[])
    }

    /// [`Server::spawn_in`] and the handshake.
    pub fn start_in(
        exe: &str,
        args: &[OsString],
        cwd: Option<&Path>,
        env: &[(&str, &str)],
    ) -> Self {
        let mut server = Self::spawn_in(exe, args, cwd, env);
        let reply = server.request(
            "initialize",
            json!({"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "e2e", "version": "0"}}),
        );
        assert!(
            reply.get("result").is_some(),
            "initialize failed: {reply}\n{}",
            server.stderr()
        );
        server.notify("notifications/initialized");
        server
    }

    /// The process id, to read its memory from the operating system.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn stderr(&self) -> String {
        self.stderr.lock().unwrap().clone()
    }

    pub fn send_raw(&mut self, text: &str) {
        let stdin = self.stdin.as_mut().expect("stdin closed");
        // A server that already exited makes the write fail; the caller checks liveness itself.
        let _ = stdin.write_all(text.as_bytes());
        let _ = stdin.write_all(b"\n");
        let _ = stdin.flush();
    }

    pub fn notify(&mut self, method: &str) {
        self.send_raw(&json!({"jsonrpc": "2.0", "method": method}).to_string());
    }

    /// The next line of stdout parsed as JSON, or `None` on timeout or when the server closed.
    pub fn read_json(&mut self, wait: Duration) -> Option<Value> {
        match self.lines.recv_timeout(wait) {
            // A non-JSON line on stdout would corrupt the protocol: that is a failure.
            Ok(line) => Some(serde_json::from_str(&line).unwrap_or_else(|_| {
                panic!("non-JSON on stdout: {line:?}\nstderr: {}", self.stderr())
            })),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => None,
        }
    }

    /// Send a request and wait for the response with the same id.
    pub fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send_raw(
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string(),
        );
        loop {
            let Some(reply) = self.read_json(TIMEOUT) else {
                panic!(
                    "no response to {method} (server alive: {})\nstderr: {}",
                    self.alive(),
                    self.stderr()
                );
            };
            if reply.get("id") == Some(&json!(id)) {
                return reply;
            }
        }
    }

    pub fn tool(&mut self, name: &str, arguments: Value) -> Outcome {
        let reply = self.request("tools/call", json!({"name": name, "arguments": arguments}));
        if let Some(error) = reply.get("error") {
            return Outcome::Rpc(error["message"].as_str().unwrap_or("").to_owned());
        }
        let result = &reply["result"];
        let text = result["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        if result["isError"] == json!(true) {
            Outcome::ToolError(text)
        } else {
            Outcome::Ok(text)
        }
    }

    pub fn tool_names(&mut self) -> Vec<String> {
        let reply = self.request("tools/list", json!({}));
        let mut names: Vec<String> = reply["result"]["tools"]
            .as_array()
            .unwrap_or_else(|| panic!("no tools in {reply}"))
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        names
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Wait for the process to exit.
    pub fn exit(&mut self, wait: Duration) -> Option<ExitStatus> {
        self.stdin = None;
        let deadline = Instant::now() + wait;
        while Instant::now() < deadline {
            if let Ok(Some(status)) = self.child.try_wait() {
                // The pipes are at EOF once the process is gone; wait until the reader threads
                // have copied everything, or the output read right after could be incomplete.
                for reader in self.readers.drain(..) {
                    let _ = reader.join();
                }
                return Some(status);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Run a binary that is expected to exit on its own (a refusal or a one-shot mode).
pub fn run_to_exit(exe: &str, args: &[OsString]) -> (Option<i32>, String, String) {
    let mut server = Server::spawn(exe, args);
    let status = server
        .exit(TIMEOUT)
        .unwrap_or_else(|| panic!("did not exit\nstderr: {}", server.stderr()));
    let mut stdout = String::new();
    while let Ok(line) = server.lines.try_recv() {
        stdout.push_str(&line);
        stdout.push('\n');
    }
    (status.code(), stdout, server.stderr())
}

/// A constitution tree, its manifest kept outside it, and an empty library, in one temp dir.
pub struct Fixture {
    pub temp: tempfile::TempDir,
    pub constitution: PathBuf,
    pub manifest: PathBuf,
    pub library: PathBuf,
}

impl Fixture {
    pub fn new(files: &[(&str, &str)]) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let constitution = temp.path().join("constitution");
        let library = temp.path().join("library");
        std::fs::create_dir(&constitution).unwrap();
        std::fs::create_dir(&library).unwrap();
        for (name, text) in files {
            std::fs::write(constitution.join(name), text).unwrap();
        }
        let fixture = Self {
            manifest: temp.path().join("MANIFEST.sha256"),
            temp,
            constitution,
            library,
        };
        fixture.reseal();
        fixture
    }

    /// Rewrite the manifest to match the tree as it is now.
    pub fn reseal(&self) {
        std::fs::write(
            &self.manifest,
            veritas_constitution::generate_manifest(&self.constitution).unwrap(),
        )
        .unwrap();
    }

    pub fn args(&self) -> Vec<OsString> {
        vec![
            "--constitution".into(),
            self.constitution.clone().into(),
            "--manifest".into(),
            self.manifest.clone().into(),
        ]
    }

    pub fn args_with_library(&self) -> Vec<OsString> {
        let mut args = self.args();
        args.extend([
            "--library".into(),
            self.library.clone().into(),
            "--author".into(),
            "e2e".into(),
        ]);
        args
    }

    /// Names directly under the temp dir: nothing should ever appear besides the three we made.
    pub fn top_level(&self) -> Vec<String> {
        names_in(self.temp.path())
    }
}

pub fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}
