//! Operating-system operations of the Pager.
//!
//! Every file operation the Pager performs goes through this module, so tests can inject failures (disk full,
//! I/O errors, out of memory), kill the process at a chosen point, or record the operations to simulate a power
//! cut (see `faults`, compiled only for tests).

use std::fs::{self, File};
use std::io;
use std::path::Path;

use memmap2::{Mmap, MmapMut, MmapOptions};

#[cfg(any(test, feature = "test-hooks"))]
pub(crate) use faults::hooks;

/// The operations tests can target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Op {
    CreateFile,
    Write,
    Reserve,
    Sync,
    Rename,
    Remove,
    SyncDir,
    Alloc,
    Map,
    Lock,
    /// Registering a snapshot (module 2), which can run out of memory.
    Snapshot,
    /// Reading a journal file (module 3).
    Read,
    /// Creating, growing or removing the files and the folder of the temporary area (module 3).
    Temp,
    /// Starting the thread that writes the journal (E13 of the grouped journal PRD).
    Thread,
    /// The direct write that checks a new journal file takes them (E6).
    Probe,
    /// Reading random bytes from the operating system's generator (P20 of the table design).
    Random,
    /// Creating the folder or a file of the sort that creates an index (IX2 of the secondary indexes PRD).
    SortCreate,
    /// Writing a file of the sort.
    SortWrite,
    /// Opening or reading a file of the sort.
    SortRead,
    /// Removing the folder of the sort, when there is one.
    SortRemove,
}

#[inline]
pub(crate) fn before(op: Op, path: &Path) -> io::Result<()> {
    #[cfg(any(test, feature = "test-hooks"))]
    {
        hooks::before(op, path)
    }
    #[cfg(not(any(test, feature = "test-hooks")))]
    {
        let _ = (op, path);
        Ok(())
    }
}

/// Creates `path`, failing if it already exists, opened for reading and writing.
pub(crate) fn create_new(path: &Path) -> io::Result<File> {
    before(Op::CreateFile, path)?;
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create_new(true);
    // While the store is prepared, nobody else may delete the file (see `is_sharing_violation`), and the
    // handle itself can rename it (see `rename_open_no_replace`).
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const GENERIC_READ: u32 = 0x8000_0000;
        const GENERIC_WRITE: u32 = 0x4000_0000;
        const DELETE: u32 = 0x0001_0000;
        const FILE_SHARE_READ_WRITE: u32 = 0x1 | 0x2;
        options.access_mode(GENERIC_READ | GENERIC_WRITE | DELETE);
        options.share_mode(FILE_SHARE_READ_WRITE);
    }
    let file = options.open(path)?;
    #[cfg(any(test, feature = "test-hooks"))]
    hooks::record(faults::Recorded::Create(path.to_path_buf()));
    Ok(file)
}

/// Whether `error` means another handle keeps the file from being opened or deleted (Windows only).
pub(crate) fn is_sharing_violation(error: &io::Error) -> bool {
    cfg!(windows) && error.raw_os_error() == Some(32) // ERROR_SHARING_VIOLATION
}

/// Identity of an open file, to avoid deleting a file another opener put under the same name.
pub(crate) struct FileIdentity(#[cfg_attr(not(unix), allow(dead_code))] Option<(u64, u64)>);

impl FileIdentity {
    pub(crate) fn of(file: &File) -> FileIdentity {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            FileIdentity(file.metadata().ok().map(|m| (m.dev(), m.ino())))
        }
        #[cfg(not(unix))]
        {
            let _ = file;
            FileIdentity(None)
        }
    }

    /// Whether `path` is this file. Always true on Windows, where another opener's file cannot replace this
    /// one while it is open (it is opened without delete sharing).
    pub(crate) fn is_at(&self, path: &Path) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let at_path = fs::metadata(path).ok().map(|m| (m.dev(), m.ino()));
            at_path.is_some() && at_path == self.0
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            true
        }
    }

    /// Removes `path` if it is still this file.
    pub(crate) fn remove_if_same(&self, path: &Path) {
        if self.is_at(path) {
            let _ = remove(path);
        }
    }
}

/// Why a file could not be opened and locked.
#[derive(Debug)]
pub(crate) enum LockError {
    /// Another opener, in this process or another one, holds the lock.
    InUse,
    /// The file could not be opened, created or locked.
    Io(io::Error),
}

/// A file opened and exclusively locked for a store (D6, P9). The lock lasts until the value is dropped.
///
/// On Unix the lock is a POSIX record lock (`fcntl F_SETLK`). Unlike `flock`, it belongs to the process and is
/// not inherited by child processes, so a child created while the store is open never keeps it locked. POSIX
/// locks do not conflict inside one process, and closing *any* descriptor of the file drops the process's lock,
/// so a table of the files this process has locked (by device and inode) detects a second open in the same
/// process before a second descriptor exists, and every descriptor of a locked file is closed only under the
/// table's mutex, by the holder. On Windows the lock is `LockFileEx` on the handle, which handles are never
/// inherited by child processes and which already conflicts inside one process.
pub(crate) struct LockedFile {
    file: Option<File>,
    #[cfg(unix)]
    id: (u64, u64),
}

impl std::ops::Deref for LockedFile {
    type Target = File;
    fn deref(&self) -> &File {
        self.file.as_ref().expect("the file is only taken on drop")
    }
}

#[cfg(unix)]
mod lock_table {
    use std::collections::HashMap;
    use std::fs::File;
    use std::sync::{Mutex, MutexGuard};

    /// Files this process has locked, by device and inode, with descriptors of them opened by mistake (a path
    /// that changed between the check and the open), which are closed only when the holder closes its own.
    pub(super) type Table = Option<HashMap<(u64, u64), Vec<File>>>;

    static LOCKED: Mutex<Table> = Mutex::new(None);

    pub(super) fn table() -> MutexGuard<'static, Table> {
        LOCKED
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(unix)]
fn identity(meta: &fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

/// Opens the existing file at `path` for reading and writing and locks it.
pub(crate) fn open_locked(path: &Path) -> Result<LockedFile, LockError> {
    #[cfg(unix)]
    {
        let mut guard = lock_table::table();
        let table = guard.get_or_insert_with(Default::default);
        if let Ok(meta) = fs::metadata(path)
            && table.contains_key(&identity(&meta))
        {
            return Err(LockError::InUse);
        }
        let file = open_rw(path).map_err(LockError::Io)?;
        let id = identity(&file.metadata().map_err(LockError::Io)?);
        if let Some(extra) = table.get_mut(&id) {
            // The path now leads to a file this process holds: closing this descriptor would drop that lock.
            extra.push(file);
            return Err(LockError::InUse);
        }
        posix_lock(&file)?;
        table.insert(id, Vec::new());
        Ok(LockedFile {
            file: Some(file),
            id,
        })
    }
    #[cfg(not(unix))]
    {
        let file = open_rw(path).map_err(LockError::Io)?;
        handle_lock(&file)?;
        Ok(LockedFile { file: Some(file) })
    }
}

/// Creates the file at `path` (see [`create_new`]) and locks it.
pub(crate) fn create_locked(path: &Path) -> Result<LockedFile, LockError> {
    #[cfg(unix)]
    {
        let mut guard = lock_table::table();
        let table = guard.get_or_insert_with(Default::default);
        let file = create_new(path).map_err(LockError::Io)?;
        let locked = file
            .metadata()
            .map_err(LockError::Io)
            .and_then(|meta| posix_lock(&file).map(|()| identity(&meta)));
        match locked {
            Ok(id) => {
                table.insert(id, Vec::new());
                Ok(LockedFile {
                    file: Some(file),
                    id,
                })
            }
            Err(error) => {
                drop(file);
                discard_created(path, &error);
                Err(error)
            }
        }
    }
    #[cfg(not(unix))]
    {
        let file = create_new(path).map_err(LockError::Io)?;
        match handle_lock(&file) {
            Ok(()) => Ok(LockedFile { file: Some(file) }),
            Err(error) => {
                drop(file);
                discard_created(path, &error);
                Err(error)
            }
        }
    }
}

/// An injected fault of the lock step (tests only): `WouldBlock` stands for another opener holding the lock.
fn lock_fault(error: io::Error) -> LockError {
    if error.kind() == io::ErrorKind::WouldBlock {
        LockError::InUse
    } else {
        LockError::Io(error)
    }
}

/// Removes a file [`create_locked`] just created but could not lock. When another opener holds it (it took it
/// for a leftover in the instant before the lock), that opener removes it.
fn discard_created(path: &Path, error: &LockError) {
    if matches!(error, LockError::Io(_)) {
        let _ = remove(path);
    }
}

#[cfg(unix)]
fn posix_lock(file: &File) -> Result<(), LockError> {
    use rustix::fs::{FlockOperation, fcntl_lock};
    before(Op::Lock, Path::new("")).map_err(lock_fault)?;
    match fcntl_lock(file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(()),
        Err(e) if e == rustix::io::Errno::AGAIN || e == rustix::io::Errno::ACCESS => {
            Err(LockError::InUse)
        }
        Err(e) => Err(LockError::Io(e.into())),
    }
}

#[cfg(not(unix))]
fn handle_lock(file: &File) -> Result<(), LockError> {
    before(Op::Lock, Path::new("")).map_err(lock_fault)?;
    match file.try_lock() {
        Ok(()) => Ok(()),
        Err(fs::TryLockError::WouldBlock) => Err(LockError::InUse),
        Err(fs::TryLockError::Error(e)) => Err(LockError::Io(e)),
    }
}

impl Drop for LockedFile {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            let mut guard = lock_table::table();
            // Closing the descriptor releases the POSIX lock; it happens under the table's mutex so no other
            // opener of this process can lock the file in between and then lose that lock to this close.
            drop(self.file.take());
            if let Some(table) = guard.as_mut() {
                table.remove(&self.id);
            }
        }
        #[cfg(not(unix))]
        drop(self.file.take());
    }
}

/// Opens an existing file for reading and writing.
pub(crate) fn open_rw(path: &Path) -> io::Result<File> {
    fs::OpenOptions::new().read(true).write(true).open(path)
}

/// Writes all of `buf` at `offset`.
pub(crate) fn write_at(file: &File, path: &Path, offset: u64, buf: &[u8]) -> io::Result<()> {
    before(Op::Write, path)?;
    #[cfg(unix)]
    std::os::unix::fs::FileExt::write_all_at(file, buf, offset)?;
    #[cfg(windows)]
    {
        let mut done = 0;
        while done < buf.len() {
            let n = std::os::windows::fs::FileExt::seek_write(
                file,
                &buf[done..],
                offset + done as u64,
            )?;
            if n == 0 {
                return Err(io::Error::from(io::ErrorKind::WriteZero));
            }
            done += n;
        }
    }
    #[cfg(any(test, feature = "test-hooks"))]
    hooks::record(faults::Recorded::Write(
        path.to_path_buf(),
        offset,
        buf.to_vec(),
    ));
    Ok(())
}

/// Reads up to `buf.len()` bytes from the start of the file; returns how many were read.
pub(crate) fn read_start(file: &File, buf: &mut [u8]) -> io::Result<usize> {
    read_from(file, buf, 0)
}

/// Reads up to `buf.len()` bytes from `offset` of a journal file; returns how many were read (fewer at its end).
pub(crate) fn read_at(file: &File, path: &Path, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
    before(Op::Read, path)?;
    read_from(file, buf, offset)
}

fn read_from(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
    let mut done = 0;
    while done < buf.len() {
        let at = offset + done as u64;
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(file, &mut buf[done..], at)?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_read(file, &mut buf[done..], at)?;
        if n == 0 {
            break;
        }
        done += n;
    }
    Ok(done)
}

/// Opens an existing journal file for reading.
pub(crate) fn open_read(path: &Path) -> io::Result<File> {
    before(Op::Read, path)?;
    File::open(path)
}

/// Creates the folder of the temporary area.
pub(crate) fn create_temp_dir(path: &Path) -> io::Result<()> {
    before(Op::Temp, path)?;
    fs::create_dir(path)
}

/// Creates a file of the temporary area with `len` bytes reserved on disk and maps it for reading and writing.
/// Its operations are not recorded: the temporary area never takes part in recovery.
pub(crate) fn create_temp_file(path: &Path, len: u64) -> io::Result<(File, MmapMut)> {
    before(Op::Temp, path)?;
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create_new(true);
    // Windows then keeps the file's pages in memory while it has memory to spare, instead of writing them out: the
    // temporary area is never read back from disk after a restart.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_TEMPORARY;
        options.attributes(FILE_ATTRIBUTE_TEMPORARY);
    }
    let file = options.open(path)?;
    let mapped = (|| {
        reserve_space(&file, 0, len)?;
        let len = usize::try_from(len).map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
        // SAFETY: the file was just created by this process inside the store's folder, which the store's lock
        // (D6, P9) keeps other Krummi instances out of; the temporary area writes and reads it only through this
        // mapping, under the rules of `crate::temp`. Another program modifying it is outside the scope of the PRD
        // (P16).
        unsafe { MmapOptions::new().len(len).map_mut(&file) }
    })();
    match mapped {
        Ok(map) => Ok((file, map)),
        Err(e) => {
            let _ = fs::remove_file(path);
            Err(e)
        }
    }
}

/// Removes a file of the temporary area once its mapping is gone, as best effort: a released chunk cannot report a
/// failure, so this is no fault point, and a file left behind goes with the folder at close or at the next open
/// (J7). Not recorded, like the rest of the temporary area.
pub(crate) fn remove_temp_file(path: &Path) {
    let _ = fs::remove_file(path);
}

/// Removes the folder of the temporary area with everything in it; a missing folder is not an error.
pub(crate) fn remove_temp_dir(path: &Path) -> io::Result<()> {
    before(Op::Temp, path)?;
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Creates the folder of the sort that creates an index (IX2 of the secondary indexes PRD).
pub(crate) fn create_sort_dir(path: &Path) -> io::Result<()> {
    before(Op::SortCreate, path)?;
    fs::create_dir(path)
}

/// Creates a file of the sort for writing. Like the temporary area's, its operations are not recorded: the sort's
/// files never take part in recovery.
pub(crate) fn create_sort_file(path: &Path) -> io::Result<File> {
    before(Op::SortCreate, path)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    // Windows then keeps the file's pages in memory while it has memory to spare, as for the temporary area.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_TEMPORARY;
        options.attributes(FILE_ATTRIBUTE_TEMPORARY);
    }
    options.open(path)
}

/// Appends `bytes` to a file of the sort.
pub(crate) fn write_sort(file: &mut File, path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    before(Op::SortWrite, path)?;
    file.write_all(bytes)
}

/// Opens a file of the sort for reading.
pub(crate) fn open_sort(path: &Path) -> io::Result<File> {
    before(Op::SortRead, path)?;
    File::open(path)
}

/// Reads the next bytes of a file of the sort into `buf`: as many as fit, fewer only at its end.
pub(crate) fn read_sort(file: &mut File, path: &Path, buf: &mut [u8]) -> io::Result<usize> {
    use std::io::Read;
    before(Op::SortRead, path)?;
    let mut filled = 0;
    while filled < buf.len() {
        match file.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// Removes the folder of the sorts when it holds no file: one that still holds another sort's files stays.
pub(crate) fn remove_empty_sort_dir(path: &Path) -> io::Result<()> {
    before(Op::SortRemove, path)?;
    fs::remove_dir(path)
}

/// Removes `path`, the folder of the sort with everything in it or one of its files, also when the folder is a file;
/// a missing one is not an error and is no fault point.
pub(crate) fn remove_sort(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    before(Op::SortRemove, path)?;
    let removed = if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    match removed {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Grows the file from `old_len` to `new_len` bytes, reserving the space on disk so that a lack of space shows
/// up here and not on a later write (P11). On failure the file keeps `old_len`.
pub(crate) fn reserve(file: &File, path: &Path, old_len: u64, new_len: u64) -> io::Result<()> {
    debug_assert!(new_len > old_len);
    before(Op::Reserve, path)?;
    let result = reserve_space(file, old_len, new_len);
    if result.is_err() {
        // Best effort: give the space back. The size the Pager uses does not depend on it (it keeps `old_len`).
        let _ = file.set_len(old_len);
    }
    result?;
    #[cfg(any(test, feature = "test-hooks"))]
    hooks::record(faults::Recorded::SetLen(path.to_path_buf(), new_len));
    Ok(())
}

#[cfg(target_os = "linux")]
fn reserve_space(file: &File, old_len: u64, new_len: u64) -> io::Result<()> {
    use rustix::fs::{FallocateFlags, fallocate};
    match fallocate(file, FallocateFlags::empty(), old_len, new_len - old_len) {
        Ok(()) => Ok(()),
        Err(e) if e == rustix::io::Errno::OPNOTSUPP || e == rustix::io::Errno::NOSYS => {
            write_zeros(file, old_len, new_len)
        }
        Err(e) => Err(e.into()),
    }
}

#[cfg(windows)]
fn reserve_space(file: &File, _old_len: u64, new_len: u64) -> io::Result<()> {
    // NTFS allocates the clusters of a non-sparse file when its end moves, and reports a lack of space here.
    file.set_len(new_len)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn reserve_space(file: &File, old_len: u64, new_len: u64) -> io::Result<()> {
    write_zeros(file, old_len, new_len)
}

#[cfg(not(windows))]
fn write_zeros(file: &File, old_len: u64, new_len: u64) -> io::Result<()> {
    const CHUNK: usize = 1 << 20;
    let zeros = vec![0u8; CHUNK];
    let mut offset = old_len;
    while offset < new_len {
        let n = CHUNK.min((new_len - offset) as usize);
        std::os::unix::fs::FileExt::write_all_at(file, &zeros[..n], offset)?;
        offset += n as u64;
    }
    Ok(())
}

/// Alignment, in memory and in the file, of what is written to a journal file opened for direct writes: a
/// multiple of every sector size in use.
pub(crate) const DIRECT_ALIGN: usize = 4096;

/// Creates the journal file `path` with its final size, `len` bytes, reserved on disk, so that writing into it
/// never changes its size and a lack of space shows up here (E7 of the grouped journal PRD). With `direct` it is
/// opened to write directly to the disk when the system allows it (E6); the result says whether it is. The caller
/// makes the creation and the size durable. On failure no file is left.
pub(crate) fn create_journal_file(path: &Path, len: u64, direct: bool) -> io::Result<(File, bool)> {
    before(Op::CreateFile, path)?;
    let direct = direct && cfg!(any(windows, target_os = "linux"));
    let (file, direct) = match open_journal(path, direct) {
        Ok(file) => (file, direct),
        // The file system does not take direct writes: the journal goes through the system's cache (E6).
        Err(e) if direct && e.kind() == io::ErrorKind::InvalidInput => {
            let _ = fs::remove_file(path);
            (open_journal(path, false)?, false)
        }
        Err(e) => return Err(e),
    };
    #[cfg(any(test, feature = "test-hooks"))]
    hooks::record(faults::Recorded::Create(path.to_path_buf()));
    // Until the file is ready, a failure or a panic removes it, so the next attempt can create it again.
    let mut created = RemoveOnDrop(Some(path));
    before(Op::Reserve, path).and_then(|()| reserve_space(&file, 0, len))?;
    #[cfg(any(test, feature = "test-hooks"))]
    hooks::record(faults::Recorded::SetLen(path.to_path_buf(), len));
    if !direct {
        created.0 = None;
        return Ok((file, false));
    }
    // Some file systems open a file for direct writes and then refuse the writes: one aligned write of zeros, which
    // changes nothing in the reserved file, tells.
    match probe_direct(&file, path) {
        Ok(()) => {
            created.0 = None;
            Ok((file, true))
        }
        Err(e) if e.kind() == io::ErrorKind::InvalidInput => {
            drop(file);
            drop(created);
            create_journal_file(path, len, false)
        }
        Err(e) => Err(e),
    }
}

/// Removes a file being created when dropped, unless its path was taken out.
struct RemoveOnDrop<'a>(Option<&'a Path>);

impl Drop for RemoveOnDrop<'_> {
    fn drop(&mut self) {
        if let Some(path) = self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

/// Writes one aligned block of zeros at the start of a new journal file opened for direct writes.
fn probe_direct(file: &File, path: &Path) -> io::Result<()> {
    before(Op::Probe, path)?;
    let zeros = AlignedBuf::zeroed(DIRECT_ALIGN)?;
    #[cfg(unix)]
    std::os::unix::fs::FileExt::write_all_at(file, &zeros, 0)?;
    #[cfg(windows)]
    {
        let n = std::os::windows::fs::FileExt::seek_write(file, &zeros, 0)?;
        if n != zeros.len() {
            return Err(io::Error::from(io::ErrorKind::WriteZero));
        }
    }
    Ok(())
}

/// Opens a new journal file for reading and writing, for direct writes when `direct`. Others can delete it while it
/// is open: the journal removes files whose last writes may still hold a handle.
fn open_journal(path: &Path, direct: bool) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_NO_BUFFERING, FILE_FLAG_WRITE_THROUGH, FILE_SHARE_DELETE, FILE_SHARE_READ,
            FILE_SHARE_WRITE,
        };
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE);
        if direct {
            options.custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH);
        }
    }
    #[cfg(target_os = "linux")]
    if direct {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags((OFlags::DIRECT | OFlags::DSYNC).bits() as i32);
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = direct;
    options.open(path)
}

/// Marks the end of a write to a journal file opened for direct writes, which reached the disk before it returned:
/// it counts as that write's flush (E6), so a test can make it fail and the power-cut simulation sees it.
pub(crate) fn written_through(path: &Path) -> io::Result<()> {
    before(Op::Sync, path)?;
    #[cfg(any(test, feature = "test-hooks"))]
    hooks::record(faults::Recorded::Sync(path.to_path_buf()));
    Ok(())
}

/// Memory aligned to [`DIRECT_ALIGN`], whose length is a multiple of it, for direct writes. Its length can change
/// within its capacity, so that one buffer is reused for records of different sizes (candidate 4 of the writes
/// diagnosis, performance plan); every byte of the capacity is initialized, zeroed or written.
pub(crate) struct AlignedBuf {
    ptr: std::ptr::NonNull<u8>,
    len: usize,
    capacity: usize,
}

// SAFETY: an `AlignedBuf` owns its memory exclusively, like a `Box<[u8]>`.
unsafe impl Send for AlignedBuf {}
// SAFETY: shared access only reads the memory, through `&[u8]`.
unsafe impl Sync for AlignedBuf {}

impl AlignedBuf {
    /// `len` zeroed bytes, rounded up to a multiple of [`DIRECT_ALIGN`], or the out-of-memory error.
    pub(crate) fn zeroed(len: usize) -> io::Result<AlignedBuf> {
        let out_of_memory = || io::Error::from(io::ErrorKind::OutOfMemory);
        let len = len
            .max(1)
            .checked_next_multiple_of(DIRECT_ALIGN)
            .ok_or_else(out_of_memory)?;
        let layout =
            std::alloc::Layout::from_size_align(len, DIRECT_ALIGN).map_err(|_| out_of_memory())?;
        // SAFETY: `layout` has a non-zero size.
        let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
        let ptr = std::ptr::NonNull::new(ptr).ok_or_else(out_of_memory)?;
        Ok(AlignedBuf {
            ptr,
            len,
            capacity: len,
        })
    }

    /// The bytes of `parts`, one after another, then zeros up to `len` rounded up to a multiple of
    /// [`DIRECT_ALIGN`], or the out-of-memory error. Only the bytes after the parts are zeroed: the commit builds its
    /// records and group writes this way, without zeroing what it then overwrites (O4 of the performance plan).
    ///
    /// # Panics
    ///
    /// If the parts are longer than `len`.
    pub(crate) fn from_parts(parts: &[&[u8]], len: usize) -> io::Result<AlignedBuf> {
        let out_of_memory = || io::Error::from(io::ErrorKind::OutOfMemory);
        let filled: usize = parts.iter().map(|part| part.len()).sum();
        assert!(filled <= len, "{filled} bytes of parts do not fit in {len}");
        let len = len
            .max(1)
            .checked_next_multiple_of(DIRECT_ALIGN)
            .ok_or_else(out_of_memory)?;
        let layout =
            std::alloc::Layout::from_size_align(len, DIRECT_ALIGN).map_err(|_| out_of_memory())?;
        // SAFETY: `layout` has a non-zero size.
        let ptr = unsafe { std::alloc::alloc(layout) };
        let ptr = std::ptr::NonNull::new(ptr).ok_or_else(out_of_memory)?;
        let mut at = 0;
        for part in parts {
            // SAFETY: `at + part.len() <= filled <= len`, so the bytes are inside the allocation, which nothing
            // else references yet and which does not overlap `part`.
            unsafe {
                std::ptr::copy_nonoverlapping(part.as_ptr(), ptr.as_ptr().add(at), part.len())
            };
            at += part.len();
        }
        // SAFETY: `at == filled <= len`: the rest of the allocation.
        unsafe { std::ptr::write_bytes(ptr.as_ptr().add(at), 0, len - at) };
        // Every byte is now written: by a part or by the zeros.
        Ok(AlignedBuf {
            ptr,
            len,
            capacity: len,
        })
    }

    /// Bytes the buffer can hold without allocating again.
    pub(crate) fn capacity(&self) -> usize {
        self.capacity
    }

    /// Sets the length to `len` rounded up to a multiple of [`DIRECT_ALIGN`]. The bytes it brings in keep what they
    /// held.
    ///
    /// # Panics
    ///
    /// If the rounded length is more than the capacity.
    pub(crate) fn set_len(&mut self, len: usize) {
        let len = len.max(1).next_multiple_of(DIRECT_ALIGN);
        assert!(
            len <= self.capacity,
            "{len} bytes do not fit in {}",
            self.capacity
        );
        self.len = len;
    }
}

impl std::ops::Deref for AlignedBuf {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: `ptr` points to `capacity` initialized bytes owned by `self`, zeroed or written by `from_parts`, and
        // `len <= capacity`.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl std::ops::DerefMut for AlignedBuf {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: as in `deref`, and `&mut self` makes this the only access.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for AlignedBuf {
    fn drop(&mut self) {
        let layout = std::alloc::Layout::from_size_align(self.capacity, DIRECT_ALIGN)
            .expect("the layout was valid when allocated");
        // SAFETY: `ptr` was allocated by `alloc_zeroed` or `alloc` with this same layout and is freed only here.
        unsafe { std::alloc::dealloc(self.ptr.as_ptr(), layout) };
    }
}

/// The point where starting the journal's thread can fail; only tests make it fail.
pub(crate) fn thread_point() -> io::Result<()> {
    before(Op::Thread, Path::new(""))
}

/// Flushes the file's data and size to the disk.
pub(crate) fn sync(file: &File, path: &Path) -> io::Result<()> {
    before(Op::Sync, path)?;
    #[cfg(any(test, feature = "test-hooks"))]
    let skipped = faults::syncs_skipped();
    #[cfg(not(any(test, feature = "test-hooks")))]
    let skipped = false;
    if !skipped {
        file.sync_all()?;
    }
    #[cfg(any(test, feature = "test-hooks"))]
    hooks::record(faults::Recorded::Sync(path.to_path_buf()));
    Ok(())
}

/// Renames the open file `file`, created at `from` by [`create_new`], to `to`, failing with `AlreadyExists`
/// instead of replacing `to`, and with `NotFound` when `from` is no longer `file` (another opener discarded it).
/// The file stays open, so its lock is never released. On Windows the rename goes through the handle and is
/// flushed before returning.
pub(crate) fn rename_open_no_replace(file: &File, from: &Path, to: &Path) -> io::Result<()> {
    before(Op::Rename, from)?;
    rename_open_impl(file, from, to)?;
    #[cfg(any(test, feature = "test-hooks"))]
    hooks::record(faults::Recorded::Rename(
        from.to_path_buf(),
        to.to_path_buf(),
    ));
    Ok(())
}

#[cfg(windows)]
fn rename_open_impl(file: &File, _from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{FileRenameInfo, SetFileInformationByHandle};
    // `from` is always this handle's file: nobody can delete it while it is open without delete sharing.
    let (buffer, size) = rename_info(to);
    // SAFETY: `buffer` holds a FILE_RENAME_INFO of `size` bytes built by `rename_info`, and the handle is valid
    // for the call, which reads at most `size` bytes from it.
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileRenameInfo,
            buffer.as_ptr().cast(),
            size as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    file.sync_all()
}

/// Builds a FILE_RENAME_INFO for renaming to `to` without replacing it, and returns it with its size in bytes.
///
/// The name is NUL-terminated even though FileNameLength gives its length (without the terminator): kernel32
/// converts it to an NT path as a NUL-terminated string, and without the terminator it reads past the name.
#[cfg(windows)]
fn rename_info(to: &Path) -> (Vec<u64>, usize) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_RENAME_INFO;
    let name: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    let size = std::mem::offset_of!(FILE_RENAME_INFO, FileName) + name.len() * size_of::<u16>();
    // A u64 buffer gives the alignment FILE_RENAME_INFO needs (it holds a handle).
    let mut buffer = vec![0u64; size.div_ceil(size_of::<u64>())];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: `buffer` is zeroed, aligned for FILE_RENAME_INFO and at least `size` bytes long, so the header
    // fields and the `name.len()` UTF-16 units (terminator included) written from `FileName` on stay inside it.
    // Zero means ReplaceIfExists = false and no root directory (`to` is an absolute path).
    unsafe {
        (*info).FileNameLength = ((name.len() - 1) * size_of::<u16>()) as u32;
        let target = std::ptr::addr_of_mut!((*info).FileName).cast::<u16>();
        std::ptr::copy_nonoverlapping(name.as_ptr(), target, name.len());
    }
    (buffer, size)
}

#[cfg(all(test, windows))]
mod rename_info_tests {
    use super::rename_info;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Storage::FileSystem::FILE_RENAME_INFO;

    /// The rename once read past the target name when no zero followed it (R3-001 of the CI review).
    #[test]
    fn the_target_name_is_nul_terminated_inside_the_buffer() {
        for length in 1..=12 {
            let to = Path::new(r"C:\stores")
                .join("s".repeat(length))
                .join("krummi.data");
            let units: Vec<u16> = to.as_os_str().encode_wide().collect();
            let (buffer, size) = rename_info(&to);
            let bytes: Vec<u8> = buffer.iter().flat_map(|w| w.to_ne_bytes()).collect();
            let length_at = std::mem::offset_of!(FILE_RENAME_INFO, FileNameLength);
            let name_at = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
            let declared =
                u32::from_ne_bytes(bytes[length_at..length_at + 4].try_into().unwrap()) as usize;
            assert_eq!(
                declared,
                units.len() * 2,
                "FileNameLength excludes the terminator"
            );
            assert_eq!(
                size,
                name_at + units.len() * 2 + 2,
                "the size covers the terminator"
            );
            let written: Vec<u16> = bytes[name_at..size]
                .chunks(2)
                .map(|c| u16::from_ne_bytes([c[0], c[1]]))
                .collect();
            assert_eq!(&written[..units.len()], &units[..]);
            assert_eq!(written[units.len()], 0, "the name is followed by a NUL");
            assert!(
                bytes[..4].iter().all(|b| *b == 0),
                "ReplaceIfExists is false"
            );
        }
    }
}

#[cfg(test)]
mod journal_file_tests {
    use super::*;

    /// Windows keeps the pages of a temporary file in memory instead of writing them out while it has memory to spare.
    #[cfg(windows)]
    #[test]
    fn a_temporary_area_file_is_marked_temporary_on_windows() {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chunk");
        let (file, map) = create_temp_file(&path, 4096).unwrap();
        let attributes = fs::metadata(&path).unwrap().file_attributes();
        assert_ne!(
            attributes & FILE_ATTRIBUTE_TEMPORARY,
            0,
            "attributes {attributes:#x}"
        );
        drop((map, file));
        remove_temp_file(&path);
        assert!(!path.exists());
    }

    #[test]
    fn an_aligned_buffer_from_parts_holds_them_and_then_zeros() {
        let buf = AlignedBuf::from_parts(&[b"abc", &[7u8; 5000]], 6000).unwrap();
        assert_eq!(buf.len(), 2 * DIRECT_ALIGN);
        assert_eq!(buf.as_ptr() as usize % DIRECT_ALIGN, 0);
        assert_eq!(&buf[..3], b"abc");
        assert!(buf[3..5003].iter().all(|&b| b == 7));
        assert!(buf[5003..].iter().all(|&b| b == 0));
        let empty = AlignedBuf::from_parts(&[], 0).unwrap();
        assert_eq!(empty.len(), DIRECT_ALIGN);
        assert!(empty.iter().all(|&b| b == 0));
    }

    #[test]
    fn an_aligned_buffer_changes_its_length_within_its_capacity() {
        let mut buf = AlignedBuf::zeroed(3 * DIRECT_ALIGN).unwrap();
        buf.fill(7);
        buf.set_len(DIRECT_ALIGN + 1);
        assert_eq!(
            (buf.len(), buf.capacity()),
            (2 * DIRECT_ALIGN, 3 * DIRECT_ALIGN)
        );
        buf.set_len(3 * DIRECT_ALIGN);
        assert!(
            buf.iter().all(|&b| b == 7),
            "the bytes brought back keep their values"
        );
        let grown = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            buf.set_len(3 * DIRECT_ALIGN + 1)
        }));
        assert!(grown.is_err());
    }

    #[test]
    fn aligned_buffers_are_zeroed_aligned_and_rounded_up() {
        for len in [1, DIRECT_ALIGN, DIRECT_ALIGN + 1] {
            let buf = AlignedBuf::zeroed(len).unwrap();
            assert_eq!(buf.as_ptr() as usize % DIRECT_ALIGN, 0);
            assert_eq!(buf.len(), len.next_multiple_of(DIRECT_ALIGN));
            assert!(buf.iter().all(|b| *b == 0));
        }
    }

    /// E6, E7: a journal file has its final size from the start, and writing into it does not change it.
    #[test]
    fn a_journal_file_is_created_with_its_size_and_keeps_it() {
        let tmp = tempfile::tempdir().unwrap();
        for direct in [true, false] {
            let path = tmp.path().join(format!("j{direct}"));
            let (file, is_direct) =
                create_journal_file(&path, 4 * DIRECT_ALIGN as u64, direct).unwrap();
            assert!(!is_direct || direct);
            if cfg!(windows) {
                assert_eq!(is_direct, direct, "NTFS takes direct writes");
            }
            let mut buf = AlignedBuf::zeroed(2 * DIRECT_ALIGN).unwrap();
            buf.fill(7);
            write_at(&file, &path, DIRECT_ALIGN as u64, &buf).unwrap();
            if is_direct {
                written_through(&path).unwrap();
            }
            drop(file);
            let bytes = fs::read(&path).unwrap();
            assert_eq!(bytes.len(), 4 * DIRECT_ALIGN);
            assert!(bytes[..DIRECT_ALIGN].iter().all(|b| *b == 0));
            assert!(
                bytes[DIRECT_ALIGN..3 * DIRECT_ALIGN]
                    .iter()
                    .all(|b| *b == 7)
            );
        }
    }

    /// R1-001 of the T1–T2 review: a file system that opens a file for direct writes but refuses them gets a file
    /// written through the system's cache.
    #[test]
    fn a_journal_file_falls_back_when_direct_writes_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("j");
        faults::reset();
        faults::inject(
            Op::Probe,
            0,
            faults::Action::Fail(io::ErrorKind::InvalidInput),
        );
        let (file, direct) = create_journal_file(&path, DIRECT_ALIGN as u64, true).unwrap();
        faults::reset();
        assert!(!direct);
        assert_eq!(file.metadata().unwrap().len(), DIRECT_ALIGN as u64);
        write_at(&file, &path, 0, &[1u8; 10]).unwrap();
    }

    #[test]
    fn a_journal_file_that_cannot_be_reserved_is_not_left_behind() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("j");
        faults::reset();
        faults::inject(
            Op::Reserve,
            0,
            faults::Action::Fail(io::ErrorKind::StorageFull),
        );
        let error = create_journal_file(&path, DIRECT_ALIGN as u64, true).unwrap_err();
        faults::reset();
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
        assert!(!path.exists());
    }

    /// A thread that adopts another's fault state sees its faults and feeds its counters.
    #[test]
    fn an_adopted_fault_state_is_shared_between_threads() {
        faults::reset();
        faults::inject(
            Op::Snapshot,
            0,
            faults::Action::Fail(io::ErrorKind::OutOfMemory),
        );
        let context = faults::context();
        let failed = std::thread::Builder::new()
            .name("adopter".into())
            .spawn(move || {
                faults::adopt(&context);
                snapshot_point().is_err()
            })
            .unwrap()
            .join()
            .unwrap();
        assert!(failed);
        assert_eq!(faults::count(Op::Snapshot), 1);
        // Where it fired names the thread that took it and the call that made it.
        let fired = faults::fired(Op::Snapshot);
        assert_eq!(fired.len(), 1, "{fired:?}");
        assert!(
            fired[0].starts_with("call 0 on thread Some(\"adopter\"):\n"),
            "{fired:?}"
        );
        assert!(fired[0].contains("snapshot_point"), "{fired:?}");
        assert!(faults::fired(Op::Write).is_empty());
        faults::reset();
        assert!(faults::fired(Op::Snapshot).is_empty());
    }
}

#[cfg(unix)]
fn rename_open_impl(file: &File, from: &Path, to: &Path) -> io::Result<()> {
    // The caller holds the file's lock, so another opener cannot discard it between this check and the rename.
    if !FileIdentity::of(file).is_at(from) {
        return Err(io::Error::from(io::ErrorKind::NotFound));
    }
    rename_no_replace_impl(from, to)
}

#[cfg(target_os = "linux")]
fn rename_no_replace_impl(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(()),
        // File systems without RENAME_NOREPLACE: a hard link never replaces either.
        Err(e) if e == rustix::io::Errno::INVAL || e == rustix::io::Errno::NOSYS => {
            fs::hard_link(from, to)?;
            fs::remove_file(from)
        }
        Err(e) => Err(e.into()),
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
fn rename_no_replace_impl(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)?;
    fs::remove_file(from)
}

/// Removes a file.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    before(Op::Remove, path)?;
    fs::remove_file(path)?;
    #[cfg(any(test, feature = "test-hooks"))]
    hooks::record(faults::Recorded::Remove(path.to_path_buf()));
    Ok(())
}

/// Makes the entries of `dir` (creations and renames) durable. Windows has no directory flush: renames are
/// flushed through the renamed file instead (see [`rename_open_no_replace`]).
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    before(Op::SyncDir, dir)?;
    #[cfg(any(test, feature = "test-hooks"))]
    let skipped = faults::syncs_skipped();
    #[cfg(not(any(test, feature = "test-hooks")))]
    let skipped = false;
    #[cfg(unix)]
    if !skipped {
        File::open(dir)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = skipped;
    #[cfg(any(test, feature = "test-hooks"))]
    hooks::record(faults::Recorded::SyncDir(dir.to_path_buf()));
    Ok(())
}

/// The point where a reservation of memory can fail before asking the system; only tests make it fail.
pub(crate) fn alloc_point() -> io::Result<()> {
    before(Op::Alloc, Path::new(""))
}

/// Allocates `len` zeroed bytes, or reports that the system has no memory for them.
pub(crate) fn alloc_zeroed(len: usize) -> io::Result<Box<[u8]>> {
    alloc_point()?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
    bytes.resize(len, 0);
    Ok(bytes.into_boxed_slice())
}

/// A multiple of the page size of every system the engine may run on (4, 16 or 64 KiB): where the commits of a
/// [`Reservation`] start, since the systems commit whole pages from a page boundary.
const COMMIT_ALIGN: usize = 64 << 10;

/// An address range reserved for the pages of a temporary store, whose first bytes are committed, zeroed, as the
/// store grows (D3 of the large values execution). The range never moves, so the store's pages are contiguous and
/// stay where they are while it lives. Reserving takes address space but no memory; committing takes memory, and
/// is where its lack shows up.
pub(crate) struct Reservation {
    ptr: std::ptr::NonNull<u8>,
    len: usize,
    committed: usize,
}

// SAFETY: a `Reservation` owns its range exclusively, like a `Box<[u8]>` owns its memory; who reads and writes the
// committed bytes, and when, is the Pager's business (see `Pager::raw_pages` and `Pager::write_run_shared`).
unsafe impl Send for Reservation {}
// SAFETY: see `Send`; the reservation itself only hands out its pointer.
unsafe impl Sync for Reservation {}

impl Reservation {
    /// Reserves `len` bytes of address space, a multiple of the system's page size, with nothing committed.
    pub(crate) fn new(len: usize) -> io::Result<Reservation> {
        if len == 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        let ptr = reserve_range(len)?;
        Ok(Reservation {
            ptr,
            len,
            committed: 0,
        })
    }

    /// The start of the range.
    pub(crate) fn ptr(&self) -> std::ptr::NonNull<u8> {
        self.ptr
    }

    /// Bytes reserved.
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Bytes committed, from the start of the range.
    pub(crate) fn committed(&self) -> usize {
        self.committed
    }

    /// Commits the range up to byte `len`, zeroed, after the fault point of a reservation of memory. On failure
    /// nothing more is committed. The system commits whole pages of its own from a page boundary, so the commit
    /// starts at the boundary of [`COMMIT_ALIGN`] before the first byte not committed yet; committing the bytes before
    /// it again keeps them as they are.
    ///
    /// # Panics
    ///
    /// If `len` is beyond the range, or not past what is committed.
    pub(crate) fn commit(&mut self, len: usize) -> io::Result<()> {
        assert!(
            self.committed < len && len <= self.len,
            "cannot commit up to {len} bytes of {} with {} committed",
            self.len,
            self.committed
        );
        alloc_point()?;
        let from = self.committed - self.committed % COMMIT_ALIGN;
        // SAFETY: `from <= committed < len <= self.len`, so the offset is inside the reserved range.
        let start = unsafe { self.ptr.as_ptr().add(from) };
        // SAFETY: `start..start + (len - from)` is a part of the range this reservation owns, from a boundary of the
        // system's pages (the range starts on one); committing keeps the bytes already committed as they are.
        unsafe { commit_range(start, len - from) }?;
        self.committed = len;
        Ok(())
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        // SAFETY: the range was reserved by `reserve_range` with `len` bytes and is released only here, once; the
        // Pager that owns the reservation drops it only with itself, when no reference into it can be alive.
        unsafe { release_range(self.ptr.as_ptr(), self.len) };
    }
}

#[cfg(windows)]
fn reserve_range(len: usize) -> io::Result<std::ptr::NonNull<u8>> {
    use windows_sys::Win32::System::Memory::{MEM_RESERVE, PAGE_NOACCESS, VirtualAlloc};
    // SAFETY: a null address lets the system choose where; reserving only takes address space.
    let ptr = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_RESERVE, PAGE_NOACCESS) };
    std::ptr::NonNull::new(ptr.cast()).ok_or_else(io::Error::last_os_error)
}

/// Commits `len` bytes from `start`, readable and writable: the bytes not committed yet read zero, and the ones
/// already committed keep their content.
///
/// # Safety
///
/// `start..start + len` must be inside a range reserved by `reserve_range`, and `start` on a page boundary.
#[cfg(windows)]
unsafe fn commit_range(start: *mut u8, len: usize) -> io::Result<()> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, PAGE_READWRITE, VirtualAlloc};
    // SAFETY: the caller guarantees that the bytes are reserved by this process; committing pages that are already
    // committed leaves them as they are.
    let ptr = unsafe { VirtualAlloc(start.cast(), len, MEM_COMMIT, PAGE_READWRITE) };
    if ptr.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Gives back a range reserved by `reserve_range`.
///
/// # Safety
///
/// `start` and `len` must be those of a reserved range, which nobody uses any more.
#[cfg(windows)]
unsafe fn release_range(start: *mut u8, _len: usize) {
    use windows_sys::Win32::System::Memory::{MEM_RELEASE, VirtualFree};
    // SAFETY: the caller guarantees that `start` is the base of a reservation nobody uses any more; MEM_RELEASE
    // takes a size of 0 and releases the whole reservation.
    unsafe { VirtualFree(start.cast(), 0, MEM_RELEASE) };
}

#[cfg(unix)]
fn reserve_range(len: usize) -> io::Result<std::ptr::NonNull<u8>> {
    use rustix::mm::{MapFlags, ProtFlags, mmap_anonymous};
    // SAFETY: a null address lets the system choose where. A private mapping without access takes address space
    // but is not charged as memory; `commit_range` makes its pages accessible.
    let ptr = unsafe {
        mmap_anonymous(
            std::ptr::null_mut(),
            len,
            ProtFlags::empty(),
            MapFlags::PRIVATE,
        )
    }?;
    std::ptr::NonNull::new(ptr.cast()).ok_or_else(|| io::Error::from(io::ErrorKind::OutOfMemory))
}

/// Commits `len` bytes from `start`, readable and writable: the bytes not committed yet read zero, and the ones
/// already committed keep their content.
///
/// # Safety
///
/// `start..start + len` must be inside a range reserved by `reserve_range`, and `start` on a page boundary.
#[cfg(unix)]
unsafe fn commit_range(start: *mut u8, len: usize) -> io::Result<()> {
    use rustix::mm::{MprotectFlags, mprotect};
    // SAFETY: the caller guarantees that the bytes belong to a private anonymous mapping of this process, from a
    // page boundary; making them writable is when the system charges them as memory, anonymous pages read as zeros,
    // and pages that were already writable keep their content.
    unsafe {
        mprotect(
            start.cast(),
            len,
            MprotectFlags::READ | MprotectFlags::WRITE,
        )
    }?;
    Ok(())
}

/// Gives back a range reserved by `reserve_range`.
///
/// # Safety
///
/// `start` and `len` must be those of a reserved range, which nobody uses any more.
#[cfg(unix)]
unsafe fn release_range(start: *mut u8, len: usize) {
    // SAFETY: the caller guarantees that the mapping is the whole reservation and that nobody uses it any more.
    let _ = unsafe { rustix::mm::munmap(start.cast(), len) };
}

/// The point where registering a snapshot can fail for lack of memory; only tests make it fail.
pub(crate) fn snapshot_point() -> io::Result<()> {
    before(Op::Snapshot, Path::new(""))
}

/// Asks the system to read from the disk the memory of `ranges`, each the address and the length of whole pages of a
/// mapping of the data file, ahead of their use (S4 of queries-planner-io): `madvise(MADV_WILLNEED)` on Linux, one call a
/// range, and `PrefetchVirtualMemory` on Windows, one call for them all. A hint that reads nothing the program sees and
/// whose failure is ignored; elsewhere it asks nothing.
pub(crate) fn will_need(ranges: &[(*const u8, usize)]) {
    #[cfg(target_os = "linux")]
    for &(address, len) in ranges {
        // SAFETY: the range lies inside a live read-only mapping of the data file (`Pager::will_need`) and starts a page
        // of the store, aligned to system pages of up to 8 KiB (with larger ones the call fails, which is ignored);
        // `MADV_WILLNEED` only schedules reads of the file into it: it changes neither the mapping nor any byte that a
        // reference may be reading.
        let _ =
            unsafe { rustix::mm::madvise(address as *mut _, len, rustix::mm::Advice::WillNeed) };
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Memory::{PrefetchVirtualMemory, WIN32_MEMORY_RANGE_ENTRY};
        if ranges.is_empty() {
            return;
        }
        let entries: Vec<WIN32_MEMORY_RANGE_ENTRY> = ranges
            .iter()
            .map(|&(address, len)| WIN32_MEMORY_RANGE_ENTRY {
                VirtualAddress: address as *mut _,
                NumberOfBytes: len,
            })
            .collect();
        // The pseudo-handle of the current process, which `GetCurrentProcess` returns.
        let process = -1isize as windows_sys::Win32::Foundation::HANDLE;
        // SAFETY: `entries` holds `entries.len()` valid entries for the duration of the call, each inside a live
        // read-only mapping of the data file (`Pager::will_need`); the call only schedules reads into that memory.
        let _ = unsafe { PrefetchVirtualMemory(process, entries.len(), entries.as_ptr(), 0) };
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = ranges;
}

/// Whether the system's pages of the `len` bytes from `address`, which must start a system page inside a live mapping,
/// are in memory, as `mincore` tells on Linux without reading them: one byte a system page in `out`, its lowest bit set
/// when it is (S2 and S4 of queries-planner-io). `false`, with `out` unchanged, where the system cannot tell or the call
/// fails.
pub(crate) fn in_memory(address: *const u8, len: usize, out: &mut Vec<u8>) -> bool {
    #[cfg(target_os = "linux")]
    {
        let pages = len.div_ceil(system_page());
        out.clear();
        out.resize(pages, 0);
        // SAFETY: the caller gives a range inside a live mapping that starts a page of the store, aligned to system
        // pages of up to 8 KiB (with larger ones the call fails and the answer is unknown); `mincore` only reads which
        // of its pages are in memory and writes one byte for each into `out`, which has room for all of them.
        let done = unsafe { libc::mincore(address as *mut _, len, out.as_mut_ptr()) };
        done == 0
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (address, len, out);
        false
    }
}

/// The size of the system's pages.
#[cfg(target_os = "linux")]
fn system_page() -> usize {
    static PAGE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *PAGE.get_or_init(|| {
        // SAFETY: `sysconf` only reads a constant of the system.
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        usize::try_from(size)
            .ok()
            .filter(|&s| s > 0)
            .unwrap_or(4096)
    })
}

/// Maps the first `len` bytes of `file` into memory, read-only.
pub(crate) fn map(file: &File, path: &Path, len: u64) -> io::Result<Mmap> {
    before(Op::Map, path)?;
    let len = usize::try_from(len).map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
    // SAFETY: the mapping is read-only and the store's lock (D6, P9) keeps other Krummi instances from writing
    // the file. The Pager itself only writes pages through positioned writes while no reference into the
    // mapping is alive (page writes take `&mut self`). Another program modifying the file while the store is
    // open is outside the scope of the PRD (P16).
    unsafe { MmapOptions::new().len(len).map(file) }
}

#[cfg(any(test, feature = "test-hooks"))]
pub(crate) mod faults;
