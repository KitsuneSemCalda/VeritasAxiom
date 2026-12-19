//! Unit tests: the YAML subset used for frontmatter, and the path rules of `write_confined`.

use std::path::Path;

use serde_json::{Value, json};
use veritas_docs::{DocsError, frontmatter_yaml::parse, validate_tree, write_confined};

#[test]
fn empty_input_is_null() {
    assert_eq!(parse("").unwrap(), Value::Null);
    assert_eq!(parse("\n\n").unwrap(), Value::Null);
}

#[test]
fn scalars_keep_their_yaml_types() {
    let v =
        parse("s: hello\nq: \"quoted: text\"\ni: 42\nneg: -7\nf: 1.5\nb: true\nn: null\ne: ~\n")
            .unwrap();
    assert_eq!(v["s"], json!("hello"));
    assert_eq!(v["q"], json!("quoted: text"));
    assert_eq!(v["i"], json!(42));
    assert_eq!(v["neg"], json!(-7));
    assert_eq!(v["f"], json!(1.5));
    assert_eq!(v["b"], json!(true));
    assert!(v["n"].is_null() && v["e"].is_null());
}

#[test]
fn a_quoted_number_stays_a_string() {
    assert_eq!(parse("v: \"42\"").unwrap()["v"], json!("42"));
    assert_eq!(parse("v: '1.0'").unwrap()["v"], json!("1.0"));
}

#[test]
fn sequences_and_nested_mappings_become_json() {
    let v = parse("list:\n  - a\n  - b\nmap:\n  k: 1\n  inner:\n    x: [1, 2]\n").unwrap();
    assert_eq!(v["list"], json!(["a", "b"]));
    assert_eq!(v["map"]["inner"]["x"], json!([1, 2]));
}

#[test]
fn block_scalars_keep_their_line_breaks() {
    let v = parse("a: |\n  one\n  two\nb: >\n  folded\n  text\n").unwrap();
    assert_eq!(v["a"], json!("one\ntwo\n"));
    assert_eq!(v["b"], json!("folded text\n"));
}

#[test]
fn comments_are_ignored() {
    let v = parse("# top\na: 1 # trailing\n# bottom\n").unwrap();
    assert_eq!(v, json!({"a": 1}));
}

#[test]
fn malformed_yaml_is_an_error_not_a_panic() {
    for bad in ["a: [1, 2", "a: {b: ", "- a\nb: 1", ": x", "a: b: c"] {
        assert!(parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn more_than_one_document_is_refused() {
    assert!(
        parse("a: 1\n---\nb: 2\n")
            .unwrap_err()
            .contains("more than one")
    );
}

#[test]
fn an_unknown_anchor_is_refused() {
    assert!(parse("a: *nope").is_err());
}

#[test]
fn aliases_replay_their_anchor() {
    let v = parse("base: &x {k: 1}\ncopy: *x\n").unwrap();
    assert_eq!(v["copy"], v["base"]);
}

#[test]
fn an_alias_bomb_is_stopped_by_the_node_budget() {
    let mut text = String::from("l0: &l0 [x, x, x, x, x, x, x, x, x, x]\n");
    for n in 1..8 {
        let prev = format!("*l{}", n - 1);
        let items = vec![prev; 10].join(", ");
        text.push_str(&format!("l{n}: &l{n} [{items}]\n"));
    }
    assert!(parse(&text).is_err());
}

#[test]
fn very_deep_nesting_is_refused() {
    let deep = format!("{}1{}", "[".repeat(1000), "]".repeat(1000));
    assert!(parse(&format!("a: {deep}")).is_err());
}

#[test]
fn write_confined_refuses_paths_that_are_not_plain_relative() {
    let dir = tempfile::tempdir().unwrap();
    for bad in ["", "..", "../x", "a/../../x", "/abs/path", "./"] {
        let result = write_confined(dir.path(), Path::new(bad), b"x");
        assert!(result.is_err(), "{bad:?}");
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn write_confined_creates_missing_directories_and_the_file() {
    let dir = tempfile::tempdir().unwrap();
    write_confined(dir.path(), Path::new("a/b/c.txt"), b"hello").unwrap();
    assert_eq!(
        std::fs::read(dir.path().join("a/b/c.txt")).unwrap(),
        b"hello"
    );
}

#[test]
fn write_confined_replaces_an_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    write_confined(dir.path(), Path::new("f"), b"one").unwrap();
    write_confined(dir.path(), Path::new("f"), b"two").unwrap();
    assert_eq!(std::fs::read(dir.path().join("f")).unwrap(), b"two");
}

#[test]
fn write_confined_will_not_turn_a_directory_into_a_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("d")).unwrap();
    assert!(write_confined(dir.path(), Path::new("d"), b"x").is_err());
    assert!(dir.path().join("d").is_dir());
}

#[test]
fn a_missing_root_is_an_error_for_writes_and_fine_for_validation() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("nope");
    assert!(write_confined(&missing, Path::new("f"), b"x").is_err());
    assert!(validate_tree(&missing).is_ok());
}

#[test]
fn an_empty_tree_validates() {
    let dir = tempfile::tempdir().unwrap();
    assert!(validate_tree(dir.path()).is_ok());
}

#[test]
fn errors_print_the_path_and_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    let err = write_confined(dir.path(), Path::new("../x"), b"x").unwrap_err();
    assert!(matches!(err, DocsError::Confinement { .. }), "{err:?}");
    assert!(err.to_string().contains("confinement"), "{err}");
}
