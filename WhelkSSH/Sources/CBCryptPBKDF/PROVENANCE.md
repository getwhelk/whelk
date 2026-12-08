# Where these files came from, and how to check

`blowfish.c`, `bcrypt_pbkdf.c` and `private/blf.h` are **unmodified** copies from
[openssh-portable](https://github.com/openssh/openssh-portable), `openbsd-compat/`.

Fetched 2026-08-06 from upstream commit `c90f46b62308`.

| file | OpenBSD revision | license | SHA-256 |
| --- | --- | --- | --- |
| `blowfish.c` | 1.20 (2021-11-29) | BSD 3-clause, Niels Provos | `c1ce17befab237bb2e360dd0cf58f0123f27ac4d2458b8db4cc27775c9db403c` |
| `bcrypt_pbkdf.c` | 1.17 (2022-12-27) | ISC, Ted Unangst | `37eb9b8c19d1090a144fcd601360038a56d5379a8f51d0f7d091d74a727a5e4c` |
| `private/blf.h` | 1.8 (2021-11-29) | BSD 3-clause, Niels Provos | `8c110caed5a31a330c8f60d942e9a4fbf42860ec575484c5ad509379d09379f6` |

Check them:

```sh
shasum -a 256 WhelkSSH/Sources/CBCryptPBKDF/blowfish.c \
              WhelkSSH/Sources/CBCryptPBKDF/bcrypt_pbkdf.c \
              WhelkSSH/Sources/CBCryptPBKDF/private/blf.h
```

## The two headers that are not upstream's

`private/includes.h` and `private/crypto_api.h` are **ours**, and neither is
cryptography.

The vendored sources open with `#include "includes.h"`, which in the OpenSSH
tree pulls in that project's configure-generated world. Ours supplies only the
standard headers the two files actually use, so they compile exactly as written.

`crypto_api.h` upstream points at a SUPERCOP SHA-512. Ours points at
CommonCrypto, the implementation Apple ships and maintains. That is the shape of
the whole change: the bcrypt and Blowfish parts are vendored because no library
provides them, and every primitive that *is* provided comes from a library.

## Why vendored rather than taken as a package

Tenet 7 asks for the established implementation, pinned, with the reason written
down. There is no package to take:

- `bcrypt_pbkdf` appears in no Swift or vendored C dependency in this repository.
- swift-crypto's BoringSSL ships `blowfish.h`, but `CCryptoBoringSSL` is
  commented out of swift-crypto's `products`, so it cannot be imported.
- Even reachable, `BF_set_key` is not the salted expensive key setup bcrypt
  needs. Wrong primitive.
- swift-nio-ssh does not parse `openssh-key-v1` private key files at all, which
  is why this code path exists.

So the choice was between our own port and OpenBSD's original. This is the
original.

## Updating

Re-fetch from the same paths, replace the files, update the revisions and hashes
above, and run the suite. `BCryptPBKDFVectorTests` pins the derived key for three
inputs, so a change in behavior fails rather than ships.
