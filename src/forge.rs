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
            "number,title,state,headRefName,headRefOid,body,additions,deletions,files,statusCheckRollup",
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

pub fn squash_merge(project: &Project, number: u32, subject: &str) -> Result<(), String> {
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
    use super::existing_pr_url;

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
}
