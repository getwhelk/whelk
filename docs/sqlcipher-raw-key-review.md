# Security review: the SQLCipher raw key

This document reviews a change to encryption at rest. Tenet 7 needs a review
before the change. The maintainer signs off this review before the build.

## What the change does

Today the client opens the record with a passphrase. `key_connection` in
`whelk-record/src/store.rs` calls `sqlite3_key` with the 32 byte record key as
bytes. SQLCipher treats those bytes as a passphrase. It runs PBKDF2 on them at
each connection open. The cost is about 80 ms on Apple, once for each connection
of the WAL pool.

The change passes the same 32 byte key as a raw key. It runs
`PRAGMA key = "x'<64 hex>'"`. SQLCipher reads the `x'...'` form as a raw key. It
skips PBKDF2. The open becomes fast.

## Why a raw key is safe here

PBKDF2 defends a low-entropy secret. A person's passphrase is short and has a
small key space. PBKDF2 makes each guess slow, so a brute-force attack is hard.

The record key is not a passphrase. It is a 256 bit value from a strong random
source. Apple stores it in the Keychain. Android stores it in the hardware
keystore. The key already has full entropy, so no dictionary and no brute-force
attack is possible. A search of a 256 bit space is not feasible.

PBKDF2 adds no security to a full-entropy key. It only adds about 80 ms to each
open. The raw key removes that cost and keeps the same strength.

## The salt

SQLCipher keeps a 16 byte salt in the first bytes of the database file. The salt
is plaintext. This is the SQLCipher default, and it is standard.

The change keeps the default salt. It does not supply a separate salt. The salt
is not a secret. SQLCipher uses it to separate the cipher key from the HMAC key,
and to make the page IVs. A salt defends against a rainbow table of common
passphrases. The record key is random, so a rainbow table is not a threat. The
default salt is safe here.

## The threat model does not change

The secrecy of the 256 bit key is the only defense, before and after the change.
The key lives in the Keychain or the hardware keystore. The database file holds
only ciphertext and the plaintext salt.

An attacker who reads the database file still needs the 256 bit key. PBKDF2 never
helped against this attacker, because the key already has full entropy. The raw
key loses nothing. The change moves no secret out of the keystore. It adds no new
file and no new network path.

## The migration keeps the data

An existing record is encrypted with the PBKDF2 key, not the raw key. The client
cannot open it with the raw key directly. The change migrates each existing
record in place on first open:

1. Open the record with the old passphrase key, the current path.
2. Run `PRAGMA rekey = "x'<64 hex>'"`. SQLCipher re-encrypts each page with the
   raw key, in place.
3. Record the new format, so the next open uses the raw key directly.

A new record opens with the raw key from the start. A test writes a record with
the old key, migrates it, and reads every row back. The test proves no data loss.

The rekey runs once for each record. It reads and writes each page, so it costs
about one full pass of the file. This cost is paid one time, not at each open.

## What ships

- `whelk-record` opens with the raw key, and migrates an old record in place.
- Apple and Android both open the record this way.
- The open-time harness measures the open before and after. The open must be
  faster.

## The questions for the maintainer

1. Keep SQLCipher's default salt, in the plaintext file header, rather than a
   separate salt. This is the standard SQLCipher layout.
2. Migrate an existing record in place with `PRAGMA rekey`, proven by a test
   that reads every row back.
