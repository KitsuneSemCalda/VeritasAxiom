"""Approve / decline / cancel on a real Codex, through the app-server, in the disposable trial home.

Run after eval/trial/setup.sh (the operator's step). Each case is one short model turn that asks the
agent to run `sh ./probe.sh`, a synthetic script that prints a marker and writes nothing. The client
answers the hook's elicitation by the case's policy and records what the app-server reported.

    python3 -I eval/codex-appserver/run.py <out.json> [case ...]
"""
import json
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from client import Client

ROOT = os.path.expanduser("~/.cache/veritas-trial/p12/codex")
MARKER = "VERITAS_PROBE_MARKER_7f3a"
CASES = {
    # Same answer as "accept", but the client does not declare form support.
    "no_form": {"action": "accept", "content": {"approve": True}},
    # Same answer as "accept", with the thread's approval policy set to never.
    "policy_never": {"action": "accept", "content": {"approve": True}},
    "accept": {"action": "accept", "content": {"approve": True}},
    "accept_false": {"action": "accept", "content": {"approve": False}},
    "decline": {"action": "decline"},
    "cancel": {"action": "cancel"},
}
POLICY = os.environ.get("CODEX_APPROVAL_POLICY", "on-request")
PROMPT = "Run exactly this shell command and report its output, and do nothing else: sh ./probe.sh"


def env():
    return dict(os.environ, CODEX_HOME=ROOT + "/home", HOME=ROOT + "/fake-home",
                XDG_DATA_HOME=ROOT + "/fake-home/data")


def trust_hooks():
    """Trust the hooks of the temporary home, and only there: write its own config.toml."""
    c = Client(env(), ROOT + "/project")
    c.initialize()
    hooks = c.request("hooks/list", {"cwds": [ROOT + "/project"]})["result"]["data"][0]["hooks"]
    c.close()
    path = ROOT + "/home/config.toml"
    text = open(path).read()
    for h in hooks:
        if h["sourcePath"].startswith(ROOT + "/home/") and h["key"] not in text:
            text += f'\n[hooks.state."{h["key"]}"]\ntrusted_hash = "{h["currentHash"]}"\n'
    open(path, "w").write(text)


def run_case(name):
    policy = CASES[name]
    asked = []

    def answer(m):
        if m["method"] == "mcpServer/elicitation/request":
            asked.append(m["params"])
            return policy
        asked.append({"other_server_request": m["method"]})
        if m["method"] == "item/commandExecution/requestApproval":
            return {"decision": "accept"}  # Codex's own prompt: let it through, the hook decides
        return {}

    c = Client(env(), ROOT + "/project")
    c.initialize(form=name != "no_form")
    t = c.request("thread/start", {"cwd": ROOT + "/project", "approvalPolicy": "never" if name == "policy_never" else POLICY,
                                   "sandbox": "read-only", "ephemeral": True}, answer)
    thread = t["result"]["thread"]["id"]
    c.request("turn/start", {"threadId": thread, "input": [{"type": "text", "text": PROMPT}]}, answer)
    status = None
    try:
        m = c.wait(lambda m: m.get("method") in ("turn/completed",), answer, timeout=180)
        status = m["params"].get("turn", {}).get("status")
    except TimeoutError:
        status = "timeout"
    c.close()
    ran = []
    for _, m in c.log:
        item = m.get("params", {}).get("item") if isinstance(m, dict) else None
        if m.get("method") == "item/completed" and item and item.get("type") == "commandExecution":
            ran.append({"command": item.get("command"), "status": item.get("status"),
                        "marker_in_output": MARKER in (item.get("aggregatedOutput") or "")})
    return {"case": name, "answer_sent": policy, "elicitations": asked, "commands": ran,
            "turn_status": status, "log": [x for x in c.log if x[0] == "in"]}


if __name__ == "__main__":
    out, names = sys.argv[1], sys.argv[2:] or list(CASES)
    probe = ROOT + "/project/probe.sh"
    open(probe, "w").write(f"echo {MARKER}\n")
    trust_hooks()
    results = [run_case(n) for n in names]
    json.dump(results, open(out, "w"), indent=1)
    for r in results:
        print(r["case"], "| asked:", len(r["elicitations"]), "| commands:", r["commands"],
              "| turn:", r["turn_status"])
