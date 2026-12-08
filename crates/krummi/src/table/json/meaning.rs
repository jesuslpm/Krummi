//! The equality of JSON values by their meaning (TJ9 of the text and JSON conditions PRD): two values are equal when
//! they are of the same class and two objects have the same property names with equal values in any order, two arrays
//! equal elements in the same order, two numbers the same exact value, two strings the same characters after decoding
//! their escapes, and two booleans the same. It is not the equality of their stored representations (JS5).
//!
//! Each value has one canonical form, a byte string that is the same for two values exactly when they are equal by
//! meaning; comparing those forms by their bytes is a total order consistent with that equality, which sorts and
//! searches the lists of `in`.

use std::cmp::Ordering;

use super::nav::{JsonKind, JsonValue};
use super::number;

/// The canonical form of `value`: a class mark and then, for a number, its exact value; for a string, its decoded
/// length and characters; for an array, its elements; and for an object, its properties sorted by their decoded names'
/// bytes, each a name and a value. Every part is delimited, so the form of a container is that of its parts in order.
pub(crate) fn canonical(value: JsonValue<'_>) -> Vec<u8> {
    let mut out = Vec::with_capacity(value.text().len());
    write(value, &mut out);
    out
}

/// Compares two values by their meaning: `Equal` exactly when they are equal by TJ9.
pub(crate) fn compare(a: JsonValue<'_>, b: JsonValue<'_>) -> Ordering {
    if a.text() == b.text() {
        return Ordering::Equal;
    }
    canonical(a).cmp(&canonical(b))
}

fn text(t: &str, out: &mut Vec<u8>) {
    out.extend_from_slice(t.len().to_string().as_bytes());
    out.push(b':');
    out.extend_from_slice(t.as_bytes());
}

fn write(value: JsonValue<'_>, out: &mut Vec<u8>) {
    match value.kind() {
        JsonKind::Null => out.push(b'n'),
        JsonKind::Bool => out.push(if value.as_bool() == Some(true) {
            b't'
        } else {
            b'f'
        }),
        JsonKind::Number => {
            out.push(b'#');
            let exact = number::canonical(value.text());
            out.extend_from_slice(exact.as_deref().unwrap_or(value.text()).as_bytes());
            out.push(b';');
        }
        JsonKind::String => {
            out.push(b's');
            text(&value.as_text().unwrap_or_default(), out);
        }
        JsonKind::Array => {
            out.push(b'[');
            for element in value.elements().into_iter().flatten() {
                write(element, out);
            }
            out.push(b']');
        }
        JsonKind::Object => {
            let mut members: Vec<_> = value.members().into_iter().flatten().collect();
            members.sort_by(|(a, _), (b, _)| a.as_bytes().cmp(b.as_bytes()));
            out.push(b'{');
            for (name, value) in members {
                text(&name, out);
                write(value, out);
            }
            out.push(b'}');
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use super::compare;
    use crate::table::json::{JsonValue, normalize};

    fn same(a: &str, b: &str) -> bool {
        let (a, b) = (
            normalize(a.as_bytes()).expect("JSON"),
            normalize(b.as_bytes()).expect("JSON"),
        );
        compare(JsonValue::new(&a), JsonValue::new(&b)) == Ordering::Equal
    }

    #[test]
    fn values_equal_by_meaning_and_not_by_text() {
        assert!(same(r#"{"a":1,"b":2}"#, r#"{"b":2,"a":1.0}"#));
        for (a, b) in [
            ("1", "1.0"),
            ("1", "1e0"),
            ("1", "10e-1"),
            ("-0", "0"),
            ("0.0e9", "0"),
        ] {
            assert!(same(a, b), "{a} = {b}");
        }
        assert!(same(r#""Ab""#, r#""Ab""#));
        assert!(same(
            r#"{"a":[1,{"x":true}]}"#,
            r#"{"a":[1.00,{"x":true}]}"#
        ));
        assert!(same("12.5e-3", "0.0125"));
        assert!(same(
            "1e123456789012345678901234567890123456789",
            "10e123456789012345678901234567890123456788"
        ));
    }

    /// Numbers whose exponents of more than 36 digits are equal only after a carry or a borrow across their last 36
    /// digits, and their neighbors, which are not.
    #[test]
    fn huge_exponents_are_equal_through_a_carry_or_a_borrow() {
        let (nines, zeros) = ("9".repeat(36), "0".repeat(36));
        for (a, b) in [
            (format!("10e1{nines}"), format!("1e2{zeros}")),
            (format!("10e9{nines}"), format!("1e10{zeros}")),
            (format!("0.1e1{zeros}"), format!("1e{nines}")),
            (format!("10e-1{zeros}"), format!("1e-{nines}")),
            (format!("0.1e-9{nines}"), format!("1e-10{zeros}")),
        ] {
            assert!(same(&a, &b), "{a} = {b}");
        }
        for (a, b) in [
            (format!("10e1{nines}"), format!("1e1{nines}")),
            (format!("10e1{nines}"), format!("1e3{zeros}")),
            (format!("0.1e1{zeros}"), format!("1e1{zeros}")),
            (format!("10e-1{zeros}"), format!("1e-1{zeros}")),
        ] {
            assert!(!same(&a, &b), "{a} != {b}");
        }
    }

    #[test]
    fn values_that_differ_in_meaning() {
        for (a, b) in [
            ("[1,2]", "[2,1]"),
            (r#""1""#, "1"),
            ("true", "1"),
            ("null", "false"),
            (r#"{"a":1}"#, r#"{"a":1,"b":1}"#),
            (r#""ab""#, r#""AB""#),
            (
                "1e123456789012345678901234567890123456789",
                "1e123456789012345678901234567890123456788",
            ),
            ("100", "1"),
            ("-1", "1"),
            ("[[]]", "[]"),
        ] {
            assert!(!same(a, b), "{a} != {b}");
        }
    }
}
