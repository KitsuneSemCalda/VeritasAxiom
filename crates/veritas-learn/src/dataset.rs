//! Examples of what should and should not hold, and the version that names them.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::clause::Clause;
use crate::error::LearnError;
use crate::fact::{Fact, Label};

/// Most background facts.
pub const MAX_BACKGROUND: usize = 10_000;
/// Most examples of each polarity.
pub const MAX_EXAMPLES: usize = 10_000;
/// Largest dataset JSON accepted, in bytes.
pub const MAX_JSON_BYTES: usize = 4 * 1024 * 1024;

macro_rules! spelled {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub enum $name { $($(#[$vmeta])* $variant),+ }
        impl $name {
            /// Every value, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            /// The spelling in a file.
            #[must_use]
            pub fn name(self) -> &'static str { match self { $(Self::$variant => $text),+ } }
            fn parse(text: &str) -> Option<Self> { match text { $($text => Some(Self::$variant),)+ _ => None } }
        }
    };
}

spelled! {
    /// Where an example came from. The same five kinds `veritas-classify` uses for requests.
    Origin {
        /// Written by a program or a template.
        Synthetic => "synthetic",
        /// Proposed by a model.
        AgentProposed => "agent_proposed",
        /// Written and labeled by a person.
        HumanCurated => "human_curated",
        /// Taken from something that happened.
        Observed => "observed",
        /// Labeled by a person and checked.
        IndependentlyVerified => "independently_verified",
    }
}

spelled! {
    /// Whether a person has looked at the label.
    Review {
        /// Nobody has.
        Unreviewed => "unreviewed",
        /// A named person has.
        Reviewed => "reviewed",
        /// The label is contested; `uncertainty` says why.
        Disputed => "disputed",
    }
}

/// Who wrote an example and how far it can be trusted. All of it is a claim by whoever wrote the
/// dataset, like `source`: the learner records it and reports it, and nothing decides on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    /// Where it came from.
    pub origin: Origin,
    /// Whether a person looked at the label.
    pub review: Review,
    /// Who labeled or reviewed it; required for a human origin and for a review.
    pub annotator: Option<Label>,
    /// A short reason the label may be wrong; required when disputed.
    pub uncertainty: Option<Label>,
}

impl Provenance {
    /// Whether a person other than the author stands behind the label: a human or verified origin
    /// that a named person reviewed. Observed material counts once it is reviewed too.
    #[must_use]
    pub fn independent(&self) -> bool {
        self.review == Review::Reviewed
            && matches!(
                self.origin,
                Origin::HumanCurated | Origin::Observed | Origin::IndependentlyVerified
            )
    }

    fn check(&self) -> Result<(), LearnError> {
        let refuse = |m: &str| Err(LearnError::Provenance(m.to_owned()));
        if (matches!(
            self.origin,
            Origin::HumanCurated | Origin::IndependentlyVerified
        ) || self.review == Review::Reviewed)
            && self.annotator.is_none()
        {
            return refuse("a human origin or a review needs an annotator");
        }
        if self.origin == Origin::Observed && self.review != Review::Reviewed {
            return refuse("an observed example needs a review before it is used");
        }
        if self.review == Review::Disputed && self.uncertainty.is_none() {
            return refuse("a disputed example needs an uncertainty saying why");
        }
        Ok(())
    }

    fn canonical(&self) -> String {
        let mut out = format!(
            "\torigin={}\treview={}",
            self.origin.name(),
            self.review.name()
        );
        if let Some(a) = &self.annotator {
            let _ = write!(out, "\tannotator={}", a.as_str());
        }
        if let Some(u) = &self.uncertainty {
            let _ = write!(out, "\tuncertainty={}", u.as_str());
        }
        out
    }
}

/// What a dataset says about itself. Every field is optional text, bounded like a label; none is
/// read by the search, and all of it is part of the dataset's version when present.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Meta {
    /// A stable name.
    pub name: Option<Label>,
    /// The author's own version label.
    pub version: Option<Label>,
    /// The area of work.
    pub domain: Option<Label>,
    /// What is being learned.
    pub task: Option<Label>,
    /// The terms the data may be kept under.
    pub license: Option<Label>,
    /// The author's label for this version of the background knowledge; the hash of the facts is
    /// in every report.
    pub background_version: Option<Label>,
}

impl Meta {
    fn fields(&self) -> [(&'static str, &Option<Label>); 6] {
        [
            ("name", &self.name),
            ("version", &self.version),
            ("domain", &self.domain),
            ("task", &self.task),
            ("license", &self.license),
            ("background_version", &self.background_version),
        ]
    }

    fn is_empty(&self) -> bool {
        self.fields().iter().all(|(_, v)| v.is_none())
    }
}

/// One labeled ground atom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Example {
    id: Label,
    atom: Fact,
    source: Label,
    provenance: Option<Provenance>,
}

impl Example {
    /// Build an example from text.
    ///
    /// # Errors
    /// As [`Fact::parse`] and [`Label::new`].
    pub fn new(id: &str, atom: &str, source: &str) -> Result<Self, LearnError> {
        Ok(Self {
            id: Label::new("id", id)?,
            atom: Fact::parse(atom)?,
            source: Label::new("source", source)?,
            provenance: None,
        })
    }

    /// The same example with its provenance, checked.
    ///
    /// # Errors
    /// [`LearnError::Provenance`] when it does not hold together.
    pub fn with_provenance(mut self, provenance: Provenance) -> Result<Self, LearnError> {
        provenance.check()?;
        self.provenance = Some(provenance);
        Ok(self)
    }

    /// Who wrote it, when the dataset says.
    #[must_use]
    pub fn provenance(&self) -> Option<&Provenance> {
        self.provenance.as_ref()
    }

    /// The id, unique within a dataset.
    #[must_use]
    pub fn id(&self) -> &Label {
        &self.id
    }

    /// The atom the example is about.
    #[must_use]
    pub fn atom(&self) -> &Fact {
        &self.atom
    }

    /// Where the claim came from, as its author labeled it.
    #[must_use]
    pub fn source(&self) -> &Label {
        &self.source
    }
}

/// The name of a dataset's content: SHA-256 of its canonical encoding, in lowercase hex.
///
/// It is integrity, not authenticity: it shows that a dataset changed, not who changed it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DatasetVersion(String);

impl DatasetVersion {
    /// The 64 hex digits.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Background facts and labeled examples, checked and in canonical order.
///
/// Negatives are explicit: an atom that is not listed is unknown, not false.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dataset {
    background: Vec<Fact>,
    positives: Vec<Example>,
    negatives: Vec<Example>,
    constraints: Vec<Clause>,
    unknowns: Vec<Example>,
    meta: Meta,
}

/// The predicate a hard constraint derives when it is violated.
pub const VIOLATION: &str = "violation";
/// Most hard constraints in one dataset.
pub const MAX_CONSTRAINTS: usize = 16;

impl Dataset {
    /// Check and order a dataset. Background facts are sorted and deduplicated; examples are sorted
    /// by id, so the same content in any order is the same dataset.
    ///
    /// # Errors
    /// [`LearnError::TooLarge`] over a limit, [`LearnError::DuplicateId`] when an id is reused
    /// anywhere in the dataset, [`LearnError::Contradiction`] when one atom is both positive and
    /// negative, [`LearnError::ExampleInBackground`] when an example is also a background fact,
    /// [`LearnError::Arity`] when a predicate has two arities.
    pub fn new(
        background: Vec<Fact>,
        positives: Vec<Example>,
        negatives: Vec<Example>,
    ) -> Result<Self, LearnError> {
        let over = |what, count: usize, limit| {
            if count > limit {
                Err(LearnError::TooLarge { what, limit })
            } else {
                Ok(())
            }
        };
        over("the background", background.len(), MAX_BACKGROUND)?;
        over("the positive examples", positives.len(), MAX_EXAMPLES)?;
        over("the negative examples", negatives.len(), MAX_EXAMPLES)?;

        let mut background = background;
        background.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        background.dedup();
        let (mut positives, mut negatives) = (positives, negatives);
        positives.sort_by(|a, b| a.id.cmp(&b.id));
        negatives.sort_by(|a, b| a.id.cmp(&b.id));

        let mut ids = BTreeSet::new();
        for example in positives.iter().chain(&negatives) {
            if !ids.insert(example.id.as_str()) {
                return Err(LearnError::DuplicateId(example.id.as_str().to_owned()));
            }
        }
        let positive_atoms: BTreeSet<&str> = positives.iter().map(|e| e.atom.as_str()).collect();
        if let Some(clash) = negatives
            .iter()
            .find(|e| positive_atoms.contains(e.atom.as_str()))
        {
            return Err(LearnError::Contradiction(clash.atom.as_str().to_owned()));
        }
        // An example that is also a background fact is covered by being stated, whatever the rules.
        let stated: BTreeSet<&str> = background.iter().map(Fact::as_str).collect();
        if let Some(leak) = positives
            .iter()
            .chain(&negatives)
            .find(|e| stated.contains(e.atom.as_str()))
        {
            return Err(LearnError::ExampleInBackground(
                leak.atom.as_str().to_owned(),
            ));
        }
        // One arity per predicate: an atom with another arity can never match, and the evaluator
        // would answer "not derived" without saying so.
        let mut arity: BTreeMap<&str, usize> = BTreeMap::new();
        let facts = background
            .iter()
            .chain(positives.iter().chain(&negatives).map(|e| &e.atom));
        for fact in facts {
            let this = fact.atom().args.len();
            let first = *arity.entry(fact.pred()).or_insert(this);
            if first != this {
                return Err(LearnError::Arity {
                    pred: fact.pred().to_owned(),
                    first,
                    second: this,
                });
            }
        }
        Ok(Self {
            background,
            positives,
            negatives,
            constraints: Vec::new(),
            unknowns: Vec::new(),
            meta: Meta::default(),
        })
    }

    /// Add explicit unknowns: atoms the dataset says are neither positive nor negative. They are
    /// never counted for or against a hypothesis; what a rule derives among them is reported apart.
    ///
    /// # Errors
    /// [`LearnError::TooLarge`] over [`MAX_EXAMPLES`], [`LearnError::DuplicateId`] for an id
    /// already used, [`LearnError::Contradiction`] for an atom that is also labeled positive or
    /// negative, [`LearnError::ExampleInBackground`] for a stated fact.
    pub fn with_unknowns(mut self, mut unknowns: Vec<Example>) -> Result<Self, LearnError> {
        if unknowns.len() > MAX_EXAMPLES {
            return Err(LearnError::TooLarge {
                what: "the unknown examples",
                limit: MAX_EXAMPLES,
            });
        }
        unknowns.sort_by(|a, b| a.id.cmp(&b.id));
        let used: BTreeSet<&str> = self
            .positives
            .iter()
            .chain(&self.negatives)
            .map(|e| e.id.as_str())
            .collect();
        let labeled: BTreeSet<&str> = self
            .positives
            .iter()
            .chain(&self.negatives)
            .map(|e| e.atom.as_str())
            .collect();
        let stated: BTreeSet<&str> = self.background.iter().map(Fact::as_str).collect();
        let mut seen = BTreeSet::new();
        for u in &unknowns {
            if used.contains(u.id.as_str()) || !seen.insert(u.id.as_str()) {
                return Err(LearnError::DuplicateId(u.id.as_str().to_owned()));
            }
            if labeled.contains(u.atom.as_str()) {
                return Err(LearnError::Contradiction(u.atom.as_str().to_owned()));
            }
            if stated.contains(u.atom.as_str()) {
                return Err(LearnError::ExampleInBackground(u.atom.as_str().to_owned()));
            }
        }
        self.unknowns = unknowns;
        Ok(self)
    }

    /// Add what the dataset says about itself.
    #[must_use]
    pub fn with_meta(mut self, meta: Meta) -> Self {
        self.meta = meta;
        self
    }

    /// The explicit unknowns, by id.
    #[must_use]
    pub fn unknowns(&self) -> &[Example] {
        &self.unknowns
    }

    /// What the dataset says about itself.
    #[must_use]
    pub fn meta(&self) -> &Meta {
        &self.meta
    }

    /// Add hard constraints C: clauses whose head is `violation(...)`, 1 to 4 arguments. A
    /// hypothesis H is acceptable only if B, H and C together derive no `violation` atom, whatever
    /// H scores on the examples. Sorted and deduplicated, so order does not matter. A dataset
    /// without constraints keeps the version it had before they existed.
    ///
    /// # Errors
    /// [`LearnError::Constraint`] for a head that is not `violation/1..4`, a fact where a rule is
    /// needed (already refused by [`Clause::parse`]), or more than [`MAX_CONSTRAINTS`];
    /// [`LearnError::Arity`] when a constraint uses a predicate with another arity than the
    /// background or an example does.
    pub fn with_constraints(mut self, mut constraints: Vec<Clause>) -> Result<Self, LearnError> {
        constraints.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        constraints.dedup();
        if constraints.len() > MAX_CONSTRAINTS {
            return Err(LearnError::TooLarge {
                what: "the constraints",
                limit: MAX_CONSTRAINTS,
            });
        }
        for c in &constraints {
            let head = &c.rule().head;
            if head.pred != VIOLATION || !(1..=crate::bias::MAX_ARITY).contains(&head.args.len()) {
                return Err(LearnError::Constraint(format!(
                    "the head of {} must be {VIOLATION}/1 to {VIOLATION}/{}",
                    c.as_str(),
                    crate::bias::MAX_ARITY
                )));
            }
        }
        let mut known: BTreeMap<&str, usize> = BTreeMap::new();
        for fact in &self.background {
            known.insert(fact.pred(), fact.atom().args.len());
        }
        for e in self.positives.iter().chain(&self.negatives) {
            known.insert(e.atom.pred(), e.atom.atom().args.len());
        }
        for c in &constraints {
            for literal in &c.rule().body {
                let atom = &literal.atom;
                if let Some(&arity) = known.get(atom.pred.as_str())
                    && arity != atom.args.len()
                {
                    return Err(LearnError::Arity {
                        pred: atom.pred.clone(),
                        first: arity,
                        second: atom.args.len(),
                    });
                }
            }
        }
        self.constraints = constraints;
        Ok(self)
    }

    /// The hard constraints, sorted and unique.
    #[must_use]
    pub fn constraints(&self) -> &[Clause] {
        &self.constraints
    }

    /// Read the JSON form:
    /// `{"background": ["parent(a, b)"], "positives": [{"id", "atom", "source"}], "negatives": [...]}`.
    /// Every field is required in an example; an unknown field is refused, so a typo cannot silently
    /// drop an example's source.
    ///
    /// # Errors
    /// [`LearnError::Json`] for malformed JSON or a field the format does not define,
    /// [`LearnError::TooLarge`] over [`MAX_JSON_BYTES`], then everything [`Dataset::new`] refuses.
    pub fn from_json(json: &str) -> Result<Self, LearnError> {
        if json.len() > MAX_JSON_BYTES {
            return Err(LearnError::TooLarge {
                what: "the dataset JSON",
                limit: MAX_JSON_BYTES,
            });
        }
        let file: File = serde_json::from_str(json).map_err(|e| LearnError::Json(e.to_string()))?;
        let examples = |list: Vec<ExampleFile>| -> Result<Vec<Example>, LearnError> {
            list.iter().map(example_from).collect()
        };
        let label = |what: &'static str, v: &Option<String>| -> Result<Option<Label>, LearnError> {
            v.as_deref().map(|t| Label::new(what, t)).transpose()
        };
        let meta = Meta {
            name: label("name", &file.meta.name)?,
            version: label("version", &file.meta.version)?,
            domain: label("domain", &file.meta.domain)?,
            task: label("task", &file.meta.task)?,
            license: label("license", &file.meta.license)?,
            background_version: label("background_version", &file.meta.background_version)?,
        };
        let unknowns = examples(file.unknowns)?;
        let background = file
            .background
            .iter()
            .map(|text| Fact::parse(text))
            .collect::<Result<Vec<_>, _>>()?;
        let constraints = file
            .constraints
            .iter()
            .map(|text| Clause::parse(text))
            .collect::<Result<Vec<_>, _>>()?;
        Self::new(
            background,
            examples(file.positives)?,
            examples(file.negatives)?,
        )?
        .with_constraints(constraints)?
        .with_unknowns(unknowns)
        .map(|d| d.with_meta(meta))
    }

    /// The background facts, sorted and unique.
    #[must_use]
    pub fn background(&self) -> &[Fact] {
        &self.background
    }

    /// The positive examples, by id.
    #[must_use]
    pub fn positives(&self) -> &[Example] {
        &self.positives
    }

    /// The negative examples, by id.
    #[must_use]
    pub fn negatives(&self) -> &[Example] {
        &self.negatives
    }

    /// The canonical encoding that [`Dataset::version`] hashes: a header, then one line per fact
    /// or example, tab-separated. No field can hold a tab or a newline (labels refuse control
    /// characters, and a fact spells them as escapes), so two datasets share an encoding only when
    /// they are equal.
    #[must_use]
    pub fn canonical(&self) -> String {
        let mut out = String::from("veritas-learn dataset v1\n");
        for fact in &self.background {
            let _ = writeln!(out, "B\t{}", fact.as_str());
        }
        if !self.meta.is_empty() {
            for (key, value) in self.meta.fields() {
                if let Some(v) = value {
                    let _ = writeln!(out, "M\t{key}\t{}", v.as_str());
                }
            }
        }
        for c in &self.constraints {
            let _ = writeln!(out, "C\t{}", c.as_str());
        }
        for (tag, list) in [
            ("P", &self.positives),
            ("N", &self.negatives),
            ("U", &self.unknowns),
        ] {
            for e in list {
                let _ = writeln!(
                    out,
                    "{tag}\t{}\t{}\t{}{}",
                    e.id.as_str(),
                    e.source.as_str(),
                    e.atom.as_str(),
                    e.provenance
                        .as_ref()
                        .map(Provenance::canonical)
                        .unwrap_or_default()
                );
            }
        }
        out
    }

    /// The version of this content.
    #[must_use]
    pub fn version(&self) -> DatasetVersion {
        let digest = Sha256::digest(self.canonical().as_bytes());
        let mut hex = String::with_capacity(64);
        for byte in digest {
            let _ = write!(hex, "{byte:02x}");
        }
        DatasetVersion(hex)
    }
}

/// The top-level fields of the JSON form, as `docs/schemas/learn-dataset.schema.json` lists them.
pub const DATASET_FIELDS: &[&str] = &[
    "background",
    "positives",
    "negatives",
    "constraints",
    "unknowns",
    "meta",
];
/// The fields of one example in the JSON form.
pub const EXAMPLE_FIELDS: &[&str] = &[
    "id",
    "atom",
    "source",
    "origin",
    "review",
    "annotator",
    "uncertainty",
];
/// The fields of `meta`.
pub const META_FIELDS: &[&str] = &[
    "name",
    "version",
    "domain",
    "task",
    "license",
    "background_version",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    background: Vec<String>,
    #[serde(default)]
    positives: Vec<ExampleFile>,
    #[serde(default)]
    negatives: Vec<ExampleFile>,
    #[serde(default)]
    constraints: Vec<String>,
    #[serde(default)]
    unknowns: Vec<ExampleFile>,
    #[serde(default)]
    meta: MetaFile,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct MetaFile {
    name: Option<String>,
    version: Option<String>,
    domain: Option<String>,
    task: Option<String>,
    license: Option<String>,
    background_version: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExampleFile {
    id: String,
    atom: String,
    source: String,
    origin: Option<String>,
    review: Option<String>,
    annotator: Option<String>,
    uncertainty: Option<String>,
}

fn example_from(e: &ExampleFile) -> Result<Example, LearnError> {
    let example = Example::new(&e.id, &e.atom, &e.source)?;
    let has_any = e.origin.is_some()
        || e.review.is_some()
        || e.annotator.is_some()
        || e.uncertainty.is_some();
    if !has_any {
        return Ok(example);
    }
    let bad = |m: &str| LearnError::Provenance(m.to_owned());
    // Giving any of the four means giving the two that cannot be guessed.
    let origin = e
        .origin
        .as_deref()
        .and_then(Origin::parse)
        .ok_or_else(|| bad("`origin` is synthetic, agent_proposed, human_curated, observed or independently_verified"))?;
    let review = e
        .review
        .as_deref()
        .and_then(Review::parse)
        .ok_or_else(|| bad("`review` is unreviewed, reviewed or disputed"))?;
    let label = |what: &'static str, v: &Option<String>| -> Result<Option<Label>, LearnError> {
        v.as_deref().map(|t| Label::new(what, t)).transpose()
    };
    example.with_provenance(Provenance {
        origin,
        review,
        annotator: label("annotator", &e.annotator)?,
        uncertainty: label("uncertainty", &e.uncertainty)?,
    })
}
