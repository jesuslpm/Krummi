//! Kinds and versions of documents (CS3 of the queries PRD, CU19 and CU23 of the single-table queries PRD, PE22 of the
//! plans and explain PRD, TJ19 of the text and JSON conditions PRD): the member `krummi` names a kind and its
//! `major.minor` version; the reader of each kind, the current version of that kind, accepts any earlier version, fails
//! on a later one, and fails on a construct that a version removed. A document of an earlier version fails on a
//! construct that a later version added as the reader of its version would, and a document that holds others (an
//! execution its statement, an explanation its plan and its query) holds those of its own release. Krummi writes each
//! document with the lowest version of its kind that has every construct it uses, so that `execution/1.1`, which added a
//! plan as its statement, leaves the executions of queries as `execution/1`, and the documents of 17.1 and 17.2 keep
//! their versions and their bytes. A test hook sets the reader's version of every kind and its removed constructs, so
//! that the tests can simulate versions that do not exist yet.

use std::cell::RefCell;

/// A version: its major and minor numbers.
pub(crate) type Version = (u32, u32);

/// The kinds of documents a call accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Query,
    Execution,
    Plan,
    Explain,
    /// The description of a store, which only Krummi writes (CU20).
    Store,
}

impl Kind {
    /// Its place in a [`Release`].
    fn index(self) -> usize {
        match self {
            Kind::Query => 0,
            Kind::Execution => 1,
            Kind::Plan => 2,
            Kind::Explain => 3,
            Kind::Store => 4,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Query => "query",
            Kind::Execution => "execution",
            Kind::Plan => "plan",
            Kind::Explain => "explain",
            Kind::Store => "store",
        }
    }

    /// The current version of the kind: its version in the last release.
    fn current(self) -> Version {
        in_release(self, RELEASES.len() - 1)
    }
}

/// A release of the documents: the version of each kind in it, by [`Kind::index`], `None` for a kind not there yet.
type Release = [Option<Version>; 5];

/// The releases of the documents, oldest first: 17.1, with `query/1`, `execution/1` and `store/1`; 17.2, with `plan/1`,
/// `explain/1` and `execution/1.1`, whose statement may be a plan; and 17.3, with `query/1.1`, `plan/1.1`,
/// `explain/1.1` and `execution/1.2`, which add the text and JSON conditions, and `store/1.1`, which adds the
/// multi-entry indexes (TJ19); and 17.4, with `query/1.2`, `plan/1.2`, `explain/1.2`, `execution/1.3` and `store/1.2`,
/// which add the vectors in queries (VQ14).
const RELEASES: [Release; 4] = [
    [Some((1, 0)), Some((1, 0)), None, None, Some((1, 0))],
    [
        Some((1, 0)),
        Some((1, 1)),
        Some((1, 0)),
        Some((1, 0)),
        Some((1, 0)),
    ],
    [
        Some((1, 1)),
        Some((1, 2)),
        Some((1, 1)),
        Some((1, 1)),
        Some((1, 1)),
    ],
    [
        Some((1, 2)),
        Some((1, 3)),
        Some((1, 2)),
        Some((1, 2)),
        Some((1, 2)),
    ],
];

/// The first release, 17.1: that of every construct not in [`ADDED`], and of the documents without one.
pub(crate) const FIRST: usize = 0;

/// The release of 17.3, the text and JSON conditions.
const TEXT_JSON: usize = 2;

/// The release of 17.4, the vectors in queries.
const VECTORS: usize = 3;

/// The constructs of `query`, `plan`, `explain` and `store` documents that a release after the first added, with that
/// release: the one place that says which versions have them (TJ19). Every other construct is of the first release of
/// its kind.
const ADDED: &[(&str, usize)] = &[
    ("prefix", TEXT_JSON),
    ("like", TEXT_JSON),
    ("exists", TEXT_JSON),
    // The quantifiers and their element operands (TJ11).
    ("any", TEXT_JSON),
    ("all", TEXT_JSON),
    ("elem", TEXT_JSON),
    // The members of an operand, which also make an object of a projection's `columns` (TJ13).
    ("path", TEXT_JSON),
    ("read", TEXT_JSON),
    // The type of a parameter (TJ10).
    ("json", TEXT_JSON),
    ("elements", TEXT_JSON),
    // The member of an interval that bounds by a pattern's literal part, beside `prefix` (TJ14).
    ("like_prefix", TEXT_JSON),
    // A `key_union` of one input (TJ14).
    ("key_union of one input", TEXT_JSON),
    // An `index_scan` of a multi-entry index, which only the catalog tells (TJ14).
    (MULTI_ENTRY_INDEX, TEXT_JSON),
    // The type of a parameter of a query vector (VQ2) and the operand of a distance (VQ3).
    ("vector", VECTORS),
    ("distance", VECTORS),
    // The node of a query and the operator of a plan of the nearest neighbours (VQ5, VQ8).
    ("nearest", VECTORS),
    // The metric of a vector index in the description of a store (VQ14).
    (VECTOR_INDEX_METRIC, VECTORS),
];

/// The construct of the `metric` of a vector index in [`ADDED`]: a store with a vector index is `store/1.2`.
pub(crate) const VECTOR_INDEX_METRIC: &str = "metric of a vector index";

/// The construct of an `index_scan` of a multi-entry index in [`ADDED`].
pub(crate) const MULTI_ENTRY_INDEX: &str = "multi-entry index";

/// The version of `execution` that accepts a plan as its statement.
pub(crate) const EXECUTION_OF_PLANS: Version = (1, 1);

/// The version of `kind` in the release `release`, or in the first later one that has the kind.
fn in_release(kind: Kind, release: usize) -> Version {
    (RELEASES[release..].iter())
        .find_map(|r| r[kind.index()])
        .expect("every kind is in the last release")
}

/// The release of `version` of `kind`: the last whose version of the kind is not later.
pub(crate) fn release_of(kind: Kind, version: Version) -> usize {
    (RELEASES.iter())
        .rposition(|r| r[kind.index()].is_some_and(|v| v <= version))
        .unwrap_or(FIRST)
}

/// The release that added `construct`: [`FIRST`] for every construct of the first release of its kind.
pub(crate) fn added(construct: &str) -> usize {
    ADDED
        .iter()
        .find(|(c, _)| *c == construct)
        .map_or(FIRST, |(_, release)| *release)
}

/// Whether a document of `kind` and `version` may have `construct`.
pub(crate) fn has(kind: Kind, version: Version, construct: &str) -> bool {
    release_of(kind, version) >= added(construct)
}

/// The latest version of `inner` that a document of `outer` at `version` holds, when its release has that kind: what
/// the reader of that version accepts there (TJ19). `None` for the test hook's reader too, whose versions are not
/// releases.
pub(crate) fn holds(outer: Kind, version: Version, inner: Kind) -> Option<Version> {
    if HOOK.with(|r| r.borrow().is_some()) {
        return None;
    }
    RELEASES[release_of(outer, version)][inner.index()]
}

/// The release a document that holds one of `inner` whose constructs are of `release` needs: also the first that has
/// `inner`.
pub(crate) fn holding(inner: Kind, release: usize) -> usize {
    let first = (RELEASES.iter())
        .position(|r| r[inner.index()].is_some())
        .expect("every kind is in a release");
    release.max(first)
}

/// The test hook's reader: the version of every kind, and the constructs a version removed.
#[derive(Debug, Clone)]
struct Hook {
    version: Version,
    removed: Vec<(String, u32, u32)>,
}

thread_local! {
    static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
}

/// A test hook, not part of the interface (CU23): runs `f` with a reader of version `major.minor` for every kind,
/// which also writes that version, and for which each of `removed`, `(construct, major, minor)`, was removed in that
/// version.
#[doc(hidden)]
pub fn with_reader_version<R>(
    major: u32,
    minor: u32,
    removed: &[(&str, u32, u32)],
    f: impl FnOnce() -> R,
) -> R {
    let previous = HOOK.with(|r| {
        r.replace(Some(Hook {
            version: (major, minor),
            removed: removed
                .iter()
                .map(|(c, ma, mi)| ((*c).to_owned(), *ma, *mi))
                .collect(),
        }))
    });
    struct Restore(Option<Hook>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0.take();
            HOOK.with(|r| r.replace(previous));
        }
    }
    let _restore = Restore(previous);
    f()
}

/// The reader's version of `kind`: the hook's, else the kind's current one.
pub(crate) fn reader(kind: Kind) -> Version {
    HOOK.with(|r| r.borrow().as_ref().map(|h| h.version))
        .unwrap_or_else(|| kind.current())
}

/// A kind and version as a document writes it: `query/1` for 1.0, `execution/1.1` otherwise.
pub(crate) fn text(kind: Kind, (major, minor): Version) -> String {
    if minor == 0 {
        format!("{}/{major}", kind.name())
    } else {
        format!("{}/{major}.{minor}", kind.name())
    }
}

/// The version text Krummi writes for a document of `kind` whose constructs are of the release `release`: its version
/// in that release, the lowest with them; the test hook's reader writes its own.
pub(crate) fn written(kind: Kind, release: usize) -> String {
    let version = HOOK
        .with(|r| r.borrow().as_ref().map(|h| h.version))
        .unwrap_or_else(|| in_release(kind, release));
    text(kind, version)
}

/// What `expected` says of a `krummi` member.
pub(crate) fn expected(kind: Kind) -> String {
    format!("{} at most", text(kind, reader(kind)))
}

/// Checks the `krummi` member `text` for a document of `kind`, and gives its version.
pub(crate) fn check(text: &str, kind: Kind) -> Result<Version, String> {
    let Some((name, version)) = text.split_once('/') else {
        return Err("not a kind and a version".to_owned());
    };
    let (major, minor) = match version.split_once('.') {
        Some((ma, mi)) => (number(ma), number(mi)),
        None => (number(version), Some(0)),
    };
    let (Some(major), Some(minor)) = (major, minor) else {
        return Err("not a kind and a version".to_owned());
    };
    if name != kind.name() {
        return Err(format!("a {name} document is not accepted here"));
    }
    let (rmajor, rminor) = reader(kind);
    if (major, minor) > (rmajor, rminor) {
        Err(format!(
            "a version later than the reader's {rmajor}.{rminor}"
        ))
    } else {
        Ok((major, minor))
    }
}

/// The kind a `krummi` member names, whatever its version: what a call that takes several kinds reads it as.
pub(crate) fn kind_named(text: &str) -> Option<&str> {
    text.split_once('/').map(|(name, _)| name)
}

/// A version number: digits without leading zeros.
fn number(text: &str) -> Option<u32> {
    if text.is_empty()
        || !text.bytes().all(|b| b.is_ascii_digit())
        || (text.len() > 1 && text.starts_with('0'))
    {
        return None;
    }
    text.parse().ok()
}

/// The version that removed `construct`, if the reader has one.
pub(crate) fn removed(construct: &str) -> Option<String> {
    HOOK.with(|r| {
        r.borrow().as_ref().and_then(|h| {
            h.removed
                .iter()
                .find(|(c, _, _)| c == construct)
                .map(|(_, ma, mi)| format!("{ma}.{mi}"))
        })
    })
}
