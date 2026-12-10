# Open-sourcing libwhelk

libwhelk is the stable C ABI over whelk-core. It is for callers that do not use
Swift or Kotlin. Its bindings and its header are licensed Apache-2.0. The source is
public in this repository. This document gives the scope of that
statement. Refer to tenet 8 and ARCHITECTURE decision 48.

## What ships as source, and what does not

Two later decisions replaced the first answer here. ADR-0145 holds the
current answer. libwhelk is no longer an open binding
over a closed core. Each libwhelk path is Apache-2.0, and the core under it is
Apache-2.0 too:

- `libwhelk/python`, `libwhelk/js` and `libwhelk/node`: the bindings.
- `libwhelk/include/libwhelk.h`: the committed C header, which is the public
  contract.
- `libwhelk/src`: the Rust shim that compiles into the library.
- `whelk-core`: the portable core under the ABI.

`LICENSING.md` and `REUSE.toml` are the map. The source is in
`getwhelk/whelk`, which is public.

## License

The license is Apache-2.0, not MIT, because Apache-2.0 has an explicit patent
grant. Other people embed the bindings in their code, so the grant is worth
the longer text. The license text is `legal/licenses/Apache-2.0.txt`. Each
binding has a `LICENSE` file. `REUSE.toml` gives every path an SPDX identifier:
the libwhelk paths and `whelk-core` take `Apache-2.0` from its default
annotation. The C header also carries its identifier inline.

## Home and provenance

`getwhelk/whelk` is the source of truth. `getwhelk/libwhelk` holds the builds.
The release lane builds and signs the library for each platform. It then
publishes the signed libraries and the committed header there as release
assets. Nobody does work in `getwhelk/libwhelk`.

## Packaging

`scripts/release-libwhelk-publish.sh` publishes from the two release lanes. The
channel decides what the script publishes (the maintainer, 2026-10-01):

- `nightly` (main): the library, the header and a `libwhelk/<channel>/latest.json`
  pointer go to the downloads site. There is no wheel or npm package.
- `beta` (a `beta-<build>` tag): the wheel `<version>rcN` and npm
  `<version>-rc.N` under the `next` tag, such as `2113.0.0rc1400`. N is the
  build number.
- `live`: the wheel and npm `<version>`, such as `2113.0.0`, with the npm tag
  `latest`.

`release.yml` runs `release-libwhelk-linux` and `release-libwhelk-macos` on
the nightly, beta and live channels. A beta or live run waits for the release
approval. The rc channel has no package version, so an rc run skips them.

The packages:

- Python: the `libwhelk` wheel, on the downloads site at
  `libwhelk/<channel>/<version>/` and on the `libwhelk-v<version>` release. Whelk does not publish to PyPI (the maintainer,
  2026-12-09).
  - The package has no dependency, because ctypes is stdlib.
  - The distribution is `libwhelk`, and the import is `whelk`.
  - Each platform lane uploads its own wheel. The macOS wheel is a signed,
    notarized universal binary with the tag `macosx_11_0_universal2`.
  - `cargo zigbuild` builds the Linux library against glibc 2.28. The lane
    fails if the library needs a newer glibc symbol. Thus the lane checks the
    `manylinux_2_28_x86_64` tag and does not assume it.
- Rust: the `libwhelk` crate itself.
  - A Rust consumer pins the crate from the repository, not crates.io, because
    `publish = false` holds tenet 8. A git dependency at a tag or a commit
    works.
  - The consumer calls the native `whelk::server` API with cargo. It uses no C
    ABI, no FFI and no prebuilt shared library.
  - `libwhelk-example` is a minimal consumer. Its test runs a remote coding run
    end to end against a fake server, so the Rust binding is proven in CI.
  - `libwhelk/README.md` documents it, and `docs/libwhelk-remote-run.md` is the
    run contract.
- JavaScript and Node: `@getwhelk/core` and `@getwhelk/core-node` on the
  download registry at `https://downloads.getwhelk.com`. An install needs no
  token.
  - `scripts/publish-libwhelk.py npm` writes each package and its packument to
    R2 with wrangler. The upload authenticates with `CLOUDFLARE_API_TOKEN`.
  - Each package holds the two platform libraries next to the file. The loader
    selects one by its suffix.
  - Each lane first uploads its library to the downloads site. The lane that
    runs second assembles and publishes the two packages.
- The `getwhelk/libwhelk` GitHub release `libwhelk-v<npm version>` gets the
  libraries of each platform, the header and the wheel. A beta release is a
  pre-release. The upload uses `WHELK_LIBWHELK_TOKEN`, a token with contents
  write on `getwhelk/libwhelk` only.

Each platform has its own signed library binary. The packages hold the binding
source and the applicable library for the host.

## Developer-page track

`site/developers` has a libwhelk section. It gives the package install
lines and says what the library is. It says that the library, the bindings and
the core are Apache-2.0. It also says that the ABI is eight pure functions and
a client for the operator's Whelk Server: models, a streamed chat, a Work
session, and a remote coding run. It names no capability that the ABI does not
have.

The remote coding run is the client's keystone (ABI 4). A caller
submits a repo reference and a task; the server clones the repo, runs its own
agent on its own hosted model in an ephemeral sandbox, and returns the edited
tree as a diff. The server never pushes. The caller sends no workspace path and
no model endpoint. The run carries a per-run git clone token, a per-run MCP
grant and an egress allowlist, which the server holds in memory for the run and
drops at teardown (ADR-0174).
