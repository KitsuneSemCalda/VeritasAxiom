//! Property tests for the constitution loader: block extraction against a reference built along
//! with each generated document, and tamper detection on every kind of change.

use std::path::Path;

use proptest::prelude::*;
use veritas_constitution::{Constitution, generate_manifest};

#[derive(Clone, Debug)]
enum Segment {
    Prose(String),
    Heading(String),
    /// A real rule block: fence char, fence length, indent, body lines.
    Rule(char, usize, usize, Vec<String>),
    /// A fenced block that is not a rule (other info string).
    Other(char, usize, String, Vec<String>),
    /// A `veritas` example shown inside a longer fence: documentation, not a rule.
    Quoted(char, usize),
    /// Indented code that looks like a fence but is not one.
    IndentedFence,
}

fn body() -> impl Strategy<Value = Vec<String>> {
    proptest::collection::vec("[a-z(),. ]{0,20}", 0..4)
}

fn mark() -> impl Strategy<Value = char> {
    prop_oneof![Just('`'), Just('~')]
}

fn segment() -> impl Strategy<Value = Segment> {
    prop_oneof![
        "[a-z ]{0,20}".prop_map(Segment::Prose),
        "[a-z]{1,8}( [a-z]{1,8}){0,2}".prop_map(Segment::Heading),
        (mark(), 3usize..6, 0usize..4, body()).prop_map(|(m, n, i, b)| Segment::Rule(m, n, i, b)),
        (
            mark(),
            3usize..6,
            prop_oneof![Just("text"), Just("rust"), Just(""), Just("veritas-note")],
            body()
        )
            .prop_map(|(m, n, i, b)| Segment::Other(m, n, i.to_owned(), b)),
        (mark(), 4usize..7).prop_map(|(m, n)| Segment::Quoted(m, n)),
        Just(Segment::IndentedFence),
    ]
}

fn render(segments: &[Segment]) -> (String, Vec<String>) {
    let mut text = String::new();
    let mut rules = Vec::new();
    for segment in segments {
        match segment {
            Segment::Prose(line) => text.push_str(&format!("{line}\n")),
            Segment::Heading(title) => text.push_str(&format!("## {title}\n")),
            Segment::Rule(m, n, indent, lines) => {
                let fence = m.to_string().repeat(*n);
                text.push_str(&format!("{}{fence}veritas\n", " ".repeat(*indent)));
                let mut source = String::new();
                for line in lines {
                    text.push_str(&format!("{line}\n"));
                    source.push_str(&format!("{line}\n"));
                }
                text.push_str(&format!("{}{fence}\n", " ".repeat(*indent)));
                rules.push(source);
            }
            Segment::Other(m, n, info, lines) => {
                let fence = m.to_string().repeat(*n);
                text.push_str(&format!("{fence}{info}\n"));
                for line in lines {
                    text.push_str(&format!("{line}\n"));
                }
                text.push_str(&format!("{fence}\n"));
            }
            Segment::Quoted(m, n) => {
                // The outer fence is longer than the inner one, or of the other kind.
                let outer = m.to_string().repeat(*n);
                let inner_char = if *m == '`' { '~' } else { '`' };
                let inner = inner_char.to_string().repeat(3);
                let same_kind = "`".repeat(3);
                text.push_str(&format!("{outer}text\n{inner}veritas\nfake(a).\n{inner}\n"));
                if *m == '`' {
                    text.push_str(&format!("{same_kind}veritas\nfake(b).\n{same_kind}\n"));
                }
                text.push_str(&format!("{outer}\n"));
            }
            Segment::IndentedFence => text.push_str("    ```veritas\n    fake(c).\n    ```\n"),
        }
        text.push('\n');
    }
    (text, rules)
}

fn load(
    root: &Path,
    manifest: &Path,
) -> Result<Constitution, veritas_constitution::ConstitutionError> {
    std::fs::write(manifest, generate_manifest(root).unwrap()).unwrap();
    Constitution::load(root, manifest)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 300, failure_persistence: None, ..ProptestConfig::default() })]

    /// Exactly the real rule blocks are extracted, with their text, in order.
    #[test]
    fn blocks_match_the_reference(segments in proptest::collection::vec(segment(), 0..10)) {
        let (text, expected) = render(&segments);
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("tree");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("doc.md"), &text).unwrap();
        let loaded = load(&root, &temp.path().join("MANIFEST"));
        prop_assert!(loaded.is_ok(), "{:?}\n---\n{}", loaded.err(), text);
        let sources: Vec<String> = loaded.unwrap().blocks().iter().map(|b| b.source.clone()).collect();
        prop_assert_eq!(sources, expected, "document:\n{}", text);
    }

    /// Arbitrary markdown never panics the loader; it loads or refuses.
    #[test]
    fn arbitrary_markdown_never_panics(text in "[`~a-z#\\n .()veritas-]{0,300}") {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("tree");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("doc.md"), text).unwrap();
        let _ = load(&root, &temp.path().join("MANIFEST"));
    }

    /// Changing any byte of any file, adding a file or removing one all refuse to load.
    #[test]
    fn every_kind_of_tampering_is_refused(
        contents in proptest::collection::vec("[a-z# \\n]{1,60}", 1..4),
        which in any::<usize>(), at in any::<usize>(), xor in 1u8..=255,
        extra in "[a-z]{1,6}",
    ) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("tree");
        std::fs::create_dir(&root).unwrap();
        for (n, content) in contents.iter().enumerate() {
            std::fs::write(root.join(format!("f{n}.md")), content).unwrap();
        }
        let manifest = temp.path().join("MANIFEST");
        prop_assert!(load(&root, &manifest).is_ok());

        let victim = root.join(format!("f{}.md", which % contents.len()));
        let mut bytes = std::fs::read(&victim).unwrap();
        let index = at % bytes.len();
        bytes[index] ^= xor;
        std::fs::write(&victim, &bytes).unwrap();
        prop_assert!(Constitution::load(&root, &manifest).is_err(), "a changed byte was accepted");
        bytes[index] ^= xor;
        std::fs::write(&victim, &bytes).unwrap();
        prop_assert!(Constitution::load(&root, &manifest).is_ok());

        std::fs::write(root.join(format!("extra-{extra}.md")), "x").unwrap();
        prop_assert!(Constitution::load(&root, &manifest).is_err(), "an unlisted file was accepted");
        std::fs::remove_file(root.join(format!("extra-{extra}.md"))).unwrap();

        std::fs::remove_file(root.join("f0.md")).unwrap();
        prop_assert!(Constitution::load(&root, &manifest).is_err(), "a missing listed file was accepted");
    }

    /// A manifest line that was edited, duplicated or made up is refused too.
    #[test]
    fn a_damaged_manifest_is_refused(garbage in "[0-9a-f ]{0,80}", position in 0usize..3) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("tree");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("a.md"), "# a\n").unwrap();
        let manifest = temp.path().join("MANIFEST");
        let good = generate_manifest(&root).unwrap();
        let damaged = match position {
            0 => garbage.clone(),
            1 => format!("{good}{garbage}\n"),
            _ => format!("{garbage}\n{good}"),
        };
        // Blank lines carry no meaning (sha256sum ignores them), so they are not damage.
        prop_assume!(!garbage.trim().is_empty());
        std::fs::write(&manifest, damaged).unwrap();
        prop_assert!(Constitution::load(&root, &manifest).is_err());
    }
}
