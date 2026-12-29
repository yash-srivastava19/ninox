# ninox (pre-alpha)

Ninox is a small, configurable Rust harness for coordinating coding agents around a Git project. It creates isolated worktrees, runs project-defined checks, records review results, and ships changes through a pull request workflow.

**Pre-alpha:** commands, configuration, and ledger formats may change. Use it on a project where you can review every change. Ninox does not decide whether code is correct, and a recorded verifier name does not mean a verifier was run unless the command output confirms it.

## Requirements

- Rust 2024 toolchain
- Git and GitHub CLI (`gh`) authenticated to the account that owns the target repository
- A working directory for ninox and a separate Git checkout for each configured project
- Optional: Claude Code, Codex CLI, or Grok CLI for dispatching builders
- Optional: a tracker API key if the project's configuration uses a tracker

## Build and test

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release
```

The binary reads project definitions from `projects/<name>.toml` in the ninox checkout used to build it. Start with `projects/ruru.toml` as a reference and make a project-specific definition for your own repository. Set its repository path, forge, base branch, gates, ship limits, and tracker settings. Paths are resolved relative to the ninox checkout unless they are absolute. Keep credentials out of this repository; configure the env file named by the project tracker settings.

Install the built binary on your `PATH`, for example:

```sh
install -Dm755 target/release/ninox "$HOME/.local/bin/ninox"
```

## Basic workflow

Run commands from the ninox checkout and pass the configured project name:

```sh
ninox <project> pr
ninox <project> dispatch <ISSUE-ID> --runner codex
ninox <project> checkpoint --check <worktree>
ninox <project> review <PR-NUMBER> --runner grok
ninox <project> ship <ISSUE-ID> "feat(cli): describe the change" --text FILE
ninox <project> land <PR-NUMBER>
```

Dispatch creates a branch and worktree under the ninox cache, writes a prompt, and starts the selected builder. Check its final report and the worktree yourself. Review runs the configured gates and records a review event; `--runner` labels that event and does not launch a verifier. Run a verifier separately when your process requires one. Ship runs the project's configured ship gates, commits, pushes a branch, and opens or updates a PR. The optional `--text FILE` is the PR's text; keep the file outside the worktree. Without it, the PR holds only the issue and the check result. Land reviews and merges through the configured forge workflow; understand its cleanup behavior before using it. With `--without-ci`, land excuses a failed check only if the forge never started it for the reason in `[review.unstarted]`, and only when every changed file is on that section's safe list; every gate still has to pass.

Useful read-only commands include `ninox <project> pr`, `ninox <project> ledger`, `ninox <project> tokens`, and `ninox <project> runners`.

## In a cloud session

With the project's repositories next to this one, `./scripts/cloud.sh` installs what the gates need, builds ninox and puts it on your `PATH`. Run it once per session. After that:

- `ship` and `checkpoint` act on the worktree you run them in.
- Without a tracker key, `dispatch RUR-n --text FILE` takes the issue from a file, with the title on its first line. `land` merges and cleans up, then says which issue to close by hand. A key can also come from the environment variable named in the project's tracker settings.
- `NINOX_LEDGER` names this machine's ledger file. Reports read every `.jsonl` file in its folder, so machines that share a folder share a ledger.

## Configuration and limits

The checked-in example is specific to the ruru language project. Ninox does not yet provide the planned `init`, `doctor`, or external per-project configuration directory. Each project needs a TOML definition in `projects/` and project-owned gate scripts. Read the configuration and command implementation before adapting it.

Ninox is not an autonomous agent or a correctness guarantee. It does not independently validate model claims; configured commands and human review provide that evidence. Keep agent permissions scoped to the project, review diffs before merging, and do not enable automatic merging until you have tested the policy on disposable branches.

## License

MIT OR Apache-2.0, as declared in `Cargo.toml`.
