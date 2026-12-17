//! `veritas-knowledge --constitution <dir> --manifest <file> [--library <dir> [--author <name>]]`:
//! serve over stdio.
//!
//! Refuses to start when the constitution does not match its manifest or the library tree is not
//! plain files and folders.

use std::path::PathBuf;
use std::process::ExitCode;

use rmcp::ServiceExt as _;
use rmcp::transport::stdio;
use veritas_constitution::Constitution;
use veritas_knowledge::KnowledgeServer;
use veritas_library::Library;

struct Args {
    constitution: PathBuf,
    manifest: PathBuf,
    library: Option<PathBuf>,
    author: String,
}

const USAGE: &str = "usage: veritas-knowledge --constitution <dir> --manifest <file> \
                     [--library <dir> [--author <name>]]";

fn parse_args() -> Result<Args, String> {
    let (mut constitution, mut manifest, mut library, mut author) = (None, None, None, None);
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--constitution" => &mut constitution,
            "--manifest" => &mut manifest,
            "--library" => &mut library,
            "--author" => &mut author,
            other => return Err(format!("unknown argument `{other}`")),
        };
        *slot = Some(
            args.next()
                .ok_or_else(|| format!("`{flag}` needs a value"))?,
        );
    }
    match (constitution, manifest) {
        (Some(constitution), Some(manifest)) if library.is_some() || author.is_none() => Ok(Args {
            constitution: PathBuf::from(constitution),
            manifest: PathBuf::from(manifest),
            library: library.map(PathBuf::from),
            author: author.unwrap_or_else(|| "agent".to_owned()),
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
    let constitution = match Constitution::load(&args.constitution, &args.manifest) {
        Ok(constitution) => constitution,
        Err(error) => {
            eprintln!("veritas-knowledge: refusing to start: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut server = KnowledgeServer::new(constitution);
    if let Some(dir) = &args.library {
        match Library::open(dir, &args.author) {
            Ok(library) => server = server.with_library(library),
            Err(error) => {
                eprintln!("veritas-knowledge: refusing to start: library: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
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
