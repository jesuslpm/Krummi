//! The functions for agents (CU7 and CU20 of the single-table queries PRD): AC-CU3 (the normalized form that
//! validating without executing returns, and the normalized `in` lists) and AC-CU14 (the description of the store and
//! the JSON Schemas).

mod support;

use krummi::table::VectorMetric;
use krummi::table::json::{JsonRead, JsonStep};
use krummi::table::value::UuidOrder;
use krummi::table::value::{ColumnType, Value, VectorElement, VectorType};
use krummi::{
    Collation, Column, Detail, DocumentCode, ElementKey, IndexDefinition, IndexElements, IndexKey,
    IndexMode, Schema, Store, StoreOptions, TableMode, VectorIndexDefinition,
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

/// The description of a store has the members and order of CU20; its table with a vector index makes it `store/1.2`,
/// with the index's `metric` after `col` (VQ14 of the vectors in queries PRD); without one it keeps `store/1`.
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
    // Two keys of different order, so that the bytes pin each key's members and the keys' order (TJ19 shares the writer
    // of a key's order with the keys of the multi-entry indexes).
    let ix = IndexDefinition::new(
        "ix_name",
        vec![
            IndexKey::new("name").descending().nulls_last(),
            IndexKey::new("amount"),
        ],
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
            r#"{{"krummi":"store/1.2","tables":["#,
            r#"{{"name":"a","id":"{}","schema_version":1,"schema_state":"{}","index_state":"{}","columns":[{{"name":"k","id":"{}","type":{{"type":"u8"}},"nullable":false}}],"primary_key":["k"],"indexes":[],"vector_indexes":[]}},"#,
            r#"{{"name":"b","id":"{}","schema_version":1,"schema_state":"{}","index_state":"{}","columns":["#,
            r#"{{"name":"id","id":"{}","type":{{"type":"i64"}},"nullable":false}},"#,
            r#"{{"name":"flag","id":"{}","type":{{"type":"bool"}},"nullable":true}},"#,
            r#"{{"name":"amount","id":"{}","type":{{"type":"decimal","precision":10,"scale":2}},"nullable":true}},"#,
            r#"{{"name":"name","id":"{}","type":{{"type":"string","collation":"ci_ai"}},"nullable":true}},"#,
            r#"{{"name":"ref","id":"{}","type":{{"type":"uuid","order":"sql_server"}},"nullable":true}},"#,
            r#"{{"name":"v","id":"{}","type":{{"type":"vector","element":"f32","dim":4,"cosine":true}},"nullable":true}},"#,
            r#"{{"name":"doc","id":"{}","type":{{"type":"json"}},"nullable":true}}],"#,
            r#""primary_key":["id"],"indexes":[{{"name":"ix_name","id":"{}","unique":false,"keys":[{{"col":"name","desc":true,"nulls":"last"}},{{"col":"amount","desc":false,"nulls":"first"}}],"include":["flag"]}}],"#,
            r#""vector_indexes":[{{"name":"vx","id":"{}","col":"v","metric":"cosine"}}]}}]}}"#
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

/// AC-TJ14 (TJ19): a store with a multi-entry index is described as `store/1.1`, which adds to that index its
/// `elements` after its ordinary key columns, with every member written, also an empty path, and each read written as a
/// column's type descriptor; the description passes the JSON Schema of `store`. Without one nor a vector index, the
/// description is still `store/1` (`ac_vq14_a_store_with_a_vector_index_is_store_1_2_with_its_metric` in `vectors.rs`).
#[test]
fn ac_tj14_a_multi_entry_index_is_described_in_store_1_1() {
    let store = Store::open_temporary(&StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = Schema::new(
        vec![
            Column::new("id", ColumnType::I64).not_null(),
            Column::new("doc", ColumnType::Json),
            Column::new("n", ColumnType::I32),
        ],
        &["id"],
    );
    let table = write
        .open_table_with("pedidos", TableMode::CreateNew(&schema))
        .unwrap();
    let name = |n: &str| JsonStep::Name(n.to_owned());
    let lines =
        IndexDefinition::new("pedidos_lineas", Vec::new()).with_elements(IndexElements::new(
            "doc",
            vec![name("lineas")],
            vec![
                ElementKey::new(vec![name("producto")], JsonRead::String(Collation::Binary)),
                ElementKey::new(vec![name("cantidad")], JsonRead::I64),
            ],
        ));
    let whole = IndexDefinition::new("whole", vec![IndexKey::new("n").descending()])
        .with_elements(IndexElements::new(
            "doc",
            Vec::new(),
            vec![
                ElementKey::new(
                    vec![JsonStep::Position(0)],
                    JsonRead::Decimal {
                        precision: 10,
                        scale: 2,
                    },
                )
                .descending()
                .nulls_last(),
                ElementKey::new(Vec::new(), JsonRead::String(Collation::CiAi)),
            ],
        ))
        .with_included(&["doc"]);
    for definition in [&lines, &whole] {
        write
            .create_index(&table, definition, IndexMode::CreateNew)
            .unwrap();
    }
    write.commit().unwrap();
    let read = store.read().unwrap();
    let described = krummi_query::describe_store(&read).unwrap();
    let t = read.describe_table("pedidos").unwrap();
    let id = |name: &str| format!("{:016x}", t.index(name).unwrap().id);
    assert!(
        described.starts_with(r#"{"krummi":"store/1.1","tables":["#),
        "{described}"
    );
    let example = format!(
        concat!(
            r#"{{"name":"pedidos_lineas","id":"{}","unique":false,"keys":[],"#,
            r#""elements":{{"col":"doc","path":["lineas"],"keys":["#,
            r#"{{"elem":["producto"],"read":{{"type":"string","collation":"binary"}},"desc":false,"nulls":"first"}},"#,
            r#"{{"elem":["cantidad"],"read":{{"type":"i64"}},"desc":false,"nulls":"first"}}]}},"#,
            r#""include":[]}}"#
        ),
        id("pedidos_lineas")
    );
    let other = format!(
        concat!(
            r#"{{"name":"whole","id":"{}","unique":false,"keys":[{{"col":"n","desc":true,"nulls":"first"}}],"#,
            r#""elements":{{"col":"doc","path":[],"keys":["#,
            r#"{{"elem":[0],"read":{{"type":"decimal","precision":10,"scale":2}},"desc":true,"nulls":"last"}},"#,
            r#"{{"elem":[],"read":{{"type":"string","collation":"ci_ai"}},"desc":false,"nulls":"first"}}]}},"#,
            r#""include":["doc"]}}"#
        ),
        id("whole")
    );
    assert!(
        described.contains(&format!(r#""indexes":[{example},{other}]"#)),
        "{described}"
    );
    let schema: serde_json::Value =
        serde_json::from_str(&json_schema(DocumentKind::Store)).unwrap();
    assert!(valid(&schema, &serde_json::from_str(&described).unwrap()));
    for (from, to) in [
        (r#""path":[]"#, r#""path":[-1]"#),
        (r#""elem":[0],"#, r#""elem":[0],"x":1,"#),
    ] {
        let broken = described.replace(from, to);
        assert_ne!(broken, described);
        assert!(
            !valid(&schema, &serde_json::from_str(&broken).unwrap()),
            "{broken}"
        );
    }
}

/// TJ19 on the JSON Schemas (`schema.rs`): each describes the current version of its kind, and ties to a version only
/// what a document holds and a store's multi-entry indexes. An `explain/1` holds a plan and a query of 17.2, so one
/// that holds a `plan/1.1` or a `query/1.1` fails its schema; only a `store/1.1` or later has an index with `elements`.
/// Neither the constructs of a version, such as a `prefix` in a `query/1`, nor a later minor version are in the
/// schemas: the reader rejects them.
#[test]
fn tj19_the_schemas_tie_to_a_version_what_a_document_holds_and_the_multi_entry_indexes() {
    let schema = |kind| -> serde_json::Value { serde_json::from_str(&json_schema(kind)).unwrap() };
    let value = |text: &str| -> serde_json::Value { serde_json::from_str(text).unwrap() };
    let store = store();
    let read = store.read().unwrap();
    let query = r#"{"krummi":"query/1","table":"t","params":[{"type":"i32"}],"root":{"op":"filter","predicate":{"op":"eq","col":"a","value":{"param":0}},"input":{"op":"scan"}}}"#;
    let statement = krummi_query::prepare(&read, query).unwrap();
    let explained =
        krummi_query::explain(&read, &statement, krummi::query::Explain::WithoutValues).unwrap();
    assert!(
        explained.starts_with(r#"{"krummi":"explain/1","#),
        "{explained}"
    );
    let explain = schema(DocumentKind::Explain);
    assert!(valid(&explain, &value(&explained)), "{explained}");
    let later = |doc: &str, kind: &str| {
        let from = format!(r#""krummi":"{kind}/1""#);
        assert_eq!(doc.matches(&from).count(), 1, "{doc}");
        doc.replace(&from, &format!(r#""krummi":"{kind}/1.1""#))
    };
    for held in ["plan", "query"] {
        let holding = later(&explained, held);
        assert!(!valid(&explain, &value(&holding)), "{holding}");
        let newer = later(&holding, "explain");
        assert!(valid(&explain, &value(&newer)), "{newer}");
    }
    // A construct of 17.3 in a `query/1` passes the schema; the reader rejects it.
    let prefix = r#"{"krummi":"query/1","table":"t","params":[{"type":"string"}],"root":{"op":"filter","predicate":{"op":"prefix","col":"c","value":{"param":0}},"input":{"op":"scan"}}}"#;
    assert!(valid(&schema(DocumentKind::Query), &value(prefix)));
    // A store: `elements` only from `store/1.1` on, and any later minor version.
    let stores = schema(DocumentKind::Store);
    let elements = r#"{"krummi":"store/1.1","tables":[{"name":"t","id":"0000000000000001","schema_version":1,"schema_state":"0000000000000002","index_state":"0000000000000003","columns":[{"name":"doc","id":"0000000000000004","type":{"type":"json"},"nullable":true}],"primary_key":["doc"],"indexes":[{"name":"m","id":"0000000000000005","unique":false,"keys":[],"elements":{"col":"doc","path":[],"keys":[{"elem":[],"read":{"type":"i64"},"desc":false,"nulls":"first"}]},"include":[]}],"vector_indexes":[]}]}"#;
    assert!(valid(&stores, &value(elements)));
    let first = elements.replace("store/1.1", "store/1");
    assert!(!valid(&stores, &value(&first)), "{first}");
    let other = elements.replace("store/1.1", "store/1.7");
    assert!(valid(&stores, &value(&other)), "{other}");
}

/// TJ19 on the description of the store (`version.rs` registers its kind): `rewrite` and `validate` still do not take a
/// `store` document, of any version, and fail with `unsupported_version` at `/krummi`, naming the kinds they take.
#[test]
fn tj19_rewrite_and_validate_do_not_take_a_store_document() {
    let store = store();
    let read = store.read().unwrap();
    for version in ["store/1", "store/1.1"] {
        let doc = format!(r#"{{"krummi":"{version}","tables":[]}}"#);
        for (call, error, expected) in [
            (
                "rewrite",
                krummi_query::rewrite(&doc).unwrap_err(),
                "query/1.2 at most or plan/1.2 at most or execution/1.3 at most or explain/1.2 at most",
            ),
            (
                "validate",
                krummi_query::validate(&read, &doc).unwrap_err(),
                "query/1.2 at most or plan/1.2 at most",
            ),
        ] {
            let q = error.query().unwrap();
            assert_eq!(
                q.code,
                Some(DocumentCode::UnsupportedVersion),
                "{call} {version}"
            );
            assert_eq!(q.path.as_deref(), Some("/krummi"), "{call} {version}");
            assert_eq!(q.expected, Some(Detail::text(expected)), "{call} {version}");
            assert_eq!(q.found, Some(Detail::text(version)), "{call} {version}");
            let message = format!("this call does not take {version} documents");
            assert!(error.to_string().contains(&message), "{call}: {error}");
        }
    }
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

#[test]
fn ac_pe17_the_json_schemas_of_plans_and_executions_validate_the_reference_documents() {
    let schema = |kind| -> serde_json::Value { serde_json::from_str(&json_schema(kind)).unwrap() };
    let (plan, execution, query) = (
        schema(DocumentKind::Plan),
        schema(DocumentKind::Execution),
        schema(DocumentKind::Query),
    );
    let store = support::documents::plans_fixture();
    for reference in support::documents::PLANS {
        let doc: serde_json::Value = serde_json::from_str(&reference.plan(&store)).unwrap();
        assert!(valid(&plan, &doc), "{doc}");
        assert!(!valid(&query, &doc), "{doc}");
        let run: serde_json::Value = serde_json::from_str(&reference.execution(&store)).unwrap();
        assert!(valid(&execution, &run), "{run}");
        assert!(!valid(&plan, &run), "{run}");
    }
    // execution/1 documents keep validating against the schema of execution/1.1.
    for doc in support::documents::QUERIES {
        let run: serde_json::Value = serde_json::from_str(&doc.execution()).unwrap();
        assert!(valid(&execution, &run));
        assert!(!valid(&plan, &run));
    }
    // Plans the grammar rejects.
    let good = support::documents::PLANS[0].plan(&store);
    for bad in [
        good.replace(r#""dir":"forward""#, r#""dir":"forward","est_rows":3"#),
        good.replace(r#""dir":"forward""#, r#""dir":"sideways""#),
        good.replace(r#""ranges":[{}]"#, r#""ranges":[]"#),
        good.replace(r#""ranges":[{}]"#, r#""ranges":[{"eq":[]}]"#),
        good.replace(
            r#""ranges":[{}]"#,
            r#""ranges":[{"eq":[{"is_null":false}]}]"#,
        ),
        good.replace(
            r#""ranges":[{}]"#,
            r#""ranges":[{"lower":[{"value":{"param":0}}]}]"#,
        ),
        good.replace(r#","params":[]"#, ""),
        good.replace("plan/1", "plan/x"),
        good.replace(r#""op":"table_scan""#, r#""op":"hash_join""#),
    ] {
        assert!(!valid(&plan, &serde_json::from_str(&bad).unwrap()), "{bad}");
    }
    let single = r#"{"krummi":"plan/1","refs":[],"params":[],"root":{"op":"key_union","inputs":[{"op":"table_scan","table":"c","ranges":[{}],"dir":"forward","cols":[]}]}}"#;
    assert!(!valid(&plan, &serde_json::from_str(single).unwrap()));
    // More plans the grammar rejects: two tables in `refs` (one in 17.2), and operators without a member they need.
    // PLANS[5] is a key_lookup over an index_scan, PLANS[12] a top_k.
    let lookup = &support::documents::PLANS[5];
    let lookup_plan = lookup.plan(&store);
    let top_k = support::documents::PLANS[12].plan(&store);
    let mut two_tables: serde_json::Value = serde_json::from_str(&good).unwrap();
    let table = two_tables["refs"][0].clone();
    two_tables["refs"].as_array_mut().unwrap().push(table);
    for bad in [
        two_tables.to_string(),
        good.replace(r#""refs":["#, r#""refs":[],"unused":["#),
        lookup_plan.replace(r#""cols":["created","name"]"#, r#""cols":[]"#),
        top_k.replace(r#","k":{"param":0}"#, ""),
        good.replace(
            r#""cols":["id","name"]"#,
            r#""cols":["id","name"],"input":{"op":"table_scan"}"#,
        ),
    ] {
        assert!(!valid(&plan, &serde_json::from_str(&bad).unwrap()), "{bad}");
    }
    // Executions the grammar rejects: a plan in an `execution/1` (PE22), and members out of their form.
    let run = support::documents::PLANS[0].execution(&store);
    assert!(valid(&execution, &serde_json::from_str(&run).unwrap()));
    let query_run = support::documents::QUERIES[0].execution();
    for bad in [
        run.replace("execution/1.1", "execution/1"),
        run.replace("execution/1.1", "execution/1.0"),
        run.replace(r#","args":[]"#, ""),
        run.replace(r#""args":[]"#, r#""args":[],"extra":1"#),
        run.replace(
            r#""args":[]"#,
            r#""args":[],"limits":{"memory_bytes":4096}"#,
        ),
        run.replace(r#""args":[]"#, r#""args":[],"limits":{"pages":"1"}"#),
        // PE26: the old name of the points budget is not a member of `limits`.
        run.replace(r#""args":[]"#, r#""args":[],"limits":{"in_list":"1"}"#),
        query_run.replace("execution/1", "execution/2"),
    ] {
        assert!(
            !valid(&execution, &serde_json::from_str(&bad).unwrap()),
            "{bad}"
        );
    }
    let points = run.replace(
        r#""args":[]"#,
        r#""args":[],"limits":{"max_lookup_points":"1"}"#,
    );
    assert!(valid(&execution, &serde_json::from_str(&points).unwrap()));
    let later = run.replace("execution/1.1", "execution/1.2");
    assert!(valid(&execution, &serde_json::from_str(&later).unwrap()));
}
