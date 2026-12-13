#![forbid(unsafe_code)]
//! One trait over every storage backend Vaultline can see.
//!
//! Today there is exactly one implementation: [`OsFs`], which talks to the kernel
//! through `std::fs`. It is used for internal storage and for volumes Android
//! already mounted (Tier 1 in the storage plan). The Tier 2 userspace drivers
//! (raw USB + FAT/exFAT/NTFS parsers) will implement the same trait, which is why
//! nothing above this crate may assume `std::fs` semantics.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Dir,
    File,
    Symlink,
    Other,
}

impl EntryKind {
    pub fn id(self) -> &'static str {
        match self {
            EntryKind::Dir => "dir",
            EntryKind::File => "file",
            EntryKind::Symlink => "symlink",
            EntryKind::Other => "other",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: EntryKind,
    pub size: u64,
    /// Milliseconds since the Unix epoch, or `None` when the backend has no
    /// trustworthy mtime (some FAT volumes report 1980-01-01; we still pass it
    /// through rather than hiding information).
    pub modified_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Caps {
    pub read: bool,
    pub write: bool,
    pub random_access: bool,
}

#[derive(Debug)]
pub enum VfsError {
    NotFound(String),
    PermissionDenied(String),
    NotADirectory(String),
    Io(String),
    Unsupported(&'static str),
}

impl VfsError {
    pub fn from_io(path: &Path, err: io::Error) -> Self {
        let p = path.display().to_string();
        match err.kind() {
            io::ErrorKind::NotFound => VfsError::NotFound(p),
            io::ErrorKind::PermissionDenied => VfsError::PermissionDenied(p),
            io::ErrorKind::NotADirectory => VfsError::NotADirectory(p),
            _ => VfsError::Io(format!("{p}: {err}")),
        }
    }

    /// Stable machine-readable code for the Kotlin layer. Never change these
    /// strings without bumping the FFI contract version.
    pub fn code(&self) -> &'static str {
        match self {
            VfsError::NotFound(_) => "not_found",
            VfsError::PermissionDenied(_) => "permission_denied",
            VfsError::NotADirectory(_) => "not_a_directory",
            VfsError::Io(_) => "io",
            VfsError::Unsupported(_) => "unsupported",
        }
    }

    pub fn message(&self) -> String {
        match self {
            VfsError::NotFound(p) => format!("{p} does not exist"),
            VfsError::PermissionDenied(p) => format!("No permission to read {p}"),
            VfsError::NotADirectory(p) => format!("{p} is not a folder"),
            VfsError::Io(m) => m.clone(),
            VfsError::Unsupported(what) => format!("{what} is not supported on this backend"),
        }
    }
}

impl fmt::Display for VfsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for VfsError {}

pub type Result<T> = std::result::Result<T, VfsError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListMode {
    /// Names and entry type only, taken from `d_type` where the OS provides it.
    /// No `stat` per entry: this is what keeps 10k-entry folders inside budget.
    NamesOnly,
    NamesAndMetadata,
}

pub trait VirtualFs: Send + Sync {
    fn id(&self) -> &str;
    fn label(&self) -> &str;
    fn caps(&self) -> Caps;
    fn list(&self, dir: &Path) -> Result<Vec<Entry>>;
    /// Cheap variant. Backends that cannot avoid a stat may fall back to `list`.
    fn list_names(&self, dir: &Path) -> Result<Vec<Entry>> {
        self.list(dir)
    }
    fn stat(&self, path: &Path) -> Result<Entry>;
    fn read_at(&self, path: &Path, offset: u64, len: usize) -> Result<Vec<u8>>;
}

/// Kernel-backed filesystem. Works for internal storage and OS-mounted USB.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsFs;

impl OsFs {
    pub const ID: &'static str = "os";
}

fn modified_ms(meta: &fs::Metadata) -> Option<u64> {
    let t = meta.modified().ok()?;
    let d = t.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(d.as_millis()).ok()
}

fn entry_from_dir_entry(dir_entry: &fs::DirEntry) -> Option<Entry> {
    let path = dir_entry.path();
    let name = dir_entry.file_name().to_string_lossy().into_owned();

    // `DirEntry::metadata` does not follow symlinks; we want the type the user
    // will actually get when they open it, so resolve one level for symlinks.
    let meta = match dir_entry.file_type() {
        Ok(ft) if ft.is_symlink() => match fs::metadata(&path) {
            Ok(m) => m,
            Err(_) => return Some(Entry {
                name,
                path,
                kind: EntryKind::Symlink,
                size: 0,
                modified_ms: None,
            }),
        },
        Ok(_) => match dir_entry.metadata() {
            Ok(m) => m,
            Err(_) => return None,
        },
        Err(_) => return None,
    };

    let kind = if meta.is_dir() {
        EntryKind::Dir
    } else if meta.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    };

    Some(Entry {
        name,
        path,
        kind,
        size: if kind == EntryKind::Dir { 0 } else { meta.len() },
        modified_ms: modified_ms(&meta),
    })
}

impl VirtualFs for OsFs {
    fn id(&self) -> &str {
        Self::ID
    }

    fn label(&self) -> &str {
        "Device storage"
    }

    fn caps(&self) -> Caps {
        Caps {
            read: true,
            // Capability is per-mount and enforced by the kernel; the shell asks
            // the volume, not this trait, before offering a write action.
            write: true,
            random_access: true,
        }
    }

    fn list(&self, dir: &Path) -> Result<Vec<Entry>> {
        let read_dir = fs::read_dir(dir).map_err(|e| VfsError::from_io(dir, e))?;
        let mut out = Vec::new();
        for item in read_dir {
            let Ok(dir_entry) = item else { continue };
            if let Some(entry) = entry_from_dir_entry(&dir_entry) {
                out.push(entry);
            }
        }
        Ok(out)
    }

    fn list_names(&self, dir: &Path) -> Result<Vec<Entry>> {
        let read_dir = fs::read_dir(dir).map_err(|e| VfsError::from_io(dir, e))?;
        let mut out = Vec::new();
        for item in read_dir {
            let Ok(dir_entry) = item else { continue };
            let name = dir_entry.file_name().to_string_lossy().into_owned();
            // `file_type` on Linux comes from readdir's d_type and does not issue
            // a stat for the common case, which is the whole point of this method.
            let kind = match dir_entry.file_type() {
                Ok(ft) if ft.is_dir() => EntryKind::Dir,
                Ok(ft) if ft.is_file() => EntryKind::File,
                Ok(_) => EntryKind::Symlink,
                Err(_) => continue,
            };
            out.push(Entry {
                path: dir_entry.path(),
                name,
                kind,
                size: 0,
                modified_ms: None,
            });
        }
        Ok(out)
    }

    fn stat(&self, path: &Path) -> Result<Entry> {
        let meta = fs::metadata(path).map_err(|e| VfsError::from_io(path, e))?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let kind = if meta.is_dir() {
            EntryKind::Dir
        } else if meta.is_file() {
            EntryKind::File
        } else {
            EntryKind::Other
        };
        Ok(Entry {
            name,
            path: path.to_path_buf(),
            kind,
            size: if kind == EntryKind::Dir { 0 } else { meta.len() },
            modified_ms: modified_ms(&meta),
        })
    }

    fn read_at(&self, path: &Path, offset: u64, len: usize) -> Result<Vec<u8>> {
        let mut file = File::open(path).map_err(|e| VfsError::from_io(path, e))?;
        if offset > 0 {
            file.seek(SeekFrom::Start(offset))
                .map_err(|e| VfsError::from_io(path, e))?;
        }
        let mut buf = vec![0u8; len];
        let mut filled = 0usize;
        while filled < len {
            match file.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(VfsError::from_io(path, e)),
            }
        }
        buf.truncate(filled);
        Ok(buf)
    }
}

/// Filesystem type for a mounted volume, read from `/proc/mounts`.
///
/// Android's `/storage/XXXX-XXXX` path is always a FUSE/sdcardfs view, so we look
/// for the volume id in the mount table and report the *underlying* filesystem
/// (e.g. `ntfs`) instead of the FUSE shim. Falls back to the longest mount-point
/// prefix, which is what `df` does.
pub fn mount_fs_type(path: &str) -> Option<String> {
    let table = fs::read_to_string("/proc/mounts").ok()?;
    let id = Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut by_id: Option<String> = None;
    let mut by_prefix: Option<(usize, String)> = None;

    for line in table.lines() {
        let mut fields = line.split_whitespace();
        let (Some(source), Some(mount_point), Some(fs_type)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };

        // Only volume-id-shaped tokens (e.g. 3410D3CE10D394E8) are safe to
        // substring-match; a short id like "0" would hit unrelated mounts.
        if id.len() >= 8 && (source.contains(&id) || mount_point.contains(&id)) {
            if fs_type != "fuse" && fs_type != "sdcardfs" {
                return Some(fs_type.to_string());
            }
            by_id.get_or_insert_with(|| fs_type.to_string());
        }

        if path == mount_point || path.starts_with(&format!("{mount_point}/")) {
            let len = mount_point.len();
            if by_prefix.as_ref().map(|(l, _)| len > *l).unwrap_or(true) {
                by_prefix = Some((len, fs_type.to_string()));
            }
        }
    }

    by_id.or_else(|| by_prefix.map(|(_, t)| t))
}

/// True when the real block-device mount that holds `path` is mounted `ro`.
///
/// `Os.access(W_OK)` cannot answer this on this TV: `/storage/XXXX` is a FUSE /`
/// sdcardfs view that always reports itself writable, while the ntfs mount under
/// it is `ro` and every write fails with EACCES. So the answer comes from the
/// options field of the underlying (non-FUSE) mount, exactly like the type above.
pub fn mount_is_read_only(path: &str) -> bool {
    let Ok(table) = fs::read_to_string("/proc/mounts") else {
        return false;
    };
    let id = Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut by_id: Option<bool> = None;
    let mut by_prefix: Option<(usize, bool)> = None;

    for line in table.lines() {
        let mut fields = line.split_whitespace();
        let (Some(source), Some(mount_point), Some(fs_type), Some(options)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        // FUSE/sdcardfs/tmpfs shims always say rw; only the real filesystem counts.
        if matches!(fs_type, "fuse" | "sdcardfs" | "tmpfs" | "devpts" | "proc") {
            continue;
        }
        let read_only = options.split(',').any(|option| option == "ro");

        if id.len() >= 8 && (source.contains(&id) || mount_point.contains(&id)) {
            by_id.get_or_insert(read_only);
        }

        if path == mount_point || path.starts_with(&format!("{mount_point}/")) {
            let len = mount_point.len();
            if by_prefix.as_ref().map(|(l, _)| len > *l).unwrap_or(true) {
                by_prefix = Some((len, read_only));
            }
        }
    }

    by_id.or(by_prefix.map(|(_, read_only)| read_only)).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_are_stable() {
        assert_eq!(VfsError::NotFound("/x".into()).code(), "not_found");
        assert_eq!(VfsError::PermissionDenied("/x".into()).code(), "permission_denied");
        assert_eq!(VfsError::Unsupported("exfat write").code(), "unsupported");
    }

    #[test]
    fn reads_a_slice_of_a_real_file() {
        let dir = std::env::temp_dir().join("vaultline-vfs-test");
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("slice.bin");
        fs::write(&file, b"0123456789").unwrap();
        let fs_ = OsFs;
        let got = fs_.read_at(&file, 3, 4).unwrap();
        assert_eq!(got, b"3456");
        let _ = fs::remove_file(&file);
    }

    #[test]
    fn missing_path_is_typed_not_panicking() {
        let fs_ = OsFs;
        let err = fs_.list(Path::new("/definitely/not/here")).unwrap_err();
        assert!(matches!(err, VfsError::NotFound(_)));
    }
}
