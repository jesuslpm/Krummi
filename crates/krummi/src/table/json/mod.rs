//! JSON columns (7.5, `docs/prd/krummi/tables/tables-json.prd.md`): the value an application gives a JSON column,
//! the reader that validates and normalizes its text (JS2, JS4, JS8), and the view that navigates a normalized
//! document and reads its values as Krummi types (JS6, JS7). Technical starting state: document 13 of the table design.

use std::borrow::Cow;

mod meaning;
mod nav;
mod nav_index;
mod normalize;
mod number;
mod path;
mod time;

pub(crate) use meaning::compare as compare_meaning;
pub use nav::{Elements, JsonKind, JsonValue, Members};
pub(crate) use nav_index::{build as build_index, try_build as try_build_index};
#[doc(hidden)]
pub use normalize::normalize;
pub(crate) use path::path_text;
pub use path::{JsonRead, JsonStep, MAX_PATH_STEPS};

/// The document whose normalized text is `text`, for the fuzz targets of the reader and the navigation (AC-JS11): the
/// text is trusted as [`JsonValue`] trusts it, so it should come from [`normalize`].
#[doc(hidden)]
pub fn trusted_document(text: &str) -> JsonValue<'_> {
    JsonValue::new(text)
}

/// The first byte of a stored JSON value in stored form v1 (document 13, *Stored form v1*): form 1, normalized text,
/// with no navigation index (bit 4 clear) and the reserved bits zero. The normalized text follows it.
pub(crate) const FORM_TEXT_V1: u8 = 0x01;

/// The first byte of a stored JSON value in stored form v1 with its navigation index D1 (TJ24 of the text and JSON
/// conditions PRD): bit 4 set. The text's length follows it as a little-endian `u32`, then the normalized text, then
/// the index ([`nav_index`]).
pub(crate) const FORM_TEXT_V1_INDEXED: u8 = FORM_TEXT_V1 | 0x10;

/// The stored JSON value `bytes` (document 13) without its header: its normalized text, followed by its navigation
/// index when it has one, and the length of that index, 0 without one. `None` for a value of another form, whose text
/// is not UTF-8 or whose length does not fit it, or with the index bit and no index. The text is not checked to be a
/// normalized document, nor the index to be the text's (L1).
#[inline]
pub(crate) fn stored_parts(bytes: &[u8]) -> Option<(&[u8], u32)> {
    match bytes.split_first()? {
        (&FORM_TEXT_V1, text) => std::str::from_utf8(text).is_ok().then_some((text, 0)),
        (&FORM_TEXT_V1_INDEXED, rest) => {
            let (len, body) = rest.split_first_chunk::<4>()?;
            let text = body.get(..u32::from_le_bytes(*len) as usize)?;
            let index_len = u32::try_from(body.len() - text.len()).ok()?;
            (index_len > 0 && std::str::from_utf8(text).is_ok()).then_some((body, index_len))
        }
        _ => None,
    }
}

/// The value of a JSON column (JS3, JS5): as given by an application, a text or bytes that a write validates and
/// normalizes; as read back, the document's normalized text (JS4), borrowed from the row or the index entry when it
/// can be (D11), and the navigation index (D1) it was stored with, if it has one, which navigation uses.
///
/// Two values are equal when their bytes are: a document read back equals one given with its normalized text.
#[derive(Clone)]
pub struct Json<'a> {
    /// The document's bytes, followed, for a value read back with a navigation index, by that index.
    bytes: Cow<'a, [u8]>,
    /// The length of the index at the end of `bytes`, 0 without one.
    index_len: u32,
    normalized: bool,
}

impl std::fmt::Debug for Json<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Json")
            .field("bytes", &self.as_bytes())
            .field("normalized", &self.normalized)
            .field("index_len", &self.index_len)
            .finish()
    }
}

impl PartialEq for Json<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl Eq for Json<'_> {}

impl std::hash::Hash for Json<'_> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_bytes().hash(state);
    }
}

impl<'a> Json<'a> {
    /// A document given as text, validated when it is written (JS3).
    pub fn new(text: impl Into<Cow<'a, str>>) -> Self {
        let bytes = match text.into() {
            Cow::Borrowed(text) => Cow::Borrowed(text.as_bytes()),
            Cow::Owned(text) => Cow::Owned(text.into_bytes()),
        };
        Json::from_bytes(bytes)
    }

    /// A document given as bytes, which may not be valid UTF-8, validated when it is written (JS3).
    pub fn from_bytes(bytes: impl Into<Cow<'a, [u8]>>) -> Self {
        Json {
            bytes: bytes.into(),
            index_len: 0,
            normalized: false,
        }
    }

    /// A normalized text, as read back or produced by [`normalize`].
    pub(crate) fn normalized(text: Cow<'a, str>) -> Self {
        let mut json = Json::new(text);
        json.normalized = true;
        json
    }

    /// A value read back from its stored form, as [`stored_parts`] gives it: its normalized text, followed by its
    /// navigation index (D1) of `index_len` bytes.
    pub(crate) fn stored(body: &'a [u8], index_len: u32) -> Self {
        Json {
            bytes: Cow::Borrowed(body),
            index_len,
            normalized: true,
        }
    }

    /// A test hook, not part of the interface (TJ22 and AC-TJ16 of the text and JSON conditions PRD): whether this value,
    /// read back, was stored with its navigation index D1.
    #[doc(hidden)]
    pub fn has_navigation_index(&self) -> bool {
        self.index_len > 0
    }

    /// A measurement hook, not part of the interface (TJ20): the bytes of the navigation index D1 this value, read back,
    /// was stored with, 0 without one.
    #[doc(hidden)]
    pub fn navigation_index_len(&self) -> usize {
        self.index_len as usize
    }

    /// The length of the document's bytes, before the index.
    fn text_len(&self) -> usize {
        self.bytes.len() - self.index_len as usize
    }

    /// The bytes of the document: as given, or its normalized text when it was read back.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.text_len()]
    }

    /// The normalized text of a document read back (JS4, JS5), or `None` for one given by the application and not
    /// yet written.
    pub fn text(&self) -> Option<&str> {
        if self.normalized {
            Some(std::str::from_utf8(self.as_bytes()).expect("a normalized JSON text is UTF-8"))
        } else {
            None
        }
    }

    /// The document of a value read back, to navigate it (JS6) and read its values (JS7), or `None` for one given by
    /// the application and not yet written.
    pub fn document(&self) -> Option<JsonValue<'_>> {
        document(&self.bytes, self.index_len, self.normalized)
    }

    /// The document of a value read back whose bytes are borrowed, with their lifetime, to navigate it without a copy;
    /// `None` for one whose bytes are owned or given by the application.
    pub(crate) fn borrowed_document(&self) -> Option<JsonValue<'a>> {
        match self.bytes {
            Cow::Borrowed(bytes) => document(bytes, self.index_len, self.normalized),
            Cow::Owned(_) => None,
        }
    }

    /// Whether this is a normalized text (read back), not a text given by the application.
    pub(crate) fn is_normalized(&self) -> bool {
        self.normalized
    }

    /// The value borrowing this one's bytes, without copying them.
    pub fn reborrow(&self) -> Json<'_> {
        Json {
            bytes: Cow::Borrowed(&self.bytes),
            index_len: self.index_len,
            normalized: self.normalized,
        }
    }

    /// The value with its bytes copied, so that it outlives what it borrowed.
    pub fn into_owned(self) -> Json<'static> {
        Json {
            bytes: Cow::Owned(self.bytes.into_owned()),
            index_len: self.index_len,
            normalized: self.normalized,
        }
    }
}

/// The document of the bytes `bytes` of a [`Json`] read back, whose last `index_len` are its navigation index.
fn document(bytes: &[u8], index_len: u32, normalized: bool) -> Option<JsonValue<'_>> {
    if !normalized {
        return None;
    }
    let (text, index) = bytes.split_at(bytes.len() - index_len as usize);
    let text = std::str::from_utf8(text).expect("a normalized JSON text is UTF-8");
    Some(JsonValue::stored(text, (index_len > 0).then_some(index)))
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::Json;

    #[test]
    fn values_with_the_same_bytes_are_equal_whether_given_or_read_back() {
        let read_back = Json::normalized(Cow::Borrowed("[1]"));
        assert_eq!(read_back, Json::new("[1]"));
        assert_eq!(read_back, Json::from_bytes(&b"[1]"[..]));
        assert_ne!(read_back, Json::new("[ 1 ]"));
    }
}
