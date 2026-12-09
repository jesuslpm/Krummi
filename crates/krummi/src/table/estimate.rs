//! The estimate (ST2, ST3, ST5, ST12 of the statistics PRD): how many rows of a table meet a condition on one column,
//! from the statistics the transaction sees. It never answers with a guess: without statistics it samples at once
//! (ST3), and with stale ones it uses them.
//!
//! The statistics a transaction sees of a column or index prefix are those the whole store shares (EC1, EC2 of the
//! shared statistics PRD): the newest, by their origin counter, of those built in memory and the last saved ones
//! committed, read from the store once since it opened (EC4); a write sees its own for what it changed or analyzed,
//! and any transaction its own where it could not share what it sampled (EC1, EC3).

use std::collections::HashMap;
use std::ops::Bound;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use super::catalog::{ReadTable, WriteTable};
use super::key::{KeyColumn, starts_bounds, value_starts_bounds};
use super::schema::{SchemaColumn, TableSchema, TableStats};
use super::statistics::{Built, stats_column, stored, stored_prefix};
use super::stats::{ColumnStats, element_column, is_large_folded};
use super::value::{Value, normalize};
use super::worker::Job;
#[cfg(test)]
#[path = "estimate_tests.rs"]
mod tests;
use crate::{Error, Folder, ReadTransaction, Result, ValueRule, WriteTransaction};

/// A condition on one column of a table (ST2).
#[derive(Debug, Clone, PartialEq)]
pub enum Condition<'a> {
    /// The column equals the value; a null asks for the rows where the column is null.
    Equal { column: &'a str, value: Value<'a> },
    /// The column is within the bounds; with any bound, the rows where it is null are out.
    Range {
        column: &'a str,
        lower: Bound<Value<'a>>,
        upper: Bound<Value<'a>>,
    },
    /// Each column equals its value, a null asking for the rows where it is null (ST18).
    EqualColumns(Vec<(&'a str, Value<'a>)>),
}

/// What an estimate of the entries of a multi-entry index counts (TJ23 of the text and JSON conditions PRD), by the
/// columns of its key: its ordinary columns, then the properties of its elements. Not part of the interface.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq)]
pub enum EntryCondition<'a> {
    /// Every entry.
    All,
    /// The entries whose first `k` key columns equal values not known yet, on average (PE12 of the plans and explain
    /// PRD).
    Average(usize),
    /// The entries whose first key columns equal `prefix`, each a value of its key column or a null, and whose next
    /// key column is within `lower` and `upper` or starts with `start`.
    Values {
        prefix: &'a [Value<'a>],
        lower: Bound<Value<'a>>,
        upper: Bound<Value<'a>>,
        start: Option<Value<'a>>,
    },
}

/// What an estimate gives (ST2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate {
    /// The estimated rows, from zero to the table's rows that the transaction sees.
    pub rows: f64,
    /// Whether a statistic it used is stale (ST5).
    pub stale: bool,
    /// Whether one statistic covers all its columns, as always for a condition on one column.
    pub joint: bool,
}

/// The statistics a transaction built and uses itself, by table and target identity (EC1): in a write, those of what
/// it changed or analyzed (ST3, ST7); in any transaction, those it could not share (EC3).
pub(crate) type PrivateStatistics = HashMap<(u64, Target), Arc<ColumnStats>>;

/// The statistics a transaction keeps as its own (EC3), with the room reserved in them for its samples in progress, so
/// that keeping a sample needs no allocation (EC6).
#[derive(Default)]
pub(crate) struct OwnStatistics {
    pub(crate) map: PrivateStatistics,
    room: usize,
}

/// The most statistics a sample of a table of `schema` builds: one per column and one per prefix of an index key, the
/// properties of a multi-entry index's included (TJ23 of the text and JSON conditions PRD).
fn most_statistics(schema: &TableSchema) -> usize {
    let prefixes: usize = (schema.indexes().iter())
        .map(|index| index.key.len() + index.elements.as_ref().map_or(0, |e| e.keys.len()))
        .sum();
    schema.columns().len() + prefixes
}

/// The statistics the whole store shares, by table and target identity (EC2 of the shared statistics PRD): the newest
/// of those built in memory and the last saved ones committed, read from the store once (EC4).
#[derive(Default)]
pub(crate) struct StatsMemory {
    /// Under one lock, so that retiring, publishing, reading and committing are atomic (R11 of the code review).
    state: Mutex<MemoryState>,
    /// Wakes the transactions that wait for a read of the saved statistics (EC4).
    changed: Condvar,
    /// How many samples the store read, for the tests (ST14).
    samples: AtomicU64,
    /// The pages of value runs its samples read, for the tests (ST14).
    pages: AtomicU64,
    /// The seed of the samples of large tables that a test fixed, or 0 (ST14).
    seed: AtomicU64,
    /// A test hook: the next transaction that reserves room to keep a sample as its own runs out of memory (EC6).
    #[cfg(test)]
    fail_keep: std::sync::atomic::AtomicBool,
}

/// What the store shares of one column or prefix.
enum Slot {
    /// The shared statistics, or none, and whether the store has them saved, with their counter (EC7).
    Known {
        stats: Option<Arc<ColumnStats>>,
        saved: bool,
    },
    /// A read of the saved ones in progress, by `token`, with the newest build shared meanwhile (EC4).
    Reading {
        token: u64,
        pending: Option<Arc<ColumnStats>>,
    },
}

#[derive(Default)]
struct MemoryState {
    slots: HashMap<(u64, Target), Slot>,
    /// Per table, the id of the last commit that emptied or deleted it: a build from a snapshot that does not see that
    /// commit is dropped (ST8, R11 of the code review).
    retired_at: HashMap<u64, u64>,
    /// Per table, the counter of its last committed emptying, or `u64::MAX` once deleted: statistics of an earlier
    /// snapshot are not shared (R11 of the code review), and the store has none saved but those a commit set (EC4).
    floors: HashMap<u64, u64>,
    /// The columns and indexes removed from tables by committed writes: never shared again (R11), and known to have
    /// none (EC4). Those of a table are forgotten when it is deleted, which its floor covers; the rest stay until the
    /// store closes, one entry per removed column or index, like `retired_at` and `floors`, one entry per table emptied
    /// or deleted.
    removed: std::collections::HashSet<(u64, u64)>,
    /// The token of the next read of saved statistics.
    next_token: u64,
    /// The test hooks of EC8: the reads started per table, the transactions waiting for one, and the class of the
    /// next read's injected failure.
    reads: HashMap<u64, u64>,
    waiting: usize,
    /// The test hook of TJ22 of the text and JSON conditions PRD: the rows whose value of each column the samples read,
    /// by table and column identity.
    columns_read: HashMap<(u64, u64), u64>,
    fail_next: Option<crate::ErrorKind>,
    /// A test hook: the next sharing of a sample runs out of memory (EC6).
    #[cfg(test)]
    fail_share: bool,
}

fn valid(state: &MemoryState, table: u64, epoch: u64) -> bool {
    state
        .retired_at
        .get(&table)
        .is_none_or(|retired| *retired <= epoch)
}

/// The identity of the column or index of `target`.
fn target_id(target: Target) -> u64 {
    match target {
        Target::Column(id) | Target::Prefix(id, _) => id,
    }
}

impl MemoryState {
    /// Whether statistics of `target` of `table` with the counter `counter` may not be shared: its table was deleted,
    /// or emptied after them, or its column or index removed.
    fn barred(&self, table: u64, target: Target, counter: u64) -> bool {
        counter < self.floors.get(&table).copied().unwrap_or(0)
            || self.removed.contains(&(table, target_id(target)))
    }

    /// The shared statistics of `target` of `table` when the store answers without reading: those of its slot, or
    /// none when its table was emptied or deleted, or its column or index removed, since the store opened (EC4); and
    /// whether they are only in memory (EC7).
    fn answer(&self, table: u64, target: Target) -> Option<(Option<Arc<ColumnStats>>, bool)> {
        match self.slots.get(&(table, target)) {
            Some(Slot::Known { stats, saved }) => Some((stats.clone(), stats.is_some() && !saved)),
            Some(Slot::Reading { .. }) => None,
            None => (self.floors.contains_key(&table)
                || self.removed.contains(&(table, target_id(target))))
            .then_some((None, false)),
        }
    }

    /// Shares `stats` of `target` of `table`, saved or only in memory, unless barred or the shared ones are as new;
    /// a read in progress keeps the newest of those shared meanwhile. Returns whether it shared them.
    fn share(&mut self, table: u64, target: Target, stats: Arc<ColumnStats>, saved: bool) -> bool {
        if self.barred(table, target, stats.counter) {
            return false;
        }
        match self.slots.get_mut(&(table, target)) {
            Some(Slot::Known {
                stats: Some(kept),
                saved: kept_saved,
            }) if kept.counter >= stats.counter => {
                // Equal ones that a commit saved are now saved (EC7); the shared ones never change for them (EC2).
                *kept_saved |= saved && kept.counter == stats.counter;
                false
            }
            // A commit's saved ones are the last saved: they replace a read in progress, unless a newer build
            // waits in it (EC4).
            Some(Slot::Reading { pending, .. }) if !saved => {
                if pending.as_ref().is_none_or(|p| p.counter < stats.counter) {
                    *pending = Some(stats);
                }
                true
            }
            Some(Slot::Reading {
                pending: Some(pending),
                ..
            }) if pending.counter > stats.counter => {
                let pending = Arc::clone(pending);
                self.slots.insert(
                    (table, target),
                    Slot::Known {
                        stats: Some(pending),
                        saved: false,
                    },
                );
                true
            }
            _ => {
                let stats = Some(stats);
                self.slots
                    .insert((table, target), Slot::Known { stats, saved });
                true
            }
        }
    }
}

/// What a commit changes in the shared statistics (EC2): the tables it emptied or deleted, whole, the columns and
/// indexes it removed from the tables it kept, and the statistics it saved.
#[derive(Default)]
pub(crate) struct Retired {
    /// The tables emptied or deleted, with the counter of the emptying or `u64::MAX` for a deletion.
    pub tables: Vec<(u64, u64)>,
    pub columns: Vec<(u64, u64)>,
    pub indexes: Vec<(u64, u64)>,
    /// The statistics it saved, as the commit leaves them (ST6, ST7).
    pub saved: Vec<(u64, Target, Arc<ColumnStats>)>,
    /// Whether the commit leaves work to the vector indexes' worker (VI3, VI4).
    pub vectors: bool,
}

impl StatsMemory {
    fn state(&self) -> std::sync::MutexGuard<'_, MemoryState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The seed of the next sample of a large table: the one a test fixed, or a random one.
    pub(crate) fn seed(&self) -> u64 {
        match self.seed.load(Ordering::Relaxed) {
            0 => {
                use std::hash::{BuildHasher, Hasher};
                std::collections::hash_map::RandomState::new()
                    .build_hasher()
                    .finish()
            }
            seed => seed,
        }
    }

    /// Counts the pages of value runs a sample read.
    pub(crate) fn read_pages(&self, pages: u64) {
        self.pages.fetch_add(pages, Ordering::Relaxed);
    }

    /// Counts the values of each column that the build `built` read (TJ22).
    pub(crate) fn read_columns(&self, built: &Built) {
        let mut state = self.state();
        for (column, count) in &built.columns_read {
            *state
                .columns_read
                .entry((built.table, *column))
                .or_default() += count;
        }
    }

    /// How many samples the store read so far.
    pub(crate) fn samples(&self) -> u64 {
        self.samples.load(Ordering::Relaxed)
    }

    /// Counts a sample read.
    pub(crate) fn sampled(&self) {
        self.samples.fetch_add(1, Ordering::Relaxed);
    }

    /// Whether a build of the table `table` from a snapshot that sees the commits up to `epoch` is still valid: it
    /// sees the last commit that emptied or deleted the table.
    pub(crate) fn valid(&self, table: u64, epoch: u64) -> bool {
        valid(&self.state(), table, epoch)
    }

    /// Applies a commit that passed its point of no return, before it lets go of the turn (EC2): forgets what
    /// `retired` names (ST8), whole tables, whose epoch grows so that a build sampled before is dropped, and removed
    /// columns and indexes; then, with `share`, shares the statistics it saved, unless the shared ones are as new. A
    /// durable commit shares them with [`share_saved`](Self::share_saved) once it is durable, so that one that fails
    /// shares nothing.
    pub(crate) fn commit(&self, retired: &Retired, txid: u64, share: bool) {
        if retired.tables.is_empty()
            && retired.columns.is_empty()
            && retired.indexes.is_empty()
            && (retired.saved.is_empty() || !share)
        {
            return;
        }
        let mut state = self.state();
        for (table, floor) in &retired.tables {
            state.retired_at.insert(*table, txid);
            state.floors.insert(*table, *floor);
        }
        state.removed.extend(retired.columns.iter().copied());
        state.removed.extend(retired.indexes.iter().copied());
        // A deleted table's floor keeps every statistic of it out, so its removed targets are no longer needed.
        let deleted = |table: &u64| {
            (retired.tables.iter()).any(|(t, floor)| t == table && *floor == u64::MAX)
        };
        if retired.tables.iter().any(|(_, floor)| *floor == u64::MAX) {
            state.removed.retain(|(table, _)| !deleted(table));
        }
        let gone = |table: &u64| retired.tables.iter().any(|(t, _)| t == table);
        state.slots.retain(|(table, target), _| {
            !gone(table)
                && match target {
                    Target::Column(column) => !retired.columns.contains(&(*table, *column)),
                    Target::Prefix(index, _) => !retired.indexes.contains(&(*table, *index)),
                }
        });
        if share {
            for (table, target, stats) in &retired.saved {
                state.share(*table, *target, Arc::clone(stats), true);
            }
        }
        drop(state);
        self.changed.notify_all();
    }

    /// Shares the statistics a durable commit `txid` saved, once it is durable and before it returns (EC2). A later
    /// commit may have changed them since its point of no return: what it removed bars them, an emptying or a deletion
    /// of their table after `txid` too, also with the same counter, and newer ones stay.
    pub(crate) fn share_saved(&self, retired: &Retired, txid: u64) {
        if retired.saved.is_empty() {
            return;
        }
        let mut state = self.state();
        for (table, target, stats) in &retired.saved {
            if valid(&state, *table, txid) {
                state.share(*table, *target, Arc::clone(stats), true);
            }
        }
        drop(state);
        self.changed.notify_all();
    }

    /// Shares the columns and prefixes of `built` (EC2), each unless the shared ones are as new (N8) or its target was
    /// removed, and nothing when the table's epoch moved since the build started; under the same lock as
    /// [`commit`](Self::commit). Returns the targets it shared, to be saved (ST6), or `None` when memory runs out to
    /// share them, and then it shares none (EC6).
    pub(crate) fn publish(&self, built: &Built) -> Option<Vec<Target>> {
        let mut shared = Vec::new();
        let count = built.columns.len() + built.prefixes.len();
        let mut state = self.state();
        if !valid(&state, built.table, built.epoch) {
            return Some(shared);
        }
        #[cfg(test)]
        if std::mem::take(&mut state.fail_share) {
            return None;
        }
        if shared.try_reserve(count).is_err() || state.slots.try_reserve(count).is_err() {
            return None;
        }
        for (target, stats) in targets(built) {
            if state.share(built.table, target, Arc::clone(stats), false) {
                shared.push(target);
            }
        }
        Some(shared)
    }
}

/// The error of the class `kind` that the hook of EC8 injects in a read of the saved statistics: damage, running out
/// of memory, or an input and output failure for any other class.
fn injected(folder: Folder<'_>, kind: crate::ErrorKind) -> Error {
    match kind {
        crate::ErrorKind::Damaged => Error::Damaged {
            folder: folder.owned(),
            page: None,
        },
        crate::ErrorKind::OutOfMemory => Error::OutOfMemory { requested: 0 },
        _ => Error::Io {
            folder: folder.owned().unwrap_or_default(),
            source: std::io::Error::other("injected by the statistics hook"),
        },
    }
}

/// Ends the read in progress of a caller that unwinds before finishing it, so that the transactions waiting for it read
/// the statistics themselves instead of waiting forever (EC4).
struct Unwinding<'m> {
    memory: &'m StatsMemory,
    key: (u64, Target),
    token: u64,
    armed: bool,
}

impl Drop for Unwinding<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut state = self.memory.state();
        if matches!(state.slots.get(&self.key), Some(Slot::Reading { token, .. }) if *token == self.token)
        {
            state.slots.remove(&self.key);
        }
        drop(state);
        self.memory.changed.notify_all();
    }
}

impl crate::Shared {
    /// The shared statistics of `target` of the table `table` (EC2), read from the store with `read` the first time a
    /// transaction needs them since the store opened (EC4), and whether they are only in memory (EC7). A transaction
    /// that needs them while another reads them waits for that read; a read that a commit or a retirement overtook is
    /// not shared and serves only its caller. A failure of the read is kept nowhere (EC5).
    pub(crate) fn shared_statistics(
        &self,
        table: u64,
        target: Target,
        read: &dyn Fn() -> Result<Option<ColumnStats>>,
    ) -> Result<(Option<Arc<ColumnStats>>, bool)> {
        let memory = &self.statistics;
        let key = (table, target);
        let (token, fail) = {
            let mut state = memory.state();
            loop {
                if let Some(answer) = state.answer(table, target) {
                    return Ok(answer);
                }
                if !state.slots.contains_key(&key) {
                    break;
                }
                state.waiting += 1;
                state = (memory.changed.wait(state)).unwrap_or_else(PoisonError::into_inner);
                state.waiting -= 1;
            }
            let token = state.next_token;
            state.next_token += 1;
            let pending = None;
            state.slots.insert(key, Slot::Reading { token, pending });
            *state.reads.entry(table).or_default() += 1;
            (token, state.fail_next.take())
        };
        let mut unwinding = Unwinding {
            memory,
            key,
            token,
            armed: true,
        };
        let result = match fail {
            Some(kind) => Err(injected(Folder(self.engine.folder()), kind)),
            None => read(),
        };
        self.work.pass(super::StatisticsPoint::SavedRead);
        let mut state = memory.state();
        unwinding.armed = false;
        let pending = match state.slots.get(&key) {
            Some(Slot::Reading { token: t, pending }) if *t == token => Some(pending.clone()),
            _ => None,
        };
        let answer = match (result, pending) {
            (Err(error), Some(pending)) => {
                // Nothing read is kept; a build shared meanwhile is.
                state.slots.remove(&key);
                if let Some(pending) = pending {
                    state.share(table, target, pending, false);
                }
                Err(error)
            }
            (Err(error), None) => Err(error),
            (Ok(saved), Some(pending)) => {
                // That the store has none is an answer too (EC4).
                let none = Slot::Known {
                    stats: None,
                    saved: true,
                };
                state.slots.insert(key, none);
                if let Some(saved) = saved {
                    state.share(table, target, Arc::new(saved), true);
                }
                if let Some(pending) = pending {
                    state.share(table, target, pending, false);
                }
                Ok(state.answer(table, target).unwrap_or((None, false)))
            }
            // A commit or a retirement overtook the read: what it read serves only this caller (EC4).
            (Ok(saved), None) => Ok((saved.map(Arc::new), false)),
        };
        drop(state);
        memory.changed.notify_all();
        answer
    }

    /// The shared statistics of `target` of the table `table`, named `name`, that a transaction whose view of the
    /// table has the statistics part `stats` can use (EC1): those built before an emptying it sees are left out
    /// (ST1); for an estimate, those only in memory are asked to be saved (EC7), which a read of statistics never asks
    /// (ST16).
    pub(crate) fn seen(
        &self,
        (table, name, target): (u64, &str, Target),
        stats: TableStats,
        estimating: bool,
        read: &dyn Fn() -> Result<Option<ColumnStats>>,
    ) -> Result<Option<Arc<ColumnStats>>> {
        let (shared, unsaved) = self.shared_statistics(table, target, read)?;
        let shared = shared.filter(|s| s.counter >= stats.emptied);
        if let Some(found) = shared.as_ref().filter(|_| unsaved && estimating) {
            self.request_save(one_target(table, name, target, found, found.snapshot));
        }
        Ok(shared)
    }
}

/// What a transaction that sees `rows` rows uses of `key` (EC1, EC3): the shared statistics `shared` when it can use
/// them, forgetting its own; otherwise its own ones in `own`, or else `shared`; and whether they are its own.
pub(crate) fn choose(
    shared: Option<Arc<ColumnStats>>,
    rows: u64,
    own: &mut PrivateStatistics,
    key: (u64, Target),
) -> (Option<Arc<ColumnStats>>, bool) {
    match shared {
        Some(shared) if !too_small(&shared, rows) => {
            own.remove(&key);
            (Some(shared), false)
        }
        shared => match own.get(&key) {
            Some(own) => (Some(Arc::clone(own)), true),
            None => (shared, false),
        },
    }
}

/// The saved statistics of `target` in the statistics tree of `stats`.
pub(crate) fn saved_target<S: krummi_tree::PageSource + ?Sized>(
    tx: &S,
    stats: TableStats,
    target: Target,
) -> Result<Option<ColumnStats>> {
    match target {
        Target::Column(column) => stored(tx, stats, column),
        Target::Prefix(index, k) => stored_prefix(tx, stats, index, k),
    }
}

/// The statistics `found` of `target` of the table `table`, named `name`, as a save request.
fn one_target(
    table: u64,
    name: &str,
    target: Target,
    found: &Arc<ColumnStats>,
    epoch: u64,
) -> Built {
    let (columns, prefixes) = match target {
        Target::Column(column) => (vec![(column, Arc::clone(found))], Vec::new()),
        Target::Prefix(index, k) => (Vec::new(), vec![((index, k), Arc::clone(found))]),
    };
    Built {
        table,
        name: name.to_owned(),
        columns,
        prefixes,
        epoch,
        pages: 0,
        columns_read: Vec::new(),
    }
}

/// Whether statistics `found` must be sampled again for a transaction that sees `rows` rows (ST2): those of fewer than
/// 500 rows when the table has more than doubled.
fn too_small(found: &ColumnStats, rows: u64) -> bool {
    found.rows < 500 && rows > 2 * found.rows
}

/// A condition checked against its column: its values normalized (N4, E7, E8) and encoded as the column's elements.
enum Checked {
    Null,
    /// Whether the value is large (ST1, IC8 of the collation PRD), and its element.
    Equal {
        large: bool,
        element: Vec<u8>,
    },
    Range(Bound<Vec<u8>>, Bound<Vec<u8>>),
}

impl Condition<'_> {
    fn column(&self) -> &str {
        match self {
            Condition::Equal { column, .. } | Condition::Range { column, .. } => column,
            Condition::EqualColumns(_) => unreachable!("one column"),
        }
    }
}

/// The failure of a value of `column` of `table` that breaks `rule`.
fn value_fault(folder: Folder<'_>, table: &str, column: &SchemaColumn, rule: ValueRule) -> Error {
    Error::InvalidValue {
        json: None,
        folder: folder.owned(),
        table: Some(table.to_owned()),
        column: Some(column.name.clone()),
        sequence: None,
        rule,
    }
}

/// The interval of the elements of `column` of a table whose schema is `schema` whose values start with `start`
/// (TJ15): a null, or a value that is not a `string` or `bytes` of the column's type, fails. Values have no size limit
/// (ST2), so a long `start` is no empty interval, unless every value of the column fits in a key ([`in_a_key`]).
fn check_prefix(
    folder: Folder<'_>,
    table: &str,
    schema: &TableSchema,
    column: &SchemaColumn,
    start: &Value<'_>,
) -> Result<Checked> {
    let element = element_column(column);
    let range = if in_a_key(schema, column) {
        starts_bounds(Vec::new(), &element, start)
    } else {
        value_starts_bounds(&element, start)
    };
    let range = range.map_err(|rule| value_fault(folder, table, column, rule))?;
    Ok(Checked::Range(range.lower, range.upper))
}

/// Whether `column` is in the primary key or in the key of an index with an entry for every row, of a table whose
/// schema is `schema`: then each of its values fits in a key (IX10), and none starts with a `start` longer than a key.
/// A multi-entry index has no entry for a row without elements (TJ16), so its key bounds nothing.
fn in_a_key(schema: &TableSchema, column: &SchemaColumn) -> bool {
    schema.primary_key().contains(&column.name.as_str())
        || (schema.indexes().iter())
            .filter(|index| !index.is_multi_entry())
            .any(|index| index.key.iter().any(|k| k.id == column.id))
}

/// The values of `condition` on `column` of `table`, with the failures of ST12: a value of another type or out of
/// its domain, a null as a bound; the first value that fails, equality, then the lower bound and the upper one.
fn check(
    folder: Folder<'_>,
    table: &str,
    column: &SchemaColumn,
    condition: &Condition<'_>,
) -> Result<Checked> {
    let fail = |rule| value_fault(folder, table, column, rule);
    let key = element_column(column);
    let encode = |value: &Value<'_>| -> Result<(Value<'static>, Vec<u8>)> {
        let value = normalize(&column.ty, false, value.clone().into_owned()).map_err(fail)?;
        let mut element = Vec::new();
        key.encode(&value, &mut element).map_err(fail)?;
        Ok((value, element))
    };
    match condition {
        Condition::Equal {
            value: Value::Null, ..
        } => Ok(Checked::Null),
        Condition::Equal { value, .. } => {
            let (value, element) = encode(value)?;
            let large = is_large_folded(&key, &value);
            Ok(Checked::Equal { large, element })
        }
        Condition::Range { lower, upper, .. } => {
            let bound = |bound: &Bound<Value<'_>>| -> Result<Bound<Vec<u8>>> {
                Ok(match bound {
                    Bound::Unbounded => Bound::Unbounded,
                    Bound::Included(Value::Null) | Bound::Excluded(Value::Null) => {
                        return Err(fail(ValueRule::InvalidRange));
                    }
                    Bound::Included(value) => Bound::Included(encode(value)?.1),
                    Bound::Excluded(value) => Bound::Excluded(encode(value)?.1),
                })
            };
            Ok(Checked::Range(bound(lower)?, bound(upper)?))
        }
        Condition::EqualColumns(_) => unreachable!("checked column by column"),
    }
}

/// Whether `element` is within `lower` and `upper`.
fn within(element: &[u8], lower: &Bound<Vec<u8>>, upper: &Bound<Vec<u8>>) -> bool {
    let above = match lower {
        Bound::Unbounded => true,
        Bound::Included(bound) => element >= bound.as_slice(),
        Bound::Excluded(bound) => element > bound.as_slice(),
    };
    let below = match upper {
        Bound::Unbounded => true,
        Bound::Included(bound) => element <= bound.as_slice(),
        Bound::Excluded(bound) => element < bound.as_slice(),
    };
    above && below
}

/// Whether the range from `lower` to `upper` holds no value.
fn empty_range(lower: &Bound<Vec<u8>>, upper: &Bound<Vec<u8>>) -> bool {
    match (lower, upper) {
        (Bound::Included(a), Bound::Included(b)) => a > b,
        (Bound::Included(a) | Bound::Excluded(a), Bound::Excluded(b))
        | (Bound::Excluded(a), Bound::Included(b)) => a >= b,
        _ => false,
    }
}

/// The fraction of the rows that `checked` meets according to `found` (ST2).
fn fraction(found: &ColumnStats, checked: &Checked) -> f64 {
    let frequent: f64 = found.frequent.iter().map(|(_, f)| f).sum();
    match checked {
        Checked::Null => found.nulls,
        Checked::Equal { large: true, .. } => found.large,
        Checked::Equal { element, .. } => {
            if let Some((_, f)) = found.frequent.iter().find(|(e, _)| e == element) {
                return *f;
            }
            let rest = (1.0 - found.nulls - found.large - frequent).max(0.0);
            let others = (found.distinct - found.frequent.len() as f64).max(1.0);
            rest / others
        }
        Checked::Range(lower, upper) => {
            let mut total = found.large;
            total += (found.frequent.iter())
                .filter(|(e, _)| within(e, lower, upper))
                .map(|(_, f)| f)
                .sum::<f64>();
            // A bucket holds the values after the previous bucket's bound, up to its own: it counts whole when the
            // range covers it, half when the range covers part of it.
            let mut previous: Option<&[u8]> = None;
            for bucket in &found.histogram {
                let starts_in = match lower {
                    Bound::Unbounded => true,
                    Bound::Included(l) | Bound::Excluded(l) => {
                        previous.is_some_and(|p| p >= l.as_slice())
                    }
                };
                let ends_in = below(&bucket.upper, upper);
                // A shortened bound is greater than the previous bound and not greater than the bucket's values, so
                // it keeps the buckets' order (ST1).
                let meets = above(&bucket.upper, lower)
                    && previous.is_none_or(|p| below_strictly(p, upper));
                total += bucket.fraction
                    * if starts_in && ends_in {
                        1.0
                    } else if meets {
                        0.5
                    } else {
                        0.0
                    };
                previous = Some(&bucket.upper);
            }
            total
        }
    }
}

/// Whether `element` meets the lower bound `lower`.
fn above(element: &[u8], lower: &Bound<Vec<u8>>) -> bool {
    within(element, lower, &Bound::Unbounded)
}

/// Whether `element` meets the upper bound `upper`.
fn below(element: &[u8], upper: &Bound<Vec<u8>>) -> bool {
    within(element, &Bound::Unbounded, upper)
}

/// Whether some value greater than `element` may meet the upper bound `upper`.
fn below_strictly(element: &[u8], upper: &Bound<Vec<u8>>) -> bool {
    match upper {
        Bound::Unbounded => true,
        Bound::Included(u) | Bound::Excluded(u) => element < u.as_slice(),
    }
}

/// The estimate of `checked` on `column` of a table whose schema is `schema`, with `found` and `rows` rows seen; the
/// exact rules of ST2 last.
fn estimate_with(
    schema: &TableSchema,
    column: &SchemaColumn,
    checked: &Checked,
    found: &ColumnStats,
    rows: u64,
    stale: bool,
) -> Estimate {
    let rows_f = rows as f64;
    let mut estimate = (fraction(found, checked) * rows_f).clamp(0.0, rows_f);
    match checked {
        Checked::Range(Bound::Unbounded, Bound::Unbounded) => estimate = rows_f,
        Checked::Range(lower, upper) if empty_range(lower, upper) => estimate = 0.0,
        Checked::Null if !column.nullable => estimate = 0.0,
        Checked::Equal { .. } if alone_unique(schema, column.id) => estimate = estimate.min(1.0),
        _ => {}
    }
    Estimate {
        rows: estimate,
        stale,
        joint: true,
    }
}

/// The rows that an equality with an unknown value meets on average, of `rows` with the statistics `found`.
fn average_with(found: &ColumnStats, rows: u64) -> f64 {
    let rows = rows as f64;
    let values = (1.0 - found.nulls - found.large).clamp(0.0, 1.0) * rows;
    (values / found.distinct.max(1.0)).clamp(0.0, rows)
}

/// The rows that an equality on `column`, one with statistics, meets on average among `rows` rows (PE12 of the plans and
/// explain PRD), from the statistics `source` gives: those the transaction uses when they are its own or not too
/// small, else a sample's (ST2, ST3, EC3). A sample has every column with statistics; if it lacked `column`, the
/// estimate would be every row, which bounds it.
fn average_rows(column: &SchemaColumn, rows: u64, source: &Source<'_>) -> Result<f64> {
    if rows == 0 {
        return Ok(0.0);
    }
    let found = match (source.lookup)(Target::Column(column.id))? {
        (Some(found), own) if own || !too_small(&found, rows) => found,
        _ => {
            let built = (source.sample)()?;
            let found = built.columns.into_iter().find(|(c, _)| *c == column.id);
            match found {
                Some((_, found)) => found,
                None => return Ok(rows as f64),
            }
        }
    };
    Ok(average_with(&found, rows))
}

/// Whether the column `column` is by itself the primary key or the key of a unique index of `schema`.
pub(crate) fn alone_unique(schema: &TableSchema, column: u64) -> bool {
    let key = schema.primary_key();
    let alone_key = key.len() == 1
        && schema
            .columns()
            .iter()
            .any(|c| c.id == column && c.name == key[0]);
    alone_key
        || (schema.indexes().iter())
            .any(|index| index.unique && index.key.len() == 1 && index.key[0].id == column)
}

impl crate::Shared {
    /// Asks the statistics thread to save the statistics of `built` (ST6).
    pub(crate) fn request_save(&self, built: Built) {
        self.work.request(self, Job::Save(built));
    }

    /// Asks the statistics thread to renew the stale statistics of the table `table`, named `name` (ST6).
    pub(crate) fn request_renewal(&self, table: u64, name: &str) {
        self.work.request(
            self,
            Job::Renew {
                table,
                name: name.to_owned(),
            },
        );
    }
}

impl crate::Store {
    /// A test hook, not part of the interface: how many samples the store read for statistics (ST14).
    #[doc(hidden)]
    pub fn statistics_samples(&self) -> u64 {
        self.shared().statistics.samples.load(Ordering::Relaxed)
    }

    /// A test hook, not part of the interface: how many pages of value runs the store's samples read; a large value is
    /// counted without reading its pages (ST14, AC-ST12).
    #[doc(hidden)]
    pub fn statistics_pages_read(&self) -> u64 {
        self.shared().statistics.pages.load(Ordering::Relaxed)
    }

    /// A test hook, not part of the interface: fixes the seed of the samples of tables of more than 30,000 rows, or
    /// with 0 makes it random again (ST14).
    #[doc(hidden)]
    pub fn set_statistics_seed(&self, seed: u64) {
        self.shared().statistics.seed.store(seed, Ordering::Relaxed);
    }

    /// A test hook, not part of the interface: holds or releases a point of the statistics work (ST14, EC8).
    #[doc(hidden)]
    pub fn hold_statistics(&self, point: super::StatisticsPoint, held: bool) {
        self.shared().work.hold(point, held);
    }

    /// A test hook, not part of the interface: whether the statistics thread runs, and the saves and renewals queued
    /// besides the one it runs (ST14).
    #[doc(hidden)]
    pub fn statistics_work(&self) -> (bool, usize, usize) {
        self.shared().work.status()
    }

    /// A test hook, not part of the interface: waits until the statistics thread has nothing to do (ST14).
    #[doc(hidden)]
    pub fn wait_statistics_idle(&self) {
        self.shared().work.wait_idle();
    }

    /// A test hook, not part of the interface: how many reads of saved statistics from the store started for the
    /// table of `table`'s identity since the store opened, failed ones included (EC8).
    #[doc(hidden)]
    pub fn statistics_reads(&self, table: &ReadTable<'_>) -> u64 {
        let state = self.shared().statistics.state();
        state.reads.get(&table.id).copied().unwrap_or(0)
    }

    /// A test hook, not part of the interface: how many values of the column `column` of `table` the store's samples
    /// read since it opened, by the column's identity, 0 for a column the table does not have (TJ22 of the text and
    /// JSON conditions PRD): a JSON column only when a multi-entry index uses it.
    #[doc(hidden)]
    pub fn statistics_columns_read(&self, table: &ReadTable<'_>, column: &str) -> u64 {
        let Some(column) = table.schema.columns().iter().find(|c| c.name == column) else {
            return 0;
        };
        let state = self.shared().statistics.state();
        (state.columns_read.get(&(table.id, column.id)).copied()).unwrap_or(0)
    }

    /// A test hook, not part of the interface: how many transactions wait for a read of saved statistics (EC8).
    #[doc(hidden)]
    pub fn statistics_waiting(&self) -> usize {
        self.shared().statistics.state().waiting
    }

    /// A test hook, not part of the interface: makes the next read of saved statistics fail with the class `kind`,
    /// damage, running out of memory or else input and output, or with `None` read normally again (EC8).
    #[doc(hidden)]
    pub fn fail_next_statistics_read(&self, kind: Option<crate::ErrorKind>) {
        self.shared().statistics.state().fail_next = kind;
    }
}

/// The targets of `built` with their statistics.
fn targets(built: &Built) -> impl Iterator<Item = (Target, &Arc<ColumnStats>)> {
    let columns = (built.columns.iter()).map(|(column, stats)| (Target::Column(*column), stats));
    let prefixes =
        (built.prefixes.iter()).map(|((index, k), stats)| (Target::Prefix(*index, *k), stats));
    columns.chain(prefixes)
}

impl crate::Shared {
    /// Shares what a transaction sampled for an estimate, `built` (EC2), asks to save what it shared (ST6), and returns
    /// the targets it shared.
    fn share_sample(&self, built: &Built) -> Vec<Target> {
        self.work.pass(super::StatisticsPoint::EstimateSampled);
        // Out of memory to share them, the estimate uses them as its own (EC6).
        let shared = self.statistics.publish(built).unwrap_or_default();
        if !shared.is_empty() {
            let columns = built.columns.iter();
            let prefixes = built.prefixes.iter();
            self.request_save(Built {
                table: built.table,
                name: built.name.clone(),
                columns: (columns.filter(|(c, _)| shared.contains(&Target::Column(*c))))
                    .cloned()
                    .collect(),
                prefixes: (prefixes.filter(|((i, k), _)| shared.contains(&Target::Prefix(*i, *k))))
                    .cloned()
                    .collect(),
                epoch: built.epoch,
                pages: 0,
                columns_read: Vec::new(),
            });
        }
        shared
    }

    /// Reserves room in `own` to keep as its own every statistic a sample of a table of `schema` may build, besides the
    /// room of its other samples in progress, before the sample: it is memory the sample needs, so without it the
    /// sample fails with out of memory (ST3); with it, keeping the sample after sharing it, also when sharing runs out
    /// of memory, allocates nothing (EC6). Returns the room reserved, which [`keep_own`](Self::keep_own) or
    /// [`release_own`](Self::release_own) gives back.
    fn reserve_own(&self, schema: &TableSchema, own: &mut OwnStatistics) -> Result<usize> {
        let most = most_statistics(schema);
        let wanted = own.room + most;
        let out_of_memory = || Error::OutOfMemory {
            requested: u64::try_from(wanted * size_of::<((u64, Target), Arc<ColumnStats>)>())
                .unwrap_or(u64::MAX),
        };
        #[cfg(test)]
        if self.statistics.fail_keep.swap(false, Ordering::Relaxed) {
            return Err(out_of_memory());
        }
        own.map.try_reserve(wanted).map_err(|_| out_of_memory())?;
        own.room = wanted;
        Ok(most)
    }

    /// Gives back the room `room` of a sample that failed.
    fn release_own(own: &mut OwnStatistics, room: usize) {
        own.room -= room;
    }

    /// Keeps in `own` what of `built` a transaction that sees `rows` rows could not share, or shared and cannot use,
    /// as its own (EC3): the same statistics, with no copy, in the room `room` that
    /// [`reserve_own`](Self::reserve_own) made for it, so with no allocation.
    fn keep_own(built: &Built, shared: &[Target], rows: u64, room: usize, own: &mut OwnStatistics) {
        own.room -= room;
        let mine = (targets(built))
            .filter(|(target, stats)| !shared.contains(target) || too_small(stats, rows));
        own.map
            .extend(mine.map(|(target, stats)| ((built.table, target), Arc::clone(stats))));
    }
}

thread_local! {
    /// Whether this thread's estimates may sample: not while an execution's record is built ([`without_sampling`]).
    static NO_SAMPLING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with the estimates of this thread unable to sample: one that needs a sample fails at once instead of
/// reading the table or waiting for it (ST3). The record of an execution estimates its operators this way when the
/// execution ends, so that recording it never blocks (PE20 of the plans and explain PRD).
pub(crate) fn without_sampling<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            NO_SAMPLING.with(|n| n.set(self.0));
        }
    }
    let _restore = Restore(NO_SAMPLING.with(|n| n.replace(true)));
    f()
}

/// Fails an estimate that would sample while [`without_sampling`] forbids it.
fn sampling_allowed() -> Result<()> {
    if NO_SAMPLING.with(std::cell::Cell::get) {
        return Err(Error::Misuse {
            folder: None,
            reason: "an estimate that needs a sample of statistics while sampling is not allowed",
        });
    }
    Ok(())
}

impl ReadTransaction<'_> {
    /// An estimate of how many rows of `table` meet `condition` (ST2). It uses the statistics of the column the
    /// store shares, stale or not; without any, or with those of fewer than 500 rows when the table has more than
    /// doubled, it samples the transaction's snapshot at once and waits for the sample (ST3), and shares the result
    /// with the other transactions when it can (EC2, EC3). A failure to read the saved statistics samples instead
    /// (EC5). A table without rows estimates zero. Fails as [`column_statistics`](Self::column_statistics), then with
    /// [`ErrorKind::InvalidValue`](crate::ErrorKind::InvalidValue) for a value of another type, out of its domain or a
    /// null as a bound, and then with the failures of reading the sample.
    pub fn estimate(&self, table: &ReadTable<'_>, condition: &Condition<'_>) -> Result<Estimate> {
        self.check_table(table)?;
        if let Condition::EqualColumns(pairs) = condition {
            let rows = self.row_count(table)?;
            let source = Source {
                lookup: &|target| self.used_statistics(table, target, true),
                sample: &|| self.sample(table),
            };
            let estimate = estimate_columns(
                self.folder,
                &table.name,
                &table.schema,
                table.stats,
                rows,
                pairs,
                &source,
            )?;
            if estimate.stale {
                self.store.request_renewal(table.id, &table.name);
            }
            return Ok(estimate);
        }
        self.estimate_column(table, condition.column(), |column| {
            check(self.folder, &table.name, column, condition)
        })
    }

    /// An estimate of how many rows of `table` have a value of `column` that starts with `start`, a `string` or `bytes`
    /// value, compared by their folded forms (TJ15 of the text and JSON conditions PRD): the interval of the values
    /// that start with it, with the failures and rules of [`estimate`](Self::estimate).
    pub(crate) fn estimate_prefix(
        &self,
        table: &ReadTable<'_>,
        column: &str,
        start: &Value<'_>,
    ) -> Result<Estimate> {
        self.check_table(table)?;
        self.estimate_column(table, column, |column| {
            check_prefix(self.folder, &table.name, &table.schema, column, start)
        })
    }

    /// The estimate of a condition on `column` of `table` that `check` checks.
    fn estimate_column(
        &self,
        table: &ReadTable<'_>,
        column: &str,
        check: impl FnOnce(&SchemaColumn) -> Result<Checked>,
    ) -> Result<Estimate> {
        let column = stats_column(self.folder, &table.name, &table.schema, column)?;
        let checked = check(column)?;
        let rows = self.row_count(table)?;
        if rows == 0 {
            return Ok(Estimate {
                rows: 0.0,
                stale: false,
                joint: true,
            });
        }
        let found = match self.used_statistics(table, Target::Column(column.id), true)? {
            (Some(found), own) if own || !too_small(&found, rows) => found,
            _ => {
                let built = self.sample(table)?;
                let found = built.columns.into_iter().find(|(id, _)| *id == column.id);
                found.expect("every column but vectors").1
            }
        };
        let stale = super::stats::is_stale(found.rows, found.counter, table.stats.counter);
        if stale {
            self.store.request_renewal(table.id, &table.name);
        }
        Ok(estimate_with(
            &table.schema,
            column,
            &checked,
            &found,
            rows,
            stale,
        ))
    }

    /// The rows of `table` that an equality on `column` with a value not known yet meets on average: the column's
    /// rows that are neither null nor large over its distinct values, from the statistics an estimate uses or a sample
    /// (ST3). What an explanation without values estimates an equality with (PE12 of the plans and explain PRD).
    pub(crate) fn average_rows(&self, table: &ReadTable<'_>, column: &str) -> Result<f64> {
        self.check_table(table)?;
        let column = stats_column(self.folder, &table.name, &table.schema, column)?;
        let source = Source {
            lookup: &|target| self.used_statistics(table, target, true),
            sample: &|| self.sample(table),
        };
        average_rows(column, self.row_count(table)?, &source)
    }

    /// An estimate of how many entries of the multi-entry index `index` of `table` meet `condition` (TJ23 of the text
    /// and JSON conditions PRD), from the statistics of its entries, with the rules of [`estimate`](Self::estimate): it
    /// samples when it has none. The estimated rows are entries, from zero to those the index has.
    pub(crate) fn estimate_entries(
        &self,
        table: &ReadTable<'_>,
        index: &str,
        condition: &EntryCondition<'_>,
    ) -> Result<Estimate> {
        self.check_table(table)?;
        let source = Source {
            lookup: &|target| self.used_statistics(table, target, true),
            sample: &|| self.sample(table),
        };
        let rows = self.row_count(table)?;
        let estimate =
            estimate_entries(&table.schema, index, rows, table.stats, condition, &source)?;
        if estimate.stale {
            self.store.request_renewal(table.id, &table.name);
        }
        Ok(estimate)
    }

    /// The statistics of `target` of `table` that the transaction uses (EC1, EC3), and whether they are its own; the
    /// saved ones are read from its snapshot, which has those of the last commit that changed them since the store
    /// opened, as every commit that changes them sets them (EC4). For an estimate, a failure to read them gives none,
    /// so that it samples (EC5).
    pub(crate) fn used_statistics(
        &self,
        table: &ReadTable<'_>,
        target: Target,
        estimating: bool,
    ) -> Result<(Option<Arc<ColumnStats>>, bool)> {
        let read = || saved_target(&self.inner, table.stats, target);
        let key = (table.id, table.name.as_str(), target);
        let shared = match (self.store).seen(key, table.stats, estimating, &read) {
            Ok(shared) => shared,
            Err(_) if estimating => None,
            Err(error) => return Err(error),
        };
        let mut own = (self.own_statistics.lock()).unwrap_or_else(PoisonError::into_inner);
        let rows = self.row_count(table)?;
        Ok(choose(shared, rows, &mut own.map, (table.id, target)))
    }

    /// Samples `table` for an estimate (ST3) and shares what it can (EC2, EC3).
    fn sample(&self, table: &ReadTable<'_>) -> Result<Built> {
        sampling_allowed()?;
        let own = || (self.own_statistics.lock()).unwrap_or_else(PoisonError::into_inner);
        let room = self.store.reserve_own(&table.schema, &mut own())?;
        let sampled = (self.build_statistics(table, None))
            .and_then(|built| Ok((built, self.row_count(table)?)));
        let (built, rows) = match sampled {
            Ok(sampled) => sampled,
            Err(error) => {
                crate::Shared::release_own(&mut own(), room);
                return Err(error);
            }
        };
        let shared = self.store.share_sample(&built);
        crate::Shared::keep_own(&built, &shared, rows, room, &mut own());
        Ok(built)
    }
}

impl WriteTransaction<'_> {
    /// An estimate of how many rows of `table` meet `condition`, with the failures and rules of
    /// [`ReadTransaction::estimate`], counting the rows this transaction sees. When it samples, it reads the snapshot a
    /// new read transaction would see, without the write's changes; when that snapshot lacks the table, the column or
    /// the rows after an emptying of this write, or this write changed them, it reads what the write sees, and that
    /// statistic serves only this write (ST3, EC1). It is not a change for T10 and ends no reference.
    pub fn estimate(&self, table: &WriteTable<'_>, condition: &Condition<'_>) -> Result<Estimate> {
        self.check_write_table(table)?;
        condition_names(self.folder, condition)?;
        let state = self.live_table(table)?;
        if let Condition::EqualColumns(pairs) = condition {
            let (rows, stats, name, schema, id) = (
                state.count,
                state.stats,
                state.name.clone(),
                state.schema.clone(),
                state.id(),
            );
            drop(state);
            let source = Source {
                lookup: &|target| self.used_statistics(table, target, true),
                sample: &|| self.sample_built(table, id, &name, &schema, stats),
            };
            let estimate =
                estimate_columns(self.folder, &name, &schema, stats, rows, pairs, &source)?;
            if estimate.stale {
                self.store.request_renewal(id, &name);
            }
            return Ok(estimate);
        }
        drop(state);
        self.estimate_column(table, condition.column(), |name, _, column| {
            check(self.folder, name, column, condition)
        })
    }

    /// An estimate of how many rows of `table` have a value of `column` that starts with `start`, as
    /// [`ReadTransaction::estimate_prefix`] gives it, counting the rows this write sees.
    pub(crate) fn estimate_prefix(
        &self,
        table: &WriteTable<'_>,
        column: &str,
        start: &Value<'_>,
    ) -> Result<Estimate> {
        self.check_write_table(table)?;
        self.folder.check_column_name(column)?;
        self.estimate_column(table, column, |name, schema, column| {
            check_prefix(self.folder, name, schema, column, start)
        })
    }

    /// The estimate of a condition on `column` of `table` that `check` checks, given the table's name and schema.
    fn estimate_column(
        &self,
        table: &WriteTable<'_>,
        column: &str,
        check: impl FnOnce(&str, &TableSchema, &SchemaColumn) -> Result<Checked>,
    ) -> Result<Estimate> {
        let state = self.live_table(table)?;
        let column = stats_column(self.folder, &state.name, &state.schema, column)?.clone();
        let checked = check(&state.name, &state.schema, &column)?;
        let (rows, stats, name, schema, id) = (
            state.count,
            state.stats,
            state.name.clone(),
            state.schema.clone(),
            state.id(),
        );
        drop(state);
        if rows == 0 {
            return Ok(Estimate {
                rows: 0.0,
                stale: false,
                joint: true,
            });
        }
        let found = match self.used_statistics(table, Target::Column(column.id), true)? {
            (Some(found), own) if own || !too_small(&found, rows) => found,
            _ => {
                let built = self.sample_built(table, id, &name, &schema, stats)?;
                let found = built.columns.into_iter().find(|(c, _)| *c == column.id);
                found.expect("every column but vectors").1
            }
        };
        let stale = super::stats::is_stale(found.rows, found.counter, stats.counter);
        if stale {
            self.store.request_renewal(id, &name);
        }
        Ok(estimate_with(
            &schema, &column, &checked, &found, rows, stale,
        ))
    }

    /// The rows of `table` that an equality on `column` with a value not known yet meets on average, as
    /// [`ReadTransaction::average_rows`] gives them, counting the rows this write sees.
    pub(crate) fn average_rows(&self, table: &WriteTable<'_>, column: &str) -> Result<f64> {
        self.check_write_table(table)?;
        let state = self.live_table(table)?;
        let column = stats_column(self.folder, &state.name, &state.schema, column)?.clone();
        let (rows, stats, name, schema, id) = (
            state.count,
            state.stats,
            state.name.clone(),
            state.schema.clone(),
            state.id(),
        );
        drop(state);
        let source = Source {
            lookup: &|target| self.used_statistics(table, target, true),
            sample: &|| self.sample_built(table, id, &name, &schema, stats),
        };
        average_rows(&column, rows, &source)
    }

    /// An estimate of how many entries of the multi-entry index `index` of `table` meet `condition`, as
    /// [`ReadTransaction::estimate_entries`] gives it, counting the rows this write sees.
    pub(crate) fn estimate_entries(
        &self,
        table: &WriteTable<'_>,
        index: &str,
        condition: &EntryCondition<'_>,
    ) -> Result<Estimate> {
        self.check_write_table(table)?;
        let state = self.live_table(table)?;
        let (rows, stats, name, schema, id) = (
            state.count,
            state.stats,
            state.name.clone(),
            state.schema.clone(),
            state.id(),
        );
        drop(state);
        let source = Source {
            lookup: &|target| self.used_statistics(table, target, true),
            sample: &|| self.sample_built(table, id, &name, &schema, stats),
        };
        let estimate = estimate_entries(&schema, index, rows, stats, condition, &source)?;
        if estimate.stale {
            self.store.request_renewal(id, &name);
        }
        Ok(estimate)
    }

    /// The statistics of `target` of `table` that this write uses, and whether they are its own (EC1, EC3): those
    /// it built of what it changed or saved when analyzing, and none for what it changed without them, without
    /// reading the shared ones; otherwise as a read transaction, the saved ones read through a new read, so that a
    /// failure is not this write's (EC5).
    pub(crate) fn used_statistics(
        &self,
        table: &WriteTable<'_>,
        target: Target,
        estimating: bool,
    ) -> Result<(Option<Arc<ColumnStats>>, bool)> {
        let (id, name, stats, rows, changed) = {
            let state = self.live_table(table)?;
            let changed = state.changed(target);
            (
                state.id(),
                state.name.clone(),
                state.stats,
                state.count,
                changed,
            )
        };
        let key = (id, target);
        let private = self.private_statistics.borrow().get(&key).cloned();
        if let Some(private) = private.filter(|p| p.counter >= stats.emptied) {
            return Ok((Some(private), true));
        }
        if changed {
            return Ok((None, true));
        }
        let read = || {
            let read = self.store.read()?;
            match super::worker::find_table(&read, id, &name)? {
                Some(committed) => saved_target(&read.inner, committed.stats, target),
                None => Ok(None),
            }
        };
        let shared = match (self.store).seen((id, &name, target), stats, estimating, &read) {
            Ok(shared) => shared,
            Err(_) if estimating => None,
            Err(error) => return Err(error),
        };
        Ok(choose(
            shared,
            rows,
            &mut self.own_statistics.borrow_mut().map,
            key,
        ))
    }

    /// Samples the table `id` for an estimate of this write (ST3): the snapshot a new read sees, shared with the
    /// other transactions when it can (EC2, EC3), when it has the table with every column and index of `schema`,
    /// and this write changed none of them; otherwise what this write sees, for this write only (EC1).
    fn sample_built(
        &self,
        table: &WriteTable<'_>,
        id: u64,
        name: &str,
        schema: &TableSchema,
        stats: TableStats,
    ) -> Result<Built> {
        sampling_allowed()?;
        let changed = self.live_table(table)?.changed_any();
        // Before any room is reserved, so that nothing fails between the reservation and keeping the sample.
        let count = self.row_count(table)?;
        let read = self.store.read().map_err(|error| self.inner.fail(error))?;
        let committed = match read.open_table(name) {
            Ok(handle)
                if !changed
                    && handle.id == id
                    && handle.stats.counter >= stats.emptied
                    && (schema.columns().iter())
                        .all(|c| handle.schema.columns().iter().any(|h| h.id == c.id))
                    && (schema.indexes().iter())
                        .all(|i| handle.schema.indexes().iter().any(|h| h.id == i.id)) =>
            {
                let own = &self.own_statistics;
                let room = (self
                    .store
                    .reserve_own(&handle.schema, &mut own.borrow_mut()))
                .map_err(|error| self.inner.fail(error))?;
                match read.build_statistics(&handle, None) {
                    Ok(built) => Some((built, room)),
                    Err(error) => {
                        crate::Shared::release_own(&mut own.borrow_mut(), room);
                        return Err(self.inner.fail(error));
                    }
                }
            }
            Ok(_) => None,
            Err(error)
                if matches!(
                    error.kind(),
                    crate::ErrorKind::TreeNotFound | crate::ErrorKind::DifferentTreeType
                ) =>
            {
                None
            }
            // A sample that fails is this write's failure (T11).
            Err(error) => return Err(self.inner.fail(error)),
        };
        Ok(match committed {
            Some((built, room)) => {
                let shared = self.store.share_sample(&built);
                let mut own = self.own_statistics.borrow_mut();
                crate::Shared::keep_own(&built, &shared, count, room, &mut own);
                built
            }
            None => {
                self.store.statistics.sampled();
                let built = self.build_own(table, name, schema, None, count, stats.counter)?;
                let state = self.live_table(table)?;
                let mut private = self.private_statistics.borrow_mut();
                let mut own = self.own_statistics.borrow_mut();
                for (target, stats) in targets(&built) {
                    let mine = if state.changed(target) {
                        &mut private
                    } else {
                        &mut own.map
                    };
                    mine.insert((id, target), Arc::clone(stats));
                }
                built
            }
        })
    }
}

/// Fails with the invalid size of a column name of `condition` (ST12), before the table and its columns.
fn condition_names(folder: Folder<'_>, condition: &Condition<'_>) -> Result<()> {
    match condition {
        Condition::Equal { column, .. } | Condition::Range { column, .. } => {
            folder.check_column_name(column)
        }
        Condition::EqualColumns(pairs) => pairs
            .iter()
            .try_for_each(|(name, _)| folder.check_column_name(name)),
    }
}

/// What statistics are of: a column, or a prefix of an index's key (ST17).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Target {
    Column(u64),
    Prefix(u64, u8),
}

/// Where an estimate on several columns finds statistics: those the transaction sees, with whether they are its own,
/// and a sample of the table when one is missing (ST3).
struct Source<'a> {
    lookup: &'a dyn Fn(Target) -> Result<(Option<Arc<ColumnStats>>, bool)>,
    sample: &'a dyn Fn() -> Result<Built>,
}

/// The estimate of the equality in several columns `pairs` (ST18) on the table `table` of `schema`, whose statistics
/// part `stats` and `rows` rows the transaction sees.
fn estimate_columns(
    folder: Folder<'_>,
    table: &str,
    schema: &TableSchema,
    stats: TableStats,
    rows: u64,
    pairs: &[(&str, Value<'_>)],
    source: &Source<'_>,
) -> Result<Estimate> {
    let invalid = |column: Option<&str>, rule| Error::InvalidValue {
        json: None,
        folder: folder.owned(),
        table: Some(table.to_owned()),
        column: column.map(str::to_owned),
        sequence: None,
        rule,
    };
    // The names' sizes and the columns first, then the list's own rules, then the values (ST12).
    for (name, _) in pairs {
        folder.check_column_name(name)?;
    }
    let mut columns: Vec<(&SchemaColumn, Checked)> = Vec::with_capacity(pairs.len());
    for (name, _) in pairs {
        columns.push((stats_column(folder, table, schema, name)?, Checked::Null));
    }
    if pairs.is_empty() {
        return Err(invalid(None, ValueRule::InvalidRange));
    }
    for (at, (name, _)) in pairs.iter().enumerate() {
        if pairs[..at].iter().any(|(other, _)| other == name) {
            return Err(invalid(Some(name), ValueRule::RepeatedColumn));
        }
    }
    for ((column, checked), (_, value)) in columns.iter_mut().zip(pairs) {
        let condition = Condition::Equal {
            column: &column.name,
            value: value.clone(),
        };
        *checked = check(folder, table, column, &condition)?;
    }
    let zero = Estimate {
        rows: 0.0,
        stale: false,
        joint: true,
    };
    if rows == 0 {
        return Ok(zero);
    }
    // The groups: the longest index prefixes whose columns are all in the condition and not yet covered, the first
    // index by name on a tie; then each column left on its own.
    let mut covered = vec![false; columns.len()];
    let mut groups: Vec<(Target, Vec<usize>)> = Vec::new();
    loop {
        let mut best: Option<(u64, u8, Vec<usize>)> = None;
        // A multi-entry index's statistics are of its entries, not its rows (TJ23).
        for index in schema.indexes().iter().filter(|i| !i.is_multi_entry()) {
            for k in (2..=index.key.len()).rev() {
                let at: Option<Vec<usize>> = (index.key[..k].iter())
                    .map(|key| {
                        columns
                            .iter()
                            .position(|(c, _)| c.id == key.id)
                            .filter(|at| !covered[*at])
                    })
                    .collect();
                if let Some(at) = at
                    && best
                        .as_ref()
                        .is_none_or(|(_, best_k, _)| usize::from(*best_k) < k)
                {
                    best = Some((index.id, u8::try_from(k).expect("at most 32"), at));
                    break;
                }
            }
        }
        let Some((index, k, at)) = best else {
            break;
        };
        for a in &at {
            covered[*a] = true;
        }
        groups.push((Target::Prefix(index, k), at));
    }
    for (at, (column, _)) in columns.iter().enumerate() {
        if !covered[at] {
            groups.push((Target::Column(column.id), vec![at]));
        }
    }
    // Their statistics, sampling once when one is missing or too small, unless they are the transaction's own (ST2,
    // ST3, EC3).
    let mut found: Vec<Option<Arc<ColumnStats>>> = Vec::with_capacity(groups.len());
    for (target, _) in &groups {
        let (stats, own) = (source.lookup)(*target)?;
        found.push(stats.filter(|f| own || !too_small(f, rows)));
    }
    if found.iter().any(Option::is_none) {
        let built = (source.sample)()?;
        for ((target, _), slot) in groups.iter().zip(&mut found) {
            let stats = match target {
                Target::Column(column) => built
                    .columns
                    .iter()
                    .find(|(c, _)| c == column)
                    .map(|(_, s)| Arc::clone(s)),
                Target::Prefix(index, k) => (built.prefixes.iter())
                    .find(|((i, n), _)| i == index && n == k)
                    .map(|(_, s)| Arc::clone(s)),
            };
            *slot = stats;
        }
    }
    let mut stale = false;
    let mut fractions = Vec::with_capacity(groups.len());
    for ((target, at), found) in groups.iter().zip(&found) {
        let found = found.as_ref().expect("built for every column and prefix");
        stale |= super::stats::is_stale(found.rows, found.counter, stats.counter);
        let fraction = match target {
            Target::Column(_) => fraction(found, &columns[at[0]].1),
            Target::Prefix(index, _) => {
                // The combination in the index's own encoding, with its directions and null orders (ST17).
                let index = (schema.indexes().iter())
                    .find(|i| i.id == *index)
                    .expect("a group of an index of the schema");
                let mut element = Vec::new();
                for (position, a) in at.iter().enumerate() {
                    let (column, _) = columns[*a];
                    let value = normalize(&column.ty, true, pairs[*a].1.clone().into_owned())
                        .map_err(|rule| invalid(Some(&column.name), rule))?;
                    let key = KeyColumn {
                        ty: column.ty,
                        direction: index.key[position].direction,
                        nulls: index.key[position].nulls,
                        nullable: true,
                        collation: column.collation.unwrap_or_default(),
                    };
                    key.encode(&value, &mut element)
                        .map_err(|rule| invalid(Some(&column.name), rule))?;
                }
                // A group with a large value is the prefix's large fraction, and the other combinations share what
                // the frequent ones and the large values leave, as an equality of ST2 (ST18, IC7 of the collation
                // PRD).
                let large = (at.iter())
                    .any(|a| matches!(columns[*a].1, Checked::Equal { large: true, .. }));
                if large {
                    found.large
                } else {
                    combination_fraction(found, &element)
                }
            }
        };
        fractions.push(fraction);
    }
    // Exact rules: a null in a column without nulls; every column of the primary key or of a unique index given.
    if columns
        .iter()
        .any(|(c, checked)| matches!(checked, Checked::Null) && !c.nullable)
    {
        return Ok(Estimate { stale, ..zero });
    }
    // The exponential backoff biased to overestimate: f1 × f2^(1/4) × f3^(1/16) × f4^(1/64).
    fractions.sort_by(f64::total_cmp);
    let combined: f64 = (fractions.iter().take(4).enumerate())
        .map(|(at, f)| f.powf(0.25f64.powi(i32::try_from(at).expect("four"))))
        .product();
    let rows_f = rows as f64;
    let mut estimate = (combined * rows_f).clamp(0.0, rows_f);
    let given = |id: u64| {
        (columns.iter()).any(|(c, checked)| c.id == id && !matches!(checked, Checked::Null))
    };
    let key = schema.primary_key();
    let whole_key = key.iter().all(|name| {
        schema
            .columns()
            .iter()
            .any(|c| c.name == *name && given(c.id))
    });
    let unique = (schema.indexes().iter())
        .any(|index| index.unique && index.key.iter().all(|k| given(k.id)));
    if whole_key || unique {
        estimate = estimate.min(1.0);
    }
    Ok(Estimate {
        rows: estimate,
        stale,
        joint: groups.len() == 1,
    })
}

/// The estimate of the entries of the multi-entry index `index` of `schema` that meet `condition` (TJ23 of the text and
/// JSON conditions PRD), for a transaction that sees `rows` rows and the statistics part `stats`, from the statistics
/// of the index's prefixes that `source` gives, sampling once when one is missing or too small (ST2, ST3, EC3):
///
/// - every entry, those of the rows read in proportion to the table's rows;
/// - an equality on the first column, or on a prefix of two or more, as an equality of ST2 or ST18 over the entries;
///   with an unknown value, the entries over the distinct values or combinations (PE12);
/// - bounds or the start of the values of the first column, as an interval of ST2 over its histogram; of a later
///   column, which has no statistics of its own, they leave the prefix's entries.
fn estimate_entries(
    schema: &TableSchema,
    index: &str,
    rows: u64,
    stats: TableStats,
    condition: &EntryCondition<'_>,
    source: &Source<'_>,
) -> Result<Estimate> {
    let zero = Estimate {
        rows: 0.0,
        stale: false,
        joint: true,
    };
    let definition = (schema.indexes().iter())
        .find(|i| i.name == index && i.is_multi_entry())
        .expect("a multi-entry index of the schema");
    if rows == 0 {
        return Ok(zero);
    }
    let key = super::index::EntryLayout::key_columns(schema, definition);
    let k = match condition {
        EntryCondition::All => 1,
        EntryCondition::Average(k) => *k,
        EntryCondition::Values { prefix, .. } => prefix.len(),
    }
    .clamp(1, key.len());
    let target = Target::Prefix(
        definition.id,
        u8::try_from(k).expect("at most 32 key columns"),
    );
    let found = match (source.lookup)(target)? {
        (Some(found), own) if own || !too_small(&found, rows) => found,
        _ => {
            let built = (source.sample)()?;
            let found =
                (built.prefixes.into_iter()).find(|((i, n), _)| Target::Prefix(*i, *n) == target);
            // A sample builds every prefix of every index; were one missing, as in a cancelled build, which no
            // estimate's sample is, the estimate would be the table's rows, as with the planning budget spent.
            match found {
                Some((_, found)) => found,
                None => {
                    return Ok(Estimate {
                        rows: rows as f64,
                        ..zero
                    });
                }
            }
        }
    };
    let stale = super::stats::is_stale(found.rows, found.counter, stats.counter);
    let entries = found.entry_count();
    // The first column's values as its statistics keep them (IC8 of the collation PRD).
    let first = KeyColumn {
        collation: key[0].collation,
        ..KeyColumn::primary(key[0].ty)
    };
    let fraction = match condition {
        EntryCondition::All => 1.0,
        EntryCondition::Average(1) => {
            (1.0 - found.nulls - found.large).clamp(0.0, 1.0) / found.distinct.max(1.0)
        }
        EntryCondition::Average(_) => (1.0 - found.large).clamp(0.0, 1.0) / found.distinct.max(1.0),
        EntryCondition::Values {
            prefix,
            lower,
            upper,
            start,
        } => match prefix.len() {
            0 => {
                let range = match start {
                    Some(start) => {
                        starts_bounds(Vec::new(), &first, start).map(|r| (r.lower, r.upper))
                    }
                    None => element_bound(&first, lower)
                        .and_then(|lower| Ok((lower, element_bound(&first, upper)?))),
                };
                match range {
                    Ok((Bound::Unbounded, Bound::Unbounded)) => 1.0,
                    Ok((lower, upper)) if empty_range(&lower, &upper) => 0.0,
                    Ok((lower, upper)) => fraction(&found, &Checked::Range(lower, upper)),
                    // A value no element of the column holds: no entry.
                    Err(_) => 0.0,
                }
            }
            1 => {
                let checked = match &prefix[0] {
                    Value::Null => Ok(Checked::Null),
                    value => {
                        let mut element = Vec::new();
                        (first.encode(value, &mut element)).map(|()| Checked::Equal {
                            large: is_large_folded(&first, value),
                            element,
                        })
                    }
                };
                checked.map_or(0.0, |checked| fraction(&found, &checked))
            }
            _ => {
                // The combination in the index's own encoding, as an equality of ST18 over the prefix's statistics.
                let mut element = Vec::new();
                let encoded = (prefix.iter().zip(&key))
                    .try_for_each(|(value, column)| column.encode(value, &mut element));
                encoded.map_or(0.0, |()| combination_fraction(&found, &element))
            }
        },
    };
    Ok(Estimate {
        rows: (fraction * entries).clamp(0.0, entries),
        stale,
        joint: true,
    })
}

/// The fraction of the combination `element` of an index prefix whose statistics are `found` (ST18): its own when it is
/// frequent, else what the frequent ones and the large values leave, shared by the other combinations.
fn combination_fraction(found: &ColumnStats, element: &[u8]) -> f64 {
    if let Some((_, f)) = found.frequent.iter().find(|(e, _)| e == element) {
        return *f;
    }
    let frequent: f64 = found.frequent.iter().map(|(_, f)| f).sum();
    (1.0 - found.large - frequent).max(0.0)
        / (found.distinct - found.frequent.len() as f64).max(1.0)
}

/// `bound` as a bound on the elements of `column`.
fn element_bound(
    column: &KeyColumn,
    bound: &Bound<Value<'_>>,
) -> std::result::Result<Bound<Vec<u8>>, ValueRule> {
    let encode = |value: &Value<'_>| {
        let mut element = Vec::new();
        column.encode(value, &mut element).map(|()| element)
    };
    Ok(match bound {
        Bound::Unbounded => Bound::Unbounded,
        Bound::Included(value) => Bound::Included(encode(value)?),
        Bound::Excluded(value) => Bound::Excluded(encode(value)?),
    })
}
