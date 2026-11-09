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
    output: u64,
    mentions_issue: bool,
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
    let mut sessions = read_sessions(&transcript_root()?, &project.name, issue);
    sessions.sort_by_key(|session| std::cmp::Reverse(session.newest));
    match issue {
        None => {
            for session in sessions.iter().take(MAX_LINES) {
                println!("{}", line(&session.name, session));
            }
        }
        Some(issue) => {
            let mut total = Session::default();
            let mut count = 0;
            for session in sessions.iter().filter(|session| session.mentions_issue) {
                total.calls += session.calls;
                total.context += session.context;
                total.output += session.output;
                count += 1;
            }
            println!("{}", line(&format!("{issue} ({count} sessions)"), &total));
        }
    }
    Ok(())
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
        "{name:<28} calls {:>5}  avg context {:>8}  in {:>12}  out {:>9}",
        session.calls, average, session.context, session.output
    )
}

fn read_sessions(root: &Path, project: &str, issue: Option<&str>) -> Vec<Session> {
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
            add_transcript(session, &text, issue, &mut seen_calls);
        }
    }
    sessions.into_values().collect()
}

fn add_transcript(
    session: &mut Session,
    text: &str,
    issue: Option<&str>,
    seen_calls: &mut HashSet<String>,
) {
    session.mentions_issue |= issue.is_some_and(|issue| mentions(text, issue));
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
        session.context += tokens("input_tokens")
            + tokens("cache_read_input_tokens")
            + tokens("cache_creation_input_tokens");
        session.output += tokens("output_tokens");
    }
}

fn mentions(text: &str, issue: &str) -> bool {
    text.match_indices(issue).any(|(at, _)| {
        let after = text.as_bytes().get(at + issue.len());
        !after.is_some_and(u8::is_ascii_digit)
    })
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
