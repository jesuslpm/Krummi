//! Internal tests of the schema encodings: a decoded schema keeps the invariants of E5 or is damage (G6), garbage never
//! panics, and the identities of a change are given as its plan says.

use super::*;

/// `id i64 not null` (key), `name string`, `n i32 not null default 7`.
fn valid() -> TableSchema {
    TableSchema {
        table_id: 1,
        columns: vec![
            SchemaColumn {
                id: 10,
                name: "id".into(),
                ty: ColumnType::I64,
                nullable: false,
                default: None,
                collation: None,
            },
            SchemaColumn {
                id: 11,
                name: "name".into(),
                ty: ColumnType::String,
                nullable: true,
                default: None,
                collation: Some(Collation::Binary),
            },
            SchemaColumn {
                id: 12,
                name: "n".into(),
                ty: ColumnType::I32,
                nullable: false,
                default: Some(Value::I32(7)),
                collation: None,
            },
        ],
        key: vec![10],
        version: 3,
        schema_state: 99,
        indexes: Vec::new(),
        index_state: 98,
        vector_indexes: Vec::new(),
    }
}

#[test]
fn a_valid_schema_decodes_as_it_was_encoded() {
    let schema = valid();
    assert_eq!(
        TableSchema::decode(1, &schema.encode(5, &[], &[], TableStats::default())),
        Some((schema.clone(), 5, vec![], vec![], TableStats::default()))
    );
    // ST13 of the statistics PRD: the counter, the statistics tree and the last emptying come back.
    let stats = TableStats {
        counter: 1_234,
        root: 77,
        emptied: 1_000,
    };
    assert_eq!(
        TableSchema::decode(1, &schema.encode(5, &[], &[], stats)),
        Some((schema, 5, vec![], vec![], stats))
    );
}

/// IC10 of the collation PRD: a `ci` or `ci_ai` collation comes back from the catalog, and a collation byte Krummi
/// never writes is damage (G6).
#[test]
fn a_collation_decodes_as_it_was_encoded() {
    for collation in [Collation::Ci, Collation::CiAi] {
        let mut schema = valid();
        schema.columns[1].collation = Some(collation);
        let bytes = schema.encode(5, &[], &[], TableStats::default());
        assert_eq!(
            TableSchema::decode(1, &bytes),
            Some((schema.clone(), 5, vec![], vec![], TableStats::default()))
        );
        assert_eq!(bytes.len(), schema.stored_len(), "{collation}");
        // The byte after the flags of `name`: its name, its one-byte type code, its flags.
        let name_end = bytes.windows(4).position(|w| w == b"name").unwrap() + 4;
        let at = name_end + 2;
        assert_eq!(bytes[at - 1] & COLLATION, COLLATION);
        for wrong in [0, 3, 255] {
            let mut damaged = bytes.clone();
            damaged[at] = wrong;
            assert_eq!(TableSchema::decode(1, &damaged), None, "byte {wrong}");
        }
    }
}

/// G6 (E5): a schema that E5 would refuse is never in a catalog Krummi wrote, so decoding one is damage.
#[test]
fn a_decoded_schema_that_breaks_e5_is_damage() {
    type Break = fn(&mut TableSchema);
    let broken: [(&str, Break); 7] = [
        ("duplicate column ids", |s| s.columns[2].id = 11),
        ("duplicate column names", |s| {
            s.columns[2].name = "name".into()
        }),
        ("version 0", |s| s.version = 0),
        ("nullable key column", |s| s.columns[0].nullable = true),
        ("vector key column", |s| {
            s.columns[0].ty = ColumnType::Vector(VectorType {
                element: VectorElement::F32,
                dimension: 1,
                cosine: false,
            })
        }),
        ("key column with a default", |s| {
            s.columns[0].default = Some(Value::I64(1))
        }),
        ("key naming a missing column", |s| s.key = vec![13]),
    ];
    for (label, break_it) in broken {
        let mut schema = valid();
        break_it(&mut schema);
        assert_eq!(
            TableSchema::decode(1, &schema.encode(5, &[], &[], TableStats::default())),
            None,
            "{label}"
        );
    }
}

/// G6: bytes that are not a schema, whatever they are, decode as `None` and never panic.
#[test]
fn garbage_never_panics() {
    let encoded = valid().encode(5, &[], &[], TableStats::default());
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for round in 0..20_000 {
        let mut bytes = encoded.clone();
        match round % 3 {
            // Flip a few bytes of a valid encoding.
            0 => {
                for _ in 0..1 + next() % 4 {
                    let at = (next() as usize) % bytes.len();
                    bytes[at] = next() as u8;
                }
            }
            // Cut it short.
            1 => bytes.truncate((next() as usize) % bytes.len()),
            // Random bytes of any length up to twice its.
            _ => {
                bytes = (0..(next() as usize) % (2 * encoded.len()))
                    .map(|_| next() as u8)
                    .collect()
            }
        }
        if let Some((schema, _, _, _, _)) = TableSchema::decode(1, &bytes) {
            // What decodes keeps E5's invariants.
            assert!(schema.version >= 1);
            assert!(!schema.key.is_empty());
        }
    }
}

/// `Next::identify` takes a column identity exactly when the change adds a column, so that no column keeps the
/// placeholder identity.
#[test]
#[should_panic(expected = "an added column needs its identity")]
fn an_added_column_needs_its_identity() {
    let column = Column::new("x", ColumnType::Bool);
    let next = valid().plan(&Change::Add(&column)).unwrap().unwrap();
    let _ = next.identify(1, None);
}

#[test]
#[should_panic(expected = "only an added column takes an identity")]
fn only_an_added_column_takes_an_identity() {
    let next = valid().plan(&Change::Drop("name")).unwrap().unwrap();
    let _ = next.identify(1, Some(2));
}

/// [`valid`] with two indexes: `by_name` (unique, `name` descending with its nulls last, including `n`) and `by_n`
/// (`n`, then the primary key column `id`).
fn with_indexes() -> TableSchema {
    let key = |id: u64, name: &str, direction, nulls| SchemaIndexKey {
        id,
        name: name.into(),
        direction,
        nulls,
    };
    let mut schema = valid();
    schema.indexes = vec![
        SchemaIndex {
            id: 20,
            name: "by_n".into(),
            unique: false,
            key: vec![
                key(12, "n", Direction::Ascending, Nulls::First),
                key(10, "id", Direction::Ascending, Nulls::First),
            ],
            included: vec![],
            elements: None,
        },
        SchemaIndex {
            id: 21,
            name: "by_name".into(),
            unique: true,
            key: vec![key(11, "name", Direction::Descending, Nulls::Last)],
            included: vec![SchemaIndexColumn {
                id: 12,
                name: "n".into(),
            }],
            elements: None,
        },
    ];
    schema
}

/// IX14: the indexes, their identities, the roots of their trees and the index state decode as they were encoded,
/// and the encoding has the length that the size check counts (IX3).
#[test]
fn indexes_decode_as_they_were_encoded() {
    let schema = with_indexes();
    let bytes = schema.encode(5, &[30, 31], &[], TableStats::default());
    assert_eq!(bytes.len(), schema.stored_len());
    assert_eq!(
        TableSchema::decode(1, &bytes),
        Some((schema, 5, vec![30, 31], vec![], TableStats::default()))
    );
}

/// G6 (IX1, IX3, IX14): an index that Krummi would never write is damage of the catalog page.
#[test]
fn a_decoded_index_that_breaks_its_rules_is_damage() {
    type Break = fn(&mut TableSchema);
    let broken: [(&str, Break); 9] = [
        ("names out of order", |s| s.indexes.swap(0, 1)),
        ("repeated name", |s| s.indexes[1].name = "by_n".into()),
        ("repeated identity", |s| s.indexes[1].id = 20),
        ("no key columns", |s| s.indexes[0].key.clear()),
        ("missing key column", |s| s.indexes[0].key[0].id = 99),
        ("repeated key column", |s| s.indexes[0].key[1].id = 12),
        ("missing included column", |s| {
            s.indexes[1].included[0].id = 99
        }),
        ("included key column", |s| s.indexes[1].included[0].id = 11),
        ("included primary key column", |s| {
            s.indexes[1].included[0].id = 10
        }),
    ];
    for (label, break_it) in broken {
        let mut schema = with_indexes();
        break_it(&mut schema);
        assert_eq!(
            TableSchema::decode(1, &schema.encode(5, &[30, 31], &[], TableStats::default())),
            None,
            "{label}"
        );
    }
    // The condition of a partial index is reserved: an index with one is not Krummi's.
    let mut bytes = with_indexes().encode(5, &[30, 31], &[], TableStats::default());
    // The condition's length is the last thing before the statistics part and the number of vector indexes.
    let at = bytes.len() - 2 - 24 - 4;
    bytes[at..at + 4].copy_from_slice(&1u32.to_le_bytes());
    bytes.insert(at + 4, 0);
    assert_eq!(TableSchema::decode(1, &bytes), None, "a condition");
    // A vector key column.
    let mut schema = with_indexes();
    schema.columns[1].ty = ColumnType::Vector(VectorType {
        element: VectorElement::F32,
        dimension: 1,
        cosine: false,
    });
    assert_eq!(
        TableSchema::decode(1, &schema.encode(5, &[30, 31], &[], TableStats::default())),
        None,
        "a vector key column"
    );
}

/// IX5: renaming a column renames it in its indexes, and dropping a column of an index, not of the primary key, fails
/// naming the first index in the order of their names that has it.
#[test]
fn schema_changes_keep_the_indexes_in_step() {
    let schema = with_indexes();
    let next = schema
        .plan(&Change::Rename {
            from: "n",
            to: "count",
        })
        .unwrap()
        .unwrap()
        .identify(7, None);
    assert_eq!(next.indexes()[0].key[0].name, "count");
    assert_eq!(next.indexes()[1].included[0].name, "count");
    let error = schema.plan(&Change::Drop("n")).err().unwrap();
    assert_eq!(
        error,
        Invalid {
            rule: SchemaRule::DropKeyColumn,
            column: Some("n".into()),
            index: Some("by_n".into()),
        }
    );
    let error = schema.plan(&Change::Drop("id")).err().unwrap();
    assert_eq!((error.rule, error.index), (SchemaRule::DropKeyColumn, None));
}

/// IX6: the walk over a stored schema gives the root of its history tree and every identity that
/// [`TableSchema::identities`] gives, without decoding a default; bytes that are not a schema's layout give `None`.
#[test]
fn the_stored_identities_are_the_schemas() {
    let mut schema = with_indexes();
    schema.columns[1].default = Some(Value::String("x".repeat(1 << 16).into()));
    let bytes = schema.encode(5, &[30, 31], &[], TableStats::default());
    let mut walked = Vec::new();
    assert_eq!(stored_identities(&bytes, |id| walked.push(id)), Some(5));
    let mut expected: Vec<u64> = schema.identities().collect();
    walked.sort_unstable();
    expected.sort_unstable();
    assert_eq!(walked, expected);
    for len in 0..bytes.len() {
        assert_eq!(stored_identities(&bytes[..len], |_| {}), None, "{len}");
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert_eq!(stored_identities(&longer, |_| {}), None);
}

/// [`with_indexes`] with three vector columns (`v` f32, `u` f32 cosine, `bits`) and three vector indexes, two over `v`.
fn with_vector_indexes() -> (TableSchema, Vec<VectorRoots>) {
    let mut schema = with_indexes();
    let vector = |id: u64, name: &str, element, cosine| SchemaColumn {
        id,
        name: name.into(),
        ty: ColumnType::Vector(VectorType {
            element,
            dimension: 8,
            cosine,
        }),
        nullable: true,
        default: None,
        collation: None,
    };
    schema
        .columns
        .push(vector(13, "v", VectorElement::F32, false));
    schema
        .columns
        .push(vector(14, "u", VectorElement::F32, true));
    schema
        .columns
        .push(vector(15, "bits", VectorElement::Bit, false));
    let index = |id: u64, name: &str, column: u64, column_name: &str, metric| SchemaVectorIndex {
        id,
        name: name.into(),
        column: SchemaIndexColumn {
            id: column,
            name: column_name.into(),
        },
        metric,
    };
    schema.vector_indexes = vec![
        index(40, "a_near", 13, "v", VectorMetric::L2),
        index(41, "b_dot", 13, "v", VectorMetric::Dot),
        index(42, "c_cos", 14, "u", VectorMetric::Cosine),
    ];
    let roots = (0..3)
        .map(|i| VectorRoots {
            instance: i,
            pending: 50 + i,
            pending_count: 7 * i,
            data: 60 + i,
        })
        .collect();
    (schema, roots)
}

/// VI1, VI14: the vector indexes, their identities and their roots decode as they were encoded, and the encoding has
/// the length that the size check counts.
#[test]
fn vector_indexes_decode_as_they_were_encoded() {
    let (schema, roots) = with_vector_indexes();
    let bytes = schema.encode(5, &[30, 31], &roots, TableStats::default());
    assert_eq!(bytes.len(), schema.stored_len());
    assert_eq!(
        TableSchema::decode(1, &bytes),
        Some((schema, 5, vec![30, 31], roots, TableStats::default()))
    );
}

/// G6 (VI1, VI2): a vector index that Krummi would never write is damage of the catalog page.
#[test]
fn a_decoded_vector_index_that_breaks_its_rules_is_damage() {
    type Break = fn(&mut TableSchema);
    let broken: [(&str, Break); 12] = [
        ("names out of order", |s| s.vector_indexes.swap(0, 1)),
        ("repeated name", |s| {
            s.vector_indexes[1].name = "a_near".into()
        }),
        ("a secondary index's name", |s| {
            s.vector_indexes[0].name = "by_n".into()
        }),
        ("repeated identity", |s| s.vector_indexes[1].id = 40),
        ("a secondary index's identity", |s| {
            s.vector_indexes[0].id = 20
        }),
        ("same column and metric", |s| {
            s.vector_indexes[1].metric = VectorMetric::L2
        }),
        ("Hamming", |s| {
            s.vector_indexes[0].metric = VectorMetric::Hamming
        }),
        ("a metric the column does not admit", |s| {
            s.vector_indexes[2].metric = VectorMetric::L2
        }),
        ("a column that is not a vector", |s| {
            s.vector_indexes[0].column.id = 12
        }),
        ("a bit column", |s| s.vector_indexes[0].column.id = 15),
        ("a missing column", |s| s.vector_indexes[0].column.id = 99),
        ("an empty name", |s| {
            s.vector_indexes[0].name = String::new()
        }),
    ];
    for (label, break_it) in broken {
        let (mut schema, roots) = with_vector_indexes();
        break_it(&mut schema);
        let bytes = schema.encode(5, &[30, 31], &roots, TableStats::default());
        assert_eq!(TableSchema::decode(1, &bytes), None, "{label}");
    }
    // More than 64 indexes of both kinds together.
    let (mut schema, mut roots) = with_vector_indexes();
    let mut columns = 100;
    while schema.index_count() <= MAX_INDEXES {
        let name = format!("z{columns}");
        schema.columns.push(SchemaColumn {
            name: name.clone(),
            id: columns,
            ..schema.columns[3].clone()
        });
        schema.vector_indexes.push(SchemaVectorIndex {
            id: 1000 + columns,
            name: name.clone(),
            column: SchemaIndexColumn { id: columns, name },
            metric: VectorMetric::L2,
        });
        roots.push(roots[0]);
        columns += 1;
    }
    let bytes = schema.encode(5, &[30, 31], &roots, TableStats::default());
    assert_eq!(TableSchema::decode(1, &bytes), None, "65 indexes");
    schema.vector_indexes.pop();
    roots.pop();
    let bytes = schema.encode(5, &[30, 31], &roots, TableStats::default());
    assert!(TableSchema::decode(1, &bytes).is_some(), "64 indexes");
}

/// VI10, IX6: renaming a column renames it in its vector indexes; dropping it fails naming the first index, secondary
/// or vector, in the order of the names; the stored identities include the vector indexes'.
#[test]
fn schema_changes_and_identities_with_vector_indexes() {
    let (schema, roots) = with_vector_indexes();
    let next = schema
        .plan(&Change::Rename { from: "v", to: "w" })
        .unwrap()
        .unwrap()
        .identify(7, None);
    let names: Vec<&str> = next
        .vector_indexes()
        .iter()
        .map(|i| i.column.name.as_str())
        .collect();
    assert_eq!(names, ["w", "w", "u"]);
    let error = schema.plan(&Change::Drop("v")).err().unwrap();
    assert_eq!(
        (error.rule, error.index),
        (SchemaRule::DropKeyColumn, Some("a_near".into()))
    );
    let error = schema.plan(&Change::Drop("u")).err().unwrap();
    assert_eq!(error.index, Some("c_cos".into()));
    assert!(schema.plan(&Change::Drop("bits")).unwrap().is_some());
    let bytes = schema.encode(5, &[30, 31], &roots, TableStats::default());
    let mut walked = Vec::new();
    assert_eq!(stored_identities(&bytes, |id| walked.push(id)), Some(5));
    let mut expected: Vec<u64> = schema.identities().collect();
    walked.sort_unstable();
    expected.sort_unstable();
    assert_eq!(walked, expected);
    assert!(walked.contains(&40) && walked.contains(&42));
    for len in 0..bytes.len() {
        assert_eq!(stored_identities(&bytes[..len], |_| {}), None, "{len}");
    }
}

/// [`with_indexes`] with a JSON column `doc` and two multi-entry indexes over it (TJ16): `z_multi`, on `n` descending
/// with its nulls last, including `doc`, with a path of names and positions up to the greatest and a property of each
/// read, the longest path among them; and `zz_multi0`, with no ordinary column, no path and one property.
fn with_multi_entry_indexes() -> TableSchema {
    let mut schema = with_indexes();
    schema.columns.push(SchemaColumn {
        id: 13,
        name: "doc".into(),
        ty: ColumnType::Json,
        nullable: true,
        default: None,
        collation: None,
    });
    let name = |text: &str| JsonStep::Name(text.to_owned());
    let key = |elem: Vec<JsonStep>, read, direction, nulls| ElementKey {
        elem,
        read,
        direction,
        nulls,
    };
    let (up, down) = (Direction::Ascending, Direction::Descending);
    let (first, last) = (Nulls::First, Nulls::Last);
    schema.indexes.push(SchemaIndex {
        id: 22,
        name: "z_multi".into(),
        unique: false,
        key: vec![SchemaIndexKey {
            id: 12,
            name: "n".into(),
            direction: down,
            nulls: last,
        }],
        included: vec![SchemaIndexColumn {
            id: 13,
            name: "doc".into(),
        }],
        elements: Some(SchemaElements {
            id: 13,
            name: "doc".into(),
            path: vec![
                name("a\u{e9}\u{1F600}"),
                JsonStep::Position(u32::MAX),
                JsonStep::Position(0),
            ],
            keys: vec![
                key(Vec::new(), JsonRead::String(Collation::CiAi), down, last),
                key(
                    vec![name("")],
                    JsonRead::Decimal {
                        precision: 38,
                        scale: 5,
                    },
                    up,
                    first,
                ),
                key(
                    vec![JsonStep::Position(7); MAX_PATH_STEPS],
                    JsonRead::Timestamp,
                    up,
                    last,
                ),
                key(vec![name("x")], JsonRead::U64, down, first),
                key(vec![name("x")], JsonRead::F64, down, first),
                key(vec![name("x")], JsonRead::Date, down, first),
                key(vec![name("x")], JsonRead::Bool, down, first),
                key(
                    vec![name("x")],
                    JsonRead::String(Collation::Binary),
                    up,
                    first,
                ),
                key(vec![name("x")], JsonRead::String(Collation::Ci), up, first),
            ],
        }),
    });
    schema.indexes.push(SchemaIndex {
        id: 23,
        name: "zz_multi0".into(),
        unique: false,
        key: Vec::new(),
        included: Vec::new(),
        elements: Some(SchemaElements {
            id: 13,
            name: "doc".into(),
            path: Vec::new(),
            keys: vec![key(Vec::new(), JsonRead::I64, up, first)],
        }),
    });
    schema
}

/// IX14, G6 (TJ16): the definition of a multi-entry index decodes as it was encoded, with the length that the size
/// check counts; one that Krummi would never write is damage of the catalog page, through the model or through its
/// bytes; and no change of one byte, nor a cut, makes the decoding panic.
#[test]
fn a_multi_entry_index_decodes_as_it_was_encoded_and_its_damage_is_detected() {
    let schema = with_multi_entry_indexes();
    let roots = [30, 31, 32, 33];
    let good = schema.encode(5, &roots, &[], TableStats::default());
    assert_eq!(good.len(), schema.stored_len());
    assert_eq!(
        TableSchema::decode(1, &good),
        Some((
            schema.clone(),
            5,
            roots.to_vec(),
            vec![],
            TableStats::default()
        ))
    );
    type Break = fn(&mut TableSchema);
    let broken: [(&str, Break); 8] = [
        ("elements of a column that is not JSON", |s| {
            s.indexes[2].elements.as_mut().unwrap().id = 11
        }),
        ("elements of a missing column", |s| {
            s.indexes[2].elements.as_mut().unwrap().id = 99
        }),
        ("no properties", |s| {
            s.indexes[2].elements.as_mut().unwrap().keys.clear()
        }),
        ("unique", |s| s.indexes[2].unique = true),
        ("33 properties", |s| {
            let e = s.indexes[3].elements.as_mut().unwrap();
            e.keys = vec![e.keys[0].clone(); 33];
        }),
        ("33 key columns with the ordinary one", |s| {
            let e = s.indexes[2].elements.as_mut().unwrap();
            e.keys = vec![e.keys[0].clone(); 32];
        }),
        ("a decimal precision over its limit", |s| {
            s.indexes[2].elements.as_mut().unwrap().keys[1].read = JsonRead::Decimal {
                precision: 40,
                scale: 5,
            }
        }),
        ("a decimal scale over its precision", |s| {
            s.indexes[2].elements.as_mut().unwrap().keys[1].read = JsonRead::Decimal {
                precision: 5,
                scale: 6,
            }
        }),
    ];
    for (label, break_it) in broken {
        let mut broken = with_multi_entry_indexes();
        break_it(&mut broken);
        let bytes = broken.encode(5, &roots, &[], TableStats::default());
        assert_eq!(TableSchema::decode(1, &bytes), None, "{label}");
    }
    for at in 0..good.len() {
        for flip in [1u8, 0x80, 0xff] {
            let mut bytes = good.clone();
            bytes[at] ^= flip;
            let _ = TableSchema::decode(1, &bytes);
        }
    }
    for cut in 0..good.len() {
        assert_eq!(TableSchema::decode(1, &good[..cut]), None, "{cut}");
    }
    // The flags of `zz_multi0`, after its name and the root of its tree: 2 is a multi-entry index; unique, none and
    // unknown flags are damage.
    let name = b"zz_multi0";
    let flags = good.windows(name.len()).position(|w| w == name).unwrap() + name.len() + 8;
    assert_eq!(good[flags], 2);
    for bad in [0u8, 1, 3, 4, 6, 0x82] {
        let mut bytes = good.clone();
        bytes[flags] = bad;
        assert_eq!(TableSchema::decode(1, &bytes), None, "flags {bad}");
    }
    // The elements of `zz_multi0`, the end of the indexes part: the column's identity, no path, one property with no
    // steps, its type (`i64`), its collation and its flags.
    let blob = [&13u64.to_le_bytes()[..], &[0, 1, 0, 4, 0, 0]].concat();
    let at = good.windows(blob.len()).position(|w| w == blob).unwrap();
    for (label, offset, byte, damage) in [
        ("an unknown collation", 12, 3u8, true),
        ("a ci collation of an i64", 12, 1, true),
        ("a ci_ai collation of an i64", 12, 2, true),
        ("unknown key flags", 13, 4, true),
        ("descending with nulls last", 13, 3, false),
        ("no properties", 9, 0, true),
        ("a path of 129 steps", 8, 129, true),
        ("an f32, not a read", 11, 9, true),
        ("a json, not a read", 11, 21, true),
    ] {
        let mut bytes = good.clone();
        bytes[at + offset] = byte;
        assert_eq!(TableSchema::decode(1, &bytes).is_none(), damage, "{label}");
    }
}
