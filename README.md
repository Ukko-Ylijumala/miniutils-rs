# Miniutils

A compilation of task-specific utilities for Rust which might not warrant a separate crate by themselves.

## Features

Always available:

- **ToDisplay / ToDebug**: Convenience traits
- **Humanize**: Numbers with a unit prefix, written and read back: `1.5 KiB`, `1.5 kB/s`, `1.27T`, `12.3k`
    - one `const` per layout: base 1000 or 1024, the label of each step, the separator, a suffix (`/s`), fixed or significant digits, trailing zeros kept or not
    - presets `BYTES_IEC`, `BYTES_SI`, `BYTES_SHORT` (as `zfs` prints) and `COUNT`, each a starting point for a layout of your own
    - `format` / `display` (pads to a width); a value that would round up to a whole step gets the next label (`1.0 MiB`, never `1024.0 KiB`)
    - `parse` / `parse_u64` read the same layout back, the label written loosely (`1.5k`, `1.5 kib`, `1.5 KiB/s`)
- **HumanBytes**: Convert bytes (number) to human readable format, f.ex. `1.5 KiB` (a fixed-precision `Humanize`)
- **str_to_bytes / str_to_bytes_64**: Convert a size string (`64k`, `1.5 MB`, `2 gigabytes`) to bytes, binary multipliers, exact up to `u128`
- **AtomicFile / write_atomic**: A file written whole or not at all (Unix): staged beside the destination, synced, renamed over it, the directory synced
    - a buffered `Write`; dropped without `commit` it leaves the destination as it was and no debris
    - `AtomicFile::replacing` writes as a shell's `>` does: through a symlink, an existing file's permissions and owner kept
    - `commit_unsynced` for files cheap to make again; `staged_pid` tells whose a staging file left by a kill was
- **LockFile**: A lock file one process holds at a time (`flock`), its holder's pid inside; `try_acquire` says who has it, `acquire` waits, `into_file` hands the locked file over
- **read_chunks / read_full / TapReader**: A stream read to its end a buffer at a time, interrupted reads retried; a reader that shows what goes through it to a closure, for hashing on the way
- **miniutils::osname**: Non-UTF-8 file names as `str`, losslessly and one to one (Unix): `encode_name` / `decode_name`, `encode_os` / `decode_os` / `decode_path`
- **miniutils::host**: Who this host is, from `/proc` and `/etc` with std alone: `hostname`, `short_hostname`, `kernel_release`, `OsRelease` (shell-quoted values, `ID_LIKE`), `CpuInfo`; each also below a root directory, for tests
- **miniutils::procfs**: `status_field` (kB as bytes), `rss_bytes` / `rss_peak_bytes`, `pid_alive`, `comm`, `ProcStat` (a `stat` line, the command name cut safely), `unescape_mount` (a mount table field's `\040` escapes undone)
- **RateTracker**: Per-second rates of cumulative counters between reads, by key: no rate on the first read, after too long a gap or when a counter went backwards
- **Backoff**: A retry delay doubling up to a ceiling, starting over after a session that lasted, with optional jitter
- **Capped**: A queue of the last N items, the oldest dropped by `push`
- **to_hex / from_hex / from_hex_array**: Bytes as hex and back
- **commas / group_digits**: `1,234,567`, with any separator, negative numbers too
- **ellipsize_end / ellipsize_start**: Text cut to a number of characters with an `…`
- **ScratchDir**: A temporary directory of a test's own, removed when dropped
- **inject / templater!**: Fill `{}` placeholders of a runtime template string
- **normalize_path**: Sanitize a path and resolve `.` / `..` without touching the filesystem
- **num_cpus**: Number of available CPUs

Behind cargo features (all but `testtree` and `users` enabled by default):

| Feature      | Contents                                                                  |
|--------------|---------------------------------------------------------------------------|
| `filesystem` | `check_readable_dir`                                                      |
| `iptools`    | `miniutils::iptools`: IP/CIDR/range parsing, iteration and CIDR collapsing; netmasks, `Cidr::network` / `contains` / `parse_strict` |
| `sysinfo`    | `SysInfo` and `ProcessInfo` system/process stats, `sysinfo-printer` binary |
| `tabulator`  | `simple_tabulate` / `tabulate_aligned` / `tabulate_styled` / `tabulate_with_missing` text tables (ANSI and wide-char aware), `strip_sgr`, `visible_len` |
| `testtree`   | `TreeSpec`: synthetic directory trees for tests and benchmarks - files, symlinks (to files, dirs, dangling, self), hardlinks, FIFOs and sockets, any (also non-UTF-8) names - listed without touching the disk (`plan`) or created in parallel (`create`) |
| `users`      | `miniutils::users`: accounts and groups by name or number through the C library (`user_by_name`, `user_name`, `group_by_gid`, …), `is_root` (Unix, needs `libc`) |

## Installation

Add this to your `Cargo.toml`:

```toml
[dependencies.miniutils]
git = "https://github.com/Ukko-Ylijumala/miniutils-rs"
version = "0.3"
```

For a lean build, pick only the features you need:

```toml
[dependencies.miniutils]
git = "https://github.com/Ukko-Ylijumala/miniutils-rs"
version = "0.3"
default-features = false
features = ["iptools"]
```

Releases are tagged `vX.Y.Z`; use `tag = "v0.3.10"` instead of `version` to pin one exactly.

Requires Rust 1.89 or newer.

## Basic Usage

```rust
use miniutils::{str_to_bytes_64, HumanBytes, Humanize};
use miniutils::iptools::{collapse_strings, Cidr};

let bs: u64 = str_to_bytes_64("64k").unwrap();                          // 65536
let size: String = HumanBytes::to_human(1536.0, false, 1).unwrap();     // "1.5 KiB"

const RATE: Humanize = Humanize::BYTES_SI.suffix("/s");
let rate: String = RATE.format(1500.0);                                 // "1.5 kB/s"
let hits: String = Humanize::COUNT.format(12_345.0);                    // "12.3k"
let limit: u64 = Humanize::COUNT.parse_u64("50k").unwrap();             // 50000
let nets: Vec<Cidr> = collapse_strings(&["10.0.0.0/25", "10.0.0.128/25"], 0); // [10.0.0.0/24]
```

## License

Copyright (c) 2024-2026 Mikko Tanner. All rights reserved.

License: MIT OR Apache-2.0

## Contributing

Contributions are welcome! Please feel free to submit a Pull Request.

## Version History

- 0.3.10: `procfs::unescape_mount`, the octal escapes of a mount table field undone; zfsdev and squawk each had one
- 0.3.9: Tables without a grid, a lock handed over as its file
    - tabulator: `TableStyle` and `tabulate_styled`: the column separator, the line under the header (or none), a side for the columns not named, line ends cut; `TableStyle::PLAIN` is a report's space-apart columns
    - `LockFile::into_file` for a holder that keeps a `File`; `LockFile::acquire_unstamped` waits without writing a pid
- 0.3.8: The helpers the applications each had a copy of
    - `RateTracker`, `Backoff`, `Capped`, `LockFile`, `ScratchDir`, `TapReader` / `read_chunks` / `read_full`
    - `miniutils::host` (`hostname`, `kernel_release`, `OsRelease`, `CpuInfo`) and `miniutils::procfs` (`status_field`, `rss_bytes`, `pid_alive`, `ProcStat`), std alone
    - `miniutils::osname`: non-UTF-8 file names as `str`, one to one
    - `to_hex` / `from_hex`, `commas` / `group_digits`, `ellipsize_end` / `ellipsize_start`
    - `users` feature (not in default): accounts and groups by name or number, `is_root`
    - iptools: `Cidr::netmask` / `network` / `contains` / `parse_strict`, `netmask_v4` / `netmask_v6`, `prefix_of_mask`
    - tabulator: `tabulate_aligned` with `Align::Right` columns; `strip_sgr` and `visible_len` are public
    - minimum supported Rust version is 1.89 (`File::try_lock`)
- 0.3.7: Files written whole or not at all
    - `AtomicFile`: a buffered `Write` staged beside its destination, synced and renamed over it on `commit` (Unix); `replacing` writes through a symlink and keeps an existing file's permissions and owner
    - `write_atomic` in one go, `commit_unsynced` without the syncs, `staged_pid` for the staging files a kill left
- 0.3.6: Numbers for people, both ways
    - `Humanize`: a number with a unit prefix in a layout of your choice (`1.5 KiB`, `1.5 kB/s`, `1.27T`, `12.3k`), as a `const`; presets `BYTES_IEC`, `BYTES_SI`, `BYTES_SHORT` and `COUNT`; `Digits::Fixed` / `Digits::Significant`
    - `Humanize::parse` / `parse_u64` read such a text back, decimal or binary by the layout, the label written loosely
    - `HumanBytes::to_human` is built on it; a negative value that prints as zero no longer has a sign
- 0.3.5: testtree past `PATH_MAX`
    - `TreeSpec::create` makes each entry relative to its parent directory's fd (Unix), so trees can be deeper than `PATH_MAX`
    - `TreeSpec::levels(count, dirs, files)` repeats a level, e.g. for a chain of directories
- 0.3.4: testtree special entries
    - `Special` entries per level: symlinks (to a file, `..`, dangling, self), hardlinks, FIFOs and sockets; link targets listed in the plan
    - entry names are `OsString`s (non-UTF-8 names possible); `EntryKind`, `PlannedEntry` and `Counts` are `#[non_exhaustive]`
- 0.3.3: Synthetic directory trees
    - new `testtree` feature (not in default): `TreeSpec` describes a directory tree level by level, lists it without touching the disk (`plan`) and creates it in parallel (`create`)
- 0.3.2: Performance
    - tabulator ~3x faster: each cell measured once, rows built in one buffer
    - tabulator measures display width (CJK / emoji count as 2 columns) and no longer needs `regex` or `lazy_static`
    - IP collapsing merges in a single in-place pass (10-27% faster), one shared pipeline for all `collapse_*` functions
    - minimum supported Rust version pinned: 1.88 (`rust-version`, required by `sysinfo` 0.37)
- 0.3.1: Small fixes
    - `tabulate_with_missing` no longer panics on rows short by 2+ columns
    - path sanitizing also removes C1 control characters (`U+0080..=U+009F`)
    - `HumanBytes` prints `-0.0` as `0 B`, not `-0 B`
    - `MAX_RANGE_SIZE` is public; `Default` for `SysInfo` / `ProcessInfo`; `is_empty()` for `Cidr` / `IpRange`
    - `sysinfo` dependency built with its `system` feature only; clippy and rustdoc clean-ups
- 0.3.0: API clean-up (**breaking**)
    - `Cidr::from_str` returns `AddressError` (now `#[non_exhaustive]`) instead of `String`
    - `IpRange` fields are private: use `IpRange::new`, `beg()`, `end()`
    - one exported `IpIterator` for both `Cidr::iter` and `IpRange::iter`
    - `check_readable_dir` returns `PathBuf`; `str_to_bytes_64` returns `Result<u64, String>`
    - `str_to_bytes` rewritten: spaces between number and unit, exact integers, strict errors
    - IPv6 short-range ends are hexadecimal (`2001:db8::1-ff`)
- 0.2.8: Bug fixes
    - IPv6 ranges and CIDRs ending at `ffff:...:ffff` no longer hang, `::/0` no longer panics
    - `SysInfo` no longer panics when the wall clock steps backwards
    - strict `normalize_path` also removes the non-strict character set
    - `templater!` works without importing `inject` / `Display`
    - `check_readable_dir` reports the real error and actually checks readability
- 0.2.7: Feature-gated module families (`filesystem`, `iptools`, `sysinfo`, `tabulator`)
- 0.1.5: Initial library version
    - Gather utilities to a separate crate

This library started its life as a component of a larger application, but at some point it made more sense to separate the code into its own little project and here we are.
