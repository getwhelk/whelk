/* Not OpenBSD's or OpenSSH's `includes.h`.
 *
 * The two vendored sources beside this file are unmodified, and both open with
 * `#include "includes.h"`, which in the OpenSSH portable tree pulls in that
 * project's whole configure-generated world. Vendoring that would mean
 * vendoring OpenSSH. This supplies only what the two files actually use, so
 * they compile exactly as written.
 *
 * Keeping them byte-identical to upstream is the point of the exercise: a
 * modification is a fork, and a fork is the hand-rolled cryptography this
 * change exists to remove. Nothing in this header is cryptography. It is
 * standard headers and two functions that exist on OpenBSD and not on Darwin,
 * each mapped to the platform's own equivalent.
 */

#ifndef WHELK_BCRYPT_INCLUDES_H
#define WHELK_BCRYPT_INCLUDES_H

/* Asks <string.h> for `memset_s`, which `explicit_bzero` below is built on.
 * Must precede the include.
 */
#define __STDC_WANT_LIB_EXT1__ 1

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <sys/types.h>

/* `blowfish.c` includes <blf.h> under `#ifdef HAVE_BLF_H`, which the portable
 * build defines after probing for the header. `Package.swift` defines it, which
 * is the configure-equivalent and is why that file needs no edit.
 */

/* **`explicit_bzero` is not on Darwin.** Checked rather than assumed: it is in
 * neither `string.h`, `strings.h` nor `secure/_string.h` in the macOS SDK.
 *
 * The platform's equivalent is `memset_s`, C11 Annex K, which the standard
 * requires not be elided — the same guarantee `explicit_bzero` exists to give.
 * So this maps one to the other rather than writing a wipe: a hand-written loop
 * is exactly what a compiler removes as dead, silently, leaving key material in
 * memory. That is the failure this call exists to prevent.
 */
static inline void whelk_explicit_bzero(void *buf, size_t len) {
  if (len == 0) {
    return;
  }
  memset_s(buf, len, 0, len);
}
#define explicit_bzero(buf, len) whelk_explicit_bzero((buf), (len))

/* `freezero` is OpenBSD's, and Darwin does not have it either. The same two
 * lines OpenSSH's portable tree supplies, for the same reason: wipe, then free.
 *
 * The null check is load-bearing. `bcrypt_pbkdf.c` calls this on a pointer that
 * is null when its `calloc` failed.
 */
static inline void whelk_freezero(void *ptr, size_t len) {
  if (ptr == NULL) {
    return;
  }
  whelk_explicit_bzero(ptr, len);
  free(ptr);
}
#define freezero(ptr, len) whelk_freezero((ptr), (len))

#endif /* WHELK_BCRYPT_INCLUDES_H */
