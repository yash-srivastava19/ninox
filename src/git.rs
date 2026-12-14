use crate::run;
use std::path::Path;

pub fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let outcome = run::capture("git", args, repo)?;
    if outcome.ok {
        Ok(outcome.output)
    } else {
        Err(format!(
            "git {} failed\n{}",
            args[0],
            run::salient(&outcome.output)
        ))
    }
}

pub fn is_linked_worktree(repo: &Path) -> Result<bool, String> {
    let dirs = git(
        repo,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-dir",
            "--git-common-dir",
        ],
    )?;
    let mut lines = dirs.lines();
    Ok(lines.next() != lines.next())
}

#[cfg(test)]
mod tests {
    use super::is_linked_worktree;
    use std::process::Command;

    #[test]
    fn only_a_linked_worktree_counts_as_one() {
        let dir = std::env::temp_dir().join(format!("ninox-wt-{}", std::process::id()));
        let main = dir.join("main");
        std::fs::create_dir_all(&main).unwrap();
        let sh = |script: &str| {
            let status = Command::new("sh")
                .args(["-c", script])
                .current_dir(&main)
                .status()
                .unwrap();
            assert!(status.success(), "{script}");
        };
        sh(
            "git init -q -b main && git config user.email a@b && git config user.name n && echo 1 > a && git add a && git commit -qm i && git worktree add -q ../linked -b side",
        );
        let main_is_linked = is_linked_worktree(&main).unwrap();
        let linked_is_linked = is_linked_worktree(&dir.join("linked")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!main_is_linked);
        assert!(linked_is_linked);
    }
}
