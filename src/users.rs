// Copyright (c) 2026 Mikko Tanner. All rights reserved.

/*!
Accounts and groups as the system knows them: by name or by number,
through the C library (`getpwnam_r` and its kin), so whatever the host
resolves accounts with (files, LDAP, sssd) is asked. Behind the `users`
feature, which needs `libc`.

```no_run
use miniutils::users::{is_root, user_by_name, user_name};

if let Some(www) = user_by_name("www-data")? {
    println!("{} is uid {} and lives in {}", www.name, www.uid, www.home.display());
}
println!("root: {}, uid 0 is {:?}", is_root(), user_name(0));
# Ok::<(), std::io::Error>(())
```
*/

use std::ffi::{c_char, c_int, CStr, CString, OsStr};
use std::io;
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr;

/// The buffer a lookup starts with, and the size past which it gives up growing it.
const BUF_START: usize = 1024;
const BUF_MAX: usize = 1 << 20;

/// An account, from the passwd database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub name: String,
    pub uid: u32,
    /// The account's primary group.
    pub gid: u32,
    pub home: PathBuf,
    pub shell: PathBuf,
}

/// A group, from the group database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub gid: u32,
}

/// The effective user id of this process.
pub fn euid() -> u32 {
    // SAFETY: geteuid cannot fail
    unsafe { libc::geteuid() }
}

/// Whether this process runs as root: its effective user id is 0.
pub fn is_root() -> bool {
    euid() == 0
}

/// A `CStr` as a path: its bytes, whatever they are.
fn path_of(s: &CStr) -> PathBuf {
    PathBuf::from(OsStr::from_bytes(s.to_bytes()))
}

/**
One `get*_r` lookup, its buffer grown while the C library asks for more
(`ERANGE`). `call` gets the entry to fill, the buffer and the result
pointer; `read` turns a found entry into its owned form while the
buffer its strings point into is still alive.
*/
fn lookup<E, T>(
    call: impl Fn(*mut E, *mut c_char, usize, *mut *mut E) -> c_int,
    read: impl FnOnce(&E) -> T,
) -> io::Result<Option<T>> {
    let mut size: usize = BUF_START;
    loop {
        let mut buf: Vec<c_char> = vec![0; size];
        let mut entry = MaybeUninit::<E>::uninit();
        let mut found: *mut E = ptr::null_mut();
        let rc: c_int = call(entry.as_mut_ptr(), buf.as_mut_ptr(), size, &mut found);
        if rc == libc::ERANGE && size < BUF_MAX {
            size *= 2;
            continue;
        }
        return match rc {
            0 if found.is_null() => Ok(None),
            // SAFETY: filled, as the non-null result says; its strings point into `buf`, still alive
            0 => Ok(Some(read(unsafe { entry.assume_init_ref() }))),
            // what glibc gives for "no such entry" on some backends, where POSIX says 0
            libc::ENOENT | libc::ESRCH | libc::EBADF | libc::EPERM => Ok(None),
            rc => Err(io::Error::from_raw_os_error(rc)),
        };
    }
}

fn user_of(pwd: &libc::passwd) -> User {
    // SAFETY: a found entry's strings are NUL-terminated and alive for this call (see `lookup`)
    let (name, home, shell) =
        unsafe { (CStr::from_ptr(pwd.pw_name), CStr::from_ptr(pwd.pw_dir), CStr::from_ptr(pwd.pw_shell)) };
    User {
        name: name.to_string_lossy().into_owned(),
        uid: pwd.pw_uid,
        gid: pwd.pw_gid,
        home: path_of(home),
        shell: path_of(shell),
    }
}

fn group_of(grp: &libc::group) -> Group {
    // SAFETY: as in `user_of`
    let name: &CStr = unsafe { CStr::from_ptr(grp.gr_name) };
    Group { name: name.to_string_lossy().into_owned(), gid: grp.gr_gid }
}

/// The account named `name`; `Ok(None)` when there is none (a name with a NUL in it names none).
pub fn user_by_name(name: &str) -> io::Result<Option<User>> {
    let Ok(name) = CString::new(name) else {
        return Ok(None);
    };
    lookup(
        // SAFETY: every pointer is to storage that outlives the call, the buffer's length is its own
        |pwd, buf, len, found| unsafe { libc::getpwnam_r(name.as_ptr(), pwd, buf, len, found) },
        user_of,
    )
}

/// The account with the user id `uid`; `Ok(None)` when there is none.
pub fn user_by_uid(uid: u32) -> io::Result<Option<User>> {
    lookup(
        // SAFETY: as in `user_by_name`
        |pwd, buf, len, found| unsafe { libc::getpwuid_r(uid, pwd, buf, len, found) },
        user_of,
    )
}

/// The group named `name`; `Ok(None)` when there is none.
pub fn group_by_name(name: &str) -> io::Result<Option<Group>> {
    let Ok(name) = CString::new(name) else {
        return Ok(None);
    };
    lookup(
        // SAFETY: as in `user_by_name`
        |grp, buf, len, found| unsafe { libc::getgrnam_r(name.as_ptr(), grp, buf, len, found) },
        group_of,
    )
}

/// The group with the group id `gid`; `Ok(None)` when there is none.
pub fn group_by_gid(gid: u32) -> io::Result<Option<Group>> {
    lookup(
        // SAFETY: as in `user_by_name`
        |grp, buf, len, found| unsafe { libc::getgrgid_r(gid, grp, buf, len, found) },
        group_of,
    )
}

/// The name of the account `uid`, for showing a file's owner; [None] when there is none or the lookup failed.
pub fn user_name(uid: u32) -> Option<String> {
    user_by_uid(uid).ok().flatten().map(|user| user.name)
}

/// The name of the group `gid`; [None] when there is none or the lookup failed.
pub fn group_name(gid: u32) -> Option<String> {
    group_by_gid(gid).ok().flatten().map(|group| group.name)
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use super::*;

    /// A number no account or group has.
    const NOBODY_HAS: u32 = 0x7fff_fff0;

    #[test]
    fn root_both_ways() {
        let root: User = user_by_uid(0).unwrap().expect("uid 0 has an account");
        assert_eq!(root.uid, 0);
        assert!(root.home.is_absolute());
        assert_eq!(user_by_name(&root.name).unwrap(), Some(root.clone()));
        assert_eq!(user_name(0), Some(root.name));

        let group: Group = group_by_gid(0).unwrap().expect("gid 0 has a group");
        assert_eq!(group_by_name(&group.name).unwrap(), Some(group.clone()));
        assert_eq!(group_name(0), Some(group.name));
    }

    #[test]
    fn nobody_there() {
        assert_eq!(user_by_name("no such account, surely").unwrap(), None);
        assert_eq!(user_by_name("nul\0inside").unwrap(), None);
        assert_eq!(group_by_name("no such group, surely").unwrap(), None);
        assert_eq!(user_by_uid(NOBODY_HAS).unwrap(), None);
        assert_eq!(group_by_gid(NOBODY_HAS).unwrap(), None);
        assert_eq!(user_name(NOBODY_HAS), None);
        assert_eq!(group_name(NOBODY_HAS), None);
    }

    #[test]
    fn this_process() {
        assert_eq!(is_root(), euid() == 0);
        // a container may run as a uid without an account; where there is one, it is this uid's
        if let Some(me) = user_by_uid(euid()).unwrap() {
            assert_eq!(me.uid, euid());
        }
    }
}
