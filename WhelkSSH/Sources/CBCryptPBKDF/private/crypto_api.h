/* The SHA-512 `bcrypt_pbkdf.c` asks for, taken from the platform rather than
 * written here.
 *
 * Upstream this header comes from OpenSSH and points at a SUPERCOP SHA-512.
 * This one points at CommonCrypto, which is the system implementation Apple
 * ships and maintains. That is the whole shape of this change: the bcrypt and
 * Blowfish parts are vendored unmodified because no library provides them, and
 * every primitive that *is* provided comes from a library.
 *
 * `bcrypt_pbkdf.c` uses exactly two names from this header, and both are
 * defined to what CommonCrypto already exposes.
 */

#ifndef WHELK_CRYPTO_API_H
#define WHELK_CRYPTO_API_H

#include <CommonCrypto/CommonDigest.h>
#include <stddef.h>
#include <stdint.h>

#define crypto_hash_sha512_BYTES CC_SHA512_DIGEST_LENGTH

/* Signature matches the one `bcrypt_pbkdf.c` calls: digest first, then the
 * message and its length. It returns 0, as upstream's does, and the vendored
 * file ignores the value.
 */
static inline int crypto_hash_sha512(uint8_t *out, const uint8_t *in,
                                     unsigned long long inlen) {
  CC_SHA512(in, (CC_LONG)inlen, out);
  return 0;
}

#endif /* WHELK_CRYPTO_API_H */
