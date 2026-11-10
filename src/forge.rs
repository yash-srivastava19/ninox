use crate::config::Project;
use crate::run;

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
