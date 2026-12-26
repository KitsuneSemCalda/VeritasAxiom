//! What a burst of agent `learn` calls costs the other calls of the same server.

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::Server;
use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");

fn args() -> (tempfile::TempDir, Vec<std::ffi::OsString>) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("MANIFEST.sha256");
    std::fs::write(
        &manifest,
        veritas_constitution::generate_manifest(&root).unwrap(),
    )
    .unwrap();
    let args = vec![
        "--constitution".into(),
        root.into(),
        "--manifest".into(),
        manifest.into(),
        "--no-state".into(),
    ];
    (dir, args)
}

/// The hardest input an agent may send inline: the largest search its fixed budget allows.
fn hard() -> (String, String) {
    let edges: Vec<String> = (0..60).map(|i| format!("edge(n{i}, n{})", i + 1)).collect();
    let pos: Vec<Value> = (0..40)
        .map(|i| json!({"id": format!("p{i}"), "atom": format!("reach(n{i}, n{})", i + 2), "source": "t"}))
        .collect();
    let neg: Vec<Value> = (0..20)
        .map(|i| json!({"id": format!("n{i}"), "atom": format!("reach(n{}, n{i})", i + 5), "source": "t"}))
        .collect();
    let data = json!({"background": edges, "positives": pos, "negatives": neg}).to_string();
    let bias =
        json!({"target": {"pred": "reach", "arity": 2}, "body": [{"pred": "edge", "arity": 2}],
                      "max_body": 4, "max_vars": 6, "negation": true, "recursion": true})
        .to_string();
    (data, bias)
}

/// Peak resident memory of a process in KiB, where the operating system says (Linux).
fn peak_kib(pid: u32) -> Option<u64> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse().ok())
}

fn decide_request(id: u64) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": "decide",
        "arguments": {"text": "read the logs", "actions": ["read_logs"]}}})
    .to_string()
}

/// One `decide`, timed; replies to other requests that arrive meanwhile go into `others`.
fn timed_decide(
    server: &mut Server,
    id: u64,
    others: &mut std::collections::BTreeMap<u64, Value>,
) -> Duration {
    let started = Instant::now();
    server.send_raw(&decide_request(id));
    answers_to_decide(server, id, others, started).0
}

/// As [`timed_decide`], with the answer's text.
fn answers_to_decide(
    server: &mut Server,
    id: u64,
    others: &mut std::collections::BTreeMap<u64, Value>,
    started: Instant,
) -> (Duration, String) {
    loop {
        let reply = server
            .read_json(Duration::from_secs(60))
            .expect("no reply to decide");
        match reply["id"].as_u64() {
            Some(got) if got == id => {
                assert!(reply["result"]["isError"] != json!(true), "{reply}");
                let text = reply["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap_or_default();
                return (started.elapsed(), text.to_owned());
            }
            Some(other) => {
                others.insert(other, reply);
            }
            None => {}
        }
    }
}

/// Decisions stay fast while agents flood the server with the hardest `learn` calls their budget
/// allows: one search runs at a time on a blocking thread and the others are refused at once.
/// Measured before this limit (16 searches on 8 workers): a `decide` waited 7 s.
#[test]
fn a_burst_of_learn_calls_does_not_starve_decisions() {
    let (_dir, args) = args();
    // One async worker: the machine with the least room, where a search run on it would block
    // everything. The limit alone does not protect this case; the blocking thread does.
    let mut server = Server::start_in(EXE, &args, None, &[("TOKIO_WORKER_THREADS", "1")]);
    let mut others = std::collections::BTreeMap::new();
    let mut base: Vec<Duration> = (1..=30)
        .map(|id| timed_decide(&mut server, id, &mut others))
        .collect();
    base.sort();
    let (median, worst) = (base[15], base[29]);
    let reference = {
        let started = Instant::now();
        server.send_raw(&decide_request(900));
        answers_to_decide(&mut server, 900, &mut others, started).1
    };
    let before = peak_kib(server.pid());

    let (data, bias) = hard();
    let workers = std::thread::available_parallelism().map_or(4, usize::from);
    let calls = (workers * 2) as u64;
    let burst = 10_000;
    let t = Instant::now();
    for i in 0..calls {
        server.send_raw(&json!({"jsonrpc": "2.0", "id": burst + i, "method": "tools/call",
            "params": {"name": "knowledge", "arguments": {"op": "learn", "dataset": data, "bias": bias}}}).to_string());
    }
    let mut during = Vec::new();
    let mut id = 1_000;
    while t.elapsed() < Duration::from_secs(3) {
        id += 1;
        during.push(timed_decide(&mut server, id, &mut others));
    }
    during.sort();
    let (during_median, during_worst) = (during[during.len() / 2], during[during.len() - 1]);

    // Every search is answered: one ran, the rest were told the server was busy.
    let deadline = Instant::now() + Duration::from_secs(120);
    while (burst..burst + calls).any(|i| !others.contains_key(&i)) {
        assert!(Instant::now() < deadline, "a learn call was never answered");
        if let Some(reply) = server.read_json(Duration::from_secs(1))
            && let Some(got) = reply["id"].as_u64()
        {
            others.insert(got, reply);
        }
    }
    let answers: Vec<&Value> = (burst..burst + calls).map(|i| &others[&i]).collect();
    let ran = answers.iter().filter(|r| r.get("result").is_some()).count();
    let refused = answers
        .iter()
        .filter(|r| {
            r["error"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("another `learn`"))
        })
        .count();
    assert!(ran >= 1, "no search ran");
    assert!(
        refused >= 1,
        "the burst was not limited: {ran} ran of {calls}"
    );
    assert_eq!(ran + refused, calls as usize);
    let finished = answers
        .iter()
        .find(|r| r.get("result").is_some())
        .map(|r| {
            r["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .unwrap();
    assert!(finished.contains("\"persisted\": false"), "{finished}");

    // After the burst, with the searches finished, the decision is the one given before.
    let started = Instant::now();
    server.send_raw(&decide_request(901));
    let (_, again) = answers_to_decide(&mut server, 901, &mut others, started);
    assert_eq!(again, reference, "a decision changed after learning calls");

    let after = peak_kib(server.pid());
    eprintln!(
        "decide before: median {median:?}, worst {worst:?}; during {calls} learn calls: median {during_median:?}, worst {during_worst:?} over {} decisions; {ran} searches ran, {refused} refused; peak memory {before:?} -> {after:?} KiB",
        during.len()
    );
    // Not a benchmark: a bound that the old behavior broke by a wide margin (it grew with the
    // burst) and that a loaded machine does not.
    assert!(
        during_worst < Duration::from_secs(2),
        "a decision waited {during_worst:?} behind learn calls"
    );
    if let (Some(before), Some(after)) = (before, after) {
        assert!(
            after < before + 512 * 1024,
            "peak memory grew from {before} to {after} KiB"
        );
    }
}
