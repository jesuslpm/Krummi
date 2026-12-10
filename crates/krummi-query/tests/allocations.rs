//! AC-CS6's counting allocator (CS8 of the queries PRD: Krummi does not allocate memory in proportion to a size it has
//! not checked): each budget that fails is passed by far, and the allocations of the failing call, counted by a test
//! allocator, stay far below what the size asked for would take. The document's size is checked before any reading;
//! its nodes and parameters are counted on the JSON tree that the checked size bounds; an `in` list is checked before
//! it is copied; an execution's memory, spill and rows examined fail at their budget, not at the table's size; and a
//! sort admits a row, from a table or a covering index, before it copies any of its values.
//! The points of a plan's scan are counted before anything is reserved for them, a `top_k` reserves nothing in
//! proportion to its `k` (PE8 of the plans and explain PRD), and a comparison admits a row before it copies it (PE16).
//! An ordinary execution of a point query by its primary key, or of its explained plan, allocates nothing for the
//! account of its memory (PE25). A `nearest` keeps its candidates in the execution's memory, and fails at its budget
//! without reserving anything in proportion to its `k` (VQ17 of the vectors in queries PRD).
//! One test, in a binary of its own, so that no other test allocates meanwhile.

mod support;

use krummi::query::{ExecutionLimits, PrepareLimits};
use krummi::table::Collation;
use krummi::table::value::{ColumnType, Value, VectorElement, VectorType};
use krummi::{
    Column, DocumentCode, ErrorKind, IndexDefinition, IndexKey, IndexMode, Schema, Store,
    StoreOptions, TableMode,
};
use krummi_pager::testing::{Counted, CountingAllocator};
use krummi_query::ExecuteOptions;
use support::{numbers, s};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator::new();

const MIB: usize = 1 << 20;

fn with_limits(limits: ExecutionLimits) -> ExecuteOptions {
    ExecuteOptions {
        limits,
        ..ExecuteOptions::default()
    }
}

/// The error of the execution of `statement` with `options`, or of one of its batches, with what it allocated.
fn failure(
    read: &krummi::ReadTransaction<'_>,
    statement: &krummi_query::Statement,
    args: &krummi_query::Args,
    options: &ExecuteOptions,
) -> (krummi::Error, Counted) {
    let (error, counted) = ALLOCATOR.count(|| {
        let mut cursor = statement.execute(read, args, options)?;
        loop {
            if cursor.next()?.is_none() {
                return Ok(());
            }
        }
    });
    (error.expect_err("the budget fails"), counted)
}

/// A store on disk with `rows` rows of `t (id i64 key, k i64, pad string)`, each with 200 bytes of padding.
fn padded(folder: &std::path::Path, rows: i64) -> Store {
    let store = Store::open(folder, &StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("k", ColumnType::I64),
            Column::new("pad", ColumnType::String),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..rows {
        write
            .insert_row(
                &table,
                &[
                    ("id", Value::I64(id)),
                    ("k", Value::I64((id * 7_919) % rows)),
                    ("pad", s(&format!("{id:0200}"))),
                ],
            )
            .unwrap();
    }
    write.commit().unwrap();
    store
}

#[test]
fn ac_cs6_no_budget_allocates_in_proportion_to_a_size_it_has_not_checked() {
    let store = numbers(100_000);
    let read = store.read().unwrap();
    let code = |e: &krummi::Error| e.query().and_then(|q| q.code);

    // A document of 32 MiB against the default 1 MiB: refused before it is read.
    let big = format!(
        r#"{{"krummi":"query/1","table":"t","params":[],"root":{{"op":"scan"}}}}{}"#,
        " ".repeat(32 * MIB)
    );
    let (error, counted) = ALLOCATOR.count(|| krummi_query::prepare(&read, &big).err().unwrap());
    assert_eq!(code(&error), Some(DocumentCode::TooLarge));
    assert!(counted.peak < 64 << 10, "document_bytes: {counted:?}");

    // 50,000 nodes against the default 4,096, and 50,000 parameters against the default 1,024 (each used by its own
    // `eq`, with the nodes at their hard maximum), in documents within a size budget of 64 MiB: what they allocate is
    // the JSON tree, bounded by the document's checked size (about 23 times it, measured; the bound leaves room for other platforms
    // and versions of `serde_json`), not a model of every node or
    // parameter.
    let filter = |params: usize, eqs: &[String]| {
        let declared = vec![r#"{"type":"i32"}"#; params].join(",");
        let eqs = eqs.join(",");
        format!(
            r#"{{"krummi":"query/1","table":"t","params":[{declared}],"root":{{"op":"filter","predicate":{{"op":"or","args":[{eqs}]}},"input":{{"op":"scan"}}}}}}"#
        )
    };
    let eq = |p: usize| format!(r#"{{"op":"eq","col":"n","value":{{"param":{p}}}}}"#);
    let nodes = filter(1, &vec![eq(0); 50_000]);
    let params = filter(50_000, &(0..50_000).map(eq).collect::<Vec<_>>());
    let wide = |nodes| PrepareLimits {
        document_bytes: Some(64 * MIB as u64),
        nodes,
        ..PrepareLimits::default()
    };
    for (what, doc, budgets, expected) in [
        ("nodes", &nodes, wide(None), DocumentCode::TooManyNodes),
        (
            "params",
            &params,
            wide(Some(65_536)),
            DocumentCode::TooManyParams,
        ),
    ] {
        let (error, counted) = ALLOCATOR.count(|| {
            krummi_query::prepare_with(&read, doc, &budgets)
                .err()
                .unwrap()
        });
        assert_eq!(code(&error), Some(expected), "{what}");
        assert!(counted.peak < 64 * doc.len(), "{what}: {counted:?}");
    }

    // A list of 1,000,000 values against the default `in` budget of 10,000: refused before it is normalized or copied.
    let statement = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"list","element":{"type":"i64"}}],"root":{"op":"filter","predicate":{"op":"in","col":"id","values":{"param":0}},"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    let mut args = statement.args();
    args.set_list(0, Some((0..1_000_000).map(Value::I64).collect()))
        .unwrap();
    let (error, counted) = failure(&read, &statement, &args, &ExecuteOptions::default());
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert!(counted.peak < 64 << 10, "max_lookup_points: {counted:?}");

    // A sort of the 100,000 rows of a temporary store, which cannot spill, with a memory budget of 1 MiB, and a filter
    // that no row passes with a budget of 1,000 rows examined: each fails near its budget.
    let sort = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"name","desc":true}],"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    let (error, counted) = failure(
        &read,
        &sort,
        &sort.args(),
        &with_limits(ExecutionLimits {
            memory_bytes: Some(MIB as u64),
            ..ExecutionLimits::default()
        }),
    );
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert!(counted.peak < 2 * MIB, "memory_bytes: {counted:?}");
    let none = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"lt","col":"n","value":{"param":0}},"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    let mut args = none.args();
    args.set(0, Value::I32(0)).unwrap();
    let (error, counted) = failure(
        &read,
        &none,
        &args,
        &with_limits(ExecutionLimits {
            rows_examined: Some(1_000),
            ..ExecutionLimits::default()
        }),
    );
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert!(counted.peak < 256 << 10, "rows_examined: {counted:?}");
    drop(read);

    // A sort of 40,000 rows of 200 bytes on disk, with 256 KiB of memory and 1 MiB of spill: it fails at the spill
    // budget with its memory near the memory budget.
    let tmp = tempfile::tempdir().unwrap();
    let store = padded(tmp.path(), 40_000);
    let read = store.read().unwrap();
    let sort = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"k"}],"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    let (error, counted) = failure(
        &read,
        &sort,
        &sort.args(),
        &with_limits(ExecutionLimits {
            memory_bytes: Some(256 << 10),
            spill_bytes: Some(MIB as u64),
            ..ExecutionLimits::default()
        }),
    );
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert_eq!(
        error.query().unwrap().found,
        Some(krummi::Detail::text("spill_bytes"))
    );
    assert!(counted.peak < 2 * MIB, "spill_bytes: {counted:?}");
    drop(read);

    // One row of 16 MiB, sorted by its text in a temporary store with 1 MiB of memory: it fails before the sort copies
    // it or encodes its key.
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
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
    write
        .insert_row(
            &table,
            &[("id", Value::I64(1)), ("pad", s(&"x".repeat(16 * MIB)))],
        )
        .unwrap();
    write.commit().unwrap();
    let read = store.read().unwrap();
    let sort = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"pad"}],"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    let (error, counted) = failure(
        &read,
        &sort,
        &sort.args(),
        &with_limits(ExecutionLimits {
            memory_bytes: Some(MIB as u64),
            ..ExecutionLimits::default()
        }),
    );
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert_eq!(
        error.query().unwrap().found,
        Some(krummi::Detail::text("memory_bytes"))
    );
    // Measured: under 1 KiB live at the peak, and 64 KiB at most at once (the scan's own); before the sort measured
    // the row first, it copied the text and encoded its key, about 50 MB with one allocation of 32 MiB.
    assert!(
        counted.peak < 256 << 10 && counted.largest < 256 << 10,
        "wide row: {counted:?}"
    );
    drop(read);

    // The same through a covering index: a `ci_ai` text of 4 MiB whose folded key is one letter, so that the entry
    // keeps the text itself in its value, sorted by another column with 1 MiB of memory: measuring the row reads the
    // text without copying it.
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("n", ColumnType::I32),
            Column::new("pad", ColumnType::String).with_collation(Collation::CiAi),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    let pad = format!("a{}", "\u{0301}".repeat(2 * MIB));
    write
        .insert_row(
            &table,
            &[
                ("id", Value::I64(1)),
                ("n", Value::I32(42)),
                ("pad", s(&pad)),
            ],
        )
        .unwrap();
    let ix = IndexDefinition::new("ix_pad", vec![IndexKey::new("pad")]).with_included(&["n"]);
    write
        .create_index(&table, &ix, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    let read = store.read().unwrap();
    let sort = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"project","columns":["pad","id"],"input":{"op":"sort","keys":[{"col":"n"}],"input":{"op":"scan"}}}}"#,
    )
    .unwrap();
    let args = sort.args();
    let entries = sort
        .considered(&read, &args)
        .unwrap()
        .iter()
        .position(|c| c.description == "index ix_pad entries (all)")
        .expect("the covering index among the alternatives");
    let options = with_limits(ExecutionLimits {
        memory_bytes: Some(MIB as u64),
        ..ExecutionLimits::default()
    });
    let (error, counted) = ALLOCATOR.count(|| {
        let mut cursor = sort.execute_alternative(&read, &args, &options, entries)?;
        cursor.next().map(|_| ())
    });
    let error = error.expect_err("the budget fails");
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert_eq!(
        error.query().unwrap().found,
        Some(krummi::Detail::text("memory_bytes"))
    );
    assert!(
        counted.peak < 256 << 10 && counted.largest < 256 << 10,
        "covering index: {counted:?}"
    );
    drop(read);

    // The points of a plan's scan, the product of its two lists (1,000 by 1,001 against the default `in` budget of
    // 10,000), are counted before anything is reserved for them (PE8).
    let store = support::documents::plans_fixture();
    let read = store.read().unwrap();
    let plan = support::documents::plan_doc(
        &store,
        &["country", "id", "status"],
        &["ix_country"],
        r#"[{"type":"list","element":{"type":"string"}},{"type":"list","element":{"type":"string"}}]"#,
        r#"{"op":"index_scan","index":"ix_country","ranges":[{"eq":[{"param":0},{"param":1}]}],"dir":"forward","cols":["id"]}"#,
    );
    let statement = krummi_query::prepare(&read, &plan).unwrap();
    let mut args = statement.args();
    let list = |n: usize| Some((0..n).map(|i| s(&format!("v{i}"))).collect());
    args.set_list(0, list(1_000)).unwrap();
    args.set_list(1, list(1_001)).unwrap();
    let (error, counted) = failure(&read, &statement, &args, &ExecuteOptions::default());
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert_eq!(error.query().unwrap().path.as_deref(), Some("/root"));
    // The two lists normalized take some 100 KiB; a tuple of each point would take tens of MiB.
    assert!(counted.peak < MIB, "points: {counted:?}");

    // A `top_k` with a `k` of the largest `u64` reserves nothing in proportion to it.
    let plan = support::documents::plan_doc(
        &store,
        &["id"],
        &[],
        r#"[{"type":"u64"}]"#,
        r#"{"op":"top_k","keys":[{"col":"id","desc":true}],"k":{"param":0},"input":{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":["id"]}}"#,
    );
    let statement = krummi_query::prepare(&read, &plan).unwrap();
    let mut args = statement.args();
    args.set(0, Value::U64(u64::MAX)).unwrap();
    let (rows, counted) = ALLOCATOR.count(|| {
        let mut cursor = statement
            .execute(&read, &args, &ExecuteOptions::default())
            .unwrap();
        support::rows(&mut cursor).len()
    });
    assert_eq!(rows, 5);
    assert!(counted.peak < 256 << 10, "top_k: {counted:?}");
    drop(read);

    // A `nearest` with a `k` of 10,000 over 20,000 rows of 64 `f32` (256 bytes each) in a temporary store, which cannot
    // spill, with 256 KiB of memory: it fails at its memory budget, at its path, near the budget, while its `k` rows
    // would take some 2.5 MiB (VQ17).
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let vector = VectorType {
        element: VectorElement::F32,
        dimension: 64,
        cosine: false,
    };
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("v", ColumnType::Vector(vector)),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    for id in 0..20_000i64 {
        let v: Vec<u8> = (0..64)
            .flat_map(|i| (((id * 31 + i) % 97) as f32).to_le_bytes())
            .collect();
        write
            .insert_row(
                &table,
                &[("id", Value::I64(id)), ("v", Value::Vector(v.into()))],
            )
            .unwrap();
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let nearest = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1.2","table":"t","params":[{"type":"vector","element":"f32","dim":64},{"type":"u64"}],"root":{"op":"nearest","col":"v","distance":{"metric":"l2","to":{"param":0}},"k":{"param":1},"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    let mut args = nearest.args();
    let query: Vec<u8> = (0..64).flat_map(|_| 1f32.to_le_bytes()).collect();
    args.set(0, Value::Vector(query.into())).unwrap();
    args.set(1, Value::U64(10_000)).unwrap();
    let (error, counted) = failure(
        &read,
        &nearest,
        &args,
        &with_limits(ExecutionLimits {
            memory_bytes: Some(256 << 10),
            ..ExecutionLimits::default()
        }),
    );
    assert_eq!(error.kind(), ErrorKind::LimitExceeded, "{error}");
    assert_eq!(error.query().unwrap().path.as_deref(), Some("/root"));
    assert!(counted.peak < MIB, "nearest: {counted:?}");
    drop(read);

    // Code review R2 (PE16): a comparison admits a row's size, from its values' lengths, before it copies or writes the
    // row; with a 4 MiB value and a budget of 64 KiB it fails without allocating in proportion to the value.
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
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
    let pad = "x".repeat(4 * MIB);
    write
        .insert_row(&table, &[("id", Value::I64(1)), ("pad", s(&pad))])
        .unwrap();
    write.commit().unwrap();
    drop(pad);
    let read = store.read().unwrap();
    let all = r#"{"krummi":"execution/1","statement":{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan"}},"args":[]}"#;
    let limited = all.replace(
        r#""args":[]"#,
        r#""args":[],"limits":{"memory_bytes":"65536"}"#,
    );
    let (result, counted) =
        ALLOCATOR.count(|| krummi_query::compare(&read, all, &limited, &ExecuteOptions::default()));
    let error = result.expect_err("the budget fails");
    assert_eq!(error.kind(), ErrorKind::LimitExceeded);
    assert_eq!(
        error.query().unwrap().found,
        Some(krummi::Detail::text("memory_bytes"))
    );
    assert!(
        counted.peak < MIB && counted.largest < MIB,
        "comparison: {counted:?}"
    );
    drop(read);

    // Code review round 2, R2: the same through a covering index, whose entry keeps a `ci_ai` text of 4 MiB with a
    // folded key of one letter: the comparison measures the text without copying it. R and Q give no row; C, a plan
    // reading the index, gives the row that passes the budget.
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("pad", ColumnType::String).with_collation(Collation::CiAi),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    let pad = format!("a{}", "\u{0301}".repeat(2 * MIB));
    write
        .insert_row(&table, &[("id", Value::I64(1)), ("pad", s(&pad))])
        .unwrap();
    drop(pad);
    let ix = IndexDefinition::new("ix_pad", vec![IndexKey::new("pad")]);
    write
        .create_index(&table, &ix, IndexMode::CreateNew)
        .unwrap();
    write.commit().unwrap();
    let refs = support::documents::plan_refs_of(&store, "t", &["id", "pad"], &["ix_pad"]);
    let candidate = format!(
        r#"{{"krummi":"execution/1.1","statement":{{"krummi":"plan/1","refs":{refs},"params":[],"root":{{"op":"index_scan","index":"ix_pad","ranges":[{{}}],"dir":"forward","cols":["id","pad"]}}}},"args":[]}}"#
    );
    let none = r#"{"krummi":"execution/1","statement":{"krummi":"query/1","table":"t","params":[],"root":{"op":"filter","predicate":{"op":"is_null","col":"id"},"input":{"op":"scan"}}},"args":[],"limits":{"memory_bytes":"65536"}}"#;
    let read = store.read().unwrap();
    let (result, counted) = ALLOCATOR
        .count(|| krummi_query::compare(&read, &candidate, none, &ExecuteOptions::default()));
    let error = result.expect_err("the budget fails");
    assert_eq!(error.kind(), ErrorKind::LimitExceeded, "{error}");
    assert_eq!(error.query().unwrap().path, None);
    assert!(
        counted.peak < MIB && counted.largest < MIB,
        "comparison through an index: {counted:?}"
    );
    drop(read);

    // T8 (PE25): an ordinary execution of a point query by its primary key, and of the plan its explanation gives,
    // allocates nothing for the account of its memory, which only the operators that hold memory share: measured, 274
    // bytes live at its peak, the statement's lookup and the row it reads; with an account allocated for every
    // execution, 298.
    let store = numbers(1_000);
    let read = store.read().unwrap();
    let query = krummi_query::prepare(
        &read,
        r#"{"krummi":"query/1","table":"t","params":[{"type":"i64"}],"root":{"op":"filter","predicate":{"op":"eq","col":"id","value":{"param":0}},"input":{"op":"scan"}}}"#,
    )
    .unwrap();
    let mut args = query.args();
    args.set(0, Value::I64(7)).unwrap();
    let explained = query
        .explain(&read, krummi_query::Explain::WithValues(&args))
        .unwrap();
    let plan = krummi_query::prepare(&read, krummi_query::write_plan(&explained.plan)).unwrap();
    assert_eq!(plan.plan_route(&plan.args()).as_deref(), Some("lookup"));
    for (what, statement) in [("query", &query), ("plan", &plan)] {
        let mut args = statement.args();
        args.set(0, Value::I64(7)).unwrap();
        let execute = || {
            let mut cursor = statement
                .execute(&read, &args, &ExecuteOptions::default())
                .unwrap();
            let mut rows = 0;
            while cursor.next().unwrap().is_some() {
                rows += 1;
            }
            (rows, cursor.rows_examined())
        };
        // The first execution may keep what later ones share, such as the transaction's table.
        assert_eq!(execute(), (1, 1), "{what}");
        let (done, counted) = ALLOCATOR.count(execute);
        assert_eq!(done, (1, 1), "{what}");
        assert!(counted.peak <= 274, "{what}: {counted:?}");
    }
}
