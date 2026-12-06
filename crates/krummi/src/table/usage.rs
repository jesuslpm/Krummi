//! The usage counters of a store's tables (PE18, PE19 of the plans and explain PRD): what the application did to the
//! rows of each table, and how it read and wrote its primary key and each of its indexes of 7.2.
//!
//! They live in memory, start at zero when the store opens, are never saved nor reset, and saturate at `u64::MAX`.
//! Reads count when they are made, in the table that the handle of the read reached, also in transactions that later
//! abort; writes count when their transaction commits. A counter is kept in shards, one per group of threads, so that
//! threads that read the same table at once do not contend for one cache line: a read adds to the shard of its thread,
//! and reading a counter sums the shards.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// How many shards a counter has.
const SHARDS: usize = 16;

/// One of the four counters of a tree: its seeks, its scans, the entries it read and those it wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tree {
    Seeks,
    Scans,
    Read,
    Written,
}

/// One of the four counters of a table's rows: inserted, updated, deleted and loaded in bulk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rows {
    Inserted,
    Updated,
    Deleted,
    BulkLoaded,
}

/// The four counters of a kind, [`Tree`] or [`Rows`], each at its position in a group of four.
pub(crate) trait Counter: Copy {
    const ALL: [Self; 4];
    fn at(self) -> usize;
}

impl Counter for Tree {
    const ALL: [Tree; 4] = [Tree::Seeks, Tree::Scans, Tree::Read, Tree::Written];
    fn at(self) -> usize {
        self as usize
    }
}

impl Counter for Rows {
    const ALL: [Rows; 4] = [
        Rows::Inserted,
        Rows::Updated,
        Rows::Deleted,
        Rows::BulkLoaded,
    ];
    fn at(self) -> usize {
        self as usize
    }
}

/// The shard of this thread's reads and writes, picked at its first use. The thread's value starts at a constant, so
/// reading it needs no lazy initialization of the thread local.
#[inline]
fn shard() -> usize {
    thread_local! {
        static SHARD: Cell<usize> = const { Cell::new(usize::MAX) };
    }
    SHARD.with(|shard| match shard.get() {
        usize::MAX => pick_shard(shard),
        at => at,
    })
}

/// The shard of a thread that had none: the next one, round robin.
#[cold]
fn pick_shard(shard: &Cell<usize>) -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let at = NEXT.fetch_add(1, Ordering::Relaxed) % SHARDS;
    shard.set(at);
    at
}

/// Four counters in a cache line of their own.
#[repr(align(64))]
#[derive(Default)]
struct Shard([AtomicU64; 4]);

/// The four counters of the kind `K`, each a sum of its shards over a base that the test hook sets (PE23).
pub(crate) struct Counters<K> {
    base: [AtomicU64; 4],
    shards: [Shard; SHARDS],
    kind: PhantomData<K>,
}

impl<K> Default for Counters<K> {
    fn default() -> Self {
        Counters {
            base: Default::default(),
            shards: Default::default(),
            kind: PhantomData,
        }
    }
}

impl<K: Counter> Counters<K> {
    /// Adds `n` to the counter `which`. A shard would wrap only past `u64::MAX` events of one process, which it cannot
    /// reach; the base the test hook sets can be near the maximum, so the sum over the base and the shards saturates.
    #[inline]
    pub(crate) fn add(&self, which: K, n: u64) {
        self.shards[shard()].0[which.at()].fetch_add(n, Ordering::Relaxed);
    }

    /// The four counters, in the order of [`Counter::ALL`], each saturating at `u64::MAX`.
    pub(crate) fn get(&self) -> [u64; 4] {
        K::ALL.map(|which| {
            (self.shards.iter())
                .map(|s| s.0[which.at()].load(Ordering::Relaxed))
                .fold(
                    self.base[which.at()].load(Ordering::Relaxed),
                    u64::saturating_add,
                )
        })
    }

    /// The test hook of PE23: the counter `which` becomes `value`.
    fn set(&self, which: K, value: u64) {
        for shard in &self.shards {
            shard.0[which.at()].store(0, Ordering::Relaxed);
        }
        self.base[which.at()].store(value, Ordering::Relaxed);
    }
}

/// The counters of a table: of its rows, of its primary key and of each of its indexes by its identity.
#[derive(Default)]
pub(crate) struct TableCounters {
    pub rows: Counters<Rows>,
    pub primary: Arc<Counters<Tree>>,
    indexes: Mutex<Kept<Counters<Tree>>>,
}

impl TableCounters {
    /// The counters of the index `id`, created at zero on its first use; detached from the table's, and so never read,
    /// for an index a commit removed, which a read whose snapshot is older than that commit still sees.
    pub(crate) fn index(&self, id: u64) -> Arc<Counters<Tree>> {
        self.indexes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
    }

    /// The counters of the index `id`, if the table keeps some.
    fn existing_index(&self, id: u64) -> Option<Arc<Counters<Tree>>> {
        let indexes = self.indexes.lock().unwrap_or_else(PoisonError::into_inner);
        indexes.live.get(&id).cloned()
    }

    #[cfg(test)]
    fn has_index(&self, id: u64) -> bool {
        self.existing_index(id).is_some()
    }
}

/// Counters by identity: those of the tables or indexes alive, and the identities a commit retired. Identities are
/// random and never come back (P12), so a retired one is gone for good.
struct Kept<T> {
    live: HashMap<u64, Arc<T>>,
    retired: HashSet<u64>,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Kept {
            live: HashMap::new(),
            retired: HashSet::new(),
        }
    }
}

impl<T: Default> Kept<T> {
    /// The counters of `id`, created at zero on its first use; for a retired `id`, counters of its own that nothing
    /// keeps, so that a read whose snapshot still sees it does not bring its counters back.
    fn get(&mut self, id: u64) -> Arc<T> {
        if self.retired.contains(&id) {
            return Arc::default();
        }
        Arc::clone(self.live.entry(id).or_default())
    }

    /// Forgets the counters of `id` for good.
    fn retire(&mut self, id: u64) {
        self.live.remove(&id);
        self.retired.insert(id);
    }
}

/// The counters of a store's tables, by their identities.
#[derive(Default)]
pub(crate) struct Usage {
    tables: Mutex<Kept<TableCounters>>,
}

impl Usage {
    /// The counters of the table `id`, created at zero on its first use.
    pub(crate) fn table(&self, id: u64) -> Arc<TableCounters> {
        self.tables
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
    }

    /// The counters of the table `id`, if it has any.
    fn existing(&self, id: u64) -> Option<Arc<TableCounters>> {
        let tables = self.tables.lock().unwrap_or_else(PoisonError::into_inner);
        tables.live.get(&id).cloned()
    }

    /// Forgets the counters of the tables and indexes a commit deleted, for good: `tables` with `u64::MAX` for a
    /// deletion (as [`Retired`](super::Retired) has them), `indexes` by their table. Each keeps its identity, 8 bytes,
    /// until the store closes, so that a read whose snapshot is older than the commit, which still sees it, counts
    /// apart and never brings its counters back.
    pub(crate) fn retire(&self, tables: &[(u64, u64)], indexes: &[(u64, u64)]) {
        let mut all = self.tables.lock().unwrap_or_else(PoisonError::into_inner);
        for (table, _) in tables.iter().filter(|(_, floor)| *floor == u64::MAX) {
            all.retire(*table);
        }
        for (table, index) in indexes {
            // The index of a table that lives on, which may have no counters yet: they keep the index retired.
            if !all.retired.contains(table) {
                let counters = all.get(*table);
                let mut indexes = (counters.indexes.lock()).unwrap_or_else(PoisonError::into_inner);
                indexes.retire(*index);
            }
        }
    }
}

/// What a write transaction wrote to a table, which counts once it commits.
#[derive(Debug, Default, Clone)]
pub(crate) struct Pending {
    /// Inserted, updated, deleted and loaded in bulk, at the positions of [`Rows`].
    rows: [u64; 4],
    /// The entries written in its primary key.
    pub primary: u64,
    /// The entries written in each of its indexes, by its identity.
    pub indexes: Vec<(u64, u64)>,
}

impl Pending {
    /// Counts `n` rows of the counter `which`; the entries they wrote count apart, in [`primary`](Self::primary) and
    /// with [`index`](Self::index).
    pub(crate) fn rows(&mut self, which: Rows, n: u64) {
        self.rows[which.at()] += n;
    }

    /// Counts `n` entries written in the index `id`.
    pub(crate) fn index(&mut self, id: u64, n: u64) {
        match self.indexes.iter_mut().find(|(i, _)| *i == id) {
            Some((_, written)) => *written += n,
            None => self.indexes.push((id, n)),
        }
    }

    /// Adds it to `counters`, as its transaction commits.
    pub(crate) fn apply(&self, counters: &TableCounters) {
        for (which, n) in Rows::ALL.into_iter().zip(self.rows).filter(|(_, n)| *n > 0) {
            counters.rows.add(which, n);
        }
        if self.primary > 0 {
            counters.primary.add(Tree::Written, self.primary);
        }
        for (id, n) in &self.indexes {
            counters.index(*id).add(Tree::Written, *n);
        }
    }
}

/// What a read counts in a tree: a seek, when it starts at a key, or a scan, when it starts at an end of the tree.
#[inline]
pub(crate) fn start(counters: &Counters<Tree>, at_key: bool) {
    counters.add(if at_key { Tree::Seeks } else { Tree::Scans }, 1);
}

/// The usage counters of a store (PE19 of the plans and explain PRD): a copy of them all, taken by
/// [`Store::usage`](crate::Store::usage), with its tables in the order of the bytes of their names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageCounters {
    pub tables: Vec<TableUsage>,
}

impl UsageCounters {
    /// The counters of the table `name`, if the store had it.
    pub fn table(&self, name: &str) -> Option<&TableUsage> {
        self.tables.iter().find(|t| t.name == name)
    }
}

/// The usage counters of a table (PE18): of its rows, of its primary key and of each of its indexes of 7.2, in the
/// order of the bytes of their names. Vector indexes have none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableUsage {
    pub name: String,
    /// The table's identity (P12).
    pub id: u64,
    pub rows: RowUsage,
    pub primary_key: TreeUsage,
    pub indexes: Vec<IndexUsage>,
}

impl TableUsage {
    /// The counters of the index `name`, if the table had it.
    pub fn index(&self, name: &str) -> Option<&TreeUsage> {
        (self.indexes.iter())
            .find(|i| i.name == name)
            .map(|i| &i.usage)
    }
}

/// The counters of an index of a table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexUsage {
    pub name: String,
    /// The index's identity.
    pub id: u64,
    pub usage: TreeUsage,
}

/// What happened to the rows of a table (PE18), by what happened to each row, counted when its transaction commits:
/// emptying the table counts its rows as deleted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RowUsage {
    pub inserted: u64,
    /// The rows an update or an insert or update found, also when it left them as they were.
    pub updated: u64,
    pub deleted: u64,
    /// The rows a bulk load inserted ([`Store::bulk_load`](crate::Store::bulk_load)), which do not count as inserted.
    pub bulk_loaded: u64,
}

/// How a tree of a table, its primary key or an index, was read and written (PE18).
///
/// A read is a seek when it starts at a key (the read of a key, an interval with an equality or a bound on the side it
/// starts from, each row of a `key_lookup`) and a scan when it starts at an end of the tree. The entries read are those
/// a read decodes; an entry inserted or deleted counts one written, one whose key changes two, and one whose value
/// changes one. Reads count when they are made, also in a transaction that aborts; writes, when their transaction
/// commits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TreeUsage {
    pub seeks: u64,
    pub scans: u64,
    pub entries_read: u64,
    pub entries_written: u64,
}

impl TreeUsage {
    fn of(counters: &Counters<Tree>) -> TreeUsage {
        let [seeks, scans, entries_read, entries_written] = counters.get();
        TreeUsage {
            seeks,
            scans,
            entries_read,
            entries_written,
        }
    }
}

impl Usage {
    /// The counters of the table `id` named `name`, whose indexes of 7.2 are `indexes` by name and identity.
    pub(crate) fn of(&self, name: &str, id: u64, indexes: &[(&str, u64)]) -> TableUsage {
        let counters = self.existing(id);
        let [inserted, updated, deleted, bulk_loaded] =
            counters.as_ref().map_or([0; 4], |c| c.rows.get());
        let mut indexes: Vec<IndexUsage> = (indexes.iter())
            .map(|(name, index)| IndexUsage {
                name: (*name).to_owned(),
                id: *index,
                usage: (counters.as_ref())
                    .and_then(|c| c.existing_index(*index))
                    .map_or_else(TreeUsage::default, |c| TreeUsage::of(&c)),
            })
            .collect();
        indexes.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
        TableUsage {
            name: name.to_owned(),
            id,
            rows: RowUsage {
                inserted,
                updated,
                deleted,
                bulk_loaded,
            },
            primary_key: counters
                .as_ref()
                .map_or_else(TreeUsage::default, |c| TreeUsage::of(&c.primary)),
            indexes,
        }
    }

    /// The test hook of PE23: the counter `counter` of the table `id`, of its rows (`inserted`, `updated`, `deleted`,
    /// `bulk_loaded`) or of its primary key or the index `index` (`seeks`, `scans`, `entries_read`,
    /// `entries_written`), becomes `value`. Returns whether `counter` names one.
    pub(crate) fn set(&self, id: u64, index: Option<u64>, counter: &str, value: u64) -> bool {
        let table = self.table(id);
        fn find<K: Counter>(names: [&str; 4], counter: &str) -> Option<K> {
            (K::ALL.into_iter().zip(names))
                .find_map(|(which, name)| (name == counter).then_some(which))
        }
        let rows = find::<Rows>(["inserted", "updated", "deleted", "bulk_loaded"], counter);
        let tree = find::<Tree>(
            ["seeks", "scans", "entries_read", "entries_written"],
            counter,
        );
        match (index, rows, tree) {
            (None, Some(which), _) => table.rows.set(which, value),
            (None, _, Some(which)) => table.primary.set(which, value),
            (Some(index), _, Some(which)) => table.index(index).set(which, value),
            _ => return false,
        }
        true
    }
}

/// What a scan of a tree counts as it reads (PE18): the start of each of its ends, a seek or a scan, and each entry it
/// decodes; through an index, also the seek and the entry of the primary key that each row is read with.
pub(crate) struct Counted {
    tree: Arc<Counters<Tree>>,
    rows: Option<Arc<Counters<Tree>>>,
    /// Whether each end, the start and the end of the interval, is a key: a bound or an equality on that side.
    at_key: [bool; 2],
    started: [bool; 2],
}

impl Counted {
    /// The counting of a scan of the tree of `tree` over the interval of `bounds`, reading its rows through the primary
    /// key of `rows` when it is an index.
    pub(crate) fn new(
        tree: Arc<Counters<Tree>>,
        rows: Option<Arc<Counters<Tree>>>,
        bounds: (std::ops::Bound<&[u8]>, std::ops::Bound<&[u8]>),
    ) -> Counted {
        let bounded = |b: std::ops::Bound<&[u8]>| !matches!(b, std::ops::Bound::Unbounded);
        Counted {
            tree,
            rows,
            at_key: [bounded(bounds.0), bounded(bounds.1)],
            started: [false; 2],
        }
    }

    /// Before the first step from the start, or from the end when `back`: a seek or a scan.
    #[inline]
    pub(crate) fn step(&mut self, back: bool) {
        let end = usize::from(back);
        if !self.started[end] {
            self.started[end] = true;
            start(&self.tree, self.at_key[end]);
        }
    }

    /// An entry decoded, with its row.
    #[inline]
    pub(crate) fn entry(&self) {
        self.tree.add(Tree::Read, 1);
        if let Some(rows) = &self.rows {
            rows.add(Tree::Seeks, 1);
            rows.add(Tree::Read, 1);
        }
    }
}

impl crate::Store {
    /// A copy of the usage counters of the store's tables (PE18, PE19 of the plans and explain PRD), with the tables
    /// a new read transaction sees, and their indexes, in the order of the bytes of their names: a table or an index
    /// deleted is gone with its counters, and a renamed one keeps them. The counters live in memory: they start at zero
    /// when the store opens, are not saved and are never reset; an application subtracts two copies. Each counter
    /// includes every read made and every write committed before the call; those made at the same time may be in it
    /// or not. A counter that reaches `u64::MAX` stays there. Fails as [`read`](Self::read) and with the failures of
    /// reading the catalog.
    pub fn usage(&self) -> crate::Result<UsageCounters> {
        let read = self.read()?;
        let mut names: Vec<String> = (read.list_trees()?.into_iter())
            .filter(|(_, kind)| *kind == crate::TreeKind::Table)
            .map(|(name, _)| name)
            .collect();
        names.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        let usage = &self.shared().usage;
        let mut tables = Vec::with_capacity(names.len());
        for name in names {
            let table = read.open_table(&name)?;
            let indexes: Vec<(&str, u64)> = (table.schema.indexes().iter())
                .map(|index| (index.name.as_str(), index.id))
                .collect();
            tables.push(usage.of(&name, table.id, &indexes));
        }
        Ok(UsageCounters { tables })
    }

    /// A test hook, not part of the interface (PE23 of the plans and explain PRD): the usage counter `counter` of the
    /// table `table`, of its rows (`inserted`, `updated`, `deleted`, `bulk_loaded`) or of its primary key or its index
    /// `index` (`seeks`, `scans`, `entries_read`, `entries_written`), becomes `value`. Panics for a table, an index or
    /// a counter that is not there.
    #[doc(hidden)]
    pub fn set_usage_counter(&self, table: &str, index: Option<&str>, counter: &str, value: u64) {
        let read = self.read().expect("a read transaction");
        let table = read.open_table(table).expect("the table");
        let index = index.map(|name| {
            let found = table.schema.indexes().iter().find(|i| i.name == name);
            found.expect("the index").id
        });
        assert!(
            self.shared().usage.set(table.id, index, counter, value),
            "a usage counter"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether `usage` keeps counters for the table `id`.
    fn kept(usage: &Usage, id: u64) -> bool {
        usage.existing(id).is_some()
    }

    /// Whether the counters of the table `table` keep some for its index `index`.
    fn kept_index(usage: &Usage, table: u64, index: u64) -> bool {
        (usage.existing(table)).is_some_and(|t| t.has_index(index))
    }

    #[test]
    fn a_deleted_table_stays_retired_for_a_reader_that_still_sees_it() {
        let usage = Usage::default();
        usage.table(1).index(10);
        usage.retire(&[(1, u64::MAX)], &[]);
        assert!(!kept(&usage, 1));
        // A read whose snapshot is older than the deletion opens the table again.
        let stale = usage.table(1);
        stale.index(10).add(Tree::Read, 1);
        assert!(!kept(&usage, 1));
        // An emptied table keeps its counters.
        usage.table(2);
        usage.retire(&[(2, 7)], &[]);
        assert!(kept(&usage, 2));
    }

    #[test]
    fn a_removed_index_stays_retired_for_a_reader_that_still_sees_it() {
        let usage = Usage::default();
        usage.table(1).index(10);
        usage.retire(&[], &[(1, 10)]);
        assert!(!kept_index(&usage, 1, 10));
        usage.table(1).index(10).add(Tree::Read, 1);
        assert!(!kept_index(&usage, 1, 10));
        // Also when its table had no counters yet when the index was removed.
        usage.retire(&[], &[(2, 20)]);
        usage.table(2).index(20);
        assert!(!kept_index(&usage, 2, 20));
        // The other indexes of the table keep theirs.
        usage.table(2).index(21);
        assert!(kept_index(&usage, 2, 21));
    }
}
