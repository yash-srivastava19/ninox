use std::path::Path;

use crate::config::Project;
use crate::git::git;
use crate::issue;
use crate::ledger;
use crate::review::cache_dir;
use crate::ship;

pub fn run(project: &Project, args: &[String]) -> Result<(), String> {
    let [id] = args else {
        return Err(format!(
            "usage: ninox {} dispatch {}-n",
            project.name, project.tracker.key_prefix
        ));
    };
    let number = ship::issue_number(&project.tracker.key_prefix, id)?;
    let (title, description) = issue::fetch(&project.tracker, id)?;
    let branch = ship::branch_name(&project.ship, Some(number), &title);
    let work = cache_dir(project).join("work");
    std::fs::create_dir_all(&work).map_err(|error| error.to_string())?;
    let tree = work.join(&branch);
    git(&project.path, &["fetch", "-q", "origin"])?;
    git(
        &project.path,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            &branch,
            &tree.to_string_lossy(),
            &project.base,
        ],
    )?;
    let prompt = render(project, id, &title, &description, &tree);
    let file = work.join(format!("{branch}.prompt.md"));
    std::fs::write(&file, prompt).map_err(|error| error.to_string())?;
    let head = git(&tree, &["rev-parse", "HEAD"])?;
    ledger::record(&ledger::new_row(
        project,
        "dispatch",
        Some(id),
        None,
        Some(&head),
    ));
    println!("{}\n{}", tree.display(), file.display());
    Ok(())
}

fn render(project: &Project, id: &str, title: &str, description: &str, tree: &Path) -> String {
    let template = include_str!("../agents/builder.md");
    let rules = rule_lines(include_str!("../learn/rules.md"));
    let builder = &project.builder;
    let executable = std::env::current_exe()
        .map(|path| format!("'{}'", path.to_string_lossy().replace('\'', "'\\''")))
        .unwrap_or_else(|_| "ninox".to_string());
    template
        .replace("{ninox}", &executable)
        .replace(
            "{gates}",
            &project.gates.keys().cloned().collect::<Vec<_>>().join(" "),
        )
        .replace("{issue}", id)
        .replace("{title}", title)
        .replace("{description}", description)
        .replace("{project}", &project.name)
        .replace("{brief}", &builder.brief.to_string_lossy())
        .replace("{max_files}", &builder.max_files.to_string())
        .replace("{max_turns}", &builder.max_turns.to_string())
        .replace("{worktree}", &tree.to_string_lossy())
        .replace("{rules}", &rules)
}

pub fn rule_lines(rules: &str) -> String {
    rules
        .lines()
        .filter_map(|line| line.strip_prefix("Rule: "))
        .map(|rule| format!("- {rule}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::render;
    use crate::config;
    use std::path::Path;

    #[test]
    fn the_prompt_names_the_issue_the_limits_and_the_worktree() {
        let project = config::load("ruru").unwrap();
        let prompt = render(&project, "RUR-9", "Do x", "Details", Path::new("/w/rur-9"));
        assert!(prompt.contains("RUR-9: Do x") && prompt.contains("Details"));
        assert!(prompt.contains("at most 25 files") && prompt.contains("/w/rur-9"));
        assert!(prompt.contains("ruru gates check lint"));
        assert!(!prompt.contains('{'), "{prompt}");
        assert!(prompt.contains("emitted C text") && prompt.contains("checkpoint --check"));
    }

    #[test]
    fn only_the_rule_lines_reach_the_prompt() {
        let found =
            super::rule_lines("# t\n\n## a\n\nRule: one\nCheck: x\nHappened: y\n\nRule: two\n");
        assert_eq!(found, "- one\n- two");
    }
}
