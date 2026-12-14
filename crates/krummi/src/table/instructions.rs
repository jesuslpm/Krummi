//! The instruction set of the distance kernels (NV1, NV4 and NV5 of the vector kernels PRD).
//!
//! The kernels are written once, as the fixed-order loops of document 5 (*Determinism*), and [`run`] executes them
//! inside a function compiled for the widest instruction set the CPU has and the operating system enables: AVX-512,
//! AVX2 or the x86-64 baseline, SSE2. The compiler then vectorizes the same loops with wider registers. The order of
//! every addition is fixed by the source, the lanes are the same 16, and Rust never fuses a multiplication and an
//! addition, so every set gives the same bits (NV2).
//!
//! Calling a function compiled for an instruction set that was detected at run time needs `unsafe`; `pulp` keeps it
//! inside its own safe interface (NV3), so this crate stays free of `unsafe` (D12).
//!
//! The choice is made at most once per process, the first time a kernel or [`distance_instructions`] needs it, and
//! never changes. A build option caps it (NV4): the features `distance-cap-sse2`, `distance-cap-avx2` and
//! `distance-cap-avx512`, of which the lowest wins; with none, the cap is AVX-512.

use std::sync::OnceLock;

/// The instruction sets the kernels choose from, from the narrowest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    Sse2,
    Avx2,
    Avx512,
}

/// The highest set the build lets the kernels use (NV4): the lowest of the cap features, AVX-512 without any.
const CAP: Level = if cfg!(feature = "distance-cap-sse2") {
    Level::Sse2
} else if cfg!(feature = "distance-cap-avx2") {
    Level::Avx2
} else {
    Level::Avx512
};

/// The chosen set, with the proof of its availability that `pulp` asks for. `Sse2` is the baseline the library is
/// compiled for: SSE2 on x86-64, the only architecture the PRD targets, and the target's own baseline elsewhere.
#[derive(Clone, Copy)]
enum Chosen {
    Sse2,
    #[cfg(target_arch = "x86_64")]
    Avx2(pulp::x86::V3),
    #[cfg(target_arch = "x86_64")]
    Avx512(pulp::x86::V4),
}

static CHOSEN: OnceLock<Chosen> = OnceLock::new();

/// The widest set the CPU has and the system enables, at most [`CAP`].
fn choose() -> Chosen {
    #[cfg(target_arch = "x86_64")]
    {
        if CAP >= Level::Avx512
            && let Some(simd) = pulp::x86::V4::try_new()
        {
            return Chosen::Avx512(simd);
        }
        if CAP >= Level::Avx2
            && let Some(simd) = pulp::x86::V3::try_new()
        {
            return Chosen::Avx2(simd);
        }
    }
    Chosen::Sse2
}

fn chosen() -> Chosen {
    *CHOSEN.get_or_init(choose)
}

/// Runs `kernel` compiled for the chosen set. `kernel` and everything it calls must be inlined into it
/// (`#[inline(always)]`), or that code keeps the baseline instructions: hence the attribute on every helper of the
/// kernels in `distance` and `value`, and on the closure itself at every call (`run(#[inline(always)] || ...)`), which
/// the compiler otherwise may leave out of line once its body grows. A helper without it still gives the same bits, so no test notices; only the
/// measurements do.
#[inline(always)]
pub(crate) fn run<R>(kernel: impl FnOnce() -> R) -> R {
    match chosen() {
        #[cfg(target_arch = "x86_64")]
        Chosen::Avx512(simd) => simd.vectorize(kernel),
        #[cfg(target_arch = "x86_64")]
        Chosen::Avx2(simd) => simd.vectorize(kernel),
        Chosen::Sse2 => kernel(),
    }
}

/// The instruction set the distance kernels use in this process (NV5 of the vector kernels PRD): `"sse2"`, `"avx2"`
/// or `"avx512"`. It is the widest the CPU has and the operating system enables, at most the cap the library was
/// built with; it never fails, needs no open store, and is the same for the whole life of the process, whichever
/// thread asks and whether or not a distance was computed before. On an architecture other than x86-64, which the
/// kernels do not widen, it says `"sse2"` for the target's baseline.
pub fn distance_instructions() -> &'static str {
    match chosen() {
        Chosen::Sse2 => "sse2",
        #[cfg(target_arch = "x86_64")]
        Chosen::Avx2(_) => "avx2",
        #[cfg(target_arch = "x86_64")]
        Chosen::Avx512(_) => "avx512",
    }
}
