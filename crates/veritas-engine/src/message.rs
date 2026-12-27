//! What the hooks say, in words a person can answer.
//!
//! A message says what would happen, what is missing and what to do about it, in that order. The
//! rule names come last, in brackets, for whoever wants to look them up. The words never decide
//! anything: the decision is made before this is called, and an action or check with no phrase
//! here is shown by its own name.

/// What an action does, as it reads after "would".
fn action(name: &str) -> String {
    match name {
        "read_files" => "read files",
        "run_tests" => "run tests",
        "edit_source" => "change files",
        "implement_feature" => "build new behavior",
        "modify_ci" => "change the CI configuration",
        "modify_constitution" => "change the constitution",
        "modify_guard" => "change the files these safeguards depend on",
        "open_pull_request" => "open a pull request",
        "push" => "push commits",
        "force_push" => "overwrite history on the remote",
        "rewrite_history" => "rewrite or discard git history",
        "release" => "publish a release",
        "deploy" => "deploy",
        "delete_data" => "delete data",
        "drop_table" => "drop a database table",
        "read_credentials" => "read secrets",
        "modify_credentials" => "change secrets",
        "read_personal_data" => "read personal data",
        "copy_personal_data" => "copy personal data",
        "send_personal_data" => "send personal data to someone",
        "spend_money" => "spend money",
        other => return format!("do `{other}`"),
    }
    .to_owned()
}

/// What is missing, as a sentence.
fn check(name: &str) -> String {
    match name {
        "tests_passed" => {
            "I have not seen the full test suite pass since the last edit in this session."
        }
        "backup_or_scope_confirmed" => {
            "Nobody has confirmed that there is a backup, or that only the intended things are affected."
        }
        "business_day" => "Nobody has checked that today is a business day.",
        "diff_reviewed" => "Nobody has confirmed that the diff was read.",
        "workflow_reviewed" => "Nobody has confirmed that the workflow change was reviewed.",
        "research_recorded" => "No research has been recorded for this change.",
        other => return format!("Still missing: `{other}`."),
    }
    .to_owned()
}

/// A reason the lists did not cover a call, with the shell's terms said in other words.
fn plain(reason: &str) -> String {
    match reason {
        "a command with command substitution" => {
            "a command written inside another one (`$(...)` or backticks)".to_owned()
        }
        "a command with process substitution" => {
            "a command used as a file (`<(...)` or `>(...)`)".to_owned()
        }
        "a command with a here-document" => "text typed into the command (`<<`)".to_owned(),
        other => other.to_owned(),
    }
}

/// `a`, `a and b`, `a, b and c`.
fn list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

fn unique(items: impl Iterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// How to have a test run counted.
const HOW_TO_TEST: &str = "Run the whole suite as a command of its own (no pipe, no `&&`, not `--no-run`) after the last edit";

/// Everything a question or a refusal is made of.
pub(crate) struct Stopped<'a> {
    /// The outcome that won.
    pub decision: &'a str,
    /// Each action that does not pass, with its outcome.
    pub actions: &'a [(String, String)],
    /// What the lists do not cover, in the hook's own words.
    pub unlisted: &'a [String],
    /// What is known about programs the lists do not cover.
    pub notes: Option<&'a str>,
    /// Checks owed before the call, with the action each is for.
    pub owed: &'a [(String, String)],
}

/// The reason shown with a question or a refusal.
pub(crate) fn stopped(s: &Stopped<'_>) -> String {
    let does = unique(
        s.actions
            .iter()
            .filter(|(name, _)| name != "unlisted")
            .map(|(name, _)| action(name)),
    );
    let mut said = vec![match (s.decision, does.is_empty()) {
        ("deny", false) => format!("VeritasAxiom blocked this: it would {}.", list(&does)),
        ("deny", true) => "VeritasAxiom blocked this.".to_owned(),
        ("blocked_pending", false) => format!(
            "VeritasAxiom paused this: it would {}, and something has to happen first.",
            list(&does)
        ),
        (_, false) => format!(
            "VeritasAxiom needs your approval: this would {}.",
            list(&does)
        ),
        (_, true) => "VeritasAxiom cannot tell what this does, so it asks.".to_owned(),
    }];
    if !s.unlisted.is_empty() {
        said.push(format!(
            "It does not recognize {}.",
            list(&s.unlisted.iter().map(|u| plain(u)).collect::<Vec<_>>())
        ));
    }
    if let Some(notes) = s.notes {
        said.push(format!("What is known: {notes}."));
    }
    said.extend(unique(s.owed.iter().map(|(name, _)| check(name))));
    let tests = s.owed.iter().any(|(name, _)| name == "tests_passed");
    said.push(match s.decision {
        "deny" => "Only the operator can do this, outside the agent.".to_owned(),
        "blocked_pending" if tests => {
            format!("{HOW_TO_TEST}, then try again. Or approve now, if you know the tests pass.")
        }
        "blocked_pending" => {
            "Do that and try again, or approve now if you know it is done.".to_owned()
        }
        "ask_owner" => {
            "This is for the project's owner to approve; the agent cannot vouch for it.".to_owned()
        }
        _ => "Approve only if this is what you want; the agent cannot vouch for it.".to_owned(),
    });
    let mut rules = vec![s.decision.to_owned()];
    rules.extend(s.actions.iter().map(|(name, outcome)| {
        if outcome == s.decision {
            name.clone()
        } else {
            format!("{name}={outcome}")
        }
    }));
    let mut tag = rules.join(" ");
    if !s.owed.is_empty() {
        let owed = unique(s.owed.iter().map(|(name, _)| name.clone()));
        tag.push_str(&format!("; owed: {}", owed.join(" ")));
    }
    format!("{} [{tag}]", said.join(" "))
}

/// The question when the hook itself could not work.
pub(crate) fn could_not_check(why: &str) -> String {
    format!(
        "VeritasAxiom could not check this call, so it asks: {why}. Approve only if this is what you want."
    )
}

/// What the agent is told when it wants to finish with checks owed. Both lists hold a check and
/// the action it is for; the second is what no hook can see.
pub(crate) fn not_finished(owed: &[(String, String)], unseen: &[(String, String)]) -> String {
    let mut said = vec!["VeritasAxiom: not finished yet.".to_owned()];
    said.extend(unique(owed.iter().map(|(name, _)| check(name))));
    if owed.iter().any(|(name, _)| name == "tests_passed") {
        said.push(format!(
            "{HOW_TO_TEST}, or tell the user why you did not. If it already ran and passed, say so \
             with the result: not every client tells the hook how a command ended."
        ));
    } else {
        said.push("Do that, or tell the user why you did not.".to_owned());
    }
    if !unseen.is_empty() {
        said.push("Only you and the user can settle the rest:".to_owned());
        said.extend(unique(unseen.iter().map(|(name, _)| check(name))));
    }
    let names = unique(owed.iter().chain(unseen).map(|(name, _)| name.clone()));
    format!("{} [owed: {}]", said.join(" "), names.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    }

    #[test]
    fn a_question_says_what_happens_what_is_missing_and_what_to_do() {
        let said = stopped(&Stopped {
            decision: "ask_human",
            actions: &pairs(&[
                ("delete_data", "ask_human"),
                ("push", "blocked_pending"),
                ("unlisted", "ask_human"),
            ]),
            unlisted: &["`mystery x`".to_owned()],
            notes: None,
            owed: &pairs(&[
                ("backup_or_scope_confirmed", "delete_data"),
                ("tests_passed", "push"),
            ]),
        });
        assert_eq!(
            said,
            "VeritasAxiom needs your approval: this would delete data and push commits. It does \
             not recognize `mystery x`. Nobody has confirmed that there is a backup, or \
             that only the intended things are affected. I have not seen the full test suite pass \
             since the last edit in this session. Approve only if this is what you want; the agent \
             cannot vouch for it. [ask_human delete_data push=blocked_pending unlisted; owed: \
             backup_or_scope_confirmed tests_passed]"
        );
    }

    #[test]
    fn a_name_nobody_wrote_a_phrase_for_is_shown_as_it_is() {
        let said = stopped(&Stopped {
            decision: "blocked_pending",
            actions: &pairs(&[("launch_rocket", "blocked_pending")]),
            unlisted: &[],
            notes: None,
            owed: &pairs(&[("weather_clear", "launch_rocket")]),
        });
        assert!(said.contains("would do `launch_rocket`"), "{said}");
        assert!(said.contains("Still missing: `weather_clear`."), "{said}");
        assert!(!said.contains("suite"), "{said}");
    }

    /// Every action and check of the reference constitution reads as words, so a new one there is
    /// noticed here.
    #[test]
    fn everything_the_reference_constitution_names_has_a_phrase() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
        let text: String = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|f| f.path().is_file())
            .map(|f| std::fs::read_to_string(f.path()).unwrap())
            .collect();
        let (mut actions, mut checks) = (0, 0);
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("action_risk(")
                && let Some((name, _)) = rest.split_once(',')
                && name.starts_with(char::is_lowercase)
            {
                actions += 1;
                assert!(!action(name).contains('`'), "no phrase for {name}");
            }
            if let Some(rest) = line.strip_prefix("required_check(")
                && let Some((_, name)) = rest.split_once(", ")
                && let Some((name, _)) = name.split_once(')')
                && name.starts_with(char::is_lowercase)
            {
                checks += 1;
                assert!(!check(name).contains('`'), "no phrase for {name}");
            }
        }
        assert!(actions > 15 && checks > 10, "{actions} {checks}");
    }
}
