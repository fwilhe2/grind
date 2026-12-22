// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Raw XML, where a document type cannot avoid it: escaping ([`esc`]) and finding where a tag
//! ([`tag_end`]) and an element ([`element_extent`], [`children`]) end. **\[GENERIC\]**

use std::ops::Range;

/// Escape a string for XML content or an attribute value, dropping what XML cannot carry.
///
/// XML 1.0 cannot represent most control characters, literally or as a reference, so they are
/// dropped, as are surrogates and `U+FFFE`/`U+FFFF`. Tab, newline and carriage return stay, the
/// last as `&#13;`, since a literal one is normalised away on reading (XML 1.0 §2.11, §3.3.3).
#[must_use]
pub fn esc(s: &str) -> String {
    let clean: String = s
        .chars()
        .filter(|c| matches!(*c, '\t' | '\n' | '\r' | ' '..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..))
        .collect();
    quick_xml::escape::escape(clean.as_str()).into_owned()
}

/// The qualified name in an element's start tag, as the document spelled it — `text:p` out of
/// `<text:p …>` — for finding the matching close tag in the raw bytes.
fn qualified_name(start_tag: &[u8]) -> Option<&[u8]> {
    let rest = start_tag.strip_prefix(b"<")?;
    let end = rest
        .iter()
        .position(|c| c.is_ascii_whitespace() || *c == b'/' || *c == b'>')
        .unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// Whether `bytes` at `at` is a tag for exactly this element — `<text:p>` but not `<text:page>`.
fn tag_at(bytes: &[u8], at: usize, tag: &[u8]) -> bool {
    if !bytes[at..].starts_with(tag) {
        return false;
    }
    // A qualified name ends where the tag does; without this, `<text:p` matches `<text:page`
    // and the extent runs to the wrong close.
    matches!(
        bytes.get(at + tag.len()),
        Some(c) if c.is_ascii_whitespace() || *c == b'/' || *c == b'>'
    )
}

/// How many bytes of `bytes` are a UTF-8 byte-order mark: 3 or 0. `quick-xml` skips a leading BOM
/// and reports positions from the byte after it, so anything recording where an element was must
/// add this back (`tdf117948_CollapseBeforeShape.ods`).
#[must_use]
pub(crate) fn bom_len(bytes: &[u8]) -> usize {
    if bytes.starts_with(b"\xEF\xBB\xBF") {
        3
    } else {
        0
    }
}

/// One past the `>` that ends the tag at `start`: the first outside a quoted value, which may hold
/// one as it is. **\[GENERIC\]**
#[must_use]
pub fn tag_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut quote = None;
    for (i, c) in bytes.get(start..)?.iter().enumerate() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (None, b'"' | b'\'') => quote = Some(c),
            (None, b'>') => return Some(start + i + 1),
            _ => {}
        }
    }
    None
}

/// The children of `element`, each as the span of its start tag and its full extent, up to the
/// first that does not end. **\[GENERIC\]**
#[must_use]
pub fn children(bytes: &[u8], element: Range<usize>) -> Vec<(Range<usize>, Range<usize>)> {
    let mut out = Vec::new();
    let mut at = tag_end(bytes, element.start).unwrap_or(element.end);
    while let Some(next) = bytes[at..element.end].iter().position(|c| *c == b'<') {
        let start = at + next;
        let Some(tag) = tag_end(bytes, start).map(|end| start..end) else {
            break;
        };
        // The element's own end tag names nothing, and ends this.
        let Some(extent) = element_extent(bytes, tag.clone()) else {
            break;
        };
        at = extent.end;
        out.push((tag, extent));
    }
    out
}

/// The full extent of an element in the bytes it was parsed from, given the span of its start tag.
/// **\[GENERIC\]**
///
/// The reader knows where an element began (`Attrs::span`); a writer replacing it in place needs
/// its end, found by scanning that one element. Nesting of the same name is counted. `None` when
/// there is no matching close, and the caller regenerates.
#[must_use]
pub fn element_extent(bytes: &[u8], start_tag: Range<usize>) -> Option<Range<usize>> {
    // Self-closed — `<text:p/>` — is the whole element already.
    if bytes.get(start_tag.end.checked_sub(2)?..start_tag.end)? == b"/>" {
        return Some(start_tag);
    }
    let name = qualified_name(bytes.get(start_tag.clone())?)?;
    let open: Vec<u8> = [b"<", name].concat();
    let close: Vec<u8> = [b"</", name].concat();

    let mut depth = 1usize;
    let mut at = start_tag.end;
    // Tag to tag: both patterns open with `<`.
    while let Some(next) = bytes.get(at..)?.iter().position(|&c| c == b'<') {
        at += next;
        if tag_at(bytes, at, &close) {
            depth -= 1;
            if depth == 0 {
                // Past the `>` that ends the close tag.
                let end = bytes[at..].iter().position(|c| *c == b'>')? + at + 1;
                return Some(start_tag.start..end);
            }
            at += close.len();
            continue;
        }
        if tag_at(bytes, at, &open) {
            // A self-closed nested element opens and closes at once.
            let end = tag_end(bytes, at)?;
            if !bytes[at..end].ends_with(b"/>") {
                depth += 1;
            }
            at = end;
            continue;
        }
        at += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_markup_characters_are_escaped() {
        assert_eq!(esc("a < b & c"), "a &lt; b &amp; c");
        assert_eq!(esc("\"quoted\""), "&quot;quoted&quot;");
    }

    #[test]
    fn control_characters_are_dropped_rather_than_referenced() {
        // `&#1;` is as ill-formed as a raw \x01, so there is nothing to escape *to*.
        assert_eq!(esc("a\u{1}b"), "ab");
        assert_eq!(esc("a\u{fffe}b"), "ab");
        // The three XML does allow survive — the carriage return as a numeric reference,
        // since a literal one is normalized away on the way back in.
        assert_eq!(esc("a\tb\nc\rd"), "a\tb\nc&#13;d");
    }

    #[test]
    fn a_tag_with_no_name_names_nothing() {
        assert_eq!(qualified_name(b"<a:b c=\"d\">"), Some(&b"a:b"[..]));
        assert_eq!(qualified_name(b"< a>"), None);
    }

    /// `start` is the span of the first start tag in `xml`, found the crude way a test may.
    fn extent(xml: &str) -> Option<(usize, usize)> {
        let bytes = xml.as_bytes();
        let end = xml.find('>')? + 1;
        let range = element_extent(bytes, 0..end)?;
        Some((range.start, range.end))
    }

    // The fixtures use a made-up `x:` vocabulary: this function knows no document type (R8).

    #[test]
    fn a_tag_ends_outside_its_quotes() {
        for (xml, end) in [
            ("<x:one>", Some(7)),
            (r#"<x:one a="1>0">2</x:one>"#, Some(15)),
            (r#"<x:one a='">' b="'>"/>"#, Some(22)),
            (r#"<x:one a=">"#, None),
        ] {
            assert_eq!(tag_end(xml.as_bytes(), 0), end, "{xml}");
        }
        assert_eq!(tag_end(b"<a><b>", 3), Some(6));
        let xml = r#"<x:one><x:one a="/>">b</x:one></x:one>tail"#;
        assert_eq!(extent(xml), Some((0, xml.len() - 4)));
    }

    #[test]
    fn children_are_found_with_their_extents() {
        let told = |xml: &str| -> Vec<(String, String)> {
            children(xml.as_bytes(), 1..xml.len() - 1)
                .into_iter()
                .map(|(tag, all)| (xml[tag].to_owned(), xml[all].to_owned()))
                .collect()
        };
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            told(r#"-<x:p a=">">t<x:c/> <x:c b="1"><x:p/></x:c></x:p>-"#),
            [
                pair("<x:c/>", "<x:c/>"),
                pair(r#"<x:c b="1">"#, r#"<x:c b="1"><x:p/></x:c>"#)
            ]
        );
        assert_eq!(told("-<x:p/>-"), []);
        assert_eq!(told("-<x:p>text</x:p>-"), []);
        assert_eq!(told("-<x:p><x:c></x:p>-"), [], "one that does not end");
        assert_eq!(told("-<x:p>-"), []);
        assert_eq!(told("-<x:p"), []);
    }

    #[test]
    fn a_self_closed_element_is_its_own_extent() {
        let xml = "<x:one/>after";
        assert_eq!(extent(xml), Some((0, 8)));
        assert_eq!(&xml[0..8], "<x:one/>");
    }

    #[test]
    fn an_element_runs_to_its_own_close_tag() {
        let xml = "<x:one>hello</x:one>after";
        let (a, b) = extent(xml).expect("found");
        assert_eq!(&xml[a..b], "<x:one>hello</x:one>");
    }

    /// The bug a bare `starts_with` would have: `<x:one` is a prefix of `<x:oneness`.
    #[test]
    fn a_longer_name_that_starts_the_same_is_not_a_match() {
        let xml = "<x:one>a<x:oneness/>b</x:one>tail";
        let (a, b) = extent(xml).expect("found");
        assert_eq!(&xml[a..b], "<x:one>a<x:oneness/>b</x:one>");
    }

    #[test]
    fn nesting_of_the_same_element_is_counted_rather_than_refused() {
        let xml = "<x:one>a<x:one>b</x:one>c</x:one>tail";
        let (a, b) = extent(xml).expect("found");
        assert_eq!(&xml[a..b], "<x:one>a<x:one>b</x:one>c</x:one>");
    }

    #[test]
    fn an_unclosed_element_is_none_rather_than_a_guess() {
        // Malformed enough that there is no matching close: the caller regenerates instead of
        // splicing tangled bytes.
        assert_eq!(extent("<x:one>never closed"), None);
    }

    #[test]
    fn a_self_closed_element_of_the_same_name_inside_opens_nothing() {
        let xml = "<x:one>a<x:one/>b</x:one>tail";
        let (a, b) = extent(xml).expect("found");
        assert_eq!(&xml[a..b], "<x:one>a<x:one/>b</x:one>");
    }

    #[test]
    fn a_tag_without_a_name_has_no_extent() {
        assert_eq!(extent("<>a</b>"), None);
        assert_eq!(bom_len(b"\xEF\xBB\xBF<x/>"), 3);
        assert_eq!(bom_len(b"<x/>"), 0);
    }

    #[test]
    fn a_prefix_is_whatever_the_document_used() {
        // §8.1 in reverse: dispatch resolves prefixes, this one has to match the bytes.
        let xml = "<zz:one>text</zz:one>tail";
        let (a, b) = extent(xml).expect("found");
        assert_eq!(&xml[a..b], "<zz:one>text</zz:one>");
    }
}
