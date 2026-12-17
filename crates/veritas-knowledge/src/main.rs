//! `veritas-knowledge --constitution <dir> --manifest <file>`: serve over stdio.
//!
//! Refuses to start when the constitution does not match its manifest.

use std::path::PathBuf;
use std::process::ExitCode;

use rmcp::ServiceExt as _;
use rmcp::transport::stdio;
use veritas_constitution::Constitution;
use veritas_knowledge::KnowledgeServer;

fn parse_args() -> Result<(PathBuf, PathBuf), String> {
    let mut constitution = None;
    let mut manifest = None;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--constitution" => &mut constitution,
            "--manifest" => &mut manifest,
            other => return Err(format!("unknown argument `{other}`")),
        };
        *slot = Some(PathBuf::from(
            args.next()
                .ok_or_else(|| format!("`{flag}` needs a value"))?,
        ));
    }
    match (constitution, manifest) {
        (Some(constitution), Some(manifest)) => Ok((constitution, manifest)),
        _ => Err("usage: veritas-knowledge --constitution <dir> --manifest <file>".to_owned()),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let (dir, manifest) = match parse_args() {
        Ok(paths) => paths,
        Err(message) => {
            eprintln!("veritas-knowledge: {message}");
            return ExitCode::from(2);
        }
    };
    let constitution = match Constitution::load(&dir, &manifest) {
        Ok(constitution) => constitution,
        Err(error) => {
            eprintln!("veritas-knowledge: refusing to start: {error}");
            return ExitCode::FAILURE;
        }
    };
    let service = match KnowledgeServer::new(constitution).serve(stdio()).await {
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
