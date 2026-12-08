//! The two text codecs the record and the wire share: base64 in either
//! alphabet, and hex. One implementation, so a string decodes to one value
//! everywhere: a non-canonical tail (leftover bits, or bits that are not
//! zero) is refused in both alphabets, and padding is accepted but never
//! required.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alphabet {
    /// `+` and `/`, padded with `=`: the RFC 4648 §4 alphabet.
    Standard,
    /// `-` and `_`, unpadded: the URL-safe alphabet a link can carry.
    Url,
}

impl Alphabet {
    fn table(self) -> &'static [u8; 64] {
        match self {
            Alphabet::Standard => {
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
            }
            Alphabet::Url => b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_",
        }
    }

    fn padded(self) -> bool {
        matches!(self, Alphabet::Standard)
    }
}

/// Decodes `text`, stopping at the first `=`. `None` on a byte outside the
/// alphabet, on a length that leaves six or more bits over, and on trailing
/// bits that are not zero, so two strings never decode to one value.
pub fn base64_decode(text: &str, alphabet: Alphabet) -> Option<Vec<u8>> {
    let table = alphabet.table();
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut accumulator: u32 = 0;
    let mut bits: u32 = 0;
    for byte in text.bytes() {
        if byte == b'=' {
            break;
        }
        let value = table.iter().position(|c| *c == byte)? as u32;
        accumulator = (accumulator << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((accumulator >> bits) as u8);
        }
    }
    if bits >= 6 || (accumulator & ((1 << bits) - 1)) != 0 {
        return None;
    }
    Some(out)
}

pub fn base64_encode(bytes: &[u8], alphabet: Alphabet) -> String {
    let table = alphabet.table();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let mut accumulator: u32 = 0;
    let mut bits: u32 = 0;
    for byte in bytes {
        accumulator = (accumulator << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 6 {
            bits -= 6;
            out.push(table[((accumulator >> bits) & 0x3F) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(table[((accumulator << (6 - bits)) & 0x3F) as usize] as char);
    }
    if alphabet.padded() {
        while !out.len().is_multiple_of(4) {
            out.push('=');
        }
    }
    out
}

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from_digit((byte >> 4) as u32, 16).unwrap_or('0'));
        out.push(char::from_digit((byte & 0x0f) as u32, 16).unwrap_or('0'));
    }
    out
}

/// `None` on an odd length, an empty string, or a non-hex byte.
pub fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || text.is_empty() || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_alphabets_round_trip_and_the_standard_one_pads() {
        let bytes: Vec<u8> = (0..=255).collect();
        for alphabet in [Alphabet::Standard, Alphabet::Url] {
            let text = base64_encode(&bytes, alphabet);
            assert_eq!(
                base64_decode(&text, alphabet).as_deref(),
                Some(bytes.as_slice())
            );
        }
        assert_eq!(base64_encode(b"hi", Alphabet::Standard), "aGk=");
        assert_eq!(base64_encode(b"hi", Alphabet::Url), "aGk");
        assert_eq!(base64_encode(&[0xfb, 0xff], Alphabet::Url), "-_8");
    }

    #[test]
    fn a_non_canonical_tail_is_refused_in_both_alphabets() {
        // "aGl" and "aGk" differ only in the two trailing bits nobody reads.
        assert_eq!(
            base64_decode("aGk", Alphabet::Url).as_deref(),
            Some(&b"hi"[..])
        );
        assert_eq!(base64_decode("aGl", Alphabet::Url), None);
        assert_eq!(base64_decode("aGl=", Alphabet::Standard), None);
        assert_eq!(
            base64_decode("aGk=", Alphabet::Standard).as_deref(),
            Some(&b"hi"[..])
        );
        // A single leftover sextet cannot be a byte.
        assert_eq!(base64_decode("a", Alphabet::Url), None);
        assert_eq!(base64_decode("a+", Alphabet::Url), None);
    }

    #[test]
    fn hex_round_trips_and_refuses_what_is_not_hex() {
        assert_eq!(hex_encode(&[0x00, 0xab, 0xff]), "00abff");
        assert_eq!(
            hex_decode("00abff").as_deref(),
            Some(&[0x00, 0xab, 0xff][..])
        );
        assert_eq!(hex_decode("abc"), None);
        assert_eq!(hex_decode(""), None);
        assert_eq!(hex_decode("zz"), None);
        assert_eq!(hex_decode("é"), None);
    }
}
