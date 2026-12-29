//! A read-only view of what the system knows and decided, served on this machine only.
//!
//! It reads files and changes nothing: the epistemic ledger (without taking its lock, so it works
//! while a server holds it), the capability registry, the record of decisions and the promotion
//! counts. A person opens it in a browser; an agent has no use for it and no way to reach it, since
//! the address carries a random token printed only to the operator's terminal.
//!
//! What a hostile page or process could try, and what answers it:
//!
//! - **DNS rebinding.** A page on another origin that resolves its name to `127.0.0.1` sends its own
//!   `Host`. Only the two names of this server are accepted, and the path needs the token.
//! - **Cross-origin reads.** A request with an `Origin`, or a `Sec-Fetch-Site` other than
//!   `same-origin`/`none`, is refused, and no CORS header is ever sent.
//! - **Anything but reading.** Only `GET` and `HEAD`; nothing in a request changes any state.
//! - **Injection through stored text.** Statements, justifications and commands are written by
//!   agents. The page puts every one in with `textContent`, and the policy allows scripts and styles
//!   from this origin only, none inline.
//! - **Exhaustion.** One request per connection, an 8 KiB head, five seconds to send it, sixteen
//!   connections at once, and every list is capped.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value as Json, json};
use veritas_infer::Model;

use crate::store::Store;

mod trace;

const INDEX: &str = include_str!("observatory/index.html");
const SCRIPT: &str = include_str!("observatory/app.js");
const STYLE: &str = include_str!("observatory/app.css");

const HEAD_LIMIT: usize = 8 * 1024;
const IO_TIME: Duration = Duration::from_secs(5);
const MAX_CONNECTIONS: usize = 16;
const ENTITIES_LIMIT: usize = 2000;
const NODES_LIMIT: usize = 300;
const LEDGER_DEFAULT: usize = 200;
const LEDGER_MAX: usize = 1000;
const DECISIONS_DEFAULT: usize = 300;
const DECISIONS_MAX: usize = 2000;

/// What to show, and from where.
pub struct Observatory<'a> {
    /// The constitution's model, to label entities.
    pub model: &'a Model,
    /// The constitution's version, shown on the overview.
    pub version: crate::names::ConstitutionVersion,
    /// The hooks' state directory: decisions, the registry, the promotion counts.
    pub state: Option<PathBuf>,
    /// The epistemic ledger's directory.
    pub epistemic: Option<PathBuf>,
    /// The activity log's directory.
    pub log: Option<PathBuf>,
    /// The operator's skills.
    pub skills: Option<PathBuf>,
    /// The knowledge library.
    pub library: Option<PathBuf>,
}

/// One answer.
#[derive(Debug)]
pub struct Reply {
    /// The HTTP status.
    pub status: u16,
    /// The content type.
    pub content_type: &'static str,
    /// The body.
    pub body: Vec<u8>,
}

impl Reply {
    fn json(value: &Json) -> Self {
        Self {
            status: 200,
            content_type: "application/json; charset=utf-8",
            body: serde_json::to_vec(value).unwrap_or_default(),
        }
    }

    fn text(status: u16, content_type: &'static str, body: &str) -> Self {
        Self {
            status,
            content_type,
            body: body.as_bytes().to_vec(),
        }
    }

    fn refuse(status: u16) -> Self {
        // One body for every refusal and for a wrong token: nothing to learn from the difference.
        Self::text(status, "text/plain; charset=utf-8", "no\n")
    }
}

/// The parts of a request head the server looks at.
struct Head {
    method: String,
    path: String,
    query: String,
    host: Option<String>,
    origin: bool,
    site: Option<String>,
}

fn parse_head(raw: &str) -> Result<Head, u16> {
    let mut lines = raw.split("\r\n");
    let first = lines.next().ok_or(400_u16)?;
    let mut parts = first.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(400);
    };
    if !matches!(version, "HTTP/1.1" | "HTTP/1.0") {
        return Err(400);
    }
    if !target.starts_with('/') || target.chars().any(|c| c.is_control() || c == '#') {
        return Err(400);
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let (mut host, mut origin, mut site) = (None, false, None);
    for line in lines.take_while(|l| !l.is_empty()).take(64) {
        let (name, value) = line.split_once(':').ok_or(400_u16)?;
        let value = value.trim().to_owned();
        let name = name.to_ascii_lowercase();
        // A second Host is a request two parties would read differently: refused.
        if name == "host" && host.replace(value.clone()).is_some() {
            return Err(400);
        }
        match name.as_str() {
            "origin" => origin = true,
            "sec-fetch-site" => site = Some(value),
            _ => {}
        }
    }
    Ok(Head {
        method: method.to_owned(),
        path: path.to_owned(),
        query: query.to_owned(),
        host,
        origin,
        site,
    })
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'%' => {
                let hex = std::str::from_utf8(bytes.get(at + 1..at + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                at += 3;
            }
            b'+' => {
                out.push(b' ');
                at += 1;
            }
            byte => {
                out.push(byte);
                at += 1;
            }
        }
    }
    let text = String::from_utf8(out).ok()?;
    (!text.chars().any(char::is_control)).then_some(text)
}

fn param(query: &str, name: &str) -> Option<String> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .and_then(|(_, value)| percent_decode(value))
}

fn limit(query: &str, default: usize, max: usize) -> usize {
    param(query, "limit")
        .and_then(|v| v.parse::<usize>().ok())
        .map_or(default, |n| n.clamp(1, max))
}

impl Observatory<'_> {
    /// Answer one request head. `token` is the secret in the path, `port` the one the server is on.
    #[must_use]
    pub fn answer(&self, raw: &str, token: &str, port: u16) -> Reply {
        let head = match parse_head(raw) {
            Ok(head) => head,
            Err(status) => return Reply::refuse(status),
        };
        if !matches!(head.method.as_str(), "GET" | "HEAD") {
            return Reply::refuse(405);
        }
        let allowed = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
        if !head.host.as_ref().is_some_and(|h| allowed.contains(h)) {
            return Reply::refuse(403);
        }
        if head.origin
            || head
                .site
                .as_deref()
                .is_some_and(|s| !matches!(s, "same-origin" | "none"))
        {
            return Reply::refuse(403);
        }
        let prefix = format!("/t/{token}/");
        let Some(rest) = head.path.strip_prefix(&prefix) else {
            return Reply::refuse(404);
        };
        match rest {
            "" | "index.html" => Reply::text(200, "text/html; charset=utf-8", INDEX),
            "app.js" => Reply::text(200, "text/javascript; charset=utf-8", SCRIPT),
            "app.css" => Reply::text(200, "text/css; charset=utf-8", STYLE),
            "api/overview" => Reply::json(&self.overview()),
            "api/entities" => Reply::json(&self.entities()),
            "api/entity" => match param(&head.query, "name") {
                Some(name) if !name.is_empty() && name.len() <= 128 => {
                    Reply::json(&self.entity(&name))
                }
                _ => Reply::refuse(400),
            },
            "api/graph" => Reply::json(&self.graph()),
            "api/ledger" => {
                Reply::json(&self.ledger(limit(&head.query, LEDGER_DEFAULT, LEDGER_MAX)))
            }
            "api/decisions" => {
                Reply::json(&self.decisions(limit(&head.query, DECISIONS_DEFAULT, DECISIONS_MAX)))
            }
            "api/profiles" => Reply::json(&self.profiles()),
            "api/promotions" => Reply::json(&self.promotions()),
            "api/timeline" => Reply::json(&self.timeline(&head.query)),
            "api/decision" => match param(&head.query, "id") {
                Some(id) if trace::decision_id_ok(&id) => Reply::json(&self.decision(&id)),
                _ => Reply::refuse(400),
            },
            "api/inventory" => Reply::json(&self.inventory(&head.query)),
            "api/health" => Reply::json(&self.health()),
            "api/interventions" => Reply::json(&self.interventions()),
            "api/replays" => Reply::json(&self.replays()),
            "api/learned" => Reply::json(&self.learned()),
            _ => Reply::refuse(404),
        }
    }

    fn store(&self) -> Result<Store, String> {
        let dir = self.epistemic.as_deref().ok_or(
            "the Observatory was started without --epistemic, so there is no ledger to show",
        )?;
        Store::open_read_only(self.model, self.version.clone(), dir).map_err(|e| e.to_string())
    }

    fn overview(&self) -> Json {
        let mut by_label: BTreeMap<String, usize> = BTreeMap::new();
        let ledger = match self.store() {
            Ok(store) => {
                for (name, _) in store.graph.entities() {
                    let view = crate::knowledge::entity_view(&store, self.model, name);
                    let label = view["label"].as_str().unwrap_or("unknown").to_owned();
                    *by_label.entry(label).or_default() += 1;
                }
                json!({"records": store.ledger.records().len(),
                       "entities": by_label.values().sum::<usize>(),
                       "by_label": by_label, "error": null,
                       "chain": "replayed and checked against today's constitution"})
            }
            Err(error) => json!({"error": error}),
        };
        let decisions = self
            .state
            .as_deref()
            .map_or_else(Vec::new, |dir| crate::decisions::read(dir, DECISIONS_MAX));
        let mut by_decision: BTreeMap<&str, usize> = BTreeMap::new();
        for entry in &decisions {
            *by_decision.entry(entry.decision.as_str()).or_default() += 1;
        }
        json!({
            "read_only": true,
            "constitution": self.version,
            "ledger": ledger,
            "decisions": {"shown": decisions.len(), "by_decision": by_decision},
            "profiles": self.registry().map_or(0, |r| r.all().count()),
            "promotion_candidates": self.state.as_deref().map_or(0, |d| crate::promotion::candidates(d).len()),
        })
    }

    fn entities(&self) -> Json {
        let store = match self.store() {
            Ok(store) => store,
            Err(error) => return json!({"error": error}),
        };
        let mut names: Vec<&str> = store.graph.entities().map(|(name, _)| name).collect();
        names.sort_unstable();
        let total = names.len();
        let list: Vec<Json> = names
            .into_iter()
            .take(ENTITIES_LIMIT)
            .map(|name| {
                let view = crate::knowledge::entity_view(&store, self.model, name);
                json!({
                    "name": name, "kind": view["kind"], "label": view["label"],
                    "verification": view["verification"], "standing": view["standing"],
                    "freshness": view["freshness"], "support": view["support"],
                    "statement": view["statement"],
                })
            })
            .collect();
        json!({"total": total, "shown": list.len(), "entities": list})
    }

    fn entity(&self, name: &str) -> Json {
        match self.store() {
            Ok(store) => crate::knowledge::entity_view(&store, self.model, name),
            Err(error) => json!({"error": error}),
        }
    }

    fn graph(&self) -> Json {
        let store = match self.store() {
            Ok(store) => store,
            Err(error) => return json!({"error": error}),
        };
        let mut names: Vec<&str> = store.graph.entities().map(|(name, _)| name).collect();
        names.sort_unstable();
        let total = names.len();
        let nodes: Vec<Json> = names
            .iter()
            .take(NODES_LIMIT)
            .map(|name| {
                let view = crate::knowledge::entity_view(&store, self.model, name);
                json!({"id": name, "kind": view["kind"], "label": view["label"]})
            })
            .collect();
        let shown: std::collections::BTreeSet<&str> =
            names.iter().take(NODES_LIMIT).copied().collect();
        let edges: Vec<Json> = store
            .graph
            .justifications()
            .iter()
            .flat_map(|j| {
                j.premises
                    .iter()
                    .filter(|p| shown.contains(p.as_str()) && shown.contains(j.conclusion.as_str()))
                    .map(|p| json!({"from": p, "to": j.conclusion, "id": j.id, "rule": j.rule}))
            })
            .collect();
        let conflicts: Vec<Json> = store
            .graph
            .conflicts()
            .iter()
            .filter(|c| shown.contains(c.a.as_str()) && shown.contains(c.b.as_str()))
            .map(|c| json!({"a": c.a, "b": c.b, "id": c.id}))
            .collect();
        json!({"total": total, "shown": nodes.len(), "nodes": nodes, "edges": edges, "conflicts": conflicts})
    }

    fn ledger(&self, limit: usize) -> Json {
        let store = match self.store() {
            Ok(store) => store,
            Err(error) => return json!({"error": error}),
        };
        let records = store.ledger.records();
        let skip = records.len().saturating_sub(limit);
        json!({
            "total": records.len(),
            "omitted_older": skip,
            "chain": "every record was replayed: hashes chain and each step was allowed by the constitution",
            "records": records[skip..].iter().map(|r| json!({
                "seq": r.seq, "entity": r.request.entity, "kind": r.request.kind,
                "axis": r.request.axis, "from": r.from, "to": r.request.to,
                "rule": r.request.rule, "origin": r.request.origin,
                "authority": r.request.authority, "evidence": r.request.evidence,
                "justification": r.request.justification,
                "hash": r.hash.chars().take(12).collect::<String>(),
            })).collect::<Vec<_>>(),
        })
    }

    fn decisions(&self, limit: usize) -> Json {
        let Some(dir) = self.state.as_deref() else {
            return json!({"error": "the Observatory was started without a state directory"});
        };
        let entries = crate::decisions::read(dir, limit);
        // Each name a decision consulted, with whether the ledger holds that entity now and what
        // it stands at: a name can outlive its entity, and the page says so instead of linking it.
        let store = self.store().ok();
        let mut seen: std::collections::BTreeMap<String, Json> = std::collections::BTreeMap::new();
        for name in entries.iter().flat_map(|e| e.consulted.iter()) {
            seen.entry(name.clone()).or_insert_with(|| match &store {
                Some(store) if store.graph.kind_of(name).is_some() => {
                    let view = crate::knowledge::entity_view(store, self.model, name);
                    json!({"found": true, "kind": view["kind"], "label": view["label"]})
                }
                _ => json!({"found": false}),
            });
        }
        // The id is not in the line: it is the line's hash, and what opens the decision's own page.
        let decisions: Vec<Json> = entries
            .iter()
            .map(|e| {
                let mut shown = serde_json::to_value(e).unwrap_or_default();
                shown["id"] = json!(e.id());
                shown
            })
            .collect();
        json!({"shown": entries.len(), "decisions": decisions, "entities": seen})
    }

    fn registry(&self) -> Result<crate::capability::Registry, String> {
        let dir = self.state.as_deref().ok_or("no state directory")?;
        crate::capability::Registry::open(dir)
    }

    fn profiles(&self) -> Json {
        match self.registry() {
            Ok(registry) => json!({"profiles": registry.all().map(|p| json!({
                "name": p.name, "path": p.path,
                "digest": p.digest.chars().take(12).collect::<String>(),
                "subcommands": p.subcommands.len(), "flags": p.flags.len(),
                "suspected": p.suspected, "authority": p.authority,
            })).collect::<Vec<_>>()}),
            Err(error) => json!({"error": error}),
        }
    }

    fn learned(&self) -> Json {
        let Some(dir) = self.state.as_deref() else {
            return json!({"error": "no state directory"});
        };
        json!({
            "meaning": "rules a search proposed from a dataset; candidates for the operator, never read by a decision",
            "reports": crate::learned::list(dir),
        })
    }

    fn promotions(&self) -> Json {
        let Some(dir) = self.state.as_deref() else {
            return json!({"error": "no state directory"});
        };
        json!({
            "meaning": "how many times the hook asked about this shape of command, not how many were approved",
            "candidates": crate::promotion::candidates(dir).iter().map(|(shape, t)| json!({
                "shape": shape, "asked": t.count, "first": t.first, "last": t.last,
            })).collect::<Vec<_>>(),
        })
    }
}

const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
                   img-src 'self' data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

fn write_reply(stream: &mut TcpStream, reply: &Reply, head_only: bool) {
    let reason = match reply.status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        431 => "Request Header Fields Too Large",
        _ => "Service Unavailable",
    };
    let head = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nContent-Security-Policy: {CSP}\r\n\
         X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\
         Cross-Origin-Resource-Policy: same-origin\r\nX-Frame-Options: DENY\r\n\
         Connection: close\r\n\r\n",
        reply.status,
        reply.content_type,
        reply.body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    if !head_only {
        let _ = stream.write_all(&reply.body);
    }
}

fn read_head(stream: &mut TcpStream) -> Result<String, u16> {
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0_u8; 1024];
    let started = std::time::Instant::now();
    loop {
        // The read timeout is per read: a client sending a byte at a time must not hold a thread.
        if started.elapsed() > IO_TIME {
            return Err(400);
        }
        let n = stream.read(&mut chunk).map_err(|_| 400_u16)?;
        if n == 0 {
            return Err(400);
        }
        buffer.extend_from_slice(&chunk[..n]);
        if let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            buffer.truncate(end + 4);
            return String::from_utf8(buffer).map_err(|_| 400);
        }
        if buffer.len() > HEAD_LIMIT {
            return Err(431);
        }
    }
}

fn connection(stream: &mut TcpStream, obs: &Observatory<'_>, token: &str, port: u16) {
    let _ = stream.set_read_timeout(Some(IO_TIME));
    let _ = stream.set_write_timeout(Some(IO_TIME));
    let reply = match read_head(stream) {
        Ok(head) => {
            let head_only = head.starts_with("HEAD ");
            let reply = obs.answer(&head, token, port);
            write_reply(stream, &reply, head_only);
            return;
        }
        Err(status) => Reply::refuse(status),
    };
    write_reply(stream, &reply, false);
}

/// Close a connection so the client keeps the reply. Dropping a socket that still has unread
/// request bytes (a head over the limit) makes the system send a reset, and a reset can discard
/// the reply the client has not read yet (seen on macOS). Stop writing, then discard what the
/// client is still sending, for a short time and a bounded amount.
fn close_politely(stream: &mut TcpStream) {
    let _ = stream.flush();
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let started = std::time::Instant::now();
    let mut sink = [0_u8; 4096];
    let mut left: usize = 1 << 20;
    while left > 0 && started.elapsed() < Duration::from_secs(1) {
        match stream.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(n) => left = left.saturating_sub(n),
        }
    }
}

/// A random 128-bit token as hex.
///
/// # Errors
/// When the system has no source of randomness.
pub fn new_token() -> Result<String, String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| format!("no source of randomness: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Serve until the process is stopped. `listener` must be bound to a loopback address.
pub fn serve(listener: &TcpListener, obs: &Observatory<'_>, token: &str) {
    let Ok(port) = listener.local_addr().map(|a| a.port()) else {
        return;
    };
    let active = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            if active.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
                write_reply(&mut stream, &Reply::refuse(503), false);
                close_politely(&mut stream);
                continue;
            }
            active.fetch_add(1, Ordering::SeqCst);
            let active = &active;
            scope.spawn(move || {
                connection(&mut stream, obs, token, port);
                close_politely(&mut stream);
                active.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
}
