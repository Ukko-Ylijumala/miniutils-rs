// Copyright (c) 2026 Mikko Tanner. All rights reserved.

/*!
Who this host is, read from `/proc` and `/etc` with nothing but std: its
name, its kernel, its distribution ([OsRelease]) and its processor
([CpuInfo]). (The `sysinfo` feature answers the same and much more, at
the price of the `sysinfo` crate.)

Each reader has an `_at` form taking the directory that stands for `/`,
so a test reads a fixture tree (`<root>/proc/cpuinfo`,
`<root>/etc/os-release`) instead of the machine it runs on.

```no_run
use miniutils::host::{hostname, kernel_release, OsRelease};

let os = OsRelease::read();
println!("{} on {} ({})",
    hostname().unwrap_or_default(),
    os.pretty_name().unwrap_or("Linux"),
    kernel_release().unwrap_or_default());
```
*/

use std::borrow::Cow;
use std::env;
use std::fs::read_to_string;
use std::path::Path;

/// The directory that stands for `/` when none is given.
const ROOT: &str = "/";
const HOSTNAME_FILE: &str = "proc/sys/kernel/hostname";
const OSRELEASE_FILE: &str = "proc/sys/kernel/osrelease";
const CPUINFO_FILE: &str = "proc/cpuinfo";
/// Where `os-release` is looked for, in this order (os-release(5)).
const OS_RELEASE_FILES: [&str; 2] = ["etc/os-release", "usr/lib/os-release"];
/// The variable a shell keeps the host's name in.
const HOSTNAME_VAR: &str = "HOSTNAME";

/// What the processor's name is filed under: x86 has `model name`, many ARM boards `Model` or `Hardware`.
const CPU_MODEL_KEYS: [&str; 3] = ["model name", "Model", "Hardware"];
const CPU_PROCESSOR_KEY: &str = "processor";
const CPU_FLAGS_KEYS: [&str; 2] = ["flags", "Features"];

/// One line's worth of a file under `root`, trimmed; [None] when unreadable or empty.
fn read_trimmed(root: &Path, file: &str) -> Option<String> {
    let text: String = read_to_string(root.join(file)).ok()?;
    Some(text.trim().to_string()).filter(|s| !s.is_empty())
}

/// The host's name as the kernel has it, else `$HOSTNAME`; [None] when neither says.
pub fn hostname() -> Option<String> {
    hostname_at(Path::new(ROOT)).or_else(|| env::var(HOSTNAME_VAR).ok().filter(|s| !s.is_empty()))
}

/// The host's name from `<root>/proc/sys/kernel/hostname`.
pub fn hostname_at(root: &Path) -> Option<String> {
    read_trimmed(root, HOSTNAME_FILE)
}

/// [hostname] up to its first dot: `web1` of `web1.example.com`.
pub fn short_hostname() -> Option<String> {
    hostname().map(|name| short_name(&name).to_string())
}

/// A host name up to its first dot.
pub fn short_name(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}

/// The running kernel's release, as `uname -r` prints it (`6.8.0-146-generic`).
pub fn kernel_release() -> Option<String> {
    kernel_release_at(Path::new(ROOT))
}

/// The kernel's release from `<root>/proc/sys/kernel/osrelease`.
pub fn kernel_release_at(root: &Path) -> Option<String> {
    read_trimmed(root, OSRELEASE_FILE)
}

/* ######################################################################### */

/**
The distribution, from `os-release`: every `KEY=value` line of it, the
values unquoted as a shell would. Empty when there is no such file.
A key given twice has its last value, as a shell sourcing the file
would leave it.
*/
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OsRelease {
    fields: Vec<(String, String)>,
}

impl OsRelease {
    /// This host's: `/etc/os-release`, else `/usr/lib/os-release`.
    pub fn read() -> Self {
        Self::read_at(Path::new(ROOT))
    }

    /// As [read](OsRelease::read), below `root`.
    pub fn read_at(root: &Path) -> Self {
        OS_RELEASE_FILES
            .iter()
            .find_map(|file| read_to_string(root.join(file)).ok())
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    /// The fields of an `os-release` text; comments and lines that are not assignments are passed over.
    pub fn parse(text: &str) -> Self {
        let mut fields: Vec<(String, String)> = Vec::new();
        for line in text.lines() {
            let line: &str = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value): (&str, String) = (key.trim(), unquote(value).into_owned());
            match fields.iter_mut().find(|(k, _)| k == key) {
                Some(slot) => slot.1 = value,
                None => fields.push((key.to_string(), value)),
            }
        }
        Self { fields }
    }

    /// The value of `key` (`ID`, `VERSION_ID`, …); [None] when absent or empty.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .filter(|v| !v.is_empty())
    }

    /// Every field, in the file's order.
    pub fn fields(&self) -> impl Iterator<Item = (&str, &str)> {
        self.fields.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// Whether the file was missing or had no assignment.
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// `ID`: `debian`, `ubuntu`, `almalinux`.
    pub fn id(&self) -> Option<&str> {
        self.get("ID")
    }

    /// The words of `ID_LIKE`: the distributions this one is derived from, closest first.
    pub fn id_like(&self) -> impl Iterator<Item = &str> {
        self.get("ID_LIKE").unwrap_or_default().split_whitespace()
    }

    /// Whether this is `id` or derived from it: `is_like("debian")` holds on Ubuntu.
    pub fn is_like(&self, id: &str) -> bool {
        self.id() == Some(id) || self.id_like().any(|like| like == id)
    }

    /// `NAME`: `Ubuntu`.
    pub fn name(&self) -> Option<&str> {
        self.get("NAME")
    }

    /// `VERSION_ID`: `24.04`.
    pub fn version_id(&self) -> Option<&str> {
        self.get("VERSION_ID")
    }

    /// `VERSION_CODENAME`: `noble`.
    pub fn codename(&self) -> Option<&str> {
        self.get("VERSION_CODENAME")
    }

    /// `PRETTY_NAME` (`Ubuntu 24.04.3 LTS`), else `NAME`.
    pub fn pretty_name(&self) -> Option<&str> {
        self.get("PRETTY_NAME").or_else(|| self.name())
    }
}

/**
A value as `os-release` and other shell-like `KEY=value` files write
one: bare, single-quoted (taken as is), or double-quoted with `\`
escapes. Borrowed unless an escape had to be undone.
*/
pub fn unquote(value: &str) -> Cow<'_, str> {
    let value: &str = value.trim();
    if let Some(inner) = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        return Cow::Borrowed(inner);
    }
    let Some(inner) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) else {
        return Cow::Borrowed(value);
    };
    if !inner.contains('\\') {
        return Cow::Borrowed(inner);
    }
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.extend(chars.next()),
            c => out.push(c),
        }
    }
    Cow::Owned(out)
}

/* ######################################################################### */

/// The processor, from `/proc/cpuinfo`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CpuInfo {
    /// The first processor's name; [None] where the kernel gives none.
    pub model: Option<String>,
    /// How many logical processors are listed.
    pub processors: u32,
    /// The first processor's feature flags (`flags` on x86, `Features` on ARM).
    pub flags: Vec<String>,
}

impl CpuInfo {
    /// This host's; [None] when `/proc/cpuinfo` cannot be read.
    pub fn read() -> Option<Self> {
        Self::read_at(Path::new(ROOT))
    }

    /// As [read](CpuInfo::read), from `<root>/proc/cpuinfo`.
    pub fn read_at(root: &Path) -> Option<Self> {
        read_to_string(root.join(CPUINFO_FILE)).ok().map(|text| Self::parse(&text))
    }

    /// What a `cpuinfo` text says.
    pub fn parse(text: &str) -> Self {
        let mut out = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let (key, value): (&str, &str) = (key.trim(), value.trim());
            if key == CPU_PROCESSOR_KEY {
                out.processors += 1;
            } else if out.model.is_none() && CPU_MODEL_KEYS.contains(&key) {
                out.model = Some(value.to_string()).filter(|v| !v.is_empty());
            } else if out.flags.is_empty() && CPU_FLAGS_KEYS.contains(&key) {
                out.flags = value.split_whitespace().map(str::to_string).collect();
            }
        }
        out
    }

    /// Whether the processor has the feature `flag` (`avx2`, `sha_ni`).
    pub fn has_flag(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }
}

/* ######################################################################### */

#[cfg(test)]
mod tests {
    use std::fs::{create_dir_all, write};

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn os_release_as_a_shell_reads_it() {
        let os = OsRelease::parse(
            "# a comment\nPRETTY_NAME=\"Ubuntu 24.04.3 LTS\"\nNAME='Ubuntu'\nID=ubuntu\nID_LIKE=\"debian  other\"\n\
             VERSION_ID=\"24.04\"\nVERSION_CODENAME=noble\nODD=\"a \\\"b\\\" \\$c\"\nEMPTY=\nID=twice\nnot a line\n",
        );
        assert_eq!(os.pretty_name(), Some("Ubuntu 24.04.3 LTS"));
        assert_eq!(os.name(), Some("Ubuntu"));
        // the last assignment wins
        assert_eq!(os.id(), Some("twice"));
        assert_eq!(os.id_like().collect::<Vec<_>>(), ["debian", "other"]);
        assert!(os.is_like("debian") && os.is_like("twice") && !os.is_like("rhel"));
        assert_eq!(os.version_id(), Some("24.04"));
        assert_eq!(os.codename(), Some("noble"));
        assert_eq!(os.get("ODD"), Some("a \"b\" $c"));
        assert_eq!(os.get("EMPTY"), None);
        assert_eq!(os.get("MISSING"), None);
        assert_eq!(os.fields().count(), 8);

        // without PRETTY_NAME the name stands in; nothing at all is empty
        assert_eq!(OsRelease::parse("NAME=Alpine\n").pretty_name(), Some("Alpine"));
        assert!(OsRelease::parse("").is_empty());
    }

    #[test]
    fn unquoting() {
        for (given, wanted) in [
            ("bare", "bare"),
            ("  spaced  ", "spaced"),
            ("\"double\"", "double"),
            ("'single \\n'", "single \\n"),
            ("\"esc \\\\ \\\"q\\\"\"", "esc \\ \"q\""),
            ("\"unclosed", "\"unclosed"),
            ("", ""),
        ] {
            assert_eq!(unquote(given), wanted, "{given:?}");
        }
        assert!(matches!(unquote("\"plain\""), Cow::Borrowed(_)));
    }

    #[test]
    fn cpuinfo() {
        let x86 = "processor\t: 0\nmodel name\t: Fast CPU 9000\nflags\t\t: fpu avx2 sha_ni\n\n\
                   processor\t: 1\nmodel name\t: Fast CPU 9000\nflags\t\t: fpu\n";
        let cpu = CpuInfo::parse(x86);
        assert_eq!(cpu.model.as_deref(), Some("Fast CPU 9000"));
        assert_eq!(cpu.processors, 2);
        assert!(cpu.has_flag("avx2") && !cpu.has_flag("avx512f"));

        let arm = CpuInfo::parse("processor\t: 0\nFeatures\t: fp asimd\nHardware\t: Some Board\n");
        assert_eq!(arm.model.as_deref(), Some("Some Board"));
        assert!(arm.has_flag("asimd"));
        assert_eq!(CpuInfo::parse(""), CpuInfo::default());
    }

    #[test]
    fn below_a_root() {
        let tmp = TempDir::new().unwrap();
        let root: &Path = tmp.path();
        assert_eq!(hostname_at(root), None);
        assert!(OsRelease::read_at(root).is_empty());
        assert_eq!(CpuInfo::read_at(root), None);

        create_dir_all(root.join("proc/sys/kernel")).unwrap();
        create_dir_all(root.join("usr/lib")).unwrap();
        create_dir_all(root.join("etc")).unwrap();
        write(root.join(HOSTNAME_FILE), "web1.example.com\n").unwrap();
        write(root.join(OSRELEASE_FILE), "6.8.0-1-generic\n").unwrap();
        write(root.join(CPUINFO_FILE), "processor : 0\n").unwrap();
        write(root.join("usr/lib/os-release"), "ID=fallback\n").unwrap();

        assert_eq!(hostname_at(root).as_deref(), Some("web1.example.com"));
        assert_eq!(short_name("web1.example.com"), "web1");
        assert_eq!(short_name("web1"), "web1");
        assert_eq!(kernel_release_at(root).as_deref(), Some("6.8.0-1-generic"));
        assert_eq!(CpuInfo::read_at(root).unwrap().processors, 1);
        // /etc has it before /usr/lib
        assert_eq!(OsRelease::read_at(root).id(), Some("fallback"));
        write(root.join("etc/os-release"), "ID=etc\n").unwrap();
        assert_eq!(OsRelease::read_at(root).id(), Some("etc"));
    }
}
