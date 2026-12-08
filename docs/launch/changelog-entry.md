---
title: Open source changelog lines
status: draft
---

# Open source changelog lines

> DRAFT. This text is not in `release-notes/changelog.html`. A new top entry
> there is the entry that the next beta or live release ships and announces.
> Thus a draft entry in that file would go out with the wrong release.

After dg approves the flip, put these lines in the "Everything else" part of
the next release entry. `scripts/changelog-entry.py` writes the entry. Edit its
draft in the same way as each other entry. Do not edit an older entry: an
entry is a record.

```html
      <h3>Everything else</h3>
      <ol class="steps">
        <li><span>The source of Whelk is public at
            <a href="https://github.com/getwhelk/whelk" rel="noreferrer">github.com/getwhelk/whelk</a>.
            Whelk Server, the core and libwhelk are Apache-2.0, and the apps
            are source-available under the Business Source License 1.1.</span></li>
        <li><span>Issues and pull requests are open to everyone.
            <code>CONTRIBUTING.md</code> says how to build, test and send a
            change.</span></li>
        <li><span>Each app's Licenses screen says that the source is public,
            and the site footer links it.</span></li>
      </ol>
```
