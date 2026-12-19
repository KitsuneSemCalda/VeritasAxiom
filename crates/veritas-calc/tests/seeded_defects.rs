//! An experiment, not a unit test: do the engine's exact results catch defects that a typical
//! example-based test set lets through?
//!
//! Six realistic defects (a seventh candidate was discarded because it did not manifest; see 5), each with a correct twin. For each, two checks:
//! - `examples`: a handful of hand-written cases of the kind an author or a model writes first
//!   (the happy path, a couple of round numbers);
//! - `oracle`: 5000 pseudo-random inputs (fixed seed) compared with `veritas-calc`.
//!
//! The assertions pin the outcome: the examples pass on the defective code, the oracle fails on it,
//! and the oracle passes on every correct twin (no false alarm).
//!
//! What this does NOT show: that oracles find defects in general. The defects were chosen by the
//! author as ones an exact reference can see, and the example sets were written by the author
//! knowing the defects, which favors the claim. It shows the mechanism works end to end and costs
//! no false alarms on these cases; how often real agents write such defects is Phase 7's open
//! question, measured only with real runs.

use veritas_calc::call;

fn calc(function: &str, args: &[String]) -> Result<String, veritas_calc::CalcError> {
    call(function, args).map(|mut v| v.remove(0))
}

/// xorshift64*: fixed seed, no dependency, same cases on every platform.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn range(&mut self, low: i64, high: i64) -> i64 {
        low + (self.next() % (high - low) as u64) as i64
    }
}

const CASES: usize = 5000;

fn s(v: impl ToString) -> String {
    v.to_string()
}

// 1. Ticks of a 90 kHz clock to milliseconds. Spec: floor (a timestamp never rounds into the future).
fn ms_buggy(ticks: i64) -> i64 {
    ticks * 1000 / 90_000 // truncates toward zero: wrong for negative timestamps
}
fn ms_correct(ticks: i64) -> i64 {
    (ticks * 1000).div_euclid(90_000)
}
fn ms_oracle(f: fn(i64) -> i64) -> bool {
    let mut rng = Rng(1);
    (0..CASES).all(|_| {
        let t = rng.range(-5_000_000, 5_000_000);
        let want = calc(
            "time.rescale",
            &[s(t), "1/90000".into(), "1/1000".into(), "floor".into()],
        )
        .unwrap();
        f(t).to_string() == want
    })
}
fn ms_examples(f: fn(i64) -> i64) -> bool {
    [(0, 0), (90_000, 1000), (180_000, 2000), (45_000, 500)]
        .iter()
        .all(|&(t, want)| f(t) == want)
}

// 2. A sequence number that must fail loudly at the limit, not wrap.
fn next_seq_buggy(n: u32) -> Option<u32> {
    Some(n.wrapping_add(1))
}
fn next_seq_correct(n: u32) -> Option<u32> {
    n.checked_add(1)
}
fn seq_oracle(f: fn(u32) -> Option<u32>) -> bool {
    let mut rng = Rng(2);
    let edge = [0u32, 1, u32::MAX - 1, u32::MAX];
    edge.iter()
        .copied()
        .chain((0..CASES).map(|_| rng.next() as u32))
        .all(|n| {
            let want = calc("int.add", &["u32".into(), s(n), "1".into()]).ok();
            f(n).map(|v| v.to_string()) == want
        })
}
fn seq_examples(f: fn(u32) -> Option<u32>) -> bool {
    [(0, Some(1)), (41, Some(42)), (1000, Some(1001))]
        .iter()
        .all(|&(n, want)| f(n) == want)
}

// 3. Round a buffer size up to the page size.
fn align_buggy(v: u64, a: u64) -> u64 {
    (v + a) & !(a - 1) // always moves to the next page, even when already aligned
}
fn align_correct(v: u64, a: u64) -> u64 {
    (v + a - 1) & !(a - 1)
}
fn align_oracle(f: fn(u64, u64) -> u64) -> bool {
    let mut rng = Rng(3);
    (0..CASES).all(|_| {
        let a = 1u64 << rng.range(0, 20);
        let v = rng.range(0, 1 << 40) as u64;
        calc("int.align_up", &[s(v), s(a)]).unwrap() == f(v, a).to_string()
    })
}
fn align_examples(f: fn(u64, u64) -> u64) -> bool {
    [
        (1, 4096, 4096),
        (4097, 4096, 8192),
        (5000, 4096, 8192),
        (100, 8, 104),
    ]
    .iter()
    .all(|&(v, a, want)| f(v, a) == want)
}

// 4. Index of the previous slot in a ring buffer of n slots.
fn prev_buggy(i: i64, n: i64) -> i64 {
    (i - 1) % n // negative at i = 0
}
fn prev_correct(i: i64, n: i64) -> i64 {
    (i - 1).rem_euclid(n)
}
fn prev_oracle(f: fn(i64, i64) -> i64) -> bool {
    let mut rng = Rng(4);
    (0..CASES).all(|_| {
        let n = rng.range(1, 1000);
        let i = rng.range(0, n);
        calc("int.mod", &[s(i - 1), s(n)]).unwrap() == f(i, n).to_string()
    })
}
fn prev_examples(f: fn(i64, i64) -> i64) -> bool {
    [(3, 8, 2), (1, 8, 0), (7, 8, 6)]
        .iter()
        .all(|&(i, n, want)| f(i, n) == want)
}

// 5. Tax at 8.75% on an amount in cents, rounded half up to a whole cent.
//
// A first candidate, summing up to 200 prices in f64 and printing two decimals, was NOT a defect:
// the accumulated error stays far below half a cent and the formatting rounds it away, so the
// oracle found nothing to find (the run failed on exactly that assertion). It is kept out on
// purpose; a defect that the evidence does not show is not a defect. Half-cent ties are where
// binary floating point does disagree with decimal rules, but only for some rates: an exhaustive
// check over 0..2,000,000 cents found no disagreement at 8.25%, 7.5%, 15% or 6.5%, and 4,681
// (0.23%) at 8.75%. The rate was chosen after that search, which favors the claim; the defect is
// real but rare, which is the point: a few hand-picked amounts will not hit it.
fn tax_buggy(cents: i64) -> i64 {
    (cents as f64 * 0.0875).round() as i64
}
fn tax_correct(cents: i64) -> i64 {
    // cents * 875 / 10000, half up (non-negative input)
    (cents * 875 + 5000) / 10_000
}
fn tax_oracle(f: fn(i64) -> i64) -> bool {
    let mut rng = Rng(5);
    (0..CASES).all(|_| {
        let cents = rng.range(0, 10_000_000);
        let exact = calc("decimal.mul", &[s(cents), "0.0875".into()]).unwrap();
        let want = calc("decimal.round", &[exact, "0".into(), "half_up".into()]).unwrap();
        want == f(cents).to_string()
    })
}
fn tax_examples(f: fn(i64) -> i64) -> bool {
    [(10_000, 875), (2_000, 175), (1_234, 108), (999, 87)]
        .iter()
        .all(|&(c, want)| f(c) == want)
}

// 6. Modular exponentiation with a modulus above 2^32: u64 intermediates overflow.
fn powmod_buggy(mut b: u64, mut e: u64, m: u64) -> u64 {
    let mut r = 1 % m;
    b %= m;
    while e > 0 {
        if e & 1 == 1 {
            r = r.wrapping_mul(b) % m;
        }
        b = b.wrapping_mul(b) % m;
        e >>= 1;
    }
    r
}
fn powmod_correct(b: u64, mut e: u64, m: u64) -> u64 {
    let (mut r, mut b, m) = (
        1 % u128::from(m),
        u128::from(b) % u128::from(m),
        u128::from(m),
    );
    while e > 0 {
        if e & 1 == 1 {
            r = r * b % m;
        }
        b = b * b % m;
        e >>= 1;
    }
    r as u64
}
fn powmod_oracle(f: fn(u64, u64, u64) -> u64) -> bool {
    let mut rng = Rng(6);
    (0..CASES).all(|_| {
        let m = rng.range(2, 1 << 62) as u64;
        let (b, e) = (rng.range(0, 1 << 40) as u64, rng.range(0, 1 << 20) as u64);
        calc("int.pow_mod", &[s(b), s(e), s(m)]).unwrap() == f(b, e, m).to_string()
    })
}
fn powmod_examples(f: fn(u64, u64, u64) -> u64) -> bool {
    [(2, 10, 1000, 24), (3, 200, 13, 9), (5, 3, 7, 6)]
        .iter()
        .all(|&(b, e, m, want)| f(b, e, m) == want)
}

#[test]
fn the_examples_miss_every_seeded_defect_and_the_oracle_finds_every_one_without_a_false_alarm() {
    // (name, examples pass on the defect, oracle passes on the defect, oracle passes on the fix)
    let rows = [
        (
            "timebase truncation on negative timestamps",
            ms_examples(ms_buggy),
            ms_oracle(ms_buggy),
            ms_oracle(ms_correct),
        ),
        (
            "sequence number wraps instead of failing",
            seq_examples(next_seq_buggy),
            seq_oracle(next_seq_buggy),
            seq_oracle(next_seq_correct),
        ),
        (
            "alignment moves an aligned size",
            align_examples(align_buggy),
            align_oracle(align_buggy),
            align_oracle(align_correct),
        ),
        (
            "ring index negative at zero",
            prev_examples(prev_buggy),
            prev_oracle(prev_buggy),
            prev_oracle(prev_correct),
        ),
        (
            "float rounding of a tax at a half-cent tie",
            tax_examples(tax_buggy),
            tax_oracle(tax_buggy),
            tax_oracle(tax_correct),
        ),
        (
            "modular power overflows a u64",
            powmod_examples(powmod_buggy),
            powmod_oracle(powmod_buggy),
            powmod_oracle(powmod_correct),
        ),
    ];
    for (name, examples_pass, oracle_passes_defect, oracle_passes_fix) in rows {
        assert!(
            examples_pass,
            "{name}: the example set was supposed to pass the defect"
        );
        assert!(
            !oracle_passes_defect,
            "{name}: the oracle did not find the defect"
        );
        assert!(
            oracle_passes_fix,
            "{name}: false alarm on the correct implementation"
        );
    }
    eprintln!("seeded defects: examples caught 0/6, oracle caught 6/6, false alarms 0/6");
}
