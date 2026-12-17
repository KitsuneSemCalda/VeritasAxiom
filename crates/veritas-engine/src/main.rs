//! `veritas-engine --constitution <dir> --manifest <file> [--eval <examples.jsonl>]`.
//!
//! Serves inference, routing and calculation over stdio. With `--eval` it instead measures the
//! keyword classifier against operator-labeled examples and exits 0 only if it passes.
//!
//! Refuses to start when the constitution does not match its manifest or its rules are invalid.

use std::path::PathBuf;
use std::process::ExitCode;

use rmcp::ServiceExt as _;
use rmcp::transport::stdio;
use veritas_classify::{Thresholds, evaluate, parse_examples};
use veritas_constitution::Constitution;
use veritas_engine::{EngineServer, build_model, render_report};
use veritas_infer::Limits;

fn parse_args() -> Result<(PathBuf, PathBuf, Option<PathBuf>), String> {
    let mut constitution = None;
    let mut manifest = None;
    let mut eval = None;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--constitution" => &mut constitution,
            "--manifest" => &mut manifest,
            "--eval" => &mut eval,
            other => return Err(format!("unknown argument `{other}`")),
        };
        *slot = Some(PathBuf::from(
            args.next()
                .ok_or_else(|| format!("`{flag}` needs a value"))?,
        ));
    }
    match (constitution, manifest) {
        (Some(constitution), Some(manifest)) => Ok((constitution, manifest, eval)),
        _ => Err("usage: veritas-engine --constitution <dir> --manifest <file> [--eval <examples.jsonl>]".to_owned()),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let (dir, manifest, eval) = match parse_args() {
        Ok(paths) => paths,
        Err(message) => {
            eprintln!("veritas-engine: {message}");
            return ExitCode::from(2);
        }
    };
    let constitution = match Constitution::load(&dir, &manifest) {
        Ok(constitution) => constitution,
        Err(error) => {
            eprintln!("veritas-engine: refusing to start: {error}");
            return ExitCode::FAILURE;
        }
    };
    let model = match build_model(&constitution, Limits::default()) {
        Ok(model) => model,
        Err(error) => {
            eprintln!("veritas-engine: refusing to start: {error}");
            return ExitCode::FAILURE;
        }
    };
    let server = match EngineServer::new(model) {
        Ok(server) => server,
        Err(error) => {
            eprintln!("veritas-engine: refusing to start: {error}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(path) = eval {
        let result = std::fs::read_to_string(&path)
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
