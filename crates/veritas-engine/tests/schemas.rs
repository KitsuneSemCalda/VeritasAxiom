//! The JSON Schemas under `docs/schemas/` list the fields and the values the parsers accept. No
//! schema validator is a dependency, so this test is what keeps the two from drifting: the field
//! names and the enumerations are compared with the parsers' own constants.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::Value;

fn schema(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/schemas")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn keys(v: &Value) -> BTreeSet<String> {
    v.as_object().unwrap().keys().cloned().collect()
}

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn enumeration(v: &Value) -> Vec<String> {
    v["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_corpus_record_schema_lists_the_fields_and_values_the_parser_accepts() {
    let s = schema("corpus-record.schema.json");
    assert_eq!(
        keys(&s["properties"]),
        names(veritas_classify::RECORD_FIELDS)
    );
    assert_eq!(s["additionalProperties"], false);
    let list = |all: Vec<&str>| all.into_iter().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(
        enumeration(&s["properties"]["origin"]),
        list(
            veritas_classify::Origin::ALL
                .iter()
                .map(|o| o.name())
                .collect()
        )
    );
    assert_eq!(
        enumeration(&s["properties"]["review"]),
        list(
            veritas_classify::Review::ALL
                .iter()
                .map(|o| o.name())
                .collect()
        )
    );
    assert_eq!(
        enumeration(&s["properties"]["partition"]),
        list(
            veritas_classify::Partition::ALL
                .iter()
                .map(|o| o.name())
                .collect()
        )
    );
    for required in s["required"].as_array().unwrap() {
        assert!(s["properties"].get(required.as_str().unwrap()).is_some());
    }
}

#[test]
fn the_dataset_schema_lists_the_fields_and_values_the_learner_accepts() {
    let s = schema("learn-dataset.schema.json");
    assert_eq!(keys(&s["properties"]), names(veritas_learn::DATASET_FIELDS));
    assert_eq!(
        keys(&s["properties"]["positives"]["items"]["properties"]),
        names(veritas_learn::EXAMPLE_FIELDS)
    );
    assert_eq!(
        keys(&s["properties"]["unknowns"]["items"]["properties"]),
        names(veritas_learn::EXAMPLE_FIELDS)
    );
    assert_eq!(
        keys(&s["properties"]["meta"]["properties"]),
        names(veritas_learn::META_FIELDS)
    );
    let origin = enumeration(&s["properties"]["positives"]["items"]["properties"]["origin"]);
    assert_eq!(
        origin,
        veritas_learn::Origin::ALL
            .iter()
            .map(|o| o.name().to_owned())
            .collect::<Vec<_>>()
    );
    let review = enumeration(&s["properties"]["positives"]["items"]["properties"]["review"]);
    assert_eq!(
        review,
        veritas_learn::Review::ALL
            .iter()
            .map(|o| o.name().to_owned())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        s["properties"]["constraints"]["maxItems"],
        veritas_learn::MAX_CONSTRAINTS
    );
    assert_eq!(
        s["properties"]["background"]["maxItems"],
        veritas_learn::MAX_BACKGROUND
    );
}

#[test]
fn the_case_schema_lists_the_fields_and_values_the_case_parser_accepts() {
    let s = schema("decision-case.schema.json");
    assert_eq!(
        keys(&s["properties"]),
        names(veritas_engine::cases::CASE_FIELDS)
    );
    let kinds: Vec<String> = veritas_engine::cases::CASE_KINDS
        .iter()
        .map(|k| (*k).to_owned())
        .collect();
    assert_eq!(enumeration(&s["properties"]["kind"]), kinds);
    let outcomes: Vec<String> = veritas_engine::cases::CASE_OUTCOMES
        .iter()
        .map(|k| (*k).to_owned())
        .collect();
    assert_eq!(enumeration(&s["properties"]["expected"]), outcomes);
}

#[test]
fn every_recorded_example_has_only_the_fields_its_schema_lists() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (file, schema_name) in [
        ("eval/corpus/regression.jsonl", "corpus-record.schema.json"),
        ("eval/corpus/proposed.jsonl", "corpus-record.schema.json"),
        (
            "eval/corpus/heldout/proposed-test.jsonl",
            "corpus-record.schema.json",
        ),
        ("eval/cases/decisions.jsonl", "decision-case.schema.json"),
    ] {
        let allowed = keys(&schema(schema_name)["properties"]);
        let required: Vec<String> = schema(schema_name)["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap().to_owned())
            .collect();
        for line in std::fs::read_to_string(root.join(file)).unwrap().lines() {
            let record: Value = serde_json::from_str(line).unwrap();
            let present = keys(&record);
            assert!(
                present.is_subset(&allowed),
                "{file}: {:?}",
                present.difference(&allowed)
            );
            for r in &required {
                assert!(present.contains(r), "{file}: missing {r}");
            }
        }
    }
}
