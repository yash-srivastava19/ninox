use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::Project;
use crate::run::{Outcome, capture as capture_command, salient};

pub fn capture(project: &Project, name: &str, tree: &Path) -> Result<Outcome, String> {
    let command = project
        .gates
        .get(name)
        .ok_or_else(|| format!("gate `{name}` is not defined under [gates]"))?;
    let (program, args) = command.split_first().ok_or("empty gate command")?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    capture_command(program, &args, tree)
}

pub fn run(project: &Project, args: &[String]) -> Result<(), String> {
    let names = if args.is_empty() {
        &project.ship.gates
    } else {
        args
    };
    for name in names {
        if !project.gates.contains_key(name) {
            return Err(format!("gate `{name}` is not defined under [gates]"));
        }
    }

    let tree = std::env::current_dir().map_err(|error| error.to_string())?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_nanos();
    let logs = std::env::temp_dir().join(format!("ninox-gates-{}-{stamp}", std::process::id()));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&logs)
        .map_err(|error| format!("cannot create {}: {error}", logs.display()))?;
    println!("Logs: {}", logs.display());

    let mut failed = 0;
    for (index, name) in names.iter().enumerate() {
        let file = logs.join(format!("{}.log", index + 1));
        match capture(project, name, &tree) {
            Ok(outcome) => {
                std::fs::write(&file, &outcome.output)
                    .map_err(|error| format!("cannot write {}: {error}", file.display()))?;
                if outcome.ok {
                    println!("PASS {name} (log {})", index + 1);
                } else {
                    failed += 1;
                    let summary = salient(&outcome.output);
                    let short: String = summary.chars().take(2_000).collect();
                    println!(
                        "FAIL {name} (log {})
{short}",
                        index + 1
                    );
                    if short.len() < summary.len() {
                        println!("See the log for the remaining output.");
                    }
                }
            }
            Err(error) => {
                failed += 1;
                println!("FAIL {name}: {error}");
            }
        }
    }
    if failed > 0 {
        return Err(format!("{failed} gate(s) failed"));
    }
    Ok(())
}
