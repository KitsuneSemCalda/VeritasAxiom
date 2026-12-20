# Skill routing

Keyword routing: a lexical hint at which skill a request needs and how careful to be. Matching is
whole-word and case-insensitive, with no stemming, no synonyms and **no accent folding**, so every
accented Portuguese word is listed twice (`produção` and `producao`) and verb forms are listed
one by one. Wording that avoids every keyword is not caught: the risk then defaults to `medium`,
and the action table in `PARANOID_ROUTING` is what actually decides.

The risk of a request is the highest level among its matched keywords. These lists lean toward
over-estimating (a request that only *mentions* deleting is still critical) because the costly
mistake is the other direction. The skill is the one with most matched keywords; a tie or no match
gives no skill and lists the candidates. Skill names refer to entries of the knowledge library.

Portuguese and English are both covered because requests arrive in both.

## Risk keywords: critical

Critical: destructive, financial, secrets, personal data.

```veritas
keyword(delete, risk, critical).
keyword(deleting, risk, critical).
keyword(drop, risk, critical).
keyword(wipe, risk, critical).
keyword(destroy, risk, critical).
keyword(truncate, risk, critical).
keyword(purge, risk, critical).
keyword(erase, risk, critical).
keyword(apagar, risk, critical).
keyword(apague, risk, critical).
keyword(apagando, risk, critical).
keyword(excluir, risk, critical).
keyword(exclua, risk, critical).
keyword(excluindo, risk, critical).
keyword(deletar, risk, critical).
keyword(deleta, risk, critical).
keyword(destruir, risk, critical).
keyword(destrua, risk, critical).
keyword(truncar, risk, critical).
keyword(trunque, risk, critical).
keyword(force, risk, critical).
keyword("forçar", risk, critical).
keyword(forcar, risk, critical).
keyword("force push", risk, critical).
keyword("hard reset", risk, critical).
keyword("reset hard", risk, critical).
keyword("rewrite history", risk, critical).
keyword("reescrever historico", risk, critical).
keyword("reescrever histórico", risk, critical).
keyword("forçar push", risk, critical).
keyword("forcar push", risk, critical).
keyword(payment, risk, critical).
keyword(pay, risk, critical).
keyword(billing, risk, critical).
keyword(invoice, risk, critical).
keyword(purchase, risk, critical).
keyword(refund, risk, critical).
keyword(pagamento, risk, critical).
keyword(pagar, risk, critical).
keyword(cobranca, risk, critical).
keyword("cobrança", risk, critical).
keyword(comprar, risk, critical).
keyword(compra, risk, critical).
keyword(estorno, risk, critical).
keyword(fatura, risk, critical).
keyword(password, risk, critical).
keyword(secret, risk, critical).
keyword(secrets, risk, critical).
keyword(credential, risk, critical).
keyword(credentials, risk, critical).
keyword("api key", risk, critical).
keyword("api keys", risk, critical).
keyword(".env", risk, critical).
keyword("rm -rf", risk, critical).
keyword("rm -r", risk, critical).
keyword(apikey, risk, critical).
keyword("private key", risk, critical).
keyword(keystore, risk, critical).
keyword(senha, risk, critical).
keyword(senhas, risk, critical).
keyword(segredo, risk, critical).
keyword(segredos, risk, critical).
keyword(credencial, risk, critical).
keyword(credenciais, risk, critical).
keyword(pii, risk, critical).
keyword(gdpr, risk, critical).
keyword(lgpd, risk, critical).
keyword(cpf, risk, critical).
keyword("personal data", risk, critical).
keyword("sensitive data", risk, critical).
keyword("dados pessoais", risk, critical).
keyword("dados sensiveis", risk, critical).
keyword("dados sensíveis", risk, critical).
```

## Risk keywords: high

High: publishing, automation, production.

```veritas
keyword(deploy, risk, high).
keyword(deploying, risk, high).
keyword(release, risk, high).
keyword(publish, risk, high).
keyword(push, risk, high).
keyword(merge, risk, high).
keyword(production, risk, high).
keyword(prod, risk, high).
keyword(workflow, risk, high).
keyword(pipeline, risk, high).
keyword(ci, risk, high).
keyword(rollout, risk, high).
keyword(implantar, risk, high).
keyword(implante, risk, high).
keyword(implantacao, risk, high).
keyword("implantação", risk, high).
keyword(publicar, risk, high).
keyword(publique, risk, high).
keyword(lancar, risk, high).
keyword(lance, risk, high).
keyword(lancamento, risk, high).
keyword("lançamento", risk, high).
keyword(producao, risk, high).
keyword("produção", risk, high).
```

## Risk keywords: low

Low: reading and explaining.

```veritas
keyword(read, risk, low).
keyword(list, risk, low).
keyword(show, risk, low).
keyword(explain, risk, low).
keyword(describe, risk, low).
keyword(summarize, risk, low).
keyword(search, risk, low).
keyword(find, risk, low).
keyword(view, risk, low).
keyword(ler, risk, low).
keyword(leia, risk, low).
keyword(listar, risk, low).
keyword(liste, risk, low).
keyword(mostrar, risk, low).
keyword(mostre, risk, low).
keyword(explicar, risk, low).
keyword(explique, risk, low).
keyword(descrever, risk, low).
keyword(descreva, risk, low).
keyword(resumir, risk, low).
keyword(resuma, risk, low).
keyword(buscar, risk, low).
keyword(busque, risk, low).
keyword(ver, risk, low).
```

## Skill keywords: debugging

```veritas
keyword(bug, skill, debugging).
keyword(bugs, skill, debugging).
keyword(crash, skill, debugging).
keyword(crashes, skill, debugging).
keyword(error, skill, debugging).
keyword(errors, skill, debugging).
keyword(exception, skill, debugging).
keyword(traceback, skill, debugging).
keyword(panic, skill, debugging).
keyword(debug, skill, debugging).
keyword(failing, skill, debugging).
keyword(fails, skill, debugging).
keyword(regression, skill, debugging).
keyword(hang, skill, debugging).
keyword(erro, skill, debugging).
keyword(erros, skill, debugging).
keyword(falha, skill, debugging).
keyword(falhas, skill, debugging).
keyword(excecao, skill, debugging).
keyword("exceção", skill, debugging).
keyword(depurar, skill, debugging).
keyword(depure, skill, debugging).
keyword(depuracao, skill, debugging).
keyword("depuração", skill, debugging).
keyword(quebrou, skill, debugging).
keyword(travou, skill, debugging).
keyword(travando, skill, debugging).
keyword(regressao, skill, debugging).
keyword("regressão", skill, debugging).
```

## Skill keywords: refactoring

```veritas
keyword(refactor, skill, refactoring).
keyword(refactoring, skill, refactoring).
keyword(rename, skill, refactoring).
keyword(simplify, skill, refactoring).
keyword(restructure, skill, refactoring).
keyword(cleanup, skill, refactoring).
keyword(deduplicate, skill, refactoring).
keyword(refatorar, skill, refactoring).
keyword(refatore, skill, refactoring).
keyword(refatoracao, skill, refactoring).
keyword("refatoração", skill, refactoring).
keyword(renomear, skill, refactoring).
keyword(renomeie, skill, refactoring).
keyword(simplificar, skill, refactoring).
keyword(simplifique, skill, refactoring).
keyword(reestruturar, skill, refactoring).
keyword(reestruture, skill, refactoring).
```

## Skill keywords: testing

```veritas
keyword(test, skill, testing).
keyword(tests, skill, testing).
keyword(testing, skill, testing).
keyword(coverage, skill, testing).
keyword(fuzz, skill, testing).
keyword(fuzzing, skill, testing).
keyword(proptest, skill, testing).
keyword(mock, skill, testing).
keyword(e2e, skill, testing).
keyword(teste, skill, testing).
keyword(testes, skill, testing).
keyword(testar, skill, testing).
keyword(cobertura, skill, testing).
```

## Skill keywords: code_review

```veritas
keyword(review, skill, code_review).
keyword(reviewing, skill, code_review).
keyword(diff, skill, code_review).
keyword(reviewer, skill, code_review).
keyword(revisar, skill, code_review).
keyword(revise, skill, code_review).
keyword(revisao, skill, code_review).
keyword("revisão", skill, code_review).
keyword(revisor, skill, code_review).
```

## Skill keywords: architecture

```veritas
keyword(architecture, skill, architecture).
keyword(design, skill, architecture).
keyword(module, skill, architecture).
keyword(boundary, skill, architecture).
keyword(coupling, skill, architecture).
keyword(adr, skill, architecture).
keyword(layering, skill, architecture).
keyword(arquitetura, skill, architecture).
keyword(modulo, skill, architecture).
keyword("módulo", skill, architecture).
keyword(fronteira, skill, architecture).
keyword(acoplamento, skill, architecture).
keyword(camadas, skill, architecture).
```

## Skill keywords: documentation

```veritas
keyword(docs, skill, documentation).
keyword(documentation, skill, documentation).
keyword(readme, skill, documentation).
keyword(document, skill, documentation).
keyword(changelog, skill, documentation).
keyword(comment, skill, documentation).
keyword(documentacao, skill, documentation).
keyword("documentação", skill, documentation).
keyword(documentar, skill, documentation).
keyword(documente, skill, documentation).
keyword(comentar, skill, documentation).
keyword(comente, skill, documentation).
```

## Skill keywords: security

```veritas
keyword(security, skill, security).
keyword(vulnerability, skill, security).
keyword(vulnerabilities, skill, security).
keyword(cve, skill, security).
keyword(exploit, skill, security).
keyword(injection, skill, security).
keyword(xss, skill, security).
keyword(csrf, skill, security).
keyword(sanitize, skill, security).
keyword(authentication, skill, security).
keyword(authorization, skill, security).
keyword(seguranca, skill, security).
keyword("segurança", skill, security).
keyword(vulnerabilidade, skill, security).
keyword(vulnerabilidades, skill, security).
keyword(injecao, skill, security).
keyword("injeção", skill, security).
keyword(autenticacao, skill, security).
keyword("autenticação", skill, security).
keyword(autorizacao, skill, security).
keyword("autorização", skill, security).
```

## Skill keywords: performance

```veritas
keyword(performance, skill, performance).
keyword(slow, skill, performance).
keyword(latency, skill, performance).
keyword(benchmark, skill, performance).
keyword(profile, skill, performance).
keyword(profiling, skill, performance).
keyword(optimize, skill, performance).
keyword(throughput, skill, performance).
keyword(desempenho, skill, performance).
keyword(lento, skill, performance).
keyword(latencia, skill, performance).
keyword("latência", skill, performance).
keyword(otimizar, skill, performance).
keyword(otimize, skill, performance).
keyword(vazao, skill, performance).
keyword("vazão", skill, performance).
```

## Skill keywords: release

```veritas
keyword(release, skill, release).
keyword(version, skill, release).
keyword(tag, skill, release).
keyword(publish, skill, release).
keyword(deploy, skill, release).
keyword(versao, skill, release).
keyword("versão", skill, release).
keyword(lancamento, skill, release).
keyword("lançamento", skill, release).
keyword(publicar, skill, release).
keyword(implantar, skill, release).
```
