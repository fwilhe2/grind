// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A save after rows or columns were put in or taken out (`doc/insert-rows.md` §2): the same
//! lines are first put into and taken out of the file's own XML, and the document is then saved
//! into that. A cell that only moved keeps its element, with whatever the model does not hold —
//! a note, a hyperlink, a validation.

use std::ops::Range;

use grind_core::odf::envelope;

use super::source::{RowElement, Source, Table};
use super::write::{
    apply, indent_of, scan_all_cells, suffix_attr, table_prefix, with_leading_space,
};
use crate::model::{Document, Link, Move, Pos};
use crate::{MAX_COLS, MAX_ROWS, Result};

/// A run of a sheet's rows or columns as they are now.
#[derive(Clone, Debug, PartialEq)]
enum Run {
    /// Lines the file has, by where it has them.
    File(Range<u32>),
    New(u32),
}

impl Run {
    fn len(&self) -> u32 {
        match self {
            Self::File(lines) => lines.end - lines.start,
            Self::New(count) => *count,
        }
    }

    /// The first `count` lines of it and the rest.
    fn split(self, count: u32) -> (Self, Self) {
        match self {
            Self::File(lines) => {
                let at = lines.start + count;
                (Self::File(lines.start..at), Self::File(at..lines.end))
            }
            Self::New(all) => (Self::New(count), Self::New(all - count)),
        }
    }
}

/// `runs` up to line `at`, and from there.
fn split(runs: Vec<Run>, at: u32) -> (Vec<Run>, Vec<Run>) {
    let (mut before, mut after) = (Vec::new(), Vec::new());
    let mut line = 0;
    for run in runs {
        let (head, tail) = {
            let count = at.saturating_sub(line).min(run.len());
            line += run.len();
            run.split(count)
        };
        before.extend((head.len() > 0).then_some(head));
        after.extend((tail.len() > 0).then_some(tail));
    }
    (before, after)
}

/// The lines after `moves`, of which the file had `limit`.
fn moved(moves: impl Iterator<Item = Move>, limit: u32) -> Vec<Run> {
    let mut runs = vec![Run::File(0..limit)];
    for m in moves {
        let (mut before, after) = split(runs, m.at);
        if m.inserted {
            before.push(Run::New(m.count));
            before.extend(after);
        } else {
            before.extend(split(after, m.count).1);
        }
        runs = before;
    }
    // Undone moves leave neighbours that are one run again.
    let mut joined: Vec<Run> = Vec::new();
    for run in split(runs, limit).0 {
        match (joined.last_mut(), run) {
            (Some(Run::File(last)), Run::File(next)) if last.end == next.start => {
                last.end = next.end;
            }
            (_, run) => joined.push(run),
        }
    }
    joined
}

/// Where the file's line `line` is now, or — for one taken out — the line now in its place.
fn now(runs: &[Run], line: u32) -> (u32, bool) {
    let mut at = 0;
    for run in runs {
        if let Run::File(lines) = run {
            if line < lines.start {
                return (at, false);
            }
            if lines.contains(&line) {
                return (at + line - lines.start, true);
            }
        }
        at += run.len();
    }
    (at, false)
}

/// What becomes of an element standing for the file's lines `lines`: the runs of it that are left,
/// and the new lines that go before and between them.
fn within(runs: &[Run], lines: &Range<u32>) -> Vec<Run> {
    let mut out = Vec::new();
    let mut at = 0;
    for run in runs {
        match run {
            Run::File(kept) => {
                let left = kept.start.max(lines.start)..kept.end.min(lines.end);
                out.extend((left.start < left.end).then_some(Run::File(left)));
                at = kept.end;
            }
            Run::New(count) if lines.contains(&at) => out.push(Run::New(*count)),
            Run::New(_) => {}
        }
    }
    out
}

/// One line of elements — a table's rows, its columns, a row's cells — with lines moved.
struct Elements<'a> {
    bytes: &'a [u8],
    runs: &'a [Run],
    /// The attribute an element says how many lines it stands for in.
    repeated: String,
    /// A new line, its attributes left out: what its tag starts with and what follows them.
    blank: (String, &'a str),
    between: String,
}

impl Elements<'_> {
    fn blank(&self, count: u32) -> String {
        let (tag, rest) = &self.blank;
        let count = (count > 1).then(|| format!(" {}=\"{count}\"", self.repeated));
        format!("{tag}{}{rest}", count.unwrap_or_default())
    }

    /// A new line in place of the `first`, every one of the table's having been deleted: it has at
    /// least one of each.
    fn keep_one(&self, first: Option<&Range<usize>>, patches: &mut Vec<(Range<usize>, String)>) {
        if let Some(first) = first {
            patches.retain(|(range, _)| range.end != first.end);
            patches.push((first.clone(), self.blank(1)));
        }
    }

    /// The patch to the element at `range` standing for `lines`, whose content is `inside`; `None`
    /// where nothing about it changes.
    fn patch(
        &self,
        range: &Range<usize>,
        lines: Range<u32>,
        inside: Option<&str>,
    ) -> Option<(Range<usize>, String)> {
        let pieces = within(self.runs, &lines);
        if inside.is_none() && pieces == [Run::File(lines)] {
            return None;
        }
        if pieces.is_empty() {
            return Some((with_leading_space(self.bytes, range.clone()), String::new()));
        }
        let element = String::from_utf8_lossy(&self.bytes[range.clone()]);
        let tag_end = element.find('>').map_or(element.len(), |at| at + 1);
        let (tag, own) = element.split_at(tag_end);
        let pieces: Vec<String> = pieces
            .iter()
            .map(|piece| match piece {
                Run::New(count) => self.blank(*count),
                Run::File(lines) => {
                    let count = (lines.len() > 1).then(|| lines.len().to_string());
                    let tag = envelope::set_attributes(tag, &[(&self.repeated, count.as_deref())]);
                    format!("{tag}{}", inside.unwrap_or(own))
                }
            })
            .collect();
        Some((range.clone(), pieces.join(&self.between)))
    }
}

/// `doc` as it would be had its file been read with its rows and columns already where they are,
/// or `None` when none moved.
pub(super) fn into_moved_file(doc: &Document, source: &Source) -> Result<Option<Document>> {
    let bytes = &source.bytes;
    let mut patches = Vec::new();
    for sheet in &doc.sheets {
        let moves = &sheet.origin.moves;
        let Some(t) = sheet.origin.table.and_then(|ti| source.tables.get(ti)) else {
            continue;
        };
        if !moves.is_empty() {
            let along = |columns| moves.iter().copied().filter(move |m| m.columns == columns);
            let rows = moved(along(false), MAX_ROWS);
            let cols = moved(along(true), MAX_COLS);
            patches.extend(table(bytes, &table_prefix(source), t, &rows, &cols));
        }
    }
    if patches.is_empty() {
        return Ok(None);
    }
    let content = apply(bytes, 0..bytes.len(), patches);
    let content = without_empty_groups(content, &table_prefix(source)).into_bytes();
    let file = match &source.package {
        Some(package) => envelope::repackage(package, &content, &[], &[], &[])?,
        None => content,
    };
    let mut doc = doc.clone();
    doc.source = super::read(&file)?.source;
    for sheet in &mut doc.sheets {
        sheet.origin.moves.clear();
    }
    Ok(Some(doc))
}

/// The patches that move a table's rows by `rows` and its columns by `cols`.
fn table(
    bytes: &[u8],
    tp: &str,
    t: &Table,
    rows: &[Run],
    cols: &[Run],
) -> Vec<(Range<usize>, String)> {
    let columns_moved = cols != [Run::File(0..MAX_COLS)];
    let repeated = format!("{tp}:number-columns-repeated");
    let mut patches = Vec::new();

    if columns_moved {
        let elements = Elements {
            bytes,
            runs: cols,
            repeated: repeated.clone(),
            blank: (format!("<{tp}:table-column"), "/>"),
            between: t
                .columns
                .first()
                .map_or_default(|first| format!("\n{}", indent_of(bytes, first.start))),
        };
        let (mut at, mut left, mut first) = (0, 0, None);
        for range in t.columns.iter().flat_map(|range| columns(bytes, range)) {
            let element = String::from_utf8_lossy(&bytes[range.clone()]);
            let count = suffix_attr(&element, ":number-columns-repeated")
                .and_then(|n| n.trim().parse().ok())
                .unwrap_or(1);
            left += within(cols, &(at..at + count)).len();
            patches.extend(elements.patch(&range, at..at + count, None));
            at += count;
            first.get_or_insert(range);
        }
        if left == 0 {
            elements.keep_one(first.as_ref(), &mut patches);
        }
    }

    let elements = Elements {
        bytes,
        runs: rows,
        repeated: format!("{tp}:number-rows-repeated"),
        blank: (
            format!("<{tp}:table-row"),
            &format!("><{tp}:table-cell/></{tp}:table-row>"),
        ),
        between: t
            .rows
            .first()
            .map_or_default(|first| format!("\n{}", indent_of(bytes, first.range.start))),
    };
    let cells = Elements {
        bytes,
        runs: cols,
        repeated,
        blank: (format!("<{tp}:table-cell"), "/>"),
        between: String::new(),
    };
    let mut left = 0;
    for e in &t.rows {
        let lines = e.first..e.first.saturating_add(e.repeat);
        left += within(rows, &lines).len();
        let inside = columns_moved.then(|| row(&cells, tp, e));
        let inside = reaching(inside, bytes, e, tp, rows, cols);
        patches.extend(elements.patch(&e.range, lines, inside.as_deref()));
    }
    if left == 0 {
        elements.keep_one(t.rows.first().map(|e| &e.range), &mut patches);
    }
    // A checkbox deleted with its cell takes its control along.
    for (pos, (id, _)) in &t.checkboxes {
        if !(now(rows, pos.row).1 && now(cols, pos.col).1)
            && let Some(range) = t.checkbox_elements.get(id)
        {
            patches.push((with_leading_space(bytes, range.clone()), String::new()));
        }
    }
    patches
}

/// What follows a row's start tag, its cells moved.
fn row(cells: &Elements, tp: &str, e: &RowElement) -> String {
    let (scanned, _) = scan_all_cells(cells.bytes, e);
    let mut left = 0;
    let mut patches = Vec::new();
    for s in &scanned {
        left += within(cells.runs, &s.cell.cols).len();
        patches.extend(cells.patch(&s.cell.range, s.cell.cols.clone(), None));
    }
    if left == 0 {
        // A row has a cell.
        return format!("{}</{tp}:table-row>", cells.blank(1));
    }
    apply(cells.bytes, e.start.end..e.range.end, patches)
}

/// A row's content with every `table:end-cell-address` in it — the cell a picture or a chart
/// drawn in a cell reaches into — on the cell that is there now.
fn reaching(
    inside: Option<String>,
    bytes: &[u8],
    e: &RowElement,
    tp: &str,
    rows: &[Run],
    cols: &[Run],
) -> Option<String> {
    let own = || String::from_utf8_lossy(&bytes[e.start.end..e.range.end]);
    let name = format!(" {tp}:end-cell-address=\"");
    let text = inside.map_or_else(own, Into::into);
    if !text.contains(&name) {
        return (text != own()).then(|| text.into_owned());
    }
    let mut out = String::new();
    let mut parts = text.split(&name);
    out.push_str(parts.next().unwrap_or_default());
    for part in parts {
        out.push_str(&name);
        let (address, rest) = part.split_once('"').unwrap_or((part, ""));
        let cell = address.rfind('.').map_or(0, |dot| dot + 1);
        out.push_str(&address[..cell]);
        match Link::parse(address, "") {
            Some(Link { pos, .. }) => {
                let to = Pos::new(now(rows, pos.row).0, now(cols, pos.col).0);
                out.push_str(&crate::a1::format(None, to));
            }
            None => out.push_str(&address[cell..]),
        }
        out.push('"');
        out.push_str(rest);
    }
    Some(out)
}

/// Every `table:table-column` in `range`, which is one or a group of them.
fn columns(bytes: &[u8], range: &Range<usize>) -> Vec<Range<usize>> {
    let text = &bytes[range.clone()];
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(open) = text[at..].iter().position(|c| *c == b'<') {
        let start = at + open;
        let end = text[start..]
            .iter()
            .position(|c| *c == b'>')
            .map_or(text.len(), |close| start + close + 1);
        let name = text[start + 1..end]
            .split(|c| c.is_ascii_whitespace() || matches!(c, b'/' | b'>'))
            .next()
            .unwrap_or_default();
        if name.ends_with(b":table-column") && text[start + 1] != b'/' {
            let tag = range.start + start..range.start + end;
            out.push(grind_core::odf::xml::element_extent(bytes, tag.clone()).unwrap_or(tag));
        }
        at = end;
    }
    out
}

/// `content` without the row and column groups that lost everything in them.
fn without_empty_groups(mut content: String, tp: &str) -> String {
    let groups = [
        "table-header-rows",
        "table-row-group",
        "table-rows",
        "table-header-columns",
        "table-column-group",
        "table-columns",
    ];
    // Again from the first once one went, for the group that held it.
    while let Some(range) = groups.iter().find_map(|group| {
        let end_tag = format!("</{tp}:{group}>");
        content.match_indices(&end_tag).find_map(|(at, _)| {
            let before = content[..at].trim_end();
            let start = before.rfind('<')?;
            before[start..]
                .strip_prefix(&format!("<{tp}:{group}"))
                .filter(|rest| rest.starts_with(['>', ' ']) && !rest.ends_with("/>"))?;
            Some(start..at + end_tag.len())
        })
    }) {
        let range = with_leading_space(content.as_bytes(), range);
        content.replace_range(range, "");
    }
    content
}
