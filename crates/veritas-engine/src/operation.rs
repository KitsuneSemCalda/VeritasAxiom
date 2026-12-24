//! The `knowledge` operations as a type.
//!
//! The wire format ([`KnowledgeArgs`]) is one flat object with an `op` name and many optional
//! fields, which is what the MCP schema shows. [`Operation`] is what the server works with: one
//! variant per operation, holding exactly the fields that operation needs, so a handler cannot
//! read a field its operation never checked. Converting is the single place that says what each
//! operation requires; the messages are the ones the handlers used to give.

use rmcp::ErrorData as McpError;

use crate::knowledge::{KnowledgeArgs, need, refuse};

/// A step on one axis, as `step` and `what_if` take it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StepArgs<'a> {
    pub entity: &'a str,
    pub kind: &'a str,
    pub axis: &'a str,
    pub to: &'a str,
    pub rule: &'a str,
    pub evidence: &'a [String],
    pub justification: &'a str,
}

/// One `knowledge` operation with the arguments it requires.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Operation<'a> {
    State {
        entity: &'a str,
    },
    Owed,
    WhatIf(StepArgs<'a>),
    Step(StepArgs<'a>),
    Declare {
        entity: &'a str,
        kind: &'a str,
        statement: Option<&'a str>,
    },
    Justify {
        id: &'a str,
        conclusion: &'a str,
        premises: &'a [String],
        rule: &'a str,
    },
    Conflict {
        id: &'a str,
        a: &'a str,
        b: &'a str,
    },
    Maintain,
    Premises,
    Derive {
        query: &'a str,
    },
    Observe {
        claim: &'a str,
        check: &'a str,
    },
    Calculate {
        claim: &'a str,
        function: &'a str,
        calc_args: &'a [String],
        expect: &'a [String],
    },
    Profiles,
    /// A search for rules over inline examples. Touches nothing.
    Learn {
        dataset: &'a str,
        bias: &'a str,
    },
    /// `assert`, `support`, `challenge` or `explain`: made of the operations above.
    Intent,
}

impl Operation<'_> {
    /// Whether the operation reads what is valid, and so must see the rules as they are now.
    pub(crate) fn needs_revalidation(&self) -> bool {
        matches!(
            self,
            Self::State { .. } | Self::Owed | Self::Maintain | Self::Premises | Self::Derive { .. }
        )
    }
}

fn step<'a>(args: &'a KnowledgeArgs, op: &str) -> Result<StepArgs<'a>, McpError> {
    Ok(StepArgs {
        entity: need(&args.entity, "entity", op)?,
        kind: need(&args.kind, "kind", op)?,
        axis: need(&args.axis, "axis", op)?,
        to: need(&args.to, "to", op)?,
        rule: need(&args.rule, "rule", op)?,
        evidence: &args.evidence,
        justification: need(&args.justification, "justification", op)?,
    })
}

impl<'a> TryFrom<&'a KnowledgeArgs> for Operation<'a> {
    type Error = McpError;

    fn try_from(args: &'a KnowledgeArgs) -> Result<Self, McpError> {
        let op = args.op.as_str();
        Ok(match op {
            "state" => Self::State {
                entity: need(&args.entity, "entity", op)?,
            },
            "owed" => Self::Owed,
            "what_if" => Self::WhatIf(step(args, op)?),
            "step" => Self::Step(step(args, op)?),
            "declare" => Self::Declare {
                entity: need(&args.entity, "entity", op)?,
                kind: need(&args.kind, "kind", op)?,
                statement: args.statement.as_deref(),
            },
            "justify" => Self::Justify {
                id: need(&args.id, "id", op)?,
                conclusion: need(&args.conclusion, "conclusion", op)?,
                premises: &args.premises,
                rule: need(&args.rule, "rule", op)?,
            },
            "conflict" => Self::Conflict {
                id: need(&args.id, "id", op)?,
                a: need(&args.a, "a", op)?,
                b: need(&args.b, "b", op)?,
            },
            "maintain" => Self::Maintain,
            "premises" => Self::Premises,
            "derive" => Self::Derive {
                query: need(&args.query, "query", op)?,
            },
            "observe" => Self::Observe {
                claim: need(&args.entity, "entity", op)?,
                check: need(&args.check, "check", op)?,
            },
            "calculate" => Self::Calculate {
                claim: need(&args.entity, "entity", op)?,
                function: need(&args.function, "function", op)?,
                calc_args: &args.calc_args,
                expect: &args.expect,
            },
            "profiles" => Self::Profiles,
            "learn" => Self::Learn {
                dataset: need(&args.dataset, "dataset", op)?,
                bias: need(&args.bias, "bias", op)?,
            },
            "assert" | "support" | "challenge" | "explain" => Self::Intent,
            other => {
                return Err(refuse(format!(
                    "unknown op {other:?}; use state, owed, what_if, step, declare, justify, \
                     conflict, maintain, premises, derive, observe, calculate, profiles, learn, assert, \
                     support, challenge or explain"
                )));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(op: &str) -> KnowledgeArgs {
        KnowledgeArgs {
            op: op.to_owned(),
            ..KnowledgeArgs::default()
        }
    }

    fn message(result: Result<Operation<'_>, McpError>) -> String {
        result.unwrap_err().message.into_owned()
    }

    /// Each operation names the first thing it lacks, as the handlers used to.
    #[test]
    fn an_operation_without_what_it_needs_says_what() {
        for (op, missing) in [
            ("state", "entity"),
            ("what_if", "entity"),
            ("step", "entity"),
            ("declare", "entity"),
            ("justify", "id"),
            ("conflict", "id"),
            ("derive", "query"),
            ("observe", "entity"),
            ("calculate", "entity"),
            ("learn", "dataset"),
        ] {
            let a = args(op);
            assert_eq!(
                message(Operation::try_from(&a)),
                format!("`{op}` needs `{missing}`")
            );
        }
    }

    #[test]
    fn operations_that_need_nothing_convert() {
        for op in ["owed", "maintain", "premises", "profiles"] {
            assert!(Operation::try_from(&args(op)).is_ok(), "{op}");
        }
        for op in ["assert", "support", "challenge", "explain"] {
            assert!(matches!(
                Operation::try_from(&args(op)),
                Ok(Operation::Intent)
            ));
        }
    }

    #[test]
    fn an_unknown_operation_lists_the_known_ones() {
        let said = message(Operation::try_from(&args("delete_everything")));
        assert!(said.contains("unknown op \"delete_everything\""), "{said}");
        for op in ["state", "step", "derive", "profiles", "explain"] {
            assert!(said.contains(op), "{op}");
        }
        assert!(Operation::try_from(&args("")).is_err());
        assert!(Operation::try_from(&args("STATE")).is_err());
    }

    /// Only the operations that read what is valid ask for the rules to be re-checked first.
    #[test]
    fn only_reading_operations_revalidate() {
        let a = KnowledgeArgs {
            entity: Some("e".into()),
            ..args("state")
        };
        assert!(Operation::try_from(&a).unwrap().needs_revalidation());
        for op in ["owed", "maintain", "premises"] {
            assert!(Operation::try_from(&args(op)).unwrap().needs_revalidation());
        }
        assert!(
            !Operation::try_from(&args("profiles"))
                .unwrap()
                .needs_revalidation()
        );
    }
}
