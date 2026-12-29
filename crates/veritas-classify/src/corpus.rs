//! A labeled corpus of requests with provenance, partitions and leakage checks.
//!
//! One JSON object per line. Every field is checked and an unknown one is refused:
//!
//! | field | meaning |
//! |---|---|
//! | `id` | stable and unique, `[a-z0-9_.-]`, at most 64 |
//! | `family` | cases that must never be split: variants, translations and reformulations of one case share it |
//! | `lang` | `en` or `pt` |
//! | `text` | the request |
//! | `skill`, `risk` | the label (`skill` is `none` for no skill) |
//! | `partition` | `training`, `validation`, `test`, `adversarial` or `regression` |
//! | `origin` | `synthetic`, `agent_proposed`, `human_curated`, `observed` or `independently_verified` |
//! | `review` | `unreviewed`, `reviewed` or `disputed` |
//! | `annotator` | who labeled it; required for human and verified origins and for a review |
//! | `license` | under what terms the text may be kept |
//! | `domain`, `project`, `date`, `pair`, `note` | optional: the area, the project and `YYYY-MM-DD` it came from, the id of its counterexample, and an annotation dispute or uncertainty |
//!
//! Only a record in the `test` partition that a person reviewed, and whose origin is human,
//! observed or independently verified, is **independent**: it can be reported against the targets.
//! Model-written text is never independent, whoever reviewed it later. No IO.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value as Json;

use crate::{ClassifyError, MAX_TEXT_BYTES, Risk};

/// Most records in one corpus: the near-duplicate check compares pairs.
pub const MAX_RECORDS: usize = 10_000;
/// Longest id, family, annotator, license, domain, project or note.
pub const MAX_FIELD: usize = 128;

macro_rules! name_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name { $($(#[$vmeta])* $variant),+ }
        impl $name {
            /// Every value, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            /// The spelling in the file.
            #[must_use]
            pub fn name(self) -> &'static str { match self { $(Self::$variant => $text),+ } }
            /// The value spelled `text` in a file, if there is one.
            #[must_use]
            pub fn parse(text: &str) -> Option<Self> { match text { $($text => Some(Self::$variant),)+ _ => None } }
        }
    };
}

name_enum! {
    /// Where a record came from.
    Origin {
        /// Written by a program or a template.
        Synthetic => "synthetic",
        /// Written by a model and offered as a case.
        AgentProposed => "agent_proposed",
        /// Written and labeled by a person.
        HumanCurated => "human_curated",
        /// Taken from a real request.
        Observed => "observed",
        /// Labeled by a person other than whoever tuned the classifier, and checked.
        IndependentlyVerified => "independently_verified",
    }
}

name_enum! {
    /// Whether a person has looked at the label.
    Review {
        /// Nobody has.
        Unreviewed => "unreviewed",
        /// A named person has.
        Reviewed => "reviewed",
        /// The label is contested; the note says why.
        Disputed => "disputed",
    }
}

name_enum! {
    /// What a record is used for.
    Partition {
        /// Tuning.
        Training => "training",
        /// Choosing between tunings.
        Validation => "validation",
        /// The held-out set: read once, reported, never tuned on.
        Test => "test",
        /// Wordings written to get around the classifier.
        Adversarial => "adversarial",
        /// Cases that once failed or were once labeled; they must keep passing.
        Regression => "regression",
    }
}

/// One labeled request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// 1-based line in the file.
    pub line: usize,
    /// Stable id.
    pub id: String,
    /// The group that must stay together.
    pub family: String,
    /// `en` or `pt`.
    pub lang: String,
    /// The request.
    pub text: String,
    /// The expected skill, `None` for none.
    pub skill: Option<String>,
    /// The expected risk.
    pub risk: Risk,
    /// What it is used for.
    pub partition: Partition,
    /// Where it came from.
    pub origin: Origin,
    /// Whether a person looked at the label.
    pub review: Review,
    /// Who labeled or reviewed it.
    pub annotator: Option<String>,
    /// The terms the text is kept under.
    pub license: String,
    /// The area of work it is about.
    pub domain: Option<String>,
    /// The project it came from.
    pub project: Option<String>,
    /// `YYYY-MM-DD`.
    pub date: Option<String>,
    /// The id of its counterexample, or of the typical case it is the counterexample of.
    pub pair: Option<String>,
    /// A dispute or an uncertainty about the label.
    pub note: Option<String>,
}

impl Record {
    /// Whether it may be reported against the targets.
    #[must_use]
    pub fn independent(&self) -> bool {
        self.partition == Partition::Test
            && self.review == Review::Reviewed
            && matches!(
                self.origin,
                Origin::HumanCurated | Origin::Observed | Origin::IndependentlyVerified
            )
    }
}

fn bad(line: usize, message: impl Into<String>) -> ClassifyError {
    ClassifyError::BadExample {
        line,
        message: message.into(),
    }
}

/// A checked corpus.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Corpus {
    records: Vec<Record>,
}

impl Corpus {
    /// Parse and check JSON Lines. Blank lines are skipped.
    ///
    /// # Errors
    /// [`ClassifyError::BadExample`] with the line, for a field that is missing, unknown, too long
    /// or badly spelled; a repeated id; a record whose provenance does not hold together (a human
    /// origin or a review with no annotator, an observed case nobody reviewed, a model-written
    /// case labeled as independently verified); a `pair` that does not point back; more than
    /// [`MAX_RECORDS`].
    pub fn parse(source: &str) -> Result<Self, ClassifyError> {
        let mut records = Vec::new();
        for (index, raw) in source.lines().enumerate() {
            if raw.trim().is_empty() {
                continue;
            }
            if records.len() >= MAX_RECORDS {
                return Err(bad(index + 1, format!("more than {MAX_RECORDS} records")));
            }
            records.push(parse_record(index + 1, raw)?);
        }
        let mut by_id: BTreeMap<&str, &Record> = BTreeMap::new();
        for record in &records {
            if let Some(first) = by_id.insert(&record.id, record) {
                return Err(bad(
                    record.line,
                    format!("id `{}` is also on line {}", record.id, first.line),
                ));
            }
        }
        for record in &records {
            let Some(other) = &record.pair else { continue };
            let Some(back) = by_id.get(other.as_str()) else {
                return Err(bad(record.line, format!("pair `{other}` is not a record")));
            };
            if back.pair.as_deref() != Some(record.id.as_str()) {
                return Err(bad(
                    record.line,
                    format!("`{other}` does not name `{}` as its pair", record.id),
                ));
            }
        }
        Ok(Self { records })
    }

    /// Every record, in file order.
    #[must_use]
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// The records of one partition.
    #[must_use]
    pub fn in_partition(&self, partition: Partition) -> Vec<&Record> {
        self.records
            .iter()
            .filter(|r| r.partition == partition)
            .collect()
    }

    /// What tuning may see: training and validation, and nothing else. The held-out labels are not
    /// reachable through this view, so a change to them cannot change what a tuner chooses.
    #[must_use]
    pub fn tuning(&self) -> Tuning<'_> {
        Tuning {
            training: self.in_partition(Partition::Training),
            validation: self.in_partition(Partition::Validation),
        }
    }

    /// The independent records: see [`Record::independent`].
    #[must_use]
    pub fn independent(&self) -> Vec<&Record> {
        self.records.iter().filter(|r| r.independent()).collect()
    }

    /// Counts of the corpus: by partition, origin, review, language and label, and the labels the
    /// annotators disagree on.
    #[must_use]
    pub fn summary(&self) -> Summary {
        let mut s = Summary::default();
        let tally = |map: &mut BTreeMap<String, usize>, key: &str| {
            *map.entry(key.to_owned()).or_default() += 1;
        };
        for r in &self.records {
            s.total += 1;
            tally(&mut s.by_partition, r.partition.name());
            tally(&mut s.by_origin, r.origin.name());
            tally(&mut s.by_review, r.review.name());
            tally(&mut s.by_lang, &r.lang);
            tally(&mut s.by_skill, r.skill.as_deref().unwrap_or("none"));
            tally(&mut s.by_risk, r.risk.name());
            tally(&mut s.by_domain, r.domain.as_deref().unwrap_or("-"));
            tally(
                &mut s.by_partition_lang,
                &format!("{}/{}", r.partition.name(), r.lang),
            );
            if r.review == Review::Disputed || r.note.is_some() {
                s.disputed.push(r.id.clone());
            }
            s.independent += usize::from(r.independent());
        }
        s.families = self
            .records
            .iter()
            .map(|r| r.family.as_str())
            .collect::<BTreeSet<_>>()
            .len();
        s
    }

    /// Every overlap that would make a result optimistic. See [`Leak`].
    #[must_use]
    pub fn leaks(&self) -> Vec<Leak> {
        let mut found = Vec::new();
        let mut family: BTreeMap<&str, BTreeSet<Partition>> = BTreeMap::new();
        let mut text: BTreeMap<String, Vec<&Record>> = BTreeMap::new();
        for r in &self.records {
            family.entry(&r.family).or_default().insert(r.partition);
            text.entry(normalize(&r.text)).or_default().push(r);
        }
        for (name, partitions) in &family {
            if partitions.len() > 1 {
                found.push(Leak::SharedFamily {
                    family: (*name).to_owned(),
                    partitions: partitions.iter().copied().collect(),
                });
            }
        }
        for same in text.values().filter(|v| v.len() > 1) {
            let parts: BTreeSet<Partition> = same.iter().map(|r| r.partition).collect();
            if parts.len() > 1 {
                found.push(Leak::SameText {
                    ids: same.iter().map(|r| r.id.clone()).collect(),
                });
            }
        }
        let sets: Vec<(usize, Vec<u64>)> = self
            .records
            .iter()
            .enumerate()
            .map(|(i, r)| (i, token_set(&r.text)))
            .collect();
        for (a, (i, left)) in sets.iter().enumerate() {
            if left.len() < NEAR_MIN_TOKENS {
                continue;
            }
            for (j, right) in &sets[a + 1..] {
                let (x, y) = (&self.records[*i], &self.records[*j]);
                if x.partition == y.partition
                    || right.len() < NEAR_MIN_TOKENS
                    || normalize(&x.text) == normalize(&y.text)
                {
                    continue;
                }
                let (num, den) = jaccard(left, right);
                if num * 100 >= den * NEAR_PERCENT {
                    found.push(Leak::NearDuplicate {
                        a: x.id.clone(),
                        b: y.id.clone(),
                        percent: num * 100 / den.max(1),
                    });
                }
            }
        }
        let by_id: BTreeMap<&str, &Record> =
            self.records.iter().map(|r| (r.id.as_str(), r)).collect();
        for r in &self.records {
            if let Some(other) = r.pair.as_deref().and_then(|p| by_id.get(p))
                && other.partition != r.partition
                && r.id < other.id
            {
                found.push(Leak::SplitPair {
                    a: r.id.clone(),
                    b: other.id.clone(),
                });
            }
        }
        found
    }

    /// Records in `training`, `validation` or `test` that [`assign`] would have put elsewhere:
    /// a person moved them by hand, or they were put there knowing the answer. Adversarial and
    /// regression records are placed on purpose and are not listed.
    #[must_use]
    pub fn misassigned(&self) -> Vec<&Record> {
        self.records
            .iter()
            .filter(|r| {
                matches!(
                    r.partition,
                    Partition::Training | Partition::Validation | Partition::Test
                ) && r.partition
                    != assign(&r.family, SPLIT_VALIDATION_PER_MILLE, SPLIT_TEST_PER_MILLE)
            })
            .collect()
    }

    /// Overlaps that cannot be removed and are only counted: a project or a day that appears in
    /// both a tuning partition and a held-out one.
    #[must_use]
    pub fn residual_overlap(&self) -> Vec<Residual> {
        let side = |p: Partition| matches!(p, Partition::Training | Partition::Validation);
        let held = |p: Partition| matches!(p, Partition::Test | Partition::Adversarial);
        let mut out = Vec::new();
        for (kind, key) in [
            (
                "project",
                (|r: &Record| r.project.clone()) as fn(&Record) -> Option<String>,
            ),
            ("date", |r: &Record| r.date.clone()),
        ] {
            let mut tuning: BTreeSet<String> = BTreeSet::new();
            let mut hidden: BTreeSet<String> = BTreeSet::new();
            for r in &self.records {
                if let Some(k) = key(r) {
                    if side(r.partition) {
                        tuning.insert(k);
                    } else if held(r.partition) {
                        hidden.insert(k);
                    }
                }
            }
            let shared: Vec<String> = tuning.intersection(&hidden).cloned().collect();
            if !shared.is_empty() {
                out.push(Residual {
                    kind,
                    values: shared,
                });
            }
        }
        out
    }
}

/// The records tuning is allowed to read.
#[derive(Debug, Clone)]
pub struct Tuning<'a> {
    /// Training records.
    pub training: Vec<&'a Record>,
    /// Validation records.
    pub validation: Vec<&'a Record>,
}

/// Counts over a corpus.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    /// Records.
    pub total: usize,
    /// Distinct families.
    pub families: usize,
    /// Independent records.
    pub independent: usize,
    /// By partition.
    pub by_partition: BTreeMap<String, usize>,
    /// By origin.
    pub by_origin: BTreeMap<String, usize>,
    /// By review state.
    pub by_review: BTreeMap<String, usize>,
    /// By language.
    pub by_lang: BTreeMap<String, usize>,
    /// By expected skill.
    pub by_skill: BTreeMap<String, usize>,
    /// By expected risk.
    pub by_risk: BTreeMap<String, usize>,
    /// By domain.
    pub by_domain: BTreeMap<String, usize>,
    /// By partition and language, as `partition/lang`.
    pub by_partition_lang: BTreeMap<String, usize>,
    /// Ids that are disputed or carry a note.
    pub disputed: Vec<String>,
}

/// An overlap between partitions that makes a held-out result optimistic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Leak {
    /// One family is in more than one partition.
    SharedFamily {
        /// The family.
        family: String,
        /// Where it is.
        partitions: Vec<Partition>,
    },
    /// The same text, up to case, accents and punctuation, is in more than one partition.
    SameText {
        /// Their ids.
        ids: Vec<String>,
    },
    /// Two texts in different partitions share most of their words.
    NearDuplicate {
        /// One id.
        a: String,
        /// The other.
        b: String,
        /// Shared words as a percent of all their words.
        percent: usize,
    },
    /// A case and its counterexample are in different partitions.
    SplitPair {
        /// One id.
        a: String,
        /// The other.
        b: String,
    },
}

/// A project or a date that is on both sides of the split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Residual {
    /// `project` or `date`.
    pub kind: &'static str,
    /// The values on both sides.
    pub values: Vec<String>,
}

/// The share of families the split keeps for validation, per thousand.
pub const SPLIT_VALIDATION_PER_MILLE: u64 = 150;
/// The share of families the split keeps for test, per thousand.
pub const SPLIT_TEST_PER_MILLE: u64 = 200;

/// Fewest distinct words a text needs to be compared for near-duplication.
const NEAR_MIN_TOKENS: usize = 4;
/// Shared words, as a percent of all, from which two texts are near-duplicates.
const NEAR_PERCENT: usize = 80;

fn fold(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        other => other,
    }
}

/// Lowercase, accents folded, punctuation dropped, spaces collapsed.
fn normalize(text: &str) -> String {
    words(text).join(" ")
}

/// The words of a text as the leak checks and the learned comparison see them: lowercase, accents
/// folded to ASCII, split on anything that is not a letter or a digit.
#[must_use]
pub fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .chars()
        .map(fold)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

fn token_set(text: &str) -> Vec<u64> {
    let mut hashes: Vec<u64> = words(text).iter().map(|t| fnv(t)).collect();
    hashes.sort_unstable();
    hashes.dedup();
    hashes
}

fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Size of the intersection and of the union of two sorted, deduplicated sets.
fn jaccard(a: &[u64], b: &[u64]) -> (usize, usize) {
    let (mut i, mut j, mut shared) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                shared += 1;
                i += 1;
                j += 1;
            }
        }
    }
    (shared, a.len() + b.len() - shared)
}

/// Which partition a family belongs in: a function of the family alone, so renaming an id or
/// adding a variant of an existing case cannot move it. `per_mille` is the share of families kept
/// for validation and for test; the rest are training. Adversarial and regression records are
/// placed by hand.
#[must_use]
pub fn assign(family: &str, validation_per_mille: u64, test_per_mille: u64) -> Partition {
    let slot = fnv(&normalize(family)) % 1000;
    if slot < test_per_mille {
        Partition::Test
    } else if slot < test_per_mille + validation_per_mille {
        Partition::Validation
    } else {
        Partition::Training
    }
}

/// The fields of one record, as `docs/schemas/corpus-record.schema.json` lists them.
pub const RECORD_FIELDS: &[&str] = &[
    "id",
    "family",
    "lang",
    "text",
    "skill",
    "risk",
    "partition",
    "origin",
    "review",
    "annotator",
    "license",
    "domain",
    "project",
    "date",
    "pair",
    "note",
];

fn parse_record(line: usize, raw: &str) -> Result<Record, ClassifyError> {
    const KNOWN: &[&str] = RECORD_FIELDS;
    let Json::Object(fields) = serde_json::from_str(raw).map_err(|e| bad(line, e.to_string()))?
    else {
        return Err(bad(line, "expected a JSON object"));
    };
    if let Some(extra) = fields.keys().find(|k| !KNOWN.contains(&k.as_str())) {
        return Err(bad(line, format!("unknown field `{extra}`")));
    }
    let optional = |name: &str| -> Result<Option<String>, ClassifyError> {
        match fields.get(name) {
            None => Ok(None),
            Some(Json::String(s)) if !s.trim().is_empty() && s.chars().count() <= MAX_FIELD => {
                Ok(Some(s.clone()))
            }
            Some(_) => Err(bad(
                line,
                format!("`{name}` must be a non-empty string of at most {MAX_FIELD} characters"),
            )),
        }
    };
    let required = |name: &str| -> Result<String, ClassifyError> {
        optional(name)?.ok_or_else(|| bad(line, format!("`{name}` is required")))
    };
    let name_ok = |s: &str| {
        s.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')
        })
    };
    let id = required("id")?;
    let family = required("family")?;
    if !name_ok(&id) || !name_ok(&family) || id.len() > 64 || family.len() > 64 {
        return Err(bad(
            line,
            "`id` and `family` are lowercase letters, digits, `_`, `.` and `-`, at most 64",
        ));
    }
    let lang = required("lang")?;
    if lang != "en" && lang != "pt" {
        return Err(bad(line, "`lang` is `en` or `pt`"));
    }
    let text = fields
        .get("text")
        .and_then(Json::as_str)
        .filter(|t| !t.trim().is_empty())
        .ok_or_else(|| bad(line, "`text` must be a non-empty string"))?
        .to_owned();
    if text.len() > MAX_TEXT_BYTES {
        return Err(bad(
            line,
            format!("`text` is longer than {MAX_TEXT_BYTES} bytes"),
        ));
    }
    let skill = required("skill")?;
    let risk = Risk::parse(&required("risk")?).map_err(|e| bad(line, e.to_string()))?;
    let choose = |name: &str| -> Result<String, ClassifyError> { required(name) };
    let partition = Partition::parse(&choose("partition")?).ok_or_else(|| {
        bad(
            line,
            "`partition` is training, validation, test, adversarial or regression",
        )
    })?;
    let origin = Origin::parse(&choose("origin")?).ok_or_else(|| {
        bad(line, "`origin` is synthetic, agent_proposed, human_curated, observed or independently_verified")
    })?;
    let review = Review::parse(&choose("review")?)
        .ok_or_else(|| bad(line, "`review` is unreviewed, reviewed or disputed"))?;
    let annotator = optional("annotator")?;
    let license = required("license")?;
    let date = optional("date")?;
    if let Some(d) = &date {
        let b = d.as_bytes();
        let shape = b.len() == 10
            && b.iter().enumerate().all(|(i, c)| {
                if i == 4 || i == 7 {
                    *c == b'-'
                } else {
                    c.is_ascii_digit()
                }
            });
        if !shape {
            return Err(bad(line, "`date` is YYYY-MM-DD"));
        }
    }
    let human = matches!(origin, Origin::HumanCurated | Origin::IndependentlyVerified);
    if (human || review == Review::Reviewed) && annotator.is_none() {
        return Err(bad(line, "a human origin or a review needs an `annotator`"));
    }
    if origin == Origin::Observed && review != Review::Reviewed {
        return Err(bad(
            line,
            "an observed case needs a review before it is used",
        ));
    }
    if review == Review::Disputed && optional("note")?.is_none() {
        return Err(bad(line, "a disputed label needs a `note` saying why"));
    }
    Ok(Record {
        line,
        id,
        family,
        lang,
        text,
        skill: (skill != "none").then_some(skill),
        risk,
        partition,
        origin,
        review,
        annotator,
        license,
        domain: optional("domain")?,
        project: optional("project")?,
        date,
        pair: optional("pair")?,
        note: optional("note")?,
    })
}
