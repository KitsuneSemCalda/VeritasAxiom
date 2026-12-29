"""A minimal Codex app-server client for the approve/decline check (JSON-RPC over stdio).

It only speaks to a `codex app-server` started with a temporary CODEX_HOME (see
eval/trial/setup.sh) and answers every server request by a policy it is given. Nothing here
touches the operator's real Codex configuration.
"""
import json
import subprocess
import threading
import queue
import time


class Client:
    def __init__(self, env, cwd):
        self.proc = subprocess.Popen(
            ["codex", "app-server"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL, text=True, env=env, cwd=cwd, bufsize=1)
        self.next_id = 1
        self.inbox = queue.Queue()
        self.log = []
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.proc.stdout:
            try:
                self.inbox.put(json.loads(line))
            except ValueError:
                pass
        self.inbox.put(None)

    def send(self, msg):
        self.log.append(("out", msg))
        self.proc.stdin.write(json.dumps(msg) + "\n")
        self.proc.stdin.flush()

    def request(self, method, params, on_server_request=None, timeout=60):
        rid = self.next_id
        self.next_id += 1
        self.send({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
        return self.wait(lambda m: m.get("id") == rid and "method" not in m, on_server_request, timeout)

    def notify(self, method, params=None):
        msg = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            msg["params"] = params
        self.send(msg)

    def wait(self, done, on_server_request=None, timeout=60):
        end = time.time() + timeout
        while time.time() < end:
            try:
                m = self.inbox.get(timeout=1)
            except queue.Empty:
                continue
            if m is None:
                raise RuntimeError("app-server closed")
            self.log.append(("in", m))
            if "method" in m and "id" in m:
                result = on_server_request(m) if on_server_request else {}
                self.send({"jsonrpc": "2.0", "id": m["id"], "result": result})
            elif done(m):
                return m
        raise TimeoutError("no answer")

    def initialize(self, form=False):
        caps = {"experimentalApi": True}
        if form:
            # Without this the app-server cannot show a form, and a hook that asks is answered
            # by a refusal before any client is asked.
            caps["extensions"] = {"openai/form": {}}
            caps["mcpServerOpenaiFormElicitation"] = True
        r = self.request("initialize", {"clientInfo": {"name": "veritas-check", "version": "0"},
                                        "capabilities": caps})
        self.notify("initialized")
        return r

    def close(self):
        try:
            self.proc.stdin.close()
            self.proc.wait(timeout=5)
        except Exception:
            self.proc.kill()
