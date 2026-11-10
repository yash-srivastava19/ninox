use crate::config::Project;
use crate::forge::{self, MergedBranch};
use crate::git::git;
use std::path::Path;

pub fn run(project: &Project, args: &[String]) -> Result<(), String> {
    let apply = match args {
        [] => false,
        [flag] if flag == "--yes" => true,
        _ => return Err(format!("usage: ninox {} prune [--yes]", project.name)),
    };
    let root = project.path.as_path();
    let (remote, trunk) = project.base.split_once('/').unwrap_or(("origin", "main"));
    git(root, &["fetch", "-q", "--prune", remote])?;
    let mut finished = 0;
    for merged in forge::merged_branches(project)? {
        if merged.name == trunk {
            continue;
        }
        finished += finish(root, remote, &merged, apply)?;
    }
    let verb = if apply { "deleted" } else { "would delete" };
    println!("{verb} {finished} finished branches");
    Ok(())
}

pub fn finish(
    root: &Path,
    remote: &str,
    merged: &MergedBranch,
    apply: bool,
) -> Result<usize, String> {
    let mut removed = 0;
    let local = tip(root, &format!("refs/heads/{}", merged.name));
    if local.as_deref() == Some(merged.head.as_str()) && !checked_out(root, &merged.name)? {
        removed += 1;
        println!("local  {}", merged.name);
        if apply {
            git(root, &["branch", "-D", &merged.name])?;
        }
    }
    let upstream = tip(root, &format!("refs/remotes/{remote}/{}", merged.name));
    if upstream.as_deref() == Some(merged.head.as_str()) {
        removed += 1;
        println!("remote {}", merged.name);
        if apply {
            git(root, &["push", "-q", remote, "--delete", &merged.name])?;
        }
    }
    Ok(removed)
}

fn tip(root: &Path, reference: &str) -> Option<String> {
    git(root, &["rev-parse", "--verify", "-q", reference])
        .ok()
        .map(|out| out.trim().to_string())
}

fn checked_out(root: &Path, branch: &str) -> Result<bool, String> {
    let wanted = format!("branch refs/heads/{branch}");
    Ok(git(root, &["worktree", "list", "--porcelain"])?
        .lines()
        .any(|line| line == wanted))
}

#[cfg(test)]
mod tests {
    use super::finish;
    use crate::forge::MergedBranch;
    use crate::git::git;

    #[test]
    fn deletes_a_branch_only_when_its_tip_is_the_merged_head() {
        let dir = std::env::temp_dir().join(format!("ninox-prune-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sh = |script: &str| {
            let status = std::process::Command::new("sh")
                .args(["-c", script])
                .current_dir(&dir)
                .status()
                .unwrap();
            assert!(status.success(), "{script}");
        };
        sh(
            "git init -q -b main && git config user.email a@b && git config user.name n && git commit -q --allow-empty -m i && git branch done && git checkout -q -b more && git commit -q --allow-empty -m x",
        );
        let head = git(&dir, &["rev-parse", "done"])
            .unwrap()
            .trim()
            .to_string();
        let wrong = MergedBranch {
            name: "more".to_string(),
            head: head.clone(),
        };
        assert_eq!(finish(&dir, "origin", &wrong, true), Ok(0));
        let right = MergedBranch {
            name: "done".to_string(),
            head,
        };
        assert_eq!(finish(&dir, "origin", &right, false), Ok(1));
        assert!(git(&dir, &["rev-parse", "--verify", "-q", "done"]).is_ok());
        assert_eq!(finish(&dir, "origin", &right, true), Ok(1));
        assert!(git(&dir, &["rev-parse", "--verify", "-q", "done"]).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
