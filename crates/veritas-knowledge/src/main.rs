//! `veritas-knowledge --constitution <dir> --manifest <file> [--library <dir> [--author <name>]]
//! [--log <dir> | --no-log]`:
//! serve over stdio.
//!
//! Refuses to start when the constitution does not match its manifest or the library tree is not
//! plain files and folders.

use std::path::PathBuf;
use std::process::ExitCode;

use rmcp::ServiceExt as _;
use rmcp::transport::stdio;
use veritas_knowledge::activity::{Code, Component, Log, Operation, Request};
use veritas_knowledge::{KnowledgeServer, load_constitution, open_library};

struct Args {
    constitution: PathBuf,
    manifest: PathBuf,
    library: Option<PathBuf>,
    author: String,
    log: Option<Log>,
}

const USAGE: &str = "usage: veritas-knowledge --constitution <dir> --manifest <file> \
                     [--library <dir> [--author <name>]] [--log <dir> | --no-log]";

fn parse_args() -> Result<Args, String> {
    let (mut constitution, mut manifest, mut library, mut author) = (None, None, None, None);
    let (mut log, mut no_log) = (None, false);
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        if flag == "--no-log" {
            no_log = true;
            continue;
        }
        let slot = match flag.as_str() {
            "--constitution" => &mut constitution,
            "--manifest" => &mut manifest,
            "--library" => &mut library,
            "--author" => &mut author,
            "--log" => &mut log,
            other => return Err(format!("unknown argument `{other}`")),
        };
        *slot = Some(
            args.next()
                .ok_or_else(|| format!("`{flag}` needs a value"))?,
        );
    }
    if no_log && log.is_some() {
        return Err("`--log` and `--no-log` contradict each other".to_owned());
    }
    match (constitution, manifest) {
        (Some(constitution), Some(manifest)) if library.is_some() || author.is_none() => Ok(Args {
            constitution: PathBuf::from(constitution),
            manifest: PathBuf::from(manifest),
            library: library.map(PathBuf::from),
            author: author.unwrap_or_else(|| "agent".to_owned()),
            log: match log {
                Some(dir) => Some(Log::new(PathBuf::from(dir))),
                None if no_log => None,
                None => Log::default_dir(),
            },
        }),
        _ => Err(USAGE.to_owned()),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(args) => args,
        Err(message) => {
            eprintln!("veritas-knowledge: {message}");
            return ExitCode::from(2);
        }
    };
    let start = Request::begin(
        args.log.as_ref(),
        Component::VeritasKnowledge,
        Operation::Start,
    );
    let constitution = match load_constitution(&args.constitution, &args.manifest) {
        Ok(constitution) => constitution,
        Err(error) => {
            eprintln!("veritas-knowledge: refusing to start: {error}");
            start.finish(Err(Code::Integrity));
            return ExitCode::FAILURE;
        }
    };
    let mut server = KnowledgeServer::new(constitution).with_log(args.log.clone());
    if let Some(dir) = &args.library {
        match open_library(dir, &args.author) {
            Ok(library) => server = server.with_library(library),
            Err(error) => {
                eprintln!("veritas-knowledge: refusing to start: library: {error}");
                start.finish(Err(Code::Integrity));
                return ExitCode::FAILURE;
            }
        }
    }
    start.finish(Ok(()));
    let service = match server.serve(stdio()).await {
        Ok(service) => service,
        Err(error) => {
            eprintln!("veritas-knowledge: {error}");
            return ExitCode::FAILURE;
        }
    };
    match service.waiting().await {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("veritas-knowledge: {error}");
            ExitCode::FAILURE
        }
    }
}
