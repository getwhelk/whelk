#!/usr/bin/env python3
"""Print the cargo selection that a local precheck must build and test.

The local rust lane runs clippy and nextest over the whole workspace. A diff that
touches one leaf crate still compiles and runs every crate's test binary, which is
the dominant local wait. This maps the changed files to the crates that own them,
adds every crate that depends on one of those, and prints that selection. precheck
hands it to clippy, nextest and the doctests, so a leaf change tests only what it
can break.

The rust job of ci.yml uses it on a pull request only. A push to main and the
nightly run test-rust-workspace.sh with no selection, so main keeps full coverage
(WHK-1928).

Usage:
    changed-rust-crates.py <base-ref>
    changed-rust-crates.py --paths <path>...
    changed-rust-crates.py --self-test

The `changes` job of ci.yml passes the changed paths in WHELK_CI_CHANGED_PATHS,
and the rust job passes them with --paths. The mapping from paths to crates is
the same either way.

It prints one line: either `--workspace --exclude whelk-linux` (the full run) or
`-p a -p b ...`. It prints the full run, never a narrower one, when it cannot tell
what changed, when a shared rust input changes (the workspace manifest, the lock
file, the toolchain pin, the cargo config, or the shared wire fixtures), or when
the closure already covers the whole workspace. A wrong answer here must cost a
redundant test run, never a missed one.
"""

import json
import pathlib
import subprocess
import sys

# whelk-linux needs GTK, so the linux-client lane owns it. The rust lane excludes
# it, full run and scoped run alike.
ALWAYS_EXCLUDE = frozenset({"whelk-linux"})

# A change to one of these touches every crate's build or tests, so the full run
# is the only safe answer.
FORCE_FULL_FILES = frozenset(
    {
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        "rust-toolchain",
        ".cargo/config.toml",
        "deny.toml",
    }
)

# The shared wire fixtures that the parity tests of several crates read.
FORCE_FULL_PREFIXES = ("WhelkKit/Tests/WhelkKitTests/Fixtures/wire/",)

FULL = "--workspace --exclude whelk-linux"


def metadata(root: pathlib.Path) -> dict:
    """The `cargo metadata` of the workspace, with no external dependencies."""
    out = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        capture_output=True,
        text=True,
        check=True,
        cwd=root,
    )
    return json.loads(out.stdout)


def workspace(meta: dict) -> tuple[dict[str, str], dict[str, set[str]]]:
    """The relative directory of each member, and each member's workspace deps."""
    root = pathlib.Path(meta["workspace_root"])
    members = {pkg["name"] for pkg in meta["packages"]}
    dirs: dict[str, str] = {}
    deps: dict[str, set[str]] = {}
    for pkg in meta["packages"]:
        name = pkg["name"]
        manifest_dir = pathlib.Path(pkg["manifest_path"]).parent
        dirs[name] = manifest_dir.relative_to(root).as_posix()
        deps[name] = {
            dep["name"]
            for dep in pkg["dependencies"]
            if dep["name"] in members and dep["name"] != name
        }
    return dirs, deps


def crate_for(path: str, dirs: dict[str, str]) -> str | None:
    """The member that owns `path`, by the longest directory that contains it."""
    best: str | None = None
    best_len = -1
    for name, directory in dirs.items():
        if path == directory or path.startswith(directory + "/"):
            if len(directory) > best_len:
                best = name
                best_len = len(directory)
    return best


def dependents_of(seeds: set[str], deps: dict[str, set[str]]) -> set[str]:
    """`seeds` and every member that depends on one of them, transitively."""
    closure = set(seeds)
    changed = True
    while changed:
        changed = False
        for name, needs in deps.items():
            if name not in closure and needs & closure:
                closure.add(name)
                changed = True
    return closure


def select(paths: list[str], dirs: dict[str, str], deps: dict[str, set[str]]) -> str:
    """The cargo selection for the crates these paths can break."""
    if any(
        path in FORCE_FULL_FILES or path.startswith(FORCE_FULL_PREFIXES)
        for path in paths
    ):
        return FULL

    seeds = {crate for path in paths if (crate := crate_for(path, dirs))}
    seeds -= ALWAYS_EXCLUDE
    if not seeds:
        return FULL

    closure = dependents_of(seeds, deps) - ALWAYS_EXCLUDE
    full_set = set(dirs) - ALWAYS_EXCLUDE
    if closure >= full_set:
        return FULL
    return " ".join(f"-p {name}" for name in sorted(closure))


def changed_paths(base: str) -> list[str]:
    """Paths that differ from `base`, plus staged, unstaged and untracked ones."""
    seen: list[str] = []
    commands = (
        ["git", "diff", "--name-only", base, "HEAD"],
        ["git", "diff", "--name-only", "HEAD"],
        ["git", "diff", "--name-only", "--cached"],
        ["git", "ls-files", "--others", "--exclude-standard"],
    )
    for command in commands:
        out = subprocess.run(command, capture_output=True, text=True, check=False)
        seen.extend(line for line in out.stdout.splitlines() if line)
    return sorted(set(seen))


def main() -> int:
    args = sys.argv[1:]
    if "--self-test" in args:
        return self_test()
    root = pathlib.Path(__file__).resolve().parent.parent
    if args and args[0] == "--paths":
        paths = sorted({path for path in args[1:] if path})
        try:
            dirs, deps = workspace(metadata(root))
        except (subprocess.CalledProcessError, json.JSONDecodeError, OSError):
            print(FULL)
            return 0
        print(select(paths, dirs, deps) if paths else FULL)
        return 0
    if len(args) != 1:
        print(__doc__)
        return 2
    base = args[0]
    try:
        dirs, deps = workspace(metadata(root))
        paths = changed_paths(base)
    except (subprocess.CalledProcessError, json.JSONDecodeError, OSError):
        print(FULL)
        return 0
    if not paths:
        print(FULL)
        return 0
    print(select(paths, dirs, deps))
    return 0


def self_test() -> int:
    failures = 0

    # A small stand-in workspace that keeps the real dependency directions:
    # whelk-core underlies almost everything, whelk-server and whelk-acp are
    # leaves nothing depends on, and whelk-server-client has its own dependents.
    dirs = {
        "whelk-core": "whelk-core",
        "whelk-record": "whelk-record",
        "whelk-server-client": "whelk-server-client",
        "whelk-server": "whelk-server",
        "whelk-cli": "whelk-cli",
        "whelk-tui": "whelk-tui",
        "whelk-acp": "whelk-acp",
        "whelk-linux": "linux",
    }
    deps = {
        "whelk-core": set(),
        "whelk-record": {"whelk-core"},
        "whelk-server-client": {"whelk-core"},
        "whelk-server": {"whelk-core", "whelk-record"},
        "whelk-cli": {"whelk-core", "whelk-server-client", "whelk-tui"},
        "whelk-tui": {"whelk-core", "whelk-server-client"},
        "whelk-acp": {"whelk-core"},
        "whelk-linux": {"whelk-core", "whelk-record", "whelk-server-client"},
    }

    def case(name: str, got, want) -> None:
        nonlocal failures
        ok = got == want
        failures += not ok
        print(f"  {'ok  ' if ok else 'FAIL'} {name}")
        if not ok:
            print(f"         expected {want!r}, got {got!r}")

    def sel(paths: list[str]) -> str:
        return select(paths, dirs, deps)

    case(
        "a leaf crate scopes to itself",
        sel(["whelk-server/src/http.rs"]),
        "-p whelk-server",
    )
    case(
        "a non-rust file beside a crate change is ignored",
        sel(["whelk-server/src/http.rs", "docs/brain.md", "site/x.html"]),
        "-p whelk-server",
    )
    case(
        "a shared crate pulls in its dependents",
        sel(["whelk-server-client/src/lib.rs"]),
        "-p whelk-cli -p whelk-server-client -p whelk-tui",
    )
    case(
        "the deepest crate wins a prefix contest",
        sel(["whelk-server-client/src/lib.rs"]) != "-p whelk-server",
        True,
    )
    case(
        "whelk-core reaches the whole workspace, so full",
        sel(["whelk-core/src/lib.rs"]),
        FULL,
    )
    case("the lock file forces full", sel(["Cargo.lock"]), FULL)
    case("the workspace manifest forces full", sel(["Cargo.toml"]), FULL)
    case("the toolchain pin forces full", sel(["rust-toolchain.toml"]), FULL)
    case(
        "a shared wire fixture forces full",
        sel(["WhelkKit/Tests/WhelkKitTests/Fixtures/wire/samples.jsonl"]),
        FULL,
    )
    case(
        "a crate manifest is not the workspace manifest",
        sel(["whelk-server/Cargo.toml"]),
        "-p whelk-server",
    )
    case("a docs-only change is full, defensively", sel(["docs/brain.md"]), FULL)
    case(
        "a dependent whelk-linux is never a scoped target",
        sel(["whelk-record/src/lib.rs"]),
        "-p whelk-record -p whelk-server",
    )
    case(
        "two leaf crates join",
        sel(["whelk-server/src/http.rs", "whelk-acp/src/lib.rs"]),
        "-p whelk-acp -p whelk-server",
    )

    if failures:
        print(f"\n{failures} case(s) failed")
        return 1
    print("\nchanged-rust-crates self-test clean")
    return 0


if __name__ == "__main__":
    sys.exit(main())
