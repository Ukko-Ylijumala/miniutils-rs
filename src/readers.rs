// Copyright (c) 2026 Mikko Tanner. All rights reserved.

/*!
Reading a stream to its end a buffer at a time, an interrupted read
tried again: for hashing a file, counting it, copying it while looking
at it. The digest (or whatever looks at the bytes) is the caller's, so
nothing here depends on one.

```
use std::io::{copy, sink};
use miniutils::{read_chunks, TapReader};

let mut sum: u64 = 0;
let mut buf = [0u8; 4];
let read = read_chunks(&mut &b"abcdefghij"[..], &mut buf, |chunk| {
    sum += chunk.iter().map(|&b| u64::from(b)).sum::<u64>();
})?;
assert_eq!((read, sum), (10, 1015));

// or looked at on its way to somewhere else
let mut seen: usize = 0;
let mut tap = TapReader::new(&b"abcdefghij"[..], |chunk: &[u8]| seen += chunk.len());
copy(&mut tap, &mut sink())?;
assert_eq!(tap.bytes_read(), 10);
# Ok::<(), std::io::Error>(())
```
*/

use std::io::{self, ErrorKind, Read};

/**
Everything `reader` still holds, to `each` a chunk of at most
`buf.len()` bytes at a time; how many bytes that was. A read that a
signal interrupted is tried again. `buf` is the caller's so that a
loop over many files allocates once; an empty one is an error, as no
read could tell the end from nothing.
*/
pub fn read_chunks<R>(reader: &mut R, buf: &mut [u8], mut each: impl FnMut(&[u8])) -> io::Result<u64>
where R: Read + ?Sized,
{
    try_read_chunks(reader, buf, |chunk| {
        each(chunk);
        Ok(())
    })
}

/// As [read_chunks], for an `each` that can fail (it writes the chunk somewhere): its error ends the read.
pub fn try_read_chunks<R>(
    reader: &mut R,
    buf: &mut [u8],
    mut each: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<u64>
where R: Read + ?Sized,
{
    if buf.is_empty() {
        return Err(io::Error::new(ErrorKind::InvalidInput, "empty read buffer"));
    }
    let mut total: u64 = 0;
    loop {
        match reader.read(buf) {
            Ok(0) => return Ok(total),
            Ok(n) => {
                each(&buf[..n])?;
                total += n as u64;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/**
Fill `buf` from `reader` as far as it goes: how many bytes were read,
less than `buf.len()` only at the end of the stream. (`read_exact`
loses what it read when the stream ends early; this is for a header
that may be short.)
*/
pub fn read_full<R>(reader: &mut R, buf: &mut [u8]) -> io::Result<usize>
where R: Read + ?Sized,
{
    let mut filled: usize = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/**
A reader that shows every chunk it reads to `tap` on the way through,
and counts the bytes: the hash of a stream while something else (a
decompressor, a parser, a copy) consumes it.
*/
#[derive(Debug)]
pub struct TapReader<R, F> {
    inner: R,
    tap: F,
    bytes: u64,
}

impl<R: Read, F: FnMut(&[u8])> TapReader<R, F> {
    pub fn new(inner: R, tap: F) -> Self {
        Self { inner, tap, bytes: 0 }
    }

    /// How many bytes have gone through.
    pub fn bytes_read(&self) -> u64 {
        self.bytes
    }

    /// The reader and the tap back, the latter with whatever it gathered.
    pub fn into_parts(self) -> (R, F) {
        (self.inner, self.tap)
    }
}

impl<R: Read, F: FnMut(&[u8])> Read for TapReader<R, F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.inner.read(buf) {
                Ok(n) => {
                    (self.tap)(&buf[..n]);
                    self.bytes += n as u64;
                    return Ok(n);
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use std::io::{copy, sink};

    use super::*;

    /// Gives its bytes three at a time, each read first failing as one a signal interrupted does.
    struct Stuttering<'a> {
        data: &'a [u8],
        interrupt: bool,
        fail_at: Option<usize>,
    }

    impl<'a> Stuttering<'a> {
        fn new(data: &'a [u8]) -> Self {
            Self { data, interrupt: true, fail_at: None }
        }
    }

    impl Read for Stuttering<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.fail_at.is_some_and(|at| self.data.len() <= at) {
                return Err(io::Error::other("broken"));
            }
            if self.interrupt {
                self.interrupt = false;
                return Err(io::Error::from(ErrorKind::Interrupted));
            }
            self.interrupt = true;
            let n: usize = self.data.len().min(buf.len()).min(3);
            buf[..n].copy_from_slice(&self.data[..n]);
            self.data = &self.data[n..];
            Ok(n)
        }
    }

    #[test]
    fn chunks_through_interruptions() {
        let mut seen: Vec<u8> = Vec::new();
        let mut buf = [0u8; 8];
        let n: u64 = read_chunks(&mut Stuttering::new(b"0123456789"), &mut buf, |c| seen.extend_from_slice(c)).unwrap();
        assert_eq!((n, seen.as_slice()), (10, &b"0123456789"[..]));
        assert_eq!(read_chunks(&mut Stuttering::new(b""), &mut buf, |_| panic!("no chunk")).unwrap(), 0);

        // an empty buffer cannot read, a failing reader or consumer ends it
        let err = read_chunks(&mut &b"x"[..], &mut [], |_| {}).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidInput);
        let mut broken = Stuttering::new(b"0123456789");
        broken.fail_at = Some(4);
        assert!(read_chunks(&mut broken, &mut buf, |_| {}).is_err());
        let full = try_read_chunks(&mut &b"0123456789"[..], &mut buf, |_| Err(io::Error::other("full")));
        assert_eq!(full.unwrap_err().to_string(), "full");
    }

    #[test]
    fn full_or_to_the_end() {
        let mut buf = [0u8; 8];
        assert_eq!(read_full(&mut Stuttering::new(b"0123456789"), &mut buf).unwrap(), 8);
        assert_eq!(&buf, b"01234567");
        assert_eq!(read_full(&mut Stuttering::new(b"abc"), &mut buf).unwrap(), 3);
        assert_eq!(&buf[..3], b"abc");
        assert_eq!(read_full(&mut Stuttering::new(b"abc"), &mut []).unwrap(), 0);
    }

    #[test]
    fn tapped() {
        let mut seen: Vec<u8> = Vec::new();
        let mut tap = TapReader::new(Stuttering::new(b"0123456789"), |c: &[u8]| seen.extend_from_slice(c));
        assert_eq!(copy(&mut tap, &mut sink()).unwrap(), 10);
        assert_eq!(tap.bytes_read(), 10);
        let (rest, _) = tap.into_parts();
        assert!(rest.data.is_empty());
        assert_eq!(seen, b"0123456789");
    }
}
