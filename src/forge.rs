use crate::config::Project;
use crate::run;
use serde_json::{Value, json};

const PAGE: usize = 100;
const MAX_PAGES: usize = 30;
const MERGED_PAGES: usize = 10;

pub fn pr_url(project: &Project, branch: &str) -> Result<Option<String>, String> {
    let owner = project.github.split('/').next().unwrap_or_default();
    let listed = api(
        &project.github,
        project,
        &format!("pulls?state=open&head={owner}:{branch}"),
    )?;
    Ok(first_url(&listed))
}

pub fn create_pr(
    project: &Project,
    branch: &str,
    title: &str,
    body: &str,
) -> Result<String, String> {
    let created = send(
        project,
        "POST",
        "pulls",
        &[
            ("title", title),
            ("head", branch),
            ("base", project.base_branch()),
            ("body", body),
        ],
    )
    .map_err(|error| format!("pr create failed\n{error}"))?;
    created["html_url"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "the PR was created, but GitHub sent no link".to_string())
}

pub fn edit_body(project: &Project, url: &str, body: &str) -> Result<(), String> {
    let number = url.rsplit('/').next().unwrap_or_default();
    send(
        project,
        "PATCH",
        &format!("pulls/{number}"),
        &[("body", body)],
    )
    .map(|_| ())
    .map_err(|error| format!("pushed, but the PR text wasn't updated\n{error}"))
}

pub fn view_pr(project: &Project, number: u32) -> Result<Value, String> {
    let slug = &project.github;
    let pull = api(slug, project, &format!("pulls/{number}"))?;
    let files = pages(slug, project, &format!("pulls/{number}/files?"), MAX_PAGES)?;
    let head = pull["head"]["sha"].as_str().unwrap_or_default();
    Ok(view(&pull, &files, rollup(slug, project, head)?))
}

pub fn open_prs(project: &Project, slug: &str) -> Result<Vec<Value>, String> {
    pages(slug, project, "pulls?state=open&", MAX_PAGES)?
        .iter()
        .map(|pull| {
            let head = pull["head"]["sha"].as_str().unwrap_or_default();
            Ok(view(pull, &[], rollup(slug, project, head)?))
        })
        .collect()
}

fn view(pull: &Value, files: &[Value], rollup: Value) -> Value {
    let state = if pull["merged_at"].is_string() {
        json!("MERGED")
    } else {
        upper(&pull["state"])
    };
    let cross = match (
        pull["head"]["repo"]["full_name"].as_str(),
        pull["base"]["repo"]["full_name"].as_str(),
    ) {
        (Some(head), Some(base)) => json!(head != base),
        _ => Value::Null,
    };
    let files: Vec<Value> = files
        .iter()
        .map(|file| json!({"path": file["filename"]}))
        .collect();
    json!({
        "number": pull["number"],
        "title": pull["title"],
        "state": state,
        "isDraft": pull["draft"],
        "isCrossRepository": cross,
        "baseRefName": pull["base"]["ref"],
        "headRefName": pull["head"]["ref"],
        "headRefOid": pull["head"]["sha"],
        "body": pull["body"],
        "additions": pull["additions"],
        "deletions": pull["deletions"],
        "files": files,
        "statusCheckRollup": rollup,
    })
}

fn rollup(slug: &str, project: &Project, commit: &str) -> Result<Value, String> {
    if commit.is_empty() {
        return Err("refused, PR unreadable: the PR has no head commit".to_string());
    }
    let runs = all_check_runs(slug, project, commit, "latest")?;
    let combined = api(
        slug,
        project,
        &format!("commits/{commit}/status?per_page=100"),
    )?;
    let statuses = combined["statuses"].as_array().cloned().unwrap_or_default();
    if combined["total_count"].as_u64() != Some(statuses.len() as u64) {
        return Err(format!("gh listed only some statuses of {commit}"));
    }
    Ok(rollup_of(&runs, &statuses))
}

fn rollup_of(runs: &[Value], statuses: &[Value]) -> Value {
    let runs = runs.iter().map(|run| {
        json!({
            "__typename": "CheckRun",
            "name": run["name"],
            "status": upper(&run["status"]),
            "conclusion": upper(&run["conclusion"]),
            "startedAt": run["started_at"],
            "detailsUrl": run["details_url"],
        })
    });
    let statuses = statuses.iter().map(|status| {
        json!({
            "__typename": "StatusContext",
            "context": status["context"],
            "state": upper(&status["state"]),
        })
    });
    runs.chain(statuses).collect()
}

fn upper(value: &Value) -> Value {
    value
        .as_str()
        .map_or(Value::Null, |text| json!(text.to_uppercase()))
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
    send(
        project,
        "POST",
        &format!("actions/runs/{run_id}/rerun"),
        &[],
    )
    .map(|_| ())
    .map_err(|error| format!("gh could not rerun {run_id}: {error}"))
}

pub fn check_runs(project: &Project, commit: &str) -> Result<Vec<Value>, String> {
    all_check_runs(&project.github, project, commit, "all")
}

fn all_check_runs(
    slug: &str,
    project: &Project,
    commit: &str,
    filter: &str,
) -> Result<Vec<Value>, String> {
    let listed = api(
        slug,
        project,
        &format!("commits/{commit}/check-runs?filter={filter}&per_page=100"),
    )?;
    let runs = listed["check_runs"].as_array().cloned().unwrap_or_default();
    if listed["total_count"].as_u64() == Some(runs.len() as u64) {
        Ok(runs)
    } else {
        Err(format!("gh listed only some checks of {commit}"))
    }
}

pub fn job(project: &Project, id: &str) -> Result<Value, String> {
    api(&project.github, project, &format!("actions/jobs/{id}"))
}

pub fn annotations(project: &Project, id: &str) -> Result<Value, String> {
    api(
        &project.github,
        project,
        &format!("check-runs/{id}/annotations?per_page=100"),
    )
}

fn api(slug: &str, project: &Project, path: &str) -> Result<Value, String> {
    let endpoint = format!("repos/{slug}/{path}");
    let read = run::capture("gh", &["api", &endpoint], &project.path)?;
    if !read.ok {
        return Err(format!(
            "gh could not read {path}: {}",
            first_reason(&read.output)
        ));
    }
    parse(&read.output)
}

fn send(
    project: &Project,
    method: &str,
    path: &str,
    fields: &[(&str, &str)],
) -> Result<Value, String> {
    let endpoint = format!("repos/{}/{path}", project.github);
    let fields: Vec<String> = fields
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    let mut args = vec!["api", "-X", method, &endpoint];
    for field in &fields {
        args.extend(["-f", field]);
    }
    let sent = run::capture("gh", &args, &project.path)?;
    if !sent.ok {
        return Err(run::salient(&sent.output));
    }
    if sent.output.trim().is_empty() {
        return Ok(Value::Null);
    }
    parse(&sent.output)
}

fn pages(
    slug: &str,
    project: &Project,
    path: &str,
    max_pages: usize,
) -> Result<Vec<Value>, String> {
    collect_pages(max_pages, |page| {
        api(slug, project, &format!("{path}per_page={PAGE}&page={page}"))
    })
}

fn collect_pages(
    max_pages: usize,
    mut read: impl FnMut(usize) -> Result<Value, String>,
) -> Result<Vec<Value>, String> {
    let mut all = Vec::new();
    for page in 1..=max_pages {
        let Value::Array(items) = read(page)? else {
            return Err("unreadable gh output: expected a list".to_string());
        };
        let last = items.len() < PAGE;
        all.extend(items);
        if last {
            break;
        }
    }
    Ok(all)
}

fn parse(output: &str) -> Result<Value, String> {
    serde_json::from_str(output).map_err(|error| format!("unreadable gh output: {error}"))
}

fn first_reason(output: &str) -> String {
    run::salient(output)
        .lines()
        .next()
        .unwrap_or("no reason given")
        .to_string()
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
    let message = squash_message(number);
    let merged = send(
        project,
        "PUT",
        &format!("pulls/{number}/merge"),
        &squash_fields(subject, &message, head),
    )
    .map_err(|error| format!("gh could not merge PR {number}\n{error}"))?;
    if merged["merged"] == true {
        Ok(())
    } else {
        Err(format!("GitHub did not confirm that PR {number} merged"))
    }
}

fn squash_message(number: u32) -> String {
    format!("Squashed from pull request #{number}.")
}

fn squash_fields<'a>(
    subject: &'a str,
    message: &'a str,
    head: &'a str,
) -> [(&'static str, &'a str); 4] {
    [
        ("merge_method", "squash"),
        ("commit_title", subject),
        ("commit_message", message),
        ("sha", head),
    ]
}

pub struct MergedBranch {
    pub name: String,
    pub head: String,
}

pub fn merged_branches(project: &Project) -> Result<Vec<MergedBranch>, String> {
    let closed = pages(
        &project.github,
        project,
        "pulls?state=closed&",
        MERGED_PAGES,
    )?;
    Ok(merged_of(&closed))
}

fn merged_of(closed: &[Value]) -> Vec<MergedBranch> {
    closed
        .iter()
        .filter(|pull| pull["merged_at"].is_string())
        .map(|pull| MergedBranch {
            name: pull["head"]["ref"].as_str().unwrap_or_default().to_string(),
            head: pull["head"]["sha"].as_str().unwrap_or_default().to_string(),
        })
        .collect()
}

fn first_url(listed: &Value) -> Option<String> {
    listed[0]["html_url"].as_str().map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::{
        collect_pages, epoch_seconds, first_url, merged_of, rollup_of, squash_fields,
        squash_message, stuck_run_ids, view,
    };
    use crate::{landing, pr};
    use serde_json::{Value, json};

    fn pull() -> Value {
        json!({"number": 7, "title": "fix: a", "state": "open", "draft": false, "merged_at": null,
            "body": null, "additions": 3, "deletions": 1,
            "head": {"ref": "rur-1-a", "sha": "aaa", "repo": {"full_name": "o/r"}},
            "base": {"ref": "main", "repo": {"full_name": "o/r"}}})
    }

    #[test]
    fn an_existing_pr_is_reported_by_its_url() {
        let url = "https://github.com/o/r/pull/7";
        assert_eq!(first_url(&json!([{"html_url": url}])).as_deref(), Some(url));
        assert_eq!(first_url(&json!([])), None);
    }

    #[test]
    fn a_squash_merge_always_sends_its_own_commit_message() {
        let message = squash_message(7);
        let fields = squash_fields("fix: a (#7)", &message, "aaa");
        assert!(fields.contains(&("commit_message", "Squashed from pull request #7.")));
        assert!(fields.contains(&("sha", "aaa")));
    }

    #[test]
    fn an_open_pr_reads_as_landable_and_ours() {
        let seen = view(&pull(), &[json!({"filename": "a.rs"})], json!([]));
        assert!(landing::not_landable(&seen).is_none());
        assert!(landing::from_our_repository(&seen));
        assert_eq!(seen["files"], json!([{"path": "a.rs"}]));
        assert_eq!(seen["headRefOid"], "aaa");
    }

    #[test]
    fn draft_closed_and_merged_prs_are_not_landable() {
        for (key, value) in [
            ("draft", json!(true)),
            ("state", json!("closed")),
            ("merged_at", json!("2026-12-24T00:00:00Z")),
        ] {
            let mut changed = pull();
            changed[key] = value;
            assert!(landing::not_landable(&view(&changed, &[], json!([]))).is_some());
        }
    }

    #[test]
    fn a_fork_or_a_deleted_fork_is_not_ours() {
        let mut fork = pull();
        fork["head"]["repo"]["full_name"] = json!("someone/r");
        assert!(!landing::from_our_repository(&view(&fork, &[], json!([]))));
        fork["head"]["repo"] = Value::Null;
        assert!(!landing::from_our_repository(&view(&fork, &[], json!([]))));
    }

    #[test]
    fn checks_and_statuses_keep_their_state() {
        let run = |status: &str, conclusion: Value| json!([{"name": "test", "status": status, "conclusion": conclusion}]);
        for (runs, wanted) in [
            (run("completed", json!("success")), "pass"),
            (run("completed", json!("failure")), "fail"),
            (run("completed", json!("timed_out")), "fail"),
            (run("queued", Value::Null), "pending"),
        ] {
            let seen = rollup_of(runs.as_array().unwrap(), &[]);
            assert_eq!(pr::ci_state(&seen), wanted);
            assert_eq!(seen[0]["__typename"], "CheckRun");
        }
        let statuses = [json!({"context": "ci", "state": "pending"})];
        assert_eq!(pr::ci_state(&rollup_of(&[], &statuses)), "pending");
        assert_eq!(pr::ci_state(&rollup_of(&[], &[])), "none");
    }

    #[test]
    fn pages_are_read_until_a_short_one() {
        let mut asked = Vec::new();
        let all = collect_pages(9, |page| {
            asked.push(page);
            Ok(json!(vec![page; if page < 3 { 100 } else { 5 }]))
        });
        assert_eq!(all.unwrap().len(), 205);
        assert_eq!(asked, [1, 2, 3]);
        assert!(collect_pages(9, |_| Ok(json!({"message": "no"}))).is_err());
    }

    #[test]
    fn only_merged_prs_count_as_merged_branches() {
        let mut merged = pull();
        merged["merged_at"] = json!("2026-12-24T00:00:00Z");
        let found = merged_of(&[pull(), merged]);
        assert_eq!(found.len(), 1);
        assert_eq!((&*found[0].name, &*found[0].head), ("rur-1-a", "aaa"));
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
