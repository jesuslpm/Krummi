//! The bound on the entries of a multi-entry index that a build of statistics keeps (TJ23 of the text and JSON
//! conditions PRD, P13 of the root PRD; RDD T7 `R4-entry-gather-memory`).

use super::Reservoir;
use crate::table::EntryCondition;
use crate::table::json::{Json, JsonRead, JsonStep};
use crate::table::value::{ColumnType, Value};
use crate::{
    Collation, Column, ElementKey, ErrorKind, IndexDefinition, IndexElements, IndexMode, Schema,
    Store, StoreOptions, TableMode,
};

/// A reservoir keeps at most its bound of the items offered, each once, a uniform sample of them, and counts them all.
#[test]
fn a_reservoir_keeps_a_uniform_sample_of_at_most_its_bound() {
    let mut reservoir = Reservoir::new(1_000, 7);
    for i in 0..100_000u32 {
        reservoir
            .offer(4, |item| item.extend(i.to_be_bytes()))
            .unwrap();
    }
    assert_eq!(reservoir.seen(), 100_000);
    let kept = reservoir.into_kept();
    assert_eq!(kept.len(), 1_000);
    let mut items: Vec<u32> = (kept.iter())
        .map(|item| u32::from_be_bytes(item[..].try_into().unwrap()))
        .collect();
    items.sort_unstable();
    items.dedup();
    assert_eq!(items.len(), 1_000);
    // Uniform: about half of them from each half of the items offered (500, standard deviation about 16).
    let first_half = items.iter().filter(|&&i| i < 50_000).count();
    assert!((400..=600).contains(&first_half), "{first_half}");
    // Below its bound, it keeps every item, in the order offered.
    let mut reservoir = Reservoir::new(1_000, 7);
    for i in 0..10u8 {
        reservoir.offer(1, |item| item.push(i)).unwrap();
    }
    assert_eq!(reservoir.seen(), 10);
    let kept: Vec<u8> = reservoir.into_kept().into_iter().flatten().collect();
    assert_eq!(kept, (0..10).collect::<Vec<u8>>());
}

/// P13: the memory of an item a reservoir keeps is reserved fallibly, so that a reservation the system does not give
/// fails with out of memory instead of aborting the process.
#[test]
fn a_reservoir_without_memory_fails_with_out_of_memory() {
    use krummi_pager::testing::{self, Action, Op};
    for nth in 0..2 {
        let mut reservoir = Reservoir::new(10, 7);
        testing::reset();
        testing::inject(
            Op::Alloc,
            nth,
            Action::Fail(std::io::ErrorKind::OutOfMemory),
        );
        let offered = reservoir.offer(1, |item| item.push(1));
        testing::reset();
        assert_eq!(offered.unwrap_err().kind(), ErrorKind::OutOfMemory, "{nth}");
    }
}

/// The document of the row `id` of [`more_entries_than_kept`]: `ELEMENTS` elements, the products `id * ELEMENTS + e`
/// modulo 1,000 but the first, which is `hot`, so that `hot` is in one entry of every row.
fn doc(id: u32, elements: u32) -> String {
    let lines: Vec<String> = (0..elements)
        .map(|e| match e {
            0 => r#"{"p":"hot"}"#.to_owned(),
            e => format!(r#"{{"p":"p{}"}}"#, (id * elements + e) % 1_000),
        })
        .collect();
    format!(r#"{{"lines":[{}]}}"#, lines.join(","))
}

/// TJ23 with the bound: a table of 1,100 rows of 100 elements has 110,000 entries, more than a build keeps; its
/// statistics still count every entry, and estimate a value of one entry per row from the uniform sample they keep.
#[test]
fn more_entries_than_kept() {
    const ROWS: u32 = 1_100;
    const ELEMENTS: u32 = 100;
    assert!(u64::from(ROWS * ELEMENTS) > super::stats::ENTRIES as u64);
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("doc", ColumnType::Json),
        ],
        &["id"],
    );
    let mut write = store.write().unwrap();
    let table = write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    let index = IndexDefinition::new("by_p", Vec::new()).with_elements(IndexElements::new(
        "doc",
        vec![JsonStep::Name("lines".to_owned())],
        vec![ElementKey::new(
            vec![JsonStep::Name("p".to_owned())],
            JsonRead::String(Collation::Binary),
        )],
    ));
    write
        .create_index(&table, &index, IndexMode::CreateNew)
        .unwrap();
    for id in 0..ROWS {
        let row = [
            ("id", Value::I64(i64::from(id))),
            ("doc", Value::Json(Json::new(doc(id, ELEMENTS)))),
        ];
        write.insert_row(&table, &row).unwrap();
    }
    write.commit().unwrap();
    store.analyze("t", None).unwrap();
    let read = store.read().unwrap();
    let table = read.open_table("t").unwrap();
    let estimate = |condition: &EntryCondition<'_>| {
        read.estimate_entries(&table, "by_p", condition)
            .unwrap()
            .rows
    };
    // Every entry, counted whole.
    assert_eq!(estimate(&EntryCondition::All), f64::from(ROWS * ELEMENTS));
    // `hot`, one entry in each row: 1,100 of 110,000, within a few standard deviations of a sample of 100,000.
    let hot = [Value::String("hot".into())];
    let condition = EntryCondition::Values {
        prefix: &hot,
        lower: std::ops::Bound::Unbounded,
        upper: std::ops::Bound::Unbounded,
        start: None,
    };
    let rows = estimate(&condition);
    assert!((1_000.0..=1_200.0).contains(&rows), "{rows}");
}
