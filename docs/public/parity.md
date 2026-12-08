# The parity contract

Whelk runs on several platforms, and the record moves between them. A
conversation that starts on a phone opens on a Mac. One client writes a log, and
another client reads it. That reader can come years later, and it can be a build
that did not exist when the log was written.

The clients are the Apple client (iOS, iPadOS and macOS), Android, the Linux
desktop client, and the terminal client. The Linux and terminal clients are
written in Rust. They link the core directly, not through a binding. On one
machine, they open the same encrypted file, not a copy each. No client is a view
of a server. Each client reads a record that the device it runs on holds.

That is a promise, and a promise needs a mechanism. This page tells the
mechanism.

## One implementation, not one per platform

The core holds four things: the event model, and the fold that changes a log
into a conversation. It also holds the parser that frames the stream, and the
mappers that change the output of a model into events. All four are in one
place: a Rust core that every client calls.

This design exists to prevent a second implementation in another language. The
problem is not bad code. Two implementations of one format drift apart. You
cannot see the drift until a phone reads the log from a laptop and shows a
different conversation.

Thus, when a client needs a primitive, export it from the core. Do not write it
again. Sometimes a client cannot reach the core. Then the client shows a visible
error, and it does not use a private version. An honest failure is better than a
transcript that looks correct and does not agree with the transcript next to it.

## One spelling for anything stored

A value that persists has exactly one spelling, everywhere.

This applies to field names, enum cases, database columns and identifiers. One
client can write `system_prompt` and another client can write `systemPrompt`.
Each spelling is correct alone, but the pair is broken. That failure is quiet:
all things work until a file moves between the two clients.

Thus, persisted values are `snake_case` in all three languages. This is true
also where the convention of a platform is different. The convention that
matters is the convention on the wire.

## Shared fixtures, and the line count

People forget a rule that is only in a document when a deadline comes. Thus, a
file pins the format, not a paragraph.

One fixture file holds sample events, and **the test suite of every
implementation loads the same file**. Rust, Swift and Kotlin each decode all of
the file and check the result. A change to the encoding can land on one side and
not on the others. Then the tests fail on each side that does not have the
change.

The mechanism has one more part, and this part makes it work in practice:
**each suite also pins the number of samples**. A new event type needs a new
line in the fixture. That line makes Rust and Swift fail on the count, and it
makes Kotlin fail on its coverage set. The result is three failures, in three
languages. They name the three places that must handle the new event.

Those failures name the work that remains. Without the count, a person can add
a new event to the fixture and handle it on one platform. The other two platforms then
pass, and they ignore the event silently.

## What changing the format costs, on purpose

A new field is cheap, and this is intentional. A new field is optional and
additive. Thus, a build older than the field reads a file that has it. The
build ignores what it does not know, and it loses nothing else.

A changed or removed field is expensive, and this is also intentional. Stored
logs exist for ever, and builds that nobody can update read them. Whelk adds a
wire value, and never renames one. An unrecognized value decodes to an unknown
case, and the full record does not fail. One unfamiliar field must not cost a
conversation.

For the same reason, Whelk changes version numbers only when it must. A version
increase makes every older reader refuse a file that it could read correctly.
Thus, an increase must give more than a cleaner format.

## What this is not

The parity contract is not a network protocol between Whelk clients. Clients do
not talk to each other directly. Opt-in sync moves sealed copies of the record
through the Whelk Server that you run, and that server holds only ciphertext. No
Whelk service is in the path. The parity contract is about a **file** and a
**fold**: the same bytes, read by the same rule, on each device that gets them.

The contract also does not make the internals stable. The function signatures of
the core change when there is a reason. The format that stores your
conversations does not change below you.
