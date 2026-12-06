//! Kinds and versions of documents (CS3 of the queries PRD, CU19 and CU23 of the single-table queries PRD, PE22 of the
//! plans and explain PRD): the member `krummi` names a kind and its `major.minor` version; the reader of each kind, the
//! current version of that kind, accepts any earlier version, fails on a later one, and fails on a construct that a
//! version removed. Krummi writes each document with the lowest version of its kind that has every construct it uses,
//! so that `execution/1.1`, which added a plan as its statement, leaves the executions of queries as `execution/1`. A
//! test hook sets the reader's version of every kind and its removed constructs, so that the tests can simulate
//! versions that do not exist yet.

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
}

impl Kind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Query => "query",
            Kind::Execution => "execution",
            Kind::Plan => "plan",
            Kind::Explain => "explain",
        }
    }

    /// The current version of the kind.
    fn current(self) -> Version {
        match self {
            Kind::Query | Kind::Plan | Kind::Explain => (1, 0),
            Kind::Execution => (1, 1),
        }
    }
}

/// The version of `execution` that accepts a plan as its statement.
pub(crate) const EXECUTION_OF_PLANS: Version = (1, 1);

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
fn reader(kind: Kind) -> Version {
    HOOK.with(|r| r.borrow().as_ref().map(|h| h.version))
        .unwrap_or_else(|| kind.current())
}

/// A kind and version as a document writes it: `query/1` for 1.0, `execution/1.1` otherwise.
fn text(kind: Kind, (major, minor): Version) -> String {
    if minor == 0 {
        format!("{}/{major}", kind.name())
    } else {
        format!("{}/{major}.{minor}", kind.name())
    }
}

/// The version text Krummi writes for a document of `kind` whose constructs need `needed`: that version, the lowest
/// with them; the test hook's reader writes its own.
pub(crate) fn written(kind: Kind, needed: Version) -> String {
    let version = HOOK
        .with(|r| r.borrow().as_ref().map(|h| h.version))
        .unwrap_or(needed);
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
