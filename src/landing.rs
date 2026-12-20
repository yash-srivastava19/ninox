use std::fmt;

use serde_json::Value;

use crate::pr::{self, CheckState};

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    Unreadable(&'static str),
    NotOpen(String),
    Draft,
    WrongBase { expected: String, actual: String },
    ChangedHead { reviewed: String, current: String },
    MovedBase { tested: String, current: String },
    MissingCheck(String),
    CheckNotPassing { name: String, state: CheckState },
}

impl fmt::Display for Refusal {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Refusal::Unreadable(what) => {
                write!(out, "refused, PR unreadable: the PR view has no {what}")
            }
            Refusal::NotOpen(state) => write!(out, "refused, not open: the PR is {state}"),
            Refusal::Draft => write!(out, "refused, draft: the PR is a draft"),
            Refusal::WrongBase { expected, actual } => write!(
                out,
                "refused, wrong base: the PR targets {actual}, the project lands on {expected}"
            ),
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

pub fn base_branch(base: &str) -> &str {
    base.split_once('/').map_or(base, |(_, branch)| branch)
}

pub fn wrong_base(view: &Value, base: &str) -> Option<Refusal> {
    let expected = base_branch(base);
    let actual = view["baseRefName"].as_str()?;
    (actual != expected).then(|| Refusal::WrongBase {
        expected: expected.to_string(),
        actual: actual.to_string(),
    })
}

pub struct Landing<'a> {
    pub view: &'a Value,
    pub required: &'a [String],
    pub base: &'a str,
    pub reviewed_head: &'a str,
    pub tested_base: &'a str,
    pub current_base: &'a str,
    pub excused: &'a [usize],
}

pub fn missing_required(rollup: &Value, required: &[String]) -> Vec<String> {
    let seen = pr::checks(rollup);
    required
        .iter()
        .filter(|name| !seen.iter().any(|(seen, _)| seen == *name))
        .cloned()
        .collect()
}

pub fn not_landable(view: &Value) -> Option<Refusal> {
    let Some(state) = view["state"].as_str() else {
        return Some(Refusal::Unreadable("state"));
    };
    if head(view).is_empty() {
        return Some(Refusal::Unreadable("head commit"));
    }
    if view["baseRefName"].as_str().is_none() {
        return Some(Refusal::Unreadable("base branch"));
    }
    if state != "OPEN" {
        return Some(Refusal::NotOpen(state.to_string()));
    }
    match view["isDraft"].as_bool() {
        None => Some(Refusal::Unreadable("draft flag")),
        Some(true) => Some(Refusal::Draft),
        Some(false) => None,
    }
}

pub fn merged_at(view: &Value, reviewed_head: &str, base: &str) -> bool {
    view["state"] == "MERGED"
        && !reviewed_head.is_empty()
        && head(view) == reviewed_head
        && view["baseRefName"] == base_branch(base)
}

pub fn from_our_repository(view: &Value) -> bool {
    view["isCrossRepository"] == false
}

fn head(view: &Value) -> &str {
    view["headRefOid"].as_str().unwrap_or_default()
}

pub fn refusal(landing: &Landing) -> Option<Refusal> {
    let view = landing.view;
    if let Some(refusal) = not_landable(view) {
        return Some(refusal);
    }
    let current_head = head(view);
    if let Some(wrong) = wrong_base(view, landing.base) {
        return Some(wrong);
    }
    if landing.reviewed_head != current_head {
        return Some(Refusal::ChangedHead {
            reviewed: landing.reviewed_head.to_string(),
            current: current_head.to_string(),
        });
    }
    if landing.tested_base.is_empty() || landing.tested_base != landing.current_base {
        return Some(Refusal::MovedBase {
            tested: landing.tested_base.to_string(),
            current: landing.current_base.to_string(),
        });
    }
    let rollup = &view["statusCheckRollup"];
    if let Some(name) = missing_required(rollup, landing.required)
        .into_iter()
        .next()
    {
        return Some(Refusal::MissingCheck(name));
    }
    pr::checks(rollup)
        .into_iter()
        .enumerate()
        .filter(|(index, _)| !landing.excused.contains(index))
        .map(|(_, check)| check)
        .find(|(name, state)| match state {
            CheckState::Passed => false,
            CheckState::Skipped | CheckState::Neutral => landing.required.contains(name),
            _ => true,
        })
        .map(|(name, state)| Refusal::CheckNotPassing { name, state })
}

#[cfg(test)]
mod tests {
    use super::{
        Landing, Refusal, from_our_repository, merged_at, not_landable, refusal, wrong_base,
    };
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

    fn green() -> Vec<Value> {
        vec![
            run("build", "SUCCESS", "2026-01-01T00:00:00Z"),
            run("test", "SUCCESS", "2026-01-01T00:00:00Z"),
        ]
    }

    fn view(checks: Vec<Value>) -> Value {
        json!({"state": "OPEN", "isDraft": false, "baseRefName": "main",
               "headRefOid": "aaa", "statusCheckRollup": checks})
    }

    fn decide_view(view: &Value, required: &[String]) -> Option<Refusal> {
        refusal(&Landing {
            view,
            required,
            base: "origin/main",
            reviewed_head: "aaa",
            tested_base: "bbb",
            current_base: "bbb",
            excused: &[],
        })
    }

    fn decide(checks: Vec<Value>, required: &[String]) -> Option<Refusal> {
        decide_view(&view(checks), required)
    }

    #[test]
    fn all_required_checks_passing_lands() {
        assert_eq!(decide(green(), &required()), None);
    }

    #[test]
    fn a_skipped_extra_check_is_fine() {
        let mut checks = green();
        checks.push(run("draft-release", "SKIPPED", "2026-01-01T00:00:00Z"));
        assert_eq!(decide(checks, &required()), None);
    }

    #[test]
    fn a_missing_required_check_is_refused_by_name() {
        let refused = decide(vec![green()[0].clone()], &required()).unwrap();
        assert_eq!(refused, Refusal::MissingCheck("test".to_string()));
        assert_eq!(refused.to_string(), "refused, missing check: test");
    }

    #[test]
    fn no_checks_at_all_is_refused_when_some_are_required() {
        assert_eq!(
            decide(vec![], &required()),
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
            let checks = vec![
                run("build", "SUCCESS", "2026-01-01T00:00:00Z"),
                run("test", conclusion, "2026-01-01T00:00:00Z"),
            ];
            let refused = decide(checks, &required()).unwrap();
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
            assert!(decide(checks, &required()).is_some());
        }
    }

    #[test]
    fn a_project_without_a_list_still_refuses_failed_and_pending_checks() {
        assert!(decide(vec![run("a", "FAILURE", "2026-01-01T00:00:00Z")], &[]).is_some());
        assert!(decide(vec![run("a", "", "2026-01-01T00:00:00Z")], &[]).is_some());
        assert_eq!(decide(vec![], &[]), None);
    }

    #[test]
    fn a_pass_never_hides_a_failure_or_a_queued_rerun() {
        let cases = [
            (
                "FAILURE",
                "2026-01-01T10:00:00Z",
                "SUCCESS",
                "2026-01-01T10:00:01Z",
            ),
            (
                "SUCCESS",
                "2026-01-01T10:00:00Z",
                "FAILURE",
                "2026-01-01T10:00:01Z",
            ),
            (
                "FAILURE",
                "2026-01-01T10:00:00Z",
                "SUCCESS",
                "2026-01-01T10:00:00Z",
            ),
            (
                "SUCCESS",
                "2026-01-01T10:00:00Z",
                "",
                "0001-01-01T00:00:00Z",
            ),
        ];
        for (first, at, second, then) in cases {
            let mut checks = green();
            checks.push(run("test", first, at));
            checks.push(run("test", second, then));
            assert!(
                decide(checks.clone(), &required()).is_some(),
                "{first} {second}"
            );
            assert!(decide(checks, &[]).is_some(), "{first} {second} unlisted");
        }
    }

    #[test]
    fn a_required_check_passes_only_if_every_entry_with_its_name_passed() {
        let mut checks = green();
        checks.push(run("test", "SKIPPED", "2026-01-01T00:00:00Z"));
        assert!(decide(checks, &required()).is_some());
    }

    #[test]
    fn an_excused_check_hides_no_other_check() {
        let mut checks = vec![
            run("build", "FAILURE", "2026-01-01T00:00:00Z"),
            run("test", "FAILURE", "2026-01-01T00:00:00Z"),
        ];
        let excusing = |checks: &[Value], excused: &[usize]| {
            refusal(&Landing {
                view: &view(checks.to_vec()),
                required: &required(),
                base: "origin/main",
                reviewed_head: "aaa",
                tested_base: "bbb",
                current_base: "bbb",
                excused,
            })
        };
        assert_eq!(excusing(&checks, &[0, 1]), None);
        assert!(excusing(&checks, &[0]).is_some());
        assert_eq!(
            excusing(&checks[..1], &[0]),
            Some(Refusal::MissingCheck("test".to_string()))
        );
        checks.push(run("test", "FAILURE", "2026-01-01T00:00:01Z"));
        assert!(excusing(&checks, &[0, 1]).is_some());
    }

    #[test]
    fn a_changed_head_is_refused_with_both_commits() {
        let mut changed = view(green());
        changed["headRefOid"] = json!("ccc");
        let refused = decide_view(&changed, &required()).unwrap();
        assert_eq!(
            refused.to_string(),
            "refused, changed head: the gates tested aaa, the PR is now at ccc; rerun land"
        );
    }

    #[test]
    fn a_moved_base_is_refused_with_both_commits() {
        let refused = refusal(&Landing {
            view: &view(green()),
            required: &required(),
            base: "origin/main",
            reviewed_head: "aaa",
            tested_base: "bbb",
            current_base: "ddd",
            excused: &[],
        })
        .unwrap();
        assert_eq!(
            refused.to_string(),
            "refused, moved base: the tree was merged onto bbb, the base is now ddd; rerun land"
        );
    }

    #[test]
    fn a_pr_aimed_at_another_branch_is_refused() {
        let mut other = view(green());
        other["baseRefName"] = json!("release");
        let refused = decide_view(&other, &required()).unwrap();
        assert_eq!(
            refused.to_string(),
            "refused, wrong base: the PR targets release, the project lands on main"
        );
        assert!(wrong_base(&other, "origin/main").is_some());
        assert!(wrong_base(&view(green()), "origin/main").is_none());
    }

    #[test]
    fn a_pr_that_is_no_longer_open_is_refused() {
        for state in ["MERGED", "CLOSED"] {
            let mut gone = view(green());
            gone["state"] = json!(state);
            assert_eq!(
                decide_view(&gone, &required()).unwrap().to_string(),
                format!("refused, not open: the PR is {state}")
            );
        }
    }

    #[test]
    fn a_closed_merged_or_draft_pr_is_refused_before_any_check_is_read() {
        let mut pr = view(green());
        pr["statusCheckRollup"] = Value::Null;
        assert_eq!(not_landable(&pr), None);
        for state in ["CLOSED", "MERGED"] {
            pr["state"] = json!(state);
            assert_eq!(not_landable(&pr), Some(Refusal::NotOpen(state.to_string())));
        }
        pr["state"] = json!("OPEN");
        pr["isDraft"] = json!(true);
        assert_eq!(not_landable(&pr), Some(Refusal::Draft));
    }

    #[test]
    fn a_failed_merge_call_counts_as_merged_only_at_the_reviewed_commit() {
        let mut pr = view(green());
        let merged = |pr: &Value, head: &str| merged_at(pr, head, "origin/main");
        assert!(!merged(&pr, "aaa"));
        pr["state"] = json!("CLOSED");
        assert!(!merged(&pr, "aaa"));
        pr["state"] = json!("MERGED");
        assert!(merged(&pr, "aaa"));
        assert!(!merged(&pr, "bbb"));
        assert!(!merged(&pr, ""));
        assert!(!merged(&json!({"state": "MERGED"}), ""));
        pr["baseRefName"] = json!("release");
        assert!(!merged(&pr, "aaa"));
    }

    #[test]
    fn only_a_branch_known_to_be_ours_is_cleaned_up() {
        assert!(from_our_repository(&json!({"isCrossRepository": false})));
        assert!(!from_our_repository(&json!({"isCrossRepository": true})));
        assert!(!from_our_repository(&json!({})));
    }

    #[test]
    fn a_draft_is_refused() {
        let mut draft = view(green());
        draft["isDraft"] = json!(true);
        assert_eq!(
            decide_view(&draft, &required()).unwrap().to_string(),
            "refused, draft: the PR is a draft"
        );
    }

    #[test]
    fn an_empty_or_partial_view_says_it_could_not_be_read() {
        for broken in [
            json!({}),
            json!({"state": "OPEN"}),
            json!({"state": "OPEN", "headRefOid": "", "baseRefName": "main", "isDraft": false}),
            json!({"state": "OPEN", "headRefOid": "aaa", "isDraft": false}),
            json!({"state": "OPEN", "headRefOid": "aaa", "baseRefName": "main"}),
        ] {
            let refused = decide_view(&broken, &[]).unwrap();
            assert!(matches!(refused, Refusal::Unreadable(_)), "{broken}");
            assert!(refused.to_string().starts_with("refused, PR unreadable"));
        }
    }

    #[test]
    fn an_unknown_tested_base_is_refused() {
        let refused = refusal(&Landing {
            view: &view(green()),
            required: &[],
            base: "origin/main",
            reviewed_head: "aaa",
            tested_base: "",
            current_base: "",
            excused: &[],
        });
        assert!(matches!(refused, Some(Refusal::MovedBase { .. })));
    }
}
