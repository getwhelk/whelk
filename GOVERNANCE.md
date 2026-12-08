# Governance

This page tells you who decides what goes into Whelk, and how.

## Ownership

Grazier Ventures LLC owns Whelk: the code, the name and the marks.
[`LICENSING.md`](LICENSING.md) gives the license of each path.
[`TRADEMARK.md`](TRADEMARK.md) limits the use of the Whelk name, mark and logo.

## The maintainer

Whelk has one maintainer, Duncan Grazier
([@itsmeduncan](https://github.com/itsmeduncan)).

The maintainer does these tasks:

- Sets the direction and the roadmap.
- Triages issues and sets their labels and priority.
- Reviews and merges pull requests. Only the maintainer merges.
- Accepts or rejects architecture decisions.
- Starts each release.
- Enforces the [code of conduct](CODE_OF_CONDUCT.md).

[`.github/CODEOWNERS`](.github/CODEOWNERS) requests a review from the
maintainer on each pull request.

## How decisions are made

Most decisions occur in an issue or a pull request. Anyone can propose a change,
give a reason, or object. The maintainer makes the final decision and writes the
reason in the thread.

A decision that changes the architecture, the scope or a tenet becomes an
architecture decision record (ADR) in [`docs/decisions/`](docs/decisions/).

1. Open an issue that states the problem and the options.
2. Add a proposed ADR in a pull request. `docs/decisions/README.md` gives the
   format.
3. The maintainer accepts or rejects it in the pull request.

An accepted decision is binding. To change it, record a new decision that
supersedes it. Nobody edits or deletes an accepted decision.

The tenets in [`docs/agent-rules/tenets.md`](docs/agent-rules/tenets.md) bind
each decision. A proposal that breaks a tenet must first change the tenet
through an ADR.

## The roadmap

GitHub Issues hold the work, and the GitHub Project of the `getwhelk`
organization shows the public roadmap. No other list of planned work exists.

## New maintainers

The project can add a maintainer when a contributor shows sustained, careful
work over time. The current maintainer invites the person. This page changes in
the same pull request that adds the person to `.github/CODEOWNERS`.
