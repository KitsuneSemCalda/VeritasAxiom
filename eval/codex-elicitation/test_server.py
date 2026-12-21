"""Protocol-level tests with a fake policy engine and synthetic requests."""

import json
import pathlib
import subprocess
import sys
import unittest

SERVER = pathlib.Path(__file__).with_name("server.py")


class Protocol(unittest.TestCase):
    def run_case(self, engine_output, reply=None):
        engine = [sys.executable, "-c", "print(" + repr(engine_output) + ")"]
        process = subprocess.Popen([sys.executable, str(SERVER), "--", *engine],
                                   stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.addCleanup(lambda: process.poll() is None and process.kill())
        payload = {"tool_name": "Bash", "tool_input": {"command": "echo synthetic"}}
        process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                                      "params": {"name": "check", "arguments": {"payload": payload}}}) + "\n")
        process.stdin.flush()
        first = json.loads(process.stdout.readline())
        if reply is not None:
            self.assertEqual(first["method"], "elicitation/create")
            self.assertIn("echo synthetic", first["params"]["message"])
            process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": first["id"], "result": reply}) + "\n")
            process.stdin.flush()
            first = json.loads(process.stdout.readline())
        process.stdin.close()
        process.wait(timeout=5)
        process.stdout.close()
        return json.loads(first["result"]["content"][0]["text"])

    def test_ask_requires_explicit_accept_and_true(self):
        ask = json.dumps({"hookSpecificOutput": {"permissionDecision": "ask", "permissionDecisionReason": "test"}})
        self.assertEqual(self.run_case(ask, {"action": "accept", "content": {"approve": True}}), {})
        for reply in ({"action": "decline"}, {"action": "cancel"},
                      {"action": "accept", "content": {"approve": False}},
                      {"action": "accept", "content": {"approve": "true"}}):
            self.assertEqual(self.run_case(ask, reply)["hookSpecificOutput"]["permissionDecision"], "deny")

    def test_engine_deny_stays_deny(self):
        value = {"hookSpecificOutput": {"permissionDecision": "deny", "permissionDecisionReason": "forbidden"}}
        self.assertEqual(self.run_case(json.dumps(value)), value)

    def test_engine_silent_allow_passes(self):
        self.assertEqual(self.run_case(""), {})

    def test_engine_failure_is_deny(self):
        self.assertEqual(self.run_case("not json")["hookSpecificOutput"]["permissionDecision"], "deny")


if __name__ == "__main__":
    unittest.main()
