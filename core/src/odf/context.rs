// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The element-context stack. **\[GENERIC\]**
//!
//! A streaming parser driving a stack of per-element contexts, dispatched by resolved `(namespace,
//! local-name)` (`doc/ods-format.md` §8). A context that does not recognise a child returns
//! `None`, and the driver pushes [`Ignore`] for that element and its whole subtree, so unknown
//! elements, attributes and vendor namespaces are inert by construction. `text` defaults to a
//! no-op as well, so the whitespace between elements is discarded without a special pass.

use std::io::BufRead;

use quick_xml::NsReader;
use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::ResolveResult;

use super::names::{Name, Ns};
use crate::{Error, Result};

/// Resolved attributes of one element.
///
/// ponytail: owned strings per element rather than borrowed from the parse buffer — an allocation
/// per attribute, in exchange for no lifetimes through every context. Revisit only if a profile
/// blames it.
#[derive(Debug, Default)]
pub struct Attrs {
    items: Vec<(Name, String)>,
    span: std::ops::Range<usize>,
}

impl Attrs {
    /// Where this element's start tag sits in the bytes being parsed, so a writer can splice a
    /// cell back into its place (R6). For an `Event::Empty` this is the whole element; for an
    /// `Event::Start`, the start tag only.
    #[must_use]
    pub fn span(&self) -> std::ops::Range<usize> {
        self.span.clone()
    }

    /// Every attribute's name, in document order — for a reader asking whether an element says
    /// anything beyond what it reads.
    pub fn names(&self) -> impl Iterator<Item = &Name> {
        self.items.iter().map(|(name, _)| name)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&Name, &str)> {
        self.items
            .iter()
            .map(|(name, value)| (name, value.as_str()))
    }

    #[must_use]
    pub fn get(&self, ns: Ns, local: &str) -> Option<&str> {
        self.items
            .iter()
            .find(|(n, _)| n.is(ns, local))
            .map(|(_, v)| v.as_str())
    }

    /// First of several accepted spellings of the same idea — a value type is written both
    /// `office:value-type` and `calcext:value-type` (§9).
    #[must_use]
    pub fn get_any(&self, candidates: &[(Ns, &str)]) -> Option<&str> {
        candidates
            .iter()
            .find_map(|(ns, local)| self.get(*ns, local))
    }

    /// A count attribute such as `table:number-columns-repeated`. Missing or unparseable is 1, and
    /// anything over `limit` is clamped: a file claiming 4 000 000 000 repeats would otherwise
    /// exhaust memory (§9).
    #[must_use]
    pub fn count(&self, ns: Ns, local: &str, limit: u32) -> u32 {
        self.get(ns, local)
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(1)
            .clamp(1, i64::from(limit)) as u32
    }
}

/// One element's handler. All callbacks default to doing nothing, which is what makes
/// unrecognised input inert.
pub trait Context<S> {
    /// Return `Some(child)` to handle a recognised child element. Returning `None` makes
    /// the driver install [`Ignore`], swallowing that element's entire subtree.
    fn start_child(
        &mut self,
        _name: &Name,
        _attrs: &Attrs,
        _sink: &mut S,
    ) -> Option<Box<dyn Context<S>>> {
        None
    }

    /// Character data. Default no-op — this is why indentation is not cell content.
    fn text(&mut self, _text: &str, _sink: &mut S) {}

    fn end(&mut self, _sink: &mut S) {}
}

/// The handler for everything we do not recognise. Deliberately empty.
pub struct Ignore;

impl<S> Context<S> for Ignore {}

/// How deep the element stack may go before we call the document malformed. Guards against
/// a crafted file nesting until the box allocations exhaust memory.
const MAX_DEPTH: usize = 256;

fn collect_attrs<R: BufRead>(
    reader: &NsReader<R>,
    e: &BytesStart,
    span: std::ops::Range<usize>,
) -> Result<Attrs> {
    let mut items = Vec::new();
    for attr in e.attributes() {
        // A malformed attribute is not worth failing a document over; skip it.
        let Ok(attr) = attr else { continue };
        let (rr, local) = reader.resolver().resolve_attribute(attr.key);
        let ns = match rr {
            ResolveResult::Bound(n) => Ns::from_uri(n.as_ref()),
            // Unprefixed attributes are in no namespace at all — not the default one.
            _ => Ns::Other,
        };
        // XML attribute-value normalization (§3.3.3): entity references resolved, literal
        // tabs and newlines folded to spaces. ODF documents carry no XML declaration saying
        // 1.1, so 1.0's rules are the ones that apply.
        let Ok(value) = attr.normalized_value(XmlVersion::Implicit1_0) else {
            continue;
        };
        items.push((Name::new(ns, local.as_ref()), value.into_owned()));
    }
    Ok(Attrs { items, span })
}

fn resolved_name<R: BufRead>(reader: &NsReader<R>, e: &BytesStart) -> Name {
    let (rr, local) = reader.resolver().resolve_element(e.name());
    let ns = match rr {
        ResolveResult::Bound(n) => Ns::from_uri(n.as_ref()),
        _ => Ns::Other,
    };
    Name::new(ns, local.as_ref())
}

/// Replace every byte that is not part of valid UTF-8 with `?`, one byte for one byte, so a
/// document with a stray byte (a fuzzer's corpus file, `ofz64109-1.fodt`) still loads.
/// Length-preserving because [`Attrs::span`] indexes into the original bytes; `U+FFFD` is three
/// bytes.
fn repair_utf8(bytes: &mut [u8]) {
    let mut at = 0;
    while let Err(e) = std::str::from_utf8(&bytes[at..]) {
        let start = at + e.valid_up_to();
        // `None` means the input ends mid-sequence: everything left is unusable.
        let len = e.error_len().unwrap_or(bytes.len() - start);
        bytes[start..start + len].fill(b'?');
        at = start + len;
    }
}

/// Whether `error`, met where `rest` begins, is the input ending inside a piece of markup. One that
/// opens again further on is not: something in the middle is broken, and what follows it is there.
fn breaks_off(error: &quick_xml::Error, rest: &[u8]) -> bool {
    let ended = matches!(
        error,
        quick_xml::Error::Syntax(_)
            | quick_xml::Error::IllFormed(quick_xml::errors::IllFormedError::UnclosedReference)
    );
    ended && !rest.iter().skip(1).any(|&byte| byte == b'<')
}

/// XML that [`parse`] found [`Error::CutShort`], up to its last whole piece of markup or text and
/// with every element still open closed.
#[must_use]
pub fn mend(bytes: &[u8]) -> Vec<u8> {
    let mut whole = bytes.to_vec();
    if let Err(e) = std::str::from_utf8(bytes)
        && e.error_len().is_none()
    {
        // The cut went through a character.
        whole.truncate(e.valid_up_to());
    }
    let mut readable = whole.clone();
    repair_utf8(&mut readable);
    let mut reader = quick_xml::Reader::from_reader(readable.as_slice());
    let shift = super::xml::bom_len(&readable);
    let (mut open, mut end) = (Vec::new(), shift);
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => open.push(e.name().as_ref().to_owned()),
            Ok(Event::End(_)) => drop(open.pop()),
            Ok(Event::Eof) | Err(_) => break,
            Ok(_) => {}
        }
        end = reader.buffer_position() as usize + shift;
    }
    whole.truncate(end);
    for name in open.iter().rev() {
        whole.extend_from_slice(b"</");
        whole.extend_from_slice(name.as_ref());
        whole.push(b'>');
    }
    whole
}

/// Drive `root` over the XML in `input`, mutating `sink`. Input that ends before its elements do is
/// read as far as it goes, and then [`Error::CutShort`].
pub fn parse<R: BufRead, S>(mut input: R, root: Box<dyn Context<S>>, sink: &mut S) -> Result<()> {
    // Read it all up front rather than streaming: every caller already holds the whole part in
    // memory (a `content.xml` out of a zip, or a flat document's bytes), and [`repair_utf8`]
    // has to see a whole sequence at a time to know whether it is broken.
    let mut input_bytes = Vec::new();
    input.read_to_end(&mut input_bytes)?;
    repair_utf8(&mut input_bytes);

    let mut reader = NsReader::from_reader(input_bytes.as_slice());
    let config = reader.config_mut();
    config.trim_text(false);
    // Entity expansion is off by default in quick-xml, so the billion-laughs class of
    // attack does not apply. Depth is bounded below.

    let mut stack: Vec<Box<dyn Context<S>>> = vec![root];
    let mut buf = Vec::new();
    // Positions as indices into `input_bytes`, a byte-order mark included (`xml::bom_len`).
    let shift = super::xml::bom_len(&input_bytes);

    loop {
        // Where this event begins, for [`Attrs::span`]. `buffer_position` after a read points
        // just past the event, so the previous one's end is this one's start — and because
        // `trim_text` is off, the whitespace between two elements arrives as its own `Text`
        // event rather than being folded into the next element's span.
        let from = reader.buffer_position() as usize + shift;
        let event = match reader.read_event_into(&mut buf) {
            Ok(event) => event,
            Err(e) if stack.len() > 1 && breaks_off(&e, &input_bytes[from..]) => break,
            Err(e) => return Err(Error::Xml(e.to_string())),
        };
        let span = from..reader.buffer_position() as usize + shift;

        match event {
            Event::Start(e) => {
                if stack.len() >= MAX_DEPTH {
                    return Err(Error::Xml(format!(
                        "element nesting deeper than {MAX_DEPTH}"
                    )));
                }
                let name = resolved_name(&reader, &e);
                let attrs = collect_attrs(&reader, &e, span)?;
                let child = stack
                    .last_mut()
                    .expect("stack never empties")
                    .start_child(&name, &attrs, sink)
                    .unwrap_or_else(|| Box::new(Ignore));
                stack.push(child);
            }
            // `<table:table-cell/>` — start and end in one event, and by far the most
            // common element in a sheet.
            Event::Empty(e) => {
                let name = resolved_name(&reader, &e);
                let attrs = collect_attrs(&reader, &e, span)?;
                if let Some(mut child) = stack
                    .last_mut()
                    .expect("stack never empties")
                    .start_child(&name, &attrs, sink)
                {
                    child.end(sink);
                }
            }
            Event::End(_) => {
                // Guard the root: a stray close tag must not empty the stack.
                if stack.len() > 1 {
                    let mut done = stack.pop().expect("checked len");
                    done.end(sink);
                }
            }
            Event::Text(t) => {
                // Line endings are normalized (XML 1.0 §2.11) — a document written on
                // Windows must not put a stray `\r` into a cell. Entity references are not
                // in here at all: the parser hands each one over as its own `GeneralRef`.
                let text = t.xml10_content();
                if !text.is_empty() {
                    stack
                        .last_mut()
                        .expect("stack never empties")
                        .text(&text, sink);
                }
            }
            // `&amp;`, `&#10;` — each a character of the content, handed to the same `text`
            // callback. An entity this parser cannot resolve is dropped rather than fatal (§9).
            Event::GeneralRef(r) => {
                let resolved = match r.resolve_char_ref() {
                    Ok(Some(c)) => Some(c.to_string()),
                    Ok(None) => quick_xml::escape::resolve_predefined_entity(&r).map(str::to_owned),
                    Err(_) => None,
                };
                if let Some(text) = resolved {
                    stack
                        .last_mut()
                        .expect("stack never empties")
                        .text(&text, sink);
                }
            }
            Event::CData(t) => {
                // CDATA is verbatim by definition: no entity references inside it.
                stack
                    .last_mut()
                    .expect("stack never empties")
                    .text(&t.into_inner(), sink);
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }

    // Close anything the document left open rather than discarding its content.
    let cut_short = stack.len() > 1;
    while stack.len() > 1 {
        let mut done = stack.pop().expect("checked len");
        done.end(sink);
    }
    if let Some(mut root) = stack.pop() {
        root.end(sink);
    }
    if cut_short {
        return Err(Error::CutShort);
    }
    Ok(())
}

/// Character data as ODF reads it (Part 3 §6.1.2): a run of white space is one space, none where
/// `spaced` says one came before or a paragraph opens. `spaced` is left for the data after it.
#[must_use]
pub fn white_space<'a>(text: &'a str, spaced: &mut bool) -> std::borrow::Cow<'a, str> {
    let blank = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n');
    let opened = *spaced;
    if let Some(last) = text.chars().next_back() {
        *spaced = blank(last);
    }
    let plain = !text.contains(['\t', '\r', '\n']) && !text.contains("  ");
    if plain && !(opened && text.starts_with(' ')) {
        return text.into();
    }
    let mut before = opened;
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if !blank(c) {
            out.push(c);
        } else if !before {
            out.push(' ');
        }
        before = blank(c);
    }
    out.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::assert_matches;

    /// The contexts below use a made-up `x:` vocabulary rather than a real ODF one, and
    /// deliberately: nothing in this module knows a document type (R8).
    #[derive(Default)]
    struct Collect;

    impl Context<String> for Collect {
        fn start_child(
            &mut self,
            _name: &Name,
            _attrs: &Attrs,
            _sink: &mut String,
        ) -> Option<Box<dyn Context<String>>> {
            Some(Box::new(Collect))
        }

        fn text(&mut self, text: &str, sink: &mut String) {
            sink.push_str(text);
        }
    }

    fn text_of(xml: &str) -> String {
        let mut out = String::new();
        parse(xml.as_bytes(), Box::new(Collect), &mut out).expect("parses");
        out
    }

    /// An entity reference is a character of the document, and arrives from the parser as its
    /// own event: the run it sits between must not lose it.
    /// Wherever a document is cut, what is left can be closed off into XML that is whole; one broken
    /// in the middle is not taken for one that ends there.
    #[test]
    fn a_document_cut_anywhere_is_mended() {
        let read = |bytes: &[u8]| parse(bytes, Box::new(Collect), &mut String::new());
        let whole = "\u{feff}<?xml version=\"1.0\"?><a x=\"1 > 0\"><b>größer &amp; <c/>€</b><!-- n --><b y='2'>z</b></a>";
        assert!(read(whole.as_bytes()).is_ok());
        let begins = whole.find("\"><b>").unwrap() + 2;
        for cut in begins..whole.len() {
            let part = &whole.as_bytes()[..cut];
            assert_matches!(read(part), Err(Error::CutShort), "cut at {cut}");
            let mended = mend(part);
            assert!(std::str::from_utf8(&mended).is_ok(), "cut at {cut}");
            assert!(
                read(&mended).is_ok(),
                "cut at {cut}: {}",
                String::from_utf8_lossy(&mended)
            );
        }
        for broken in [
            "<a><b x=\"1><c/></b></a>",
            "<a><b></a>",
            "<a><b <c/></b></a>",
        ] {
            assert_matches!(read(broken.as_bytes()), Err(Error::Xml(_)), "{broken}");
        }
    }

    #[test]
    fn white_space_is_one_space_and_none_after_another() {
        let read = |pieces: &[&str], opened: bool| -> Vec<String> {
            let mut spaced = opened;
            (pieces.iter())
                .map(|piece| white_space(piece, &mut spaced).into_owned())
                .collect()
        };
        assert_eq!(read(&["  a \n\t b\r\n"], true), ["a b "]);
        assert_eq!(read(&["  a"], false), [" a"]);
        assert_eq!(read(&[" a"], true), ["a"]);
        assert_eq!(read(&["a ", " b", "", " c"], true), ["a ", "b", "", " c"]);
        assert_eq!(read(&["a ", "", " b"], true), ["a ", "", "b"]);
        assert_eq!(
            read(&["a\u{a0} \u{a0}\u{3000}"], true),
            ["a\u{a0} \u{a0}\u{3000}"]
        );
    }

    #[test]
    fn an_entity_reference_is_content_and_not_markup() {
        assert_eq!(text_of("<x:p>a&amp;b</x:p>"), "a&b");
        assert_eq!(text_of("<x:p>&quot;𧌒&quot;</x:p>"), "\"𧌒\"");
        assert_eq!(text_of("<x:p>a&#10;b&#x41;</x:p>"), "a\nbA");
        // Undefined without a DTD, and §9 says the document still loads without it.
        assert_eq!(text_of("<x:p>a&nosuch;b</x:p>"), "ab");
    }

    /// Each start, text and end, at its depth, as `parse` drives the contexts.
    struct Record(usize);

    impl Context<Vec<String>> for Record {
        fn start_child(
            &mut self,
            name: &Name,
            attrs: &Attrs,
            sink: &mut Vec<String>,
        ) -> Option<Box<dyn Context<Vec<String>>>> {
            let listed: Vec<String> = attrs
                .names()
                .map(|n| {
                    format!(
                        "{:?}:{}={}",
                        n.ns,
                        n.local,
                        attrs.get(n.ns, &n.local).unwrap()
                    )
                })
                .collect();
            sink.push(format!(
                "{} {:?}:{} {listed:?} {:?}",
                self.0,
                name.ns,
                name.local,
                attrs.span()
            ));
            (name.local != "skip").then(|| Box::new(Record(self.0 + 1)) as Box<_>)
        }

        fn text(&mut self, text: &str, sink: &mut Vec<String>) {
            sink.push(format!("{} text {text}", self.0));
        }

        fn end(&mut self, sink: &mut Vec<String>) {
            sink.push(format!("{} end", self.0));
        }
    }

    fn recorded(xml: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        let read = parse(xml, Box::new(Record(0)), &mut out);
        assert_matches!(read, Ok(()) | Err(Error::CutShort));
        out
    }

    #[test]
    fn every_element_reaches_its_context_in_order_with_its_namespace_and_place() {
        let xml = "\u{feff}<o:a xmlns:o=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
                   o:v=\"1\" w=\"2\"><o:b/><x>t<![CDATA[<c>]]></x><skip>gone</skip></o:a>";
        let bytes = xml.as_bytes();
        let got = recorded(bytes);
        assert_eq!(
            got,
            [
                "0 Office:a [\"Other:o=urn:oasis:names:tc:opendocument:xmlns:office:1.0\", \"Office:v=1\", \"Other:w=2\"] 3..81",
                "1 Office:b [] 81..87",
                "2 end",
                "1 Other:x [] 87..90",
                "2 text t",
                "2 text <c>",
                "2 end",
                "1 Other:skip [] 110..116",
                "1 end",
                "0 end",
            ]
        );
        assert_eq!(&bytes[81..87], b"<o:b/>");
        assert_eq!(&bytes[110..116], b"<skip>");
    }

    #[test]
    fn what_a_document_leaves_open_is_closed_innermost_first() {
        assert_eq!(
            recorded(b"<a><b>t"),
            [
                "0 Other:a [] 0..3",
                "1 Other:b [] 3..6",
                "2 text t",
                "2 end",
                "1 end",
                "0 end"
            ]
        );
    }

    #[test]
    fn attributes_are_read_by_name_and_counted_within_bounds() {
        let attrs = Attrs {
            items: vec![
                (Name::new(Ns::Style, "a"), "3".into()),
                (Name::new(Ns::Office, "b"), " 7 ".into()),
                (Name::new(Ns::Office, "c"), "x".into()),
                (Name::new(Ns::Office, "d"), "0".into()),
                (Name::new(Ns::Office, "e"), "99".into()),
            ],
            span: 0..0,
        };
        assert_eq!(attrs.get(Ns::Style, "a"), Some("3"));
        assert_eq!(attrs.get(Ns::Office, "a"), None);
        assert_eq!(
            attrs.get_any(&[(Ns::Office, "a"), (Ns::Office, "c"), (Ns::Style, "a")]),
            Some("x")
        );
        assert_eq!(attrs.get_any(&[(Ns::Fo, "a")]), None);
        let count =
            |local| attrs.count(if local == "a" { Ns::Style } else { Ns::Office }, local, 10);
        assert_eq!(
            ["a", "b", "c", "d", "e", "f"].map(count),
            [3, 7, 1, 1, 10, 1]
        );
    }

    #[test]
    fn a_stray_byte_costs_that_byte_and_not_the_document() {
        let mut bytes = b"<x:p>a\xffb</x:p>".to_vec();
        let mut out = String::new();
        parse(bytes.as_slice(), Box::new(Collect), &mut out).expect("parses");
        assert_eq!(out, "a?b");

        // Length-preserving, byte for byte — R6's spans index the caller's original bytes.
        let before = bytes.len();
        repair_utf8(&mut bytes);
        assert_eq!(bytes.len(), before);
        // A truncated multi-byte sequence at the very end goes the same way.
        let mut cut = "é".as_bytes()[..1].to_vec();
        repair_utf8(&mut cut);
        assert_eq!(cut, b"?");
        let mut tail = b"ab\xc3".to_vec();
        repair_utf8(&mut tail);
        assert_eq!(tail, b"ab?");
        // A broken sequence two bytes long, and a stray byte right after it.
        let mut both = b"abc\xe2\x82\xff".to_vec();
        repair_utf8(&mut both);
        assert_eq!(both, b"abc???");
    }
}
