#!/usr/bin/env python3
import argparse
import fnmatch
import pathlib
import re
import subprocess
import sys
import tempfile

DPKG_INFO = pathlib.Path("/var/lib/dpkg/info")
QUERY_FORMAT = "${Package} ${Version} ${source:Package} ${source:Version}\\n"
TRIPLET = re.compile(r"^[a-z0-9_]+-linux-[a-z0-9_]+$")
OWN_ROOT = {"AppRun", "AppRun.wrapped", ".DirIcon", "app.whelk.Whelk.desktop", "app.whelk.Whelk.png"}
OWN = (
    "apprun-hooks/*",
    "usr/bin/whelk",
    "usr/bin/whelk-tui",
    "usr/share/applications/app.whelk.Whelk.desktop",
    "usr/share/metainfo/app.whelk.Whelk.metainfo.xml",
    "usr/share/icons/hicolor/*/apps/app.whelk.Whelk.png",
    "usr/share/doc/whelk/*",
)
GENERATED = (
    "usr/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache",
    "usr/lib/gtk-4.0/4.0.0/printbackends/giomodule.cache",
    "usr/share/glib-2.0/schemas/gschemas.compiled",
)


def appdir_key(system_path: str) -> str | None:
    parts = system_path.strip("/").split("/")
    if parts[:1] == ["lib"]:
        parts = ["usr"] + parts
    if parts[:2] == ["usr", "lib"]:
        rest = parts[2:]
        if len(rest) > 1 and TRIPLET.match(rest[0]):
            rest = rest[1:]
        return "/".join(["usr", "lib"] + rest)
    if parts[:1] == ["usr"]:
        return "/".join(parts)
    return None


def index(info: pathlib.Path) -> tuple[dict[str, set[str]], dict[str, set[str]], set[str]]:
    by_key: dict[str, set[str]] = {}
    by_lib_name: dict[str, set[str]] = {}
    installed: set[str] = set()
    for listing in sorted(info.glob("*.list")):
        package = listing.stem.split(":", 1)[0]
        installed.add(package)
        for line in listing.read_text(errors="replace").splitlines():
            key = appdir_key(line)
            if not key:
                continue
            by_key.setdefault(key, set()).add(package)
            if key.startswith("usr/lib/"):
                by_lib_name.setdefault(key.rsplit("/", 1)[1], set()).add(package)
    return by_key, by_lib_name, installed


def doc_owner(rel: str, installed: set[str]) -> set[str] | None:
    parts = rel.split("/")
    if len(parts) > 4 and parts[:3] == ["usr", "share", "doc"] and parts[3] in installed:
        return {parts[3]}
    return None


def is_ours(rel: str) -> bool:
    if "/" not in rel:
        return rel in OWN_ROOT
    return rel in GENERATED or any(fnmatch.fnmatchcase(rel, pattern) for pattern in OWN)


def built_lines(text: str) -> dict[str, str]:
    built: dict[str, str] = {}
    for line in text.splitlines():
        fields = line.split()
        if not fields:
            continue
        if len(fields) != 4 or "/" in fields[0]:
            raise SystemExit(
                f"appimage-packages.py: \"{line}\" is not \"<library> <version> <source> <source version>\". "
                "build-appimage-libs.sh writes that shape."
            )
        built[f"usr/lib/{fields[0]}"] = " ".join(fields) + "\n"
    return built


def owners(appdir: pathlib.Path, info: pathlib.Path, built: frozenset[str] = frozenset()) -> tuple[set[str], list[str]]:
    by_key, by_lib_name, installed = index(info)
    packages: set[str] = set()
    unowned: list[str] = []
    for path in sorted(appdir.rglob("*")):
        if path.is_dir() and not path.is_symlink():
            continue
        rel = path.relative_to(appdir).as_posix()
        if is_ours(rel) or rel in built:
            continue
        found = by_key.get(rel) or doc_owner(rel, installed)
        if not found and rel.startswith("usr/lib/"):
            found = by_lib_name.get(path.name)
        if found and len(found) == 1:
            packages |= found
        else:
            unowned.append(rel if not found else f"{rel} (claimed by {', '.join(sorted(found))})")
    return packages, unowned


def query(packages: set[str]) -> str:
    out = subprocess.run(
        ["dpkg-query", "-W", f"-f={QUERY_FORMAT}", *sorted(packages)],
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    return "".join(sorted(out.splitlines(keepends=True)))


def manifest(appdir: pathlib.Path, info: pathlib.Path, run_query=query, built: dict[str, str] | None = None) -> str:
    built = built or {}
    absent = sorted(rel for rel in built if not (appdir / rel).is_file())
    if absent:
        raise SystemExit(
            "appimage-packages.py: the AppDir has no "
            + ", ".join(absent)
            + ", which this build made. Install the self-built libraries into the AppDir before linuxdeploy runs."
        )
    packages, unowned = owners(appdir, info, frozenset(built))
    if unowned:
        raise SystemExit(
            "appimage-packages.py: no single Debian package owns these files in the AppDir:\n  "
            + "\n  ".join(unowned)
            + "\nInstall the file from a package, or name it in OWN or GENERATED if this "
            "repository writes it, so the manifest stays complete."
        )
    if not packages:
        raise SystemExit(f"appimage-packages.py: {appdir} carries no file from a Debian package. Pass the AppDir.")
    return "".join(sorted(run_query(packages).splitlines(keepends=True) + list(built.values())))


def self_test() -> int:
    failures = []
    with tempfile.TemporaryDirectory() as tmp:
        root = pathlib.Path(tmp)
        info = root / "info"
        info.mkdir()
        (info / "libgtk-4-1:amd64.list").write_text(
            "/.\n/usr/lib/x86_64-linux-gnu\n/usr/lib/x86_64-linux-gnu/libgtk-4.so.1\n"
            "/usr/lib/x86_64-linux-gnu/gtk-4.0/4.0.0/printbackends/libprintbackend-file.so\n"
        )
        (info / "libwebkitgtk-6.0-4:amd64.list").write_text(
            "/usr/lib/x86_64-linux-gnu/webkitgtk-6.0/WebKitWebProcess\n"
        )
        (info / "libudev1:amd64.list").write_text("/lib/x86_64-linux-gnu/libudev.so.1\n")
        (info / "libpulse0:amd64.list").write_text("/usr/lib/x86_64-linux-gnu/pulseaudio/libpulsecommon-17.0.so\n")
        (info / "libjbig0:amd64.list").write_text("/usr/share/doc/libjbig0/copyright\n")
        (info / "libatomic1:amd64.list").write_text("/usr/share/doc/libatomic1\n")
        (info / "twin-a.list").write_text("/usr/lib/x86_64-linux-gnu/libtwin.so.1\n")
        (info / "twin-b.list").write_text("/usr/lib/libtwin.so.1\n")

        def tree(name: str, files: list[str]) -> pathlib.Path:
            appdir = root / name
            for rel in files:
                (appdir / rel).parent.mkdir(parents=True, exist_ok=True)
                (appdir / rel).write_text("x")
            return appdir

        ours = [
            "AppRun",
            "app.whelk.Whelk.desktop",
            "apprun-hooks/linuxdeploy-plugin-gtk.sh",
            "usr/bin/whelk",
            "usr/bin/whelk-tui",
            "usr/share/icons/hicolor/256x256/apps/app.whelk.Whelk.png",
            "usr/share/doc/whelk/NOTICES.md",
            "usr/share/doc/whelk/licenses/MIT.txt",
            "usr/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache",
        ]
        good = tree(
            "good",
            ours
            + [
                "usr/lib/libgtk-4.so.1",
                "usr/lib/gtk-4.0/4.0.0/printbackends/libprintbackend-file.so",
                "usr/lib/webkitgtk-6.0/WebKitWebProcess",
                "usr/lib/libudev.so.1",
                "usr/lib/libpulsecommon-17.0.so",
                "usr/share/doc/libjbig0/copyright",
                "usr/share/doc/libatomic1/copyright",
            ],
        )
        (good / "usr/lib/libgtk-4.so").symlink_to("libgtk-4.so.1")
        (info / "libgtk-4-dev:amd64.list").write_text("/usr/lib/x86_64-linux-gnu/libgtk-4.so\n")
        packages, unowned = owners(good, info)
        want = {"libgtk-4-1", "libgtk-4-dev", "libwebkitgtk-6.0-4", "libudev1", "libpulse0", "libjbig0", "libatomic1"}
        if packages != want or unowned:
            failures.append(f"a bundled tree maps to {sorted(packages)} with {unowned} unowned, not {sorted(want)}")

        asked: list[set[str]] = []
        out = manifest(good, info, lambda p: asked.append(p) or "libgtk-4-1 4.18.6+ds-2 gtk4 4.18.6+ds-2\n")
        if asked != [want] or not out.startswith("libgtk-4-1 "):
            failures.append("the manifest does not query the packages it found")

        stray = tree("stray", ["usr/lib/libmystery.so.3", "usr/share/doc/notapackage/copyright", "usr/bin/whelk"])
        try:
            manifest(stray, info, lambda p: "")
            failures.append("a library no package owns passed")
        except SystemExit as refusal:
            if "usr/lib/libmystery.so.3" not in str(refusal) or "notapackage" not in str(refusal):
                failures.append("the refusal does not name the unowned file")

        twin = tree("twin", ["usr/lib/libtwin.so.1"])
        _, unowned = owners(twin, info)
        if not unowned or "twin-a" not in unowned[0]:
            failures.append("a file two packages claim was attributed to one of them")

        empty = tree("empty", ours)
        try:
            manifest(empty, info, lambda p: "")
            failures.append("an AppDir with nothing from a package produced a manifest")
        except SystemExit:
            pass

        for rel in ("usr/share/doc/whelk", "app.whelk.Whelk.desktop"):
            if not is_ours(rel if "/" not in rel else rel + "/x"):
                failures.append(f"{rel} is not counted as written by this repository")
        if is_ours("usr/share/doc/libwhelkish/copyright") or is_ours("usr/lib/AppRun"):
            failures.append("a file outside the repository's own paths is counted as ours")

        built = built_lines("libtiff.so.6 4.7.0 tiff 4.7.0-3+deb13u3\n\n")
        (info / "libtiff6:amd64.list").write_text("/usr/lib/x86_64-linux-gnu/libtiff.so.6\n")
        rebuilt = tree("rebuilt", ours + ["usr/lib/libgtk-4.so.1", "usr/lib/libtiff.so.6"])
        out = manifest(rebuilt, info, lambda p: asked.append(p) or "libgtk-4-1 4.18.6+ds-2 gtk4 4.18.6+ds-2\n", built)
        if asked[-1] != {"libgtk-4-1"} or out != "libgtk-4-1 4.18.6+ds-2 gtk4 4.18.6+ds-2\nlibtiff.so.6 4.7.0 tiff 4.7.0-3+deb13u3\n":
            failures.append(f"a self-built library is attributed to a Debian package, or is missing from the list: {out!r}")
        try:
            manifest(tree("unbuilt", ours + ["usr/lib/libgtk-4.so.1"]), info, lambda p: "", built)
            failures.append("a self-built library that is not in the AppDir passed")
        except SystemExit as refusal:
            if "usr/lib/libtiff.so.6" not in str(refusal):
                failures.append("the refusal does not name the missing self-built library")
        for bad in ("libtiff.so.6 4.7.0 tiff\n", "usr/lib/libtiff.so.6 4.7.0 tiff 4.7.0\n"):
            try:
                built_lines(bad)
                failures.append(f"a malformed built line passed: {bad!r}")
            except SystemExit:
                pass

        if QUERY_FORMAT != "${Package} ${Version} ${source:Package} ${source:Version}\\n":
            failures.append("the query no longer names the source package and its version")

    for failure in failures:
        print(f"FAIL: {failure}", file=sys.stderr)
    if failures:
        print(f"appimage-packages.py: {len(failures)} case(s) failed", file=sys.stderr)
        return 1
    print("appimage-packages.py: self-test clean")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("appdir", nargs="?", type=pathlib.Path)
    parser.add_argument("--dpkg-info", type=pathlib.Path, default=DPKG_INFO)
    parser.add_argument("--built", type=pathlib.Path)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    if not args.appdir:
        parser.error("pass the AppDir to read")
    built = built_lines(args.built.read_text()) if args.built else {}
    sys.stdout.write(manifest(args.appdir, args.dpkg_info, built=built))
    return 0


if __name__ == "__main__":
    sys.exit(main())
