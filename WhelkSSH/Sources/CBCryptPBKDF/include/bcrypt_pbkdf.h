/* The one entry point Swift calls.
 *
 * Ours, not upstream's. `bcrypt_pbkdf.c` defines this function and no vendored
 * header declares it: in the OpenSSH tree the declaration lives in that
 * project's own `misc.h`. Declaring it here rather than editing `blf.h` keeps
 * every vendored file byte-identical to upstream, which is the point of
 * vendoring them. See PROVENANCE.md.
 *
 * The signature is copied from the definition in `bcrypt_pbkdf.c`.
 */

#ifndef WHELK_BCRYPT_PBKDF_H
#define WHELK_BCRYPT_PBKDF_H

#include <stddef.h>
#include <stdint.h>

/* Returns 0 on success and -1 when the arguments are refused: no passphrase, no
 * salt, no output, zero rounds, or a length that would overflow. The caller
 * checks it.
 */
int bcrypt_pbkdf(const char *pass, size_t passlen, const uint8_t *salt,
                 size_t saltlen, uint8_t *key, size_t keylen,
                 unsigned int rounds);

#endif /* WHELK_BCRYPT_PBKDF_H */
