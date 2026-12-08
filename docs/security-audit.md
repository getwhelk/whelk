# Security audit

This audit reads every shipped surface. It checks each surface against the
tenets and against the usual controls that a security team of a buyer asks
about.

## What this is not

**This audit is not a penetration test.** Nobody exploited anything here. Each
claim comes from the code or from a run.

**This audit does not report again what the issues already hold.** The security
issues are the list of known work. A copy of them here adds length
and tells nobody anything new. Instead, the audit checks each issue against
`main`, because the status of an issue is a claim and the code is the fact.

**This audit reads `main` and nothing else.** Open branches are out of scope,
even when they are almost ready to merge. This rule is important: a control that
exists only on a branch is not a control that a buyer has. Where a property
holds only on a branch, say so and name the branch. Do not list it with the
controls that ship.

## Verified sound

This section exists because an audit that lists only faults tells a reader
nothing about the parts that the reader trusts.

| control              | what was checked                                                                                                                                                                   |
| -------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Stripe webhook       | Constant-time signature compare, five-minute timestamp tolerance, both with the attack they prevent written beside them. A forgery gets 400, not 5xx, so Stripe does not retry it. |
| Hub authentication   | Bearer on every route, on by default. Constant-time compare. An empty bearer is rejected, because `Authorization: Bearer ` would otherwise authorize.                              |
| Account service data | KV holds no email address. It holds the signed org license under `license:<subscription>`, a pull token (in the record and as a `pull:<token>` key), the wrapped org sub-key, the sealed sub-key envelope, a passphrase that expires after one hour, and a pending seat count. Nothing is logged: the service has no `console` call. |
| License handling     | The store keeps the minted license token under `license:<subscription>`. The record under the subscription key holds the team name, the team id, the record time, the sub-key public key, the wrapped sub-key, the sealed envelope, the pull token, the seat count and the issue time. |
| Transactional email  | Text only, with no HTML part, so there is no tracking pixel and no rewritten link.                                                                                                 |
| Client-side rows     | `FLAG_SECURE` is set in `WhelkActivity` with the reason beside it. `ServerStore` chooses Keychain accessibility per item rather than one blanket setting.                           |

## Scanning posture, and what to tell a buyer

**No CI job runs static analysis.** GitHub is the origin. Secret scanning,
push protection and Dependabot are settings of the GitHub repository, and this
repository cannot prove their state. `docs/ci.md` lists what CI runs. Do not
describe this repository as statically analyzed, or as protected by a setting
that `docs/ci.md` does not name.

GitHub gives secret scanning, push protection and Dependabot to a private
repository at no cost.

**A measurement is the reason that static analysis was removed.** The Swift part
of the GitHub default setup took a mean of 29.5 minutes for each run. The full
`CI` workflow took about 19 minutes. The scan ran on a macOS runner, on each
pull request and on each push. It found eight alerts. Five alerts were false
positives on secret _names_, not on values. The other three alerts were real,
and they were all the same finding: two deploy workflows declared no
`permissions:` block. No alert came from Swift, which is the language that took
the 29.5 minutes and holds almost all of the code.

This repository now follows this rule: **compare the cost of a check for each
pull request with what the check actually finds.** Do not propose a static
analysis that runs on every change without that number.

A cheaper check replaced the scan: a lint script that refused a GitHub workflow
with no `permissions:` block. CI later moved to a different system, and that
script was removed. CI is now on GitHub Actions again.

**Code scanning is not a repository setting here.** It is one field on the
enforced organization configuration `getwhelk-org-config-1`. The switch at the
repository level has no effect. GitHub answers "Code scanning default setup
cannot be modified. This setting is controlled by organization administrators."
A change to it needs the `admin:org` scope.

**One scan is still on.** A second scan with the name "Code Quality" runs next
to the security scan, for `javascript-typescript` and `python`. It has no field
on the organization configuration and no REST API. Thus a person must turn it
off by hand in the settings of the organization. It adds about 2.7 minutes of
duplicate work for each commit, and it is not on the critical path.

## What a buyer will ask that this cannot answer

State these items clearly, so that a buyer does not find them in a call.

- **No third-party penetration test.** Nothing here is independent.
- **No static analysis**, by decision, for the reason that the measurement above
  gives.
- **No SOC 2.** The work for it is with the Enterprise work, and the pitch does
  not claim it.
- **The `play` channel ships Google's Clearcut** through ML Kit. This item is
  filed and decided. The correct statement is per channel: a machine check
  proves that the `foss` build contains no Google service library, and no
  check proves this for the `play` build.

## Standing rules this audit produced

Each rule stays here because a read of the code found it, not a report. Each
rule also applies to more surfaces than the surface where it was found.

- **A dispatched workflow input gets to its script through `env`, never through
  the script body.** If not, a value such as `'; …` can escape the script. The
  boolean inputs and the constrained choices are safe by type. That is not a
  reason to interpolate them: the next input that a person copies from a
  neighbor will be a string.
- **Do not document a retention that does not occur.** Assume a document says
  that a customer address is kept for a short time and then deleted. An auditor
  reads that as the schema to expect. If the code reads the address from the
  event and gives it directly to the send, say that. A pessimistic statement is
  the safe direction, but it is still incorrect.
- **A control on a branch is not a control that a buyer has.** Do not list it
  with the controls that ship.

## Method

An audit describes one commit. A new audit is a new pass over `main`, not an
edit to the last audit. A baseline that moves with the branch claims a read of
code that nobody read. Thus the hashes stay, and each hash names what was read
at that commit:

- `04c61678`: every route on both Workers. The authentication of the hub and
  its bearer comparison. Every workflow, for `pull_request_target`, for unpinned
  actions and for command injection. The KV writes and the logs of the account
  service. The client-side rows above, against the shipped code.
- `d1522392`: the checkout limiter and its suite (the checkout removal,
  ADR-0129, removed both). The `security_and_analysis` and code-scanning state
  of the repository, through the API.
- `be30d260`: the runs of the `Analyze` check on the last eight commits on
  `main`. The code-scanning default setup, and the organization configuration
  that controls it.

The three hashes are a sequence of passes, not one pass. For this reason, the
list keeps them apart. The second and third passes read what changed after the
first pass and did not read the remainder again. Each control in this document
was read at the commit next to it, and at no other commit.
