//! The navigation index D1 of a stored JSON value (TJ24 of the text and JSON conditions PRD; document 13 of the table
//! design, *Index (D1)*): the entries of the containers whose text spans more than [`SPAN`] bytes, so that reading a
//! property or a position jumps to it instead of scanning the text before it.
//!
//! ```text
//! index  = width:u8 (2 or 4) root:width entries      root: the position of the root's entry in the index
//! entry  = end:width count:width items                end: the position after the container's closing bracket
//! object item = name:width value:width child:width    sorted by the name's bytes in the normalized text
//! array item  = value:width child:width               in order
//! ```
//!
//! `name` is the position of the opening quote of a property's name, `value` that of the first byte of a value, both in
//! the text; `child` is the position of the value's own entry in the index, or 0 when it has none (a container of at
//! most [`SPAN`] bytes, whose own containers are smaller still, or another value). Children are written before their
//! parents. `width` is 2 when the text and the index are both at most 65,535 bytes, else 4.
//!
//! The index is a function of the text (document 13, I8): [`build`] gives the same bytes for the same text, and
//! nothing that is read changes with it (TJ24). Reading does not check it (L1 of the JSON columns PRD): a jump checks
//! that each position it reads is inside the index and the text and has the bytes it must have there, and the
//! navigation scans the text instead when one does not; so a damaged index never panics, never loops, and a jump costs
//! O(log n) reads of the index, n the members of the object, plus the scan of the value it reaches when that value has
//! no entry.

use std::cmp::Ordering;

use super::nav::{JsonValue, string_end, value_end};
use super::normalize::escaped;

/// A container gets an entry when its text spans more than this many bytes: the threshold that document 13 measured
/// (X4) and TJ24 fixes.
pub(crate) const SPAN: usize = 256;

/// The position of a value without a name: the `name` of an element of an array, which the index does not store.
const NO_NAME: usize = usize::MAX;

/// A member or element of a container, while [`build`] reads it.
#[derive(Clone, Copy)]
struct Item {
    name: usize,
    value: usize,
    /// The number of the value's entry, from 1, or 0 when it has none.
    child: usize,
}

/// A container with an entry, while [`build`] reads the text: its end, its class and where its items are in the
/// list of the items of the entries.
struct Built {
    end: usize,
    object: bool,
    items: std::ops::Range<usize>,
}

/// The navigation index of the normalized text `text`, or `None` when no container of it spans more than [`SPAN`]
/// bytes. One pass over the text, without recursion: the items of the open containers are kept on one stack, and a
/// container's are kept as its entry when it closes, if it spans more than [`SPAN`] bytes, or dropped.
pub(crate) fn build(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() <= SPAN {
        return None;
    }
    // The open containers: where each starts, whether it is an object and where its items start in `open_items`.
    let mut open: Vec<(usize, bool, usize)> = Vec::new();
    let mut open_items: Vec<Item> = Vec::new();
    let mut entries: Vec<Built> = Vec::new();
    let mut entry_items: Vec<Item> = Vec::new();
    let mut name = NO_NAME;
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        match byte {
            b'"' => {
                // A name is the string that opens a member: right after the `{` or the `,` of an object.
                let in_object = open.last().is_some_and(|&(_, object, _)| object);
                if in_object && matches!(bytes[i - 1], b'{' | b',') {
                    name = i;
                }
                i = string_end(bytes, i);
                continue;
            }
            b':' => open_items.push(Item {
                name,
                value: i + 1,
                child: 0,
            }),
            b',' if open.last().is_some_and(|&(_, object, _)| !object) => open_items.push(Item {
                name: NO_NAME,
                value: i + 1,
                child: 0,
            }),
            b'{' | b'[' => {
                open.push((i, byte == b'{', open_items.len()));
                if byte == b'[' && bytes.get(i + 1) != Some(&b']') {
                    open_items.push(Item {
                        name: NO_NAME,
                        value: i + 1,
                        child: 0,
                    });
                }
            }
            b'}' | b']' => {
                // A text that closes what it did not open is not normalized: it gets no index.
                let (start, object, first) = open.pop()?;
                let end = i + 1;
                if end - start > SPAN {
                    let own = &mut open_items[first..];
                    if object {
                        own.sort_unstable_by(|a, b| name_bytes(bytes, a).cmp(name_bytes(bytes, b)));
                    }
                    let at = entry_items.len();
                    entry_items.extend_from_slice(own);
                    entries.push(Built {
                        end,
                        object,
                        items: at..entry_items.len(),
                    });
                    // The item that holds this container is its parent's last, pushed right before it opened.
                    if let Some(parent) = first.checked_sub(1).and_then(|p| open_items.get_mut(p)) {
                        parent.child = entries.len();
                    }
                }
                open_items.truncate(first);
            }
            _ => {}
        }
        i += 1;
    }
    if entries.is_empty() || !open.is_empty() {
        return None;
    }
    Some(write(bytes.len(), &entries, &entry_items))
}

/// The bytes of the name of `item` between its quotes, as the text writes them: the name ends 2 bytes before its value,
/// at its closing quote and the colon.
fn name_bytes<'t>(bytes: &'t [u8], item: &Item) -> &'t [u8] {
    // Empty for a text that is not normalized, whose index is then of no use but harmless.
    let name = item.name.wrapping_add(1)..item.value.wrapping_sub(2);
    bytes.get(name).unwrap_or_default()
}

/// The index of the entries `entries`, the last the root's, with the width its positions need.
fn write(text_len: usize, entries: &[Built], items: &[Item]) -> Vec<u8> {
    let entry_len =
        |e: &Built, width: usize| width * (2 + e.items.len() * if e.object { 3 } else { 2 });
    let len = |width: usize| 1 + width + entries.iter().map(|e| entry_len(e, width)).sum::<usize>();
    let narrow = u16::MAX as usize;
    let width = if text_len <= narrow && len(2) <= narrow {
        2
    } else {
        4
    };
    let mut positions = Vec::with_capacity(entries.len());
    let mut at = 1 + width;
    for entry in entries {
        positions.push(at);
        at += entry_len(entry, width);
    }
    let mut index = Vec::with_capacity(at);
    let put = |index: &mut Vec<u8>, n: usize| {
        index.extend_from_slice(&(n as u32).to_le_bytes()[..width]);
    };
    index.push(width as u8);
    put(&mut index, *positions.last().expect("a root entry"));
    for entry in entries {
        put(&mut index, entry.end);
        put(&mut index, entry.items.len());
        for item in &items[entry.items.clone()] {
            if entry.object {
                put(&mut index, item.name);
            }
            put(&mut index, item.value);
            put(
                &mut index,
                item.child.checked_sub(1).map_or(0, |c| positions[c]),
            );
        }
    }
    debug_assert_eq!(index.len(), at);
    debug_assert!(text_len < (1 << 32));
    index
}

/// The entry of a container of a document in its navigation index: where it is in the index, and where the container
/// starts in the document's text, the `base` its positions are taken from to find them in the container's text.
#[derive(Clone, Copy)]
pub(super) struct Entry<'a> {
    index: &'a [u8],
    at: usize,
    base: usize,
}

/// The result of a jump that the index could make: the value, or `None` when the container has no such member or
/// element. A jump that the index cannot make, `None` in its place, makes the navigation scan.
type Jump<'a> = Option<Option<JsonValue<'a>>>;

impl<'a> Entry<'a> {
    /// The entry of the document whose text is `text` in its index `index`: its root's, when the index has a known width
    /// and its root's entry ends where the text does; `None` otherwise, so that the document is scanned.
    pub(super) fn root(text: &str, index: &'a [u8]) -> Option<Entry<'a>> {
        let (&width, _) = index.split_first()?;
        if width != 2 && width != 4 {
            return None;
        }
        let at = word(index, 1)?;
        let root = Entry { index, at, base: 0 };
        (at != 0 && root.end()? == text.len()).then_some(root)
    }

    fn width(&self) -> usize {
        usize::from(self.index[0])
    }

    /// The word at the position `at` of the index.
    fn word(&self, at: usize) -> Option<usize> {
        word(self.index, at)
    }

    /// The position after the container's closing bracket in the document.
    fn end(&self) -> Option<usize> {
        self.word(self.at)
    }

    /// The number of the container's items, after checking that they are all inside the index, each of `fields`
    /// words.
    fn count(&self, fields: usize) -> Option<usize> {
        let width = self.width();
        let count = self.word(self.at + width)?;
        let items = (count.checked_mul(fields * width)?).checked_add(self.at + 2 * width)?;
        (items <= self.index.len()).then_some(count)
    }

    /// The word `field` of the item `k` of `fields` words each.
    fn field(&self, k: usize, fields: usize, field: usize) -> Option<usize> {
        let width = self.width();
        self.word(self.at + 2 * width + (k * fields + field) * width)
    }

    /// The position in `text`, the container's text, of the position `position` of the document.
    fn local(&self, position: usize) -> Option<usize> {
        position.checked_sub(self.base)
    }

    /// The value of the property `name` of the object whose text is `text` and whose entry this is (JS2: compared with
    /// the decoded names, which the normalized text writes in one way only, so the name's normalized form is compared
    /// with the text's bytes).
    pub(super) fn member(&self, text: &'a str, name: &str) -> Jump<'a> {
        let key = escaped(name);
        let bytes = text.as_bytes();
        let (mut low, mut high) = (0, self.count(3)?);
        while low < high {
            let mid = low + (high - low) / 2;
            let at = self.local(self.field(mid, 3, 0)?)?;
            let value = self.local(self.field(mid, 3, 1)?)?;
            // The name: its quotes, then the colon before the value.
            if bytes.get(at) != Some(&b'"') || bytes.get(value.checked_sub(2)?..value)? != b"\":" {
                return None;
            }
            match bytes.get(at + 1..value - 2)?.cmp(key.as_bytes()) {
                Ordering::Less => low = mid + 1,
                Ordering::Greater => high = mid,
                Ordering::Equal => {
                    return self.value(text, value, self.field(mid, 3, 2)?).map(Some);
                }
            }
        }
        Some(None)
    }

    /// The element at `position` of the array whose text is `text` and whose entry this is.
    pub(super) fn element(&self, text: &'a str, position: usize) -> Jump<'a> {
        if position >= self.count(2)? {
            return Some(None);
        }
        let value = self.local(self.field(position, 2, 0)?)?;
        // An element follows the array's opening bracket or a comma.
        if !matches!(
            text.as_bytes().get(value.checked_sub(1)?),
            Some(b'[' | b',')
        ) {
            return None;
        }
        self.value(text, value, self.field(position, 2, 1)?)
            .map(Some)
    }

    /// The value that starts at `value` in `text`, with its entry at `child` in the index, or scanned when `child` is 0.
    fn value(&self, text: &'a str, value: usize, child: usize) -> Option<JsonValue<'a>> {
        if child == 0 {
            let end = value_end(text.as_bytes(), value);
            return text
                .get(value..end)
                .filter(|v| !v.is_empty())
                .map(JsonValue::new);
        }
        let entry = Entry {
            index: self.index,
            at: child,
            base: self.base + value,
        };
        let end = self.local(entry.end()?)?;
        let fragment = text.get(value..end)?;
        let closes = matches!(fragment.as_bytes(), [b'{', .., b'}'] | [b'[', .., b']']);
        closes.then(|| JsonValue::indexed(fragment, entry))
    }
}

/// The little-endian word of the index's width at `at`, `None` past its end.
fn word(index: &[u8], at: usize) -> Option<usize> {
    let width = usize::from(*index.first()?);
    let bytes = index.get(at..at.checked_add(width)?)?;
    let mut le = [0u8; 4];
    le.get_mut(..width)?.copy_from_slice(bytes);
    Some(u32::from_le_bytes(le) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An object of `members` members `"k<i>":<i>`, then `z`.
    fn object(members: usize) -> String {
        let body: Vec<String> = (0..members).map(|i| format!("\"k{i}\":{i}")).collect();
        format!("{{{},\"z\":true}}", body.join(","))
    }

    #[test]
    fn only_containers_over_the_span_get_an_entry() {
        assert_eq!(build("[1,2]"), None);
        let small = object(10);
        assert!(small.len() <= SPAN);
        assert_eq!(build(&small), None);
        // A text over the span without a container over it: a long string.
        assert_eq!(build(&format!("\"{}\"", "a".repeat(400))), None);
        let large = object(60);
        assert!(large.len() > SPAN);
        let index = build(&large).unwrap();
        // One entry, the root's: 61 members of 3 words, with its end and count.
        assert_eq!(index.len(), 1 + 2 + 2 * (2 + 61 * 3));
        let doc = JsonValue::stored(&large, Some(&index));
        assert_eq!(doc.get("z").map(|v| v.text()), Some("true"));
        assert_eq!(doc.get("k37").map(|v| v.text()), Some("37"));
        assert_eq!(doc.get("k"), None);
    }

    #[test]
    fn a_long_text_uses_four_byte_positions() {
        let text = format!("[{}]", vec!["\"aaaaaaaaaa\""; 7_000].join(","));
        assert!(text.len() > usize::from(u16::MAX));
        let index = build(&text).unwrap();
        assert_eq!(index[0], 4);
        let doc = JsonValue::stored(&text, Some(&index));
        assert_eq!(doc.element(6_999).map(|v| v.text()), Some("\"aaaaaaaaaa\""));
        assert_eq!(doc.element(7_000), None);
    }

    /// A damaged index never panics and never loops: every byte of it changed, navigation terminates.
    #[test]
    fn navigation_with_a_damaged_index_terminates() {
        let inner: Vec<String> = (0..30)
            .map(|i| format!("{{\"a\":{i},\"b\":[{i},\"x\"]}}"))
            .collect();
        let text = format!(
            "{{\"l\":[{}],\"m\":{},\"z\":1}}",
            inner.join(","),
            object(40)
        );
        let index = build(&text).unwrap();
        for at in 0..index.len() {
            for byte in [0u8, 1, 2, 4, 0x7f, 0xff] {
                let mut damaged = index.clone();
                damaged[at] = byte;
                let doc = JsonValue::stored(&text, Some(&damaged));
                for pointer in ["/z", "/l/29/b/1", "/m/k39", "/m/z", "/l/3", "/q", "/l/30"] {
                    let _ = doc.pointer(pointer);
                }
            }
        }
        // An index cut short, or of another text, is not used.
        for len in 0..index.len() {
            let doc = JsonValue::stored(&text, Some(&index[..len]));
            assert_eq!(doc.pointer("/m/k39").unwrap().map(|v| v.text()), Some("39"));
        }
        let other = build(&object(80));
        let doc = JsonValue::stored(&text, other.as_deref());
        assert_eq!(doc.pointer("/z").unwrap().map(|v| v.text()), Some("1"));
    }
}
