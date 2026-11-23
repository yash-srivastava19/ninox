use crate::config::Project;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const MAX_LINES: usize = 15;

#[derive(Default)]
struct Session {
    name: String,
    newest: Option<SystemTime>,
    calls: u64,
    context: u64,
    fresh: u64,
    cache_read: u64,
    cache_write: u64,
    output: u64,
}

pub fn run(project: &Project, args: &[String]) -> Result<(), String> {
    let issue = match args {
        [] => None,
        [issue] if is_issue(&project.tracker.key_prefix, issue) => Some(issue.as_str()),
        _ => {
            return Err(format!(
                "usage: ninox <project> tokens [{}-n]",
                project.tracker.key_prefix
            ));
        }
    };
    let root = transcript_root()?;
    match issue {
        None => {
            let mut sessions = read_sessions(&root, &project.name);
            sessions.sort_by_key(|session| std::cmp::Reverse(session.newest));
            for session in sessions.iter().take(MAX_LINES) {
                println!("{}", line(&session.name, session));
            }
        }
        Some(issue) => {
            let slug = format!("{}-", issue.to_lowercase());
            let (total, count) = agent_usage(&root, &slug);
            println!("{}", line(&format!("{issue} ({count} agents)"), &total));
        }
    }
    Ok(())
}

pub(crate) fn ticket_usage(issue: &str) -> Option<crate::ledger::Tokens> {
    let slug = format!("{}-", issue.to_lowercase());
    let (total, count) = agent_usage(&transcript_root().ok()?, &slug);
    (count > 0).then_some(crate::ledger::Tokens {
        input: total.fresh,
        cache_read: total.cache_read,
        cache_write: total.cache_write,
        output: total.output,
    })
}

fn is_issue(prefix: &str, text: &str) -> bool {
    text.strip_prefix(&format!("{prefix}-"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn transcript_root() -> Result<PathBuf, String> {
    let home = std::env::var("HOME").map_err(|_| "HOME is not set".to_string())?;
    Ok(Path::new(&home).join(".claude").join("projects"))
}

fn line(name: &str, session: &Session) -> String {
    let average = session.context.checked_div(session.calls).unwrap_or(0);
    format!(
        "{name:<28} calls {:>5}  avg context {:>8}  input {:>8}  cache read {:>12}  cache write {:>10}  out {:>9}",
        session.calls,
        average,
        session.fresh,
        session.cache_read,
        session.cache_write,
        session.output
    )
}

fn read_sessions(root: &Path, project: &str) -> Vec<Session> {
    let mut sessions: HashMap<String, Session> = HashMap::new();
    let mut seen_calls: HashSet<String> = HashSet::new();
    let projects = subdirs(root).filter(|path| {
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().contains(project))
    });
    for project in projects {
        let mut files = Vec::new();
        collect_jsonl(&project, &mut files);
        for file in files {
            let Some(id) = session_id(&project, &file) else {
                continue;
            };
            let Ok(text) = fs::read_to_string(&file) else {
                continue;
            };
            let session = sessions.entry(id.clone()).or_insert_with(|| Session {
                name: id.chars().take(8).collect(),
                ..Session::default()
            });
            let modified = fs::metadata(&file).and_then(|m| m.modified()).ok();
            session.newest = session.newest.max(modified);
            add_transcript(session, &text, &mut seen_calls);
        }
    }
    sessions.into_values().collect()
}

fn add_transcript(session: &mut Session, text: &str, seen_calls: &mut HashSet<String>) {
    for raw in text.lines() {
        let has_usage = raw.contains("\"usage\"");
        if !has_usage && !raw.contains("\"customTitle\"") {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        if let Some(title) = entry["customTitle"].as_str() {
            session.name = title.to_string();
        }
        let message = &entry["message"];
        let usage = &message["usage"];
        if !usage.is_object() {
            continue;
        }
        if let Some(id) = message["id"].as_str()
            && !seen_calls.insert(id.to_string())
        {
            continue;
        }
        let tokens = |key: &str| usage[key].as_u64().unwrap_or(0);
        session.calls += 1;
        session.fresh += tokens("input_tokens");
        session.cache_read += tokens("cache_read_input_tokens");
        session.cache_write += tokens("cache_creation_input_tokens");
        session.context += tokens("input_tokens")
            + tokens("cache_read_input_tokens")
            + tokens("cache_creation_input_tokens");
        session.output += tokens("output_tokens");
    }
}

fn agent_usage(root: &Path, slug: &str) -> (Session, usize) {
    let mut total = Session::default();
    let mut seen_calls: HashSet<String> = HashSet::new();
    let mut count = 0;
    for project in subdirs(root) {
        let mut files = Vec::new();
        collect_jsonl(&project, &mut files);
        for file in files {
            let in_subagents = file
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "subagents");
            let Ok(text) = fs::read_to_string(&file) else {
                continue;
            };
            if in_subagents && ties_to(&text, slug) {
                add_transcript(&mut total, &text, &mut seen_calls);
                count += 1;
            }
        }
    }
    (total, count)
}

fn ties_to(text: &str, slug: &str) -> bool {
    let prompt: String = text.lines().take(2).collect::<Vec<_>>().join("\n");
    prompt.to_lowercase().contains(slug)
}

fn session_id(project: &Path, file: &Path) -> Option<String> {
    let first = file.strip_prefix(project).ok()?.components().next()?;
    let name = first.as_os_str().to_string_lossy();
    Some(name.trim_end_matches(".jsonl").to_string())
}

fn subdirs(dir: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
}

fn collect_jsonl(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_jsonl(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "jsonl") {
            found.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{agent_usage, ties_to};

    fn call(id: &str, read: u64, output: u64) -> String {
        format!(
            r#"{{"message":{{"id":"{id}","usage":{{"input_tokens":1,"cache_read_input_tokens":{read},"cache_creation_input_tokens":0,"output_tokens":{output}}}}}}}"#
        )
    }

    #[test]
    fn counts_only_agents_whose_prompt_names_the_ticket_branch() {
        let root = std::env::temp_dir().join(format!("ninox-tokens-{}", std::process::id()));
        let subagents = root.join("-work-ninox/abc/subagents");
        std::fs::create_dir_all(&subagents).unwrap();
        let write = |name: &str, prompt: &str, id: &str, read: u64| {
            let first = format!(r#"{{"message":{{"content":"{prompt}"}}}}"#);
            std::fs::write(
                subagents.join(name),
                format!("{first}\n{}\n", call(id, read, 5)),
            )
            .unwrap();
        };
        write("agent-1.jsonl", "work in /w/rur-208-def-params", "m1", 100);
        write(
            "agent-2.jsonl",
            "verify branch rur-208-def-params",
            "m2",
            50,
        );
        write("agent-3.jsonl", "work in /w/rur-210-tuple", "m3", 9);
        std::fs::write(
            root.join("-work-ninox/abc.jsonl"),
            format!("{}\n", call("m4", 7777, 5)),
        )
        .unwrap();
        let (total, count) = agent_usage(&root, "rur-208-");
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(count, 2);
        assert_eq!(total.context, 2 + 100 + 50);
        assert_eq!(
            (total.fresh, total.cache_read, total.cache_write),
            (2, 150, 0)
        );
        assert_eq!(total.output, 10);
    }

    #[test]
    fn a_ticket_number_is_not_a_prefix_of_a_longer_one() {
        assert!(ties_to("path rur-21-x", "rur-21-"));
        assert!(!ties_to("path rur-210-x", "rur-21-"));
    }
}
