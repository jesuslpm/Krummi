//! The data of the nearest neighbour loads W38 and W39 (VQ16 of `docs/prd/krummi/queries/queries-vectors.prd.md`) and
//! of their cosine twins W40 and W41 (NV7 of `docs/prd/krummi/tables/tables-vector-kernels.prd.md`), which the
//! comparison with PostgreSQL and pgvector (the example `vector_queries` and `scripts/bench/pgvector_compare.py`) uses
//! too.
//!
//! The table holds the rows of the load (100,000, or 10,000 in the reduced run): row `k` has the key `k` (`u64`), the
//! category `k mod 10` (`u8`), so each of the [`CATEGORIES`] holds a tenth of the rows, and a vector of the load's
//! [`Data::dim`] `f32` elements. In W38 and W39 ([`L2`]) the vectors come, in key order, from one [`Rng`] with the seed
//! [`ROWS_SEED`], [`DIM`] elements each, each element uniform in `[-1, 1)`; the query vectors of the searches,
//! likewise from [`QUERY_SEED`]. In W40 and W41 ([`COSINE`]) they come likewise from [`COSINE_ROWS_SEED`] and
//! [`COSINE_QUERY_SEED`], [`COSINE_DIM`] elements each, and each vector is then normalized: each element divided by the
//! vector's norm in `f64` and rounded to `f32` (NV7). Search `i` of W38 and W40 filters by the category `i mod 10`. The
//! checksum of a result is the number of its rows, the wrapping sum of their keys and the wrapping sum of the bits of
//! their distances, which are the same bit for bit on every platform and with any plan (VQ3), so a statement and its
//! direct operation must give the same three numbers.

use krummi::VectorMetric;

use crate::data::Digest;
use crate::json_data::Rng;
use crate::workload::Load;

/// The dimension of the vectors of W38 and W39 (VQ16: `vector(f32, 128)`).
pub const DIM: usize = 128;

/// The dimension of the vectors of W40 and W41 (NV7: `vector(f32, 768)` with the cosine metric).
pub const COSINE_DIM: usize = 768;

/// The values of the column `cat`, spread evenly over the rows (VQ16).
pub const CATEGORIES: u64 = 10;

/// The neighbours each search asks for (VQ16: `k` of 10).
pub const K: u64 = 10;

/// The seed of the vectors of the rows of W38 and W39.
pub const ROWS_SEED: u64 = 0x4B52_554D_4D49_0038;

/// The seed of the query vectors of W38 and W39.
pub const QUERY_SEED: u64 = 0x4B52_554D_4D49_0039;

/// The seed of the vectors of the rows of W40 and W41 (NV7: another fixed seed).
pub const COSINE_ROWS_SEED: u64 = 0x4B52_554D_4D49_0040;

/// The seed of the query vectors of W40 and W41.
pub const COSINE_QUERY_SEED: u64 = 0x4B52_554D_4D49_0041;

/// The radius of the distance threshold of the pgvector comparison (VQ16): the rows whose `l2` distance to the query
/// vector is below it. With these vectors the distance between two of them is about 9.3 with a deviation of about 0.5,
/// so a radius of 7.8 keeps a moderate number of rows: about 0.08 % of them, some 80 of the 100,000 per search (the
/// test `the_threshold_radius_keeps_a_moderate_number_of_rows`).
pub const RADIUS: f64 = 7.8;

/// The radius of the cosine distance threshold of the pgvector comparison (NV8): the rows whose `cosine` distance to
/// the query vector is below it, with no filter. It is a constant of the data of NV7, fixed once so that about 0.1 % of
/// the rows pass with its seeds: the cosine distance of these unit vectors is about 1 with a deviation of about 0.036
/// (1 over the square root of 768), and over the 100 first query vectors and the 100,000 rows, 0.89 kept 0.112 % of
/// them, some 112 rows per search (0.885 kept 0.070 % and 0.895 0.178 %; measured once on 2026-12-14, and kept in
/// range by the test `the_cosine_threshold_radius_keeps_about_a_thousandth_of_the_rows`).
pub const COSINE_RADIUS: f64 = 0.89;

/// The vectors of a pair of nearest neighbour loads: their dimension, their seeds and whether they are normalized and
/// searched with the cosine metric (W40 and W41) or not, and searched with `l2` (W38 and W39).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Data {
    pub dim: usize,
    pub rows_seed: u64,
    pub query_seed: u64,
    pub cosine: bool,
}

/// The data of W38 and W39 (VQ16).
pub const L2: Data = Data {
    dim: DIM,
    rows_seed: ROWS_SEED,
    query_seed: QUERY_SEED,
    cosine: false,
};

/// The data of W40 and W41 (NV7).
pub const COSINE: Data = Data {
    dim: COSINE_DIM,
    rows_seed: COSINE_ROWS_SEED,
    query_seed: COSINE_QUERY_SEED,
    cosine: true,
};

/// The bits of an element: an `f32` holds 24 of them exactly.
const ELEMENT_BITS: u32 = 24;

/// An element uniform in `[-1, 1)`: 24 random bits over 2^23, minus 1, every step exact in `f32`.
fn element(rng: &mut Rng) -> f32 {
    let bits = rng.next_u64() >> (u64::BITS - ELEMENT_BITS);
    bits as f32 / (1u32 << (ELEMENT_BITS - 1)) as f32 - 1.0
}

/// Divides each element of `vector` by the vector's norm in `f64`, rounding the quotient to `f32` (NV7).
fn normalize(vector: &mut [f32]) {
    let norm = vector
        .iter()
        .map(|&x| f64::from(x) * f64::from(x))
        .sum::<f64>()
        .sqrt();
    for x in vector {
        *x = (f64::from(*x) / norm) as f32;
    }
}

/// The vectors of one seed, one at a time, so that a table of 100,000 vectors of 768 elements is never held whole.
pub struct Vectors {
    rng: Rng,
    dim: usize,
    normalized: bool,
    left: u64,
}

impl Iterator for Vectors {
    type Item = Vec<f32>;

    fn next(&mut self) -> Option<Vec<f32>> {
        self.left = self.left.checked_sub(1)?;
        let mut vector: Vec<f32> = (0..self.dim).map(|_| element(&mut self.rng)).collect();
        if self.normalized {
            normalize(&mut vector);
        }
        Some(vector)
    }
}

impl Data {
    /// The data of the nearest neighbour load `load`: [`L2`] for W38 and W39, [`COSINE`] for W40 and W41.
    pub fn of(load: Load) -> Data {
        match load {
            Load::W38 | Load::W39 => L2,
            Load::W40 | Load::W41 => COSINE,
            _ => panic!("{load:?} is not a nearest neighbour load"),
        }
    }

    /// The metric of the column, of its vector index, of the statements and of the direct operations.
    pub fn metric(self) -> VectorMetric {
        if self.cosine {
            VectorMetric::Cosine
        } else {
            VectorMetric::L2
        }
    }

    /// The radius of the distance threshold of the pgvector comparison: [`RADIUS`] or [`COSINE_RADIUS`].
    pub fn radius(self) -> f64 {
        if self.cosine { COSINE_RADIUS } else { RADIUS }
    }

    /// `count` vectors from `seed`, one after another.
    fn vectors(self, seed: u64, count: u64) -> Vectors {
        Vectors {
            rng: Rng(seed),
            dim: self.dim,
            normalized: self.cosine,
            left: count,
        }
    }

    /// The vectors of the `rows` rows of the table, in key order.
    pub fn rows(self, rows: u64) -> Vectors {
        self.vectors(self.rows_seed, rows)
    }

    /// The query vectors of `searches` searches.
    pub fn queries(self, searches: u64) -> Vectors {
        self.vectors(self.query_seed, searches)
    }

    /// The vectors of the `rows` rows, one after another in one slice.
    pub fn row_vectors(self, rows: u64) -> Vec<f32> {
        self.rows(rows).flatten().collect()
    }

    /// The query vectors of `searches` searches, one after another in one slice.
    pub fn query_vectors(self, searches: u64) -> Vec<f32> {
        self.queries(searches).flatten().collect()
    }

    /// The digest of the data of the nearest neighbour load `number` with `rows` rows and `searches` searches (AC-K7):
    /// the rows, the dimension, the categories, `k`, the seeds and the searches.
    pub fn digest(self, number: u64, rows: u64, searches: u64) -> Digest {
        let mut digest = Digest::default();
        for item in [
            number,
            rows,
            self.dim as u64,
            CATEGORIES,
            K,
            self.rows_seed,
            self.query_seed,
            searches,
        ] {
            digest.feed_u64(item);
        }
        digest
    }
}

/// The category of row `k`.
pub fn category(k: u64) -> u8 {
    (k % CATEGORIES) as u8
}

/// The category search `i` of W38 and W40 filters by.
pub fn search_category(i: u64) -> u8 {
    (i % CATEGORIES) as u8
}

/// A vector as a column stores it: its elements in little-endian order.
pub fn vector_bytes(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|x| x.to_le_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // VQ16: seeded vectors in [-1, 1), the same on every call, and categories spread evenly.
    #[test]
    fn vectors_are_seeded_and_categories_even() {
        let rows = L2.row_vectors(1_000);
        assert_eq!(rows.len(), 1_000 * DIM);
        assert_eq!(rows, L2.row_vectors(1_000));
        assert_eq!(&L2.row_vectors(2_000)[..rows.len()], rows.as_slice());
        assert!(rows.iter().all(|x| (-1.0..1.0).contains(x)));
        // Uniform: the mean is near 0 and both halves are used.
        let mean = rows.iter().map(|&x| f64::from(x)).sum::<f64>() / rows.len() as f64;
        assert!(mean.abs() < 0.01, "{mean}");
        assert_ne!(L2.query_vectors(10), L2.row_vectors(10));
        let mut counts = [0u64; CATEGORIES as usize];
        for k in 0..10_000 {
            counts[category(k) as usize] += 1;
        }
        assert_eq!(counts, [1_000; CATEGORIES as usize]);
        assert_eq!((search_category(0), search_category(13)), (0, 3));
        assert_eq!(vector_bytes(&[1.0, -0.5]), [0, 0, 128, 63, 0, 0, 0, 191]);
        assert_ne!(
            L2.digest(38, 10_000, 100).value(),
            L2.digest(39, 10_000, 100).value()
        );
        assert_ne!(
            L2.digest(38, 10_000, 100).value(),
            L2.digest(38, 100_000, 100).value()
        );
    }

    /// The digest of the bits of `vectors`.
    fn bits(vectors: &[f32]) -> u64 {
        let mut digest = Digest::default();
        for x in vectors {
            digest.feed_u64(u64::from(x.to_bits()));
        }
        digest.value()
    }

    // W38 and W39 keep their data bit for bit: the vectors of the rows and of the searches, and the digest the worker
    // reports (values taken before the cosine loads W40 and W41 were added).
    #[test]
    fn the_l2_data_is_unchanged() {
        assert_eq!(bits(&L2.row_vectors(1_000)), 16655389649349110007);
        assert_eq!(bits(&L2.query_vectors(10)), 8456241186319791422);
        assert_eq!(L2.digest(38, 100_000, 1_000).value(), 1840064733286899519);
        assert_eq!(L2.digest(39, 10_000, 100).value(), 2235147884531560527);
        assert_eq!(L2.metric(), VectorMetric::L2);
        assert_eq!((L2.dim, L2.radius()), (128, 7.8));
        assert_eq!((Data::of(Load::W38), Data::of(Load::W39)), (L2, L2));
    }

    // NV7: the cosine data are generated as W38's with other fixed seeds, 768 elements each, and then normalized: each
    // element divided by the vector's norm in `f64` and rounded to `f32`; the same on every call.
    #[test]
    fn the_cosine_data_is_seeded_and_normalized() {
        assert_eq!((Data::of(Load::W40), Data::of(Load::W41)), (COSINE, COSINE));
        assert_eq!(COSINE.metric(), VectorMetric::Cosine);
        assert_eq!((COSINE.dim, COSINE.radius()), (768, COSINE_RADIUS));
        let rows = COSINE.row_vectors(200);
        assert_eq!(rows.len(), 200 * COSINE_DIM);
        assert_eq!(rows, COSINE.row_vectors(200));
        assert_eq!(&COSINE.row_vectors(300)[..rows.len()], rows.as_slice());
        assert_ne!(COSINE.query_vectors(10), COSINE.row_vectors(10));
        // The elements before normalizing are those of W38's generator with the cosine seed.
        let raw = Data {
            cosine: false,
            ..COSINE
        };
        for (vector, raw) in rows
            .as_chunks::<COSINE_DIM>()
            .0
            .iter()
            .zip(raw.row_vectors(200).as_chunks::<COSINE_DIM>().0)
        {
            let norm = raw
                .iter()
                .map(|&x| f64::from(x) * f64::from(x))
                .sum::<f64>()
                .sqrt();
            for (&x, &r) in vector.iter().zip(raw) {
                assert_eq!(x.to_bits(), ((f64::from(r) / norm) as f32).to_bits());
            }
            let length = vector.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>();
            assert!((length - 1.0).abs() < 1e-5, "{length}");
        }
        // Not the vectors of W38 and W39, nor their digest.
        assert_ne!(
            COSINE.digest(40, 10_000, 100).value(),
            L2.digest(40, 10_000, 100).value()
        );
        assert_ne!(
            COSINE.digest(40, 10_000, 100).value(),
            COSINE.digest(41, 10_000, 100).value()
        );
    }

    // The radius of the comparison keeps a moderate number of rows: about 0.08 % of them, some 80 of 100,000.
    #[test]
    fn the_threshold_radius_keeps_a_moderate_number_of_rows() {
        let (rows, searches) = (10_000u64, 20u64);
        let (data, queries) = (L2.row_vectors(rows), L2.query_vectors(searches));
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

    // The cosine radius of the comparison keeps about 0.1 % of the rows (NV8): with these unit vectors the cosine
    // distance is 1 minus their dot product.
    #[test]
    fn the_cosine_threshold_radius_keeps_about_a_thousandth_of_the_rows() {
        let (rows, searches) = (10_000u64, 20u64);
        let (data, queries) = (COSINE.row_vectors(rows), COSINE.query_vectors(searches));
        let mut within = 0u64;
        for q in queries.as_chunks::<COSINE_DIM>().0 {
            for r in data.as_chunks::<COSINE_DIM>().0 {
                let dot: f64 = q
                    .iter()
                    .zip(r)
                    .map(|(&a, &b)| f64::from(a) * f64::from(b))
                    .sum();
                within += u64::from(1.0 - dot < COSINE_RADIUS);
            }
        }
        let share = within as f64 / (rows * searches) as f64;
        assert!((0.0004..0.002).contains(&share), "{share}");
    }
}
