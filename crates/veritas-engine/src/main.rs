//! `veritas-engine --constitution <dir> --manifest <file> [--eval <examples.jsonl>]`.
//!
//! Serves inference, routing and calculation over stdio. With `--eval` it instead measures the
//! keyword classifier against operator-labeled examples and exits 0 only if it passes.
//!
//! Refuses to start when the constitution does not match its manifest or its rules are invalid.

use std::io::Read as _;
use std::path::PathBuf;
use std::process::ExitCode;

use rmcp::ServiceExt as _;
use rmcp::transport::stdio;
use veritas_classify::{Thresholds, evaluate, parse_examples};
use veritas_constitution::Constitution;
use veritas_engine::{
    EngineServer, Event, Hook, MAX_PAYLOAD_BYTES, build_model, check_cells, render_report,
};
use veritas_infer::Limits;

struct Args {
    constitution: PathBuf,
    manifest: PathBuf,
    eval: Option<PathBuf>,
    hook: Option<Event>,
    state: Option<PathBuf>,
    epistemic: Option<PathBuf>,
    check: bool,
}

const USAGE: &str = "usage: veritas-engine --constitution <dir> --manifest <file> \
[--epistemic <dir>] [--check | --eval <examples.jsonl> | --hook <pre-tool-use|post-tool-use|user-prompt-submit|stop> [--state <dir>]]";

fn parse_args() -> Result<Args, String> {
    let mut constitution = None;
    let mut manifest = None;
    let mut eval = None;
    let mut hook = None;
    let mut state = None;
    let mut epistemic = None;
    let mut check = false;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        if flag == "--check" {
            check = true;
            continue;
        }
        let value = args
            .next()
            .ok_or_else(|| format!("`{flag}` needs a value"))?;
        match flag.as_str() {
            "--constitution" => constitution = Some(PathBuf::from(value)),
            "--manifest" => manifest = Some(PathBuf::from(value)),
            "--eval" => eval = Some(PathBuf::from(value)),
            "--state" => state = Some(PathBuf::from(value)),
            "--epistemic" => epistemic = Some(PathBuf::from(value)),
            "--hook" => {
                hook = Some(Event::parse(&value).ok_or_else(|| format!("unknown hook `{value}`"))?);
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    if [eval.is_some(), hook.is_some(), check]
        .iter()
        .filter(|on| **on)
        .count()
        > 1
    {
        return Err("`--check`, `--eval` and `--hook` cannot be combined".to_owned());
    }
    match (constitution, manifest) {
        (Some(constitution), Some(manifest)) => Ok(Args {
            constitution,
            manifest,
            eval,
            hook,
            state,
            epistemic,
            check,
        }),
        _ => Err(USAGE.to_owned()),
    }
}

/// Startup failed. A server refuses with exit 1; a hook must not: Claude Code treats exit 1 as a
/// non-blocking error and the call would go ahead, so a pre-tool-use hook answers with a question.
fn refuse(args: &Args, error: &str) -> ExitCode {
    eprintln!("veritas-engine: refusing to start: {error}");
    match args.hook {
        Some(Event::PreToolUse) => {
            println!("{}", Hook::fail_closed("the constitution did not load"));
            ExitCode::SUCCESS
        }
        Some(_) => ExitCode::SUCCESS,
        None => ExitCode::FAILURE,
    }
}

/// Run one hook event: payload on stdin, answer on stdout. Always exits 0 with an answer a
/// permission system can use; a failure of the hook itself becomes a question (pre-tool-use) or
/// silence (the other events, which cannot approve anything).
fn run_hook(event: Event, server: &EngineServer, args: &Args) -> ExitCode {
    let mut raw = String::new();
    let read = std::io::stdin()
        .take(MAX_PAYLOAD_BYTES + 1)
        .read_to_string(&mut raw);
    let parsed = match read {
        Ok(n) if n as u64 <= MAX_PAYLOAD_BYTES => {
            serde_json::from_str::<serde_json::Value>(&raw).map_err(|e| e.to_string())
        }
        Ok(_) => Err("the payload is too large".to_owned()),
        Err(error) => Err(error.to_string()),
    };
    let answer = match parsed {
        Ok(payload) => {
            let mut protected = vec![args.constitution.clone(), args.manifest.clone()];
            protected.extend(args.constitution.canonicalize());
            protected.extend(args.manifest.canonicalize());
            let hook = Hook::new(
                server.model(),
                server.classifier(),
                args.state.as_deref(),
                protected,
            );
            hook.handle(event, &payload)
        }
        Err(reason) => (event == Event::PreToolUse).then(|| Hook::fail_closed(&reason)),
    };
    if let Some(answer) = answer {
        println!("{answer}");
    }
    ExitCode::SUCCESS
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(args) => args,
        Err(message) => {
            eprintln!("veritas-engine: {message}");
            return ExitCode::from(2);
        }
    };
    let constitution = match Constitution::load(&args.constitution, &args.manifest) {
        Ok(constitution) => constitution,
        Err(error) => {
            return refuse(&args, &error.to_string());
        }
    };
    let model = match build_model(&constitution, Limits::default()) {
        Ok(model) => model,
        Err(error) => {
            return refuse(&args, &error.to_string());
        }
    };
    let server = match EngineServer::new(model) {
        Ok(server) => server,
        Err(error) => {
            return refuse(&args, &error.to_string());
        }
    };
    let server = match server.with_store(
        veritas_engine::constitution_version(&constitution),
        args.epistemic.as_deref(),
    ) {
        Ok(server) => server,
        Err(error) => return refuse(&args, &format!("epistemic state: {error}")),
    };
    if let Some(event) = args.hook {
        return run_hook(event, &server, &args);
    }
    // The tables are enumerated cell by cell when a server starts or on request, not in a hook:
    // a hook starts a process per tool call, and the loader already checked the declarations.
    if args.hook.is_none() && args.eval.is_none() {
        match check_cells(server.model()) {
            Ok(report) if args.check => {
                println!("ok: {} cells checked, no violations", report.cells);
                return ExitCode::SUCCESS;
            }
            Ok(_) => {}
            Err(violations) => {
                for violation in &violations {
                    eprintln!("veritas-engine: {violation}");
                }
                return refuse(&args, &format!("{} matrix violations", violations.len()));
            }
        }
    }
    if let Some(path) = args.eval.as_deref() {
        let result = std::fs::read_to_string(path)
            .map_err(|error| error.to_string())
            .and_then(|text| parse_examples(&text).map_err(|error| error.to_string()))
            .and_then(|examples| {
                evaluate(server.classifier(), &examples).map_err(|error| error.to_string())
            });
        return match result {
            Ok(report) => {
                let (text, passed) = render_report(&report, Thresholds::default());
                print!("{text}");
                if passed {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }
            Err(error) => {
                eprintln!("veritas-engine: {error}");
                ExitCode::from(2)
            }
        };
    }
    let service = match server.serve(stdio()).await {
        Ok(service) => service,
        Err(error) => {
            eprintln!("veritas-engine: {error}");
            return ExitCode::FAILURE;
        }
    };
    match service.waiting().await {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("veritas-engine: {error}");
            ExitCode::FAILURE
        }
    }
}
