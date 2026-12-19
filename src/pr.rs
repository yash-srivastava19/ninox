use serde_json::Value;

use crate::config::Project;
use crate::run;

pub fn run(project: &Project, _args: &[String]) -> Result<(), String> {
    let mut lines = Vec::new();
    for slug in project.repos() {
        let listed = run::capture(
            "gh",
            &[
                "pr",
                "list",
                "-R",
                &slug,
                "--json",
                "number,title,statusCheckRollup",
            ],
            &project.path,
        )?;
        if !listed.ok {
            return Err(format!(
                "gh failed for {slug}\n{}",
                run::salient(&listed.output)
            ));
        }
        lines.extend(summarize(
            slug.rsplit('/').next().unwrap_or(&slug),
            &listed.output,
        )?);
    }
    println!(
        "{}",
        if lines.is_empty() {
            "no open PRs".to_string()
        } else {
            lines.join("\n")
        }
    );
    Ok(())
}

fn summarize(repo: &str, listed: &str) -> Result<Vec<String>, String> {
    let prs: Vec<Value> =
        serde_json::from_str(listed).map_err(|error| format!("unreadable gh output: {error}"))?;
    Ok(prs
        .iter()
        .map(|pr| {
            format!(
                "{repo} #{} {} {}",
                pr["number"],
                ci_state(&pr["statusCheckRollup"]),
                pr["title"].as_str().unwrap_or_default()
            )
        })
        .collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    Passed,
    Skipped,
    Neutral,
    Pending,
    Cancelled,
    TimedOut,
    Failed,
}

impl CheckState {
    pub fn label(self) -> &'static str {
        match self {
            CheckState::Passed => "passed",
            CheckState::Skipped => "skipped",
            CheckState::Neutral => "neutral",
            CheckState::Pending => "pending",
            CheckState::Cancelled => "cancelled",
            CheckState::TimedOut => "timed out",
            CheckState::Failed => "failed",
        }
    }
}

fn state_of(check: &Value) -> CheckState {
    if let Some(state) = check["state"].as_str() {
        return match state {
            "SUCCESS" => CheckState::Passed,
            "PENDING" | "EXPECTED" => CheckState::Pending,
            _ => CheckState::Failed,
        };
    }
    if check["status"]
        .as_str()
        .is_some_and(|status| status != "COMPLETED")
    {
        return CheckState::Pending;
    }
    match check["conclusion"].as_str() {
        Some("SUCCESS") => CheckState::Passed,
        Some("SKIPPED") => CheckState::Skipped,
        Some("NEUTRAL") => CheckState::Neutral,
        Some("CANCELLED") => CheckState::Cancelled,
        Some("TIMED_OUT") => CheckState::TimedOut,
        _ => CheckState::Failed,
    }
}

pub fn checks(rollup: &Value) -> Vec<(String, CheckState)> {
    let mut latest: Vec<(String, String, String, CheckState)> = Vec::new();
    for check in rollup.as_array().map_or(&[][..], Vec::as_slice) {
        let name = check["name"]
            .as_str()
            .or_else(|| check["context"].as_str())
            .unwrap_or_default()
            .to_string();
        let workflow = check["workflowName"].as_str().unwrap_or_default();
        let started = check["startedAt"].as_str().unwrap_or_default();
        let state = state_of(check);
        let same = |seen: &(String, String, String, CheckState)| {
            !name.is_empty() && seen.0 == name && seen.1 == workflow
        };
        match latest.iter_mut().find(|seen| same(seen)) {
            Some(seen) if started >= seen.2.as_str() => {
                seen.2 = started.to_string();
                seen.3 = state;
            }
            Some(_) => {}
            None => latest.push((
                name.clone(),
                workflow.to_string(),
                started.to_string(),
                state,
            )),
        }
    }
    latest
        .into_iter()
        .map(|(name, _, _, state)| (name, state))
        .collect()
}

pub fn ci_state(rollup: &Value) -> &'static str {
    let checks = checks(rollup);
    let any = |wanted: &[CheckState]| checks.iter().any(|(_, state)| wanted.contains(state));
    if any(&[
        CheckState::Failed,
        CheckState::Cancelled,
        CheckState::TimedOut,
    ]) {
        "fail"
    } else if any(&[CheckState::Pending]) {
        "pending"
    } else if checks.is_empty() {
        "none"
    } else {
        "pass"
    }
}

#[cfg(test)]
mod tests {
    use super::summarize;

    #[test]
    fn one_line_per_pr_with_ci_state() {
        let json = r#"[
            {"number":10,"title":"a","statusCheckRollup":[{"status":"COMPLETED","conclusion":"SUCCESS"}]},
            {"number":11,"title":"b","statusCheckRollup":[{"status":"COMPLETED","conclusion":"FAILURE"}]},
            {"number":12,"title":"c","statusCheckRollup":[{"status":"IN_PROGRESS","conclusion":""}]},
            {"number":13,"title":"d","statusCheckRollup":[]}
        ]"#;
        let lines = summarize("ruru", json).unwrap();
        assert_eq!(
            lines,
            [
                "ruru #10 pass a",
                "ruru #11 fail b",
                "ruru #12 pending c",
                "ruru #13 none d"
            ]
        );
    }
}
