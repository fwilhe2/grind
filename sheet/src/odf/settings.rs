// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Frozen rows and columns in LibreOffice's view settings (`doc/ods-format.md` §3.7): written
//! whole for a document with no file behind it, and patched into a file's own settings, one
//! sheet's entry at a time, when a freeze changed. Everything else in them is LibreOffice's and
//! keeps its bytes.

use std::fmt::Write as _;
use std::ops::Range;

use grind_core::odf::xml::{self, esc};

use super::write::unescape;
use crate::model::{Document, Sheet};

/// The items of a sheet's entry this module owns: the four of §3.7, and where the scrolled panes
/// start, which a changed freeze makes stale.
const OWNED: [&str; 6] = [
    "HorizontalSplitMode",
    "VerticalSplitMode",
    "HorizontalSplitPosition",
    "VerticalSplitPosition",
    "PositionRight",
    "PositionBottom",
];

/// `office:settings` saying which rows and columns of each sheet are frozen, or nothing when none
/// are. Only for a document with no file behind it.
pub(crate) fn fresh(doc: &Document) -> Option<String> {
    if doc.source.is_some() {
        return None;
    }
    Some(format!(
        " <office:settings>\n{}\n </office:settings>\n",
        view_settings(doc)?
    ))
}

/// A whole `settings.xml` saying which sheets are frozen, or nothing when none is — for a package
/// that has none of its own, or no file at all.
pub(crate) fn fresh_part(doc: &Document) -> Option<String> {
    use super::names::{CONFIG, OFFICE};
    Some(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-settings \
         xmlns:office=\"{OFFICE}\" xmlns:config=\"{CONFIG}\" xmlns:ooo=\"{OOO}\" \
         office:version=\"{}\">\n <office:settings>\n{}\n </office:settings>\n\
         </office:document-settings>\n",
        grind_core::odf::package::VERSION,
        view_settings(doc)?
    ))
}

/// A flat document from a file, its view settings saying which sheets are frozen: patched where it
/// has settings, else given some where the schema puts them, after `office:meta`. `None` as
/// [`patch`]'s.
pub(crate) fn into_flat(xml: &str, doc: &Document) -> Option<String> {
    let root = Element::root(xml)?;
    if root.child(xml, "settings", None).is_some() {
        return patch(xml, doc);
    }
    let Some(set) = view_settings(doc) else {
        return Some(xml.to_owned());
    };
    let at = root
        .child(xml, "meta", None)
        .map_or(root.tag.end, |meta| meta.whole.end);
    let settings = format!("\n <office:settings>\n{set}\n </office:settings>");
    declared(xml, &root, vec![(at..at, settings)])
}

/// LibreOffice's namespace for its own names, `ooo:view-settings` among them.
pub(crate) const OOO: &str = "http://openoffice.org/2004/office";

/// The `ooo:view-settings` set, holding an entry for each frozen sheet; nothing when none is.
fn view_settings(doc: &Document) -> Option<String> {
    Some(format!(
        "  <config:config-item-set config:name=\"ooo:view-settings\">\n   \
         <config:config-item-map-indexed config:name=\"Views\">\n    \
         <config:config-item-map-entry>\n{}\n    </config:config-item-map-entry>\n   \
         </config:config-item-map-indexed>\n  </config:config-item-set>",
        tables_map(doc)?
    ))
}

/// The `Tables` map: an entry for each frozen sheet, or nothing when none is.
fn tables_map(doc: &Document) -> Option<String> {
    let tables: String = doc
        .sheets
        .iter()
        .filter_map(|sheet| entry(sheet, "      "))
        .collect();
    if tables.is_empty() {
        return None;
    }
    Some(format!(
        "     <config:config-item-map-named config:name=\"Tables\">\n{tables}     \
         </config:config-item-map-named>"
    ))
}

/// A sheet's whole entry, or nothing when it freezes nothing.
fn entry(sheet: &Sheet, indent: &str) -> Option<String> {
    let (rows, cols) = sheet.frozen();
    if rows == 0 && cols == 0 {
        return None;
    }
    Some(format!(
        "{indent}<config:config-item-map-entry config:name=\"{}\">\n{}{indent}\
         </config:config-item-map-entry>\n",
        esc(&sheet.name),
        items(rows, cols, &format!("{indent} "))
    ))
}

/// The split items for a freeze, in the order LibreOffice writes them; one axis's pair is left
/// out when it freezes nothing.
fn items(rows: u32, cols: u32, indent: &str) -> String {
    let mut out = String::new();
    let mut item = |name: &str, kind: &str, value: u32| {
        let _ = writeln!(
            out,
            "{indent}<config:config-item config:name=\"{name}\" config:type=\"{kind}\">{value}\
             </config:config-item>"
        );
    };
    if cols > 0 {
        item("HorizontalSplitMode", "short", 2);
    }
    if rows > 0 {
        item("VerticalSplitMode", "short", 2);
    }
    if cols > 0 {
        item("HorizontalSplitPosition", "int", cols);
    }
    if rows > 0 {
        item("VerticalSplitPosition", "int", rows);
    }
    out
}

/// An element of the file, by where its start tag and all of it are.
struct Element {
    tag: Range<usize>,
    whole: Range<usize>,
}

impl Element {
    /// The document's root, taken to reach the end of `xml`.
    fn root(xml: &str) -> Option<Element> {
        let (at, _) = xml
            .match_indices('<')
            .find(|(at, _)| local_name(&xml[*at..]).starts_with("document"))?;
        Some(Element {
            tag: at..xml::tag_end(xml.as_bytes(), at)?,
            whole: at..xml.len(),
        })
    }

    fn children(&self, xml: &str) -> impl Iterator<Item = Element> + use<> {
        xml::children(xml.as_bytes(), self.whole.clone())
            .into_iter()
            .map(|(tag, whole)| Element { tag, whole })
    }

    /// The first child of this kind, whatever its prefix, and of this `config:name` when one is
    /// given.
    fn child(&self, xml: &str, kind: &str, name: Option<&str>) -> Option<Element> {
        self.children(xml).find(|child| {
            local_name(&xml[child.tag.clone()]) == kind
                && (name.is_none() || child.name(xml).as_deref() == name)
        })
    }

    /// Its `config:name`.
    fn name(&self, xml: &str) -> Option<String> {
        xml::attribute_ending(&xml[self.tag.clone()], ":name").map(unescape)
    }

    /// Where the value of its `config:name` is.
    fn name_at(&self, xml: &str) -> Option<Range<usize>> {
        let tag = &xml[self.tag.clone()];
        let name = xml::attributes(tag).find(|a| a.name.ends_with(":name"))?;
        let end = self.tag.start + name.range.end - 1;
        Some(end - name.value.len()..end)
    }

    /// What is between its tags; `None` for one that is a single tag.
    fn inside(&self, xml: &str) -> Option<Range<usize>> {
        let within = &xml[self.tag.end..self.whole.end];
        Some(self.tag.end..self.tag.end + within.rfind("</")?)
    }
}

/// A start tag's name without its prefix.
fn local_name(tag: &str) -> &str {
    let name = tag
        .trim_start_matches('<')
        .split(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '/'))
        .next()
        .unwrap_or_default();
    name.split_once(':').map_or(name, |(_, local)| local)
}

/// `xml` — a package's `settings.xml` or a whole flat document — with every sheet whose freeze
/// differs from what it says given an entry that says the model's. `None` when there is no
/// `office:settings` to patch, or an element to add to is a single tag.
pub(crate) fn patch(xml: &str, doc: &Document) -> Option<String> {
    let root = Element::root(xml)?;
    let settings = root.child(xml, "settings", None)?;
    let set = settings.children(xml).find(|set| {
        let name = set.name(xml).unwrap_or_default();
        name.ends_with(":view-settings")
    });
    let Some(set) = set else {
        // No view settings at all: ours go first inside `office:settings`.
        let Some(set) = view_settings(doc) else {
            return Some(xml.to_owned());
        };
        let at = settings.inside(xml)?.start;
        return declared(xml, &root, vec![(at..at, format!("\n{set}"))]);
    };
    let views = set.child(xml, "config-item-map-indexed", Some("Views"));
    let mut shown = views.iter().flat_map(|views| views.children(xml));
    let tables = shown.find_map(|view| view.child(xml, "config-item-map-named", Some("Tables")));
    let Some(tables) = tables else {
        // View settings with no sheets in them — what a headless conversion writes: the
        // `Tables` map goes into the first view, or a view holding it at the set's end.
        let Some(tables) = tables_map(doc) else {
            return Some(xml.to_owned());
        };
        let edit = if let Some(views) = views {
            let view = views.child(xml, "config-item-map-entry", None)?;
            let at = view.inside(xml)?.start;
            (at..at, format!("\n{tables}"))
        } else {
            let at = set.inside(xml)?.end;
            let indent = indent_before(xml, at);
            let views = format!(
                " <config:config-item-map-indexed config:name=\"Views\">\n{indent}  \
                 <config:config-item-map-entry>\n{tables}\n{indent}  \
                 </config:config-item-map-entry>\n{indent} \
                 </config:config-item-map-indexed>\n{indent}"
            );
            (at..at, views)
        };
        return declared(xml, &root, vec![edit]);
    };
    declared(xml, &root, entries(xml, &tables, doc)?)
}

/// What to replace in a `Tables` map: each sheet's entry filed under the name it has now, one a
/// renamed sheet's takes the place of gone, and each freeze that changed.
fn entries(xml: &str, tables: &Element, doc: &Document) -> Option<Vec<Edit>> {
    let read = doc.source.as_deref().map_or(&[][..], |s| &s.tables);
    let renamed: Vec<(&str, &str)> = (doc.sheets.iter())
        .filter_map(|sheet| {
            let was = &read.get(sheet.origin.table?)?.name;
            (*was != sheet.name).then_some((was.as_str(), sheet.name.as_str()))
        })
        .collect();
    let mut edits = Vec::new();
    let mut filed: Vec<(String, &Element)> = Vec::new();
    let found: Vec<Element> = tables.children(xml).collect();
    for (index, entry) in found.iter().enumerate() {
        let name = entry.name(xml).unwrap_or_default();
        if let Some((_, now)) = renamed.iter().find(|(was, _)| *was == name) {
            edits.push((entry.name_at(xml)?, esc(now)));
            filed.push(((*now).to_owned(), entry));
        } else if renamed.iter().any(|(_, now)| *now == name) {
            let next = found.get(index + 1);
            let end = next.map_or(entry.whole.end, |next| next.whole.start);
            edits.push((entry.whole.start..end, String::new()));
        } else {
            filed.push((name, entry));
        }
    }
    let end = tables.inside(xml)?.end;
    let indent = indent_before(xml, end);
    let mut added = String::new();
    for sheet in &doc.sheets {
        let Some((_, entry)) = filed.iter().find(|(name, _)| *name == sheet.name) else {
            if let Some(entry) = self::entry(sheet, &format!("{indent} ")) {
                let _ = write!(added, " {}{indent}", entry.trim_start());
            }
            continue;
        };
        if said(xml, entry) != sheet.frozen() {
            edits.push(refrozen(xml, entry, sheet.frozen())?);
        }
    }
    edits.push((end..end, added));
    Some(edits)
}

/// An entry's items with a freeze's in place of those [`OWNED`] names, each of which goes with the
/// whitespace before it.
fn refrozen(xml: &str, entry: &Element, (rows, cols): (u32, u32)) -> Option<Edit> {
    let body = entry.inside(xml)?;
    let mut kept = String::new();
    let mut from = body.start;
    for item in entry.children(xml) {
        if OWNED
            .iter()
            .any(|name| item.name(xml).as_deref() == Some(name))
        {
            kept.push_str(xml[from..item.whole.start].trim_end());
            from = item.whole.end;
        }
    }
    kept.push_str(&xml[from..body.end]);
    let indent = indent_before(xml, body.end);
    // As deep as the items kept beside them, else one deeper than the entry.
    let kept = kept.trim_end();
    let inner = kept
        .rsplit('\n')
        .next()
        .filter(|line| kept.contains('\n') && line.trim_start().starts_with('<'))
        .map_or_else(
            || format!("{indent} "),
            |line| line[..line.len() - line.trim_start().len()].to_owned(),
        );
    Some((
        body,
        format!("{kept}\n{}{indent}", items(rows, cols, &inner)),
    ))
}

/// What an entry's items freeze, as `(rows, cols)` — the reader's rule (§3.7).
fn said(xml: &str, entry: &Element) -> (u32, u32) {
    let value = |name: &str| -> Option<u32> {
        let item = entry.child(xml, "config-item", Some(name))?;
        xml[item.inside(xml)?].trim().parse().ok()
    };
    let axis = |mode: &str, position: &str| match value(mode) {
        Some(2) => value(position).unwrap_or(0),
        _ => 0,
    };
    (
        axis("VerticalSplitMode", "VerticalSplitPosition"),
        axis("HorizontalSplitMode", "HorizontalSplitPosition"),
    )
}

/// The whitespace a line's text starts after, for the line holding byte `at`.
fn indent_before(xml: &str, at: usize) -> String {
    let line = xml[..at].rfind('\n').map_or(0, |n| n + 1);
    let text = &xml[line..at];
    if text.trim().is_empty() {
        text.to_owned()
    } else {
        String::new()
    }
}

/// What a stretch of the file becomes.
type Edit = (Range<usize>, String);

/// `xml` with `edits` made, and the prefixes they are written with declared on its root where it
/// does not: LibreOffice reads no view settings without `ooo` (§3.7). `None` for a file that means
/// something else by one of them.
fn declared(xml: &str, root: &Element, mut edits: Vec<Edit>) -> Option<String> {
    use super::names::{CONFIG, OFFICE};
    let tag = &xml[root.tag.clone()];
    let at = root.tag.end - 1;
    for (prefix, uri) in [("office", OFFICE), ("config", CONFIG), ("ooo", OOO)] {
        match xml::attribute(tag, &format!("xmlns:{prefix}")) {
            Some(declared) if declared == uri => {}
            Some(_) => return None,
            None => edits.push((at..at, format!(" xmlns:{prefix}=\"{uri}\""))),
        }
    }
    edits.sort_by_key(|(range, _)| range.start);
    let mut out = String::with_capacity(xml.len() + 1024);
    let mut from = 0;
    for (range, text) in edits {
        out.push_str(&xml[from..range.start]);
        out.push_str(&text);
        from = range.end;
    }
    Some(out + &xml[from..])
}
