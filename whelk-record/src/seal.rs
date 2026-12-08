use openssl::hash::MessageDigest;
use openssl::pkcs5::pbkdf2_hmac;
use openssl::rand::rand_bytes;
use openssl::symm::{Cipher, Crypter, Mode};

const SALT: usize = 16;
const NONCE: usize = 12;
const TAG: usize = 16;
const ITERATIONS: usize = 600_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SealFailure {
    EmptyPassphrase,
    NotAnArchive,
    UnsupportedVersion(u8),
    WrongPassphraseOrDamaged,
}

impl std::fmt::Display for SealFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyPassphrase => {
                f.write_str("An archive needs a passphrase. Nothing else protects the file.")
            }
            Self::NotAnArchive => f.write_str("That file is not a Whelk archive."),
            Self::UnsupportedVersion(_) => f.write_str(
                "This archive was written by a newer version of Whelk. Update the app to read it.",
            ),
            Self::WrongPassphraseOrDamaged => {
                f.write_str("That passphrase does not open this archive, or the file is damaged.")
            }
        }
    }
}

impl std::error::Error for SealFailure {}

/// Overwrites a secret before its memory is given back. A volatile write the
/// optimizer cannot elide, followed by a fence, which is what a zeroize
/// crate does without the dependency this crate does not otherwise carry.
pub(crate) fn wipe(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // SAFETY: `byte` is a valid, exclusively borrowed, aligned u8.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// A buffer that is wiped when dropped, on every path out of a function.
pub(crate) struct Wiped(pub(crate) Vec<u8>);

impl Drop for Wiped {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

pub fn derive(passphrase: &str, salt: &[u8]) -> Result<[u8; 32], SealFailure> {
    let mut normalized = Wiped(
        icu_normalizer::ComposingNormalizer::new_nfc()
            .normalize_iter(passphrase.chars())
            .collect::<String>()
            .into_bytes(),
    );
    let mut key = [0u8; 32];
    let derived = pbkdf2_hmac(
        &normalized.0,
        salt,
        ITERATIONS,
        MessageDigest::sha256(),
        &mut key,
    );
    wipe(&mut normalized.0);
    derived.map_err(|_| SealFailure::WrongPassphraseOrDamaged)?;
    Ok(key)
}

pub fn seal(plaintext: &[u8], passphrase: &str) -> Result<Vec<u8>, SealFailure> {
    if passphrase.is_empty() {
        return Err(SealFailure::EmptyPassphrase);
    }
    let mut salt = [0u8; SALT];
    rand_bytes(&mut salt).map_err(|_| SealFailure::WrongPassphraseOrDamaged)?;
    let mut nonce = [0u8; NONCE];
    rand_bytes(&mut nonce).map_err(|_| SealFailure::WrongPassphraseOrDamaged)?;
    let mut key = derive(passphrase, &salt)?;

    let crypter = Crypter::new(Cipher::aes_256_gcm(), Mode::Encrypt, &key, Some(&nonce));
    // The cipher holds its own copy of the key; ours is done.
    wipe(&mut key);
    let mut crypter = crypter.map_err(|_| SealFailure::WrongPassphraseOrDamaged)?;
    let mut ciphertext = vec![0u8; plaintext.len() + Cipher::aes_256_gcm().block_size()];
    let mut written = crypter
        .update(plaintext, &mut ciphertext)
        .map_err(|_| SealFailure::WrongPassphraseOrDamaged)?;
    written += crypter
        .finalize(&mut ciphertext[written..])
        .map_err(|_| SealFailure::WrongPassphraseOrDamaged)?;
    ciphertext.truncate(written);
    let mut tag = [0u8; TAG];
    crypter
        .get_tag(&mut tag)
        .map_err(|_| SealFailure::WrongPassphraseOrDamaged)?;

    let mut out = whelk_core::archive::archive_magic();
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    out.extend_from_slice(&tag);
    Ok(out)
}

pub fn open(sealed: &[u8], passphrase: &str) -> Result<Vec<u8>, SealFailure> {
    if passphrase.is_empty() {
        return Err(SealFailure::EmptyPassphrase);
    }
    let magic = whelk_core::archive::archive_magic();
    let (name, version) = magic.split_at(magic.len() - 1);
    if sealed.len() <= magic.len() || !sealed.starts_with(name) {
        return Err(SealFailure::NotAnArchive);
    }
    if sealed[name.len()] != version[0] {
        return Err(SealFailure::UnsupportedVersion(sealed[name.len()]));
    }

    let body = &sealed[magic.len()..];
    if body.len() <= SALT + NONCE + TAG {
        return Err(SealFailure::WrongPassphraseOrDamaged);
    }
    let (salt, rest) = body.split_at(SALT);
    let (nonce, rest) = rest.split_at(NONCE);
    let (ciphertext, tag) = rest.split_at(rest.len() - TAG);
    let mut key = derive(passphrase, salt)?;

    let crypter = Crypter::new(Cipher::aes_256_gcm(), Mode::Decrypt, &key, Some(nonce));
    wipe(&mut key);
    let mut crypter = crypter.map_err(|_| SealFailure::WrongPassphraseOrDamaged)?;
    crypter
        .set_tag(tag)
        .map_err(|_| SealFailure::WrongPassphraseOrDamaged)?;
    // Held in a wiped buffer until the tag has checked: a refused passphrase
    // must not leave a half-decrypted copy behind.
    let mut plaintext = Wiped(vec![
        0u8;
        ciphertext.len() + Cipher::aes_256_gcm().block_size()
    ]);
    let mut written = crypter
        .update(ciphertext, &mut plaintext.0)
        .map_err(|_| SealFailure::WrongPassphraseOrDamaged)?;
    written += crypter
        .finalize(&mut plaintext.0[written..])
        .map_err(|_| SealFailure::WrongPassphraseOrDamaged)?;
    let mut out = std::mem::take(&mut plaintext.0);
    out.truncate(written);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    const ASCII: &str = "ef177144eec9420cbc1093d2a8b344a92bc506d0d4ec9c028dd19f8324d8c1e6";
    const ACCENTED: &str = "682e8ab6afdb90b27af86595a1c428d3d6aaaed8428525629f44468d8ada210c";

    fn salt() -> Vec<u8> {
        (0u8..16).collect()
    }

    #[test]
    fn an_ascii_passphrase_derives_the_pinned_key() {
        let key = derive("correct horse battery staple", &salt()).expect("derives");
        assert_eq!(hex(&key), ASCII);
    }

    #[test]
    fn an_accented_passphrase_derives_the_pinned_key() {
        let key = derive("café ünïcode 🐚", &salt()).expect("derives");
        assert_eq!(hex(&key), ACCENTED);
    }

    #[test]
    fn the_decomposed_spelling_of_the_same_words_derives_the_same_key() {
        let decomposed = "cafe\u{301} u\u{308}ni\u{308}code 🐚";
        assert_ne!(
            decomposed, "café ünïcode 🐚",
            "these must differ as bytes, or this test proves nothing"
        );
        let key = derive(decomposed, &salt()).expect("derives");
        assert_eq!(hex(&key), ACCENTED);
    }

    #[test]
    fn a_sealed_archive_opens_with_the_same_passphrase() {
        let sealed = seal(b"{\"version\":1}", "correct horse").expect("seals");
        assert_eq!(
            open(&sealed, "correct horse").expect("opens"),
            b"{\"version\":1}"
        );
    }

    #[test]
    fn the_envelope_is_the_magic_then_the_salt_then_the_nonce() {
        let sealed = seal(b"x", "correct horse").expect("seals");
        let magic = whelk_core::archive::archive_magic();
        assert_eq!(&sealed[..magic.len()], &magic[..]);
        assert_eq!(&magic[..8], b"WHELKARC");
        assert_eq!(magic[8], 1);
        assert_eq!(sealed.len(), magic.len() + SALT + NONCE + 1 + TAG);
    }

    #[test]
    fn two_seals_of_the_same_bytes_differ() {
        let first = seal(b"x", "correct horse").expect("seals");
        let second = seal(b"x", "correct horse").expect("seals");
        assert_ne!(
            first, second,
            "a fixed salt or nonce would make these equal"
        );
    }

    #[test]
    fn a_wrong_passphrase_is_refused_as_a_passphrase() {
        let sealed = seal(b"x", "correct horse").expect("seals");
        assert_eq!(
            open(&sealed, "wrong horse"),
            Err(SealFailure::WrongPassphraseOrDamaged)
        );
    }

    #[test]
    fn something_that_is_not_an_archive_says_so() {
        assert_eq!(
            open(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00", "correct horse"),
            Err(SealFailure::NotAnArchive)
        );
    }

    #[test]
    fn a_newer_envelope_is_refused_for_its_version() {
        let mut sealed = seal(b"x", "correct horse").expect("seals");
        sealed[8] = 2;
        assert_eq!(
            open(&sealed, "correct horse"),
            Err(SealFailure::UnsupportedVersion(2))
        );
    }

    #[test]
    fn a_file_changed_after_it_was_written_does_not_open() {
        let mut sealed =
            seal(b"a longer plaintext to flip a byte inside", "correct horse").expect("seals");
        let last = sealed.len() - 1;
        sealed[last] ^= 0x01;
        assert_eq!(
            open(&sealed, "correct horse"),
            Err(SealFailure::WrongPassphraseOrDamaged)
        );

        let mut sealed =
            seal(b"a longer plaintext to flip a byte inside", "correct horse").expect("seals");
        let middle = whelk_core::archive::archive_magic().len() + SALT + NONCE + 3;
        sealed[middle] ^= 0x01;
        assert_eq!(
            open(&sealed, "correct horse"),
            Err(SealFailure::WrongPassphraseOrDamaged)
        );
    }

    #[test]
    fn an_empty_passphrase_is_refused_before_anything_is_written() {
        assert_eq!(seal(b"x", ""), Err(SealFailure::EmptyPassphrase));
        assert_eq!(open(b"x", ""), Err(SealFailure::EmptyPassphrase));
    }

    #[test]
    fn a_truncated_archive_is_damaged_rather_than_foreign() {
        let sealed = seal(b"x", "correct horse").expect("seals");
        let short = &sealed[..sealed.len() - TAG];
        assert_eq!(
            open(short, "correct horse"),
            Err(SealFailure::WrongPassphraseOrDamaged)
        );
    }
}
