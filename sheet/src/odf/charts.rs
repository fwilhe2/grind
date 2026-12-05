// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A file's charts whose only change is where their ranges point — a sheet renamed, rows moved —
//! saved as the file's own XML with those addresses spelled again, rather than written anew.

use std::collections::HashMap;

use super::source::{Source, Table};
use crate::chart::Chart;
use crate::model::Sheet;

/// The attributes that hold a chart's cell addresses (rng:456, rng:882, rng:887, rng:5551).
const ADDRESSES: &[&str] = &[
    "chart:values-cell-range-address",
    "chart:label-cell-address",
    "table:cell-range-address",
    "draw:notify-on-update-of-ranges",
];

/// What [`respelled`] gives back: the table's `table:shapes`, and in a package each chart's
/// `content.xml`.
pub(super) struct Respelled {
    pub shapes: String,
    pub parts: Vec<(String, Vec<u8>)>,
}

/// `sheet`'s charts spelled into `t`'s own XML, when they differ from the charts read only in
/// their ranges and every address the XML holds is one of those ranges; `None` otherwise.
pub(super) fn respelled(sheet: &Sheet, t: &Table, source: &Source) -> Option<Respelled> {
    let shapes = t.shapes.clone()?;
    if !t.cell_charts.is_empty() {
        return None;
    }
    let moved = moved(&t.read_charts, sheet.charts())?;
    let text = std::str::from_utf8(source.bytes.get(shapes)?).ok()?;
    let shapes = respell(text, &moved)?;
    let mut parts = Vec::new();
    if let Some(package) = source.package.as_deref() {
        for dir in &t.charts {
            let path = format!("{dir}/content.xml");
            let part = super::package::part(package, &path)?;
            let part = respell(std::str::from_utf8(&part).ok()?, &moved)?;
            parts.push((path, part.into_bytes()));
        }
    }
    Some(Respelled { shapes, parts })
}

/// Each address the charts read held, and what it reads now; `None` when anything else about a
/// chart changed, or one address became two.
fn moved(read: &[Chart], now: &[Chart]) -> Option<HashMap<String, String>> {
    if read.is_empty() || read.len() != now.len() {
        return None;
    }
    let mut map = HashMap::new();
    let mut pair = |was: &str, is: &str| match map.insert(was.to_owned(), is.to_owned()) {
        Some(before) => before == is,
        None => true,
    };
    for (was, is) in read.iter().zip(now) {
        if was.series.len() != is.series.len() {
            return None;
        }
        let mut same = was.clone();
        same.categories.clone_from(&is.categories);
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
        for (a, b) in ranges(was).into_iter().zip(ranges(is)) {
            match (a, b) {
                (None, None) => {}
                (Some(a), Some(b)) if pair(&a, &b) => {}
                _ => return None,
            }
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
    while let Some((start, end, required)) = next_address(xml, at) {
        let value = unescape(xml.get(start..end)?);
        let mapped: Option<Vec<&str>> = value
            .split_whitespace()
            .map(|token| moved.get(token).map(String::as_str))
            .collect();
        out.push_str(xml.get(at..start)?);
        match mapped {
            Some(mapped) => out.push_str(&grind_core::odf::xml::esc(&mapped.join(" "))),
            None if required => return None,
            None => out.push_str(xml.get(start..end)?),
        }
        at = end;
    }
    out.push_str(xml.get(at..)?);
    Some(out)
}

/// The first address at or after `from`, as a byte range, and whether it must be mapped: an
/// attribute's value must, a description's text need not.
fn next_address(xml: &str, from: usize) -> Option<(usize, usize, bool)> {
    let attribute = ADDRESSES
        .iter()
        .filter_map(|name| {
            let mut search = from;
            loop {
                let found = search + xml.get(search..)?.find(name)?;
                let after = found + name.len();
                let before = xml.as_bytes().get(found.checked_sub(1)?)?;
                if before.is_ascii_whitespace() && xml.get(after..)?.starts_with("=\"") {
                    let start = after + 2;
                    let end = start + xml.get(start..)?.find('"')?;
                    return Some((start, end, true));
                }
                search = after;
            }
        })
        .min();
    let description = xml.get(from..)?.find("<svg:desc>").and_then(|found| {
        let start = from + found + "<svg:desc>".len();
        let end = start + xml.get(start..)?.find('<')?;
        Some((start, end, false))
    });
    attribute.into_iter().chain(description).min()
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
