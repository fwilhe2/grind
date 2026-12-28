// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Carrying what the model does not own through a save that regenerates. **\[GENERIC\]**
//!
//! Saving never makes an existing ODF file worse. When an edit cannot be spliced, a writer
//! regenerates the parts its model owns, and this module merges them into the file they came from:
//!
//! * [`merge`] keeps the original's prolog, root start tag and every top-level part verbatim, and
//!   takes from the generated document only `office:body` and the children of
//!   `office:automatic-styles`, `office:styles` and `office:font-face-decls`, declaring any
//!   namespace they need.
//! * [`repackage`] does the same for a zip: every original entry survives, `content.xml` is the
//!   merged content, and the manifest keeps the original's entries.
//!
//! Nothing here understands a master page; the only vocabulary it knows is the document envelope
//! (`office:`) and a style's identity (`style:name`, `style:family`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::io::{Cursor, Write};
use std::ops::Range;

use quick_xml::NsReader;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::ResolveResult;

use super::names::Ns;
use crate::{Error, Result};

/// One element at depth one or two of a document, found by [`scan`].
#[derive(Clone, Debug)]
pub(crate) struct Node {
    /// 1 for a child of the root, 2 for a grandchild.
    pub(crate) depth: u8,
    /// Index of the depth-one node holding a depth-two one.
    pub(crate) parent: Option<usize>,
    pub(crate) ns: Ns,
    pub(crate) local: String,
    /// `style:name` and `style:family`, which together are a style's identity.
    pub(crate) name: Option<String>,
    pub(crate) family: Option<String>,
    /// The start tag alone.
    pub(crate) start: Range<usize>,
    /// Start tag through end tag (equal to `start` when self-closed).
    pub(crate) range: Range<usize>,
}

impl Node {
    fn is(&self, ns: Ns, local: &str) -> bool {
        self.ns == ns && self.local == local
    }

    /// What makes two style declarations "the same one" for a merge.
    pub(crate) fn key(&self) -> (Ns, &str, Option<&str>, Option<&str>) {
        (
            self.ns,
            self.local.as_str(),
            self.name.as_deref(),
            self.family.as_deref(),
        )
    }
}

/// The root element and the two levels below it.
#[derive(Debug)]
pub(crate) struct Tree {
    /// The root's start tag.
    pub(crate) root_start: Range<usize>,
    /// The root's end tag.
    pub(crate) root_end: Range<usize>,
    /// `xmlns:prefix="uri"` declarations on the root, in order.
    pub(crate) declarations: Vec<(String, String)>,
    pub(crate) nodes: Vec<Node>,
}

impl Tree {
    pub(crate) fn top(&self) -> impl Iterator<Item = (usize, &Node)> {
        self.nodes.iter().enumerate().filter(|(_, n)| n.depth == 1)
    }

    fn find_top(&self, local: &str) -> Option<(usize, &Node)> {
        self.top().find(|(_, n)| n.is(Ns::Office, local))
    }

    pub(crate) fn children(&self, parent: usize) -> impl Iterator<Item = &Node> {
        self.nodes
            .iter()
            .filter(move |n| n.depth == 2 && n.parent == Some(parent))
    }

    fn binding(&self, prefix: &str) -> Option<&str> {
        self.declarations
            .iter()
            .find(|(p, _)| p == prefix)
            .map(|(_, uri)| uri.as_str())
    }
}

fn resolve(reader: &NsReader<&[u8]>, e: &BytesStart) -> (Ns, String) {
    let (rr, local) = reader.resolver().resolve_element(e.name());
    let ns = match rr {
        ResolveResult::Bound(n) => Ns::from_uri(n.as_ref()),
        _ => Ns::Other,
    };
    (ns, local.as_ref().to_owned())
}

fn style_attribute(reader: &NsReader<&[u8]>, e: &BytesStart, wanted: &str) -> Option<String> {
    e.attributes().flatten().find_map(|attr| {
        let (rr, local) = reader.resolver().resolve_attribute(attr.key);
        let bound_style =
            matches!(rr, ResolveResult::Bound(n) if Ns::from_uri(n.as_ref()) == Ns::Style);
        (bound_style && local.as_ref() == wanted).then(|| attr.value.to_string())
    })
}

/// The root and its first two levels, with every byte range. `None` for anything that is not
/// a well-formed document with one root — a merge never guesses.
pub(crate) fn scan(bytes: &[u8]) -> Option<Tree> {
    scan_until(bytes, |_| false)
}

/// [`scan`] no further than the end of the root's child `office:local`, which in a large document
/// is mostly far ahead of its end; all of a document without one.
fn scan_through(bytes: &[u8], local: &str) -> Option<Tree> {
    scan_until(bytes, |closed| {
        closed.is_some_and(|node| node.is(Ns::Office, local))
    })
}

/// The `xmlns:` declarations on the root of `bytes`, in order.
pub(super) fn declarations(bytes: &[u8]) -> Option<Vec<(String, String)>> {
    scan_until(bytes, |closed| closed.is_none()).map(|tree| tree.declarations)
}

/// [`scan`] until `done` says so, asked with `None` after the root's start tag and then with each
/// of the root's children as it closes. The [`Tree::root_end`] of one stopped early is empty.
fn scan_until(bytes: &[u8], done: impl Fn(Option<&Node>) -> bool) -> Option<Tree> {
    let mut reader = NsReader::from_reader(bytes);
    reader.config_mut().trim_text(false);
    let shift = super::xml::bom_len(bytes);

    let mut root_start = None;
    let root_end;
    let mut declarations = Vec::new();
    let mut nodes: Vec<Node> = Vec::new();
    // Indices into `nodes` of the open depth-1 and depth-2 elements, by depth.
    let mut open: Vec<Option<usize>> = Vec::new();
    let mut top: Option<usize> = None;

    loop {
        let from = reader.buffer_position() as usize + shift;
        let event = reader.read_event().ok()?;
        let span = from..reader.buffer_position() as usize + shift;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(event, Event::Empty(_));
                let depth = open.len();
                if depth == 0 {
                    if root_start.is_some() {
                        return None;
                    }
                    root_start = Some(span.clone());
                    for attr in e.attributes().flatten() {
                        if let Some(prefix) = attr.key.as_ref().strip_prefix("xmlns:") {
                            declarations.push((prefix.to_owned(), attr.value.to_string()));
                        }
                    }
                    if empty || done(None) {
                        root_end = span.end..span.end;
                        break;
                    }
                    open.push(None);
                    continue;
                }
                let mut index = None;
                if depth <= 2 {
                    let (ns, local) = resolve(&reader, e);
                    nodes.push(Node {
                        depth: depth as u8,
                        parent: if depth == 2 { top } else { None },
                        ns,
                        local,
                        name: style_attribute(&reader, e, "name"),
                        family: style_attribute(&reader, e, "family"),
                        start: span.clone(),
                        range: span,
                    });
                    index = Some(nodes.len() - 1);
                    if depth == 1 {
                        top = index;
                    }
                }
                if !empty {
                    open.push(index);
                } else if depth == 1 && done(nodes.last()) {
                    let end = reader.buffer_position() as usize + shift;
                    root_end = end..end;
                    break;
                }
            }
            Event::End(_) => {
                let closed = open.pop()?;
                if open.is_empty() {
                    root_end = span;
                    break;
                }
                if let Some(i) = closed {
                    nodes[i].range.end = span.end;
                    if open.len() == 1 && done(Some(&nodes[i])) {
                        root_end = span.end..span.end;
                        break;
                    }
                }
            }
            Event::Eof => return None,
            _ => {}
        }
    }
    Some(Tree {
        root_start: root_start?,
        root_end,
        declarations,
        nodes,
    })
}

/// Where a top-level part sits in the schema's order, shared by `office:document` (rng:1060)
/// and `office:document-content` (rng:1093), which is a subsequence of it.
pub(crate) fn rank(node: &Node) -> Option<u8> {
    if node.ns != Ns::Office {
        return None;
    }
    Some(match node.local.as_str() {
        "meta" => 0,
        "settings" => 1,
        "scripts" => 2,
        "font-face-decls" => 3,
        "styles" => 4,
        "automatic-styles" => 5,
        "master-styles" => 6,
        "body" => 7,
        _ => return None,
    })
}

/// The qualified name of a start tag, as spelled — `office:styles` out of `<office:styles …>`.
#[must_use]
pub fn qname(tag: &[u8]) -> &[u8] {
    let rest = tag.trim_prefix(b"<");
    let end = rest
        .iter()
        .position(|c| c.is_ascii_whitespace() || *c == b'/' || *c == b'>')
        .unwrap_or(rest.len());
    &rest[..end]
}

/// `element`, with `extra` declarations put on its own start tag — for a prefix the generated part
/// uses that the original root binds to something else.
fn declared(element: &[u8], extra: &str) -> Vec<u8> {
    if extra.is_empty() {
        return element.to_vec();
    }
    let at = 1 + qname(element).len();
    [&element[..at], extra.as_bytes(), &element[at..]].concat()
}

/// Merge a freshly generated document into the one it was read from.
///
/// `original` and `generated` are both whole XML documents of the same root — a flat
/// `office:document`, or a package's `office:document-content`. What comes back is `original`
/// with:
///
/// * its `office:body` replaced by `generated`'s;
/// * `generated`'s automatic styles added to its own, a generated style replacing an original
///   one with the same name and family (the generated body points at the generated one);
/// * `generated`'s common styles and font declarations added where the original has none of
///   the same name and family — the original's own declaration wins, because it is the richer
///   one and the body only ever names it;
/// * any top-level part `generated` has and `original` lacks inserted in schema order;
/// * every other byte exactly as it was.
///
/// A `generated` document with no body leaves the original's alone — which is how a package's
/// `styles.xml` (`office:document-styles`, no body at all) is merged with the one a writer
/// would have written.
///
/// `None` when either document cannot be scanned — the caller then writes `generated` as it
/// is, which can only happen for an original too broken to read anything back out of.
#[must_use]
pub fn merge(original: &[u8], generated: &[u8]) -> Option<Vec<u8>> {
    let (o, g) = crate::alongside(|| scan(original), || scan(generated));
    let (o, g) = (o?, g?);
    let g_body = g.find_top("body").map(|(_, node)| node.range.clone());

    // Namespaces: what the generated parts need that the original root does not give them —
    // only the prefixes those parts actually spell.
    let taken = taken_parts(&g, std::str::from_utf8(generated).ok()?);
    let uses = |prefix: &str| {
        let spelled = |lead: char| {
            let start = format!("{lead}{prefix}:");
            taken.iter().any(|part| part.contains(&start))
        };
        spelled('<') || spelled(' ')
    };
    let mut on_root = String::new();
    let mut local = String::new();
    for (prefix, uri) in g.declarations.iter().filter(|(prefix, _)| uses(prefix)) {
        match o.binding(prefix) {
            Some(bound) if bound == uri => {}
            Some(_) => {
                let _ = write!(local, " xmlns:{prefix}=\"{uri}\"");
            }
            None => {
                let _ = write!(on_root, " xmlns:{prefix}=\"{uri}\"");
            }
        }
    }

    let mut out = Vec::with_capacity(original.len() + generated.len());
    // Prolog, then the root start tag with any new declarations before its `>`.
    out.extend_from_slice(&original[..o.root_start.start]);
    let tag = &original[o.root_start.clone()];
    let close = tag.len() - 1;
    out.extend_from_slice(&tag[..close]);
    out.extend_from_slice(on_root.as_bytes());
    out.extend_from_slice(&tag[close..]);

    let generated_tops: Vec<(usize, &Node)> = g.top().collect();
    let mut inserted: HashSet<usize> = HashSet::new();
    // A top-level part the original lacks goes in ahead of the first original part that the
    // schema puts after it, on a line of its own.
    let mut insert_before = |out: &mut Vec<u8>, before: Option<u8>| {
        for (i, node) in &generated_tops {
            let Some(r) = rank(node) else { continue };
            if inserted.contains(i) || o.find_top(&node.local).is_some() {
                continue;
            }
            if before.is_none_or(|b| r < b) {
                inserted.insert(*i);
                out.extend_from_slice(b"\n ");
                out.extend_from_slice(&declared(&generated[node.range.clone()], &local));
            }
        }
    };

    let mut at = o.root_start.end;
    for (index, node) in o.top() {
        out.extend_from_slice(&original[at..node.range.start]);
        if let Some(r) = rank(node) {
            insert_before(&mut out, Some(r));
        }
        let element = &original[node.range.clone()];
        match (node.ns, node.local.as_str()) {
            (Ns::Office, "body") => match &g_body {
                Some(body) => {
                    match inner_ranges(&o, index, original, &g, generated) {
                        // The file's own `office:body` and `office:text` (or `office:spreadsheet`)
                        // tags, indentation and all, around the generated content.
                        Some((o_inner, g_inner)) => {
                            let o_open = &original[node.start.end..o_inner.start];
                            out.extend_from_slice(&original[node.range.start..node.start.end]);
                            // The whitespace, then the child's start tag with any local
                            // declarations the generated content needs.
                            let lt = o_open.iter().position(|c| *c == b'<').unwrap_or(0);
                            out.extend_from_slice(&o_open[..lt]);
                            out.extend_from_slice(&declared(&o_open[lt..], &local));
                            let g_content = &generated[g_inner];
                            let trimmed = g_content.len()
                                - g_content
                                    .iter()
                                    .rev()
                                    .take_while(|c| c.is_ascii_whitespace())
                                    .count();
                            out.extend_from_slice(&g_content[..trimmed]);
                            out.extend_from_slice(leading_whitespace(
                                original,
                                o_inner.start,
                                o_inner.end,
                            ));
                            out.extend_from_slice(&original[o_inner.end..node.range.end]);
                        }
                        None => out.extend_from_slice(&declared(&generated[body.clone()], &local)),
                    }
                }
                None => out.extend_from_slice(element),
            },
            (Ns::Office, local_name @ ("automatic-styles" | "styles" | "font-face-decls")) => {
                let generated_wins = local_name == "automatic-styles";
                match g.find_top(local_name) {
                    Some((g_index, _)) => merge_children(
                        &mut out,
                        original,
                        &o,
                        index,
                        generated,
                        g.children(g_index).collect(),
                        generated_wins,
                        &local,
                    ),
                    None => out.extend_from_slice(element),
                }
            }
            _ => out.extend_from_slice(element),
        }
        at = node.range.end;
    }
    out.extend_from_slice(&original[at..o.root_end.start]);
    // Whatever is left belongs at the end — which, before the root's end tag, is where the
    // body would have been had the original had none.
    insert_before(&mut out, None);
    out.extend_from_slice(&original[o.root_end.start..]);
    Some(out)
}

/// Everything [`merge`] can take from a generated document: its body and the children of its
/// styles containers.
fn taken_parts<'a>(g: &Tree, generated: &'a str) -> Vec<&'a str> {
    let mut out = Vec::new();
    for (index, node) in g.top() {
        match node.local.as_str() {
            "automatic-styles" | "styles" | "font-face-decls" => {
                out.extend(
                    g.children(index)
                        .map(|child| &generated[child.range.clone()]),
                );
            }
            _ => out.push(&generated[node.range.clone()]),
        }
    }
    out
}

/// Inside the one element each `office:body` holds — `office:text`, `office:spreadsheet` — when
/// both bodies hold exactly one, of the same name: the byte range of its content in the
/// original and in the generated document. `None` sends the caller back to replacing the whole
/// body, which is always correct and only costs the file's own tags.
fn inner_ranges(
    o: &Tree,
    o_body: usize,
    original: &[u8],
    g: &Tree,
    generated: &[u8],
) -> Option<(Range<usize>, Range<usize>)> {
    let (g_body, _) = g.find_top("body")?;
    let only = |tree: &Tree, body: usize| {
        let children: Vec<&Node> = tree.children(body).collect();
        (children.len() == 1).then(|| children[0].clone())
    };
    let oc = only(o, o_body)?;
    let gc = only(g, g_body)?;
    if (oc.ns, &oc.local) != (gc.ns, &gc.local) || oc.start == oc.range || gc.start == gc.range {
        return None;
    }
    let end_tag = |bytes: &[u8], node: &Node| {
        bytes[node.range.clone()]
            .iter()
            .rposition(|c| *c == b'<')
            .map(|p| node.range.start + p)
    };
    Some((
        oc.start.end..end_tag(original, &oc)?,
        gc.start.end..end_tag(generated, &gc)?,
    ))
}

/// One styles container, the original's children and the generated ones together.
#[expect(
    clippy::too_many_arguments,
    reason = "both trees, their bytes and the node they meet at; nothing else takes the set"
)]
fn merge_children(
    out: &mut Vec<u8>,
    original: &[u8],
    o: &Tree,
    index: usize,
    generated: &[u8],
    incoming: Vec<&Node>,
    generated_wins: bool,
    local: &str,
) {
    let node = &o.nodes[index];
    let existing: Vec<&Node> = o.children(index).collect();
    let keys: HashSet<_> = existing.iter().map(|n| n.key()).collect();
    let incoming_keys: HashSet<_> = incoming.iter().map(|n| n.key()).collect();
    let adding: Vec<&Node> = incoming
        .into_iter()
        .filter(|n| generated_wins || !keys.contains(&n.key()))
        .collect();
    let replaced = |n: &Node| generated_wins && incoming_keys.contains(&n.key());

    if adding.is_empty() {
        out.extend_from_slice(&original[node.range.clone()]);
        return;
    }
    let self_closed = node.start == node.range;
    if self_closed {
        // `<office:automatic-styles/>` — open it up.
        let tag = &original[node.start.clone()];
        out.extend_from_slice(&tag[..tag.len() - 2]);
        out.push(b'>');
    } else {
        out.extend_from_slice(&original[node.start.clone()]);
    }
    let body_end = if self_closed {
        node.start.end
    } else {
        // The end tag starts at the last `<` of the element.
        original[node.range.clone()]
            .iter()
            .rposition(|c| *c == b'<')
            .map_or(node.range.end, |p| node.range.start + p)
    };
    // Each new child goes on a line of its own, indented the way the file indents the
    // children it already has, and ahead of the whitespace that precedes the end tag.
    let indent = existing
        .first()
        .map(|first| leading_whitespace(original, node.start.end, first.range.start))
        .filter(|ws| !ws.is_empty())
        .unwrap_or(b"\n  ");
    let tail = body_end - leading_whitespace(original, node.start.end, body_end).len();

    let mut at = node.start.end;
    for child in &existing {
        if replaced(child) {
            // The child and the line it stood on.
            let ws = leading_whitespace(original, at, child.range.start).len();
            out.extend_from_slice(&original[at..child.range.start - ws]);
            at = child.range.end;
        }
    }
    out.extend_from_slice(&original[at.min(tail)..tail]);
    for child in &adding {
        out.extend_from_slice(indent);
        out.extend_from_slice(&declared(&generated[child.range.clone()], local));
    }
    if self_closed {
        out.extend_from_slice(b"\n </");
        out.extend_from_slice(qname(&original[node.start.clone()]));
        out.push(b'>');
    } else {
        out.extend_from_slice(&original[tail.max(at)..node.range.end]);
    }
}

/// The whitespace immediately before `end`, not reaching back past `floor`.
fn leading_whitespace(bytes: &[u8], floor: usize, end: usize) -> &[u8] {
    let start = bytes[floor..end]
        .iter()
        .rposition(|c| !c.is_ascii_whitespace())
        .map_or(floor, |p| floor + p + 1);
    &bytes[start..end]
}

/// Every `style:name` an original document's `office:automatic-styles` declares — the names a
/// writer must not hand out again, so that what it generates never collides with what the
/// file already uses outside the body (a header's own paragraph style, say).
#[must_use]
pub fn automatic_style_names(original: &[u8]) -> HashSet<String> {
    let Some(tree) = scan_through(original, "automatic-styles") else {
        return HashSet::new();
    };
    tree.find_top("automatic-styles")
        .map_or_default(|(index, _)| {
            tree.children(index)
                .filter_map(|n| n.name.clone())
                .collect()
        })
}

/// The `style:text-properties` start tag inside the depth-two element `parent` of `bytes`'
/// `office:styles` whose name is `None` and family is `family` — a `style:default-style`.
/// Generic for the one caller that patches a document-wide default (the spreadsheet's locale),
/// and named by structure rather than by any document type's vocabulary.
#[must_use]
pub fn default_style_range(bytes: &[u8], family: &str) -> Option<Range<usize>> {
    let tree = scan_through(bytes, "styles")?;
    let (index, _) = tree.find_top("styles")?;
    tree.children(index)
        .find(|n| n.is(Ns::Style, "default-style") && n.family.as_deref() == Some(family))
        .map(|n| n.range.clone())
}

/// Where `bytes`' automatic style named `name`, of family `family`, is declared — the element,
/// start tag through end tag. What a writer restyling something builds the new style *from*
/// (`patch_style`), so that what its model never read on the old one is not lost.
#[must_use]
pub fn automatic_style_range(bytes: &[u8], family: &str, name: &str) -> Option<Range<usize>> {
    let tree = scan_through(bytes, "automatic-styles")?;
    let (index, _) = tree.find_top("automatic-styles")?;
    tree.children(index)
        .find(|n| {
            n.is(Ns::Style, "style")
                && n.family.as_deref() == Some(family)
                && n.name.as_deref() == Some(name)
        })
        .map(|n| n.range.clone())
}

/// The `style:page-layout` named `name` among `bytes`' automatic styles — a flat document's, or a
/// package's `styles.xml`, where a master page's layout lives.
#[must_use]
pub fn page_layout_range(bytes: &[u8], name: &str) -> Option<Range<usize>> {
    let tree = scan_through(bytes, "automatic-styles")?;
    let (index, _) = tree.find_top("automatic-styles")?;
    tree.children(index)
        .find(|n| n.is(Ns::Style, "page-layout") && n.name.as_deref() == Some(name))
        .map(|n| n.range.clone())
}

/// The `office:` child of the root named `local` — `office:body`, `office:master-styles` —
/// start tag through end tag, and the root's own start tag.
#[must_use]
pub fn top_element(bytes: &[u8], local: &str) -> Option<(Range<usize>, Range<usize>)> {
    let tree = scan_through(bytes, local)?;
    let (_, node) = tree.find_top(local)?;
    Some((node.range.clone(), tree.root_start.clone()))
}

/// Where a new automatic style can go in `bytes` without touching anything else: the start of
/// `office:automatic-styles`' end tag. `None` when the document has no such element, or it is
/// self-closed — a splice then has nowhere to put a declaration and the writer regenerates.
#[must_use]
pub fn automatic_styles_end(bytes: &[u8]) -> Option<usize> {
    let tree = scan_through(bytes, "automatic-styles")?;
    let (_, node) = tree.find_top("automatic-styles")?;
    (node.range != node.start).then(|| {
        let element = &bytes[node.range.clone()];
        node.range.start + element.iter().rposition(|c| *c == b'<').unwrap_or(0)
    })
}

/// One property element of a style and the attributes to set (`Some`) or remove (`None`) on it,
/// all by qualified name as the document spells them.
pub type PropertyPatch<'a> = (&'a str, Vec<(String, Option<String>)>);

/// A `style:style` element rebuilt for a new name with only some of its properties changed:
/// `attributes` set or removed on its own start tag, and each of `properties` on the property
/// element it names — added in the place `order` gives it when missing, and left out when it would
/// come out empty. Every other byte is the element's own: its parent style, the properties no
/// model reads, its `style:map`s, a vendor's attributes.
///
/// `None` when the element cannot be read, and the caller writes a style of its own instead.
#[must_use]
pub fn patch_style(
    element: &str,
    attributes: &[(&str, Option<&str>)],
    properties: &[PropertyPatch],
    order: &[&str],
) -> Option<String> {
    use quick_xml::Reader;
    // The start tag, and each child's qualified name and extent.
    let mut reader = Reader::from_str(element);
    reader.config_mut().trim_text(false);
    let mut depth = 0usize;
    let mut start_tag: Option<Range<usize>> = None;
    let mut close: Option<Range<usize>> = None;
    let mut children: Vec<(String, Range<usize>, Range<usize>)> = Vec::new();
    let mut open_child: Option<(String, Range<usize>)> = None;
    loop {
        let from = reader.buffer_position() as usize;
        let event = reader.read_event().ok()?;
        let span = from..reader.buffer_position() as usize;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(event, Event::Empty(_));
                let name = e.name().as_ref().to_owned();
                match depth {
                    0 => {
                        start_tag = Some(span);
                        if empty {
                            break;
                        }
                    }
                    1 if empty => children.push((name, span.clone(), span)),
                    1 => open_child = Some((name, span)),
                    _ => {}
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth -= 1;
                match depth {
                    0 => {
                        close = Some(span);
                        break;
                    }
                    1 => {
                        if let Some((name, start)) = open_child.take() {
                            children.push((name, start.clone(), start.start..span.end));
                        }
                    }
                    _ => {}
                }
            }
            Event::Eof => return None,
            _ => {}
        }
    }
    let start_tag = start_tag?;
    let tag = set_attributes(&element[start_tag.clone()], attributes);

    // Each property element, patched in place or created.
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut added: Vec<(usize, String)> = Vec::new();
    for (child, changes) in properties {
        let changes: Vec<(&str, Option<&str>)> = changes
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_deref()))
            .collect();
        if let Some((_, _, whole)) = children.iter().find(|(name, _, _)| name == child) {
            let patched = set_attributes(&element[whole.clone()], &changes);
            let bare = format!("<{child}/>");
            let open = format!("<{child}></{child}>");
            let replacement = if patched.trim() == bare || patched.trim() == open {
                String::new()
            } else {
                patched
            };
            edits.push((whole.clone(), replacement));
        } else {
            let set: String = changes
                .iter()
                .filter_map(|(name, value)| {
                    value.map(|v| format!(" {name}=\"{}\"", crate::odf::xml::esc(v)))
                })
                .collect();
            if set.is_empty() {
                continue;
            }
            // Before the first sibling that comes after it in `order`, or the first child
            // that is no property element at all (a `style:map`), or the close.
            let rank = order.iter().position(|o| o == child).unwrap_or(order.len());
            let at = children
                .iter()
                .find(|(name, _, _)| {
                    order
                        .iter()
                        .position(|o| o == name)
                        .is_none_or(|r| r > rank)
                })
                .map(|(_, start, _)| start.start)
                .or_else(|| close.as_ref().map(|c| c.start))
                .unwrap_or(start_tag.end);
            added.push((at, format!("<{child}{set}/>")));
        }
    }
    for (at, text) in added {
        edits.push((at..at, text));
    }
    edits.sort_by_key(|(range, _)| (range.start, range.end));

    let mut out = String::with_capacity(element.len() + 64);
    let self_closed = close.is_none();
    match self_closed {
        // `<style:style …/>` with children to add opens and closes around them.
        true if !edits.is_empty() => {
            let open = tag.trim_end_matches("/>").trim_end();
            out.push_str(open);
            out.push('>');
            for (_, text) in &edits {
                out.push_str(text);
            }
            let name = String::from_utf8_lossy(qname(tag.as_bytes())).into_owned();
            let _ = write!(out, "</{name}>");
            return Some(out);
        }
        true => return Some(tag),
        false => {}
    }
    out.push_str(&tag);
    let mut at = start_tag.end;
    for (range, text) in edits {
        out.push_str(&element[at..range.start]);
        out.push_str(&text);
        at = range.end;
    }
    out.push_str(&element[at..]);
    Some(out)
}

/// Is this well-formed XML whose every element and attribute prefix is bound? A writer that merges
/// or splices into somebody's document calls this on the result and refuses to write when it
/// fails, leaving the file on disk as it was.
pub fn check(document: &[u8]) -> Result<()> {
    survey(document, &[], false).fault.map_or(Ok(()), refused)
}

fn refused(fault: String) -> Result<()> {
    Err(Error::Xml(format!(
        "refusing to write a broken document: {fault}"
    )))
}

/// [`check`], measured against the file being replaced: refused only when `output` is broken
/// and `original` was not. A document that arrived already broken — an undeclared prefix, which
/// the reader tolerates (R5) — is not made worse by writing it back in the state it came in,
/// and refusing would leave its owner unable to save at all.
pub fn check_against(original: &[u8], output: &[u8]) -> Result<()> {
    if original == output {
        return Ok(());
    }
    match check(output) {
        Err(error) if check(original).is_ok() => Err(error),
        _ => Ok(()),
    }
}

/// Every element and attribute inside `office:body`, counted and keyed by namespace URI rather
/// than prefix (`{uri}local`, `{uri}element@{uri}attribute`). A writer knows which keys it owns;
/// [`losses`] reports which of the rest went down. `None` when the document cannot be read.
#[must_use]
pub fn body_vocabulary(document: &[u8]) -> Option<BTreeMap<String, usize>> {
    survey(document, &[], false).counts
}

/// [`body_vocabulary`] for the whole document below the root — what a conversion between the two
/// forms (`odf::forms`) is held to.
#[must_use]
pub fn document_vocabulary(document: &[u8]) -> Option<BTreeMap<String, usize>> {
    survey(document, &[], true).counts
}

/// What [`survey`] finds in one pass over a document.
struct Survey {
    /// As [`body_vocabulary`]; `None` for a document that cannot be read to its end.
    counts: Option<BTreeMap<String, usize>>,
    /// The first thing [`check`] refuses it for.
    fault: Option<String>,
}

/// A name as the file spells it, resolved the first time it is met and counted from then on:
/// resolving is a search of every declaration, and a large sheet has a million names.
struct Counted {
    key: String,
    unbound: Option<String>,
    count: usize,
}

impl Counted {
    /// `name`, spelled `prefix` before its key: the element an attribute is on.
    fn new(prefix: &str, (ns, local): (ResolveResult<'_>, quick_xml::name::LocalName<'_>)) -> Self {
        let (uri, unbound) = match ns {
            ResolveResult::Bound(uri) => (uri.into_inner(), None),
            ResolveResult::Unbound => ("", None),
            ResolveResult::Unknown(prefix) => ("", Some(prefix)),
        };
        Self {
            key: format!("{prefix}{{{uri}}}{}", local.as_ref()),
            unbound,
            count: 0,
        }
    }

    /// One more, where it is one that counts; its fault is the document's where that has none.
    fn met(&mut self, counts: bool, fault: &mut Option<String>) {
        self.count += usize::from(counts);
        if let (Some(prefix), None) = (&self.unbound, &fault) {
            *fault = Some(format!("unbound prefix {prefix}"));
        }
    }
}

/// Elements by the name the file spells, each with its attributes likewise. Good for as long as no
/// declaration changes what a prefix means.
type Names = HashMap<String, (Counted, HashMap<String, Counted>)>;

/// [`body_vocabulary`] — or, when `whole`, [`document_vocabulary`] — without the elements that
/// start inside one of `removed`, and [`check`].
fn survey(document: &[u8], removed: &[Range<usize>], whole: bool) -> Survey {
    // Sorted and merged once, then searched: one range per edited cell is tens of thousands of
    // them, and testing each element against all of them was the bulk of a large sheet's save.
    let mut sorted = removed.to_vec();
    sorted.sort_by_key(|r| r.start);
    let mut gone: Vec<Range<usize>> = Vec::with_capacity(sorted.len());
    for r in sorted {
        match gone.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => gone.push(r),
        }
    }
    let stays = |at: usize| {
        let next = gone.partition_point(|r| r.start <= at);
        next == 0 || !gone[next - 1].contains(&at)
    };

    let mut counts = BTreeMap::new();
    let mut fault: Option<String> = None;
    let mut names = Names::new();
    // The names put aside by each open element with declarations of its own, and its depth.
    let mut outer: Vec<(usize, Names)> = Vec::new();
    let mut reader = NsReader::from_reader(document);
    let shift = super::xml::bom_len(document);
    let (mut depth, mut roots) = (0usize, 0usize);
    // Depth inside `office:body`, 0 when outside it.
    let mut inside = 0usize;
    loop {
        let from = reader.buffer_position() as usize + shift;
        let event = match reader.read_event() {
            Ok(event) => event,
            Err(error) => {
                fault.get_or_insert_with(|| error.to_string());
                return Survey {
                    counts: None,
                    fault,
                };
            }
        };
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(event, Event::Empty(_));
                roots += usize::from(depth == 0);
                let declares = e.contains("xmlns");
                if declares {
                    outer.push((depth, std::mem::take(&mut names)));
                }
                let resolver = reader.resolver();
                let name = e.name();
                let counted = inside > 0 && stays(from);
                if inside > 0 {
                    inside += usize::from(!empty);
                } else if !empty {
                    let (ns, local) = resolver.resolve_element(name);
                    let body = local.as_ref() == "body"
                        && matches!(ns, ResolveResult::Bound(n) if Ns::from_uri(n.as_ref()) == Ns::Office);
                    inside = usize::from(whole || body);
                }

                if !names.contains_key(name.as_ref()) {
                    let element = Counted::new("", resolver.resolve_element(name));
                    names.insert(name.as_ref().to_owned(), (element, HashMap::new()));
                }
                let Some((element, attributes)) = names.get_mut(name.as_ref()) else {
                    continue;
                };
                element.met(counted, &mut fault);
                for attr in e.attributes() {
                    let Ok(attr) = attr else {
                        fault.get_or_insert_with(|| "a malformed attribute".into());
                        continue;
                    };
                    let spelled = attr.key.as_ref();
                    let counted = counted && !spelled.starts_with("xmlns");
                    if let Some(known) = attributes.get_mut(spelled) {
                        known.met(counted, &mut fault);
                        continue;
                    }
                    let on = format!("{}@", element.key);
                    let mut new = Counted::new(&on, resolver.resolve_attribute(attr.key));
                    new.met(counted, &mut fault);
                    attributes.insert(spelled.to_owned(), new);
                }

                if !empty {
                    depth += 1;
                } else if declares && let Some((_, before)) = outer.pop() {
                    tally(std::mem::replace(&mut names, before), &mut counts);
                }
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                inside = inside.saturating_sub(1);
                if let Some((_, before)) = outer.pop_if(|(at, _)| *at == depth) {
                    tally(std::mem::replace(&mut names, before), &mut counts);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    for names in outer.into_iter().map(|(_, names)| names).chain([names]) {
        tally(names, &mut counts);
    }
    let fault = fault.or_else(|| match (depth, roots) {
        (0, 1) => None,
        (0, n) => Some(format!("{n} root elements")),
        _ => Some("an element left open".into()),
    });
    Survey {
        counts: Some(counts),
        fault,
    }
}

/// Two spellings of one name are one key.
fn tally(names: Names, counts: &mut BTreeMap<String, usize>) {
    let all = (names.into_values()).flat_map(|(element, on)| on.into_values().chain([element]));
    for name in all.filter(|name| name.count > 0) {
        *counts.entry(name.key).or_default() += name.count;
    }
}

/// What `output`'s body has fewer of than `original`'s, among the keys `owned` does not claim
/// — each spelled with the prefixes `original` declares (`2 × text:note`,
/// `text:list@text:style-name`). Empty is the only answer a save may go ahead on.
pub fn losses(original: &[u8], output: &[u8], owned: &dyn Fn(&str) -> bool) -> Result<Vec<String>> {
    losses_allowing(original, output, owned, &[])
}

/// [`losses`], with everything inside `removed` — byte ranges of `original` a person deleted
/// outright, a whole sheet — allowed to go: the deletion is the edit, not a loss.
///
/// Refuses as [`check_against`] does, in the same pass over each document.
pub fn losses_allowing(
    original: &[u8],
    output: &[u8],
    owned: &dyn Fn(&str) -> bool,
    removed: &[Range<usize>],
) -> Result<Vec<String>> {
    if original == output {
        return Ok(Vec::new());
    }
    let before = survey(original, removed, false);
    let after = survey(output, &[], false);
    if let (None, Some(fault)) = (before.fault, after.fault) {
        refused(fault)?;
    }
    let (Some(before), Some(after)) = (before.counts, after.counts) else {
        return Ok(Vec::new());
    };
    let prefixes = declarations(original).unwrap_or_default();
    let spell = |key: &str| {
        let mut out = key.to_owned();
        for (prefix, uri) in &prefixes {
            out = out.replace(&format!("{{{uri}}}"), &format!("{prefix}:"));
        }
        out.replace("{}", "")
    };
    Ok(before
        .iter()
        .filter(|(key, _)| !owned(key))
        .filter_map(|(key, count)| {
            let left = after.get(key).copied().unwrap_or(0);
            (left < *count).then(|| match count - left {
                1 => spell(key),
                n => format!("{n} × {}", spell(key)),
            })
        })
        .collect())
}

/// The prefix `document` binds to `uri` on its root, if any — what a caller patching an
/// attribute in that namespace has to spell it with.
#[must_use]
pub fn prefix_for(document: &[u8], uri: &str) -> Option<String> {
    declarations(document)?
        .into_iter()
        .find(|(_, bound)| bound == uri)
        .map(|(prefix, _)| prefix)
}

/// `element` out of `document` with every name in the namespaces of `spelling` (each a URI and
/// the prefix wanted for it) under that prefix, whichever the document binds; the rest as it is.
///
/// `None` where the document binds a wanted prefix to something else, or the element declares
/// namespaces of its own.
#[must_use]
pub fn respelled(document: &[u8], element: &str, spelling: &[(&str, &str)]) -> Option<String> {
    use quick_xml::Reader;
    let bound = declarations(document)?;
    let wanted = |prefix: &str| {
        let (_, uri) = bound.iter().find(|(name, _)| name == prefix)?;
        let (_, wanted) = spelling.iter().find(|(wanted, _)| wanted == uri)?;
        (*wanted != prefix).then_some(*wanted)
    };
    if bound.iter().any(|(prefix, uri)| {
        (spelling.iter()).any(|(wanted, name)| name == prefix && wanted != uri)
    }) {
        return None;
    }
    let mut out = String::with_capacity(element.len());
    let mut copied = 0;
    let mut reader = Reader::from_str(element);
    loop {
        let from = reader.buffer_position() as usize;
        let event = reader.read_event().ok()?;
        let tag = &element[from..reader.buffer_position() as usize];
        // Where each name of the tag starts.
        let names: Vec<(usize, &str)> = match event {
            Event::Eof => break,
            Event::End(_) => vec![(2, &tag[2..])],
            Event::Start(_) | Event::Empty(_) => std::iter::once((1, &tag[1..]))
                .chain(super::xml::attributes(tag).map(|a| (a.range.start, a.name)))
                .collect(),
            _ => continue,
        };
        for (at, name) in names {
            let end = name.find(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '/'));
            let name = &name[..end.unwrap_or(name.len())];
            if name == "xmlns" || name.starts_with("xmlns:") {
                return None;
            }
            let prefix = name.split_once(':').map_or("", |(prefix, _)| prefix);
            if let Some(wanted) = wanted(prefix) {
                out.push_str(&element[copied..from + at]);
                out.push_str(wanted);
                copied = from + at + prefix.len();
            }
        }
    }
    out.push_str(&element[copied..]);
    Some(out)
}

/// Every attribute of a start tag except those named in `drop`, each with a leading space and
/// spelled as the file spelled it — what a regenerated element carries over from the one it
/// replaces.
#[must_use]
pub fn attributes_except(start_tag: &[u8], drop: &[&str]) -> String {
    let Ok(tag) = std::str::from_utf8(start_tag) else {
        return String::new();
    };
    let mut out = String::new();
    for attribute in super::xml::attributes(tag) {
        let name = attribute.name;
        if !drop.contains(&name) {
            // The value with the quotes the file has round it.
            let end = attribute.range.end;
            let quoted = &tag[end - attribute.value.len() - 2..end];
            let _ = write!(out, " {name}={quoted}");
        }
    }
    out
}

/// The start tag at the front of `element` with each `(name, value)` set: replaced where the
/// tag has the attribute, appended where it does not, and removed where `value` is `None`.
/// Every other byte of the tag is kept. Names are qualified as the document spells them.
#[must_use]
pub fn set_attributes(element: &str, changes: &[(&str, Option<&str>)]) -> String {
    let end = super::xml::tag_end(element.as_bytes(), 0).map_or(element.len(), |end| end - 1);
    let self_closed = element[..end].ends_with('/');
    let body_end = if self_closed { end - 1 } else { end };
    let mut tag = element[..body_end].to_owned();
    for (name, value) in changes {
        let found = super::xml::attributes(&tag).find(|a| a.name == *name);
        if let Some(range) = found.map(|a| a.range) {
            // With the space or the line break in front of it.
            let from = tag[..range.start]
                .trim_end()
                .len()
                .max(range.start.saturating_sub(1));
            match value {
                Some(v) => tag.replace_range(
                    from..range.end,
                    &format!(" {name}=\"{}\"", crate::odf::xml::esc(v)),
                ),
                None => tag.replace_range(from..range.end, ""),
            }
        } else if let Some(v) = value {
            let _ = write!(tag, " {name}=\"{}\"", crate::odf::xml::esc(v));
        }
    }
    // An attribute removed from the end of a tag that broke its lines leaves the break behind.
    let mut out = tag.trim_end().to_owned();
    out.push_str(&element[body_end..]);
    out
}

/// A package rebuilt from the one it was read from.
///
/// Every entry of `original` survives byte for byte (raw-copied, compression and all), except:
///
/// * `content.xml`, which is `content`;
/// * each path in `replace`, which is that entry's new bytes — a `styles.xml` the writer had
///   to change, a chart it regenerated — and any path in `replace` the original lacked, added;
/// * each part named in `drop`, and everything under one that is a directory — parts the model
///   read and has now regenerated under another name, which left in place would be orphans the
///   manifest still declares;
/// * the thumbnail, when `content` differs from the original's: a picture of text that is no
///   longer there misinforms a file manager and can show what a person deleted;
/// * `META-INF/manifest.xml`, which is the original's entries for what survived plus one for
///   each part added (`added_entries`, already-formed `manifest:file-entry` elements).
pub fn repackage(
    original: &[u8],
    content: &[u8],
    replace: &[(String, Vec<u8>)],
    drop: &[String],
    added_entries: &[String],
) -> Result<Vec<u8>> {
    let zip = |e: zip::result::ZipError| Error::Package(e.to_string());
    let mut archive = zip::ZipArchive::new(Cursor::new(original)).map_err(zip)?;

    let original_content = super::package::content_xml(original)?;
    let content_changed = original_content != content;
    let dropped = |path: &str| {
        (drop.iter()).any(|part| {
            path.strip_prefix(part.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        }) || (content_changed && path.starts_with("Thumbnails/"))
    };

    let mut names: Vec<String> = (0..archive.len())
        .filter_map(|i| {
            archive
                .by_index_raw(i)
                .ok()
                .map(|f| String::from_utf8_lossy(f.name_raw()).into_owned())
        })
        .collect();
    names.retain(|n| !n.is_empty());

    let manifest = super::package::part(original, "META-INF/manifest.xml")
        .map(|m| rewrite_manifest(&m, &|path| !dropped(path), added_entries))
        .transpose()?;

    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    let mut written: HashSet<String> = HashSet::new();
    // `mimetype` first and stored, whatever order the original had it in (§1.1).
    if let Some(i) = names.iter().position(|n| n == "mimetype") {
        let file = archive.by_index_raw(i).map_err(zip)?;
        w.raw_copy_file(file).map_err(zip)?;
        written.insert("mimetype".to_owned());
    }
    for (i, name) in names.iter().enumerate() {
        if written.contains(name) || dropped(name) {
            continue;
        }
        match name.as_str() {
            "content.xml" => {
                w.start_file("content.xml", deflated).map_err(zip)?;
                w.write_all(content)?;
            }
            "META-INF/manifest.xml" => {
                w.start_file(name.as_str(), deflated).map_err(zip)?;
                w.write_all(manifest.as_deref().unwrap_or_default().as_bytes())?;
            }
            _ => {
                if let Some((_, bytes)) = replace.iter().find(|(path, _)| path == name) {
                    w.start_file(name.as_str(), deflated).map_err(zip)?;
                    w.write_all(bytes)?;
                } else {
                    let file = archive.by_index_raw(i).map_err(zip)?;
                    w.raw_copy_file(file).map_err(zip)?;
                }
            }
        }
        written.insert(name.clone());
    }
    for (path, bytes) in replace {
        if written.insert(path.clone()) {
            let options = if path == "mimetype" { stored } else { deflated };
            w.start_file(path.as_str(), options).map_err(zip)?;
            w.write_all(bytes)?;
        }
    }
    if !written.contains("content.xml") {
        w.start_file("content.xml", deflated).map_err(zip)?;
        w.write_all(content)?;
    }
    Ok(w.finish().map_err(zip)?.into_inner())
}

/// The original manifest with the entries for dropped parts taken out and `added` put in
/// before its end tag. Everything else — the order, the attributes, a vendor's own entries —
/// is the original's bytes.
fn rewrite_manifest(
    manifest: &[u8],
    keep: &dyn Fn(&str) -> bool,
    added: &[String],
) -> Result<String> {
    let text = String::from_utf8_lossy(manifest).into_owned();
    let mut reader = NsReader::from_reader(text.as_bytes());
    reader.config_mut().trim_text(false);
    let shift = super::xml::bom_len(text.as_bytes());
    let mut buf = Vec::new();
    let mut cut: Vec<Range<usize>> = Vec::new();
    let mut kept: HashSet<String> = HashSet::new();
    let mut root_end = None;
    let mut depth = 0usize;
    loop {
        let from = reader.buffer_position() as usize + shift;
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|e| Error::Package(format!("manifest: {e}")))?;
        let span = from..reader.buffer_position() as usize + shift;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(event, Event::Empty(_));
                if depth == 1 {
                    let path = e.attributes().flatten().find_map(|a| {
                        a.key
                            .as_ref()
                            .ends_with("full-path")
                            .then(|| a.value.to_string())
                    });
                    if let Some(path) = path {
                        if path == "/" || keep(&path) {
                            kept.insert(path);
                        } else {
                            // The entry and the whitespace in front of it.
                            let start = text[..span.start]
                                .rfind(|c: char| !c.is_whitespace())
                                .map_or(span.start, |p| p + 1);
                            let end = if empty {
                                span.end
                            } else {
                                crate::odf::xml::element_extent(text.as_bytes(), span.clone())
                                    .map_or(span.end, |r| r.end)
                            };
                            cut.push(start..end);
                        }
                    }
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    root_end = Some(span.start);
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    let root_end = root_end.ok_or_else(|| Error::Package("manifest has no root".into()))?;
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for range in &cut {
        if range.start < at {
            continue;
        }
        out.push_str(&text[at..range.start]);
        at = range.end;
    }
    out.push_str(&text[at..root_end]);
    let indent = out.split_off(out.trim_end().len());
    for entry in added {
        let path = entry
            .split("full-path=\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .unwrap_or_default();
        if !kept.contains(path) {
            out.push_str("\n ");
            out.push_str(entry);
        }
    }
    out.push_str(&indent);
    out.push_str(&text[root_end..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_page_layout_and_the_body_are_found_by_name() {
        let doc = br#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"><office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties/></style:page-layout></office:automatic-styles><office:body/></office:document>"#;
        let layout = page_layout_range(doc, "pm1").unwrap();
        assert!(doc[layout].starts_with(b"<style:page-layout style:name=\"pm1\">"));
        assert_eq!(page_layout_range(doc, "pm2"), None);
        let (body, root) = top_element(doc, "body").unwrap();
        assert_eq!(&doc[body], b"<office:body/>");
        assert!(doc[root].starts_with(b"<office:document "));
        assert_eq!(top_element(doc, "master-styles"), None);
    }

    use super::*;

    // A made-up body vocabulary (`x:`), as everywhere in this crate: R8 keeps document types out.
    const O: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
    const S: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";

    #[test]
    fn a_name_is_respelled_where_it_is_one_and_nowhere_else() {
        let document =
            format!("<office:d xmlns:office=\"{O}\" xmlns:s=\"{S}\" xmlns:f=\"urn:f\"/>");
        let respelled = |document: &str, element| {
            respelled(
                document.as_bytes(),
                element,
                &[(S, "style"), ("urn:f", "fo")],
            )
        };
        assert_eq!(
            respelled(
                &document,
                "<s:a s:n=\"s:x\" f:b='1' v:s=\"2\"><!-- <s:c/> --><s:c/>s:d<f:e >&lt;</f:e ></s:a>"
            )
            .as_deref(),
            Some(
                "<style:a style:n=\"s:x\" fo:b='1' v:s=\"2\"><!-- <s:c/> --><style:c/>s:d\
                 <fo:e >&lt;</fo:e ></style:a>"
            )
        );
        let own = "<s:a xmlns:s=\"urn:other\"/>";
        assert_eq!(respelled(&document, own), None);
        let taken = document.replace("/>", " xmlns:style=\"urn:other\"/>");
        assert_eq!(respelled(&taken, "<s:a/>"), None);
        let usual = document.replace("xmlns:s=", "xmlns:style=");
        assert_eq!(
            respelled(&usual, "<style:a f:b=\"\"/>").as_deref(),
            Some("<style:a fo:b=\"\"/>")
        );
    }

    fn original() -> String {
        format!(
            "<?xml version=\"1.0\"?>\n<office:document xmlns:office=\"{O}\" xmlns:style=\"{S}\">\n \
             <office:meta><m/></office:meta>\n \
             <office:styles><style:style style:name=\"Body\" style:family=\"p\"/></office:styles>\n \
             <office:automatic-styles><style:style style:name=\"T1\" style:family=\"t\"/>\
             <style:page-layout style:name=\"pm1\"/></office:automatic-styles>\n \
             <office:master-styles><style:master-page style:name=\"Default\"/></office:master-styles>\n \
             <office:body><old/></office:body>\n</office:document>\n"
        )
    }

    fn generated() -> String {
        format!(
            "<?xml version=\"1.0\"?>\n<office:document xmlns:office=\"{O}\" xmlns:style=\"{S}\" \
             xmlns:x=\"urn:x\">\n <office:automatic-styles><style:style style:name=\"T1\" \
             style:family=\"t\"><new/></style:style><style:style style:name=\"T9\" \
             style:family=\"t\"/></office:automatic-styles>\n <office:body><x:new/></office:body>\n\
             </office:document>\n"
        )
    }

    #[test]
    fn the_body_is_replaced_and_every_other_part_kept() {
        let merged =
            String::from_utf8(merge(original().as_bytes(), generated().as_bytes()).unwrap())
                .unwrap();
        assert!(merged.contains("<office:meta><m/></office:meta>"));
        assert!(merged.contains("<style:master-page style:name=\"Default\"/>"));
        assert!(merged.contains("<style:style style:name=\"Body\" style:family=\"p\"/>"));
        assert!(merged.contains("<style:page-layout style:name=\"pm1\"/>"));
        assert!(merged.contains("<office:body><x:new/></office:body>"));
        assert!(!merged.contains("<old/>"));
        // The generated T1 replaced the original one; T9 joined.
        assert!(merged.contains("style:name=\"T1\" style:family=\"t\"><new/>"));
        assert_eq!(merged.matches("style:name=\"T1\"").count(), 1);
        assert!(merged.contains("style:name=\"T9\""));
        // The new prefix is declared on the original root.
        assert!(merged.contains("xmlns:x=\"urn:x\""));
        assert!(scan(merged.as_bytes()).is_some(), "well-formed");
    }

    #[test]
    fn a_part_the_original_lacks_goes_in_schema_order() {
        let original = format!(
            "<office:document xmlns:office=\"{O}\"><office:meta/><office:body><a/></office:body>\
             </office:document>"
        );
        let generated = format!(
            "<office:document xmlns:office=\"{O}\" xmlns:style=\"{S}\"><office:automatic-styles>\
             <style:style style:name=\"T1\"/></office:automatic-styles><office:body><b/></office:body>\
             </office:document>"
        );
        let merged =
            String::from_utf8(merge(original.as_bytes(), generated.as_bytes()).unwrap()).unwrap();
        let meta = merged.find("<office:meta/>").unwrap();
        let styles = merged.find("<office:automatic-styles>").unwrap();
        let body = merged.find("<office:body>").unwrap();
        assert!(meta < styles && styles < body, "{merged}");
        assert!(merged.contains("<b/>") && !merged.contains("<a/>"));
    }

    #[test]
    fn the_original_common_style_wins_over_a_generated_one_of_the_same_name() {
        let original = format!(
            "<office:document xmlns:office=\"{O}\" xmlns:style=\"{S}\"><office:styles>\
             <style:default-style style:family=\"c\"><rich/></style:default-style></office:styles>\
             <office:body/></office:document>"
        );
        let generated = format!(
            "<office:document xmlns:office=\"{O}\" xmlns:style=\"{S}\"><office:styles>\
             <style:default-style style:family=\"c\"/><style:style style:name=\"N\"/></office:styles>\
             <office:body><b/></office:body></office:document>"
        );
        let merged =
            String::from_utf8(merge(original.as_bytes(), generated.as_bytes()).unwrap()).unwrap();
        assert!(merged.contains("<rich/>"));
        assert_eq!(
            merged.matches("default-style").count(),
            2,
            "one element, open and close"
        );
        assert!(merged.contains("style:name=\"N\""));
    }

    #[test]
    fn a_conflicting_prefix_is_declared_locally_rather_than_rebound() {
        let original = format!(
            "<office:document xmlns:office=\"{O}\" xmlns:x=\"urn:other\"><office:body/></office:document>"
        );
        let generated = format!(
            "<office:document xmlns:office=\"{O}\" xmlns:x=\"urn:x\"><office:body><x:b/></office:body>\
             </office:document>"
        );
        let merged =
            String::from_utf8(merge(original.as_bytes(), generated.as_bytes()).unwrap()).unwrap();
        assert!(merged.contains("xmlns:x=\"urn:other\""));
        assert!(
            merged.contains("<office:body xmlns:x=\"urn:x\"><x:b/>"),
            "{merged}"
        );
    }

    #[test]
    fn the_check_refuses_what_a_reader_could_not_open() {
        assert!(check(original().as_bytes()).is_ok());
        assert!(check(b"<a:x xmlns:a=\"u\"><a:y/></a:x>").is_ok());
        assert!(
            check(b"<a:x xmlns:a=\"u\"><b:y/></a:x>").is_err(),
            "unbound element prefix"
        );
        assert!(
            check(b"<a:x xmlns:a=\"u\" b:z=\"1\"/>").is_err(),
            "unbound attribute prefix"
        );
        assert!(
            check(b"<a:x xmlns:a=\"u\"><a:y></a:x>").is_err(),
            "mismatched close"
        );
        assert!(check(b"<a:x xmlns:a=\"u\">").is_err(), "left open");
        assert!(check(b"<x/><y/>").is_err(), "two roots");

        // Already broken on the way in: writing it back is not a regression.
        let broken = b"<a:x xmlns:a=\"u\"><b:y/></a:x>";
        assert!(check_against(broken, broken).is_ok());
        assert!(check_against(broken, b"<a:x xmlns:a=\"u\"><b:y/><a:z/></a:x>").is_ok());
        assert!(check_against(b"<a:x xmlns:a=\"u\"/>", broken).is_err());
    }

    #[test]
    fn a_body_losing_what_nobody_owns_is_named() {
        let original = format!(
            "<office:document xmlns:office=\"{O}\" xmlns:x=\"urn:x\"><office:meta><x:gone/></office:meta>\
             <office:body><x:p x:style=\"a\">one<x:note/></x:p><x:p>two</x:p></office:body>\
             </office:document>"
        );
        // A different prefix for the same namespace is the same vocabulary.
        let output = format!(
            "<office:document xmlns:office=\"{O}\" xmlns:y=\"urn:x\"><office:body>\
             <y:p>one, edited</y:p><y:p>two</y:p><y:p>three</y:p></office:body></office:document>"
        );
        let owned = |key: &str| key == "{urn:x}p";
        let lost = losses(original.as_bytes(), output.as_bytes(), &owned).unwrap();
        assert_eq!(
            lost,
            ["x:note", "x:p@x:style"],
            "outside the body does not count"
        );
        let owned = |key: &str| key.starts_with("{urn:x}p");
        let lost = losses(original.as_bytes(), output.as_bytes(), &owned).unwrap();
        assert_eq!(lost, ["x:note"]);
    }

    #[test]
    fn attributes_are_set_appended_and_removed_in_place() {
        let tag = "<s:p a:x=\"1\" a:y='2'/>rest";
        assert_eq!(
            set_attributes(
                tag,
                &[("a:x", Some("9")), ("a:z", Some("3")), ("a:y", None)]
            ),
            "<s:p a:x=\"9\" a:z=\"3\"/>rest"
        );
        // Spaces round the `=`, and a value that reads like an attribute.
        assert_eq!(
            set_attributes(
                "<s:p a:n = 'its a:x=\"0\"'  a:x\n= \"1\" a:y =\"2\">",
                &[("a:x", Some("9")), ("a:y", None)]
            ),
            "<s:p a:n = 'its a:x=\"0\"'  a:x=\"9\">"
        );
    }

    #[test]
    fn a_tag_keeps_every_attribute_but_the_dropped_ones_as_spelled() {
        let tag = b"<s:p a:x=\"1 > 0\"  a:y='it\"s' a:z=\"3\"/>";
        assert_eq!(
            attributes_except(tag, &["a:z"]),
            " a:x=\"1 > 0\" a:y='it\"s'"
        );
        assert_eq!(attributes_except(b"<s:p>", &[]), "");
        assert_eq!(attributes_except(b"<s:p a:x=\"unclosed>", &[]), "");
    }

    #[test]
    fn a_part_with_no_body_merges_its_styles_only() {
        let original = format!(
            "<office:document-styles xmlns:office=\"{O}\" xmlns:style=\"{S}\"><office:styles>\
             <style:style style:name=\"A\"/></office:styles><office:master-styles/>\
             </office:document-styles>"
        );
        let generated = format!(
            "<office:document-styles xmlns:office=\"{O}\" xmlns:style=\"{S}\"><office:styles>\
             <style:default-style style:family=\"c\"/></office:styles></office:document-styles>"
        );
        let merged =
            String::from_utf8(merge(original.as_bytes(), generated.as_bytes()).unwrap()).unwrap();
        assert!(merged.contains("style:name=\"A\""));
        assert!(merged.contains("style:family=\"c\""));
        assert!(merged.contains("<office:master-styles/>"));
    }

    #[test]
    fn a_package_keeps_every_entry_and_drops_only_a_stale_thumbnail() {
        use std::io::Write as _;
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, body) in [
            ("mimetype", "application/x-test"),
            ("content.xml", "<old/>"),
            ("styles.xml", "<styles/>"),
            ("meta.xml", "<meta/>"),
            ("Thumbnails/thumbnail.png", "png"),
            ("Object 1/content.xml", "<chart/>"),
            (
                "META-INF/manifest.xml",
                "<manifest:manifest xmlns:manifest=\"urn:m\">\n \
                 <manifest:file-entry manifest:full-path=\"/\"/>\n \
                 <manifest:file-entry manifest:full-path=\"styles.xml\"/>\n \
                 <manifest:file-entry manifest:full-path=\"Thumbnails/thumbnail.png\"/>\n \
                 <manifest:file-entry manifest:full-path=\"Object 1/\"/>\n \
                 <manifest:file-entry manifest:full-path=\"Object 1/content.xml\"/>\n\
                 </manifest:manifest>",
            ),
        ] {
            w.start_file(name, stored).unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        let original = w.finish().unwrap().into_inner();

        let out = repackage(
            &original,
            b"<new/>",
            &[("Object 2/content.xml".to_owned(), b"<c2/>".to_vec())],
            &["Object 1".to_owned()],
            &["<manifest:file-entry manifest:full-path=\"Object 2/content.xml\"/>".to_owned()],
        )
        .unwrap();
        let get = |p: &str| super::super::package::part(&out, p);
        assert_eq!(get("content.xml").as_deref(), Some(&b"<new/>"[..]));
        assert_eq!(get("styles.xml").as_deref(), Some(&b"<styles/>"[..]));
        assert_eq!(get("meta.xml").as_deref(), Some(&b"<meta/>"[..]));
        assert_eq!(get("Object 2/content.xml").as_deref(), Some(&b"<c2/>"[..]));
        assert_eq!(get("Thumbnails/thumbnail.png"), None);
        assert_eq!(get("Object 1/content.xml"), None);
        let manifest = String::from_utf8(get("META-INF/manifest.xml").unwrap()).unwrap();
        assert!(manifest.contains("full-path=\"styles.xml\""));
        assert!(manifest.contains("full-path=\"Object 2/content.xml\""));
        assert!(!manifest.contains("Thumbnails"));
        assert!(!manifest.contains("Object 1"));
        assert!(out.starts_with(b"PK\x03\x04") && out[30..38] == *b"mimetype");
    }

    fn merged(original: &str, generated: &str) -> String {
        String::from_utf8(merge(original.as_bytes(), generated.as_bytes()).unwrap()).unwrap()
    }

    fn doc(declarations: &str, inner: &str) -> String {
        format!("<office:document xmlns:office=\"{O}\"{declarations}>{inner}</office:document>")
    }

    #[test]
    fn a_merge_is_the_original_byte_for_byte_but_for_what_it_takes() {
        assert_eq!(
            merged(&original(), &generated()),
            format!(
                "<?xml version=\"1.0\"?>\n<office:document xmlns:office=\"{O}\" xmlns:style=\"{S}\" \
                 xmlns:x=\"urn:x\">\n \
                 <office:meta><m/></office:meta>\n \
                 <office:styles><style:style style:name=\"Body\" style:family=\"p\"/></office:styles>\n \
                 <office:automatic-styles><style:page-layout style:name=\"pm1\"/>\n  \
                 <style:style style:name=\"T1\" style:family=\"t\"><new/></style:style>\n  \
                 <style:style style:name=\"T9\" style:family=\"t\"/></office:automatic-styles>\n \
                 <office:master-styles><style:master-page style:name=\"Default\"/></office:master-styles>\n \
                 <office:body><x:new/></office:body>\n</office:document>\n"
            )
        );
    }

    #[test]
    fn the_files_own_body_tags_and_indentation_stay_around_the_new_content() {
        let original = doc(
            &format!(" xmlns:style=\"{S}\""),
            "\n <office:automatic-styles/>\n <office:body>\n  <office:text>\n   <p>old</p>\n  \
             </office:text>\n </office:body>\n",
        );
        let generated = doc(
            &format!(" xmlns:style=\"{S}\" xmlns:x=\"urn:x\""),
            "<office:automatic-styles><style:style style:name=\"P1\" style:family=\"p\"/>\
             </office:automatic-styles><office:body><office:text><x:p>new</x:p>\n</office:text>\
             </office:body>",
        );
        assert_eq!(
            merged(&original, &generated),
            doc(
                &format!(" xmlns:style=\"{S}\" xmlns:x=\"urn:x\""),
                "\n <office:automatic-styles>\n  <style:style style:name=\"P1\" style:family=\"p\"/>\n \
                 </office:automatic-styles>\n <office:body>\n  <office:text><x:p>new</x:p>\n  \
                 </office:text>\n </office:body>\n"
            )
        );
    }

    #[test]
    fn a_replaced_style_leaves_its_line_and_new_ones_take_the_files_indent() {
        let original = doc(
            &format!(" xmlns:style=\"{S}\""),
            "\n <office:automatic-styles>\n    <style:style style:name=\"A\" style:family=\"p\"/>\n    \
             <style:style style:name=\"B\" style:family=\"p\"/>\n </office:automatic-styles>\n \
             <office:body/>\n",
        );
        let generated = doc(
            &format!(" xmlns:style=\"{S}\""),
            "<office:automatic-styles><style:style style:name=\"A\" style:family=\"p\"><n/>\
             </style:style><style:style style:name=\"C\" style:family=\"p\"/></office:automatic-styles>\
             <office:body><b/></office:body>",
        );
        assert_eq!(
            merged(&original, &generated),
            doc(
                &format!(" xmlns:style=\"{S}\""),
                "\n <office:automatic-styles>\n    <style:style style:name=\"B\" style:family=\"p\"/>\n    \
                 <style:style style:name=\"A\" style:family=\"p\"><n/></style:style>\n    \
                 <style:style style:name=\"C\" style:family=\"p\"/>\n </office:automatic-styles>\n \
                 <office:body><b/></office:body>\n"
            )
        );
    }

    #[test]
    fn a_prefix_bound_otherwise_is_declared_on_each_piece_taken() {
        let original = doc(
            " xmlns:x=\"urn:other\"",
            "\n <office:automatic-styles>\n  <x:old/>\n </office:automatic-styles>\n <office:body>\n  \
             <office:text>\n   <p/>\n  </office:text>\n </office:body>\n",
        );
        let generated = doc(
            &format!(" xmlns:style=\"{S}\" xmlns:x=\"urn:x\""),
            "<office:automatic-styles><style:style style:name=\"P\" x:a=\"1\"/></office:automatic-styles>\
             <office:body><office:text><x:p/></office:text></office:body>",
        );
        assert_eq!(
            merged(&original, &generated),
            doc(
                &format!(" xmlns:x=\"urn:other\" xmlns:style=\"{S}\""),
                "\n <office:automatic-styles>\n  <x:old/>\n  <style:style xmlns:x=\"urn:x\" \
                 style:name=\"P\" x:a=\"1\"/>\n </office:automatic-styles>\n <office:body>\n  \
                 <office:text xmlns:x=\"urn:x\"><x:p/>\n  </office:text>\n </office:body>\n"
            )
        );
    }

    #[test]
    fn a_body_whose_one_child_differs_is_replaced_whole() {
        let original = doc(
            "",
            "\n <office:body>\n  <office:text>\n   <p/>\n  </office:text>\n </office:body>\n",
        );
        for body in [
            "<office:spreadsheet><q/></office:spreadsheet>",
            "<office:text/>",
            "<office:text><q/></office:text><office:text/>",
        ] {
            assert_eq!(
                merged(
                    &original,
                    &doc("", &format!("<office:body>{body}</office:body>"))
                ),
                doc("", &format!("\n <office:body>{body}</office:body>\n")),
                "{body}"
            );
        }
        assert_eq!(
            merged(
                &doc("", "\n <office:body>\n  <office:text/>\n </office:body>\n"),
                &doc(
                    "",
                    "<office:body><office:text><q/></office:text></office:body>"
                )
            ),
            doc(
                "",
                "\n <office:body><office:text><q/></office:text></office:body>\n"
            ),
            "the file's own text was empty"
        );
    }

    #[test]
    fn parts_the_original_lacks_go_before_the_first_that_follows_them() {
        assert_eq!(
            merged(
                &doc("", "<office:body/>"),
                &doc(
                    "",
                    "<office:scripts/><office:master-styles><m/></office:master-styles>\
                     <office:body><q/></office:body>"
                )
            ),
            doc(
                "",
                "\n <office:scripts/>\n <office:master-styles><m/></office:master-styles>\
                 <office:body><q/></office:body>"
            )
        );
    }

    const ORDER: &[&str] = &["s:paragraph-properties", "s:text-properties"];

    type Changes<'a> = &'a [(&'a str, Option<&'a str>)];

    fn patched(element: &str, properties: &[(&str, Changes)]) -> Option<String> {
        let properties: Vec<PropertyPatch> = properties
            .iter()
            .map(|(child, changes)| {
                let changes = changes
                    .iter()
                    .map(|(n, v)| ((*n).to_owned(), v.map(str::to_owned)))
                    .collect();
                (*child, changes)
            })
            .collect();
        patch_style(element, &[("s:name", Some("new"))], &properties, ORDER)
    }

    #[test]
    fn a_patched_style_changes_only_what_it_was_asked_to() {
        let style = "<s:style s:name=\"old\"><s:paragraph-properties f:m=\"1\"><s:tabs/>\
                     </s:paragraph-properties><s:text-properties f:c=\"red\" v:x=\"1\"/>\
                     <s:map s:c=\"x\"/></s:style>";
        assert_eq!(
            patched(style, &[("s:text-properties", &[("f:c", Some("blue"))])]).unwrap(),
            "<s:style s:name=\"new\"><s:paragraph-properties f:m=\"1\"><s:tabs/>\
             </s:paragraph-properties><s:text-properties f:c=\"blue\" v:x=\"1\"/>\
             <s:map s:c=\"x\"/></s:style>"
        );
        assert_eq!(
            patched(style, &[("s:paragraph-properties", &[("f:m", Some("2"))])]).unwrap(),
            "<s:style s:name=\"new\"><s:paragraph-properties f:m=\"2\"><s:tabs/>\
             </s:paragraph-properties><s:text-properties f:c=\"red\" v:x=\"1\"/>\
             <s:map s:c=\"x\"/></s:style>",
            "an element with children of its own keeps them"
        );
    }

    #[test]
    fn a_property_element_left_empty_goes() {
        let style = "<s:style s:name=\"old\"><s:paragraph-properties f:m=\"1\"></s:paragraph-properties>\
                     <s:text-properties f:c=\"red\"/></s:style>";
        assert_eq!(
            patched(
                style,
                &[
                    ("s:paragraph-properties", &[("f:m", None)]),
                    ("s:text-properties", &[("f:c", None)])
                ]
            )
            .unwrap(),
            "<s:style s:name=\"new\"></s:style>"
        );
    }

    #[test]
    fn a_missing_property_element_goes_where_its_order_says() {
        let only_text =
            "<s:style s:name=\"old\"><s:text-properties f:c=\"red\"/><s:map/></s:style>";
        assert_eq!(
            patched(
                only_text,
                &[("s:paragraph-properties", &[("f:m", Some("1"))])]
            )
            .unwrap(),
            "<s:style s:name=\"new\"><s:paragraph-properties f:m=\"1\"/>\
             <s:text-properties f:c=\"red\"/><s:map/></s:style>"
        );
        let only_paragraph = "<s:style s:name=\"old\"><s:paragraph-properties/><s:map/></s:style>";
        assert_eq!(
            patched(
                only_paragraph,
                &[("s:text-properties", &[("f:c", Some("a&b"))])]
            )
            .unwrap(),
            "<s:style s:name=\"new\"><s:paragraph-properties/>\
             <s:text-properties f:c=\"a&amp;b\"/><s:map/></s:style>",
            "after its elder, before what is no property element"
        );
        let bare = "<s:style s:name=\"old\"><s:paragraph-properties/></s:style>";
        assert_eq!(
            patched(bare, &[("s:text-properties", &[("f:c", Some("x"))])]).unwrap(),
            "<s:style s:name=\"new\"><s:paragraph-properties/><s:text-properties f:c=\"x\"/></s:style>",
            "before the close"
        );
        assert_eq!(
            patched(bare, &[("s:text-properties", &[("f:c", None)])]).unwrap(),
            "<s:style s:name=\"new\"><s:paragraph-properties/></s:style>",
            "nothing to set, nothing added"
        );
    }

    #[test]
    fn a_self_closed_style_opens_only_for_what_it_gains() {
        let closed = "<s:style s:name=\"old\" />";
        assert_eq!(
            patched(closed, &[("s:text-properties", &[("f:c", Some("x"))])]).unwrap(),
            "<s:style s:name=\"new\"><s:text-properties f:c=\"x\"/></s:style>"
        );
        assert_eq!(patched(closed, &[]).unwrap(), "<s:style s:name=\"new\"/>");
        assert_eq!(
            patched("<s:style><s:text-properties>", &[]),
            None,
            "unclosed"
        );
        assert_eq!(patched("", &[]), None);
    }

    #[test]
    fn styles_are_found_by_their_identity() {
        let names = automatic_style_names(original().as_bytes());
        assert_eq!(names, HashSet::from(["T1".to_owned(), "pm1".to_owned()]));
        assert!(automatic_style_names(b"<broken>").is_empty());
        let document = doc(
            &format!(" xmlns:style=\"{S}\""),
            "<office:styles><style:style style:family=\"c\"/><style:default-style style:family=\"p\"/>\
             <style:default-style style:family=\"c\"><a/></style:default-style></office:styles>\
             <office:automatic-styles><style:page-layout style:name=\"A\"/>\
             <style:style style:name=\"A\" style:family=\"p\"/><style:style style:name=\"A\" style:family=\"c\">\
             <b/></style:style></office:automatic-styles><office:body/>",
        );
        let bytes = document.as_bytes();
        let text = |r: Option<Range<usize>>| r.map(|r| &document[r]);
        assert_eq!(
            text(default_style_range(bytes, "c")),
            Some("<style:default-style style:family=\"c\"><a/></style:default-style>")
        );
        assert_eq!(default_style_range(bytes, "x"), None);
        assert_eq!(
            text(automatic_style_range(bytes, "c", "A")),
            Some("<style:style style:name=\"A\" style:family=\"c\"><b/></style:style>")
        );
        assert_eq!(automatic_style_range(bytes, "c", "B"), None);
        assert_eq!(automatic_style_range(bytes, "x", "A"), None);
        let end = automatic_styles_end(bytes).unwrap();
        assert!(document[end..].starts_with("</office:automatic-styles>"));
        assert_eq!(
            automatic_styles_end(doc("", "<office:automatic-styles/><office:body/>").as_bytes()),
            None
        );
        assert_eq!(
            automatic_styles_end(doc("", "<office:body/>").as_bytes()),
            None
        );
    }

    #[test]
    fn a_document_with_other_than_one_root_says_how_many() {
        let message = |bytes: &[u8]| check(bytes).unwrap_err().to_string();
        assert!(
            message(b"<x/><y/>").contains("2 root elements"),
            "{}",
            message(b"<x/><y/>")
        );
        assert!(message(b"").contains("0 root elements"));
        assert!(message(b"<x>").contains("left open"));
    }

    #[test]
    fn the_vocabulary_counts_elements_and_attributes_by_namespace() {
        let document = doc(
            " xmlns:x=\"urn:x\"",
            "<office:meta><x:m/></office:meta><office:body><x:p x:s=\"1\" xmlns:y=\"urn:y\">\
             <x:p/><y:q y:a=\"\" b=\"\"/></x:p></office:body>",
        );
        let body = body_vocabulary(document.as_bytes()).unwrap();
        let expected: BTreeMap<String, usize> = [
            ("{urn:x}p", 2),
            ("{urn:x}p@{urn:x}s", 1),
            ("{urn:y}q", 1),
            ("{urn:y}q@{urn:y}a", 1),
            ("{urn:y}q@{}b", 1),
        ]
        .into_iter()
        .map(|(k, n)| (k.to_owned(), n))
        .collect();
        assert_eq!(body, expected);
        let whole = document_vocabulary(document.as_bytes()).unwrap();
        assert_eq!(whole.get("{urn:x}m"), Some(&1));
        assert_eq!(whole.get(&format!("{{{O}}}body")), Some(&1));
        assert_eq!(whole.get("{urn:x}p"), Some(&2));
        assert_eq!(body_vocabulary(b"<a><b></a>"), None);
    }

    #[test]
    fn a_loss_is_counted_and_what_was_deleted_is_allowed_to_go() {
        let sheet = |n: usize| format!("<x:s>{}</x:s>", "<x:note/>".repeat(n));
        let original = doc(
            " xmlns:x=\"urn:x\"",
            &format!(
                "<office:body>{}{}{}</office:body>",
                sheet(1),
                sheet(2),
                sheet(3)
            ),
        );
        let start = |i: usize| original.match_indices("<x:s>").nth(i).unwrap().0;
        let end = |i: usize| original.match_indices("</x:s>").nth(i).unwrap().0 + 6;
        let owned = |key: &str| key == "{urn:x}s";
        let output = doc(
            " xmlns:x=\"urn:x\"",
            &format!("<office:body>{}</office:body>", sheet(2)),
        );
        let lost = |removed: &[Range<usize>]| {
            losses_allowing(original.as_bytes(), output.as_bytes(), &owned, removed).unwrap()
        };
        assert_eq!(lost(&[]), ["4 × x:note"]);
        assert_eq!(
            lost(std::slice::from_ref(&(start(2)..end(2)))),
            ["x:note"],
            "the third sheet deleted"
        );
        assert_eq!(
            lost(&[start(2)..end(2), start(0)..end(0)]),
            Vec::<String>::new(),
            "out of order"
        );
        assert_eq!(
            lost(&[
                start(0)..end(0),
                end(0)..end(0),
                start(2)..start(2) + 1,
                start(2)..end(2)
            ]),
            Vec::<String>::new(),
            "touching and nested"
        );
        assert_eq!(
            lost(std::slice::from_ref(&(start(1)..start(1) + 1))),
            ["4 × x:note"],
            "only the sheet's own tag"
        );
        let same = doc(
            " xmlns:x=\"urn:x\"",
            &format!("<office:body>{}</office:body>", sheet(6)),
        );
        assert_eq!(
            losses(original.as_bytes(), same.as_bytes(), &owned).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_prefix_is_found_by_what_it_binds() {
        let document = doc(" xmlns:x=\"urn:x\" xmlns:y=\"urn:y\"", "<office:body/>");
        assert_eq!(
            prefix_for(document.as_bytes(), "urn:y").as_deref(),
            Some("y")
        );
        assert_eq!(prefix_for(document.as_bytes(), "urn:z"), None);
    }

    #[test]
    fn what_starts_in_a_removed_range_is_not_counted_and_the_rest_is() {
        let document = doc(
            " xmlns:x=\"urn:x\"",
            "<office:body><x:a><x:b></x:b></x:a><x:c><x:d/></x:c><x:e/></office:body>",
        );
        let at = |tag: &str| document.find(tag).unwrap();
        let removed = [
            at("<x:c>")..at("<x:d/>") + 1,
            at("<x:e/>")..at("<x:e/>") + 1,
        ];
        let counted = survey(document.as_bytes(), &removed, false).counts.unwrap();
        let keys: Vec<&str> = counted.keys().map(String::as_str).collect();
        assert_eq!(keys, ["{urn:x}a", "{urn:x}b"]);
    }

    /// A name met before is not resolved again, so what a prefix means has to be asked anew inside
    /// an element that declares one, and as it was after it.
    #[test]
    fn a_prefix_declared_again_inside_means_another_name_there_and_only_there() {
        let document = doc(
            " xmlns:x=\"urn:x\" xmlns:same=\"urn:x\"",
            "<office:body><x:a x:n=\"\"/><x:b xmlns:x=\"urn:y\"><x:a x:n=\"\"/>\
             <x:a xmlns:x=\"urn:z\"/><x:a/></x:b><x:a x:n=\"\"/><same:a/></office:body>",
        );
        let counted = body_vocabulary(document.as_bytes()).unwrap();
        let counted: Vec<(&str, usize)> = counted.iter().map(|(k, n)| (k.as_str(), *n)).collect();
        assert_eq!(
            counted,
            [
                ("{urn:x}a", 3),
                ("{urn:x}a@{urn:x}n", 2),
                ("{urn:y}a", 2),
                ("{urn:y}a@{urn:y}n", 1),
                ("{urn:y}b", 1),
                ("{urn:z}a", 1),
            ]
        );
    }

    #[test]
    fn a_prefix_bound_in_one_element_is_unbound_after_it() {
        let bound = "<a:x xmlns:a=\"u\"><b:y xmlns:b=\"v\" b:n=\"\"/>";
        assert!(check(format!("{bound}</a:x>").as_bytes()).is_ok());
        for after in ["<b:y/>", "<a:x b:n=\"\"/>", "<b:y b:n=\"\"/>"] {
            assert!(check(format!("{bound}{after}</a:x>").as_bytes()).is_err());
        }
    }

    #[test]
    fn a_save_is_refused_for_breaking_a_document_and_not_for_leaving_one_broken() {
        let whole = "<a:x xmlns:a=\"u\"><a:y/></a:x>";
        let broken = "<a:x xmlns:a=\"u\"><b:y/></a:x>";
        let judged = |original: &str, output: &str| {
            losses_allowing(original.as_bytes(), output.as_bytes(), &|_| false, &[]).is_ok()
        };
        assert!(judged(whole, "<a:x xmlns:a=\"u\"/>"));
        assert!(!judged(whole, broken));
        assert!(!judged(whole, "<a:x xmlns:a=\"u\">"));
        assert!(judged(broken, "<a:x xmlns:a=\"u\"><b:z/></a:x>"));
    }

    #[test]
    fn a_manifest_loses_only_dropped_entries_and_gains_only_new_ones() {
        let manifest = "\u{feff}<m:manifest xmlns:m=\"urn:m\">\n <m:file-entry m:full-path=\"/\"/>\n \
                        <m:file-entry m:full-path=\"a.xml\"/>\n <m:file-entry m:full-path=\"Gone/x.xml\">\
                        <m:encryption-data/></m:file-entry>\n <m:file-entry m:full-path=\"Gone/y.xml\"/>\n \
                        <m:file-entry m:full-path=\"b.xml\"/>\n\
                        </m:manifest>\n";
        let out = rewrite_manifest(
            manifest.as_bytes(),
            &|path| !path.starts_with("Gone/"),
            &[
                "<m:file-entry m:full-path=\"a.xml\"/>".to_owned(),
                "<m:file-entry m:full-path=\"c.xml\"/>".to_owned(),
            ],
        )
        .unwrap();
        assert_eq!(
            out,
            "\u{feff}<m:manifest xmlns:m=\"urn:m\">\n <m:file-entry m:full-path=\"/\"/>\n \
             <m:file-entry m:full-path=\"a.xml\"/>\n <m:file-entry m:full-path=\"b.xml\"/>\n \
             <m:file-entry m:full-path=\"c.xml\"/>\n</m:manifest>\n"
        );
        assert!(rewrite_manifest(b"", &|_| true, &[]).is_err(), "no root");
    }

    #[test]
    fn a_mimetype_supplied_anew_is_stored() {
        use std::io::Write as _;
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        w.start_file("content.xml", zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(b"<old/>").unwrap();
        let original = w.finish().unwrap().into_inner();
        let out = repackage(
            &original,
            b"<old/>",
            &[
                ("mimetype".to_owned(), b"application/x-test".to_vec()),
                ("extra.xml".to_owned(), b"<e/>".to_vec()),
            ],
            &[],
            &[],
        )
        .unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(out)).unwrap();
        let method = |archive: &mut zip::ZipArchive<_>, name: &str| {
            archive.by_name(name).unwrap().compression()
        };
        assert_eq!(
            method(&mut archive, "mimetype"),
            zip::CompressionMethod::Stored
        );
        assert_eq!(
            method(&mut archive, "extra.xml"),
            zip::CompressionMethod::Deflated
        );
    }

    #[test]
    fn a_byte_order_mark_shifts_nothing() {
        let bom = |text: &str| format!("\u{feff}{text}");
        let merged = merged(&bom(&original()), &generated());
        assert!(merged.starts_with('\u{feff}'));
        assert_eq!(merged.matches("style:name=\"T1\"").count(), 1, "{merged}");
        assert!(merged.ends_with("<office:body><x:new/></office:body>\n</office:document>\n"));

        let original = bom(&doc(
            " xmlns:x=\"urn:x\"",
            "<office:body><x:s><x:note/><x:note/></x:s></office:body>",
        ));
        let first = original.find("<x:note/>").unwrap();
        let output = doc(" xmlns:x=\"urn:x\"", "<office:body><x:s/></office:body>");
        let owned = |key: &str| key == "{urn:x}s";
        assert_eq!(
            losses_allowing(
                original.as_bytes(),
                output.as_bytes(),
                &owned,
                std::slice::from_ref(&(first..first + 1))
            )
            .unwrap(),
            ["x:note"]
        );
    }

    #[test]
    fn only_the_prefixes_what_is_taken_spells_are_declared() {
        let original = doc(
            &format!(" xmlns:style=\"{S}\""),
            "<office:styles/><office:body/>",
        );
        let generated = format!(
            "<o:document xmlns:o=\"{O}\" xmlns:style=\"{S}\" xmlns:u=\"urn:unused\">\
             <o:styles><style:style style:name=\"N\"/></o:styles></o:document>"
        );
        assert_eq!(
            merged(&original, &generated),
            doc(
                &format!(" xmlns:style=\"{S}\""),
                "<office:styles>\n  <style:style style:name=\"N\"/>\n </office:styles><office:body/>"
            )
        );
    }

    #[test]
    fn a_foreign_name_is_no_styles_name() {
        let document = doc(
            &format!(" xmlns:style=\"{S}\" xmlns:x=\"urn:x\""),
            "<office:automatic-styles><style:style x:name=\"Z\" style:name=\"A\"/>\
             </office:automatic-styles>",
        );
        assert_eq!(
            automatic_style_names(document.as_bytes()),
            HashSet::from(["A".to_owned()])
        );
    }

    #[test]
    fn what_is_not_one_whole_document_is_not_merged() {
        let whole = original();
        for broken in ["<office:document>", "", "<a><b></a>"] {
            assert!(
                merge(broken.as_bytes(), whole.as_bytes()).is_none(),
                "{broken}"
            );
            assert!(
                merge(whole.as_bytes(), broken.as_bytes()).is_none(),
                "{broken}"
            );
        }
    }

    #[test]
    fn the_body_vocabulary_ends_with_the_body() {
        let document = doc(
            " xmlns:x=\"urn:x\"",
            "<office:body><x:p/></office:body><office:meta><x:m/></office:meta>",
        );
        let body = body_vocabulary(document.as_bytes()).unwrap();
        assert_eq!(body.keys().collect::<Vec<_>>(), ["{urn:x}p"]);
    }

    #[test]
    fn removed_ranges_merge_whatever_order_and_overlap_they_come_in() {
        let sheet = |n: usize| format!("<x:s>{}</x:s>", "<x:note/>".repeat(n));
        let original = doc(
            " xmlns:x=\"urn:x\"",
            &format!(
                "<office:body>{}{}{}</office:body>",
                sheet(1),
                sheet(2),
                sheet(3)
            ),
        );
        let start = |i: usize| original.match_indices("<x:s>").nth(i).unwrap().0;
        let end = |i: usize| original.match_indices("</x:s>").nth(i).unwrap().0 + 6;
        let owned = |key: &str| key == "{urn:x}s";
        let nothing = doc(" xmlns:x=\"urn:x\"", "<office:body/>");
        let lost = |removed: &[Range<usize>]| {
            losses_allowing(original.as_bytes(), nothing.as_bytes(), &owned, removed).unwrap()
        };
        assert_eq!(lost(&[start(0)..end(0), start(2)..end(2)]), ["2 × x:note"]);
        assert_eq!(
            lost(&[start(2)..end(2), start(2) + 6..start(2) + 7]),
            ["3 × x:note"],
            "a range inside an earlier one"
        );
    }
}
