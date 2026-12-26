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

/// One attribute of a start tag, as the file spells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spelled<'t> {
    pub name: &'t str,
    /// The value, escaped as it is there and without its quotes.
    pub value: &'t str,
    /// From the name to the closing quote.
    pub range: Range<usize>,
}

/// The attributes of the start tag at the front of `tag`, or of a tag's attributes alone, up to
/// the end of the tag or the first thing that is none. **\[GENERIC\]**
///
/// A search for `name="` misses `name = "…"` and finds what a value only quotes; this does neither.
pub fn attributes(tag: &str) -> impl Iterator<Item = Spelled<'_>> {
    // Bytes, and offsets only of ASCII ones, for a save asks this of every cell.
    let bytes = tag.as_bytes();
    let skip = move |at: usize, over: fn(&u8) -> bool| {
        at + bytes[at..].iter().take_while(|c| over(c)).count()
    };
    let named =
        |c: &u8| !c.is_ascii_whitespace() && !matches!(c, b'=' | b'<' | b'>' | b'"' | b'\'');
    let mut at = if tag.starts_with('<') {
        skip(1, |c| !c.is_ascii_whitespace() && *c != b'>')
    } else {
        0
    };
    std::iter::from_fn(move || {
        let start = skip(at, u8::is_ascii_whitespace);
        let end = skip(start, named);
        let equals = skip(end, u8::is_ascii_whitespace);
        if start == end || bytes.get(equals) != Some(&b'=') {
            return None;
        }
        let open = skip(equals + 1, u8::is_ascii_whitespace);
        let quote = *bytes.get(open).filter(|c| matches!(c, b'"' | b'\''))?;
        let value = open + 1;
        let close = value + bytes[value..].iter().position(|c| *c == quote)?;
        at = close + 1;
        Some(Spelled {
            name: &tag[start..end],
            value: &tag[value..close],
            range: start..at,
        })
    })
}

/// The value of the attribute `name` of a start tag, escaped as it is there. **\[GENERIC\]**
#[must_use]
pub fn attribute<'t>(tag: &'t str, name: &str) -> Option<&'t str> {
    // Most tags asked have none, which a search says sooner than the walk.
    let mut all = tag.contains(name).then(|| attributes(tag))?;
    all.find(|a| a.name == name).map(|a| a.value)
}

/// The value of the first attribute whose qualified name ends with `suffix`
/// (`:number-columns-repeated`), whatever prefix the file spells it with. **\[GENERIC\]**
#[must_use]
pub fn attribute_ending<'t>(tag: &'t str, suffix: &str) -> Option<&'t str> {
    let mut all = tag.contains(suffix).then(|| attributes(tag))?;
    all.find(|a| a.name.ends_with(suffix)).map(|a| a.value)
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
    fn attributes_are_found_however_they_are_spelled() {
        let told = |tag| -> Vec<(&str, &str, &str)> {
            attributes(tag)
                .map(|a| (a.name, a.value, &tag[a.range]))
                .collect()
        };
        assert_eq!(
            told("<x:a b = \"1\"\n  x:c\n=\n'2 > \" b=\"9\"' d=\"\"/><x:e f=\"3\"/>"),
            [
                ("b", "1", "b = \"1\""),
                ("x:c", "2 > \" b=\"9\"", "x:c\n=\n'2 > \" b=\"9\"'"),
                ("d", "", "d=\"\""),
            ]
        );
        // A tag's attributes alone, as the writers keep them.
        assert_eq!(told(" b='1' c=\"2\"").len(), 2);
        for none in [
            "",
            "<x:a",
            "<x:a>",
            "<x:a/>b=\"1\"",
            "<x:a b=1>",
            "<x:a b=\"1>",
            "<x:a b>",
        ] {
            assert_eq!(told(none), [], "{none}");
        }
        let tag = "<x:a y=\"x:b='1'\" x:bb=\"2\" z:b = '3'>";
        assert_eq!(attribute(tag, "x:b"), None);
        assert_eq!(attribute(tag, "z:b"), Some("3"));
        assert_eq!(attribute_ending(tag, ":b"), Some("3"));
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
