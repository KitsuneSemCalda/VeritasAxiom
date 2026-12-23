//! Program profiles as entities of the epistemic ledger.
//!
//! A profile is what a program printed when asked for its help, read in a sandbox. Two different
//! things are recorded, because only one of them was seen:
//!
//! - `prof:<program>:<digest>` is **evidence**: the file with this digest printed this text. The
//!   server read it itself, so its origin is `observed` and it reaches `verified`. It says
//!   nothing about what the program does.
//! - `cap:<program>` is a **claim**: the program does what its help says. Nobody checked that, so
//!   it rests on the evidence and goes no higher than `supported`; only an operator's attestation
//!   could take it further.
//!
//! When the file on the `PATH` is no longer the one that was profiled, the evidence and the claim
//! become `stale` through the same maintenance as any other knowledge. Nothing that decides reads
//! any of this: it is a record, not a permission.

use std::ffi::OsStr;

use serde::Serialize;
use veritas_infer::Model;

use crate::capability::{Profile, Registry, file_digest, resolve};
use crate::epistemic::{Refusal, Request};
use crate::names::{ConstitutionVersion, EntityId, EvidenceId, JustificationId, NameError};
use crate::store::Store;
use crate::truth::{Graph, Justification, MAX_STATEMENT_ENTITY};

const RULE: &str = "sandboxed_help";
const DIGEST_CHARS: usize = 12;
/// Prefixes only this module records, and that an agent cannot declare.
pub const RESERVED: [&str; 2] = ["prof:", "cap:"];

/// What a synchronization did.
#[derive(Debug, Default, Serialize)]
pub struct Synced {
    /// Evidence recorded now (not seen before).
    pub recorded: Vec<String>,
    /// Entities that became stale because the program is no longer the profiled file, or because a
    /// newer profile replaced the one they described.
    pub stale: Vec<String>,
    /// Profiles that could not be recorded, with why.
    pub skipped: Vec<(String, String)>,
}

fn step(
    entity: &str,
    kind: &str,
    axis: &str,
    to: &str,
    evidence: &str,
    why: String,
) -> Result<Request, NameError> {
    Ok(Request {
        entity: EntityId::try_from(entity)?,
        kind: kind.to_owned(),
        axis: axis.to_owned(),
        to: to.to_owned(),
        rule: RULE.to_owned(),
        evidence: vec![EvidenceId::try_from(evidence)?],
        // The server's, never a payload's.
        origin: "observed".to_owned(),
        authority: None,
        justification: why,
    })
}

fn state(store: &Store, model: &Model, entity: &str, axis: &str) -> String {
    store.ledger.state(model, entity, axis).unwrap_or_default()
}

fn climb(
    s: &mut Store,
    model: &Model,
    version: &ConstitutionVersion,
    (entity, kind): (&str, &str),
    to: &str,
    evidence: &str,
    why: &str,
) -> Result<(), Refusal> {
    const ORDER: [&str; 4] = ["unknown", "unverified", "supported", "verified"];
    let target = ORDER.iter().position(|o| *o == to).unwrap_or(0);
    loop {
        let have = state(s, model, entity, "verification");
        let at = ORDER.iter().position(|o| *o == have).unwrap_or(0);
        if at >= target {
            return Ok(());
        }
        s.ledger.apply(
            model,
            version,
            step(
                entity,
                kind,
                "verification",
                ORDER[at + 1],
                evidence,
                why.to_owned(),
            )?,
        )?;
    }
}

pub(crate) fn evidence_name(profile: &Profile) -> String {
    let digest: String = profile.digest.chars().take(DIGEST_CHARS).collect();
    format!("prof:{}:{digest}", profile.name)
}

fn recordable(profile: &Profile) -> Result<(), String> {
    let longest = format!("prof:{}:{}", profile.name, "0".repeat(DIGEST_CHARS));
    if longest.len() > MAX_STATEMENT_ENTITY {
        return Err(format!(
            "the name is too long for an entity ({} of {MAX_STATEMENT_ENTITY} characters)",
            longest.len()
        ));
    }
    if profile.digest.len() < DIGEST_CHARS || !profile.digest.chars().all(|c| c.is_ascii_hexdigit())
    {
        return Err("the digest is not a hash".to_owned());
    }
    Ok(())
}

fn is_stale(store: &Store, model: &Model, entity: &str) -> bool {
    state(store, model, entity, "freshness") == "stale"
}

fn mark_stale(
    s: &mut Store,
    model: &Model,
    version: &ConstitutionVersion,
    (entity, kind): (&str, &str),
    why: &str,
    out: &mut Vec<String>,
) -> Result<(), Refusal> {
    if !is_stale(s, model, entity) {
        s.ledger.apply(
            model,
            version,
            step(entity, kind, "freshness", "stale", RULE, why.to_owned())?,
        )?;
        out.push(entity.to_owned());
    }
    Ok(())
}

fn justify_once(graph: &mut Graph, j: Justification) -> Result<(), Refusal> {
    if graph.justifications().iter().any(|old| old.id == j.id) {
        return Ok(());
    }
    graph.justify(j)
}

/// Bring the ledger in line with the registry and with the programs now on `path_var`: record each
/// profile that is not there yet, and mark what describes a file that is gone.
///
/// # Errors
/// A message when the ledger refuses a step or the write fails; profiles done before stay done.
pub(crate) fn sync(
    model: &Model,
    store: &mut Store,
    registry: &Registry,
    path_var: &OsStr,
) -> Result<Synced, String> {
    let mut report = Synced::default();
    let version = store.version.clone();
    let profiles: Vec<Profile> = registry.all().cloned().collect();
    for profile in profiles {
        if let Err(why) = recordable(&profile) {
            report.skipped.push((profile.name.clone(), why));
            continue;
        }
        let evidence = evidence_name(&profile);
        let claim = format!("cap:{}", profile.name);
        // The program on the PATH now: is it still the file that was profiled?
        let present = resolve(&profile.name, path_var)
            .and_then(|found| file_digest(&found.path))
            .is_some_and(|digest| digest == profile.digest);
        let (mut recorded, mut stale) = (Vec::new(), Vec::new());
        store
            .change(|s| {
                let fresh = s.graph.kind_of(&evidence).is_none();
                s.graph.declare(&evidence, "evidence")?;
                s.graph.set_statement(
                    &evidence,
                    &format!(
                        "printed(\"{}\", \"{}\")",
                        profile.name,
                        &evidence[evidence.len() - DIGEST_CHARS..]
                    ),
                )?;
                s.graph.declare(&claim, "claim")?;
                s.graph
                    .set_statement(&claim, &format!("described_by_help(\"{}\")", profile.name))?;
                if fresh {
                    let why = format!(
                        "the server read this program's help in a sandbox ({}); it is a fact \
                         about this file, not about what the program does",
                        evidence
                    );
                    climb(
                        s,
                        model,
                        &version,
                        (&evidence, "evidence"),
                        "verified",
                        &evidence,
                        &why,
                    )?;
                    recorded.push(evidence.clone());
                    // A newer profile of the same program replaces the older ones.
                    let prefix = format!("prof:{}:", profile.name);
                    let older: Vec<String> = s
                        .graph
                        .entities()
                        .filter(|(e, k)| {
                            *k == "evidence" && e.starts_with(&prefix) && *e != evidence
                        })
                        .map(|(e, _)| e.to_owned())
                        .collect();
                    for old in older {
                        mark_stale(
                            s,
                            model,
                            &version,
                            (&old, "evidence"),
                            "a newer profile of this program replaced it",
                            &mut stale,
                        )?;
                    }
                    // The claim rests on the evidence, and goes no higher than supported.
                    climb(
                        s,
                        model,
                        &version,
                        (&claim, "claim"),
                        "supported",
                        &evidence,
                        "the help text was read; the behavior it describes was not checked",
                    )?;
                    justify_once(
                        &mut s.graph,
                        Justification {
                            id: JustificationId::try_from(format!("j:{claim}:{evidence}"))?,
                            conclusion: EntityId::try_from(claim.as_str())?,
                            premises: vec![EntityId::try_from(evidence.as_str())?],
                            rule: RULE.to_owned(),
                            engine: false,
                        },
                    )?;
                    let graph = s.graph.clone();
                    graph.maintain(model, &version, &mut s.ledger)?;
                    if is_stale(s, model, &claim) {
                        s.ledger.apply(
                            model,
                            &version,
                            step(
                                &claim,
                                "claim",
                                "freshness",
                                "current",
                                &evidence,
                                "a profile of the file now on the PATH supports it again"
                                    .to_owned(),
                            )?,
                        )?;
                    }
                }
                if !present {
                    // The file on the PATH is not the profiled one (changed, or gone).
                    let why = "the program on the PATH is no longer the file that was profiled";
                    mark_stale(s, model, &version, (&evidence, "evidence"), why, &mut stale)?;
                    mark_stale(s, model, &version, (&claim, "claim"), why, &mut stale)?;
                }
                Ok(())
            })
            .map_err(|e| format!("{}: {e}", profile.name))?;
        report.recorded.extend(recorded);
        report.stale.extend(stale);
    }
    Ok(report)
}

/// Open the ledger in `dir` (refused while another server holds it) and [`sync`] it.
///
/// # Errors
/// A message when the ledger cannot be opened, or refuses a step.
pub fn sync_into(
    model: &Model,
    version: &ConstitutionVersion,
    dir: &std::path::Path,
    registry: &Registry,
    path_var: &OsStr,
) -> Result<Synced, String> {
    let mut store = Store::open(model, version.clone(), dir).map_err(|e| e.to_string())?;
    sync(model, &mut store, registry, path_var)
}
