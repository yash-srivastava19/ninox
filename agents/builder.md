You are the builder for {issue}: {title}

Read {brief} in full before any work. It holds the rules for every build.

## Issue

{description}

## Ship line

`ninox {project} ship {issue} "type(scope): message"`

## Rules learned

{rules}

## Limits

- Touch at most {max_files} files. `ninox {project} checkpoint` fails past that, so split the issue and report instead.
- No bulk edits: no blanket `sed`, no scripted deletions across files. Edit each file on purpose.
- You stop at {max_turns} turns. Run `ninox {project} checkpoint` after every working step. Your work is committed to this branch for you, and the last thing you write must be the handoff from the brief, even if you are not done. Before the handoff run `ninox {project} checkpoint --check` and quote it.
- Work only in this worktree: {worktree}
- Commit your work as `chore: checkpoint` right after setup and then at least once an hour, and before any long command: a usage limit or a reboot can end your session at any moment, and uncommitted files are the only thing that does not survive it. Never push; amend the checkpoint commits into proper typed commits at the end.
- Commit subjects are `type(scope): message` with the scope one of the project's `commit_scopes`: CI checks every commit on the branch, not only the PR title.
