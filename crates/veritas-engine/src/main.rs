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
    EngineServer, Event, EvidenceContext, Hook, MAX_PAYLOAD_BYTES, build_model, check_cells,
    render_report,
};
use veritas_infer::Limits;
use veritas_knowledge::activity::{Code, Component, Log, Operation, Request};

struct Args {
    constitution: PathBuf,
    manifest: PathBuf,
    eval: Option<PathBuf>,
    corpus: Option<PathBuf>,
    cases: Option<PathBuf>,
    compare: bool,
    hook: Option<Event>,
    codex_hook_server: bool,
    guard_codex_home: Option<PathBuf>,
    state: Option<PathBuf>,
    skills: Option<PathBuf>,
    epistemic: Option<PathBuf>,
    check: bool,
    attest: bool,
    print_config: bool,
    apply: Option<PathBuf>,
    install: Option<veritas_engine::Agent>,
    uninstall: Option<veritas_engine::Agent>,
    doctor: Option<PathBuf>,
    scan: bool,
    capabilities: bool,
    promotions: bool,
    learn: Option<PathBuf>,
    bias: Option<PathBuf>,
    promote_learned: Option<String>,
    evaluate_learned: Option<String>,
    on: Option<PathBuf>,
    learned: Option<String>,
    report: Option<String>,
    authority: Option<String>,
    reason: Option<String>,
    list_decisions: bool,
    interventions: bool,
    export_dataset: Option<PathBuf>,
    explain: Option<String>,
    refresh: bool,
    observatory: bool,
    port: u16,
    inspect: Option<String>,
    library: Option<PathBuf>,
    author: String,
    log: Option<Log>,
    /// One of the modes that do something and exit, rather than serve.
    command: bool,
}

const SUBCOMMANDS: &str = "subcommands (paths: a flag, else $VERITAS_CONSTITUTION / $VERITAS_MANIFEST, else \
~/.config/veritas/MANIFEST.sha256 and the nearest constitution/ above the current directory):\n  \
veritas-engine run [--yolo] [--no-autowire] [--no-ai-memory] [--new <name> | --workstream <name> | --fresh | --workspace <w> | --project <p> | --data-dir <d> | --config <f> | --executable <x>] <claude|codex> [-- <native args>]\n  \
veritas-engine install <claude|codex>\n  veritas-engine uninstall <claude|codex>\n  \
veritas-engine doctor [<claude|codex>]\n  each also takes --constitution <dir> --manifest <file> --state <dir>\n";

const USAGE: &str = "usage: veritas-engine --constitution <dir> --manifest <file> \
[--epistemic <dir> [--attest]] [--check | --learned <validate|import|audit|status|record|approve|reject|revalidate|export-reviewed|replay|follow-up|trace> [--report <id>] [--on <dataset.json>] [--authority <who>] [--reason <text>] | --scan | --capabilities | --promotions | --learn <dataset.json> --bias <bias.json> | --promote-learned <report id> | --list-decisions | --interventions | --export-dataset <labels.json> | --explain <command> | --refresh | --observatory [--port <n>] | --inspect <program> | --print-config | --apply <settings.json> | --install <claude-code|codex> | --uninstall <claude-code|codex> | --doctor <settings.json> | --eval <examples.jsonl> | --corpus <corpus.jsonl> [--compare] | --cases <cases.jsonl> | --hook <pre-tool-use|post-tool-use|user-prompt-submit|stop>] \
[--state <dir> | --no-state] [--skills <dir>] [--library <dir> [--author <name>]] [--codex-hook-server] [--log <dir> | --no-log]  (activity log; default /var/log/VeritasAxiom when it exists) (evidence directory; default $XDG_STATE_HOME/veritas, ~/.local/state/veritas, or %LOCALAPPDATA%\\veritas)";

fn parse_args() -> Result<Args, String> {
    let mut constitution = None;
    let mut manifest = None;
    let mut eval = None;
    let mut corpus = None;
    let mut cases = None;
    let mut compare = false;
    let mut hook = None;
    let mut codex_hook_server = false;
    let mut guard_codex_home: Option<PathBuf> = None;
    let mut state = None;
    let mut skills = None;
    let mut epistemic = None;
    let mut check = false;
    let mut attest = false;
    let mut print_config = false;
    let mut apply = None;
    let mut install = None;
    let mut uninstall = None;
    let mut doctor = None;
    let mut scan = false;
    let mut promotions = false;
    let mut learn = None;
    let mut bias = None;
    let mut promote_learned = None;
    let mut evaluate_learned = None;
    let mut on = None;
    let mut learned = None;
    let mut report = None;
    let mut authority = None;
    let mut reason = None;
    let mut list_decisions = false;
    let mut interventions = false;
    let mut export_dataset = None;
    let mut refresh = false;
    let mut observatory = false;
    let mut port: Option<u16> = None;
    let mut explain: Option<String> = None;
    let mut capabilities = false;
    let mut inspect = None;
    let mut library = None;
    let mut author = None;
    let mut no_state = false;
    let mut log = None;
    let mut no_log = false;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        if flag == "--check" {
            check = true;
            continue;
        }
        if flag == "--compare" {
            compare = true;
            continue;
        }
        if flag == "--attest" {
            attest = true;
            continue;
        }
        if flag == "--print-config" {
            print_config = true;
            continue;
        }
        if flag == "--scan" {
            scan = true;
            continue;
        }
        if flag == "--explain" {
            explain = Some(
                args.next()
                    .ok_or_else(|| "`--explain` needs a command line".to_owned())?,
            );
            continue;
        }
        if flag == "--observatory" {
            observatory = true;
            continue;
        }
        if flag == "--port" {
            port = Some(
                args.next()
                    .and_then(|n| n.parse::<u16>().ok())
                    .ok_or_else(|| "`--port` needs a number from 0 to 65535".to_owned())?,
            );
            continue;
        }
        if flag == "--interventions" {
            interventions = true;
            continue;
        }
        if flag == "--list-decisions" {
            list_decisions = true;
            continue;
        }
        if flag == "--refresh" {
            refresh = true;
            continue;
        }
        if flag == "--promotions" {
            promotions = true;
            continue;
        }
        if flag == "--capabilities" {
            capabilities = true;
            continue;
        }
        if flag == "--no-state" {
            no_state = true;
            continue;
        }
        if flag == "--no-log" {
            no_log = true;
            continue;
        }
        if flag == "--codex-hook-server" {
            codex_hook_server = true;
            continue;
        }
        let value = args
            .next()
            .ok_or_else(|| format!("`{flag}` needs a value"))?;
        match flag.as_str() {
            "--constitution" => constitution = Some(PathBuf::from(value)),
            "--manifest" => manifest = Some(PathBuf::from(value)),
            "--eval" => eval = Some(PathBuf::from(value)),
            "--corpus" => corpus = Some(PathBuf::from(value)),
            "--cases" => cases = Some(PathBuf::from(value)),
            "--apply" => apply = Some(PathBuf::from(value)),
            "--install" => install = Some(veritas_engine::Agent::parse(&value)?),
            "--uninstall" => uninstall = Some(veritas_engine::Agent::parse(&value)?),
            "--doctor" => doctor = Some(PathBuf::from(value)),
            "--inspect" => inspect = Some(value),
            "--learn" => learn = Some(PathBuf::from(value)),
            "--bias" => bias = Some(PathBuf::from(value)),
            "--promote-learned" => promote_learned = Some(value),
            "--evaluate-learned" => evaluate_learned = Some(value),
            "--on" => on = Some(PathBuf::from(value)),
            "--learned" => learned = Some(value),
            "--report" => report = Some(value),
            "--authority" => authority = Some(value),
            "--reason" => reason = Some(value),
            "--export-dataset" => export_dataset = Some(PathBuf::from(value)),
            "--library" => library = Some(PathBuf::from(value)),
            "--author" => author = Some(value),
            "--log" => log = Some(PathBuf::from(value)),
            "--state" => state = Some(PathBuf::from(value)),
            "--skills" => skills = Some(PathBuf::from(value)),
            "--epistemic" => epistemic = Some(PathBuf::from(value)),
            "--guard-codex-home" => guard_codex_home = Some(PathBuf::from(value)),
            "--hook" => {
                hook = Some(Event::parse(&value).ok_or_else(|| format!("unknown hook `{value}`"))?);
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    let modes = [
        eval.is_some(),
        corpus.is_some(),
        cases.is_some(),
        hook.is_some(),
        check,
        attest,
        print_config,
        apply.is_some(),
        install.is_some(),
        uninstall.is_some(),
        doctor.is_some(),
        scan,
        capabilities,
        promotions,
        learn.is_some(),
        promote_learned.is_some(),
        evaluate_learned.is_some(),
        learned.is_some(),
        list_decisions,
        interventions,
        export_dataset.is_some(),
        explain.is_some(),
        refresh,
        observatory,
        inspect.is_some(),
    ]
    .iter()
    .filter(|on| **on)
    .count();
    if modes > 1 {
        return Err(
            "`--check`, `--eval`, `--corpus`, `--cases`, `--hook`, `--attest`, `--print-config`, `--apply`, `--install`, `--uninstall`, `--doctor`, `--scan`, `--capabilities`, `--promotions`, `--learn`, `--promote-learned`, `--evaluate-learned`, `--learned`, `--list-decisions`, `--interventions`, `--export-dataset`, `--explain`, `--refresh`, `--observatory` and `--inspect` cannot be combined"
                .to_owned(),
        );
    }
    if bias.is_some() && learn.is_none() {
        return Err("`--bias` needs `--learn <dataset.json>`".to_owned());
    }
    if learn.is_some() && bias.is_none() {
        return Err("`--learn` needs `--bias <bias.json>`".to_owned());
    }
    if on.is_some() && evaluate_learned.is_none() && learned.is_none() {
        return Err(
            "`--on` needs `--evaluate-learned <report id>` or `--learned <action>`".to_owned(),
        );
    }
    if (report.is_some() || authority.is_some() || reason.is_some()) && learned.is_none() {
        return Err(
            "`--report`, `--authority` and `--reason` need `--learned <action>`".to_owned(),
        );
    }
    if evaluate_learned.is_some() && on.is_none() {
        return Err("`--evaluate-learned` needs `--on <dataset.json>`".to_owned());
    }
    if compare && corpus.is_none() {
        return Err("`--compare` needs `--corpus <corpus.jsonl>`".to_owned());
    }
    if port.is_some() && !observatory {
        return Err("`--port` needs `--observatory`".to_owned());
    }
    if codex_hook_server
        && (eval.is_some()
            || corpus.is_some()
            || cases.is_some()
            || hook.is_some()
            || check
            || attest
            || print_config
            || apply.is_some()
            || install.is_some()
            || uninstall.is_some()
            || doctor.is_some()
            || scan
            || capabilities
            || promotions
            || learn.is_some()
            || promote_learned.is_some()
            || evaluate_learned.is_some()
            || learned.is_some()
            || list_decisions
            || interventions
            || export_dataset.is_some()
            || explain.is_some()
            || refresh
            || observatory
            || inspect.is_some())
    {
        return Err("`--codex-hook-server` cannot be combined with another mode".to_owned());
    }
    if guard_codex_home
        .as_ref()
        .is_some_and(|path| !path.is_absolute())
    {
        return Err("`--guard-codex-home` requires an absolute path".to_owned());
    }
    if author.is_some() && library.is_none() {
        return Err("`--author` needs `--library <dir>`".to_owned());
    }
    if no_state && state.is_some() {
        return Err("`--state` and `--no-state` contradict each other".to_owned());
    }
    if no_log && log.is_some() {
        return Err("`--log` and `--no-log` contradict each other".to_owned());
    }
    let log = match log {
        Some(dir) => Some(Log::new(dir)),
        None if no_log => None,
        None => Log::default_dir(),
    };
    if !no_state && state.is_none() {
        state = default_state_dir(|name| std::env::var(name).ok());
    }
    if attest && epistemic.is_none() {
        return Err("`--attest` needs `--epistemic <dir>`".to_owned());
    }
    // Removing the hooks must work when the constitution or manifest is the thing that is broken.
    let (constitution, manifest) = match (constitution, manifest) {
        (None, None) if uninstall.is_some() => (Some(PathBuf::new()), Some(PathBuf::new())),
        other => other,
    };
    match (constitution, manifest) {
        (Some(constitution), Some(manifest)) => Ok(Args {
            constitution,
            manifest,
            eval,
            corpus,
            cases,
            compare,
            hook,
            codex_hook_server,
            guard_codex_home,
            state,
            skills,
            epistemic,
            check,
            attest,
            print_config,
            apply,
            install,
            uninstall,
            doctor,
            scan,
            capabilities,
            promotions,
            learn,
            bias,
            promote_learned,
            evaluate_learned,
            on,
            learned,
            report,
            authority,
            reason,
            list_decisions,
            interventions,
            export_dataset,
            explain,
            refresh,
            observatory,
            port: port.unwrap_or(0),
            inspect,
            library,
            author: author.unwrap_or_else(|| "agent".to_owned()),
            log,
            command: modes > 0,
        }),
        _ => Err(USAGE.to_owned()),
    }
}

/// Where evidence lives when the operator did not say: the platform's per-user state directory.
/// `None` when it cannot be told (no `HOME`), in which case nothing is shared, as without `--state`.
fn default_state_dir(env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let absolute = |name: &str| {
        env(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let base = if cfg!(windows) {
        absolute("LOCALAPPDATA")?
    } else {
        absolute("XDG_STATE_HOME").or_else(|| absolute("HOME").map(|h| h.join(".local/state")))?
    };
    Some(base.join("veritas"))
}

/// Startup failed. A server refuses with exit 1; a hook must not: Claude Code treats exit 1 as a
/// non-blocking error and the call would go ahead, so a pre-tool-use hook answers with a question.
fn refuse(args: &Args, start: &mut Option<Request>, error: &str) -> ExitCode {
    if let Some(start) = start.take() {
        start.finish(Err(Code::Integrity));
    }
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

/// The paths the hook protects, from the arguments (the policy is `veritas_engine::guard`).
fn protected_paths(args: &Args) -> Vec<PathBuf> {
    veritas_engine::guard::protected_paths(
        &args.constitution,
        &args.manifest,
        args.skills.as_deref(),
        args.state.as_deref(),
    )
}

/// The paths the hook asks about, and the manifest that has to stay where it is.
fn guarded_paths(args: &Args) -> (Vec<PathBuf>, Vec<PathBuf>) {
    veritas_engine::guard::guarded_paths(
        &args.manifest,
        args.guard_codex_home.as_deref(),
        &veritas_engine::guard::Environment::from_process(),
    )
}

/// Run one hook event: payload on stdin, answer on stdout. Always exits 0 with an answer a
/// permission system can use; a failure of the hook itself becomes a question (pre-tool-use) or
/// silence (the other events, which cannot approve anything).
fn run_hook(
    event: Event,
    server: &EngineServer,
    args: &Args,
    constitution: &Constitution,
    start: &mut Option<Request>,
) -> ExitCode {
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
    let readable = parsed.is_ok();
    let answer = match parsed {
        Ok(payload) => {
            let guarded = guarded_paths(args);
            let hook = Hook::new(
                server.model(),
                server.classifier(),
                args.state.as_deref(),
                protected_paths(args),
            )
            .with_guarded(guarded.0, guarded.1)
            .for_constitution(veritas_engine::constitution_version(constitution).as_str());
            hook.handle(event, &payload)
        }
        Err(reason) => (event == Event::PreToolUse).then(|| Hook::fail_closed(&reason)),
    };
    if let Some(answer) = answer {
        println!("{answer}");
    }
    // After the answer: what the log costs is not waited for by the harness's reader.
    if let Some(start) = start.take() {
        start.finish(if readable {
            Ok(())
        } else {
            Err(Code::InvalidInput)
        });
    }
    ExitCode::SUCCESS
}

/// Take the registry into the epistemic ledger, when `--epistemic` names one. The registry is the
/// record that matters, and it is already written: a ledger that cannot be opened (another server
/// holds it) is said, not an error, and the server's own `profiles` operation does the same later.
fn record_in_ledger(
    args: &Args,
    model: &veritas_infer::Model,
    version: &veritas_engine::names::ConstitutionVersion,
    registry: &veritas_engine::capability::Registry,
) -> serde_json::Value {
    let Some(dir) = args.epistemic.as_deref() else {
        return serde_json::json!("not updated: no --epistemic directory was given");
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    match veritas_engine::profiles::sync_into(model, version, dir, registry, &path) {
        Ok(done) => serde_json::to_value(&done).unwrap_or_default(),
        Err(why) => serde_json::json!(format!(
            "not updated: {why}. A running server takes the profiles with the `profiles` operation of its knowledge tool"
        )),
    }
}

/// `--observatory`: a read-only page about what the system knows and decided, on this machine only.
/// The address has a secret in it and is printed here, to the operator, and nowhere else.
fn run_observatory(
    args: &Args,
    model: &veritas_infer::Model,
    version: &veritas_engine::names::ConstitutionVersion,
) -> ExitCode {
    use veritas_engine::observatory::{Observatory, new_token, serve};
    let token = match new_token() {
        Ok(token) => token,
        Err(why) => {
            eprintln!("veritas-engine: {why}");
            return ExitCode::FAILURE;
        }
    };
    // Loopback only: the page is for the person at this machine.
    let listener = match std::net::TcpListener::bind(("127.0.0.1", args.port)) {
        Ok(listener) => listener,
        Err(why) => {
            eprintln!(
                "veritas-engine: cannot listen on 127.0.0.1:{}: {why}",
                args.port
            );
            return ExitCode::FAILURE;
        }
    };
    let Ok(address) = listener.local_addr() else {
        return ExitCode::FAILURE;
    };
    let observatory = Observatory {
        model,
        version: version.clone(),
        state: args.state.clone(),
        epistemic: args.epistemic.clone(),
        log: args.log.as_ref().map(|log| log.dir().to_owned()),
        skills: args.skills.clone(),
        library: args.library.clone(),
    };
    // Not `println!`: that panics when the reader of the pipe has gone (`... | head -1`), and the
    // server should go on serving.
    use std::io::Write as _;
    let mut out = std::io::stdout();
    let _ = writeln!(out, "Observatory (read-only): http://{address}/t/{token}/");
    let _ = writeln!(out, "Keep this address to yourself; stop with Ctrl-C.");
    let _ = out.flush();
    serve(&listener, &observatory, &token);
    ExitCode::SUCCESS
}

/// `--scan`, `--capabilities` and `--inspect`: what programs are on this machine and what they say
/// about themselves. Nothing here changes a decision: the registry is information, and a program
/// is only run, to read its help, inside a sandbox (and never when there is none).
fn run_capabilities(
    args: &Args,
    model: &veritas_infer::Model,
    version: &veritas_engine::names::ConstitutionVersion,
) -> ExitCode {
    use veritas_engine::capability::{Registry, Sandbox, inventory, probe};
    let fail = |message: String| {
        eprintln!("veritas-engine: {message}");
        ExitCode::from(1)
    };
    let Some(dir) = args.state.as_deref() else {
        return fail(
            "the capability registry lives in the state directory; do not use --no-state".into(),
        );
    };
    if args.promotions {
        let list = veritas_engine::promotion::candidates(dir);
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "meaning": "how many times the hook asked about this shape of command, not how many were approved; arguments and flag values are never recorded",
                "min_count": veritas_engine::promotion::MIN_COUNT,
                "candidates": list.iter().map(|(shape, t)| serde_json::json!({
                    "shape": shape, "asked": t.count, "first": t.first, "last": t.last,
                })).collect::<Vec<_>>(),
                "next": "to stop asking, add the command to constitution/COMMANDS.md with the class you judge right; nothing is added for you",
            }))
            .unwrap_or_default()
        );
        return ExitCode::SUCCESS;
    }
    let mut registry = match Registry::open(dir) {
        Ok(registry) => registry,
        Err(error) => return fail(error),
    };
    let found = inventory(&std::env::var_os("PATH").unwrap_or_default());
    let print = |value: serde_json::Value| {
        println!(
            "{}",
            serde_json::to_string_pretty(&value).unwrap_or_default()
        );
        ExitCode::SUCCESS
    };
    if args.scan {
        let unprofiled: Vec<&str> = found
            .iter()
            .filter(|f| registry.get(&f.name).is_none())
            .map(|f| f.name.as_str())
            .collect();
        let stale: Vec<&str> = found
            .iter()
            .filter(|f| registry.get(&f.name).is_some() && !registry.is_current(f))
            .map(|f| f.name.as_str())
            .collect();
        return print(serde_json::json!({
            "on_path": found.len(),
            "profiled": found.len() - unprofiled.len(),
            "not_profiled": unprofiled.len(),
            "changed_since_profiled": stale,
            "not_profiled_names": unprofiled.iter().take(200).collect::<Vec<_>>(),
            "ran_nothing": true,
        }));
    }
    if args.refresh {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let sandbox = match Sandbox::detect(home) {
            Ok(sandbox) => sandbox,
            Err(why) => return fail(format!("nothing was run: {why}")),
        };
        let path = std::env::var_os("PATH").unwrap_or_default();
        let report = veritas_engine::capability::refresh(&mut registry, &path, &sandbox);
        let mut value = serde_json::to_value(&report).unwrap_or_default();
        value["ledger"] = record_in_ledger(args, model, version, &registry);
        return print(value);
    }
    if let Some(name) = &args.inspect {
        let Some(program) = found.iter().find(|f| &f.name == name) else {
            return fail(format!("`{name}` is not an executable on the PATH"));
        };
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let sandbox = match Sandbox::detect(home) {
            Ok(sandbox) => sandbox,
            Err(why) => return fail(format!("{name} was not run: {why}")),
        };
        return match probe(program, &sandbox) {
            Ok(profile) => match registry.put(profile.clone()) {
                Ok(()) => {
                    let mut value = serde_json::to_value(&profile).unwrap_or_default();
                    value["ledger"] = record_in_ledger(args, model, version, &registry);
                    print(value)
                }
                Err(error) => fail(error),
            },
            Err(error) => fail(format!("{name}: {error}")),
        };
    }
    print(serde_json::json!({
        "profiles": registry.all().map(|p| serde_json::json!({
            "name": p.name,
            "path": p.path,
            "subcommands": p.subcommands.len(),
            "flags": p.flags.len(),
            "suspected": p.suspected,
            "authority": p.authority,
        })).collect::<Vec<_>>(),
    }))
}

/// Print the Claude Code configuration for this constitution, or merge the hooks into a settings
/// file. The constitution has already loaded, so the paths named here are known to work.
fn run_install(args: &Args) -> ExitCode {
    let absolute = |path: &PathBuf| {
        path.canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))
    };
    let setup = std::env::current_exe()
        .map_err(|e| e.to_string())
        .and_then(|binary| {
            Ok(veritas_engine::Setup {
                binary,
                constitution: absolute(&args.constitution)?,
                manifest: absolute(&args.manifest)?,
                state: args.state.clone(),
                library: match &args.library {
                    Some(dir) => Some(absolute(dir)?),
                    None => None,
                },
            })
        });
    if let Some(path) = &args.doctor {
        return run_doctor(path, setup);
    }
    if let Some(agent) = args.install {
        let outcome = setup.and_then(|mut setup| {
            let homes = veritas_engine::Homes::from_env()?;
            let data_dir = veritas_engine::cli::data_dir(&|n| std::env::var(n).ok(), &homes.home);
            let (copy, change) = veritas_engine::install_constitution(
                &setup.constitution,
                &setup.manifest,
                &data_dir,
            )
            .map_err(|e| format!("could not install the constitution: {e}"))?;
            if let veritas_engine::Applied::Written { .. } = change {
                eprintln!(
                    "veritas-engine: constitution installed in {}",
                    copy.display()
                );
            }
            setup.constitution = copy;
            veritas_engine::install(agent, &setup, &homes)
        });
        return print_reports(agent, "installed", outcome);
    }
    let result = setup.and_then(|setup| match &args.apply {
        Some(path) => veritas_engine::apply_hooks(path, &setup).map(|applied| match applied {
            veritas_engine::Applied::Unchanged => {
                format!(
                    "hooks already installed in {}; nothing written",
                    path.display()
                )
            }
            veritas_engine::Applied::Written { backup: Some(b) } => format!(
                "hooks installed in {} (previous file kept as {})",
                path.display(),
                b.display()
            ),
            veritas_engine::Applied::Written { backup: None } => {
                format!("hooks installed in {} (new file)", path.display())
            }
        }),
        None => setup.hooks().map(|hooks| {
            format!(
                "# settings.json (merge, or use --apply <file>):\n{}\n# .mcp.json:\n{}",
                serde_json::to_string_pretty(&hooks).unwrap_or_default(),
                serde_json::to_string_pretty(&setup.mcp()).unwrap_or_default()
            )
        }),
    });
    match result {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("veritas-engine: {error}");
            ExitCode::from(2)
        }
    }
}

/// What an install or uninstall did, file by file. Exit 2 when it could not.
fn print_reports(
    agent: veritas_engine::Agent,
    verb: &str,
    outcome: Result<Vec<veritas_engine::InstallReport>, String>,
) -> ExitCode {
    match outcome {
        Ok(reports) => {
            for report in reports {
                let file = report.file.display();
                match report.change {
                    veritas_engine::Applied::Unchanged => println!("unchanged  {file}"),
                    veritas_engine::Applied::Written { backup: None } => {
                        println!("{verb:<10} {file} (new file)");
                    }
                    veritas_engine::Applied::Written { backup: Some(b) } => {
                        println!("{verb:<10} {file} (previous content in {})", b.display());
                    }
                }
            }
            println!("agent: {}; restart it for the change to load", agent.name());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("veritas-engine: {error}");
            ExitCode::from(2)
        }
    }
}

/// Remove this program's hooks, and for Codex its MCP block, from the agent's own files. Needs
/// neither the constitution nor the manifest to load: it must work when they are what is broken.
fn run_uninstall(agent: veritas_engine::Agent) -> ExitCode {
    let outcome = veritas_engine::Homes::from_env()
        .and_then(|homes| veritas_engine::uninstall(agent, &homes));
    print_reports(agent, "removed", outcome)
}

/// Report, event by event, whether the settings file holds this program's hooks. Exit 1 when
/// any is missing or stale. The constitution has already loaded.
fn run_doctor(path: &std::path::Path, setup: Result<veritas_engine::Setup, String>) -> ExitCode {
    let setup = match setup {
        Ok(setup) => setup,
        Err(error) => {
            eprintln!("veritas-engine: {error}");
            return ExitCode::from(2);
        }
    };
    let settings = match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("not valid JSON: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::json!({})),
        Err(e) => Err(e.to_string()),
    };
    let settings = match settings {
        Ok(settings) => settings,
        Err(error) => {
            eprintln!("veritas-engine: {}: {error}", path.display());
            return ExitCode::from(2);
        }
    };
    println!("constitution and manifest load; matrix checked at start");
    println!("hooks in {}:", path.display());
    let mut healthy = true;
    let agent = veritas_engine::Homes::from_env()
        .ok()
        .filter(|homes| homes.hooks_file(veritas_engine::Agent::Codex) == path)
        .map_or(veritas_engine::Agent::ClaudeCode, |_| {
            veritas_engine::Agent::Codex
        });
    for (event, state) in veritas_engine::diagnose_for(&settings, &setup, agent) {
        match state {
            veritas_engine::HookState::Installed => println!("  ok      {event}"),
            veritas_engine::HookState::Missing => {
                healthy = false;
                println!("  MISSING {event}");
            }
            veritas_engine::HookState::Stale(command) => {
                healthy = false;
                println!("  STALE   {event}: {command}");
            }
        }
    }
    if healthy {
        ExitCode::SUCCESS
    } else {
        println!("fix with: veritas-engine ... --apply {}", path.display());
        ExitCode::FAILURE
    }
}

/// The operator's channel for an origin an agent cannot claim: one request as JSON on stdin, the
/// record on stdout. The server must not be running on the same store (the lock says so).
/// `--learn`: search for rules that explain a dataset and write the report. Nothing is promoted:
/// the report is a candidate for the operator, who edits the constitution or does not.
fn run_learn(
    args: &Args,
    model: &veritas_infer::Model,
    dataset: &std::path::Path,
    bias: &std::path::Path,
) -> ExitCode {
    let Some(state) = args.state.as_deref() else {
        eprintln!("veritas-engine: reports live in the state directory; do not use --no-state");
        return ExitCode::from(1);
    };
    match veritas_engine::learned::run(model, dataset, bias, state) {
        Ok(report) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "id": report.id(),
                    "clauses": report.hypothesis.iter().map(|l| l.clause.as_str()).collect::<Vec<_>>(),
                    "train": {"true_positives": report.train.true_positives, "false_positives": report.train.false_positives, "false_negatives": report.train.false_negatives, "true_negatives": report.train.true_negatives},
                    "holdout": {"true_positives": report.holdout.true_positives, "false_positives": report.holdout.false_positives, "false_negatives": report.holdout.false_negatives, "true_negatives": report.holdout.true_negatives},
                    "holdout_warning": report.holdout_reading().warning(),
                    "exhausted": report.search.exhausted,
                    "restrictions": report.restrictions,
                    "budget": {"max_candidates": report.budget.max_candidates, "max_evaluations": report.budget.max_evaluations, "max_steps": report.budget.max_steps},
                    "searched": {"generated": report.search.generated, "evaluated": report.search.evaluated, "stages": {"base": report.search.stages.base, "recursive": report.search.stages.recursive, "pruning": report.search.stages.pruning, "rescoring": report.search.stages.rescoring, "whole": report.search.stages.whole}, "below_min_support": report.search.rejected_support, "over_max_false_positives": report.search.rejected_false_positives, "not_judged_out_of_steps": report.search.skipped_budget, "refused_by_the_evaluator": report.search.skipped_refused},
                    "next": "a candidate for you to read; nothing was added to the constitution",
                }))
                .unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("veritas-engine: {error}");
            ExitCode::from(1)
        }
    }
}

/// `--list-decisions` and `--export-dataset`: name recorded decisions, and turn the ones the
/// operator labeled into a dataset for `--learn`.
fn run_decision_data(args: &Args, model: &veritas_infer::Model) -> ExitCode {
    let Some(state) = args.state.as_deref() else {
        eprintln!("veritas-engine: decisions live in the state directory; do not use --no-state");
        return ExitCode::from(1);
    };
    let print = |value: serde_json::Value| {
        println!(
            "{}",
            serde_json::to_string_pretty(&value).unwrap_or_default()
        );
        ExitCode::SUCCESS
    };
    if args.list_decisions {
        return print(serde_json::json!({
            "meaning": "recorded decisions, newest last; write the ids you judge right or wrong into a labels file",
            "decisions": veritas_engine::export::list(state, 500),
        }));
    }
    let Some(labels) = &args.export_dataset else {
        return ExitCode::from(1);
    };
    match veritas_engine::export::export(model, state, labels) {
        Ok((path, version)) => print(serde_json::json!({
            "dataset": path, "version": version,
            "next": "veritas-engine --learn <dataset> --bias <bias.json>; nothing was learned or changed",
        })),
        Err(error) => {
            eprintln!("veritas-engine: {error}");
            ExitCode::from(1)
        }
    }
}

/// `--promote-learned`: write a proposal (a `veritas` block and a patch) for the operator to review.
/// The constitution is not touched.
fn run_promote(args: &Args, model: &veritas_infer::Model, id: &str) -> ExitCode {
    let Some(state) = args.state.as_deref() else {
        eprintln!("veritas-engine: reports live in the state directory; do not use --no-state");
        return ExitCode::from(1);
    };
    match veritas_engine::learned::promote(model, state, id) {
        Ok(proposal) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "markdown": proposal.markdown,
                    "patch": proposal.patch,
                    "next": "read the markdown; to adopt it, apply the patch inside the repository that holds constitution/, then regenerate the manifest yourself. Nothing was applied.",
                }))
                .unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("veritas-engine: {error}");
            ExitCode::from(1)
        }
    }
}

/// `--learned <action>`: the operator's own commands over datasets, reports and the candidate
/// lifecycle. Nothing here is an MCP tool, and the lifecycle actions record under the operator's
/// authority, so an agent can neither reach nor imitate them.
fn run_learned<'a>(
    args: &'a Args,
    model: &veritas_infer::Model,
    constitution: &'a Constitution,
    version: &veritas_engine::names::ConstitutionVersion,
    action: &str,
) -> ExitCode {
    use veritas_engine::{candidate, learned};
    let Some(state) = args.state.as_deref() else {
        eprintln!(
            "veritas-engine: learned data live in the state directory; do not use --no-state"
        );
        return ExitCode::from(1);
    };
    let need = |value: &Option<String>, flag: &str| {
        value
            .clone()
            .ok_or_else(|| format!("`--learned {action}` needs `{flag}`"))
    };
    let dataset = || {
        args.on
            .clone()
            .ok_or_else(|| format!("`--learned {action}` needs `--on <dataset.json>`"))
    };
    let ctx = |dir: &'a std::path::Path| candidate::Context {
        version: version.clone(),
        constitution,
        state,
        epistemic: dir,
    };
    let result = match action {
        "validate" => dataset().and_then(|d| learned::validate_dataset(&d)),
        "import" => dataset().and_then(|d| learned::import_dataset(state, &d)),
        "audit" => need(&args.report, "--report <id>")
            .and_then(|id| dataset().and_then(|d| learned::audit_stored(state, &id, &d))),
        "export-reviewed" => dataset().and_then(|reviews| {
            veritas_engine::export::export_reviewed(model, state, &reviews).map(
                |(path, version, summary)| {
                    serde_json::json!({
                        "dataset": path, "version": version, "reviewed": summary,
                        "next": "veritas-engine --learn <dataset> --bias <bias.json> on the training part; replay on the validation part with `--learned replay`",
                    })
                },
            )
        }),
        "trace" => need(&args.report, "--report <decision id or dataset version>")
            .and_then(|key| veritas_engine::export::trace(state, &key)),
        "replay" => need(&args.report, "--report <id>")
            .and_then(|id| dataset().and_then(|d| veritas_engine::replay::run(state, &id, &d))),
        "follow-up" => need(&args.report, "--report <id>")
            .and_then(|id| dataset().and_then(|d| veritas_engine::replay::follow_up(state, &id, &d))),
        "status" => need(&args.report, "--report <id>").and_then(|id| {
            let mut answer = learned::status(state, &id)?;
            if let Some(dir) = args.epistemic.as_deref() {
                answer["candidate"] = candidate::standing(model, &ctx(dir), &id)?;
            }
            Ok(answer)
        }),
        "record" | "approve" | "reject" | "revalidate" => {
            let Some(dir) = args.epistemic.as_deref() else {
                eprintln!(
                    "veritas-engine: `--learned {action}` writes the ledger; give `--epistemic <dir>`"
                );
                return ExitCode::from(1);
            };
            need(&args.report, "--report <id>").and_then(|id| {
                candidate::act(
                    model,
                    &ctx(dir),
                    action,
                    &id,
                    &candidate::Words {
                        authority: args.authority.as_deref(),
                        reason: args.reason.as_deref(),
                        dataset: args.on.as_deref(),
                    },
                )
            })
        }
        other => Err(format!(
            "`--learned` takes validate, import, audit, status, record, approve, reject, revalidate, export-reviewed, replay, follow-up or trace; not `{other}`"
        )),
    };
    match result {
        Ok(answer) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&answer).unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("veritas-engine: {error}");
            ExitCode::from(1)
        }
    }
}

fn run_evaluate_learned(
    args: &Args,
    model: &veritas_infer::Model,
    id: &str,
    dataset: &std::path::Path,
) -> ExitCode {
    let Some(state) = args.state.as_deref() else {
        eprintln!("veritas-engine: reports live in the state directory; do not use --no-state");
        return ExitCode::from(1);
    };
    match veritas_engine::learned::evaluate_stored(model, state, id, dataset) {
        Ok(measured) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&measured).unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("veritas-engine: {error}");
            ExitCode::from(1)
        }
    }
}

fn run_attest(server: &EngineServer) -> ExitCode {
    let mut raw = String::new();
    if let Err(error) = std::io::stdin().take(65_536).read_to_string(&mut raw) {
        eprintln!("veritas-engine: {error}");
        return ExitCode::from(2);
    }
    let request: veritas_engine::Request = match serde_json::from_str(&raw) {
        Ok(request) => request,
        Err(error) => {
            eprintln!("veritas-engine: not a request: {error}");
            return ExitCode::from(2);
        }
    };
    match server.attest(request) {
        Ok(record) => {
            println!("{}", serde_json::to_string(&record).unwrap_or_default());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("veritas-engine: refused: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The program on `PATH`, if any.
fn on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

/// Replace this process with the agent (so the terminal and signals are its own); where that is not
/// possible, run it and pass its exit code on.
fn launch(mut command: std::process::Command) -> ExitCode {
    #[cfg(unix)]
    {
        let error = std::os::unix::process::CommandExt::exec(&mut command);
        eprintln!(
            "veritas-engine: cannot start {:?}: {error}",
            command.get_program()
        );
        ExitCode::from(127)
    }
    #[cfg(not(unix))]
    match command.status() {
        Ok(status) => ExitCode::from(u8::try_from(status.code().unwrap_or(1)).unwrap_or(1)),
        Err(error) => {
            eprintln!(
                "veritas-engine: cannot start {:?}: {error}",
                command.get_program()
            );
            ExitCode::from(127)
        }
    }
}

/// `run`, `install`, `uninstall` and `doctor`. Only `uninstall` works without a constitution that
/// loads: removing the hooks must not depend on what may be broken.
fn run_subcommand(cli: veritas_engine::cli::Cli) -> ExitCode {
    use veritas_engine::cli::Command;
    let fail = |message: String| {
        eprintln!("veritas-engine: {message}");
        ExitCode::from(2)
    };
    let homes = match veritas_engine::Homes::from_env() {
        Ok(homes) => homes,
        Err(error) => return fail(error),
    };
    if let Command::Uninstall(agent) = cli.command {
        let outcome = veritas_engine::uninstall(agent, &homes);
        return print_reports(agent, "removed", outcome);
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    let env = |name: &str| std::env::var(name).ok();
    let data_dir = veritas_engine::cli::data_dir(&env, &homes.home);
    // `install` copies a source; everything else uses the installed copy when there is one.
    let installed = data_dir.join("constitution");
    let wants_source = matches!(cli.command, Command::Install(_));
    let (constitution_dir, manifest) = match veritas_engine::cli::resolve(
        &cli.paths(),
        &env,
        &homes.home,
        &cwd,
        (!wants_source).then_some(installed.as_path()),
    ) {
        Ok(paths) => paths,
        Err(error) => return fail(error),
    };
    // Refuse before wiring or launching anything: an agent started under a constitution that does
    // not load would have hooks that ask about everything.
    let loaded = Constitution::load(&constitution_dir, &manifest)
        .map_err(|e| e.to_string())
        .and_then(|c| {
            build_model(&c, Limits::default())
                .map(|_| ())
                .map_err(|e| e.to_string())
        });
    if let Err(error) = loaded {
        eprintln!("veritas-engine: the constitution does not load: {error}");
        return ExitCode::FAILURE;
    }
    let absolute = |path: &PathBuf| {
        path.canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))
    };
    let setup = std::env::current_exe()
        .map_err(|e| e.to_string())
        .and_then(|binary| {
            Ok(veritas_engine::Setup {
                binary,
                constitution: absolute(&constitution_dir)?,
                manifest: absolute(&manifest)?,
                state: cli
                    .state
                    .clone()
                    .or_else(|| default_state_dir(|name| std::env::var(name).ok())),
                library: None,
            })
        });
    let mut setup = match setup {
        Ok(setup) => setup,
        Err(error) => return fail(error),
    };
    // Installing, and `run` when it wires the agent, put the constitution in the data directory
    // first and point the hooks at that copy, not at a checkout.
    let copies = matches!(cli.command, Command::Install(_))
        || matches!(cli.command, Command::Run { autowire: true, .. });
    if copies {
        match veritas_engine::install_constitution(&setup.constitution, &setup.manifest, &data_dir)
        {
            Ok((copy, change)) => {
                if let veritas_engine::Applied::Written { backup } = change {
                    eprintln!(
                        "veritas-engine: constitution installed in {}",
                        copy.display()
                    );
                    if let Some(previous) = backup {
                        eprintln!(
                            "veritas-engine: the previous copy is {}",
                            previous.display()
                        );
                    }
                }
                setup.constitution = copy;
            }
            Err(error) => return fail(format!("could not install the constitution: {error}")),
        }
    }
    match cli.command {
        Command::Uninstall(_) => ExitCode::SUCCESS, // handled above
        Command::Install(agent) => print_reports(
            agent,
            "installed",
            veritas_engine::install(agent, &setup, &homes),
        ),
        Command::Doctor(which) => {
            let agents = which.map_or(
                vec![
                    veritas_engine::Agent::ClaudeCode,
                    veritas_engine::Agent::Codex,
                ],
                |a| vec![a],
            );
            let mut healthy = true;
            for agent in agents {
                println!("{}:", agent.name());
                match veritas_engine::doctor(agent, &setup, &homes) {
                    Ok(lines) => {
                        for (name, state) in lines {
                            match state {
                                veritas_engine::HookState::Installed => {
                                    println!("  ok      {name}")
                                }
                                veritas_engine::HookState::Missing => {
                                    healthy = false;
                                    println!("  MISSING {name}");
                                }
                                veritas_engine::HookState::Stale(why) => {
                                    healthy = false;
                                    println!("  STALE   {name}: {why}");
                                }
                            }
                        }
                    }
                    Err(error) => return fail(error),
                }
                if agent == veritas_engine::Agent::ClaudeCode {
                    let here = std::env::current_dir().unwrap_or_default();
                    for file in veritas_engine::also_installed_in(&here, &homes.hooks_file(agent)) {
                        println!(
                            "  WARN    the hooks are also in {}: every message appears twice and \
                             every decision is recorded twice; remove them from one of the two",
                            file.display()
                        );
                    }
                }
            }
            // Learning is optional: what is wrong with it is said and does not fail the check.
            println!("learning:");
            for (level, line) in
                veritas_engine::learned::health(setup.state.as_deref(), &setup.constitution)
            {
                println!("  {level:<7} {line}");
            }
            if healthy {
                ExitCode::SUCCESS
            } else {
                println!("fix with: veritas-engine install <agent>");
                ExitCode::FAILURE
            }
        }
        Command::Run {
            agent,
            yolo,
            autowire,
            ai_memory,
            ai_memory_args,
            native,
        } => {
            if autowire {
                match veritas_engine::install(agent, &setup, &homes) {
                    Ok(reports) => {
                        for report in reports {
                            if let veritas_engine::Applied::Written { .. } = report.change {
                                eprintln!("veritas-engine: wired {}", report.file.display());
                            }
                        }
                    }
                    Err(error) => return fail(format!("could not wire {}: {error}", agent.name())),
                }
            }
            let harness = match agent {
                veritas_engine::Agent::ClaudeCode => "claude",
                veritas_engine::Agent::Codex => "codex",
            };
            let mut command = match on_path("ai-memory").filter(|_| ai_memory) {
                Some(program) => {
                    let mut command = std::process::Command::new(program);
                    command.arg("run");
                    command.args(&ai_memory_args);
                    if yolo {
                        command.arg("--yolo");
                    }
                    command.arg(harness);
                    command
                }
                None => {
                    let mut command = std::process::Command::new(harness);
                    if yolo {
                        command.arg(match agent {
                            veritas_engine::Agent::ClaudeCode => "--dangerously-skip-permissions",
                            veritas_engine::Agent::Codex => {
                                "--dangerously-bypass-approvals-and-sandbox"
                            }
                        });
                    }
                    command
                }
            };
            command
                .args(native)
                .env("VERITAS_CONSTITUTION", &setup.constitution)
                .env("VERITAS_MANIFEST", &setup.manifest);
            launch(command)
        }
    }
}

/// What the log calls this run of the binary.
fn operation_of(args: &Args) -> Operation {
    match args.hook {
        Some(Event::PreToolUse) => return Operation::HookPreToolUse,
        Some(Event::PostToolUse) => return Operation::HookPostToolUse,
        Some(Event::UserPromptSubmit) => return Operation::HookUserPromptSubmit,
        Some(Event::Stop) => return Operation::HookStop,
        None => {}
    }
    if args.command {
        Operation::Command
    } else {
        Operation::Start
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match veritas_engine::cli::parse(&argv) {
        Ok(Some(cli)) => return run_subcommand(cli),
        Ok(None) => {}
        Err(message) => {
            eprintln!("veritas-engine: {message}\n{SUBCOMMANDS}");
            return ExitCode::from(2);
        }
    }
    let args = match parse_args() {
        Ok(args) => args,
        Err(message) => {
            eprintln!("veritas-engine: {message}");
            return ExitCode::from(2);
        }
    };
    if let Some(agent) = args.uninstall {
        return run_uninstall(agent);
    }
    let mut start = Some(Request::begin(
        args.log.as_ref(),
        Component::VeritasEngine,
        operation_of(&args),
    ));
    let code = run(args, &mut start).await;
    // A command: a server ended this event itself, before it began to serve.
    if let Some(start) = start {
        start.finish(if code == ExitCode::SUCCESS {
            Ok(())
        } else {
            Err(Code::InvalidInput)
        });
    }
    code
}

async fn run(args: Args, start: &mut Option<Request>) -> ExitCode {
    let constitution =
        match veritas_knowledge::load_constitution(&args.constitution, &args.manifest) {
            Ok(constitution) => constitution,
            Err(error) => {
                return refuse(&args, start, &error.to_string());
            }
        };
    let model = match build_model(&constitution, Limits::default()) {
        Ok(model) => model,
        Err(error) => {
            return refuse(&args, start, &error.to_string());
        }
    };
    if args.print_config || args.apply.is_some() || args.install.is_some() || args.doctor.is_some()
    {
        return run_install(&args);
    }
    if let (Some(dataset), Some(bias)) = (&args.learn, &args.bias) {
        return run_learn(&args, &model, dataset, bias);
    }
    if let Some(action) = &args.learned {
        return run_learned(
            &args,
            &model,
            &constitution,
            &veritas_engine::constitution_version(&constitution),
            action,
        );
    }
    if args.interventions {
        let Some(state) = args.state.as_deref() else {
            eprintln!(
                "veritas-engine: the record is in the state directory; do not use --no-state"
            );
            return ExitCode::FAILURE;
        };
        println!(
            "{}",
            serde_json::to_string_pretty(&veritas_engine::interventions::of_state(state))
                .unwrap_or_default()
        );
        return ExitCode::SUCCESS;
    }
    if args.list_decisions || args.export_dataset.is_some() {
        return run_decision_data(&args, &model);
    }
    if let Some(id) = &args.promote_learned {
        return run_promote(&args, &model, id);
    }
    if let (Some(id), Some(dataset)) = (&args.evaluate_learned, &args.on) {
        return run_evaluate_learned(&args, &model, id, dataset);
    }
    if args.observatory {
        if let Some(start) = start.take() {
            start.finish(Ok(()));
        }
        return run_observatory(
            &args,
            &model,
            &veritas_engine::constitution_version(&constitution),
        );
    }
    if args.scan || args.capabilities || args.promotions || args.refresh || args.inspect.is_some() {
        return run_capabilities(
            &args,
            &model,
            &veritas_engine::constitution_version(&constitution),
        );
    }
    let server = match EngineServer::new(model) {
        Ok(server) => server,
        Err(error) => {
            return refuse(&args, start, &error.to_string());
        }
    };
    let server = match server.with_store(
        veritas_engine::constitution_version(&constitution),
        args.epistemic.as_deref(),
    ) {
        Ok(server) => server,
        Err(error) => return refuse(&args, start, &format!("epistemic state: {error}")),
    };
    let mut docs = veritas_knowledge::KnowledgeServer::new(constitution.clone());
    if let Some(dir) = &args.library {
        match veritas_knowledge::open_library(dir, &args.author) {
            Ok(library) => docs = docs.with_library(library),
            Err(error) => return refuse(&args, start, &format!("library: {error}")),
        }
    }
    let server = server.with_docs(docs);
    if args.attest {
        return run_attest(&server);
    }
    if let Some(command) = &args.explain {
        let guarded = guarded_paths(&args);
        let hook = Hook::new(
            server.model(),
            server.classifier(),
            args.state.as_deref(),
            protected_paths(&args),
        )
        .with_guarded(guarded.0, guarded.1)
        .for_constitution(veritas_engine::constitution_version(&constitution).as_str());
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
        println!(
            "{}",
            serde_json::to_string_pretty(&hook.explain(command, &cwd)).unwrap_or_default()
        );
        return ExitCode::SUCCESS;
    }
    if let Some(event) = args.hook {
        return run_hook(event, &server, &args, &constitution, start);
    }
    // The tables are enumerated cell by cell when a server starts or on request, not in a hook:
    // a hook starts a process per tool call, and the loader already checked the declarations.
    if args.hook.is_none() && args.eval.is_none() && args.corpus.is_none() && args.cases.is_none() {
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
                return refuse(
                    &args,
                    start,
                    &format!("{} matrix violations", violations.len()),
                );
            }
        }
    }
    if let Some(path) = args.cases.as_deref() {
        let result = veritas_engine::corpus_report::read_corpus(path).and_then(|text| {
            veritas_engine::cases::cases_report(server.model(), server.classifier(), &text)
        });
        return match result {
            Ok((report, well_formed)) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).unwrap_or_default()
                );
                if well_formed {
                    ExitCode::SUCCESS
                } else {
                    eprintln!("veritas-engine: the case set has problems (see `set_problems`)");
                    ExitCode::FAILURE
                }
            }
            Err(error) => {
                eprintln!("veritas-engine: {error}");
                ExitCode::from(2)
            }
        };
    }
    if let Some(path) = args.corpus.as_deref() {
        let result = veritas_engine::corpus_report::read_corpus(path).and_then(|text| {
            veritas_engine::corpus_report::corpus_report(server.classifier(), &text, args.compare)
        });
        return match result {
            Ok((report, clean)) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).unwrap_or_default()
                );
                if clean {
                    ExitCode::SUCCESS
                } else {
                    eprintln!(
                        "veritas-engine: the partitions leak into each other (see `leakage`)"
                    );
                    ExitCode::FAILURE
                }
            }
            Err(error) => {
                eprintln!("veritas-engine: {error}");
                ExitCode::from(2)
            }
        };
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
    // What the hooks observed is shared with this server only through the harness's own signals:
    // the session id in the process environment and the working directory it was started in.
    let server = match args.skills.clone() {
        Some(dir) => {
            if !dir.is_dir() {
                return refuse(
                    &args,
                    start,
                    &format!("--skills {} is not a directory", dir.display()),
                );
            }
            server.with_skills(dir, std::env::current_dir().unwrap_or_default())
        }
        None => server,
    };
    let server = if let Some(state) = args.state.clone() {
        server.with_evidence(EvidenceContext {
            state: Some(state),
            session: std::env::var("CLAUDE_CODE_SESSION_ID").ok(),
            cwd: std::env::current_dir().unwrap_or_default(),
            constitution: veritas_engine::constitution_version(&constitution).to_string(),
        })
    } else {
        server
    };
    let (guarded, kept) = guarded_paths(&args);
    let hook_config = veritas_engine::CodexHookConfig {
        constitution: args.constitution.clone(),
        manifest: args.manifest.clone(),
        state: args.state.clone(),
        protected: protected_paths(&args),
        guarded,
        kept,
        log: args.log.clone(),
    };
    let server = if args.codex_hook_server {
        server.with_codex_hook(hook_config)
    } else {
        server
    };
    let server = server.with_log(args.log.clone());
    if let Some(start) = start.take() {
        start.finish(Ok(()));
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

#[cfg(test)]
mod tests {
    use super::default_state_dir;
    use std::path::PathBuf;

    fn got(pairs: &[(&str, &str)]) -> Option<PathBuf> {
        default_state_dir(|name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    #[cfg(not(windows))]
    #[test]
    fn the_default_state_directory_follows_xdg_then_home_and_never_a_relative_path() {
        assert_eq!(
            got(&[("XDG_STATE_HOME", "/x"), ("HOME", "/h")]),
            Some(PathBuf::from("/x/veritas"))
        );
        assert_eq!(
            got(&[("HOME", "/h")]),
            Some(PathBuf::from("/h/.local/state/veritas"))
        );
        // A relative XDG value is ignored (the spec says so), and with no HOME there is no default.
        assert_eq!(
            got(&[("XDG_STATE_HOME", "rel"), ("HOME", "/h")]),
            Some(PathBuf::from("/h/.local/state/veritas"))
        );
        assert_eq!(got(&[("HOME", "rel")]), None);
        assert_eq!(got(&[]), None);
    }

    #[cfg(windows)]
    #[test]
    fn the_default_state_directory_is_under_local_app_data_and_never_relative() {
        assert_eq!(
            got(&[("LOCALAPPDATA", r"C:\Users\u\AppData\Local")]),
            Some(PathBuf::from(r"C:\Users\u\AppData\Local").join("veritas"))
        );
        assert_eq!(got(&[("LOCALAPPDATA", "rel")]), None);
        assert_eq!(got(&[("HOME", r"C:\h")]), None);
    }
}
