// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Reading a projection back into a spreadsheet. **\[ODS\]**
//!
//! Not tolerant the way `odf::read` is: a projection is a format this project writes, so an
//! unknown node is a typo in something a person wrote, and is reported with its line. The leniency
//! is where a person types: a missing property takes ODF's default, `"=SUM(…)"` in the value
//! position is a formula, and a range of one cell is one cell.

use std::collections::BTreeMap;

use grind_core::projection::kdl::{KdlDocument, KdlEntry, KdlNode, KdlValue};
use grind_core::projection::{Shape, Source, entry_span, node_span};

use crate::bar::{Axis, DataBar, End, Which};
use crate::model::{CellValue, Comment, Document, Hyperlink, NumberKind, Pos, Sheet};
use crate::numfmt::{self, Format, Kind, Map, Op, Part};
use crate::odf::MAX_MATERIALISED_CELLS;
use crate::style::CellStyle;
use crate::validation::{Accepts, Listing, Message, Severity, Validation};
use crate::{Error, Result, a1, filter, formula, locale, style};

/// Read a projection, with a `Source` beside it (`grind_core::projection::source`): the text and
/// where every cell sits in it, so saving one edited cell rewrites one value and keeps comments,
/// blank lines and alignment.
pub(super) fn read(text: &str) -> Result<Document> {
    let (kind, body) = grind_core::projection::parse(text)?;
    if kind != grind_core::DocumentKind::Spreadsheet {
        return Err(Error::Odf(grind_core::Error::UnsupportedKind(Some(kind))));
    }
    let mut source = Source::new(text);
    let mut doc = Document {
        sheets: Vec::new(),
        ..Document::default()
    };
    let mut budget = MAX_MATERIALISED_CELLS;
    for node in body.nodes() {
        match node.name().value() {
            "null-date" => {
                let (y, m, d) = ymd(node)?;
                doc.null_date = formula::date::serial(y, m, d, 0)
                    .map(|days| days as i64)
                    // The 41st of a month is a day of the next one, and not what anybody wrote.
                    .filter(|days| formula::date::civil_from_days(*days) == (y, m, d))
                    .ok_or_else(|| at(node, format!("{y}-{m}-{d} is not a date")))?;
            }
            "null-year" => doc.null_year = integer(node, 0)?,
            // The document's own locale, as the tag a person writes (`de-DE`).
            "locale" => {
                let tag = text_arg(node, 0)?;
                doc.locale = Some(grind_core::locale::Locale::parse(&tag).ok_or_else(|| {
                    at(
                        node,
                        format!(
                            "{tag} is not a locale — a language, and optionally a country: de-DE"
                        ),
                    )
                })?);
            }
            // What a cell naming no size is set in, when it is not 10pt.
            "font-size" => doc.default_font_size = Some(text_arg(node, 0)?),
            "name" => {
                let name = text_arg(node, 0)?;
                let expression = text_arg(node, 1)?;
                doc.name_spell(&name);
                doc.names.insert(name.to_lowercase(), expression);
            }
            "sheet" => doc.sheets.push(sheet(node, &mut source, &mut budget)?),
            other => return Err(unknown(node, other, "a document")),
        }
    }
    // No sheets is not a document ODF can express; an empty projection opens as a new document.
    if doc.sheets.is_empty() {
        doc.sheets.push(Sheet::new("Sheet1"));
    }
    doc.projection_source = Some(Box::new(source));
    Ok(doc)
}

// --- a sheet ---

fn sheet(node: &KdlNode, source: &mut Source, budget: &mut u64) -> Result<Sheet> {
    let mut sheet = Sheet::new(text_arg(node, 0)?);
    sheet.set_hidden(bool_prop(node, "hidden").unwrap_or(false));
    let frozen = |name: &str| -> Result<u32> {
        if node.get(name).is_none() {
            return Ok(0);
        }
        u32::try_from(prop_integer(node, name)?)
            .map_err(|_| at(node, format!("{name} counts rows or columns from 0")))
    };
    let first = on_sheet(
        node,
        Pos::new(frozen("frozen-rows")?, frozen("frozen-cols")?),
    )?;
    sheet.set_frozen(first.row, first.col);
    let mut links: BTreeMap<Pos, Vec<(usize, Option<usize>, String)>> = BTreeMap::new();
    for child in children(node) {
        match child.name().value() {
            "col" => {
                let col = track_index(child, |n| Pos::new(0, n))?.col;
                if let Some(width) = string_prop(child, "width") {
                    sheet.set_col_width(col, Some(width));
                }
                if bool_prop(child, "hidden").unwrap_or(false) {
                    sheet.set_col_hidden(col, true);
                }
            }
            "row" => {
                let row = track_index(child, |n| Pos::new(n, 0))?.row;
                match string_prop(child, "height") {
                    Some(height) if bool_prop(child, "measured").unwrap_or(false) => {
                        sheet.set_row_measured(row, height);
                    }
                    Some(height) => sheet.set_row_height(row, Some(height)),
                    None => {}
                }
                if bool_prop(child, "hidden").unwrap_or(false) {
                    sheet.set_row_hidden(row, true);
                }
            }
            "at" => at_block(&mut sheet, child, source)?,
            "cell" => cell(&mut sheet, child, source)?,
            "style" => {
                let value = cell_style(child)?;
                for pos in cells_of(child, budget)? {
                    sheet.set_style(pos, value.clone());
                }
            }
            "format" => {
                let value = format(child)?;
                for pos in cells_of(child, budget)? {
                    sheet.set_format(pos, value.clone());
                }
            }
            "filter" => sheet.set_filter(Some(autofilter(child)?)),
            "comment" => {
                let date = string_prop(child, "date");
                if let Some(date) = date.as_ref().filter(|date| !Comment::is_date(date)) {
                    return Err(at(
                        child,
                        format!("{date:?} is not a date and time like 2026-03-04T09:30:00"),
                    ));
                }
                let comment = Comment {
                    text: text_arg(child, 1)?,
                    author: string_prop(child, "author"),
                    date,
                    shown: bool_prop(child, "shown").unwrap_or(false),
                };
                sheet.set_comment(
                    position(child, 0)?,
                    Some(std::sync::Arc::new(comment.storable())),
                );
            }
            // Set when the sheet is whole: the text may come after its link.
            "link" => {
                let chars = |name: &str| -> Result<Option<usize>> {
                    if child.get(name).is_none() {
                        return Ok(None);
                    }
                    (usize::try_from(prop_integer(child, name)?)
                        .ok()
                        .filter(|n| *n > 0))
                    .map(Some)
                    .ok_or_else(|| at(child, format!("{name} counts characters from 1")))
                };
                let from = chars("from")?.unwrap_or(1) - 1;
                let link = (from, chars("to")?, text_arg(child, 1)?);
                links.entry(position(child, 0)?).or_default().push(link);
            }
            "checkbox" => {
                let cell_at = position(child, 0)?;
                let link = match string_prop(child, "link") {
                    Some(address) => {
                        let one = crate::a1::parse(&address)
                            .ok()
                            .filter(|r| r.end.is_none())
                            .and_then(|r| {
                                let cell = r.start;
                                Some(crate::model::Link {
                                    sheet: cell.sheet.filter(|name| *name != sheet.name),
                                    pos: Pos::new(cell.row?.index, cell.col?.index),
                                })
                            })
                            .ok_or_else(|| at(child, format!("{address:?} is not one cell")))?;
                        on_sheet(child, one.pos)?;
                        Some(one)
                    }
                    None => None,
                };
                sheet.set_checkbox(
                    cell_at,
                    Some(crate::model::Checkbox {
                        link,
                        checked: bool_prop(child, "checked").unwrap_or(false),
                        name: string_prop(child, "name"),
                        label: string_prop(child, "label"),
                    }),
                );
            }
            "rule" => {
                let (ranges, base) = covered(child)?;
                let condition = string_prop(child, "when")
                    .ok_or_else(|| at(child, "a rule needs a condition: when=\"…\"".to_owned()))?;
                let condition = condition.trim().trim_prefix('=');
                formula::parse::parse(condition)
                    .map_err(|e| at(child, format!("{condition:?} is not a formula: {e}")))?;
                let mut rules = sheet.rules().to_vec();
                rules.push(crate::rule::Rule {
                    ranges,
                    base,
                    condition: condition.to_owned(),
                    style: cell_style(child)?,
                });
                sheet.set_rules(rules);
            }
            "data-bar" => {
                let mut bars = sheet.bars().to_vec();
                bars.push(data_bar(child)?);
                sheet.set_bars(bars);
            }
            "validation" => {
                let held = crate::validation::placed(sheet.validations(), validation(child)?);
                sheet.set_validations(held);
            }
            "merge" => {
                let (start, end) = rectangle(child, 0)?;
                let (anchor, span) = crate::model::Span::between(start, end);
                if !sheet.merges_within(anchor, span.end(anchor)).is_empty() {
                    return Err(at(child, "a merge may not overlap another".to_owned()));
                }
                sheet.set_merge(anchor, Some(span));
            }
            "array" => {
                let (start, end) = rectangle(child, 0)?;
                let (anchor, span) = crate::model::Span::between(start, end);
                if !sheet.matrices_within(anchor, span.end(anchor)).is_empty() {
                    return Err(at(
                        child,
                        "an array formula may not overlap another".to_owned(),
                    ));
                }
                sheet.set_matrix(anchor, Some(span));
            }
            other => return Err(unknown(child, other, "a sheet")),
        }
    }
    for (pos, on) in links {
        let length = match sheet.get(pos) {
            CellValue::Text(text) => text.chars().count(),
            _ => 0,
        };
        let on: Vec<Hyperlink> = (on.into_iter())
            .map(|(from, to, href)| Hyperlink {
                chars: from..to.unwrap_or(length),
                href,
            })
            .collect();
        sheet.set_links(pos, &on);
        if sheet.links_at(pos).len() < on.len() {
            let cell = a1::format(None, pos);
            return Err(at(
                node,
                format!(
                    "{cell}: a link needs an address and characters of the cell's text, and may not overlap another"
                ),
            ));
        }
    }
    Ok(sheet)
}

/// `at A1 { row … }` — a grid of plain values, laid down from a top-left corner.
fn at_block(sheet: &mut Sheet, node: &KdlNode, source: &mut Source) -> Result<()> {
    let start = position(node, 0)?;
    for (row, child) in (start.row..).zip(children(node)) {
        if child.name().value() != "row" {
            return Err(unknown(child, child.name().value(), "an `at` block"));
        }
        for (offset, entry) in child
            .entries()
            .iter()
            .filter(|entry| entry.name().is_none())
            .enumerate()
        {
            let pos = on_sheet(
                child,
                Pos::new(row, start.col.saturating_add(offset as u32)),
            )?;
            // `#null` is a hole in the grid, not an empty string: it is how a row states that
            // the cell between its neighbours has nothing in it.
            if !matches!(entry.value(), KdlValue::Null) {
                sheet.set(pos, value(entry.value()));
                // Each grid value is its own splice site, so writing 4300 over 4200 changes four
                // bytes. A hole is not a site: a cell appearing there is structural.
                source.record(mark(sheet, pos), entry_span(entry), Shape::Value);
            }
        }
    }
    Ok(())
}

/// `cell B5 15400 formula="of:=SUM(…)" date=#true` — one cell that carries more than a value.
fn cell(sheet: &mut Sheet, node: &KdlNode, source: &mut Source) -> Result<()> {
    let pos = position(node, 0)?;
    // The whole node: everything about this cell is on it, and `kdl`'s span excludes indentation
    // and the newline.
    source.record(mark(sheet, pos), node_span(node), Shape::Node);
    let mut formula = string_prop(node, "formula");
    if let Some(entry) = argument(node, 1) {
        match entry {
            // The authoring shorthand (`doc/dsl.md` §3.4): a value string starting with `=` is the
            // formula, given ODF's prefix on the way in.
            KdlValue::String(text) if text.starts_with('=') && formula.is_none() => {
                formula = Some(format!("of:{text}"));
            }
            other => sheet.set(pos, value(other)),
        }
    }
    if let Some(formula) = formula {
        sheet.set_formula(pos, formula);
    }
    if bool_prop(node, "date").unwrap_or(false) {
        sheet.set_kind(pos, NumberKind::Date);
    }
    if bool_prop(node, "time").unwrap_or(false) {
        sheet.set_kind(pos, NumberKind::Time);
    }
    Ok(())
}

// --- styles ---

fn cell_style(node: &KdlNode) -> Result<CellStyle> {
    let mut out = CellStyle::default();
    if bool_prop(node, "bold").unwrap_or(false) {
        out.font_weight = Some("bold".to_owned());
    }
    if let Some(weight) = string_prop(node, "weight") {
        out.font_weight = Some(weight);
    }
    if bool_prop(node, "italic").unwrap_or(false) {
        out.font_style = Some("italic".to_owned());
    }
    if let Some(slant) = string_prop(node, "slant") {
        out.font_style = Some(slant);
    }
    out.font_size = string_prop(node, "size");
    // A palette name is resolved here rather than stored, so a hand-written `color=red` and a
    // document's own `#ff4136` are the same style and pool as one (`grind_core::style`).
    out.color = string_prop(node, "color").map(|c| colour(&c));
    out.background = string_prop(node, "background").map(|c| colour(&c));
    out.align = string_prop(node, "align");
    out.vertical_align = string_prop(node, "valign");
    out.indent = string_prop(node, "indent");
    out.rotation = match node.get("rotate") {
        Some(KdlValue::Integer(n)) => Some(n.to_string()),
        Some(KdlValue::Float(f)) => Some(f.to_string()),
        Some(KdlValue::String(s)) => Some(s.clone()),
        _ => None,
    };
    let line = |name: &str| match node.get(name) {
        Some(KdlValue::Bool(true)) => Some("solid".to_owned()),
        Some(KdlValue::String(other)) => Some(other.clone()),
        _ => None,
    };
    out.underline = line("underline");
    out.line_through = line("strike");
    out.wrap = match node.get("wrap") {
        Some(KdlValue::Bool(true)) => Some("wrap".to_owned()),
        Some(KdlValue::Bool(false)) => Some("no-wrap".to_owned()),
        Some(KdlValue::String(other)) => Some(other.clone()),
        _ => None,
    };
    if let Some(border) = string_prop(node, "border") {
        out.set_border(Some(border));
    }
    for (edge, slot) in style::EDGES.iter().zip(&mut out.borders) {
        if let Some(value) = string_prop(node, &format!("border-{edge}")) {
            *slot = Some(value);
        }
    }
    Ok(out)
}

fn colour(value: &str) -> String {
    style::palette(value).map_or_else(|| value.to_owned(), str::to_owned)
}

// --- number formats ---

fn format(node: &KdlNode) -> Result<Format> {
    let mut format = format_of(node)?;
    format.color = string_prop(node, "color").map(|c| colour(&c));
    format.elapsed |= bool_prop(node, "elapsed").unwrap_or(false);
    Ok(format)
}

fn format_of(node: &KdlNode) -> Result<Format> {
    let word = word_arg(node, 1)?;
    let tag = string_prop(node, "locale");
    let locale = tag.as_deref().and_then(locale::Locale::parse);
    match node.children() {
        // No block: one of `numfmt::preset`'s, named by its parameters.
        None => {
            match word.as_str() {
                "datetime" => return Ok(numfmt::datetime_preset().in_locale(locale)),
                "duration" => return Ok(numfmt::duration_preset().in_locale(locale)),
                "fraction" => return Ok(numfmt::fraction_preset().in_locale(locale)),
                _ => {}
            }
            let decimals = small(node, "decimals")?;
            let grouping = bool_prop(node, "grouping").unwrap_or(false);
            let symbol = string_prop(node, "symbol").unwrap_or_default();
            Ok(numfmt::preset(kind(node, &word)?, decimals, grouping, &symbol).in_locale(locale))
        }
        // A block: the parts, spelled out.
        Some(block) => {
            let mut out = Format::new(kind(node, &word)?).in_locale(locale);
            parts(&mut out, block)?;
            Ok(out)
        }
    }
}

fn parts(out: &mut Format, block: &KdlDocument) -> Result<()> {
    for node in block.nodes() {
        let part = match node.name().value() {
            "text" => Part::Text(text_arg(node, 0)?),
            "number" => Part::Number {
                decimals: small(node, "decimals")?,
                min_decimals: small(node, "min-decimals")?,
                min_int: small(node, "min-int")?,
                grouping: bool_prop(node, "grouping").unwrap_or(false),
                embedded: embedded(node)?,
                display_factor: match node.get("display-factor") {
                    None => None,
                    Some(_) => Some(
                        u32::try_from(prop_integer(node, "display-factor")?)
                            .ok()
                            .filter(|f| *f > 1)
                            .ok_or_else(|| {
                                at(node, "a display factor is a whole number above one".into())
                            })?,
                    ),
                },
            },
            "scientific" => Part::Scientific {
                decimals: small(node, "decimals")?,
                min_decimals: small(node, "min-decimals")?,
                min_int: small(node, "min-int")?,
                min_exp: small(node, "min-exp")?,
                interval: match node.get("interval") {
                    None => None,
                    Some(_) => Some(small(node, "interval")?).filter(|i| *i > 0),
                },
                plus: bool_prop(node, "plus"),
            },
            "fraction" => Part::Fraction {
                min_int: match node.get("min-int") {
                    None => None,
                    Some(_) => Some(small(node, "min-int")?),
                },
                grouping: bool_prop(node, "grouping").unwrap_or(false),
                min_num: small(node, "min-numerator")?,
                min_den: small(node, "min-denominator")?,
                denominator: denominator(node)?,
            },
            "currency" => Part::Currency(text_arg(node, 0)?),
            "year" => Part::Year { long: long(node) },
            "month" => Part::Month {
                long: long(node),
                textual: bool_prop(node, "textual").unwrap_or(false),
            },
            "day" => Part::Day { long: long(node) },
            "day-of-week" => Part::DayOfWeek { long: long(node) },
            "hours" => Part::Hours { long: long(node) },
            "minutes" => Part::Minutes { long: long(node) },
            "seconds" => Part::Seconds {
                long: long(node),
                decimals: small(node, "decimals")?,
            },
            "am-pm" => Part::AmPm,
            "boolean" => Part::Boolean,
            "content" => Part::Content,
            "map" => {
                out.maps.push(branch(node)?);
                continue;
            }
            other => return Err(unknown(node, other, "a format")),
        };
        out.push(part);
    }
    Ok(())
}

/// `of=8`, always eighths, or `up-to=99`, the nearest fraction that far.
fn denominator(node: &KdlNode) -> Result<numfmt::Denominator> {
    let (name, make): (_, fn(u32) -> numfmt::Denominator) = match node.get("of") {
        Some(_) => ("of", numfmt::Denominator::Fixed),
        None => ("up-to", numfmt::Denominator::UpTo),
    };
    u32::try_from(prop_integer(node, name)?)
        .ok()
        .filter(|d| *d > 0)
        .map(make)
        .ok_or_else(|| at(node, "a denominator is a whole number above zero".into()))
}

/// `map ">=" "0" currency { … }` — one `style:map` branch (§5.1's red-negative currency).
fn branch(node: &KdlNode) -> Result<Map> {
    let spelling = word_arg(node, 0)?;
    let op = Op::SPELLINGS
        .iter()
        .find(|(text, _)| *text == spelling)
        .map(|(_, op)| *op)
        .ok_or_else(|| {
            Error::Odf(grind_core::Error::Projection(format!(
                "`{spelling}` is not a comparison — one of {}",
                Op::SPELLINGS
                    .iter()
                    .map(|(text, _)| *text)
                    .collect::<Vec<_>>()
                    .join(", ")
            )))
        })?;
    let value = text_arg(node, 1)?;
    // The branch's own format is spelled exactly as the outer one is, minus the range: the
    // third argument is its kind and its block holds its parts.
    let locale = string_prop(node, "locale")
        .as_deref()
        .and_then(locale::Locale::parse);
    let mut inner = Format::new(kind(node, &word_arg(node, 2)?)?).in_locale(locale);
    inner.color = string_prop(node, "color").map(|c| colour(&c));
    inner.elapsed = bool_prop(node, "elapsed").unwrap_or(false);
    if let Some(block) = node.children() {
        parts(&mut inner, block)?;
    }
    Ok(Map {
        op,
        value,
        format: inner,
    })
}

fn kind(node: &KdlNode, word: &str) -> Result<Kind> {
    match word {
        "number" => Ok(Kind::Number),
        "percentage" => Ok(Kind::Percentage),
        "currency" => Ok(Kind::Currency),
        "date" => Ok(Kind::Date),
        "time" => Ok(Kind::Time),
        "boolean" => Ok(Kind::Boolean),
        "text" => Ok(Kind::Text),
        other => Err(at(
            node,
            format!(
                "`{other}` is not a number format — number, percentage, currency, date, time, \
                 boolean, text, datetime, duration or fraction"
            ),
        )),
    }
}

fn long(node: &KdlNode) -> bool {
    bool_prop(node, "long").unwrap_or(false)
}

/// A `number` node's `embedded <position> "<text>"` children — `number:embedded-text`.
fn embedded(node: &KdlNode) -> Result<Vec<numfmt::Embedded>> {
    let Some(children) = node.children() else {
        return Ok(Vec::new());
    };
    children
        .nodes()
        .iter()
        .map(|child| match child.name().value() {
            "embedded" => Ok(numfmt::Embedded {
                position: i32::try_from(integer(child, 0)?)
                    .map_err(|_| at(child, "a position too far from the decimal point".into()))?,
                text: text_arg(child, 1)?,
            }),
            other => Err(at(child, format!("`{other}` is not part of a number"))),
        })
        .collect()
}

fn small(node: &KdlNode, name: &str) -> Result<u8> {
    match node.get(name) {
        None => Ok(0),
        Some(_) => u8::try_from(prop_integer(node, name)?).map_err(|_| {
            at(
                node,
                format!("{name} is larger than a number format can hold"),
            )
        }),
    }
}

// --- the autofilter ---

fn autofilter(node: &KdlNode) -> Result<filter::Filter> {
    let name = text_arg(node, 0)?;
    let (start, end) = rectangle(node, 1)?;
    let mut out = filter::Filter::new(name, start, end);
    out.contains_header = bool_prop(node, "header").unwrap_or(false);
    out.buttons = bool_prop(node, "buttons").unwrap_or(false);
    for child in children(node) {
        let by = child.name().value();
        if !matches!(by, "keep" | "when") {
            return Err(unknown(child, by, "a filter"));
        }
        let field = u32::try_from(integer(child, 0)?)
            .map_err(|_| at(child, "a filter field is a column number".to_owned()))?;
        let args = (child.entries().iter())
            .filter(|entry| entry.name().is_none())
            .skip(1)
            .map(KdlEntry::value);
        if by == "keep" {
            out.keep.insert(field, args.map(text_of).collect());
            continue;
        }
        let args: Vec<&KdlValue> = args.collect();
        let tests = args.chunks(2).map(|test| {
            let [op, by] = test else { return None };
            let op = numfmt::Op::of(op.as_string()?)?;
            let CellValue::Number(value) = value(by) else {
                return None;
            };
            Some(filter::Test { op, value })
        });
        let when = tests
            .collect::<Option<Vec<_>>>()
            .and_then(filter::Condition::new);
        let when = when.ok_or_else(|| {
            at(
                child,
                "a condition is an operator and a number, as `\">\" 5000`".to_owned(),
            )
        })?;
        out.when.insert(field, when);
    }
    Ok(out)
}

// --- values, addresses and the small readers ---

/// A KDL value as a cell value. Every KDL number is a `Number`, integer spelling or not (§4.3.1).
fn value(value: &KdlValue) -> CellValue {
    match value {
        KdlValue::String(text) => CellValue::Text(text.clone()),
        KdlValue::Integer(n) => CellValue::Number(*n as f64),
        KdlValue::Float(n) => CellValue::Number(*n),
        KdlValue::Bool(b) => CellValue::Bool(*b),
        KdlValue::Null => CellValue::Empty,
    }
}

/// Whatever a value's text is — a bare word and a quoted string are the same thing to KDL, and
/// a filter set item written as a number is the display text it matches.
fn text_of(value: &KdlValue) -> String {
    match value {
        KdlValue::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// The address a cell is recorded under — the writer's own [`super::write::address`], so that a
/// site recorded on the way in is looked up by the same string on the way out.
fn mark(sheet: &Sheet, pos: Pos) -> String {
    super::write::address(sheet, pos)
}

fn argument(node: &KdlNode, index: usize) -> Option<&KdlValue> {
    node.entries()
        .iter()
        .filter(|entry| entry.name().is_none())
        .nth(index)
        .map(grind_core::projection::kdl::KdlEntry::value)
}

fn text_arg(node: &KdlNode, index: usize) -> Result<String> {
    argument(node, index)
        .map(text_of)
        .ok_or_else(|| at(node, format!("needs {} arguments", index + 1)))
}

/// An argument that has to be a word rather than a number — a kind, a comparison.
fn word_arg(node: &KdlNode, index: usize) -> Result<String> {
    match argument(node, index) {
        Some(KdlValue::String(word)) => Ok(word.clone()),
        _ => Err(at(node, format!("needs a word as argument {}", index + 1))),
    }
}

fn integer(node: &KdlNode, index: usize) -> Result<i64> {
    match argument(node, index) {
        Some(KdlValue::Integer(n)) => {
            i64::try_from(*n).map_err(|_| at(node, "out of range".into()))
        }
        _ => Err(at(
            node,
            format!("needs a number as argument {}", index + 1),
        )),
    }
}

fn prop_integer(node: &KdlNode, name: &str) -> Result<i64> {
    match node.get(name) {
        Some(KdlValue::Integer(n)) => {
            i64::try_from(*n).map_err(|_| at(node, format!("{name} is out of range")))
        }
        _ => Err(at(node, format!("{name} is a number"))),
    }
}

/// The ranges a rule names, and the cell its condition is written from.
fn covered(node: &KdlNode) -> Result<(Vec<(Pos, Pos)>, Pos)> {
    let count = (node.entries().iter())
        .filter(|e| e.name().is_none())
        .count();
    let ranges: Vec<(Pos, Pos)> = (0..count)
        .map(|index| rectangle(node, index))
        .collect::<Result<_>>()?;
    let Some((first, _)) = ranges.first().copied() else {
        let name = node.name().value();
        return Err(at(node, format!("a {name} needs a range")));
    };
    let Some(address) = string_prop(node, "base") else {
        return Ok((ranges, first));
    };
    let reference = a1::parse(&address)?;
    match (reference.end, reference.start.row, reference.start.col) {
        (None, Some(row), Some(col)) => {
            Ok((ranges, on_sheet(node, Pos::new(row.index, col.index))?))
        }
        _ => Err(at(node, format!("{address:?} is not one cell"))),
    }
}

/// A `data-bar` node; what it does not say is as a new one has it.
fn data_bar(node: &KdlNode) -> Result<DataBar> {
    let (ranges, _) = covered(node)?;
    let color = string_prop(node, "color")
        .ok_or_else(|| at(node, "a data bar needs a color".to_owned()))?;
    let end = |name: &str, which: Which| match string_prop(node, name) {
        Some(text) => End::read(&text, which).map_err(|e| at(node, e.to_string())),
        None => Ok(End::Automatic),
    };
    let length = |name: &str, usual: f64| match node.get(name) {
        None => Ok(usual),
        Some(KdlValue::Integer(n)) => Ok(*n as f64),
        Some(KdlValue::Float(n)) => Ok(*n),
        Some(_) => Err(at(node, format!("{name} is a number"))),
    };
    let axis = string_prop(node, "axis").map_or(Ok(Axis::Automatic), |word| {
        let unknown = || at(node, format!("{word:?} is not automatic, middle or none"));
        Axis::named(&word).ok_or_else(unknown)
    });
    let bar = DataBar {
        ranges,
        color: colour(&color),
        negative: string_prop(node, "negative").as_deref().map(colour),
        axis_color: string_prop(node, "axis-color").as_deref().map(colour),
        axis: axis?,
        lengths: (length("shortest", 0.0)?, length("longest", 100.0)?),
        ends: (end("from", Which::Shortest)?, end("to", Which::Longest)?),
        gradient: bool_prop(node, "gradient").unwrap_or(true),
        show_value: bool_prop(node, "value").unwrap_or(true),
    };
    bar.wrong().map_or(Ok(bar), |why| Err(at(node, why)))
}

/// A `validation` node: what some cells accept.
fn validation(node: &KdlNode) -> Result<Validation> {
    let (ranges, base) = covered(node)?;
    let accepts = match string_prop(node, "when") {
        Some(condition) => match Accepts::from_odf(&condition) {
            Accepts::Unread(text) if text != condition => {
                return Err(at(node, format!("{condition:?} is not a condition")));
            }
            accepts => accepts,
        },
        None => Accepts::Anything,
    };
    let mut rule = Validation {
        ranges,
        base,
        allow_empty: bool_prop(node, "empty").unwrap_or(true),
        listing: match string_prop(node, "list").as_deref() {
            None => Listing::Unsorted,
            Some("sorted") => Listing::Sorted,
            Some("hidden") => Listing::Hidden,
            Some(other) => {
                return Err(at(
                    node,
                    format!("a list is `sorted` or `hidden`, not {other:?}"),
                ));
            }
        },
        ..Validation::over(base, base, accepts)
    };
    for child in children(node) {
        let arguments = (child.entries().iter()).filter(|e| e.name().is_none());
        let message = || Message {
            title: string_prop(child, "title").unwrap_or_default(),
            text: child.get(0).map_or_default(text_of),
            shown: bool_prop(child, "shown").unwrap_or(true),
        };
        match child.name().value() {
            "one-of" if rule.accepts == Accepts::Anything => {
                rule.accepts = Accepts::OneOf(arguments.map(|e| text_of(e.value())).collect());
            }
            "one-of" => {
                return Err(at(child, "it already says what it accepts".to_owned()));
            }
            "help" => rule.help = Some(message()),
            "error" => {
                rule.error = Some(message());
                rule.severity = match string_prop(child, "kind").as_deref() {
                    None | Some("stop") => Severity::Stop,
                    Some("warning") => Severity::Warning,
                    Some("information") => Severity::Information,
                    Some(other) => {
                        return Err(at(
                            child,
                            format!(
                                "an error is a `stop`, a `warning` or an `information`, not {other:?}"
                            ),
                        ));
                    }
                };
            }
            other => return Err(unknown(child, other, "a validation")),
        }
    }
    Ok(rule)
}

fn string_prop(node: &KdlNode, name: &str) -> Option<String> {
    node.get(name).map(text_of)
}

fn bool_prop(node: &KdlNode, name: &str) -> Option<bool> {
    node.get(name)?.as_bool()
}

fn children(node: &KdlNode) -> &[KdlNode] {
    node.children().map_or(&[], KdlDocument::nodes)
}

/// The first cell of the row or column a node numbers from 1; `cell` says which of the two.
fn track_index(node: &KdlNode, cell: fn(u32) -> Pos) -> Result<Pos> {
    let index = (integer(node, 0)?.checked_sub(1)).and_then(|n| u32::try_from(n).ok());
    let index = index.ok_or_else(|| at(node, "a row or column is numbered from 1".to_owned()))?;
    on_sheet(node, cell(index))
}

/// `pos`, or a complaint about the node when no sheet has it.
fn on_sheet(node: &KdlNode, pos: Pos) -> Result<Pos> {
    a1::on_sheet(pos).map_err(|message| at(node, message))
}

/// One cell address (`B5`) as a position.
fn position(node: &KdlNode, index: usize) -> Result<Pos> {
    let (start, end) = span(node, index)?;
    if start == end {
        Ok(start)
    } else {
        Err(at(node, "needs one cell, not a range".to_owned()))
    }
}

/// A range argument (`B1:C5`, or `B5` for one cell) as its two corners.
fn rectangle(node: &KdlNode, index: usize) -> Result<(Pos, Pos)> {
    span(node, index)
}

/// Every cell of a node's range argument — what a `style` or a `format` covers — taken off what the
/// whole file may still lay out. Each is stored by itself, so a slip in a range would otherwise ask
/// for the memory of a whole sheet.
fn cells_of(node: &KdlNode, budget: &mut u64) -> Result<impl Iterator<Item = Pos> + use<>> {
    let (start, end) = span(node, 0)?;
    let count = u64::from(end.row - start.row + 1) * u64::from(end.col - start.col + 1);
    if count > super::MAX_LINE_CELLS {
        return Err(at(
            node,
            format!(
                "covers {count} cells, and one line may cover {}",
                super::MAX_LINE_CELLS
            ),
        ));
    }
    *budget = budget.checked_sub(count).ok_or_else(|| {
        at(
            node,
            format!("the lines up to here cover more than {MAX_MATERIALISED_CELLS} cells"),
        )
    })?;
    Ok((start.row..=end.row)
        .flat_map(move |row| (start.col..=end.col).map(move |col| Pos::new(row, col))))
}

/// The shared half: an address argument through `a1::parse`, so a projection and a formula
/// cannot disagree about what `B1:C5` means.
fn span(node: &KdlNode, index: usize) -> Result<(Pos, Pos)> {
    let text = word_arg(node, index)?;
    let reference = a1::parse(&text)?;
    let end = reference
        .end
        .clone()
        .unwrap_or_else(|| reference.start.clone());
    let corner = |axis: &Option<formula::lex::Axis>| {
        axis.map(|a| a.index)
            .ok_or_else(|| at(node, format!("`{text}` has to name a row and a column")))
    };
    let start = Pos::new(corner(&reference.start.row)?, corner(&reference.start.col)?);
    let stop = Pos::new(corner(&end.row)?, corner(&end.col)?);
    if start.row <= stop.row && start.col <= stop.col {
        on_sheet(node, stop)?;
        Ok((start, stop))
    } else {
        Err(at(node, format!("`{text}` runs backwards")))
    }
}

/// `null-date "1899-12-30"`.
fn ymd(node: &KdlNode) -> Result<(i64, i64, i64)> {
    let text = text_arg(node, 0)?;
    let mut fields = text.split('-');
    let mut next = || fields.next().and_then(|f| f.parse::<i64>().ok());
    match (next(), next(), next(), fields.next()) {
        (Some(y), Some(m), Some(d), None) => Ok((y, m, d)),
        _ => Err(at(node, format!("`{text}` is not a YYYY-MM-DD date"))),
    }
}

// --- diagnostics ---

/// A complaint about a node, with its line and column.
fn at(node: &KdlNode, message: String) -> Error {
    Error::Odf(grind_core::Error::Projection(format!(
        "`{}` at offset {}: {message}",
        node.name().value(),
        node.span().offset()
    )))
}

fn unknown(node: &KdlNode, name: &str, inside: &str) -> Error {
    at(node, format!("`{name}` is not something {inside} holds"))
}
