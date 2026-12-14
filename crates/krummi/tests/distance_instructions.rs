//! The instruction set of the distance kernels (NV1, NV4, NV5 and AC-NV2 of the vector kernels PRD): the diagnostic
//! names the widest set the CPU has, at most the cap the library was built with, and the same one for the whole
//! process, whichever thread asks and whether or not a distance was computed before.

use krummi::table::value::{VectorElement, VectorType, vector_norm};

/// The cap of this build: the lowest of the cap features, AVX-512 without any (NV4).
fn cap() -> &'static str {
    if cfg!(feature = "distance-cap-sse2") {
        "sse2"
    } else if cfg!(feature = "distance-cap-avx2") {
        "avx2"
    } else {
        "avx512"
    }
}

/// The widest set this CPU has and its system enables, detected apart from the library's choice.
fn widest() -> &'static str {
    #[cfg(target_arch = "x86_64")]
    {
        if pulp::x86::V4::try_new().is_some() {
            return "avx512";
        }
        if pulp::x86::V3::try_new().is_some() {
            return "avx2";
        }
    }
    "sse2"
}

fn rank(name: &str) -> u8 {
    match name {
        "sse2" => 0,
        "avx2" => 1,
        "avx512" => 2,
        other => panic!("not an instruction set: {other}"),
    }
}

#[test]
fn the_diagnostic_names_the_widest_set_within_the_cap_for_the_whole_process() {
    let before = krummi::distance_instructions();
    let expected = if rank(widest()) < rank(cap()) {
        widest()
    } else {
        cap()
    };
    // The set the tests of this build ran with, in the test output (NV11).
    println!(
        "distance instructions: {before} (cap {}, CPU {})",
        cap(),
        widest()
    );
    assert_eq!(before, expected);

    let vector = VectorType {
        element: VectorElement::F32,
        dimension: 3,
        cosine: false,
    };
    let bytes: Vec<u8> = [3.0f32, 4.0, 12.0]
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    assert_eq!(vector_norm(&vector, &bytes), 13.0);
    assert_eq!(krummi::distance_instructions(), before);

    let threads: Vec<_> = (0..4)
        .map(|_| std::thread::spawn(krummi::distance_instructions))
        .collect();
    for thread in threads {
        assert_eq!(thread.join().expect("a thread"), before);
    }
}
