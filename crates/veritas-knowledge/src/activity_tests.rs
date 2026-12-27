use super::*;
use std::io::Cursor;

fn dir() -> (tempfile::TempDir, Log) {
    let root = tempfile::tempdir().unwrap();
    let log = Log::new(root.path().to_owned());
    (root, log)
}

fn one(log: &Log, component: Component) {
    let request = Request::begin(Some(log), component, Operation::Command);
    request.finish(Ok(()));
}

#[test]
fn every_crate_has_its_own_file_and_its_name_is_the_one_in_the_line() {
    let (root, log) = dir();
    for component in Component::ALL {
        one(&log, component);
    }
    for component in Component::ALL {
        let text = std::fs::read_to_string(root.path().join(format!("{}.jsonl", component.name())))
            .unwrap();
        let line: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(line["crate"], component.name());
    }
    let read = read(root.path()).unwrap();
    assert_eq!((read.events.len(), read.skipped), (10, 0));
    assert!(read.missing.is_empty());
}

#[test]
fn the_events_of_a_request_share_its_id_and_repeated_calls_are_one_line() {
    let (root, log) = dir();
    let request = Request::begin(Some(&log), Component::VeritasEngine, Operation::Decide);
    let id = current_id().unwrap();
    for n in 0..5 {
        let _ = call(
            Component::VeritasCalc,
            Operation::Calc,
            |()| Code::InvalidInput,
            || if n == 4 { Err(()) } else { Ok(()) },
        );
    }
    // A request inside a request is one more event of it.
    Request::begin(Some(&log), Component::VeritasKnowledge, Operation::SkillGet)
        .finish(Err(Code::NotConfigured));
    assert_eq!(current_id().as_ref(), Some(&id));
    request.finish(Ok(()));
    assert_eq!(current_id(), None);

    let got = read(root.path()).unwrap().events;
    assert!(got.iter().all(|e| e.id == id), "{got:?}");
    let shape: std::collections::BTreeSet<_> = got
        .iter()
        .map(|e| (e.component.name(), e.calls, e.outcome, e.code, e.level))
        .collect();
    assert_eq!(
        shape,
        [
            ("veritas-calc", 4, Outcome::Ok, None, Level::Info),
            (
                "veritas-calc",
                1,
                Outcome::Refused,
                Some(Code::InvalidInput),
                Level::Warn
            ),
            ("veritas-engine", 1, Outcome::Ok, None, Level::Info),
            (
                "veritas-knowledge",
                1,
                Outcome::Error,
                Some(Code::NotConfigured),
                Level::Error
            ),
        ]
        .into_iter()
        .collect()
    );
}

#[test]
fn a_request_that_never_ends_is_an_error_and_does_not_leak_into_the_next() {
    let (root, log) = dir();
    let caught = std::panic::catch_unwind(|| {
        let _request = Request::begin(Some(&log), Component::VeritasEngine, Operation::Infer);
        panic!("inside");
    });
    assert!(caught.is_err());
    assert_eq!(current_id(), None);
    let got = read(root.path()).unwrap().events;
    assert_eq!(got.len(), 1);
    assert_eq!(
        (got[0].outcome, got[0].code),
        (Outcome::Error, Some(Code::Incomplete))
    );
}

#[test]
fn only_an_id_can_be_adopted_and_nothing_is_kept_outside_a_request() {
    time(Component::VeritasInfer, Operation::Solve, || ());
    assert_eq!(current_id(), None);
    let request = Request::begin(None, Component::VeritasEngine, Operation::HookStop);
    for bad in [
        "",
        "x",
        "session-1",
        "x0123456789abcdeF",
        "x0123456789abcde/",
        "é123456789abcdef",
    ] {
        adopt_id(bad);
        assert_ne!(current_id().as_deref(), Some(bad));
    }
    adopt_id("x0123456789abcdef");
    assert_eq!(current_id().as_deref(), Some("x0123456789abcdef"));
    request.finish(Ok(()));
}

#[test]
fn concurrent_writers_never_tear_or_lose_a_line_they_reported_written() {
    let (root, log) = dir();
    let written: usize = std::thread::scope(|s| {
        let hands: Vec<_> = (0..8)
            .map(|_| {
                let log = &log;
                s.spawn(move || {
                    (0..50)
                        .filter(|_| {
                            let event = Event {
                                at: now_ms(),
                                level: Level::Info,
                                component: Component::VeritasProof,
                                operation: Operation::Verify,
                                duration_us: 1,
                                calls: 1,
                                outcome: Outcome::Ok,
                                code: None,
                                id: String::new(),
                            };
                            log.try_write(&new_id(), vec![event]).is_ok()
                        })
                        .count()
                })
            })
            .collect();
        hands.into_iter().map(|h| h.join().unwrap()).sum()
    });
    let got = read(root.path()).unwrap();
    assert_eq!((got.events.len(), got.skipped), (written, 0));
    assert!(written > 0);
}

#[test]
fn a_full_file_is_rotated_and_only_so_many_are_kept() {
    let (root, log) = dir();
    let path = root.path().join("veritas-infer.jsonl");
    for round in 0..6 {
        // A full file whose first line says which round it is.
        let mut text = format!("round {round}\n");
        text.push_str(&"-".repeat(ROTATE_BYTES as usize));
        text.push('\n');
        std::fs::write(&path, text).unwrap();
        one(&log, Component::VeritasInfer);
        assert!(std::fs::metadata(&path).unwrap().len() < 1000);
    }
    let first = |n| std::fs::read_to_string(rotated(&path, n)).unwrap()[..7].to_owned();
    assert_eq!(
        [first(1), first(2), first(3)],
        ["round 5", "round 4", "round 3"]
    );
    assert!(!rotated(&path, 4).exists());
    // Rotated files are still read, and what is not an event is counted and not shown.
    let got = read(root.path()).unwrap();
    assert_eq!((got.events.len(), got.skipped), (1, 6));
}

#[test]
fn a_directory_that_is_missing_is_not_created() {
    let (root, _) = dir();
    let gone = root.path().join("nothing");
    assert!(Log::new(gone.clone()).try_write("x", vec![]).is_err());
    one(&Log::new(gone.clone()), Component::VeritasEngine);
    assert!(!gone.exists());
}

#[cfg(unix)]
#[test]
fn links_and_a_directory_open_to_everyone_are_refused() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    let (root, _) = dir();
    let victim = root.path().join("victim");
    std::fs::write(&victim, "mine\n").unwrap();
    let logs = root.path().join("logs");
    std::fs::create_dir(&logs).unwrap();
    let log = Log::new(logs.clone());

    // The directory is a link.
    let linked = root.path().join("linked");
    symlink(&logs, &linked).unwrap();
    one(&Log::new(linked.clone()), Component::VeritasDocs);
    assert_eq!(std::fs::read_dir(&logs).unwrap().count(), 0);
    assert!(read(&linked).is_err());

    // A log file is a link: neither written through nor read through.
    symlink(&victim, logs.join("veritas-docs.jsonl")).unwrap();
    one(&log, Component::VeritasDocs);
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "mine\n");
    let got = read(&logs).unwrap();
    assert_eq!((got.events.len(), got.skipped), (0, 1));

    // Everyone can write to the directory.
    std::fs::set_permissions(&logs, std::fs::Permissions::from_mode(0o777)).unwrap();
    one(&log, Component::VeritasCalc);
    assert!(!logs.join("veritas-calc.jsonl").exists());

    // What is written is the owner's to read.
    std::fs::set_permissions(&logs, std::fs::Permissions::from_mode(0o750)).unwrap();
    one(&log, Component::VeritasCalc);
    let mode = std::fs::metadata(logs.join("veritas-calc.jsonl"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

struct Full {
    inner: Cursor<Vec<u8>>,
    room: usize,
}

impl std::io::Write for Full {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = buf.len().min(self.room);
        if n == 0 {
            return Err(std::io::ErrorKind::StorageFull.into());
        }
        self.room -= n;
        self.inner.write(&buf[..n])
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl std::io::Seek for Full {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(to)
    }
}

impl Target for Full {
    fn cut(&mut self, len: u64) -> std::io::Result<()> {
        self.inner.get_mut().truncate(usize::try_from(len).unwrap());
        Ok(())
    }
}

#[test]
fn a_full_disk_leaves_whole_lines_and_says_why_without_a_path() {
    let mut file = Full {
        inner: Cursor::new(b"before\n".to_vec()),
        room: 5,
    };
    let why = append(&mut file, b"a whole line\n").unwrap_err();
    assert_eq!(why, "a write: StorageFull");
    assert_eq!(file.inner.into_inner(), b"before\n");
}

#[test]
fn a_line_with_anything_else_in_it_is_not_read_back() {
    let (root, log) = dir();
    one(&log, Component::VeritasEngine);
    let path = root.path().join("veritas-engine.jsonl");
    let good = std::fs::read_to_string(&path).unwrap();
    let value: serde_json::Value = serde_json::from_str(&good).unwrap();
    let mut lines = vec![good.trim().to_owned()];
    for (key, bad) in [
        ("prompt", "<img src=x onerror=alert(1)>"),
        ("operation", "<script>"),
        ("crate", "../../etc/passwd"),
        ("crate", "veritas-calc"),
        ("code", "/home/someone"),
        ("id", "session-1"),
    ] {
        let mut v = value.clone();
        v[key] = bad.into();
        lines.push(v.to_string());
    }
    std::fs::write(&path, lines.join("\n")).unwrap();
    let got = read(root.path()).unwrap();
    assert_eq!((got.events.len(), got.skipped), (1, 6));
}
