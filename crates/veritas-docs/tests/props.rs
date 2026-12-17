//! Property tests for the untrusted-input edges of `veritas-docs`: YAML frontmatter and confined
//! writes.

use std::path::Path;

use proptest::prelude::*;
use veritas_docs::{frontmatter_yaml, write_confined};

fn config() -> ProptestConfig {
    ProptestConfig {
        cases: 300,
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn yaml_never_panics_on_arbitrary_text(text in "\\PC{0,300}") {
        let _ = frontmatter_yaml::parse(&text);
    }

    #[test]
    fn yaml_never_panics_on_structured_junk(text in "[a-z0-9&*!:\\[\\]{}\\-,#|> \\n\"'~?]{0,200}") {
        let _ = frontmatter_yaml::parse(&text);
    }

    /// Whatever path is asked for, the write ends inside the root or fails; nothing appears
    /// next to the root.
    #[test]
    fn confined_writes_never_leave_the_root(parts in proptest::collection::vec(
        prop_oneof![
            Just("a".to_owned()), Just("b".to_owned()), Just("..".to_owned()), Just(".".to_owned()),
            Just(String::new()), Just("/".to_owned()), Just("\\".to_owned()), Just("C:".to_owned()),
            Just("a\0b".to_owned()), "[a-z]{1,4}",
        ], 1..6)
    ) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        std::fs::create_dir(&root).unwrap();
        let relative = parts.join("/");
        let result = write_confined(&root, Path::new(&relative), b"data");
        let outside: Vec<_> = std::fs::read_dir(temp.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        prop_assert_eq!(outside, ["root"], "something was created next to the root for {:?}", relative);
        if result.is_ok() {
            // Normalize by components, as `write_confined` does: a trailing separator is not part of
            // the file name (and `canonicalize` rejects it after a file on Windows).
            let written = root.join(Path::new(&relative).components().collect::<std::path::PathBuf>());
            let canonical = written.canonicalize().unwrap();
            prop_assert!(canonical.starts_with(root.canonicalize().unwrap()), "{canonical:?} escaped");
        }
    }
}

// Each case parses a few hundred thousand nodes (that is the bound being tested), so fewer cases.
proptest! {
    #![proptest_config(ProptestConfig { cases: 40, ..config() })]

    /// Deep nesting and alias expansion stay bounded: they are refused or parsed, quickly.
    #[test]
    fn yaml_bombs_are_refused_not_expanded(depth in 1usize..400, fan in 1usize..12) {
        let nested = format!("{}1{}", "[".repeat(depth), "]".repeat(depth));
        let _ = frontmatter_yaml::parse(&nested);
        let mut bomb = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x]\n");
        for n in 1..fan.max(2) * 3 {
            let prev = n - 1;
            bomb.push_str(&format!("a{n}: &a{n} [{}]\n", vec![format!("*a{prev}"); 9].join(", ")));
        }
        let start = std::time::Instant::now();
        let _ = frontmatter_yaml::parse(&bomb);
        prop_assert!(start.elapsed().as_secs() < 5, "alias expansion was not bounded");
    }
}

#[cfg(unix)]
proptest! {
    #![proptest_config(config())]

    /// A link anywhere along the path is refused, wherever it points.
    #[test]
    fn links_on_the_path_are_never_followed(depth in 0usize..3, link_at in 0usize..3, file in "[a-z]{1,4}") {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir(&outside).unwrap();
        let mut path = Path::new("d0").to_path_buf();
        for n in 1..=depth { path.push(format!("d{n}")); }
        let link_at = link_at.min(depth);
        // Build the directories above the link, then put a link in the chosen position.
        let mut current = root.clone();
        for n in 0..=depth {
            let next = current.join(format!("d{n}"));
            if n == link_at {
                symlink(&outside, &next).unwrap();
                break;
            }
            std::fs::create_dir(&next).unwrap();
            current = next;
        }
        let result = write_confined(&root, &path.join(&file), b"data");
        prop_assert!(result.is_err());
        prop_assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "a write went through the link");
    }
}
