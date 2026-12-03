# Leaf Split After the New Entry — PRD

**Version**: 1.0
**Date**: 2026-11-28
**Parent document**: [Krummi B+ Trees — PRD](trees.prd.en.md) (v1.0)
**Status**: possible future improvement, parked with no implementation plan. It has passed the Codex cross review and
authorizes no implementation; until it is implemented, the leaf split policy stays as it is today.

## Objective and context

Fill the leaves of normal trees when keys arrive in **interleaved ascending series**: several sequences of increasing
keys that are inserted in turns, each in its own zone of the tree. This is what happens, for example, with a secondary
index on (customer, date) when each customer adds records with increasing dates, a table keyed by (tenant, counter), or
several producers that each write with their own counter.

Today these loads leave the leaves **half full**. A leaf that fills up with the end of one series and the start of the
next receives the new entry between the two, so the split for keys in order does not apply (the new entry is not the
last of the leaf) and the leaf is split balancing the bytes of the two halves. The series continues in the right half,
which again contains the start of the next series, and the left half no longer receives anything: each split leaves
behind a half-empty leaf.

This change makes the leaf, in that case, split **right after the new entry**: the left leaf is left full with the
series up to the new entry, and the right one starts with the next series. The following entries of the series fall at
the end of the left leaf and continue with the split for keys in order that already exists. This is what PostgreSQL
does in its indexes (split after the new item).

**Why**: in the experiment that led to this PRD (Linux, 1 million entries of 100 bytes, median of three rounds), 16
interleaved series took 29,538 pages against 15,211 for the same entries in key order; with the split after the new
entry, 15,252 (−48 %), with 23 % less time to store them and scans 40 % faster. With 1,000 series, −46 % of pages and
18 % less time. In random loads (keys of 16 and 64 bytes, values of 100 bytes to 3 KiB) it gave exactly the same pages
and the same splits as today.

**Why now**: tables with secondary indexes (module 7) already rely on normal trees, and an index whose key starts with
a grouping column followed by an increasing one is one of their usual loads.

This PRD is a change to the trees module outside its split into child PRDs (B2): it is not one of them and does not
count towards the closing of the module. It fixes one case of the leaf split policy, which the parent leaves to the
implementation; the rest of that policy remains left to the implementation. What refines earlier rules is declared in
its decisions and annotated in the affected documents (see [Annotations to other PRDs](#annotations-to-other-prds)).

### Product decisions

| ID | Decision |
|---|---|
| Z1 | **When to split after the new entry**: an entry whose key the tree does not have at that moment of the write is stored, by Store or Add, also if it was removed earlier in the same write. If the entry does not fit in its leaf, falls between two entries of that leaf and **continues the series** of the previous one (Z2), then the leaf is split right after the new entry: the leaf keeps its entries up to the new one, included, and a new leaf to its right receives the following ones. Neither of the two has a minimum fill. If that left part does not fit in an empty leaf, counting the bytes of its entries, the leaf is split with the current policy (Z3); this happens when the new entry takes up more than the entries that would move to the right plus the free room the leaf had. A new entry whose value is stored off its leaf follows this rule like any other: what decides is its key. |
| Z2 | **What continuing the series means** (the rule the experiment measured): let *a* be the number of leading bytes that the new key shares with the key of the previous entry of the leaf and *b* the number it shares with that of the next entry; the new entry continues the series when *a* is at least *b* + 4. The keys are those the tree stores: in a table, the key of its row tree or that of the index entry, with the primary key at the end; in a subtree of a multi-value tree, the values. This is what happens with the key of a series against the first of the next series, and what does not happen with random keys, whose split does not change. A key of fewer than 4 bytes never meets it. |
| Z3 | **The other splits follow the current policy**, which remains left to the implementation (parent). They are these: a new entry after the last of its leaf, which today uses the split for keys in order; a new entry before the first of its leaf; one that does not continue the series; one that continues it but whose left part does not fit (Z1); and every change to the value of a key that already exists, also when a multi-value tree adds a value to an existing key or a value starts to be stored off its leaf. The last four use today the split that balances the bytes of the two halves. Branches and merges do not change. |
| Z4 | **Where it applies**: in the leaves of normal trees, also when the tree is a single leaf, and in everything that relies on them: the catalog, multi-value trees (the tree of their keys and the subtree of each key, whose keys are the values) and tables, with their row tree and their indexes. It does not apply in fixed-size trees, which have their own split. Branches store other separator keys, because the leaves are cut at another place, and this is accepted. A new leaf that is left below a quarter of a page after the cut is not merged for that reason, as today after a split for keys in order; merges remain those of today in each later write of the leaf, when adding, changing or removing entries. |
| Z5 | **What changes and what does not**: operations return the same and fail with the same error classes; the guarantees of order, snapshots and crashes hold unchanged (AC-B7, AC-B17, AC-B18). What changes is where a leaf is cut in the case of Z1 and, with it, the pages in use that the store information gives (P12), on disk and in temporary mode, the pages that a write modifies and what it takes up in the journal (the leaf that is cut is rewritten, whereas the split for keys in order leaves it as it is), and the point at which a write near the maximum size or a full disk (P10, G7) fails or stops failing. Leaves already stored are not reorganized: an existing store changes only in the leaves that are split after the change. |
| Z6 | **Format** (B12): the change is compatible. The pages it writes have the same organization as today, so an earlier engine safely reads and modifies a store written with the change, and the new engine opens one written before. The format version remains `16`. |
| Z7 | **Measurement** (B12, no threshold by D5): reproducible, run by hand on Windows and on Linux, outside continuous integration and the normal tests. It compares the engine before and after the change on the same machine, on stores on disk with durable commit, with writes of 1,000 entries, 1 million entries and fixed seeds. Loads: values of 100 bytes with random keys of 16 bytes; the same in key order; in 16 and in 1,000 series (8 bytes of the series number and 8 of an increasing counter, one entry of each series per turn); and in 1,000 groups (8 bytes of group and 8 random), with the entries in random order; random keys of 64 bytes with values of 8 bytes; and, as an exception to the number of entries and the size of the writes, 128 MiB of values of 1, 2 and 3 KiB with random keys of 16 bytes, in writes of 16 MiB. For each one it reports the time to store it and the pages in use; after reopening, the time to read all the keys in a random order of fixed seed and that to scan the tree; and the time and pages in use after removing half of the keys at random. The closing report includes its results, also if some load gets worse. |

### Starting state

Verified on 2026-11-28 in the code:

| Aspect | Situation |
|---|---|
| Leaf split of normal trees | In two. If the new entry goes after the last of its leaf, in any leaf of the tree, the leaf does not change and the new leaf starts with the new entry; otherwise it is cut balancing the bytes of the two halves. |
| Branch split | The same rule for an entry after the last one; otherwise, balancing the bytes. |
| Merges | A leaf or branch below a quarter of a page is merged with a neighbor when both fit in one page. |
| Fixed-size trees | Their own split, by number of entries, with the same rule for an entry after the last one. |
| Interleaved series | They leave the leaves half full: almost twice the pages of key order (*Why*). |
| Experiment | A prototype with the rule of Z2 was measured on Linux and passed the tests of the trees and those of the tables; it did not check whether the left part fits in a page (Z1), a case its loads did not reach. |

## Actors

- **Integrating developer**: stores and reads trees and tables as until now; nothing they use changes. Their loads of
  interleaved series take fewer pages.
- **Maintainer**: runs on Windows and on Linux the tests and the measurement of Z7, and the manual check of AC-Z8.

## Flow

1. An application inserts keys of several ascending series in turns, for example rows of 16 customers with increasing
   dates in a table with an index on (customer, date).
2. When the leaf that holds the end of one series and the start of the next fills up, the new entry of the first series
   falls between the two and continues its series: the leaf is split right after it (Z1).
3. The next entry of that series goes after the last of the left leaf, already full, and follows today's split for keys
   in order (Z3): the series fills new leaves one after another.
4. Reads, scans and merges work as today (Z5).

## Validations and messages

There are no new situations, error classes or error data.

## Output

Nothing that an operation returns changes in shape (Z5); the store information (P12) adds no data and the format
version remains `16` (Z6).

## Reuse

- The current leaf split policy, for all the cases that are not that of Z1 (Z3).
- The pages in use of the store information (P12), for the tests and the measurement.
- The measurement of the experiment, as the basis of that of Z7.

## Out of scope

- Descending series (a new entry before the first of its leaf that continues the series of the next one).
- Branches, their split and their fill level (Z3, Z4).
- Fixed-size trees (5.5), with their own split (Z4).
- Reorganizing already stored half-full leaves (Z5).
- Redistributing entries between neighboring leaves when splitting or deleting, as SQLite does, which the same
  experiment measured and is a separate change.
- Shortening the separator keys of branches and storing the repeated keys of an index once.
- Changing from what size a value is stored off its leaf, the merges, a minimum size of the new leaf after the cut, or
  leaving free room when splitting.
- A public option to enable or disable the rule, and split statistics in the store information.
- Performance thresholds (module 6, D5).

## Left to the implementation

- How the measurement compares the engine before and after the change without a public option, and its units and
  repetitions, within Z7.
- How AC-Z7 obtains a store written by the earlier engine (a saved test file or another means).

## Acceptance criteria

Those of the ancestors apply and must keep passing unchanged. Each criterion is checked on a store on disk and in
temporary mode, except the parts that reopen the store or cause crashes, which are on disk only. The tests use
knowledge of the implementation to know which rule cut each leaf that is split.

1. **AC-Z1** — Given 16 series of keys of 16 bytes (the series numbers 0 to 15 in the first 8 bytes and a counter from
   0 in the last 8, both with the most significant byte first) with values of 100 bytes, stored in the order series 0,
   1, …, 15, 0, 1, … (6,250 turns, which continue from one write to the next) in writes of the next 1,000 entries up
   to 100,000 entries, and the same entries stored in key order in another store, also in writes of 1,000, when the
   information of both stores is queried, then the pages in use of the first are at most 10 % more than those of the
   second, at least one leaf was cut after the new entry, and all the entries are read identical by key and in order
   (Z1). The experiment gave 0.3 % more with 1 million entries.
2. **AC-Z2** — Given 100,000 random keys of 16 bytes from a fixed seed that the test leaves written down, with values
   of 100 bytes, stored in writes of 1,000, when they are stored, then no leaf is cut after the new entry (Z2).
3. **AC-Z3** — Given a full leaf, when a new entry is stored before the first of the leaf, the value of an existing key
   is changed to one that does not fit, or a new entry is stored that continues the series but whose left part would not
   fit in an empty leaf, then the leaf is not cut after the new entry, and the two resulting leaves have, in order, the
   same entries as the leaf with the change (Z1, Z3).
4. **AC-Z4** — Given a full leaf and a new key between two of its entries, when *a* is *b* + 4, then the leaf is cut
   after the new entry; and when *a* is *b* + 3, it is not (Z2).
5. **AC-Z5** — Given random operations of storing, adding, changing and removing entries, mixed with interleaved series
   that cut leaves after the new entry at least once in each case, in a normal tree that starts with a single leaf, in
   a multi-value tree with keys whose values start in the entry itself and move to a subtree, in the catalog with names
   of trees in series and in a table with a secondary index on two columns, when they are committed and, on disk, the
   store is reopened, then the content matches an in-memory model at each commit (Z1, Z4).
6. **AC-Z6** — Given a load of interleaved series that cuts leaves after the new entry, when AC-B7, AC-B17 and AC-B18
   are repeated, including the failures in the middle of a split in that cut, then they hold the same (Z5).
7. **AC-Z7** — Given a store written by the earlier engine with interleaved series, when it is opened with the change,
   entries that cut leaves after the new entry are added to it and it is committed, then it is read and modified
   without error and the format version is `16` (Z6, AC-B12).
8. **AC-Z8** — Given a store written with the change, with leaves cut after the new entry, when the earlier engine
   opens it, reads it entirely, adds and removes entries and it is committed, then everything works without error. It
   is a manual check, done once, whose result goes in the closing report (Z6).
9. **AC-Z9** — Given the measurement of Z7, when it is run on Windows and on Linux before and after the change, then it
   reports for each load the times and the pages in use of Z7, and the results are left in the closing report (Z7).

## Annotations to other PRDs

This PRD refines rules of earlier documents, which carry the corresponding annotations:

- B+ Trees, *Left to the implementation*: the split policy of the leaves of normal trees remains left to the
  implementation except for the cut after the new entry, which Z1 and Z2 fix.
- B+ Trees, B2: this change is not one of the child PRDs of the split and does not count towards the closing of the
  module.

Reviewed without annotation: fixed-size trees (their split does not change) and the statistics of tables, whose pages
count in the totals (ST13) but which do not depend on how many pages a tree takes up.

## References

- Parent: [trees.prd.en.md](trees.prd.en.md) v1.0
- Root: [krummi.prd.en.md](../krummi.prd.en.md) v1.1
- Related: [pager.prd.en.md](../pager/pager.prd.en.md) (P10, P12), [trees-keys.prd.en.md](trees-keys.prd.en.md),
  [trees-multivalue.prd.en.md](trees-multivalue.prd.en.md), [trees-fixed-size.prd.en.md](trees-fixed-size.prd.en.md),
  [trees-large-values.prd.en.md](trees-large-values.prd.en.md) (V4),
  [tables-statistics.prd.en.md](../tables/tables-statistics.prd.en.md)
- Experiment: branch `exp/three-way-split`, log of the three-way split and its variants, section *PostgreSQL ideas*
- PostgreSQL, choice of the split point: <https://github.com/postgres/postgres/blob/master/src/backend/access/nbtree/nbtsplitloc.c>

## Elaboration time

Measured from the Claude Code session history. When the person takes more than 10 min to reply, 10 min count and the rest is discarded as idle time. Interventions: messages and answers from the person after the initial request.

| Session | Start | Wall clock | Discarded | Active | Agent | Person | Interventions |
|---|---|---|---|---|---|---|---|
| bd78ad37 | 2026-11-28 11:26 UTC+00:00 | 8 h 0 min | 2 h 43 min | 5 h 18 min | 3 h 34 min | 1 h 44 min | 42 |

<!-- prd-time: [{"session": "bd78ad37-b3f6-4a43-abf1-25e6b78bda39", "start": "2026-11-28T11:26:42.943000+00:00", "wall": 28808, "discarded": 9756, "agent": 12814, "human": 6236, "interventions": 42, "idle_minutes": 10}] -->
