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
