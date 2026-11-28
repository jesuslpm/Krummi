//! A counting allocator for the tests of budgets (AC-CS6 of the queries PRD): it forwards every call to the system's
//! allocator and, while a count is open, records the most bytes live above where the count started and the largest
//! single allocation. A test installs it with `#[global_allocator]` in a test binary of its own, so that no other
//! test allocates while it counts.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// The system's allocator, counting.
pub struct CountingAllocator {
    live: AtomicUsize,
    base: AtomicUsize,
    peak: AtomicUsize,
    largest: AtomicUsize,
    counting: AtomicBool,
}

/// What a count recorded: the most bytes live above its start, and the largest allocation, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counted {
    pub peak: usize,
    pub largest: usize,
}

impl CountingAllocator {
    pub const fn new() -> Self {
        CountingAllocator {
            live: AtomicUsize::new(0),
            base: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            largest: AtomicUsize::new(0),
            counting: AtomicBool::new(false),
        }
    }

    /// What `f` allocated while it ran.
    pub fn count<T>(&self, f: impl FnOnce() -> T) -> (T, Counted) {
        let live = self.live.load(Ordering::SeqCst);
        self.base.store(live, Ordering::SeqCst);
        self.peak.store(live, Ordering::SeqCst);
        self.largest.store(0, Ordering::SeqCst);
        self.counting.store(true, Ordering::SeqCst);
        let out = f();
        self.counting.store(false, Ordering::SeqCst);
        let counted = Counted {
            peak: self
                .peak
                .load(Ordering::SeqCst)
                .saturating_sub(self.base.load(Ordering::SeqCst)),
            largest: self.largest.load(Ordering::SeqCst),
        };
        (out, counted)
    }

    fn allocated(&self, size: usize) {
        let live = self
            .live
            .fetch_add(size, Ordering::Relaxed)
            .wrapping_add(size);
        if self.counting.load(Ordering::Relaxed) {
            self.peak.fetch_max(live, Ordering::Relaxed);
            self.largest.fetch_max(size, Ordering::Relaxed);
        }
    }

    fn freed(&self, size: usize) {
        self.live.fetch_sub(size, Ordering::Relaxed);
    }
}

impl Default for CountingAllocator {
    fn default() -> Self {
        Self::new()
    }
}

// SAFETY: every call goes to `System` with the caller's arguments unchanged, so the allocator keeps `System`'s
// contract; the counters are atomics that never touch the memory handed out.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract for `alloc` is `System.alloc`'s.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            self.allocated(layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract for `alloc_zeroed` is `System.alloc_zeroed`'s.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            self.allocated(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` was allocated by this allocator, that is by `System`, with `layout`.
        unsafe { System.dealloc(ptr, layout) };
        self.freed(layout.size());
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: `ptr` was allocated by `System` with `layout`, and the caller's contract for `realloc` is
        // `System.realloc`'s.
        let moved = unsafe { System.realloc(ptr, layout, new_size) };
        if !moved.is_null() {
            self.freed(layout.size());
            self.allocated(new_size);
        }
        moved
    }
}
