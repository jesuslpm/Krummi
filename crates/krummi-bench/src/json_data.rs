//! The JSON documents of the benchmark: the generator of the JS13 measurement of `docs/prd/krummi/tables/tables-json.prd.md`
//! (the example `json_measure`), and the table of the JSON path loads W36 and W37 that uses it (TJ20 of
//! `docs/prd/krummi/queries/queries-text-json.prd.md`).
//!
//! A JS13 document of about `target` bytes, in normalized text (JS4), is an order: a first root property, `status`,
//! `created`, a `customer` object, a large `lines` array of objects `{"sku","qty","price"}`, `total` and a last root
//! property. JS13 measured classes of 200 bytes, 4 KB (class M) and 64 KB, with `id` first and `note` last.
//!
//! The table of W36 and W37 holds the rows of the load (1,000,000, or 10,000 in the reduced run) of class M: row `k` has
//! the key `k` (`u64`) and
//! a document whose first property is `a` and last `z`, both integers from 0 to 99: `a = k mod 100` and
//! `z = ⌊k / 100⌋ mod 100`, so with a multiple of 10,000 rows each value is in exactly 1 % of them. The documents come,
//! in key order, from one [`Rng`] with the seed [`PATH_SEED`]. W36 filters by `a` and W37 by `z`, both equal to
//! [`PATH_VALUE`]; the checksum of a result is the wrapping sum of its keys.

use crate::data::{Digest, splitmix};

/// SplitMix64 as a sequence, the generator of the table tests and of JS13.
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        // `splitmix` adds the golden gamma itself, so the state advances by it.
        let value = splitmix(self.0);
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        value
    }

    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
}

/// A document of about `target` bytes in normalized text with the root properties `first` (name and value as JSON
/// text), `status`, `created`, `customer`, `lines`, `total` and `last`.
pub fn document(first: (&str, &str), last: (&str, &str), target: usize, rng: &mut Rng) -> String {
    let mut text = format!(
        r#"{{"{}":{},"status":"open","created":"2026-11-21T10:23:00Z","customer":{{"name":"Customer {}","city":"Las Palmas"}},"lines":["#,
        first.0,
        first.1,
        rng.below(100_000)
    );
    let tail = format!(
        r#"],"total":{}.{:02},"{}":{}"#,
        rng.below(10_000),
        rng.below(100),
        last.0,
        last.1
    );
    let mut first_line = true;
    while text.len() + tail.len() + 1 < target {
        if !first_line {
            text.push(',');
        }
        first_line = false;
        text.push_str(&format!(
            r#"{{"sku":"SKU-{:06}","qty":{},"price":{}.{:02}}}"#,
            rng.below(1_000_000),
            1 + rng.below(20),
            rng.below(500),
            rng.below(100)
        ));
    }
    text.push_str(&tail);
    text.push('}');
    text
}

/// The size of the documents of class M (JS13), those of W36 and W37.
pub const CLASS_M: usize = 4_096;

/// The seed of the documents of W36 and W37.
pub const PATH_SEED: u64 = 0x4B52_554D_4D49_0024;

/// The value W36 and W37 look for in `a` and in `z`.
pub const PATH_VALUE: i64 = 42;

/// The root property a JSON path load reads: `a`, the first, in W36 (`number` 36), and `z`, the last, in W37.
pub fn property(number: u64) -> &'static str {
    match number {
        36 => "a",
        37 => "z",
        _ => panic!("W{number} is not a JSON path load"),
    }
}

/// The value of property `name` (`a` or `z`) in row `k`.
pub fn value(name: &str, k: u64) -> i64 {
    let v = match name {
        "a" => k % 100,
        "z" => k / 100 % 100,
        _ => panic!("no property {name}"),
    };
    v as i64
}

/// The documents of the table of W36 and W37, row by row in key order: `(k, document)` for `k` in `0..rows`.
pub fn path_documents(rows: u64) -> impl Iterator<Item = (u64, String)> {
    let mut rng = Rng(PATH_SEED);
    (0..rows).map(move |k| {
        let a = value("a", k).to_string();
        let z = value("z", k).to_string();
        (k, document(("a", &a), ("z", &z), CLASS_M, &mut rng))
    })
}

/// The number of rows of `rows` whose property `name` holds [`PATH_VALUE`], and the wrapping sum of their keys.
pub fn expected_keys(name: &str, rows: u64) -> (u64, u64) {
    (0..rows)
        .filter(|&k| value(name, k) == PATH_VALUE)
        .fold((0, 0), |(count, sum), k| (count + 1, sum.wrapping_add(k)))
}

/// The digest of the data of the JSON path load `number` with `rows` rows (AC-K7): the rows, the size and seed of the
/// documents, the property, the value and the expected result.
pub fn digest(number: u64, rows: u64) -> Digest {
    let name = property(number);
    let (count, sum) = expected_keys(name, rows);
    let mut digest = Digest::default();
    for item in [
        rows,
        CLASS_M as u64,
        PATH_SEED,
        PATH_VALUE as u64,
        count,
        sum,
    ] {
        digest.feed_u64(item);
    }
    digest.feed(name.as_bytes());
    digest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rng_is_the_splitmix_sequence_of_js13() {
        // The first value of SplitMix64 seeded with 0 (Vigna's reference).
        assert_eq!(Rng(0).next_u64(), 0xE220_A839_7B1D_CDAF);
    }

    // TJ20: class M documents with `a` first and `z` last, each value in 1 % of the rows.
    #[test]
    fn path_documents_have_a_first_and_z_last() {
        let docs: Vec<(u64, String)> = path_documents(10_000).collect();
        for (k, doc) in [&docs[0], &docs[4_242], &docs[9_999]] {
            assert!(
                doc.starts_with(&format!(r#"{{"a":{},"status":"#, k % 100)),
                "{doc}"
            );
            assert!(
                doc.ends_with(&format!(r#","z":{}}}"#, k / 100 % 100)),
                "{doc}"
            );
            // About 4 KiB: the last line may pass the target by less than one line.
            assert!(doc.len().abs_diff(CLASS_M) < 64, "{}", doc.len());
        }
        for name in ["a", "z"] {
            let (count, sum) = expected_keys(name, 10_000);
            assert_eq!(count, 100, "{name}");
            let keys = (0..10_000u64).filter(|&k| value(name, k) == 42);
            assert_eq!(sum, keys.sum::<u64>(), "{name}");
        }
        assert_eq!(expected_keys("a", 1_000_000).0, 10_000);
        assert_eq!(expected_keys("z", 1_000_000).0, 10_000);
        assert_ne!(digest(36, 10_000).value(), digest(37, 10_000).value());
    }
}
