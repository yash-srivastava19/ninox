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
    finished += absorbed(root, remote, trunk, apply)?;
    let verb = if apply { "deleted" } else { "would delete" };
    println!("{verb} {finished} finished branches");
    Ok(())
}

fn absorbed(root: &Path, remote: &str, trunk: &str, apply: bool) -> Result<usize, String> {
    let base = format!("{remote}/{trunk}");
    let main_tree = git(root, &["rev-parse", &format!("{base}^{{tree}}")])?;
    let listed = git(
        root,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "refs/heads",
            &format!("refs/remotes/{remote}"),
        ],
    )?;
    let mut names: Vec<String> = Vec::new();
    for reference in listed.lines() {
        let name = reference
            .strip_prefix("refs/heads/")
            .or_else(|| reference.strip_prefix(&format!("refs/remotes/{remote}/")))
            .unwrap_or(reference);
        if name != trunk && name != "HEAD" && !names.iter().any(|known| known == name) {
            names.push(name.to_string());
        }
    }
    let mut removed = 0;
    for name in names {
        let merged = git(root, &["merge-tree", "--write-tree", &base, &name]);
        if merged.is_ok_and(|tree| tree.lines().next().map(str::trim) == Some(main_tree.trim())) {
            removed += delete(root, remote, &name, apply)?;
        }
    }
    Ok(removed)
}

fn delete(root: &Path, remote: &str, name: &str, apply: bool) -> Result<usize, String> {
    let mut removed = 0;
    if tip(root, &format!("refs/heads/{name}")).is_some() && !checked_out(root, name)? {
        removed += 1;
        println!("local  {name} (already on main)");
        if apply {
            git(root, &["branch", "-D", name])?;
        }
    }
    if tip(root, &format!("refs/remotes/{remote}/{name}")).is_some() {
        removed += 1;
        println!("remote {name} (already on main)");
        if apply {
            git(root, &["push", "-q", remote, "--delete", name])?;
        }
    }
    Ok(removed)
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
    fn a_branch_with_no_pr_is_finished_only_when_main_already_has_its_work() {
        let dir = std::env::temp_dir().join(format!("ninox-absorbed-{}", std::process::id()));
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
            "git init -q -b main && git config user.email a@b && git config user.name n && git commit -q --allow-empty -m i && git branch same && git checkout -q -b ahead && echo x > f && git add f && git commit -qm x && git checkout -q main && git branch landed ahead && git merge -q --squash ahead && git commit -qm squashed && git init -q --bare r.git && git remote add origin r.git && git push -q origin --all && git fetch -q origin",
        );
        assert_eq!(super::absorbed(&dir, "origin", "main", false), Ok(6));
        sh(
            "git checkout -q -b fresh && echo y > g && git add g && git commit -qm y && git checkout -q main && git fetch -q origin",
        );
        assert_eq!(super::absorbed(&dir, "origin", "main", true), Ok(6));
        assert!(git(&dir, &["rev-parse", "--verify", "-q", "fresh"]).is_ok());
        assert!(git(&dir, &["rev-parse", "--verify", "-q", "same"]).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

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
