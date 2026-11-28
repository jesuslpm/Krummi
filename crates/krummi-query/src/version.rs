//! Kinds and versions of documents (CS3 of the queries PRD, CU19 and CU23 of the single-table queries PRD): the
//! member `krummi` names a kind and its `major.minor` version; one reader, the current one, accepts any earlier version
//! of a kind, fails on a later one, and fails on a construct that a version removed. A test hook changes the reader's
//! version and its removed constructs, so that the tests can simulate versions that do not exist yet.

use std::cell::RefCell;

/// The kinds of documents a call accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Query,
    Execution,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Query => "query",
            Kind::Execution => "execution",
        }
    }
}

/// The reader's version of every kind, and the constructs a version removed.
#[derive(Debug, Clone)]
struct Reader {
    major: u32,
    minor: u32,
    removed: Vec<(String, u32, u32)>,
}

impl Default for Reader {
    fn default() -> Reader {
        Reader {
            major: 1,
            minor: 0,
            removed: Vec::new(),
        }
    }
}

thread_local! {
    static READER: RefCell<Reader> = RefCell::new(Reader::default());
}

/// A test hook, not part of the interface (CU23): runs `f` with a reader of version `major.minor` for which each of
/// `removed`, `(construct, major, minor)`, was removed in that version.
#[doc(hidden)]
pub fn with_reader_version<R>(
    major: u32,
    minor: u32,
    removed: &[(&str, u32, u32)],
    f: impl FnOnce() -> R,
) -> R {
    let previous = READER.with(|r| {
        r.replace(Reader {
            major,
            minor,
            removed: removed
                .iter()
                .map(|(c, ma, mi)| ((*c).to_owned(), *ma, *mi))
                .collect(),
        })
    });
    struct Restore(Option<Reader>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(previous) = self.0.take() {
                READER.with(|r| r.replace(previous));
            }
        }
    }
    let _restore = Restore(Some(previous));
    f()
}

/// The version text Krummi writes for `kind`: `query/1` for 1.0, `query/1.2` otherwise.
pub(crate) fn written(kind: &str) -> String {
    READER.with(|r| {
        let r = r.borrow();
        if r.minor == 0 {
            format!("{kind}/{}", r.major)
        } else {
            format!("{kind}/{}.{}", r.major, r.minor)
        }
    })
}

/// What `expected` says of a `krummi` member.
pub(crate) fn expected(kind: Kind) -> String {
    format!("{} at most", written(kind.name()))
}

/// Checks the `krummi` member `text` for a document of `kind`.
pub(crate) fn check(text: &str, kind: Kind) -> Result<(), String> {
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
    READER.with(|r| {
        let r = r.borrow();
        if (major, minor) > (r.major, r.minor) {
            Err(format!(
                "a version later than the reader's {}.{}",
                r.major, r.minor
            ))
        } else {
            Ok(())
        }
    })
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
    READER.with(|r| {
        r.borrow()
            .removed
            .iter()
            .find(|(c, _, _)| c == construct)
            .map(|(_, ma, mi)| format!("{ma}.{mi}"))
    })
}
