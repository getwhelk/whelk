#!/usr/bin/env python3
"""Every Swift file this repository owns is swift-format clean.

The formatter ships inside the Xcode toolchain, so this needs nothing installed:
`xcrun --find swift-format` locates it wherever Xcode is. Its defaults are used
as they come and there is no configuration file, deliberately. A config is a
second place for a style to live, and the style this repository had before was
Xcode's editor default rather than a decision anybody made.

**Formatting only, never `--strict`.** The strict rules include
`AlwaysUseLowerCamelCase`, and this codebase is full of names that are wire
keys: `max_tokens`, `input_tokens`, `media_type`, `cache_control`. Those are
`CodingKey` raw values on the OpenAI and Anthropic surfaces, and renaming them
to satisfy a linter would change what goes on the wire. A gate that asks for a
protocol to be broken is a gate people turn off.

Generated bindings are excluded. `scripts/gen-bindings.sh` writes them, so
formatting one would be undone by the next generation and diff for ever.

Skips itself where `swift-format` is absent, which is every Linux runner. The
Apple lanes run on macOS and that is where this matters.

    python3 scripts/lint-swift-format.py            # check
    python3 scripts/lint-swift-format.py --fix      # format in place
"""

from __future__ import annotations

import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

GENERATED = ("whelk-core/bindings/", "whelk-record/bindings/", "WhelkKit/Sources/WhelkCore/")


def formatter() -> str | None:
    """`swift-format` from the toolchain, or None where Xcode is absent."""
    try:
        found = subprocess.run(
            ["xcrun", "--find", "swift-format"],
            capture_output=True,
            text=True,
            check=False,
        )
    except FileNotFoundError:
        return None
    path = found.stdout.strip()
    return path if found.returncode == 0 and path else None


def sources() -> list[pathlib.Path]:
    """Every Swift file git tracks, less the generated ones.

    `git ls-files` rather than a walk, so a build directory, a checked-out
    dependency and anything else untracked is out of scope by definition rather
    than by an exclusion list that has to keep up.
    """
    listed = subprocess.run(
        ["git", "-C", str(ROOT), "ls-files", "*.swift"],
        capture_output=True,
        text=True,
        check=False,
    )
    if listed.returncode != 0:
        print("::error::could not list tracked Swift files")
        return []
    files = [
        ROOT / name
        for name in listed.stdout.split("\n")
        if name and not name.startswith(GENERATED)
    ]
    return sorted(path for path in files if not has_shebang(path))


def has_shebang(path: pathlib.Path) -> bool:
    """True for a Swift file run as a script.

    Excluded, and this is measured rather than cautious. `swift-format` does not
    understand `#!/usr/bin/env swift`: it folds the line after the shebang up
    onto it, turning

        #!/usr/bin/env swift
        //

    into `#!/usr/bin/env swift  //`, and it never reaches a fixed point, so the
    file would fail this gate for ever while being rewritten every time. It also
    corrupts the script, since the shebang has to be the whole first line.

    `scripts/render-icons.swift` is the one this repository has.
    """
    try:
        with path.open("rb") as handle:
            return handle.read(2) == b"#!"
    except OSError:
        return False


def main() -> int:
    tool = formatter()
    if tool is None:
        print("==> swift-format is not available here, so formatting is not checked.")
        print("    The Apple lanes run on macOS, where it ships with Xcode.")
        return 0

    files = sources()
    if not files:
        print("::error::no Swift sources found, so this gate is checking nothing")
        return 1

    if "--fix" in sys.argv:
        changed = 0
        for path in files:
            before = path.read_bytes()
            subprocess.run([tool, "format", "--in-place", str(path)], check=False)
            if path.read_bytes() != before:
                changed += 1
        print(f"==> formatted {changed} of {len(files)} files")
        return 0

    unformatted = []
    for path in files:
        result = subprocess.run(
            [tool, "format", str(path)], capture_output=True, check=False
        )
        if result.returncode != 0:
            print(f"::error::swift-format could not parse {path.relative_to(ROOT)}")
            return 1
        if result.stdout != path.read_bytes():
            unformatted.append(path.relative_to(ROOT))

    if unformatted:
        print("::error::Swift files are not formatted. Run: python3 scripts/lint-swift-format.py --fix")
        for path in unformatted[:20]:
            print(f"  {path}")
        if len(unformatted) > 20:
            print(f"  ... and {len(unformatted) - 20} more")
        return 1

    print(f"swift-format clean ({len(files)} files, toolchain defaults, no configuration).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
