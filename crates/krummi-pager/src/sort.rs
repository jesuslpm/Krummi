//! The temporary files of the sorts that spill to disk: the sort that creates an index (IX2 of the secondary indexes
//! PRD) and the sort of an execution of a query (CU17 of the single-table queries PRD), in the subfolder `krummi.sort`
//! of the store's folder.
//!
//! `krummi.sort` follows the rules of `krummi.temp` (J2, J8 and J14 of the Journal PRD): it is a reserved name (P3), so
//! what it holds belongs to the store; it is created when a sort creates its first file. Each sort has its own files,
//! named after it, and removes only them when it is dropped, also when a panic unwinds through it, and then the folder
//! when it holds no more files; the close of the store removes the folder with whatever is left, and the next open
//! removes one a crash left, in its step 8, also when it is a file (`recovery`). Its files never count for the maximum
//! size (P10) nor in the store's information (P12), and are never read for recovery. A temporary store has no folder
//! and so no files: its sorts stay in memory (G9).
//!
//! A failure creating a file or the folder is the access class for a missing permission and otherwise the class of a
//! failed write (disk full, out of memory or I/O); one writing a file, the same; for the sort of an index, an I/O
//! failure then makes the store refuse writes until it is reopened (T12, as for the temporary area, J7), while one of a
//! query fails only its execution (CS9). One reading a file is the access class for a missing permission, out of
//! memory, or I/O. A file is written in blocks, each with its length and its xxh3-64, which reading checks; and a run
//! knows how many bytes were written into it, and is read up to exactly that many: a block whose checksum or length
//! does not match, a file that ends before its run, a read that would pass it, and a record whose header names more
//! bytes than the run has left ([`SortReader::malformed`]) are the I/O class, so that a short or damaged file never
//! reads as a run that ended early or with other bytes.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::format::xxh3_64;
use crate::pager::Pager;
use crate::sys;

/// Name of the subfolder of the sort's files in the store's folder (IX2 of the secondary indexes PRD).
pub const SORT_DIR: &str = "krummi.sort";

/// Bytes a file of the sort is written and read in.
const BUFFER: usize = 64 << 10;

/// Who owns a sort's files: the store's pager, for the sort of an index, or the folder of the store, for the sort of
/// a query, whose failures are its execution's only.
#[derive(Clone)]
enum Owner<'p> {
    Index(&'p Pager),
    Query(std::sync::Arc<Path>),
}

impl Owner<'_> {
    fn folder(&self) -> &Path {
        match self {
            Owner::Index(pager) => folder(pager),
            Owner::Query(folder) => folder,
        }
    }

    /// The access class for a missing permission, or `source` back.
    fn access(&self, source: io::Error) -> std::result::Result<Error, io::Error> {
        access(self.folder(), source)
    }

    /// The class of a failed write of `bytes`; for an index, an I/O failure makes the store refuse writes (T12).
    fn write_error(&self, source: io::Error, bytes: u64) -> Error {
        match self.access(source) {
            Ok(error) => error,
            Err(source) => match self {
                Owner::Index(pager) => pager.fail_write(source, bytes),
                Owner::Query(folder) => Error::from_write(folder, source, bytes),
            },
        }
    }

    fn create_error(&self, source: io::Error) -> Error {
        match self.access(source) {
            Ok(error) => error,
            Err(source) => Error::from_write(self.folder(), source, BUFFER as u64),
        }
    }
}

/// The number of the next sort of this process, which names its files.
static NEXT_SORT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The files of one sort, in `krummi.sort` of a store on disk. Dropping it removes its files and then the folder when
/// it is left empty, as best effort.
pub struct SortFiles<'p> {
    owner: Owner<'p>,
    dir: PathBuf,
    /// What names its files: `index.<n>` or `query.<n>`, unique in the process.
    name: String,
    /// Files created; they name the next one.
    files: u64,
    /// Its files that are still there.
    live: Vec<PathBuf>,
}

impl<'p> SortFiles<'p> {
    /// The files of the sort of an index of the store `pager`, or `None` for a temporary store, which sorts in memory
    /// only (G9). It creates nothing until the first file.
    pub fn new(pager: &'p Pager) -> Option<SortFiles<'p>> {
        let folder = pager.folder()?;
        Some(SortFiles::with(Owner::Index(pager), folder, "index"))
    }

    /// The files of the sort of an execution of a query of the store in `folder` (CU17): a failure fails only the
    /// execution, never the store's writes.
    pub fn for_query(folder: &Path) -> SortFiles<'static> {
        SortFiles::with(Owner::Query(folder.into()), folder, "query")
    }

    fn with(owner: Owner<'p>, folder: &Path, kind: &str) -> SortFiles<'p> {
        let n = NEXT_SORT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        SortFiles {
            owner,
            dir: folder.join(SORT_DIR),
            name: format!("{kind}.{n}"),
            files: 0,
            live: Vec::new(),
        }
    }

    /// Creates a new file to write a run into, creating `krummi.sort` when it is not there.
    pub fn create(&mut self) -> Result<SortWriter<'p>> {
        self.files += 1;
        let path = self.dir.join(format!("{}.{:010}", self.name, self.files));
        // Another sort may remove the folder, empty, between creating it and creating the file: then again, a few times,
        // which bounds a race between sorts that each create and remove the folder.
        const TRIES: u32 = 8;
        let mut tries = 0;
        let file = loop {
            match sys::create_sort_dir(&self.dir) {
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => {
                    return Err(self.owner.create_error(e));
                }
                _ => {}
            }
            match sys::create_sort_file(&path) {
                Ok(file) => break file,
                Err(e) if e.kind() == io::ErrorKind::NotFound && tries < TRIES => tries += 1,
                Err(e) => return Err(self.owner.create_error(e)),
            }
        };
        self.live.push(path.clone());
        Ok(SortWriter {
            owner: self.owner.clone(),
            file,
            path,
            buf: buffer()?,
            len: 0,
        })
    }

    /// Opens the file of `run` to read it from its start.
    pub fn open(&self, run: &SortRun) -> Result<SortReader> {
        let folder = self.owner.folder().to_path_buf();
        let file = sys::open_sort(&run.path).map_err(|e| classify_read(&folder, e))?;
        Ok(SortReader {
            file,
            path: run.path.clone(),
            folder,
            buf: buffer()?,
            at: 0,
            left: run.len,
        })
    }

    /// Removes the file of `run`, which the sort no longer needs, as best effort: one left behind goes when the sort
    /// is dropped.
    pub fn remove(&mut self, run: SortRun) {
        if sys::remove_sort(&run.path).is_ok() {
            self.live.retain(|p| *p != run.path);
        }
    }
}

impl Drop for SortFiles<'_> {
    fn drop(&mut self) {
        for path in self.live.drain(..) {
            let _ = sys::remove_sort(&path);
        }
        if self.files > 0 {
            // Only when it is empty: other sorts may still have files in it.
            let _ = sys::remove_empty_sort_dir(&self.dir);
        }
    }
}

/// The bytes before each block of a file of the sort: the length of its data and their xxh3-64.
const BLOCK_HEADER: usize = 12;

/// A file of the sort being written.
pub struct SortWriter<'p> {
    owner: Owner<'p>,
    file: File,
    path: PathBuf,
    buf: Vec<u8>,
    /// Bytes appended so far, buffered or written.
    len: u64,
}

impl SortWriter<'_> {
    /// Appends `bytes` to the file.
    pub fn write(&mut self, mut bytes: &[u8]) -> Result<()> {
        self.len += bytes.len() as u64;
        while !bytes.is_empty() {
            let room = self.buf.capacity() - self.buf.len();
            if room == 0 {
                self.flush()?;
                continue;
            }
            let take = room.min(bytes.len());
            self.buf.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
        }
        Ok(())
    }

    /// Writes what is still buffered and closes the file, whose run can then be read.
    pub fn finish(mut self) -> Result<SortRun> {
        self.flush()?;
        Ok(SortRun {
            path: std::mem::take(&mut self.path),
            len: self.len,
        })
    }

    /// Writes the buffered bytes as one block.
    fn flush(&mut self) -> Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let mut block = Vec::with_capacity(BLOCK_HEADER + self.buf.len());
        block.extend_from_slice(&(self.buf.len() as u32).to_le_bytes());
        block.extend_from_slice(&xxh3_64(&self.buf).to_le_bytes());
        block.extend_from_slice(&self.buf);
        #[cfg(any(test, feature = "test-hooks"))]
        testing::alter(&mut block);
        self.buf.clear();
        sys::write_sort(&mut self.file, &self.path, &block)
            .map_err(|e| self.owner.write_error(e, block.len() as u64))
    }
}

/// A file of the sort that was written whole, with the number of bytes written into it.
pub struct SortRun {
    path: PathBuf,
    len: u64,
}

/// A file of the sort being read from its start.
pub struct SortReader {
    file: File,
    path: PathBuf,
    folder: PathBuf,
    /// The data of the block being read not taken yet: `buf[at..]`.
    buf: Vec<u8>,
    at: usize,
    /// Bytes of the run not taken yet.
    left: u64,
}

impl SortReader {
    /// Fills `out` with the next bytes of the run and returns `true`, or returns `false` when the run ended before
    /// them. A run that ends inside them, or a file that ends before its run or whose blocks do not check, fails with
    /// the I/O class.
    pub fn read(&mut self, out: &mut [u8]) -> Result<bool> {
        if self.left == 0 && !out.is_empty() {
            return Ok(false);
        }
        if out.len() as u64 > self.left {
            return Err(self.malformed());
        }
        let mut filled = 0;
        while filled < out.len() {
            if self.at == self.buf.len() {
                self.next_block()?;
            }
            let take = (out.len() - filled).min(self.buf.len() - self.at);
            out[filled..filled + take].copy_from_slice(&self.buf[self.at..self.at + take]);
            filled += take;
            self.at += take;
        }
        self.left -= out.len() as u64;
        Ok(true)
    }

    /// Reads the next block whole and checks it.
    fn next_block(&mut self) -> Result<()> {
        let mut header = [0u8; BLOCK_HEADER];
        self.fill(&mut header)?;
        let len = u32::from_le_bytes(header[..4].try_into().expect("4 bytes")) as usize;
        let sum = u64::from_le_bytes(header[4..].try_into().expect("8 bytes"));
        if len == 0 || len > BUFFER {
            return Err(self.malformed());
        }
        self.buf.resize(len, 0);
        let mut data = std::mem::take(&mut self.buf);
        let filled = self.fill(&mut data);
        self.buf = data;
        filled?;
        if xxh3_64(&self.buf) != sum {
            return Err(self.malformed());
        }
        self.at = 0;
        Ok(())
    }

    /// Fills `out` from the file, which must have its bytes.
    fn fill(&mut self, out: &mut [u8]) -> Result<()> {
        let read =
            sys::read_sort(&mut self.file, &self.path, out).map_err(|e| self.read_error(e))?;
        if read < out.len() {
            return Err(self.read_error(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "a file of the sort ended before its run",
            )));
        }
        Ok(())
    }

    /// Fills `out` with the next bytes of the run, which must have them: a run that ends before fails with the I/O
    /// class.
    pub fn read_rest(&mut self, out: &mut [u8]) -> Result<()> {
        match self.read(out)? {
            true => Ok(()),
            false => Err(self.malformed()),
        }
    }

    /// Bytes of the run not read yet.
    pub fn left(&self) -> u64 {
        self.left
    }

    /// The I/O class for a run whose content does not read as written: a block that does not check, a record that
    /// passes the run's end, or whose header names parts that do not fit together.
    pub fn malformed(&self) -> Error {
        self.read_error(io::Error::new(
            io::ErrorKind::InvalidData,
            "a run of the sort is malformed",
        ))
    }

    fn read_error(&self, source: io::Error) -> Error {
        classify_read(&self.folder, source)
    }
}

/// The buffer a file of the sort is written or read through; the system refusing its memory is the out-of-memory
/// class (P13).
fn buffer() -> Result<Vec<u8>> {
    let out_of_memory = |_| Error::OutOfMemory {
        requested: BUFFER as u64,
    };
    sys::alloc_point().map_err(out_of_memory)?;
    let mut buf = Vec::new();
    buf.try_reserve_exact(BUFFER)
        .map_err(|_| Error::OutOfMemory {
            requested: BUFFER as u64,
        })?;
    Ok(buf)
}

fn folder(pager: &Pager) -> &Path {
    pager.folder().unwrap_or(Path::new(""))
}

/// The access class for a missing permission, or `source` back.
fn access(folder: &Path, source: io::Error) -> std::result::Result<Error, io::Error> {
    match source.kind() {
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Ok(Error::Access {
            folder: folder.to_path_buf(),
            source,
        }),
        _ => Err(source),
    }
}

/// Classifies a failed read of a file of the sort: access for a missing permission, out of memory, or I/O.
fn classify_read(folder: &Path, source: io::Error) -> Error {
    match source.kind() {
        io::ErrorKind::PermissionDenied => Error::Access {
            folder: folder.to_path_buf(),
            source,
        },
        io::ErrorKind::OutOfMemory => Error::OutOfMemory {
            requested: BUFFER as u64,
        },
        _ => Error::Io {
            folder: folder.to_path_buf(),
            source,
        },
    }
}

/// A test hook, not part of the interface (CU23 of the single-table queries PRD): alters what this thread's sorts write
/// to their files, so that reading them back finds the damage.
#[cfg(any(test, feature = "test-hooks"))]
pub mod testing {
    use std::cell::Cell;

    thread_local! {
        static ALTER: Cell<bool> = const { Cell::new(false) };
    }

    /// Runs `f` with every block written by this thread's sorts altered by one bit of its data.
    pub fn with_altered_sort_files<R>(f: impl FnOnce() -> R) -> R {
        let previous = ALTER.with(|a| a.replace(true));
        let result = f();
        ALTER.with(|a| a.set(previous));
        result
    }

    pub(super) fn alter(block: &mut [u8]) {
        if ALTER.with(Cell::get)
            && let Some(last) = block.last_mut()
        {
            *last ^= 1;
        }
    }
}
