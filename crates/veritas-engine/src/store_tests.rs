//! The stored file: what a change leaves, and what a damaged file does on the next start.

use std::path::Path;

use veritas_infer::{Limits, Program};

use super::*;

fn model() -> Model {
    Program::parse("a(1).")
        .unwrap()
        .solve(Limits::default())
        .unwrap()
}

fn declare(s: &mut Store, entity: &str, kind: &str) {
    s.change(|t| {
        t.replay(Event::Declare {
            entity: entity.into(),
            kind: kind.into(),
        })
    })
    .unwrap();
}

/// A store with two claims, a justification and a conflict, and the file it wrote.
fn built(dir: &Path) -> String {
    let mut s = Store::open(&model(), "v1".parse().unwrap(), dir).unwrap();
    for (e, k) in [("a", "claim"), ("b", "claim"), ("c", "claim")] {
        declare(&mut s, e, k);
    }
    s.justify(Justification {
        id: "j1".parse().unwrap(),
        conclusion: "c".parse().unwrap(),
        premises: vec!["a".parse().unwrap()],
        rule: "r".into(),
        engine: false,
    })
    .unwrap();
    s.conflict(Conflict {
        id: "x1".parse().unwrap(),
        a: "a".parse().unwrap(),
        b: "b".parse().unwrap(),
    })
    .unwrap();
    std::fs::read_to_string(dir.join("epistemic.jsonl")).unwrap()
}

/// Open again. The lock of the store just dropped can still be held for a moment by a child that
/// another test is starting (it holds a copy of the descriptor until `exec`), so "in use" is
/// retried; any other answer is final.
fn reopen(dir: &Path) -> Result<Store, StoreError> {
    for _ in 0..200 {
        match Store::open(&model(), "v1".parse().unwrap(), dir) {
            Err(StoreError::InUse(_)) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            other => return other,
        }
    }
    Store::open(&model(), "v1".parse().unwrap(), dir)
}

fn put(dir: &Path, text: &str) {
    std::fs::write(dir.join("epistemic.jsonl"), text).unwrap();
}

#[test]
fn a_stored_store_comes_back_whole() {
    let dir = tempfile::tempdir().unwrap();
    built(dir.path());
    let s = reopen(dir.path()).unwrap();
    assert_eq!(s.graph.justifications().len(), 1);
    assert_eq!(s.graph.conflicts().len(), 1);
}

/// The ledger chains its own steps; graph events used to carry no hash at all, so a line could be
/// dropped from the file and the store opened without a word. Dropping the *newest* line cannot be
/// seen by any chain (nothing after it names it), and that limit is part of the contract.
#[test]
fn a_dropped_graph_line_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let text = built(dir.path());
    let lines: Vec<&str> = text.lines().collect();
    for (i, line) in lines.iter().enumerate().take(lines.len() - 1) {
        let kept: Vec<&str> = lines
            .iter()
            .copied()
            .enumerate()
            .filter(|(n, _)| *n != i)
            .map(|(_, l)| l)
            .collect();
        put(dir.path(), &(kept.join("\n") + "\n"));
        let result = reopen(dir.path());
        assert!(result.is_err(), "dropping line {i} ({line}) went unnoticed");
    }
}

#[test]
fn cutting_off_the_newest_lines_is_the_limit_of_a_chain() {
    let dir = tempfile::tempdir().unwrap();
    let text = built(dir.path());
    let lines: Vec<&str> = text.lines().collect();
    put(dir.path(), &(lines[..lines.len() - 1].join("\n") + "\n"));
    let s = reopen(dir.path()).unwrap();
    assert!(s.graph.conflicts().is_empty());
}

#[test]
fn a_changed_or_reordered_graph_line_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let text = built(dir.path());
    // The conflict now pairs other entities; the justification names another rule.
    for (from, to) in [
        ("\"b\"", "\"c\""),
        ("\"rule\":\"r\"", "\"rule\":\"s\""),
        ("\"engine\":false", "\"engine\":true"),
    ] {
        let edited = text.replacen(from, to, 1);
        assert_ne!(edited, text, "{from}");
        put(dir.path(), &edited);
        assert!(reopen(dir.path()).is_err(), "{from} -> {to}");
    }
    let mut lines: Vec<&str> = text.lines().collect();
    lines.swap(3, 4);
    put(dir.path(), &(lines.join("\n") + "\n"));
    assert!(reopen(dir.path()).is_err());
}

/// An append that was cut short leaves a last line with no newline: nobody was told that change
/// happened. The next start drops that fragment, says how much, and keeps appending to a chain
/// that holds.
#[test]
fn a_torn_last_line_is_dropped_and_the_file_keeps_working() {
    let dir = tempfile::tempdir().unwrap();
    let text = built(dir.path());
    let torn = format!("{text}{}", &text.lines().last().unwrap()[..20]);
    put(dir.path(), &torn);
    let mut s = reopen(dir.path()).unwrap();
    assert_eq!(s.recovered_bytes, 20);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("epistemic.jsonl")).unwrap(),
        text
    );
    declare(&mut s, "d", "claim");
    drop(s);
    let again = reopen(dir.path()).unwrap();
    assert_eq!(again.recovered_bytes, 0);
    assert_eq!(again.graph.kind_of("d"), Some("claim"));
}

/// A complete line that does not parse is damage, not an interrupted write.
#[test]
fn a_complete_garbled_line_is_not_recovered() {
    let dir = tempfile::tempdir().unwrap();
    let text = built(dir.path());
    put(dir.path(), &format!("{text}{{\"graph\": oops\n"));
    assert!(reopen(dir.path()).is_err());
}

/// A file from before graph lines were sealed opens, and is sealed on the way, so it is protected
/// from then on.
#[test]
fn a_file_from_before_the_seal_is_sealed_when_opened() {
    let dir = tempfile::tempdir().unwrap();
    let text = built(dir.path());
    let legacy: String = text
        .lines()
        .map(|l| {
            let mut v: serde_json::Value = serde_json::from_str(l).unwrap();
            let o = v.as_object_mut().unwrap();
            for k in ["seq", "prev", "hash"] {
                o.remove(k);
            }
            serde_json::to_string(&v).unwrap() + "\n"
        })
        .collect();
    assert!(!legacy.contains("\"hash\""));
    put(dir.path(), &legacy);
    drop(reopen(dir.path()).unwrap());
    let sealed = std::fs::read_to_string(dir.path().join("epistemic.jsonl")).unwrap();
    assert_eq!(sealed, text);
    let lines: Vec<&str> = sealed.lines().collect();
    put(dir.path(), &(lines[1..].join("\n") + "\n"));
    assert!(reopen(dir.path()).is_err());
}

/// A file that starts sealed may not continue with a line that is not: removing the seal from one
/// line is not a way to edit it.
#[test]
fn an_unsealed_line_in_a_sealed_file_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let text = built(dir.path());
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let mut v: serde_json::Value = serde_json::from_str(&lines[4]).unwrap();
    for k in ["seq", "prev", "hash"] {
        v.as_object_mut().unwrap().remove(k);
    }
    lines[4] = serde_json::to_string(&v).unwrap();
    put(dir.path(), &(lines.join("\n") + "\n"));
    assert!(reopen(dir.path()).is_err());
}

/// A write that fails leaves memory and disk as they were, and the next change still chains.
#[test]
fn a_failed_write_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    built(dir.path());
    let mut s = reopen(dir.path()).unwrap();
    let file = dir.path().join("epistemic.jsonl");
    let before = std::fs::read_to_string(&file).unwrap();
    // The file cannot be opened for appending: a directory stands where it was.
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    let result = s.change(|t| {
        t.replay(Event::Declare {
            entity: "z".into(),
            kind: "claim".into(),
        })
    });
    assert!(result.is_err());
    assert_eq!(s.graph.kind_of("z"), None);
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(&file, &before).unwrap();
    declare(&mut s, "z", "claim");
    drop(s);
    assert_eq!(
        reopen(dir.path()).unwrap().graph.kind_of("z"),
        Some("claim")
    );
}

/// The kind of failure is a value, and a cause is kept: a second server is `InUse`, a damaged
/// chain is `Corrupt` with its line, an unreadable file is `Io` with the operating system's error.
#[test]
fn a_failure_says_what_kind_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let text = built(dir.path());
    let first = reopen(dir.path()).unwrap();
    assert!(matches!(
        Store::open(&model(), "v1".parse().unwrap(), dir.path()),
        Err(StoreError::InUse(_))
    ));
    drop(first);
    let lines: Vec<&str> = text.lines().collect();
    put(dir.path(), &(lines[1..].join("\n") + "\n"));
    assert!(matches!(
        reopen(dir.path()),
        Err(StoreError::Corrupt { line: 1, .. })
    ));
    // A directory where the file should be: the read fails and the cause is still there.
    std::fs::remove_file(dir.path().join("epistemic.jsonl")).unwrap();
    std::fs::create_dir(dir.path().join("epistemic.jsonl")).unwrap();
    let error = reopen(dir.path()).err().unwrap();
    assert!(
        matches!(error, StoreError::Io { what: "read", .. }),
        "{error}"
    );
    assert!(std::error::Error::source(&error).is_some());
}

/// Todo item 2: a write cut between the bytes of `ç` is not valid UTF-8 yet, and used to stop
/// the start. Every cut in the last record is a torn tail: the writer drops it and says how
/// much, the read-only reader sees the same prefix and leaves the file alone.
#[test]
fn a_cut_inside_a_multibyte_character_is_a_torn_tail_at_every_byte() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::open(&model(), "v1".parse().unwrap(), dir.path()).unwrap();
    declare(&mut s, "a", "claim");
    declare(&mut s, "ação", "claim");
    drop(s);
    let file = dir.path().join("epistemic.jsonl");
    let full = std::fs::read(&file).unwrap();
    let start = full[..full.len() - 1]
        .iter()
        .rposition(|&b| b == b'\n')
        .unwrap()
        + 1;
    let before = &full[..start];
    let cedilla = start + String::from_utf8_lossy(&full[start..]).find('ç').unwrap();
    assert!(cedilla < full.len());
    for cut in start..full.len() {
        let torn = &full[..cut];
        std::fs::write(&file, torn).unwrap();
        // The viewer reads the same prefix and changes nothing.
        let viewer = Store::open_read_only(&model(), "v1".parse().unwrap(), dir.path()).unwrap();
        assert_eq!(viewer.graph.kind_of("ação"), None, "cut {cut}");
        assert_eq!(viewer.graph.kind_of("a"), Some("claim"), "cut {cut}");
        assert_eq!(std::fs::read(&file).unwrap(), torn, "viewer wrote at {cut}");
        // The writer drops the fragment, reports it, and keeps appending.
        let mut w = reopen(dir.path()).unwrap_or_else(|e| panic!("cut {cut}: {e}"));
        assert_eq!(w.recovered_bytes, cut - start, "cut {cut}");
        assert_eq!(std::fs::read(&file).unwrap(), before, "cut {cut}");
        declare(&mut w, "ação", "claim");
        drop(w);
        let again = reopen(dir.path()).unwrap();
        assert_eq!(again.recovered_bytes, 0);
        assert_eq!(again.graph.kind_of("ação"), Some("claim"));
    }
    assert!(cedilla > start);
}

/// Invalid UTF-8 in a record that was completed (it ends in a newline) is damage, for both readers.
#[test]
fn invalid_utf8_in_a_completed_record_is_refused_by_both_readers() {
    let dir = tempfile::tempdir().unwrap();
    let text = built(dir.path());
    let file = dir.path().join("epistemic.jsonl");
    let mut bytes = text.into_bytes();
    let at = bytes.iter().position(|&b| b == b'a').unwrap();
    bytes[at] = 0xff;
    std::fs::write(&file, &bytes).unwrap();
    assert!(reopen(dir.path()).is_err());
    assert!(Store::open_read_only(&model(), "v1".parse().unwrap(), dir.path()).is_err());
    assert_eq!(
        std::fs::read(&file).unwrap(),
        bytes,
        "refusal must not repair"
    );
}

/// Todo item P1: a repeated, swapped or missing record anywhere in the chain is refused by both
/// readers (the duplicated last line is the one place a chain cannot tell: it is a repeat that
/// still breaks `seq`, so it is refused too).
#[test]
fn every_duplicate_and_every_swap_in_the_chain_is_refused_by_both_readers() {
    let dir = tempfile::tempdir().unwrap();
    let text = built(dir.path());
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines.len() >= 4);
    let viewer = |dir: &Path| Store::open_read_only(&model(), "v1".parse().unwrap(), dir);
    for i in 0..lines.len() {
        let mut dup = lines.clone();
        dup.insert(i, lines[i]);
        put(dir.path(), &(dup.join("\n") + "\n"));
        assert!(reopen(dir.path()).is_err(), "duplicate of line {i}");
        assert!(viewer(dir.path()).is_err(), "viewer, duplicate of line {i}");
    }
    for i in 0..lines.len() - 1 {
        let mut swapped = lines.clone();
        swapped.swap(i, i + 1);
        put(dir.path(), &(swapped.join("\n") + "\n"));
        assert!(reopen(dir.path()).is_err(), "swap {i}");
        assert!(viewer(dir.path()).is_err(), "viewer, swap {i}");
    }
    // The untouched file still opens for both.
    put(dir.path(), &text);
    assert!(viewer(dir.path()).is_ok());
    assert!(reopen(dir.path()).is_ok());
}

/// A viewer that reads while the writer appends sees a whole prefix of the chain every time,
/// never an error and never a record the writer has not finished.
#[test]
fn a_viewer_reading_during_appends_always_sees_a_whole_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let mut writer = Store::open(&model(), "v1".parse().unwrap(), dir.path()).unwrap();
    let path = dir.path().to_owned();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let mut reads = 0_usize;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                Store::open_read_only(&model(), "v1".parse().unwrap(), &path)
                    .unwrap_or_else(|e| panic!("viewer failed mid-append: {e}"));
                reads += 1;
            }
            reads
        })
    };
    for n in 0..40 {
        declare(&mut writer, &format!("e{n}"), "claim");
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(seen.join().unwrap() > 0);
    drop(writer);
    let last = Store::open_read_only(&model(), "v1".parse().unwrap(), dir.path()).unwrap();
    assert_eq!(last.graph.kind_of("e39"), Some("claim"));
}

/// Todo item P1: an append that is cut part way, or that wrote everything and then failed to sync,
/// is cut back to where the file was; the error is reported, and the next change chains.
#[test]
fn a_partial_write_or_a_failed_sync_is_cut_back_to_the_old_length() {
    use std::io::Write as _;
    let dir = tempfile::tempdir().unwrap();
    let before = built(dir.path());
    let file = dir.path().join("epistemic.jsonl");
    let s = reopen(dir.path()).unwrap();
    type Append = fn(&mut std::fs::File, &[u8]) -> std::io::Result<()>;
    let cases: [(&str, Append); 3] = [
        ("half written", |h, b| {
            h.write_all(&b[..b.len() / 2])?;
            Err(std::io::Error::other("injected"))
        }),
        ("one byte written", |h, b| {
            h.write_all(&b[..1])?;
            Err(std::io::Error::other("injected"))
        }),
        ("written, sync failed", |h, b| {
            h.write_all(b)?;
            Err(std::io::Error::other("injected"))
        }),
    ];
    for (name, append) in cases {
        let line = "{\"graph\":\"not a record\"}\n";
        let err = s.write_via(line, append).unwrap_err();
        assert!(
            matches!(err, StoreError::Io { what: "write", .. }),
            "{name}: {err}"
        );
        assert!(err.to_string().contains("injected"), "{name}: {err}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before, "{name}");
    }
    drop(s);
    // Nothing was left to recover, and a normal change after the failures chains.
    let mut again = reopen(dir.path()).unwrap();
    assert_eq!(again.recovered_bytes, 0);
    declare(&mut again, "after", "claim");
    drop(again);
    assert_eq!(
        reopen(dir.path()).unwrap().graph.kind_of("after"),
        Some("claim")
    );
}

/// Measurement, not a check: restart and per-change cost against the size of the file.
/// `cargo test --release -p veritas-engine --lib store::tests::cost -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement; run by hand"]
fn cost_of_a_restart_and_of_one_change_by_file_size() {
    for n in [100_usize, 1_000, 5_000, 20_000] {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&model(), "v1".parse().unwrap(), dir.path()).unwrap();
        for i in 0..n {
            declare(&mut s, &format!("e{i}"), "claim");
        }
        let bytes = std::fs::metadata(dir.path().join("epistemic.jsonl"))
            .unwrap()
            .len();
        let t = std::time::Instant::now();
        for i in 0..20 {
            declare(&mut s, &format!("x{i}"), "claim");
        }
        let change = t.elapsed() / 20;
        drop(s);
        let t = std::time::Instant::now();
        let again = reopen(dir.path()).unwrap();
        let restart = t.elapsed();
        assert_eq!(again.graph.kind_of("e0"), Some("claim"));
        println!("{n:>6} entities {bytes:>9} bytes: one change {change:?}, restart {restart:?}");
    }
}

/// A line is sealed with the hash of the line before it. A line cut out of another history has a
/// hash that is right for that history, and when it means something here too (the same entities,
/// another rule text) nothing but the link to the previous line shows it does not belong. The
/// line after the splice is the one that is refused, so the last line cannot be tested this way.
#[test]
fn a_line_taken_from_another_history_is_refused_at_the_line_that_follows_it() {
    let dir = tempfile::tempdir().unwrap();
    let ours = built(dir.path());
    let other_dir = tempfile::tempdir().unwrap();
    let theirs = {
        let mut s = Store::open(&model(), "v1".parse().unwrap(), other_dir.path()).unwrap();
        for (e, k) in [("a", "claim"), ("b", "claim"), ("c", "claim")] {
            declare(&mut s, e, k);
        }
        s.justify(Justification {
            id: "j1".parse().unwrap(),
            conclusion: "c".parse().unwrap(),
            premises: vec!["a".parse().unwrap()],
            rule: "another-rule".into(),
            engine: false,
        })
        .unwrap();
        s.conflict(Conflict {
            id: "x1".parse().unwrap(),
            a: "a".parse().unwrap(),
            b: "b".parse().unwrap(),
        })
        .unwrap();
        std::fs::read_to_string(other_dir.path().join("epistemic.jsonl")).unwrap()
    };
    let (mine, others): (Vec<&str>, Vec<&str>) = (ours.lines().collect(), theirs.lines().collect());
    assert_eq!(mine.len(), others.len());
    let viewer = |dir: &Path| Store::open_read_only(&model(), "v1".parse().unwrap(), dir);
    // Each file alone is whole.
    put(dir.path(), &theirs);
    assert!(reopen(dir.path()).is_ok());
    let mut spliced_lines = 0;
    for i in 0..mine.len() - 1 {
        if mine[i] == others[i] {
            continue;
        }
        let mut spliced = mine.clone();
        spliced[i] = others[i];
        put(dir.path(), &(spliced.join("\n") + "\n"));
        assert!(reopen(dir.path()).is_err(), "line {i} from another history");
        assert!(
            viewer(dir.path()).is_err(),
            "viewer, line {i} from another history"
        );
        spliced_lines += 1;
    }
    assert!(
        spliced_lines >= 1,
        "the two histories must differ before the end"
    );
    put(dir.path(), &ours);
    assert!(reopen(dir.path()).is_ok());
}
