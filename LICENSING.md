# Licensing

> The Apache-2.0 and Business Source License 1.1 texts in `LICENSES/` are the
> unmodified standard texts. The BSL Parameters are Whelk's.

Whelk is open-core (ADR-0145). The platform is open source. The native apps are
source-available. The source is public at `https://github.com/getwhelk/whelk`
(ADR-0193). `REUSE.toml` is the machine-readable form of this page: it
assigns an SPDX license to every path, and `xtask lint-licensing` holds
the two to each other.

## Apache-2.0: the platform

Everything not named in the next section, including:

- Whelk Server (`whelk-server/`) and its crates: `whelk-tools/`, `whelk-connectors/`,
  `whelk-sandbox/`, `whelk-acp/`.
- The core: `whelk-core/`, `whelk-sync-fold/`, `libwhelk/`.
- The client core and SDKs: `whelk-server-client/`, `whelk-record/`,
  `whelk-speech/`, `WhelkKit/`, `WhelkSSH/`, `android/core/`.
- The services and tooling: `site/`, `account/`, `relay/`, `demo/`, `eval/`,
  `mock-server/`, `mock-server-api/`, `scripts/`, `ci/`, `docs/`, `design/`.

The text is `LICENSE` and `LICENSES/Apache-2.0.txt`.

## Business Source License 1.1: the native apps

- The Apple app and its extensions: `Whelk/`, `WhelkWidgets/`,
  `WhelkShareExtension/`, `WhelkTunnel/`, `WhelkTests/`, `WhelkUITests/`,
  `project.yml`.
- The Android app: `android/app/`.
- The Linux app: `linux/`.
- The terminal app: `whelk-tui/`, `whelk-cli/`.

The text and its Parameters are `LICENSES/LicenseRef-Whelk-BSL-1.1.txt`.

- **Additional Use Grant:** personal use, and internal use that is not
  commercial use. Any other production or commercial use needs a Whelk
  commercial license.
- **Change Date:** four years after a version is first made public. Each version
  has its own date.
- **Change License:** Apache-2.0.

Each Enterprise seat includes a commercial license for the apps. Enterprise
seats are on sale at `https://account.getwhelk.com/` (ADR-0189).

## The Enterprise module: commercial, and not in this repository

Enterprise is a separately licensed module that Whelk Server loads through a
plugin interface. Its source is not here, and no license on this page grants
it. The community server builds and runs in full without it.

## Third-party code

Code that Whelk did not write keeps its own license:

- The fonts in `Whelk/Resources/Fonts/` and `site/fonts/`: SIL OFL 1.1.
- The vendored OpenBSD sources in `WhelkSSH/Sources/CBCryptPBKDF/`: BSD
  3-clause (`blowfish.c`, `private/blf.h`) and ISC (`bcrypt_pbkdf.c`).
- Every dependency: its own license, as `NOTICES.md` records.

## The name and the mark

No license here grants any right to the Whelk name, the mark or the logo.
`TRADEMARK.md` says what is allowed.

## The boundary

Apache-2.0 code must never depend on BSL code, or the platform would carry the
app license into everything that links it. `xtask lint-licensing` refuses a
Rust crate or the Android core module under Apache-2.0 that depends on a path
under BSL.
