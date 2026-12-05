//! Fault tests of the Pager: injected disk-full, I/O and memory failures, process kills and power cuts
//! (Pager PRD: P8, P10, P11, P13, P14; AC-P9, AC-P14, AC-P15, AC-P16; parent AC11, AC12).

use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;

use super::*;
use crate::error::ErrorKind;
use crate::sys::Op;
use crate::sys::faults::{self, Action};

fn options() -> OpenOptions {
    OpenOptions::default()
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn assert_only_a_complete_store(folder: &Path) {
    let pager = Pager::open(folder, &options()).unwrap();
    assert_eq!(pager.info().size_bytes, INITIAL_SIZE);
    pager.close().unwrap();
    assert_eq!(names(folder), vec![DATA_FILE.to_owned()]);
}

fn fail(op: Op, nth: usize, kind: io::ErrorKind) {
    faults::reset();
    faults::inject(op, nth, Action::Fail(kind));
}

#[test]
fn ac_p15_disk_full_while_creating_leaves_nothing_behind() {
    let tmp = tempfile::tempdir().unwrap();
    fail(Op::Reserve, 0, io::ErrorKind::StorageFull);
    let error = Pager::open(tmp.path(), &options()).err().unwrap();
    faults::reset();
    assert_eq!(error.kind(), ErrorKind::DiskFull, "{error}");
    assert!(names(tmp.path()).is_empty(), "{:?}", names(tmp.path()));
    assert_only_a_complete_store(tmp.path());
}

#[test]
fn an_io_failure_while_creating_is_an_io_error_and_leaves_nothing_behind() {
    let tmp = tempfile::tempdir().unwrap();
    fail(Op::Write, 0, io::ErrorKind::Other);
    let error = Pager::open(tmp.path(), &options()).err().unwrap();
    faults::reset();
    assert_eq!(error.kind(), ErrorKind::Io, "{error}");
    assert!(names(tmp.path()).is_empty());
    assert_only_a_complete_store(tmp.path());
}

#[test]
fn ac_p15_and_ac11_disk_full_while_growing_keeps_the_store_usable() {
    let tmp = tempfile::tempdir().unwrap();
    let mut pager = Pager::open(tmp.path(), &options()).unwrap();
    pager.write_page(2, b"before").unwrap();
    let size = pager.info().size_bytes;
    fail(Op::Reserve, 0, io::ErrorKind::StorageFull);
    let error = pager.ensure_pages(pager.page_count() + 1).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::DiskFull, "{error}");
    assert_eq!(pager.info().size_bytes, size);
    assert_eq!(
        fs::metadata(tmp.path().join(DATA_FILE)).unwrap().len(),
        size
    );
    assert_eq!(&pager.page(2).unwrap()[..6], b"before");
    pager.write_page(3, b"still writable").unwrap();
    // Space is freed: the next growth works without reopening.
    pager.ensure_pages(pager.page_count() + 1).unwrap();
    faults::reset();
    assert!(pager.info().size_bytes > size);
}

/// A prefetch is a hint: it changes nothing and never fails, for the header pages, the pages of the store and pages
/// past its end, on disk and in memory (S3 of the range step execution).
#[test]
fn a_prefetch_never_fails_and_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut on_disk = Pager::open(tmp.path(), &options()).unwrap();
    let mut in_memory = Pager::open_temporary(&options()).unwrap();
    for pager in [&mut on_disk, &mut in_memory] {
        pager.write_page(2, b"kept").unwrap();
        let pages = pager.info().size_bytes / PAGE_SIZE_U64;
        for page in [0, 1, 2, pages - 1, pages, pages + 1, u64::MAX] {
            pager.prefetch(page);
        }
        assert_eq!(&pager.page(2).unwrap()[..4], b"kept");
    }
}

/// Asking the system ahead for pages never fails and changes nothing, for the header, pages of the store, next to each
/// other or not, in any order, and pages past its end, on disk and in memory (S4 of queries-planner-io).
#[test]
fn asking_for_pages_ahead_never_fails_and_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut on_disk = Pager::open(tmp.path(), &options()).unwrap();
    let mut in_memory = Pager::open_temporary(&options()).unwrap();
    for pager in [&mut on_disk, &mut in_memory] {
        pager.write_page(2, b"kept").unwrap();
        let pages = pager.info().size_bytes / PAGE_SIZE_U64;
        pager.will_need(&[]);
        pager.will_need(&[0, 1, 2, 3, 4, pages - 1, 3, 2, pages, pages + 1, u64::MAX]);
        pager.will_need(&(2..pages).collect::<Vec<_>>());
        assert_eq!(&pager.page(2).unwrap()[..4], b"kept");
    }
}

/// Which pages are in memory: all of a store kept in memory; on disk, on Linux, a page just read, and a page outside the
/// store counts as in memory; elsewhere the system cannot tell (S2 of queries-planner-io).
#[test]
fn which_pages_are_in_memory() {
    let tmp = tempfile::tempdir().unwrap();
    let mut on_disk = Pager::open(tmp.path(), &options()).unwrap();
    let mut in_memory = Pager::open_temporary(&options()).unwrap();
    let asked = |pager: &Pager| {
        let pages = pager.info().size_bytes / PAGE_SIZE_U64;
        let asked = [0, 2, 3, pages - 1, pages, u64::MAX, 2];
        (pager.in_memory(&asked), asked.len())
    };
    in_memory.write_page(2, b"kept").unwrap();
    let (known, len) = asked(&in_memory);
    assert_eq!(known, Some(vec![true; len]));
    on_disk.write_page(2, b"kept").unwrap();
    assert_eq!(&on_disk.page(2).unwrap()[..4], b"kept");
    let (known, len) = asked(&on_disk);
    if cfg!(target_os = "linux") {
        let known = known.expect("Linux tells");
        assert_eq!(known.len(), len);
        assert!(known[1] && known[6], "the page just read");
        assert!(known[0] && known[4] && known[5], "outside the store");
    } else {
        assert_eq!(known, None);
    }
}

#[test]
fn ac12_a_failed_write_refuses_later_writes_until_reopened() {
    let tmp = tempfile::tempdir().unwrap();
    let mut pager = Pager::open(tmp.path(), &options()).unwrap();
    pager.write_page(2, b"written before").unwrap();
    pager.sync().unwrap();
    fail(Op::Write, 0, io::ErrorKind::Other);
    assert_eq!(
        pager.write_page(3, b"x").err().unwrap().kind(),
        ErrorKind::Io
    );
    faults::reset();
    assert_eq!(
        pager.write_page(4, b"y").err().unwrap().kind(),
        ErrorKind::Io,
        "writes stay refused"
    );
    assert_eq!(
        pager.ensure_pages(1000).err().unwrap().kind(),
        ErrorKind::Io,
        "growth too"
    );
    assert_eq!(
        &pager.page(2).unwrap()[..14],
        b"written before",
        "reads still work"
    );
    assert_eq!(
        pager.info().page_count,
        INITIAL_SIZE / PAGE_SIZE_U64,
        "info still works"
    );
    pager.close().unwrap();
    let mut pager = Pager::open(tmp.path(), &options()).unwrap();
    assert_eq!(&pager.page(2).unwrap()[..14], b"written before");
    pager.write_page(3, b"writable again").unwrap();
}

#[test]
fn ac12_a_failed_flush_also_refuses_later_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut pager = Pager::open(tmp.path(), &options()).unwrap();
    pager.write_page(2, b"a").unwrap();
    fail(Op::Sync, 0, io::ErrorKind::Other);
    assert_eq!(pager.sync().err().unwrap().kind(), ErrorKind::Io);
    faults::reset();
    assert_eq!(
        pager.write_page(2, b"b").err().unwrap().kind(),
        ErrorKind::Io
    );
}

#[test]
fn a_disk_full_write_does_not_refuse_later_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut pager = Pager::open(tmp.path(), &options()).unwrap();
    fail(Op::Write, 0, io::ErrorKind::StorageFull);
    assert_eq!(
        pager.write_page(2, b"a").err().unwrap().kind(),
        ErrorKind::DiskFull
    );
    faults::reset();
    pager.write_page(2, b"b").unwrap();
}

#[test]
fn ac_p16_a_failed_flush_on_close_is_reported_and_releases_the_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let mut pager = Pager::open(tmp.path(), &options()).unwrap();
    pager.write_page(2, b"a").unwrap();
    fail(Op::Sync, 0, io::ErrorKind::Other);
    let error = pager.close().err().unwrap();
    faults::reset();
    assert_eq!(error.kind(), ErrorKind::Io);
    Pager::open(tmp.path(), &options())
        .unwrap()
        .close()
        .unwrap();
}

#[test]
fn ac_p14_out_of_memory_in_a_temporary_store_keeps_it_usable() {
    let mut pager = Pager::open_temporary(&options()).unwrap();
    pager.write_page(2, b"kept").unwrap();
    fail(Op::Alloc, 0, io::ErrorKind::OutOfMemory);
    let error = pager.ensure_pages(pager.page_count() + 1).err().unwrap();
    assert_eq!(error.kind(), ErrorKind::OutOfMemory);
    assert_eq!(pager.info().size_bytes, INITIAL_SIZE);
    assert_eq!(&pager.page(2).unwrap()[..4], b"kept");
    pager.ensure_pages(pager.page_count() + 1).unwrap();
    faults::reset();
    assert!(pager.info().temporary);
}

#[test]
fn ac_p14_out_of_memory_when_opening_a_temporary_store() {
    fail(Op::Alloc, 0, io::ErrorKind::OutOfMemory);
    let error = Pager::open_temporary(&options()).err().unwrap();
    faults::reset();
    assert_eq!(error.kind(), ErrorKind::OutOfMemory);
}

#[test]
fn ac_p14_out_of_memory_while_growing_a_store_on_disk_keeps_it_usable() {
    let tmp = tempfile::tempdir().unwrap();
    let mut pager = Pager::open(tmp.path(), &options()).unwrap();
    pager.write_page(2, b"kept").unwrap();
    // The first map call of this thread was made when opening; the next one is the growth.
    fail(Op::Map, 0, io::ErrorKind::OutOfMemory);
    let error = pager.ensure_pages(pager.page_count() + 1).err().unwrap();
    faults::reset();
    assert_eq!(error.kind(), ErrorKind::OutOfMemory);
    assert_eq!(pager.info().size_bytes, INITIAL_SIZE);
    // Windows cannot shrink a file while it is mapped, and the earlier mappings must stay alive (P15): there the
    // reserved space stays in the file (recorded as a deviation from P11 in odd/done/pager/pager.md).
    if cfg!(not(windows)) {
        assert_eq!(
            fs::metadata(tmp.path().join(DATA_FILE)).unwrap().len(),
            INITIAL_SIZE
        );
    }
    assert_eq!(&pager.page(2).unwrap()[..4], b"kept");
    pager.write_page(3, b"still writable").unwrap();
}

/// Number of fault points (operations of `sys`) a creation goes through.
fn creation_points() -> usize {
    let tmp = tempfile::tempdir().unwrap();
    faults::reset();
    Pager::open(tmp.path(), &options()).unwrap();
    let points = faults::points();
    faults::reset();
    points
}

const ABORT_FOLDER_ENV: &str = "KRUMMI_TEST_ABORT_FOLDER";
const ABORT_POINT_ENV: &str = "KRUMMI_TEST_ABORT_POINT";

#[test]
fn ac_p9_a_creation_killed_at_any_point_leaves_a_complete_store_or_none() {
    let points = creation_points();
    assert!(
        points >= 6,
        "a creation creates, writes, reserves, flushes, renames and maps: {points}"
    );
    for point in 0..points {
        let tmp = tempfile::tempdir().unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "pager::tests::child_helper_create_and_abort",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(ABORT_FOLDER_ENV, tmp.path())
            .env(ABORT_POINT_ENV, point.to_string())
            .status()
            .unwrap();
        assert!(
            !status.success(),
            "point {point}: the child should have been killed"
        );
        assert_only_a_complete_store(tmp.path());
    }
}

/// Helper run in a child process by the test above: creates a store and kills itself at the chosen point.
#[test]
fn child_helper_create_and_abort() {
    let (Some(folder), Some(point)) = (
        std::env::var_os(ABORT_FOLDER_ENV),
        std::env::var(ABORT_POINT_ENV).ok(),
    ) else {
        return;
    };
    faults::reset();
    faults::abort_at(point.parse().unwrap());
    let _ = Pager::open(Path::new(&folder), &options());
    panic!("the process should have been killed at point {point}");
}

#[test]
fn ac_p9_a_power_cut_during_or_after_creation_leaves_a_complete_store_or_none() {
    let source = tempfile::tempdir().unwrap();
    faults::reset();
    faults::start_recording();
    Pager::open(source.path(), &options())
        .unwrap()
        .close()
        .unwrap();
    let ops = faults::take_recording();
    faults::reset();
    for cut in 0..=ops.len() {
        let target = tempfile::tempdir().unwrap();
        faults::materialize_power_cut(&ops, cut, source.path(), target.path());
        assert_only_a_complete_store(target.path());
        if cut == ops.len() {
            // The creation had finished: the store must have survived as created.
            assert_eq!(
                fs::read(target.path().join(DATA_FILE)).unwrap(),
                fs::read(source.path().join(DATA_FILE)).unwrap()
            );
        }
    }
}

#[test]
fn ac_p14_out_of_memory_while_opening_a_store_on_disk_releases_it() {
    let tmp = tempfile::tempdir().unwrap();
    Pager::open(tmp.path(), &options())
        .unwrap()
        .close()
        .unwrap();
    fail(Op::Map, 0, io::ErrorKind::OutOfMemory);
    let error = Pager::open(tmp.path(), &options()).err().unwrap();
    faults::reset();
    assert_eq!(error.kind(), ErrorKind::OutOfMemory);
    Pager::open(tmp.path(), &options())
        .unwrap()
        .close()
        .unwrap();
}

#[test]
fn folders_created_by_open_are_kept_when_the_creation_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("a").join("b").join("store");
    fail(Op::Reserve, 0, io::ErrorKind::StorageFull);
    let error = Pager::open(&folder, &options()).err().unwrap();
    faults::reset();
    assert_eq!(error.kind(), ErrorKind::DiskFull);
    assert!(folder.is_dir());
    assert!(names(&folder).is_empty());
}

#[test]
fn folders_created_by_open_are_made_durable() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("a").join("b").join("store");
    faults::reset();
    faults::start_recording();
    Pager::open(&folder, &options()).unwrap().close().unwrap();
    let synced: Vec<_> = faults::take_recording()
        .into_iter()
        .filter_map(|op| match op {
            faults::Recorded::SyncDir(dir) => Some(dir),
            _ => None,
        })
        .collect();
    faults::reset();
    // The parent of every folder level that open created, then the store folder after the rename.
    for parent in [
        tmp.path().to_path_buf(),
        tmp.path().join("a"),
        tmp.path().join("a").join("b"),
        folder.clone(),
    ] {
        assert!(
            synced.contains(&parent),
            "{} not synced: {synced:?}",
            parent.display()
        );
    }
}

#[test]
fn an_impossible_growth_is_a_maximum_size_error() {
    let pager = Pager::open_temporary(&options()).unwrap();
    assert_eq!(
        pager.ensure_pages(u64::MAX).err().unwrap().kind(),
        ErrorKind::MaxSize
    );
    // A size that fits in a u64 but not in memory is an out-of-memory error in temporary mode.
    assert_eq!(
        pager
            .ensure_pages(u64::MAX / PAGE_SIZE_U64)
            .err()
            .unwrap()
            .kind(),
        ErrorKind::OutOfMemory
    );
    assert_eq!(pager.info().size_bytes, INITIAL_SIZE);
}

/// D3: a temporary store's memory is one reserved range, the smaller of its maximum size and
/// [`TEMPORARY_RESERVATION`]; growing beyond it is the out-of-memory class (P13) and leaves the store as it was and
/// usable.
#[test]
fn growing_a_temporary_store_beyond_its_reservation_is_out_of_memory() {
    let mut pager = Pager::open_temporary(&options()).unwrap();
    pager.write_page(2, b"kept").unwrap();
    let error = pager
        .ensure_pages(TEMPORARY_RESERVATION / PAGE_SIZE_U64 + 1)
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::OutOfMemory);
    assert_eq!(pager.info().size_bytes, INITIAL_SIZE);
    assert_eq!(&pager.page(2).unwrap()[..4], b"kept");
    pager.ensure_pages(pager.page_count() + 1).unwrap();

    let max = 1 << 20;
    let pager = Pager::open_temporary(&OpenOptions {
        max_size: Some(max),
    })
    .unwrap();
    pager.ensure_pages(max / PAGE_SIZE_U64).unwrap();
    assert_eq!(pager.info().size_bytes, max);
    // Only recovery grows a store beyond its maximum size, and it never runs in temporary mode; the reservation
    // stops it anyway.
    let error = pager
        .ensure_pages_unbounded(max / PAGE_SIZE_U64 + 1)
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::OutOfMemory);
    assert_eq!(pager.info().size_bytes, max);
}

/// D3, with the fix of the T1 review (L5, R1-001): a maximum size beyond [`TEMPORARY_RESERVATION`], even one beyond
/// the address space the system grants, reserves only the default, so the store opens; it grows within it and
/// beyond it is out of memory (P13), the documented limitation.
#[test]
fn a_temporary_store_with_a_huge_maximum_size_reserves_the_default_and_opens() {
    let max = 1 << 50;
    let pager = Pager::open_temporary(&OpenOptions {
        max_size: Some(max),
    })
    .unwrap();
    assert_eq!(pager.info().max_size, Some(max));
    let Storage::Memory(memory) = &pager.storage else {
        panic!("a temporary store lives in memory");
    };
    assert_eq!(memory.lock().unwrap().len() as u64, TEMPORARY_RESERVATION);
    pager.ensure_pages(pager.page_count() + 1).unwrap();
    let error = pager
        .ensure_pages(TEMPORARY_RESERVATION / PAGE_SIZE_U64 + 1)
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::OutOfMemory);
}

/// The fix of the T1 review (L5, R4-unaligned-commit): a reservation commits lengths that do not end on a page of
/// the system, from the start of the system page that holds its first byte not committed yet, and every committed
/// byte reads zero and can be written.
#[test]
fn a_reservation_commits_lengths_that_do_not_end_on_a_system_page() {
    let mut reservation = sys::Reservation::new(1 << 20).unwrap();
    for len in [100, 5000, 3 * 4096 + 1, 1 << 20] {
        let before = reservation.committed();
        reservation.commit(len).unwrap();
        assert_eq!(reservation.committed(), len);
        // SAFETY: the first `len` bytes of the reservation are committed and nothing else uses it.
        let bytes = unsafe { std::slice::from_raw_parts_mut(reservation.ptr().as_ptr(), len) };
        assert!(bytes[before..].iter().all(|&b| b == 0), "committed zeroed");
        bytes[before..].fill(7);
        assert!(bytes.iter().all(|&b| b == 7));
    }
}

/// D3: the growths of a temporary store keep the growth steps (P11) and report the committed memory as its size
/// (P12), with every page zeroed until written.
#[test]
fn a_temporary_store_grows_by_the_growth_steps_and_reads_zeroed_pages() {
    let pager = Pager::open_temporary(&options()).unwrap();
    let mut len = INITIAL_SIZE;
    for _ in 0..4 {
        pager.ensure_pages(len / PAGE_SIZE_U64 + 1).unwrap();
        len = growth_target(len, len + PAGE_SIZE_U64);
        assert_eq!(pager.info().size_bytes, len);
    }
    for page in HEADER_PAGES..pager.page_count() {
        assert!(pager.page_is_blank(page), "page {page}");
    }
}

#[cfg(windows)]
#[test]
fn store_file_names_are_case_insensitive_on_windows() {
    let tmp = tempfile::tempdir().unwrap();
    Pager::open(tmp.path(), &options())
        .unwrap()
        .close()
        .unwrap();
    fs::rename(tmp.path().join(DATA_FILE), tmp.path().join("KRUMMI.DATA")).unwrap();
    Pager::open(tmp.path(), &options())
        .unwrap()
        .close()
        .unwrap();
    let leftover = tempfile::tempdir().unwrap();
    fs::write(leftover.path().join("Krummi.Data.New"), b"half").unwrap();
    Pager::open(leftover.path(), &options())
        .unwrap()
        .close()
        .unwrap();
}

/// S1 of the fork-safe lock: a child process spawned while the store is open does not keep it locked. The
/// child signals once it is between fork and exec, where it holds copies of the parent's descriptors, and
/// stays there for two seconds while the parent drops and reopens the store.
#[cfg(unix)]
#[test]
fn a_child_process_spawned_while_the_store_is_open_does_not_keep_it_locked() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::CommandExt;
    use std::time::Duration;
    let tmp = tempfile::tempdir().unwrap();
    let pager = Pager::open(tmp.path(), &options()).unwrap();
    let (mut parent_end, child_end) = UnixStream::pair().unwrap();
    let spawner = std::thread::spawn(move || {
        let mut command = Command::new("true");
        // SAFETY: the closure only writes one byte to a socket and sleeps, both plain system calls that are
        // safe between fork and exec.
        unsafe {
            command.pre_exec(move || {
                (&child_end).write_all(b"x")?;
                std::thread::sleep(Duration::from_secs(2));
                Ok(())
            });
        }
        command.status().unwrap()
    });
    let mut signal = [0u8; 1];
    parent_end.read_exact(&mut signal).unwrap();
    drop(pager);
    let reopened = Pager::open(tmp.path(), &options());
    assert!(spawner.join().unwrap().success());
    reopened.unwrap().close().unwrap();
}

/// S2 of the fork-safe lock: a symbolic link to the store's folder leads to the same store, in this process
/// and in another one.
#[cfg(unix)]
#[test]
fn a_symlink_to_the_store_folder_is_the_same_store() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("store");
    let alias = tmp.path().join("alias");
    let pager = Pager::open(&folder, &options()).unwrap();
    std::os::unix::fs::symlink(&folder, &alias).unwrap();
    assert_eq!(
        Pager::open(&alias, &options()).err().unwrap().kind(),
        ErrorKind::StoreInUse
    );
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "pager::tests::child_helper_try_open",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(TRY_OPEN_ENV, &alias)
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&output.stdout).contains("TRY_OPEN=StoreInUse"));
    pager.close().unwrap();
}

/// A creation whose lock fails for an I/O reason leaves no `krummi.data.new` behind (R3-001 and
/// R3-cleanup-wiring-untested of the reviews).
#[test]
fn a_creation_that_cannot_lock_leaves_nothing_behind() {
    let tmp = tempfile::tempdir().unwrap();
    fail(Op::Lock, 0, io::ErrorKind::Other);
    let error = Pager::open(tmp.path(), &options()).err().unwrap();
    faults::reset();
    assert_eq!(error.kind(), ErrorKind::Io, "{error}");
    assert!(names(tmp.path()).is_empty(), "{:?}", names(tmp.path()));
    assert_only_a_complete_store(tmp.path());
}

/// When another opener holds the file a creation just made (it took it for a leftover), the creation reports
/// "Store in use" and leaves the file to that opener, which removes it (R3-inuse-branch-coverage-dropped).
#[test]
fn a_creation_whose_file_another_opener_holds_leaves_it_to_that_opener() {
    let tmp = tempfile::tempdir().unwrap();
    fail(Op::Lock, 0, io::ErrorKind::WouldBlock);
    let error = Pager::open(tmp.path(), &options()).err().unwrap();
    faults::reset();
    assert_eq!(error.kind(), ErrorKind::StoreInUse, "{error}");
    assert_eq!(names(tmp.path()), vec![NEW_DATA_FILE.to_owned()]);
    assert_only_a_complete_store(tmp.path());
}

const TRY_OPEN_ENV: &str = "KRUMMI_TEST_TRY_OPEN";

/// S2 of the fork-safe lock: a failed second open in the same process does not release the lock, so another
/// process still finds the store in use.
#[test]
fn a_failed_second_open_in_the_same_process_keeps_the_store_locked() {
    let tmp = tempfile::tempdir().unwrap();
    let pager = Pager::open(tmp.path(), &options()).unwrap();
    for _ in 0..3 {
        let error = Pager::open(tmp.path(), &options()).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::StoreInUse);
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "pager::tests::child_helper_try_open",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(TRY_OPEN_ENV, tmp.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("TRY_OPEN=StoreInUse"), "{stdout}");
    pager.close().unwrap();
}

/// Helper run in a child process by the test above: tries to open the store and prints the outcome.
#[test]
fn child_helper_try_open() {
    let Some(folder) = std::env::var_os(TRY_OPEN_ENV) else {
        return;
    };
    match Pager::open(Path::new(&folder), &options()) {
        Ok(_) => println!("TRY_OPEN=Ok"),
        Err(e) => println!("TRY_OPEN={:?}", e.kind()),
    }
}

/// I1 and I4 of the remembered page integrity PRD: a run read by a read transaction is remembered with every page of
/// it, so rewriting only one of its interior pages makes the next read check the run again.
#[test]
fn rewriting_an_interior_page_of_a_run_makes_it_checked_again() {
    let mut pager = Pager::open_temporary(&options()).unwrap();
    let first = HEADER_PAGES + 4;
    pager.ensure_pages(first + 3).unwrap();
    let mut run = vec![7u8; 3 * PAGE_SIZE];
    format::seal_run(first, &mut run);
    pager.write_run(first, &run).unwrap();

    let checks = |pager: &Pager| pager.integrity_checks();
    let before = checks(&pager);
    pager.run_with(first, 3, Integrity::UseRemembered).unwrap();
    assert_eq!(checks(&pager), before + 1, "the first read checks it");
    pager.run_with(first, 3, Integrity::UseRemembered).unwrap();
    assert_eq!(checks(&pager), before + 1, "remembered");
    assert!(pager.is_run_remembered(first, 3));
    assert!(pager.is_remembered(first + 1) && pager.is_remembered(first + 2));

    pager.write_run(first + 2, &run[2 * PAGE_SIZE..]).unwrap();
    assert!(pager.is_remembered(first + 1) && !pager.is_remembered(first + 2));
    assert!(!pager.is_run_remembered(first, 3));
    pager.run_with(first, 3, Integrity::UseRemembered).unwrap();
    assert_eq!(checks(&pager), before + 2, "checked again");

    // An interior page of the remembered run, read as a page of its own through a bad reference, is checked.
    let damage = pager
        .run_with(first + 1, 1, Integrity::UseRemembered)
        .unwrap_err();
    assert_eq!(damage.kind(), ErrorKind::Damaged);
    assert_eq!(checks(&pager), before + 3);
}

/// I1 of the remembered page integrity PRD: a remembered run is remembered as one run of exactly its length, so its
/// first page read alone, or a shorter run from it, is checked as before and fails; so does a read of no pages, under
/// every policy.
#[test]
fn a_remembered_run_does_not_vouch_for_another_extent() {
    let mut pager = Pager::open_temporary(&options()).unwrap();
    let first = HEADER_PAGES + 4;
    pager.ensure_pages(first + 4).unwrap();
    let mut run = vec![7u8; 3 * PAGE_SIZE];
    format::seal_run(first, &mut run);
    pager.write_run(first, &run).unwrap();
    pager.run_with(first, 3, Integrity::UseRemembered).unwrap();
    assert!(pager.is_run_remembered(first, 3));

    for count in [0, 1, 2] {
        for integrity in [Integrity::Check, Integrity::UseRemembered] {
            let error = pager.run_with(first, count, integrity).unwrap_err();
            assert_eq!(
                error.kind(),
                ErrorKind::Damaged,
                "{count} pages, {integrity:?}"
            );
        }
    }
    assert!(
        pager
            .page_and_code_with(first, Integrity::UseRemembered)
            .is_err()
    );
    assert!(
        pager.is_run_remembered(first, 3),
        "the run itself stays remembered"
    );

    // A longer run from its first page, and a run from one of its interior pages, are checked and fail.
    for (from, count) in [(first, 4), (first + 1, 2)] {
        let checks = pager.integrity_checks();
        let error = pager
            .run_with(from, count, Integrity::UseRemembered)
            .unwrap_err();
        assert_eq!(
            error.kind(),
            ErrorKind::Damaged,
            "{count} pages from {from}"
        );
        assert_eq!(pager.integrity_checks(), checks + 1, "checked");
    }

    // Its first page rewritten alone with the same bytes: the run is forgotten and checked again, and passes.
    pager.write_run(first, &run[..PAGE_SIZE]).unwrap();
    assert!(!pager.is_run_remembered(first, 3));
    let checks = pager.integrity_checks();
    pager.run_with(first, 3, Integrity::UseRemembered).unwrap();
    assert_eq!(pager.integrity_checks(), checks + 1);
    assert!(pager.is_run_remembered(first, 3));

    // Its first page rewritten alone, as a page of its own: the run is checked again, and fails.
    let mut page = vec![9u8; PAGE_SIZE];
    format::seal_run(first, &mut page);
    pager.write_run(first, &page).unwrap();
    assert!(!pager.is_run_remembered(first, 3));
    let checks = pager.integrity_checks();
    let error = pager
        .run_with(first, 3, Integrity::UseRemembered)
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Damaged);
    assert_eq!(pager.integrity_checks(), checks + 1);
}
