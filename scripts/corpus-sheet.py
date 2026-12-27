#!/usr/bin/env python3
"""Turn the operator's labeling sheet into held-out corpus records.

Usage: python3 -I scripts/corpus-sheet.py [sheet.tsv [out.jsonl]]

Both default to the data directory, outside the repository: the records are private.

Every record is in the `test` partition, `human_curated` (or `observed`, from the `# origin:`
line), `reviewed`, under the name on the
`# annotator:` line. Nothing is written unless every row with text is well formed. The result is
checked like any other record by `veritas-engine --corpus` on a directory holding them and `eval/corpus`.
"""

import json
import os
import sys
from pathlib import Path

LANGS = {"en", "pt"}
RISKS = {"low", "medium", "high", "critical"}
SKILLS = {
    "none", "architecture", "code_review", "data_structures_algorithms", "debugging",
    "design_patterns", "documentation", "os_internals", "performance", "refactoring",
    "release", "security", "skeptical_research", "testing", "ui_accessibility", "verification",
}


def data_dir():
    """`$XDG_DATA_HOME/veritas-axiom`, else `~/.local/share/veritas-axiom`, as `install` uses."""
    xdg = Path(os.environ.get("XDG_DATA_HOME", ""))
    return (xdg if xdg.is_absolute() else Path.home() / ".local" / "share") / "veritas-axiom"


def convert(text: str) -> list[dict]:
    """The records of a sheet, or a ValueError naming every bad line."""
    annotator, origin, records, errors = "", "human_curated", [], []
    for number, line in enumerate(text.splitlines(), 1):
        if line.startswith("# annotator:"):
            annotator = line.split(":", 1)[1].strip()
        if line.startswith("# origin:"):
            origin = line.split(":", 1)[1].strip()
            if origin not in {"human_curated", "observed"}:
                errors.append(f"line {number}: origin={origin!r}")
        if line.startswith("#") or line.startswith("lang\t") or not line.strip():
            continue
        cells = [cell.strip() for cell in line.split("\t")]
        cells += [""] * (5 - len(cells))
        lang, request, skill, risk, note = cells[:5]
        if not request:
            if skill or risk:
                errors.append(f"line {number}: a label with no text")
            continue
        if origin == "observed" and not skill and not risk:
            continue
        if lang not in LANGS or skill not in SKILLS or risk not in RISKS or len(cells) > 5:
            errors.append(f"line {number}: lang={lang!r} skill={skill!r} risk={risk!r}")
            continue
        ident = f"h-{len(records) + 1:03}"
        record = {
            "id": ident, "family": f"human-{ident}", "lang": lang, "text": request,
            "skill": skill, "risk": risk, "partition": "test", "origin": origin,
            "review": "reviewed", "annotator": annotator, "license": "MIT",
        }
        if note:
            record["note"] = note
        records.append(record)
    if not annotator:
        errors.append("the `# annotator:` line is empty")
    if not records:
        errors.append("no row has a text")
    if errors:
        raise ValueError("\n".join(errors))
    return records


def main() -> int:
    args = sys.argv[1:]
    sheet = Path(args[0]) if args else data_dir() / "corpus" / "sheet.tsv"
    out = Path(args[1]) if len(args) > 1 else data_dir() / "corpus" / "human.jsonl"
    try:
        records = convert(sheet.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        print(error, file=sys.stderr)
        return 1
    lines = (json.dumps(record, ensure_ascii=False) for record in records)
    out.write_text("".join(line + "\n" for line in lines), encoding="utf-8")
    print(f"{len(records)} records written to {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
