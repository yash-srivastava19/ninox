use std::fmt;

use serde_json::Value;

use crate::pr::{self, CheckState};

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    ChangedHead { reviewed: String, current: String },
    MovedBase { tested: String, current: String },
    MissingCheck(String),
    CheckNotPassing { name: String, state: CheckState },
}

impl fmt::Display for Refusal {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Refusal::ChangedHead { reviewed, current } => write!(
                out,
                "refused, changed head: the gates tested {}, the PR is now at {}; rerun land",
                short(reviewed),
                short(current)
            ),
            Refusal::MovedBase { tested, current } => write!(
                out,
                "refused, moved base: the tree was merged onto {}, the base is now {}; rerun land",
                short(tested),
                short(current)
            ),
            Refusal::MissingCheck(name) => write!(out, "refused, missing check: {name}"),
            Refusal::CheckNotPassing { name, state } => {
                write!(
                    out,
                    "refused, check not passing: {name} is {}",
                    state.label()
                )
            }
        }
    }
}

fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

pub struct Landing<'a> {
    pub rollup: &'a Value,
    pub required: &'a [String],
    pub reviewed_head: &'a str,
    pub current_head: &'a str,
    pub tested_base: &'a str,
    pub current_base: &'a str,
}

pub fn missing_required(rollup: &Value, required: &[String]) -> Vec<String> {
    let seen = pr::checks(rollup);
    required
        .iter()
        .filter(|name| !seen.iter().any(|(seen, _)| seen == *name))
        .cloned()
        .collect()
}

pub fn refusal(landing: &Landing) -> Option<Refusal> {
    if landing.reviewed_head.is_empty() || landing.reviewed_head != landing.current_head {
        return Some(Refusal::ChangedHead {
            reviewed: landing.reviewed_head.to_string(),
            current: landing.current_head.to_string(),
        });
    }
    if landing.tested_base.is_empty() || landing.tested_base != landing.current_base {
        return Some(Refusal::MovedBase {
            tested: landing.tested_base.to_string(),
            current: landing.current_base.to_string(),
        });
    }
    if let Some(name) = missing_required(landing.rollup, landing.required)
        .into_iter()
        .next()
    {
        return Some(Refusal::MissingCheck(name));
    }
    pr::checks(landing.rollup)
        .into_iter()
        .find(|(name, state)| {
            let required = landing.required.contains(name);
            match state {
                CheckState::Passed => false,
                CheckState::Skipped | CheckState::Neutral => required,
                _ => true,
            }
        })
        .map(|(name, state)| Refusal::CheckNotPassing { name, state })
}

#[cfg(test)]
mod tests {
    use super::{Landing, Refusal, refusal};
    use crate::pr::CheckState;
    use serde_json::{Value, json};

    fn run(name: &str, conclusion: &str, started: &str) -> Value {
        let status = if conclusion.is_empty() {
            "IN_PROGRESS"
        } else {
            "COMPLETED"
        };
        json!({"name": name, "workflowName": "ci", "status": status,
               "conclusion": conclusion, "startedAt": started})
    }

    fn required() -> Vec<String> {
        vec!["build".to_string(), "test".to_string()]
    }

    fn decide(rollup: &Value, required: &[String]) -> Option<Refusal> {
        refusal(&Landing {
            rollup,
            required,
            reviewed_head: "aaa",
            current_head: "aaa",
            tested_base: "bbb",
            current_base: "bbb",
        })
    }

    fn green() -> Vec<Value> {
        vec![
            run("build", "SUCCESS", "2026-01-01T00:00:00Z"),
            run("test", "SUCCESS", "2026-01-01T00:00:00Z"),
        ]
    }

    #[test]
    fn all_required_checks_passing_lands() {
        assert_eq!(decide(&json!(green()), &required()), None);
    }

    #[test]
    fn a_skipped_extra_check_is_fine() {
        let mut checks = green();
        checks.push(run("draft-release", "SKIPPED", "2026-01-01T00:00:00Z"));
        assert_eq!(decide(&json!(checks), &required()), None);
    }

    #[test]
    fn a_missing_required_check_is_refused_by_name() {
        let refused = decide(&json!([green()[0].clone()]), &required()).unwrap();
        assert_eq!(refused, Refusal::MissingCheck("test".to_string()));
        assert_eq!(refused.to_string(), "refused, missing check: test");
    }

    #[test]
    fn no_checks_at_all_is_refused_when_some_are_required() {
        assert_eq!(
            decide(&json!([]), &required()),
            Some(Refusal::MissingCheck("build".to_string()))
        );
    }

    #[test]
    fn a_required_check_that_did_not_pass_is_refused() {
        for (conclusion, state) in [
            ("SKIPPED", CheckState::Skipped),
            ("NEUTRAL", CheckState::Neutral),
            ("", CheckState::Pending),
            ("CANCELLED", CheckState::Cancelled),
            ("TIMED_OUT", CheckState::TimedOut),
            ("FAILURE", CheckState::Failed),
        ] {
            let checks = json!([
                run("build", "SUCCESS", "2026-01-01T00:00:00Z"),
                run("test", conclusion, "2026-01-01T00:00:00Z")
            ]);
            let refused = decide(&checks, &required()).unwrap();
            assert_eq!(
                refused,
                Refusal::CheckNotPassing {
                    name: "test".to_string(),
                    state
                }
            );
            assert!(
                refused
                    .to_string()
                    .starts_with("refused, check not passing: test is ")
            );
        }
    }

    #[test]
    fn an_extra_check_that_failed_or_is_pending_is_refused() {
        for conclusion in ["FAILURE", "", "CANCELLED", "TIMED_OUT"] {
            let mut checks = green();
            checks.push(run("lint", conclusion, "2026-01-01T00:00:00Z"));
            assert!(decide(&json!(checks), &required()).is_some());
        }
    }

    #[test]
    fn a_project_without_a_list_still_refuses_failed_and_pending_checks() {
        let failed = json!([run("a", "FAILURE", "2026-01-01T00:00:00Z")]);
        assert!(decide(&failed, &[]).is_some());
        let pending = json!([run("a", "", "2026-01-01T00:00:00Z")]);
        assert!(decide(&pending, &[]).is_some());
        assert_eq!(decide(&json!([]), &[]), None);
    }

    #[test]
    fn a_rerun_replaces_the_earlier_result() {
        let mut checks = green();
        checks.push(run("test", "FAILURE", "2025-12-31T00:00:00Z"));
        assert_eq!(decide(&json!(checks), &required()), None);
        let mut checks = green();
        checks.push(run("test", "FAILURE", "2026-01-02T00:00:00Z"));
        assert!(decide(&json!(checks), &required()).is_some());
    }

    #[test]
    fn a_changed_head_is_refused_with_both_commits() {
        let refused = refusal(&Landing {
            rollup: &json!(green()),
            required: &required(),
            reviewed_head: "aaa",
            current_head: "ccc",
            tested_base: "bbb",
            current_base: "bbb",
        })
        .unwrap();
        assert_eq!(
            refused.to_string(),
            "refused, changed head: the gates tested aaa, the PR is now at ccc; rerun land"
        );
    }

    #[test]
    fn a_moved_base_is_refused_with_both_commits() {
        let refused = refusal(&Landing {
            rollup: &json!(green()),
            required: &required(),
            reviewed_head: "aaa",
            current_head: "aaa",
            tested_base: "bbb",
            current_base: "ddd",
        })
        .unwrap();
        assert_eq!(
            refused.to_string(),
            "refused, moved base: the tree was merged onto bbb, the base is now ddd; rerun land"
        );
    }

    #[test]
    fn an_unreadable_head_or_base_is_refused() {
        let rollup = json!(green());
        let landing = |head: &'static str, base: &'static str| Landing {
            rollup: &rollup,
            required: &[],
            reviewed_head: head,
            current_head: head,
            tested_base: base,
            current_base: base,
        };
        assert!(matches!(
            refusal(&landing("", "b")),
            Some(Refusal::ChangedHead { .. })
        ));
        assert!(matches!(
            refusal(&landing("a", "")),
            Some(Refusal::MovedBase { .. })
        ));
    }
}
