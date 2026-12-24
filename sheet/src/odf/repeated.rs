// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `table:table-header-rows` and `table:table-header-columns` (rng:15889, rng:15846) put around the
//! rows and columns a sheet repeats on every printed page, in a table's text written without
//! regard to them (`doc/ods-format.md` §3.8).

use std::ops::Range;

use grind_core::odf::{envelope, xml};

use super::write::{apply, indent_of, qname, suffix_attr, with_leading_space};
use crate::model::Sheet;

/// The row or column elements of a table, and the wrappers around those that repeat.
#[derive(Default)]
struct Lines {
    all: Vec<Line>,
    /// The start and the end tag of each wrapper.
    wrappers: Vec<Range<usize>>,
    /// One past the last line so far, and the groups so far.
    end: u32,
    groups: usize,
}

struct Line {
    element: Range<usize>,
    start_tag: Range<usize>,
    first: u32,
    count: u32,
    repeats: bool,
    /// The group it sits in, 0 being the table; `None` where a wrapper may not go.
    parent: Option<usize>,
}

impl Lines {
    fn read(
        &mut self,
        text: &str,
        element: Range<usize>,
        axis: &str,
        parent: Option<usize>,
        repeats: bool,
    ) {
        let bytes = text.as_bytes();
        for (tag, extent) in xml::children(bytes, element) {
            let start = &text[tag.clone()];
            let name = qname(start).rsplit(':').next().unwrap_or_default();
            let Some(name) = name.strip_prefix("table-") else {
                continue;
            };
            if name == axis {
                let count = suffix_attr(start, &format!(":number-{axis}s-repeated"));
                let count = count.and_then(|n| n.trim().parse().ok()).unwrap_or(1);
                self.all.push(Line {
                    element: extent,
                    start_tag: tag,
                    first: self.end,
                    count,
                    repeats,
                    parent,
                });
                self.end = self.end.saturating_add(count);
            } else if name == format!("header-{axis}s") {
                self.read(text, extent.clone(), axis, parent, true);
                if extent.end > tag.end {
                    let end_tag = text[extent.clone()].rfind("</").unwrap_or_default();
                    self.wrappers.push(extent.start + end_tag..extent.end);
                }
                self.wrappers.push(tag);
            } else if name == format!("{axis}-group") {
                self.groups += 1;
                let group = self.groups;
                self.read(text, extent, axis, Some(group), repeats);
            } else if name == format!("{axis}s") {
                self.read(text, extent, axis, None, repeats);
            }
        }
    }

    fn repeated(&self) -> Option<(u32, u32)> {
        let mut lines = self.all.iter().filter(|line| line.repeats);
        let first = lines.next()?;
        let last = lines.next_back().unwrap_or(first);
        Some((first.first, last.first + last.count - 1))
    }
}

/// `table`, one `table:table` in prefix `tp`, with exactly the lines `sheet` repeats in wrappers.
/// Lines no one wrapper can hold, those of two groups, come back in none: the save's check of what
/// it wrote refuses that.
pub(super) fn wrapped(table: String, sheet: &Sheet, tp: &str) -> String {
    let print = sheet.print();
    let rows = one_axis(table, "row", print.repeat_rows, tp);
    one_axis(rows, "column", print.repeat_cols, tp)
}

fn one_axis(table: String, axis: &str, wanted: Option<(u32, u32)>, tp: &str) -> String {
    if wanted.is_none() && !table.contains(&format!(":table-header-{axis}s")) {
        return table;
    }
    let bytes = table.as_bytes();
    let Some(start) = bytes.iter().position(|c| *c == b'<') else {
        return table;
    };
    let mut lines = Lines::default();
    lines.read(&table, start..table.len(), axis, Some(0), false);
    if lines.repeated() == wanted {
        return table;
    }
    let mut patches: Vec<(Range<usize>, String)> = (lines.wrappers.iter())
        .map(|tag| (with_leading_space(bytes, tag.clone()), String::new()))
        .collect();
    if let Some((from, to)) = wanted {
        let inside: Vec<&Line> = (lines.all.iter())
            .filter(|line| line.first <= to && from < line.first + line.count)
            .collect();
        let parent = inside.first().and_then(|line| line.parent);
        if let (Some(first), Some(last)) = (inside.first(), inside.last())
            && parent.is_some()
            && inside.iter().all(|line| line.parent == parent)
        {
            let copy = |line: &Line, count: u32| {
                let repeated = format!("{tp}:number-{axis}s-repeated");
                let count = (count > 1).then(|| count.to_string());
                let tag = &table[line.start_tag.clone()];
                let tag = envelope::set_attributes(tag, &[(&repeated, count.as_deref())]);
                format!("{tag}{}", &table[line.start_tag.end..line.element.end])
            };
            let (open, close) = (
                format!("<{tp}:table-header-{axis}s>"),
                format!("</{tp}:table-header-{axis}s>"),
            );
            let between = format!("\n{}", indent_of(bytes, first.element.start));
            // The first and the last of them, or the one that is both, apart where the run starts
            // or ends within what it stands for.
            let piece = |line: &Line| {
                let end = line.first + line.count;
                let (a, b) = (line.first.max(from), end.min(to + 1));
                let mut out = Vec::new();
                if line.first < a {
                    out.push(copy(line, a - line.first));
                }
                if std::ptr::eq(line, *first) {
                    out.push(open.clone());
                }
                out.push(copy(line, b - a));
                if std::ptr::eq(line, *last) {
                    out.push(close.clone());
                }
                if b < end {
                    out.push(copy(line, end - b));
                }
                (line.element.clone(), out.join(&between))
            };
            patches.push(piece(first));
            if !std::ptr::eq(*first, *last) {
                patches.push(piece(last));
            }
        }
    }
    apply(bytes, 0..bytes.len(), patches)
}

#[cfg(test)]
mod tests {
    use super::one_axis;

    fn rows(table: &str, wanted: Option<(u32, u32)>) -> String {
        one_axis(table.to_owned(), "row", wanted, "t")
    }

    const PLAIN: &str = "<t:table><t:table-column/>\
        <t:table-row t:number-rows-repeated=\"3\"><t:table-cell/></t:table-row>\
        <t:table-row><t:c/></t:table-row></t:table>";

    #[test]
    fn a_wrapper_goes_around_the_rows_apart_from_their_neighbours() {
        let row = "<t:table-row><t:table-cell/></t:table-row>";
        let out = rows(PLAIN, Some((1, 1))).replace('\n', "");
        assert_eq!(
            out,
            format!(
                "<t:table><t:table-column/>{row}<t:table-header-rows>{row}</t:table-header-rows>\
                 {row}<t:table-row><t:c/></t:table-row></t:table>"
            )
        );
        let out = rows(PLAIN, Some((2, 3)));
        assert_eq!(rows(&out, Some((2, 3))), out, "nothing left to do");
        let undone = rows(&out, None);
        assert!(!undone.contains("header"), "{undone}");
        assert_eq!(undone.matches("t:number-rows-repeated=\"2\"").count(), 1);
    }

    #[test]
    fn a_wrapper_moves_and_grows() {
        let out = rows(&rows(PLAIN, Some((0, 0))), Some((0, 3)));
        assert_eq!(out.matches("<t:table-header-rows>").count(), 1);
        let inside = out.split("table-header-rows>").nth(1).unwrap();
        assert_eq!(inside.matches("<t:table-row").count(), 3, "{out}");
    }

    #[test]
    fn rows_of_two_groups_get_none() {
        let table = "<t:table><t:table-row-group><t:table-row/></t:table-row-group>\
            <t:table-row/></t:table>";
        assert_eq!(rows(table, Some((0, 1))), table);
        assert!(
            rows(table, Some((0, 0))).contains("<t:table-row-group><t:table-header-rows>")
                || rows(table, Some((0, 0))).contains("<t:table-row-group>\n<t:table-header-rows>")
        );
    }
}
