// Copyright (c) 2026 Mikko Tanner. All rights reserved.

/*!
Lossless names: filesystem names that are not UTF-8, carried as `str`.

A Unix name is a string of bytes, but much of a program wants `str`: a
string store, a JSON report, a path joined with `/`. A lossy conversion
replaces each invalid byte with U+FFFD. The name then comes back as a
path naming another file, or none, and two names that differ only in
such bytes become one. A program that treats its files as hostile
cannot have that.

So names are encoded instead:

- [encode_name] keeps valid UTF-8 as is, and maps each byte that is not
  part of valid UTF-8 (always >= 0x80) to the private-use character
  `U+F700 + byte` (U+F780..U+F7FF). ASCII stays ASCII, so splitting on
  `/` and comparing names work unchanged.
- A name that really contains one of U+F780..U+F7FF would decode to a
  different byte, so `encode_name` escapes the three UTF-8 bytes of
  such a character one by one. The mapping stays one to one.
- [decode_name] undoes it, for the path handed to the kernel.

For a UTF-8 name the encoded form is the name itself, borrowed.

```
use miniutils::osname::{decode_name, encode_name};

let name: &[u8] = b"caf\xe9.php";       // Latin-1, not UTF-8
let shown = encode_name(name);
assert_eq!(shown, "caf\u{f7e9}.php");
assert_eq!(decode_name(&shown).as_ref(), name);
```
*/

use std::{
    borrow::Cow,
    ffi::{OsStr, OsString},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::PathBuf,
    str::{from_utf8, from_utf8_unchecked},
};

/// An escape is `ESCAPE_BASE + byte`, for the bytes 0x80..=0xFF.
const ESCAPE_BASE: u32 = 0xF700;
const ESCAPE_LO: char = '\u{F780}';
const ESCAPE_HI: char = '\u{F7FF}';

/**
The first byte of every escape in UTF-8 (`EF 9E xx` / `EF 9F xx`): a
string without it has nothing to escape or decode.
*/
const ESCAPE_LEAD: u8 = 0xEF;

/// Whether `c` is in the escape range.
#[inline]
fn is_escape(c: char) -> bool {
    (ESCAPE_LO..=ESCAPE_HI).contains(&c)
}

/// Whether `s` contains characters of the escape range.
#[inline]
pub fn is_escaped(s: &str) -> bool {
    s.as_bytes().contains(&ESCAPE_LEAD) && s.chars().any(is_escape)
}

#[inline]
fn push_byte(out: &mut String, b: u8) {
    // b >= 0x80, so this is always within U+F780..U+F7FF
    out.push(char::from_u32(ESCAPE_BASE + b as u32).unwrap_or(char::REPLACEMENT_CHARACTER));
}

/// Valid UTF-8 as is, except characters of the escape range, escaped byte by byte.
fn push_valid(out: &mut String, s: &str) {
    if !is_escaped(s) {
        out.push_str(s);
        return;
    }
    let mut buf = [0u8; 4];
    for c in s.chars() {
        match is_escape(c) {
            true => c.encode_utf8(&mut buf).bytes().for_each(|b| push_byte(out, b)),
            false => out.push(c),
        }
    }
}

/**
A name's bytes as a `str`, losslessly (see the module docs). Borrowed
for the usual valid UTF-8 name, and for an ASCII name (nearly all of
them) on one word-at-a-time ASCII check: cheap enough for every name a
directory walk reads.
*/
#[inline]
pub fn encode_name(bytes: &[u8]) -> Cow<'_, str> {
    if bytes.is_ascii() {
        // SAFETY: ASCII is valid UTF-8
        return Cow::Borrowed(unsafe { from_utf8_unchecked(bytes) });
    }
    encode_non_ascii(bytes)
}

/// [encode_name] for a name with bytes >= 0x80.
#[cold]
fn encode_non_ascii(bytes: &[u8]) -> Cow<'_, str> {
    match from_utf8(bytes) {
        Ok(s) if !is_escaped(s) => return Cow::Borrowed(s),
        _ => {}
    }
    let mut out = String::with_capacity(bytes.len() + 8);
    let mut rest: &[u8] = bytes;
    while !rest.is_empty() {
        // error_len() is None for a sequence truncated at the end: escape all of it
        let (good, bad): (usize, usize) = match from_utf8(rest) {
            Ok(_) => (rest.len(), 0),
            Err(e) => (
                e.valid_up_to(),
                e.error_len().unwrap_or(rest.len() - e.valid_up_to()),
            ),
        };
        push_valid(&mut out, from_utf8(&rest[..good]).unwrap_or_default());
        rest[good..good + bad].iter().for_each(|&b| push_byte(&mut out, b));
        rest = &rest[good + bad..];
    }
    Cow::Owned(out)
}

/**
[encode_name] for an [OsStr], a [Path](std::path::Path) or the like: a
whole path is encoded as its names are, the `/` between them as is.
*/
#[inline]
pub fn encode_os<S: AsRef<OsStr> + ?Sized>(name: &S) -> Cow<'_, str> {
    encode_name(name.as_ref().as_bytes())
}

/// The bytes an encoded name stands for: [encode_name] undone.
pub fn decode_name(s: &str) -> Cow<'_, [u8]> {
    if !is_escaped(s) {
        return Cow::Borrowed(s.as_bytes());
    }
    let mut out: Vec<u8> = Vec::with_capacity(s.len());
    let mut buf = [0u8; 4];
    for c in s.chars() {
        match is_escape(c) {
            true => out.push((c as u32 - ESCAPE_BASE) as u8),
            false => out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes()),
        }
    }
    Cow::Owned(out)
}

/// [decode_name] as an [OsStr], ready for a path or a syscall.
pub fn decode_os(s: &str) -> Cow<'_, OsStr> {
    match decode_name(s) {
        Cow::Borrowed(b) => Cow::Borrowed(OsStr::from_bytes(b)),
        Cow::Owned(v) => Cow::Owned(OsString::from_vec(v)),
    }
}

/// [decode_name] for a whole path given in the encoded form.
#[inline]
pub fn decode_path(s: &str) -> PathBuf {
    PathBuf::from(decode_os(s).into_owned())
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::Path;

    use super::*;

    #[test]
    fn roundtrip() {
        let cases: [&[u8]; 7] = [
            b"plain.php",
            b"x\xe4.php",
            b"\xff\xfe",
            // a sequence cut short at the end
            b"a\xe2\x82",
            // U+F7E4 itself, valid UTF-8 but in the escape range
            "x\u{F7E4}.php".as_bytes(),
            // the byte U+F7E4 stands for, then U+F7E4 again
            b"\xe4\xef\x9f\xa4",
            "x\u{FFFD}.php".as_bytes(),
        ];
        let mut seen: HashSet<String> = HashSet::new();
        for bytes in cases {
            let enc: Cow<str> = encode_name(bytes);
            assert_eq!(decode_name(&enc).as_ref(), bytes, "{enc:?}");
            assert!(seen.insert(enc.into_owned()), "two names encode alike: {bytes:?}");
        }
        assert!(matches!(encode_name(b"plain.php"), Cow::Borrowed("plain.php")));
        assert!(matches!(encode_name("p\u{e4}.php".as_bytes()), Cow::Borrowed(_)));
        assert!(matches!(decode_name("plain.php"), Cow::Borrowed(b"plain.php")));
        assert_ne!(encode_name("x\u{F7E4}".as_bytes()), "x\u{F7E4}");
    }

    #[test]
    fn every_byte_string_of_two() {
        // exhaustive over two bytes: one to one, and ASCII never touched
        let mut seen: HashSet<String> = HashSet::new();
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                let bytes: [u8; 2] = [a, b];
                let enc: Cow<str> = encode_name(&bytes);
                assert_eq!(decode_name(&enc).as_ref(), bytes);
                assert_eq!(is_escaped(&enc), from_utf8(&bytes).is_err(), "{bytes:?}");
                assert!(seen.insert(enc.into_owned()));
            }
        }
    }

    #[test]
    fn paths() {
        let raw: &[u8] = b"/srv/www/caf\xe9/index.php";
        let path: &Path = Path::new(OsStr::from_bytes(raw));
        let enc: Cow<str> = encode_os(path);
        assert_eq!(enc.split('/').nth(3), Some("caf\u{f7e9}"));
        assert_eq!(decode_path(&enc), path);
        assert_eq!(decode_os(&enc).as_bytes(), raw);
        assert!(matches!(decode_os("/plain"), Cow::Borrowed(_)));
    }
}
