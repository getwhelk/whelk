# Legal drafts against the code

The drafts from counsel describe a product. This document compares each factual
claim with the code. It records the claims that are wrong, so that a later draft
does not add them again.

**Counsel owns the legal structure, and this repository owns the facts.** This
document is not a legal opinion. Each line is a claim about what the software
does, and the code that does it was the check.

## The direction of the mismatch is the surprise

**The drafts claim more data collection than the product does.** A policy that
claims too much is not the safe direction. It describes network calls that do
not exist. Thus it hides the strongest property of the product, and it is also
false.

Most of the items below follow that pattern. A second pattern is also present:
**copy that points at something that does not exist**. Examples are a portal, a
mailbox, a policy and a library.

## What the drafts get wrong

### 1. There is no license service to contact

The privacy draft: "The app periodically contacts our license service to
issue/refresh tokens; those requests include the license ID, seat assignment,
app version, and platform." The Teams draft: "per-seat license keys issued
through our license service and validated on Customer's devices."

**No client contacts a service.** `whelk-core/src/seat.rs` verifies the two-tier
chain against a key that is compiled into the app. `check_seat` has no network
access of any type, and the crate has no HTTP client. A seat lease refreshes
from the Whelk Server of the customer. The customer runs that server, and it is
never a Whelk service.

The Server of the operator is the only part that can reach the account. It does
so only when the operator stored a pull token at activation. Then
`whelk-server/src/pull.rs` sends one `GET /license` to `config::account_url()` on a
timer, to pull a renewed org license. The default is
`https://account.getwhelk.com`, and `WHELK_ACCOUNT_URL` can point it to a
different address. The request is one request, from a maximum of one machine for
each team. It is scoped to the subscription, and it carries no device identity.
It stops when the operator removes the token. Whelk still keeps no record of the
device that holds a seat.

This is the most important correction in this document. The draft invents a
recurring network request from every install. A product that puts privacy first
must not make this claim, because it claims more than the product does.

### 2. There is no update service

The privacy draft: "The app contacts our update service with app version,
platform, and OS version. Standard server logs (IP address, timestamp) are
retained [30] days."

**No client checks for updates.** Updates come from the App Store, Google Play,
the Homebrew cask and the direct downloads. The server is the exception. A
person runs `whelk server update` by hand, or the opt-in timer from the Linux
installer runs it. The command reads
`downloads.getwhelk.com/server-linux/<channel>/latest.json`, or
`server-macos/<channel>/latest.json` on a Mac, and gets a binary from the same
host. That host is first-party and anonymous, and it keeps the standard
Cloudflare edge logs. The AUP and the privacy page name it.

### 3. There are no crash reports or diagnostics, opt-in or otherwise

The privacy draft describes opt-in diagnostics, and it asks engineering to
verify the scrubbing. **There is nothing to verify.** No client has a crash
reporter, an analytics library or a diagnostics upload.

Because of this, there are also no crash reports to read. That is a gap in
operations, not a privacy feature. In both cases, the policy must not describe a
report pipeline.

### 4. There are no accounts

The privacy draft: "If you create an account or buy a Teams subscription…" and
"Delete your account from the app".

**There is no account.** There is no sign-up, no login and no user record. The
copy in the app says this in two places. Enterprise seats are on sale at
`account.getwhelk.com` (ADR-0189). A purchase makes a Stripe customer and a
license. It does not make a Whelk account.

### 5. The email address is not retained, which is stronger than the draft claims

**The account service stores no email address.** The service reads the address
from the Stripe event and gives it to the message that carries the licenses. The
service never writes the address. With the subscription as the key, the store
holds a team name, a team id, a seat count, the record and issue times, the
public and wrapped org sub-key, the sealed envelope, a pull token and the issued
license. The store never holds an email address.

### 6. The refund term must match the Enterprise terms

The Teams draft: "Except where required by law, fees are non-refundable and
there are no credits for partial months."

Teams does not exist (ADR-0139), so its draft does not apply.
Enterprise seats are on sale (ADR-0189). Their refund terms must show at the
point of purchase and also in the agreement. `site/enterprise-terms.html` holds
the draft that dg and counsel review.

### 7. The drafts describe a paid plan with the wrong price

**Enterprise seats are the only paid item** (ADR-0189). The price is $25 for
each seat each month, or $250 for each seat each year. There is no seat minimum,
no volume tier and no trial. A draft must state this price and no other.
`docs/facts.md` F4 holds the price.

### 8. There is no account portal

**There is no Whelk portal.** The account service serves four routes and its
self-hosted fonts. The routes are the root page, which sells seats, the
webhook, the license pull and a health check.
Its test makes sure that every path that a person can guess for a portal gives 404. A customer cancels and updates a card through Stripe, from a link on a
Stripe receipt.

Thus copy that sends a customer to a billing portal tells them to use something
that does not exist. For this reason, a test fails on that sentence in the
dunning email.

### 9. The contracting entity is Grazier Ventures LLC d/b/a Whelk

ADR-0139 gives the entity. Write "Grazier Ventures LLC" on a served page. Do not
write the name of a different company.
Grazier Ventures LLC is a Wyoming limited liability company (dg, 2026-10-03).
Every served page names the entity, and `protocol.html` and the changelog also
name it. The footer of the legal pages links to `/protocol`. Thus a reader who
goes there from a legal page must not see the name of a different company.
`protocol.html` is generated, so make the fix in `xtask build-docs-tech` and not in
its output.

`xtask lint-colophon` holds the entity name that a footer must show. Its
`ENTITY` pattern excludes only `<`, so it also holds the exact spelling. An
earlier pattern also excluded `.`. That pattern read a name with and without a
final period as the same string, and it could not find the important difference.

**The repository cannot show the state of the DBA filings.** Confirm them with
dg before a page relies on them. A page can name the correct company, but that
does not give the company the right to trade under the name on the page.

### 10. "Admin Server" is not the name

The name is **Whelk Server**. Documents used "Admin Server" and "administration
server" in the past. Neither of them is the name.

### 11. The Play channel's telemetry must be disclosed, per channel

The Google Play build includes ML Kit, which brings the Google data-transport
component. ML Kit is the only public path to Gemini Nano. The direct-download
build contains no Google service library. An automatic check verifies this
against the classpath and the shipped package.

The app ships on both channels. Thus a privacy policy for the app must say which
channel it describes. It must also say that the Gemini Nano tier is the reason
for the difference.

### 12. Name only a mailbox that receives

`privacy@getwhelk.com`, `security@getwhelk.com` and `legal@getwhelk.com` exist
in Google Workspace, and mail to them is routed. Each one has a specific use:

- `privacy@` receives a deletion request and a California rights request.
- `security@` receives a vulnerability report. `privacy.html` and `aup.html` name
  it.
- `legal@` receives the entity notice and a notice of a change to the terms.

**Every footer keeps `hello@getwhelk.com`.** `xtask lint-colophon` holds that
contract, so the gate fails on a page with a different footer address.
`privacy.html` also keeps `hello@` in its body. A reader can have a question that
is not a rights request, a vulnerability or a notice, and that reader also needs
a mailbox.

This is the most costly type of dead link. A privacy policy names the mailbox
that the law requires to receive a rights request. If the mail bounces, the
person still made the request. **Prove each mailbox with a test message.** MX
records and an SPF include prove that Google serves the domain. They do not prove
that a specific mailbox accepts mail.

## What is published, and what is not

Published: `site/privacy.html` and `site/aup.html`. The terms page was removed
with the paid seats (WHK-1214), and `/terms` redirects to `/pricing`.

Counsel still has these documents, and they are not published: the beta test
agreement and the EULA.

**The published text is the draft of this repository.** It comes from the draft
of counsel, with the facts corrected. Three clauses of the AUP named things that
did not exist, which is the dead-link type again:

- A security disclosure policy.
- Rights in a `libwhelk` that did not exist at that time. It exists now, see
  `docs/libwhelk-open-source.md`.
- Trademark guidelines.

The page now states each of these directly.

**The AUP governs the free tier.** For this reason, it is published and not held
with the other documents. No subscription agreement applies to a free user. Thus
an unpublished AUP gives the largest group of users no stated rules. The pricing
page links to the AUP for this reason.

**The AUP is for information only.** Its enforcement section claims only what an
operator already has: the right to refuse service. For a license matter, it
points to the terms of that license, and none is sold today.

**Never bind a reader to a document that the reader cannot read.** While the AUP
was unpublished, the removed terms page bound the reader to it three times: in
the restrictions, in the indemnity and in the precedence ladder.

## What this does not claim

The pages keep the structure from counsel, with the facts corrected. **Counsel
has not reviewed them.** The warning in the legal package still applies: an
AI-assisted draft of legal text is only a start point. Duncan decides when to
deploy them. A green branch does not make that decision.
