#!/usr/bin/env python3
"""Median latency of `decide` over stdio, and of the whole hook process, on a synthetic git tree
(todo P10 item 3).

    cargo build --release -p veritas-engine
    scripts/bench-decide.py [--mib 32] [--calls 21] [--binary target/release/veritas-engine]

Three cases, each on a warm server with one untimed call first and `calls` timed ones:
  state disabled          --no-state: nothing is read, so no tree is fingerprinted
  empty session evidence  a state directory and a session that has recorded an edit, no test run
  observed test run       the hook has seen `cargo test` pass in this tree
  ... with the log        the same, writing the activity log
The hook is timed as the harness sees it: the process from start to exit, with and without the log.

The tree is `--mib` MiB of files in a fresh `git init`, made in a temporary directory, so the
fingerprint has real bytes to read. The constitution manifest is generated into the same temporary
directory (the operator's manifest is never used or touched).
"""
import argparse, hashlib, json, os, shutil, statistics, subprocess, sys, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def make_tree(path: Path, mib: int) -> None:
    path.mkdir(parents=True)
    subprocess.run(["git", "init", "-q", str(path)], check=True)
    block = (b"fn synthetic() { /* padding */ }\n" * 1024)[:32768]
    files = mib * 32  # 32 KiB each
    for i in range(files):
        d = path / f"d{i % 64}"
        d.mkdir(exist_ok=True)
        (d / f"f{i}.rs").write_bytes(block + str(i).encode())
    subprocess.run(["git", "-C", str(path), "add", "-A"], check=True)
    subprocess.run(["git", "-C", str(path), "-c", "user.name=b", "-c", "user.email=b@b", "commit", "-qm", "x"], check=True)


class Server:
    def __init__(self, args, cwd, env):
        self.p = subprocess.Popen(args, cwd=cwd, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        self.n = 0
        self.rpc("initialize", {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "bench", "version": "0"}})
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
        self.p.stdin.flush()

    def rpc(self, method, params):
        self.n += 1
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params}) + "\n")
        self.p.stdin.flush()
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise SystemExit("server closed")
            msg = json.loads(line)
            if msg.get("id") == self.n:
                return msg

    def decide(self):
        r = self.rpc("tools/call", {"name": "decide", "arguments": {"actions": ["push"]}})
        return json.loads(r["result"]["content"][0]["text"])

    def close(self):
        self.p.stdin.close()
        self.p.wait(timeout=10)


def hook(binary, base, state, event, payload):
    subprocess.run([binary, *base, "--hook", event, "--state", str(state)], input=json.dumps(payload), text=True, capture_output=True, check=True)


def usage(binary):
    return subprocess.run([binary, "--nonsense", "x"], capture_output=True, text=True).stderr + subprocess.run([binary], capture_output=True, text=True).stderr


def timed_hook(binary, base, state, cwd, calls):
    payload = json.dumps({"session_id": "bench-session", "tool_use_id": "t", "cwd": str(cwd), "tool_name": "Bash", "tool_input": {"command": "git status"}})
    times = []
    for i in range(calls + 1):
        t = time.perf_counter()
        subprocess.run([binary, *base, "--hook", "pre-tool-use", "--state", str(state)], input=payload, text=True, capture_output=True, check=True)
        if i:
            times.append((time.perf_counter() - t) * 1000)
    return statistics.median(times), min(times), max(times), "git status"


def timed(server, calls):
    server.decide()  # warm
    times = []
    answer = None
    for _ in range(calls):
        t = time.perf_counter()
        answer = server.decide()
        times.append((time.perf_counter() - t) * 1000)
    return statistics.median(times), min(times), max(times), answer["decision"]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--mib", type=int, default=32)
    ap.add_argument("--calls", type=int, default=21)
    ap.add_argument("--binary", default=str(ROOT / "target/release/veritas-engine"))
    a = ap.parse_args()
    if not Path(a.binary).exists():
        sys.exit(f"{a.binary} not found: cargo build --release -p veritas-engine")
    tmp = Path(tempfile.mkdtemp(prefix="veritas-bench-"))
    try:
        tree = tmp / "tree"
        make_tree(tree, a.mib)
        # a manifest for the copy, in the format `generate_manifest` writes: sha256 and the relative
        # path of every markdown file, sorted. The operator's own manifest is not used.
        const = tmp / "constitution"
        shutil.copytree(ROOT / "constitution", const)
        manifest = tmp / "MANIFEST.sha256"
        lines = []
        for f in sorted(const.rglob("*.md")):
            lines.append(f"{hashlib.sha256(f.read_bytes()).hexdigest()}  {f.relative_to(const).as_posix()}")
        manifest.write_text("\n".join(lines) + "\n")
        base = ["--constitution", str(const), "--manifest", str(manifest), "--no-log"] if "--no-log" in usage(a.binary) else ["--constitution", str(const), "--manifest", str(manifest)]
        env = {"PATH": os.environ["PATH"], "CLAUDE_CODE_SESSION_ID": "bench-session"}
        results = {}
        s = Server([a.binary, *base, "--no-state"], tree, env)
        results["state disabled"] = timed(s, a.calls); s.close()
        state = tmp / "state"
        hook(a.binary, base, state, "post-tool-use", {"session_id": "bench-session", "cwd": str(tree), "tool_name": "Edit", "tool_input": {"file_path": "d0/f0.rs"}, "tool_response": {}})
        s = Server([a.binary, *base, "--state", str(state)], tree, env)
        results["empty session evidence"] = timed(s, a.calls); s.close()
        hook(a.binary, base, state, "post-tool-use", {"session_id": "bench-session", "cwd": str(tree), "tool_name": "Bash", "tool_input": {"command": "cargo test --workspace"}, "tool_response": {"stdout": "ok"}})
        s = Server([a.binary, *base, "--state", str(state)], tree, env)
        results["observed test run"] = timed(s, a.calls); s.close()
        results["hook process"] = timed_hook(a.binary, base, state, tree, a.calls)
        if "--no-log" in base:
            log = tmp / "log"
            log.mkdir(mode=0o750)
            logged = [*base[:-1], "--log", str(log)]
            s = Server([a.binary, *logged, "--state", str(state)], tree, env)
            results["observed test run, log"] = timed(s, a.calls); s.close()
            results["hook process, log"] = timed_hook(a.binary, logged, state, tree, a.calls)
        print(f"tree {a.mib} MiB, {a.calls} timed calls per case, median / min / max ms, decision")
        for k, (med, lo, hi, d) in results.items():
            print(f"  {k:24} {med:8.2f} {lo:8.2f} {hi:8.2f}  {d}")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


main()
