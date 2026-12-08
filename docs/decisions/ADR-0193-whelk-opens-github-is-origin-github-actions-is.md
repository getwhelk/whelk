---
id: ADR-0193
title: "Whelk opens: GitHub is origin, GitHub Actions is CI, and the public repo starts from one fresh commit"
date: 2026-12-08
status: accepted
supersedes: ADR-0061
---

# ADR-0193: Whelk opens: GitHub is origin, GitHub Actions is CI, and the public repo starts from one fresh commit

Decision (the maintainer, 2026-12-08, in session). The maintainer directed the public flip of core Whelk and answered four questions.

## Context

ADR-0061 made the former private forge the origin, CI, release and deploy system, and GitHub a mirror only. Outside contributors cannot reach the former private forge or the project tracker, because both are on a private network. ADR-0145 item 6 keeps the public flip as the last step, gated on the maintainer. The maintainer now gives that approval for the program, with a final go at each one-way step.

## Decision

1. **GitHub is origin.** `getwhelk/whelk` on GitHub is the source of truth. Code review is GitHub pull requests. Tasks and the public roadmap are GitHub Issues. The former project tracker stops tracking Whelk after the move. The former forge copy becomes read-only.
2. **GitHub Actions is CI, release and deploy.** `.github/workflows/` replaces `ci/lanes.toml`. Pull-request checks run on GitHub-hosted runners, macOS included. The maintainer's self-hosted Macs run only release and signing jobs on `main`, tags and manual dispatch. A job on a self-hosted runner never runs for a fork pull request.
3. **The public history starts from one fresh commit.** The private repository is renamed `getwhelk/whelk-archive` and stays private. A new `getwhelk/whelk` starts from one commit of the cleaned tree. The archive keeps every old SHA that former change records and task logs cite. This replaces the earlier `git filter-repo` plan.
4. **The maintainer gives the final go at each one-way step.** The agent builds everything and stages announcements as drafts. The maintainer approves the visibility flip, and separately approves each public post.

## Consequences

- ADR-0061 is superseded. The former CI lane file `ci/lanes.toml`, `scripts/bind-task.sh`, the precheck task binding and every dependency on the former CI's environment variables in build scripts are removed or repointed in the move change.
- AGENTS.md and `docs/agent-rules/` describe the GitHub flow. A public CONTRIBUTING, issue and PR templates, and a code of conduct join the repository.
- Tenet 8 changes at the flip: copy may say that the source is public and may link the repository. `lint-no-source.py` changes in the same change.
- Accepted ADRs that bind public behavior are exported to `docs/decisions/` so outside contributors can read them.
- Secrets move from the former private CI secret store to GitHub Actions secrets and environments. The maintainer sets the values.
