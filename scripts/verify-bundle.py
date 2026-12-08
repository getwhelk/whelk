#!/usr/bin/env python3
"""Every `@rpath` dependency in a built app has to actually resolve.

A shipped macOS build died in dyld before `main`: `SQLCipher.framework` was
embedded in `Contents/Frameworks` and the executable was looking in
`Contents/MacOS/Frameworks`, which is the iOS layout and a directory a macOS app
never has.

Nothing caught it. The simulator build is fine, the archive succeeds, and a
*debug* macOS build resolves through DerivedData's `PackageFrameworks` rpath, so
the failure exists only in a real bundle. This walks the built product and
resolves each `@rpath` load command against the binary's own runpaths, which is
what dyld does at launch and what no other check here does.

    python3 scripts/verify-bundle.py path/to/Whelk.app
"""

from __future__ import annotations

import pathlib
import plistlib
import re
import subprocess
import sys


def otool(binary: pathlib.Path, flag: str) -> str:
    """Run `otool`, or stop.

    Deliberately fatal rather than falling back to empty output. This is the
    last gate before a TestFlight upload, and a check that cannot run has to say
    so: swallowing the failure would make every binary parse as having no
    dependencies and print "everything resolves" having inspected nothing.
    """
    try:
        result = subprocess.run(
            ["otool", flag, str(binary)], capture_output=True, text=True, check=True
        )
    except FileNotFoundError:
        sys.exit("otool is not on PATH, so nothing could be inspected.")
    except subprocess.CalledProcessError as error:
        sys.exit(f"otool {flag} failed on {binary}: {error.stderr.strip()}")
    return result.stdout


def runpaths(binary: pathlib.Path) -> list[str]:
    text = otool(binary, "-l")
    return re.findall(r"path (\S+) \(offset \d+\)", text)


def rpath_dependencies(binary: pathlib.Path) -> list[str]:
    """What this binary loads at runtime, by `@rpath`.

    `otool -L` prints the binary's **own install name** first for a dylib or
    framework, and that line is not a dependency: a framework naming itself
    `@rpath/X.framework/…` is describing where it expects to be installed, not
    something it needs to find. Counting it reports every embedded framework as
    unresolvable.
    """
    install_name = ""
    for line in otool(binary, "-D").splitlines():
        if line.strip().startswith("@rpath/"):
            install_name = line.strip()
    lines = re.findall(r"^\s+(@rpath/\S+)", otool(binary, "-L"), re.MULTILINE)
    return sorted({line for line in lines if line != install_name})


def mach_o_binaries(app: pathlib.Path) -> list[pathlib.Path]:
    """Every Mach-O file in the bundle.

    Not just the main executable: in a debug build the app's own code lives in a
    `.debug.dylib` and *that* is what carries the framework dependency, so
    checking only the executable inspects the one binary with nothing to say.
    An embedded extension is its own binary too, and can fail on its own.
    """
    found = []
    for path in sorted(app.rglob("*")):
        if not path.is_file() or path.is_symlink():
            continue
        with path.open("rb") as handle:
            magic = handle.read(4)
        if magic in {
            b"\xcf\xfa\xed\xfe",
            b"\xce\xfa\xed\xfe",
            b"\xfe\xed\xfa\xcf",
            b"\xfe\xed\xfa\xce",
            b"\xca\xfe\xba\xbe",
            b"\xca\xfe\xba\xbf",
        }:
            found.append(path)
    return found


def embedded_libraries(app: pathlib.Path) -> list[pathlib.Path]:
    frameworks = [path for path in app.rglob("*.framework") if path.is_dir()]
    dylibs = [
        path
        for path in app.rglob("*.dylib")
        if path.is_file() and not path.name.endswith(".debug.dylib")
    ]
    return sorted(frameworks + dylibs)


BUILD_ONLY = ("/DerivedData/", "/Build/Products/", "/.build/", "/build/")


def build_machine_only(runpath: str) -> bool:
    """Whether this runpath exists only where the app was built."""
    if runpath.startswith("@"):
        return False
    return any(marker in runpath for marker in BUILD_ONLY)


def enclosing_bundle(binary: pathlib.Path, app: pathlib.Path) -> pathlib.Path:
    """The bundle whose executable this binary's `@executable_path` refers to.

    Not always the app. An embedded extension is its own process: when
    `WhelkWidgets.appex` runs, *it* is the executable, so `@executable_path`
    inside it means the appex's own directory and not the host app's. Resolving
    every binary against the app reports a healthy extension as broken.
    """
    for parent in binary.parents:
        if parent.suffix in {".appex", ".app"}:
            return parent
        if parent == app:
            break
    return app


def main_executable(app: pathlib.Path, binaries: list[pathlib.Path]) -> pathlib.Path:
    """The bundle's main executable, from its own Info.plist."""
    for info in (app / "Contents" / "Info.plist", app / "Info.plist"):
        if not info.exists():
            continue
        result = subprocess.run(
            ["/usr/libexec/PlistBuddy", "-c", "Print :CFBundleExecutable", str(info)],
            capture_output=True,
            text=True,
            check=False,
        )
        name = result.stdout.strip()
        if not name:
            continue
        for candidate in (info.parent / "MacOS" / name, info.parent / name):
            if candidate.exists():
                return candidate
    return binaries[0]


def resolve(
    dependency: str,
    binary: pathlib.Path,
    paths: list[str],
    main_executable: pathlib.Path,
) -> pathlib.Path | None:
    suffix = dependency[len("@rpath/") :]
    for raw in paths:
        base = raw.replace("@executable_path", str(main_executable.parent)).replace(
            "@loader_path", str(binary.parent)
        )
        if base.startswith("@"):
            continue
        candidate = pathlib.Path(base) / suffix
        if candidate.exists():
            return candidate
    return None


def bundle_versions(bundle: pathlib.Path) -> tuple[str, str] | None:
    """`(CFBundleShortVersionString, CFBundleVersion)` from a bundle's plist."""
    for candidate in (bundle / "Info.plist", bundle / "Contents" / "Info.plist"):
        if not candidate.exists():
            continue
        with candidate.open("rb") as handle:
            plist = plistlib.load(handle)
        return (
            str(plist.get("CFBundleShortVersionString", "")),
            str(plist.get("CFBundleVersion", "")),
        )
    return None


def version_mismatches(app: pathlib.Path) -> list[str]:
    """Every app extension whose version disagrees with the app around it.

    App Store Connect rejects that upload with ITMS-90473, and it is a rejection
    nothing local catches: the app archives, the extensions archive, and the two
    numbers only meet on Apple's side. It happened here because each target
    declared its own version and only the app's was ever bumped, so the app
    reached 285 while both extensions still said 1.0 (1).
    """
    app_versions = bundle_versions(app)
    if app_versions is None:
        return [f"{app.name} has no Info.plist, so nothing could be compared"]

    findings = []
    for appex in sorted(app.rglob("*.appex")):
        versions = bundle_versions(appex)
        if versions is None:
            findings.append(f"{appex.name} has no Info.plist")
        elif versions != app_versions:
            findings.append(
                f"{appex.name} is {versions[0]} ({versions[1]}) "
                f"but the app is {app_versions[0]} ({app_versions[1]})"
            )
    return findings


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    app = pathlib.Path(sys.argv[1])
    if not app.exists():
        print(f"No bundle at {app}", file=sys.stderr)
        return 1

    mismatches = version_mismatches(app)
    if mismatches:
        print("==> an app extension does not carry the app's version (ITMS-90473):")
        for finding in mismatches:
            print(f"  {finding}")
        print(
            "\nEvery target takes CURRENT_PROJECT_VERSION and MARKETING_VERSION "
            "from\nthe project-level settings in project.yml. A target that sets "
            "its own is\na target that will drift."
        )
        return 1
    print(f"{app.name}: every app extension carries the app's version")

    binaries = mach_o_binaries(app)
    if not binaries:
        print(f"No Mach-O binaries found inside {app}", file=sys.stderr)
        return 1

    unresolved: list[tuple[pathlib.Path, str]] = []
    checked = 0
    for binary in binaries:
        dependencies = rpath_dependencies(binary)
        if not dependencies:
            continue
        checked += 1
        inside = [p for p in runpaths(binary) if not build_machine_only(p)]
        bundle = enclosing_bundle(binary, app)
        main = main_executable(bundle, [binary])
        for dependency in dependencies:
            if resolve(dependency, binary, inside, main) is None:
                unresolved.append((binary.relative_to(app), dependency))

    print(f"{app.name}: {len(binaries)} Mach-O binaries, {checked} with @rpath dependencies")

    if checked == 0:
        libraries = embedded_libraries(app)
        if libraries:
            print(
                "\n==> the bundle embeds libraries, but no binary loads one by @rpath."
                "\nTreating that as a broken check rather than a clean bundle:"
            )
            for library in libraries:
                print(f"  {library.relative_to(app)}")
            return 1
        print(f"{app.name} embeds no framework or dylib, so no binary loads one by @rpath.")
        return 0

    if unresolved:
        print("\n==> these would not load from an installed bundle:")
        for binary, dependency in unresolved:
            print(f"  {binary} needs {dependency}")
        print(
            "\ndyld resolves @rpath against the binary's own runpaths. A macOS app\n"
            "keeps frameworks in Contents/Frameworks, one level above the\n"
            "executable; an iOS app keeps them beside it. A target that ships as\n"
            "both needs both paths."
        )
        return 1

    print("Every @rpath dependency resolves inside the bundle.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
