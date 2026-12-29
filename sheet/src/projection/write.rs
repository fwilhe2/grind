// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Projecting a spreadsheet: `Document` → text, tokens and anchors. **\[ODS\]**
//!
//! A cell is projected in a grid when it is only a value, and as a `cell` node of its own when it
//! is more: a formula, a date or a time needs a property, and a grid has nowhere to put one. The
//! grid's holes are `#null`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use grind_core::DocumentKind;
use grind_core::projection::Emitter;
use grind_core::projection::kdl::KdlValue;

use super::Projection;
use crate::a1;
use crate::bar::{Axis, End, Which};
use crate::formula::date;
use crate::model::{CellValue, Document, NumberKind, Pos, Sheet};
use crate::numfmt::{self, Format, Kind, Part};
use crate::style::{CellStyle, EDGES};
use crate::validation::{Accepts, Listing, Message, Severity};

/// The projection this document was read from, with the edited cells put back in place (R6).
/// `None` means regenerate, never failure; `grind_core::projection::source` lists the boundaries.
#[must_use]
pub(crate) fn splice(doc: &Document) -> Option<String> {
    let source = doc.projection_source.as_deref()?;
    // A style, a format, a track, a name, a sheet added or renamed: all of them are somewhere a
    // cell's site does not reach, and `Edits::only_values` is already the flag that says so.
    if !doc.edits.only_values {
        return None;
    }
    let mut patches = Vec::with_capacity(doc.edits.cells.len());
    for (index, pos) in &doc.edits.cells {
        let sheet = doc.sheet(*index)?;
        let site = source.site(&address(sheet, *pos))?;
        patches.push((site.span.clone(), replacement(sheet, *pos, site.shape)?));
    }
    source.splice(patches)
}

/// What goes into a site, or `None` when the cell no longer fits the shape the file spelled it in
/// — typing `=B1*2` over a grid value needs a `cell` node, and writing it into the grid would read
/// back as text.
fn replacement(sheet: &Sheet, pos: Pos, shape: grind_core::projection::Shape) -> Option<String> {
    use grind_core::projection::Shape;
    let needs_a_node = sheet.formula(pos).is_some() || sheet.kind(pos).is_some();
    match shape {
        Shape::Value => {
            let value = sheet.get(pos);
            // An emptied cell is a `#null` hole, which reads back as no cell: structural, so
            // regenerated.
            (!needs_a_node && !value.is_empty())
                .then(|| grind_core::projection::emit::repr(&value_of(&value)))
        }
        Shape::Node => {
            if !needs_a_node {
                return None;
            }
            let mut out = Emitter::new();
            cell_node(&mut out, sheet, pos);
            // The emitter ends a node with a newline; the span it is going into stops before
            // the one already in the file.
            Some(out.finish().into_text().trim_end().to_owned())
        }
    }
}

/// Project a whole document.
#[must_use]
pub(crate) fn project(doc: &Document) -> Projection {
    let mut out = Emitter::new();
    out.header(DocumentKind::Spreadsheet);
    settings(&mut out, doc);
    for sheet in &doc.sheets {
        out.blank();
        out.begin("sheet");
        out.arg(sheet.name.as_str());
        if sheet.hidden() {
            out.prop("hidden", true);
        }
        let (rows, cols) = sheet.frozen();
        if rows > 0 {
            out.prop("frozen-rows", i128::from(rows));
        }
        if cols > 0 {
            out.prop("frozen-cols", i128::from(cols));
        }
        out.anchor(sheet.name.clone());
        out.open();
        tracks(&mut out, sheet);
        grid(&mut out, sheet);
        cells(&mut out, sheet);
        styles(&mut out, sheet);
        formats(&mut out, sheet);
        merges(&mut out, sheet);
        arrays(&mut out, sheet);
        checkboxes(&mut out, sheet);
        comments(&mut out, sheet);
        links(&mut out, sheet);
        rules(&mut out, sheet);
        bars(&mut out, sheet);
        validations(&mut out, sheet);
        filter(&mut out, sheet);
        out.close();
    }
    out.finish()
}

// --- the document level ---

/// The settings and the named expressions — everything that is the document's rather than a
/// sheet's. A setting at its default is not written, so an ordinary document opens straight
/// onto its first sheet.
fn settings(out: &mut Emitter, doc: &Document) {
    let mut first = true;
    let mut blank_before_the_first = |out: &mut Emitter| {
        if std::mem::take(&mut first) {
            out.blank();
        }
    };
    if doc.null_date != date::DEFAULT_NULL_DATE {
        let (y, m, d) = date::civil_from_days(doc.null_date);
        blank_before_the_first(out);
        out.begin("null-date");
        out.arg(format!("{y:04}-{m:02}-{d:02}"));
        out.end();
    }
    if doc.null_year != date::DEFAULT_NULL_YEAR {
        blank_before_the_first(out);
        out.begin("null-year");
        out.arg(i128::from(doc.null_year));
        out.end();
    }
    if let Some(locale) = &doc.locale {
        blank_before_the_first(out);
        out.begin("locale");
        out.arg(locale.tag());
        out.end();
    }
    if let Some(size) = &doc.default_font_size {
        blank_before_the_first(out);
        out.begin("font-size");
        out.arg(size.as_str());
        out.end();
    }
    for (name, expression) in &doc.names {
        blank_before_the_first(out);
        out.begin("name");
        out.arg(doc.name_spelling(name));
        out.arg(expression.as_str());
        out.anchor(name.clone());
        out.end();
    }
}

// --- a sheet ---

/// `col` and `row` — a column's width, a row's height, and whether either is hidden by hand — one
/// node per track with anything to say, numbered from 1.
fn tracks(out: &mut Emitter, sheet: &Sheet) {
    let hidden_cols: BTreeSet<u32> = sheet.hidden_cols().collect();
    let widths: BTreeMap<u32, &str> = sheet.col_widths().collect();
    for col in widths
        .keys()
        .copied()
        .chain(hidden_cols.iter().copied())
        .collect::<BTreeSet<_>>()
    {
        out.begin("col");
        out.arg(i128::from(col) + 1);
        out.prop_some("width", widths.get(&col).copied());
        if hidden_cols.contains(&col) {
            out.prop("hidden", true);
        }
        out.end();
    }

    let hidden_rows: BTreeSet<u32> = sheet.manually_hidden_rows().collect();
    let heights: BTreeMap<u32, &str> = sheet.row_heights().collect();
    for row in heights
        .keys()
        .copied()
        .chain(hidden_rows.iter().copied())
        .collect::<BTreeSet<_>>()
    {
        out.begin("row");
        out.arg(i128::from(row) + 1);
        out.prop_some("height", heights.get(&row).copied());
        if sheet.row_measured(row) {
            out.prop("measured", true);
        }
        if hidden_rows.contains(&row) {
            out.prop("hidden", true);
        }
        out.end();
    }
}

/// The cells that are only a value, as `at`/`row` grids.
///
/// Rows that carry at least one plain cell are grouped into maximal runs of *consecutive*
/// rows, and one `at` block covers each run starting at the leftmost column any of its rows
/// uses. A gap inside a row is `#null`; a gap at the end is simply where the row stops.
fn grid(out: &mut Emitter, sheet: &Sheet) {
    let rows = plain_rows(sheet);
    if rows.is_empty() {
        return;
    }
    let mut band: Vec<(u32, Vec<(u32, CellValue)>)> = Vec::new();
    let flush = |out: &mut Emitter, band: &mut Vec<(u32, Vec<(u32, CellValue)>)>| {
        if band.is_empty() {
            return;
        }
        let start_col = band
            .iter()
            .filter_map(|(_, cells)| cells.first().map(|(col, _)| *col))
            .min()
            .expect("a band's rows each hold a cell");
        let start = Pos::new(band[0].0, start_col);
        out.blank();
        out.begin("at");
        out.arg_word(&a1::format(None, start));
        // A band covers a region, which has no address; its cells anchor themselves.
        out.open();
        for (row, cells) in band.drain(..) {
            out.begin("row");
            out.anchor(address(sheet, Pos::new(row, start_col)));
            let last = cells.last().map_or(start_col, |(col, _)| *col);
            let mut by_col: BTreeMap<u32, CellValue> = cells.into_iter().collect();
            for col in start_col..=last {
                match by_col.remove(&col) {
                    Some(value) => {
                        out.arg(value_of(&value));
                        // Every cell of a grid row anchors itself, so *click a cell, highlight
                        // its value* is as exact here as it is for a `cell` node on a line of
                        // its own.
                        out.anchor_last(address(sheet, Pos::new(row, col)));
                    }
                    // A hole's cell has its own `cell` node; anchoring the hole too would give one
                    // address two spans.
                    None => out.arg(KdlValue::Null),
                }
            }
            out.end();
        }
        out.close();
    };

    for (row, cells) in rows {
        let consecutive = band.last().is_some_and(|(last, _)| *last + 1 == row);
        if !band.is_empty() && !consecutive {
            flush(out, &mut band);
        }
        band.push((row, cells));
    }
    flush(out, &mut band);
}

/// Every row that has at least one *plain* cell, with those cells in column order.
///
/// Plain means: a value, and nothing else — no formula, no date or time subtype. Those need a
/// property, and a grid row has nowhere to put one.
fn plain_rows(sheet: &Sheet) -> Vec<(u32, Vec<(u32, CellValue)>)> {
    let extra: BTreeSet<Pos> = sheet
        .formulas()
        .map(|(pos, _)| pos)
        .chain(sheet.kinds().map(|(pos, _)| pos))
        .collect();
    let cols = sheet.used_cols();
    let mut rows = Vec::new();
    for row in sheet.rows_carrying().into_iter().flatten() {
        let mut cells = Vec::new();
        for col in 0..cols {
            let pos = Pos::new(row, col);
            if extra.contains(&pos) {
                continue;
            }
            let value = sheet.get(pos);
            if !value.is_empty() {
                cells.push((col, value));
            }
        }
        if !cells.is_empty() {
            rows.push((row, cells));
        }
    }
    rows
}

/// The cells a grid cannot hold: a formula, a date, a time.
fn cells(out: &mut Emitter, sheet: &Sheet) {
    let extra = needs_a_node(sheet);
    if extra.is_empty() {
        return;
    }
    out.blank();
    for pos in extra {
        cell_node(out, sheet, pos);
    }
}

/// Which cells of a sheet need a `cell` node rather than a place in a grid.
fn needs_a_node(sheet: &Sheet) -> BTreeSet<Pos> {
    sheet
        .formulas()
        .map(|(pos, _)| pos)
        .chain(sheet.kinds().map(|(pos, _)| pos))
        .collect()
}

/// One `cell` node — also what the splice emits, so there is one spelling of it.
fn cell_node(out: &mut Emitter, sheet: &Sheet, pos: Pos) {
    out.begin("cell");
    out.arg_word(&a1::format(None, pos));
    let value = sheet.get(pos);
    if !value.is_empty() {
        out.arg(value_of(&value));
    }
    out.prop_some("formula", sheet.formula(pos));
    match sheet.kind(pos) {
        Some(NumberKind::Date) => out.prop("date", true),
        Some(NumberKind::Time) => out.prop("time", true),
        None => {}
    }
    out.anchor(address(sheet, pos));
    out.end();
}

/// `style` — one node per distinct cell style, over the rectangles it covers.
fn styles(out: &mut Emitter, sheet: &Sheet) {
    let mut pool: HashMap<&CellStyle, BTreeSet<Pos>> = HashMap::new();
    for (pos, style) in sheet.styles() {
        pool.entry(style).or_default().insert(pos);
    }
    if pool.is_empty() {
        return;
    }
    out.blank();
    // Sorted by where the style first appears, so the file reads top to bottom rather than in
    // whatever order a hash of the style happened to fall.
    let mut pooled: Vec<_> = pool.into_iter().collect();
    pooled.sort_by_key(|(_, cells)| *cells.iter().next().expect("a pooled style has a cell"));
    for (style, cells) in pooled {
        for (start, end) in lines(&cells) {
            out.begin("style");
            out.arg_word(&range(start, end));
            style_props(out, style);
            out.end();
        }
    }
}

/// A cell style's ODF values. `bold=#true` and `italic=#true` are sugar for the common values;
/// anything else keeps ODF's own word (`weight="600"`), so every style can be spelled.
fn style_props(out: &mut Emitter, style: &CellStyle) {
    match style.font_weight.as_deref() {
        Some("bold") => out.prop("bold", true),
        Some(other) => out.prop("weight", other),
        None => {}
    }
    match style.font_style.as_deref() {
        Some("italic") => out.prop("italic", true),
        Some(other) => out.prop("slant", other),
        None => {}
    }
    out.prop_some("size", style.font_size.as_deref());
    out.prop_some("color", style.color.as_deref());
    out.prop_some("background", style.background.as_deref());
    out.prop_some("align", style.align.as_deref());
    out.prop_some("valign", style.vertical_align.as_deref());
    out.prop_some("indent", style.indent.as_deref());
    out.prop_some("rotate", style.rotation.as_deref());
    for (name, value) in [
        ("underline", &style.underline),
        ("strike", &style.line_through),
    ] {
        match value.as_deref() {
            Some("solid") => out.prop(name, true),
            Some(other) => out.prop(name, other),
            None => {}
        }
    }
    match style.wrap.as_deref() {
        Some("wrap") => out.prop("wrap", true),
        Some("no-wrap") => out.prop("wrap", false),
        Some(other) => out.prop("wrap", other),
        None => {}
    }
    match style.uniform_border() {
        Some(border) => out.prop("border", border),
        None => {
            for (edge, value) in EDGES.iter().zip(&style.borders) {
                out.prop_some(&format!("border-{edge}"), value.as_deref());
            }
        }
    }
}

/// `format` — one node per distinct number format, over the rectangles it covers.
fn formats(out: &mut Emitter, sheet: &Sheet) {
    let mut pool: HashMap<&Format, BTreeSet<Pos>> = HashMap::new();
    for (pos, format) in sheet.formats() {
        pool.entry(format).or_default().insert(pos);
    }
    if pool.is_empty() {
        return;
    }
    out.blank();
    let mut pooled: Vec<_> = pool.into_iter().collect();
    pooled.sort_by_key(|(_, cells)| *cells.iter().next().expect("a pooled format has a cell"));
    for (format, cells) in pooled {
        for (start, end) in lines(&cells) {
            out.begin("format");
            out.arg_word(&range(start, end));
            format_body(out, format, false);
        }
    }
}

/// A format, compactly when `numfmt::preset` can build it and part by part otherwise; ends the
/// node itself. `parts_only` is for a `style:map` branch, which is read back from its block and so
/// must have one even when it is a preset.
fn format_body(out: &mut Emitter, format: &Format, parts_only: bool) {
    let (kind, decimals, grouping, symbol) = format.preset_params();
    let same = |built: Format| {
        Format {
            color: format.color.clone(),
            ..built.in_locale(format.locale.clone())
        } == *format
    };
    if !parts_only && same(numfmt::preset(kind, decimals, grouping, &symbol)) {
        out.arg_word(kind_word(kind));
        if decimals != 0 {
            out.prop("decimals", i128::from(decimals));
        }
        if grouping {
            out.prop("grouping", true);
        }
        if !symbol.is_empty() {
            out.prop("symbol", symbol.as_str());
        }
        format_props(out, format);
        out.end();
        return;
    }
    for (word, preset) in [
        ("datetime", numfmt::datetime_preset()),
        ("duration", numfmt::duration_preset()),
        ("fraction", numfmt::fraction_preset()),
    ] {
        if !parts_only && same(preset) {
            out.arg_word(word);
            format_props(out, format);
            out.end();
            return;
        }
    }
    out.arg_word(kind_word(format.kind));
    format_props(out, format);
    if format.elapsed {
        out.prop("elapsed", true);
    }
    out.open();
    for part in &format.parts {
        part_node(out, part);
    }
    for map in &format.maps {
        out.begin("map");
        out.arg_word(map.op.spelling());
        out.arg(map.value.as_str());
        format_body(out, &map.format, true);
    }
    out.close();
}

/// The two properties a format carries beside its parts: its locale, and its own colour
/// (`color="#ff0000"`, a red negative's red).
fn format_props(out: &mut Emitter, format: &Format) {
    if let Some(locale) = &format.locale {
        out.prop("locale", locale.tag());
    }
    out.prop_some("color", format.color.as_deref());
}

/// One `number:*` element as one node. The names are the ODF element's own, minus the prefix.
fn part_node(out: &mut Emitter, part: &Part) {
    match part {
        Part::Text(text) => {
            out.begin("text");
            out.arg(text.as_str());
        }
        Part::Number {
            decimals,
            min_decimals,
            min_int,
            grouping,
            embedded,
            display_factor,
        } => {
            out.begin("number");
            if *decimals != 0 {
                out.prop("decimals", i128::from(*decimals));
            }
            if *min_decimals != 0 {
                out.prop("min-decimals", i128::from(*min_decimals));
            }
            if *min_int != 0 {
                out.prop("min-int", i128::from(*min_int));
            }
            if *grouping {
                out.prop("grouping", true);
            }
            if let Some(factor) = display_factor {
                out.prop("display-factor", i128::from(*factor));
            }
            // Text among the digits is the number's own children, as in ODF:
            // `number { embedded -4 " " }`.
            if !embedded.is_empty() {
                out.open();
                for e in embedded {
                    out.begin("embedded");
                    out.arg(i128::from(e.position));
                    out.arg(e.text.as_str());
                    out.end();
                }
                out.close();
                return;
            }
        }
        Part::Scientific {
            decimals,
            min_decimals,
            min_int,
            min_exp,
            interval,
            plus,
        } => {
            out.begin("scientific");
            for (name, value) in [
                ("decimals", decimals),
                ("min-decimals", min_decimals),
                ("min-int", min_int),
                ("min-exp", min_exp),
            ] {
                if *value != 0 {
                    out.prop(name, i128::from(*value));
                }
            }
            if let Some(interval) = interval {
                out.prop("interval", i128::from(*interval));
            }
            if let Some(plus) = plus {
                out.prop("plus", *plus);
            }
        }
        Part::Fraction {
            min_int,
            grouping,
            min_num,
            min_den,
            denominator,
        } => {
            out.begin("fraction");
            match denominator {
                numfmt::Denominator::Fixed(d) => out.prop("of", i128::from(*d)),
                numfmt::Denominator::UpTo(d) => out.prop("up-to", i128::from(*d)),
            }
            if let Some(min_int) = min_int {
                out.prop("min-int", i128::from(*min_int));
            }
            for (name, value) in [("min-numerator", min_num), ("min-denominator", min_den)] {
                if *value != 0 {
                    out.prop(name, i128::from(*value));
                }
            }
            if *grouping {
                out.prop("grouping", true);
            }
        }
        Part::Currency(symbol) => {
            out.begin("currency");
            out.arg(symbol.as_str());
        }
        Part::Year { long } => long_node(out, "year", *long),
        Part::Month { long, textual } => {
            out.begin("month");
            if *long {
                out.prop("long", true);
            }
            if *textual {
                out.prop("textual", true);
            }
        }
        Part::Day { long } => long_node(out, "day", *long),
        Part::DayOfWeek { long } => long_node(out, "day-of-week", *long),
        Part::Hours { long } => long_node(out, "hours", *long),
        Part::Minutes { long } => long_node(out, "minutes", *long),
        Part::Seconds { long, decimals } => {
            out.begin("seconds");
            if *long {
                out.prop("long", true);
            }
            if *decimals != 0 {
                out.prop("decimals", i128::from(*decimals));
            }
        }
        Part::AmPm => out.begin("am-pm"),
        Part::Boolean => out.begin("boolean"),
        Part::Content => out.begin("content"),
    }
    out.end();
}

fn long_node(out: &mut Emitter, name: &str, long: bool) {
    out.begin(name);
    if long {
        out.prop("long", true);
    }
}

fn kind_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Number => "number",
        Kind::Percentage => "percentage",
        Kind::Currency => "currency",
        Kind::Date => "date",
        Kind::Time => "time",
        Kind::Boolean => "boolean",
        Kind::Text => "text",
    }
}

/// `merge` — one merged range per line, written as the range it takes in.
fn merges(out: &mut Emitter, sheet: &Sheet) {
    if sheet.merges().next().is_none() {
        return;
    }
    out.blank();
    for (anchor, span) in sheet.merges() {
        out.begin("merge");
        out.arg_word(&range(anchor, span.end(anchor)));
        out.end();
    }
}

/// `array` — one array formula per line, written as the range its result fills.
fn arrays(out: &mut Emitter, sheet: &Sheet) {
    if sheet.matrices().next().is_none() {
        return;
    }
    out.blank();
    for (anchor, span) in sheet.matrices() {
        out.begin("array");
        out.arg_word(&range(anchor, span.end(anchor)));
        out.end();
    }
}

/// `checkbox` — one per checkbox, at the cell it is drawn in, with the cell it is linked to as
/// `link=` (spelled with its sheet only when that is another one), or `checked=` for its own
/// state when it has none.
fn checkboxes(out: &mut Emitter, sheet: &Sheet) {
    if sheet.checkboxes().next().is_none() {
        return;
    }
    out.blank();
    for (pos, checkbox) in sheet.checkboxes() {
        out.begin("checkbox");
        out.arg_word(&a1::format(None, pos));
        match &checkbox.link {
            Some(link) => out.prop("link", a1::format(link.sheet.as_deref(), link.pos)),
            None if checkbox.checked => out.prop("checked", true),
            None => {}
        }
        out.prop_some("name", checkbox.name.as_deref());
        out.prop_some("label", checkbox.label.as_deref());
        out.end();
    }
}

/// `comment` — one per comment, on its cell: what it says, a line per paragraph, then who wrote it
/// and when, and whether it stays shown.
fn comments(out: &mut Emitter, sheet: &Sheet) {
    if sheet.comments().next().is_none() {
        return;
    }
    out.blank();
    for (pos, comment) in sheet.comments() {
        out.begin("comment");
        out.arg_word(&a1::format(None, pos));
        out.arg_string(&comment.text);
        out.prop_some("author", comment.author.as_deref());
        out.prop_some("date", comment.date.as_deref());
        if comment.shown {
            out.prop("shown", true);
        }
        out.end();
    }
}

/// `link` — one per link in a cell's text: the cell, where it goes, and the characters it is on
/// when that is not all of them (`from=` the first, counted from 1, `to=` the last).
fn links(out: &mut Emitter, sheet: &Sheet) {
    if sheet.links().next().is_none() {
        return;
    }
    out.blank();
    for (pos, links) in sheet.links() {
        let length = match sheet.get(pos) {
            CellValue::Text(text) => text.chars().count(),
            _ => 0,
        };
        for link in links {
            out.begin("link");
            out.arg_word(&a1::format(None, pos));
            out.arg_string(&link.href);
            if link.chars != (0..length) {
                out.prop("from", link.chars.start as i128 + 1);
                out.prop("to", link.chars.end as i128);
            }
            out.end();
        }
    }
}

/// `rule` — one per conditional-format rule, in priority order (`doc/conditional-format.md`):
/// its ranges as words, the condition as `when=`, the base cell as `base=` only when it is not
/// the first range's top-left, and the style it draws in `style`'s own properties.
fn rules(out: &mut Emitter, sheet: &Sheet) {
    if sheet.rules().is_empty() {
        return;
    }
    out.blank();
    for rule in sheet.rules() {
        out.begin("rule");
        for (start, end) in &rule.ranges {
            out.arg_word(&range(*start, *end));
        }
        out.prop("when", rule.condition.as_str());
        if rule.ranges.first().map(|(start, _)| *start) != Some(rule.base) {
            out.prop("base", a1::format(None, rule.base));
        }
        style_props(out, &rule.style);
        out.end();
    }
}

/// `data-bar` — one per data bar, the first on a cell first: its ranges as words, and what a new one
/// has otherwise.
fn bars(out: &mut Emitter, sheet: &Sheet) {
    if sheet.bars().is_empty() {
        return;
    }
    out.blank();
    for bar in sheet.bars() {
        out.begin("data-bar");
        for (start, end) in &bar.ranges {
            out.arg_word(&range(*start, *end));
        }
        out.prop("color", bar.color.as_str());
        out.prop_some("negative", bar.negative.as_deref());
        if bar.axis != Axis::Automatic {
            out.prop("axis", bar.axis.word());
        }
        out.prop_some("axis-color", bar.axis_color.as_deref());
        if bar.ends.0 != End::Automatic {
            out.prop("from", bar.ends.0.words(Which::Shortest));
        }
        if bar.ends.1 != End::Automatic {
            out.prop("to", bar.ends.1.words(Which::Longest));
        }
        if bar.lengths.0 != 0.0 {
            out.prop("shortest", bar.lengths.0);
        }
        if bar.lengths.1 != 100.0 {
            out.prop("longest", bar.lengths.1);
        }
        if !bar.gradient {
            out.prop("gradient", false);
        }
        if !bar.show_value {
            out.prop("value", false);
        }
        out.end();
    }
}

/// The text of a message of a `validation`, its `title=`, and whether it is kept without being said.
fn message(out: &mut Emitter, message: &Message) {
    if !message.text.is_empty() {
        out.arg(message.text.as_str());
    }
    if !message.title.is_empty() {
        out.prop("title", message.title.as_str());
    }
    if !message.shown {
        out.prop("shown", false);
    }
}

/// `validation` — what some cells accept: a list as a `one-of` child, any other condition as `when=`
/// in ODF's own words, and the messages as children. One that refuses with no words of its own,
/// which is the ordinary one, says nothing of its error.
fn validations(out: &mut Emitter, sheet: &Sheet) {
    if sheet.validations().is_empty() {
        return;
    }
    out.blank();
    for rule in sheet.validations() {
        out.begin("validation");
        for (start, end) in &rule.ranges {
            out.arg_word(&range(*start, *end));
        }
        let entries = match &rule.accepts {
            Accepts::OneOf(entries) => Some(entries),
            Accepts::Anything => None,
            other => {
                out.prop("when", other.to_odf());
                None
            }
        };
        if rule.ranges.first().map(|(start, _)| *start) != Some(rule.base) {
            out.prop("base", a1::format(None, rule.base));
        }
        if !rule.allow_empty {
            out.prop("empty", false);
        }
        match rule.listing {
            Listing::Unsorted => {}
            Listing::Sorted => out.prop("list", "sorted"),
            Listing::Hidden => out.prop("list", "hidden"),
        }
        let error = rule.error.clone().unwrap_or_default();
        let ordinary = Message {
            shown: true,
            ..Message::default()
        };
        let error = (error != ordinary || rule.severity != Severity::Stop).then_some(&error);
        if entries.is_none() && rule.help.is_none() && error.is_none() {
            out.end();
            continue;
        }
        out.open();
        if let Some(entries) = entries {
            out.begin("one-of");
            for entry in entries {
                out.arg(entry.as_str());
            }
            out.end();
        }
        if let Some(help) = &rule.help {
            out.begin("help");
            message(out, help);
            out.end();
        }
        if let Some(error) = error {
            out.begin("error");
            message(out, error);
            match rule.severity {
                Severity::Stop => {}
                Severity::Warning => out.prop("kind", "warning"),
                Severity::Information => out.prop("kind", "information"),
            }
            out.end();
        }
        out.close();
    }
}

/// `filter` — the autofilter, and the values it keeps per field (§9.4).
fn filter(out: &mut Emitter, sheet: &Sheet) {
    let Some(filter) = sheet.filter() else {
        return;
    };
    out.blank();
    out.begin("filter");
    out.arg(filter.name.as_str());
    out.arg_word(&range(filter.start, filter.end));
    if filter.contains_header {
        out.prop("header", true);
    }
    if filter.buttons {
        out.prop("buttons", true);
    }
    if filter.keep.is_empty() && filter.when.is_empty() {
        out.end();
        return;
    }
    out.open();
    for (field, values) in &filter.keep {
        out.begin("keep");
        out.arg(i128::from(*field));
        for value in values {
            out.arg(value.as_str());
        }
        out.end();
    }
    for (field, when) in &filter.when {
        out.begin("when");
        out.arg(i128::from(*field));
        for test in when.tests() {
            out.arg(test.op.spelling());
            out.arg(test.value);
        }
        out.end();
    }
    out.close();
}

// --- the small shared pieces ---

/// A cell's value as a KDL value; a whole number is written as an integer, which reads back as the
/// same `f64`.
fn value_of(value: &CellValue) -> KdlValue {
    match value {
        CellValue::Empty => KdlValue::Null,
        CellValue::Number(n) => number(*n),
        CellValue::Text(text) => KdlValue::String(text.clone()),
        CellValue::Bool(b) => KdlValue::Bool(*b),
    }
}

/// The integer spelling when exact, the float spelling otherwise (`2^53` is where integers stop
/// being exact).
fn number(n: f64) -> KdlValue {
    const EXACT: f64 = 9_007_199_254_740_992.0;
    if n.fract() == 0.0 && n.abs() < EXACT {
        KdlValue::Integer(n as i128)
    } else {
        KdlValue::Float(n)
    }
}

/// A cell's address as the span map spells it: sheet-qualified, so two sheets' `A1` are two
/// anchors.
pub(super) fn address(sheet: &Sheet, pos: Pos) -> String {
    a1::format(Some(&sheet.name), pos)
}

/// A rectangle as a person writes one — `B5` when it is a single cell.
fn range(start: Pos, end: Pos) -> String {
    if start == end {
        a1::format(None, start)
    } else {
        format!("{}:{}", a1::format(None, start), a1::format(None, end))
    }
}

/// [`rectangles`], none of more cells than the reader takes in one line.
fn lines(cells: &BTreeSet<Pos>) -> impl Iterator<Item = (Pos, Pos)> {
    rectangles(cells).into_iter().flat_map(|(start, end)| {
        let rows = super::MAX_LINE_CELLS as u32 / (end.col - start.col + 1);
        (start.row..=end.row)
            .step_by(rows as usize)
            .map(move |row| {
                let last = (row + rows - 1).min(end.row);
                (Pos::new(row, start.col), Pos::new(last, end.col))
            })
    })
}

/// A set of cells as rectangles covering each cell exactly once: horizontal runs, then runs over
/// the same columns merged down consecutive rows. Not minimal, which costs only lines.
fn rectangles(cells: &BTreeSet<Pos>) -> Vec<(Pos, Pos)> {
    // `Pos` orders by row then column, so consecutive entries of one row arrive in order.
    let mut runs: Vec<(u32, u32, u32)> = Vec::new(); // (row, first col, last col)
    for pos in cells {
        match runs.last_mut() {
            Some((row, _, last)) if *row == pos.row && *last + 1 == pos.col => *last = pos.col,
            _ => runs.push((pos.row, pos.col, pos.col)),
        }
    }
    // Merge downwards: a run is extended by the run below it that spans the same columns.
    let mut out: Vec<(Pos, Pos)> = Vec::new();
    let mut open: BTreeMap<(u32, u32), (u32, u32)> = BTreeMap::new(); // cols -> (first row, last row)
    for (row, first, last) in runs {
        match open.get_mut(&(first, last)) {
            Some((_, bottom)) if *bottom + 1 == row => *bottom = row,
            Some((top, bottom)) => {
                out.push((Pos::new(*top, first), Pos::new(*bottom, last)));
                open.insert((first, last), (row, row));
            }
            None => {
                open.insert((first, last), (row, row));
            }
        }
    }
    for ((first, last), (top, bottom)) in open {
        out.push((Pos::new(top, first), Pos::new(bottom, last)));
    }
    out.sort_by_key(|(start, _)| *start);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::assert_matches;

    #[test]
    fn a_block_of_cells_becomes_one_rectangle() {
        let cells: BTreeSet<Pos> = (0..3)
            .flat_map(|row| (1..4).map(move |col| Pos::new(row, col)))
            .collect();
        assert_eq!(
            rectangles(&cells),
            vec![(Pos::new(0, 1), Pos::new(2, 3))],
            "three equal runs on consecutive rows are one block"
        );
    }

    #[test]
    fn every_cell_is_covered_exactly_once() {
        // A deliberately awkward shape: an L, a hole, and a stray.
        let cells: BTreeSet<Pos> = [(0, 0), (0, 1), (1, 0), (2, 0), (2, 1), (2, 2), (5, 7)]
            .into_iter()
            .map(|(row, col)| Pos::new(row, col))
            .collect();
        let mut covered: Vec<Pos> = Vec::new();
        for (start, end) in rectangles(&cells) {
            for row in start.row..=end.row {
                for col in start.col..=end.col {
                    covered.push(Pos::new(row, col));
                }
            }
        }
        covered.sort();
        assert_eq!(covered.len(), cells.len(), "no cell twice, none invented");
        assert_eq!(covered, cells.into_iter().collect::<Vec<_>>());
    }

    #[test]
    fn a_whole_number_is_written_as_one() {
        assert_eq!(number(4200.0).to_string(), "4200");
        assert_eq!(number(-0.5).to_string(), "-0.5");
        assert_eq!(number(1e300).to_string(), "1e300");
        // Past 2^53 an integer spelling would not read back as the same double.
        assert_matches!(number(1e17), KdlValue::Float(_));
    }

    #[test]
    fn a_range_of_one_cell_is_spelled_as_the_cell() {
        assert_eq!(range(Pos::new(0, 1), Pos::new(0, 1)), "B1");
        assert_eq!(range(Pos::new(0, 1), Pos::new(4, 2)), "B1:C5");
    }
}
