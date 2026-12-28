// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a sheet's cells accept (`doc/ods-format.md` §3.11): `table:content-validations` ahead of the
//! sheets, and a `table:content-validation-name` on every cell a rule is for. Reading them, and
//! [`written`], which puts the model's into XML the rest of the writer has finished.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use grind_core::odf::context::{Attrs, Context};
use grind_core::odf::names::{Name, Ns, OF};
use grind_core::odf::{envelope, xml};
use grind_core::tr;

use super::read::{Builder, Lines};
use super::source::{NamedValidation, PartKind, RowElement, Source, Table};
use super::write::{
    annotation_text, apply, indent_of, qname, scan_all_cells, split_tag, table_prefix, unescape,
    with_leading_space,
};
use crate::model::{Document, Link, Pos, Sheet};
use crate::validation::{Accepts, Listing, Message, Severity, Validation, joined, same};
use crate::{MAX_COLS, MAX_ROWS, Result};

type Ctx = Box<dyn Context<Builder>>;
type Area = (Pos, Pos);

/// The rules read so far, and which cells of the sheet being read name them.
#[derive(Default)]
pub(super) struct Read {
    rules: Vec<NamedValidation>,
    by_name: HashMap<String, usize>,
    cells: BTreeMap<usize, Vec<Area>>,
}

impl Builder {
    /// Note that the cells `start..start + repeat` of the row being read name the rule `name`.
    pub(super) fn note_validated(&mut self, name: &str, start: u32, repeat: u32) {
        let Some(rule) = self.validations.by_name.get(name) else {
            return;
        };
        let rows = self.rows();
        let cols = start..start.saturating_add(repeat).min(MAX_COLS);
        if !rows.is_empty() && !cols.is_empty() {
            let area = (
                Pos::new(rows.start, cols.start),
                Pos::new(rows.end - 1, cols.end - 1),
            );
            self.validations.cells.entry(*rule).or_default().push(area);
        }
    }

    /// The rules of the sheet that was read, over the cells that named them.
    pub(super) fn finish_validations(&mut self) {
        let cells = std::mem::take(&mut self.validations.cells);
        let rules = cells.into_iter().map(|(rule, areas)| Validation {
            ranges: joined(areas),
            ..self.validations.rules[rule].rule.clone()
        });
        let rules = rules.collect();
        if let Some(sheet) = self.doc.sheets.last_mut() {
            sheet.set_validations(rules);
        }
    }
}

/// `table:content-validations`.
pub(super) struct Validations;

impl Context<Builder> for Validations {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, b: &mut Builder) -> Option<Ctx> {
        if !name.is(Ns::Table, "content-validation") {
            return None;
        }
        let range = b.extent(attrs.span())?;
        let attr = |local: &str| attrs.get(Ns::Table, local);
        let base = attr("base-cell-address").and_then(|address| Link::parse(address, ""));
        let (sheet, base) = base.map_or((None, Pos::new(0, 0)), |link| (link.sheet, link.pos));
        let named = attr("name")?.to_owned();
        let at = b.validations.rules.len();
        b.validations.by_name.insert(named.clone(), at);
        b.validations.rules.push(NamedValidation {
            name: named,
            range,
            sheet,
            rule: Validation {
                ranges: Vec::new(),
                base,
                accepts: Accepts::from_odf(attr("condition").unwrap_or_default()),
                allow_empty: attr("allow-empty-cell") != Some("false"),
                listing: match attr("display-list") {
                    // LibreOffice's own word for the one ODF calls `none`.
                    Some("none" | "no") => Listing::Hidden,
                    Some("sort-ascending") => Listing::Sorted,
                    _ => Listing::Unsorted,
                },
                help: None,
                error: None,
                severity: Severity::Stop,
            },
        });
        Some(Box::new(Rule))
    }

    fn end(&mut self, b: &mut Builder) {
        for named in &mut b.validations.rules {
            named.rule = named.rule.clone().settled();
        }
        let rules = b.validations.rules.clone();
        if let Some(source) = b.doc.source.as_deref_mut() {
            source.validations = rules;
        }
    }
}

/// The last `table:content-validation` read.
struct Rule;

impl Context<Builder> for Rule {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, b: &mut Builder) -> Option<Ctx> {
        let error = name.is(Ns::Table, "error-message");
        if !error && !name.is(Ns::Table, "help-message") {
            return None;
        }
        if error {
            b.validations.rules.last_mut()?.rule.severity =
                match attrs.get(Ns::Table, "message-type") {
                    Some("warning") => Severity::Warning,
                    Some("information") => Severity::Information,
                    _ => Severity::Stop,
                };
        }
        b.begin_lines();
        Some(Box::new(Said {
            error,
            message: Message {
                title: (attrs.get(Ns::Table, "title").unwrap_or_default()).to_owned(),
                text: String::new(),
                shown: attrs.get(Ns::Table, "display") == Some("true"),
            },
        }))
    }
}

/// `table:help-message` or `table:error-message`.
struct Said {
    error: bool,
    message: Message,
}

impl Context<Builder> for Said {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, b: &mut Builder) -> Option<Ctx> {
        Lines.start_child(name, attrs, b)
    }

    fn end(&mut self, b: &mut Builder) {
        let mut message = std::mem::take(&mut self.message);
        message.text = b.take_lines();
        if let Some(NamedValidation { rule, .. }) = b.validations.rules.last_mut() {
            let said = if self.error {
                &mut rule.error
            } else {
                &mut rule.help
            };
            *said = Some(message);
        }
    }
}

/// A rule without its cells, which is what the file has one element for.
fn bare(rule: &Validation) -> Validation {
    Validation {
        ranges: Vec::new(),
        ..rule.clone()
    }
}

/// The rules of the file, and the ones a save adds.
struct Names<'a> {
    file: &'a [NamedValidation],
    new: Vec<(String, Validation, String)>,
}

impl Names<'_> {
    /// The name of `rule`, a new one when nothing in the file says the same.
    fn of(&mut self, rule: &Validation, sheet: &Sheet) -> String {
        let rule = bare(rule);
        let held = self.file.iter().map(|n| (&n.name, &n.rule));
        let mut held = held.chain(self.new.iter().map(|(name, rule, _)| (name, rule)));
        if let Some((name, _)) = held.find(|(_, held)| **held == rule) {
            return name.clone();
        }
        let taken = |name: &str| {
            self.file.iter().any(|n| n.name == name) || self.new.iter().any(|n| n.0 == name)
        };
        let mut n = 1;
        while taken(&format!("val{n}")) {
            n += 1;
        }
        let name = format!("val{n}");
        let base = Link {
            sheet: None,
            pos: rule.base,
        };
        let base = base.address(&sheet.name);
        self.new.push((name.clone(), rule, base));
        name
    }

    /// Whether two names stand for the same.
    fn alike(&self, a: Option<&str>, b: Option<&str>) -> bool {
        let rule = |name: &str| self.file.iter().find(|n| n.name == name).map(|n| &n.rule);
        match (a, b) {
            (Some(a), Some(b)) => a == b || rule(a).is_some_and(|a| Some(a) == rule(b)),
            _ => a == b,
        }
    }
}

/// `table:content-validation`, and the lines in it.
fn element(tp: &str, of: &str, name: &str, rule: &Validation, base: &str) -> Vec<String> {
    let condition = rule.accepts.to_odf();
    let condition = (!condition.is_empty()).then(|| format!("{of}{condition}"));
    let attr = |local: &str| format!("{tp}:{local}");
    let tag = |element: &str, attrs: &[(&str, Option<&str>)]| {
        let attrs: Vec<_> = (attrs.iter())
            .map(|(local, value)| (attr(local), *value))
            .collect();
        let attrs: Vec<_> = attrs.iter().map(|(name, v)| (name.as_str(), *v)).collect();
        envelope::set_attributes(&format!("<{tp}:{element}>"), &attrs)
    };
    let listing = match rule.listing {
        Listing::Unsorted => None,
        Listing::Sorted => Some("sort-ascending"),
        Listing::Hidden => Some("none"),
    };
    let mut out = vec![tag(
        "content-validation",
        &[
            ("name", Some(name)),
            ("condition", condition.as_deref()),
            ("allow-empty-cell", (!rule.allow_empty).then_some("false")),
            ("display-list", listing),
            ("base-cell-address", Some(base)),
        ],
    )];
    let severity = match rule.severity {
        Severity::Stop => None,
        Severity::Warning => Some("warning"),
        Severity::Information => Some("information"),
    };
    for (local, message, kind) in [
        ("help-message", &rule.help, None),
        ("error-message", &rule.error, severity),
    ] {
        let Some(message) = message else { continue };
        let title = Some(message.title.as_str()).filter(|title| !title.is_empty());
        let start = tag(
            local,
            &[
                ("message-type", kind),
                ("title", title),
                ("display", message.shown.then_some("true")),
            ],
        );
        out.push(if message.text.is_empty() {
            format!(" {}/>", start.trim_end_matches('>'))
        } else {
            let text = annotation_text(&message.text);
            format!(" {start}{text}</{tp}:{local}>")
        });
    }
    if out.len() == 1 {
        return vec![format!("{}/>", out[0].trim_end_matches('>'))];
    }
    out.push(format!("</{tp}:content-validation>"));
    out
}

/// `content`, the XML of a save, with the cells of every sheet naming the rules `doc` has for them.
/// Only sheets where that changed are looked at, and only what differs is written; `origin` is the
/// file `doc` came from, when `content` was made out of it. `None` for `content` as it is.
pub(super) fn written(
    doc: &Document,
    content: &[u8],
    origin: Option<&Source>,
) -> Result<Option<Vec<u8>>> {
    let fresh = |sheet: &Sheet| origin.is_none() || sheet.origin.table.is_none();
    let changed = doc
        .sheets
        .iter()
        .any(|s| s.origin.validations || fresh(s) && !s.validations().is_empty());
    if !changed {
        return Ok(None);
    }
    let back = super::read(content)?;
    let Some(source) = back.source.as_deref() else {
        return Ok(None);
    };
    let tp = table_prefix(source);
    let mut names = Names {
        file: &source.validations,
        new: Vec::new(),
    };
    let mut patches = Vec::new();
    // What the cells name in the end.
    let mut live: Vec<Validation> = Vec::new();
    for (sheet, was) in doc.sheets.iter().zip(&back.sheets) {
        let table = was.origin.table.and_then(|ti| source.tables.get(ti));
        // The same rule may be written from another base there, and then keeps its element.
        let kept = same(sheet.validations(), was.validations());
        let named = if kept { was } else { sheet };
        live.extend(named.validations().iter().map(bare));
        if let Some(table) = table
            && !kept
        {
            let mut areas = Vec::new();
            for rule in sheet.validations() {
                let name = names.of(rule, sheet);
                areas.extend(rule.ranges.iter().map(|area| (*area, name.clone())));
            }
            patches.extend(named_cells(content, &tp, table, areas, &names));
        }
    }

    // A rule of the file's that no cell names any more goes; one that none did stays.
    let used: Vec<Validation> = (back.sheets.iter())
        .flat_map(|sheet| sheet.validations().iter().map(bare))
        .collect();
    let gone: HashSet<usize> = (source.validations.iter().enumerate())
        .filter(|(_, n)| used.contains(&n.rule) && !live.contains(&n.rule))
        .map(|(i, _)| i)
        .collect();
    let block = source
        .parts
        .iter()
        .find(|part| part.kind == PartKind::ContentValidations)
        .map(|part| part.range.clone());
    let renamed: HashMap<&str, &str> = (doc.sheets.iter())
        .filter_map(|sheet| {
            let was = &origin?.tables.get(sheet.origin.table?)?.name;
            (*was != sheet.name).then_some((was.as_str(), sheet.name.as_str()))
        })
        .collect();
    for (i, n) in source.validations.iter().enumerate() {
        if gone.contains(&i) {
            let lost = xml::children(content, n.range.clone())
                .into_iter()
                .any(|(tag, _)| {
                    let tag = String::from_utf8_lossy(&content[tag]);
                    qname(&tag).ends_with(":error-macro")
                        || qname(&tag).ends_with(":event-listeners")
                });
            if lost {
                return Err(grind_core::Error::WouldLose(vec![tr!(
                    "the macro that the validation rule {name} runs",
                    name = n.name
                )])
                .into());
            }
            patches.push((with_leading_space(content, n.range.clone()), String::new()));
        } else if let Some(now) = n.sheet.as_deref().and_then(|was| renamed.get(was)) {
            let (tag, _) = split_tag(content, n.range.clone());
            let base = Link {
                sheet: None,
                pos: n.rule.base,
            };
            let changes = [(format!("{tp}:base-cell-address"), base.address(now))];
            let changes = changes
                .each_ref()
                .map(|(a, v)| (a.as_str(), Some(v.as_str())));
            let end = n.range.start + tag.len();
            patches.push((n.range.start..end, envelope::set_attributes(&tag, &changes)));
        }
    }
    patches.extend(declared(content, &tp, source, &names, &gone, block));
    let content = apply(content, 0..content.len(), patches);
    Ok(Some(content.into_bytes()))
}

/// The patch that declares the new rules, or takes the block away with the last one in it.
fn declared(
    bytes: &[u8],
    tp: &str,
    source: &Source,
    names: &Names,
    gone: &HashSet<usize>,
    block: Option<Range<usize>>,
) -> Option<(Range<usize>, String)> {
    if names.new.is_empty() {
        let last = !gone.is_empty() && gone.len() == source.validations.len();
        return block
            .filter(|_| last)
            .map(|block| (with_leading_space(bytes, block), String::new()));
    }
    let of = envelope::prefix_for(bytes, OF).map_or_default(|of| format!("{of}:"));
    let lines = |indent: &str| -> String {
        let elements =
            (names.new.iter()).flat_map(|(name, rule, base)| element(tp, &of, name, rule, base));
        elements
            .flat_map(|line| [format!("\n{indent}"), line])
            .collect()
    };
    if let Some(last) = source.validations.last() {
        let indent = indent_of(bytes, last.range.start);
        return Some((last.range.end..last.range.end, lines(&indent)));
    }
    // `table-decls` (rng:14907): after the calculation settings, before the label ranges.
    let labels = (source.parts.iter()).find(|part| part.kind == PartKind::LabelRanges);
    let first = labels
        .map(|part| part.range.start)
        .or_else(|| Some(source.tables.first()?.range.start))?;
    let at = block.unwrap_or(first..first);
    let indent = indent_of(bytes, at.start);
    let inside = lines(&format!("{indent} "));
    let after = if at.is_empty() {
        format!("\n{indent}")
    } else {
        String::new()
    };
    Some((
        at,
        format!("<{tp}:content-validations>{inside}\n{indent}</{tp}:content-validations>{after}"),
    ))
}

/// The rules of one row's cells, left to right.
type Spans<'a> = Vec<(Range<u32>, &'a str)>;

/// The areas a table's rules cover, asked for row by row from the top.
struct Sweep<'a> {
    areas: &'a [(Area, String)],
    open: Vec<&'a (Area, String)>,
    next: usize,
}

impl<'a> Sweep<'a> {
    fn at(&mut self, row: u32) -> Spans<'a> {
        while let Some(area) = self.areas.get(self.next)
            && area.0.0.row <= row
        {
            self.open.push(area);
            self.next += 1;
        }
        self.open.retain(|((_, end), _)| end.row >= row);
        let mut spans: Spans = (self.open.iter())
            .map(|((start, end), name)| (start.col..end.col + 1, name.as_str()))
            .collect();
        spans.sort_unstable_by_key(|(cols, _)| cols.start);
        spans
    }
}

/// The patches that have a table's cells name the rules of `areas`, and no others.
fn named_cells(
    bytes: &[u8],
    tp: &str,
    t: &Table,
    mut areas: Vec<(Area, String)>,
    names: &Names,
) -> Vec<(Range<usize>, String)> {
    areas.sort_by_key(|((start, _), _)| *start);
    let mut edges: Vec<u32> = (areas.iter())
        .flat_map(|((start, end), _)| [start.row, end.row + 1])
        .collect();
    edges.sort_unstable();
    edges.dedup();
    let mut sweep = Sweep {
        areas: &areas,
        open: Vec::new(),
        next: 0,
    };
    // Runs of rows whose cells have the same rules.
    let runs = |rows: Range<u32>| -> Vec<Range<u32>> {
        let from = edges.partition_point(|edge| *edge <= rows.start);
        let to = edges.partition_point(|edge| *edge < rows.end);
        let mut cuts = vec![rows.start];
        cuts.extend(&edges[from..to.max(from)]);
        cuts.push(rows.end);
        cuts.array_windows().map(|&[a, b]| a..b).collect()
    };
    let repeated = format!("{tp}:number-rows-repeated");
    let count = |rows: &Range<u32>| (rows.len() > 1).then(|| rows.len().to_string());
    let row_indent = (t.rows.first()).map_or_default(|e| indent_of(bytes, e.range.start));

    let mut patches = Vec::new();
    for e in &t.rows {
        let end = e.first.saturating_add(e.repeat).min(MAX_ROWS);
        if e.first >= end {
            continue;
        }
        let pieces: Vec<(Range<u32>, Option<String>)> = runs(e.first..end)
            .into_iter()
            .map(|rows| {
                let spans = sweep.at(rows.start);
                (rows, named_row(bytes, tp, e, &spans, names))
            })
            .collect();
        if pieces.iter().all(|(_, inside)| inside.is_none()) {
            continue;
        }
        let (tag, own) = split_tag(bytes, e.range.clone());
        let (tag, own) = match tag.strip_suffix("/>") {
            Some(open) => (format!("{open}>"), format!("</{tp}:table-row>")),
            None => (tag, own),
        };
        let pieces: Vec<String> = (pieces.iter())
            .map(|(rows, inside)| {
                let changes = [(repeated.as_str(), count(rows))];
                let changes = changes.each_ref().map(|(name, n)| (*name, n.as_deref()));
                let tag = envelope::set_attributes(&tag, &changes);
                format!("{tag}{}", inside.as_deref().unwrap_or(&own))
            })
            .collect();
        patches.push((e.range.clone(), pieces.join(&format!("\n{row_indent}"))));
    }

    // Below the last row of the file.
    let Some(last) = t.rows.last() else {
        return patches;
    };
    let end = last.first.saturating_add(last.repeat);
    let bottom = edges.last().copied().unwrap_or(0).min(MAX_ROWS);
    if end < bottom {
        let mut out = String::new();
        for rows in runs(end..bottom) {
            let mut cells = blank_cells(tp, 0, &sweep.at(rows.start));
            if cells.is_empty() {
                cells = format!("<{tp}:table-cell/>");
            }
            let count = count(&rows).map_or_default(|n| format!(" {repeated}=\"{n}\""));
            let row = format!("\n{row_indent}<{tp}:table-row{count}>{cells}</{tp}:table-row>");
            out.push_str(&row);
        }
        // After the group the last row is in, if it is in one.
        let holder = xml::children(bytes, t.range.clone())
            .into_iter()
            .map(|(_, child)| child)
            .find(|child| child.contains(&last.range.start));
        let at = holder.map_or(last.range.end, |child| child.end);
        patches.push((at..at, out));
    }
    patches
}

/// What follows a row's start tag, its cells naming the rules of `spans`; `None` when they do.
fn named_row(
    bytes: &[u8],
    tp: &str,
    e: &RowElement,
    spans: &Spans,
    names: &Names,
) -> Option<String> {
    const NAME: &[u8] = b":content-validation-name";
    let names_any = || {
        let own = &bytes[e.range.clone()];
        own.windows(NAME.len()).any(|window| window == NAME)
    };
    if spans.is_empty() && !names_any() {
        return None;
    }
    let name_attr = format!("{tp}:content-validation-name");
    let repeated = format!("{tp}:number-columns-repeated");
    let (scanned, width) = scan_all_cells(bytes, e);
    let mut patches = Vec::new();
    for cell in scanned.iter().map(|s| &s.cell) {
        let (tag, rest) = split_tag(bytes, cell.range.clone());
        let has = xml::attribute_ending(&tag, ":content-validation-name").map(unescape);
        let has = has.as_deref();
        let mut runs: Vec<(Range<u32>, Option<&str>)> = Vec::new();
        let mut at = cell.cols.start;
        for (cols, name) in spans {
            let (from, to) = (cols.start.max(at), cols.end.min(cell.cols.end));
            if from < to {
                runs.extend((at < from).then_some((at..from, None)));
                runs.push((from..to, Some(*name)));
                at = to;
            }
        }
        runs.extend((at < cell.cols.end).then_some((at..cell.cols.end, None)));
        for (_, name) in &mut runs {
            if names.alike(has, *name) {
                *name = has;
            }
        }
        runs.dedup_by(|next, last| {
            let same = next.1 == last.1;
            if same {
                last.0.end = next.0.end;
            }
            same
        });
        if let [(_, name)] = runs.as_slice()
            && *name == has
        {
            continue;
        }
        let split = runs.iter().map(|(cols, name)| {
            let count = (cols.len() > 1).then(|| cols.len().to_string());
            let changes = [(repeated.as_str(), count.as_deref()), (&name_attr, *name)];
            format!("{}{rest}", envelope::set_attributes(&tag, &changes))
        });
        patches.push((cell.range.clone(), split.collect::<String>()));
    }
    let past = blank_cells(tp, width, spans);
    let inner = e.start.end..e.range.end;
    if inner.is_empty() {
        return (!past.is_empty()).then(|| format!("{past}</{tp}:table-row>"));
    }
    if !past.is_empty() {
        let at = (scanned.last()).map_or(inner.start, |s| s.cell.range.end);
        patches.push((at..at, past));
    }
    (!patches.is_empty()).then(|| apply(bytes, inner, patches))
}

/// Blank cells for the part of `spans` from column `from` on.
fn blank_cells(tp: &str, from: u32, spans: &Spans) -> String {
    let mut out = String::new();
    let mut at = from;
    let mut cell = |cols: Range<u32>, name: Option<&str>| {
        if cols.is_empty() {
            return;
        }
        let count = (cols.len() > 1).then(|| cols.len().to_string());
        let attrs = [
            (format!("{tp}:number-columns-repeated"), count),
            (
                format!("{tp}:content-validation-name"),
                name.map(str::to_owned),
            ),
        ];
        let attrs = attrs.each_ref().map(|(a, v)| (a.as_str(), v.as_deref()));
        out.push_str(&envelope::set_attributes(
            &format!("<{tp}:table-cell/>"),
            &attrs,
        ));
    };
    for (cols, name) in spans {
        let start = cols.start.max(at);
        if start < cols.end {
            cell(at..start, None);
            cell(start..cols.end, Some(name));
            at = cols.end;
        }
    }
    out
}
