#!/usr/bin/env python3
import pathlib
import sys
import tempfile
import zipfile

CORE = "libwhelk_record.so"
RELEASE = b"whelk-core build: release"
DEBUG = b"whelk-core build: debug"


def findings(archive: pathlib.Path) -> list[str]:
    try:
        with zipfile.ZipFile(archive) as bundle:
            cores = [name for name in bundle.namelist() if name.endswith("/" + CORE)]
            if not cores:
                return [f"{archive}: no {CORE} inside. Check that :core packed whelk-record into the build."]
            problems = []
            for name in cores:
                library = bundle.read(name)
                if DEBUG in library:
                    problems.append(
                        f"{archive}: {name} is a debug whelk-core. "
                        "A release variant must depend on :core:buildWhelkCoreRelease."
                    )
                elif RELEASE not in library:
                    problems.append(
                        f"{archive}: {name} carries no whelk-core build marker. "
                        "Build it from this tree with scripts/build-whelk-core-android.sh release."
                    )
            return problems
    except (OSError, zipfile.BadZipFile) as error:
        return [f"{archive}: cannot read it as an APK or a bundle ({error}). Pass the built file."]


def self_test() -> int:
    cases = {
        "release.apk": ({f"lib/arm64-v8a/{CORE}": b"\0" + RELEASE + b"\0"}, 0),
        "debug.apk": ({f"lib/arm64-v8a/{CORE}": b"\0" + DEBUG + b"\0"}, 1),
        "mixed.aab": (
            {f"base/lib/arm64-v8a/{CORE}": RELEASE, f"base/lib/x86_64/{CORE}": DEBUG},
            1,
        ),
        "unmarked.apk": ({f"lib/arm64-v8a/{CORE}": b"\0"}, 1),
        "empty.apk": ({"classes.dex": b"\0"}, 1),
    }
    with tempfile.TemporaryDirectory() as directory:
        failed = False
        for name, (entries, expected) in cases.items():
            archive = pathlib.Path(directory) / name
            with zipfile.ZipFile(archive, "w") as bundle:
                for entry, data in entries.items():
                    bundle.writestr(entry, data)
            found = len(findings(archive))
            if found != expected:
                print(f"self-test: {name} gave {found} findings, expected {expected}", file=sys.stderr)
                failed = True
        broken = pathlib.Path(directory) / "broken.apk"
        broken.write_bytes(b"not a zip")
        if len(findings(broken)) != 1:
            print("self-test: a file that is not a zip passed", file=sys.stderr)
            failed = True
    if failed:
        return 1
    print("check-android-core-build.py --self-test ok")
    return 0


def main(arguments: list[str]) -> int:
    if arguments == ["--self-test"]:
        return self_test()
    if not arguments:
        print("usage: check-android-core-build.py <apk or aab>... | --self-test", file=sys.stderr)
        return 2
    problems = [problem for archive in arguments for problem in findings(pathlib.Path(archive))]
    for problem in problems:
        print(f"error: {problem}", file=sys.stderr)
    if problems:
        return 1
    print(f"check-android-core-build.py: each {CORE} in {len(arguments)} file(s) is a release build")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
