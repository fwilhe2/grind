// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Serialising a document back to ODF. **\[ODS\]**
//!
//! Templates from `doc/ods-format.md` §7, the package layout from §1.1/§1.3. Both forms share one
//! content writer and differ only in the root element name and whether `office:mimetype` sits on
//! it (§7.3). The output is minimal (§1.4): `office:automatic-styles` holds exactly the formats
//! and styles in use, pooled (§5.3), and `styles.xml` exists only when there is a common style to
//! hold.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::LazyLock;

use super::names::{
    CALCEXT, CHART, CONFIG, DC, DRAW, FO, FORM, LOEXT, NUMBER, OF, OFFICE, STYLE, SVG, TABLE, TEXT,
    XLINK,
};
use super::settings::OOO;
use crate::Result;
use crate::chart::Axis;
use crate::formula::date;
use crate::model::{
    CellValue, Comment, Document, Hyperlink, Link, NumberKind, Pos, Sheet, TrackLook,
};
use crate::numfmt::{self, Format, Kind, Part};
use crate::style::{CellStyle, EDGES};
use grind_core::odf::envelope;
use grind_core::odf::package::{self, SubDocument, VERSION, write_package};
use grind_core::odf::xml::{self, esc};
use grind_core::tr;

/// The media type, byte for byte; readers sniff it at a fixed offset in the package (§1.1).
pub(crate) const MIMETYPE: &str = "application/vnd.oasis.opendocument.spreadsheet";

pub(crate) use grind_core::Form;

pub(crate) fn write(doc: &Document, form: Form) -> Result<Vec<u8>> {
    // The projection is not XML; it leaves here, at the crate's one door out (`doc/dsl.md` §9).
    if form == Form::Projection {
        return Ok(crate::projection::save(doc));
    }
    // A save into the other form of the file this document came from is a save into its own form,
    // with every guard, moved across by `forms::convert`, which carries every part.
    if let Some(source) = doc.source.as_deref()
        && source.form != form
        && source.form != Form::Projection
    {
        let own = write(doc, source.form)?;
        let converted = grind_core::odf::forms::convert(&own, form)?;
        verify(doc, &converted)?;
        return Ok(converted);
    }
    // The file this document came from, when it is being saved in the same form.
    let source = doc.source.as_deref().filter(|source| source.form == form);
    if let Some(source) = source
        && let Some(moved) = super::moved::into_moved_file(doc, source)?
    {
        return write(&moved, form);
    }

    // R6 first: an untouched document goes back as its file. An edited one is spliced into it
    // (`plan`) or, where its body cannot be, merged with it (`envelope::merge`).
    if let Some(source) = source
        && doc.edits.none()
    {
        return match source.package.as_deref() {
            Some(original) => {
                let (replace, added) = settings_part(original, doc)?;
                Ok(envelope::repackage(
                    original,
                    &source.bytes,
                    &replace,
                    &[],
                    &added,
                )?)
            }
            None => frozen_into(source.bytes.clone(), doc),
        };
    }

    let origin = source.filter(|source| source.body.is_some());
    // The chart directories this save replaces: a table's own only when the table is gone or its
    // charts are written again — a spliced table keeps its `table:shapes`, which still point there.
    let charts = origin.map_or_else(HashMap::new, |origin| super::charts::changes(doc, origin));
    let dropped: Vec<String> = match (origin, source) {
        (Some(origin), _) => (origin.tables.iter().enumerate())
            .flat_map(|(ti, t)| {
                let changes = charts.get(&ti);
                let gone = !doc.sheets.iter().any(|s| s.origin.table == Some(ti));
                (t.charts.iter().enumerate())
                    .filter(move |(i, _)| gone || changes.is_some_and(|c| c.rewrites(*i)))
                    .filter_map(|(_, chart)| chart.part.as_deref())
            })
            .flat_map(with_its_picture)
            .collect(),
        (None, Some(source)) => (source.chart_parts.iter())
            .flat_map(|part| with_its_picture(part))
            .collect(),
        (None, None) => Vec::new(),
    };
    // Directories a regenerated chart must not take: everything already in the package except
    // the ones it replaces.
    let original = source.and_then(|source| source.package.as_deref());
    let taken: HashSet<String> = match original {
        Some(original) => package::entry_names(original)
            .into_iter()
            .filter_map(|name| name.split_once('/').map(|(dir, _)| dir.to_owned()))
            .filter(|dir| !dropped.contains(dir))
            .collect(),
        None => HashSet::new(),
    };
    let (generated, objects) = content(doc, form, &taken, origin, &charts);
    let content =
        match source.and_then(|source| envelope::merge(&source.bytes, generated.as_bytes())) {
            Some(merged) => patch_locale(merged, doc, source),
            None => generated.clone().into_bytes(),
        };

    let finished = || super::validations::written(doc, &content, origin);
    let rewritten = match source {
        None => finished()?,
        // Check whatever touched somebody's file before it replaces it: unreadable output, or
        // output that drops what the model never read, is refused.
        Some(source) => {
            let (lost, rewritten) = grind_core::alongside(
                || {
                    // A sheet somebody deleted takes its contents with it — that is the edit, not
                    // a loss.
                    let mut allowed: Vec<std::ops::Range<usize>> = source
                        .tables
                        .iter()
                        .enumerate()
                        .filter(|(ti, _)| !doc.sheets.iter().any(|s| s.origin.table == Some(*ti)))
                        .map(|(_, t)| t.range.clone())
                        .collect();
                    allowed.extend(overwritten(doc, source, &charts));
                    envelope::losses_allowing(&source.bytes, &content, &owned, &allowed)
                },
                || -> Result<Option<Vec<u8>>> {
                    let rewritten = finished()?;
                    verify(doc, rewritten.as_deref().unwrap_or(&content))?;
                    Ok(rewritten)
                },
            );
            let lost = lost?;
            if !lost.is_empty() {
                let lost = grind_core::odf::losses_in_words(&lost, &lost_thing);
                return Err(grind_core::Error::WouldLose(lost).into());
            }
            rewritten?
        }
    };
    let content = rewritten.unwrap_or(content);
    match (form, original, source) {
        (Form::Package, Some(original), Some(source)) => {
            // `styles.xml`: the file's own, with the locale patched in where it changed, or the
            // generated one merged into it where the file has no default cell style of its own.
            let mut replace: Vec<(String, Vec<u8>)> = Vec::new();
            let original_styles = package::styles_xml(original);
            let generated_styles = common_styles_part(doc, &generated);
            match (&original_styles, &generated_styles) {
                (Some(own), Some(ours)) => {
                    let merged =
                        envelope::merge(own, ours.as_bytes()).unwrap_or_else(|| own.clone());
                    let patched = patch_locale(merged, doc, Some(source));
                    if patched != *own {
                        replace.push(("styles.xml".to_owned(), patched));
                    }
                }
                (Some(own), None) => {
                    let patched = patch_locale(own.clone(), doc, Some(source));
                    if patched != *own {
                        replace.push(("styles.xml".to_owned(), patched));
                    }
                }
                (None, Some(ours)) => {
                    replace.push(("styles.xml".to_owned(), ours.clone().into_bytes()));
                }
                (None, None) => {}
            }
            let mut added = Vec::new();
            if original_styles.is_none() && generated_styles.is_some() {
                added.push(
                    "<manifest:file-entry manifest:full-path=\"styles.xml\" \
                     manifest:media-type=\"text/xml\"/>"
                        .to_owned(),
                );
            }
            replace.extend(charts.into_values().flat_map(super::charts::Changes::parts));
            for sub in &objects {
                replace.push((
                    format!("{}/content.xml", sub.directory),
                    sub.content.clone().into_bytes(),
                ));
                added.extend(package::subdocument_entries(sub));
            }
            let (settings, settings_entry) = settings_part(original, doc)?;
            replace.extend(settings);
            added.extend(settings_entry);
            Ok(envelope::repackage(
                original, &content, &replace, &dropped, &added,
            )?)
        }
        (Form::Package, _, _) => {
            let styles = common_styles_part(doc, &generated);
            let package = write_package(
                MIMETYPE,
                &String::from_utf8_lossy(&content),
                styles.as_deref(),
                &objects,
            )?;
            let Some(part) = super::settings::fresh_part(doc) else {
                return Ok(package);
            };
            Ok(envelope::repackage(
                &package,
                &content,
                &[("settings.xml".to_owned(), part.into_bytes())],
                &[],
                &[SETTINGS_ENTRY.to_owned()],
            )?)
        }
        (_, _, Some(_)) => frozen_into(content, doc),
        _ => Ok(content),
    }
}

/// What a save would lose of a spreadsheet, for a person.
fn lost_thing(element: &str, _: Option<&str>) -> Option<&'static str> {
    matches!(
        element,
        "table:table-row-group" | "table:table-column-group"
    )
    .then(|| tr!("groups of rows or columns"))
}

/// What a freeze that changed cannot be written into.
fn freeze_refused() -> crate::Error {
    grind_core::Error::WouldLose(vec![
        tr!("the frozen rows and columns (this file's view settings have no place for them, or it means something else by `office`, `config` or `ooo`)")
            .to_owned(),
    ])
    .into()
}

/// Whether the file's view settings freeze anything else than the model does.
fn frozen_differs(doc: &Document) -> bool {
    let said = |sheet: &Sheet| {
        let source = doc.source.as_deref();
        source.and_then(|source| source.frozen.get(&sheet.name).copied())
    };
    (doc.sheets.iter()).any(|sheet| said(sheet).unwrap_or_default() != sheet.frozen())
}

/// A flat document from a file, with its view settings saying what the model freezes — untouched
/// when they already do (`doc/ods-format.md` §3.7).
fn frozen_into(xml: Vec<u8>, doc: &Document) -> Result<Vec<u8>> {
    if !frozen_differs(doc) {
        return Ok(xml);
    }
    let text = String::from_utf8(xml).map_err(|_| freeze_refused())?;
    super::settings::into_flat(&text, doc)
        .map(String::into_bytes)
        .ok_or_else(freeze_refused)
}

/// A package's `settings.xml` saying what the model freezes, to replace or add, and its manifest
/// entry when it is new; nothing when the file's already does.
fn settings_part(original: &[u8], doc: &Document) -> Result<SettingsPart> {
    if !frozen_differs(doc) {
        return Ok((Vec::new(), Vec::new()));
    }
    if let Some(own) = package::part(original, "settings.xml") {
        let own = String::from_utf8(own).map_err(|_| freeze_refused())?;
        let patched = super::settings::patch(&own, doc).ok_or_else(freeze_refused)?;
        return Ok((
            vec![("settings.xml".to_owned(), patched.into_bytes())],
            Vec::new(),
        ));
    }
    let Some(settings) = super::settings::fresh_part(doc) else {
        return Ok((Vec::new(), Vec::new()));
    };
    Ok((
        vec![("settings.xml".to_owned(), settings.into_bytes())],
        vec![SETTINGS_ENTRY.to_owned()],
    ))
}

/// The manifest's line for a `settings.xml` this writer adds.
const SETTINGS_ENTRY: &str =
    "<manifest:file-entry manifest:full-path=\"settings.xml\" manifest:media-type=\"text/xml\"/>";

/// Parts for [`envelope::repackage`] to replace, and manifest entries for the ones it adds.
type SettingsPart = (Vec<(String, Vec<u8>)>, Vec<String>);

/// Whether a save writes this cell's content from the model.
fn rewritten(sheet: &Sheet, pos: Pos) -> bool {
    sheet.origin.values.contains(&pos) || sheet.origin.links.contains(&pos)
}

/// The paragraphs of every cell that got a new value: the text it replaced, a hyperlink or bold
/// run included, is the edit, not a loss — as typing over a cell in LibreOffice replaces it.
fn overwritten(
    doc: &Document,
    source: &super::source::Source,
    charts: &HashMap<usize, super::charts::Changes>,
) -> Vec<std::ops::Range<usize>> {
    let bytes = &source.bytes;
    // A chart changed or taken away goes with the picture LibreOffice drew of it.
    let mut out: Vec<_> = (charts.iter())
        .flat_map(|(ti, changes)| {
            let charts = source.tables[*ti].charts.iter().enumerate();
            charts.filter(|(i, _)| changes.rewrites(*i))
        })
        .map(|(_, chart)| chart.frame.clone())
        .collect();
    for sheet in &doc.sheets {
        let Some(t) = sheet.origin.table.and_then(|ti| source.tables.get(ti)) else {
            continue;
        };
        // The cells of the row element last looked in: the next cell is mostly in it too.
        let mut scanned: Option<(usize, Vec<Scanned>)> = None;
        for pos in sheet.origin.values.union(&sheet.origin.links) {
            // The file's rows are in order, and a recalculation may have changed every one.
            let i = t
                .rows
                .partition_point(|e| e.first.saturating_add(e.repeat) <= pos.row);
            let Some(e) = t.rows.get(i).filter(|e| e.first <= pos.row) else {
                continue;
            };
            let cells = match &mut scanned {
                Some((row, cells)) if *row == i => cells,
                _ => &mut scanned.insert((i, scan_all_cells(bytes, e).0)).1,
            };
            let mut cells = cells.iter().map(|s| &s.cell);
            let Some(cell) = cells.find(|c| c.cols.contains(&pos.col)) else {
                continue;
            };
            let typed = sheet.origin.values.contains(pos);
            // Links changed on text that stayed are no reason to lose how it is formatted.
            out.extend(
                paragraphs(bytes, cell.range.clone())
                    .into_iter()
                    .filter(|p| typed || children_named(bytes, p.clone(), ":span").is_empty()),
            );
            // And the checkbox shape the cell held: written again with the cell, or gone with
            // a checkbox taken away (`patched_forms`).
            out.extend(children_named(bytes, cell.range.clone(), ":control"));
        }
        // A comment taken away goes whole, and one that changed with what it said. A thread of
        // replies under changed text is not what changed (`patched_annotation`).
        for pos in &sheet.origin.comments {
            let i = t
                .rows
                .partition_point(|e| e.first.saturating_add(e.repeat) <= pos.row);
            let Some(e) = t.rows.get(i).filter(|e| e.first <= pos.row) else {
                continue;
            };
            let (cells, _) = scan_all_cells(bytes, e);
            let Some(scanned) = cells.iter().find(|s| s.cell.cols.contains(&pos.col)) else {
                continue;
            };
            for note in children_named(bytes, scanned.cell.range.clone(), ":annotation") {
                if sheet.comment(*pos).is_none() {
                    out.push(note);
                    continue;
                }
                let parts = xml::children(bytes, note).into_iter();
                out.extend(parts.filter_map(|(tag, extent)| {
                    let tag = String::from_utf8_lossy(&bytes[tag]);
                    said_in_comment(qname(&tag)).then_some(extent)
                }));
            }
        }
        // The checkboxes a save takes away, or unlinks.
        if sheet.origin.checkboxes {
            for (pos, (id, was)) in &t.checkboxes {
                let is = sheet.checkbox(*pos);
                if is.is_none_or(|is| is.link.is_none() && was.link.is_some())
                    && let Some(range) = t.checkbox_elements.get(id)
                {
                    out.push(range.clone());
                }
            }
        }
    }
    out
}

/// The changes to `table:shapes`: each chart's own frame patched, written again or taken out, and
/// the new ones and those out of a cell put in.
fn patched_shapes(
    sheet: &Sheet,
    t: &super::source::Table,
    changes: &super::charts::Changes,
    bytes: &[u8],
    objects: &mut Objects,
) -> Vec<(std::ops::Range<usize>, String)> {
    use super::charts::Fate;
    let mut write = |index: usize| {
        let mut out = String::new();
        write_chart(&mut out, &sheet.charts()[index], objects);
        out
    };
    let mut patches = Vec::new();
    let mut last = String::new();
    let mut gone = 0;
    for (chart, fate) in t.charts.iter().zip(&changes.fates) {
        let frame = chart.frame.clone();
        match fate {
            Fate::Keep => {}
            Fate::Write(index) if chart.in_cell => last.push_str(&write(*index)),
            Fate::Remove if chart.in_cell => {}
            Fate::Respell(own, _) => patches.push((frame, own.clone())),
            Fate::Write(index) => {
                let ours = write(*index);
                let kept = super::charts::in_its_frame(
                    bytes,
                    frame.clone(),
                    &sheet.charts()[*index],
                    &ours,
                );
                patches.push((frame, kept.unwrap_or_else(|| ours.trim().to_owned())));
            }
            Fate::Remove => {
                gone += 1;
                patches.push((with_leading_space(bytes, frame), String::new()));
            }
        }
    }
    // An added chart goes ahead of the one it is drawn before, and at the end otherwise.
    let mut added = Vec::new();
    for (index, before) in &changes.added {
        let next = before.map(|next| &t.charts[next]).filter(|c| !c.in_cell);
        match next.filter(|_| t.shapes.is_some()) {
            Some(next) => {
                let at = with_leading_space(bytes, next.frame.clone()).start;
                added.push((at, write(*index)));
            }
            None => last.push_str(&write(*index)),
        }
    }
    let Some(shapes) = &t.shapes else {
        if !last.is_empty() {
            let at = t.start.end;
            let first = t.columns.first().map_or(at, |r| r.start);
            let ours = format!("<table:shapes>\n{last}</table:shapes>\n");
            patches.push((at..at, beside(bytes, first, &ours)));
        }
        return patches;
    };
    let children = xml::children(bytes, shapes.clone());
    let end = children.last().map_or(shapes.end, |(_, last)| last.end);
    if gone == children.len() && last.is_empty() {
        return vec![(with_leading_space(bytes, shapes.clone()), String::new())];
    }
    if !last.is_empty() {
        added.push((end, last));
    }
    patches
        .extend((added.into_iter()).map(|(at, ours)| (at..at, format!("\n{}", ours.trim_end()))));
    patches
}

/// The `text:p` children of an element, by their extents.
fn paragraphs(bytes: &[u8], element: std::ops::Range<usize>) -> Vec<std::ops::Range<usize>> {
    children_named(bytes, element, ":p")
}

/// The children of an element whose qualified name ends in `suffix` (`:p`, `:control`), by
/// their extents.
fn children_named(
    bytes: &[u8],
    element: std::ops::Range<usize>,
    suffix: &str,
) -> Vec<std::ops::Range<usize>> {
    xml::children(bytes, element)
        .into_iter()
        .filter(|(tag, _)| qname(&String::from_utf8_lossy(&bytes[tag.clone()])).ends_with(suffix))
        .map(|(_, extent)| extent)
        .collect()
}

/// An element's start tag, and the rest of the element.
pub(super) fn split_tag(bytes: &[u8], element: std::ops::Range<usize>) -> (String, String) {
    let tag_end = xml::tag_end(bytes, element.start).unwrap_or(element.end);
    let text = |range| String::from_utf8_lossy(&bytes[range]).into_owned();
    (text(element.start..tag_end), text(tag_end..element.end))
}

/// The name a start tag is spelled with, prefix and all.
pub(super) fn qname(tag: &str) -> &str {
    tag.trim_start_matches('<')
        .split([' ', '\t', '\r', '\n', '/', '>'])
        .next()
        .unwrap_or_default()
}

/// A chart's directory in a package, and the picture LibreOffice drew of it.
fn with_its_picture(part: &str) -> [String; 2] {
    [part.to_owned(), format!("ObjectReplacements/{part}")]
}

/// What is about to replace somebody's file, read back, with every sheet's name and every cell's
/// value and formula compared with the document — so a splice that kept the file's bytes where it
/// should have written the model's cannot quietly undo an edit. Styles are not compared: a cell in
/// a column with a default style reads back with it, which is the file's meaning.
fn verify(doc: &Document, content: &[u8]) -> Result<()> {
    let refuse = |why: String| -> Result<()> {
        Err(grind_core::Error::Refused(format!(
            "not saved: the file would not read back as the document ({why}) — this is a bug"
        ))
        .into())
    };
    let back = match super::read(content) {
        Ok(back) => back,
        Err(error) => return refuse(error.to_string()),
    };
    if back.sheets.len() != doc.sheets.len() {
        return refuse(format!(
            "{} sheets, not {}",
            back.sheets.len(),
            doc.sheets.len()
        ));
    }
    for (mine, theirs) in doc.sheets.iter().zip(&back.sheets) {
        if mine.name != theirs.name {
            return refuse(format!(
                "sheet {:?} came back as {:?}",
                mine.name, theirs.name
            ));
        }
        if !mine.formulas().eq(theirs.formulas()) {
            return refuse(format!("a formula in {:?}", mine.name));
        }
        let (print, back) = (mine.print(), theirs.print());
        if (&print.ranges, print.repeat_rows, print.repeat_cols)
            != (&back.ranges, back.repeat_rows, back.repeat_cols)
            || print.withheld != back.withheld
            || !print.row_breaks.is_subset(&back.row_breaks)
            || !print.col_breaks.is_subset(&back.col_breaks)
        {
            return Err(grind_core::Error::WouldLose(vec![tr!(
                "what {sheet} prints (its rows or columns are in groups the change goes across)",
                sheet = mine.name
            )])
            .into());
        }
        for (pos, links) in mine.links() {
            if links != theirs.links_at(pos) {
                let at = crate::a1::format(Some(&mine.name), pos);
                return refuse(format!("the links in {at}"));
            }
        }
        if let Some(filter) = mine.filter()
            && !filter.unread.is_empty()
            && theirs.filter().map(|filter| &filter.unread) != Some(&filter.unread)
        {
            let lost = filter.unread_said().into_iter().collect();
            return Err(grind_core::Error::WouldLose(lost).into());
        }
        if !crate::validation::same(mine.validations(), theirs.validations()) {
            return refuse(format!("what the cells of {} accept", mine.name));
        }
        if mine.checkboxes().ne(theirs.checkboxes()) {
            return refuse(format!("{}'s checkboxes", mine.name));
        }
        // Of the comments, the ones the model holds and the ones it changed: a run too long to
        // hold (`MAX_TRACK_RUN`) may come back shorter.
        let changed = mine.origin.comments.iter().copied();
        for pos in mine.comments().map(|(pos, _)| pos).chain(changed) {
            if mine.comment(pos) != theirs.comment(pos) {
                let at = crate::a1::format(Some(&mine.name), pos);
                return refuse(format!("the comment on {at}"));
            }
        }
        // Values on every row either side carries anything on — the sparse way round a sheet
        // whose one far cell would make its rectangle enormous.
        let cols = mine.used_cols().max(theirs.used_cols());
        let rows: BTreeSet<u32> = mine
            .rows_carrying()
            .into_iter()
            .chain(theirs.rows_carrying())
            .flatten()
            .collect();
        for row in rows {
            for col in 0..cols {
                let pos = Pos::new(row, col);
                if mine.get(pos) != theirs.get(pos) {
                    return refuse(crate::a1::format(Some(&mine.name), pos));
                }
            }
        }
    }
    Ok(())
}

/// Whether a body key ([`envelope::body_vocabulary`]) is this writer's to change: what it writes
/// from the model when it rewrites a row, the column declarations, a sheet's charts, the names or
/// the filters. A count of anything else going down — an annotation, rich text, a validation, a
/// row group — refuses the save.
fn owned(key: &str) -> bool {
    let name = |key| -> (&str, &str) {
        let key: &str = key;
        key.strip_prefix('{')
            .and_then(|key| key.split_once('}'))
            .unwrap_or(("", key))
    };
    let (element, attribute) = match key.split_once('@') {
        Some((element, attribute)) => (element, Some(name(attribute))),
        None => (key, None),
    };
    // LibreOffice's mirror of the value type (R4), restated on every cell it writes.
    if attribute == Some((CALCEXT, "value-type")) {
        return true;
    }
    // The attributes of an element the model reads: these, and no others.
    let only = |uri: &str, locals: &[&str]| {
        attribute.is_none_or(|(ns, local)| ns == uri && locals.contains(&local))
    };
    match name(element) {
        // A chart is the model's, all of it: its frame, its own document (inline in the flat
        // form) and that document's styles — nothing else in a spreadsheet's body is in these
        // namespaces.
        (CHART | STYLE, _)
        | (DRAW, "frame" | "object")
        | (OFFICE, "document" | "document-content" | "automatic-styles" | "body" | "chart")
        // The rest of a table's start tag is kept whatever happens to its name, and a filter the
        // model could not read is replaced only when the filter is changed.
        | (
            TABLE,
            "shapes"
            | "table"
            | "named-expression"
            | "named-range"
            | "null-date"
            | "database-range"
            | "filter"
            | "filter-condition"
            | "filter-set-item",
        )
        // LibreOffice's copy of the conditional formats the model reads — taken out, where a
        // save changes the rules, only for the kinds the `style:map`s now spell
        // (`patched_conditional_formats`).
        | (CALCEXT, "conditional-formats" | "conditional-format" | "condition") => true,
        // A merge is the model's too: an unmerge takes covered cells away, and `verify` holds
        // the read-back to the same merges as the document.
        (TABLE, "table-cell" | "covered-table-cell") => match attribute {
            Some((OFFICE, _)) => only(
                OFFICE,
                &[
                    "value-type",
                    "value",
                    "date-value",
                    "time-value",
                    "boolean-value",
                    "string-value",
                    "currency",
                ],
            ),
            _ => only(
                TABLE,
                &[
                    "number-columns-spanned",
                    "number-rows-spanned",
                    "number-matrix-columns-spanned",
                    "number-matrix-rows-spanned",
                    "formula",
                    "number-columns-repeated",
                    "style-name",
                    "content-validation-name",
                ],
            ),
        },
        (TABLE, "table-row") => only(TABLE, &["style-name", "number-rows-repeated", "visibility"]),
        (TABLE, "table-column") => only(
            TABLE,
            &[
                "style-name",
                "number-columns-repeated",
                "visibility",
                "default-cell-style-name",
            ],
        ),
        // Whether a comment stays shown. The comment itself is the file's to lose.
        (OFFICE, "annotation") => attribute == Some((OFFICE, "display")),
        (TABLE, "calculation-settings") => only(TABLE, &["null-year"]),
        (TEXT, "s") => only(TEXT, &["c"]),
        // `filter-or` is how LibreOffice saves a one-column filter.
        // Which rows and columns repeat is the model's, and `verify` holds it.
        (OFFICE, "spreadsheet")
        | (TEXT, "p" | "tab" | "line-break")
        | (
            TABLE,
            "table-header-rows"
            | "table-header-columns"
            | "named-expressions"
            | "database-ranges"
            | "filter-and"
            | "filter-or",
        ) => {
            attribute.is_none()
        }
        _ => false,
    }
}

/// The document's locale written into the default cell style the file already has, where it
/// differs (`Source::locale`): only `fo:language` and `fo:country` change. A file without one gets
/// the generated style through [`envelope::merge`].
fn patch_locale(bytes: Vec<u8>, doc: &Document, source: Option<&super::source::Source>) -> Vec<u8> {
    let Some(source) = source else { return bytes };
    if source.locale == doc.locale {
        return bytes;
    }
    let Some(range) = envelope::default_style_range(&bytes, "table-cell") else {
        return bytes;
    };
    let Some(fo) = envelope::prefix_for(&bytes, FO) else {
        return bytes;
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return bytes;
    };
    let style = &text[range.clone()];
    let language = format!("{fo}:language");
    let country = format!("{fo}:country");
    let (lang, ctry) = match &doc.locale {
        Some(locale) => (
            Some(locale.language.as_str()),
            (!locale.country.is_empty()).then_some(locale.country.as_str()),
        ),
        None => (None, None),
    };
    let changes = [(language.as_str(), lang), (country.as_str(), ctry)];
    let patched = match style.find(":text-properties") {
        Some(at) => {
            let tag_start = style[..at].rfind('<').unwrap_or(at);
            format!(
                "{}{}",
                &style[..tag_start],
                envelope::set_attributes(&style[tag_start..], &changes)
            )
        }
        // A default style with no text properties of its own: they go in before its end tag.
        None => match style.rfind("</") {
            Some(close) => {
                let prefix = envelope::prefix_for(&bytes, STYLE).unwrap_or_else(|| "style".into());
                format!(
                    "{}{}{}",
                    &style[..close],
                    envelope::set_attributes(&format!("<{prefix}:text-properties/>"), &changes),
                    &style[close..]
                )
            }
            None => return bytes,
        },
    };
    [&text[..range.start], patched.as_str(), &text[range.end..]]
        .concat()
        .into_bytes()
}

/// The `content.xml` payload — the whole document in the flat form (§7.1–7.3), and in the package
/// form also the charts' own documents beside it ([`Objects`]).
fn content(
    doc: &Document,
    form: Form,
    taken: &HashSet<String>,
    origin: Option<&super::source::Source>,
    changes: &HashMap<usize, super::charts::Changes>,
) -> (String, Vec<SubDocument>) {
    let root = match form {
        Form::Package => "office:document-content",
        // The flat form is one XML document; the projection never reaches here, because
        // `write` dispatches it before there is any XML to name a root of.
        Form::Flat | Form::Projection => "office:document",
    };

    // Written into the file it came from, the pool holds only what this save writes itself, under
    // names the file does not use.
    let plans = origin.map(|source| plan(doc, source));
    let scopes: Option<Vec<Scope>> = plans
        .as_ref()
        .map(|plans| plans.iter().map(|plan| plan.scope.clone_scope()).collect());
    let mut pool = Pool::scoped(doc, scopes.as_deref());
    pool.charts = Some(changes);
    pool.checkbox_ids = origin.map_or_else(|| "grind".to_owned(), checkbox_ids);
    if let Some(source) = origin {
        pool.avoid(&envelope::automatic_style_names(&source.bytes));
        pool.adopt_bases(&source.bytes);
        pool.adopt_table_styles(doc, source);
    }
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    // Declare only the namespaces this part actually uses (§1.4). A formula's `of:` is a prefix
    // LibreOffice resolves: undeclared, every such formula is `Err:510` (`doc/ods-format.md` §2).
    let _ = write!(
        out,
        "<{root} xmlns:office=\"{OFFICE}\" xmlns:table=\"{TABLE}\" xmlns:text=\"{TEXT}\""
    );
    if doc
        .sheets
        .iter()
        .any(|s| s.formulas().any(|(_, f)| f.starts_with("of:")))
    {
        let _ = write!(out, " xmlns:of=\"{OF}\"");
    }
    // The style namespaces only in a document that has styles (§1.4), and the cell-only ones only
    // when a cell uses one. A chart's `style:family="chart"` styles need `style:` regardless, and
    // the flat form's locale on the default cell style needs `style:` and `fo:`.
    let common = (form == Form::Flat)
        .then(|| common_styles(doc, &pool.maps.concat()))
        .flatten();
    // A chart's own document needs all of its namespaces — `doc/chart-format.md`'s embedded shape
    // — and a file this is merged into takes only the ones its new pieces spell.
    let charts = !changes.is_empty()
        || (doc.sheets.iter())
            .filter(|s| origin.is_none() || s.origin.table.is_none())
            .any(|s| !s.charts().is_empty());
    if !pool.is_empty() || charts || common.is_some() {
        let _ = write!(out, " xmlns:style=\"{STYLE}\"");
    }
    if pool.styles_cells() {
        let _ = write!(out, " xmlns:number=\"{NUMBER}\" xmlns:fo=\"{FO}\"");
    } else if common.is_some() || pool.breaks_pages() {
        let _ = write!(out, " xmlns:fo=\"{FO}\"");
    }
    if charts {
        let _ = write!(
            out,
            " xmlns:draw=\"{DRAW}\" xmlns:chart=\"{CHART}\" xmlns:svg=\"{SVG}\" xmlns:xlink=\"{XLINK}\""
        );
    }
    // A checkbox is a form control and a shape (`doc/ods-format.md` §3.5).
    if doc.sheets.iter().any(|s| s.checkboxes().next().is_some()) {
        if !charts {
            let _ = write!(out, " xmlns:draw=\"{DRAW}\" xmlns:svg=\"{SVG}\"");
        }
        let _ = write!(out, " xmlns:form=\"{FORM}\"");
    }
    if !charts && doc.sheets.iter().any(|s| s.links().next().is_some()) {
        let _ = write!(out, " xmlns:xlink=\"{XLINK}\"");
    }
    // Who wrote a comment, and when (§3.9).
    let dated = |c: &Comment| c.author.is_some() || c.date.is_some();
    if (doc.sheets.iter()).any(|s| s.comments().any(|(_, c)| dated(c))) {
        let _ = write!(out, " xmlns:dc=\"{DC}\"");
    }
    // The flat form's view settings, ahead of the styles (§1.2).
    let settings = (form == Form::Flat)
        .then(|| super::settings::fresh(doc))
        .flatten();
    if settings.is_some() {
        let _ = write!(out, " xmlns:config=\"{CONFIG}\" xmlns:ooo=\"{OOO}\"");
    }
    let _ = write!(out, " office:version=\"{VERSION}\"");
    if form == Form::Flat {
        let _ = write!(out, " office:mimetype=\"{MIMETYPE}\"");
    }
    out.push_str(">\n");
    if let Some(settings) = &settings {
        out.push_str(settings);
    }
    // `office:styles` before `office:automatic-styles`, which is the schema's order.
    if let Some(common) = &common {
        out.push_str(common);
    }
    // Before the body, which is where the schema puts it.
    if !pool.is_empty() {
        pool.write(&mut out);
    }
    out.push_str(" <office:body>\n  <office:spreadsheet>\n");
    let mut objects = Objects::new(form, taken.clone());
    if let (Some(source), Some(plans)) = (origin, &plans) {
        // The file's own content follows its own start tag, whitespace and all.
        out.pop();
        out.push_str(&origin_body(doc, source, plans, &pool, &mut objects));
        out.push('\n');
    } else {
        out.push_str(&calculation_settings(doc));
        for sheet in &doc.sheets {
            table(
                &mut out,
                sheet,
                doc.null_date,
                doc.locale.as_ref(),
                &pool,
                &mut objects,
            );
        }
        out.push_str(&named_expressions(doc));
        // §9.4, and `table-database-ranges` is `table-functions`' second member — so after
        // the names, for the same schema reason. One range per sheet: [`Sheet::filter`].
        database_ranges(&mut out, doc);
    }
    let _ = write!(out, "  </office:spreadsheet>\n </office:body>\n</{root}>\n");
    (out, objects.documents)
}

/// `table:calculation-settings` for the epoch, only when it is not the default, as LibreOffice
/// writes it; first in the body, as the schema says.
fn calculation_settings(doc: &Document) -> String {
    if doc.null_date == date::DEFAULT_NULL_DATE && doc.null_year == date::DEFAULT_NULL_YEAR {
        return String::new();
    }
    let year = if doc.null_year == date::DEFAULT_NULL_YEAR {
        String::new()
    } else {
        format!(" table:null-year=\"{}\"", doc.null_year)
    };
    format!(
        "   <table:calculation-settings{year}><table:null-date table:value-type=\"date\" \
         table:date-value=\"{}\"/></table:calculation-settings>\n",
        date::format_date(0.0, doc.null_date)
    )
}

/// §5.11, after the tables: `table-functions` is in the schema's
/// `office-spreadsheet-content-epilogue` (line 8263). LibreOffice reads either position, so only
/// `kb.rs`'s schema validation sees this. Every name is written as `table:named-expression`; the
/// reader stores a named range as its reference.
fn named_expressions(doc: &Document) -> String {
    if doc.names.is_empty() {
        return String::new();
    }
    let mut out = String::from("   <table:named-expressions>\n");
    for (name, expression) in &doc.names {
        let _ = writeln!(
            out,
            "    <table:named-expression table:name=\"{}\" table:expression=\"{}\"/>",
            esc(doc.name_spelling(name)),
            esc(expression)
        );
    }
    out.push_str("   </table:named-expressions>\n");
    out
}

// --- writing a sheet back into the table it was read from ---
//
// A regenerating save of a document read from a file is a splice over its own
// `office:spreadsheet`: an untouched table is its own bytes, a touched one its own bytes with
// patches (changed rows, columns if a width changed, charts if one did, the start tag if renamed).
// What a patch cannot carry is caught by `losses` and refused.

/// What a save does with one row element of the file.
enum RowFix {
    /// Its own bytes.
    Keep,
    /// Its own bytes, split around the changed rows it stands for — copies of itself before and
    /// after, and one patched copy per changed row.
    Patch(BTreeMap<u32, RowPatch>),
    /// Written again from the model: a run of rows the filter now splits too many ways to copy.
    Rewrite,
}

/// One changed row of a row element.
#[derive(Default, PartialEq)]
struct RowPatch {
    /// Columns whose cells were written.
    cells: Vec<u32>,
    /// Whether its height was set.
    height: bool,
    /// Its `table:visibility` when that moved — `Some(None)` for visible again.
    visibility: Option<Option<&'static str>>,
    /// Whether a merge was added to it or taken from it.
    merges: bool,
    /// Runs of blank columns past the sheet's content that a changed rule restyles, in order, each
    /// with one look: its first cell's.
    blanks: Vec<std::ops::Range<u32>>,
    /// How many more rows below are patched exactly like it.
    more: u32,
}

impl RowPatch {
    fn touches_cells(&self) -> bool {
        self.merges || !self.cells.is_empty() || !self.blanks.is_empty()
    }
}

/// What a save writes of one sheet.
struct Plan {
    /// The `source::Table` it splices into — `None` for a sheet the file did not have.
    table: Option<usize>,
    /// One per row element of that table, in order.
    rows: Vec<RowFix>,
    /// Rows past everything the file's rows covered, written from the model.
    append: Option<std::ops::Range<u32>>,
    scope: Scope,
}

impl Scope {
    fn clone_scope(&self) -> Scope {
        Scope {
            all: self.all,
            cells: self.cells.clone(),
            rows: self.rows.clone(),
            heights: self.heights.clone(),
            columns: self.columns,
            bases: self.bases.clone(),
            restyled: self.restyled.clone(),
            ruled_columns: self.ruled_columns.clone(),
        }
    }
}

/// The prefix the file binds the table namespace to — `table` in every file LibreOffice wrote.
pub(super) fn table_prefix(source: &super::source::Source) -> String {
    envelope::prefix_for(&source.bytes, TABLE).unwrap_or_else(|| "table".to_owned())
}

/// `range`, unless there is nothing in it.
fn some_of(range: std::ops::Range<u32>) -> Option<std::ops::Range<u32>> {
    (!range.is_empty()).then_some(range)
}

fn plan(doc: &Document, source: &super::source::Source) -> Vec<Plan> {
    let tp = table_prefix(source);
    doc.sheets
        .iter()
        .map(|sheet| {
            let p = &sheet.origin;
            let Some((ti, t)) = p
                .table
                .and_then(|ti| source.tables.get(ti).map(|t| (ti, t)))
            else {
                return Plan {
                    table: None,
                    rows: Vec::new(),
                    append: None,
                    scope: Scope {
                        all: true,
                        ..Default::default()
                    },
                };
            };
            let visibility = Visibility::of(sheet, doc.null_date, doc.locale.as_ref());
            let print = sheet.print();
            let mut heights = p.heights.clone();
            heights.extend(print.row_breaks.symmetric_difference(&t.breaks.0));
            let mut scope = Scope {
                columns: p.columns || print.col_breaks != t.breaks.1,
                ..Default::default()
            };
            let extent = cols_or_rows_extent(sheet, doc.null_date, doc.locale.as_ref());
            // What changed rules restyle: the cells of the content one by one, the blanks around
            // it in runs.
            let ranges: Vec<Area> = if p.rules {
                let now = sheet.rules().iter().flat_map(|rule| &rule.ranges);
                p.ruled.iter().chain(now).copied().collect()
            } else {
                Vec::new()
            };
            scope.restyled = ruled_cells(sheet, &ranges);
            let blanks = ruled_blanks(sheet, &ranges);
            let touched: BTreeSet<Pos> = p.cells.union(&scope.restyled).copied().collect();
            let mut rows = Vec::with_capacity(t.rows.len());
            let mut covered = 0u32;
            for e in &t.rows {
                let span = e.first..e.first.saturating_add(e.repeat);
                covered = covered.max(span.end);
                let tag = std::str::from_utf8(&source.bytes[e.start.clone()]).unwrap_or("");
                let mut patches: BTreeMap<u32, RowPatch> = BTreeMap::new();
                let mut scanned: Option<Vec<super::source::Cell>> = None;
                let first = Pos::new(span.start, 0);
                for pos in touched.range(first..Pos::new(span.end, 0)) {
                    patches.entry(pos.row).or_default().cells.push(pos.col);
                    let ruled = blanks
                        .iter()
                        .any(|b| b.rows.contains(&pos.row) && b.cols.contains(&pos.col));
                    if ruled {
                        scope.restyled.insert(*pos);
                    }
                    if ruled || p.looks.contains(pos) || scope.restyled.contains(pos) {
                        scope.cells.insert(*pos);
                        let cells = scanned.get_or_insert_with(|| scan_cells(&source.bytes, e).0);
                        let own = cells
                            .iter()
                            .find(|c| c.cols.contains(&pos.col))
                            .and_then(|c| xml::attribute(&c.keep, &format!("{tp}:style-name")));
                        if let Some(base) = own.or_else(|| t.column_default(pos.col)) {
                            let (base, whole) = (unescape(base), !p.looks.contains(pos));
                            if !whole || keeps_base(sheet, *pos, &base, t, &source.bytes) {
                                scope.bases.insert(*pos, (base, whole));
                            }
                        }
                    }
                }
                // Visibility: whenever the filter or a hand-hidden row may have moved it, every
                // row whose wanted value is not what this element says.
                let mut shown = BTreeMap::new();
                let said = xml::attribute(tag, &format!("{tp}:visibility"));
                // The model holds no run this long of rows hidden by hand: the file's word stands.
                let unread = said == Some("collapse") && e.repeat > crate::MAX_TRACK_RUN;
                if !unread && (p.filter || p.rows.range(span.clone()).next().is_some()) {
                    let candidates: BTreeSet<u32> = match said {
                        // Visible as written: only the rows now hidden can differ.
                        None => (visibility.manual.range(span.clone()))
                            .chain(visibility.filtered.range(span.clone()))
                            .copied()
                            .collect(),
                        // Hidden as written: every row of it may differ, which for a long run
                        // is more copies than the element is worth.
                        Some(_) if span.len() <= 10_000 => span.clone().collect(),
                        Some(_) => {
                            rows.push(RowFix::Rewrite);
                            scope.rows.extend(some_of(span.start..span.end.min(extent)));
                            continue;
                        }
                    };
                    shown.extend(
                        (candidates.into_iter())
                            .map(|row| (row, visibility.value(row)))
                            .filter(|(_, wanted)| *wanted != said),
                    );
                }
                if blanks.iter().any(|b| overlap(&b.rows, &span).is_some()) {
                    // A row changed on its own is not one of a run.
                    let alone: BTreeSet<u32> = touched
                        .range(first..Pos::new(span.end, 0))
                        .map(|pos| pos.row)
                        .chain(heights.range(span.clone()).copied())
                        .chain(p.merges.range(span.clone()).copied())
                        .chain(shown.keys().copied())
                        .collect();
                    let (cells, width) = scan_cells(&source.bytes, e);
                    for (first, more, ruled) in blank_rows(&blanks, &span, &alone, sheet) {
                        let patch = patches.entry(first).or_default();
                        patch.more = more;
                        for (cols, base) in
                            split_blanks(&ruled, &patch.cells, &cells, width, t, &tp)
                        {
                            let pos = Pos::new(first, cols.start);
                            scope.cells.insert(pos);
                            let base =
                                base.filter(|base| keeps_base(sheet, pos, base, t, &source.bytes));
                            if let Some(base) = base {
                                scope.bases.insert(pos, (base, true));
                            }
                            patch.blanks.push(cols);
                        }
                    }
                }
                for row in heights.range(span.clone()) {
                    patches.entry(*row).or_default().height = true;
                    scope.heights.insert(*row);
                }
                // A merge added or removed changes which of the row's elements are cells and which
                // covered. A covered cell past the file's row is written from the model, so the
                // pool needs every merged cell's look.
                for row in p.merges.range(span.clone()) {
                    patches.entry(*row).or_default().merges = true;
                    for (anchor, merge) in sheet.merges() {
                        let end = merge.end(anchor);
                        if (anchor.row..=end.row).contains(row) {
                            scope
                                .cells
                                .extend((anchor.col..=end.col).map(|col| Pos::new(*row, col)));
                        }
                    }
                }
                for (row, wanted) in shown {
                    patches.entry(row).or_default().visibility = Some(wanted);
                }
                // A cell past what the file's row spells is written from the model, so the
                // pool needs its look whatever touched it.
                rows.push(if patches.is_empty() {
                    RowFix::Keep
                } else {
                    RowFix::Patch(patches)
                });
            }
            let append = some_of(covered..extent);
            scope.rows.extend(append.clone());
            for (cols, style) in &t.column_defaults {
                let Some(style) = style.as_deref().filter(|style| {
                    envelope::automatic_style_range(&source.bytes, "table-cell", &unescape(style))
                        .and_then(|range| std::str::from_utf8(&source.bytes[range]).ok())
                        .is_some_and(|element| with_maps(element, "") != element)
                }) else {
                    continue;
                };
                for rows in &scope.rows {
                    let last = Pos::new(rows.end - 1, cols.end - 1);
                    let range = (Pos::new(rows.start, cols.start), last);
                    scope.ruled_columns.push((range, unescape(style)));
                }
            }
            Plan {
                table: Some(ti),
                rows,
                append,
                scope,
            }
        })
        .collect()
}

/// `bytes[range]` with `patches` (absolute ranges into `bytes`, sorted, not overlapping; an
/// empty range is an insertion) applied.
pub(super) fn apply(
    bytes: &[u8],
    range: std::ops::Range<usize>,
    mut patches: Vec<(std::ops::Range<usize>, String)>,
) -> String {
    patches.sort_by_key(|(r, _)| (r.start, r.end));
    let mut out = String::with_capacity(range.len());
    let mut at = range.start;
    for (r, text) in patches {
        if r.start < at {
            continue;
        }
        out.push_str(&String::from_utf8_lossy(&bytes[at..r.start]));
        out.push_str(&text);
        at = r.end;
    }
    out.push_str(&String::from_utf8_lossy(&bytes[at..range.end]));
    out
}

/// The range of an element together with the whitespace in front of it, for removing it
/// without leaving its line behind.
pub(super) fn with_leading_space(
    bytes: &[u8],
    range: std::ops::Range<usize>,
) -> std::ops::Range<usize> {
    let start = bytes[..range.start]
        .iter()
        .rposition(|c| !c.is_ascii_whitespace())
        .map_or(range.start, |p| p + 1);
    start..range.end
}

/// The whitespace in front of the element at `start`, back to its line's start — the file's
/// own indentation, which a new sibling written beside it borrows.
pub(super) fn indent_of(bytes: &[u8], start: usize) -> String {
    let before = &bytes[..start];
    let blank = before
        .iter()
        .rev()
        .take_while(|c| c.is_ascii_whitespace() && **c != b'\n')
        .count();
    let line = start - blank;
    if before[..line].last().is_none_or(|c| *c == b'\n') {
        String::from_utf8_lossy(&before[line..]).into_owned()
    } else {
        String::new()
    }
}

/// Text this writer produced for a block-level element, re-indented to sit after `after` in the
/// file: the writer's own leading spaces dropped, the file's indentation in their place.
fn beside(bytes: &[u8], after: usize, text: &str) -> String {
    let indent = indent_of(bytes, after);
    let mut out = String::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        out.push('\n');
        out.push_str(&indent);
        out.push_str(line.trim_start());
    }
    out
}

fn origin_body(
    doc: &Document,
    source: &super::source::Source,
    plans: &[Plan],
    pool: &Pool,
    objects: &mut Objects,
) -> String {
    let Some(inner) = source.body.clone() else {
        return String::new();
    };
    let bytes = &source.bytes;
    let mut patches: Vec<(std::ops::Range<usize>, String)> = Vec::new();

    use super::source::{Part, PartKind};

    // Tables nobody has any more.
    let kept: HashSet<usize> = plans.iter().filter_map(|plan| plan.table).collect();
    for (ti, t) in source.tables.iter().enumerate() {
        if !kept.contains(&ti) {
            patches.push((with_leading_space(bytes, t.range.clone()), String::new()));
        }
    }

    // The sheets, in the model's order: each spliced back into its table, or — a sheet the
    // file did not have — written after the one before it.
    let first_table = source.tables.first().map(|t| t.range.start);
    // In a file with no table, the first goes before the names and the filters.
    let epilogue = (source.parts.iter())
        .find(|part| {
            matches!(
                part.kind,
                PartKind::NamedExpressions | PartKind::DatabaseRanges
            )
        })
        .map(|part| part.range.start);
    // Where the first table goes with the space in front of it, a new sheet goes before both.
    let gone = (source.tables.first().filter(|_| !kept.contains(&0)))
        .map(|t| with_leading_space(bytes, t.range.clone()).start);
    let mut cursor = gone.or(first_table).or(epilogue).unwrap_or(inner.end);
    let mut cursor_is_end = gone.is_some();
    let anchor = source.tables.first().map_or(cursor, |t| t.range.start);
    // A sheet moved among the others takes the place its new position has in the file: the
    // kept tables' places, in file order, filled in the model's order.
    let mut places: Vec<usize> = kept.into_iter().collect();
    places.sort_unstable();
    let mut places = places.into_iter().map(|ti| source.tables[ti].range.clone());
    for (plan, sheet) in plans.iter().zip(&doc.sheets) {
        if let Some(ti) = plan.table {
            let t = &source.tables[ti];
            let text = patched_table(doc, sheet, t, plan, source, pool, objects);
            let text = super::repeated::wrapped(text, sheet, &table_prefix(source));
            let place = places.next().unwrap_or_else(|| t.range.clone());
            cursor = place.end;
            patches.push((place, text));
            cursor_is_end = true;
        } else {
            let mut text = String::new();
            table(
                &mut text,
                sheet,
                doc.null_date,
                doc.locale.as_ref(),
                pool,
                objects,
            );
            let placed = beside(bytes, anchor, &text);
            // After a table: a line of its own following it. Before the first: ahead of
            // it, on a line of its own, and the newline goes after.
            let placed = if cursor_is_end {
                placed
            } else {
                format!(
                    "{}\n{}",
                    placed.trim_start_matches('\n'),
                    indent_of(bytes, cursor)
                )
            };
            patches.push((cursor..cursor, placed));
        }
    }
    let tables_end = source.tables.last().map(|t| t.range.end);

    let part = |kind| source.parts.iter().find(|part| part.kind == kind);
    // The file's own block with `ours` in its place, gone when that is empty; or `ours` at `at`.
    let block = |existing: Option<&Part>, ours: String, at: usize| match existing {
        Some(existing) if ours.is_empty() => (
            with_leading_space(bytes, existing.range.clone()),
            String::new(),
        ),
        Some(existing) => (existing.range.clone(), ours.trim().to_owned()),
        None => (at..at, beside(bytes, anchor, &ours)),
    };

    // Names: the file's own, globally and per table, unless somebody changed one — then the
    // model's, all of them, in one place.
    let after_tables = tables_end.unwrap_or(inner.end);
    if doc.edits.names {
        let existing = part(PartKind::NamedExpressions);
        patches.push(block(existing, named_expressions(doc), after_tables));
    }

    // Filters: the file's own database ranges unless a filter changed.
    if doc.sheets.iter().any(|sheet| sheet.origin.filter) {
        let mut ours = String::new();
        database_ranges(&mut ours, doc);
        // After the names, wherever they are.
        let at = part(PartKind::NamedExpressions).map_or(after_tables, |p| p.range.end);
        patches.push(block(part(PartKind::DatabaseRanges), ours, at));
    } else if let Some(existing) = part(PartKind::DatabaseRanges) {
        patches.extend(database_ranges_renamed(doc, source, &existing.range));
    }

    let text = apply(bytes, inner, patches);
    text.trim_end().to_owned()
}

/// A bracketless address with one sheet's name in it changed; `None` when it does not name that
/// sheet.
fn address_renamed(address: &str, from: &str, to: &str) -> Option<String> {
    let old = crate::a1::parse_bracketed(&format!("[{address}]")).ok()?;
    let new = crate::formula::rename::rename_in_reference(&old, from, to);
    // Each end on its own: a formula leaves the second sheet out where it is the first's.
    (new != old).then(|| match &new.end {
        Some(end) => format!("{}:{end}", new.start),
        None => new.start.to_string(),
    })
}

/// The file's own `table:database-ranges` where only its sheets changed: a range on a renamed
/// sheet names it as it is called now, and one whose sheet is gone goes with it.
fn database_ranges_renamed(
    doc: &Document,
    source: &super::source::Source,
    block: &std::ops::Range<usize>,
) -> Vec<(std::ops::Range<usize>, String)> {
    let Ok(text) = std::str::from_utf8(&source.bytes[block.clone()]) else {
        return Vec::new();
    };
    let tp = table_prefix(source);
    let address = format!("{tp}:target-range-address");
    let open = format!("<{tp}:database-range ");
    let close = format!("</{tp}:database-range>");
    let mut patches = Vec::new();
    for (at, _) in text.match_indices(&open) {
        let rest = &text[at..];
        let Some(end) = xml::tag_end(rest.as_bytes(), 0) else {
            continue;
        };
        let tag = &rest[..end];
        let Some(old) = xml::attribute(tag, &address).map(unescape) else {
            continue;
        };
        for (ti, table) in source.tables.iter().enumerate() {
            let sheet = doc.sheets.iter().find(|s| s.origin.table == Some(ti));
            let now = sheet.map_or("", |s| &s.name);
            if now == table.name {
                continue;
            }
            let Some(new) = address_renamed(&old, &table.name, now) else {
                continue;
            };
            let start = block.start + at;
            if sheet.is_some() {
                let tag = envelope::set_attributes(tag, &[(&address, Some(&new))]);
                patches.push((start..start + end, tag));
            } else {
                let end = if tag.ends_with("/>") {
                    end
                } else {
                    rest.find(&close).map_or(end, |to| to + close.len())
                };
                let gone = with_leading_space(&source.bytes, start..start + end);
                patches.push((gone, String::new()));
            }
            break;
        }
    }
    patches
}

fn patched_table(
    doc: &Document,
    sheet: &Sheet,
    t: &super::source::Table,
    plan: &Plan,
    source: &super::source::Source,
    pool: &Pool,
    objects: &mut Objects,
) -> String {
    let bytes = &source.bytes;
    let tp = table_prefix(source);
    let mut patches: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let tag = std::str::from_utf8(&bytes[t.start.clone()]).unwrap_or("");

    // Renamed, hidden or shown: the start tag again, its other attributes the file's own.
    let restyled = pool.table_style(sheet);
    let printed = format!("{tp}:print-ranges");
    let said = xml::attribute(tag, &printed).map_or_default(unescape);
    let read = crate::print::addresses(&said).filter_map(crate::print::print_range);
    let reranged = !read.eq(sheet.print().ranges.iter().copied());
    let print = format!("{tp}:print");
    let withheld = sheet.print().withheld;
    let released = (xml::attribute(tag, &print) == Some("false")) != withheld;
    if xml::attribute(tag, &format!("{tp}:name")).map(unescape) != Some(sheet.name.clone())
        || restyled.is_some()
        || reranged
        || released
    {
        let qname = qname(tag);
        let keep = match restyled {
            Some(style) => format!(
                " {tp}:style-name=\"{style}\"{}",
                envelope::attributes_except(
                    tag.as_bytes(),
                    &[&format!("{tp}:name"), &format!("{tp}:style-name")]
                )
            ),
            None => t.keep.clone(),
        };
        let mut start = format!("<{qname} {tp}:name=\"{}\"{keep}>", esc(&sheet.name));
        if released {
            start = envelope::set_attributes(&start, &[(&print, withheld.then_some("false"))]);
        }
        if reranged {
            let ranges = print_ranges(sheet);
            start = envelope::set_attributes(&start, &[(&printed, ranges.as_deref())]);
        } else if t.name != sheet.name && !said.is_empty() {
            let ranges = crate::print::addresses(&said)
                .map(|one| {
                    address_renamed(one, &t.name, &sheet.name).unwrap_or_else(|| one.to_owned())
                })
                .collect::<Vec<_>>()
                .join(" ");
            start = envelope::set_attributes(&start, &[(&printed, Some(&ranges))]);
        }
        patches.push((t.start.clone(), start));
    }

    // Charts: the file's own but for what changed.
    if let Some(changes) = plan.table.and_then(|ti| pool.charts?.get(&ti)) {
        patches.extend(patched_shapes(sheet, t, changes, bytes, objects));
    }

    // Checkboxes: the file's own `office:forms`, with only what changed in it changed.
    if sheet.origin.checkboxes {
        patches.extend(patched_forms(sheet, t, bytes, &pool.checkbox_ids));
    }

    // Conditional formats: LibreOffice's own copy, without what the maps now say instead.
    if sheet.origin.rules {
        patches.extend(patched_conditional_formats(t, bytes));
    }

    // Columns: the file's own unless a width or a hidden flag changed.
    if plan.scope.columns {
        let mut ours = String::new();
        write_columns(&mut ours, sheet, pool, Some(t));
        if let (Some(first), Some(last)) = (t.columns.first(), t.columns.last()) {
            let block = beside(bytes, first.start, &ours);
            patches.push((first.start..last.end, block.trim_start().to_owned()));
        } else {
            let at = t.shapes.as_ref().map_or(t.start.end, |r| r.end);
            let next = t.rows.first().map_or(at, |r| r.range.start);
            patches.push((at..at, beside(bytes, next, &ours)));
        }
    }

    // Rows.
    let visibility = Visibility::of(sheet, doc.null_date, doc.locale.as_ref());
    for (e, fix) in t.rows.iter().zip(&plan.rows) {
        match fix {
            RowFix::Keep => {}
            RowFix::Patch(changed) => {
                let text = split_row(sheet, doc, e, changed, source, pool, &tp);
                patches.push((e.range.clone(), text));
            }
            RowFix::Rewrite => {
                let extent = cols_or_rows_extent(sheet, doc.null_date, doc.locale.as_ref());
                let span = e.first..e.first.saturating_add(e.repeat);
                let written = span.start..span.end.min(extent.max(span.start));
                let mut ours = String::new();
                write_rows(
                    &mut ours,
                    sheet,
                    written.clone(),
                    doc.null_date,
                    pool,
                    &visibility,
                );
                // What the element covered past the model's last row stays covered — empty.
                if span.end > written.end {
                    let _ = writeln!(
                        ours,
                        "    <table:table-row{}><table:table-cell/></table:table-row>",
                        count(span.end - written.end, "rows")
                    );
                }
                if ours.is_empty() {
                    ours.push_str("    <table:table-row><table:table-cell/></table:table-row>\n");
                }
                let block = beside(bytes, e.start.start, &ours);
                patches.push((e.range.clone(), block.trim_start().to_owned()));
            }
        }
    }
    // A chart taken out of a cell: a row patched around it, or written again, leaves it out.
    for (i, chart) in t.charts.iter().enumerate() {
        let row = (t.rows.iter().zip(&plan.rows))
            .find(|(e, _)| e.range.contains(&chart.frame.start))
            .filter(|(_, fix)| matches!(fix, RowFix::Keep));
        if row.is_some() && chart.in_cell && pool.takes_out(plan.table, i) {
            patches.push((chart.frame.clone(), String::new()));
        }
    }
    if let Some(range) = &plan.append {
        let mut ours = String::new();
        write_rows(
            &mut ours,
            sheet,
            range.clone(),
            doc.null_date,
            pool,
            &visibility,
        );
        let at = t
            .rows
            .last()
            .map(|r| r.range.end)
            .or(t.columns.last().map(|r| r.end))
            .unwrap_or(t.start.end);
        let like = t.rows.last().map_or(at, |r| r.range.start);
        patches.push((at..at, beside(bytes, like, &ours)));
    }

    // Sheet-local names go when the names were rewritten globally.
    if doc.edits.names
        && let Some((range, _)) = &t.names
    {
        patches.push((with_leading_space(bytes, range.clone()), String::new()));
    }

    apply(bytes, t.range.clone(), patches)
}

/// The patches to a sheet's `office:forms` when its checkboxes changed (`doc/ods-format.md` §3.5).
/// A checkbox the file has keeps its element and identifier, with only the model's attributes set
/// where they differ, and its cell keeps the `draw:control` pointing at it (`file_rest`). A
/// removed checkbox loses its element; a new one goes into the file's first `form:form`. Other
/// controls stay where they are.
fn patched_forms(
    sheet: &Sheet,
    t: &super::source::Table,
    bytes: &[u8],
    ids: &str,
) -> Vec<(std::ops::Range<usize>, String)> {
    let fresh: String = sheet
        .checkboxes()
        .filter(|(pos, _)| !t.checkboxes.contains_key(pos))
        .map(|(pos, checkbox)| checkbox_element(sheet, checkbox, &checkbox_id(ids, sheet, pos)))
        .collect();
    let mut patches = Vec::new();
    let Some(forms) = &t.forms else {
        // No forms in the file: a fresh element, first in the table as the schema has it.
        let mut ours = String::new();
        write_forms(&mut ours, sheet, ids);
        if !ours.is_empty() {
            let at = t.start.end;
            let next = t
                .shapes
                .as_ref()
                .map(|r| r.start)
                .or(t.columns.first().map(|r| r.start))
                .unwrap_or(at);
            patches.push((at..at, beside(bytes, next, &ours)));
        }
        return patches;
    };
    // The file's own, removed with a checkbox taken away, otherwise patched only where it differs
    // from the model.
    for (pos, (id, _)) in &t.checkboxes {
        let Some(range) = t.checkbox_elements.get(id) else {
            continue;
        };
        let Some(checkbox) = sheet.checkbox(*pos) else {
            patches.push((with_leading_space(bytes, range.clone()), String::new()));
            continue;
        };
        let element = String::from_utf8_lossy(&bytes[range.clone()]).into_owned();
        let tag_end = xml::tag_end(element.as_bytes(), 0).unwrap_or(element.len());
        let link = checkbox.link.as_ref().map(|l| l.address(&sheet.name));
        let state = (checkbox.link.is_none() && checkbox.checked).then_some("checked");
        let mut changes: Vec<(&str, Option<&str>)> = vec![
            ("form:linked-cell", link.as_deref()),
            ("form:label", checkbox.label.as_deref()),
        ];
        if checkbox.link.is_none() {
            changes.push(("form:current-state", state.or(Some("unchecked"))));
        }
        if let Some(name) = &checkbox.name {
            changes.push(("form:name", Some(name)));
        }
        let tag = envelope::set_attributes(&element[..tag_end], &changes);
        if tag != element[..tag_end] {
            patches.push((range.start..range.start + tag_end, tag));
        }
    }
    if fresh.is_empty() {
        return patches;
    }
    if let Some(at) = t.form_end {
        patches.push((at..at, fresh));
    } else {
        // No `form:form` with room in it: one of our own, before the forms element closes —
        // or the whole element again when the file wrote it self-closed.
        let element = &bytes[forms.clone()];
        if element.ends_with(b"/>") {
            let mut ours = String::new();
            write_forms(&mut ours, sheet, ids);
            patches.push((forms.clone(), ours.trim().to_owned()));
        } else {
            let close = element
                .iter()
                .rposition(|c| *c == b'<')
                .map_or(forms.end, |p| forms.start + p);
            patches.push((
                close..close,
                format!("<form:form form:name=\"Form\">{fresh}</form:form>"),
            ));
        }
    }
    patches
}

/// One row element of the file, split around its changed rows: copies for the untouched runs
/// (`table:number-rows-repeated` set to each run's length) and a patched copy for each changed
/// row, or for a run of them changed alike.
fn split_row(
    sheet: &Sheet,
    doc: &Document,
    e: &super::source::RowElement,
    changed: &BTreeMap<u32, RowPatch>,
    source: &super::source::Source,
    pool: &Pool,
    tp: &str,
) -> String {
    let bytes = &source.bytes;
    let tag = String::from_utf8_lossy(&bytes[e.start.clone()]).into_owned();
    let repeated = format!("{tp}:number-rows-repeated");
    let indent = indent_of(bytes, e.range.start);
    // The element as written, standing for `n` rows.
    let copy = |n: u32| {
        let count = (n > 1).then(|| n.to_string());
        let new_tag = envelope::set_attributes(&tag, &[(repeated.as_str(), count.as_deref())]);
        let mut out = new_tag;
        out.push_str(&String::from_utf8_lossy(&bytes[e.start.end..e.range.end]));
        out
    };
    // Its cells, recorded by the reader for a row that stood for itself and read out of the
    // element's own bytes otherwise.
    let (cells, width) = scan_all_cells(bytes, e);
    let span_end = e.first.saturating_add(e.repeat);

    let mut pieces: Vec<String> = Vec::new();
    let mut cursor = e.first;
    // Neighbours changed alike in nothing but height and visibility stay one element.
    let changed: Vec<(&u32, &RowPatch)> = changed.iter().collect();
    for run in changed.chunk_by(|(row, patch), (next, after)| {
        *row + 1 == **next
            && !patch.touches_cells()
            && patch == after
            && sheet.row_look(**row) == sheet.row_look(**next)
    }) {
        let (row, patch) = run[0];
        let rows = run.len() as u32 + patch.more;
        if *row > cursor {
            pieces.push(copy(row - cursor));
        }
        let patched = patched_row(
            sheet, doc, e, *row, patch, &tag, &cells, width, source, pool, tp,
        );
        let count = (rows > 1).then(|| rows.to_string());
        pieces.push(envelope::set_attributes(
            &patched,
            &[(repeated.as_str(), count.as_deref())],
        ));
        cursor = row + rows;
    }
    if cursor < span_end {
        pieces.push(copy(span_end - cursor));
    }
    pieces.join(&format!("\n{indent}"))
}

/// One row of a row element with its start tag and cells patched.
#[expect(
    clippy::too_many_arguments,
    reason = "the file's element, the change to it and the pools the writer names styles from"
)]
fn patched_row(
    sheet: &Sheet,
    doc: &Document,
    e: &super::source::RowElement,
    row: u32,
    patch: &RowPatch,
    tag: &str,
    cells: &[Scanned],
    width: u32,
    source: &super::source::Source,
    pool: &Pool,
    tp: &str,
) -> String {
    let bytes = &source.bytes;
    let repeated = format!("{tp}:number-rows-repeated");
    let mut changes: Vec<(String, Option<String>)> = vec![(repeated, None)];
    if patch.height {
        let style = pool.row_attr(sheet.row_look(row));
        changes.push((
            format!("{tp}:style-name"),
            xml::attribute(&style, "table:style-name").map(str::to_owned),
        ));
    }
    if let Some(wanted) = patch.visibility {
        changes.push((format!("{tp}:visibility"), wanted.map(str::to_owned)));
    }
    let refs: Vec<(&str, Option<&str>)> = changes
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_deref()))
        .collect();
    let new_tag = envelope::set_attributes(tag, &refs);

    // The cells: a restyled cell's own element with a new style name, a rewritten cell from the
    // model, everything else the file's bytes.
    let mut inside: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    if patch.merges {
        for scanned in cells {
            let text = remerge(sheet, doc, row, scanned, patch, bytes, pool, tp);
            inside.push((scanned.cell.range.clone(), text));
        }
    }
    // The touched columns, by the element holding them.
    let mut by_element: BTreeMap<usize, (Vec<u32>, Vec<std::ops::Range<u32>>)> = BTreeMap::new();
    if !patch.merges {
        // The row's elements follow one another up to `width`.
        let holding = |col: u32| cells.partition_point(|s| s.cell.cols.end <= col);
        for col in patch.cells.iter().filter(|col| **col < width) {
            by_element.entry(holding(*col)).or_default().0.push(*col);
        }
        for run in patch.blanks.iter().filter(|run| run.start < width) {
            let index = holding(run.start);
            by_element.entry(index).or_default().1.push(run.clone());
        }
    }
    for (index, (cols, blanks)) in by_element {
        let scanned = &cells[index];
        let element = &scanned.cell;
        // The element's own bytes where only looks changed, split around the restyled columns with
        // the pool's style name on each — whatever it holds stays, a merge's covered half
        // included — and written from the model where a value did.
        let mut text = String::new();
        let mut part = |cols_here: std::ops::Range<u32>, ruled: bool| {
            let mut element = element.clone();
            element.cols = cols_here.clone();
            if ruled {
                text += &restyle(sheet, row, &element, &[cols_here], source, pool, tp);
                return;
            }
            let cols: Vec<u32> = cols
                .iter()
                .copied()
                .filter(|col| cols_here.contains(col))
                .collect();
            if cols
                .iter()
                .all(|col| !rewritten(sheet, Pos::new(row, *col)))
            {
                let runs: Vec<_> = cols.iter().map(|col| *col..col + 1).collect();
                text += &restyle(sheet, row, &element, &runs, source, pool, tp);
                return;
            }
            // A value under a merge stays in a covered cell.
            text += &if scanned.covered {
                let covered = Scanned {
                    cell: element,
                    covered: true,
                };
                remerge(sheet, doc, row, &covered, patch, bytes, pool, tp)
            } else {
                rewrite_cells(sheet, row, &element, doc.null_date, pool, source)
            };
        };
        let mut cursor = element.cols.start;
        for run in blanks {
            part(cursor..run.start, false);
            cursor = run.end;
            part(run, true);
        }
        part(cursor..element.cols.end, false);
        inside.push((element.range.clone(), text));
    }
    // Columns past the last cell the file's row spells: an empty run up to the first of them,
    // then each from the model.
    let beyond: Vec<u32> = patch
        .cells
        .iter()
        .copied()
        .chain(
            patch
                .merges
                .then(|| {
                    sheet
                        .merges()
                        .filter(|(anchor, span)| {
                            (anchor.row..=span.end(*anchor).row).contains(&row)
                        })
                        .map(|(anchor, span)| span.end(anchor).col)
                })
                .into_iter()
                .flatten(),
        )
        .chain(patch.blanks.iter().map(|run| run.end - 1))
        .filter(|c| *c >= width)
        .collect();
    if let Some(last) = beyond.iter().max() {
        let mut ours = String::new();
        let mut col = width;
        while col <= *last {
            let pos = Pos::new(row, col);
            let look = pool.look(sheet, pos);
            let blank = patch.blanks.iter().find(|run| run.contains(&col));
            if let Some(run) = blank.filter(|_| sheet.merge_at(pos).is_none()) {
                let look = pool.look(sheet, Pos::new(row, run.start));
                let run = (col..run.end)
                    .take_while(|c| sheet.merge_at(Pos::new(row, *c)).is_none())
                    .count() as u32;
                ours += &blank_cells(run, &pool.attr(look));
                col += run;
                continue;
            }
            if !carries(sheet, pos) {
                let run = (col..=*last)
                    .take_while(|c| {
                        !carries(sheet, Pos::new(row, *c))
                            && !patch.blanks.iter().any(|run| run.contains(c))
                    })
                    .count() as u32;
                let _ = write!(ours, "<table:table-cell{}/>", count(run, "columns"));
                col += run;
                continue;
            }
            let mut one = String::new();
            let attr = match sheet.merge_at(pos) {
                Some((anchor, span)) if anchor == pos => {
                    format!("{}{}", pool.attr(look), spanned(span))
                }
                _ => pool.attr(look),
            };
            cell(
                &mut one,
                &sheet.get(pos),
                sheet.links_at(pos),
                sheet.formula(pos),
                sheet.kind(pos),
                look,
                doc.null_date,
                1,
                &format!("{attr}{}", matrix_spanned(sheet, pos)),
            );
            let one = with_drawn(one, sheet, pos, &pool.checkbox_ids);
            if sheet.covered(pos) {
                ours.push_str(&covered_element(&one));
            } else {
                ours.push_str(&one);
            }
            col += 1;
        }
        let close = bytes[e.range.clone()]
            .iter()
            .rposition(|c| *c == b'<')
            .map_or(e.range.end, |p| e.range.start + p);
        inside.push((close..close, ours));
    }
    let body = apply(bytes, e.start.end..e.range.end, inside);
    format!("{new_tag}{body}")
}

/// What one column of a row is to be, as far as merging goes.
#[derive(Clone, Copy, PartialEq)]
enum Merging {
    Plain,
    Anchor(crate::model::Span),
    Covered,
}

/// One cell element of a row a merge was added to or taken from, split into runs of alike columns
/// — plain, covered, or a merge's top-left — each a copy of the file's element under the right
/// name with its repeat and spans set. A column whose value or look was written this session is
/// its own run ([`rewrite_cells`], [`restyle`]).
#[expect(
    clippy::too_many_arguments,
    reason = "the file's element, the change to it and the pools the writer names styles from"
)]
fn remerge(
    sheet: &Sheet,
    doc: &Document,
    row: u32,
    scanned: &Scanned,
    patch: &RowPatch,
    bytes: &[u8],
    pool: &Pool,
    tp: &str,
) -> String {
    let element = &scanned.cell;
    let wanted = |col: u32| {
        let pos = Pos::new(row, col);
        match sheet.merge_at(pos) {
            Some((anchor, span)) if anchor == pos => Merging::Anchor(span),
            Some(_) => Merging::Covered,
            None => Merging::Plain,
        }
    };
    // What the element is in the file.
    let spanned_as = |suffix: &str| {
        xml::attribute_ending(&element.keep, suffix)
            .and_then(|n| n.trim().parse::<u32>().ok())
            .unwrap_or(1)
            .max(1)
    };
    let span_now = crate::model::Span {
        cols: spanned_as(":number-columns-spanned"),
        rows: spanned_as(":number-rows-spanned"),
    };
    let now = match (scanned.covered, span_now.is_single()) {
        (true, _) => Merging::Covered,
        (false, true) => Merging::Plain,
        (false, false) => Merging::Anchor(span_now),
    };
    let is_now = |m: Merging| m == now;
    let patched = &patch.cells;
    let ruled = |col: u32| patch.blanks.iter().find(|run| run.contains(&col));
    // Nothing about this element changes: its own bytes.
    if element
        .cols
        .clone()
        .all(|c| is_now(wanted(c)) && !patched.contains(&c) && ruled(c).is_none())
    {
        return String::from_utf8_lossy(&bytes[element.range.clone()]).into_owned();
    }

    let (tag, rest) = split_tag(bytes, element.range.clone());
    let qname = qname(&tag);
    let (repeated, cols_spanned, rows_spanned, styled) = (
        format!("{tp}:number-columns-repeated"),
        format!("{tp}:number-columns-spanned"),
        format!("{tp}:number-rows-spanned"),
        format!("{tp}:style-name"),
    );
    // The element as `n` columns of kind `m`, its style replaced when `style` says so.
    let copy = |n: u32, m: Merging, style: Option<Option<String>>| {
        let name = match m {
            Merging::Covered => format!("{tp}:covered-table-cell"),
            _ => format!("{tp}:table-cell"),
        };
        let (cols, rows) = match m {
            Merging::Anchor(span) => (
                (span.cols > 1).then(|| span.cols.to_string()),
                (span.rows > 1).then(|| span.rows.to_string()),
            ),
            _ => (None, None),
        };
        let count = (n > 1).then(|| n.to_string());
        let mut changes: Vec<(&str, Option<&str>)> = vec![
            (repeated.as_str(), count.as_deref()),
            (cols_spanned.as_str(), cols.as_deref()),
            (rows_spanned.as_str(), rows.as_deref()),
        ];
        if let Some(style) = &style {
            changes.push((styled.as_str(), style.as_deref()));
        }
        let renamed = format!("<{name}{}", &tag[1 + qname.len()..]);
        let body = match rest.strip_suffix(&format!("</{qname}>")) {
            Some(inner) => format!("{inner}</{name}>"),
            None => rest.clone(),
        };
        format!("{}{body}", envelope::set_attributes(&renamed, &changes))
    };

    let mut out = String::new();
    let mut col = element.cols.start;
    while col < element.cols.end {
        let m = wanted(col);
        let pos = Pos::new(row, col);
        if patched.contains(&col) {
            if rewritten(sheet, pos) {
                // Written from the model, with the element's own attributes but its spans.
                let keep = grind_core::odf::envelope::attributes_except(
                    format!("<x{}>", element.keep).as_bytes(),
                    &[
                        cols_spanned.as_str(),
                        rows_spanned.as_str(),
                        styled.as_str(),
                    ],
                );
                let look = pool.look(sheet, pos);
                let style = if pool.restyles(sheet, pos) {
                    pool.attr(look)
                } else {
                    xml::attribute(&element.keep, &styled)
                        .map_or_default(|s| format!(" table:style-name=\"{s}\""))
                };
                let spans = match m {
                    Merging::Anchor(span) => spanned(span),
                    _ => String::new(),
                };
                let mut one = String::new();
                cell(
                    &mut one,
                    &sheet.get(pos),
                    sheet.links_at(pos),
                    sheet.formula(pos),
                    sheet.kind(pos),
                    look,
                    doc.null_date,
                    1,
                    &format!("{keep}{style}{spans}{}", matrix_spanned(sheet, pos)),
                );
                let control = doc
                    .source
                    .as_deref()
                    .and_then(|source| file_rest(sheet, pos, source, pool, element.range.clone()));
                let mut one = with_rest(one, control);
                if let Some(source) = doc.source.as_deref() {
                    one = commented(sheet, pos, one, source);
                }
                match m {
                    Merging::Covered => out.push_str(&covered_element(&one)),
                    _ => out.push_str(&one),
                }
            } else {
                let one = copy(1, m, new_style(sheet, pos, pool));
                out.push_str(&match doc.source.as_deref() {
                    Some(source) => commented(sheet, pos, one, source),
                    None => one,
                });
            }
            col += 1;
            continue;
        }
        // Two merges alike and side by side are two all the same, so no top-left is repeated.
        let longest = if matches!(m, Merging::Anchor(_)) {
            1
        } else {
            element.cols.len()
        };
        let run = (col..element.cols.end)
            .take(longest)
            .take_while(|c| wanted(*c) == m && !patched.contains(c) && ruled(*c) == ruled(col))
            .count() as u32;
        let style = ruled(col).map(|run| {
            let attr = pool.attr(pool.look(sheet, Pos::new(row, run.start)));
            xml::attribute(&attr, "table:style-name").map(str::to_owned)
        });
        out.push_str(&copy(run, m, style));
        col += run;
    }
    out
}

/// The `table:style-name` a copy of a file's element takes at `pos`: the pool's, or `None` to leave
/// the element's own where only the comment changed.
fn new_style(sheet: &Sheet, pos: Pos, pool: &Pool) -> Option<Option<String>> {
    if sheet.origin.comments.contains(&pos) && !pool.restyles(sheet, pos) {
        return None;
    }
    let attr = pool.attr(pool.look(sheet, pos));
    Some(xml::attribute(&attr, "table:style-name").map(str::to_owned))
}

/// A cell element whose columns `restyled` only had their look or their comment changed: copies of the element
/// for the runs between them (`table:number-columns-repeated` set to each run's length) and a
/// copy per restyled run carrying the pool's style for its first column.
fn restyle(
    sheet: &Sheet,
    row: u32,
    element: &super::source::Cell,
    restyled: &[std::ops::Range<u32>],
    source: &super::source::Source,
    pool: &Pool,
    tp: &str,
) -> String {
    let (tag, rest) = split_tag(&source.bytes, element.range.clone());
    let repeated = format!("{tp}:number-columns-repeated");
    let styled = format!("{tp}:style-name");
    let copy = |n: u32, style: Option<Option<String>>| {
        let count = (n > 1).then(|| n.to_string());
        let mut changes: Vec<(&str, Option<&str>)> = vec![(repeated.as_str(), count.as_deref())];
        if let Some(style) = &style {
            changes.push((styled.as_str(), style.as_deref()));
        }
        format!("{}{rest}", envelope::set_attributes(&tag, &changes))
    };
    let mut out = String::new();
    let mut cursor = element.cols.start;
    let mut sorted = restyled.to_vec();
    sorted.sort_unstable_by_key(|run| run.start);
    sorted.dedup();
    for run in sorted {
        if run.start > cursor {
            out.push_str(&copy(run.start - cursor, None));
        }
        let pos = Pos::new(row, run.start);
        let one = copy(run.end - run.start, new_style(sheet, pos, pool));
        out.push_str(&commented(sheet, pos, one, source));
        cursor = run.end;
    }
    if cursor < element.cols.end {
        out.push_str(&copy(element.cols.end - cursor, None));
    }
    out
}

/// One cell element of a row, read out of its bytes: [`super::source::Cell`] plus whether it is
/// the covered half of a merge.
pub(super) struct Scanned {
    pub(super) cell: super::source::Cell,
    pub(super) covered: bool,
}

fn scan_cells(bytes: &[u8], e: &super::source::RowElement) -> (Vec<super::source::Cell>, u32) {
    let (all, width) = scan_all_cells(bytes, e);
    (
        all.into_iter()
            .filter(|s| !s.covered)
            .map(|s| s.cell)
            .collect(),
        width,
    )
}

/// The cell elements of a row element, read out of its own bytes, and how many columns they span.
pub(super) fn scan_all_cells(bytes: &[u8], e: &super::source::RowElement) -> (Vec<Scanned>, u32) {
    let mut cells = Vec::new();
    let mut col = 0u32;
    for (tag, range) in xml::children(bytes, e.range.clone()) {
        let tag = String::from_utf8_lossy(&bytes[tag]);
        let qname = qname(&tag);
        if qname.ends_with(":table-cell") || qname.ends_with(":covered-table-cell") {
            let repeat = xml::attribute_ending(&tag, ":number-columns-repeated")
                .and_then(|n| n.trim().parse::<u32>().ok())
                .unwrap_or(1)
                .max(1);
            cells.push(Scanned {
                cell: super::source::Cell {
                    range,
                    cols: col..col.saturating_add(repeat),
                    keep: super::source::kept_attributes(tag.as_bytes()),
                },
                covered: qname.ends_with(":covered-table-cell"),
            });
            col = col.saturating_add(repeat);
        }
    }
    (cells, col)
}

/// XML's five entities, undone — enough to compare an attribute the file spelled with a name.
pub(super) fn unescape(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// One cell element of the file, re-emitted from the sheet's current contents — usually one cell in
/// and one out. A repeated element with a value written into its middle comes back as three: the run
/// before, the cell, the run after. Runs are re-formed from the sheet, so clearing the value
/// collapses the run again; a formula never joins a run, since repeating it would move it. A cell
/// whose format or style was written takes the pool's style, the others the file's.
fn rewrite_cells(
    sheet: &Sheet,
    row: u32,
    at: &super::source::Cell,
    null_date: i64,
    pool: &Pool,
    source: &super::source::Source,
) -> String {
    let restyled_keep = grind_core::odf::envelope::attributes_except(
        format!("<x{}>", at.keep).as_bytes(),
        &["table:style-name"],
    );
    let mut out = String::new();
    let mut col = at.cols.start;
    while col < at.cols.end {
        let pos = Pos::new(row, col);
        let (value, formula, kind) = (sheet.get(pos), sheet.formula(pos), sheet.kind(pos));
        let restyled = pool.restyles(sheet, pos);
        let look = pool.look(sheet, pos);
        // Not even itself when it holds a formula, a checkbox or a changed comment, which stand
        // alone.
        let repeat = (col..at.cols.end)
            .take_while(|c| {
                let p = Pos::new(row, *c);
                sheet.get(p) == value
                    && sheet.formula(p).is_none()
                    && sheet.kind(p) == kind
                    && pool.restyles(sheet, p) == restyled
                    && (!restyled || pool.look(sheet, p) == look)
                    && sheet.checkbox(p).is_none()
                    && !sheet.origin.comments.contains(&p)
                    && sheet.links_at(p) == sheet.links_at(pos)
            })
            .count()
            .max(1) as u32;
        let attrs = if restyled {
            format!("{restyled_keep}{}", pool.attr(look))
        } else {
            at.keep.clone()
        };
        let mut one = String::new();
        let attrs = format!("{attrs}{}", matrix_spanned(sheet, pos));
        cell(
            &mut one,
            &value,
            sheet.links_at(pos),
            formula,
            kind,
            look,
            null_date,
            repeat,
            &attrs,
        );
        let one = with_rest(one, file_rest(sheet, pos, source, pool, at.range.clone()));
        out.push_str(&commented(sheet, pos, one, source));
        col += repeat;
    }
    out
}

/// `office:styles`, holding the document's locale and font size on the default cell style
/// (`doc/ods-format.md` §5.2). `None` when the document states neither (R3).
fn common_styles(doc: &Document, maps: &str) -> Option<String> {
    let mut inner = String::new();
    let mut defaults = String::new();
    if let Some(locale) = doc.locale.as_ref() {
        let _ = write!(defaults, " fo:language=\"{}\"", esc(&locale.language));
        if !locale.country.is_empty() {
            let _ = write!(defaults, " fo:country=\"{}\"", esc(&locale.country));
        }
    }
    if let Some(size) = doc.default_font_size.as_deref() {
        let _ = write!(defaults, " fo:font-size=\"{}\"", esc(size));
    }
    if !defaults.is_empty() {
        let _ = write!(
            inner,
            "<style:default-style style:family=\"table-cell\">\
             <style:text-properties{defaults}/></style:default-style>"
        );
    }
    // The style of each conditional-format rule `maps` applies, once by name
    // (`rule_style_name`).
    let mut declared = HashSet::new();
    for rule in doc
        .sheets
        .iter()
        .flat_map(super::super::model::Sheet::rules)
    {
        let name = rule_style_name(&rule.style);
        if maps.contains(&name) && declared.insert(name.clone()) {
            let _ = write!(
                inner,
                "<style:style style:name=\"{name}\" style:family=\"table-cell\">{}</style:style>",
                properties(&rule.style)
            );
        }
    }
    if inner.is_empty() {
        return None;
    }
    Some(format!(" <office:styles>{inner}</office:styles>\n"))
}

/// The package form's `styles.xml`: [`common_styles`] in the part `office:styles` lives in, since
/// `content.xml`'s root does not allow one. `None` when there is nothing for it to hold.
fn common_styles_part(doc: &Document, maps: &str) -> Option<String> {
    let common = common_styles(doc, maps)?;
    Some(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-styles \
         xmlns:office=\"{OFFICE}\" xmlns:style=\"{STYLE}\" xmlns:fo=\"{FO}\" \
         office:version=\"{VERSION}\">\n{common}</office:document-styles>\n"
    ))
}

/// `table:database-ranges` (§9.4): every sheet's autofilter, as a range plus one set-of-values
/// condition per filtered field, and a comparison each for [`Filter::when`](crate::Filter). `table:filter-condition` needs a `table:value` even with
/// set-items, so it gets the first, as LibreOffice writes.
fn database_ranges(out: &mut String, doc: &Document) {
    let filters: Vec<_> = doc
        .sheets
        .iter()
        .filter_map(|sheet| Some((sheet, sheet.filter()?)))
        .collect();
    if filters.is_empty() {
        return;
    }
    out.push_str("   <table:database-ranges>\n");
    for (sheet, filter) in filters {
        // `table:target-range-address` is the bracketless reference spelling, not the display form
        // (which drops the second end's dot).
        let address = crate::a1::reference(Some(&sheet.name), filter.start, filter.end)
            .to_string()
            .trim_matches(['[', ']'])
            .to_owned();
        let _ = writeln!(
            out,
            "    <table:database-range table:name=\"{}\" table:target-range-address=\"{}\" \
             table:contains-header=\"{}\" table:display-filter-buttons=\"{}\">",
            esc(&filter.name),
            esc(&address),
            filter.contains_header,
            filter.buttons
        );
        if !filter.keep.is_empty() || !filter.when.is_empty() {
            out.push_str("     <table:filter>\n      <table:filter-and>\n");
            for (field, values) in &filter.keep {
                let first = values.iter().next().map_or_default(String::as_str);
                let _ = writeln!(
                    out,
                    "       <table:filter-condition table:field-number=\"{field}\" \
                     table:operator=\"=\" table:value=\"{}\">",
                    esc(first)
                );
                for value in values {
                    let _ = writeln!(
                        out,
                        "        <table:filter-set-item table:value=\"{}\"/>",
                        esc(value)
                    );
                }
                out.push_str("       </table:filter-condition>\n");
            }
            for (field, when) in &filter.when {
                for test in when.tests() {
                    let _ = writeln!(
                        out,
                        "       <table:filter-condition table:field-number=\"{field}\" \
                         table:operator=\"{}\" table:value=\"{}\" table:data-type=\"number\"/>",
                        esc(test.op.in_odf()),
                        test.value
                    );
                }
            }
            out.push_str("      </table:filter-and>\n     </table:filter>\n");
        }
        out.push_str("    </table:database-range>\n");
    }
    out.push_str("   </table:database-ranges>\n");
}

/// The format a date cell gets when the document gives it none. LibreOffice requires a date cell
/// to have a date style and invents one from its locale otherwise (`M/D/YY`), breaking the round
/// trip; ISO reads the same in every locale (§3.4 Note 2).
static DATE_DEFAULT: LazyLock<Format> = LazyLock::new(|| numfmt::preset(Kind::Date, 0, false, ""));

/// A date that carries a time is a `DateTime` (§4.3.4) and needs a style that shows both,
/// since a format cannot look at the value it is given.
static DATETIME_DEFAULT: LazyLock<Format> = LazyLock::new(numfmt::datetime_preset);

/// The same for a time cell — a 24-hour clock, for the same reason.
static TIME_DEFAULT: LazyLock<Format> = LazyLock::new(|| numfmt::preset(Kind::Time, 0, false, ""));

/// A time no clock shows — past a day, or below zero — in [`numfmt::general`]'s spelling.
static DURATION_DEFAULT: LazyLock<Format> = LazyLock::new(|| Format {
    elapsed: true,
    ..TIME_DEFAULT.clone()
});

/// The format a cell is actually written with: its own, or the default its value type
/// demands.
fn effective(sheet: &Sheet, pos: Pos) -> Option<&Format> {
    if let Some(format) = sheet.format(pos) {
        return Some(format);
    }
    match sheet.kind(pos) {
        Some(NumberKind::Date) => match sheet.get(pos) {
            CellValue::Number(n) if n.fract() != 0.0 => Some(&DATETIME_DEFAULT),
            _ => Some(&DATE_DEFAULT),
        },
        Some(NumberKind::Time) => match sheet.get(pos) {
            CellValue::Number(n) if !(0.0..1.0).contains(&n) => Some(&DURATION_DEFAULT),
            _ => Some(&TIME_DEFAULT),
        },
        None => None,
    }
}

/// The style a restyled cell had.
enum Base {
    /// One of `office:styles`: the new style's parent.
    Named,
    /// An automatic style: the new style is patched from its element, where that can be read as
    /// this writer spells one.
    Automatic(Option<String>),
}

/// How one cell is written — pooled as one `style:style` (§5.3); a cell with nothing gets no
/// `table:style-name`:
///
/// * its number format and its styling;
/// * its base, an index into [`Pool::bases`]: the style a restyled cell had in the file, which the
///   new one is built from (`envelope::patch_style`) so its unread properties survive — part of
///   the identity for that reason;
/// * its conditional-format maps, an index into [`Pool::maps`] (`crate::rule`).
type Look<'a> = (
    Option<&'a Format>,
    Option<&'a CellStyle>,
    Option<usize>,
    Option<usize>,
);

/// Every distinct format and look in the document, in first-seen order: format *i* is the
/// `number:*-style` `N{i}`, look *i* the `table-cell` `style:style` `ce{i}` that points at one.
struct Pool<'a> {
    formats: Vec<&'a Format>,
    index: HashMap<&'a Format, usize>,
    looks: Vec<Look<'a>>,
    look_index: HashMap<Look<'a>, usize>,
    /// The distinct column widths and row heights (§5.4), pooled the same way as `co{i}`/`ro{i}`.
    cols: Vec<TrackLook<'a>>,
    col_index: HashMap<TrackLook<'a>, usize>,
    rows: Vec<TrackLook<'a>>,
    row_index: HashMap<TrackLook<'a>, usize>,
    /// The style names restyled cells had in the file (`Scope::bases`), each once, and by sheet
    /// name and position which of them a cell had. `true` for a cell only a rule restyled, which
    /// keeps all of its old style but the conditions.
    bases: Vec<(String, bool)>,
    based: HashMap<&'a str, HashMap<Pos, usize>>,
    /// What each of `bases` is in the file.
    base_elements: Vec<Base>,
    /// The cells a changed rule restyles, by sheet name.
    restyled: HashMap<&'a str, &'a BTreeSet<Pos>>,
    /// [`Scope::ruled_columns`] by sheet name, each style as an index into `bases`.
    ruled_columns: HashMap<&'a str, Vec<(Area, usize)>>,
    /// Every distinct list of conditional-format `style:map`s a cell style carries, as the XML
    /// it is written as, and by sheet name and the indices of the rules covering a cell which
    /// one that cell's style carries.
    maps: Vec<String>,
    map_index: HashMap<&'a str, HashMap<Vec<usize>, usize>>,
    /// Whether a sheet this save writes whole is hidden, and so needs the one `table` style
    /// that says so.
    hidden_table: bool,
    /// For each sheet spliced into its own table and hidden or shown since, by name: the style its
    /// table names now and that style's element — the file's own with `table:display` changed.
    table_styles: Vec<(&'a str, String, String)>,
    /// Where each family's numbering starts (`ce`, `co`, `ro`, `N`, `ta`), so a pool written into
    /// a file that declares `ce1`…`ce9` starts at `ce10`.
    offsets: [usize; 5],
    /// What the identifier of every checkbox this save adds starts with ([`checkbox_ids`]).
    checkbox_ids: String,
    /// What this save does to the charts of the file's tables ([`super::charts::changes`]).
    charts: Option<&'a HashMap<usize, super::charts::Changes>>,
}

/// What a regenerating save writes of one sheet, when it is spliced back into the file's own
/// table rather than written whole — the only cells and tracks the pool needs styles for.
#[derive(Default)]
struct Scope {
    /// The whole sheet: a sheet the file did not have.
    all: bool,
    /// Cells whose look this save writes.
    cells: BTreeSet<Pos>,
    /// Rows this save writes whole.
    rows: Vec<std::ops::Range<u32>>,
    /// Rows whose height this save writes on a start tag of the file's.
    heights: BTreeSet<u32>,
    /// Whether this save writes the column declarations.
    columns: bool,
    /// The style each restyled cell had in the file — its own `table:style-name`, or its
    /// column's default — which its new style is built from.
    /// `true` where only a rule restyled it.
    bases: HashMap<Pos, (String, bool)>,
    /// The cells a changed rule restyles.
    restyled: BTreeSet<Pos>,
    /// Among the rows this save writes whole, the columns whose default style in the file carries
    /// conditions, and that style: a cell written there says which of them it has.
    ruled_columns: Vec<(Area, String)>,
}

impl<'a> Pool<'a> {
    /// The pool for exactly what a save writes: everything (`None`), or per sheet what
    /// [`Scope`] says.
    fn scoped(doc: &'a Document, scopes: Option<&'a [Scope]>) -> Self {
        let mut pool = Pool {
            formats: Vec::new(),
            index: HashMap::new(),
            looks: Vec::new(),
            look_index: HashMap::new(),
            cols: Vec::new(),
            col_index: HashMap::new(),
            rows: Vec::new(),
            row_index: HashMap::new(),
            bases: Vec::new(),
            based: HashMap::new(),
            base_elements: Vec::new(),
            restyled: HashMap::new(),
            ruled_columns: HashMap::new(),
            maps: Vec::new(),
            map_index: HashMap::new(),
            hidden_table: false,
            table_styles: Vec::new(),
            offsets: [0; 5],
            checkbox_ids: String::new(),
            charts: None,
        };
        for (i, sheet) in doc.sheets.iter().enumerate() {
            let scope = scopes.and_then(|scopes| scopes.get(i));
            // A sheet spliced into its own table keeps the file's table style.
            pool.hidden_table |=
                sheet.hidden() && (scopes.is_none() || sheet.origin.table.is_none());
            let all = scope.is_none_or(|scope| scope.all);
            let row_written = |row: u32| {
                all || scope.is_some_and(|scope| {
                    scope.heights.contains(&row) || scope.rows.iter().any(|r| r.contains(&row))
                })
            };
            let cell_written = |pos: Pos| {
                all || scope.is_some_and(|scope| {
                    scope.cells.contains(&pos) || scope.rows.iter().any(|r| r.contains(&pos.row))
                })
            };
            // `entry` rather than `insert`, which would overwrite the index of a size
            // already pooled and point its first tracks at a later style.
            if all || scope.is_some_and(|scope| scope.columns) {
                for look in 0..sized_cols(sheet) {
                    let Some(look) = sheet.col_look(look) else {
                        continue;
                    };
                    let next = pool.cols.len();
                    if *pool.col_index.entry(look).or_insert(next) == next {
                        pool.cols.push(look);
                    }
                }
            }
            let sized: BTreeSet<u32> = (sheet.row_heights().map(|(row, _)| row))
                .chain(sheet.print().row_breaks.iter().copied())
                .collect();
            for look in (sized.into_iter())
                .filter(|row| row_written(*row))
                .filter_map(|row| sheet.row_look(row))
            {
                let next = pool.rows.len();
                if *pool.row_index.entry(look).or_insert(next) == next {
                    pool.rows.push(look);
                }
            }
            if let Some(scope) = scope {
                pool.restyled.insert(sheet.name.as_str(), &scope.restyled);
                for (range, style) in &scope.ruled_columns {
                    let at = pool.base(&(style.clone(), true));
                    let columns = pool.ruled_columns.entry(sheet.name.as_str()).or_default();
                    columns.push((*range, at));
                }
                for (pos, base) in &scope.bases {
                    let at = pool.base(base);
                    pool.based
                        .entry(sheet.name.as_str())
                        .or_default()
                        .insert(*pos, at);
                }
            }
            // Every cell a rule is written on, with the maps its style will carry: a run of blanks
            // by its first cell.
            let ranges = pool.ranges(sheet);
            let mut ruled = ruled_cells(sheet, &ranges);
            for blank in ruled_blanks(sheet, &ranges) {
                let whole = std::iter::once(0..u32::MAX).filter(|_| all);
                let some = scope.iter().flat_map(|scope| scope.rows.iter().cloned());
                for rows in whole.chain(some).filter_map(|r| overlap(&r, &blank.rows)) {
                    ruled.insert(Pos::new(rows.start, blank.cols.start));
                }
            }
            ruled.extend(scope.iter().flat_map(|scope| &scope.cells).copied());
            for pos in &ruled {
                if !cell_written(*pos) {
                    continue;
                }
                let covering = covering(sheet, *pos);
                if covering.is_empty() {
                    continue;
                }
                let sets = pool.map_index.entry(sheet.name.as_str()).or_default();
                if !sets.contains_key(&covering) {
                    sets.insert(covering.clone(), pool.maps.len());
                    pool.maps.push(map_elements(sheet, &covering));
                }
            }
            let formatted = sheet.formats().map(|(pos, _)| pos);
            let dated = sheet.kinds().map(|(pos, _)| pos);
            let styled = sheet.styles().map(|(pos, _)| pos);
            for pos in formatted.chain(dated).chain(styled).chain(ruled) {
                if !cell_written(pos) {
                    continue;
                }
                let look = pool.look(sheet, pos);
                if let Some(format) = look.0 {
                    pool.add(format);
                }
                // Nothing left to say, unless it is that a rule is gone.
                if look.1.is_none()
                    && look.0.is_none()
                    && look.3.is_none()
                    && !look.2.is_some_and(|base| pool.bases[base].1)
                {
                    continue;
                }
                if !pool.look_index.contains_key(&look) {
                    pool.look_index.insert(look, pool.looks.len());
                    pool.looks.push(look);
                }
            }
        }
        pool
    }

    /// The place of a style name in `bases`.
    fn base(&mut self, base: &(String, bool)) -> usize {
        if let Some(at) = self.bases.iter().position(|b| b == base) {
            return at;
        }
        self.bases.push(base.clone());
        self.bases.len() - 1
    }

    /// The ranges whose cells this save writes one by one or in runs for the conditions they have
    /// or must not get: the rules', and [`Scope::ruled_columns`].
    fn ranges(&self, sheet: &Sheet) -> Vec<Area> {
        let columns = self.ruled_columns.get(sheet.name.as_str());
        let columns = columns.into_iter().flatten().map(|(range, _)| *range);
        rule_ranges(sheet).into_iter().chain(columns).collect()
    }

    /// How the cell at `pos` is written: its format, its styling, and the style it had in the
    /// file when this save restyled it.
    fn look(&self, sheet: &'a Sheet, pos: Pos) -> Look<'a> {
        let base = self
            .based
            .get(sheet.name.as_str())
            .and_then(|cells| cells.get(&pos))
            .copied()
            .or_else(|| {
                let columns = self.ruled_columns.get(sheet.name.as_str())?;
                let bare = effective(sheet, pos).is_none() && sheet.style(pos).is_none();
                columns
                    .iter()
                    .find(|((start, end), _)| {
                        bare && (start.row..=end.row).contains(&pos.row)
                            && (start.col..=end.col).contains(&pos.col)
                    })
                    .map(|(_, base)| *base)
            });
        let maps = if sheet.rules().is_empty() {
            None
        } else {
            self.map_index
                .get(sheet.name.as_str())
                .and_then(|sets| sets.get(&covering(sheet, pos)))
                .copied()
        };
        (effective(sheet, pos), sheet.style(pos), base, maps)
    }

    /// A table style for each sheet of `doc` hidden or shown since it was read from `source`:
    /// its old style with `table:display` set, under a name past every one the file uses.
    fn adopt_table_styles(&mut self, doc: &'a Document, source: &super::source::Source) {
        for sheet in &doc.sheets {
            let Some(t) = sheet
                .origin
                .table
                .filter(|_| sheet.origin.table_style)
                .and_then(|ti| source.tables.get(ti))
            else {
                continue;
            };
            let tag = source.bytes.get(t.start.clone()).unwrap_or_default();
            let tag = std::str::from_utf8(tag).unwrap_or_default();
            let name = format!("ta{}", self.offsets[4] + 1 + self.table_styles.len());
            let display = if sheet.hidden() { "false" } else { "true" };
            let element = xml::attribute(tag, &format!("{}:style-name", table_prefix(source)))
                .and_then(|old| {
                    envelope::automatic_style_range(&source.bytes, "table", &unescape(old))
                })
                .and_then(|range| std::str::from_utf8(&source.bytes[range]).ok())
                .and_then(|element| {
                    let spelling = [(STYLE, "style"), (TABLE, "table")];
                    envelope::respelled(&source.bytes, element, &spelling)
                })
                .and_then(|element| {
                    envelope::patch_style(
                        &element,
                        &[("style:name", Some(name.as_str()))],
                        &[(
                            "style:table-properties",
                            vec![("table:display".to_owned(), Some(display.to_owned()))],
                        )],
                        &["style:table-properties"],
                    )
                })
                .unwrap_or_else(|| {
                    format!(
                        "<style:style style:name=\"{name}\" style:family=\"table\">\
                         <style:table-properties table:display=\"{display}\"/></style:style>"
                    )
                });
            self.table_styles.push((sheet.name.as_str(), name, element));
        }
    }

    /// The style a spliced sheet's table names after being hidden or shown, if it was.
    fn table_style(&self, sheet: &Sheet) -> Option<&str> {
        self.table_styles
            .iter()
            .find(|(name, _, _)| *name == sheet.name)
            .map(|(_, style, _)| style.as_str())
    }

    /// Whether this save gives the cell at `pos` a style other than the file's.
    fn restyles(&self, sheet: &Sheet, pos: Pos) -> bool {
        sheet.origin.looks.contains(&pos)
            || self
                .restyled
                .get(sheet.name.as_str())
                .is_some_and(|cells| cells.contains(&pos))
    }

    /// Whether the chart `index` of the file's `table` leaves its place in a cell.
    fn takes_out(&self, table: Option<usize>, index: usize) -> bool {
        let changes = table.and_then(|table| self.charts?.get(&table));
        changes.is_some_and(|changes| changes.rewrites(index))
    }

    /// Read each base's element out of the file this document came from.
    fn adopt_bases(&mut self, source: &[u8]) {
        self.base_elements = self
            .bases
            .iter()
            .map(
                |(base, _)| match envelope::automatic_style_range(source, "table-cell", base) {
                    None => Base::Named,
                    Some(range) => Base::Automatic(
                        // The patch spells `style:` and `fo:`, whatever the file calls them.
                        (std::str::from_utf8(&source[range]).ok()).and_then(|element| {
                            envelope::respelled(source, element, &[(STYLE, "style"), (FO, "fo")])
                        }),
                    ),
                },
            )
            .collect();
    }

    /// Pool a format, and the target of every `style:map` it carries — a branch is a style
    /// in its own right in the file, referenced by name from the map (§5.1).
    fn add(&mut self, format: &'a Format) {
        // `insert` would *overwrite* the index of a format already pooled, quietly pointing
        // its first cells at a later style.
        if self.index.contains_key(format) {
            return;
        }
        self.index.insert(format, self.formats.len());
        self.formats.push(format);
        for map in &format.maps {
            self.add(&map.format);
        }
    }

    /// Start every family's numbering past the names `reserved` already uses.
    fn avoid(&mut self, reserved: &HashSet<String>) {
        for (slot, prefix) in ["ce", "co", "ro", "N", "ta"].iter().enumerate() {
            self.offsets[slot] = reserved
                .iter()
                .filter_map(|name| name.strip_prefix(prefix)?.parse::<usize>().ok())
                .map(|n| n + 1)
                .max()
                .unwrap_or(0);
        }
    }

    fn ce(&self, i: usize) -> String {
        format!("ce{}", i + self.offsets[0])
    }

    fn co(&self, i: usize) -> String {
        format!("co{}", i + self.offsets[1])
    }

    fn ta(&self) -> String {
        format!("ta{}", self.offsets[4])
    }

    fn ro(&self, i: usize) -> String {
        format!("ro{}", i + self.offsets[2])
    }

    fn n(&self, i: usize) -> String {
        format!("N{}", i + self.offsets[3])
    }

    /// ` table:style-name="ce3"`, or nothing when the cell has neither format nor styling.
    fn attr(&self, look: Look) -> String {
        match self.look_index.get(&look) {
            Some(i) => format!(" table:style-name=\"{}\"", self.ce(*i)),
            None => String::new(),
        }
    }

    /// ` table:style-name="co3"` for a [`Sheet::col_look`], or nothing for a default one.
    fn col_attr(&self, look: Option<TrackLook>) -> String {
        match look.and_then(|look| self.col_index.get(&look)) {
            Some(i) => format!(" table:style-name=\"{}\"", self.co(*i)),
            None => String::new(),
        }
    }

    /// The row twin of [`Pool::col_attr`], for a [`Sheet::row_look`].
    fn row_attr(&self, look: Option<TrackLook>) -> String {
        match look.and_then(|look| self.row_index.get(&look)) {
            Some(i) => format!(" table:style-name=\"{}\"", self.ro(*i)),
            None => String::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.formats.is_empty()
            && self.looks.is_empty()
            && self.cols.is_empty()
            && self.rows.is_empty()
            && !self.hidden_table
            && self.table_styles.is_empty()
    }

    /// Whether a page break needs `fo:`.
    fn breaks_pages(&self) -> bool {
        (self.cols.iter().chain(&self.rows)).any(|look| look.breaks)
    }

    /// Whether anything here spells a *cell*, which is what needs `number:` and `fo:`. A
    /// document whose only styles are track sizes uses neither (§1.4).
    fn styles_cells(&self) -> bool {
        !self.formats.is_empty() || !self.looks.is_empty()
    }

    /// `office:automatic-styles`: each format once, and one cell style per format to point
    /// at it — the indirection is mandatory, there is no way to put a format on a cell
    /// directly (§5.3).
    fn write(&self, out: &mut String) {
        out.push_str(" <office:automatic-styles>\n");
        for (i, format) in self.formats.iter().enumerate() {
            let _ = writeln!(out, "  {}", data_style(format, i, self));
        }
        for (i, (format, style, base, maps)) in self.looks.iter().enumerate() {
            let data_name = format.and_then(|f| self.index.get(f)).map(|n| self.n(*n));
            let maps = maps
                .and_then(|m| self.maps.get(m))
                .map_or("", String::as_str);
            // A restyled cell's style is its old one renamed, with only what the model owns
            // rewritten, so a rotation, a protection flag, a parent or an unread `style:map`
            // survives.
            if let Some(base) = base {
                let name = self.ce(i);
                let patched = self
                    .base_elements
                    .get(*base)
                    .and_then(|base| match base {
                        Base::Automatic(element) => element.as_deref(),
                        Base::Named => None,
                    })
                    .and_then(|element| {
                        let renamed = ("style:name", Some(name.as_str()));
                        if self.bases[*base].1 {
                            return envelope::patch_style(
                                element,
                                &[renamed],
                                &[],
                                &PROPERTY_ORDER,
                            );
                        }
                        envelope::patch_style(
                            element,
                            &[renamed, ("style:data-style-name", data_name.as_deref())],
                            &owned_properties(*style),
                            &PROPERTY_ORDER,
                        )
                    });
                if let Some(patched) = patched {
                    let _ = writeln!(out, "  {}", with_maps(&patched, maps));
                    continue;
                }
            }
            let data = match &data_name {
                Some(n) => format!(" style:data-style-name=\"{n}\""),
                None => String::new(),
            };
            // A cell that pointed at a *named* style keeps it as the new style's parent, as
            // LibreOffice writes one. An automatic style is never a parent (ODF 1.4 part 3,
            // `style:parent-style-name`).
            let parent =
                match base.filter(|b| matches!(self.base_elements.get(*b), Some(Base::Named))) {
                    Some(b) => format!(" style:parent-style-name=\"{}\"", esc(&self.bases[b].0)),
                    None => String::new(),
                };
            let _ = write!(
                out,
                "  <style:style style:name=\"{}\" style:family=\"table-cell\"{parent}{data}",
                self.ce(i)
            );
            match (style, maps) {
                (None, "") => out.push_str("/>\n"),
                (style, maps) => {
                    let props = style.map_or_default(properties);
                    let _ = writeln!(out, ">{props}{maps}</style:style>");
                }
            }
        }
        // §5.4. `style:use-optimal-column-width` is not written: the size was chosen, not derived
        // from text.
        let mut track = |name: String, element: &str, size: &str, look: &TrackLook| {
            let size = (look.size).map_or_default(|s| format!(" style:{size}=\"{}\"", esc(s)));
            let breaks = look.breaks.then_some(" fo:break-before=\"page\"");
            let measured = look
                .measured
                .then_some(" style:use-optimal-row-height=\"true\"");
            let _ = writeln!(
                out,
                "  <style:style style:name=\"{name}\" style:family=\"table-{element}\">\
                 <style:table-{element}-properties{size}{}{}/></style:style>",
                breaks.unwrap_or_default(),
                measured.unwrap_or_default(),
            );
        };
        for (i, look) in self.cols.iter().enumerate() {
            track(self.co(i), "column", "column-width", look);
        }
        for (i, look) in self.rows.iter().enumerate() {
            track(self.ro(i), "row", "row-height", look);
        }
        for (_, _, element) in &self.table_styles {
            let _ = writeln!(out, "  {element}");
        }
        if self.hidden_table {
            let _ = writeln!(
                out,
                "  <style:style style:name=\"{}\" style:family=\"table\">\
                 <style:table-properties table:display=\"false\"/></style:style>",
                self.ta()
            );
        }
        out.push_str(" </office:automatic-styles>\n");
    }
}

/// The property elements of a cell style in the schema's order — where a patch puts one the old
/// style did not have.
const PROPERTY_ORDER: [&str; 3] = [
    "style:table-cell-properties",
    "style:paragraph-properties",
    "style:text-properties",
];

/// Every attribute [`properties`] writes, set to `style`'s value or removed — exactly what a
/// restyle may change. Must name every attribute `properties` does, or a cleared property would
/// survive on the old style.
fn owned_properties(style: Option<&CellStyle>) -> Vec<envelope::PropertyPatch<'static>> {
    let value = |v: Option<&Option<String>>| v.and_then(std::clone::Clone::clone);
    let s = style;
    let mut cell = vec![
        (
            "fo:background-color".to_owned(),
            value(s.map(|s| &s.background)),
        ),
        (
            "style:vertical-align".to_owned(),
            value(s.map(|s| &s.vertical_align)),
        ),
        ("fo:wrap-option".to_owned(), value(s.map(|s| &s.wrap))),
        (
            "style:rotation-angle".to_owned(),
            value(s.map(|s| &s.rotation)),
        ),
    ];
    if let Some(border) = s.and_then(|s| s.uniform_border()) {
        cell.push(("fo:border".to_owned(), Some(border.to_owned())));
        for edge in EDGES {
            cell.push((format!("fo:border-{edge}"), None));
        }
    } else {
        cell.push(("fo:border".to_owned(), None));
        for (i, edge) in EDGES.iter().enumerate() {
            cell.push((format!("fo:border-{edge}"), value(s.map(|s| &s.borders[i]))));
        }
    }
    vec![
        ("style:table-cell-properties", cell),
        (
            "style:paragraph-properties",
            vec![
                ("fo:text-align".to_owned(), value(s.map(|s| &s.align))),
                ("fo:margin-left".to_owned(), value(s.map(|s| &s.indent))),
            ],
        ),
        (
            "style:text-properties",
            vec![
                (
                    "fo:font-weight".to_owned(),
                    value(s.map(|s| &s.font_weight)),
                ),
                ("fo:font-style".to_owned(), value(s.map(|s| &s.font_style))),
                ("fo:font-size".to_owned(), value(s.map(|s| &s.font_size))),
                ("fo:color".to_owned(), value(s.map(|s| &s.color))),
                (
                    "style:text-underline-style".to_owned(),
                    value(s.map(|s| &s.underline)),
                ),
                (
                    "style:text-line-through-style".to_owned(),
                    value(s.map(|s| &s.line_through)),
                ),
            ],
        ),
    ]
}

/// The property children of a cell style (§5.1), in schema order, every value as it came in.
fn properties(style: &CellStyle) -> String {
    let mut out = String::new();
    let attr = |out: &mut String, name: &str, value: &Option<String>| {
        if let Some(value) = value {
            let _ = write!(out, " {name}=\"{}\"", esc(value));
        }
    };

    let mut cell = String::new();
    attr(&mut cell, "fo:background-color", &style.background);
    attr(&mut cell, "style:vertical-align", &style.vertical_align);
    attr(&mut cell, "fo:wrap-option", &style.wrap);
    attr(&mut cell, "style:rotation-angle", &style.rotation);
    // The shorthand when every edge agrees, four attributes when they do not — the two
    // spell the same style, and emitting both would be a document contradicting itself.
    match style.uniform_border() {
        Some(border) => {
            let _ = write!(cell, " fo:border=\"{}\"", esc(border));
        }
        None => {
            for (i, edge) in EDGES.iter().enumerate() {
                attr(&mut cell, &format!("fo:border-{edge}"), &style.borders[i]);
            }
        }
    }
    if !cell.is_empty() {
        let _ = write!(out, "<style:table-cell-properties{cell}/>");
    }

    let mut paragraph = String::new();
    attr(&mut paragraph, "fo:text-align", &style.align);
    attr(&mut paragraph, "fo:margin-left", &style.indent);
    if !paragraph.is_empty() {
        let _ = write!(out, "<style:paragraph-properties{paragraph}/>");
    }

    let mut text = String::new();
    attr(&mut text, "fo:font-weight", &style.font_weight);
    attr(&mut text, "fo:font-style", &style.font_style);
    attr(&mut text, "fo:font-size", &style.font_size);
    attr(&mut text, "fo:color", &style.color);
    attr(&mut text, "style:text-underline-style", &style.underline);
    attr(
        &mut text,
        "style:text-line-through-style",
        &style.line_through,
    );
    if !text.is_empty() {
        let _ = write!(out, "<style:text-properties{text}/>");
    }
    out
}

/// One `number:*-style` (§5.2) — the exact inverse of what `read`'s `NumberStyle` builds.
fn data_style(format: &Format, i: usize, pool: &Pool) -> String {
    let element = match format.kind {
        Kind::Number => "number:number-style",
        Kind::Percentage => "number:percentage-style",
        Kind::Currency => "number:currency-style",
        Kind::Date => "number:date-style",
        Kind::Time => "number:time-style",
        Kind::Boolean => "number:boolean-style",
        Kind::Text => "number:text-style",
    };
    let locale = match &format.locale {
        Some(locale) if locale.country.is_empty() => {
            format!(" number:language=\"{}\"", esc(&locale.language))
        }
        Some(locale) => format!(
            " number:language=\"{}\" number:country=\"{}\"",
            esc(&locale.language),
            esc(&locale.country)
        ),
        None => String::new(),
    };
    let counts = if format.elapsed && format.kind == Kind::Time {
        " number:truncate-on-overflow=\"false\""
    } else {
        ""
    };
    let mut out = format!("<{element} style:name=\"{}\"{locale}{counts}>", pool.n(i));
    // A red negative's red: first, where the schema puts a data style's text properties, and
    // where LibreOffice writes it (`doc/ods-format.md` §5.2).
    if let Some(color) = &format.color {
        let _ = write!(out, "<style:text-properties fo:color=\"{}\"/>", esc(color));
    }
    for part in &format.parts {
        // `number:style="long"` is the spec's spelling of "padded"; short is the default and
        // is written by omission, which is what LibreOffice does too.
        let long = |long: &bool| if *long { " number:style=\"long\"" } else { "" };
        match part {
            Part::Text(text) => {
                let _ = write!(out, "<number:text>{}</number:text>", esc(text));
            }
            Part::Currency(symbol) => {
                let _ = write!(
                    out,
                    "<number:currency-symbol>{}</number:currency-symbol>",
                    esc(symbol)
                );
            }
            Part::Number {
                decimals,
                min_decimals,
                min_int,
                grouping,
                embedded,
                display_factor,
            } => {
                let _ = write!(
                    out,
                    "<number:number number:decimal-places=\"{decimals}\" \
                     number:min-decimal-places=\"{min_decimals}\" \
                     number:min-integer-digits=\"{min_int}\"{}",
                    if *grouping {
                        " number:grouping=\"true\""
                    } else {
                        ""
                    }
                );
                if let Some(factor) = display_factor {
                    let _ = write!(out, " number:display-factor=\"{factor}\"");
                }
                if embedded.is_empty() {
                    out.push_str("/>");
                } else {
                    out.push('>');
                    for e in embedded {
                        let _ = write!(
                            out,
                            "<number:embedded-text number:position=\"{}\">{}</number:embedded-text>",
                            e.position,
                            esc(&e.text)
                        );
                    }
                    out.push_str("</number:number>");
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
                let _ = write!(
                    out,
                    "<number:scientific-number number:decimal-places=\"{decimals}\" \
                     number:min-decimal-places=\"{min_decimals}\" \
                     number:min-integer-digits=\"{min_int}\" \
                     number:min-exponent-digits=\"{min_exp}\""
                );
                if let Some(interval) = interval {
                    let _ = write!(out, " number:exponent-interval=\"{interval}\"");
                }
                if let Some(plus) = plus {
                    let _ = write!(out, " number:forced-exponent-sign=\"{plus}\"");
                }
                out.push_str("/>");
            }
            Part::Fraction {
                min_int,
                grouping,
                min_num,
                min_den,
                denominator,
            } => {
                out.push_str("<number:fraction");
                if let Some(min_int) = min_int {
                    let _ = write!(out, " number:min-integer-digits=\"{min_int}\"");
                }
                if *grouping {
                    out.push_str(" number:grouping=\"true\"");
                }
                let _ = write!(out, " number:min-numerator-digits=\"{min_num}\"");
                let _ = match denominator {
                    numfmt::Denominator::Fixed(d) => {
                        write!(out, " number:denominator-value=\"{d}\"/>")
                    }
                    numfmt::Denominator::UpTo(most) => write!(
                        out,
                        " number:min-denominator-digits=\"{min_den}\" \
                         number:max-denominator-value=\"{most}\"/>"
                    ),
                };
            }
            Part::Year { long: l } => {
                let _ = write!(out, "<number:year{}/>", long(l));
            }
            Part::Month { long: l, textual } => {
                let _ = write!(
                    out,
                    "<number:month{}{}/>",
                    long(l),
                    if *textual {
                        " number:textual=\"true\""
                    } else {
                        ""
                    }
                );
            }
            Part::Day { long: l } => {
                let _ = write!(out, "<number:day{}/>", long(l));
            }
            Part::DayOfWeek { long: l } => {
                let _ = write!(out, "<number:day-of-week{}/>", long(l));
            }
            Part::Hours { long: l } => {
                let _ = write!(out, "<number:hours{}/>", long(l));
            }
            Part::Minutes { long: l } => {
                let _ = write!(out, "<number:minutes{}/>", long(l));
            }
            Part::Seconds { long: l, decimals } => {
                let _ = write!(
                    out,
                    "<number:seconds{} number:decimal-places=\"{decimals}\"/>",
                    long(l)
                );
            }
            Part::AmPm => out.push_str("<number:am-pm/>"),
            Part::Boolean => out.push_str("<number:boolean/>"),
            Part::Content => out.push_str("<number:text-content/>"),
        }
    }
    // The branches last, as the schema puts them, under the names the pool gave their targets; a
    // missing one is skipped rather than left dangling.
    for map in &format.maps {
        let Some(target) = pool.index.get(&map.format) else {
            continue;
        };
        let _ = write!(
            out,
            "<style:map style:condition=\"{}\" style:apply-style-name=\"{}\"/>",
            esc(&format!("value(){}{}", map.op.in_odf(), map.value)),
            pool.n(*target)
        );
    }
    let _ = write!(out, "</{element}>");
    out
}

/// `table:shapes` (rng:15678) — every chart of a sheet the file did not have.
fn write_shapes(out: &mut String, sheet: &Sheet, objects: &mut Objects) {
    if sheet.charts().is_empty() {
        return;
    }
    out.push_str("    <table:shapes>\n");
    for chart in sheet.charts() {
        write_chart(out, chart, objects);
    }
    out.push_str("    </table:shapes>\n");
}

/// Where a chart's own document goes: inline (`office:document` inside `draw:object`) in the flat
/// form, and a sub-document (`Object 1/content.xml`, pointed at by `xlink:href`) in a package. The
/// schema allows either (rng:5541-5545), but LibreOffice drops an inline chart in a package
/// (measured, LibreOffice 26.8.0.3, `doc/chart-format.md`).
struct Objects {
    form: Form,
    documents: Vec<SubDocument>,
    /// Directories the package already holds and this save keeps — an embedded object this
    /// build did not read — which a chart's own directory must never take.
    taken: HashSet<String>,
}

impl Objects {
    fn new(form: Form, taken: HashSet<String>) -> Self {
        Objects {
            form,
            documents: Vec::new(),
            taken,
        }
    }

    /// `Object 1`, `Object 2`, … skipping every name already taken.
    fn next_directory(&self) -> String {
        (1..=u32::MAX)
            .map(|n| format!("Object {n}"))
            .find(|dir| {
                !self.taken.contains(dir) && !self.documents.iter().any(|d| d.directory == *dir)
            })
            .expect("there is always a free number")
    }
}

/// One chart, written in the flat form's inline shape and placed by [`Objects`].
fn write_chart(out: &mut String, chart: &crate::chart::Chart, objects: &mut Objects) {
    use crate::chart::ChartKind;
    // Every `style:family="chart"` style this chart needs, built before writing because the schema
    // puts automatic styles ahead of the body.
    //
    // Every series names a style of its own (`doc/chart-format.md`, Colour): LibreOffice ignores a
    // data point's style under a series that names none. Bars and lines colour per series; a pie's
    // series style carries its first slice's colour and each slice is a data point; a bar's data
    // points are written only for overrides ([`bar_points`]).
    let mut styles: Vec<(String, String)> = Vec::new();
    for (n, series) in chart.series.iter().enumerate() {
        let own = match chart.kind {
            ChartKind::Pie => crate::chart::effective_color(chart, n, Some(0)),
            ChartKind::Bar | ChartKind::Line | ChartKind::Area => {
                crate::chart::effective_color(chart, n, None)
            }
        };
        styles.push((format!("gch{n}"), own));
        match chart.series_kind(n) {
            ChartKind::Pie => {
                for point in 0..cell_count(&series.values) {
                    styles.push((
                        format!("gch{n}-{point}"),
                        crate::chart::effective_color(chart, n, Some(point)),
                    ));
                }
            }
            ChartKind::Bar => {
                for point in bar_overrides(series, cell_count(&series.values)) {
                    styles.push((
                        format!("gch{n}-{point}"),
                        crate::chart::effective_color(chart, n, Some(point)),
                    ));
                }
            }
            ChartKind::Line | ChartKind::Area => {}
        }
    }
    // Each axis gets a style carrying `chart:display-label`, always stated: LibreOffice reads an
    // absent one as `false` (`doc/chart-format.md`). A pie's y axis also states
    // `chart:reverse-direction`, since LibreOffice draws a pie that says nothing
    // counter-clockwise; a category axis states it only when it runs from the right.
    let mut value_axis = match chart.kind {
        ChartKind::Pie => format!(" chart:reverse-direction=\"{}\"", chart.clockwise),
        ChartKind::Bar | ChartKind::Line | ChartKind::Area => String::new(),
    };
    let scale = chart.y_axis.scale;
    for (name, end) in [("minimum", scale.min), ("maximum", scale.max)] {
        if let Some(end) = end {
            let _ = write!(value_axis, " chart:{name}=\"{end}\"");
        }
    }
    if scale.log {
        value_axis.push_str(" chart:logarithmic=\"true\"");
    }
    let categories = if chart.reversed && chart.kind != ChartKind::Pie {
        " chart:reverse-direction=\"true\""
    } else {
        ""
    };
    let axis_styles: [(&str, &Axis, &str); 2] = [
        ("gchx", &chart.x_axis, categories),
        ("gchy", &chart.y_axis, &value_axis),
    ];

    let _ = writeln!(
        out,
        "     <draw:frame svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\">",
        esc(&chart.x),
        esc(&chart.y),
        esc(&chart.width),
        esc(&chart.height)
    );
    // The chart's own document is written into `document` and placed afterwards, inline or
    // as a sub-document ([`Objects`]); its content is the same either way.
    let whole = out;
    let mut document = String::new();
    let out = &mut document;
    out.push_str("        <office:automatic-styles>\n");
    for (name, color) in &styles {
        let _ = writeln!(
            out,
            "         <style:style style:name=\"{name}\" style:family=\"chart\">\
             <style:graphic-properties svg:stroke-color=\"{color}\" draw:fill-color=\"{color}\"/>\
             </style:style>"
        );
    }
    for (name, axis, extra) in axis_styles {
        let _ = writeln!(
            out,
            "         <style:style style:name=\"{name}\" style:family=\"chart\">\
             <style:chart-properties chart:display-label=\"{}\"{extra}/>\
             </style:style>",
            axis.tick_labels
        );
    }
    if chart.stacked {
        out.push_str(
            "         <style:style style:name=\"gchp\" style:family=\"chart\">\
             <style:chart-properties chart:stacked=\"true\"/></style:style>\n",
        );
    }
    out.push_str("        </office:automatic-styles>\n");
    out.push_str("        <office:body><office:chart>\n");
    let _ = writeln!(
        out,
        "         <chart:chart svg:width=\"{}\" svg:height=\"{}\" chart:class=\"{}\">",
        esc(&chart.width),
        esc(&chart.height),
        chart.kind.class()
    );
    // The schema's order: title, (subtitle, footer), legend, then the plot area (rng:462-485),
    // with no positions (rng:1722-1733).
    if let Some(title) = &chart.title {
        let _ = writeln!(
            out,
            "          <chart:title><text:p>{}</text:p></chart:title>",
            esc(title)
        );
    }
    if let Some(legend) = chart.legend {
        let _ = writeln!(
            out,
            "          <chart:legend chart:legend-position=\"{}\"/>",
            legend.token()
        );
    }
    out.push_str(if chart.stacked {
        "          <chart:plot-area chart:style-name=\"gchp\">\n"
    } else {
        "          <chart:plot-area>\n"
    });
    write_axis(out, "x", chart.categories.as_deref(), &chart.x_axis);
    write_axis(out, "y", None, &chart.y_axis);
    for (n, series) in chart.series.iter().enumerate() {
        let label = match (&series.label, &series.name) {
            (Some(l), _) => format!(" chart:label-cell-address=\"{}\"", esc(l)),
            // A name no cell holds has no ODF attribute: LibreOffice's own, opted into by the
            // documents that have one (`doc/plan.md`, R4). A quote has no spelling in it.
            (None, Some(name)) if !name.contains('"') => format!(
                " xmlns:loext=\"{LOEXT}\" loext:label-string=\"&quot;{}&quot;\"",
                esc(name)
            ),
            (None, _) => String::new(),
        };
        let _ = writeln!(
            out,
            "           <chart:series chart:class=\"{}\" \
             chart:values-cell-range-address=\"{}\"{label} chart:style-name=\"gch{n}\">",
            chart.series_kind(n).class(),
            esc(&series.values)
        );
        let count = cell_count(&series.values);
        match chart.series_kind(n) {
            // A pie's slices are what a reader tells apart, so every one is its own
            // `chart:data-point` and its own colour.
            ChartKind::Pie => {
                for point in 0..count {
                    let _ = writeln!(
                        out,
                        "            <chart:data-point chart:style-name=\"gch{n}-{point}\"/>"
                    );
                }
            }
            // A bar series is its own colour; only a bar picked by hand is a point of its own,
            // and the runs between them are one `chart:repeated` each.
            ChartKind::Bar => {
                for run in bar_points(series, count) {
                    match run {
                        PointRun::Own(point) => {
                            let _ = writeln!(
                                out,
                                "            <chart:data-point chart:style-name=\"gch{n}-{point}\"/>"
                            );
                        }
                        PointRun::Plain(repeated) => {
                            let _ = writeln!(
                                out,
                                "            <chart:data-point chart:repeated=\"{repeated}\"/>"
                            );
                        }
                    }
                }
            }
            // A line or area series shares one colour across every point in it.
            ChartKind::Line | ChartKind::Area => {
                let _ = writeln!(
                    out,
                    "            <chart:data-point chart:repeated=\"{count}\"/>"
                );
            }
        }
        out.push_str("           </chart:series>\n");
    }
    out.push_str("          </chart:plot-area>\n");
    out.push_str("         </chart:chart>\n");
    out.push_str("        </office:chart></office:body>\n");

    let out = whole;
    match objects.form {
        Form::Package => {
            let directory = objects.next_directory();
            let _ = writeln!(
                out,
                "      <draw:object xlink:href=\"./{}\" xlink:type=\"simple\" \
                 xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>",
                esc(&directory)
            );
            // A part of its own, so it declares every namespace it uses rather than
            // inheriting them from an outer document it is no longer inside.
            let content = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                 <office:document-content xmlns:office=\"{OFFICE}\" xmlns:style=\"{STYLE}\" \
                 xmlns:text=\"{TEXT}\" xmlns:table=\"{TABLE}\" xmlns:draw=\"{DRAW}\" \
                 xmlns:chart=\"{CHART}\" xmlns:svg=\"{SVG}\" office:version=\"{VERSION}\">\n\
                 {document}</office:document-content>\n"
            );
            objects.documents.push(SubDocument {
                directory,
                mimetype: CHART_MIMETYPE,
                content,
            });
        }
        Form::Flat | Form::Projection => {
            out.push_str("      <draw:object>\n");
            let _ = writeln!(
                out,
                "       <office:document office:mimetype=\"{CHART_MIMETYPE}\" \
                 office:version=\"{VERSION}\">"
            );
            out.push_str(&document);
            out.push_str("       </office:document>\n");
            out.push_str("      </draw:object>\n");
        }
    }
    out.push_str("     </draw:frame>\n");
}

/// The points of a bar series that carry a colour of their own, in order — the only ones that
/// get a `chart:data-point` style.
fn bar_overrides(series: &crate::chart::Series, count: usize) -> impl Iterator<Item = usize> + '_ {
    (0..count).filter(|point| matches!(series.point_colors.get(*point), Some(Some(_))))
}

/// One `chart:data-point` of a bar series: a point with a colour of its own, or a run of
/// points that simply wear the series' colour.
enum PointRun {
    Own(usize),
    Plain(usize),
}

/// A bar series' data points as [`PointRun`]s covering all `count` of them — every override
/// its own element, the runs between them one `chart:repeated` each, so an untouched series is
/// a single element however long it is.
fn bar_points(series: &crate::chart::Series, count: usize) -> Vec<PointRun> {
    let mut runs = Vec::new();
    for point in 0..count {
        if let Some(Some(_)) = series.point_colors.get(point) {
            runs.push(PointRun::Own(point));
        } else if let Some(PointRun::Plain(plain)) = runs.last_mut() {
            *plain += 1;
        } else {
            runs.push(PointRun::Plain(1));
        }
    }
    runs
}

/// One `chart:axis` (rng:423): its categories (x only) and whatever the [`Axis`] carries,
/// self-closed when that is nothing. Children in schema order: `chart:title`, `chart:categories`,
/// `chart:grid` (rng:422-434). Tick labels live on the axis' style, written by [`write_chart`].
fn write_axis(out: &mut String, dimension: &str, categories: Option<&str>, axis: &Axis) {
    let style = format!(" chart:style-name=\"gch{dimension}\"");
    if categories.is_none() && axis.label.is_none() && !axis.gridlines {
        let _ = writeln!(
            out,
            "           <chart:axis chart:dimension=\"{dimension}\"{style}/>"
        );
        return;
    }
    let _ = writeln!(
        out,
        "           <chart:axis chart:dimension=\"{dimension}\"{style}>"
    );
    if let Some(title) = &axis.label {
        let _ = writeln!(
            out,
            "            <chart:title><text:p>{}</text:p></chart:title>",
            esc(title)
        );
    }
    if let Some(categories) = categories {
        let _ = writeln!(
            out,
            "            <chart:categories table:cell-range-address=\"{}\"/>",
            esc(categories)
        );
    }
    if axis.gridlines {
        out.push_str("            <chart:grid chart:class=\"major\"/>\n");
    }
    out.push_str("           </chart:axis>\n");
}

const CHART_MIMETYPE: &str = "application/vnd.oasis.opendocument.chart";

/// How many cells a chart's range spans: a pie needs one `chart:data-point` per cell, and a
/// series' `chart:data-point chart:repeated` should match the range's count.
fn cell_count(range: &str) -> usize {
    let Ok(reference) = crate::a1::parse_bracketed(&format!("[{range}]")) else {
        return 1;
    };
    let end = reference.end.as_ref().unwrap_or(&reference.start);
    let rows = match (reference.start.row, end.row) {
        (Some(s), Some(e)) => e.index.abs_diff(s.index) + 1,
        _ => 1,
    };
    let cols = match (reference.start.col, end.col) {
        (Some(s), Some(e)) => e.index.abs_diff(s.index) + 1,
        _ => 1,
    };
    (rows * cols) as usize
}

fn table(
    out: &mut String,
    sheet: &Sheet,
    null_date: i64,
    locale: Option<&grind_core::locale::Locale>,
    pool: &Pool,
    objects: &mut Objects,
) {
    let rows = cols_or_rows_extent(sheet, null_date, locale);

    let style = if sheet.hidden() && pool.hidden_table {
        format!(" table:style-name=\"{}\"", pool.ta())
    } else {
        String::new()
    };
    let print = sheet.print();
    let withheld = if print.withheld {
        " table:print=\"false\""
    } else {
        ""
    };
    let ranges =
        print_ranges(sheet).map_or_default(|r| format!(" table:print-ranges=\"{}\"", esc(&r)));
    let from = out.len();
    let _ = writeln!(
        out,
        "   <table:table table:name=\"{}\"{style}{withheld}{ranges}>",
        esc(&sheet.name)
    );
    // Form controls (rng:15958), then shapes, both before the columns (rng:15961).
    write_forms(out, sheet, &pool.checkbox_ids);
    write_shapes(out, sheet, objects);
    write_columns(out, sheet, pool, None);

    if rows == 0 {
        out.push_str("    <table:table-row><table:table-cell/></table:table-row>\n");
    }
    let visibility = Visibility::of(sheet, null_date, locale);
    write_rows(out, sheet, 0..rows, null_date, pool, &visibility);

    out.push_str("   </table:table>\n");
    let written = out.split_off(from);
    out.push_str(&super::repeated::wrapped(written, sheet, "table"));
}

/// `table:print-ranges` as the sheet has them now.
fn print_ranges(sheet: &Sheet) -> Option<String> {
    let cell = |pos| Link { sheet: None, pos }.address(&sheet.name);
    let ranges = &sheet.print().ranges;
    let written = ranges.iter().map(|(from, to)| {
        if from == to {
            cell(*from)
        } else {
            format!("{}:{}", cell(*from), cell(*to))
        }
    });
    (!ranges.is_empty()).then(|| written.collect::<Vec<_>>().join(" "))
}

/// The column declarations. Both the column and row blocks are mandatory even for an empty sheet
/// (§3.2), hence the `.max(1)`s. Neighbouring columns of equal width, hidden state and default
/// cell style are one declaration. `defaults` is the file's own `table:default-cell-style-name`
/// per column, when writing back into the table the sheet was read from.
fn write_columns(
    out: &mut String,
    sheet: &Sheet,
    pool: &Pool,
    defaults: Option<&super::source::Table>,
) {
    let cols = sheet.used_cols().max(1);
    // A sized or hidden track past the last value still has to be declared, or the layout
    // is lost — widening or hiding an empty column is a perfectly ordinary thing to do.
    let mut declared = cols
        .max(sized_cols(sheet))
        .max(end_of(sheet.print().repeat_cols))
        .max(last_index(sheet.hidden_cols()))
        .max(ruled_end(sheet).col);
    if let Some(table) = defaults {
        // Every column the file gave a default style keeps it — the file's own run, however
        // far past the content it reached.
        let reach = table
            .column_defaults
            .iter()
            .filter(|(_, style)| style.is_some())
            .map(|(cols, _)| cols.end)
            .max()
            .unwrap_or(0);
        let long = table.long_columns.iter().map(|(cols, _)| cols.end).max();
        declared = declared.max(reach).max(long.unwrap_or(0));
    }
    let default = |col: u32| defaults.and_then(|table| table.column_default(col));
    // What the model says of a column is newer than what the file said of its long run.
    let long = |col: u32| {
        defaults
            .filter(|_| sheet.col_look(col).is_none() && !sheet.col_hidden(col))
            .and_then(|table| table.long_column(col))
    };
    let mut col = 0;
    while col < declared {
        let look = sheet.col_look(col);
        let hidden = sheet.col_hidden(col);
        let style = default(col);
        let said = long(col);
        let run = (col..declared)
            .take_while(|c| {
                sheet.col_look(*c) == look
                    && sheet.col_hidden(*c) == hidden
                    && default(*c) == style
                    && long(*c) == said
            })
            .count() as u32;
        let style = match style {
            Some(name) => format!(" table:default-cell-style-name=\"{}\"", esc(name)),
            None => String::new(),
        };
        let _ = writeln!(
            out,
            "    <table:table-column{}{}{}{}{style}/>",
            said.unwrap_or_default(),
            pool.col_attr(look),
            collapse(hidden),
            count(run, "columns")
        );
        col += run;
    }
}

/// What the filter hides, written as `table:visibility="filter"` (§9.4) and derived rather than
/// stored ([`crate::filter`]). Rows hidden by hand write `"collapse"`, which wins when a row is
/// both.
struct Visibility {
    filtered: BTreeSet<u32>,
    manual: BTreeSet<u32>,
}

impl Visibility {
    fn of(sheet: &Sheet, null_date: i64, locale: Option<&grind_core::locale::Locale>) -> Self {
        Visibility {
            filtered: sheet.hidden_rows(null_date, locale).into_iter().collect(),
            manual: sheet.manually_hidden_rows().collect(),
        }
    }

    fn attr(&self, row: u32) -> &'static str {
        match self.value(row) {
            Some("collapse") => " table:visibility=\"collapse\"",
            Some(_) => " table:visibility=\"filter\"",
            None => "",
        }
    }

    /// The value of `table:visibility` for this row, `None` being the default, visible.
    fn value(&self, row: u32) -> Option<&'static str> {
        match (self.manual.contains(&row), self.filtered.contains(&row)) {
            (true, _) => Some("collapse"),
            (false, true) => Some("filter"),
            (false, false) => None,
        }
    }
}

/// The rows in `range`, each as the model has it.
fn write_rows(
    out: &mut String,
    sheet: &Sheet,
    range: std::ops::Range<u32>,
    null_date: i64,
    pool: &Pool,
    visibility: &Visibility,
) {
    let cols = sheet.used_cols().max(1);
    // Which rows carry anything, asked once of the sparse storage (`Sheet::rows_carrying`) rather
    // than of every cell in the used rectangle.
    let carrying = sheet.rows_carrying();
    let ranges = pool.ranges(sheet);
    let blanks = ruled_blanks(sheet, &ranges);
    let bare_columns = pool.ruled_columns.contains_key(sheet.name.as_str());
    let is_blank = |row: u32| {
        let i = carrying.partition_point(|range| range.end <= row);
        carrying.get(i).is_none_or(|range| range.start > row)
            && !ranges
                .iter()
                .any(|(start, end)| (start.row..=end.row).contains(&row))
    };

    let own: BTreeSet<u32> = sheet
        .row_heights()
        .map(|(row, _)| row)
        .chain(sheet.print().row_breaks.iter().copied())
        .chain(visibility.manual.iter().copied())
        .chain(visibility.filtered.iter().copied())
        .collect();
    let mut row = range.start;
    while row < range.end {
        let look = sheet.row_look(row);
        // Interior blank rows collapse into one repeated row (§3.3). A row of a different height
        // or visibility stops the run, or that would spread down the sheet.
        let blank = (row..range.end)
            .take_while(|r| {
                is_blank(*r)
                    && sheet.row_look(*r) == look
                    && visibility.attr(*r) == visibility.attr(row)
            })
            .count() as u32;
        if blank > 0 {
            let _ = writeln!(
                out,
                "    <table:table-row{}{}{}><table:table-cell/></table:table-row>",
                pool.row_attr(look),
                visibility.attr(row),
                count(blank, "rows")
            );
            row += blank;
            continue;
        }
        // The blanks a rule covers beside and below the content, repeated where rows are alike.
        let ruled: Vec<&Blanks> = blanks.iter().filter(|b| b.rows.contains(&row)).collect();
        let mut next = row + 1;
        let end = match ruled.first() {
            Some(first) if row >= sheet.used_rows() => first.rows.end.min(range.end),
            _ => next,
        };
        // Only a row with a size or a visibility of its own can differ from the one above.
        let same =
            |r: u32| sheet.row_look(r) == look && visibility.value(r) == visibility.value(row);
        while next < end && same(next) {
            next = if own.contains(&next) {
                next + 1
            } else {
                own.range(next..end).next().map_or(end, |r| *r)
            };
        }
        let alike = next - row;
        let _ = write!(
            out,
            "    <table:table-row{}{}{}>",
            pool.row_attr(look),
            visibility.attr(row),
            count(alike, "rows")
        );
        let whole = bare_columns || !ruled.is_empty();
        let mut col = 0;
        if row < sheet.used_rows() {
            col = write_row(out, sheet, row, cols, whole, null_date, pool);
        }
        for blank in ruled {
            if col < blank.cols.start {
                out.push_str(&blank_cells(blank.cols.start - col, ""));
            }
            let first = Pos::new(row, blank.cols.start);
            let run = blank.cols.end - blank.cols.start;
            out.push_str(&blank_cells(run, &pool.attr(pool.look(sheet, first))));
            col = blank.cols.end;
        }
        out.push_str("</table:table-row>\n");
        row += alike;
    }
}

/// The row extent: the last used row, the last sized one, and the last one hidden by hand
/// or by the filter — any of which has to be declared even past the sheet's used content.
fn cols_or_rows_extent(
    sheet: &Sheet,
    null_date: i64,
    locale: Option<&grind_core::locale::Locale>,
) -> u32 {
    sheet
        .used_rows()
        .max(last(sheet.row_heights()))
        .max(last_index(sheet.print().row_breaks.iter().copied()))
        .max(end_of(sheet.print().repeat_rows))
        .max(last_index(sheet.manually_hidden_rows()))
        .max(last_index(sheet.hidden_rows(null_date, locale).into_iter()))
        .max(ruled_end(sheet).row)
}

/// One past the last column with a style of its own.
fn sized_cols(sheet: &Sheet) -> u32 {
    last(sheet.col_widths()).max(last_index(sheet.print().col_breaks.iter().copied()))
}

/// One past the last line of a run that repeats.
fn end_of(run: Option<(u32, u32)>) -> u32 {
    run.map_or(0, |(_, last)| last + 1)
}

/// One past the last track a sparse size table mentions.
fn last<'a>(sizes: impl Iterator<Item = (u32, &'a str)>) -> u32 {
    sizes.map(|(i, _)| i.saturating_add(1)).max().unwrap_or(0)
}

/// One past the last track a plain index list mentions — [`last`]'s twin for hidden tracks.
fn last_index(indices: impl Iterator<Item = u32>) -> u32 {
    indices.map(|i| i.saturating_add(1)).max().unwrap_or(0)
}

/// Whether a cell carries anything the file has to spell: a value, a formula, a date or time
/// spelling, a number format or a cell style — or a place in a merge, written as
/// `table:covered-table-cell`. `Sheet::rows_carrying` asks the same row-wise;
/// `rows_carrying_is_carries_asked_row_by_row` holds them together.
fn carries(sheet: &Sheet, pos: Pos) -> bool {
    !sheet.get(pos).is_empty()
        || sheet.formula(pos).is_some()
        || sheet.kind(pos).is_some()
        || sheet.format(pos).is_some()
        || sheet.style(pos).is_some()
        || sheet.merge_at(pos).is_some()
        || draws(sheet, pos)
        || sheet.rules().iter().any(|rule| rule.covers(pos))
}

/// Whether a cell holds a checkbox or a comment, and so stands for itself alone.
fn draws(sheet: &Sheet, pos: Pos) -> bool {
    sheet.checkbox(pos).is_some() || sheet.comment(pos).is_some()
}

/// The first and the last cell of a rectangle.
type Area = (Pos, Pos);

/// The ranges of every rule of `sheet`.
fn rule_ranges(sheet: &Sheet) -> Vec<Area> {
    let ranges = sheet.rules().iter().flat_map(|rule| &rule.ranges);
    ranges.copied().collect()
}

/// One past the last row and column a rule covers.
fn ruled_end(sheet: &Sheet) -> Pos {
    let ends = sheet.rules().iter().flat_map(|rule| &rule.ranges);
    ends.fold(Pos::new(0, 0), |end, (_, last)| {
        Pos::new(end.row.max(last.row + 1), end.col.max(last.col + 1))
    })
}

/// The cells of `ranges` inside the rectangle the rest of the sheet spans, one by one.
fn ruled_cells(sheet: &Sheet, ranges: &[Area]) -> BTreeSet<Pos> {
    if ranges.is_empty() {
        return BTreeSet::new();
    }
    let (rows, cols) = (sheet.used_rows(), sheet.used_cols());
    ranges
        .iter()
        .flat_map(|(start, end)| {
            (start.row..(end.row + 1).min(rows)).flat_map(move |row| {
                (start.col..(end.col + 1).min(cols)).map(move |col| Pos::new(row, col))
            })
        })
        .collect()
}

/// Blank cells past the rectangle the rest of the sheet spans, all covered by the same rules: a
/// rule over a whole column is one of these, not a million cells.
#[derive(Clone, Debug, PartialEq)]
struct Blanks {
    rows: std::ops::Range<u32>,
    cols: std::ops::Range<u32>,
}

/// The cells of `ranges` that [`ruled_cells`] leaves out, by row and then by column. Two of them
/// either share all their rows or none.
fn ruled_blanks(sheet: &Sheet, ranges: &[Area]) -> Vec<Blanks> {
    if ranges.is_empty() {
        return Vec::new();
    }
    let (rows, cols) = (sheet.used_rows(), sheet.used_cols());
    let past: Vec<&Area> = ranges
        .iter()
        .filter(|(_, end)| end.row >= rows || end.col >= cols)
        .collect();
    let edges = |of: &dyn Fn(&Area) -> [u32; 2], content: u32| -> Vec<u32> {
        let mut edges: Vec<u32> = past.iter().flat_map(|range| of(range)).collect();
        edges.push(content);
        edges.sort_unstable();
        edges.dedup();
        edges
    };
    let row_edges = edges(&|(start, end)| [start.row, end.row + 1], rows);
    let col_edges = edges(&|(start, end)| [start.col, end.col + 1], cols);
    let mut out = Vec::new();
    for &[top, bottom] in row_edges.array_windows() {
        let here: Vec<_> = past
            .iter()
            .filter(|(start, end)| start.row <= top && top <= end.row)
            .collect();
        for &[left, right] in col_edges.array_windows() {
            let inside = top < rows && left < cols;
            if !inside
                && here
                    .iter()
                    .any(|(start, end)| start.col <= left && left <= end.col)
            {
                out.push(Blanks {
                    rows: top..bottom,
                    cols: left..right,
                });
            }
        }
    }
    out
}

/// What two ranges share, if anything.
fn overlap(a: &std::ops::Range<u32>, b: &std::ops::Range<u32>) -> Option<std::ops::Range<u32>> {
    some_of(a.start.max(b.start)..a.end.min(b.end))
}

/// The rows of a file's row element that `blanks` lie on: the first of each run of alike rows, how
/// many more follow it, and its runs of columns. A row of `alone`, and one the content reaches, is
/// a run of its own.
fn blank_rows(
    blanks: &[Blanks],
    span: &std::ops::Range<u32>,
    alone: &BTreeSet<u32>,
    sheet: &Sheet,
) -> Vec<(u32, u32, Vec<std::ops::Range<u32>>)> {
    let content = sheet.used_rows();
    let mut out = Vec::new();
    for band in blanks.chunk_by(|a, b| a.rows == b.rows) {
        let Some(rows) = overlap(&band[0].rows, span) else {
            continue;
        };
        let mut row = rows.start;
        while row < rows.end {
            let end = if row < content || alone.contains(&row) {
                row + 1
            } else {
                alone.range(row..rows.end).next().map_or(rows.end, |r| *r)
            };
            let cols = band.iter().map(|b| b.cols.clone()).collect();
            out.push((row, end - row - 1, cols));
            row = end;
        }
    }
    out
}

/// Whether a cell only a rule restyled still needs the style it had in the file: not when no rule
/// covers it any more, that style said nothing else, and no column default shows without it.
fn keeps_base(sheet: &Sheet, pos: Pos, base: &str, t: &super::source::Table, bytes: &[u8]) -> bool {
    let bare = || {
        let range = envelope::automatic_style_range(bytes, "table-cell", base)?;
        let element = std::str::from_utf8(&bytes[range]).ok()?;
        let parent = xml::attribute_ending(element, ":parent-style-name");
        Some(
            parent.is_none_or(|parent| parent == "Default")
                && xml::attribute_ending(element, ":data-style-name").is_none()
                && !element.contains("-properties"),
        )
    };
    !covering(sheet, pos).is_empty()
        || t.column_default(pos.col)
            .is_some_and(|style| style != "Default")
        || !bare().unwrap_or(false)
}

/// Runs of blank columns cut where the file's row changes: at its cell elements, and at the columns
/// whose default style a cell without one of its own has. Each with the style it has in the file.
/// The columns `written` one by one are left out.
fn split_blanks(
    runs: &[std::ops::Range<u32>],
    written: &[u32],
    cells: &[super::source::Cell],
    width: u32,
    t: &super::source::Table,
    tp: &str,
) -> Vec<(std::ops::Range<u32>, Option<String>)> {
    let styled = format!("{tp}:style-name");
    let mut edges: BTreeSet<u32> = BTreeSet::from([width]);
    edges.extend(cells.iter().flat_map(|c| [c.cols.start, c.cols.end]));
    edges.extend(t.column_defaults.iter().flat_map(|(c, _)| [c.start, c.end]));
    edges.extend(written.iter().flat_map(|col| [*col, col + 1]));
    let mut out = Vec::new();
    for run in runs {
        let mut col = run.start;
        while col < run.end {
            let next = edges.range(col + 1..).next();
            let end = next.map_or(run.end, |edge| run.end.min(*edge));
            if !written.contains(&col) {
                let own = cells
                    .iter()
                    .find(|c| c.cols.contains(&col))
                    .and_then(|c| xml::attribute(&c.keep, &styled));
                let base = own.or_else(|| t.column_default(col)).map(unescape);
                out.push((col..end, base));
            }
            col = end;
        }
    }
    out
}

/// `n` blank cells with the attributes `attrs`.
fn blank_cells(n: u32, attrs: &str) -> String {
    format!("<table:table-cell{}{attrs}/>", count(n, "columns"))
}

/// The rules covering `pos`, by index, in priority order.
fn covering(sheet: &Sheet, pos: Pos) -> Vec<usize> {
    sheet
        .rules()
        .iter()
        .enumerate()
        .filter(|(_, rule)| rule.covers(pos))
        .map(|(i, _)| i)
        .collect()
}

/// The `style:map` elements a cell style carries for these rules of `sheet`
/// (`doc/ods-format.md` §3.6): the condition as `is-true-formula(…)`, the rule's style by the
/// name [`rule_style_name`] gives it in `office:styles`, and the base cell sheet-qualified, as
/// LibreOffice writes it.
fn map_elements(sheet: &Sheet, rules: &[usize]) -> String {
    let mut out = String::new();
    for rule in rules.iter().filter_map(|i| sheet.rules().get(*i)) {
        let mut base = crate::a1::reference(Some(&sheet.name), rule.base, rule.base);
        base.start.sheet_absolute = false;
        let base = crate::formula::parse::Expr::Ref(base).to_string();
        let base = base.trim_start_matches('[').trim_end_matches(']');
        let _ = write!(
            out,
            "<style:map style:condition=\"{}\" style:apply-style-name=\"{}\" \
             style:base-cell-address=\"{}\"/>",
            esc(&crate::rule::odf_condition(&rule.condition)),
            rule_style_name(&rule.style),
            esc(base)
        );
    }
    out
}

/// The name a rule's style is declared under in `office:styles`, derived from what it says, so
/// equal rules share one and a file this writer wrote before declares the same style under it
/// (`envelope::merge` keeps the file's own). A common style, since LibreOffice draws nothing for a
/// map naming an automatic one (`doc/ods-format.md` §3.6, measured).
fn rule_style_name(style: &CellStyle) -> String {
    // FNV-1a, spelled out here because `std`'s hasher is not promised to be stable across
    // builds, and this name ends up in files.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in properties(style).bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("Rule{hash:016x}")
}

/// A cell style element of the file's, with every conditional-format map the model reads replaced
/// by `maps`, at the end where the schema puts them (rng:12119). Maps the model cannot read stay.
fn with_maps(element: &str, maps: &str) -> String {
    let mut out = String::with_capacity(element.len() + maps.len());
    let mut rest = element;
    while let Some(at) = rest.find("<style:map ") {
        let Some(len) = rest[at..].find("/>") else {
            break;
        };
        let map = &rest[at..at + len + 2];
        out.push_str(&rest[..at]);
        let condition = xml::attribute(map, "style:condition").map(unescape);
        let ours = condition
            .is_some_and(|c| crate::rule::from_odf_condition(&c, Pos::new(0, 0)).is_some());
        if !ours {
            out.push_str(map);
        }
        rest = &rest[at + len + 2..];
    }
    out.push_str(rest);
    if maps.is_empty() {
        return out;
    }
    // Trailing whitespace inside the element is the file's indentation before the end tag.
    match out.rfind("</style:style>") {
        Some(end) => {
            let body = out[..end].trim_end().len();
            format!("{}{maps}{}", &out[..body], &out[body..])
        }
        None => match out.strip_suffix("/>") {
            Some(open) => format!("{}>{maps}</style:style>", open.trim_end()),
            None => out,
        },
    }
}

/// The patches to LibreOffice's own copy of a sheet's conditional formats once the rules changed:
/// every `calcext:conditional-format` made only of kinds the model reads is removed, since the
/// `style:map`s now say it and LibreOffice would read the stale copy first. Anything else (a
/// colour scale, a data bar) stays.
fn patched_conditional_formats(
    t: &super::source::Table,
    bytes: &[u8],
) -> Vec<(std::ops::Range<usize>, String)> {
    let Some(block) = t.conditional_formats.clone() else {
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes[block.clone()]) else {
        return Vec::new();
    };
    let mut patches = Vec::new();
    let mut kept = false;
    let mut cursor = 0;
    while let Some(at) = text[cursor..].find("<calcext:conditional-format ") {
        let start = cursor + at;
        let Some(len) = text[start..].find("</calcext:conditional-format>") else {
            break;
        };
        let end = start + len + "</calcext:conditional-format>".len();
        let element = &text[start..end];
        let children: Vec<&str> = element
            .match_indices('<')
            .skip(1)
            .map(|(i, _)| &element[i..])
            .filter(|child| !child.starts_with("</"))
            .collect();
        let superseded = children.iter().all(|child| {
            child.starts_with("<calcext:condition ")
                && xml::attribute(child, "calcext:value")
                    .map(unescape)
                    .is_some_and(|v| modelled_calcext(&v))
        });
        if superseded {
            patches.push((
                with_leading_space(bytes, block.start + start..block.start + end),
                String::new(),
            ));
        } else {
            kept = true;
        }
        cursor = end;
    }
    // Nothing left in it: the container goes too.
    if !kept && !patches.is_empty() {
        return vec![(with_leading_space(bytes, block), String::new())];
    }
    patches
}

/// Whether a `calcext:condition`'s value is one the model reads from the `style:map` beside it
/// — `formula-is(…)`, `between(…)`, `not-between(…)` or a comparison (`>3`), the spellings
/// LibreOffice gives the standard map's three kinds (`doc/ods-format.md` §3.6, measured).
pub(crate) fn modelled_calcext(value: &str) -> bool {
    let v = value.trim();
    [
        "formula-is(",
        "between(",
        "not-between(",
        "<",
        ">",
        "=",
        "!",
    ]
    .iter()
    .any(|start| v.starts_with(start))
}

/// `table:visibility="collapse"` for a column hidden by hand — a column has no filter, so
/// this is the only spelling it ever needs (§5.4).
pub(super) fn collapse(hidden: bool) -> &'static str {
    if hidden {
        " table:visibility=\"collapse\""
    } else {
        ""
    }
}

/// One row's cells inside the sheet's content, and the column after them. `whole` writes the
/// trailing empty ones too, for what follows them.
fn write_row(
    out: &mut String,
    sheet: &Sheet,
    row: u32,
    cols: u32,
    whole: bool,
    null_date: i64,
    pool: &Pool,
) -> u32 {
    // Trailing empty cells are not written: unmentioned is empty (§3.3). Empty means not
    // [`carries`], so a style-only cell is still spelled.
    let last = (0..cols)
        .rposition(|col| whole || carries(sheet, Pos::new(row, col)))
        .map_or(0, |c| c as u32);

    let mut col = 0;
    while col <= last {
        let pos = Pos::new(row, col);
        let value = sheet.get(pos);
        let formula = sheet.formula(pos);
        let look = pool.look(sheet, pos);
        let merge = sheet.merge_at(pos);
        // A merge's covered cells (`table:covered-table-cell`, rng:14298): the same content
        // as any cell, never drawn. A run of empty ones sharing a look is one element.
        if let Some((anchor, span)) = merge.filter(|(anchor, _)| *anchor != pos) {
            let end = span.end(anchor).col.min(last);
            let empty = |p: Pos| sheet.get(p).is_empty() && sheet.formula(p).is_none();
            let repeat = if empty(pos) && !draws(sheet, pos) {
                (col..=end)
                    .take_while(|c| {
                        let p = Pos::new(row, *c);
                        empty(p) && !draws(sheet, p) && pool.look(sheet, p) == look
                    })
                    .count() as u32
            } else {
                1
            };
            let mut one = String::new();
            cell(
                &mut one,
                &value,
                sheet.links_at(pos),
                formula,
                sheet.kind(pos),
                look,
                null_date,
                repeat,
                &pool.attr(look),
            );
            out.push_str(&covered_element(&with_drawn(
                one,
                sheet,
                pos,
                &pool.checkbox_ids,
            )));
            col += repeat;
            continue;
        }
        let spanned = match merge {
            Some((_, span)) => spanned(span),
            None => String::new(),
        };
        // Only blank runs are compressed; a repeated formula would move. A run of blanks stops
        // where the format changes.
        let alone = merge.is_some() || draws(sheet, pos);
        let repeat = if value.is_empty() && formula.is_none() && !alone {
            (col..=last)
                .take_while(|c| {
                    let p = Pos::new(row, *c);
                    sheet.get(p).is_empty()
                        && sheet.formula(p).is_none()
                        && pool.look(sheet, p) == look
                        && sheet.merge_at(p).is_none()
                        && !draws(sheet, p)
                })
                .count() as u32
        } else {
            1
        };
        let mut one = String::new();
        cell(
            &mut one,
            &value,
            sheet.links_at(pos),
            formula,
            sheet.kind(pos),
            look,
            null_date,
            repeat,
            &format!("{}{spanned}{}", pool.attr(look), matrix_spanned(sheet, pos)),
        );
        out.push_str(&with_drawn(one, sheet, pos, &pool.checkbox_ids));
        col += repeat;
    }
    last + 1
}

#[expect(
    clippy::too_many_arguments,
    reason = "everything one cell's element is written from"
)]
fn cell(
    out: &mut String,
    value: &CellValue,
    links: &[Hyperlink],
    formula: Option<&str>,
    kind: Option<NumberKind>,
    look: Look,
    null_date: i64,
    repeat: u32,
    style_attr: &str,
) {
    let format = look.0;
    let mut attrs = count(repeat, "columns");
    attrs.push_str(style_attr);
    if let Some(f) = formula {
        let _ = write!(attrs, " table:formula=\"{}\"", esc(f));
    }

    // The cached result travels with the formula, never instead of it: an omitted cached
    // value is schema-legal and renders blank until the next recalculation (§4).
    match value {
        // A bare cell is a valid, correctly typed empty cell (§3.4).
        CellValue::Empty => {
            let _ = write!(out, "<table:table-cell{attrs}/>");
        }
        CellValue::Number(n) => {
            // The reader maps a non-finite `office:value` to zero (§9), so the writer does too and
            // `read(write(d)) == d`.
            let n = if n.is_finite() { *n } else { 0.0 };
            // A date or time is a Number written as a calendar date or a clock, and goes back out
            // that way. The kind is consulted only here, so a cell overwritten with text cannot
            // carry a stale one.
            let typed = match kind {
                Some(NumberKind::Date) => format!(
                    "office:value-type=\"date\" office:date-value=\"{}\"",
                    date::format_date(n, null_date)
                ),
                Some(NumberKind::Time) => format!(
                    "office:value-type=\"time\" office:time-value=\"{}\"",
                    date::format_time(n)
                ),
                None => format!("office:value-type=\"float\" office:value=\"{n}\""),
            };
            display(out, &attrs, &typed, value, format, null_date);
        }
        CellValue::Bool(b) => {
            let typed = format!("office:value-type=\"boolean\" office:boolean-value=\"{b}\"");
            display(out, &attrs, &typed, value, format, null_date);
        }
        CellValue::Text(s) => {
            // Paragraphs rather than `office:string-value`, as LibreOffice writes: an attribute
            // value normalises a newline to a space.
            let _ = write!(
                out,
                "<table:table-cell{attrs} office:value-type=\"string\">"
            );
            let mut at = 0;
            for line in s.split('\n') {
                if line.is_empty() {
                    out.push_str("<text:p/>");
                } else {
                    let _ = write!(out, "<text:p>{}</text:p>", linked(line, at, links));
                }
                at += line.chars().count() + 1;
            }
            out.push_str("</table:table-cell>");
        }
    }
}

/// A typed cell, with the `text:p` its format renders. Redundant to us, but §7.2's template writes
/// it and a reader without number formats then shows something; the typed `office:*-value` beside
/// it is the value.
fn display(
    out: &mut String,
    attrs: &str,
    typed: &str,
    value: &CellValue,
    format: Option<&Format>,
    null_date: i64,
) {
    let Some(format) = format else {
        let _ = write!(out, "<table:table-cell{attrs} {typed}/>");
        return;
    };
    let _ = write!(
        out,
        "<table:table-cell{attrs} {typed}><text:p>{}</text:p></table:table-cell>",
        paragraph(&format.render(value, null_date))
    );
}

/// One cell element written by [`cell`], as the covered cell it is — the same attributes and
/// content under the other element name, which is all the schema distinguishes them by.
fn covered_element(cell: &str) -> String {
    let open = cell.replacen("<table:table-cell", "<table:covered-table-cell", 1);
    match open.strip_suffix("</table:table-cell>") {
        Some(body) => format!("{body}</table:covered-table-cell>"),
        None => open,
    }
}

/// What the identifiers of new checkboxes start with, so that none is one the file has: a checkbox
/// that moved, or whose sheet was renamed, keeps the identifier of the place it was in.
fn checkbox_ids(source: &super::source::Source) -> String {
    let taken = |start: &String| {
        let mut ids = source
            .tables
            .iter()
            .flat_map(|t| t.checkbox_elements.keys());
        ids.any(|id| id.starts_with(start))
    };
    std::iter::once("grind".to_owned())
        .chain((2..=u32::MAX).map(|n| format!("g{n}-grind")))
        .find(|start| !taken(start))
        .unwrap_or_default()
}

/// The identifier this writer gives the checkbox drawn in `pos`: stable across saves, and unique
/// across sheets since an `xml:id` is document-wide. A checkbox copied from the file keeps the
/// file's identifier.
fn checkbox_id(ids: &str, sheet: &Sheet, pos: Pos) -> String {
    // FNV-1a over the sheet's name: a name is unique in a document, and a short stable hash of
    // it is an NCName fragment where the name itself may not be.
    let hash = sheet.name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{ids}{hash:x}-{}-{}", pos.row, pos.col)
}

/// One `form:checkbox` (`doc/ods-format.md` §3.5): its identifier twice, as LibreOffice
/// writes it, its name and label, the cell it is linked to — or its own state when it has none.
fn checkbox_element(sheet: &Sheet, checkbox: &crate::model::Checkbox, id: &str) -> String {
    let mut out = format!("<form:checkbox xml:id=\"{id}\" form:id=\"{id}\"");
    if let Some(name) = &checkbox.name {
        let _ = write!(out, " form:name=\"{}\"", esc(name));
    }
    if let Some(label) = &checkbox.label {
        let _ = write!(out, " form:label=\"{}\"", esc(label));
    }
    match &checkbox.link {
        Some(link) => {
            let _ = write!(
                out,
                " form:linked-cell=\"{}\"",
                esc(&link.address(&sheet.name))
            );
        }
        None if checkbox.checked => out.push_str(" form:current-state=\"checked\""),
        None => {}
    }
    out.push_str("/>");
    out
}

/// The shape of the checkbox in its cell: a `draw:control` naming it, at the cell's corner.
/// The size is a box, not the cell — LibreOffice draws a control at the size it is given.
fn control_element(id: &str) -> String {
    format!(
        "<draw:control draw:control=\"{id}\" svg:x=\"0cm\" svg:y=\"0cm\" \
         svg:width=\"0.5cm\" svg:height=\"0.5cm\"/>"
    )
}

/// `office:forms` for a sheet that has checkboxes, and nothing for one that has none (R3).
fn write_forms(out: &mut String, sheet: &Sheet, ids: &str) {
    let mut boxes = sheet.checkboxes().peekable();
    if boxes.peek().is_none() {
        return;
    }
    out.push_str("    <office:forms form:automatic-focus=\"false\" form:apply-design-mode=\"false\"><form:form form:name=\"Form\">");
    for (pos, checkbox) in boxes {
        out.push_str(&checkbox_element(
            sheet,
            checkbox,
            &checkbox_id(ids, sheet, pos),
        ));
    }
    out.push_str("</form:form></office:forms>\n");
}

/// A cell element written by [`cell`] with its comment and the `draw:control` of its checkbox,
/// ahead of its text: the schema's order, and LibreOffice's.
fn with_drawn(cell: String, sheet: &Sheet, pos: Pos, ids: &str) -> String {
    let mut drawn = sheet.comment(pos).map_or_default(annotation);
    if sheet.checkbox(pos).is_some() {
        drawn.push_str(&control_element(&checkbox_id(ids, sheet, pos)));
    }
    with_rest(cell, (!drawn.is_empty()).then_some(drawn))
}

/// An `office:annotation` (`doc/ods-format.md` §3.9). Without a `dc:date` when there is none: grind
/// makes none up.
fn annotation(comment: &Comment) -> String {
    let display = if comment.shown {
        " office:display=\"true\""
    } else {
        ""
    };
    format!(
        "<office:annotation{display}>{}{}{}</office:annotation>",
        said("dc:creator", comment.author.as_deref()),
        said("dc:date", comment.date.as_deref()),
        annotation_text(&comment.text)
    )
}

/// An element holding `text`, or nothing without one.
fn said(name: &str, text: Option<&str>) -> String {
    text.map_or_default(|text| format!("<{name}>{}</{name}>", esc(text)))
}

pub(super) fn annotation_text(text: &str) -> String {
    let mut out = String::new();
    for line in text.split('\n') {
        let _ = write!(out, "<text:p>{}</text:p>", paragraph(line));
    }
    out
}

/// Whether an annotation's child says what the model holds of it, or repeats that another way.
fn said_in_comment(qname: &str) -> bool {
    let local = qname.split_once(':').map_or(qname, |(_, local)| local);
    matches!(
        local,
        "creator" | "date" | "date-string" | "creator-initials" | "p" | "list"
    )
}

/// A cell element of the file's with its comment as `sheet` now has it, when that changed. An
/// annotation the file has keeps whatever did not change: its box, its formatted text when only its
/// author is another.
fn commented(sheet: &Sheet, pos: Pos, element: String, source: &super::source::Source) -> String {
    if !sheet.origin.comments.contains(&pos) {
        return element;
    }
    let bytes = element.as_bytes();
    let notes = children_named(bytes, 0..element.len(), ":annotation");
    let Some(comment) = sheet.comment(pos) else {
        let gone = notes.into_iter().map(|note| (note, String::new()));
        return apply(bytes, 0..element.len(), gone.collect());
    };
    // Of two, the last is the one that is read.
    let Some((last, others)) = notes.split_last() else {
        let at = children_named(bytes, 0..element.len(), ":cell-range-source");
        return match at.last() {
            Some(at) => format!(
                "{}{}{}",
                &element[..at.end],
                annotation(comment),
                &element[at.end..]
            ),
            None => with_rest(element, Some(annotation(comment))),
        };
    };
    let mut patches: Vec<_> = (others.iter())
        .map(|note| (note.clone(), String::new()))
        .collect();
    let was = comment_in(&element, source).unwrap_or_default();
    patches.push((
        last.clone(),
        patched_annotation(&element[last.clone()], &was, comment),
    ));
    apply(bytes, 0..element.len(), patches)
}

/// The annotation `own` of the file, which reads as `was`, made to say `comment`.
fn patched_annotation(own: &str, was: &Comment, comment: &Comment) -> String {
    let (tag, rest) = split_tag(own.as_bytes(), 0..own.len());
    let name = qname(&tag);
    let display = format!("{}:display", name.split(':').next().unwrap_or("office"));
    let shown = comment.shown.then_some("true");
    let mut tag_now = tag.clone();
    if was.shown != comment.shown {
        tag_now = envelope::set_attributes(&tag, &[(&display, shown)]);
    }
    let same = (
        was.author == comment.author,
        was.date == comment.date,
        was.text == comment.text,
    );
    if same == (true, true, true) {
        return format!("{tag_now}{rest}");
    }
    let (mut author, mut date, mut others, mut text) =
        (String::new(), String::new(), String::new(), String::new());
    for (tag, extent) in xml::children(own.as_bytes(), 0..own.len()) {
        let own_child = &own[extent];
        let child = qname(&own[tag]);
        match child.split_once(':').map_or(child, |(_, local)| local) {
            "creator" => author.push_str(own_child),
            "date" => date.push_str(own_child),
            "creator-initials" if !same.0 => {}
            "date-string" if !same.1 => {}
            "p" | "list" => text.push_str(own_child),
            // Replies answer the text they were written under.
            "threaded-comment" if !same.2 => {}
            _ => others.push_str(own_child),
        }
    }
    if !same.0 {
        author = said("dc:creator", comment.author.as_deref());
    }
    if !same.1 {
        date = said("dc:date", comment.date.as_deref());
    }
    if !same.2 {
        text = annotation_text(&comment.text);
    }
    let open = tag_now.trim_end_matches('>').trim_end_matches('/');
    format!("{open}>{author}{date}{others}{text}</{name}>")
}

/// The comment in a cell element of the file, as the reader reads it: the element on its own under
/// the file's root, whose prefixes it is spelled with.
fn comment_in(element: &str, source: &super::source::Source) -> Option<Comment> {
    let bytes = &source.bytes;
    let start = (0..bytes.len()).find(|at| {
        bytes[*at] == b'<' && bytes.get(at + 1).is_some_and(|c| !matches!(c, b'?' | b'!'))
    })?;
    let root = std::str::from_utf8(&bytes[start..xml::tag_end(bytes, start)?]).ok()?;
    let name = qname(root);
    let (op, tp) = (envelope::prefix_for(bytes, OFFICE)?, table_prefix(source));
    let document = format!(
        "{root}<{op}:body><{op}:spreadsheet><{tp}:table {tp}:name=\"x\"><{tp}:table-row>{element}\
         </{tp}:table-row></{tp}:table></{op}:spreadsheet></{op}:body></{name}>"
    );
    let back = super::read(document.as_bytes()).ok()?;
    let comment = back.sheets.first()?.comments().next()?.1.clone();
    Some(comment)
}

/// What a cell of the file holds besides its text, for a save that writes the cell again: its
/// note, its pictures and its checkbox. A checkbox of the file keeps the shape it has there, whose
/// identifier `patched_forms` kept; only a new one gets this writer's (`checkbox_id`). A chart
/// goes when the sheet's are written again, all in `table:shapes`.
fn file_rest(
    sheet: &Sheet,
    pos: Pos,
    source: &super::source::Source,
    pool: &Pool,
    element: std::ops::Range<usize>,
) -> Option<String> {
    let bytes = &source.bytes;
    let table = sheet.origin.table.and_then(|ti| source.tables.get(ti));
    let taken_out = |extent: &std::ops::Range<usize>| {
        table
            .and_then(|t| t.charts.iter().position(|chart| chart.frame == *extent))
            .is_some_and(|index| pool.takes_out(sheet.origin.table, index))
    };
    let (mut rest, mut control) = (String::new(), String::new());
    for (tag, extent) in xml::children(bytes, element) {
        let tag = String::from_utf8_lossy(&bytes[tag]);
        let own = String::from_utf8_lossy(&bytes[extent.clone()]);
        if qname(&tag).ends_with(":control") {
            control.push_str(&own);
        } else if !(qname(&tag).starts_with("text:") || taken_out(&extent)) {
            rest.push_str(&own);
        }
    }
    let (was, is) = (
        table.is_some_and(|t| t.checkboxes.contains_key(&pos)),
        sheet.checkbox(pos).is_some(),
    );
    // A button is no checkbox, and stays.
    if is || !was {
        rest.push_str(&control);
    }
    if is && !was {
        rest.push_str(&control_element(&checkbox_id(
            &checkbox_ids(source),
            sheet,
            pos,
        )));
    }
    (!rest.is_empty()).then_some(rest)
}

/// A cell element with `rest` ahead of its text.
fn with_rest(cell: String, rest: Option<String>) -> String {
    let Some(rest) = rest else {
        return cell;
    };
    let Some(close) = xml::tag_end(cell.as_bytes(), 0).map(|end| end - 1) else {
        return cell;
    };
    if cell[..close].ends_with('/') {
        let name = qname(&cell);
        return format!("{}>{rest}</{name}>", &cell[..close - 1]);
    }
    format!("{}{rest}{}", &cell[..=close], &cell[close + 1..])
}

/// ` table:number-matrix-columns-spanned="c" table:number-matrix-rows-spanned="r"` on the cell
/// holding an array formula, both always: they are what makes even one cell an array formula.
fn matrix_spanned(sheet: &Sheet, pos: Pos) -> String {
    match sheet.matrix_at(pos) {
        Some((anchor, span)) if anchor == pos => format!(
            " table:number-matrix-columns-spanned=\"{}\" table:number-matrix-rows-spanned=\"{}\"",
            span.cols, span.rows
        ),
        _ => String::new(),
    }
}

/// ` table:number-columns-spanned="c" table:number-rows-spanned="r"` on a merge's top-left
/// cell, each only when it is more than one — the schema's default for both is one
/// (`table-table-cell-attlist-extra`, rng:16102).
fn spanned(span: crate::model::Span) -> String {
    let mut out = String::new();
    if span.cols > 1 {
        let _ = write!(out, " table:number-columns-spanned=\"{}\"", span.cols);
    }
    if span.rows > 1 {
        let _ = write!(out, " table:number-rows-spanned=\"{}\"", span.rows);
    }
    out
}

/// ` table:number-<axis>-repeated="n"`, or nothing at all when `n` is one.
fn count(n: u32, axis: &str) -> String {
    if n > 1 {
        format!(" table:number-{axis}-repeated=\"{n}\"")
    } else {
        String::new()
    }
}

/// [`paragraph`] with the links on it, the line's first character being the cell's `at`th. A link
/// over a line break is one in each paragraph.
fn linked(line: &str, at: usize, links: &[Hyperlink]) -> String {
    if links.is_empty() {
        return paragraph(line);
    }
    let length = line.chars().count();
    let part = |from: usize, to: usize| -> String {
        let run: String = line.chars().skip(from).take(to - from).collect();
        spaced(&run, from == 0, to == length)
    };
    let (mut out, mut from) = (String::new(), 0);
    for link in links {
        let start = link.chars.start.saturating_sub(at).clamp(from, length);
        let end = link.chars.end.saturating_sub(at).clamp(start, length);
        if start < end {
            let _ = write!(
                out,
                "{}<text:a xlink:type=\"simple\" xlink:href=\"{}\">{}</text:a>",
                part(from, start),
                esc(&link.href),
                part(start, end)
            );
            from = end;
        }
    }
    out + &part(from, length)
}

/// One line of cell text as the body of a `text:p`. A conforming reader collapses whitespace in
/// `text:p`, so runs of spaces and spaces at either end are written as `text:s`; a single interior
/// space stays literal.
fn paragraph(line: &str) -> String {
    spaced(line, true, true)
}

/// [`paragraph`] for a part of a line that may begin or end it.
fn spaced(line: &str, begins: bool, ends: bool) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while !rest.is_empty() {
        let plain = rest.find([' ', '\t']).unwrap_or(rest.len());
        if plain > 0 {
            out.push_str(&esc(&rest[..plain]));
            rest = &rest[plain..];
            continue;
        }
        if rest.starts_with('\t') {
            out.push_str("<text:tab/>");
            rest = &rest[1..];
            continue;
        }
        let spaces = rest.len() - rest.trim_start_matches(' ').len();
        let at_an_end = begins && out.is_empty() || ends && spaces == rest.len();
        if spaces == 1 && !at_an_end {
            out.push(' ');
        } else {
            let _ = write!(out, "<text:s text:c=\"{spaces}\"/>");
        }
        rest = &rest[spaces..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::print::Print;

    fn flat(doc: &Document) -> String {
        content(doc, Form::Flat, &HashSet::new(), None, &HashMap::new()).0
    }

    #[test]
    fn a_file_that_reads_back_as_another_document_is_refused() {
        let mut one = Document::default();
        one.sheet_mut(0)
            .unwrap()
            .set(Pos::new(0, 0), CellValue::Number(1.0));
        let written = flat(&one);
        verify(&one, written.as_bytes()).unwrap();
        let mut other = one.clone();
        other
            .sheet_mut(0)
            .unwrap()
            .set(Pos::new(0, 0), CellValue::Number(2.0));
        let refused = verify(&other, written.as_bytes()).unwrap_err().to_string();
        assert!(refused.contains("this is a bug"), "{refused}");
    }

    /// Each thing a sheet says of its printing is compared for itself. A page break the file has
    /// and the model does not is the file's.
    #[test]
    fn a_file_that_prints_otherwise_is_refused() {
        let printing = |print: Print| {
            let mut doc = Document::default();
            doc.sheet_mut(0).unwrap().set_print(print);
            doc
        };
        let none = printing(Print::default());
        let written = flat(&none);
        verify(&none, written.as_bytes()).unwrap();
        for print in [
            Print {
                ranges: vec![(Pos::new(0, 0), Pos::new(1, 1))],
                ..Print::default()
            },
            Print {
                withheld: true,
                ..Print::default()
            },
            Print {
                repeat_rows: Some((0, 0)),
                ..Print::default()
            },
            Print {
                repeat_cols: Some((0, 0)),
                ..Print::default()
            },
            Print {
                row_breaks: [1].into(),
                ..Print::default()
            },
            Print {
                col_breaks: [1].into(),
                ..Print::default()
            },
        ] {
            let doc = printing(print);
            verify(&doc, flat(&doc).as_bytes()).unwrap();
            let refused = verify(&doc, written.as_bytes()).unwrap_err().to_string();
            assert!(refused.contains("what Sheet1 prints"), "{refused}");
            let breaks = !doc.sheets[0].print().row_breaks.is_empty()
                || !doc.sheets[0].print().col_breaks.is_empty();
            let more = verify(&none, flat(&doc).as_bytes());
            assert_eq!(more.is_ok(), breaks, "{:?}", doc.sheets[0].print());
        }
    }

    /// Of an element the model reads, only the attributes it reads may go; the rest refuse a save.
    #[test]
    fn an_attribute_is_ours_only_in_its_own_namespace() {
        let key = |element: (&str, &str), attribute: Option<(&str, &str)>| {
            let attribute = attribute.map(|(ns, local)| format!("@{{{ns}}}{local}"));
            let (ns, local) = element;
            format!("{{{ns}}}{local}{}", attribute.unwrap_or_default())
        };
        for (element, attribute, ours) in [
            ((TABLE, "calculation-settings"), None, true),
            (
                (TABLE, "calculation-settings"),
                Some((TABLE, "null-year")),
                true,
            ),
            (
                (TABLE, "calculation-settings"),
                Some((TABLE, "case-sensitive")),
                false,
            ),
            ((TEXT, "s"), None, true),
            ((TEXT, "s"), Some((TEXT, "c")), true),
            ((TEXT, "s"), Some((TABLE, "c")), false),
            ((TABLE, "table-cell"), Some((TABLE, "formula")), true),
            ((TABLE, "table-cell"), Some((TEXT, "formula")), false),
            ((TABLE, "table-cell"), Some((TABLE, "protected")), false),
            ((TEXT, "a"), None, false),
        ] {
            let key = key(element, attribute);
            assert_eq!(owned(&key), ours, "{key}");
        }
    }

    #[test]
    fn an_empty_sheet_still_has_a_column_and_a_row() {
        let xml = flat(&Document::default());
        // §3.2: both blocks are `oneOrMore` in the grammar. Omitting either is invalid even
        // though there is nothing to say.
        assert!(xml.contains("<table:table-column/>"), "{xml}");
        assert!(
            xml.contains("<table:table-row><table:table-cell/></table:table-row>"),
            "{xml}"
        );
    }

    /// The used rectangle is the whole grid, seventeen billion cells: four cells in must be four
    /// cells out, with two repeats between.
    #[test]
    fn the_far_corners_of_the_grid_are_four_cells_not_the_rectangle_between() {
        let mut doc = Document::default();
        let sheet = doc.sheet_mut(0).unwrap();
        let (last_row, last_col) = (crate::MAX_ROWS - 1, crate::MAX_COLS - 1);
        for (row, col) in [(0, 0), (0, last_col), (last_row, 0), (last_row, last_col)] {
            sheet.set(Pos::new(row, col), CellValue::Number(1.0));
        }
        let start = std::time::Instant::now();
        let xml = flat(&doc);
        assert!(
            xml.contains(&format!("table:number-rows-repeated=\"{}\"", last_row - 1)),
            "{xml}"
        );
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "{:?}",
            start.elapsed()
        );
    }

    /// `Sheet::rows_carrying` and [`carries`] are one rule spelled twice, and must agree.
    #[test]
    fn rows_carrying_is_carries_asked_row_by_row() {
        let mut doc = Document::default();
        let sheet = doc.sheet_mut(0).unwrap();
        sheet.set(Pos::new(0, 0), CellValue::Number(1.0));
        sheet.set(Pos::new(1, 2), CellValue::Text("t".into()));
        sheet.set(Pos::new(2, 2), CellValue::Number(2.0));
        sheet.set_formula(Pos::new(5, 1), "=1".into());
        sheet.set_kind(Pos::new(7, 0), crate::model::NumberKind::Date);
        sheet.set_format(Pos::new(9, 3), money());
        sheet.set_style(
            Pos::new(12, 0),
            crate::style::CellStyle {
                font_weight: Some("bold".into()),
                ..Default::default()
            },
        );
        sheet.set(Pos::new(20, 1), CellValue::Bool(true));
        sheet.set(Pos::new(21, 1), CellValue::Bool(false));

        let ranges = sheet.rows_carrying();
        let (rows, cols) = (sheet.used_rows(), sheet.used_cols());
        for row in 0..rows + 2 {
            let by_cell = (0..cols).any(|col| carries(sheet, Pos::new(row, col)));
            let by_range = ranges.iter().any(|range| range.contains(&row));
            assert_eq!(by_cell, by_range, "row {row}: {ranges:?}");
        }
    }

    #[test]
    fn a_rule_carries_its_blank_cells_inside_the_used_rectangle_and_no_further() {
        let mut doc = Document::default();
        let sheet = doc.sheet_mut(0).unwrap();
        sheet.set(Pos::new(0, 0), CellValue::Number(1.0));
        sheet.set(Pos::new(4, 2), CellValue::Number(2.0));
        let green = crate::style::CellStyle {
            background: Some("#00ff00".into()),
            ..Default::default()
        };
        // Excel's spelling of "column B": a million rows, of which five are written.
        sheet.set_rules(vec![crate::rule::Rule::over(
            Pos::new(0, 1),
            Pos::new(crate::MAX_ROWS - 1, 1),
            "[.A1]>0",
            green,
        )]);
        let ranges = sheet.rows_carrying();
        let (rows, cols) = (sheet.used_rows(), sheet.used_cols());
        for row in 0..rows {
            let by_cell = (0..cols).any(|col| carries(sheet, Pos::new(row, col)));
            let by_range = ranges.iter().any(|range| range.contains(&row));
            assert_eq!(by_cell, by_range, "row {row}: {ranges:?}");
        }
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0], 0..5);
        let xml = flat(&doc);
        assert_eq!(xml.matches("<style:map ").count(), 1, "{xml}");
        assert!(xml.matches("<table:table-row").count() <= 6, "{xml}");
    }

    #[test]
    fn blank_rows_and_cells_collapse_into_repeats() {
        let mut doc = Document::default();
        let sheet = doc.sheet_mut(0).unwrap();
        sheet.set(Pos::new(0, 0), CellValue::Number(1.0));
        sheet.set(Pos::new(500, 3), CellValue::Number(2.0));

        let xml = flat(&doc);
        // 499 blank rows between them, and 3 blank cells before the second value.
        assert!(xml.contains("table:number-rows-repeated=\"499\""), "{xml}");
        assert!(xml.contains("table:number-columns-repeated=\"3\""), "{xml}");
        // A 501-row sheet must not cost 501 row elements.
        assert!(xml.matches("<table:table-row").count() < 10, "{xml}");
    }

    #[test]
    fn a_sized_track_past_the_used_extent_is_still_declared() {
        let mut doc = Document::default();
        let sheet = doc.sheet_mut(0).unwrap();
        sheet.set(Pos::new(0, 0), CellValue::Number(1.0));
        sheet.set_col_width(4, Some("5cm".into()));

        // The declarations run to the last *sized* column, not to the last used one, or the
        // width would have no column to sit on. Loop C cannot check this — LibreOffice drops
        // a width outside its own used extent on the way back — so it is checked here.
        let xml = flat(&doc);
        assert!(
            xml.contains("<style:table-column-properties style:column-width=\"5cm\""),
            "{xml}"
        );
        assert!(
            xml.contains("<table:table-column table:number-columns-repeated=\"4\"/>"),
            "{xml}"
        );
        assert!(
            xml.contains("<table:table-column table:style-name=\"co0\"/>"),
            "{xml}"
        );
    }

    #[test]
    fn rows_that_repeat_past_the_content_are_still_declared() {
        let mut doc = Document::default();
        let sheet = doc.sheet_mut(0).unwrap();
        sheet.set(Pos::new(0, 0), CellValue::Number(1.0));
        sheet.set_print(Print {
            repeat_rows: Some((2, 3)),
            ..Print::default()
        });
        let back = super::super::read(flat(&doc).as_bytes()).unwrap();
        assert_eq!(back.sheets[0].print().repeat_rows, Some((2, 3)));
    }

    /// Two rules side by side, at different heights: a row has blank cells for its own only.
    #[test]
    fn a_row_has_no_blanks_for_a_rule_above_or_below_it() {
        let rule = |row, col| {
            crate::rule::Rule::over(
                Pos::new(row, col),
                Pos::new(row, col),
                "[.A1]>0",
                crate::style::CellStyle {
                    background: Some("#00ff00".into()),
                    ..Default::default()
                },
            )
        };
        let mut sheet = Sheet::new("S");
        sheet.set_rules(vec![rule(1, 2), rule(4, 6)]);
        let blanks = ruled_blanks(&sheet, &rule_ranges(&sheet));
        let cells: Vec<_> = blanks.into_iter().map(|b| (b.rows, b.cols)).collect();
        assert_eq!(cells, [(1..2, 2..3), (4..5, 6..7)]);
    }

    #[test]
    fn trailing_blank_cells_are_not_written_at_all() {
        let mut doc = Document::default();
        let sheet = doc.sheet_mut(0).unwrap();
        sheet.set(Pos::new(0, 9), CellValue::Number(1.0));
        sheet.set(Pos::new(1, 0), CellValue::Number(2.0));

        // Row 1 stops after its one cell rather than padding out to the sheet's width;
        // unmentioned is the same as empty (§3.3).
        let xml = flat(&doc);
        let row1 = xml
            .lines()
            .find(|l| l.contains("office:value=\"2\""))
            .unwrap();
        assert_eq!(row1.matches("<table:table-cell").count(), 1, "{row1}");
    }

    #[test]
    fn a_formula_keeps_its_cached_value() {
        let mut doc = Document::default();
        let sheet = doc.sheet_mut(0).unwrap();
        sheet.set(Pos::new(0, 0), CellValue::Number(30.0));
        sheet.set_formula(Pos::new(0, 0), "of:=SUM([.B1:.C1])".into());

        let xml = flat(&doc);
        // Both, always: an omitted cached value renders blank until recalculation (§4).
        assert!(
            xml.contains("table:formula=\"of:=SUM([.B1:.C1])\""),
            "{xml}"
        );
        assert!(xml.contains("office:value=\"30\""), "{xml}");
        assert!(xml.contains("xmlns:of=\"urn:oasis:names:tc:opendocument:xmlns:of:1.2\""));
    }

    #[test]
    fn characters_xml_cannot_carry_are_dropped_rather_than_emitted() {
        // A vertical tab is legal in a Rust String and has no representation in XML 1.0.
        // Writing it produces a file nothing can read back, including us.
        assert_eq!(esc("a\u{b}b"), "ab");
        assert_eq!(esc("<&\">"), "&lt;&amp;&quot;&gt;");
        assert_eq!(esc("keep\tthese\n"), "keep\tthese\n");
    }

    #[test]
    fn space_runs_are_written_explicitly_because_readers_collapse_them() {
        // A single interior space survives collapsing and stays readable.
        assert_eq!(paragraph("a b"), "a b");
        // Everything else would be eaten: runs, and either end of the line.
        assert_eq!(paragraph("a    b"), "a<text:s text:c=\"4\"/>b");
        assert_eq!(paragraph(" a"), "<text:s text:c=\"1\"/>a");
        assert_eq!(paragraph("a "), "a<text:s text:c=\"1\"/>");
        assert_eq!(paragraph("a\tb"), "a<text:tab/>b");
        assert_eq!(paragraph("<&"), "&lt;&amp;");
    }

    fn money() -> Format {
        let mut f = Format::new(Kind::Currency);
        f.push(Part::Number {
            decimals: 2,
            min_decimals: 2,
            min_int: 1,
            grouping: true,
            embedded: Vec::new(),
            display_factor: None,
        });
        f.push(Part::Currency(" \u{20ac}".into()));
        f
    }

    /// §5.3: one style per distinct format, and two cells sharing a format share a name.
    #[test]
    fn identical_formats_pool_into_one_style_and_different_ones_do_not() {
        let mut doc = Document::default();
        let mut percent = Format::new(Kind::Percentage);
        percent.push(Part::Number {
            decimals: 1,
            min_decimals: 1,
            min_int: 1,
            grouping: false,
            embedded: Vec::new(),
            display_factor: None,
        });
        let sheet = doc.sheet_mut(0).unwrap();
        for row in 0..3 {
            sheet.set(Pos::new(row, 0), CellValue::Number(1.0));
        }
        sheet.set_format(Pos::new(0, 0), money());
        sheet.set_format(Pos::new(1, 0), percent);
        sheet.set_format(Pos::new(2, 0), money());

        let xml = flat(&doc);
        assert_eq!(xml.matches("<style:style ").count(), 2, "{xml}");
        assert_eq!(xml.matches("table:style-name=\"ce0\"").count(), 2, "{xml}");
        assert_eq!(xml.matches("table:style-name=\"ce1\"").count(), 1, "{xml}");
        // The link from cell to format is the only construct ODF has (§5.3).
        assert!(
            xml.contains(
                "<style:style style:name=\"ce0\" style:family=\"table-cell\" \
                          style:data-style-name=\"N0\"/>"
            ),
            "{xml}"
        );
    }

    /// A formatted cell carries its display text, and the value beside it is untouched —
    /// the format is display only (§5.2).
    #[test]
    fn a_formatted_cell_carries_display_text_next_to_its_real_value() {
        let mut doc = Document::default();
        let sheet = doc.sheet_mut(0).unwrap();
        sheet.set(Pos::new(0, 0), CellValue::Number(1234.5));
        sheet.set_format(Pos::new(0, 0), money());

        let xml = flat(&doc);
        assert!(xml.contains("office:value=\"1234.5\""), "{xml}");
        assert!(xml.contains("<text:p>1,234.50 \u{20ac}</text:p>"), "{xml}");
    }

    /// The default style's locale and a page break each spell `fo:` with no styled cell beside them.
    #[test]
    fn a_locale_or_a_page_break_alone_declares_its_prefix() {
        let spoken = Document {
            locale: crate::locale::Locale::parse("de-DE"),
            ..Document::default()
        };
        let mut broken = Document::default();
        broken.sheet_mut(0).unwrap().set_print(Print {
            row_breaks: [1].into(),
            ..Print::default()
        });
        for (doc, spelled) in [(spoken, "fo:language"), (broken, "fo:break-before")] {
            let xml = flat(&doc);
            assert!(xml.contains(spelled), "{xml}");
            assert_eq!(xml.matches("xmlns:fo=").count(), 1, "{xml}");
        }
    }

    /// A document with no formats must not gain a style section or its namespaces (§1.4).
    #[test]
    fn a_document_without_formats_declares_no_style_namespaces() {
        let xml = flat(&Document::default());
        assert!(!xml.contains("automatic-styles"), "{xml}");
        assert!(!xml.contains("xmlns:number"), "{xml}");
    }

    #[test]
    fn the_package_starts_with_an_uncompressed_mimetype_entry() {
        let bytes = write_package(
            MIMETYPE,
            &content(
                &Document::default(),
                Form::Package,
                &HashSet::new(),
                None,
                &HashMap::new(),
            )
            .0,
            None,
            &[],
        )
        .unwrap();
        // Readers sniff this at a fixed offset without unzipping anything (§1.1): local
        // header is 30 bytes, then the name, then the raw media type. Compression method
        // (offset 8) must be 0 = stored, and the extra-field length (offset 28) zero.
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        assert_eq!(
            &bytes[8..10],
            &[0, 0],
            "mimetype must be stored, not deflated"
        );
        assert_eq!(
            &bytes[28..30],
            &[0, 0],
            "mimetype entry must carry no extra field"
        );
        assert_eq!(&bytes[30..38], b"mimetype");
        assert_eq!(&bytes[38..38 + MIMETYPE.len()], MIMETYPE.as_bytes());
    }
}
