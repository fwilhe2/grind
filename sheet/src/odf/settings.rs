// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Frozen rows and columns in LibreOffice's view settings (`doc/ods-format.md` §3.7): written
//! whole for a document with no file behind it, and patched into a file's own settings, one
//! sheet's entry at a time, when a freeze changed. Everything else in them is LibreOffice's and
//! keeps its bytes.

use std::fmt::Write as _;

use grind_core::odf::xml::esc;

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

/// A flat document from a file that has no `office:settings`, given one saying which sheets are
/// frozen — where the schema puts it, after `office:meta` — or as it is when none is.
pub(crate) fn insert_flat(xml: &str, doc: &Document) -> Option<String> {
    let Some(set) = view_settings(doc) else {
        return Some(xml.to_owned());
    };
    let at = if let Some(end) = xml.find("</office:meta>") {
        end + "</office:meta>".len()
    } else {
        let root = xml.find("<office:document")?;
        root + xml[root..].find('>')? + 1
    };
    let mut xml = xml.to_owned();
    xml.insert_str(
        at,
        &format!("\n <office:settings>\n{set}\n </office:settings>"),
    );
    Some(declare(xml))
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

/// `xml` — a package's `settings.xml` or a whole flat document — with every sheet whose freeze
/// differs from what it says given an entry that says the model's. `None` when there is no
/// `office:settings` to patch, or it is not spelled with the prefixes LibreOffice writes.
pub(crate) fn patch(xml: &str, doc: &Document) -> Option<String> {
    let mut xml = xml.to_owned();
    if !xml.contains("</office:settings>") {
        return None;
    }
    let Some(set_start) = xml.find("<config:config-item-set config:name=\"ooo:view-settings\"")
    else {
        if xml.contains(":view-settings\"") {
            return None;
        }
        // No view settings at all: ours go first inside `office:settings`.
        let Some(set) = view_settings(doc) else {
            return Some(xml);
        };
        let open = xml.find("<office:settings")?;
        let after = open + xml[open..].find('>')? + 1;
        xml.insert_str(after, &format!("\n{set}"));
        return Some(declare(xml));
    };
    const TABLES: &str = "<config:config-item-map-named config:name=\"Tables\">";
    const CLOSE: &str = "</config:config-item-map-named>";
    let set_end = set_start + xml[set_start..].find("</config:config-item-set>")?;
    if !xml[set_start..set_end].contains(TABLES) {
        // View settings with no sheets in them — what a headless conversion writes: the
        // `Tables` map goes into the first view, or a view holding it at the set's end.
        let Some(tables) = tables_map(doc) else {
            return Some(xml);
        };
        const VIEWS: &str = "<config:config-item-map-indexed config:name=\"Views\">";
        if let Some(views) = xml[set_start..set_end].find(VIEWS) {
            let views = set_start + views + VIEWS.len();
            const ENTRY: &str = "<config:config-item-map-entry>";
            let at = views + xml[views..set_end].find(ENTRY)? + ENTRY.len();
            xml.insert_str(at, &format!("\n{tables}"));
        } else {
            let indent = indent_before(&xml, set_end);
            xml.insert_str(
                set_end,
                &format!(
                    " <config:config-item-map-indexed config:name=\"Views\">\n{indent}  \
                         <config:config-item-map-entry>\n{tables}\n{indent}  \
                         </config:config-item-map-entry>\n{indent} \
                         </config:config-item-map-indexed>\n{indent}"
                ),
            );
        }
        return Some(declare(xml));
    }
    const ENTRY_CLOSE: &str = "</config:config-item-map-entry>";
    let tables = set_start + xml[set_start..].find(TABLES)? + TABLES.len();
    let tables_end = tables + xml[tables..].find(CLOSE)?;
    let renamed = entries_renamed(&xml[tables..tables_end], doc);
    xml.replace_range(tables..tables_end, &renamed);
    for sheet in &doc.sheets {
        let tables = set_start + xml[set_start..].find(TABLES)? + TABLES.len();
        let tables_end = tables + xml[tables..].find(CLOSE)?;
        let open = format!(
            "<config:config-item-map-entry config:name=\"{}\">",
            esc(&sheet.name)
        );
        let found = xml[tables..tables_end].find(&open).map(|at| tables + at);
        let Some(start) = found else {
            let indent = indent_before(&xml, tables_end);
            if let Some(entry) = entry(sheet, &format!("{indent} ")) {
                xml.insert_str(tables_end, &format!(" {}{indent}", entry.trim_start()));
            }
            continue;
        };
        let body = start + open.len();
        let end = body + xml[body..].find(ENTRY_CLOSE)?;
        if said(&xml[body..end]) == sheet.frozen() {
            continue;
        }
        let kept = without_owned(&xml[body..end]);
        let (rows, cols) = sheet.frozen();
        let indent = indent_before(&xml, end);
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
        let replaced = format!("{kept}\n{}{indent}", items(rows, cols, &inner));
        xml.replace_range(body..end, &replaced);
    }
    Some(declare(xml))
}

/// The entries of a `Tables` map with each sheet's filed under the name it has now, and without
/// one a renamed sheet's takes the place of.
fn entries_renamed(entries: &str, doc: &Document) -> String {
    let tables = doc.source.as_deref().map_or(&[][..], |s| &s.tables);
    let names: Vec<(String, String)> = (doc.sheets.iter())
        .filter_map(|sheet| {
            let was = &tables.get(sheet.origin.table?)?.name;
            (*was != sheet.name).then(|| (esc(was), esc(&sheet.name)))
        })
        .collect();
    const OPEN: &str = "<config:config-item-map-entry config:name=\"";
    let mut pieces = entries.split(OPEN);
    let mut out = pieces.next().unwrap_or_default().to_owned();
    for piece in pieces {
        let (name, rest) = piece.split_once('"').unwrap_or((piece, ""));
        let now = names.iter().find(|(was, _)| was == name);
        if now.is_none() && names.iter().any(|(_, now)| now == name) {
            continue;
        }
        let name = now.map_or(name, |(_, now)| now);
        let _ = write!(out, "{OPEN}{name}\"{rest}");
    }
    out
}

/// What an entry's items freeze, as `(rows, cols)` — the reader's rule (§3.7).
fn said(entry: &str) -> (u32, u32) {
    let value = |name: &str| -> Option<u32> {
        let at = entry.find(&format!("config:name=\"{name}\""))?;
        let text = &entry[at..];
        let text = &text[text.find('>')? + 1..];
        text[..text.find('<')?].trim().parse().ok()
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

/// An entry's text without the items [`OWNED`] names, each with the whitespace before it.
fn without_owned(entry: &str) -> String {
    let mut out = entry.to_owned();
    for name in OWNED {
        let open = format!("<config:config-item config:name=\"{name}\"");
        while let Some(at) = out.find(&open) {
            const CLOSE: &str = "</config:config-item>";
            let end = match out[at..].find("/>") {
                Some(close) if !out[at..at + close].contains('>') => at + close + 2,
                _ => match out[at..].find(CLOSE) {
                    Some(close) => at + close + CLOSE.len(),
                    None => break,
                },
            };
            let from = out[..at].trim_end_matches([' ', '\t', '\n', '\r']).len();
            out.replace_range(from..end, "");
        }
    }
    out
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

/// `xmlns:config` and `xmlns:ooo` on the root of `xml`, added where the file does not declare
/// them: LibreOffice reads no view settings without `ooo` (§3.7).
fn declare(mut xml: String) -> String {
    for (prefix, uri) in [("config", super::names::CONFIG), ("ooo", OOO)] {
        if xml.contains(&format!("xmlns:{prefix}=")) {
            continue;
        }
        let root = xml
            .find("<office:document")
            .and_then(|at| xml[at..].find('>').map(|end| at + end));
        if let Some(end) = root {
            xml.insert_str(end, &format!(" xmlns:{prefix}=\"{uri}\""));
        }
    }
    xml
}
