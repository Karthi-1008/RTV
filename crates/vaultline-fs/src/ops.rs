//! File operations: copy planning, chunked copy, delete batches, rename.
//!
//! Every call is self-contained and bounded, which is what the FFI contract
//! asks for (no global state, no locks held across calls, Rust never calls
//! back into Kotlin). Progress and cancel therefore live in the shell:
//!
//!  * `plan_copy` walks the sources once and returns every directory and file
//!    with its final, collision-free destination.
//!  * `copy_chunk` copies at most `max_bytes` of one file and says whether the
//!    file is finished. The shell loops, updates its progress bar and can stop
//!    between any two chunks. Offsets make a stopped copy resumable.
//!  * `delete_batch` removes at most `budget` entries below a path and says
//!    whether the path is gone, so a 10k-file folder never blocks for minutes
//!    without a chance to cancel.
//!
//! Nothing here overwrites: a name that already exists gets ` (1)`, ` (2)`…
//! Symlinks are never followed (they are skipped when copying and unlinked,
//! not traversed, when deleting), so a link cannot lead a delete or a copy
//! out of the selected tree.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// More than this many entries in one paste is refused; the shell asks for
/// smaller groups. Keeps the plan JSON (and its parse on the JVM) bounded.
pub const MAX_PLAN_ITEMS: usize = 50_000;
pub const MAX_DEPTH: usize = 64;
pub const MAX_CHUNK_BYTES: usize = 8 * 1024 * 1024;
const IO_BUFFER: usize = 1024 * 1024;

// Linux errno values. `ErrorKind::ReadOnlyFilesystem` is newer than this
// workspace's rust-version, so the raw codes are matched instead.
const EROFS: i32 = 30;
const ENOSPC: i32 = 28;
const EXDEV: i32 = 18;
const ENOTEMPTY: i32 = 39;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpsErrorKind {
    NotFound,
    PermissionDenied,
    NotADirectory,
    ReadOnly,
    NoSpace,
    Exists,
    CrossDevice,
    IntoSelf,
    TooMany,
    TooDeep,
    Io,
}

#[derive(Debug)]
pub struct OpsError {
    pub kind: OpsErrorKind,
    pub message: String,
}

impl OpsError {
    fn new(kind: OpsErrorKind, message: impl Into<String>) -> Self {
        OpsError {
            kind,
            message: message.into(),
        }
    }

    /// Stable machine-readable code. Part of the FFI contract (version 2).
    pub fn code(&self) -> &'static str {
        match self.kind {
            OpsErrorKind::NotFound => "not_found",
            OpsErrorKind::PermissionDenied => "permission_denied",
            OpsErrorKind::NotADirectory => "not_a_directory",
            OpsErrorKind::ReadOnly => "read_only",
            OpsErrorKind::NoSpace => "no_space",
            OpsErrorKind::Exists => "exists",
            OpsErrorKind::CrossDevice => "cross_device",
            OpsErrorKind::IntoSelf => "into_self",
            OpsErrorKind::TooMany => "too_many",
            OpsErrorKind::TooDeep => "too_deep",
            OpsErrorKind::Io => "io",
        }
    }
}

impl std::fmt::Display for OpsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for OpsError {}

pub type Result<T> = std::result::Result<T, OpsError>;

fn map_io(path: &Path, err: io::Error) -> OpsError {
    let shown = path.display();
    match err.raw_os_error() {
        Some(EROFS) => {
            return OpsError::new(
                OpsErrorKind::ReadOnly,
                format!("{shown} is on a read-only drive"),
            )
        }
        Some(ENOSPC) => {
            return OpsError::new(OpsErrorKind::NoSpace, format!("No space left for {shown}"))
        }
        Some(EXDEV) => {
            return OpsError::new(
                OpsErrorKind::CrossDevice,
                format!("{shown} is on a different drive"),
            )
        }
        _ => {}
    }
    match err.kind() {
        io::ErrorKind::NotFound => {
            OpsError::new(OpsErrorKind::NotFound, format!("{shown} does not exist"))
        }
        io::ErrorKind::PermissionDenied => OpsError::new(
            OpsErrorKind::PermissionDenied,
            format!("No permission to change {shown}"),
        ),
        io::ErrorKind::AlreadyExists => OpsError::new(
            OpsErrorKind::Exists,
            format!("{shown} already exists"),
        ),
        _ => OpsError::new(OpsErrorKind::Io, format!("{shown}: {err}")),
    }
}

#[derive(Debug, Clone)]
pub struct PlanItem {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    /// True for the entries the user actually selected (not their children).
    pub top: bool,
}

#[derive(Debug, Default)]
pub struct CopyPlan {
    pub items: Vec<PlanItem>,
    pub total_bytes: u64,
    pub files: usize,
    pub dirs: usize,
    /// Symlinks, sockets and unreadable entries that were left out.
    pub skipped: usize,
}

fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 && name.len() - dot <= 9 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    }
}

/// `name`, or `name (1)`, `name (2)`… — never an existing path.
fn unique_dest(dest_dir: &Path, name: &str, taken: &HashSet<PathBuf>) -> Result<PathBuf> {
    let first = dest_dir.join(name);
    if !taken.contains(&first) && fs::symlink_metadata(&first).is_err() {
        return Ok(first);
    }
    let (stem, ext) = split_name(name);
    for n in 1..=9999u32 {
        let candidate = dest_dir.join(format!("{stem} ({n}){ext}"));
        if !taken.contains(&candidate) && fs::symlink_metadata(&candidate).is_err() {
            return Ok(candidate);
        }
    }
    Err(OpsError::new(
        OpsErrorKind::Exists,
        format!("Too many copies of {name} already exist here"),
    ))
}

/// Plans a copy of `sources` into `dest_dir`. With `shallow` the folders are
/// not walked: the plan only holds the selected entries and their destination
/// names, which is all a same-drive move (rename) needs.
pub fn plan_copy(sources: &[PathBuf], dest_dir: &Path, shallow: bool) -> Result<CopyPlan> {
    let dest_meta = fs::metadata(dest_dir).map_err(|e| map_io(dest_dir, e))?;
    if !dest_meta.is_dir() {
        return Err(OpsError::new(
            OpsErrorKind::NotADirectory,
            format!("{} is not a folder", dest_dir.display()),
        ));
    }
    let dest_canon = fs::canonicalize(dest_dir).unwrap_or_else(|_| dest_dir.to_path_buf());

    let mut plan = CopyPlan::default();
    let mut taken: HashSet<PathBuf> = HashSet::new();

    for src in sources {
        let meta = fs::symlink_metadata(src).map_err(|e| map_io(src, e))?;
        let Some(name) = src.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            return Err(OpsError::new(
                OpsErrorKind::Io,
                format!("{} has no name", src.display()),
            ));
        };
        if meta.is_dir() {
            let src_canon = fs::canonicalize(src).unwrap_or_else(|_| src.clone());
            // Path::starts_with compares whole components, so /a/bc is not
            // "inside" /a/b.
            if dest_canon.starts_with(&src_canon) {
                return Err(OpsError::new(
                    OpsErrorKind::IntoSelf,
                    format!("{name} cannot be pasted into itself"),
                ));
            }
        }
        let dst = unique_dest(dest_dir, &name, &taken)?;
        taken.insert(dst.clone());
        walk(src, &dst, &meta, true, 0, shallow, &mut plan)?;
    }
    Ok(plan)
}

fn walk(
    src: &Path,
    dst: &Path,
    meta: &fs::Metadata,
    top: bool,
    depth: usize,
    shallow: bool,
    plan: &mut CopyPlan,
) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err(OpsError::new(
            OpsErrorKind::TooDeep,
            format!("{} is nested too deeply", src.display()),
        ));
    }
    if plan.items.len() >= MAX_PLAN_ITEMS {
        return Err(OpsError::new(
            OpsErrorKind::TooMany,
            "That selection holds too many files for one paste",
        ));
    }

    let kind = meta.file_type();
    if kind.is_symlink() {
        plan.skipped += 1;
        return Ok(());
    }
    if kind.is_dir() {
        plan.items.push(PlanItem {
            src: src.to_path_buf(),
            dst: dst.to_path_buf(),
            is_dir: true,
            size: 0,
            top,
        });
        plan.dirs += 1;
        if shallow {
            return Ok(());
        }
        let read_dir = fs::read_dir(src).map_err(|e| map_io(src, e))?;
        let mut children: Vec<fs::DirEntry> = read_dir.filter_map(|e| e.ok()).collect();
        children.sort_by_key(|entry| entry.file_name());
        for child in children {
            // DirEntry::metadata does not follow symlinks, as wanted here.
            let Ok(child_meta) = child.metadata() else {
                plan.skipped += 1;
                continue;
            };
            walk(
                &child.path(),
                &dst.join(child.file_name()),
                &child_meta,
                false,
                depth + 1,
                shallow,
                plan,
            )?;
        }
    } else if kind.is_file() {
        plan.items.push(PlanItem {
            src: src.to_path_buf(),
            dst: dst.to_path_buf(),
            is_dir: false,
            size: meta.len(),
            top,
        });
        plan.files += 1;
        plan.total_bytes = plan.total_bytes.saturating_add(meta.len());
    } else {
        plan.skipped += 1;
    }
    Ok(())
}

pub fn make_dir(path: &Path) -> Result<()> {
    fs::create_dir(path).map_err(|e| map_io(path, e))
}

pub fn rename_path(src: &Path, dst: &Path) -> Result<()> {
    if fs::symlink_metadata(dst).is_ok() {
        return Err(OpsError::new(
            OpsErrorKind::Exists,
            format!("{} already exists", dst.display()),
        ));
    }
    fs::rename(src, dst).map_err(|e| map_io(dst, e))
}

#[derive(Debug, Clone, Copy)]
pub struct ChunkResult {
    pub copied: u64,
    pub done: bool,
}

/// Copies up to `max_bytes` of `src` starting at `offset`. At offset 0 the
/// destination is created and must not exist (`create_new`), so a copy can
/// never overwrite anything. `sync` flushes the finished file to the device,
/// which is what makes a removable drive safe to pull afterwards.
pub fn copy_chunk(
    src: &Path,
    dst: &Path,
    offset: u64,
    max_bytes: usize,
    sync: bool,
) -> Result<ChunkResult> {
    let budget = max_bytes.clamp(64 * 1024, MAX_CHUNK_BYTES);
    let mut input = File::open(src).map_err(|e| map_io(src, e))?;
    let source_len = input.metadata().map(|m| m.len()).ok();
    if offset > 0 {
        input
            .seek(SeekFrom::Start(offset))
            .map_err(|e| map_io(src, e))?;
    }

    let mut output = if offset == 0 {
        OpenOptions::new().write(true).create_new(true).open(dst)
    } else {
        OpenOptions::new().write(true).open(dst)
    }
    .map_err(|e| map_io(dst, e))?;
    if offset > 0 {
        output
            .seek(SeekFrom::Start(offset))
            .map_err(|e| map_io(dst, e))?;
    }

    let mut buffer = vec![0u8; IO_BUFFER.min(budget)];
    let mut copied: u64 = 0;
    let mut reached_end = false;
    while (copied as usize) < budget {
        let want = buffer.len().min(budget - copied as usize);
        let read = match input.read(&mut buffer[..want]) {
            Ok(0) => {
                reached_end = true;
                break;
            }
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(map_io(src, e)),
        };
        output
            .write_all(&buffer[..read])
            .map_err(|e| map_io(dst, e))?;
        copied += read as u64;
    }
    if !reached_end {
        if let Some(len) = source_len {
            reached_end = offset + copied >= len;
        }
    }

    if reached_end {
        if sync {
            output.sync_data().map_err(|e| map_io(dst, e))?;
        }
        if let Ok(modified) = fs::metadata(src).and_then(|m| m.modified()) {
            // FAT/NTFS accept this; a refusal is not worth failing the copy.
            let _ = output.set_modified(modified);
        }
    }
    Ok(ChunkResult {
        copied,
        done: reached_end,
    })
}

#[derive(Debug, Clone, Copy)]
pub struct DeleteBatch {
    pub removed: usize,
    pub done: bool,
}

/// Removes up to `budget` entries at or below `path`. Call again until `done`.
pub fn delete_batch(path: &Path, budget: usize) -> Result<DeleteBatch> {
    // Volume roots (/storage/XXXX-XXXX) have three components. Refuse anything
    // that short; the shell also refuses to offer it.
    if path.components().count() < 3 {
        return Err(OpsError::new(
            OpsErrorKind::PermissionDenied,
            "Refusing to delete a storage root",
        ));
    }
    let start = budget.clamp(1, 5_000);
    let mut left = start;
    let gone = remove_step(path, &mut left, 0)?;
    Ok(DeleteBatch {
        removed: start - left,
        done: gone,
    })
}

fn remove_step(path: &Path, left: &mut usize, depth: usize) -> Result<bool> {
    if depth > 512 {
        return Err(OpsError::new(
            OpsErrorKind::TooDeep,
            format!("{} is nested too deeply", path.display()),
        ));
    }
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(e) => return Err(map_io(path, e)),
    };

    if !meta.file_type().is_dir() {
        if *left == 0 {
            return Ok(false);
        }
        fs::remove_file(path).map_err(|e| map_io(path, e))?;
        *left -= 1;
        return Ok(true);
    }

    let read_dir = fs::read_dir(path).map_err(|e| map_io(path, e))?;
    for entry in read_dir {
        if *left == 0 {
            return Ok(false);
        }
        let Ok(entry) = entry else { continue };
        if !remove_step(&entry.path(), left, depth + 1)? {
            return Ok(false);
        }
    }
    if *left == 0 {
        return Ok(false);
    }
    match fs::remove_dir(path) {
        Ok(()) => {
            *left -= 1;
            Ok(true)
        }
        // An entry was skipped while the directory was being read; the next
        // batch picks it up.
        Err(e) if e.raw_os_error() == Some(ENOTEMPTY) => Ok(false),
        Err(e) => Err(map_io(path, e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!("vaultline-ops-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn names_never_collide() {
        let dir = scratch("names");
        fs::write(dir.join("a.txt"), b"x").unwrap();
        let taken = HashSet::new();
        let got = unique_dest(&dir, "a.txt", &taken).unwrap();
        assert_eq!(got.file_name().unwrap(), "a (1).txt");
    }

    #[test]
    fn copies_a_tree_in_chunks_and_deletes_it() {
        let root = scratch("tree");
        let src = root.join("src");
        fs::create_dir_all(src.join("inner")).unwrap();
        fs::write(src.join("inner").join("big.bin"), vec![7u8; 300_000]).unwrap();
        fs::write(src.join("small.txt"), b"hello").unwrap();
        let dest = root.join("dest");
        fs::create_dir_all(&dest).unwrap();

        let plan = plan_copy(&[src.clone()], &dest, false).unwrap();
        assert_eq!(plan.files, 2);
        assert_eq!(plan.dirs, 2);
        assert_eq!(plan.total_bytes, 300_005);

        for item in &plan.items {
            if item.is_dir {
                make_dir(&item.dst).unwrap();
            } else {
                let mut offset = 0;
                loop {
                    let r = copy_chunk(&item.src, &item.dst, offset, 100_000, false).unwrap();
                    offset += r.copied;
                    if r.done {
                        break;
                    }
                }
                assert_eq!(fs::metadata(&item.dst).unwrap().len(), item.size);
            }
        }

        let copy = dest.join("src");
        loop {
            let batch = delete_batch(&copy, 2).unwrap();
            if batch.done {
                break;
            }
            assert!(batch.removed > 0);
        }
        assert!(!copy.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_cannot_go_into_itself() {
        let root = scratch("self");
        let src = root.join("a");
        fs::create_dir_all(src.join("b")).unwrap();
        let err = plan_copy(&[src.clone()], &src.join("b"), false).unwrap_err();
        assert_eq!(err.code(), "into_self");
        let _ = fs::remove_dir_all(&root);
    }
}
