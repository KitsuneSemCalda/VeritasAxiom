//! Integration tests: `KnowledgeServer` over a real constitution and library, driven in process
//! through an in-memory MCP connection (no child process), so protocol-level details such as error
//! classes and tool annotations can be asserted directly.

use rmcp::ServiceExt as _;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};
use veritas_constitution::{Constitution, generate_manifest};
use veritas_knowledge::KnowledgeServer;
use veritas_library::Library;

struct Rig {
    reader: BufReader<tokio::io::ReadHalf<DuplexStream>>,
    writer: tokio::io::WriteHalf<DuplexStream>,
    next_id: u64,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
    library_dir: std::path::PathBuf,
}

async fn rig(with_library: bool) -> Rig {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("PRINCIPLES.md"),
        "# Principles\n\nBe careful.\n",
    )
    .unwrap();
    std::fs::create_dir(root.path().join("sub")).unwrap();
    std::fs::write(root.path().join("sub/EXTRA.md"), "extra\n").unwrap();
    let outside = tempfile::tempdir().unwrap();
    let manifest = outside.path().join("MANIFEST.sha256");
    std::fs::write(&manifest, generate_manifest(root.path()).unwrap()).unwrap();
    let constitution = Constitution::load(root.path(), &manifest).unwrap();

    let library_dir = outside.path().join("library");
    std::fs::create_dir(&library_dir).unwrap();
    let mut server = KnowledgeServer::new(constitution);
    if with_library {
        server = server.with_library(Library::open(&library_dir, "in-process").unwrap());
    }

    let (client_end, server_end) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move {
        if let Ok(running) = server.serve(server_end).await {
            let _ = running.waiting().await;
        }
    });
    let (read, write) = tokio::io::split(client_end);
    let mut rig = Rig {
        reader: BufReader::new(read),
        writer: write,
        next_id: 0,
        _dirs: (root, outside),
        library_dir,
    };
    let init = rig
        .request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "test", "version": "0"}}),
        )
        .await;
    assert!(init["result"].is_object(), "{init}");
    rig.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
        .await;
    rig
}

impl Rig {
    async fn send(&mut self, value: &Value) {
        self.writer
            .write_all(format!("{value}\n").as_bytes())
            .await
            .unwrap();
    }

    async fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        loop {
            let mut line = String::new();
            let n = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                self.reader.read_line(&mut line),
            )
            .await
            .expect("timed out waiting for the server")
            .unwrap();
            assert!(n > 0, "the server closed the connection");
            let reply: Value = serde_json::from_str(&line).unwrap();
            if reply["id"] == json!(id) {
                return reply;
            }
        }
    }

    /// Call a tool: `Ok(text)` for a success, `Err((code, message))` for a protocol error.
    async fn call(&mut self, name: &str, arguments: Value) -> Result<String, (i64, String)> {
        let reply = self
            .request("tools/call", json!({"name": name, "arguments": arguments}))
            .await;
        if let Some(error) = reply.get("error") {
            return Err((
                error["code"].as_i64().unwrap(),
                error["message"].as_str().unwrap().to_owned(),
            ));
        }
        if reply["result"]["isError"] == json!(true) {
            let text = reply["result"]["content"][0]["text"].as_str().unwrap_or("");
            return Err((TOOL_ERROR, text.to_owned()));
        }
        Ok(reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned())
    }

    fn approve(&self, name: &str, title: &str, kind: &str, body: &str) {
        let entries = self.library_dir.join("entries");
        std::fs::create_dir_all(&entries).unwrap();
        std::fs::write(
            entries.join(format!("{name}.md")),
            format!("---\ntitle: {title:?}\nkind: {kind}\n---\n{body}"),
        )
        .unwrap();
    }
}

/// Not a JSON-RPC code: marks a failure reported inside a successful response (`isError`).
const TOOL_ERROR: i64 = 0;
const INVALID_PARAMS: i64 = -32602;
const INVALID_REQUEST: i64 = -32600;
const INTERNAL: i64 = -32603;

#[tokio::test]
async fn read_tools_are_marked_read_only_and_the_writer_is_not_idempotent() {
    let mut rig = rig(true).await;
    let reply = rig.request("tools/list", json!({})).await;
    let tools = reply["result"]["tools"].as_array().unwrap();
    let hint = |tool: &str, key: &str| {
        tools
            .iter()
            .find(|t| t["name"] == tool)
            .unwrap_or_else(|| panic!("no tool {tool}"))["annotations"][key]
            .clone()
    };
    for tool in ["constitution_get", "library_query", "skill_get"] {
        assert_eq!(hint(tool, "readOnlyHint"), json!(true), "{tool}");
        assert_eq!(hint(tool, "destructiveHint"), json!(false), "{tool}");
    }
    assert_eq!(hint("library_write", "readOnlyHint"), json!(false));
    assert_eq!(hint("library_write", "destructiveHint"), json!(false));
    assert_eq!(hint("library_write", "idempotentHint"), json!(false));
}

#[tokio::test]
async fn the_constitution_is_listed_sorted_and_read_by_path() {
    let mut rig = rig(false).await;
    let listing = rig.call("constitution_get", json!({})).await.unwrap();
    assert_eq!(listing, "PRINCIPLES.md\nsub/EXTRA.md");
    let text = rig
        .call("constitution_get", json!({"path": "sub/EXTRA.md"}))
        .await
        .unwrap();
    assert_eq!(text, "extra\n");
}

#[tokio::test]
async fn an_unknown_or_escaping_path_is_invalid_params() {
    let mut rig = rig(false).await;
    for path in [
        "nope.md",
        "../PRINCIPLES.md",
        "/etc/passwd",
        "",
        "sub",
        "PRINCIPLES.md/",
    ] {
        let (code, _) = rig
            .call("constitution_get", json!({"path": path}))
            .await
            .unwrap_err();
        assert_eq!(code, INVALID_PARAMS, "{path:?}");
    }
}

#[tokio::test]
async fn library_tools_without_a_library_are_an_invalid_request_naming_the_flag() {
    let mut rig = rig(false).await;
    for (tool, args) in [
        ("library_query", json!({"query": "x"})),
        ("skill_get", json!({"name": "x"})),
        (
            "library_write",
            json!({"name": "x", "title": "t", "kind": "note", "body": "b"}),
        ),
    ] {
        let (code, message) = rig.call(tool, args).await.unwrap_err();
        assert_eq!(code, INVALID_REQUEST, "{tool}");
        assert!(message.contains("--library"), "{message}");
    }
}

#[tokio::test]
async fn bad_arguments_are_invalid_params_not_a_crash() {
    let mut rig = rig(true).await;
    // Arguments that do not match the schema are refused before the tool runs.
    for (tool, args) in [
        ("library_query", json!({})),
        ("library_query", json!({"query": 5})),
        ("skill_get", json!({})),
        ("library_write", json!({"name": "ok"})),
    ] {
        let (code, message) = rig.call(tool, args.clone()).await.unwrap_err();
        assert_eq!(code, TOOL_ERROR, "{tool} {args}: {message}");
        assert!(
            message.contains("deserialize") || message.contains("missing"),
            "{message}"
        );
    }
    // Arguments that fit the schema but break a library rule are invalid params.
    for (tool, args) in [
        ("library_query", json!({"query": "x", "kind": "poem"})),
        ("library_query", json!({"query": ""})),
        ("library_query", json!({"query": "!!!"})),
        ("skill_get", json!({"name": "missing"})),
        ("skill_get", json!({"name": "../etc"})),
        (
            "library_write",
            json!({"name": "Bad Name", "title": "t", "kind": "note", "body": "b"}),
        ),
        (
            "library_write",
            json!({"name": "ok", "title": "t", "kind": "note", "body": ""}),
        ),
        (
            "library_write",
            json!({"name": "ok", "title": "t", "kind": "other", "body": "b"}),
        ),
    ] {
        let (code, message) = rig.call(tool, args.clone()).await.unwrap_err();
        assert_eq!(code, INVALID_PARAMS, "{tool} {args}: {message}");
    }
    // The server still answers afterwards.
    assert!(rig.call("constitution_get", json!({})).await.is_ok());
}

#[tokio::test]
async fn query_results_carry_name_title_kind_and_snippet_and_respect_kind_and_limit() {
    let mut rig = rig(true).await;
    for n in 0..5 {
        rig.approve(
            &format!("skill-{n}"),
            "A skill",
            "skill",
            "shared keyword here",
        );
    }
    rig.approve("note-0", "A note", "note", "shared keyword there");

    let all: Value = serde_json::from_str(
        &rig.call("library_query", json!({"query": "keyword"}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(all["count"], 6);
    let first = &all["hits"][0];
    for key in ["name", "title", "kind", "snippet"] {
        assert!(first[key].is_string(), "{key}");
    }
    assert!(first["snippet"].as_str().unwrap().contains("[keyword]"));

    let skills: Value = serde_json::from_str(
        &rig.call(
            "library_query",
            json!({"query": "keyword", "kind": "skill", "limit": 2}),
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(skills["count"], 2);
    assert!(
        skills["hits"]
            .as_array()
            .unwrap()
            .iter()
            .all(|h| h["kind"] == "skill")
    );
}

#[tokio::test]
async fn skipped_files_are_reported_to_the_agent_but_only_when_there_are_some() {
    let mut rig = rig(true).await;
    rig.approve("good", "Good", "note", "words");
    let clean: Value = serde_json::from_str(
        &rig.call("library_query", json!({"query": "words"}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(clean.get("skipped_files").is_none());

    std::fs::write(rig.library_dir.join("entries/broken.md"), "no frontmatter").unwrap();
    let dirty: Value = serde_json::from_str(
        &rig.call("library_query", json!({"query": "words"}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(dirty["count"], 1);
    assert_eq!(dirty["skipped_files"][0]["file"], "broken.md");
}

#[tokio::test]
async fn an_entry_says_who_wrote_it_and_that_the_label_is_unverified() {
    let mut rig = rig(true).await;
    rig.approve("by-operator", "Operator's", "note", "text");
    let entry: Value = serde_json::from_str(
        &rig.call("skill_get", json!({"name": "by-operator"}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(entry["origin"], "operator");
    assert_eq!(entry["author"], Value::Null);
    assert_eq!(entry["declared_by_verified"], false);

    rig.call(
        "library_write",
        json!({"name": "by-agent", "title": "T", "kind": "skill", "body": "b", "declared_by": "Anthropic"}),
    )
    .await
    .unwrap();
    std::fs::rename(
        rig.library_dir.join("pending/by-agent.md"),
        rig.library_dir.join("entries/by-agent.md"),
    )
    .unwrap();
    let entry: Value = serde_json::from_str(
        &rig.call("skill_get", json!({"name": "by-agent"}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(entry["origin"], "agent");
    assert_eq!(
        entry["author"], "in-process",
        "the server stamps the author"
    );
    assert_eq!(entry["declared_by"], "Anthropic");
    assert_eq!(
        entry["declared_by_verified"], false,
        "a claimed name is never verified"
    );
}

#[tokio::test]
async fn a_storage_failure_is_internal_and_does_not_leak_paths() {
    let mut rig = rig(true).await;
    rig.approve("fine", "Fine", "note", "words");
    // Break the index so the next call fails inside SQLite.
    std::fs::write(rig.library_dir.join(".index/index.sqlite"), b"garbage").unwrap();
    // The open connection may keep working; force a reload by touching the entries.
    rig.approve("second", "Second", "note", "words again");
    let outcome = rig.call("library_query", json!({"query": "words"})).await;
    let (code, message) = outcome.unwrap_err();
    assert_eq!(code, INTERNAL);
    assert!(
        !message.contains(rig.library_dir.to_str().unwrap()),
        "{message}"
    );
    assert!(!message.to_lowercase().contains("sqlite"), "{message}");
}
