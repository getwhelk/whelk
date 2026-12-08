# Releases and versioning

This file holds the full rules for one area. `AGENTS.md` holds the core rules
and names this file. A rule here binds as much as a rule in `AGENTS.md`.

`docs/RELEASING.md` holds the release process. `docs/ci.md` holds the
workflows, the secrets and the environments. These rules apply:

- Each shipping artifact has the version `<build>.0.0` (ADR-0175).
- The build number is the commit count, plus the offset in the `[build]` table
  of `whelk-release.toml` in the public history. `docs/ci.md` gives the scheme.
  The build number only increases.
- No commit moves the version. `scripts/train.py` computes it, and a person
  never types a version.
  - A nightly at `main` builds the version of its own build number.
  - A beta, rc or live tag builds the version that it names.
- Each release job starts with `train.py stamp`. The step writes the computed
  version into the manifests of the tree that the job builds, and commits
  nothing.
- Each channel comes from `main`. The ref of the run gives the channel: `main`
  is nightly, `beta-<build>` is beta, `rc-<build>` is rc and `v<build>` is live.
- Nothing deploys or releases unless a person or a schedule starts it. The
  schedules are in `release.yml` and `promote.yml`. A live promotion is a
  person.
- Each promotion waits for dg in the `release` environment. Each store step
  waits for dg in the `store` environment.
- A deploy takes a commit, so a rollback is a deploy, not a branch move.
- Never start a release run. dg starts them, or a schedule does.
- A job that signs or uploads to a store runs only on the self-hosted
  `whelk-release` Macs, and only from `release.yml`. A pull request never
  starts one.
