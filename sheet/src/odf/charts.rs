// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a save does to each chart a file holds. One whose place, size or ranges changed keeps its
//! own XML with those attributes spelled again; one changed in any other way is written anew; and
//! the charts beside it keep every byte.

use std::collections::HashMap;
use std::ops::Range;

use grind_core::odf::envelope;
use grind_core::odf::names::SVG;
use grind_core::odf::xml::{self, esc, tag_end};

use super::source::{ReadChart, Source, Table};
use super::write::qname;
use crate::chart::Chart;
use crate::model::{Document, Sheet};

/// The attributes that hold a chart's cell addresses (rng:456, rng:882, rng:887, rng:5551).
const ADDRESSES: &[&str] = &[
    "chart:values-cell-range-address",
    "chart:label-cell-address",
    "table:cell-range-address",
    "draw:notify-on-update-of-ranges",
];

/// What becomes of one chart of the file.
#[derive(Debug, PartialEq)]
pub(super) enum Fate {
    Keep,
    /// Its `draw:frame` spelled again, and in a package its `content.xml` by path.
    Respell(String, Option<(String, Vec<u8>)>),
    /// The sheet's chart with this index, written in its place.
    Write(usize),
    Remove,
}

/// What a save does to the charts of one sheet.
#[derive(Default)]
pub(super) struct Changes {
    /// For each chart of the file, in its order.
    pub fates: Vec<Fate>,
    /// The charts the file has no place for, each with the file's chart it is drawn before.
    pub added: Vec<(usize, Option<usize>)>,
}

impl Changes {
    /// Whether the file's chart `index` is not in what this save writes.
    pub(super) fn rewrites(&self, index: usize) -> bool {
        matches!(self.fates[index], Fate::Write(_) | Fate::Remove)
    }

    /// The package's chart documents to replace, by path.
    pub(super) fn parts(self) -> impl Iterator<Item = (String, Vec<u8>)> {
        self.fates.into_iter().filter_map(|fate| match fate {
            Fate::Respell(_, part) => part,
            _ => None,
        })
    }
}

/// [`Changes`] for each table of `source` whose charts an edit touched, by its index.
pub(super) fn changes(doc: &Document, source: &Source) -> HashMap<usize, Changes> {
    let of = |sheet: &Sheet| {
        let index = sheet.origin.table.filter(|_| sheet.origin.charts)?;
        let table = source.tables.get(index)?;
        Some((index, changed(sheet.charts(), table, source)))
    };
    doc.sheets.iter().filter_map(of).collect()
}

/// Each chart of the file beside the one it is now: itself where nothing changed, and otherwise
/// one in the same place or with the same contents. One like none of them is gone, and another
/// that has its number since does not take over its name and description.
fn changed(now: &[Chart], table: &Table, source: &Source) -> Changes {
    let read = &table.charts;
    let same = |was: &Chart, is: &Chart| was == is;
    let akin = |was: &Chart, is: &Chart| place(was) == place(is) || moved(was, is).is_some();
    let mut partners: Vec<Option<usize>> = vec![None; read.len()];
    for alike in [&same as &dyn Fn(&Chart, &Chart) -> bool, &akin] {
        for i in 0..read.len() {
            if partners[i].is_none() {
                // Between its neighbours', since both lists are in the order charts are drawn.
                let from = partners[..i].iter().flatten().max().map_or(0, |j| j + 1);
                let to = partners[i..].iter().flatten().min().copied();
                partners[i] =
                    (from..to.unwrap_or(now.len())).find(|j| alike(&read[i].chart, &now[*j]));
            }
        }
    }
    let fates = read.iter().zip(&partners).map(|(read, partner)| {
        let Some(index) = *partner else {
            return Fate::Remove;
        };
        match &now[index] {
            now if read.chart == *now => Fate::Keep,
            // One in a cell is placed by the cell, and its row may be written again.
            _ if read.in_cell => Fate::Write(index),
            now => respelled(read, now, source).unwrap_or(Fate::Write(index)),
        }
    });
    let added = (0..now.len())
        .filter(|index| !partners.contains(&Some(*index)))
        .map(|index| {
            let next = partners.iter().position(|p| p.is_some_and(|p| p > index));
            (index, next)
        });
    Changes {
        fates: fates.collect(),
        added: added.collect(),
    }
}

/// Where a chart stands and how large it is, each as the attribute that says it.
fn place(chart: &Chart) -> [(&'static str, &str); 4] {
    [
        ("svg:x", &chart.x),
        ("svg:y", &chart.y),
        ("svg:width", &chart.width),
        ("svg:height", &chart.height),
    ]
}

/// `read` with `now`'s place, size and ranges spelled into its own XML; `None` when anything else
/// about it changed, or it holds an address that is none of its ranges.
fn respelled(read: &ReadChart, now: &Chart, source: &Source) -> Option<Fate> {
    let was = &read.chart;
    let moved = moved(was, now)?;
    let mut frame = respell(
        std::str::from_utf8(source.bytes.get(read.frame.clone())?).ok()?,
        &moved,
    )?;
    let mut part = None;
    if let Some(directory) = &read.part {
        let path = format!("{directory}/content.xml");
        let content = super::package::part(source.package.as_deref()?, &path)?;
        part = Some((path, respell(std::str::from_utf8(&content).ok()?, &moved)?));
    }
    let place: Vec<(&str, Option<&str>)> = (place(was).iter().zip(place(now)))
        .filter(|(was, now)| *was != now)
        .map(|(_, (name, now))| (name, Some(now)))
        .collect();
    if !place.is_empty() {
        if envelope::prefix_for(&source.bytes, SVG).as_deref() != Some("svg") {
            return None;
        }
        set(&mut frame, 0, &place);
        // The chart's own document states its size too.
        let size: Vec<_> = (place.iter().copied())
            .filter(|(name, _)| matches!(*name, "svg:width" | "svg:height"))
            .collect();
        let document = part.as_mut().map_or(&mut frame, |(_, content)| content);
        let chart = (document.match_indices("<chart:chart"))
            .map(|(at, _)| at)
            .find(|at| qname(&document[*at..]) == "chart:chart");
        if let Some(at) = chart {
            set(document, at, &size);
        }
    }
    Some(Fate::Respell(
        frame,
        part.map(|(path, content)| (path, content.into_bytes())),
    ))
}

/// `ours`, a chart's `draw:frame` as this writer spells it, in the file's own `frame`: its name,
/// its layer and its description stay, and the chart and LibreOffice's picture of it are replaced.
pub(super) fn in_its_frame(
    bytes: &[u8],
    frame: Range<usize>,
    chart: &Chart,
    ours: &str,
) -> Option<String> {
    let ours = ours.trim();
    let tag = ours.get(..tag_end(ours.as_bytes(), 0)?)?;
    let object = ours.strip_prefix(tag)?.strip_suffix("</draw:frame>")?;
    let place = place(chart).map(|(name, value)| (name, Some(value)));
    let mut out = String::new();
    let mut at = frame.start;
    let mut written = false;
    for (tag, extent) in xml::children(bytes, frame.clone()) {
        let name = qname(std::str::from_utf8(&bytes[tag]).ok()?);
        if !matches!(name, "draw:object" | "draw:image") {
            continue;
        }
        out.push_str(std::str::from_utf8(&bytes[at..extent.start]).ok()?);
        if name == "draw:object" && !written {
            out.push_str(object.trim());
            written = true;
        }
        at = extent.end;
    }
    out.push_str(std::str::from_utf8(&bytes[at..frame.end]).ok()?);
    set(&mut out, 0, &place);
    written.then_some(out)
}

/// Set the attributes of the start tag at `at`.
fn set(xml: &mut String, at: usize, attributes: &[(&str, Option<&str>)]) {
    if let Some(end) = tag_end(xml.as_bytes(), at) {
        let tag = envelope::set_attributes(&xml[at..end], attributes);
        xml.replace_range(at..end, &tag);
    }
}

/// Each address `was` held, and what it reads now; `None` when more than the ranges, the place
/// and the size changed, or one address became two.
fn moved(was: &Chart, is: &Chart) -> Option<HashMap<String, String>> {
    if was.series.len() != is.series.len() {
        return None;
    }
    let mut same = was.clone();
    same.categories.clone_from(&is.categories);
    same.x.clone_from(&is.x);
    same.y.clone_from(&is.y);
    same.width.clone_from(&is.width);
    same.height.clone_from(&is.height);
    for (series, now) in same.series.iter_mut().zip(&is.series) {
        series.values.clone_from(&now.values);
        series.label.clone_from(&now.label);
    }
    if same != *is {
        return None;
    }
    let ranges = |chart: &Chart| {
        let mut all: Vec<Option<String>> = vec![chart.categories.clone()];
        for series in &chart.series {
            all.push(Some(series.values.clone()));
            all.push(series.label.clone());
        }
        all
    };
    let mut map = HashMap::new();
    for (a, b) in ranges(was).into_iter().zip(ranges(is)) {
        match (a, b) {
            (None, None) => {}
            (Some(a), Some(b)) => {
                if *map.entry(a).or_insert_with(|| b.clone()) != b {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(map)
}

/// `xml` with every address attribute's addresses mapped through `moved`; `None` when one holds
/// an address `moved` does not know. An `svg:desc` whose text is addresses `moved` knows — where
/// LibreOffice's copy of the data records the cells each column came from — is mapped too.
fn respell(xml: &str, moved: &HashMap<String, String>) -> Option<String> {
    let mut out = String::with_capacity(xml.len());
    let mut at = 0;
    for (range, required) in addresses(xml) {
        let value = unescape(&xml[range.clone()]);
        let mapped: Option<Vec<&str>> = value
            .split_whitespace()
            .map(|token| moved.get(token).map(String::as_str))
            .collect();
        out.push_str(&xml[at..range.start]);
        match mapped {
            Some(mapped) => out.push_str(&esc(&mapped.join(" "))),
            None if required => return None,
            None => out.push_str(&xml[range.clone()]),
        }
        at = range.end;
    }
    out.push_str(&xml[at..]);
    Some(out)
}

/// Where `xml` holds addresses, in order, and whether each must be mapped: an attribute's value
/// must, a description's text need not.
fn addresses(xml: &str) -> Vec<(Range<usize>, bool)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = xml[at..].find('<').map(|n| at + n) {
        let Some(end) = tag_end(xml.as_bytes(), start) else {
            break;
        };
        let tag = &xml[start..end];
        for attribute in xml::attributes(tag) {
            if ADDRESSES.contains(&attribute.name) {
                let close = start + attribute.range.end - 1;
                found.push((close - attribute.value.len()..close, true));
            }
        }
        if qname(tag) == "svg:desc" && !tag.ends_with("/>") {
            let text = xml[end..].find('<').map_or(xml.len(), |n| end + n);
            found.push((end..text, false));
        }
        at = end;
    }
    found
}

fn unescape(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_address_is_mapped_or_nothing_is() {
        let moved = HashMap::from([
            ("S.A1:S.A3".to_owned(), "S.A2:S.A4".to_owned()),
            ("S.B1".to_owned(), "S.B1".to_owned()),
        ]);
        assert_eq!(
            respell(
                r#"<draw:object draw:notify-on-update-of-ranges="S.A1:S.A3 S.B1"><chart:series chart:values-cell-range-address="S.A1:S.A3"/>"#,
                &moved
            )
            .as_deref(),
            Some(
                r#"<draw:object draw:notify-on-update-of-ranges="S.A2:S.A4 S.B1"><chart:series chart:values-cell-range-address="S.A2:S.A4"/>"#
            )
        );
        assert_eq!(
            respell(
                r#"<chart:plot-area table:cell-range-address="S.A1:S.B3"/>"#,
                &moved
            ),
            None
        );
        assert_eq!(
            respell(
                "<svg:desc>S.A1:S.A3</svg:desc><svg:desc>A slice</svg:desc>",
                &moved
            )
            .as_deref(),
            Some("<svg:desc>S.A2:S.A4</svg:desc><svg:desc>A slice</svg:desc>")
        );
    }
}
