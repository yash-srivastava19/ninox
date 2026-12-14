use std::collections::BTreeSet;
use std::path::Path;

use crate::config::Project;
use crate::git::git;

pub fn run(project: &Project, args: &[String]) -> Result<(), String> {
    let check_only = args.iter().any(|arg| arg == "--check");
    let paths: Vec<&String> = args.iter().filter(|arg| *arg != "--check").collect();
    let tree = match paths.as_slice() {
        [] => project.path.clone(),
        [path] => Path::new(path.as_str()).to_path_buf(),
        _ => {
            return Err(format!(
                "usage: ninox {} checkpoint [--check] [worktree]",
                project.name
            ));
        }
    };
    let fork = git(&tree, &["merge-base", "HEAD", &project.base])?;
    if check_only {
        return verify_clean(&tree, &project.base);
    }
    let touched = counted(touched(&tree, fork.trim())?, &project.ship.uncounted_prefix);
    let limit = project.builder.max_files;
    if touched.len() > limit {
        return Err(format!(
            "not checkpointed, {} files touched against a limit of {limit}, split the issue and report\n{}",
            touched.len(),
            touched.iter().cloned().collect::<Vec<_>>().join("\n")
        ));
    }
    let strays = crate::ship::stray_paths(&tree)?;
    if !strays.is_empty() {
        return Err(format!(
            "not checkpointed, untracked outside the source folders: {}",
            strays.join(", ")
        ));
    }
    git(&tree, &["add", "-A"])?;
    if git(&tree, &["diff", "--cached", "--name-only"])?
        .trim()
        .is_empty()
    {
        println!("nothing to checkpoint, {} files touched", touched.len());
        return Ok(());
    }
    git(&tree, &["commit", "-q", "-m", "chore: checkpoint"])?;
    println!("checkpointed, {} files touched", touched.len());
    verify_clean(&tree, &project.base)
}

fn verify_clean(tree: &Path, base: &str) -> Result<(), String> {
    let status = git(tree, &["status", "--short"])?;
    let ahead = git(tree, &["rev-list", "--count", &format!("{base}..HEAD")])?;
    clean_verdict(&status, ahead.trim().parse().unwrap_or(0)).map(|verdict| println!("{verdict}"))
}

fn clean_verdict(status: &str, ahead: usize) -> Result<String, String> {
    if !status.trim().is_empty() {
        return Err(format!(
            "not clean, uncommitted work does not count as shipped\n{}",
            status.trim_end()
        ));
    }
    if ahead == 0 {
        return Err("not clean, no commit ahead of the base".to_string());
    }
    Ok(format!("clean, {ahead} commits ahead"))
}

fn counted(files: BTreeSet<String>, uncounted_prefix: &str) -> BTreeSet<String> {
    files
        .into_iter()
        .filter(|file| !file.starts_with(uncounted_prefix))
        .collect()
}

fn touched(tree: &Path, fork: &str) -> Result<BTreeSet<String>, String> {
    let mut files = BTreeSet::new();
    for args in [
        vec!["diff", "--name-only", fork],
        vec!["ls-files", "--others", "--exclude-standard"],
    ] {
        files.extend(git(tree, &args)?.lines().map(str::to_string));
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::{clean_verdict, counted, touched};
    use std::process::Command;

    #[test]
    fn counts_edited_and_untracked_files_since_the_fork() {
        let dir = std::env::temp_dir().join(format!("ninox-cp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sh = |script: &str| {
            let status = Command::new("sh")
                .args(["-c", script])
                .current_dir(&dir)
                .status()
                .unwrap();
            assert!(status.success(), "{script}");
        };
        sh(
            "git init -q -b main && git config user.email a@b && git config user.name n && echo 1 > a && git add a && git commit -qm i",
        );
        sh("echo 2 > a && echo 3 > b");
        let found = touched(&dir, "HEAD").unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found.into_iter().collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn an_untracked_build_folder_is_a_stray() {
        let dir = std::env::temp_dir().join(format!("ninox-cp-stray-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let status = Command::new("sh")
            .args([
                "-c",
                "git init -q -b main && git config user.email a@b && git config user.name n && mkdir src && echo 1 > src/a && git add src && git commit -qm i && echo 2 > src/b && mkdir build && echo x > build/out",
            ])
            .current_dir(&dir)
            .status()
            .unwrap();
        assert!(status.success());
        let found = crate::ship::stray_paths(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, ["build"]);
    }

    #[test]
    fn golden_case_files_do_not_count_toward_the_cap() {
        let files = ["src/a.rs", "tests/cases/x.rur", "tests/cases/x.expected"]
            .map(String::from)
            .into_iter()
            .collect();
        let found = counted(files, "tests/cases/");
        assert_eq!(found.into_iter().collect::<Vec<_>>(), ["src/a.rs"]);
    }

    #[test]
    fn a_dirty_tree_or_no_commit_is_not_a_handoff() {
        let staged = clean_verdict("M  src/a.rs\n?? new.rs\n", 3).unwrap_err();
        assert!(staged.contains("not clean") && staged.contains("src/a.rs"));
        assert!(clean_verdict("", 0).unwrap_err().contains("no commit"));
        assert_eq!(clean_verdict("", 2).unwrap(), "clean, 2 commits ahead");
    }
}
