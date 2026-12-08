# Does Whelk send your data to Apple through Siri?

This page answers one question: when you use Siri AI, Spotlight or App Intents
with Whelk on an Apple device, what can reach Apple's servers?

The short answer: Whelk sends nothing to Apple by itself. Apple's systems can
read only what you turn on, and Whelk keeps that to a title and a short summary.
A transcript never enters any Apple index.

This page is the rule for the defaults of the Spotlight index and the App
Intents. Read it before you change either default.

## How Apple's system works

Apple's Siri AI uses Apple Foundation Models. The models run on the device and
on Apple's servers through Private Cloud Compute (source: Apple Newsroom,
"Apple introduces Siri AI", 2026-06). Apple states that the Spotlight index and
the App Toolbox work entirely on the device (same source).

Apple states that Private Cloud Compute does not store a person's data and makes
it accessible to no one, and that a device refuses a server whose software does
not match the published build (sources: Apple Newsroom, same post;
apple.com/apple-intelligence).

For the semantic index, Apple's WWDC26 session 343 ("Explore advanced App
Intents features for Siri and Apple Intelligence") says `indexAppEntities` on
`CSSearchableIndex` populates the Spotlight semantic index, and that indexing
makes the content available to the system.

## What Apple does not document

Apple does not publish an exact list of which indexed text, which App Intent
result, or which on-screen content stays on the device, and which goes to
Private Cloud Compute. Apple says that simple requests run on the device and
that larger requests use the servers, but Apple names no rule you can test from
the outside. Treat any indexed text and any value you return to Siri as text
that can reach Apple's servers.

A claim that Apple routes Siri requests to Google is not confirmed. Apple's
Craig Federighi states that Siri does not use Google's models or infrastructure,
and that Apple refined its models with Google outputs (source: Wikipedia, "Apple
Intelligence", citing Federighi). Do not repeat the Google-routing claim as a
fact.

## What Whelk exposes, and what it holds back

Whelk keeps the exposure small, so the undocumented routing cannot carry much.

- **The Spotlight index is off until you turn it on.** When it is
  off, Whelk puts nothing in the index, so Siri AI and Spotlight find no Whelk
  item.
- **When it is on, Whelk indexes a title and a short summary only.** A chat
  indexes its title. A Work session adds its workspace name. A saved agent adds
  the first line of its instructions. Whelk never indexes a transcript, a
  message or a tool result.
- **The setting says where the text can go.** Its label says that Siri can use
  the indexed text and can process it on Apple's servers.
- **Turning the setting off removes every item from the index.**
- **The setting does not sync between devices.** Each device opts in on its
  own.

For the App Intents:

- **An intent returns a short status to Siri by default,** such as "Whelk is
  answering", not the content of an answer. A setting lets you allow full
  answers in Siri, with a label that names Apple's servers.
- **An approval of an agent action always opens Whelk.** Siri never approves an
  action from the voice request alone.

## On-screen awareness

Siri AI can read the content of the screen when a person uses it (source: Apple
Newsroom, same post). This is a system capability that the person turns on, not
a Whelk feature. When Whelk is on the screen and a person uses on-screen
awareness, Siri AI can read what the screen shows. Whelk cannot stop this,
because the operating system gives an app no control over it. Whelk's own
screen-cover in the app switcher still applies (see `docs/qa.md` and the
privacy copy).

## Where Siri AI is not available

Apple limits Siri AI. It is not available in the EU on iOS, iPadOS and watchOS.
It is not available to a person under 13 (source: the 2026-11-03 developer
release notes, Apple Developer News). Whelk states this limit in the UI where a
person turns a Siri feature on.

## Sources

- Apple Newsroom, "Apple introduces Siri AI, a profoundly more capable and
  personal assistant", 2026-06.
- apple.com/apple-intelligence (Private Cloud Compute).
- Apple Developer, WWDC26 session 343, "Explore advanced App Intents features
  for Siri and Apple Intelligence".
- Apple Developer, WWDC26 session 240, "Build intelligent Siri experiences with
  App Schemas".
- Apple Developer News, 2026-11-03, the Siri AI developer preview in the 27.3
  betas.

A third-party claim is marked as such above. A fact with no Apple source is not
stated as a fact.
