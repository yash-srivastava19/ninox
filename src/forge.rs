use crate::config::Project;
use crate::run;
use serde_json::Value;

pub fn pr_url(project: &Project, branch: &str) -> Result<Option<String>, String> {
    let view = run::capture(
        "gh",
        &["pr", "view", branch, "--json", "url", "--jq", ".url"],
        &project.path,
    )?;
    Ok(existing_pr_url(view.ok, &view.output).map(str::to_string))
}

pub fn create_pr(project: &Project, title: &str, body: &str) -> Result<String, String> {
    let created = run::capture(
        "gh",
        &["pr", "create", "--title", title, "--body", body],
        &project.path,
    )?;
    if !created.ok {
        return Err(format!("pr create failed\n{}", created.output));
    }
    Ok(created
        .output
        .lines()
        .last()
        .unwrap_or_default()
        .to_string())
}

pub fn edit_body(project: &Project, url: &str, body: &str) -> Result<(), String> {
    let edited = run::capture("gh", &["pr", "edit", url, "--body", body], &project.path)?;
    if edited.ok {
        Ok(())
    } else {
        Err(format!(
            "pushed, but the PR text wasn't updated\n{}",
            edited.output
        ))
    }
}

pub fn view_pr(project: &Project, number: u32) -> Result<Value, String> {
    let viewed = run::capture(
        "gh",
        &[
            "pr",
            "view",
            &number.to_string(),
            "-R",
            &project.github,
            "--json",
            "number,title,state,isDraft,isCrossRepository,baseRefName,headRefName,headRefOid,body,additions,deletions,files,statusCheckRollup",
        ],
        &project.path,
    )?;
    if !viewed.ok {
        let reason = run::salient(&viewed.output);
        return Err(format!(
            "gh could not read PR {number}: {}",
            reason.lines().next().unwrap_or("no reason given")
        ));
    }
    serde_json::from_str(&viewed.output).map_err(|error| format!("unreadable gh output: {error}"))
}

pub const STUCK_AFTER_SECS: u64 = 15 * 60;

pub fn stuck_run_ids(rollup: &Value, now: u64, limit: u64) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for check in rollup.as_array().map_or(&[][..], Vec::as_slice) {
        let running = check["status"]
            .as_str()
            .is_some_and(|status| status != "COMPLETED");
        let started = check["startedAt"].as_str().and_then(epoch_seconds);
        let run = check["detailsUrl"]
            .as_str()
            .and_then(|url| url.split("/actions/runs/").nth(1))
            .and_then(|rest| rest.split('/').next())
            .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()));
        if let (true, Some(started), Some(run)) = (running, started, run)
            && now.saturating_sub(started) > limit
            && !ids.iter().any(|id| id == run)
        {
            ids.push(run.to_string());
        }
    }
    ids
}

fn epoch_seconds(stamp: &str) -> Option<u64> {
    let (date, time) = stamp.strip_suffix('Z')?.split_once('T')?;
    let mut date = date.split('-').map(|part| part.parse::<i64>());
    let (year, month, day) = (date.next()?.ok()?, date.next()?.ok()?, date.next()?.ok()?);
    let mut time = time.split(':').map(|part| part.parse::<i64>());
    let (hour, minute, second) = (time.next()?.ok()?, time.next()?.ok()?, time.next()?.ok()?);
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    u64::try_from(days * 86_400 + hour * 3_600 + minute * 60 + second).ok()
}

pub fn rerun(project: &Project, run_id: &str) -> Result<(), String> {
    let rerun = run::capture(
        "gh",
        &["run", "rerun", run_id, "-R", &project.github],
        &project.path,
    )?;
    if rerun.ok {
        Ok(())
    } else {
        Err(format!(
            "gh could not rerun {run_id}: {}",
            run::salient(&rerun.output)
                .lines()
                .next()
                .unwrap_or("no reason given")
        ))
    }
}

pub fn check_runs(project: &Project, commit: &str) -> Result<Vec<Value>, String> {
    let listed = api(
        project,
        &format!("commits/{commit}/check-runs?filter=all&per_page=100"),
    )?;
    let runs = listed["check_runs"].as_array().cloned().unwrap_or_default();
    if listed["total_count"].as_u64() == Some(runs.len() as u64) {
        Ok(runs)
    } else {
        Err(format!("gh listed only some checks of {commit}"))
    }
}

pub fn job(project: &Project, id: &str) -> Result<Value, String> {
    api(project, &format!("actions/jobs/{id}"))
}

pub fn annotations(project: &Project, id: &str) -> Result<Value, String> {
    api(
        project,
        &format!("check-runs/{id}/annotations?per_page=100"),
    )
}

fn api(project: &Project, path: &str) -> Result<Value, String> {
    let endpoint = format!("repos/{}/{path}", project.github);
    let read = run::capture("gh", &["api", &endpoint], &project.path)?;
    if !read.ok {
        return Err(format!(
            "gh could not read {path}: {}",
            run::salient(&read.output)
                .lines()
                .next()
                .unwrap_or("no reason given")
        ));
    }
    serde_json::from_str(&read.output).map_err(|error| format!("unreadable gh output: {error}"))
}

pub fn commits_after(project: &Project, base: &str, head: &str) -> Result<u32, String> {
    let endpoint = format!("repos/{}/compare/{base}...{head}", project.github);
    let compared = run::capture(
        "gh",
        &["api", &endpoint, "--jq", ".ahead_by"],
        &project.path,
    )?;
    if !compared.ok {
        return Err(format!(
            "gh compare failed\n{}",
            run::salient(&compared.output)
        ));
    }
    compared
        .output
        .trim()
        .parse()
        .map_err(|_| format!("unreadable commit count `{}`", compared.output.trim()))
}

pub fn squash_merge(
    project: &Project,
    number: u32,
    subject: &str,
    head: &str,
) -> Result<(), String> {
    let merged = run::capture(
        "gh",
        &[
            "pr",
            "merge",
            &number.to_string(),
            "-R",
            &project.github,
            "--squash",
            "--subject",
            subject,
            "--match-head-commit",
            head,
        ],
        &project.path,
    )?;
    if merged.ok {
        Ok(())
    } else {
        Err(format!(
            "gh could not merge PR {number}\n{}",
            run::salient(&merged.output)
        ))
    }
}

pub struct MergedBranch {
    pub name: String,
    pub head: String,
}

pub fn merged_branches(project: &Project) -> Result<Vec<MergedBranch>, String> {
    let listed = run::capture(
        "gh",
        &[
            "pr",
            "list",
            "-R",
            &project.github,
            "--state",
            "merged",
            "--limit",
            "1000",
            "--json",
            "headRefName,headRefOid",
        ],
        &project.path,
    )?;
    if !listed.ok {
        return Err(format!("gh failed\n{}", run::salient(&listed.output)));
    }
    let prs: Vec<Value> = serde_json::from_str(&listed.output)
        .map_err(|error| format!("unreadable gh output: {error}"))?;
    Ok(prs
        .iter()
        .map(|pr| MergedBranch {
            name: pr["headRefName"].as_str().unwrap_or_default().to_string(),
            head: pr["headRefOid"].as_str().unwrap_or_default().to_string(),
        })
        .collect())
}

fn existing_pr_url(view_ok: bool, output: &str) -> Option<&str> {
    let url = output.lines().last()?.trim();
    (view_ok && !url.is_empty()).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::{epoch_seconds, existing_pr_url, stuck_run_ids};
    use serde_json::json;

    #[test]
    fn an_existing_pr_is_reported_by_its_url() {
        let url = "https://github.com/o/r/pull/7";
        assert_eq!(existing_pr_url(true, &format!("{url}\n")), Some(url));
    }

    #[test]
    fn no_pr_means_create_one() {
        assert_eq!(existing_pr_url(false, "no pull requests found"), None);
        assert_eq!(existing_pr_url(true, ""), None);
    }

    #[test]
    fn parses_a_github_timestamp() {
        assert_eq!(epoch_seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(epoch_seconds("2026-11-26T04:30:15Z"), Some(1_795_667_415));
        assert_eq!(epoch_seconds("not a time"), None);
    }

    #[test]
    fn only_checks_running_longer_than_the_limit_are_stuck() {
        let now = epoch_seconds("2026-11-26T05:00:00Z").unwrap();
        let rollup = json!([
            {"status": "IN_PROGRESS", "startedAt": "2026-11-26T04:30:00Z",
             "detailsUrl": "https://github.com/o/r/actions/runs/111/job/1"},
            {"status": "IN_PROGRESS", "startedAt": "2026-11-26T04:30:00Z",
             "detailsUrl": "https://github.com/o/r/actions/runs/111/job/2"},
            {"status": "IN_PROGRESS", "startedAt": "2026-11-26T04:50:00Z",
             "detailsUrl": "https://github.com/o/r/actions/runs/222/job/3"},
            {"status": "COMPLETED", "startedAt": "2026-11-26T04:00:00Z",
             "detailsUrl": "https://github.com/o/r/actions/runs/333/job/4"},
            {"status": "IN_PROGRESS", "startedAt": "2026-11-26T04:00:00Z",
             "detailsUrl": "https://ci.example.com/build/5"}
        ]);
        assert_eq!(stuck_run_ids(&rollup, now, 900), ["111"]);
    }
}
