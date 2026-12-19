mod checkpoint;
mod config;
mod dispatch;
mod forge;
mod git;
mod issue;
mod land;
mod landing;
mod ledger;
mod pr;
mod prune;
mod review;
mod run;
mod ship;
mod tokens;
mod unstarted;

use config::Project;
use std::process::ExitCode;

type Handler = fn(&Project, &[String]) -> Result<(), String>;

const COMMANDS: &[(&str, Handler)] = &[
    ("checkpoint", checkpoint::run),
    ("dispatch", dispatch::run),
    ("issue", issue::run),
    ("land", land::run),
    ("ledger", ledger::run),
    ("pr", pr::run),
    ("prune", prune::run),
    ("review", review::run),
    ("runners", ledger::runners),
    ("ship", ship::run),
    ("tokens", tokens::run),
];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [project, name, rest @ ..] = args.as_slice() else {
        return fail("usage: ninox <project> <command> [args]", 2);
    };
    let Some((_, handler)) = COMMANDS.iter().find(|(command, _)| command == name) else {
        return fail(&format!("unknown command `{name}`"), 2);
    };
    match config::load(project).and_then(|project| handler(&project, rest)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => fail(&message, 1),
    }
}

fn fail(message: &str, code: u8) -> ExitCode {
    eprintln!("{message}");
    ExitCode::from(code)
}
