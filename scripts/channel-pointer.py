#!/usr/bin/env python3
import argparse
import json
import pathlib
import sys
import time
import urllib.error
import urllib.request

HOST = "https://downloads.getwhelk.com"
KINDS = {
    "tui": {
        "linux-x86_64": "whelk-tui-linux-x86_64",
        "macos-universal": "whelk-tui-macos-universal",
    },
    "server-linux": {
        "whelk-server-linux-x86_64": "whelk-server-linux-x86_64",
        "whelk-server-linux-aarch64": "whelk-server-linux-aarch64",
        "whelk-cli-linux-x86_64": "whelk-cli-linux-x86_64",
        "whelk-cli-linux-aarch64": "whelk-cli-linux-aarch64",
        "whelk-llama-linux-x86_64.tar.gz": "whelk-llama-linux-x86_64.tar.gz",
        "whelk-llama-linux-aarch64.tar.gz": "whelk-llama-linux-aarch64.tar.gz",
    },
    "server-macos": {
        "whelk-server": "whelk-server",
        "whelk-cli-macos": "whelk-cli-macos",
        "whelk-llama-macos.tar.gz": "whelk-llama-macos.tar.gz",
        "whelk-egress-proxy.tar": "whelk-egress-proxy.tar",
    },
    "hub-linux": {
        "whelk-hub-linux-x86_64": "whelk-hub-linux-x86_64",
        "whelk-hub-linux-aarch64": "whelk-hub-linux-aarch64",
        "whelk-cli-linux-x86_64": "whelk-cli-linux-x86_64",
        "whelk-cli-linux-aarch64": "whelk-cli-linux-aarch64",
        "whelk-llama-linux-x86_64.tar.gz": "whelk-llama-linux-x86_64.tar.gz",
        "whelk-llama-linux-aarch64.tar.gz": "whelk-llama-linux-aarch64.tar.gz",
    },
    "hub-macos": {
        "whelk-hub": "whelk-hub",
        "whelk-cli-macos": "whelk-cli-macos",
        "whelk-llama-macos.tar.gz": "whelk-llama-macos.tar.gz",
        "whelk-egress-proxy.tar": "whelk-egress-proxy.tar",
    },
    "libwhelk": {
        "linux-x86_64": "libwhelk-linux-x86_64.so",
        "macos-universal": "libwhelk-macos-universal.dylib",
        "header": "libwhelk.h",
    },
}


def download_url(kind: str, channel: str, version: str, artifact: str) -> str:
    return f"{HOST}/{kind}/{channel}/{version}/{artifact}"


def base_version(version: str) -> tuple[int, ...]:
    core, _, build = version.split("+", 1)[0].partition("-")
    return tuple(int(part) for part in core.split(".")) + ((int(build),) if build else ())


class NewerPointer(Exception):
    pass


def merged(
    existing: dict | None, channel: str, version: str, platform: str, sha: str, size: int, kind: str = "tui"
) -> dict:
    platforms_of_kind = KINDS[kind]
    if platform not in platforms_of_kind:
        raise ValueError(f"{platform} is not a {kind} platform. Use one of {', '.join(platforms_of_kind)}.")
    platforms: dict = {}
    if existing and existing.get("version") == version:
        platforms = dict(existing.get("platforms") or {})
    elif existing and base_version(existing["version"]) > base_version(version):
        raise NewerPointer(
            f"{kind}/{channel}/latest.json already names {existing['version']}, which is newer than "
            f"{version}, so this run did not replace it. Run the lane at the commit that carries "
            f"the newer version, or at a newer one."
        )
    platforms[platform] = {
        "url": download_url(kind, channel, version, platforms_of_kind[platform]),
        "sha256": sha,
        "size": size,
    }
    return {"version": version, "channel": channel, "platforms": dict(sorted(platforms.items()))}


def read_existing(path: str | None) -> dict | None:
    if not path:
        return None
    file = pathlib.Path(path)
    if not file.exists() or not file.read_text().strip():
        return None
    return json.loads(file.read_text())


def fetch_existing(kind: str, channel: str) -> dict | None:
    url = f"{HOST}/{kind}/{channel}/latest.json?fresh={int(time.time())}"
    try:
        request = urllib.request.Request(url, headers={"User-Agent": "whelk-release-lane"})
        with urllib.request.urlopen(request, timeout=30) as answer:
            return json.loads(answer.read())
    except urllib.error.HTTPError as why:
        if why.code == 404:
            return None
        raise SystemExit(
            f"::error::reading {url} answered HTTP {why.code}, so the current pointer is unknown and "
            f"nothing was written. Check the downloads host, then run the lane again."
        )


FIXTURE = pathlib.Path(__file__).resolve().parent.parent / "whelk-cli" / "tests" / "fixtures" / "server-release"


def published_pointers_agree() -> bool:
    for kind in ("server-linux", "server-macos"):
        published = json.loads((FIXTURE / kind / "nightly" / "latest.json").read_text())
        if not (FIXTURE / kind / "nightly" / published["version"]).is_dir():
            return False
        doc = None
        for platform, entry in published["platforms"].items():
            doc = merged(doc, "nightly", published["version"], platform, entry["sha256"], entry["size"], kind=kind)
        if doc != published:
            return False
    return True


def self_test() -> int:
    failures: list[str] = []

    def expect(ok: bool, what: str) -> None:
        if not ok:
            failures.append(what)

    linux = ("linux-x86_64", "aaa", 1)
    macos = ("macos-universal", "bbb", 2)
    for first, second in ((linux, macos), (macos, linux)):
        doc = merged(None, "nightly", "2026.10.0-1359", *first)
        doc = merged(doc, "nightly", "2026.10.0-1359", *second)
        expect(set(doc["platforms"]) == set(KINDS["tui"]), f"{first[0]} then {second[0]} keeps both platforms")

    doc = merged(None, "nightly", "1.0.0-1359", *linux)
    expect(doc["version"] == "1.0.0-1359", "the pointer reports the version and build")
    expect(
        doc["platforms"]["linux-x86_64"]["url"].endswith("tui/nightly/1.0.0-1359/whelk-tui-linux-x86_64"),
        "the url carries the build the artifact is under",
    )
    expect(set(doc["platforms"]) == {"linux-x86_64"}, "a run with no macOS artifact names no macOS entry")

    live = merged(None, "live", "2.0.0", *macos)
    expect("/live/2.0.0/" in live["platforms"]["macos-universal"]["url"], "a live release is under its plain version")

    old = merged(None, "nightly", "2026.9.0", *macos)
    moved = merged(old, "nightly", "2026.10.0", *linux)
    expect(set(moved["platforms"]) == {"linux-x86_64"}, "a newer version drops the older version's entries")

    newer = merged(None, "nightly", "2026.11.0", *linux)
    try:
        merged(newer, "nightly", "2026.10.0", *macos)
        expect(False, "an older run refuses to replace a newer pointer")
    except NewerPointer:
        pass

    try:
        merged(None, "nightly", "1.0.0", "windows-x86_64", "c", 3)
        expect(False, "an unknown platform is refused")
    except ValueError:
        pass

    json.loads(json.dumps(merged(None, "beta", "2026.10.0", *linux)))

    first = merged(None, "beta", "2026.10.0-1323", *linux)
    second = merged(first, "beta", "2026.10.0-1359", *macos)
    expect(
        second["platforms"]["macos-universal"]["url"].endswith("tui/beta/2026.10.0-1359/whelk-tui-macos-universal"),
        "a beta's url carries the build its tag names",
    )
    expect(set(second["platforms"]) == {"macos-universal"}, "a later beta of one version drops the earlier beta's entries")
    expect(
        first["platforms"]["linux-x86_64"]["url"] != merged(None, "beta", "2026.10.0-1359", *linux)["platforms"]["linux-x86_64"]["url"],
        "two betas of one version name two urls",
    )
    try:
        merged(second, "beta", "2026.10.0-1323", *linux)
        expect(False, "an earlier beta refuses to replace a later beta of the same version")
    except NewerPointer:
        pass

    nightly = merged(None, "nightly", "2026.10.0-1400", *linux)
    nightly = merged(nightly, "nightly", "2026.10.0-1401", *linux)
    expect(
        nightly["platforms"]["linux-x86_64"]["url"].endswith("tui/nightly/2026.10.0-1401/whelk-tui-linux-x86_64"),
        "the nightly pointer names the newest nightly of one version",
    )
    try:
        merged(nightly, "nightly", "2026.10.0-1400", *linux)
        expect(False, "an earlier nightly refuses to replace a later nightly of the same version")
    except NewerPointer:
        pass
    expect(
        base_version("2026.10.0-1359") > base_version("2026.10.0"),
        "a build of a version replaces a pointer written before builds were in the path",
    )

    hub = merged(None, "nightly", "2026.11.0-1400", "whelk-server-linux-x86_64", "d", 4, kind="server-linux")
    hub = merged(hub, "nightly", "2026.11.0-1400", "whelk-server-linux-aarch64", "e", 5, kind="server-linux")
    expect(
        hub["platforms"]["whelk-server-linux-aarch64"]["url"]
        == f"{HOST}/server-linux/nightly/2026.11.0-1400/whelk-server-linux-aarch64",
        "a server-linux pointer names each architecture under its channel and build",
    )
    for cli in ("whelk-cli-linux-x86_64", "whelk-cli-linux-aarch64"):
        hub = merged(hub, "nightly", "2026.11.0-1400", cli, "c", 6, kind="server-linux")
    for engine in ("whelk-llama-linux-x86_64.tar.gz", "whelk-llama-linux-aarch64.tar.gz"):
        hub = merged(hub, "nightly", "2026.11.0-1400", engine, "g", 7, kind="server-linux")
    expect(
        set(hub["platforms"]) == set(KINDS["server-linux"]),
        "the server-linux pointer names both server and CLI architectures and their engines",
    )
    mac = merged(None, "nightly", "2026.11.0-1400", "whelk-server", "d", 4, kind="server-macos")
    mac = merged(mac, "nightly", "2026.11.0-1400", "whelk-cli-macos", "c", 6, kind="server-macos")
    expect(
        mac["platforms"]["whelk-cli-macos"]["url"]
        == f"{HOST}/server-macos/nightly/2026.11.0-1400/whelk-cli-macos",
        "a server-macos pointer names the CLI beside the server",
    )

    hub_linux = merged(None, "nightly", "2026.11.0-1400", "whelk-hub-linux-x86_64", "d", 4, kind="hub-linux")
    for cli in ("whelk-cli-linux-x86_64", "whelk-cli-linux-aarch64"):
        hub_linux = merged(hub_linux, "nightly", "2026.11.0-1400", cli, "c", 6, kind="hub-linux")
    expect(
        "whelk-cli-linux-x86_64" in hub_linux["platforms"],
        "the legacy hub-linux pointer carries the CLI beside the hub binary",
    )
    hub_macos = merged(None, "nightly", "2026.11.0-1400", "whelk-hub", "d", 4, kind="hub-macos")
    hub_macos = merged(hub_macos, "nightly", "2026.11.0-1400", "whelk-cli-macos", "c", 6, kind="hub-macos")
    expect(
        "whelk-cli-macos" in hub_macos["platforms"],
        "the legacy hub-macos pointer carries the CLI beside the hub binary",
    )

    try:
        merged(None, "nightly", "2026.11.0", "linux-x86_64", "f", 6, kind="server-linux")
        expect(False, "a terminal-client platform is refused in a hub pointer")
    except ValueError:
        pass

    lib = merged(None, "nightly", "2026.11.2-2066", "linux-x86_64", "h", 8, kind="libwhelk")
    lib = merged(lib, "nightly", "2026.11.2-2066", "macos-universal", "i", 9, kind="libwhelk")
    lib = merged(lib, "nightly", "2026.11.2-2066", "header", "j", 10, kind="libwhelk")
    expect(
        lib["platforms"]["header"]["url"] == f"{HOST}/libwhelk/nightly/2026.11.2-2066/libwhelk.h",
        "a libwhelk pointer names the header beside the per-platform libraries",
    )
    expect(
        set(lib["platforms"]) == set(KINDS["libwhelk"]),
        "the libwhelk pointer names both libraries and the header",
    )

    expect(published_pointers_agree(), "the published-layout fixture is what this script writes")
    for failure in failures:
        print(f"FAIL: {failure}", file=sys.stderr)
    print("channel-pointer.py: self-test " + ("failed" if failures else "clean"))
    return 1 if failures else 0


def main() -> int:
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    parser = argparse.ArgumentParser(description="Write <kind>/<channel>/latest.json with this run's platform merged in.")
    parser.add_argument("--kind", required=True, choices=sorted(KINDS))
    parser.add_argument("--channel", required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--platform", required=True)
    parser.add_argument("--sha", required=True)
    parser.add_argument("--size", required=True, type=int)
    parser.add_argument("--existing")
    parser.add_argument("--fetch", action="store_true")
    args = parser.parse_args()
    existing = fetch_existing(args.kind, args.channel) if args.fetch else read_existing(args.existing)
    try:
        doc = merged(existing, args.channel, args.version, args.platform, args.sha, args.size, kind=args.kind)
    except NewerPointer as why:
        print(f"::error::{why}", file=sys.stderr)
        return 3
    except ValueError as why:
        print(f"::error::{why}", file=sys.stderr)
        return 1
    print(json.dumps(doc, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
