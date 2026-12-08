#!/usr/bin/env python3
import argparse
import base64
import datetime
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
DOWNLOADS = "https://downloads.getwhelk.com"
NPM_SCOPE = "@getwhelk"
USER_AGENT = "whelk-release-lane"
WRANGLER = ["npx", "--yes", "wrangler@4.112.0"]
LIBRARIES = {"linux": "libwhelk-linux-x86_64.so", "macos": "libwhelk-macos-universal.dylib"}
PACKAGED_AS = {"linux": "libwhelk.so", "macos": "libwhelk.dylib"}
PACKAGES = ("js", "node")
SKIP = {"node_modules", "package-lock.json"}


def versions(channel: str, build: str, base: str) -> tuple[str, str, str] | None:
    if channel == "live":
        return base, base, "latest"
    if channel == "beta":
        return f"{base}rc{build}", f"{base}-rc.{build}", "next"
    if channel == "nightly":
        return None
    raise ValueError(f"{channel} is not nightly, beta or live, so no package version follows from it.")


def other(platform: str) -> str:
    return "macos" if platform == "linux" else "linux"


def bare_name(scoped: str) -> str:
    return scoped.rsplit("/", 1)[-1]


def tarball_url(bare: str, npm_version: str) -> str:
    return f"{DOWNLOADS}/{NPM_SCOPE}/{bare}/-/{bare}-{npm_version}.tgz"


def tarball_key(bare: str, npm_version: str) -> str:
    return f"npm/{NPM_SCOPE}/{bare}/-/{bare}-{npm_version}.tgz"


def packument_key(bare: str) -> str:
    return f"npm/{NPM_SCOPE}/{bare}/packument.json"


def fetch(url: str) -> bytes | None:
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    try:
        with urllib.request.urlopen(request, timeout=60) as answer:
            return answer.read()
    except urllib.error.HTTPError as why:
        if why.code == 404:
            return None
        raise SystemExit(f"::error::{url} answered HTTP {why.code}. Check the downloads host, then run the lane again.")


def other_library(channel: str, pep440: str, platform: str) -> bytes | None:
    name = LIBRARIES[other(platform)]
    base = f"{DOWNLOADS}/libwhelk/{channel}/{pep440}/{name}"
    body = fetch(base)
    if body is None:
        return None
    digest = (fetch(f"{base}.sha256") or b"").decode().split()
    if not digest or hashlib.sha256(body).hexdigest() != digest[0]:
        raise SystemExit(f"::error::{base} does not match its published .sha256, so no npm package was built from it.")
    return body


def assemble(package: str, npm_version: str, libraries: dict[str, bytes], out: pathlib.Path) -> pathlib.Path:
    source = REPO_ROOT / "libwhelk" / package
    target = out / package
    shutil.copytree(source, target, ignore=lambda _, names: [n for n in names if n in SKIP])
    manifest = json.loads((target / "package.json").read_text())
    manifest["version"] = npm_version
    (target / "package.json").write_text(json.dumps(manifest, indent=2) + "\n")
    for platform, body in libraries.items():
        (target / PACKAGED_AS[platform]).write_bytes(body)
    return target


def pack(target: pathlib.Path, out: pathlib.Path) -> pathlib.Path:
    result = subprocess.run(
        ["npm", "pack", "--pack-destination", str(out)],
        cwd=target,
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        print(result.stderr, file=sys.stderr)
        raise SystemExit(f"::error::npm pack of {target.name} failed. The output above says why.")
    produced = [line.strip() for line in result.stdout.splitlines() if line.strip().endswith(".tgz")]
    if not produced:
        raise SystemExit(f"::error::npm pack of {target.name} named no tarball on its output.")
    return out / produced[-1]


def dist_for(tarball: pathlib.Path, url: str) -> dict:
    data = tarball.read_bytes()
    integrity = "sha512-" + base64.b64encode(hashlib.sha512(data).digest()).decode()
    return {"tarball": url, "shasum": hashlib.sha1(data).hexdigest(), "integrity": integrity}


def merge_packument(existing: dict | None, manifest: dict, tag: str, dist: dict, now: str) -> dict:
    name = manifest["name"]
    version = manifest["version"]
    doc = existing if existing else {"_id": name, "name": name, "dist-tags": {}, "versions": {}, "time": {}}
    doc["_id"] = name
    doc["name"] = name
    doc.setdefault("description", manifest.get("description", ""))
    version_doc = dict(manifest)
    version_doc["dist"] = dist
    doc.setdefault("versions", {})[version] = version_doc
    doc.setdefault("dist-tags", {})[tag] = version
    times = doc.setdefault("time", {})
    times.setdefault("created", now)
    times["modified"] = now
    times[version] = now
    return doc


def load_packument(bare: str) -> dict | None:
    body = fetch(f"{DOWNLOADS}/{NPM_SCOPE}/{bare}/packument.json")
    if body is None:
        return None
    return json.loads(body)


def r2_put(key: str, path: pathlib.Path, bucket: str) -> None:
    override = os.environ.get("PUBLISH_LIBWHELK_R2")
    if override:
        subprocess.run([override, "put", key, str(path)], check=True)
        return
    subprocess.run(
        WRANGLER + ["r2", "object", "put", f"{bucket}/{key}", "--file", str(path), "--remote"],
        check=True,
    )


def publish_npm(channel: str, build: str, base: str, platform: str, library: str) -> int:
    found = versions(channel, build, base)
    if found is None:
        print(f"publish-libwhelk: the {channel} channel publishes no package")
        return 0
    pep440, npm_version, tag = found
    theirs = other_library(channel, pep440, platform)
    if theirs is None:
        print(f"publish-libwhelk: the {other(platform)} library for {pep440} is not published yet; its lane publishes npm")
        return 0

    override = os.environ.get("PUBLISH_LIBWHELK_R2")
    bucket = os.environ.get("WHELK_R2_BUCKET", "")
    if not bucket and not override:
        print("::notice::WHELK_R2_BUCKET is not set, so no npm package was published to the download bucket.")
        return 0
    if not override:
        if not os.environ.get("CLOUDFLARE_API_TOKEN"):
            raise SystemExit("::error::WHELK_R2_BUCKET is set but CLOUDFLARE_API_TOKEN is not, so wrangler cannot authenticate. Set both or neither.")
        if not os.environ.get("CLOUDFLARE_ACCOUNT_ID"):
            raise SystemExit("::error::CLOUDFLARE_ACCOUNT_ID is not set, so wrangler cannot name the account that holds the bucket. Declare it on the lane; the secret store holds it.")

    libraries = {platform: pathlib.Path(library).read_bytes(), other(platform): theirs}
    now = datetime.datetime.now(datetime.timezone.utc).isoformat()
    with tempfile.TemporaryDirectory() as tmp:
        work = pathlib.Path(tmp)
        for package in PACKAGES:
            target = assemble(package, npm_version, libraries, work / package)
            manifest = json.loads((target / "package.json").read_text())
            bare = bare_name(manifest["name"])
            out = work / f"{package}-out"
            out.mkdir()
            tarball = pack(target, out)
            dist = dist_for(tarball, tarball_url(bare, npm_version))
            r2_put(tarball_key(bare, npm_version), tarball, bucket)
            doc = merge_packument(load_packument(bare), manifest, tag, dist, now)
            doc_path = out / "packument.json"
            doc_path.write_text(json.dumps(doc, indent=2) + "\n")
            r2_put(packument_key(bare), doc_path, bucket)
            print(f"publish-libwhelk: published {manifest['name']} {npm_version} (tag {tag}) to the download bucket")
    return 0


def self_test() -> int:
    failures: list[str] = []

    def expect(ok: bool, what: str) -> None:
        if not ok:
            failures.append(what)

    expect(versions("live", "1084", "2026.10.0") == ("2026.10.0", "2026.10.0", "latest"), "live publishes the plain version")
    expect(versions("beta", "1084", "2026.10.0") == ("2026.10.0rc1084", "2026.10.0-rc.1084", "next"), "beta publishes an rc")
    expect(versions("nightly", "1084", "2026.11.0") is None, "nightly publishes no package")
    try:
        versions("alpha", "1", "1.0.0")
        expect(False, "an unknown channel is refused")
    except ValueError:
        pass
    expect(other("linux") == "macos" and other("macos") == "linux", "each lane waits for the other platform")

    expect(bare_name("@getwhelk/core") == "core", "the scope drops from the package name")
    expect(bare_name("@getwhelk/core-node") == "core-node", "the node package keeps its bare name")
    expect(
        tarball_url("core", "2026.10.0") == "https://downloads.getwhelk.com/@getwhelk/core/-/core-2026.10.0.tgz",
        "the tarball url is the absolute downloads url the Worker serves",
    )
    expect(
        tarball_key("core", "2026.10.0-rc.7") == "npm/@getwhelk/core/-/core-2026.10.0-rc.7.tgz",
        "the tarball key sits under the npm layout the Worker reads",
    )
    expect(packument_key("core-node") == "npm/@getwhelk/core-node/packument.json", "the packument sits at the package root")

    with tempfile.TemporaryDirectory() as tmp:
        for package in PACKAGES:
            target = assemble(package, "2026.10.0-rc.7", {"linux": b"so", "macos": b"dylib"}, pathlib.Path(tmp) / package)
            manifest = json.loads((target / "package.json").read_text())
            expect(manifest["version"] == "2026.10.0-rc.7", f"{package} carries the npm version")
            for name in PACKAGED_AS.values():
                expect(name in manifest["files"], f"{package} lists {name} in files")
                expect((target / name).exists(), f"{package} carries {name}")
            expect(not (target / "node_modules").exists(), f"{package} leaves node_modules out")

    manifest = {"name": "@getwhelk/core", "version": "2026.10.0", "description": "core"}
    dist = {"tarball": tarball_url("core", "2026.10.0"), "shasum": "a" * 40, "integrity": "sha512-xx"}
    created = merge_packument(None, manifest, "latest", dist, "2026-10-01T00:00:00+00:00")
    expect(created["dist-tags"]["latest"] == "2026.10.0", "a new packument names the latest version")
    expect(created["versions"]["2026.10.0"]["dist"]["tarball"].endswith("core-2026.10.0.tgz"), "the version carries its tarball url")

    older = {
        "name": "@getwhelk/core",
        "version": "2026.9.0",
        "description": "core",
    }
    older_doc = merge_packument(None, older, "latest", {"tarball": tarball_url("core", "2026.9.0"), "shasum": "b" * 40, "integrity": "sha512-yy"}, "2026-09-01T00:00:00+00:00")
    merged = merge_packument(older_doc, manifest, "latest", dist, "2026-10-01T00:00:00+00:00")
    expect("2026.9.0" in merged["versions"], "a merge keeps an older version installable")
    expect("2026.10.0" in merged["versions"], "a merge adds the new version")
    expect(merged["dist-tags"]["latest"] == "2026.10.0", "a merge moves the tag to the new version")
    expect(merged["time"]["created"] == "2026-09-01T00:00:00+00:00", "a merge keeps the first created time")

    for failure in failures:
        print(f"FAIL: {failure}", file=sys.stderr)
    print("publish-libwhelk.py: self-test " + ("failed" if failures else "clean"))
    return 1 if failures else 0


def main() -> int:
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    parser = argparse.ArgumentParser(description="Publish libwhelk's npm packages for a beta or live channel to the download bucket.")
    sub = parser.add_subparsers(dest="command", required=True)
    for name in ("versions", "npm"):
        command = sub.add_parser(name)
        command.add_argument("--channel", required=True)
        command.add_argument("--build", required=True)
        command.add_argument("--base", required=True)
        if name == "npm":
            command.add_argument("--platform", required=True, choices=sorted(LIBRARIES))
            command.add_argument("--library", required=True)
    args = parser.parse_args()
    if args.command == "versions":
        found = versions(args.channel, args.build, args.base)
        print(" ".join(found) if found else "none")
        return 0
    return publish_npm(args.channel, args.build, args.base, args.platform, args.library)


if __name__ == "__main__":
    sys.exit(main())
