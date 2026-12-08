# Issues and the roadmap

This file holds the full rules for one area. `AGENTS.md` holds the core rules
and names this file. A rule here binds as much as a rule in `AGENTS.md`.

GitHub Issues on `getwhelk/whelk` track the work. The public roadmap is the
GitHub Project of the `getwhelk` organization, which reads from those issues.

- The roadmap is in GitHub Issues and nowhere else.
- Never make a local roadmap file, a tracker, a sync note, or a section in
  another document that lists open work. A second list drifts from the issues,
  and a reader trusts it by mistake.
- A document in `docs/` answers a question that an outsider asks, or it records
  a decision and the reason. It can say in one sentence that a thing is not
  built. It cannot hold the list of work to do about it. File an issue for that
  work.

## Find work

Use `gh` to read the issues. Read the issue itself, with its comments, before
you start. Never work from a summary of it.

```bash
gh issue list --label "good first issue"
gh issue list --label bug --label "client:android"
gh issue list --assignee @me
gh issue view 123 --comments
```

- Read the issue again before you make a claim about it. Issues change while you
  work. Never report a status from a list that you read earlier in the session.
- If you want to work on an issue, write a comment on it first. A maintainer
  assigns it to you. This stops two people from doing the same work.
- An issue with the `needs-triage` label has no decision yet. Wait for a
  maintainer to triage it before you start.
- An issue with the `blocked` label waits on something. Do not start it. The
  issue body says what it waits on.

## File an issue

Use the issue forms in `.github/ISSUE_TEMPLATE/`. They ask for the facts that a
maintainer needs.

```bash
gh issue create --template bug_report.yml
gh issue create --template feature_request.yml
```

- Search first. Add to an issue that exists before you file a new one.
- A title is the work itself. Make it specific and complete. Do not use prefixes
  like `macOS:` or `Bug:`. Labels hold that information.
- Write the definition in the body: what, why and scope. For a bug, give the
  steps, the result that you expected and the result that you got.
- Report a security problem in private. Never file a public issue for it.
  `SECURITY.md` gives the steps.
- Never file a "Decide whether…" issue. Put the question on the issue that needs
  the answer.

## Labels

Labels hold only metadata. Put all sentences in the issue body.

| Group    | Labels                                                                                                 |
| -------- | ------------------------------------------------------------------------------------------------------ |
| Type     | `bug`, `feature`, `docs`, `security`                                                                   |
| Area     | `client:apple`, `client:android`, `client:linux`, `client:terminal`, `server`, `core`, `libwhelk`, `site` |
| Priority | `P0`, `P1`, `P2`, `P3`                                                                                 |
| State    | `needs-triage`, `blocked`, `needs-info`                                                                |
| Help     | `good first issue`, `help wanted`                                                                      |

- A maintainer sets the priority. The issue forms set `needs-triage`, and a
  maintainer removes it at triage.
  - `P0` blocks the current focus.
  - `P1` is important and soon.
  - `P2` is a real defect with a workaround.
  - `P3` is cleanup.
- An area label names where the work lands. A feature gets the labels of each
  client, because a feature ships on every client (tenet 5).
- Use `hardware` for a bug that needs real hardware to reproduce.

## Decisions

`docs/decisions/` holds the architecture decision records (ADRs). Read them
before you propose a change to the architecture or the scope, or a reversal of
an earlier approach.

- A recorded decision is binding. Cite it and obey it.
- To overturn a decision, open a pull request that adds a new ADR with
  `supersedes` set. The maintainer accepts or rejects it.
- Never edit the body of an accepted decision. Never delete a decision.

`GOVERNANCE.md` describes how the maintainer makes decisions.

## Milestones are in the issues

No document in this repository says what a milestone holds, when a thing ships,
or which release gets a feature. Only the issues and the roadmap answer those
questions. A copy in a document is a second answer that drifts, and then people
believe it.

- A repository document states what is built, in the present tense. It says
  nothing about when other things ship.
- When you need the milestone, read the issue.
- Do not repeat a milestone number on anything that a reader sees.
- A named exclusion is a product fact, and it stays. It is about what Whelk
  does, not when. These are the exclusions:
  - macOS is only a client. It never manages a model or a server.
  - Tailscale is a permanent partner.
  - Whelk never builds a mesh or a coordination server. Tenet 3 states the full
    rule.

## Done means complete

- An issue is complete when each part of it is built and merged to `main`. Part
  of a feature is not the feature.
- The issue stays open while any of these remains:
  - A file to write.
  - An audience to cover.
  - A platform to do.
  - A decision to make.
  - A branch to land.
- A pull request that passes CI but is not merged does not complete the issue.
- If a check needs hardware or a person to look at the UI, say so in the pull
  request. The maintainer does the check and closes the issue.
