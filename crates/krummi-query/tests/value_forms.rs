//! AC-CU2 and AC-CS12 (CU6 and the table of value forms of the single-table queries PRD): each example of the table is
//! accepted with its value or fails; the limits of E8 and one past them; and the values Krummi writes read back to the
//! same value and are written again with the same bytes, for every `f32` (with `--ignored`) and for random `f64`s.

use std::borrow::Cow;

use krummi::ErrorKind;
use krummi::ids::{Ulid, Uuid};
use krummi::query::ScalarType as T;
use krummi::table::value::{
    DATE_MAX, DATE_MIN, DURATION_MAX, Decimal, TIME_MAX, TIMESTAMP_MAX, TIMESTAMP_MIN, Value,
};
use krummi_query::{read_value, value_text};

fn read(ty: T, json: &str) -> Option<Value<'static>> {
    read_value(ty, json)
}

/// `json` reads as `value`, and Krummi writes `value` as `written`.
fn accepts(ty: T, json: &str, value: Value<'static>, written: &str) {
    // Compared by Krummi's form, so that NaN equals NaN.
    let form = |v: Option<Value<'static>>| v.map(|v| value_text(&v));
    assert_eq!(
        form(read(ty, json)),
        Some(value_text(&value)),
        "{ty}: {json}"
    );
    assert_eq!(value_text(&value), written, "{ty}: {json}");
    assert_eq!(
        form(read(ty, written)),
        Some(written.to_owned()),
        "{ty}: {written}"
    );
}

fn rejects(ty: T, json: &str) {
    assert_eq!(read(ty, json), None, "{ty}: {json}");
}

fn text(s: &str) -> Value<'static> {
    Value::String(Cow::Owned(s.to_owned()))
}

#[test]
fn ac_cu2_booleans_and_integers() {
    accepts(T::Bool, "true", Value::Bool(true), "true");
    accepts(T::Bool, "false", Value::Bool(false), "false");
    for bad in ["0", r#""true""#] {
        rejects(T::Bool, bad);
    }
    accepts(T::I8, "-128", Value::I8(-128), "-128");
    accepts(T::I32, "2147483647", Value::I32(i32::MAX), "2147483647");
    accepts(T::U32, "4294967295", Value::U32(u32::MAX), "4294967295");
    for bad in ["1.0", "1e2", "-0", "128", r#""1""#] {
        rejects(T::I8, bad);
    }
    rejects(T::U8, "-1");
    rejects(T::U32, "4294967296");
    accepts(
        T::I64,
        r#""-9223372036854775808""#,
        Value::I64(i64::MIN),
        r#""-9223372036854775808""#,
    );
    accepts(
        T::U64,
        r#""18446744073709551615""#,
        Value::U64(u64::MAX),
        r#""18446744073709551615""#,
    );
    for bad in [
        "1",
        r#""+1""#,
        r#""007""#,
        r#""-0""#,
        r#""18446744073709551616""#,
        r#""""#,
        r#""1 ""#,
    ] {
        rejects(T::U64, bad);
    }
    rejects(T::I64, r#""9223372036854775808""#);
}

#[test]
fn ac_cu2_floats() {
    accepts(T::F64, "1.5", Value::F64(1.5), "1.5");
    accepts(T::F64, "1", Value::F64(1.0), "1.0");
    accepts(T::F64, "1e0", Value::F64(1.0), "1.0");
    accepts(T::F64, r#""NaN""#, Value::F64(f64::NAN), r#""NaN""#);
    accepts(
        T::F64,
        r#""Infinity""#,
        Value::F64(f64::INFINITY),
        r#""Infinity""#,
    );
    accepts(
        T::F64,
        r#""-Infinity""#,
        Value::F64(f64::NEG_INFINITY),
        r#""-Infinity""#,
    );
    // -0 is accepted and becomes +0.
    assert_eq!(
        read(T::F64, "-0").map(|v| value_text(&v)),
        Some("0.0".into())
    );
    // Subnormals are kept; below half of the smallest one is zero, its half too.
    accepts(T::F32, "1e-45", Value::F32(f32::from_bits(1)), "1e-45");
    assert_eq!(read(T::F32, "8e-46"), Some(Value::F32(f32::from_bits(1))));
    assert_eq!(
        read(T::F32, "7e-46").map(|v| value_text(&v)),
        Some("0.0".into())
    );
    // Half of the smallest subnormal exactly, 2^-150, is a tie that rounds to the even zero.
    assert_eq!(
        read(T::F32, "7.00649232162408535461864791644958065640130970938257885878534141944895541342930300743319094181060791015625e-46")
            .map(|v| value_text(&v)),
        Some("0.0".into())
    );
    accepts(T::F64, "5e-324", Value::F64(f64::from_bits(1)), "5e-324");
    // Correctly rounded as an f32, not through an f64: 1.00000005960464477539062500001 rounds up, ...
    assert_eq!(
        read(T::F32, "1.00000005960464477539062500001"),
        Some(Value::F32(f32::from_bits(0x3F80_0001)))
    );
    // ... the tie itself to the even one.
    assert_eq!(
        read(T::F32, "1.000000059604644775390625"),
        Some(Value::F32(1.0))
    );
    for bad in [r#""nan""#, r#""1.5""#, "1e400", "3.5e38"] {
        rejects(T::F32, bad);
    }
    rejects(T::F64, "1e400");
    accepts(
        T::F32,
        "3.4028235e38",
        Value::F32(f32::MAX),
        "3.4028235e+38",
    );
}

#[test]
fn ac_cu2_decimals_texts_and_bytes() {
    let dec = |m: i128, s: u8| {
        Value::Decimal(Decimal {
            mantissa: m,
            scale: s,
        })
    };
    let d2 = T::Decimal {
        precision: 5,
        scale: 2,
    };
    accepts(d2, r#""123.45""#, dec(12_345, 2), r#""123.45""#);
    accepts(d2, r#""0.05""#, dec(5, 2), r#""0.05""#);
    accepts(d2, r#""-0.05""#, dec(-5, 2), r#""-0.05""#);
    accepts(d2, r#""0.00""#, dec(0, 2), r#""0.00""#);
    for bad in [
        r#""1234.5""#,
        r#""1.2e3""#,
        r#""-0.00""#,
        r#""1234.56""#,
        r#""+1.00""#,
        r#""01.00""#,
        r#"".50""#,
        "1.25",
    ] {
        rejects(d2, bad);
    }
    let d0 = T::Decimal {
        precision: 3,
        scale: 0,
    };
    accepts(d0, r#""999""#, dec(999, 0), r#""999""#);
    rejects(d0, r#""1000""#);
    rejects(d0, r#""1.""#);
    accepts(
        T::String,
        r#""a\"\\\né""#,
        text("a\"\\\né"),
        r#""a\"\\\né""#,
    );
    accepts(T::String, r#""\u0001""#, text("\u{1}"), r#""\u0001""#);
    accepts(
        T::Bytes,
        r#""AQI=""#,
        Value::Bytes(Cow::Owned(vec![1, 2])),
        r#""AQI=""#,
    );
    accepts(T::Bytes, r#""""#, Value::Bytes(Cow::Owned(vec![])), r#""""#);
    for bad in [r#""AQI""#, r#""AQJ=""#, r#""AQ-=""#, r#""AQ I=""#] {
        rejects(T::Bytes, bad);
    }
}

#[test]
fn ac_cu2_temporal_values_at_the_limits_of_e8() {
    accepts(
        T::Date,
        r#""2026-11-10""#,
        Value::Date(20_767),
        r#""2026-11-10""#,
    );
    accepts(
        T::Date,
        r#""0001-01-01""#,
        Value::Date(DATE_MIN),
        r#""0001-01-01""#,
    );
    accepts(
        T::Date,
        r#""9999-12-31""#,
        Value::Date(DATE_MAX),
        r#""9999-12-31""#,
    );
    for bad in [
        r#""2026-1-1""#,
        r#""+2026-11-10""#,
        r#""0000-12-31""#,
        r#""2026-02-29""#,
        r#""2026-13-01""#,
    ] {
        rejects(T::Date, bad);
    }
    accepts(
        T::Time,
        r#""13:45:07.123456""#,
        Value::Time(49_507_123_456),
        r#""13:45:07.123456""#,
    );
    accepts(
        T::Time,
        r#""23:59:59.999999""#,
        Value::Time(TIME_MAX),
        r#""23:59:59.999999""#,
    );
    for bad in [
        r#""13:45:07""#,
        r#""13:45:07.12345""#,
        r#""13:45:07.1234567""#,
        r#""13:45:60.000000""#,
        r#""24:00:00.000000""#,
    ] {
        rejects(T::Time, bad);
    }
    accepts(
        T::Timestamp,
        r#""0001-01-01T00:00:00.000000Z""#,
        Value::Timestamp(TIMESTAMP_MIN),
        r#""0001-01-01T00:00:00.000000Z""#,
    );
    accepts(
        T::Timestamp,
        r#""9999-12-31T23:59:59.999999Z""#,
        Value::Timestamp(TIMESTAMP_MAX),
        r#""9999-12-31T23:59:59.999999Z""#,
    );
    for bad in [
        r#""2026-11-10T13:45:07.123456+01:00""#,
        r#""2026-11-10t13:45:07.123456z""#,
        r#""2026-11-10T13:45:07.123Z""#,
        r#""2026-11-10 13:45:07.123456Z""#,
    ] {
        rejects(T::Timestamp, bad);
    }
    let max = DURATION_MAX.to_string();
    accepts(
        T::Duration,
        &format!("\"{max}\""),
        Value::Duration(DURATION_MAX),
        &format!("\"{max}\""),
    );
    accepts(
        T::Duration,
        &format!("\"-{max}\""),
        Value::Duration(-DURATION_MAX),
        &format!("\"-{max}\""),
    );
    rejects(T::Duration, &format!("\"{}\"", DURATION_MAX + 1));
    rejects(T::Duration, r#""PT1M30S""#);
}

#[test]
fn ac_cu2_identifiers_lists_and_nulls() {
    let u = "0192f1a2-3b4c-7d5e-8f60-718293a4b5c6";
    accepts(
        T::Uuid,
        &format!("\"{u}\""),
        Value::Uuid(u.parse::<Uuid>().unwrap()),
        &format!("\"{u}\""),
    );
    for bad in [u.to_uppercase(), format!("{{{u}}}"), u.replace('-', "")] {
        rejects(T::Uuid, &format!("\"{bad}\""));
    }
    let l = "01JD3V7Z5K6M8N9P0Q1R2S3T4V";
    accepts(
        T::Ulid,
        &format!("\"{l}\""),
        Value::Ulid(l.parse::<Ulid>().unwrap()),
        &format!("\"{l}\""),
    );
    for bad in [
        l.to_lowercase(),
        l.replace('J', "I"),
        l.replace('J', "L"),
        l.replace('J', "O"),
        l.replace('J', "U"),
        format!("8{}", &l[1..]),
    ] {
        rejects(T::Ulid, &format!("\"{bad}\""));
    }
    for ty in [T::Bool, T::I32, T::String, T::Date, T::Uuid] {
        assert_eq!(read(ty, "null"), Some(Value::Null));
    }
}

#[test]
fn ac_cu2_a_list_without_nulls_and_a_value_in_another_form_fail_at_their_arg() {
    let store = krummi::Store::open_temporary(&krummi::StoreOptions::default()).unwrap();
    let mut write = store.write().unwrap();
    let schema = krummi::Schema::new(
        vec![krummi::Column::new("id", krummi::table::value::ColumnType::I64).not_null()],
        &["id"],
    );
    write
        .open_table_with("t", krummi::TableMode::CreateNew(&schema))
        .unwrap();
    write.commit().unwrap();
    let read_tx = store.read().unwrap();
    let doc = |args: &str| {
        format!(
            r#"{{"krummi":"execution/1","statement":{{"krummi":"query/1","table":"t","params":[{{"type":"i32"}},{{"type":"list","element":{{"type":"i64"}}}}],"root":{{"op":"filter","predicate":{{"op":"and","args":[{{"op":"eq","col":"id","value":{{"param":0}}}},{{"op":"in","col":"id","values":{{"param":1}}}}]}},"input":{{"op":"scan"}}}}}},"args":{args}}}"#
        )
    };
    for (args, at) in [
        (r#"[1,["2",null]]"#, "/args/1"),
        (r#"[1,[["2"]]]"#, "/args/1"),
        (r#"["1",["2"]]"#, "/args/0"),
        (r#"[1.5,["2"]]"#, "/args/0"),
    ] {
        let error = krummi_query::execute(&read_tx, doc(args), &Default::default())
            .err()
            .unwrap();
        assert_eq!(error.kind(), ErrorKind::InvalidValue, "{args}");
        assert_eq!(error.query().unwrap().path.as_deref(), Some(at), "{args}");
    }
    assert!(krummi_query::execute(&read_tx, doc(r#"[1,null]"#), &Default::default()).is_ok());
}

/// A small deterministic generator (splitmix64).
fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The value read back from what Krummi writes for the `f32` of `bits`: the same bits, `-0` as `+0` and NaN as the one.
fn f32_round_trips(bits: u32) {
    let v = f32::from_bits(bits);
    let written = value_text(&Value::F32(v));
    let Some(Value::F32(back)) = read(T::F32, &written) else {
        panic!("{written}");
    };
    if v.is_nan() {
        assert!(back.is_nan());
    } else {
        assert_eq!(back.to_bits(), (v + 0.0).to_bits(), "{written}");
        assert_eq!(value_text(&Value::F32(back)), written);
    }
}

fn f64_round_trips(bits: u64) {
    let v = f64::from_bits(bits);
    let written = value_text(&Value::F64(v));
    let Some(Value::F64(back)) = read(T::F64, &written) else {
        panic!("{written}");
    };
    if v.is_nan() {
        assert!(back.is_nan());
    } else {
        assert_eq!(back.to_bits(), (v + 0.0).to_bits(), "{written}");
        assert_eq!(value_text(&Value::F64(back)), written);
    }
}

#[test]
fn ac_cs12_random_floats_written_by_krummi_read_back_the_same() {
    let mut state = 17;
    for _ in 0..200_000 {
        let r = splitmix(&mut state);
        f32_round_trips(r as u32);
        f64_round_trips(r);
    }
}

/// AC-CS12 in full: every `f32`. Run with `cargo test --release -p krummi-query --test value_forms -- --ignored`.
#[test]
#[ignore = "4,294,967,296 values: run in release"]
fn ac_cs12_every_f32_written_by_krummi_reads_back_the_same() {
    let threads: Vec<_> = (0..16u32)
        .map(|t| {
            std::thread::spawn(move || {
                let start = t << 28;
                for bits in start..=start | 0x0FFF_FFFF {
                    f32_round_trips(bits);
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
}

/// AC-CS12 in full: 10⁸ random `f64`. Run with `--release --ignored`.
#[test]
#[ignore = "100,000,000 values: run in release"]
fn ac_cs12_a_hundred_million_random_f64_written_by_krummi_read_back_the_same() {
    let threads: Vec<_> = (0..16u64)
        .map(|t| {
            std::thread::spawn(move || {
                let mut state = 17 + t;
                for _ in 0..100_000_000 / 16 {
                    f64_round_trips(splitmix(&mut state));
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
}

#[test]
fn read_value_reads_a_value_within_the_default_document_size_and_refuses_a_larger_one() {
    // A JSON string of `len` bytes, quotes included.
    let text = |len: usize| format!("\"{}\"", "a".repeat(len - 2));
    let limit = 1 << 20;
    assert!(read_value(T::String, &text(limit)).is_some());
    assert_eq!(read_value(T::String, &text(limit + 1)), None);
}
