//! The functions for agents (CU7 and CU20 of the single-table queries PRD): AC-CU3 (the normalized form that
//! validating without executing returns, and the normalized `in` lists) and AC-CU14 (the description of the store and
//! the JSON Schemas).

mod support;

use krummi::table::VectorMetric;
use krummi::table::value::UuidOrder;
use krummi::table::value::{ColumnType, Value, VectorElement, VectorType};
use krummi::{
    Collation, Column, IndexDefinition, IndexKey, IndexMode, Schema, Store, StoreOptions,
    TableMode, VectorIndexDefinition,
};
use krummi_query::{DocumentKind, ExecuteOptions, json_schema};
use support::{rows, s, schema::valid};

fn root_of(document: &str) -> &str {
    let member = r#""root":"#;
    let at = document.find(member).unwrap() + member.len();
    &document[at..document.len() - 1]
}

fn store() -> Store {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("a", ColumnType::I32),
            Column::new("b", ColumnType::I32),
            Column::new("c", ColumnType::String),
        ],
        &["id"],
    );
    write
        .open_table_with("t", TableMode::CreateNew(&schema))
        .unwrap();
    write.commit().unwrap();
    store
}

#[test]
fn ac_cu3_validating_returns_the_normalized_form_of_cu7() {
    let store = store();
    let read = store.read().unwrap();
    let params = r#"[{"type":"i32"},{"type":"i32"},{"type":"i32"},{"type":"i32"},{"type":"list","element":{"type":"i32"}}]"#;
    let predicate = r#"{"op":"and","args":[
        {"op":"or","args":[{"op":"eq","col":"b","value":{"param":0}},{"op":"eq","col":"a","value":{"param":1}}]},
        {"op":"not","arg":{"op":"lt","col":"a","value":{"param":2}}},
        {"op":"and","args":[{"op":"eq","col":"a","value":{"param":1}},{"op":"is_null","col":"c"}]},
        {"op":"not","arg":{"op":"not","arg":{"op":"ge","col":"b","value":{"param":3}}}},
        {"op":"eq","col":"a","value":{"param":1}},
        {"op":"not","arg":{"op":"or","args":[{"op":"in","col":"a","values":{"param":4}},{"op":"is_null","col":"b"}]}}]}"#;
    let doc = |predicate: &str| {
        format!(
            r#"{{"krummi":"query/1","table":"t","params":{params},"root":{{"op":"filter","predicate":{predicate},"input":{{"op":"scan"}}}}}}"#
        )
    };
    let normalized = krummi_query::validate(&read, doc(predicate)).unwrap();
    assert_eq!(
        root_of(&normalized),
        concat!(
            r#"{"op":"filter","predicate":{"op":"and","args":["#,
            r#"{"op":"eq","col":"a","value":{"param":1}},"#,
            r#"{"op":"ge","col":"a","value":{"param":2}},"#,
            r#"{"op":"not","arg":{"op":"in","col":"a","values":{"param":4}}},"#,
            r#"{"op":"ge","col":"b","value":{"param":3}},"#,
            r#"{"op":"not","arg":{"op":"is_null","col":"b"}},"#,
            r#"{"op":"is_null","col":"c"},"#,
            r#"{"op":"or","args":[{"op":"eq","col":"a","value":{"param":1}},{"op":"eq","col":"b","value":{"param":0}}]}"#,
            r#"]},"input":{"op":"scan"}}"#
        )
    );
    // The bind has the table and the columns it uses, by their names' bytes.
    assert!(normalized.contains(r#""bind":{"table":""#));
    assert!(normalized.contains(r#""columns":{"a":""#));
    // An equivalent predicate by these rules gives the same bytes.
    let shuffled = r#"{"op":"and","args":[
        {"op":"not","arg":{"op":"is_null","col":"b"}},
        {"op":"or","args":[{"op":"eq","col":"a","value":{"param":1}},{"op":"eq","col":"b","value":{"param":0}}]},
        {"op":"not","arg":{"op":"in","col":"a","values":{"param":4}}},
        {"op":"ge","col":"b","value":{"param":3}},
        {"op":"and","args":[{"op":"is_null","col":"c"},{"op":"ge","col":"a","value":{"param":2}}]},
        {"op":"eq","col":"a","value":{"param":1}}]}"#;
    assert_eq!(
        krummi_query::validate(&read, doc(shuffled)).unwrap(),
        normalized
    );
    // An `and` left with one argument becomes it.
    let one = r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"and","args":[{"op":"eq","col":"a","value":{"param":0}},{"op":"eq","col":"a","value":{"param":0}}]},"input":{"op":"scan"}}}"#;
    assert_eq!(
        root_of(&krummi_query::validate(&read, one).unwrap()),
        r#"{"op":"filter","predicate":{"op":"eq","col":"a","value":{"param":0}},"input":{"op":"scan"}}"#
    );
}

#[test]
fn ac_cu3_an_in_list_with_repeated_values_minus_zero_nan_and_folded_texts_gives_the_rows_of_its_normal_form()
 {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("f", ColumnType::F64),
            Column::new("t", ColumnType::String).with_collation(Collation::Ci),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("p", TableMode::CreateNew(&schema))
        .unwrap();
    let rows_in = [
        (1, 0.0, "Straße"),
        (2, f64::NAN, "x"),
        (3, 1.5, "STRASSE"),
        (4, 2.0, "y"),
    ];
    for (id, f, t) in rows_in {
        write
            .insert_row(
                &table,
                &[("id", Value::I64(id)), ("f", Value::F64(f)), ("t", s(t))],
            )
            .unwrap();
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let ids = |doc: &str, set: &dyn Fn(&mut krummi_query::Args)| {
        let statement = krummi_query::prepare(&read, doc).unwrap();
        let mut args = statement.args();
        set(&mut args);
        let mut cursor = statement
            .execute(&read, &args, &ExecuteOptions::default())
            .unwrap();
        let mut got: Vec<i64> = rows(&mut cursor)
            .into_iter()
            .map(|r| match r[0] {
                Value::I64(id) => id,
                _ => panic!(),
            })
            .collect();
        got.sort();
        got
    };
    let floats = r#"{"krummi":"query/1","table":"p","params":[{"type":"list","element":{"type":"f64"}}],"root":{"op":"filter","predicate":{"op":"in","col":"f","values":{"param":0}},"input":{"op":"scan"}}}"#;
    let set = |args: &mut krummi_query::Args| {
        args.set_list(
            0,
            Some(vec![
                Value::F64(-0.0),
                Value::F64(f64::NAN),
                Value::F64(0.0),
                Value::F64(-f64::NAN),
                Value::F64(-0.0),
            ]),
        )
        .unwrap()
    };
    assert_eq!(ids(floats, &set), [1, 2]);
    let texts = r#"{"krummi":"query/1","table":"p","params":[{"type":"list","element":{"type":"string"}}],"root":{"op":"filter","predicate":{"op":"in","col":"t","values":{"param":0}},"input":{"op":"scan"}}}"#;
    let set = |args: &mut krummi_query::Args| {
        args.set_list(0, Some(vec![s("strasse"), s("STRASSE"), s("Y")]))
            .unwrap()
    };
    assert_eq!(ids(texts, &set), [1, 3, 4]);
}

#[test]
fn ac_cu14_the_description_of_the_store_has_the_members_and_order_of_cu20() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let vector = ColumnType::Vector(VectorType {
        element: VectorElement::F32,
        dimension: 4,
        cosine: true,
    });
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("flag", ColumnType::Bool),
            Column::new(
                "amount",
                ColumnType::Decimal {
                    precision: 10,
                    scale: 2,
                },
            ),
            Column::new("name", ColumnType::String).with_collation(Collation::CiAi),
            Column::new("ref", ColumnType::Uuid(UuidOrder::SqlServer)),
            Column::new("v", vector),
            Column::new("doc", ColumnType::Json),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("b", TableMode::CreateNew(&schema))
        .unwrap();
    let ix = IndexDefinition::new(
        "ix_name",
        vec![IndexKey::new("name").descending().nulls_last()],
    )
    .with_included(&["flag"]);
    write
        .create_index(&table, &ix, IndexMode::CreateNew)
        .unwrap();
    write
        .create_vector_index(
            &table,
            &VectorIndexDefinition::new("vx", "v", VectorMetric::Cosine),
            IndexMode::CreateNew,
        )
        .unwrap();
    let other = Schema::new(vec![Column::new("k", ColumnType::U8).not_null()], &["k"]);
    write
        .open_table_with("a", TableMode::CreateNew(&other))
        .unwrap();
    write.commit().unwrap();
    let read = store.read().unwrap();
    let described = krummi_query::describe_store(&read).unwrap();
    let ta = read.describe_table("a").unwrap();
    let tb = read.describe_table("b").unwrap();
    let id = |v: u64| format!("{v:016x}");
    let col = |s: &krummi::table::TableSchema, n: &str| id(s.column(n).unwrap().id);
    let expected = format!(
        concat!(
            r#"{{"krummi":"store/1","tables":["#,
            r#"{{"name":"a","id":"{}","schema_version":1,"schema_state":"{}","index_state":"{}","columns":[{{"name":"k","id":"{}","type":{{"type":"u8"}},"nullable":false}}],"primary_key":["k"],"indexes":[],"vector_indexes":[]}},"#,
            r#"{{"name":"b","id":"{}","schema_version":1,"schema_state":"{}","index_state":"{}","columns":["#,
            r#"{{"name":"id","id":"{}","type":{{"type":"i64"}},"nullable":false}},"#,
            r#"{{"name":"flag","id":"{}","type":{{"type":"bool"}},"nullable":true}},"#,
            r#"{{"name":"amount","id":"{}","type":{{"type":"decimal","precision":10,"scale":2}},"nullable":true}},"#,
            r#"{{"name":"name","id":"{}","type":{{"type":"string","collation":"ci_ai"}},"nullable":true}},"#,
            r#"{{"name":"ref","id":"{}","type":{{"type":"uuid","order":"sql_server"}},"nullable":true}},"#,
            r#"{{"name":"v","id":"{}","type":{{"type":"vector","element":"f32","dim":4,"cosine":true}},"nullable":true}},"#,
            r#"{{"name":"doc","id":"{}","type":{{"type":"json"}},"nullable":true}}],"#,
            r#""primary_key":["id"],"indexes":[{{"name":"ix_name","id":"{}","unique":false,"keys":[{{"col":"name","desc":true,"nulls":"last"}}],"include":["flag"]}}],"#,
            r#""vector_indexes":[{{"name":"vx","id":"{}","col":"v"}}]}}]}}"#
        ),
        id(ta.table_id()),
        id(ta.schema_state()),
        id(ta.index_state()),
        col(&ta, "k"),
        id(tb.table_id()),
        id(tb.schema_state()),
        id(tb.index_state()),
        col(&tb, "id"),
        col(&tb, "flag"),
        col(&tb, "amount"),
        col(&tb, "name"),
        col(&tb, "ref"),
        col(&tb, "v"),
        col(&tb, "doc"),
        id(tb.indexes()[0].id),
        id(tb.vector_indexes()[0].id),
    );
    assert_eq!(described, expected);
    let schema: serde_json::Value =
        serde_json::from_str(&json_schema(DocumentKind::Store)).unwrap();
    assert!(valid(&schema, &serde_json::from_str(&described).unwrap()));
    assert!(!valid(
        &schema,
        &serde_json::from_str(r#"{"krummi":"store/1"}"#).unwrap()
    ));
}

#[test]
fn ac_cu14_each_json_schema_validates_the_documents_of_its_kind() {
    let query: serde_json::Value = serde_json::from_str(&json_schema(DocumentKind::Query)).unwrap();
    let execution: serde_json::Value =
        serde_json::from_str(&json_schema(DocumentKind::Execution)).unwrap();
    for doc in support::documents::QUERIES {
        let value: serde_json::Value = serde_json::from_str(doc.query).unwrap();
        assert!(valid(&query, &value), "{}", doc.query);
        assert!(!valid(&execution, &value));
        let execution_doc = doc.execution();
        assert!(
            valid(&execution, &serde_json::from_str(&execution_doc).unwrap()),
            "{execution_doc}"
        );
    }
    // Documents the grammar rejects.
    for bad in [
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"filter","predicate":{"op":"ne","col":"a","value":{"param":0}},"input":{"op":"scan"}}}"#,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"scan","extra":1}}"#,
        r#"{"krummi":"query/1","table":"t","root":{"op":"scan"}}"#,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"limit","input":{"op":"scan"}}}"#,
        r#"{"krummi":"query/1","table":"t","params":[],"root":{"op":"sort","keys":[{"col":"a"}],"input":{"op":"aggregate","aggregates":[{"fn":"count","as":"n"}],"input":{"op":"scan"}}}}"#,
        r#"{"krummi":"query/2","table":"t","params":[],"root":{"op":"scan"}}"#,
    ] {
        assert!(!valid(&query, &serde_json::from_str(bad).unwrap()), "{bad}");
    }
}
