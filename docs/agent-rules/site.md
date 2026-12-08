# The site

This file holds the full rules for one area. `AGENTS.md` holds the core rules
and names this file. A rule here binds as much as a rule in `AGENTS.md`.

`site/` is static HTML that a person writes.

- It has no build step, no framework and no JavaScript.
- It must make zero requests to a third party.
- `site/whelk.css` is the one stylesheet.
- The fonts are on the site itself, under `site/fonts/`.
- Do not put a `<style>` block in a page.

A script can make a page from a source in this repository.

- Make the page when you write the source. Commit the output. Put a gate on it.
- There is no build step between the repository and the visitor.
- If you edit the source and do not make the page again, the push fails.
- This rule does not permit you to publish an internal document as it is. A
  public protocol document is work for a writer, not for a script.

Use `bunx wrangler dev` (:8787) to see the site on your machine. Do not use a
plain static server.

- Wrangler applies `html_handling: auto-trailing-slash`, the same as production.
  So `/docs` resolves.
- If you open `site/index.html` over `file://`, it loads no stylesheet, fonts or
  icons.
