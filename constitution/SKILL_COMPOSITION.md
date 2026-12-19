# Skill composition

`SKILL_ROUTING.md` says which single skill a request's words point at. This file lets several skills
work together, and says how they relate. A skill is methodology: how to do a kind of work. Nothing
here, and nothing in a skill, is a fact about the world; the rules of the other files are what
constrain, and a skill never overrides them.

The skill names below are the names of directories in the skill library (`--skills <dir>`, each
`<name>/SKILL.md`). A name with no directory there is reported as "not in the skill library"
instead of being silently ignored, so renaming a skill in the library means renaming it here.

Matching follows `SKILL_ROUTING.md`: whole words, no stemming, no accent folding (accented words
are listed twice).

## Domains

| Skill | For |
|---|---|
| `skeptical_research` | tracing a claim to its sources, testing hypotheses, comparing alternatives |
| `research_before_implement` | finding out what is true and required before writing code |
| `algorithmic_lowering` | turning a problem into the right algorithm, data layout and complexity |
| `os_internals` | processes, memory, scheduling, file systems, system calls |
| `data_structures_algorithms` | choosing and analysing data structures and algorithms |
| `design_patterns` | recognising and applying patterns, and when not to |
| `clean_architecture` | Clean Code, Clean Architecture, SOLID, boundaries and dependencies |
| `ui_accessibility` | interface design, UX and accessibility |
| `verification` | checking actual results before saying something is done |

`security`, `performance`, `testing`, `refactoring`, `debugging`, `architecture`, `documentation`,
`release` and `code_review` come from `SKILL_ROUTING.md`.

## Keywords

```veritas
keyword(research, skill, skeptical_research).
keyword(sources, skill, skeptical_research).
keyword(evidence, skill, skeptical_research).
keyword(claim, skill, skeptical_research).
keyword(hypothesis, skill, skeptical_research).
keyword(pesquisa, skill, skeptical_research).
keyword(pesquisar, skill, skeptical_research).
keyword(fontes, skill, skeptical_research).
keyword(evidencia, skill, skeptical_research).
keyword("evidência", skill, skeptical_research).
keyword(hipotese, skill, skeptical_research).
keyword("hipótese", skill, skeptical_research).

keyword(investigate, skill, research_before_implement).
keyword(specification, skill, research_before_implement).
keyword(spec, skill, research_before_implement).
keyword(rfc, skill, research_before_implement).
keyword(standard, skill, research_before_implement).
keyword(investigar, skill, research_before_implement).
keyword(especificacao, skill, research_before_implement).
keyword("especificação", skill, research_before_implement).

keyword(algorithm, skill, algorithmic_lowering).
keyword(complexity, skill, algorithmic_lowering).
keyword(lowering, skill, algorithmic_lowering).
keyword(algoritmo, skill, algorithmic_lowering).
keyword(complexidade, skill, algorithmic_lowering).

keyword(kernel, skill, os_internals).
keyword(scheduler, skill, os_internals).
keyword(syscall, skill, os_internals).
keyword(filesystem, skill, os_internals).
keyword(mmap, skill, os_internals).
keyword(thread, skill, os_internals).
keyword(process, skill, os_internals).
keyword(memoria, skill, os_internals).
keyword("memória", skill, os_internals).

keyword("data structure", skill, data_structures_algorithms).
keyword(btree, skill, data_structures_algorithms).
keyword(heap, skill, data_structures_algorithms).
keyword(graph, skill, data_structures_algorithms).
keyword(hashmap, skill, data_structures_algorithms).
keyword("estrutura de dados", skill, data_structures_algorithms).
keyword(grafo, skill, data_structures_algorithms).

keyword(pattern, skill, design_patterns).
keyword(patterns, skill, design_patterns).
keyword(singleton, skill, design_patterns).
keyword(observer, skill, design_patterns).
keyword(factory, skill, design_patterns).
keyword(strategy, skill, design_patterns).
keyword(padrao, skill, design_patterns).
keyword("padrão", skill, design_patterns).
keyword(padroes, skill, design_patterns).
keyword("padrões", skill, design_patterns).

keyword(solid, skill, clean_architecture).
keyword(coupling, skill, clean_architecture).
keyword(cohesion, skill, clean_architecture).
keyword(layers, skill, clean_architecture).
keyword(boundaries, skill, clean_architecture).
keyword(acoplamento, skill, clean_architecture).
keyword(coesao, skill, clean_architecture).
keyword("coesão", skill, clean_architecture).

keyword(ui, skill, ui_accessibility).
keyword(ux, skill, ui_accessibility).
keyword(accessibility, skill, ui_accessibility).
keyword(a11y, skill, ui_accessibility).
keyword(wcag, skill, ui_accessibility).
keyword(contrast, skill, ui_accessibility).
keyword(interface, skill, ui_accessibility).
keyword(acessibilidade, skill, ui_accessibility).
keyword(contraste, skill, ui_accessibility).

keyword(verify, skill, verification).
keyword(verified, skill, verification).
keyword(correctness, skill, verification).
keyword(invariant, skill, verification).
keyword(verificar, skill, verification).
keyword(corretude, skill, verification).
keyword(invariante, skill, verification).
```

## How skills relate

A prerequisite is selected with the skill that needs it and placed before it. Two skills that
conflict are never both selected: the stronger signal stays (constitution, then asked for by name,
then more keywords, then name order). A skill required at a risk level is always selected from that
level up, and a request to leave it out is refused.

```veritas
skill_requires(research_before_implement, skeptical_research).
skill_requires(algorithmic_lowering, data_structures_algorithms).
skill_requires(refactoring, testing).
skill_requires(clean_architecture, design_patterns).

skill_required_at_risk(verification, high).
skill_required_at_risk(security, critical).

skill_marker("index.html", ui_accessibility).
skill_marker("tailwind.config.js", ui_accessibility).
```

## Budget

The most bytes of skill text one answer carries. The weakest skills that nothing needs and nobody
asked for go first; a required or explicitly requested skill is never dropped for space.

```veritas
skill_budget(40000).
```
