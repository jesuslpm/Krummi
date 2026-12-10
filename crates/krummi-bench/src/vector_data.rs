//! The data of the nearest neighbour loads W38 and W39 (VQ16 of `docs/prd/krummi/queries/queries-vectors.prd.md`), which
//! the comparison with PostgreSQL and pgvector (the example `vector_queries` and `scripts/bench/pgvector_compare.py`)
//! uses too.
//!
//! The table holds the rows of the load (100,000, or 10,000 in the reduced run): row `k` has the key `k` (`u64`), the
//! category `k mod 10` (`u8`), so each of the [`CATEGORIES`] holds a tenth of the rows, and a vector of [`DIM`] `f32`
//! elements. The vectors come, in key order, from one [`Rng`] with the seed [`ROWS_SEED`], each element uniform in
//! `[-1, 1)`; the query vectors of the searches, likewise from [`QUERY_SEED`]. Search `i` of W38 filters by the
//! category `i mod 10`. The checksum of a result is the number of its rows, the wrapping sum of their keys and the
//! wrapping sum of the bits of their distances, which are the same bit for bit on every platform and with any plan
//! (VQ3), so a statement and its direct operation must give the same three numbers.

use crate::data::Digest;
use crate::json_data::Rng;

/// The dimension of the vectors (VQ16: `vector(f32, 128)`).
pub const DIM: usize = 128;

/// The values of the column `cat`, spread evenly over the rows (VQ16).
pub const CATEGORIES: u64 = 10;

/// The neighbours each search asks for (VQ16: `k` of 10).
pub const K: u64 = 10;

/// The seed of the vectors of the rows.
pub const ROWS_SEED: u64 = 0x4B52_554D_4D49_0038;

/// The seed of the query vectors.
pub const QUERY_SEED: u64 = 0x4B52_554D_4D49_0039;

/// The radius of the distance threshold of the pgvector comparison (VQ16): the rows whose `l2` distance to the query
/// vector is below it. With these vectors the distance between two of them is about 9.3 with a deviation of about 0.5,
/// so a radius of 7.8 keeps a moderate number of rows: about 0.08 % of them, some 80 of the 100,000 per search (the
/// test `the_threshold_radius_keeps_a_moderate_number_of_rows`).
pub const RADIUS: f64 = 7.8;

/// The bits of an element: an `f32` holds 24 of them exactly.
const ELEMENT_BITS: u32 = 24;

/// An element uniform in `[-1, 1)`: 24 random bits over 2^23, minus 1, every step exact in `f32`.
fn element(rng: &mut Rng) -> f32 {
    let bits = rng.next_u64() >> (u64::BITS - ELEMENT_BITS);
    bits as f32 / (1u32 << (ELEMENT_BITS - 1)) as f32 - 1.0
}

/// `count` vectors from `seed`, row after row, [`DIM`] elements each.
pub fn vectors(seed: u64, count: u64) -> Vec<f32> {
    let mut rng = Rng(seed);
    (0..count as usize * DIM)
        .map(|_| element(&mut rng))
        .collect()
}

/// The vectors of the `rows` rows of the table.
pub fn row_vectors(rows: u64) -> Vec<f32> {
    vectors(ROWS_SEED, rows)
}

/// The query vectors of `searches` searches.
pub fn query_vectors(searches: u64) -> Vec<f32> {
    vectors(QUERY_SEED, searches)
}

/// The category of row `k`.
pub fn category(k: u64) -> u8 {
    (k % CATEGORIES) as u8
}

/// The category search `i` of W38 filters by.
pub fn search_category(i: u64) -> u8 {
    (i % CATEGORIES) as u8
}

/// A vector as a column stores it: its elements in little-endian order.
pub fn vector_bytes(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// The digest of the data of the nearest neighbour load `number` with `rows` rows and `searches` searches (AC-K7): the
/// rows, the dimension, the categories, `k`, the seeds and the searches.
pub fn digest(number: u64, rows: u64, searches: u64) -> Digest {
    let mut digest = Digest::default();
    for item in [
        number, rows, DIM as u64, CATEGORIES, K, ROWS_SEED, QUERY_SEED, searches,
    ] {
        digest.feed_u64(item);
    }
    digest
}

#[cfg(test)]
mod tests {
    use super::*;

    // VQ16: seeded vectors in [-1, 1), the same on every call, and categories spread evenly.
    #[test]
    fn vectors_are_seeded_and_categories_even() {
        let rows = row_vectors(1_000);
        assert_eq!(rows.len(), 1_000 * DIM);
        assert_eq!(rows, row_vectors(1_000));
        assert_eq!(&row_vectors(2_000)[..rows.len()], rows.as_slice());
        assert!(rows.iter().all(|x| (-1.0..1.0).contains(x)));
        // Uniform: the mean is near 0 and both halves are used.
        let mean = rows.iter().map(|&x| f64::from(x)).sum::<f64>() / rows.len() as f64;
        assert!(mean.abs() < 0.01, "{mean}");
        assert_ne!(query_vectors(10), row_vectors(10));
        let mut counts = [0u64; CATEGORIES as usize];
        for k in 0..10_000 {
            counts[category(k) as usize] += 1;
        }
        assert_eq!(counts, [1_000; CATEGORIES as usize]);
        assert_eq!((search_category(0), search_category(13)), (0, 3));
        assert_eq!(vector_bytes(&[1.0, -0.5]), [0, 0, 128, 63, 0, 0, 0, 191]);
        assert_ne!(
            digest(38, 10_000, 100).value(),
            digest(39, 10_000, 100).value()
        );
        assert_ne!(
            digest(38, 10_000, 100).value(),
            digest(38, 100_000, 100).value()
        );
    }

    // The radius of the comparison keeps a moderate number of rows: about 0.08 % of them, some 80 of 100,000.
    #[test]
    fn the_threshold_radius_keeps_a_moderate_number_of_rows() {
        let (rows, searches) = (10_000u64, 20u64);
        let (data, queries) = (row_vectors(rows), query_vectors(searches));
        let mut within = 0u64;
        for q in queries.as_chunks::<DIM>().0 {
            for r in data.as_chunks::<DIM>().0 {
                let squared: f64 = q
                    .iter()
                    .zip(r)
                    .map(|(&a, &b)| (f64::from(a) - f64::from(b)).powi(2))
                    .sum();
                within += u64::from(squared.sqrt() < RADIUS);
            }
        }
        let share = within as f64 / (rows * searches) as f64;
        assert!((0.0004..0.002).contains(&share), "{share}");
    }
}
