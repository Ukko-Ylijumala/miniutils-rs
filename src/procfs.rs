// Copyright (c) 2026 Mikko Tanner. All rights reserved.

/*!
What a process reads about itself and its neighbours from `/proc`, with
nothing but std: the `Name:   1234 kB` fields of a status file, this
process's resident set, whether a pid is alive, the fields of a
`stat` line ([ProcStat]), and a mount table's field with its escapes
undone ([unescape_mount]).

```no_run
use miniutils::procfs::{rss_bytes, rss_peak_bytes, ProcStat};

println!("resident {:?}, peak {:?}", rss_bytes(), rss_peak_bytes());
let me = ProcStat::read(std::process::id()).unwrap();
println!("{} has used {} ticks", me.comm, me.cpu_ticks());
```
*/

use std::fs::read_to_string;
use std::path::Path;

/// Where procfs is mounted.
pub const PROC: &str = "/proc";
const SELF_STATUS: &str = "/proc/self/status";
/// The status fields of the resident set: now, and its peak.
const VM_RSS: &str = "VmRSS";
const VM_HWM: &str = "VmHWM";
/// The unit the kernel gives memory sizes in.
const KB: &str = "kB";

/// `PF_KTHREAD` of the kernel's `sched.h`: the task is a kernel thread.
const PF_KTHREAD: u64 = 0x0020_0000;
/// A mount table escape: a backslash and three octal digits.
const MOUNT_ESCAPE_LEN: usize = 4;
/// How many fields of a `stat` line follow the command name, up to the last one read here (`starttime`).
const STAT_FIELDS_READ: usize = 20;

/**
The `key: value` lines of a procfs text (`status`, `cpuinfo`,
`meminfo`, `io`), both sides trimmed; lines without a colon are passed
over.
*/
pub fn key_value_lines(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|line| {
        let (key, value) = line.split_once(':')?;
        Some((key.trim(), value.trim()))
    })
}

/**
The number in the `name` field of a status text (`/proc/<pid>/status`,
`/proc/meminfo`): one with a `kB` unit is given in bytes, a bare count
(`Threads`) as it is.
*/
pub fn status_field(text: &str, name: &str) -> Option<u64> {
    let (_, value) = key_value_lines(text).find(|(key, _)| *key == name)?;
    let mut parts = value.split_whitespace();
    let n: u64 = parts.next()?.parse().ok()?;
    match parts.next() {
        Some(KB) => n.checked_mul(1024),
        _ => Some(n),
    }
}

/// This process's `/proc/self/status`; empty when it cannot be read.
pub fn self_status() -> String {
    read_to_string(SELF_STATUS).unwrap_or_default()
}

/// This process's resident set now, in bytes.
pub fn rss_bytes() -> Option<u64> {
    status_field(&self_status(), VM_RSS)
}

/// The most this process's resident set has been, in bytes.
pub fn rss_peak_bytes() -> Option<u64> {
    status_field(&self_status(), VM_HWM)
}

/// Whether a process `pid` is there (its procfs entry exists; a zombie counts).
pub fn pid_alive(pid: u32) -> bool {
    Path::new(PROC).join(pid.to_string()).exists()
}

/// The command name of `pid`, from `/proc/<pid>/comm`.
pub fn comm(pid: u32) -> Option<String> {
    let text: String = read_to_string(format!("{PROC}/{pid}/comm")).ok()?;
    Some(text.trim_end_matches('\n').to_string())
}

/**
A field of a mount table (`/proc/mounts`, `/proc/self/mountinfo`,
`/proc/swaps`) with its octal escapes undone: the kernel writes a space
as `\040`, a tab as `\011`, a newline as `\012` and a backslash as
`\134`, so a field never holds what separates fields. Bytes, as a path
need not be UTF-8. What is not an escape stays as written: a backslash
before fewer than three octal digits, or before three that are past a
byte (`\400` and up).

```
use miniutils::procfs::unescape_mount;

assert_eq!(unescape_mount(br"/media/my\040disk"), b"/media/my disk");
assert_eq!(unescape_mount(br"plain\04"), br"plain\04");
```
*/
pub fn unescape_mount(field: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(field.len());
    let mut i: usize = 0;
    while i < field.len() {
        let octal: Option<&[u8]> = field
            .get(i + 1..i + MOUNT_ESCAPE_LEN)
            .filter(|digits| field[i] == b'\\' && digits.iter().all(|d| (b'0'..=b'7').contains(d)));
        // three octal digits reach 511
        let escaped: Option<u8> = octal
            .and_then(|digits| u8::try_from(digits.iter().fold(0u16, |v, &d| v * 8 + u16::from(d - b'0'))).ok());
        match escaped {
            Some(byte) => {
                out.push(byte);
                i += MOUNT_ESCAPE_LEN;
            }
            None => {
                out.push(field[i]);
                i += 1;
            }
        }
    }
    out
}

/* ######################################################################### */

/**
A process as its `/proc/<pid>/stat` line has it. The command name may
hold spaces and parentheses, so it is cut at the line's last `)`.
Times are in clock ticks (`sysconf(_SC_CLK_TCK)`, 100 a second on
Linux).
*/
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcStat {
    pub pid: u32,
    /// The command name, up to 15 bytes.
    pub comm: String,
    /// `R` running, `S` sleeping, `Z` zombie, …
    pub state: char,
    pub ppid: u32,
    /// The kernel's `PF_*` flags.
    pub flags: u64,
    /// Ticks spent in user mode.
    pub utime: u64,
    /// Ticks spent in kernel mode.
    pub stime: u64,
    pub num_threads: u64,
    /// When the process started, in ticks since boot.
    pub starttime: u64,
}

impl ProcStat {
    /// The process `pid` now; [None] when it is gone or its line does not parse.
    pub fn read(pid: u32) -> Option<Self> {
        Self::parse(&read_to_string(format!("{PROC}/{pid}/stat")).ok()?)
    }

    /// What a `stat` line says.
    pub fn parse(text: &str) -> Option<Self> {
        let (open, close): (usize, usize) = (text.find('(')?, text.rfind(')')?);
        let pid: u32 = text.get(..open)?.trim().parse().ok()?;
        let comm: String = text.get(open + 1..close)?.to_string();
        // what follows the name starts at field 3 (state); proc(5) counts from 1
        let rest: Vec<&str> = text.get(close + 1..)?.split_whitespace().take(STAT_FIELDS_READ).collect();
        if rest.len() < STAT_FIELDS_READ {
            return None;
        }
        let field = |number: usize| rest[number - 3];
        Some(Self {
            pid,
            comm,
            state: field(3).chars().next()?,
            ppid: field(4).parse().ok()?,
            flags: field(9).parse().ok()?,
            utime: field(14).parse().ok()?,
            stime: field(15).parse().ok()?,
            num_threads: field(20).parse().ok()?,
            starttime: field(22).parse().ok()?,
        })
    }

    /// Ticks of processor time used, in user and kernel mode together.
    pub fn cpu_ticks(&self) -> u64 {
        self.utime.saturating_add(self.stime)
    }

    /// Whether this is a kernel thread.
    pub fn is_kthread(&self) -> bool {
        self.flags & PF_KTHREAD != 0
    }
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use std::process;

    use super::*;

    #[test]
    fn status_fields() {
        let text = "Name:\tbtc\nVmHWM:\t  2048 kB\nVmRSS:\t  1024 kB\nThreads:\t87\nOdd:\tx\n";
        assert_eq!(status_field(text, "VmRSS"), Some(1 << 20));
        assert_eq!(status_field(text, "VmHWM"), Some(2 << 20));
        assert_eq!(status_field(text, "Threads"), Some(87));
        // a field's name is all of it, and a value that is no number is none
        assert_eq!(status_field(text, "Vm"), None);
        assert_eq!(status_field(text, "Odd"), None);
        assert_eq!(status_field(text, "Name"), None);
        assert_eq!(key_value_lines("a: 1\nno colon\n b :2\n").collect::<Vec<_>>(), [("a", "1"), ("b", "2")]);
    }

    #[test]
    fn a_stat_line() {
        let line = "4242 (tmux: server) x) S 1 4242 4242 0 -1 4194560 2377 1042 0 2 31 14 3 4 20 0 5 0 81234 \
                    13000000 900 18446744073709551615 1 1 0 0 0 0 0\n";
        let stat = ProcStat::parse(line).unwrap();
        assert_eq!(stat.pid, 4242);
        assert_eq!(stat.comm, "tmux: server) x");
        assert_eq!((stat.state, stat.ppid, stat.flags), ('S', 1, 4194560));
        assert_eq!((stat.utime, stat.stime, stat.cpu_ticks()), (31, 14, 45));
        assert_eq!((stat.num_threads, stat.starttime), (5, 81234));
        assert!(!stat.is_kthread());

        let kthread = "2 (kthreadd) S 0 0 0 0 -1 2129984 0 0 0 0 0 5 0 0 20 0 1 0 12 0 0\n";
        assert!(ProcStat::parse(kthread).unwrap().is_kthread());
        // too short, or no name
        assert_eq!(ProcStat::parse("1 (init) S 0 1"), None);
        assert_eq!(ProcStat::parse("garbage"), None);
    }

    #[test]
    fn a_mount_tables_escapes() {
        assert_eq!(unescape_mount(br"a\040b\134c\011"), b"a b\\c\t");
        assert_eq!(unescape_mount(b"plain"), b"plain");
        assert_eq!(unescape_mount(b""), b"");
        // the largest byte; a name need not be UTF-8
        assert_eq!(unescape_mount(br"\377"), [0xff]);
        // not an escape: too short, not octal, or past a byte
        for kept in [&br"x\04"[..], br"\08x", br"\+12", br"\400", br"\777", br"end\"] {
            assert_eq!(unescape_mount(kept), kept);
        }
    }

    #[test]
    fn this_process() {
        let pid: u32 = process::id();
        assert!(pid_alive(pid));
        assert!(rss_bytes().is_some_and(|rss| rss > 0));
        // one read of the file: the set may grow between two
        let status: String = self_status();
        assert!(status_field(&status, VM_HWM) >= status_field(&status, VM_RSS));
        assert!(rss_peak_bytes().is_some());
        let stat = ProcStat::read(pid).unwrap();
        assert_eq!(stat.pid, pid);
        assert_eq!(comm(pid).as_deref(), Some(stat.comm.as_str()));
    }
}
