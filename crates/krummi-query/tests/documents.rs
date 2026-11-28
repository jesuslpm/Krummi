//! AC-CU1 and AC-CS2 (CU1–CU5 and CU20 of the single-table queries PRD): the reference documents of each node,
//! expression and type of value, in Krummi's form, give their rows when executed and the same bytes when rewritten; a
//! document with `query/1.0`, another order of members or spaces is accepted and rewritten in Krummi's form; and the
//! fluent API writes the same document for each of them.

mod support;

use std::borrow::Cow;

use krummi::ids::{Ulid, Uuid};
use krummi::query::ScalarType;
use krummi::table::value::{Decimal, Value};
use krummi_query::fluent::{Constant, avg, col, count, count_rows, desc, max, min, sum, table};
use krummi_query::{ExecuteOptions, fluent::QueryBuilder};
use support::documents::{QUERIES, ULID_1, UUID_1, fixture};
use support::{rows, rows_text};

/// The fluent query of each reference document, in their order.
fn fluent() -> Vec<QueryBuilder> {
    let eq = |c: &str, v: Constant| table("f").filter(col(c).eq(v)).project(["id"]);
    let text = |s: &str| Value::String(Cow::Owned(s.to_owned()));
    vec![
        table("f").project(["id", "s"]),
        eq("b", true.into()),
        eq("i8", (-1i8).into()),
        eq("i16", 7i16.into()),
        eq("i32", 70_000i32.into()),
        eq("u8", 200u8.into()),
        eq("u16", 2u16.into()),
        eq("u32", 4_000_000_000u32.into()),
        eq("u64", u64::MAX.into()),
        eq("i32", (-5i64).into()),
        eq("f32", (-0.5f32).into()),
        eq("f64", 1e300f64.into()),
        eq(
            "dec",
            Constant::typed(
                ScalarType::Decimal {
                    precision: 12,
                    scale: 2,
                },
                Value::Decimal(Decimal {
                    mantissa: 1234,
                    scale: 2,
                }),
            )
            .unwrap(),
        ),
        eq("s", "Bea".into()),
        eq(
            "bin",
            Constant::try_from(Value::Bytes(Cow::Owned(vec![1, 2]))).unwrap(),
        ),
        eq("d", Constant::try_from(Value::Date(-719_162)).unwrap()),
        eq(
            "tm",
            Constant::try_from(Value::Time(49_507_123_456)).unwrap(),
        ),
        eq("ts", Constant::try_from(Value::Timestamp(0)).unwrap()),
        eq("du", Constant::try_from(Value::Duration(-1)).unwrap()),
        eq("u", UUID_1.parse::<Uuid>().unwrap().into()),
        eq("l", ULID_1.parse::<Ulid>().unwrap().into()),
        table("f")
            .filter(col("i32").lt(0i32).or(col("i32").ge(70_000i32)))
            .project(["id"]),
        table("f")
            .filter(col("i32").le(70_000i32).and(col("i32").gt(-5i32)))
            .project(["id"]),
        table("f")
            .filter(col("s").is_in(Constant::list(
                ScalarType::String,
                vec![text("Bea"), text("Zoe")],
            )))
            .project(["id"]),
        table("f").filter(col("s").is_null().not()).project(["id"]),
        table("f")
            .sort([desc("i32").nulls_last()])
            .limit(2)
            .offset(1)
            .project(["id"]),
        table("f").aggregate([
            count_rows().named("n"),
            count("s").named("named"),
            min("i32").named("low"),
            max("s").named("last"),
            sum("dec").named("total"),
            avg("f32").named("mean"),
        ]),
    ]
}

#[test]
fn ac_cu1_reference_documents_give_their_rows_and_their_bytes() {
    let store = fixture();
    let read = store.read().unwrap();
    for doc in QUERIES {
        assert_eq!(krummi_query::rewrite(doc.query).unwrap(), doc.query);
        let execution = doc.execution();
        assert_eq!(krummi_query::rewrite(&execution).unwrap(), execution);
        let mut cursor = krummi_query::execute(&read, &execution, &ExecuteOptions::default())
            .unwrap_or_else(|e| panic!("{e}: {execution}"));
        assert_eq!(rows_text(&rows(&mut cursor)), doc.rows, "{}", doc.query);
    }
}

#[test]
fn ac_cu1_other_spellings_are_read_and_rewritten_in_krummis_form() {
    let doc = QUERIES.last().unwrap().query;
    // query/1.0, spaces, and the members in another order.
    let spaced = doc
        .replace(r#""krummi":"query/1""#, r#""krummi" : "query/1.0""#)
        .replace(",", " ,\n  ");
    assert_eq!(krummi_query::rewrite(&spaced).unwrap(), doc);
    let reordered = r#"{"root":{"input":{"op":"scan"},"columns":["id","s"],"op":"project"},"params":[],"table":"f","krummi":"query/1"}"#;
    assert_eq!(krummi_query::rewrite(reordered).unwrap(), QUERIES[0].query);
    // Values in accepted forms other than Krummi's: floats as any JSON number.
    let execution = format!(
        r#"{{"krummi":"execution/1","statement":{},"args":[ -5E-1 ]}}"#,
        QUERIES[10].query
    );
    assert_eq!(
        krummi_query::rewrite(execution).unwrap(),
        QUERIES[10].execution()
    );
}

#[test]
fn ac_cu1_ac_cs2_the_fluent_api_writes_the_same_documents() {
    let store = fixture();
    let read = store.read().unwrap();
    let built = fluent();
    assert_eq!(built.len(), QUERIES.len());
    for (query, doc) in built.iter().zip(QUERIES) {
        assert_eq!(query.document(), doc.query);
        // And its constants are the values of the reference execution.
        let mut cursor = query.run(&read, &ExecuteOptions::default()).unwrap();
        assert_eq!(rows_text(&rows(&mut cursor)), doc.rows, "{}", doc.query);
    }
    // `ne` and `between` have no operation of their own.
    assert_eq!(
        table("f").filter(col("i32").ne(1i32)).document(),
        r#"{"krummi":"query/1","table":"f","params":[{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"not","arg":{"op":"eq","col":"i32","value":{"param":0}}},"input":{"op":"scan"}}}"#
    );
    assert_eq!(
        table("f").filter(col("i32").between(1i32, 5i32)).document(),
        r#"{"krummi":"query/1","table":"f","params":[{"type":"i32"},{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"and","args":[{"op":"ge","col":"i32","value":{"param":0}},{"op":"le","col":"i32","value":{"param":1}}]},"input":{"op":"scan"}}}"#
    );
}

#[test]
fn the_fluent_api_writes_a_sort_limit_or_projection_with_an_aggregate_as_built_and_preparing_it_fails()
 {
    let store = fixture();
    let read = store.read().unwrap();
    let query = table("f")
        .filter(col("i32").gt(0i32))
        .sort([desc("id")])
        .limit(2)
        .aggregate([count_rows().named("n")]);
    assert_eq!(
        query.document(),
        r#"{"krummi":"query/1","table":"f","params":[{"type":"i32"},{"type":"u64"}],"root":{"op":"limit","count":{"param":1},"input":{"op":"sort","keys":[{"col":"id","desc":true,"nulls":"first"}],"input":{"op":"aggregate","aggregates":[{"fn":"count","as":"n"}],"input":{"op":"filter","predicate":{"op":"gt","col":"i32","value":{"param":0}},"input":{"op":"scan"}}}}}}"#
    );
    let error = query.prepare(&read).err().unwrap();
    let q = error.query().unwrap();
    assert_eq!(q.code, Some(krummi::DocumentCode::InvalidChain));
    assert_eq!(q.path.as_deref(), Some("/root/input/input"));
    let projected = table("f")
        .project(["id"])
        .aggregate([count_rows().named("n")]);
    let error = projected.prepare(&read).err().unwrap();
    assert_eq!(
        error.query().unwrap().code,
        Some(krummi::DocumentCode::InvalidChain)
    );
}

#[test]
fn the_fluent_api_combines_two_filters_and_refuses_constants_without_a_type() {
    assert_eq!(
        table("f")
            .filter(col("i32").gt(0i32))
            .filter(col("b").eq(true))
            .document(),
        table("f")
            .filter(col("i32").gt(0i32).and(col("b").eq(true)))
            .document()
    );
    for value in [Value::Null, Value::Vector(Cow::Owned(vec![0; 4]))] {
        let error = Constant::try_from(value).err().unwrap();
        assert_eq!(error.kind(), krummi::ErrorKind::InvalidValue);
    }
    let error = Constant::typed(ScalarType::Date, Value::I32(1))
        .err()
        .unwrap();
    assert_eq!(error.kind(), krummi::ErrorKind::InvalidValue);
    assert!(Constant::typed(ScalarType::Date, Value::Null).is_ok());
}

#[test]
fn ac_cu1_constants_are_numbered_in_the_order_they_are_given_while_building() {
    // The limit's constant comes first, then the filter's, then the offset's.
    let query = table("t").limit(5).filter(col("n").eq(1i32)).offset(2);
    assert_eq!(
        query.document(),
        r#"{"krummi":"query/1","table":"t","params":[{"type":"u64"},{"type":"i32"},{"type":"u64"}],"root":{"op":"limit","count":{"param":0},"offset":{"param":2},"input":{"op":"filter","predicate":{"op":"eq","col":"n","value":{"param":1}},"input":{"op":"scan"}}}}"#
    );
    // Two filters with the limit between them; the same values run.
    let query = table("t")
        .filter(col("n").eq(1i32))
        .limit(3)
        .filter(col("id").ge(7i64));
    let doc = query.document();
    assert!(
        doc.contains(r#""params":[{"type":"i32"},{"type":"u64"},{"type":"i64"}]"#),
        "{doc}"
    );
    let store = support::numbers(20);
    let read = store.read().unwrap();
    let got = rows(&mut query.run(&read, &ExecuteOptions::default()).unwrap());
    let statement = krummi_query::prepare(&read, &doc).unwrap();
    let mut args = statement.args();
    args.set(0, Value::I32(1)).unwrap();
    args.set(1, Value::U64(3)).unwrap();
    args.set(2, Value::I64(7)).unwrap();
    let by_hand = rows(
        &mut statement
            .execute(&read, &args, &ExecuteOptions::default())
            .unwrap(),
    );
    assert_eq!(got, by_hand);
}

#[test]
fn ac_cu1_an_aggregate_built_after_a_limit_keeps_the_numbers_of_its_constants() {
    // Written as built, above the aggregate: the limit's constant first, the filter's after it.
    let query = table("t")
        .limit(5)
        .filter(col("n").eq(1i32))
        .aggregate([count_rows()]);
    let doc = query.document();
    assert!(
        doc.contains(r#""params":[{"type":"u64"},{"type":"i32"}]"#),
        "{doc}"
    );
    assert!(doc.contains(r#""op":"limit","count":{"param":0}"#), "{doc}");
    assert!(doc.contains(r#""input":{"op":"aggregate""#), "{doc}");
    assert!(doc.contains(r#""value":{"param":1}"#), "{doc}");
    let store = support::numbers(5);
    let read = store.read().unwrap();
    let error = krummi_query::prepare(&read, &doc).err().unwrap();
    assert_eq!(
        error.query().unwrap().code,
        Some(krummi::DocumentCode::InvalidChain)
    );
}
