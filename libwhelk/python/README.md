# `libwhelk` for Python

This is a `ctypes` binding over `libwhelk`, the stable C ABI on `whelk-core`.
**It has no dependencies**: `ctypes` is in the standard library.

The wheel is not on PyPI. Install it from the downloads site. The platform is
`macosx_11_0_universal2` or `manylinux_2_28_x86_64`. The distribution is
`libwhelk`, and the import name is `whelk`:

```
pip install https://downloads.getwhelk.com/libwhelk/live/<version>/libwhelk-<version>-py3-none-<platform>.whl
```

```python
import whelk

whelk.version()                 # the core this library wraps
whelk.parse_command("/loop 20")
whelk.decode_pairing_code(raw)
whelk.fold_event_log([(timestamp_ms, event_json), ...])
whelk.replay_script(archive)    # the turns an exported session holds
whelk.score(reference, candidate)  # one exported session against another
```

Only the server does a replay that runs a model, from `whelk sessions replay`.
A partner grant gets to the inference routes only. `score` reads two exported
archives and needs no server.

## Find the library

The binding looks for the library in this order:

1. `WHELK_LIBRARY`.
2. Beside the package.
3. The `target/{release,debug}` of the workspace.
4. The platform loader.

Thus a checkout works with nothing installed:

```sh
cargo build --manifest-path libwhelk/Cargo.toml
PYTHONPATH=libwhelk/python python3 -c "import whelk; print(whelk.version())"
```

## What it is not

It is **not a second implementation**. Every call moves bytes across the
boundary and gives back what Rust decided. Python has no fold, no decoder and
no command table.

It **does not open the record**. The encrypted event log is SQLCipher with a
key from a platform secret store. A binding that opened it would be a second
answer to the question of where the data of a person lives. Give it events that
you already read.

## Tests

Every case loads the real library and calls it. Nothing is a mock, because
this package is only the boundary.

```sh
cargo build --manifest-path libwhelk/Cargo.toml
python3 libwhelk/python/tests/test_whelk.py
```

## Partner SDK

`whelk.partner` is a separate client that uses only HTTP. It is for a
third-party app that runs inference on the Whelk Server of its user. It carries
no FFI and needs no compiled library. It finds the server, sends a partner
grant as the bearer token, and calls `/v1/*`.

```python
from whelk.partner import Partner

partner = Partner("http://192.168.1.10:41235", grant)  # grant from `whelk partner grant`
partner.capabilities()                                # GET /.well-known/whelk
partner.models()                                      # the models the grant may call
partner.chat("local/qwen2.5-coder", messages)
```

It **sends inference only to the server that the user runs**. With no server
address, it raises `WhelkServerUnavailable`, the hard "no runtime" error. It
does not connect to a cloud provider of its own.
