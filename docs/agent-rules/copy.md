# Language, voice and copy

This file holds the full rules for one area. `AGENTS.md` holds the core rules
and names this file. A rule here binds as much as a rule in `AGENTS.md`.

## Brand lines

The apps have two surfaces: **Chat** and **Work**. Work is the surface where an
agent does the task.

| Line                                   | Line of copy                      | Pillar                                  |
| -------------------------------------- | --------------------------------- | --------------------------------------- |
| Infrastructure: Whelk Server, libwhelk | **AI infrastructure you run.**    | Your models. Your agents. Your network. |
| Apps: Chat, Work, the agent            | **An agent that answers to you.** | Private on every device you own.        |

The store name is **Whelk: Private AI & Agents**. The mark is the shell, in Ink
on Paper. Every product wears the **"Private by Whelk"** badge. Never write the
word shell in copy.

The platform names use the Whelk name: Whelk, Whelk Server. A product has its own
name. Do not write a product name as "Whelk X".

## Language for work text: Simplified Technical English

Write all work text in ASD-STE100. Work text includes these items:

- Session replies.
- Commit messages and pull request descriptions.
- Issues and issue comments.
- Repository docs.
- The technical public docs: `docs/public/`, which makes `site/protocol.html`,
  and `site/docs.html`.
- The Whelk Server admin UI.
- The CLI help.

Obey these rules:

1. Write one idea in one sentence.
2. Keep a procedural sentence to 20 words or fewer. Keep a descriptive sentence
   to 25 words or fewer.
3. Use the active voice. Name the thing that does the action.
4. Use simple tenses. Do not use the continuous tense.
5. Give each word one meaning. Use each word as one part of speech.
6. Use articles. Write "the log", not "log".
7. Do not put more than three nouns together.
8. Keep a paragraph to six sentences or fewer.
9. Write "must" for a requirement. Do not write "should" or "shall".
10. Do not use slang, idiom, metaphor or a figure of speech.

Other copy that a user reads is the exception. These surfaces use the brand
voice below, in ordinary English:

- The app.
- The marketing pages.
- The store text.
- The release notes.

App Store metadata must never call the app a beta, a trial or a demo. Apple
rejects it. TestFlight is the place for that message.

- `store/` holds the listing text for the two stores.
- `xtask lint-copy` and `xtask lint-facts` read it.
- No gate refuses the word "beta", so only this written rule holds it.
- The consoles hold the text that ships. Change `store/` and the console at the
  same time.

## Voice and copy

Write in the language of custody. Use short clauses. The subject is the record,
never the model. Do not use exclamation marks, "AI-powered", "we" or emoji.

- Put no em dash in a string that a user sees. This applies to the app, the
  site, the docs, the release notes and the store copy. Use a period, a colon or
  a comma.
- Copy that says you need no server must show two facts:
  - No Whelk service is ever in the path.
  - Whelk Server is a choice, not a requirement.
- A sentence that makes a server sound necessary sells the opposite of the
  product. A sentence that says no server exists contradicts the download page.
- A connection from a client direct to an endpoint is a primary path. Name it as
  one.
- The copy gate refuses "we" and "ours". The subject is Whelk, the record or the
  reader.
- The word "shell" occurs nowhere in shipped copy.
- Never name a competitor on a marketing surface.
  - This applies to a title, a description, a lead paragraph and a comparison
    cell.
  - Write "a cloud AI app".
  - `xtask lint-copy` refuses the two competitor names on each line of
    `site/**.html` and `release-notes/**.html`. It also reads attribute values,
    and it has no minimum word count.
- "Sovereign" is enterprise language, never consumer copy.
  - Public use of the word needs proof from the maintainer first.
  - `xtask lint-copy` refuses `sovereign` and `sovereignty` on the consumer
    surfaces: the app string literals (Swift and Android), the consumer site
    pages and `release-notes/**.html`.
  - `is_enterprise_surface` exempts `site/enterprise.html` and
    `site/government.html`. Public use there still needs proof from the maintainer, which
    is a human check.
- To name a provider as a fact is different, and it stays.
  - The privacy page says that Whelk sends prompts to Anthropic or OpenAI when
    you point Whelk at them.
  - The server picker labels a choice "Anthropic (Claude, cloud)".
  - Tenet 4 requires this, so the competitor gate applies only to the marketing
    surfaces.
- Failure copy states the mechanism, then the result. It always keeps the real
  numbers: the host name and the token count. The detail is what makes people
  trust it.

`xtask lint-copy` runs in precheck and in CI.

- It reads string literals from production Swift. It skips tests.
- It removes `\(…)` interpolations.
- It treats a literal of three or more words as prose.

### A fact changes on every surface at one time

Many surfaces state the same fact:

- The docs, the site and the screens.
- The help in the app.
- The store text and the release notes.
- The CLI help and the Whelk Server admin UI.

`docs/facts.md` lists these facts and the source of each fact.

- A change that changes a fact must update `docs/facts.md` and each surface that
  states the fact, in the same change.
- `xtask lint-facts` refuses known false phrases on each surface in this
  repository. The script holds its phrase table and its exceptions with reasons.
- In review, look for a sentence that contradicts a fact. Also look for a fact
  that changed on some surfaces but not on the others.

### One spelling, and it is American

Each word in this repository uses American spelling: shipped copy, docs, commit
messages and test names.

- `colour`, `licence`, `honour`, `unrecognised`, `labelled` and `whilst` are
  findings.
- `xtask lint-spelling` holds this rule.

Three kinds of word keep the British spelling. If one of them changes, a format
breaks. Each one is in the `CONTRACTS` of the gate, with the reason:

1. A value on the wire or in a database. For example, `cancelled` is a
   `stop_reason` in the golden fixtures.
2. A file name that another party chose, such as `LICENCE.txt` for a font.
3. Text that this repository did not write: third-party license texts, the
   generated bindings and the string catalogs.

To add to this list, use the rule for a wire value. If a party outside this
repository already agreed to the spelling, it does not change. Write the reason
in the code beside it.

### Localization

All strings that a user sees go through Xcode String Catalogs.

- There are four catalogs, one for each bundle that owns copy:
  - `Whelk/Resources/`
  - `WhelkWidgets/Resources/`, for the widgets, the control and the Live Activity
  - `WhelkKit/Sources/WhelkKit/Resources/`
  - `WhelkSSH/Sources/WhelkSSH/Resources/`
- Both packages declare `defaultLocalization: "en"`.
- In SwiftUI, `Text("…")` already localizes.
- When you make a `String` to show, use
  `String(localized: "…", bundle: .module, comment: "…")`. Write the call
  directly. A helper around it hides it from the extractor.
- Never join parts of a sentence. Put the full sentence in one key and put the
  values into it. Word order and grammar are different in each language.
- Use Foundation formatters for dates, numbers and units.
- The English keys are the source text. If you change a key to change copy, it
  becomes a new key.
- `SWIFT_EMIT_LOC_STRINGS` is on for the full project. Only an Xcode IDE build
  writes keys back into the source `.xcstrings`. After a terminal build, a
  catalog can look empty. This is expected, and the catalog is correct.
- Two gates in precheck and in CI hold the catalogs:
  - `xtask lint-copy` refuses a sentence in `Whelk/` that reaches the screen as a
    plain `String`. Xcode extracts no key for it, so it stays English in every
    language.
  - `xtask lint-catalog-keys` refuses a key in the three catalogs that has no
    entry, or an entry with no translation for a language that the catalog
    has.
- When the catalog gate refuses a new key, build the app one time. Then run
  `scripts/build-catalogs.py` and add each translation.

## Protocol names

"ACP" with no other word means the Agent Client Protocol (Zed, JetBrains).
Always write the Agent Communication Protocol of Buzz as "Buzz-ACP". The two
protocols are different.
