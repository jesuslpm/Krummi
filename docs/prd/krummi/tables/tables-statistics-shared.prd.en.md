# Statistics Shared by the Whole Store — PRD

**Version**: 1.0
**Date**: 2026-11-29
**Parent document**: [Table Statistics — PRD](tables-statistics.prd.en.md) (v1.0)

> English translation of [tables-statistics-shared.prd.md](tables-statistics-shared.prd.md). The Spanish original is authoritative if they differ.

## Objective and context

Today a transaction sees the stored statistics that its snapshot commits and those the store holds in memory, and uses
those with the highest source counter (ST1). Those in memory are already shared, an exception to G3 of the root; the
stored ones follow snapshot isolation. For that reason each transaction reads from the store again the stored ones it
needs, and a read opened before new ones are committed does not see them if they are not in memory, such as those of
analyze in a write (ST1, ST7). The first estimate of each transaction pays for that read: about 3 µs in the measurement
of the `queries-overhead` execution, more than a lookup by integer key.

Statistics are approximations, they get older with each write that does not recompute them, and they never change the
result of a query, only its plan. Isolating them by snapshot does not give exactness. This PRD makes all transactions
see **the same statistics**, the **shared** ones of the store, even if they were committed after their snapshot began;
whoever commits new statistics, or removes them, changes them for everyone at that moment; and what is stored is read
from the store only once since it is opened. The user asked for it on 2026-11-29: «Sería ideal que todo el mundo viera las
mismas estadísticas. El escritor de estadísticas invalida la caché a nivel de almacén de las estadísticas de la tabla en
cuestión. Cuando alguien necesita estadísticas y no está en la caché obtiene las últimas estadísticas confirmadas aunque
la trasacción empezara antes de confirmarse las últimas estadísticas.» (it would be ideal for everyone to see the same
statistics; the statistics writer invalidates the store-level cache of the statistics of the table in question; when
someone needs statistics and they are not in the cache, they get the latest committed statistics even if the
transaction began before they were committed). Instead of invalidating, whoever commits leaves the new ones shared (user,
on the option that said it: «También la ausencia», EC4).

This PRD inherits everything from its ancestors; it changes ST1 and ST8 and makes precise ST3, ST5, ST9, ST14 and ST16
of the parent, and it extends the exception to G3 and AC6 of the root and makes an exception to G6 and G12 for the
reading of the stored ones (EC5) (*Annotations to other PRDs*).

### Product decisions

| ID | Decision |
|---|---|
| EC1 | **Which statistics a transaction sees** (changes ST1): of a column or of a prefix of an index of a table, identified by its identity (E2), every transaction, read or write, sees the **shared** ones of the store (EC2), even if they were built or committed after its snapshot began. It sees **its own** instead, which only it sees until it ends, in three cases: (1) a write that created the table, emptied it, or created or removed the column or the index, uses for what it changed those it builds on its view (ST3), without reading the shared ones or the store; (2) a write that analyzed in it (ST7) uses what it stored; and (3) what a transaction built and could not share, in the columns and prefixes in which it sees no shared ones it can use (EC3). |
| EC2 | **The shared ones and when they change**: of each column and each prefix, the shared ones are those with the highest source counter among those built in memory (ST1, ST3, ST6, ST7) and the latest stored ones committed in the store, or none; with equal counters, the shared ones do not change, not even when the equal ones come from analyzing in a write that changed no rows. A commit that stores statistics (the storing of the thread, ST6; analyze on the store or in a write, ST7) or removes them (dropping a column or an index, emptying or dropping the table, also when overwriting it when renaming another, ST8) changes the shared ones when the commit returns, even if it is not yet durable (user: «Al volver la confirmación» (when the commit returns)): every estimate or reading of statistics that begins afterwards uses those or newer ones, and none uses the removed ones, not even a transaction opened before; what remains is what the whole write leaves, so one that removes and analyzes leaves what was analyzed. If the commit later does not become durable (T12), the shared ones stay until the store is closed. A write that is aborted, or whose commit fails, does not change the shared ones, not even if it removed something. Stored ones with a source counter lower than that of the shared ones do not replace them (ST6). What analyzing in a write stores, of the columns and prefixes it built, becomes shared when it is committed (changes "those of analyzing in a write do not go to memory", ST1). |
| EC3 | **What a transaction samples and cannot share** (makes ST3 precise): when a transaction samples (ST3) and ST6 discards what it built of a column or of a prefix, for any of its reasons (after its snapshot the table was emptied or dropped, the column or the index was removed, or the shared ones have a higher source counter), or it shares it but the shared ones are still of fewer than 500 rows for it (ST2, as in a write that inserted many), what it built is valid only for it, until it ends, in the columns and prefixes in which it sees no shared ones it can use (there are none, or they are of fewer than 500 rows for it, ST2), and its following estimates do not sample again for that reason; in the others it keeps using the shared ones and what it built is forgotten. It is checked at each use: when shared ones it can use appear, it uses them and forgets its own of that column or prefix (user: «Propio por columna», «Las compartidas», «Las compartidas nuevas»). What is its own is neither stored nor asked to be stored. |
| EC4 | **What is stored is read once**: since the store is opened, of each column and each prefix, whether there are stored statistics, and which, is read from the store the first time a transaction needs them, and from then on the answer, also that there are none, serves all without reading it again, until a commit changes them (EC2) or the store is closed (ST10) (user: «También la ausencia»). Already answered, without reading the store, are those of a column or a prefix that have some built in memory since the store was opened and those set by a commit: whoever commits statistics leaves them shared, and whoever removes them leaves that there are none, even if nobody had read them before, so a later read of the store does not bring back what was removed. If two transactions need them at the same time, one reads them and the other waits for that read; a commit never waits for it, and a read that began before a commit that changes those statistics does not share what it read: the estimate that asked for it uses it, and the following ones use those of the commit. |
| EC5 | **A failure when reading what is stored**: if reading the stored statistics from the store fails (damage, input/output, out of memory), nothing is remembered and the estimate samples as if there were none (ST3), and it fails, with the class of the sampling, only if that also fails (user: «Muestrear en su lugar»); a failure of the read that the estimate overcomes by sampling does not make it fail, not even in a write (T11 still holds for a sampling that fails). What it builds is shared with the rules of ST6. A reading of statistics (ST16), which never samples, fails with the class of that failure. Whoever was waiting for that read (EC4) tries it again. It is an exception to G6 and G12 of the root, only for this read: damage or an input/output failure when reading the stored ones does not make fail the estimate that samples successfully; a reading of statistics (ST16) and a sampling that fails still fail with their class. |
| EC6 | **Memory** (user: «Sin desalojo»): the shared ones stay in memory until a commit removes them (ST8) or the store is closed, like those in memory today (ST1), with no limit of their own and no eviction; at most, some per column and per index prefix of the tables whose statistics have been needed. Running out of memory when reading what is stored is a failure of EC5; when sharing what an estimate sampled, the estimate uses it as its own (EC3). |
| EC7 | **Storing those that are only in memory** (makes ST9 precise): the next estimate that uses shared ones that are only in memory, because their storing failed or has not yet been committed, asks for them to be stored (ST9); those read from the store, stored by a commit or with the same source counter as the stored ones do not ask for it. In a store that does not accept writes nothing is requested (ST6). |
| EC8 | **Test hooks** (extends ST14): one counts, per table, identified by its identity (E2), how many reads from the store of whether there are stored statistics of a column or of a prefix have begun, also those that fail (EC4); another stops the next of those reads after reading and before sharing what was read; another reports how many transactions are waiting for a stopped read; and another makes the next one fail with a given class (EC5). They are test mechanisms, not public contracts. |
| EC9 | **Measurement** (N11): the closing report includes the measurements of a single load of W1–W32 before and after the change, on Windows and on Linux (user: «N11 completo + EC9»), and measures on Linux, with the table of 1,000,000 rows of `query_overhead`, a query that estimates its paths at each execution (the whole row of each `n` by a non-unique index) with a new read transaction per execution and with all the executions in one transaction, at the base commit of the execution and at the end. There is no new threshold. |

### Starting state

Verified on 2026-11-29 in the code:

- The store holds in memory the latest statistics built of each column and of each prefix (ST1), and asks for them to be
  stored in the background (ST6).
- Each transaction reads from the store the stored statistics that its snapshot commits, once per read transaction since
  the `queries-overhead` execution, and uses those with the higher counter between those and those in memory; with
  equal counters it uses the stored ones.
- A write reads the stored ones of its view, including those it stored when analyzing in it, and also has its own
  statistics of ST3.
- Those of analyzing in a write do not go to memory: a read opened before that write is committed never sees them, and
  a later read reads them from the store.
- After the store is opened, each transaction with an estimate that needs statistics reads the stored ones from the
  store at least once, also when there are none; an estimate on a table that the transaction sees without rows gives
  zero without reading them (ST2).

## Actors

- **Application developer (Rust)**: estimates and reads statistics as today (ST2, ST16); sees the same ones in all
  their transactions.
- **Query planner (module 17)**: estimates at each execution with the shared ones, without reading them from the store.
- **Maintainer**: runs the measurements of EC9.

## Flow

1. The application opens the store; the first estimate of a column reads its stored statistics and shares them
   (EC4).
2. The other transactions, new or opened before, estimate with those without reading the store (EC1).
3. A write analyzes the table and commits; from when the commit returns, every estimate uses the new ones, also that of
   a read opened before (EC2).
4. A read opened before an emptying, which no longer finds shared ones of the rows it sees, samples its snapshot once
   and uses what it read until it ends (EC3).

## Validations and messages

There are no new operations or errors: those of the ancestors apply. A failure when reading the stored ones does not
make an estimate fail, which samples (EC5); it makes a reading of statistics fail with its class, which is one of those
of reading the sample of ST12.

## Output

It does not change in form: estimating returns the estimated rows, whether any statistic used is stale and whether it
is joint (ST2, ST18), and reading the statistics returns the fields of ST16. What changes is which ones the values come
from (EC1), for example:

- a read opened before an analyze in a write is committed reads afterwards, with ST16, the source counter of that
  analyze, and its statistics are not stale for it (the difference of ST5 is negative, as with those in memory);
- a read opened before a column is removed or the table is emptied reads afterwards, with ST16, that there are no
  statistics of that column, without sampling;
- two readings of statistics of the same transaction may give different values if others were committed between them.

## Reuse

- The statistics in memory of the store (ST1) and their discard rules (ST6).
- The background storing and its retries (ST6, ST9).
- The own statistics of a write (ST3).
- `query_overhead` and its estimated query (`queries-overhead` execution) for the measurement.

## Out of scope

- The rows, the modification counter and all the other data of a table still follow G3: only the statistics are
  shared.
- Sharing statistics between open stores, in the same process or in others: each open store has its own.
- Remembering across openings what was in memory without being stored (ST10).
- Changing what is stored, when it is built, the threshold of ST5 or the format of the store.
- Sharing with other transactions the own ones of EC1 before they are committed, or those of EC1 (3) ever.
- Reading the statistics as they were in an earlier snapshot.
- A memory limit, an eviction or an option to configure them (EC6).

## Left to the implementation

- How they are shared, how they are replaced at commit and how a read of the store and a commit that happen at the same
  time are ordered, as long as EC2 and EC4 are met.
- How a table that was dropped and created again with the same name is distinguished, as long as their statistics are
  not mixed (E2).
- How the hooks of EC8 are built.

## Acceptance criteria

Those of the ancestors apply. AC-ST2 («una lectura más antigua que unas estadísticas de memoria las usa y no están
viejas»), AC-ST6 and AC-ST14 (another transaction does not see those a write builds on what only it sees) and AC-ST8
(the next estimate asks to store those that are only in memory) still hold.

1. **AC-EC1** — Given a table with a two-column index, analyzed, and an open read, when a write changes rows, analyzes
   the table and commits, then the read, when estimating a column and an equality on the two columns of the index
   (ST18) and when reading the statistics of the column and of the index, uses those of that analyze (their source
   counter, with ST16), which are not stale for it, without the hook of EC8 counting any read; before committing, only
   the write sees its own; and when another write analyzes and aborts, then no other transaction sees what it built
   (EC1, EC2).
2. **AC-EC2** — Given shared statistics of a table and an open read, when a column is removed, an index is dropped, the
   table is emptied, dropped or overwritten when renaming another, and it is committed, then no estimate or reading of
   statistics that begins afterwards uses the removed ones, not even that of the open read (ST16 says there are none,
   without the hook of EC8 counting reads); when a write removes a column, analyzes and commits, then those of that
   analyze remain; and when the write that removed them aborts, then the shared ones stay (EC2, ST8).
3. **AC-EC3** — Given a read opened before a committed emptying of a table with rows, and rows added after the
   emptying, when the read estimates the same column twice, then the first samples its snapshot and the second does not
   (the hook counts one sampling), both give the rows it sees, and nothing is asked to be stored (the hook of ST14
   counts no request); and a new read that estimates that column samples the new rows (the hook counts another). The
   same when the table is dropped and created again with the same name. Given shared statistics of fewer than 500 rows
   and a write that inserts more than double the rows, when it estimates twice, then it samples only the first time,
   reads with ST16 what it built (its source counter) and nothing is asked to be stored; when another transaction later
   shares some that the write can use, then its next estimate uses them; and when a read samples because of a column
   without statistics of a table whose other columns have shared ones newer than its snapshot, then of those other
   ones it keeps reading, with ST16, the shared ones (EC3).
4. **AC-EC4** — Given an on-disk store with stored statistics of a column, closed and reopened, when ten read
   transactions, one after another, estimate that column, then the hook of EC8 counts one read, that of ST14 no
   sampling and no request to store; when another ten estimate a column without stored statistics, then it counts one
   read and one sampling; and given the first read of another column stopped at its hook after reading, when a second
   transaction estimates that column in another thread, then the hook reports that one is waiting and the second does
   not answer before it is released; and when it is released, then both give the same and the hook counts one read
   begun (EC4, EC7).
5. **AC-EC5** — Given a reading of statistics (ST16) whose read of the stored ones is stopped at its hook after reading,
   when a write analyzes the table and commits without waiting for it, and then it is released, then the stopped one
   returns what it read (its source counter) and every estimate or reading of statistics that begins after the commit
   uses those of that analyze; and when the write, instead of analyzing, empties the table, then none that begins
   afterwards uses the ones read (EC2, EC4).
6. **AC-EC6** — Given a failure of the next read of the stored ones, with each class (EC8), when estimating in a read,
   then the estimate samples and gives its rows, and the next transaction does not sample again; when estimating in a
   write, then it samples and the write commits; and when the statistics are read, then it fails with the class of the
   failure (EC5).
7. **AC-EC7** — Given a temporary store, when AC-EC1 to AC-EC6 are repeated, then they give the same, except what
   depends on reopening (ST11).
8. **AC-EC8** — Given an on-disk store with a commit mode that returns before being durable (G11), when a write
   analyzes the table and its commit returns, then an estimate that begins afterwards uses those of that analyze before
   the commit is durable; with a simulated input/output failure when making it durable (T12), the shared ones stay
   until the store is closed; and when the commit of another write that analyzes fails, then the shared ones do not
   change (EC2).
9. **AC-EC9** — Given the closing of this PRD, when its report is reviewed, then it includes the measurements of EC9:
   those of a single load on Windows and on Linux and that of `query_overhead` at the base commit and at the end
   (AC-N10).

## Annotations to other PRDs

This PRD changes or makes precise rules of earlier documents, which carry these annotations of 2026-11-29 (in their
translations too):

- [krummi.prd.en.md](../krummi.prd.en.md): G3 and AC6 (the exception for the statistics is extended: the stored ones
  are shared too, and every transaction sees the latest committed ones from when the commit returns, even if it is not
  durable and even if they were committed after its snapshot; the rows, the modification counter and the other data
  still follow G3; EC1, EC2); G6 and G12 (exception: damage or an input/output failure when reading the stored
  statistics does not make fail an estimate that samples successfully instead; a reading of statistics and a sampling
  that fails still fail with their class, EC5).
- [tables-statistics.prd.en.md](tables-statistics.prd.en.md): ST1 (changes: what a transaction sees, EC1, and what
  analyzing in a write stores is shared when it is committed, EC2); ST3 (makes precise: what a transaction cannot share
  is valid for it, EC3); ST5 (the negative difference also holds with the shared ones committed after the
  snapshot); ST8 (changes: what a write removes stops being seen by everyone when it is committed, EC2); ST9 (makes
  precise: EC7); ST14 (extends: EC8); ST16 (reads the shared ones and may fail when reading the stored ones, EC1, EC5).

## References

- Parent: [tables-statistics.prd.en.md](tables-statistics.prd.en.md) (ST1, ST2, ST3, ST5, ST6, ST7, ST8, ST9, ST10,
  ST11, ST12, ST14, ST16, ST18, AC-ST2, AC-ST6, AC-ST8, AC-ST14); its parent, [tables.prd.en.md](tables.prd.en.md) (N8,
  N11, AC-N10); the root, [krummi.prd.en.md](../krummi.prd.en.md) (G3, G6, G11, G12, AC6);
  [tables-schema.prd.en.md](tables-schema.prd.en.md) (E2);
  [transactions.prd.en.md](../transactions/transactions.prd.en.md) (T11, T12).
- `queries-overhead` execution: [queries-overhead.md](../../../../odd/done/queries/queries-overhead.md) and its
  [report](../../../../odd/done/queries/queries-overhead-report.md).
