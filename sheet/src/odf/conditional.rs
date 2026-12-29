// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! LibreOffice's own spelling of conditional formats, `calcext:conditional-formats`, beside the
//! standard `style:map`s. **\[ODS\]**
//!
//! LibreOffice reads no `style:map` of a document that has one such block on any sheet, and
//! writes only a cell's first format as one. So the rules are read from both, and those a save
//! writes go into a block too where the file keeps one, and only there (`doc/ods-format.md` §3.6).

use std::fmt::Write as _;
use std::ops::Range;

use grind_core::odf::envelope;
use grind_core::odf::xml::{self, esc};

use super::source::{Source, Table};
use super::write::{
    address_renamed, beside, qname, rule_address, rule_style_name, unescape, with_leading_space,
};
use crate::model::{Document, Link, Pos, Sheet};

type Patches = Vec<(Range<usize>, String)>;

/// Whether the document `doc` is saved as has a block, once each sheet's is without the rules
/// that changed.
pub(super) fn any_left(doc: &Document, source: &Source) -> bool {
    doc.sheets.iter().any(|sheet| {
        let table = sheet.origin.table.and_then(|ti| source.tables.get(ti));
        table.is_some_and(|t| left(sheet, t, &source.bytes).is_some_and(|(_, some)| some))
    })
}

/// The patches to a sheet's block: where the rules changed, the conditions the model reads are
/// taken out, and `spelled` writes the rules there are now; a renamed sheet's ranges name it anew.
/// Everything else in it (a colour scale, a data bar) stays.
pub(super) fn patched(sheet: &Sheet, t: &Table, bytes: &[u8], spelled: bool) -> Patches {
    let ours = if spelled && sheet.origin.rules {
        rules(sheet, &prefix(t, bytes))
    } else {
        String::new()
    };
    match (left(sheet, t, bytes), &t.conditional_formats) {
        (Some((mut patches, true)), Some(block)) => {
            if !ours.is_empty() {
                patches.push(last_in(bytes, block, &ours));
            }
            patches
        }
        (Some(_), Some(block)) if ours.is_empty() => {
            vec![(with_leading_space(bytes, block.clone()), String::new())]
        }
        (Some(_), Some(block)) => {
            let ours = wrapped(&ours, &prefix(t, bytes));
            let ours = beside(bytes, block.start, &ours);
            vec![(block.clone(), ours.trim_start().to_owned())]
        }
        _ if ours.is_empty() => Vec::new(),
        _ => vec![last_in(bytes, &t.range, &wrapped(&ours, "calcext"))],
    }
}

/// The block of a sheet written whole.
pub(super) fn fresh(sheet: &Sheet) -> Option<String> {
    let ours = rules(sheet, "calcext");
    (!ours.is_empty()).then(|| wrapped(&ours, "calcext"))
}

/// What a save takes out of a sheet's block, and whether the block is still there afterwards.
/// `None` for a sheet without one.
fn left(sheet: &Sheet, t: &Table, bytes: &[u8]) -> Option<(Patches, bool)> {
    let block = t.conditional_formats.clone()?;
    let p = prefix(t, bytes);
    let ranges = format!("{p}:target-range-address");
    let base = format!("{p}:base-cell-address");
    let value = format!("{p}:value");
    let mut patches = Vec::new();
    // Even an empty one hides the maps, so one whose rules did not change counts as it stands.
    let mut some = !sheet.origin.rules;
    for (tag, element) in xml::children(bytes, block) {
        let children = xml::children(bytes, element.clone());
        let superseded = |tag: &Range<usize>| {
            let text = std::str::from_utf8(&bytes[tag.clone()]).unwrap_or("");
            let said = |name| xml::attribute(text, name).map_or_default(unescape);
            sheet.origin.rules
                && qname(text) == format!("{p}:condition")
                && condition(&said(&value), &said(&base), &t.name).is_some()
        };
        if children.iter().all(|(tag, _)| superseded(tag)) && sheet.origin.rules {
            patches.push((with_leading_space(bytes, element), String::new()));
            continue;
        }
        some = true;
        patches.extend(renamed(sheet, t, bytes, &tag, &ranges));
        for (tag, extent) in children {
            if superseded(&tag) {
                patches.push((with_leading_space(bytes, extent), String::new()));
            } else {
                patches.extend(renamed(sheet, t, bytes, &tag, &base));
            }
        }
    }
    Some((patches, some))
}

/// The start tag at `tag` with the addresses in its attribute `name` following their sheet's new
/// name: LibreOffice drops a format whose range is on a sheet it does not find.
fn renamed(
    sheet: &Sheet,
    t: &Table,
    bytes: &[u8],
    tag: &Range<usize>,
    name: &str,
) -> Option<(Range<usize>, String)> {
    if sheet.name == t.name {
        return None;
    }
    let text = std::str::from_utf8(&bytes[tag.clone()]).ok()?;
    let was = xml::attribute(text, name).map(unescape)?;
    let now = crate::print::addresses(&was)
        .map(|one| address_renamed(one, &t.name, &sheet.name).unwrap_or_else(|| one.to_owned()))
        .collect::<Vec<_>>()
        .join(" ");
    Some((
        tag.clone(),
        envelope::set_attributes(text, &[(name, Some(&now))]),
    ))
}

/// The sheet's rules, one `conditional-format` each in their order, of which LibreOffice draws the
/// first that holds.
fn rules(sheet: &Sheet, p: &str) -> String {
    let mut out = String::new();
    for rule in sheet.rules() {
        let ranges = (rule.ranges.iter())
            .map(|(start, end)| {
                format!(
                    "{}:{}",
                    rule_address(sheet, *start),
                    rule_address(sheet, *end)
                )
            })
            .collect::<Vec<_>>()
            .join(" ");
        let _ = writeln!(
            out,
            "<{p}:conditional-format {p}:target-range-address=\"{}\">\
             <{p}:condition {p}:apply-style-name=\"{}\" {p}:value=\"{}\" \
             {p}:base-cell-address=\"{}\"/></{p}:conditional-format>",
            esc(&ranges),
            rule_style_name(&rule.style),
            esc(&crate::rule::calcext_condition(&rule.condition)),
            esc(&rule_address(sheet, rule.base)),
        );
    }
    out
}

fn wrapped(formats: &str, p: &str) -> String {
    format!("<{p}:conditional-formats>\n{formats}</{p}:conditional-formats>")
}

/// The prefix the file's block is spelled with.
fn prefix(t: &Table, bytes: &[u8]) -> String {
    let block = t.conditional_formats.clone().map(|block| &bytes[block]);
    let text = block.and_then(|block| std::str::from_utf8(block).ok());
    let name = text.and_then(|text| qname(text).split_once(':'));
    name.map_or("calcext", |(prefix, _)| prefix).to_owned()
}

/// The patch that puts `text` last in `element`, on lines like the child before it.
fn last_in(bytes: &[u8], element: &Range<usize>, text: &str) -> (Range<usize>, String) {
    let inside = &bytes[element.clone()];
    let close = inside.iter().rposition(|c| *c == b'<');
    let close = element.start + close.unwrap_or(inside.len());
    let at = with_leading_space(bytes, close..close).start;
    let like = xml::children(bytes, element.clone()).pop();
    let like = like.map_or(element.start, |(tag, _)| tag.start);
    (at..at, beside(bytes, like, text))
}

/// A `calcext:condition` as the model's condition and the cell it is written from: `formula-is(…)`,
/// `between(…)`, `not-between(…)` or a comparison (`>3`), the spellings LibreOffice gives the
/// standard map's three kinds (`doc/ods-format.md` §3.6). `None` for any other, or one written
/// from a cell that is not on `sheet`, which the file keeps.
pub(crate) fn condition(value: &str, base: &str, sheet: &str) -> Option<(String, Pos)> {
    let base = Link::parse(base, sheet).filter(|link| link.sheet.is_none())?;
    let value = value.trim();
    let standard = if value.starts_with("formula-is(") {
        value.replacen("formula-is", "is-true-formula", 1)
    } else if value.starts_with("between(") || value.starts_with("not-between(") {
        format!("cell-content-is-{value}")
    } else {
        format!("cell-content(){value}")
    };
    Some((
        crate::rule::from_odf_condition(&standard, base.pos)?,
        base.pos,
    ))
}
