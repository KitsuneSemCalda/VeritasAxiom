//! The Observatory with the real binary: what it shows, that it only reads, and what a hostile page
//! or process cannot get from it.

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::Server;
use serde_json::{Value, json};
use veritas_constitution::generate_manifest;

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");
const HOSTILE: &str = "<img src=x onerror=alert(1)>";

fn constitution() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../constitution")
        .canonicalize()
        .unwrap()
}

struct Site {
    root: tempfile::TempDir,
    manifest: PathBuf,
    state: PathBuf,
    ledger: PathBuf,
}

impl Site {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let manifest = root.path().join("MANIFEST.sha256");
        std::fs::write(&manifest, generate_manifest(&constitution()).unwrap()).unwrap();
        let (state, ledger) = (root.path().join("state"), root.path().join("ledger"));
        std::fs::create_dir_all(&state).unwrap();
        std::fs::create_dir_all(&ledger).unwrap();
        Self {
            root,
            manifest,
            state,
            ledger,
        }
    }

    fn base(&self) -> Vec<OsString> {
        vec![
            "--constitution".into(),
            constitution().into(),
            "--manifest".into(),
            self.manifest.clone().into(),
            "--state".into(),
            self.state.clone().into(),
            "--epistemic".into(),
            self.ledger.clone().into(),
        ]
    }

    /// A knowledge server over the ledger; it holds the ledger's lock while it lives.
    fn knowledge(&self) -> Server {
        Server::start(EXE, &self.base())
    }

    fn hook(&self, command: &str) {
        // As the settings run it: no --epistemic, which a server may be holding.
        let mut child = Command::new(EXE)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .args(&self.base()[..6])
            .args(["--hook", "pre-tool-use"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let payload = json!({"hook_event_name": "PreToolUse", "session_id": "s",
            "cwd": self.root.path(), "tool_name": "Bash", "tool_input": {"command": command}});
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.to_string().as_bytes())
            .unwrap();
        child.wait().unwrap();
    }
}

struct Running {
    child: Child,
    port: u16,
    token: String,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(site: &Site, with_ledger: bool) -> Running {
    let mut args = site.base();
    if !with_ledger {
        args.truncate(6);
    }
    let mut child = Command::new(EXE)
        .args(args)
        .arg("--observatory")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    // "Observatory (read-only): http://127.0.0.1:PORT/t/TOKEN/"
    let url = line.trim().rsplit(' ').next().unwrap().to_owned();
    let rest = url
        .strip_prefix("http://127.0.0.1:")
        .unwrap_or_else(|| panic!("{line}"));
    let (port, path) = rest.split_once('/').unwrap();
    let token = path
        .strip_prefix("t/")
        .unwrap()
        .trim_end_matches('/')
        .to_owned();
    Running {
        child,
        port: port.parse().unwrap(),
        token,
    }
}

struct Response {
    status: u16,
    headers: String,
    body: String,
}

impl Response {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("{e}: {}", self.body))
    }
}

fn raw(port: u16, request: &str) -> Response {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let _ = stream.write_all(request.as_bytes());
    let mut bytes = Vec::new();
    let _ = stream.read_to_end(&mut bytes);
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    Response {
        status: head
            .split(' ')
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        headers: head.to_owned(),
        body: body.to_owned(),
    }
}

fn get(running: &Running, path: &str) -> Response {
    raw(
        running.port,
        &format!(
            "GET /t/{}/{path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
            running.token, running.port
        ),
    )
}

fn call(server: &mut Server, arguments: Value) {
    let out = server.tool("knowledge", arguments);
    assert!(out.is_ok(), "{out:?}");
}

fn populate(server: &mut Server) {
    call(
        server,
        json!({"op": "declare", "entity": "c1", "kind": "claim", "statement": "holds(\"x\")"}),
    );
    call(
        server,
        json!({"op": "declare", "entity": HOSTILE, "kind": "claim"}),
    );
    call(
        server,
        json!({"op": "declare", "entity": "e1", "kind": "evidence"}),
    );
    call(
        server,
        json!({"op": "justify", "id": "j1", "conclusion": "c1", "premises": ["e1"], "rule": "reading"}),
    );
}

fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap_or_default(),
            )
        })
        .collect();
    files.sort();
    files
}

#[test]
fn it_shows_the_ledger_the_decisions_and_the_profiles_while_a_server_holds_the_ledger() {
    let site = Site::new();
    let mut server = site.knowledge();
    populate(&mut server);
    site.hook("git push origin main");
    site.hook("mystery --x");
    let page = start(&site, true);

    let index = get(&page, "");
    assert_eq!(index.status, 200);
    assert!(index.body.contains("Observatory"));
    assert_eq!(get(&page, "app.js").status, 200);
    assert_eq!(get(&page, "app.css").status, 200);

    let overview = get(&page, "api/overview").json();
    assert_eq!(overview["read_only"], true);
    assert_eq!(overview["ledger"]["entities"], 3, "{overview}");
    assert_eq!(overview["decisions"]["shown"], 2, "{overview}");

    let entities = get(&page, "api/entities").json();
    let names: Vec<&str> = entities["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"c1") && names.contains(&HOSTILE),
        "{names:?}"
    );

    let one = get(&page, "api/entity?name=c1").json();
    assert_eq!(one["entity"], "c1");
    assert_eq!(one["justifications"][0]["id"], "j1");

    let graph = get(&page, "api/graph").json();
    assert_eq!(graph["edges"][0]["from"], "e1");

    let decisions = get(&page, "api/decisions").json();
    let commands: Vec<String> = decisions["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["commands"].to_string())
        .collect();
    assert!(
        commands.iter().any(|c| c.contains("git push")),
        "{commands:?}"
    );
    assert!(get(&page, "api/profiles").json()["profiles"].is_array());
    assert!(get(&page, "api/promotions").json()["candidates"].is_array());
    assert!(get(&page, "api/learned").json()["reports"].is_array());
    let ledger = get(&page, "api/ledger").json();
    let shown = ledger["records"].as_array().unwrap().len() as u64;
    assert_eq!(
        ledger["total"].as_u64().unwrap(),
        shown + ledger["omitted_older"].as_u64().unwrap(),
        "{ledger}"
    );
}

#[test]
fn it_only_reads_nothing_is_created_or_changed() {
    let site = Site::new();
    let mut server = site.knowledge();
    populate(&mut server);
    site.hook("git push origin main");
    let (ledger_before, state_before) = (tree(&site.ledger), tree(&site.state));
    let page = start(&site, true);
    for path in [
        "",
        "api/overview",
        "api/entities",
        "api/entity?name=c1",
        "api/graph",
        "api/ledger",
        "api/decisions",
        "api/profiles",
        "api/promotions",
        "api/learned",
        "api/timeline",
        "api/decision?id=d000000000000",
        "api/inventory",
        "api/health",
        "api/replays",
        "api/interventions",
    ] {
        assert_eq!(get(&page, path).status, 200, "{path}");
    }
    // Writing verbs are refused.
    for verb in ["POST", "PUT", "DELETE", "PATCH"] {
        let r = raw(
            page.port,
            &format!(
                "{verb} /t/{}/api/overview HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Length: 0\r\n\r\n",
                page.token, page.port
            ),
        );
        assert_eq!(r.status, 405, "{verb}");
    }
    assert_eq!(
        tree(&site.ledger),
        ledger_before,
        "the ledger directory changed"
    );
    assert_eq!(
        tree(&site.state),
        state_before,
        "the state directory changed"
    );
}

#[test]
fn it_listens_on_loopback_and_the_token_is_random_per_run() {
    let site = Site::new();
    let (a, b) = (start(&site, false), start(&site, false));
    assert_eq!(a.token.len(), 32);
    assert!(a.token.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(a.token, b.token);
    assert_ne!(a.port, b.port);
}

#[test]
fn a_wrong_token_a_wrong_host_a_cross_origin_request_and_bad_requests_get_the_same_refusal() {
    let site = Site::new();
    let page = start(&site, false);
    let p = page.port;
    let ok_host = format!("Host: 127.0.0.1:{p}");
    let t = &page.token;

    assert_eq!(get(&page, "api/overview").status, 200);
    let cases: Vec<(&str, String, u16)> = vec![
        (
            "wrong token",
            format!(
                "GET /t/{}/api/overview HTTP/1.1\r\n{ok_host}\r\n\r\n",
                "0".repeat(32)
            ),
            404,
        ),
        (
            "no token",
            format!("GET /api/overview HTTP/1.1\r\n{ok_host}\r\n\r\n"),
            404,
        ),
        (
            "short token",
            format!(
                "GET /t/{}/api/overview HTTP/1.1\r\n{ok_host}\r\n\r\n",
                &t[..31]
            ),
            404,
        ),
        (
            "rebinding host",
            format!("GET /t/{t}/api/overview HTTP/1.1\r\nHost: evil.example:{p}\r\n\r\n"),
            403,
        ),
        (
            "host without port",
            format!("GET /t/{t}/api/overview HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
            403,
        ),
        (
            "another port",
            format!(
                "GET /t/{t}/api/overview HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
                p.wrapping_add(1)
            ),
            403,
        ),
        (
            "no host",
            format!("GET /t/{t}/api/overview HTTP/1.1\r\n\r\n"),
            403,
        ),
        (
            "two hosts",
            format!("GET /t/{t}/api/overview HTTP/1.1\r\n{ok_host}\r\n{ok_host}\r\n\r\n"),
            400,
        ),
        (
            "an origin",
            format!(
                "GET /t/{t}/api/overview HTTP/1.1\r\n{ok_host}\r\nOrigin: http://evil.example\r\n\r\n"
            ),
            403,
        ),
        (
            "cross-site",
            format!(
                "GET /t/{t}/api/overview HTTP/1.1\r\n{ok_host}\r\nSec-Fetch-Site: cross-site\r\n\r\n"
            ),
            403,
        ),
        (
            "same-site",
            format!(
                "GET /t/{t}/api/overview HTTP/1.1\r\n{ok_host}\r\nSec-Fetch-Site: same-site\r\n\r\n"
            ),
            403,
        ),
        (
            "traversal",
            format!("GET /t/{t}/../../etc/passwd HTTP/1.1\r\n{ok_host}\r\n\r\n"),
            404,
        ),
        (
            "unknown route",
            format!("GET /t/{t}/api/secrets HTTP/1.1\r\n{ok_host}\r\n\r\n"),
            404,
        ),
        ("not http", "hello\r\n\r\n".to_owned(), 400),
        (
            "http 2 line",
            format!("GET /t/{t}/ HTTP/2.0\r\n{ok_host}\r\n\r\n"),
            400,
        ),
        (
            "a header without a colon",
            format!("GET /t/{t}/ HTTP/1.1\r\n{ok_host}\r\nnonsense\r\n\r\n"),
            400,
        ),
        (
            "a nul in the name",
            format!("GET /t/{t}/api/entity?name=%00 HTTP/1.1\r\n{ok_host}\r\n\r\n"),
            400,
        ),
        (
            "bad escape",
            format!("GET /t/{t}/api/entity?name=%zz HTTP/1.1\r\n{ok_host}\r\n\r\n"),
            400,
        ),
        (
            "invalid utf-8",
            format!("GET /t/{t}/api/entity?name=%ff%fe HTTP/1.1\r\n{ok_host}\r\n\r\n"),
            400,
        ),
        (
            "a name too long",
            format!(
                "GET /t/{t}/api/entity?name={} HTTP/1.1\r\n{ok_host}\r\n\r\n",
                "a".repeat(200)
            ),
            400,
        ),
        (
            "a huge head",
            format!(
                "GET /t/{t}/ HTTP/1.1\r\n{ok_host}\r\nX: {}\r\n\r\n",
                "a".repeat(20_000)
            ),
            431,
        ),
    ];
    for (what, request, want) in cases {
        let r = raw(p, &request);
        assert_eq!(r.status, want, "{what}: {}", r.headers);
        assert_eq!(r.body, "no\n", "{what} said more than the refusal");
        assert!(
            !r.headers.to_lowercase().contains("access-control-allow"),
            "{what}: a CORS header"
        );
    }
    // Same Host through the other name this server answers to.
    let r = raw(
        p,
        &format!("GET /t/{t}/api/overview HTTP/1.1\r\nHost: localhost:{p}\r\n\r\n"),
    );
    assert_eq!(r.status, 200);
    // A request with a plain same-origin fetch header is fine.
    let r = raw(
        p,
        &format!(
            "GET /t/{t}/api/overview HTTP/1.1\r\n{ok_host}\r\nSec-Fetch-Site: same-origin\r\n\r\n"
        ),
    );
    assert_eq!(r.status, 200);
}

#[test]
fn every_answer_carries_the_policy_that_keeps_stored_text_inert() {
    let site = Site::new();
    let page = start(&site, false);
    for path in ["", "app.js", "app.css", "api/overview"] {
        let r = get(&page, path);
        let h = r.headers.to_lowercase();
        let csp = h
            .lines()
            .find(|l| l.starts_with("content-security-policy"))
            .unwrap_or_else(|| panic!("{path}: {h}"));
        assert!(
            csp.contains("default-src 'none'") && csp.contains("script-src 'self'"),
            "{csp}"
        );
        assert!(
            !csp.contains("unsafe-inline") && !csp.contains("unsafe-eval"),
            "{csp}"
        );
        assert!(
            h.contains("x-content-type-options: nosniff") && h.contains("cache-control: no-store"),
            "{path}"
        );
        assert!(
            h.contains("x-frame-options: deny") && h.contains("referrer-policy: no-referrer"),
            "{path}"
        );
    }
    let json = get(&page, "api/overview").headers.to_lowercase();
    assert!(json.contains("application/json"));
}

#[test]
fn the_page_has_no_way_to_run_what_an_agent_wrote() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/observatory");
    let js = std::fs::read_to_string(dir.join("app.js")).unwrap();
    for banned in [
        "innerHTML",
        "outerHTML",
        "insertAdjacentHTML",
        "document.write",
        "eval(",
        "new Function",
        "setTimeout('",
        "setTimeout(\"",
        "srcdoc",
        "javascript:",
    ] {
        assert!(!js.contains(banned), "app.js uses {banned}");
    }
    let html = std::fs::read_to_string(dir.join("index.html"))
        .unwrap()
        .to_lowercase();
    assert!(!html.contains("<script>"), "an inline script");
    assert!(
        html.matches("<script")
            .all(|_| html.contains("<script src=")),
        "{html}"
    );
    for attr in [" onclick", " onload", " onerror", " style="] {
        assert!(!html.contains(attr), "index.html has {attr}");
    }
    // The hostile name is data: it comes back as a JSON string, and the page writes it as text.
    let site = Site::new();
    let mut server = site.knowledge();
    populate(&mut server);
    let page = start(&site, true);
    let r = get(
        &page,
        &format!(
            "api/entity?name={}",
            "%3Cimg%20src%3Dx%20onerror%3Dalert(1)%3E"
        ),
    );
    assert_eq!(r.json()["entity"], HOSTILE);
    assert!(r.headers.to_lowercase().contains("application/json"));
}

#[test]
fn without_a_ledger_or_with_a_damaged_one_it_says_so_and_keeps_serving() {
    let site = Site::new();
    let page = start(&site, false);
    let e = get(&page, "api/entities").json();
    assert!(e["error"].as_str().unwrap().contains("--epistemic"), "{e}");
    assert_eq!(get(&page, "api/overview").status, 200);
    assert!(get(&page, "api/decisions").json()["decisions"].is_array());
    drop(page);

    std::fs::write(site.ledger.join("epistemic.jsonl"), "{ not a ledger\n").unwrap();
    let page = start(&site, true);
    let e = get(&page, "api/entities").json();
    assert!(e["error"].as_str().unwrap().contains("line 1"), "{e}");
    let o = get(&page, "api/overview");
    assert_eq!(o.status, 200);
    assert!(o.json()["ledger"]["error"].is_string());
    assert_eq!(get(&page, "api/profiles").status, 200);
}

#[test]
fn a_connection_that_never_finishes_its_request_is_cut_and_the_server_stays_usable() {
    let site = Site::new();
    let page = start(&site, false);
    let mut slow = TcpStream::connect(("127.0.0.1", page.port)).unwrap();
    slow.write_all(b"GET /t/x/ HTTP/1.1\r\nHost: 127.0.0.1")
        .unwrap();
    // It sends a byte every second, which would keep a per-read timeout alive forever.
    let started = Instant::now();
    let mut cut = false;
    while started.elapsed() < Duration::from_secs(12) {
        std::thread::sleep(Duration::from_secs(1));
        if slow.write_all(b"x").is_err() {
            cut = true;
            break;
        }
        slow.set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        let mut one = [0_u8; 64];
        if matches!(slow.read(&mut one), Ok(n) if n > 0) {
            cut = true;
            break;
        }
    }
    assert!(
        cut,
        "a slow client held its connection for {:?}",
        started.elapsed()
    );
    assert_eq!(get(&page, "api/overview").status, 200);
}

#[test]
fn it_refuses_new_connections_beyond_its_limit_instead_of_growing() {
    let site = Site::new();
    let page = start(&site, false);
    let idle: Vec<TcpStream> = (0..16)
        .map(|_| TcpStream::connect(("127.0.0.1", page.port)).unwrap())
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    let r = raw(
        page.port,
        &format!(
            "GET /t/{}/api/overview HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
            page.token, page.port
        ),
    );
    assert_eq!(r.status, 503, "{}", r.headers);
    drop(idle);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(get(&page, "api/overview").status, 200);
}

#[test]
fn it_cannot_be_combined_and_port_needs_it() {
    let site = Site::new();
    let run = |extra: &[&str]| {
        Command::new(EXE)
            .args(site.base())
            .args(extra)
            .output()
            .unwrap()
    };
    let out = run(&["--observatory", "--scan"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot be combined"));
    let out = run(&["--port", "80"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--observatory"));
}

#[test]
fn a_decision_links_to_the_entities_it_consulted_and_says_which_no_longer_exist() {
    let site = Site::new();
    let mut server = site.knowledge();
    populate(&mut server);
    let entry = |consulted: &[&str]| veritas_engine::decisions::Entry {
        at: 1,
        source: "hook".into(),
        session: "abcd1234".into(),
        tool: "Bash".into(),
        commands: vec!["git push".into()],
        actions: vec!["push".into()],
        decision: "allow".into(),
        per_action: vec![],
        owed: vec![],
        consulted: consulted.iter().map(|s| (*s).to_owned()).collect(),
        cid: None,
        rid: None,
        unlisted: vec![],
    };
    veritas_engine::decisions::record(
        &site.state,
        &entry(&["c1", "obs:tests_passed:aaaaaaaaaaaa"]),
    )
    .unwrap();
    // A line written by an older engine has no such field at all.
    let file = site.state.join("decisions.jsonl");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str("{\"at\":2,\"source\":\"hook\",\"session\":\"-\",\"tool\":\"Bash\",\"commands\":[],\"actions\":[],\"decision\":\"allow\",\"per_action\":[],\"owed\":[]}\n");
    std::fs::write(&file, text).unwrap();

    let page = start(&site, true);
    let body = get(&page, "api/decisions").json();
    let first = &body["decisions"][0];
    assert_eq!(
        first["consulted"],
        json!(["c1", "obs:tests_passed:aaaaaaaaaaaa"])
    );
    assert_eq!(body["decisions"][1]["consulted"], json!([]), "{body}");
    assert_eq!(body["entities"]["c1"]["found"], true, "{body}");
    assert_eq!(body["entities"]["c1"]["kind"], "claim", "{body}");
    assert_eq!(
        body["entities"]["obs:tests_passed:aaaaaaaaaaaa"],
        json!({"found": false}),
        "a name whose entity is gone is not linked"
    );
    // Without the ledger the names stay and nothing is claimed about them.
    let bare = start(&site, false);
    let body = get(&bare, "api/decisions").json();
    assert_eq!(body["entities"]["c1"]["found"], false, "{body}");
}
