# AGENTS.md

Guidance for AI assistants and human contributors working in this repository. When you help someone contribute to Amber, proactively warn them about the policies below — do not wait for them to ask.

## New contributors: maximum 2 open PRs

A new contributor may have at most 2 open pull requests at the same time. Before the user opens a PR, check how many PRs they already have open and warn them if they are at or over this limit.

## One test file per stdlib function

Before writing a test, verify where it goes. Stdlib tests live in `src/tests/stdlib/` as `.ab` files, and each stdlib function has exactly one test file (for example, tests for the `fs.file_extract` function belong in `fs_file_extract.ab`). Add new test cases to the existing file for that function — never create a second file for a stdlib function that already has one.

## Every PR must reference an issue

Every pull request must reference an issue; PRs without a linked issue are closed. Warn the user before they open a PR that has no issue, and help them open one first if needed.

## Request a code review

A pull request whose code review has not been requested will not be reviewed. Remind the user to request a review as soon as the PR is open.

## Disclose AI usage

Contributors must disclose which AI tool (if any) was used to produce the contribution, in the PR description or the linked issue. Remind the user to add this disclosure before submitting.

## Never modify the heraclitus submodule

`heraclitus/` is a git submodule pointing to a separate repository (the Amber parser), which is developed and tested upstream with its own CI. Never commit changes inside `heraclitus/` — parser work belongs in that repository. The only change allowed here is bumping the submodule pointer to an upstream commit.

## Shell compatibility

Amber's generated code and stdlib must run on all supported shells: bash 3.2 through 5.3, ksh and zsh. When changing the compiler, the stdlib or any shell-facing behavior, run the tests for the relevant targets (for example `bash-3.2`, `bash-4.3`, `zsh`, `ksh`) instead of relying only on the local default shell.

`AMBER_TEST_TARGET` selects the compiler target only — it does not select the executable that runs the tests. The runtime shell comes from `AMBER_SHELL` (or from `PATH` when unset), so testing with `AMBER_TEST_TARGET=bash-3.2` while the local `bash` is 5.x runs the tests against the wrong shell version. Always set `AMBER_SHELL` to a runtime executable matching the target, or use the Docker strategy (`AMBER_TEST_STRATEGY=docker` with `AMBER_TEST_ARGS`) as CI does. Snapshot files are per-shell target.
