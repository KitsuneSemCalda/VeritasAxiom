#!/usr/bin/env python3
"""Experimental MCP hook adapter; not a production security boundary.

Runs one request at a time. The engine command is supplied after `--` and must
include `--hook pre-tool-use` and paths to an isolated constitution/manifest.
"""

import json
import subprocess
import sys


def send(value):
    print(json.dumps(value, ensure_ascii=False), flush=True)


def deny(reason):
    return {"hookSpecificOutput": {"hookEventName": "PreToolUse",
            "permissionDecision": "deny", "permissionDecisionReason": reason}}


def result(request_id, answer):
    send({"jsonrpc": "2.0", "id": request_id, "result": {
        "content": [{"type": "text", "text": json.dumps(answer)}]}})


def evaluate(engine, payload):
    try:
        run = subprocess.run(engine, input=json.dumps(payload), text=True,
                             capture_output=True, timeout=30, check=False)
        if run.returncode != 0:
            return deny("VeritasAxiom prototype: policy engine failed")
        if not run.stdout.strip():
            return {}
        answer = json.loads(run.stdout)
        decision = answer["hookSpecificOutput"]["permissionDecision"]
        if decision not in ("ask", "deny"):
            raise ValueError("unexpected decision")
        return answer
    except (OSError, subprocess.TimeoutExpired, ValueError, KeyError, TypeError):
        return deny("VeritasAxiom prototype: policy response unavailable or invalid")


def main():
    if len(sys.argv) < 3 or sys.argv[1] != "--":
        sys.exit("usage: server.py -- <engine> <engine arguments>")
    engine = sys.argv[2:]
    next_id = 0
    for line in sys.stdin:
        try:
            request = json.loads(line)
            method = request.get("method")
            request_id = request.get("id")
            if method == "initialize":
                send({"jsonrpc": "2.0", "id": request_id, "result": {
                    "protocolVersion": request["params"]["protocolVersion"],
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "veritas-elicitation-prototype", "version": "0.0.0"}}})
            elif method == "tools/list":
                send({"jsonrpc": "2.0", "id": request_id, "result": {"tools": [{
                    "name": "check", "description": "Experimental pre-tool policy check",
                    "inputSchema": {"type": "object", "properties": {
                        "payload": {"type": "object"}}, "required": ["payload"]}}]}})
            elif method == "tools/call":
                params = request.get("params", {})
                payload = params.get("arguments", {}).get("payload")
                if params.get("name") != "check" or not isinstance(payload, dict):
                    result(request_id, deny("VeritasAxiom prototype: invalid hook input"))
                    continue
                answer = evaluate(engine, payload)
                details = answer.get("hookSpecificOutput", {})
                if details.get("permissionDecision") != "ask":
                    result(request_id, answer)
                    continue
                next_id += 1
                elicitation_id = f"approval-{next_id}"
                send({"jsonrpc": "2.0", "id": elicitation_id,
                      "method": "elicitation/create", "params": {
                          "mode": "form",
                          "message": "Approve this one pending tool call?\nTool: "
                          + str(payload.get("tool_name")) + "\nInput: "
                          + json.dumps(payload.get("tool_input"), ensure_ascii=False)
                          + "\nReason: " + str(details.get("permissionDecisionReason", "")),
                          "requestedSchema": {"type": "object", "properties": {
                              "approve": {"type": "boolean", "title": "Approve this call"}},
                              "required": ["approve"]}}})
                response_line = sys.stdin.readline()
                try:
                    response = json.loads(response_line)
                    approved = (response.get("id") == elicitation_id
                                and response.get("result", {}).get("action") == "accept"
                                and response["result"].get("content", {}).get("approve") is True)
                except (ValueError, AttributeError, TypeError, KeyError):
                    approved = False
                result(request_id, {} if approved else deny("VeritasAxiom prototype: approval not granted"))
            elif request_id is not None:
                send({"jsonrpc": "2.0", "id": request_id, "error": {
                    "code": -32601, "message": "Method not found"}})
        except (ValueError, AttributeError, KeyError, TypeError):
            continue


if __name__ == "__main__":
    main()
