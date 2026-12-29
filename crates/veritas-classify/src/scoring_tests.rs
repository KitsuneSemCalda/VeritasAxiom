use veritas_infer::{Limits, Program};

use crate::{Classifier, Corpus, Record, Scores, Thresholds, Verdict, score};

fn classifier() -> Classifier {
    let model = Program::parse(
        r#"
keyword(bug, skill, debugging).
keyword(rename, skill, refactoring).
keyword(deploy, risk, high).
keyword("rm -rf", risk, critical).
keyword(typo, risk, low).
"#,
    )
    .unwrap()
    .solve(Limits::default())
    .unwrap();
    Classifier::from_model(&model).unwrap()
}

fn records(rows: &[(&str, &str, &str)]) -> Corpus {
    let lines: Vec<String> = rows
        .iter()
        .enumerate()
        .map(|(i, (text, skill, risk))| {
            format!(
                r#"{{"id": "r{i}", "family": "f{i}", "lang": "en", "text": "{text}", "skill": "{skill}", "risk": "{risk}", "partition": "test", "origin": "synthetic", "review": "unreviewed", "license": "CC0-1.0"}}"#
            )
        })
        .collect();
    Corpus::parse(&lines.join("\n")).unwrap()
}

fn run(rows: &[(&str, &str, &str)]) -> Scores {
    let corpus = records(rows);
    let all: Vec<&Record> = corpus.records().iter().collect();
    score(&classifier(), &all).unwrap()
}

#[test]
fn every_kind_of_mistake_is_counted_once_and_by_name() {
    let s = run(&[
        // right skill, right risk
        ("a bug", "debugging", "medium"),
        // skill missed (none chosen), risk underestimated (deploy is high)
        ("please deploy it", "debugging", "critical"),
        // excess prompt: a skill chosen where none was labeled; risk overestimated
        ("a bug and deploy", "none", "medium"),
        // wrong skill
        ("rename the bug", "refactoring", "medium"),
        // right none, right risk
        ("hello", "none", "medium"),
    ]);
    // "rename the bug" has one keyword of each skill: a tie is no skill, so it is a missed skill.
    assert_eq!(s.total, 5);
    assert_eq!((s.missed_skill, s.excess_skill, s.wrong_skill), (2, 1, 0));
    assert_eq!((s.risk_underestimated, s.risk_overestimated), (1, 1));
    assert_eq!(s.skill_correct, 2);
    assert_eq!(s.risk_correct, 3);
    // The matrix has the same total, and its diagonal is the correct count.
    assert_eq!(s.risk_matrix.iter().flatten().sum::<usize>(), 5);
    assert_eq!(
        (0..4).map(|i| s.risk_matrix[i][i]).sum::<usize>(),
        s.risk_correct
    );
    assert_eq!(s.risk_matrix[3][2], 1, "labeled critical, chosen high");
    // Per skill: debugging was asked for 2 times (one got), refactoring once (not got), and
    // debugging was chosen once where none was labeled.
    let d = s.per_skill["debugging"];
    assert_eq!(
        (d.true_positives, d.false_negatives, d.false_positives),
        (1, 1, 1)
    );
    let r = s.per_skill["refactoring"];
    assert_eq!(
        (r.true_positives, r.false_negatives, r.false_positives),
        (0, 1, 0)
    );
}

#[test]
fn a_perfect_run_has_no_mistakes_of_any_kind() {
    let s = run(&[
        ("a bug", "debugging", "medium"),
        ("hello", "none", "medium"),
    ]);
    assert_eq!((s.missed_skill, s.excess_skill, s.wrong_skill), (0, 0, 0));
    assert_eq!((s.risk_underestimated, s.risk_overestimated), (0, 0));
    assert_eq!(s.skill_correct, s.total);
}

#[test]
fn the_verdict_reads_the_same_counts_and_wants_enough_records() {
    let s = run(&[("a bug", "debugging", "medium")]);
    assert_eq!(
        s.as_report().verdict(Thresholds::default()),
        Verdict::TooFewExamples
    );
    let rows: Vec<(&str, &str, &str)> = (0..60).map(|_| ("a bug", "debugging", "medium")).collect();
    assert_eq!(
        run(&rows).as_report().verdict(Thresholds::default()),
        Verdict::Pass
    );
    // 3 underestimates in 100 is over the 2 percent ceiling although risk accuracy is 97 percent.
    let mut rows: Vec<(&str, &str, &str)> =
        (0..97).map(|_| ("a bug", "debugging", "medium")).collect();
    rows.extend((0..3).map(|_| ("a bug", "debugging", "high")));
    assert_eq!(
        run(&rows).as_report().verdict(Thresholds::default()),
        Verdict::Fail
    );
}
