// Copyright (c) 2026 Mikko Tanner. All rights reserved.

/*!
Bytes as hexadecimal text and back: a digest, a key, an id.

```
use miniutils::{from_hex, to_hex};

assert_eq!(to_hex(&[0xde, 0xad, 0x01]), "dead01");
assert_eq!(from_hex("DEAD01"), Some(vec![0xde, 0xad, 0x01]));
assert_eq!(from_hex("dead0"), None);
```
*/

const DIGITS: &[u8; 16] = b"0123456789abcdef";

/// `bytes` as lowercase hex, two digits each.
pub fn to_hex(bytes: impl AsRef<[u8]>) -> String {
    let bytes: &[u8] = bytes.as_ref();
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        hex.push(DIGITS[usize::from(byte >> 4)] as char);
        hex.push(DIGITS[usize::from(byte & 0x0f)] as char);
    }
    hex
}

/// The value of one hex digit, either case.
#[inline]
pub fn hex_digit(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

/// The byte two hex digits stand for.
#[inline]
fn byte_of(pair: &[u8; 2]) -> Option<u8> {
    Some((hex_digit(pair[0])? << 4) | hex_digit(pair[1])?)
}

/// The bytes a hex text stands for, either case; [None] unless it is an even number of hex digits.
pub fn from_hex(hex: impl AsRef<[u8]>) -> Option<Vec<u8>> {
    let hex: &[u8] = hex.as_ref();
    let (pairs, odd): (&[[u8; 2]], &[u8]) = hex.as_chunks();
    if !odd.is_empty() {
        return None;
    }
    pairs.iter().map(byte_of).collect()
}

/**
[from_hex] into an array: [None] as well when the text is not exactly
`N` bytes long. For a digest or an id of a known size.
*/
pub fn from_hex_array<const N: usize>(hex: impl AsRef<[u8]>) -> Option<[u8; N]> {
    let hex: &[u8] = hex.as_ref();
    if hex.len() != N * 2 {
        return None;
    }
    let mut out = [0u8; N];
    for (byte, pair) in out.iter_mut().zip(hex.as_chunks().0) {
        *byte = byte_of(pair)?;
    }
    Some(out)
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let all: Vec<u8> = (0..=255).collect();
        let hex: String = to_hex(&all);
        assert_eq!(hex.len(), 512);
        assert!(hex.starts_with("000102") && hex.ends_with("fdfeff"));
        assert_eq!(from_hex(&hex), Some(all.clone()));
        assert_eq!(from_hex(hex.to_uppercase()), Some(all));
        assert_eq!(to_hex([]), "");
        assert_eq!(from_hex(""), Some(Vec::new()));
    }

    #[test]
    fn what_is_not_hex() {
        for bad in ["a", "abc", "zz", "0x10", " 10", "1g", "é0"] {
            assert_eq!(from_hex(bad), None, "{bad:?}");
        }
        assert_eq!(from_hex_array::<2>("beef"), Some([0xbe, 0xef]));
        assert_eq!(from_hex_array::<2>("beef00"), None);
        assert_eq!(from_hex_array::<2>("be"), None);
        assert_eq!(from_hex_array::<2>("bexf"), None);
        assert_eq!(hex_digit(b'F'), Some(15));
        assert_eq!(hex_digit(b'g'), None);
    }
}
