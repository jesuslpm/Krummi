//! AC-PE15, the records of AC-PE19 and the dropped cursor of AC-PE8 (PE20, PE21 of the plans and explain PRD): the
//! execution sink of a store and the record of each execution, built only with a sink; when an execution gives it, on
//! which thread, and every member of it, also for the bounded executions and the three executions of a comparison.

mod support;

use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::thread::ThreadId;
use std::time::SystemTime;

use krummi::query::QueryTx;
use krummi::table::value::{ColumnType, Value};
use krummi::{Column, ErrorKind, Schema, Store, StoreOptions, TableMode};
use krummi_query::{
    CancelToken, ExecuteOptions, ExecutionLimits, ExecutionRecord, ExecutionSink, Explain, Origin,
    RecordNode, RecordedStatement, Role, Statement,
};
use support::{numbers_with, rows, s};

/// What a test keeps of a record, with the thread that received it.
#[derive(Debug, Clone)]
struct Seen {
    thread: ThreadId,
    statement: &'static str,
    plan: String,
    planned: bool,
    origin: Origin,
    transaction_id: u64,
    sequence: u64,
    arg0: Option<String>,
    outcome: &'static str,
    error: Option<ErrorKind>,
    started_at: SystemTime,
    duration_us: u64,
    cpu_us: u64,
    pages: u64,
    rows: u64,
    rows_examined: u64,
    memory_bytes: u64,
    spill_bytes: u64,
    nodes: Vec<RecordNode>,
}

impl Seen {
    fn of(record: &ExecutionRecord<'_>) -> Seen {
        Seen {
            thread: std::thread::current().id(),
            statement: match record.statement {
                RecordedStatement::Query(_) => "query",
                RecordedStatement::Plan(_) => "plan",
            },
            plan: krummi_query::write_plan(&record.plan),
            planned: record.planned,
            origin: record.origin,
            transaction_id: record.transaction_id,
            sequence: record.sequence,
            arg0: record.args.get(0).map(|a| format!("{a:?}")),
            outcome: record.outcome.name(),
            error: match record.outcome {
                krummi_query::Outcome::Failed(e) => Some(e.kind()),
                _ => None,
            },
            started_at: record.started_at,
            duration_us: record.duration_us,
            cpu_us: record.cpu_us,
            pages: record.pages,
            rows: record.rows,
            rows_examined: record.rows_examined,
            memory_bytes: record.memory_bytes,
            spill_bytes: record.spill_bytes,
            nodes: record.nodes.clone(),
        }
    }
}

type Kept = Arc<Mutex<Vec<Seen>>>;

/// A sink that keeps what it receives, and what it received.
fn keeping() -> (ExecutionSink, Kept) {
    let seen: Kept = Arc::default();
    let kept = Arc::clone(&seen);
    let sink = ExecutionSink::new(move |record| kept.lock().unwrap().push(Seen::of(record)));
    (sink, seen)
}

fn with_sink(sink: ExecutionSink) -> StoreOptions {
    StoreOptions {
        execution_sink: Some(sink),
        ..StoreOptions::default()
    }
}

fn taken(seen: &Kept) -> Vec<Seen> {
    std::mem::take(&mut *seen.lock().unwrap())
}

/// The rows of `t` whose `n` is `$0`.
const BY_N: &str = r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"eq","col":"n","value":{"param":0}},"input":{"op":"scan"}}}"#;
/// The first `$0` rows of `t` by its key.
const FIRST: &str = r#"{"krummi":"query/1","table":"t","params":[{"type":"u64"}],"root":{"op":"limit","count":{"param":0},"input":{"op":"scan"}}}"#;
/// The rows of `t` sorted by `name`.
const BY_NAME: &str = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"name"}],"input":{"op":"scan"}}}"#;
const COUNT: &str = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"aggregate","aggregates":[{"fn":"count","as":"n"}],"input":{"op":"scan"}}}"#;

fn by_n(read: &dyn QueryTx, n: i32) -> (Statement, krummi_query::Args) {
    let statement = krummi_query::prepare(read, BY_N).unwrap();
    let mut args = statement.args();
    args.set(0, Value::I32(n)).unwrap();
    (statement, args)
}

/// The execution document of [`BY_N`] with `n`.
fn by_n_document(n: i32) -> String {
    format!(r#"{{"krummi":"execution/1","statement":{BY_N},"args":[{n}]}}"#)
}

fn count(cursor: &mut krummi_query::Cursor<'_>) -> u64 {
    rows(cursor).len() as u64
}

/// Each operator of a record: its pointer, its rows and whether it completed.
fn operators(record: &Seen) -> Vec<(String, u64, bool)> {
    (record.nodes.iter())
        .map(|n| (n.node.clone(), n.rows, n.completed))
        .collect()
}

/// Whether `instant` is between `from` and now, with a second of slack each way for a wall clock that steps.
fn around(instant: SystemTime, from: SystemTime) -> bool {
    let slack = std::time::Duration::from_secs(1);
    instant + slack >= from && instant <= SystemTime::now() + slack
}

#[test]
fn ac_pe15_without_a_sink_no_record_is_built() {
    let store = support::numbers(1_000);
    let read = store.read().unwrap();
    let (statement, args) = by_n(&read, 3);
    let mut cursor = statement
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    assert_eq!(count(&mut cursor), 100);
    drop(cursor);
    let options = ExecuteOptions::default();
    krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
    let dropped = statement.execute(&read, &args, &options).unwrap();
    drop(dropped);
    let by_three = by_n_document(3);
    krummi_query::execute_bounded(&read, &by_three, 5, &options).unwrap();
    krummi_query::compare(&read, &by_three, &by_three, &options).unwrap();
    assert_eq!(read.queries().records_built(), 0);

    // With a sink, each of those builds one.
    let (sink, seen) = keeping();
    let store = numbers_with(1_000, &with_sink(sink));
    let read = store.read().unwrap();
    let (statement, args) = by_n(&read, 3);
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    count(&mut cursor);
    drop(cursor);
    krummi_query::explain(&read, &statement, Explain::Executed(&args, &options)).unwrap();
    drop(statement.execute(&read, &args, &options).unwrap());
    assert_eq!(read.queries().records_built(), 3);
    assert_eq!(taken(&seen).len(), 3);
}

#[test]
fn ac_pe15_each_execution_gives_its_record_on_the_thread_that_ends_it() {
    let (sink, seen) = keeping();
    let store = numbers_with(1_000, &with_sink(sink));
    let read = store.read().unwrap();
    let (statement, args) = by_n(&read, 3);
    let options = ExecuteOptions::default();
    let here = std::thread::current().id();

    // A cursor read to its end: finished, the first of its transaction, with its values.
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    assert!(taken(&seen).is_empty(), "a record before the end");
    assert_eq!(count(&mut cursor), 100);
    let got = taken(&seen);
    assert_eq!(got.len(), 1);
    let first = &got[0];
    assert_eq!(first.thread, here);
    assert_eq!(first.statement, "query");
    assert_eq!(first.origin, Origin::Execute);
    assert_eq!(first.transaction_id, read.id());
    assert_eq!(first.sequence, 1);
    assert_eq!(first.arg0.as_deref(), Some("Scalar(I32(3))"));
    assert_eq!((first.outcome, first.rows), ("finished", 100));
    // The cursor already gave its record: dropping it gives none.
    drop(cursor);
    assert!(taken(&seen).is_empty());

    // A call that fails the checks of CU14 gives none and takes no number.
    let unset = statement.args();
    assert_eq!(
        statement
            .execute(&read, &unset, &options)
            .err()
            .unwrap()
            .kind(),
        ErrorKind::Misuse
    );
    let cancelled = CancelToken::new();
    cancelled.cancel();
    let before = ExecuteOptions {
        cancel: Some(cancelled),
        ..ExecuteOptions::default()
    };
    assert_eq!(
        statement
            .execute(&read, &args, &before)
            .err()
            .unwrap()
            .kind(),
        ErrorKind::Cancelled
    );
    assert!(taken(&seen).is_empty());

    // Failed: a sort over its memory, in a store that cannot spill.
    let sort = krummi_query::prepare(&read, BY_NAME).unwrap();
    let small = ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(4 << 10),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let mut cursor = sort.execute(&read, &sort.args(), &small).unwrap();
    assert_eq!(
        cursor.next().err().unwrap().kind(),
        ErrorKind::LimitExceeded
    );
    drop(cursor);
    // Cancelled while it runs.
    let token = CancelToken::new();
    let cancelling = ExecuteOptions {
        cancel: Some(token.clone()),
        ..ExecuteOptions::default()
    };
    let mut cursor = statement.execute(&read, &args, &cancelling).unwrap();
    assert!(cursor.next().unwrap().is_some());
    token.cancel();
    // The next read sees the cancellation; the loop ends at the end too, so that it cannot run forever.
    let mut failed = None;
    loop {
        match cursor.next() {
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(error) => {
                failed = Some(error);
                break;
            }
        }
    }
    assert_eq!(failed.map(|e| e.kind()), Some(ErrorKind::Cancelled));
    drop(cursor);
    // Dropped before its end.
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    assert!(cursor.next().unwrap().is_some());
    drop(cursor);
    let got = taken(&seen);
    let ends: Vec<(&str, u64)> = got.iter().map(|r| (r.outcome, r.sequence)).collect();
    assert_eq!(
        ends,
        [("failed", 2), ("cancelled", 3), ("dropped", 4)],
        "{got:#?}"
    );
    assert_eq!(got[0].error, Some(ErrorKind::LimitExceeded));
    assert_eq!(got[2].rows, 1);
    assert!(
        got.iter()
            .all(|r| r.thread == here && r.transaction_id == read.id())
    );

    // A plan statement: its own plan, not planned.
    let doc = krummi_query::explain(&read, &statement, Explain::WithValues(&args)).unwrap();
    let plan_doc = support::member(&doc, "plan").unwrap();
    let plan = krummi_query::prepare(&read, plan_doc).unwrap();
    let mut plan_args = plan.args();
    plan_args.set(0, Value::I32(3)).unwrap();
    let mut cursor = plan.execute(&read, &plan_args, &options).unwrap();
    assert_eq!(count(&mut cursor), 100);
    let got = taken(&seen);
    assert_eq!(got.len(), 1);
    assert_eq!(
        (got[0].statement, got[0].planned, got[0].sequence),
        ("plan", false, 5)
    );
    assert_eq!(got[0].plan, plan_doc);
}

#[test]
fn ac_pe15_an_explained_execution_records_what_its_explanation_shows() {
    let (sink, seen) = keeping();
    let store = numbers_with(2_000, &with_sink(sink));
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, FIRST).unwrap();
    let mut args = statement.args();
    args.set(0, Value::U64(30)).unwrap();
    let options = ExecuteOptions::default();
    let explained = statement
        .explain(&read, Explain::Executed(&args, &options))
        .unwrap();
    let got = taken(&seen);
    assert_eq!(got.len(), 1);
    let record = &got[0];
    assert_eq!(
        (record.origin, record.outcome),
        (Origin::Explain, "finished")
    );
    assert!(record.planned);
    let execution = explained.diagnostics.execution.as_ref().unwrap();
    assert_eq!(
        (record.rows, record.rows_examined),
        (execution.rows, execution.rows_examined)
    );
    let shown: Vec<(String, u64, bool)> = (explained.diagnostics.nodes.iter())
        .map(|n| {
            let m = n.measured.unwrap();
            (n.node.replacen("/plan", "", 1), m.rows, m.completed)
        })
        .collect();
    assert_eq!(operators(record), shown);
    assert_eq!(record.plan, krummi_query::write_plan(&explained.plan));

    // The same query executed through its cursor records the same operators, rows and estimates.
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    assert_eq!(count(&mut cursor), 30);
    let got = taken(&seen);
    let executed = &got[0];
    assert_eq!((executed.origin, executed.sequence), (Origin::Execute, 2));
    assert_eq!(operators(executed), shown);
    assert_eq!(executed.plan, record.plan);
    assert_eq!(executed.rows_examined, record.rows_examined);
    let estimated: Vec<Option<f64>> = (explained.diagnostics.nodes.iter())
        .map(|n| Some(n.est_rows))
        .collect();
    let est = |r: &Seen| r.nodes.iter().map(|n| n.est_rows).collect::<Vec<_>>();
    assert_eq!(est(executed), estimated);
}

#[test]
fn ac_pe15_transactions_have_their_own_identities_and_sequences() {
    let (sink, seen) = keeping();
    let store = numbers_with(100, &with_sink(sink));
    let options = ExecuteOptions::default();
    let mut ids = Vec::new();
    for _ in 0..2 {
        let read = store.read().unwrap();
        let (statement, args) = by_n(&read, 1);
        for _ in 0..2 {
            count(&mut statement.execute(&read, &args, &options).unwrap());
        }
        let got = taken(&seen);
        let seq: Vec<(u64, u64)> = got.iter().map(|r| (r.transaction_id, r.sequence)).collect();
        assert_eq!(seq, [(read.id(), 1), (read.id(), 2)]);
        ids.push(read.id());
    }
    // A write transaction's executions carry its identity.
    let write = store.write().unwrap();
    let (statement, args) = by_n(&write, 1);
    count(&mut statement.execute(&write, &args, &options).unwrap());
    let got = taken(&seen);
    assert_eq!((got[0].transaction_id, got[0].sequence), (write.id(), 1));
    ids.push(write.id());
    drop(write);
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 3);
}

#[test]
fn ac_pe15_a_sink_may_read_the_counters_and_its_panic_changes_nothing() {
    let store_of: Arc<OnceLock<Weak<Store>>> = Arc::default();
    let read_by_sink = Arc::new(Mutex::new(Vec::new()));
    let (cell, out) = (Arc::clone(&store_of), Arc::clone(&read_by_sink));
    let sink = ExecutionSink::new(move |record| {
        let store = cell.get().and_then(Weak::upgrade).unwrap();
        let usage = store.usage().unwrap();
        let scans = usage.table("t").unwrap().primary_key.scans;
        out.lock().unwrap().push((record.sequence, scans));
        panic!("a sink that fails");
    });
    let store = Arc::new(numbers_with(1_000, &with_sink(sink)));
    store_of.set(Arc::downgrade(&store)).unwrap();
    let read = store.read().unwrap();
    let (statement, args) = by_n(&read, 3);
    let options = ExecuteOptions::default();
    for _ in 0..2 {
        let mut cursor = statement.execute(&read, &args, &options).unwrap();
        assert_eq!(count(&mut cursor), 100);
        assert!(cursor.next().unwrap().is_none());
    }
    let doc = krummi_query::explain(&read, &statement, Explain::Executed(&args, &options));
    assert!(doc.is_ok());
    assert_eq!(read.queries().records_built(), 3);
    let got = read_by_sink.lock().unwrap().clone();
    assert_eq!(got.len(), 3);
    // Each execution scanned the table before its record: the sink reads the scans of the ones before it.
    assert!(got.windows(2).all(|w| w[0].1 < w[1].1), "{got:?}");
}

#[test]
fn ac_pe8_a_dropped_cursor_records_the_operators_that_did_not_reach_their_end() {
    let (sink, seen) = keeping();
    let store = numbers_with(2_000, &with_sink(sink));
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, FIRST).unwrap();
    let mut args = statement.args();
    args.set(0, Value::U64(10)).unwrap();
    let options = ExecuteOptions::default();

    // Read to its end, the limit finished and the scan it stopped did not.
    count(&mut statement.execute(&read, &args, &options).unwrap());
    let got = taken(&seen);
    let ends = operators(&got[0]);
    assert_eq!(ends.len(), 2, "{ends:?}");
    assert_eq!(ends[0], ("/root".to_owned(), 10, true));
    assert!(!ends[1].2, "{ends:?}");

    // Dropped after three rows: neither finished.
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    for _ in 0..3 {
        assert!(cursor.next().unwrap().is_some());
    }
    drop(cursor);
    let got = taken(&seen);
    assert_eq!(got[0].outcome, "dropped");
    let ends = operators(&got[0]);
    assert_eq!(ends[0], ("/root".to_owned(), 3, false));
    assert!(!ends[1].2, "{ends:?}");

    // A count(*) the row count answers: its table scan gave no row and did not finish.
    let count_all = krummi_query::prepare(&read, COUNT).unwrap();
    let mut cursor = count_all
        .execute(&read, &count_all.args(), &options)
        .unwrap();
    assert_eq!(rows(&mut cursor), [[Value::U64(2_000)]]);
    let got = taken(&seen);
    assert!(!got[0].planned);
    let ends = operators(&got[0]);
    assert_eq!(ends[0], ("/root".to_owned(), 1, true), "{ends:?}");
    assert_eq!((ends[1].1, ends[1].2), (0, false), "{ends:?}");
}

/// A store in `folder` whose table `t (id i64 key, pad string)` has `rows` rows of 200 bytes of `pad`.
fn padded(folder: &std::path::Path, options: &StoreOptions, rows: i64) -> Store {
    let store = Store::open(folder, options).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("pad", ColumnType::String),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..rows {
        let row = [("id", Value::I64(id)), ("pad", s(&format!("{id:0200}")))];
        write.insert_row(&table, &row).unwrap();
    }
    write.commit().unwrap();
    store
}

#[test]
fn ac_pe19_executions_on_several_threads_each_give_a_whole_record() {
    let (sink, seen) = keeping();
    let tmp = tempfile::tempdir().unwrap();
    let store = padded(tmp.path(), &with_sink(sink), 6_000);
    let by_pad = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"pad","desc":true}],"input":{"op":"scan"}}}"#;
    let started = SystemTime::now();
    let threads: Vec<(ThreadId, u64)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    let read = store.read().unwrap();
                    let statement = krummi_query::prepare(&read, by_pad).unwrap();
                    let options = ExecuteOptions {
                        limits: ExecutionLimits {
                            memory_bytes: Some(256 << 10),
                            ..ExecutionLimits::default()
                        },
                        ..ExecuteOptions::default()
                    };
                    let mut cursor = statement
                        .execute(&read, &statement.args(), &options)
                        .unwrap();
                    assert_eq!(count(&mut cursor), 6_000);
                    (std::thread::current().id(), read.id())
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let got = taken(&seen);
    assert_eq!(got.len(), 4);
    for (thread, id) in threads {
        let record = got.iter().find(|r| r.thread == thread).unwrap();
        assert_eq!(record.transaction_id, id);
        assert_eq!((record.sequence, record.outcome), (1, "finished"));
        assert!(
            record.plan.starts_with(r#"{"krummi":"plan/1","#),
            "{}",
            record.plan
        );
        assert!(record.plan.contains(r#""op":"sort""#), "{}", record.plan);
        assert!(record.planned);
        assert!(around(record.started_at, started), "{record:?}");
        assert!(record.duration_us > 0 && record.pages > 0, "{record:?}");
        // One thread's CPU time is no more than the wall-clock time it ran, but for the steps of the clock that measures
        // it (about 15 ms on Windows).
        assert!(record.cpu_us <= record.duration_us + 50_000, "{record:?}");
        assert_eq!((record.rows, record.rows_examined), (6_000, 6_000));
        assert!(
            record.memory_bytes > 0 && record.spill_bytes > 0,
            "{record:?}"
        );
        assert_eq!(record.nodes.len(), 2, "{record:?}");
        assert!(
            record
                .nodes
                .iter()
                .all(|n| n.completed && n.est_rows.is_some())
        );
    }
}

#[test]
fn ac_pe21_a_lookup_by_the_whole_primary_key_is_not_planned() {
    let (sink, seen) = keeping();
    let store = numbers_with(100, &with_sink(sink));
    let read = store.read().unwrap();
    let by_id = r#"{"krummi":"query/1","table":"t","params":[{"type":"i64"}],"root":{"op":"filter","predicate":{"op":"eq","col":"id","value":{"param":0}},"input":{"op":"scan"}}}"#;
    let statement = krummi_query::prepare(&read, by_id).unwrap();
    let mut args = statement.args();
    args.set(0, Value::I64(42)).unwrap();
    let mut cursor = statement
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    assert_eq!(count(&mut cursor), 1);
    let got = taken(&seen);
    assert_eq!((got[0].outcome, got[0].planned), ("finished", false));
    assert_eq!(operators(&got[0])[0], ("/root".to_owned(), 1, true));

    // Code review R6: a cursor dropped while its thread unwinds from a panic the application recovers from still gives
    // its record as dropped (PE20).
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut cursor = statement
            .execute(&read, &args, &ExecuteOptions::default())
            .unwrap();
        assert!(cursor.next().unwrap().is_some());
        panic!("a panic while the cursor lives");
    }));
    assert!(unwound.is_err());
    let got = taken(&seen);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!((got[0].outcome, got[0].planned), ("dropped", false));
    assert_eq!(got[0].rows, 1);
}

/// Code review R6: a sink that panics while the cursor is dropped during an unwinding loses that record, and neither
/// panic leaves the drop: the application recovers from its own panic and the store keeps working.
#[test]
fn ac_pe20_a_panicking_sink_during_an_unwinding_drop_loses_its_record_only() {
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let counted = std::sync::Arc::clone(&calls);
    let sink = ExecutionSink::new(move |_record| {
        counted.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        panic!("a panicking sink");
    });
    let store = numbers_with(10, &with_sink(sink));
    let read = store.read().unwrap();
    let scan = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}}"#;
    let statement = krummi_query::prepare(&read, scan).unwrap();
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut cursor = statement
            .execute(&read, &statement.args(), &ExecuteOptions::default())
            .unwrap();
        assert!(cursor.next().unwrap().is_some());
        panic!("a panic while the cursor lives");
    }));
    assert!(unwound.is_err());
    assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 1);
    let mut cursor = statement
        .execute(&read, &statement.args(), &ExecuteOptions::default())
        .unwrap();
    assert_eq!(count(&mut cursor), 10);
}

/// T5 review, R4-001 and R3-estimates-on-drop: the record's estimates never sample the statistics, which could read the
/// whole table or wait for another sample, when the execution ends, also on a drop or a cancellation: an estimate that
/// needs one is left out.
#[test]
fn ac_pe21_a_record_never_samples_statistics_when_its_execution_ends() {
    let (sink, seen) = keeping();
    let store = support::documents::plans_fixture_with(&with_sink(sink));
    let read = store.read().unwrap();
    let plan = support::documents::plan_doc(
        &store,
        &["country", "id", "status"],
        &["ix_country"],
        r#"[{"type":"string"}]"#,
        r#"{"op":"index_scan","index":"ix_country","ranges":[{"eq":[{"param":0}]}],"dir":"forward","cols":["country","id"]}"#,
    );
    let statement = krummi_query::prepare(&read, &plan).unwrap();
    let mut args = statement.args();
    args.set(0, support::s("ES")).unwrap();
    let samples = read.samples();
    let mut cursor = statement
        .execute(&read, &args, &ExecuteOptions::default())
        .unwrap();
    assert!(cursor.next().unwrap().is_some());
    drop(cursor);
    assert_eq!(read.samples(), samples, "the record sampled");
    let got = taken(&seen);
    assert_eq!(got[0].outcome, "dropped");
    assert_eq!(got[0].nodes[0].est_rows, None, "{:?}", got[0]);
}

/// T5 review, R3-meter-only-scan-path: the memory and the spill of a recorded query count those of its sort, as its
/// explanation with execution does.
#[test]
fn ac_pe21_a_spilling_sort_records_the_memory_and_spill_of_its_explanation() {
    let (sink, seen) = keeping();
    let tmp = tempfile::tempdir().unwrap();
    let store = padded(tmp.path(), &with_sink(sink), 3_000);
    let read = store.read().unwrap();
    let by_pad = r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"pad","desc":true}],"input":{"op":"scan"}}}"#;
    let statement = krummi_query::prepare(&read, by_pad).unwrap();
    let options = ExecuteOptions {
        limits: ExecutionLimits {
            memory_bytes: Some(128 << 10),
            ..ExecutionLimits::default()
        },
        ..ExecuteOptions::default()
    };
    let args = statement.args();
    let explained = statement
        .explain(&read, Explain::Executed(&args, &options))
        .unwrap();
    let execution = explained.diagnostics.execution.unwrap();
    assert!(execution.spill_bytes > 0 && execution.memory_bytes > 0);
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    assert_eq!(count(&mut cursor), 3_000);
    let got = taken(&seen);
    let (explain, executed) = (&got[0], &got[1]);
    assert_eq!(
        (explain.memory_bytes, explain.spill_bytes),
        (execution.memory_bytes, execution.spill_bytes)
    );
    assert_eq!(
        (executed.memory_bytes, executed.spill_bytes),
        (execution.memory_bytes, execution.spill_bytes),
        "{executed:?}"
    );
}

#[test]
fn ac_pe15_bounded_executions_and_the_three_of_a_comparison_give_their_records() {
    let (sink, seen) = keeping();
    let store = numbers_with(100, &with_sink(sink));
    let read = store.read().unwrap();
    let options = ExecuteOptions::default();
    let by_three = by_n_document(3);
    // One stopped at its maximum, which says finished, and one read to its end.
    krummi_query::execute_bounded(&read, &by_three, 4, &options).unwrap();
    krummi_query::execute_bounded(&read, &by_three, 1_000, &options).unwrap();
    let got = taken(&seen);
    let summary: Vec<(Origin, &str, u64, u64)> = (got.iter())
        .map(|r| (r.origin, r.outcome, r.sequence, r.rows))
        .collect();
    assert_eq!(
        summary,
        [
            (Origin::Bounded, "finished", 1, 5),
            (Origin::Bounded, "finished", 2, 10)
        ]
    );
    assert!(
        got.iter()
            .all(|r| r.transaction_id == read.id() && r.arg0.is_some())
    );

    // A comparison: three records, of R, Q and C in this order, R's of its reference plan.
    let result = krummi_query::compare(&read, &by_three, &by_three, &options).unwrap();
    assert!(result.contains(r#""verdict":"admissible""#), "{result}");
    let got = taken(&seen);
    let summary: Vec<(Origin, &str, &str, u64, u64)> = (got.iter())
        .map(|r| (r.origin, r.statement, r.outcome, r.sequence, r.rows))
        .collect();
    assert_eq!(
        summary,
        [
            (Origin::Compare(Role::Reference), "plan", "finished", 3, 10),
            (Origin::Compare(Role::Query), "query", "finished", 4, 10),
            (Origin::Compare(Role::Candidate), "query", "finished", 5, 10),
        ]
    );
    assert!(
        got[0].plan.contains(r#""op":"table_scan""#),
        "{}",
        got[0].plan
    );
    assert!(got.iter().all(|r| r.transaction_id == read.id()));
}

/// T6 review, R3-002: the pages of a record count from the call, the planning's reads of the statistics and the
/// estimates included, as its duration and its CPU time do; those of the cursor ([`Cursor::pages_read`]), of an
/// explanation's `execution` and of a comparison's `candidate` and `reference` count from the opening of the execution,
/// after its planning (the PRD leaves when the pages are measured to the implementation).
///
/// [`Cursor::pages_read`]: krummi_query::Cursor::pages_read
#[test]
fn pe21_a_record_counts_the_pages_of_its_planning_and_an_explanation_those_of_its_execution() {
    use krummi::{IndexDefinition, IndexKey, IndexMode};
    let (sink, seen) = keeping();
    let store = Store::open_temporary(&with_sink(sink)).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("a", ColumnType::I32),
            Column::new("b", ColumnType::I32),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..5_000i64 {
        let row = [
            ("id", Value::I64(id)),
            ("a", Value::I32((id % 10) as i32)),
            ("b", Value::I32((id % 7) as i32)),
        ];
        write.insert_row(&table, &row).unwrap();
    }
    for (name, column) in [("ix_a", "a"), ("ix_b", "b")] {
        let ix = IndexDefinition::new(name, vec![IndexKey::new(column)]);
        write
            .create_index(&table, &ix, IndexMode::CreateNew)
            .unwrap();
    }
    write.commit().unwrap();
    // Two indexed conditions: planning estimates both indexes, reading their pages.
    let both = r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"},{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"and","args":[{"op":"eq","col":"a","value":{"param":0}},{"op":"eq","col":"b","value":{"param":1}}]},"input":{"op":"scan"}}}"#;
    let read = store.read().unwrap();
    let statement = krummi_query::prepare(&read, both).unwrap();
    let mut args = statement.args();
    args.set(0, Value::I32(1)).unwrap();
    args.set(1, Value::I32(2)).unwrap();
    let options = ExecuteOptions::default();
    let mut cursor = statement.execute(&read, &args, &options).unwrap();
    assert!(count(&mut cursor) > 0);
    let executed = cursor.pages_read();
    drop(cursor);
    let recorded = taken(&seen)[0].pages;
    let explained = statement
        .explain(&read, Explain::Executed(&args, &options))
        .unwrap();
    let explained = explained.diagnostics.execution.unwrap().pages;
    assert!(executed > 0, "{executed}");
    assert_eq!(explained, executed);
    assert!(recorded > executed, "{recorded} {executed}");
}
