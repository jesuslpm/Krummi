//! B+ trees of Krummi (module 5, D1 and D4 of the trees and key operations execution): ordered maps from keys of
//! 1 to [`MAX_KEY`] bytes to values of 0 to [`MAX_VALUE`] bytes, stored in slotted node pages through the page API
//! of `krummi-tx`. A tree is known by its root page; the layers above keep it (the catalog in a meta slot, each
//! tree in the catalog, see [`catalog`]). Fixed-size trees, with integer keys and values of one length, have dense
//! nodes of their own format and the same rules (see [`fixed`]).
//!
//! A value whose entry would not fit twice in a leaf lives off its leaf, in a value run of contiguous pages that the
//! transaction reserves for it (D2, D6 and D7 of the large values execution). Runs are never changed: overwriting
//! such a value stores a new run and frees the old one, in the same write. Reading returns a run's value as one
//! sequence without copying it (V2). Freeing a value reads its leaf, never its run (V7), so a damaged value can
//! always be removed, replaced, or dropped with its tree.
//!
//! A changed node keeps its page number, because the transaction copies a page on its first change (T14), so no
//! path is copied. An insertion that overflows a node splits it by bytes into halves, up to a new root, unless it
//! falls past the node's last cell: then the node keeps its cells and a new sibling starts with the new one, so
//! keys added in increasing order fill their nodes instead of leaving them half full; a removal
//! or an overwrite that leaves a node under a quarter full merges it with a sibling when both fit in one page, and
//! a branch root left with one child is replaced by it. A node left without entries (a leaf, or a branch whose only
//! child went away) is freed and leaves its parent, so no leaf but the root is ever empty. Operations that end up
//! changing nothing (adding a key that is there, removing one that is not) touch no page, so they are not changes
//! for the commit (T10).
//!
//! Every node is checked when the tree code reads it: a page whose checksum is valid but whose layout is not
//! consistent, or a child that is not a data page or not one level below its parent, fails with the damage class
//! and the page number (G6, A9), and in a write it is the transaction's failure (T11). The node accessors then stay
//! within the page without checking again. A layout that passed is not checked again while the content it covers
//! stays the same: a verified content of the store while the store is open, and a node a write changed until its
//! next change in that write (see [`node_at_with`]). A leaf where a write only overwrote values in the leaf with others
//! of the same length keeps the check of the node it copied (Q3 of the written pages PRD): those overwrites go through
//! [`WriteTransaction::page_mut_same_layout`], every other change through `page_mut`.
//!
//! The memory an operation needs besides pages (the copy of a node that splits or merges, its cells, a separator
//! key, the children of a node freed, the list of trees) is reserved through [`reserve`]: running out of it fails
//! the operation with the out-of-memory class instead of aborting the process (P13), and in a write it is the
//! transaction's failure (T11). Reading an entry reserves nothing.
//!
//! The crate does not validate sizes: the public API does (B7). Its operations panic on a key or a value out of
//! range, a misuse of the engine.

pub mod catalog;
pub mod fixed;
#[cfg(test)]
mod fixed_tests;
pub mod multi;
#[cfg(test)]
mod multi_tests;
mod node;
mod range;
#[cfg(test)]
mod tests;

use std::ops::Bound;

use krummi_tx::{
    Error, PAYLOAD_SIZE, PageCheck, ReadTransaction, Result, WriteTransaction, run_pages,
};
use node::{MAX_BRANCH_CELL, MAX_LEAF_CELL, UNDERFULL, Value};
pub use node::{MAX_KEY, MAX_VALUE};
pub use range::{Interval, Range};

/// Read access to pages and meta slots, shared by read and write transactions.
pub trait PageSource {
    /// The payload of page `page_number` as the transaction sees it, without copying it (D11).
    fn page(&self, page_number: u64) -> Result<&[u8]>;

    /// The payload of page `page_number`, as [`page`](Self::page), with what its read tells about its layout check:
    /// the integrity code stored in the page as read, which this read verified or a read of this opening already did
    /// (I2 of the remembered page integrity PRD, S2 of the writer checks PRD); for a page the write transaction
    /// changed, whether its layout passed the check since its last change (S1 of the writer checks PRD); for a version
    /// of the scratch area, whether its layout passed the check since it was published (U1 of the version checks
    /// PRD); or nothing, for a source that cannot tell.
    fn page_and_check(&self, page_number: u64) -> Result<(&[u8], PageCheck<'_>)> {
        Ok((self.page(page_number)?, PageCheck::Unverified))
    }

    /// Whether the content of page `page_number` with integrity code `code` already passed the layout check while the
    /// store is open (C1, C2).
    fn is_checked(&self, page_number: u64, code: u64) -> bool {
        let _ = (page_number, code);
        false
    }

    /// Remembers that the content of page `page_number` with integrity code `code` passed the layout check (C1, C2).
    fn remember_checked(&self, page_number: u64, code: u64) {
        let _ = (page_number, code);
    }

    /// Whether the content of page `page_number` with integrity code `code`, remembered as checked, kept that check from
    /// the page it was copied from without a check of its own (Q3 of the written pages PRD); only debug builds tell,
    /// for Q4.
    fn layout_kept(&self, page_number: u64, code: u64) -> bool {
        let _ = (page_number, code);
        false
    }

    /// Reports the layout check of page `page_number`, read without a verified integrity code as `check` says, and
    /// whether it `passed`: a version of the scratch area remembers a pass while it stays there (U1 of the version
    /// checks PRD).
    fn layout_checked(&self, page_number: u64, check: PageCheck<'_>, passed: bool) {
        let _ = (page_number, check, passed);
    }

    /// The content of the value run of `count` pages from page `first` as the transaction sees it, after the run's
    /// header, as one sequence without copying it (V2).
    fn run(&self, first: u64, count: u64) -> Result<&[u8]>;

    /// As [`run`](Self::run), without checking the run's integrity where the source can skip it (ST1 of the statistics
    /// PRD); otherwise as `run`.
    fn run_unchecked(&self, first: u64, count: u64) -> Result<&[u8]> {
        self.run(first, count)
    }

    /// Meta slot `slot` as the transaction sees it.
    fn slot(&self, slot: usize) -> Result<u64>;

    /// Whether page `page_number` may hold a tree's data, checked before following a page number read from a page.
    fn may_hold_data(&self, page_number: u64) -> bool;

    /// Whether the value run of `count` pages from page `first` may hold a tree's data, checked before reading or
    /// freeing a run named in a leaf.
    fn may_hold_run(&self, first: u64, count: u64) -> bool;

    /// Asks for page `page_number` to be brought into the processor's caches, for a read soon after: a hint that
    /// reads, checks and counts nothing. A source that cannot tell where the page is does nothing.
    fn prefetch(&self, page_number: u64) {
        let _ = page_number;
    }

    /// Asks the system to read `pages` from the disk ahead of their reads: a hint that reads, checks and counts
    /// nothing. Whether the source asks anything: one that cannot does nothing and says so.
    fn will_need(&self, pages: &[u64]) -> bool {
        let _ = pages;
        false
    }

    /// Whether each of `pages` is in memory, so that reading it waits for no disk, as the system tells without reading
    /// it; `None` where the source cannot tell.
    fn in_memory(&self, pages: &[u64]) -> Option<Vec<bool>> {
        let _ = pages;
        None
    }

    /// The damage error of page `page_number`, inconsistent although its checksum is valid; in a write it is the
    /// transaction's failure (T11).
    fn damaged(&self, page_number: u64) -> Error;

    /// `error`, the failure of an operation of the tree code; in a write it becomes the transaction's failure (T11).
    fn fail(&self, error: Error) -> Error;
}

impl PageSource for ReadTransaction<'_> {
    fn page(&self, page_number: u64) -> Result<&[u8]> {
        ReadTransaction::page(self, page_number)
    }

    fn page_and_check(&self, page_number: u64) -> Result<(&[u8], PageCheck<'_>)> {
        ReadTransaction::page_and_check(self, page_number)
    }

    fn layout_checked(&self, _: u64, check: PageCheck<'_>, passed: bool) {
        if let PageCheck::Version { mark, .. } = check {
            ReadTransaction::version_checked(self, mark, passed);
        }
    }

    fn is_checked(&self, page_number: u64, code: u64) -> bool {
        ReadTransaction::is_checked(self, page_number, code)
    }

    fn remember_checked(&self, page_number: u64, code: u64) {
        ReadTransaction::remember_checked(self, page_number, code);
    }

    fn layout_kept(&self, page_number: u64, code: u64) -> bool {
        ReadTransaction::layout_kept(self, page_number, code)
    }

    fn prefetch(&self, page_number: u64) {
        ReadTransaction::prefetch(self, page_number);
    }

    fn will_need(&self, pages: &[u64]) -> bool {
        ReadTransaction::will_need(self, pages);
        true
    }

    fn in_memory(&self, pages: &[u64]) -> Option<Vec<bool>> {
        ReadTransaction::in_memory(self, pages)
    }

    fn run(&self, first: u64, count: u64) -> Result<&[u8]> {
        ReadTransaction::run(self, first, count)
    }

    fn run_unchecked(&self, first: u64, count: u64) -> Result<&[u8]> {
        ReadTransaction::run_unchecked(self, first, count)
    }

    fn slot(&self, slot: usize) -> Result<u64> {
        ReadTransaction::slot(self, slot)
    }

    fn may_hold_data(&self, page_number: u64) -> bool {
        ReadTransaction::may_hold_data(self, page_number)
    }

    fn may_hold_run(&self, first: u64, count: u64) -> bool {
        ReadTransaction::may_hold_run(self, first, count)
    }

    fn damaged(&self, page_number: u64) -> Error {
        ReadTransaction::damaged(self, page_number)
    }

    fn fail(&self, error: Error) -> Error {
        error
    }
}

impl PageSource for WriteTransaction<'_> {
    fn page(&self, page_number: u64) -> Result<&[u8]> {
        WriteTransaction::page(self, page_number)
    }

    fn page_and_check(&self, page_number: u64) -> Result<(&[u8], PageCheck<'_>)> {
        WriteTransaction::page_and_check(self, page_number)
    }

    fn is_checked(&self, page_number: u64, code: u64) -> bool {
        WriteTransaction::is_checked(self, page_number, code)
    }

    fn remember_checked(&self, page_number: u64, code: u64) {
        WriteTransaction::remember_checked(self, page_number, code);
    }

    fn layout_kept(&self, page_number: u64, code: u64) -> bool {
        WriteTransaction::layout_kept(self, page_number, code)
    }

    fn layout_checked(&self, page_number: u64, check: PageCheck<'_>, passed: bool) {
        WriteTransaction::layout_checked(self, page_number, check, passed);
    }

    fn run(&self, first: u64, count: u64) -> Result<&[u8]> {
        WriteTransaction::run(self, first, count)
    }

    fn run_unchecked(&self, first: u64, count: u64) -> Result<&[u8]> {
        WriteTransaction::run_unchecked(self, first, count)
    }

    fn slot(&self, slot: usize) -> Result<u64> {
        WriteTransaction::slot(self, slot)
    }

    fn may_hold_data(&self, page_number: u64) -> bool {
        WriteTransaction::may_hold_data(self, page_number)
    }

    fn may_hold_run(&self, first: u64, count: u64) -> bool {
        WriteTransaction::may_hold_run(self, first, count)
    }

    fn damaged(&self, page_number: u64) -> Error {
        WriteTransaction::damaged(self, page_number)
    }

    fn fail(&self, error: Error) -> Error {
        WriteTransaction::fail(self, error)
    }
}

/// Reserves room for `additional` more elements in `vec` for an operation in `tx`: running out of memory fails it
/// with the out-of-memory class instead of aborting the process (P13), the transaction's failure in a write (T11).
pub fn reserve<S: PageSource + ?Sized, T>(
    tx: &S,
    vec: &mut Vec<T>,
    additional: usize,
) -> Result<()> {
    krummi_tx::try_reserve(vec, additional).map_err(|error| tx.fail(error))
}

/// A copy of `bytes`, reserved as [`reserve`] does.
pub fn copy<S: PageSource + ?Sized>(tx: &S, bytes: &[u8]) -> Result<Vec<u8>> {
    let mut copy = Vec::new();
    reserve(tx, &mut copy, bytes.len())?;
    copy.extend_from_slice(bytes);
    Ok(copy)
}

/// A copy of `text`, reserved as [`reserve`] does.
pub fn copy_str<S: PageSource + ?Sized>(tx: &S, text: &str) -> Result<String> {
    Ok(String::from_utf8(copy(tx, text.as_bytes())?).expect("a copy of a str is UTF-8"))
}

/// A node format: the check of its layout and the kinds of its leaves and branches, the first byte of a node. Every
/// format keeps the level in the second byte (D2 of the fixed-size trees execution).
pub(crate) struct Format {
    pub(crate) is_valid: fn(&[u8]) -> bool,
    pub(crate) kinds: [u8; 2],
}

/// The slotted nodes of the normal and multi-value trees.
const SLOTTED: Format = Format {
    is_valid: node::is_valid,
    kinds: [node::LEAF, node::BRANCH],
};

/// The payload of slotted node `page`, checked as [`node_at_with`] does.
fn node_at<S: PageSource + ?Sized>(tx: &S, page: u64, level: Option<u8>) -> Result<&[u8]> {
    node_at_with(tx, page, level, &SLOTTED)
}

/// The payload of node `page` of `format`, checked: a data page with a consistent layout (see [`node::is_valid`]
/// and [`fixed::is_valid`]) and, when `level` is given, at that level. A child is read one level below its parent,
/// so no path loops. Otherwise it fails with the damage class and the number of the page it was asked for, as when
/// its checksum fails (G6).
///
/// The layout of a content whose integrity code was verified, by its read or by an earlier one of the opening (I2 of
/// the remembered page integrity PRD), is checked once while the store is open:
/// a content that passes is remembered by its page number and code, and a later read of the same content does not
/// check it again (C1–C3 of the remembered node layout check PRD). The nodes of every format share that memory,
/// which does not know their format, so every read checks the kind against the format: a remembered node of
/// another format is damage (X14). A node the write transaction changed never uses that memory, although it keeps
/// the integrity code of the page it was copied from, and its layout is not checked: later transactions check what
/// the transaction committed on their first read (H1 of the commit checks PRD); its kind and level are checked on
/// every read, as for every node. A version of the
/// scratch area is checked on its first read, and a pass is remembered by the version while it stays there, for every
/// transaction (U1 of the version checks PRD); that memory does not know the format either. A leaf that a write only
/// changed by overwriting values with others of the same length keeps the check of the node it was copied from, as a
/// version and, once the transfer writes it, in the store (Q2, Q3 of the written pages PRD); debug builds check its
/// layout on every read anyway, outside the count of layout checks (Q4). Every other check runs on every read.
pub(crate) fn node_at_with<'t, S: PageSource + ?Sized>(
    tx: &'t S,
    page: u64,
    level: Option<u8>,
    format: &Format,
) -> Result<&'t [u8]> {
    if !tx.may_hold_data(page) {
        return Err(tx.damaged(page));
    }
    let (node, check) = tx.page_and_check(page)?;
    let layout = match check {
        // A content that kept its check from a same-length overwrite (Q3 of the written pages PRD) is checked anyway in
        // debug builds, like the nodes a write changed, without remembering anything (Q4).
        PageCheck::Verified(code) if tx.is_checked(page, code) => {
            !cfg!(debug_assertions) || !tx.layout_kept(page, code) || (format.is_valid)(node)
        }
        PageCheck::Verified(code) => {
            let valid = (format.is_valid)(node);
            if valid {
                tx.remember_checked(page, code);
            }
            valid
        }
        // The transaction never checks the nodes it changed; later transactions check what it committed on their
        // first read (H1 of the commit checks PRD). Debug builds check them on every read, like Voron's `VALIDATE`
        // (annotation of 2026-11-09 to H1), outside the record of layout checks.
        PageCheck::Changed => !cfg!(debug_assertions) || (format.is_valid)(node),
        PageCheck::Version {
            checked: true,
            kept,
            ..
        } => !(cfg!(debug_assertions) && kept) || (format.is_valid)(node),
        PageCheck::Version { checked: false, .. } | PageCheck::Unverified => {
            let valid = (format.is_valid)(node);
            tx.layout_checked(page, check, valid);
            valid
        }
    };
    if layout
        && format.kinds.contains(&node[0])
        && level.is_none_or(|level| node::level(node) == level)
    {
        Ok(node)
    } else {
        Err(tx.damaged(page))
    }
}

/// The level of the children of a checked branch, of either format.
fn child_level(branch: &[u8]) -> Option<u8> {
    Some(node::level(branch) - 1)
}

/// As [`resolve`], without checking the run's integrity: only the pages the caller touches are read (ST1 of the
/// statistics PRD).
fn resolve_unchecked<'t, S: PageSource + ?Sized>(tx: &'t S, value: Value<'t>) -> Result<&'t [u8]> {
    match value {
        Value::Inline(bytes) => Ok(bytes),
        Value::Run { first, len } => {
            let count = run_pages(len);
            if !tx.may_hold_run(first, count) {
                return Err(tx.damaged(first));
            }
            let run = tx.run_unchecked(first, count)?;
            // A damaged run's length is bounded by its pages, never past them.
            Ok(&run[..(len as usize).min(run.len())])
        }
    }
}

/// The bytes of a leaf entry's value: in its leaf, or its run's, without copying them (V2). A run named in a leaf
/// that cannot be one, or whose pages are damaged, fails with the damage class and the run's first page (G6, V7).
pub(crate) fn resolve<'t, S: PageSource + ?Sized>(tx: &'t S, value: Value<'t>) -> Result<&'t [u8]> {
    match value {
        Value::Inline(bytes) => Ok(bytes),
        Value::Run { first, len } => {
            let count = run_pages(len);
            if !tx.may_hold_run(first, count) {
                return Err(tx.damaged(first));
            }
            // A checked leaf names values of up to `MAX_VALUE` bytes, which their run holds.
            Ok(&tx.run(first, count)?[..len as usize])
        }
    }
}

/// Frees the run of a value off its leaf, from page `first` with `len` bytes, without reading it (V7).
fn free_run(tx: &mut WriteTransaction<'_>, first: u64, len: u64) -> Result<()> {
    let count = run_pages(len);
    if !tx.may_hold_run(first, count) {
        return Err(tx.damaged(first));
    }
    tx.free(first, count)
}

/// Frees the runs of the values off their leaf among the entries `indexes` of the checked leaf at `page`. Freeing
/// a run needs the transaction mutably, so the leaf is looked up again after each run it frees; a leaf without
/// values off it is looked up once.
fn free_runs(
    tx: &mut WriteTransaction<'_>,
    page: u64,
    indexes: std::ops::Range<usize>,
) -> Result<()> {
    let end = indexes.end;
    let mut next = node::next_run(tx.page(page)?, indexes);
    while let Some((index, first, len)) = next {
        free_run(tx, first, len)?;
        next = node::next_run(tx.page(page)?, index + 1..end);
    }
    Ok(())
}

/// Writes the leaf cell of `key` and `value` into `buf` and returns its length: with the value, when the cell fits
/// under the leaf's threshold, or else with the place of a new value run that holds it (D2, D7).
fn encode_entry(
    tx: &mut WriteTransaction<'_>,
    buf: &mut [u8],
    key: &[u8],
    value: &[u8],
) -> Result<usize> {
    if node::fits_inline(key.len(), value.len()) {
        return Ok(node::encode_leaf(buf, key, Value::Inline(value)));
    }
    let len = value.len() as u64;
    let (first, run) = tx.allocate_value_run(run_pages(len))?;
    run[..value.len()].copy_from_slice(value);
    Ok(node::encode_leaf(buf, key, Value::Run { first, len }))
}

/// A test hook, not part of the engine's interface: the longest value that an entry with a key of `key_len` bytes
/// keeps in its leaf, the leaf's threshold (D7); a longer one lives off its leaf (tests take the threshold from it).
#[doc(hidden)]
pub fn max_inline_value(key_len: usize) -> usize {
    MAX_LEAF_CELL.saturating_sub(node::LEAF_CELL_HEADER + key_len)
}

/// A test hook, not part of the engine's interface: the value run of `key` in the tree at `root`, its first page
/// and its number of pages, or `None` when the key is not there or its value is in its leaf (tests use it to find a
/// value's pages).
#[doc(hidden)]
pub fn run_of<S: PageSource + ?Sized>(tx: &S, root: u64, key: &[u8]) -> Result<Option<(u64, u64)>> {
    let (_, node) = descend(tx, root, key)?;
    Ok(
        match node::search(node, key).map(|i| node::value(node, i)) {
            Ok(Value::Run { first, len }) => Some((first, run_pages(len))),
            _ => None,
        },
    )
}

/// What an operation that may change a tree did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Update {
    /// The tree's root page afterwards: it changes when the root splits or collapses.
    pub root: u64,
    /// Whether the number of entries changed: [`set`] stored a new key, [`try_add`] added it, [`remove`] removed it.
    pub count_changed: bool,
}

/// Creates an empty tree and returns its root page.
pub fn create(tx: &mut WriteTransaction<'_>) -> Result<u64> {
    let root = tx.allocate()?;
    node::init(tx.page_mut(root)?, 0, 0);
    Ok(root)
}

/// The value of `key` in the tree at `root`, borrowed from the transaction without copying it (D11).
#[inline]
pub fn get<'t, S: PageSource + ?Sized>(
    tx: &'t S,
    root: u64,
    key: &[u8],
) -> Result<Option<&'t [u8]>> {
    Ok(get_located(tx, root, key)?.map(|(value, _)| value))
}

/// The leaf where [`get_near`] looked its last key up, and how often the leaf served the lookups before: one for each
/// tree and snapshot.
#[derive(Debug, Clone, Copy, Default)]
pub struct Near<'t> {
    leaf: &'t [u8],
    /// The place after the last key found.
    next: usize,
    /// How many lookups walk the tree before one tries `leaf` again.
    wait: u8,
    /// The `wait` of the next miss.
    back_off: u8,
}

/// As [`get`], for many lookups of one tree in one snapshot: a key on the leaf of the one before, kept in `near`, is
/// found without walking the tree. A single miss, as when keys in order pass to the next leaf, changes nothing; after
/// more in a row, 1, 3, 7 and up to 63 lookups walk the tree before one tries the leaf again, so that keys in no order
/// hardly pay for it.
#[inline]
pub fn get_near<'t, S: PageSource + ?Sized>(
    tx: &'t S,
    root: u64,
    key: &[u8],
    near: &mut Near<'t>,
) -> Result<Option<&'t [u8]>> {
    if near.wait > 0 {
        near.wait -= 1;
    } else if !near.leaf.is_empty() {
        let (leaf, count) = (near.leaf, node::count(near.leaf));
        let found = if near.next < count && node::key(leaf, near.next) == key {
            Some(Ok(near.next))
        } else if count > 0 && node::key(leaf, 0) <= key && key <= node::key(leaf, count - 1) {
            Some(node::search(leaf, key))
        } else {
            None
        };
        if let Some(found) = found {
            near.back_off = 0;
            let Ok(index) = found else {
                return Ok(None);
            };
            near.next = index + 1;
            return Ok(Some(resolve(tx, node::value(leaf, index))?));
        }
        near.wait = near.back_off;
        near.back_off = (near.back_off * 2 + 1).min(63);
    }
    let (_, leaf) = descend(tx, root, key)?;
    near.leaf = leaf;
    let Ok(index) = node::search(leaf, key) else {
        return Ok(None);
    };
    near.next = index + 1;
    Ok(Some(resolve(tx, node::value(leaf, index))?))
}

/// Where a key is or would be in a tree, as [`place_of`] found it: the branch over its leaf, the leaf's place under it,
/// the key's place in the leaf and how many entries the leaf has; and whether the key's value lives off the leaf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    branch: u64,
    child: usize,
    index: usize,
    count: usize,
    off_leaf: bool,
}

impl Place {
    /// How many entries the leaf has.
    pub fn entries(self) -> usize {
        self.count
    }

    /// Whether the tree has the key and keeps its value off the leaf, in a value run.
    pub fn off_leaf(self) -> bool {
        self.off_leaf
    }

    /// Whether a scan that goes from one place to the other reads hardly any leaf in vain, in either direction: both are
    /// in one leaf, or in two neighbours under one branch with at most `between` entries between them, as the next row is
    /// when a leaf holds a few large ones. Neighbours under two branches do not count.
    pub fn is_near(self, other: Place, between: usize) -> bool {
        let (left, right) = if self.child <= other.child {
            (self, other)
        } else {
            (other, self)
        };
        left.branch == right.branch
            && (left.child == right.child
                || (left.child + 1 == right.child
                    && left.count.saturating_sub(left.index + 1) + right.index <= between))
    }
}

/// The place of `key` in the tree at `root`, whether the tree has it or not.
pub fn place_of<S: PageSource + ?Sized>(tx: &S, root: u64, key: &[u8]) -> Result<Place> {
    let (mut page, mut level, mut branch, mut child) = (root, None, root, 0);
    loop {
        let node = node_at(tx, page, level)?;
        if node::is_leaf(node) {
            let found = node::search(node, key);
            let off_leaf = found.is_ok_and(|at| matches!(node::value(node, at), Value::Run { .. }));
            let (Ok(index) | Err(index)) = found;
            return Ok(Place {
                branch,
                child,
                index,
                count: node::count(node),
                off_leaf,
            });
        }
        level = child_level(node);
        (branch, child) = (page, node::child_index(node, key));
        page = node::child(node, child);
    }
}

/// Where a value of a tree is on its leaf, as [`get_located`] found it: the leaf's page and the entry's place in it.
/// It stays right in the write transaction that found it until that transaction changes the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Located {
    leaf: u64,
    index: usize,
}

/// As [`get`], with where the value is when it is on its leaf, so that [`overwrite`] can replace it without walking the
/// tree again; a value off its leaf has no place.
#[inline]
pub fn get_located<'t, S: PageSource + ?Sized>(
    tx: &'t S,
    root: u64,
    key: &[u8],
) -> Result<Option<(&'t [u8], Option<Located>)>> {
    let (leaf, node) = descend(tx, root, key)?;
    let Ok(index) = node::search(node, key) else {
        return Ok(None);
    };
    let value = node::value(node, index);
    let at = matches!(value, Value::Inline(_)).then_some(Located { leaf, index });
    Ok(Some((resolve(tx, value)?, at)))
}

/// Replaces the value of `key` at `at`, where [`get_located`] found it in this transaction, with `value` of the same
/// length, as [`set`] does in that case, without walking the tree again: the tree's root and its number of entries do
/// not change. Returns false, changing nothing, unless the page at `at` is a leaf whose entry there is `key`'s with an
/// inline value of `value`'s length; the caller then uses [`set`]. Those checks keep a place from a tree that changed
/// since from writing anything but `key`'s value; a place is only meant for the tree and the transaction that found
/// it, as nothing else tells two trees' leaves apart.
pub fn overwrite(
    tx: &mut WriteTransaction<'_>,
    at: Located,
    key: &[u8],
    value: &[u8],
) -> Result<bool> {
    let node = tx.page(at.leaf)?;
    let same_entry = node::is_leaf(node)
        && at.index < node::count(node)
        && node::key(node, at.index) == key
        && matches!(node::value(node, at.index), Value::Inline(old) if old.len() == value.len());
    if same_entry {
        // Only the value's bytes change: the leaf keeps its layout check (Q3 of the written pages PRD).
        node::value_mut(tx.page_mut_same_layout(at.leaf)?, at.index).copy_from_slice(value);
    }
    Ok(same_entry)
}

/// Replaces the inline value of `key` at `at`, where a lookup of the tree at `root` found it in this transaction,
/// with `value`, of another length that its leaf keeps inline, writing the same bytes as [`set`] without walking the
/// tree again. That holds when [`set`] would change that leaf alone: the new entry fits in it, and the leaf stays at
/// least a quarter full or is the root, so nothing splits or merges; the tree's root and its number of entries do not
/// change. Returns false, changing nothing, otherwise, or unless the page at `at` is a leaf whose entry there is
/// `key`'s with an inline value, as [`overwrite`] checks; the caller then uses [`set`]. A value of the same length is
/// [`overwrite`]'s case.
pub(crate) fn replace(
    tx: &mut WriteTransaction<'_>,
    root: u64,
    at: Located,
    key: &[u8],
    value: &[u8],
) -> Result<bool> {
    let node = tx.page(at.leaf)?;
    if !(node::is_leaf(node) && at.index < node::count(node) && node::key(node, at.index) == key) {
        return Ok(false);
    }
    let Value::Inline(old) = node::value(node, at.index) else {
        return Ok(false);
    };
    if old.len() == value.len() || !node::fits_inline(key.len(), value.len()) {
        return Ok(false);
    }
    // As `change_leaf`: the old cell and its offset give their room back, and the new cell takes its own and one.
    let old_len = node::cell(node, at.index).len();
    let mut buf = [0; MAX_LEAF_CELL];
    let cell_len = node::encode_leaf(&mut buf, key, Value::Inline(value));
    let fits = node::free_space(node) + old_len >= cell_len;
    let stays = at.leaf == root || node::used(node) + cell_len >= UNDERFULL + old_len;
    if !(fits && stays) {
        return Ok(false);
    }
    let node = tx.page_mut(at.leaf)?;
    node::remove(node, at.index);
    node::insert(node, at.index, &buf[..cell_len]);
    Ok(true)
}

/// The page of the leaf of the tree at `root` where `key` is or would be, read from its branch without reading the leaf,
/// so that a scan can ask for it ahead ([`PageSource::will_need`]); the root when it is a leaf.
pub fn leaf_page<S: PageSource + ?Sized>(tx: &S, root: u64, key: &[u8]) -> Result<u64> {
    let (mut page, mut level) = (root, None);
    loop {
        let node = node_at(tx, page, level)?;
        if node::is_leaf(node) {
            return Ok(page);
        }
        let child = node::child(node, node::child_index(node, key));
        if node::level(node) == 1 {
            return Ok(child);
        }
        (page, level) = (child, child_level(node));
    }
}

/// The page of the leaf of the tree at `root` where `key` is or would be (tests use it to damage a known page).
pub fn leaf_of<S: PageSource + ?Sized>(tx: &S, root: u64, key: &[u8]) -> Result<u64> {
    Ok(descend(tx, root, key)?.0)
}

/// The number of levels of the tree at `root`, one for a lone leaf (tests use it to see a tree gain and lose
/// levels).
pub fn height<S: PageSource + ?Sized>(tx: &S, root: u64) -> Result<u8> {
    Ok(node::level(node_at(tx, root, None)?) + 1)
}

/// The page number and the payload of the leaf where `key` is or would be.
pub(crate) fn descend<'t, S: PageSource + ?Sized>(
    tx: &'t S,
    root: u64,
    key: &[u8],
) -> Result<(u64, &'t [u8])> {
    let (mut page, mut level) = (root, None);
    loop {
        let node = node_at(tx, page, level)?;
        if node::is_leaf(node) {
            return Ok((page, node));
        }
        level = child_level(node);
        page = node::child(node, node::child_index(node, key));
    }
}

/// Calls `visit` with the entries of leaves of the tree at `root` reached by random descents, each leaf at most once,
/// until it gave about `rows` entries or the descents stop finding new leaves; returns how many entries it gave. Each
/// descent picks a child at random at every branch from the generator seeded with `seed` (statistics PRD, ST1). A
/// tree of one leaf gives that leaf. `visit` returns whether to go on: `false` ends the sample.
pub fn sample_leaves<'t, S: PageSource + ?Sized>(
    tx: &'t S,
    root: u64,
    rows: u64,
    seed: u64,
    visit: &mut impl FnMut(&'t [u8], &'t [u8]) -> Result<bool>,
) -> Result<u64> {
    let mut state = seed | 1;
    let mut next = move || {
        // xorshift64*, enough to pick children.
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_f491_4f6c_dd1d)
    };
    let mut seen = std::collections::HashSet::new();
    let (mut given, mut misses) = (0u64, 0u32);
    while given < rows && misses < 64 {
        let (mut page, mut level) = (root, None);
        let leaf = loop {
            let node = node_at(tx, page, level)?;
            if node::is_leaf(node) {
                break node;
            }
            level = child_level(node);
            let children = u64::try_from(node::count(node)).expect("few children") + 1;
            let at = usize::try_from(next() % children).expect("a child index");
            page = node::child(node, at);
        };
        if !seen.insert(page) {
            misses += 1;
            continue;
        }
        misses = 0;
        for index in 0..node::count(leaf) {
            if !visit(
                node::key(leaf, index),
                resolve_unchecked(tx, node::value(leaf, index))?,
            )? {
                return Ok(given);
            }
            given += 1;
        }
        if node::is_leaf(node_at(tx, root, None)?) {
            break;
        }
    }
    Ok(given)
}

/// Calls `visit` with every entry of the tree at `root`, in key order, with values outside their leaf read without
/// checking their run's integrity, until `visit` returns `false` (the statistics of a table read whole, ST1 of the
/// statistics PRD).
pub fn for_each_unchecked<'t, S: PageSource + ?Sized>(
    tx: &'t S,
    root: u64,
    visit: &mut impl FnMut(&'t [u8], &'t [u8]) -> Result<bool>,
) -> Result<()> {
    leaves_until(tx, root, None, &mut |leaf| {
        for index in 0..node::count(leaf) {
            if !visit(
                node::key(leaf, index),
                resolve_unchecked(tx, node::value(leaf, index))?,
            )? {
                return Ok(false);
            }
        }
        Ok(true)
    })
    .map(drop)
}

/// As [`leaves`], stopping as soon as `visit` returns `false`; returns whether it went to the end.
fn leaves_until<'t, S: PageSource + ?Sized>(
    tx: &'t S,
    page: u64,
    level: Option<u8>,
    visit: &mut impl FnMut(&'t [u8]) -> Result<bool>,
) -> Result<bool> {
    let node = node_at(tx, page, level)?;
    if node::is_leaf(node) {
        return visit(node);
    }
    for index in 0..=node::count(node) {
        if !leaves_until(tx, node::child(node, index), child_level(node), visit)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Calls `visit` with every entry of the tree at `root`, in key order.
pub fn for_each<S: PageSource + ?Sized>(
    tx: &S,
    root: u64,
    visit: &mut impl FnMut(&[u8], &[u8]),
) -> Result<()> {
    leaves(tx, root, None, &mut |_, leaf| {
        for index in 0..node::count(leaf) {
            visit(
                node::key(leaf, index),
                resolve(tx, node::value(leaf, index))?,
            );
        }
        Ok(())
    })
}

/// Calls `visit` with the page number and the payload of every leaf of the subtree at `page`, a node of `level`
/// when given, in key order.
pub(crate) fn leaves<'t, S: PageSource + ?Sized>(
    tx: &'t S,
    page: u64,
    level: Option<u8>,
    visit: &mut impl FnMut(u64, &'t [u8]) -> Result<()>,
) -> Result<()> {
    let node = node_at(tx, page, level)?;
    if node::is_leaf(node) {
        return visit(page, node);
    }
    for index in 0..=node::count(node) {
        leaves(tx, node::child(node, index), child_level(node), visit)?;
    }
    Ok(())
}

/// Stores `value` under `key`, creating the entry or overwriting its value.
///
/// # Panics
///
/// If `key` is empty or longer than [`MAX_KEY`], or `value` is longer than [`MAX_VALUE`].
pub fn set(tx: &mut WriteTransaction<'_>, root: u64, key: &[u8], value: &[u8]) -> Result<Update> {
    update(tx, root, key, Op::Set(value), &mut None)
}

/// Stores `value` under `key` only if the key is not there; otherwise changes nothing.
///
/// # Panics
///
/// As [`set`].
pub fn try_add(
    tx: &mut WriteTransaction<'_>,
    root: u64,
    key: &[u8],
    value: &[u8],
) -> Result<Update> {
    update(tx, root, key, Op::Add(value), &mut None)
}

/// [`try_add`], and the tree's rightmost leaf, for [`append_last`], when the entry went to the end of that leaf and
/// nothing above the leaf changed; then `key` is the tree's greatest key. It reads only what [`try_add`] reads.
pub fn try_add_at_last(
    tx: &mut WriteTransaction<'_>,
    root: u64,
    key: &[u8],
    value: &[u8],
) -> Result<(Update, Option<LastLeaf>)> {
    let mut last = None;
    let update = update(tx, root, key, Op::Add(value), &mut last)?;
    Ok((update, last))
}

/// [`set`], and the tree's rightmost leaf, for [`append_last`], when `key` was new and went to the end of that leaf
/// and nothing above the leaf changed, as [`try_add_at_last`] reports it. It reads only what [`set`] reads.
pub fn set_at_last(
    tx: &mut WriteTransaction<'_>,
    root: u64,
    key: &[u8],
    value: &[u8],
) -> Result<(Update, Option<LastLeaf>)> {
    let mut last = None;
    let update = update(tx, root, key, Op::Set(value), &mut last)?;
    Ok((update, last))
}

/// The rightmost leaf of a tree, for [`append_last`], as [`try_add_at_last`] finds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastLeaf {
    /// The leaf's page.
    pub page: u64,
    /// What is beside it: whether a leaf under a quarter full would be merged.
    beside: Beside,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Beside {
    /// The leaf is the root: nothing merges it.
    Root,
    /// The leaf's left sibling under the same parent, the leaf a merge would join.
    Left(u64),
    /// A parent with one child and no separator, a valid state after a removal drops a child and the parent cannot
    /// merge with its sibling: `merge_child` then passes an underfull leaf up to the parent's ancestors, which may
    /// change, so the leaf is not appended to while under a quarter full and the regular walk handles it.
    Unknown,
}

/// The rightmost leaf of the tree at `root` and the tree's greatest key, `None` when the tree is empty, for the tests:
/// it reads the right edge, which an insert elsewhere does not need.
#[cfg(test)]
pub(crate) fn last_leaf(
    tx: &WriteTransaction<'_>,
    root: u64,
) -> Result<(LastLeaf, Option<Vec<u8>>)> {
    let (mut page, mut level, mut beside) = (root, None, Beside::Root);
    loop {
        let node = node_at(tx, page, level)?;
        let count = node::count(node);
        if node::is_leaf(node) {
            let greatest = count.checked_sub(1).map(|i| node::key(node, i).to_vec());
            return Ok((LastLeaf { page, beside }, greatest));
        }
        level = child_level(node);
        beside = match count {
            0 => Beside::Unknown,
            _ => Beside::Left(node::child(node, count - 1)),
        };
        page = node::child(node, count);
    }
}

/// Adds `key` and `value` at the end of `leaf`, the rightmost leaf of its tree, when [`try_add`] would change that
/// leaf and nothing else in the same way: the key is greater than every key of the leaf, the value stays in the
/// leaf, the entry fits without a split, and the leaf is left at least a quarter full or, below that, it is the
/// root or a merge with its left sibling would not fit (as `merge_child` decides). Returns whether it added them;
/// otherwise it changes nothing and the caller uses [`try_add`]. The tree's root and the leaf's page stay.
///
/// The caller vouches that `last` is the rightmost leaf of the tree: one that [`try_add_at_last`] returned and that no
/// change of the tree but this function's has touched since. Appending to another leaf would break the tree's order.
///
/// # Panics
///
/// As [`set`].
pub fn append_last(
    tx: &mut WriteTransaction<'_>,
    last: &LastLeaf,
    key: &[u8],
    value: &[u8],
) -> Result<bool> {
    let leaf = last.page;
    assert!(
        (1..=MAX_KEY).contains(&key.len()),
        "a key has 1 to {MAX_KEY} bytes"
    );
    assert!(
        value.len() <= MAX_VALUE,
        "a value has up to {MAX_VALUE} bytes"
    );
    if !node::fits_inline(key.len(), value.len()) {
        return Ok(false);
    }
    let node = node_at(&*tx, leaf, Some(0))?;
    let count = node::count(node);
    if count > 0 && node::key(node, count - 1) >= key {
        return Ok(false);
    }
    let mut buf = [0; MAX_LEAF_CELL];
    let cell_len = node::encode_leaf(&mut buf, key, Value::Inline(value));
    // The conditions under which `change_leaf` inserts without a split and no ancestor changes: it returns `Done`,
    // or `Underfull` and then the root keeps its leaf, or `merge_child` finds that the pair does not fit and returns
    // `Done`.
    if node::free_space(node) < cell_len + 2 {
        return Ok(false);
    }
    let used = node::used(node) + cell_len + 2;
    if used < UNDERFULL {
        match last.beside {
            Beside::Root => {}
            Beside::Unknown => return Ok(false),
            Beside::Left(left) => {
                let left = node_at(&*tx, left, Some(0))?;
                if merge_fits(node::used(left), used, 0) {
                    return Ok(false);
                }
            }
        }
    }
    node::insert(tx.page_mut(leaf)?, count, &buf[..cell_len]);
    Ok(true)
}

/// Removes the entry of `key`, if it is there.
///
/// # Panics
///
/// If `key` is empty or longer than [`MAX_KEY`].
pub fn remove(tx: &mut WriteTransaction<'_>, root: u64, key: &[u8]) -> Result<Update> {
    update(tx, root, key, Op::Remove, &mut None)
}

/// Frees every page of the tree at `root` and the runs of its values, reading its nodes but never its runs (V7).
pub fn free_all(tx: &mut WriteTransaction<'_>, root: u64) -> Result<()> {
    free_subtree(tx, root, None).map(|_| ())
}

/// Frees every page of the subtree at `page`, a node of `level` when given, and the runs of its values, and returns
/// how many entries it had. It reads every node of the subtree, the leaves to find their runs, but no run (V7).
fn free_subtree(tx: &mut WriteTransaction<'_>, page: u64, level: Option<u8>) -> Result<u64> {
    let node = node_at(&*tx, page, level)?;
    if node::is_leaf(node) {
        let entries = node::count(node);
        free_runs(tx, page, 0..entries)?;
        tx.free(page, 1)?;
        return Ok(entries as u64);
    }
    let mut children = Vec::new();
    reserve(&*tx, &mut children, node::count(node) + 1)?;
    children.extend((0..=node::count(node)).map(|i| node::child(node, i)));
    let below = child_level(node);
    // A node is freed before its children, so a child that names the node itself, an ancestor or a page freed
    // before it no longer may hold data and is reported as damage instead of being freed twice.
    tx.free(page, 1)?;
    let mut entries = 0;
    for child in children {
        entries += free_subtree(tx, child, below)?;
    }
    Ok(entries)
}

/// What a range removal did to a tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeUpdate {
    /// The tree's root page afterwards: it changes when the root collapses.
    pub root: u64,
    /// How many entries it removed.
    pub removed: u64,
}

/// Removes every entry of `interval` from the tree at `root` (D4): a leaf loses its run of entries in the
/// interval, a branch frees the children wholly inside it, reading their leaves to count their entries, and the
/// children that hold the bounds are fixed like after a key removal. An empty interval (R3) reads nothing, and a
/// removal that finds no entry changes no page (T10).
///
/// # Panics
///
/// If a bound's key is empty or longer than [`MAX_KEY`], or the prefix is longer than [`MAX_KEY`].
pub fn remove_range(
    tx: &mut WriteTransaction<'_>,
    root: u64,
    interval: Interval<'_>,
) -> Result<RangeUpdate> {
    for bound in [interval.lower, interval.upper] {
        if let Bound::Included(key) | Bound::Excluded(key) = bound {
            assert!(
                (1..=MAX_KEY).contains(&key.len()),
                "a key has 1 to {MAX_KEY} bytes"
            );
        }
    }
    assert!(
        interval.prefix.len() <= MAX_KEY,
        "a prefix has up to {MAX_KEY} bytes"
    );
    if interval.is_empty() {
        return Ok(RangeUpdate { root, removed: 0 });
    }
    let mut removed = 0;
    // `remove_in` checked the root, which no other node points to.
    let outcome = remove_in(tx, root, None, &interval, &mut removed)?;
    let root = fix_root(tx, root, outcome)?;
    Ok(RangeUpdate { root, removed })
}

/// Removes the entries of `interval` from the subtree at `page`, a node of `level` when given, adding their number
/// to `removed`. A subtree where it removes nothing reports [`Outcome::Done`] and changes no page.
fn remove_in(
    tx: &mut WriteTransaction<'_>,
    page: u64,
    level: Option<u8>,
    interval: &Interval<'_>,
    removed: &mut u64,
) -> Result<Outcome> {
    let node = node_at(&*tx, page, level)?;
    // In a leaf, the run of entries in the interval; in a branch, the children that hold its first and last keys.
    let first = node::partition(node, |key| !interval.after_lower(key));
    let last = node::partition(node, |key| interval.before_upper(key));
    if node::is_leaf(node) {
        if first >= last {
            return Ok(Outcome::Done);
        }
        free_runs(tx, page, first..last)?;
        let node = tx.page_mut(page)?;
        for _ in first..last {
            node::remove(node, first);
        }
        *removed += (last - first) as u64;
        if node::count(node) == 0 {
            return Ok(Outcome::Empty);
        }
        return Ok(underfull_or_done(node));
    }
    let below = child_level(node);
    if first >= last {
        let child = node::child(node, first.min(last));
        return match remove_in(tx, child, below, interval, removed)? {
            Outcome::Done => Ok(Outcome::Done),
            Outcome::Underfull => merge_child(tx, page, first.min(last)),
            Outcome::Empty => drop_child(tx, page, first.min(last)),
            Outcome::Split { .. } => unreachable!("a removal does not split"),
        };
    }
    // The children wholly inside the interval, between the two that hold its bounds.
    let (left, right) = (node::child(node, first), node::child(node, last));
    let mut inner = Vec::new();
    reserve(&*tx, &mut inner, last - first - 1)?;
    inner.extend((first + 1..last).map(|i| node::child(node, i)));
    let before = *removed;
    let left_outcome = remove_in(tx, left, below, interval, removed)?;
    let right_outcome = remove_in(tx, right, below, interval, removed)?;
    for &child in &inner {
        *removed += free_subtree(tx, child, below)?;
    }
    if *removed == before {
        return Ok(Outcome::Done);
    }
    if !inner.is_empty() {
        // Cell `first` separates child `first` from the next one: removing the cell drops that child.
        let parent = tx.page_mut(page)?;
        for _ in &inner {
            node::remove(parent, first);
        }
    }
    // The two children that hold the bounds are now children `first` and `first + 1`.
    let right_gone = matches!(right_outcome, Outcome::Empty);
    let left_gone = matches!(left_outcome, Outcome::Empty);
    let mut emptied = false;
    if right_gone {
        emptied |= matches!(drop_child(tx, page, first + 1)?, Outcome::Empty);
    }
    if left_gone {
        emptied |= matches!(drop_child(tx, page, first)?, Outcome::Empty);
    }
    if emptied {
        return Ok(Outcome::Empty);
    }
    if !left_gone && matches!(left_outcome, Outcome::Underfull) {
        merge_child(tx, page, first)?;
    }
    if !right_gone && matches!(right_outcome, Outcome::Underfull) {
        // The right child may have been merged into the left one just above.
        let at = if left_gone { first } else { first + 1 };
        let parent = tx.page(page)?;
        if at <= node::count(parent) && node::child(parent, at) == right {
            merge_child(tx, page, at)?;
        }
    }
    Ok(underfull_or_done(tx.page(page)?))
}

/// A change by key, of the slotted and the fixed trees.
#[derive(Clone, Copy)]
pub(crate) enum Op<'a> {
    Set(&'a [u8]),
    Add(&'a [u8]),
    Remove,
}

/// What a change left in a node, for its parent; `K` is the key of a split, bytes in a slotted tree and an integer
/// in a fixed one.
pub(crate) enum Outcome<K = Vec<u8>> {
    Done,
    /// The node split: `right` is its new sibling, whose keys start at `key`.
    Split {
        key: K,
        right: u64,
    },
    /// The node is under a quarter full.
    Underfull,
    /// The node has no entries left: a leaf, or a branch whose only child went away. Its parent frees it.
    Empty,
}

/// Applies `op` to the tree at `root`. `last` receives the rightmost leaf when the entry was added at its end and
/// nothing above it changed (see [`try_add_at_last`]).
fn update(
    tx: &mut WriteTransaction<'_>,
    root: u64,
    key: &[u8],
    op: Op<'_>,
    last: &mut Option<LastLeaf>,
) -> Result<Update> {
    assert!(
        (1..=MAX_KEY).contains(&key.len()),
        "a key has 1 to {MAX_KEY} bytes"
    );
    if let Op::Set(value) | Op::Add(value) = op {
        assert!(
            value.len() <= MAX_VALUE,
            "a value has up to {MAX_VALUE} bytes"
        );
    }
    let mut count_changed = false;
    // `change` checked the root, which no other node points to.
    let outcome = change(
        tx,
        root,
        None,
        key,
        op,
        &mut count_changed,
        Some(Beside::Root),
        last,
    )?;
    if !matches!(outcome, Outcome::Done | Outcome::Underfull) {
        *last = None;
    }
    let root = fix_root(tx, root, outcome)?;
    Ok(Update {
        root,
        count_changed,
    })
}

/// The tree's root page after a change left `outcome` in the root at `root`: a new root above a split one, the only
/// child of a branch root left without cells, or the same page.
fn fix_root(tx: &mut WriteTransaction<'_>, root: u64, outcome: Outcome) -> Result<u64> {
    let mut root = root;
    match outcome {
        Outcome::Done => {}
        Outcome::Split { key, right } => {
            // A checked branch is below level 255.
            let level = node::level(tx.page(root)?) + 1;
            let new_root = tx.allocate()?;
            let mut buf = [0; MAX_BRANCH_CELL];
            let len = node::encode_branch(&mut buf, &key, right);
            node::fill(tx.page_mut(new_root)?, level, root, &[&buf[..len]]);
            root = new_root;
        }
        Outcome::Underfull => {
            let mut level = None;
            loop {
                let node = node_at(&*tx, root, level)?;
                if node::is_leaf(node) || node::count(node) > 0 {
                    break;
                }
                level = child_level(node);
                let child = node::leftmost(node);
                tx.free(root, 1)?;
                root = child;
            }
        }
        // The root keeps its page: an empty leaf stays, and a branch whose only child went away becomes one.
        Outcome::Empty => {
            if !node::is_leaf(tx.page(root)?) {
                node::init(tx.page_mut(root)?, 0, 0);
            }
        }
    }
    Ok(root)
}

/// Applies `op` to the subtree at `page`, a node of `level` when given; `count_changed` reports whether the number
/// of entries changed. It checks `page`, which the functions it calls for it read again without checking.
/// `edge` is what is beside `page` when it is on the tree's right edge, and `last` receives the rightmost leaf when
/// an entry is added at its end and nothing above it changes (see [`try_add_at_last`]).
#[allow(clippy::too_many_arguments)]
fn change(
    tx: &mut WriteTransaction<'_>,
    page: u64,
    level: Option<u8>,
    key: &[u8],
    op: Op<'_>,
    count_changed: &mut bool,
    edge: Option<Beside>,
    last: &mut Option<LastLeaf>,
) -> Result<Outcome> {
    let node = node_at(&*tx, page, level)?;
    if node::is_leaf(node) {
        return change_leaf(tx, page, key, op, count_changed, edge, last);
    }
    let index = node::child_index(node, key);
    let child = node::child(node, index);
    let count = node::count(node);
    let child_edge = match (edge, count) {
        (Some(_), 0) => Some(Beside::Unknown),
        (Some(_), _) if index == count => Some(Beside::Left(node::child(node, count - 1))),
        _ => None,
    };
    let below = child_level(node);
    match change(tx, child, below, key, op, count_changed, child_edge, last)? {
        Outcome::Done => Ok(Outcome::Done),
        Outcome::Split { key, right } => {
            *last = None;
            let mut buf = [0; MAX_BRANCH_CELL];
            let len = node::encode_branch(&mut buf, &key, right);
            insert_cell(tx, page, index, &buf[..len])
        }
        Outcome::Underfull => {
            // The rightmost leaf stays when the merge finds that the pair does not fit and changes nothing.
            let merged = merge_child(tx, page, index)?;
            if node::count(tx.page(page)?) != count {
                *last = None;
            }
            Ok(merged)
        }
        Outcome::Empty => {
            *last = None;
            drop_child(tx, page, index)
        }
    }
}

fn change_leaf(
    tx: &mut WriteTransaction<'_>,
    page: u64,
    key: &[u8],
    op: Op<'_>,
    count_changed: &mut bool,
    edge: Option<Beside>,
    last: &mut Option<LastLeaf>,
) -> Result<Outcome> {
    let node = tx.page(page)?;
    let found = node::search(node, key);
    let value = match (op, found) {
        // Adding over an existing key reserves nothing, whatever the value's size (V1, A10).
        (Op::Add(_), Ok(_)) | (Op::Remove, Err(_)) => return Ok(Outcome::Done),
        (Op::Remove, Ok(index)) => {
            *count_changed = true;
            if let Value::Run { first, len } = node::value(node, index) {
                free_run(tx, first, len)?;
            }
            let node = tx.page_mut(page)?;
            node::remove(node, index);
            if node::count(node) == 0 {
                return Ok(Outcome::Empty);
            }
            return Ok(underfull_or_done(node));
        }
        (Op::Set(value) | Op::Add(value), _) => value,
    };
    *count_changed = found.is_err();
    let old_value = found.ok().map(|index| node::value(node, index));
    if let (Ok(index), Some(Value::Inline(old_bytes))) = (found, old_value)
        && old_bytes.len() == value.len()
        && node::fits_inline(key.len(), value.len())
    {
        // Only the value's bytes change: the leaf keeps its layout check (Q3 of the written pages PRD).
        node::value_mut(tx.page_mut_same_layout(page)?, index).copy_from_slice(value);
        return Ok(Outcome::Done);
    }
    let index = found.unwrap_or_else(|i| i);
    let room = node::free_space(node) + found.map_or(0, |i| node::cell(node, i).len() + 2);
    // A value off its leaf is replaced by a new run: runs never change (D6).
    let old_run = match old_value {
        Some(Value::Run { first, len }) => Some((first, len)),
        _ => None,
    };
    let mut buf = [0; MAX_LEAF_CELL];
    let cell_len = encode_entry(tx, &mut buf, key, value)?;
    if let Some((old_first, old_len)) = old_run {
        free_run(tx, old_first, old_len)?;
    }
    if room < cell_len + 2 {
        return split(tx, page, index, found.is_ok(), &buf[..cell_len]);
    }
    let node = tx.page_mut(page)?;
    if found.is_ok() {
        node::remove(node, index);
    }
    node::insert(node, index, &buf[..cell_len]);
    if let (Some(beside), Err(_)) = (edge, found)
        && index + 1 == node::count(node)
    {
        *last = Some(LastLeaf { page, beside });
    }
    Ok(underfull_or_done(node))
}

fn underfull_or_done(node: &[u8]) -> Outcome {
    if node::used(node) < UNDERFULL {
        Outcome::Underfull
    } else {
        Outcome::Done
    }
}

/// Inserts a branch cell, splitting the branch when it does not fit.
fn insert_cell(
    tx: &mut WriteTransaction<'_>,
    page: u64,
    index: usize,
    cell: &[u8],
) -> Result<Outcome> {
    if node::free_space(tx.page(page)?) < cell.len() + 2 {
        return split(tx, page, index, false, cell);
    }
    node::insert(tx.page_mut(page)?, index, cell);
    Ok(Outcome::Done)
}

/// Splits the node at `page`, with `cell` put at `index` (replacing the cell there when `replace`), into itself
/// and a new right sibling. A new cell past the node's last one hints that keys arrive in order, so the node keeps
/// its cells and the sibling starts with the new one: a leaf is left untouched, and a branch moves its last key up
/// to the parent, its child becoming the sibling's leftmost, so that the sibling has a key. Any other split divides
/// the node by bytes into halves.
fn split(
    tx: &mut WriteTransaction<'_>,
    page: u64,
    index: usize,
    replace: bool,
    cell: &[u8],
) -> Result<Outcome> {
    let old = copy(&*tx, tx.page(page)?)?;
    let leaf = node::is_leaf(&old);
    let level = node::level(&old);
    let count = node::count(&old);
    let mut cells: Vec<&[u8]> = Vec::new();
    reserve(&*tx, &mut cells, count + 1)?;
    cells.extend((0..index).map(|i| node::cell(&old, i)));
    cells.push(cell);
    let rest = index + usize::from(replace);
    cells.extend((rest..count).map(|i| node::cell(&old, i)));
    let append = !replace && index == count;
    let at = match (append, leaf) {
        (true, true) => count,
        (true, false) => count - 1,
        (false, _) => node::split_point(&cells, leaf),
    };
    let (key, right_leftmost, right_cells) = if leaf {
        (node::cell_key(cells[at], true), 0, &cells[at..])
    } else {
        let up = cells[at];
        (
            node::cell_key(up, false),
            node::cell_child(up),
            &cells[at + 1..],
        )
    };
    let key = copy(&*tx, key)?;
    let right = tx.allocate()?;
    node::fill(tx.page_mut(right)?, level, right_leftmost, right_cells);
    if !(append && leaf) {
        node::fill(
            tx.page_mut(page)?,
            level,
            node::leftmost(&old),
            &cells[..at],
        );
    }
    Ok(Outcome::Split { key, right })
}

/// Merges child `index` of the branch at `page`, which is under a quarter full, with a sibling when both fit in
/// one page (D4).
fn merge_child(tx: &mut WriteTransaction<'_>, page: u64, index: usize) -> Result<Outcome> {
    let parent = tx.page(page)?;
    let count = node::count(parent);
    if count == 0 {
        return Ok(Outcome::Underfull);
    }
    // The pair is children `pair` and `pair + 1`, separated by cell `pair`.
    let pair = index.min(count - 1);
    let (left, right) = (node::child(parent, pair), node::child(parent, pair + 1));
    let below = child_level(parent);
    node_at(&*tx, left, below)?;
    let mut separator = [0; MAX_BRANCH_CELL];
    let right_node = node_at(&*tx, right, below)?;
    let leaf = node::is_leaf(right_node);
    let extra = if leaf {
        0
    } else {
        let parent = tx.page(page)?;
        node::encode_branch(
            &mut separator,
            node::key(parent, pair),
            node::leftmost(right_node),
        ) + 2
    };
    if !merge_fits(node::used(tx.page(left)?), node::used(right_node), extra) {
        return Ok(Outcome::Done);
    }
    let moved = copy(&*tx, right_node)?;
    let target = tx.page_mut(left)?;
    if !leaf {
        node::insert(target, node::count(target), &separator[..extra - 2]);
    }
    for i in 0..node::count(&moved) {
        node::insert(target, node::count(target), node::cell(&moved, i));
    }
    tx.free(right, 1)?;
    let parent = tx.page_mut(page)?;
    node::remove(parent, pair);
    Ok(underfull_or_done(parent))
}

/// Whether two sibling nodes that use `left` and `right` bytes fit in one page, with `extra` bytes for the separator
/// a branch merge brings down: the rule of `merge_child`, which `append_last` follows too.
fn merge_fits(left: usize, right: usize, extra: usize) -> bool {
    left + right - node::HEADER + extra <= PAYLOAD_SIZE
}

/// Frees child `index` of the branch at `page`, which has no entries left, and removes it with its separator; the
/// branch is then empty itself when that was its only child.
fn drop_child(tx: &mut WriteTransaction<'_>, page: u64, index: usize) -> Result<Outcome> {
    let parent = tx.page(page)?;
    let count = node::count(parent);
    tx.free(node::child(parent, index), 1)?;
    if count == 0 {
        return Ok(Outcome::Empty);
    }
    let parent = tx.page_mut(page)?;
    if index == 0 {
        node::set_leftmost(parent, node::child(parent, 1));
        node::remove(parent, 0);
    } else {
        node::remove(parent, index - 1);
    }
    Ok(underfull_or_done(parent))
}
