#!/usr/bin/env python3
"""Run the recorded boundary mutations against a copy of a commit.

Each entry of docs/maturity/boundary-mutations.toml is one deliberate defect in the code that
enforces a boundary of docs/security-boundaries.md, and the test command that has to notice it.
This is what makes a mutation result reproducible: the edit, the commit, the command and the
expected outcome are all written down, and the work happens on an extracted copy of the commit,
never on the working tree.

  scripts/boundary-mutations.py [--commit REV] [--only ID[,ID]] [--list] [--keep]

Outcomes: detected (the tests ran and failed), survived (they passed), unviable (the mutated code
does not compile), timeout (inconclusive), not-applied (the text to replace was not found exactly
once: the entry is stale). An entry marked `expect = "equivalent"` is a mutant shown not to change
behavior; it is expected to survive, and one that is detected instead is reported as unexpected.
Exit status is 0 only if every entry gave its expected outcome. Python 3.11 or newer.
"""
import argparse
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MANIFEST = ROOT / "docs" / "maturity" / "boundary-mutations.toml"
CACHE = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "veritas-boundary-mutations"
TIMEOUT = int(os.environ.get("VERITAS_MUTATION_TIMEOUT", "900"))


def cargo():
    if shutil.which("mise"):
        return ["mise", "x", "rust@1.95.0", "--", "cargo"]
    return ["cargo"]


def run_tests(work, args, env):
    """(outcome, tail) of one test command: ran-green, ran-red, no-build or timeout."""
    try:
        p = subprocess.run(
            cargo() + args, cwd=work, env=env, capture_output=True, text=True, timeout=TIMEOUT
        )
    except subprocess.TimeoutExpired:
        return "timeout", ""
    out = p.stdout + p.stderr
    if p.returncode == 0:
        return "green", out
    if "test result: FAILED" in out or "panicked at" in out:
        return "red", out
    return "no-build", out


def main():
    sys.stdout.reconfigure(line_buffering=True)
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    ap.add_argument("--commit", default="HEAD")
    ap.add_argument("--only", default="")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--keep", action="store_true", help="keep the extracted copy")
    a = ap.parse_args()

    entries = tomllib.loads(MANIFEST.read_text())["mutation"]
    if a.only:
        wanted = set(a.only.split(","))
        entries = [e for e in entries if e["id"] in wanted or e["boundary"] in wanted]
    if a.list:
        for e in entries:
            print(f'{e["id"]}\t{e["boundary"]}\t{e.get("expect", "detected")}\t{e["what"]}')
        return 0
    if not entries:
        print("no entry selected", file=sys.stderr)
        return 2

    sha = subprocess.check_output(["git", "rev-parse", a.commit], cwd=ROOT, text=True).strip()
    work = Path(tempfile.mkdtemp(prefix="veritas-mut-", dir=CACHE.parent if CACHE.parent.exists() else None))
    CACHE.mkdir(parents=True, exist_ok=True)
    env = {**os.environ, "CARGO_TARGET_DIR": str(CACHE / "target")}
    try:
        archive = subprocess.run(["git", "archive", sha], cwd=ROOT, capture_output=True, check=True).stdout
        tmp_tar = work / "src.tar"
        tmp_tar.write_bytes(archive)
        tree = work / "tree"
        tree.mkdir()
        with tarfile.open(tmp_tar) as t:
            t.extractall(tree, filter="data")
        # A file from `git archive` carries the commit's date. Cargo trusts dates, and the shared
        # target directory holds what an earlier run built from a mutated copy: with an old date
        # it would reuse that binary and the "baseline" would be a mutant. Date every file now.
        for f in [tree, *tree.rglob("*")]:
            os.utime(f, follow_symlinks=False)
        print(f"commit {sha}, copy in {tree}, target {CACHE / 'target'}")

        # The baseline has to be green for every command, or "detected" would mean nothing.
        commands = {tuple(e["test"]) for e in entries}
        for c in sorted(commands):
            outcome, out = run_tests(tree, list(c), env)
            print(f"baseline {' '.join(c)}: {outcome}")
            if outcome != "green":
                print(out[-2000:], file=sys.stderr)
                print("the baseline is not green: no mutation result would mean anything", file=sys.stderr)
                return 2

        bad = 0
        print("id\tboundary\texpected\tgot\twhat")
        for e in entries:
            path = tree / e["file"]
            original = path.read_text()
            expect = e.get("expect", "detected")
            if original.count(e["old"]) != 1:
                got = "not-applied"
            else:
                path.write_text(original.replace(e["old"], e["new"], 1))
                try:
                    outcome, _ = run_tests(tree, e["test"], env)
                finally:
                    path.write_text(original)
                got = {"red": "detected", "green": "survived", "no-build": "unviable"}.get(outcome, outcome)
            ok = got == ("survived" if expect == "equivalent" else "detected")
            bad += not ok
            print(f'{e["id"]}\t{e["boundary"]}\t{expect}\t{got}{"" if ok else "  <-- UNEXPECTED"}\t{e["what"]}')
        print(f"{len(entries) - bad} of {len(entries)} gave the expected outcome")
        # Every edit was undone: the same commands must be green again, or a result above is suspect.
        for c in sorted(commands):
            outcome, out = run_tests(tree, list(c), env)
            print(f"baseline after {' '.join(c)}: {outcome}")
            if outcome != "green":
                print(out[-2000:], file=sys.stderr)
                return 2
        return 1 if bad else 0
    finally:
        if not a.keep:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
