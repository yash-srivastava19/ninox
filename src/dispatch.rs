use std::path::Path;

use crate::config::Project;
use crate::git::git;
use crate::issue;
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
    println!("{}\n{}", tree.display(), file.display());
    Ok(())
}

fn render(project: &Project, id: &str, title: &str, description: &str, tree: &Path) -> String {
    let template = include_str!("../agents/builder.md");
    let builder = &project.builder;
    template
        .replace("{issue}", id)
        .replace("{title}", title)
        .replace("{description}", description)
        .replace("{project}", &project.name)
        .replace("{brief}", &builder.brief.to_string_lossy())
        .replace("{max_files}", &builder.max_files.to_string())
        .replace("{max_turns}", &builder.max_turns.to_string())
        .replace("{worktree}", &tree.to_string_lossy())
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
        assert!(!prompt.contains('{'), "{prompt}");
    }
}
