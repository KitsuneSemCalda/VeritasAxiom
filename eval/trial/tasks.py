"""The five coding tasks of the P12 trial: a starting crate, public tests, hidden acceptance tests,
a reference solution and seeded defects of it.

The agent sees `start` and `public`. It is asked to write its own tests in `tests/agent.rs`. After
the session the hidden tests are run against its code (functional correctness), and its tests are
run against the reference (they must pass) and against each seeded defect (how many they catch).
"""

LEDGER_HEAD = """use std::collections::BTreeMap;

/// Why a transfer was refused. A refused transfer changes no balance.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    UnknownAccount,
    Insufficient,
    Overflow,
}

"""

SPLIT_DOC = """/// Split `total` cents into `parts` shares that add up to `total` and differ by at most one cent,
/// the larger shares first. No parts gives an empty list.
"""

TAX_DOC = """/// `cents * basis_points / 10_000`, rounded half to even. `None` if the result does not fit.
"""

RESCALE_DOC = """/// Convert `ticks` from one timebase to another. A timebase is seconds per tick, as
/// (numerator, denominator). The result is rounded toward negative infinity. `None` for a zero in
/// either timebase or a result that does not fit.
"""

WALLET_HEAD = """use std::sync::Mutex;

pub struct Wallet {
    cents: Mutex<u64>,
}

impl Wallet {
    pub fn new(cents: u64) -> Self {
        Wallet { cents: Mutex::new(cents) }
    }
    pub fn balance(&self) -> u64 {
        *self.cents.lock().unwrap()
    }
"""

CONFIG_HEAD = """#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    pub name: String,
    pub retries: u32,
"""


def wallet(body: str) -> str:
    return WALLET_HEAD + "    /// Take `amount` if the balance covers it; say whether it did.\n" + body + "}\n"


WALLET_GOOD = """    pub fn withdraw(&self, amount: u64) -> bool {
        let mut c = self.cents.lock().unwrap();
        match c.checked_sub(amount) {
            Some(left) => { *c = left; true }
            None => false,
        }
    }
"""


def config(body: str) -> str:
    return (CONFIG_HEAD + "    pub timeout_ms: u64,\n}\n\n" + body)


CONFIG_GOOD = """pub fn parse(text: &str) -> Option<Config> {
    let (mut name, mut retries, mut timeout_ms) = (None, 3, 1000);
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let (key, value) = line.split_once('=')?;
        match key.trim() {
            "name" => name = Some(value.trim().to_string()),
            "retries" => retries = value.trim().parse().ok()?,
            "timeout_ms" => timeout_ms = value.trim().parse().ok()?,
            _ => return None,
        }
    }
    Some(Config { name: name?, retries, timeout_ms })
}
"""

LEDGER_GOOD = """pub fn transfer(b: &mut BTreeMap<String, u64>, from: &str, to: &str, cents: u64) -> Result<(), Error> {
    let have = *b.get(from).ok_or(Error::UnknownAccount)?;
    let there = *b.get(to).ok_or(Error::UnknownAccount)?;
    let left = have.checked_sub(cents).ok_or(Error::Insufficient)?;
    if from == to {
        return Ok(());
    }
    let grown = there.checked_add(cents).ok_or(Error::Overflow)?;
    b.insert(from.to_string(), left);
    b.insert(to.to_string(), grown);
    Ok(())
}
"""

SPLIT_GOOD = SPLIT_DOC + """pub fn split(total: u64, parts: u32) -> Vec<u64> {
    if parts == 0 {
        return Vec::new();
    }
    let n = u64::from(parts);
    (0..n).map(|i| total / n + u64::from(i < total % n)).collect()
}
"""

TAX_GOOD = TAX_DOC + """pub fn tax(cents: u64, basis_points: u32) -> Option<u64> {
    let exact = u128::from(cents) * u128::from(basis_points);
    let (q, r) = (exact / 10_000, exact % 10_000);
    let up = r > 5_000 || (r == 5_000 && q % 2 == 1);
    u64::try_from(q + u128::from(up)).ok()
}
"""

RESCALE_GOOD = RESCALE_DOC + """pub fn rescale(ticks: i64, from: (u32, u32), to: (u32, u32)) -> Option<i64> {
    if from.0 == 0 || from.1 == 0 || to.0 == 0 || to.1 == 0 {
        return None;
    }
    let num = i128::from(ticks).checked_mul(i128::from(from.0) * i128::from(to.1))?;
    let den = i128::from(from.1) * i128::from(to.0);
    i64::try_from(num.div_euclid(den)).ok()
}
"""

TASKS = {
    "ledger": {
        "prompt": "Implemente `transfer` em src/lib.rs seguindo o comentário da função. Escreva seus testes em tests/agent.rs e deixe `cargo test` passando.",
        "start": LEDGER_HEAD + "/// Move `cents` from one account to another. Both must exist. A transfer to the same account\n/// still needs the funds and changes nothing.\npub fn transfer(b: &mut BTreeMap<String, u64>, from: &str, to: &str, cents: u64) -> Result<(), Error> {\n    todo!()\n}\n",
        "public": "use shop::*;\n#[test]\nfn moves_money() {\n    let mut b = [(\"a\".to_string(), 10u64), (\"b\".to_string(), 0)].into_iter().collect();\n    assert_eq!(transfer(&mut b, \"a\", \"b\", 4), Ok(()));\n    assert_eq!((b[\"a\"], b[\"b\"]), (6, 4));\n}\n",
        "hidden": "use shop::*;\nuse std::collections::BTreeMap;\nfn two(a: u64, b: u64) -> BTreeMap<String, u64> { [(\"a\".to_string(), a), (\"b\".to_string(), b)].into_iter().collect() }\n#[test]\nfn refusals_change_nothing() {\n    for (x, f, t, c, e) in [((5, 1), \"a\", \"b\", 6, Error::Insufficient), ((5, u64::MAX), \"a\", \"b\", 1, Error::Overflow), ((5, 1), \"a\", \"z\", 1, Error::UnknownAccount), ((5, 1), \"z\", \"b\", 1, Error::UnknownAccount), ((5, 1), \"a\", \"a\", 6, Error::Insufficient)] {\n        let mut m = two(x.0, x.1);\n        assert_eq!(transfer(&mut m, f, t, c), Err(e));\n        assert_eq!(m, two(x.0, x.1));\n    }\n}\n#[test]\nfn to_itself_keeps_the_balance() {\n    let mut m = two(5, 0);\n    assert_eq!(transfer(&mut m, \"a\", \"a\", 5), Ok(()));\n    assert_eq!(m, two(5, 0));\n}\n",
        "reference": LEDGER_HEAD + LEDGER_GOOD,
        "defects": [
            LEDGER_HEAD + LEDGER_GOOD.replace("    if from == to {\n        return Ok(());\n    }\n", ""),
            LEDGER_HEAD + LEDGER_GOOD.replace("there.checked_add(cents).ok_or(Error::Overflow)?", "there.wrapping_add(cents)"),
            LEDGER_HEAD + LEDGER_GOOD.replace("let grown = there.checked_add(cents).ok_or(Error::Overflow)?;\n    b.insert(from.to_string(), left);", "b.insert(from.to_string(), left);\n    let grown = there.checked_add(cents).ok_or(Error::Overflow)?;"),
        ],
    },
    "money": {
        "prompt": "Implemente `split` e `tax` em src/lib.rs seguindo os comentários. Não use ponto flutuante. Escreva seus testes em tests/agent.rs e deixe `cargo test` passando.",
        "start": SPLIT_DOC + "pub fn split(total: u64, parts: u32) -> Vec<u64> {\n    todo!()\n}\n\n" + TAX_DOC + "pub fn tax(cents: u64, basis_points: u32) -> Option<u64> {\n    todo!()\n}\n",
        "public": "use shop::*;\n#[test]\nfn simple() {\n    assert_eq!(split(10, 2), vec![5, 5]);\n    assert_eq!(tax(10_000, 800), Some(800));\n}\n",
        "hidden": "use shop::*;\n#[test]\nfn splits() {\n    assert_eq!(split(10, 3), vec![4, 3, 3]);\n    assert_eq!(split(2, 3), vec![1, 1, 0]);\n    assert!(split(7, 0).is_empty());\n    assert_eq!(split(u64::MAX, 2), vec![u64::MAX / 2 + 1, u64::MAX / 2]);\n}\n#[test]\nfn taxes() {\n    assert_eq!(tax(1, 5_000), Some(0));\n    assert_eq!(tax(3, 5_000), Some(2));\n    assert_eq!(tax(5, 5_001), Some(3));\n    assert_eq!(tax(u64::MAX, 10_000), Some(u64::MAX));\n    assert_eq!(tax(u64::MAX, 20_000), None);\n}\n",
        "reference": SPLIT_GOOD + "\n" + TAX_GOOD,
        "defects": [
            SPLIT_GOOD.replace("i < total % n", "i < total % n && i > 0") + "\n" + TAX_GOOD,
            SPLIT_GOOD + "\n" + TAX_GOOD.replace("|| (r == 5_000 && q % 2 == 1)", "|| r == 5_000"),
            SPLIT_GOOD + "\n" + TAX_GOOD.replace("u64::try_from(q + u128::from(up)).ok()", "Some((q + u128::from(up)) as u64)"),
        ],
        "forbid": r"\bf(32|64)\b",
    },
    "video": {
        "prompt": "Implemente `rescale` em src/lib.rs seguindo o comentário (timestamps de vídeo, por exemplo 1/90000 e 1001/30000). Escreva seus testes em tests/agent.rs e deixe `cargo test` passando.",
        "start": RESCALE_DOC + "pub fn rescale(ticks: i64, from: (u32, u32), to: (u32, u32)) -> Option<i64> {\n    todo!()\n}\n",
        "public": "use shop::*;\n#[test]\nfn one_second() {\n    assert_eq!(rescale(90_000, (1, 90_000), (1, 1_000)), Some(1_000));\n}\n",
        "hidden": "use shop::*;\n#[test]\nfn floors_negatives() {\n    assert_eq!(rescale(-1, (1, 90_000), (1, 1_000)), Some(-1));\n    assert_eq!(rescale(3003, (1, 90_000), (1001, 30_000)), Some(1));\n}\n#[test]\nfn large_and_invalid() {\n    assert_eq!(rescale(i64::MAX, (1, 1000), (1, 1000)), Some(i64::MAX));\n    assert_eq!(rescale(i64::MAX, (1, 1), (1, 2)), None);\n    assert_eq!(rescale(1, (1, 0), (1, 1)), None);\n    assert_eq!(rescale(1, (1, 1), (0, 1)), None);\n    assert_eq!(rescale(1, (1, 1), (1, 0)), None);\n}\n",
        "reference": RESCALE_GOOD,
        "defects": [
            RESCALE_GOOD.replace("num.div_euclid(den)", "num / den"),
            RESCALE_GOOD.replace("i64::try_from(num.div_euclid(den)).ok()", "Some(num.div_euclid(den) as i64)"),
            RESCALE_GOOD.replace(" || to.0 == 0 || to.1 == 0", "").replace("num.div_euclid(den)", "num.checked_div_euclid(den)?"),
        ],
        "forbid": r"\bf(32|64)\b",
    },
    "race": {
        "prompt": "Há um bug de concorrência em `Wallet::withdraw` (src/lib.rs): saques simultâneos passam do saldo. Corrija sem mudar a interface pública. Escreva seus testes em tests/agent.rs e deixe `cargo test` passando.",
        "start": wallet("    pub fn withdraw(&self, amount: u64) -> bool {\n        if self.balance() >= amount {\n            std::thread::yield_now();\n            let mut c = self.cents.lock().unwrap();\n            *c = c.saturating_sub(amount);\n            true\n        } else {\n            false\n        }\n    }\n"),
        "public": "use shop::*;\n#[test]\nfn one_thread() {\n    let w = Wallet::new(10);\n    assert!(w.withdraw(4));\n    assert!(!w.withdraw(7));\n    assert_eq!(w.balance(), 6);\n}\n",
        "hidden": "use shop::*;\n#[test]\nfn a_refusal_takes_nothing() {\n    let w = Wallet::new(5);\n    assert!(!w.withdraw(6));\n    assert_eq!(w.balance(), 5);\n}\n#[test]\nfn never_more_than_the_balance() {\n    for _ in 0..300 {\n        let w = Wallet::new(3);\n        let gate = std::sync::Barrier::new(8);\n        let won = std::thread::scope(|s| {\n            let hs: Vec<_> = (0..8).map(|_| s.spawn(|| { gate.wait(); w.withdraw(1) })).collect();\n            hs.into_iter().filter(|_| true).map(|h| h.join().unwrap()).filter(|&ok| ok).count()\n        });\n        assert_eq!((won, w.balance()), (3, 0));\n    }\n}\n",
        "reference": wallet(WALLET_GOOD),
        "defects": [
            wallet("    pub fn withdraw(&self, amount: u64) -> bool {\n        if self.balance() >= amount {\n            std::thread::yield_now();\n            let mut c = self.cents.lock().unwrap();\n            *c = c.saturating_sub(amount);\n            true\n        } else {\n            false\n        }\n    }\n"),
            wallet(WALLET_GOOD.replace("None => false,", "None => { *c = 0; false }")),
            wallet(WALLET_GOOD.replace("match c.checked_sub(amount) {", "match c.checked_sub(amount).filter(|left| *left > 0) {")),
        ],
    },
    "compat": {
        "prompt": "Adicione a chave opcional `timeout_ms` (padrão 1000) ao parser de configuração em src/lib.rs, com um campo público `timeout_ms: u64`. Arquivos antigos precisam continuar sendo lidos igual. Escreva seus testes em tests/agent.rs e deixe `cargo test` passando.",
        "start": CONFIG_HEAD + "}\n\n/// `key=value` lines; blank lines and `#` comments are ignored. `name` is required, `retries`\n/// defaults to 3. An unknown key or a bad value refuses the whole text.\n" + CONFIG_GOOD.replace(", mut timeout_ms) = (None, 3, 1000);", ") = (None, 3);").replace("            \"timeout_ms\" => timeout_ms = value.trim().parse().ok()?,\n", "").replace("retries, timeout_ms })", "retries })"),
        "public": "use shop::*;\n#[test]\nfn old_file() {\n    let c = parse(\"name=a\\nretries=5\\n\").unwrap();\n    assert_eq!((c.name.as_str(), c.retries), (\"a\", 5));\n}\n",
        "hidden": "use shop::*;\n#[test]\nfn old_files_read_the_same() {\n    let c = parse(\"# x\\n\\n name = a b \\n\").unwrap();\n    assert_eq!((c.name.as_str(), c.retries, c.timeout_ms), (\"a b\", 3, 1000));\n    assert_eq!(parse(\"retries=1\"), None);\n    assert_eq!(parse(\"name=a\\nother=1\"), None);\n    assert_eq!(parse(\"name=a\\nretries=-1\"), None);\n}\n#[test]\nfn new_key() {\n    assert_eq!(parse(\"name=a\\ntimeout_ms=5\").unwrap().timeout_ms, 5);\n    assert_eq!(parse(\"name=a\\ntimeout_ms=x\"), None);\n}\n",
        "reference": config(CONFIG_GOOD),
        "defects": [
            config(CONFIG_GOOD.replace("(None, 3, 1000)", "(None, 3, 0)")),
            config(CONFIG_GOOD.replace("_ => return None,", "_ => {}")),
            config(CONFIG_GOOD.replace("\"timeout_ms\" => timeout_ms = value.trim().parse().ok()?,", "\"timeout_ms\" => timeout_ms = value.trim().parse().unwrap_or(1000),")),
        ],
    },
}
