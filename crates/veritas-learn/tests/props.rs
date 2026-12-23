//! Properties of facts and dataset versions on generated input.

use proptest::prelude::*;
use veritas_learn::{Dataset, Example, Fact};

proptest! {
    /// Whatever text arrives, parsing never panics, and what is accepted is written out in a form
    /// that parses back to the same fact.
    #[test]
    fn a_fact_is_stable_under_being_written_out(text in "\\PC{0,60}") {
        if let Ok(fact) = Fact::parse(&text) {
            let again = Fact::parse(fact.as_str()).unwrap();
            prop_assert_eq!(again.as_str(), fact.as_str());
            prop_assert_eq!(again, fact);
        }
    }

    /// A string argument with any characters is either refused or round-trips, and the canonical
    /// text never holds a control character (the encoding depends on that).
    #[test]
    fn string_arguments_never_leak_a_control_character(content in any::<String>()) {
        let escaped = content.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
        if let Ok(fact) = Fact::parse(&format!("p(\"{escaped}\")")) {
            prop_assert!(!fact.as_str().chars().any(char::is_control));
            prop_assert_eq!(Fact::parse(fact.as_str()).unwrap(), fact);
        }
    }

    /// Order, repeats and nothing else decide the version.
    #[test]
    fn the_version_ignores_order_and_repeats(
        facts in proptest::collection::vec(0u8..12, 0..10),
        ids in proptest::collection::btree_set(0u8..30, 0..8),
        shift in 0usize..8,
    ) {
        let background = |order: &[u8]| order.iter().map(|n| Fact::parse(&format!("f({n})")).unwrap()).collect::<Vec<_>>();
        let examples: Vec<Example> = ids.iter()
            .map(|n| Example::new(&format!("e{n}"), &format!("t({n})"), "gen").unwrap())
            .collect();
        let mut rotated = examples.clone();
        if !rotated.is_empty() {
            let by = shift % rotated.len();
            rotated.rotate_left(by);
        }
        let mut reversed = facts.clone();
        reversed.reverse();
        let doubled: Vec<u8> = facts.iter().chain(&facts).copied().collect();
        let a = Dataset::new(background(&facts), examples, vec![]).unwrap();
        let b = Dataset::new(background(&reversed), rotated.clone(), vec![]).unwrap();
        let c = Dataset::new(background(&doubled), rotated, vec![]).unwrap();
        prop_assert_eq!(a.version(), b.version());
        prop_assert_eq!(b.version(), c.version());
    }

    /// Two datasets with different content never share a version (on this generator, where a
    /// collision would need a break in SHA-256 or an ambiguous encoding).
    #[test]
    fn different_content_has_a_different_version(
        left in proptest::collection::btree_set(0u8..20, 0..8),
        right in proptest::collection::btree_set(0u8..20, 0..8),
    ) {
        let build = |set: &std::collections::BTreeSet<u8>| {
            Dataset::new(set.iter().map(|n| Fact::parse(&format!("f({n})")).unwrap()).collect(), vec![], vec![]).unwrap()
        };
        let (a, b) = (build(&left), build(&right));
        prop_assert_eq!(left == right, a.version() == b.version());
    }
}
