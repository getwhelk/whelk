# Changes

This file holds the full rules for one area. `AGENTS.md` holds the core rules
and names this file. A rule here binds as much as a rule in `AGENTS.md`.

## Changes

`getwhelk/whelk` on GitHub is the origin. Each change lands through a GitHub
pull request. The maintainers review it, and a maintainer merges it.

A pull request is a full solution. Review and test it on the branch before you
open it.

1. Do the full work first.
2. Read your own diff and fix what you find.
3. Run `scripts/precheck.sh` until it is clean.
4. Push the branch to `origin`.
5. Open the pull request with `gh pr create`.

The flow has these steps:

1. Open the pull request. Fill in each item of the template.
2. Answer each review comment.
3. A maintainer approves.
4. A maintainer merges with a squash merge. An agent never merges.

Use these commands:

```bash
git checkout -b fix/short-description main
# do the work, commit at each milestone
scripts/precheck.sh
git push -u origin fix/short-description
gh pr create --fill --base main
```

- If the pull request relates to an issue, write `Refs #123` in the pull request
  body.
- Do not write `Closes #123` or `Fixes #123`. A maintainer closes the issue
  after a check of the result.
- Write no `Closes:` line in a commit message.
- A contributor from outside signs the CLA one time. `CONTRIBUTING.md` gives the
  step.

### Branch names

Use `feature/short-description` for a feature and `fix/short-description` for a
fix. Start each branch from `main`.

### One branch at a time

Work on one branch. Get it merged. Then start the next branch. Use parallel
branches only for work that cannot touch the same files and cannot depend on
each other. That case is rare.

1. Do not collect open pull requests. The review is the slow step. Land one pull
   request before you open the next.
2. Never start a branch from another feature branch. If B needs A, A is not
   finished. Finish and merge A, or make the work one pull request.
3. Never merge `main` into a feature branch. Rebase onto `main`, then push with
   `git push --force-with-lease`.

### A shared fix lands on `main` first

These fixes go to `main` as their own small pull request:

- A fix to the CI workflows (`.github/workflows/`).
- A fix to `scripts/**`.
- A fix to `whelk-core/`.
- A fix to a shared type.

Other branches get the fix by rebase. Never apply the same fix manually to two
branches.

This rule is only for a fix that other branches in flight need. It is not a
reason to split one job. When one instruction needs such a fix and no other
branch is in flight, the fix stays in that one pull request. Never move the
shared part to its own pull request to merge it sooner.

### What this rule forbids

- Do not open a pull request to find out if it works. Run the checks on your
  machine first.
- Do not split one solution across many pull requests. One instruction is one
  pull request. A different subsystem, a shared fix, a faster part, or a part
  that needs a slow check is not a reason to split. Only a real external blocker
  splits a pull request. A pull request that needs a follow-up to be correct is
  one pull request. Land the model, the storage, the UI and the copy together,
  on each platform that the tenets name.
- Do not say "not in this change" for work that the pull request made. If your
  diff opens a gap, close it. File an issue only for work that the pull request
  found and does not depend on. File that issue before you open the pull
  request.

### Review your own branch first

Read the full diff as a reviewer. Do not read it as the sum of the edits that
you remember. Look for these problems:

- A comment that no longer matches the code below it.
- A claim in a doc that the change made false.
- A wire value with one spelling on one platform and a different spelling on
  another.
- A new check that does not fail on the bug that it exists to catch.
- A sentence that a user reads and that says more than the code knows.

`scripts/precheck.sh` is the minimum, not the target. It proves that the checks
compile and pass. It cannot prove that the change is complete.

- A logic bug with no test passes precheck and CI. Write the test that is not
  there in the same pull request.

### Find the cause of a CI failure from the record

GitHub Actions runs CI from `.github/workflows/`. `docs/ci.md` describes the
workflows. Read the record with `gh`:

```bash
gh pr checks <number>
gh run list --branch <branch>
gh run view <run-id> --log-failed
```

Read the record before you name a cause. Do not call a failure a flake, a hang,
a timeout or a regression until the record proves it.

1. Get the status and the end of the log of the job that failed.
2. Find if the job failed, stopped by cancel, or stopped by timeout. Each has a
   different cause and a different fix.
3. If one job fails, the run can cancel the other jobs. A cancelled Apple job
   tells you to read the job that failed, not the Apple job.
4. Quote the log line that proves the cause. A cause with no quote is a guess.
5. If a fix fails, reproduce the same failure on your machine before the next
   try. Never push a second guess.

### Never merge on a green check alone

Read each review comment on the pull request. Fix it, or reply on the thread
with the reason to defer it.

- A green check proves that the code builds and the gates pass. It does not
  prove that a review occurred or that the change is complete.
- Resolve each review thread before a maintainer merges. Reply with the fix or
  the reason, then resolve the thread.

### Merge rules

`main` is a protected branch. A merge of an approved pull request by a
maintainer is the only way to change it.

- Rebase onto `main`. Keep the history linear.
- A maintainer merges with a squash merge. The pull request title becomes the
  commit subject, so write it in the imperative mood, under 72 characters.
- Only a maintainer merges. That is the protection. No agent can go around it.
- If a merge stops on these rules, tell the maintainer in the pull request. Do
  not start a long flatten and rebase without a word.
