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

/// The closures handed to the dispatch in the library's sources: nine kernels to `run` (in `distance` and `value`) and
/// two SQ8 terms to `code_pass` (in `ivf`). A kernel added or removed changes these counts on purpose, so that the test
/// is updated with it and never checks fewer closures without saying so.
const RUN_CLOSURES: usize = 9;
const CODE_PASS_CLOSURES: usize = 2;

/// Every closure handed to the dispatch, a kernel to `run(...)` or an SQ8 term to `code_pass(...)` in the library's
/// sources, is marked `#[inline(always)]`: without it the compiler may leave the closure out of line, compiled for the
/// baseline set, which gives the same bits and so passes every other test, but runs no faster with AVX2 or AVX-512
/// (NV1, NV9; it happened, measured). Comment lines and the unit tests (`*_tests.rs`), which time nothing, are
/// skipped.
#[test]
fn every_dispatched_kernel_is_an_inlined_closure() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let (mut runs, mut terms) = (0, 0);
    let mut stack = vec![src];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("a source folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if !name.ends_with(".rs") || name.ends_with("_tests.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("a source file");
            let code: String = text
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .map(|line| format!("{line}\n"))
                .collect();
            for (at, _) in code.match_indices("run(") {
                let before = code[..at].chars().next_back();
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                    || code[..at].ends_with("fn ")
                {
                    continue;
                }
                let after = code[at + "run(".len()..].trim_start();
                if !(after.starts_with("||") || after.starts_with('#') || after.starts_with("move"))
                {
                    continue;
                }
                runs += 1;
                assert!(
                    after.starts_with("#[inline(always)]"),
                    "a kernel handed to `run` without `#[inline(always)]` in {}: {}",
                    path.display(),
                    &after[..after.len().min(60)]
                );
            }
            for (at, _) in code.match_indices("code_pass(") {
                if code[..at].ends_with("fn ") {
                    continue;
                }
                let args = &code[at + "code_pass(".len()..];
                let mut depth = 1;
                let end = args
                    .char_indices()
                    .find(|&(_, c)| {
                        depth += match c {
                            '(' => 1,
                            ')' => -1,
                            _ => 0,
                        };
                        depth == 0
                    })
                    .map(|(i, _)| i)
                    .expect("a closed call");
                let call = &args[..end];
                let Some(closure) = call.find('|') else {
                    continue;
                };
                terms += 1;
                assert!(
                    call[..closure].trim_end().ends_with("#[inline(always)]"),
                    "an SQ8 term handed to `code_pass` without `#[inline(always)]` in {}: {}",
                    path.display(),
                    call.trim()
                );
            }
        }
    }
    assert_eq!(
        runs, RUN_CLOSURES,
        "the kernels handed to `run` changed: update RUN_CLOSURES"
    );
    assert_eq!(
        terms, CODE_PASS_CLOSURES,
        "the terms handed to `code_pass` changed: update CODE_PASS_CLOSURES"
    );
}
