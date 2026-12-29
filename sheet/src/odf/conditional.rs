// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! LibreOffice's own spelling of conditional formats, `calcext:conditional-formats`, beside the
//! standard `style:map`s, and the only one of data bars. **\[ODS\]**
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
use crate::bar::{Axis, DataBar, End};
use crate::model::{Document, Link, Pos, Sheet};

type Patches = Vec<(Range<usize>, String)>;

/// Whether the document `doc` is saved as has a block: a data bar needs one, and one of the file's
/// stays unless all it said has changed.
pub(super) fn any(doc: &Document, source: Option<&Source>) -> bool {
    doc.sheets.iter().any(|sheet| {
        let table = (sheet.origin.table).and_then(|ti| source?.tables.get(ti));
        let kept = || left(sheet, table?, &source?.bytes).map(|(_, some)| some);
        !sheet.bars().is_empty() || kept().unwrap_or(false)
    })
}

/// The patches to a sheet's block: where the rules or the data bars changed, those the model reads
/// are taken out and written as they are now, the rules only where `spelled`; a renamed sheet's
/// ranges name it anew. Everything else in it (a colour scale) stays.
pub(super) fn patched(sheet: &Sheet, t: &Table, bytes: &[u8], spelled: bool) -> Patches {
    let p = prefix(t, bytes);
    let mut ours = String::new();
    if spelled && sheet.origin.rules {
        ours.push_str(&rules(sheet, &p));
    }
    if sheet.origin.bars {
        ours.push_str(&bars(sheet, &p));
    }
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
            let ours = wrapped(&ours, &p);
            let ours = beside(bytes, block.start, &ours);
            vec![(block.clone(), ours.trim_start().to_owned())]
        }
        _ if ours.is_empty() => Vec::new(),
        _ => vec![last_in(bytes, &t.range, &wrapped(&ours, "calcext"))],
    }
}

/// The block of a sheet written whole.
pub(super) fn fresh(sheet: &Sheet) -> Option<String> {
    let ours = rules(sheet, "calcext") + &bars(sheet, "calcext");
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
    // Even an empty one hides the maps, so one nothing changed in counts as it stands.
    let changed = sheet.origin.rules || sheet.origin.bars;
    let mut some = !changed;
    for (tag, element) in xml::children(bytes, block) {
        let children = xml::children(bytes, element.clone());
        let text = |tag: &Range<usize>| std::str::from_utf8(&bytes[tag.clone()]).unwrap_or("");
        let range = xml::attribute(text(&tag), &ranges).map_or_default(unescape);
        let superseded = |(tag, extent): &(Range<usize>, Range<usize>)| {
            let said = |name| xml::attribute(text(tag), name).map_or_default(unescape);
            match qname(text(tag)).split_once(':') {
                Some((_, "condition")) => {
                    sheet.origin.rules && condition(&said(&value), &said(&base), &t.name).is_some()
                }
                Some((_, "data-bar")) => {
                    sheet.origin.bars && written_bar(bytes, extent, tag, &p, &range).is_some()
                }
                _ => false,
            }
        };
        if changed && children.iter().all(superseded) {
            patches.push((with_leading_space(bytes, element), String::new()));
            continue;
        }
        some = true;
        patches.extend(renamed(sheet, t, bytes, &tag, &ranges));
        for child in children {
            let (tag, extent) = &child;
            if superseded(&child) {
                patches.push((with_leading_space(bytes, extent.clone()), String::new()));
            } else {
                patches.extend(renamed(sheet, t, bytes, tag, &base));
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
        let ranges = addresses(sheet, &rule.ranges);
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

fn addresses(sheet: &Sheet, ranges: &[(Pos, Pos)]) -> String {
    (ranges.iter())
        .map(|(start, end)| {
            let (start, end) = (rule_address(sheet, *start), rule_address(sheet, *end));
            format!("{start}:{end}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The sheet's data bars, one `conditional-format` each: of two on a cell the first is drawn.
fn bars(sheet: &Sheet, p: &str) -> String {
    let mut out = String::new();
    for bar in sheet.bars() {
        let mut said = String::new();
        let mut say = |name: &str, value: &str| {
            let _ = write!(said, " {p}:{name}=\"{}\"", esc(value));
        };
        if bar.lengths.0 != 0.0 {
            say("min-length", &bar.lengths.0.to_string());
        }
        say("max-length", &bar.lengths.1.to_string());
        if !bar.gradient {
            say("gradient", "false");
        }
        if !bar.show_value {
            say("show-value", "false");
        }
        match bar.axis {
            Axis::Automatic => {}
            axis => say("axis-position", axis.word()),
        }
        say("positive-color", &bar.color);
        if let Some(negative) = &bar.negative {
            say("negative-color", negative);
        }
        say("axis-color", bar.axis_color.as_deref().unwrap_or(BLACK));
        let entry = |end: &End, side: &str| {
            let (kind, value) = match end {
                End::Automatic => (format!("auto-{side}"), "0".to_owned()),
                End::Extreme => (side.to_owned(), "0".to_owned()),
                End::Number(n) => ("number".to_owned(), n.to_string()),
                End::Percent(n) => ("percent".to_owned(), n.to_string()),
                End::Percentile(n) => ("percentile".to_owned(), n.to_string()),
                End::Formula(formula) => ("formula".to_owned(), format!("={formula}")),
            };
            format!(
                "<{p}:formatting-entry {p}:value=\"{}\" {p}:type=\"{kind}\"/>",
                esc(&value)
            )
        };
        let _ = writeln!(
            out,
            "<{p}:conditional-format {p}:target-range-address=\"{}\">\
             <{p}:data-bar{said}>{}{}</{p}:data-bar></{p}:conditional-format>",
            esc(&addresses(sheet, &bar.ranges)),
            entry(&bar.ends.0, "minimum"),
            entry(&bar.ends.1, "maximum"),
        );
    }
    out
}

const BLACK: &str = "#000000";

/// What a file says of a data bar, attribute by attribute.
#[derive(Default)]
pub(crate) struct BarSaid {
    bar: Option<DataBar>,
    entries: usize,
}

impl BarSaid {
    /// Of the bar over `ranges` whose attributes `said` gives by local name.
    pub(crate) fn new(ranges: &str, said: impl Fn(&str) -> Option<String>) -> Self {
        let on = |name| match said(name).as_deref() {
            None | Some("true") => Some(true),
            Some("false") => Some(false),
            Some(_) => None,
        };
        let number = |name, usual: f64| said(name).map_or(Some(usual), |n| n.trim().parse().ok());
        let color = said("positive-color").unwrap_or_else(|| BLACK.to_owned());
        let axis = said("axis-position");
        let bar = || {
            Some(DataBar {
                ranges: crate::print::addresses(ranges)
                    .map(crate::print::print_range)
                    .collect::<Option<_>>()?,
                negative: said("negative-color").filter(|negative| *negative != color),
                axis_color: said("axis-color").filter(|axis| axis != BLACK),
                axis: axis.map_or(Some(Axis::Automatic), |word| Axis::named(&word))?,
                lengths: (number("min-length", 0.0)?, number("max-length", 100.0)?),
                ends: (End::Automatic, End::Automatic),
                gradient: on("gradient")?,
                show_value: on("show-value")?,
                color: color.clone(),
            })
        };
        BarSaid {
            bar: bar().filter(|bar| bar.wrong().is_none()),
            entries: 0,
        }
    }

    /// Its next `formatting-entry`, the shortest bar's first.
    pub(crate) fn entry(&mut self, said: impl Fn(&str) -> Option<String>) {
        let side = ["minimum", "maximum"].get(self.entries);
        self.entries += 1;
        let of = |name| said(name).unwrap_or_default();
        let end = side.and_then(|side| end(&of("type"), &of("value"), side));
        self.bar = self.bar.take().zip(end).map(|(mut bar, end)| {
            if self.entries == 1 {
                bar.ends.0 = end;
            } else {
                bar.ends.1 = end;
            }
            bar
        });
    }

    /// Whether the model holds all it said so far.
    pub(crate) fn known(&self) -> bool {
        self.bar.is_some()
    }

    /// The bar, or `None` where it says something the model does not hold: the file keeps that one.
    pub(crate) fn bar(self) -> Option<DataBar> {
        self.bar.filter(|_| self.entries == 2)
    }
}

/// `None` for an end that stands for nothing, too.
fn end(kind: &str, value: &str, side: &str) -> Option<End> {
    let number = || value.trim().parse().ok();
    let end = match kind {
        "number" => End::Number(number()?),
        "percent" => End::Percent(number()?),
        "percentile" => End::Percentile(number()?),
        "formula" => {
            let formula = value.trim();
            End::Formula(formula.strip_prefix('=').unwrap_or(formula).to_owned())
        }
        kind if kind == side => End::Extreme,
        kind if kind.strip_prefix("auto-") == Some(side) => End::Automatic,
        _ => return None,
    };
    end.wrong().is_none().then_some(end)
}

/// The bar the element at `extent` with the start tag `tag` says.
fn written_bar(
    bytes: &[u8],
    extent: &Range<usize>,
    tag: &Range<usize>,
    p: &str,
    ranges: &str,
) -> Option<DataBar> {
    let said = |tag: &Range<usize>, name: &str| {
        let text = std::str::from_utf8(&bytes[tag.clone()]).ok()?;
        xml::attribute(text, &format!("{p}:{name}")).map(unescape)
    };
    let mut bar = BarSaid::new(ranges, |name| said(tag, name));
    for (tag, _) in xml::children(bytes, extent.clone()) {
        bar.entry(|name| said(&tag, name));
    }
    bar.bar()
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
