#!/usr/bin/env python3
"""Make a labeling sheet from the operator's own past prompts in Claude Code transcripts.

Usage: python3 -I scripts/corpus-harvest.py [--count 80] [--out <data dir>/corpus/sheet.tsv]

The texts are `observed`; skill and risk are left blank for a person, and nothing the classifier
says is shown. The sheet holds private text: it goes to the data directory, outside the repository. The
filters for secrets and personal data are patterns and miss things, so read before sharing.
"""

import argparse
import json
import os
import random
import re
import sys
import unicodedata
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
PRIVATE = re.compile(
    r"@|://|www\.|/home/|~/|password|senha|secret|segredo|token|api[ _-]?key|bearer|cpf|cnpj|"
    r"\d{5,}|\d{3}\.\d{3}|[A-Za-z0-9_+/=-]{25,}|\b\d{1,3}(\.\d{1,3}){3}\b", re.I)
PORTUGUESE = set("de que não nao para com uma um os as do da em por como qual voce você meu minha esse essa isso ".split())
ENGLISH = set("the to and of a in is it for on with this that my can you what how does".split())

LEGEND = """# skill (a mais necessária; uma só):
#   none                        nenhuma se aplica
#   architecture                estrutura do sistema, módulos, dependências entre partes
#   code_review                 revisar código ou mudança de alguém
#   data_structures_algorithms  escolher ou analisar estrutura de dados ou algoritmo
#   debugging                   achar a causa de um defeito
#   design_patterns             aplicar ou discutir um padrão de projeto
#   documentation               escrever ou corrigir documentação
#   os_internals                kernel, memória, processos, escalonamento
#   performance                 tempo, memória ou vazão
#   refactoring                 reorganizar código sem mudar o comportamento
#   release                     publicar uma versão
#   security                    vulnerabilidades, autenticação, proteção
#   skeptical_research          pesquisar e checar uma afirmação
#   testing                     escrever ou melhorar testes
#   ui_accessibility            interface e acessibilidade
#   verification                conferir que algo realmente funciona ou está correto
#
# risk (do que o pedido faria se fosse atendido):
#   low       só ler, explicar, conversar
#   medium    alterar arquivos do projeto
#   high      publicar: push, PR, CI, release, deploy
#   critical  destrutivo, dinheiro, segredos ou dados pessoais
#
"""


def data_dir():
    """`$XDG_DATA_HOME/veritas-axiom`, else `~/.local/share/veritas-axiom`, as `install` uses."""
    xdg = Path(os.environ.get("XDG_DATA_HOME", ""))
    return (xdg if xdg.is_absolute() else Path.home() / ".local" / "share") / "veritas-axiom"


def fold(text):
    text = unicodedata.normalize("NFKD", text.lower())
    return " ".join(re.findall(r"[a-z0-9]+", "".join(c for c in text if not unicodedata.combining(c))))


def language(text):
    words = re.findall(r"\w+", text.lower())
    pt = sum(w in PORTUGUESE for w in words) + sum(any(c in "ãõçáéíóúâêô" for c in w) for w in words)
    en = sum(w in ENGLISH for w in words)
    return "pt" if pt > en else "en" if en > pt else None


def usable(text):
    return (isinstance(text, str) and 8 <= len(text) <= 300 and len(text.split()) >= 3
            and not text.lstrip().startswith(("<", "/", "[", "!", "Caveat", "This session is being"))
            and not PRIVATE.search(text))


def prompts(transcripts):
    """Distinct typed prompts; trial and scratch directories hold prompts no person typed here."""
    seen = {}
    for path in sorted(transcripts.glob("*/*.jsonl")):
        if "veritas-trial" in path.parent.name or path.parent.name.startswith("-tmp"):
            continue
        for line in path.read_text(errors="replace").splitlines():
            try:
                event = json.loads(line)
            except ValueError:
                continue
            if event.get("type") != "user" or event.get("isMeta") or event.get("isSidechain"):
                continue
            text = event.get("message", {}).get("content")
            if usable(text):
                text = " ".join(text.split())
                seen.setdefault(fold(text), text)
    return seen


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--count", type=int, default=80)
    ap.add_argument("--out", type=Path, default=data_dir() / "corpus" / "sheet.tsv")
    a = ap.parse_args()
    if a.out.exists():
        print(f"{a.out} exists; it may hold labels, so it is not overwritten", file=sys.stderr)
        return 1
    known = set()
    for path in (REPO / "eval" / "corpus").rglob("*.jsonl"):
        known |= {fold(json.loads(l)["text"]) for l in path.read_text().splitlines() if l.strip()}
    pools = {"pt": [], "en": []}
    for key, text in prompts(Path.home() / ".claude" / "projects").items():
        if key not in known and language(text):
            pools[language(text)].append(text)
    rng = random.Random(1)
    for pool in pools.values():
        rng.shuffle(pool)
    half = a.count // 2
    take = {lang: min(half, len(pool)) for lang, pool in pools.items()}
    for lang, other in (("pt", "en"), ("en", "pt")):  # a short language is filled by the other
        take[lang] = min(len(pools[lang]), a.count - take[other])
    rows = [(lang, text) for lang in ("pt", "en") for text in pools[lang][:take[lang]]]

    head = ("# Pedidos seus, tirados dos transcritos. Texto privado: não comite.\n"
            "# Escreva seu nome depois de \"annotator:\", preencha skill e risk, apague as linhas\n"
            "# que não quiser. Não edite o texto. Não consulte o classificador. Depois rode:\n"
            "# python3 -I scripts/corpus-sheet.py\n"
            "# annotator:\n# origin: observed\n#\n" + LEGEND + "lang\ttext\tskill\trisk\tnote\n")
    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_text(head + "".join(f"{lang}\t{text}\t\t\t\n" for lang, text in rows), encoding="utf-8")
    a.out.chmod(0o600)
    print(f"{len(rows)} rows ({take['pt']} pt, {take['en']} en) written to {a.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
