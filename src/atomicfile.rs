// Copyright (c) 2026 Mikko Tanner. All rights reserved.

/*!
A file written whole or not at all. The bytes go to a staging file
created up front next to the destination (on its filesystem, so the
rename is atomic), which is synced and renamed over the destination
once complete. Until then the destination is as it was, and a reader
never opens a half-written one; an error or a drop without the commit
removes the staging file (a kill leaves it, as `.<name>.<pid>.<n>.tmp`:
[staged_pid] tells whose it was).

```no_run
use std::io::Write;
use miniutils::{write_atomic, AtomicFile};

// in one go
write_atomic("state.json", b"{}\n")?;

// or piece by piece
let mut f = AtomicFile::new("report.txt")?;
writeln!(f, "42 files")?;
f.commit()?;
# Ok::<(), std::io::Error>(())
```
*/

use std::ffi::{OsStr, OsString};
use std::fs::{canonicalize, metadata, read_link, remove_file, rename, File, OpenOptions, Permissions};
use std::io::{self, BufWriter, ErrorKind, Write};
use std::os::unix::fs::{fchown, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process;
use std::str::from_utf8;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// The mode a new file is created with before the umask, as a shell's `>` creates it.
const NEW_FILE_MODE: u32 = 0o666;
/// The bits of an existing file's mode a replacement keeps: the permissions, not set-id or sticky.
const PERMISSION_BITS: u32 = 0o777;

/// How many names taken are passed over before the staging file is given up on.
const MAX_NAME_TRIES: u32 = 100;
/// What a staging file's name ends in.
const STAGING_EXT: &str = ".tmp";

/// Tells this process's staging files for one destination apart.
static SEQUENCE: AtomicU32 = AtomicU32::new(0);

/**
A file being written in place of its destination; see the module docs.
It is a buffered [Write]. Nothing shows at the destination before
[commit](AtomicFile::commit); dropped without it, the staging file is
removed and the destination left as it was.
*/
#[derive(Debug)]
pub struct AtomicFile {
    dest: PathBuf,
    tmp: PathBuf,
    /// [None] only inside a commit.
    w: Option<BufWriter<File>>,
    committed: bool,
}

impl AtomicFile {
    /**
    For `dest`, with a new file's usual mode (less the umask). The
    directory of `dest` must exist. A symlink at `dest` is replaced, not
    written through: see [replacing](AtomicFile::replacing) for that.
    */
    pub fn new(dest: impl AsRef<Path>) -> io::Result<Self> {
        Self::create(dest, NEW_FILE_MODE)
    }

    /// As [new](AtomicFile::new), the staging file created with `mode` less the umask.
    pub fn create(dest: impl AsRef<Path>, mode: u32) -> io::Result<Self> {
        let dest: &Path = dest.as_ref();
        let name: &OsStr = dest
            .file_name()
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "no file name"))?;
        // a name taken is one a killed run with this pid left: the next number, not a failure
        let mut tries: u32 = 0;
        let (tmp, file): (PathBuf, File) = loop {
            let mut tmp_name = OsString::from(".");
            tmp_name.push(name);
            tmp_name.push(format!(".{}.{}{STAGING_EXT}", process::id(), SEQUENCE.fetch_add(1, Relaxed)));
            let tmp: PathBuf = dest.with_file_name(tmp_name);
            match OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp) {
                Ok(file) => break (tmp, file),
                Err(e) if e.kind() == ErrorKind::AlreadyExists && tries < MAX_NAME_TRIES => tries += 1,
                Err(e) => return Err(e),
            }
        };
        Ok(Self {
            dest: dest.to_path_buf(),
            tmp,
            w: Some(BufWriter::new(file)),
            committed: false,
        })
    }

    /**
    For `dest` as a shell's `>` writes it: through a symlink to its
    target (one that is not there yet too), with an existing file's
    permissions and, where this process may give them, its owner and
    group; or a new file's. Anything there but a regular file is refused
    now.
    */
    pub fn replacing(dest: impl AsRef<Path>) -> io::Result<Self> {
        let dest: &Path = dest.as_ref();
        match metadata(dest) {
            Ok(meta) if !meta.is_file() => Err(io::Error::new(ErrorKind::InvalidInput, "not a regular file")),
            Ok(meta) => {
                // created with no more than the old file's mode: a private file is never open to others
                let mode: u32 = meta.permissions().mode() & PERMISSION_BITS;
                let file = Self::create(canonicalize(dest)?, mode)?;
                let inner: &File = file.writer_ref().get_ref();
                // the owner first: a change of owner may take mode bits with it; not ours to give is not an error
                fchown(inner, Some(meta.uid()), Some(meta.gid())).ok();
                inner.set_permissions(Permissions::from_mode(mode))?;
                Ok(file)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => match read_link(dest) {
                // a link to a file not there: the file is made where the link points, the link kept
                Ok(target) => Self::replacing(dest.parent().unwrap_or(Path::new("")).join(target)),
                Err(_) => Self::new(dest),
            },
            Err(e) => Err(e),
        }
    }

    /// Where the file will be once committed.
    pub fn dest(&self) -> &Path {
        &self.dest
    }

    /// Where the bytes are until then: the staging file beside [dest](AtomicFile::dest).
    pub fn staging_path(&self) -> &Path {
        &self.tmp
    }

    /**
    Flush and sync the file, rename it over the destination, then sync
    the directory as far as it lets: once this returns, the new content
    survives a power loss. On an error the destination is as it was.
    */
    pub fn commit(self) -> io::Result<()> {
        self.finish(true)
    }

    /**
    As [commit](AtomicFile::commit) without the syncs: still whole or
    not at all for every reader and across a crash of this process, but
    a power loss soon after may leave the old content, or on some
    filesystems an empty file. For files that are cheap to make again
    and written often.
    */
    pub fn commit_unsynced(self) -> io::Result<()> {
        self.finish(false)
    }

    fn finish(mut self, sync: bool) -> io::Result<()> {
        let w: BufWriter<File> = self.w.take().expect("committed once");
        let file: File = w.into_inner().map_err(|e| e.into_error())?;
        if sync {
            file.sync_all()?;
        }
        rename(&self.tmp, &self.dest)?;
        self.committed = true;
        if sync {
            let dir: &Path = match self.dest.parent() {
                Some(p) if !p.as_os_str().is_empty() => p,
                _ => Path::new("."),
            };
            if let Ok(dir) = File::open(dir) {
                dir.sync_all().ok();
            }
        }
        Ok(())
    }

    fn writer_ref(&self) -> &BufWriter<File> {
        self.w.as_ref().expect("not committed")
    }

    fn writer(&mut self) -> &mut BufWriter<File> {
        self.w.as_mut().expect("not committed")
    }
}

impl Write for AtomicFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.writer().write(buf)
    }

    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        self.writer().write_all(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer().flush()
    }
}

impl Drop for AtomicFile {
    fn drop(&mut self) {
        if !self.committed {
            remove_file(&self.tmp).ok();
        }
    }
}

/* ######################################################################### */

/// `bytes` as the whole of the file at `dest`, by [AtomicFile::new] and a synced commit.
pub fn write_atomic(dest: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    let mut file = AtomicFile::new(dest)?;
    file.write_all(bytes.as_ref())?;
    file.commit()
}

/**
The pid of the process that made the staging file named `file_name`
(a name, not a path), [None] for any other name. A staging file whose
process is gone was left by a kill and can be removed.
*/
pub fn staged_pid(file_name: impl AsRef<OsStr>) -> Option<u32> {
    let body: &[u8] = file_name
        .as_ref()
        .as_encoded_bytes()
        .strip_prefix(b".")?
        .strip_suffix(STAGING_EXT.as_bytes())?;
    // from the end: the destination's own name may hold dots, and need not be UTF-8
    let mut parts = body.rsplitn(3, |&b| b == b'.');
    let seq: &str = from_utf8(parts.next()?).ok()?;
    let pid: &str = from_utf8(parts.next()?).ok()?;
    let name: &[u8] = parts.next()?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if name.is_empty() || !digits(seq) || !digits(pid) {
        return None;
    }
    seq.parse::<u32>().ok()?;
    pid.parse().ok()
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use std::fs::{create_dir, read_dir, read_to_string, set_permissions, write};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;

    use tempfile::TempDir;

    use super::*;

    /// The names in `dir`, sorted.
    fn names(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> = read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        out.sort();
        out
    }

    #[test]
    fn whole_or_not_at_all() {
        let tmp = TempDir::new().unwrap();
        let dest: PathBuf = tmp.path().join("report.txt");
        write(&dest, "old\n").unwrap();

        // dropped unfinished: the old file stays, the staging one goes
        let mut f = AtomicFile::replacing(&dest).unwrap();
        f.write_all(b"half").unwrap();
        assert_eq!(names(tmp.path()).len(), 2);
        drop(f);
        assert_eq!(read_to_string(&dest).unwrap(), "old\n");
        assert_eq!(names(tmp.path()), ["report.txt"]);

        let mut f = AtomicFile::replacing(&dest).unwrap();
        f.write_all(b"new\n").unwrap();
        assert_eq!(read_to_string(&dest).unwrap(), "old\n");
        f.commit().unwrap();
        assert_eq!(read_to_string(&dest).unwrap(), "new\n");
        assert_eq!(names(tmp.path()), ["report.txt"]);
    }

    #[test]
    fn in_one_go_and_unsynced() {
        let tmp = TempDir::new().unwrap();
        let dest: PathBuf = tmp.path().join("state.json");
        write_atomic(&dest, "{}\n").unwrap();
        assert_eq!(read_to_string(&dest).unwrap(), "{}\n");

        let mut f = AtomicFile::new(&dest).unwrap();
        assert_eq!(f.dest(), dest);
        assert_eq!(f.staging_path().parent(), dest.parent());
        f.write_all(b"[]\n").unwrap();
        f.commit_unsynced().unwrap();
        assert_eq!(read_to_string(&dest).unwrap(), "[]\n");
        assert_eq!(names(tmp.path()), ["state.json"]);

        // no directory to stage in: nothing is made
        assert!(write_atomic(tmp.path().join("no/such"), "x").is_err());
        assert_eq!(write_atomic("/", "x").unwrap_err().kind(), ErrorKind::InvalidInput);
    }

    #[test]
    fn two_at_once_for_one_name() {
        let tmp = TempDir::new().unwrap();
        let dest: PathBuf = tmp.path().join("m");
        let mut a = AtomicFile::new(&dest).unwrap();
        let mut b = AtomicFile::new(&dest).unwrap();
        a.write_all(b"a").unwrap();
        b.write_all(b"b").unwrap();
        a.commit().unwrap();
        b.commit().unwrap();
        assert_eq!(read_to_string(&dest).unwrap(), "b");
    }

    #[test]
    fn a_name_left_behind_is_passed_over() {
        let tmp = TempDir::new().unwrap();
        let dest: PathBuf = tmp.path().join("left");
        // what a killed run with this pid would have left, for every number another test may take meanwhile
        let next: u32 = SEQUENCE.load(Relaxed);
        for seq in next..next + 20 {
            write(tmp.path().join(format!(".left.{}.{seq}.tmp", process::id())), "stale").unwrap();
        }
        let mut f = AtomicFile::new(&dest).unwrap();
        f.write_all(b"fresh").unwrap();
        f.commit().unwrap();
        assert_eq!(read_to_string(&dest).unwrap(), "fresh");
    }

    #[test]
    fn a_private_file_is_never_wider_while_written() {
        let tmp = TempDir::new().unwrap();
        let dest: PathBuf = tmp.path().join("private");
        write(&dest, "").unwrap();
        set_permissions(&dest, Permissions::from_mode(0o600)).unwrap();
        let f = AtomicFile::replacing(&dest).unwrap();
        assert_eq!(metadata(&f.tmp).unwrap().permissions().mode() & PERMISSION_BITS, 0o600);
        // and one wider than the umask leaves a new file is still given its mode
        set_permissions(&dest, Permissions::from_mode(0o666)).unwrap();
        let f = AtomicFile::replacing(&dest).unwrap();
        assert_eq!(metadata(&f.tmp).unwrap().permissions().mode() & PERMISSION_BITS, 0o666);
    }

    #[test]
    fn replacing_as_a_redirect_would() {
        let tmp = TempDir::new().unwrap();
        // an existing file's permissions are kept
        let dest: PathBuf = tmp.path().join("kept");
        write(&dest, "").unwrap();
        set_permissions(&dest, Permissions::from_mode(0o640)).unwrap();
        AtomicFile::replacing(&dest).unwrap().commit().unwrap();
        assert_eq!(metadata(&dest).unwrap().permissions().mode() & PERMISSION_BITS, 0o640);

        // a symlink is written through, and stays a symlink
        let link: PathBuf = tmp.path().join("link");
        symlink(&dest, &link).unwrap();
        let mut f = AtomicFile::replacing(&link).unwrap();
        f.write_all(b"through").unwrap();
        f.commit().unwrap();
        assert_eq!(read_to_string(&dest).unwrap(), "through");
        assert!(link.symlink_metadata().unwrap().is_symlink());

        // a link to a file not there yet makes the file, and stays a link
        let dangling: PathBuf = tmp.path().join("dangling");
        symlink("made", &dangling).unwrap();
        let mut f = AtomicFile::replacing(&dangling).unwrap();
        f.write_all(b"made").unwrap();
        f.commit().unwrap();
        assert_eq!(read_to_string(tmp.path().join("made")).unwrap(), "made");
        assert!(dangling.symlink_metadata().unwrap().is_symlink());
        remove_file(&dangling).unwrap();
        remove_file(tmp.path().join("made")).unwrap();

        // a directory is refused before anything is written, as is a missing parent
        let dir: PathBuf = tmp.path().join("dir");
        create_dir(&dir).unwrap();
        assert_eq!(AtomicFile::replacing(&dir).unwrap_err().kind(), ErrorKind::InvalidInput);
        assert!(AtomicFile::replacing(tmp.path().join("no/such")).is_err());
        assert_eq!(names(tmp.path()), ["dir", "kept", "link"]);
    }

    #[test]
    fn whose_staging_file() {
        let tmp = TempDir::new().unwrap();
        let f = AtomicFile::new(tmp.path().join("a.b.json")).unwrap();
        assert_eq!(staged_pid(f.staging_path().file_name().unwrap()), Some(process::id()));

        assert_eq!(staged_pid(".x.123.4.tmp"), Some(123));
        assert_eq!(staged_pid(OsStr::from_bytes(b".\xff.123.4.tmp")), Some(123));
        for other in ["x.123.4.tmp", ".x.123.4", ".123.4.tmp", "..123.4.tmp", ".x.+1.4.tmp", ".x.1.b.tmp", ".x.tmp", ""] {
            assert_eq!(staged_pid(other), None, "{other}");
        }
    }
}
