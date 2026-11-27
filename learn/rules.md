# Rules learned from mistakes

Each entry is a rule, the check that would have caught the mistake, and where it happened. Dispatch puts every `Rule:` line into the builder prompt. A rule without a check is a request, so add the check when one is possible.

## Never search generated output

Rule: Decide from the checked tree, never by searching the emitted C text (`.contains(` or `.find(` on emitted code).
Check: ruru lint rule `emitted-c-search`, scoped to compiler/src/emit_c*, fails the line that did it in #131.
Happened: ruru #131, `shown_parameter` tested `RURU_TAKE(<param>)` in the emitted condition.

## Shipped means committed

Rule: Work counts as shipped only when it is committed. Run `ninox <project> checkpoint --check` last and quote its output with `git status --short` and `git log --oneline -3` in the handoff; a dirty tree or no commit is not a handoff.
Check: `checkpoint --check` fails on any uncommitted file or when the branch has no commit ahead of the base; `checkpoint` itself fails if the tree is still dirty after its commit.
Happened: RUR-289 part 1, a builder reported done with 16 files staged and uncommitted.

## Fix the cause on the second repeat

Rule: When a kind of bug shows up a second time, fix the cause (one rule in one place), not the shape that was reported.
Check: after the second find, the ticket's done-when says "one definition of the rule" and the verifier greps for a second definition; an exhaustive match with no `_ =>` makes a new case force a decision.
Happened: RUR-210, RUR-284 and RUR-286 each patched one more shape of "a type still holds a type parameter"; RUR-288 replaced them with `Type::parts`.

## Two fix rounds, then ask

Rule: At most two fix rounds on a ticket. On a third, stop and ask the lead "narrow or continue?" before spending more.
Check: the builder prompt states it; the lead sees the round count in each handoff.
Happened: ruru #131, four builder rounds (about 355k tokens) for an error-message feature.

## Match the verifier to the risk

Rule: A full verifier pass for checker, emitter and runtime changes; a short pass for hint text, docs or parser-only error wording; none for changes that only touch golden text.
Check: the ship step records which pass ran.
Happened: the cost trend in metrics/scorecard.md.

## Never branch on a diagnostic's message text

Rule: Never decide anything from a Diagnostic's message text (`.message.starts_with(`, `.ends_with(`, `== CONSTANT`); give the diagnostic a typed cause and decide from that.
Check: ruru lint rule `message-text-branch` fails an added line under compiler/src that branches on `.message`; tests that assert a message are allowed.
Happened: ruru #133, `body::refined` rewrote errors by matching their wording, so rewording a message would have silently broken it; the lead found the same pattern in parser.rs.

## A guarantee needs a failing call for every way to call

Rule: A new guarantee needs a golden with a failing call for every way a function can be called: plain, method, `init`, generic, `take`, and a function that takes a block (`yields`). A guarantee tested only on plain functions is not tested.
Check: the verifier's first item is to write the failing call for each call shape and report which ones do not fail; a builder's handoff lists the call shapes covered.
Happened: RUR-289 part 1, entry `when`, ranges and named parameters were never checked on a `yields` function because the inlining code never emitted them; found by the 2c verifier, a week after part 1 merged.

## Merge one, then test the next on the new main

Rule: When several PRs are ready at once, merge one, then build and test the next on top of the new main before merging it. Never merge two PRs that were each tested only alone.
Check: none yet. `land` could refuse when origin/main has moved since the PR's last `review` run, so the gates always ran on the tree that gets merged.
Happened: ninox #12 added a gate state and #13 added a match over gates; each built and passed alone, and together main did not compile until #14.

## Before timing a perf change, compare the binaries

Rule: Before timing a perf change, hash the before and after binaries and skip the timing when they are identical. Interleave the runs (alternate which side goes first). Report `perf stat` instruction counts next to wall time. Never call a difference real from sequential runs.
Check: none yet. The bench script written for RUR-290 (hash check, interleaved runs, instruction counts, panic call sites left in the -O2 binary) lives in a session scratch directory; move it into ruru-bench so the check is a command, not a request.
Happened: RUR-290 slice 3, `loops` showed 8% slower from sequential runs. The two binaries were byte-identical, because the C compiler had already removed the checks; five of the seven bench programs compile to identical binaries before and after.

## Builders never use git stash

Rule: Builders never use `git stash`. The stash is shared by every worktree of the repository, so a `pop` can apply another branch's entry.
Check: none yet. A hook that refuses `git stash` in a builder session would be one.
Happened: RUR-292, a builder ran `git stash` and `git stash pop` in its worktree; the pop applied an old entry (`rur186-wip`) from another branch and left conflicts in three xtask files. It restored them from HEAD, and the entry is still in the shared stash.

## A proof relies only on what the checker guarantees

Rule: A proof may only rely on facts the checker guarantees. For each fact the prover uses, list the checker rule it depends on, as data in `verify.rs` (a named table; comments are banned), so a hole in the checker's rule is a hole you can see.
Check: a unit test in ruru that every fact kind the prover can learn has an entry in that table, and an audit-mode golden for every entry's aliasing or mutation hole.
Happened: RUR-290. A field fact relied on "a method that does not change `self` leaves its fields alone", but the checker accepted `c.go(mut c)` for a Copy class, where the argument aliases the receiver. The wrong proof was merged in slice 2 and found by a reviewer on slice 4: the call died with SIGFPE (RUR-310 is the checker rule, the prover now drops field facts in any method with a `mut` parameter).

## A verifier sweep builds, never only checks

Rule: A verifier sweep over the corpus runs `emit-c` and builds the programs (and runs the new ones under the sanitizers), never only `check`. The emitter can panic on programs the checker accepts, and a change that adds work to every function or closure must have one golden that covers every kind of type it touches.
Check: the verifier brief compares `emit-c` output and exit codes between the base binary and the branch over every case, example and std file; a change to the emitter that walks types needs a golden covering each variant of the type enum.
Happened: RUR-256 slice 1. `environment_clone` was generated for every capturing closure, and `clone_value` had no arm for a Channel, so any `fn` capturing a Channel crashed the compiler (`unreachable!`). `ruru check` exited 0 on it, the builder's check-only comparison and its tests missed it, and the verifier found it by running `emit-c`.
