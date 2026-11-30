// Copyright (c) 2026 Mikko Tanner. All rights reserved.

/*!
A lock file: one process at a time holds the lock on it, for as long as
it keeps the [LockFile]. The lock is the kernel's (`flock`), so it goes
when its holder dies, however it dies; the file itself stays, and
holds the pid of whoever took it last.

```no_run
use miniutils::{LockFile, Locked};

match LockFile::try_acquire("/run/mydaemon/lock")? {
    Locked::Ours(_lock) => { /* run, keeping `_lock` alive */ }
    Locked::HeldBy(pid) => eprintln!("already running (pid {pid:?})"),
}
# Ok::<(), std::io::Error>(())
```
*/

use std::fs::{read_to_string, File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process;

/// What [LockFile::try_acquire] found.
#[derive(Debug)]
pub enum Locked {
    /// The lock is this process's while the [LockFile] lives.
    Ours(LockFile),
    /**
    Another holds it: its pid as read from the file. [None] when the
    file says nothing yet: the holder writes its pid just after taking
    the lock, and a look in that instant finds the file empty.
    */
    HeldBy(Option<u32>),
}

impl Locked {
    /// The lock if it was taken.
    pub fn ours(self) -> Option<LockFile> {
        match self {
            Locked::Ours(lock) => Some(lock),
            Locked::HeldBy(_) => None,
        }
    }
}

/// A held lock; dropping it lets the lock go. The file is left in place.
#[derive(Debug)]
pub struct LockFile {
    file: File,
    path: PathBuf,
}

impl LockFile {
    /**
    Take the lock on the file at `path`, made if it is not there (its
    directory must be), without waiting: [Locked::HeldBy] when another
    process has it. This process's pid is written into the file.
    */
    pub fn try_acquire(path: impl AsRef<Path>) -> io::Result<Locked> {
        let path: &Path = path.as_ref();
        let mut file: File = open(path)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                let mut pid = String::new();
                file.read_to_string(&mut pid).ok();
                return Ok(Locked::HeldBy(pid.trim().parse().ok()));
            }
            Err(TryLockError::Error(e)) => return Err(e),
        }
        stamp(&mut file)?;
        Ok(Locked::Ours(Self { file, path: path.to_path_buf() }))
    }

    /**
    As [try_acquire](LockFile::try_acquire), but waiting for the lock
    as long as it takes: for a short critical section that processes
    take turns in.
    */
    pub fn acquire(path: impl AsRef<Path>) -> io::Result<Self> {
        let path: &Path = path.as_ref();
        let mut file: File = open(path)?;
        file.lock()?;
        stamp(&mut file)?;
        Ok(Self { file, path: path.to_path_buf() })
    }

    /**
    As [acquire](LockFile::acquire), but the file is left as it was: no
    pid is written. For a lock nobody asks the holder of, and for a file
    that is locked for what it holds.
    */
    pub fn acquire_unstamped(path: impl AsRef<Path>) -> io::Result<Self> {
        let path: &Path = path.as_ref();
        let file: File = open(path)?;
        file.lock()?;
        Ok(Self { file, path: path.to_path_buf() })
    }

    /// The pid the lock file at `path` holds: who took the lock last, still holding it or not.
    pub fn holder(path: impl AsRef<Path>) -> Option<u32> {
        read_to_string(path).ok()?.trim().parse().ok()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The locked file: its modification time is when the lock was taken.
    pub fn file(&self) -> &File {
        &self.file
    }

    /**
    The locked file itself, for a holder that keeps a [File]: the lock
    is held for as long as that file is open, and goes when it is
    dropped.
    */
    pub fn into_file(self) -> File {
        self.file
    }
}

/// The lock file opened, never truncated: it may hold a live holder's pid.
fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)
}

/// This process's pid over whatever the last holder left.
fn stamp(file: &mut File) -> io::Result<()> {
    file.set_len(0)?;
    file.rewind()?;
    writeln!(file, "{}", process::id())
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc::channel;
    use std::thread;
    use std::time::Duration;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn one_holder_at_a_time() {
        let tmp = TempDir::new().unwrap();
        let path: PathBuf = tmp.path().join("lock");
        assert_eq!(LockFile::holder(&path), None);

        let lock: LockFile = LockFile::try_acquire(&path).unwrap().ours().unwrap();
        assert_eq!(lock.path(), path);
        assert_eq!(LockFile::holder(&path), Some(process::id()));
        // a second open file description is refused, as another process's would be
        match LockFile::try_acquire(&path).unwrap() {
            Locked::HeldBy(pid) => assert_eq!(pid, Some(process::id())),
            Locked::Ours(_) => panic!("locked twice"),
        }
        drop(lock);
        // the file stays, the lock is free again
        assert!(path.exists());
        assert!(LockFile::try_acquire(&path).unwrap().ours().is_some());
        // no directory to make it in
        assert!(LockFile::try_acquire(tmp.path().join("no/such")).is_err());
    }

    #[test]
    fn waiting_for_a_turn() {
        let tmp = TempDir::new().unwrap();
        let path: PathBuf = tmp.path().join("lock");
        let first: LockFile = LockFile::acquire(&path).unwrap();
        let (tx, rx) = channel::<()>();
        let theirs: PathBuf = path.clone();
        let waiter = thread::spawn(move || {
            let _second = LockFile::acquire(&theirs).unwrap();
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err(), "taken while held");
        drop(first);
        rx.recv_timeout(Duration::from_secs(10)).expect("taken once free");
        waiter.join().unwrap();
    }

    #[test]
    fn the_file_keeps_the_lock() {
        let tmp = TempDir::new().unwrap();
        let path: PathBuf = tmp.path().join("lock");
        // no pid goes into a file locked for what it holds
        fs::write(&path, "kept\n").unwrap();
        let file: File = LockFile::acquire_unstamped(&path).unwrap().into_file();
        assert_eq!(fs::read_to_string(&path).unwrap(), "kept\n");
        assert!(matches!(LockFile::try_acquire(&path).unwrap(), Locked::HeldBy(None)));
        drop(file);
        let lock: LockFile = LockFile::try_acquire(&path).unwrap().ours().unwrap();
        assert_eq!(LockFile::holder(lock.path()), Some(process::id()));
    }
}
