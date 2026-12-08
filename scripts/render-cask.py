"""Render the Homebrew cask for the direct download.

A cask is three facts about one release: the version, the SHA-256 of the file
somebody is about to run, and where that file is. All three come from the
release being made, so the cask is **rendered at release time** rather than
edited by hand. A cask edited by hand is a checksum somebody typed, and the
checksum is the whole security value of the file.

The version is not invented here either. It is the Apple app's version, read
from `project.yml`, which is where `xtask lint-versions` already reads it:
the download and the App Store build are the same app, so a second version line
for it would be a second thing to be wrong.

The macOS floor is read from the same file, from `deploymentTarget.macOS`. A
floor typed by hand stays at the previous release after a bump, and Homebrew
then installs a build the machine cannot launch. Only the number-to-name table
is kept here, and a macOS it does not name is an error rather than a guess.

    python3 scripts/render-cask.py --sha256 <hex> > whelk.rb
    python3 scripts/render-cask.py --self-test

`--self-test` runs the renderer's own cases and needs no build.
"""

import argparse
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
PROJECT = ROOT / "project.yml"

DOWNLOAD = "https://downloads.getwhelk.com/apple/live/{version}/Whelk-{version}.dmg"

MACOS_NAMES = {
    11: "big_sur",
    12: "monterey",
    13: "ventura",
    14: "sonoma",
    15: "sequoia",
    26: "tahoe",
}

TEMPLATE = """\
cask "whelk" do
  version "{version}"
  sha256 "{sha256}"

  url "{url}"
  name "Whelk"
  desc "Native client for models running on your own hardware"
  homepage "https://getwhelk.com"

  depends_on macos: ">= :{floor}"

  app "Whelk.app"

  zap trash: [
    "~/Library/Application Support/app.whelk.Whelk",
    "~/Library/Containers/app.whelk.Whelk",
    "~/Library/Preferences/app.whelk.Whelk.plist",
  ]
end
"""


def app_version(project: str) -> str:
    """The Apple app's marketing version, from the file that declares it."""
    match = re.search(r"^\s*MARKETING_VERSION:\s*[\"']?([0-9][0-9.]*)[\"']?\s*$", project, re.M)
    if not match:
        raise ValueError(
            "project.yml has no MARKETING_VERSION. The cask takes the app's own "
            "version, so there is nothing to render without it."
        )
    return match.group(1)


def macos_floor(project: str) -> str:
    """The cask's macOS floor, from `deploymentTarget.macOS` in project.yml.

    Read rather than typed, for the same reason the version is. A cask that
    claims a lower floor than the app lets Homebrew install a build the machine
    cannot launch, which reads as a broken download rather than as an
    unsupported OS.
    """
    match = re.search(r"^\s*macOS:\s*[\"']?([0-9]+)(?:\.[0-9]+)*[\"']?\s*$", project, re.M)
    if not match:
        raise ValueError(
            "project.yml has no deploymentTarget.macOS. The cask takes the "
            "app's own floor, so there is nothing to render without it."
        )
    major = int(match.group(1))
    if major not in MACOS_NAMES:
        raise ValueError(
            f"macOS {major} has no name in MACOS_NAMES. Add it there: a cask "
            f"names the release, and a floor left at the previous one installs "
            f"a build the machine cannot launch."
        )
    return MACOS_NAMES[major]


def render(version: str, sha256: str, floor: str) -> str:
    """The cask for one release.

    The checksum is checked for shape rather than trusted: a truncated or
    mis-pasted digest is a cask that installs nothing, and it fails at the
    moment somebody is trying to install rather than here.
    """
    if not re.fullmatch(r"[0-9a-f]{64}", sha256):
        raise ValueError(
            f"a SHA-256 is 64 lowercase hex characters; got {len(sha256)}. "
            f"Take it from `shasum -a 256 Whelk-{version}.dmg`."
        )
    return TEMPLATE.format(
        version=version,
        sha256=sha256,
        url=DOWNLOAD.format(version=version),
        floor=floor,
    )


def self_test() -> int:
    """The renderer's own cases, both directions."""
    failures = []

    def case(name: str, ok: bool) -> None:
        print(f"  {'ok  ' if ok else 'FAIL'} {name}")
        if not ok:
            failures.append(name)

    digest = "a" * 64
    cask = render("1.0", digest, "tahoe")
    case("the version reaches the cask", 'version "1.0"' in cask)
    case("so does the checksum", f'sha256 "{digest}"' in cask)
    case(
        "and the url is the public download host, not the private repo",
        "https://downloads.getwhelk.com/apple/live/1.0/Whelk-1.0.dmg" in cask,
    )
    case("and never a github release asset", "github.com" not in cask)
    case("and the floor reaches it too", "macos: \">= :tahoe\"" in cask)

    def refused(sha: str) -> bool:
        try:
            render("1.0", sha, "tahoe")
            return False
        except ValueError:
            return True

    case("a truncated checksum is refused", refused("a" * 63))
    case("an uppercase one is refused", refused("A" * 64))
    case("an empty one is refused", refused(""))

    case(
        "the app's version is read from project.yml",
        app_version("    MARKETING_VERSION: 1.0\n") == "1.0",
    )
    case(
        "a quoted one reads the same",
        app_version('    MARKETING_VERSION: "1.2"\n') == "1.2",
    )
    try:
        app_version("settings:\n  base:\n    SWIFT_VERSION: 6.0\n")
        case("a file with no version is an error", False)
    except ValueError:
        case("a file with no version is an error", True)

    case(
        "the macOS floor is read from project.yml",
        macos_floor("  deploymentTarget:\n    macOS: \"26.0\"\n") == "tahoe",
    )
    case(
        "an older floor renders its own name",
        macos_floor("    macOS: \"15.0\"\n") == "sequoia",
    )
    try:
        macos_floor("    macOS: \"99.0\"\n")
        case("a macOS with no name is an error", False)
    except ValueError:
        case("a macOS with no name is an error", True)
    try:
        macos_floor("settings:\n  base:\n    SWIFT_VERSION: 6.0\n")
        case("a file with no floor is an error", False)
    except ValueError:
        case("a file with no floor is an error", True)

    project = PROJECT.read_text(encoding="utf-8")
    case(
        "and the real project.yml still declares one",
        bool(re.fullmatch(r"[0-9][0-9.]*", app_version(project))),
    )
    try:
        named = macos_floor(project) in MACOS_NAMES.values()
    except ValueError as failure:
        print(f"  note {failure}")
        named = False
    case("and still declares a macOS floor this table names", named)

    if failures:
        print(f"\n{len(failures)} self-test case(s) failed")
        return 1
    print("\ncask renderer: self-test clean")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sha256", help="the disk image's SHA-256, lowercase hex")
    parser.add_argument("--version", help="override the version read from project.yml")
    parser.add_argument("--self-test", action="store_true", help="run the renderer's own cases")
    args = parser.parse_args()

    if args.self_test:
        return self_test()
    if not args.sha256:
        print("error: --sha256 is required (or pass --self-test).", file=sys.stderr)
        return 2
    project = PROJECT.read_text(encoding="utf-8")
    version = args.version or app_version(project)
    print(render(version, args.sha256, macos_floor(project)), end="")
    return 0


if __name__ == "__main__":
    sys.exit(main())
