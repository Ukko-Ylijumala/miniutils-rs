// Copyright (c) 2026 Mikko Tanner. All rights reserved.

/*!
A directory of a test's own, gone when the test is: made under the
system's temporary directory with a name no other test or process has,
removed with everything in it when dropped.

```
use miniutils::ScratchDir;

let dir = ScratchDir::new("myproject-parse");
let file = dir.file("in.txt", b"hello");
assert_eq!(std::fs::read(&file).unwrap(), b"hello");
let made = dir.path().to_path_buf();
drop(dir);
assert!(!made.exists());
```
*/

use std::env::temp_dir;
use std::fs::{create_dir_all, remove_dir_all, write};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Tells this process's scratch directories of one tag apart.
static SEQUENCE: AtomicU32 = AtomicU32::new(0);

/// A temporary directory removed when dropped; see the module docs.
#[derive(Debug)]
pub struct ScratchDir {
    path: PathBuf,
    keep: bool,
}

impl ScratchDir {
    /**
    A new empty directory `<tmp>/<tag>-<pid>-<n>`. The tag says whose
    it is when one is left behind by a kill; two with one tag are two
    directories.

    # Panics
    When the directory cannot be made: this is for tests.
    */
    pub fn new(tag: &str) -> Self {
        Self::new_in(temp_dir(), tag)
    }

    /// As [new](ScratchDir::new), under `parent` instead of the system's temporary directory.
    pub fn new_in(parent: impl AsRef<Path>, tag: &str) -> Self {
        let name: String = format!("{tag}-{}-{}", process::id(), SEQUENCE.fetch_add(1, Relaxed));
        let path: PathBuf = parent.as_ref().join(name);
        // what a killed run with this pid left
        let _ = remove_dir_all(&path);
        create_dir_all(&path).unwrap_or_else(|e| panic!("scratch directory {}: {e}", path.display()));
        Self { path, keep: false }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The path of `name` in the directory, made or not.
    pub fn join(&self, name: impl AsRef<Path>) -> PathBuf {
        self.path.join(name)
    }

    /// Write the file `name` with `content`, its directories made as needed; its path.
    pub fn file(&self, name: impl AsRef<Path>, content: impl AsRef<[u8]>) -> PathBuf {
        let path: PathBuf = self.path.join(name);
        if let Some(dir) = path.parent() {
            create_dir_all(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
        }
        write(&path, content).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        path
    }

    /// Make the directory `name`, and those above it as needed; its path.
    pub fn subdir(&self, name: impl AsRef<Path>) -> PathBuf {
        let path: PathBuf = self.path.join(name);
        create_dir_all(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        path
    }

    /// Leave the directory in place when dropped, to look at what a failing test made; its path.
    pub fn keep(&mut self) -> &Path {
        self.keep = true;
        &self.path
    }
}

impl AsRef<Path> for ScratchDir {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        if !self.keep {
            let _ = remove_dir_all(&self.path);
        }
    }
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use std::fs::read;

    use super::*;

    #[test]
    fn made_filled_and_gone() {
        let a = ScratchDir::new("miniutils-scratch");
        let b = ScratchDir::new("miniutils-scratch");
        assert_ne!(a.path(), b.path());
        assert!(a.path().is_dir() && a.path().starts_with(temp_dir()));

        let file: PathBuf = a.file("deep/er/f.txt", "x");
        assert_eq!(read(&file).unwrap(), b"x");
        assert_eq!(file, a.join("deep/er/f.txt"));
        assert!(a.subdir("d/e").is_dir());
        let nested = ScratchDir::new_in(&a, "inner");
        assert!(nested.path().starts_with(a.path()));

        let (at_a, at_b): (PathBuf, PathBuf) = (a.path().to_path_buf(), b.path().to_path_buf());
        drop(nested);
        drop(a);
        assert!(!at_a.exists());
        assert!(at_b.exists());
    }

    #[test]
    fn kept_when_asked() {
        let mut dir = ScratchDir::new("miniutils-scratch-kept");
        let at: PathBuf = dir.keep().to_path_buf();
        drop(dir);
        assert!(at.is_dir());
        remove_dir_all(at).unwrap();
    }
}
