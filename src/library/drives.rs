use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DriveKind {
    System,
    Ssd,
    Hdd,
    Removable,
}

#[derive(Clone, Debug)]
pub struct Drive {
    pub label: String,
    pub mount: PathBuf,
    pub total: u64,
    pub free: u64,
    pub kind: DriveKind,
}

impl Drive {
    pub fn icon(&self) -> &'static str {
        match self.kind {
            DriveKind::System => "drive-harddisk-solidstate-symbolic",
            DriveKind::Ssd => "drive-harddisk-solidstate-symbolic",
            DriveKind::Hdd => "drive-harddisk-symbolic",
            DriveKind::Removable => "drive-removable-media-symbolic",
        }
    }

    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            DriveKind::System => "System",
            DriveKind::Ssd => "SSD",
            DriveKind::Hdd => "HDD",
            DriveKind::Removable => "USB",
        }
    }
}

const REAL_FS: &[&str] = &[
    "ext2", "ext3", "ext4", "btrfs", "xfs", "f2fs", "jfs", "reiserfs", "ntfs", "ntfs3", "fuseblk",
    "vfat", "exfat", "msdos", "hfs", "hfsplus", "apfs", "udf", "iso9660", "bcachefs", "zfs",
];

const SKIP_MOUNT_PREFIXES: &[&str] = &[
    "/boot", "/efi", "/snap", "/var/snap", "/var/lib", "/var/log", "/var/cache", "/tmp", "/proc",
    "/sys", "/dev",
];

fn unescape(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 4 <= bytes.len() {
            let oct = std::str::from_utf8(&bytes[i + 1..i + 4]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(oct, 8) {
                out.push(v);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn unescape_hex(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(pos) = rest.find("\\x") {
        out.push_str(&rest[..pos]);
        let hex = rest.get(pos + 2..pos + 4).unwrap_or("");
        if let Ok(v) = u8::from_str_radix(hex, 16) {
            out.push(v as char);
            rest = &rest[pos + 4..];
        } else {
            out.push_str("\\x");
            rest = &rest[pos + 2..];
        }
    }
    out.push_str(rest);
    out
}

pub struct MountEntry {
    pub mount: PathBuf,
    pub source: String,
    pub fstype: String,
}

pub fn mounts() -> Vec<MountEntry> {
    let Ok(text) = std::fs::read_to_string("/proc/self/mountinfo") else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let (left, right) = line.split_once(" - ")?;
            let lf: Vec<&str> = left.split(' ').collect();
            let rf: Vec<&str> = right.split(' ').collect();
            Some(MountEntry {
                mount: PathBuf::from(unescape(lf.get(4)?)),
                fstype: rf.first()?.to_string(),
                source: unescape(rf.get(1)?),
            })
        })
        .collect()
}

pub fn all_mount_points() -> HashSet<PathBuf> {
    mounts().into_iter().map(|m| m.mount).collect()
}

fn labels() -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Ok(dir) = std::fs::read_dir("/dev/disk/by-label") {
        for e in dir.flatten() {
            if let Ok(target) = std::fs::canonicalize(e.path()) {
                map.insert(
                    target.to_string_lossy().into_owned(),
                    unescape_hex(&e.file_name().to_string_lossy()),
                );
            }
        }
    }
    map
}

fn disk_of(dev: &str) -> Option<String> {
    let name = Path::new(dev).file_name()?.to_string_lossy().into_owned();
    let sys = std::fs::canonicalize(format!("/sys/class/block/{name}")).ok()?;
    if sys.join("partition").exists() {
        sys.parent()?.file_name().map(|s| s.to_string_lossy().into_owned())
    } else {
        Some(name)
    }
}

fn read_flag(path: String) -> bool {
    std::fs::read_to_string(path)
        .map(|s| s.trim() == "1")
        .unwrap_or(false)
}

pub fn space(path: &Path) -> (u64, u64) {
    let Ok(c) = CString::new(path.to_string_lossy().as_bytes()) else {
        return (0, 0);
    };
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } == 0 {
        let frsize = st.f_frsize as u64;
        (st.f_blocks as u64 * frsize, st.f_bavail as u64 * frsize)
    } else {
        (0, 0)
    }
}

pub fn list_drives() -> Vec<Drive> {
    let labels = labels();
    let mut by_dev: HashMap<String, Drive> = HashMap::new();
    for m in mounts() {
        if !REAL_FS.contains(&m.fstype.as_str()) || !m.source.starts_with("/dev/") {
            continue;
        }
        if m.source.starts_with("/dev/loop") {
            continue;
        }
        let mp = m.mount.to_string_lossy().into_owned();
        if mp != "/"
            && SKIP_MOUNT_PREFIXES
                .iter()
                .any(|p| mp == *p || mp.starts_with(&format!("{p}/")))
        {
            continue;
        }
        let device = std::fs::canonicalize(&m.source)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or(m.source.clone());
        if let Some(existing) = by_dev.get_mut(&device) {
            if m.mount.as_os_str().len() < existing.mount.as_os_str().len() {
                existing.mount = m.mount.clone();
                if mp == "/" {
                    existing.kind = DriveKind::System;
                }
            }
            continue;
        }
        let disk = disk_of(&device);
        let removable = disk
            .as_ref()
            .map(|d| {
                read_flag(format!("/sys/block/{d}/removable"))
                    || std::fs::canonicalize(format!("/sys/block/{d}"))
                        .map(|p| p.to_string_lossy().contains("/usb"))
                        .unwrap_or(false)
            })
            .unwrap_or(false);
        let rotational = disk
            .as_ref()
            .map(|d| read_flag(format!("/sys/block/{d}/queue/rotational")))
            .unwrap_or(false);
        let kind = if mp == "/" {
            DriveKind::System
        } else if removable {
            DriveKind::Removable
        } else if rotational {
            DriveKind::Hdd
        } else {
            DriveKind::Ssd
        };
        let label = labels.get(&device).cloned().unwrap_or_else(|| {
            if mp == "/" {
                "System Drive".into()
            } else {
                m.mount
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| device.clone())
            }
        });
        let (total, free) = space(&m.mount);
        by_dev.insert(
            device.clone(),
            Drive {
                label,
                mount: m.mount.clone(),
                total,
                free,
                kind,
            },
        );
    }
    let mut drives: Vec<Drive> = by_dev.into_values().collect();
    drives.sort_by(|a, b| {
        (a.kind != DriveKind::System, a.mount.clone()).cmp(&(b.kind != DriveKind::System, b.mount.clone()))
    });
    drives
}
