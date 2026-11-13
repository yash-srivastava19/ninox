use std::collections::BTreeSet;
use std::path::Path;

use crate::config::Project;
use crate::git::git;

pub fn run(project: &Project, args: &[String]) -> Result<(), String> {
    let tree = match args {
        [] => std::env::current_dir().map_err(|error| error.to_string())?,
        [path] => Path::new(path).to_path_buf(),
        _ => {
            return Err(format!(
                "usage: ninox {} checkpoint [worktree]",
                project.name
            ));
        }
    };
    let fork = git(&tree, &["merge-base", "HEAD", &project.base])?;
    let touched = counted(touched(&tree, fork.trim())?, &project.ship.uncounted_prefix);
    let limit = project.builder.max_files;
    if touched.len() > limit {
        return Err(format!(
            "not checkpointed, {} files touched against a limit of {limit}, split the issue and report\n{}",
            touched.len(),
            touched.iter().cloned().collect::<Vec<_>>().join("\n")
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
    git(&tree, &["commit", "-q", "-m", "wip: checkpoint"])?;
    println!("checkpointed, {} files touched", touched.len());
    Ok(())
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
    use super::{counted, touched};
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
    fn golden_case_files_do_not_count_toward_the_cap() {
        let files = ["src/a.rs", "tests/cases/x.rur", "tests/cases/x.expected"]
            .map(String::from)
            .into_iter()
            .collect();
        let found = counted(files, "tests/cases/");
        assert_eq!(found.into_iter().collect::<Vec<_>>(), ["src/a.rs"]);
    }
}
