## What and why

<!-- Say what the change does and why. Write in Simplified Technical English. -->

Refs #

## Clients and surfaces

<!-- Name each client and surface that the change touches: Apple, Android, Linux, the Terminal, Whelk Server, the site. Name a client where the feature is technically impossible, and why. -->

## Checklist

- [ ] `scripts/precheck.sh` is clean on this branch.
- [ ] The change is complete on each client and each surface where it appears.
- [ ] Tests cover the new behavior, and they fail without the change.
- [ ] A wire or record change lands in Swift, Rust and Kotlin, with the shared
      golden fixtures.
- [ ] A fact that changed is updated in `docs/facts.md` and on each surface that
      states it.
- [ ] Docs and other work text use Simplified Technical English (`AGENTS.md`).
- [ ] I signed the CLA. For a first contribution, this line is in the
      description:

> I agree to the Whelk Contributor License Agreement in CLA.md.
