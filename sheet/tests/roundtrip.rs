// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Loop C — round-trip differential against LibreOffice.
//!
//! The strictest of the three loops, and the only one that checks the *writer*. Reading
//! the spec tells you what is legal; only LibreOffice tells you what it does with it, and
//! the gap between those two is where a writer's bugs live.
//!
//! Both directions:
//!
//! * **out** — build a document, write it, have LO convert it, read LO's output back, and
//!   assert we get the same document. Catches everything we emit that LO drops, collapses
//!   or reinterprets.
//! * **back** — take an LO-authored file, read it, write it, convert *that*, read it back,
//!   and assert it still matches what we first read. Catches the writer losing something
//!   the reader understood.
//!
//! This is also the enforcement mechanism for the anti-bloat rule (doc/plan.md, rule 7): a
//! feature that does not survive this fails CI, so the feature line is defended by a
//! machine rather than by discipline.
//!
//! Needs `soffice` on `PATH`; skips with a notice without one.

use std::path::{Path, PathBuf};
use std::process::Command;

use grind_sheet::filter::Filter;
use grind_sheet::locale::Locale;
use grind_sheet::model::NumberKind;
use grind_sheet::numfmt::{Format, Kind, Map, Op, Part};
use grind_sheet::style::{self, CellStyle};
use grind_sheet::{CellValue, Document, Form, Pos, Print, Sheet};

/// The old positional vocabulary, as the [`grind_sheet::ChartSpec`] `add_chart` and `edit_chart`
/// take now — so a test says what its chart is in one line.
fn spec(
    kind: grind_sheet::ChartKind,
    categories: Option<&str>,
    series: &[(&str, Option<&str>)],
    x_axis: grind_sheet::ChartAxis,
    y_axis: grind_sheet::ChartAxis,
) -> grind_sheet::ChartSpec {
    grind_sheet::ChartSpec {
        categories: categories.map(str::to_owned),
        series: series
            .iter()
            .map(|(values, label)| ((*values).to_owned(), label.map(str::to_owned)))
            .collect(),
        x_axis,
        y_axis,
        ..grind_sheet::ChartSpec::new(kind)
    }
}

const DEFAULT_CHECKOUT: &str = "/home/florian/code/github.com/LibreOffice/core";

/// Calc's test data, under the checkout root. `GRIND_LO_CORPUS` names the **root**
/// rather than this directory, because the suite's two applications need two corpora out
/// of one clone — Writer's lives at `sw/qa`.
const CORPUS: &str = "sc/qa/unit/data";

/// How many corpus documents the "back" direction takes. Each soffice conversion is
/// seconds, so this is a sample rather than the whole corpus — loop A already reads all
/// 361, and what is under test here is the writer, which does not vary per file.
const SAMPLE: usize = 20;

/// Skip corpus documents bigger than this, measured as rows × columns. A cell-by-cell
/// comparison over a sheet the size of a whole grid is not a better test, only a slower one.
const MAX_COMPARED_CELLS: u64 = 200_000;

// --- driving LibreOffice ---------------------------------------------------------------

/// A scratch directory that cleans itself up.
struct Lab {
    dir: PathBuf,
}

impl Lab {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("sheet-loop-c-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("in")).unwrap();
        std::fs::create_dir_all(dir.join("out")).unwrap();
        Self { dir }
    }

    fn input(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.dir.join("in").join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// Convert every staged input to flat XML in **one** soffice invocation.
    ///
    /// One invocation because startup dominates: a couple of seconds each time, against
    /// milliseconds per document once it is up. The private `UserInstallation` profile is
    /// not optional — without it this fights the developer's own running LibreOffice for
    /// the profile lock and either blocks or silently does nothing.
    fn convert(&self, inputs: &[PathBuf]) -> PathBuf {
        let out = self.dir.join("out");
        let status = Command::new("soffice")
            .arg("--headless")
            .arg(format!(
                "-env:UserInstallation=file://{}",
                self.dir.join("profile").display()
            ))
            .args(["--convert-to", "fods", "--outdir"])
            .arg(&out)
            .args(inputs)
            .status()
            .expect("soffice failed to start");
        assert!(status.success(), "soffice exited with {status}");
        out
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn have_soffice() -> bool {
    Command::new("soffice")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Read back what LO produced for one staged input, by name.
fn converted(out: &Path, input: &Path) -> Document {
    let name = input.file_stem().unwrap().to_str().unwrap();
    let path = out.join(format!("{name}.fods"));
    assert!(
        path.exists(),
        "LibreOffice produced no output for {}: it could not open what we wrote",
        input.display()
    );
    grind_sheet::read_file(&path).unwrap_or_else(|e| panic!("re-reading {}: {e}", path.display()))
}

// --- comparison ------------------------------------------------------------------------

/// Are these the same value, to the precision LibreOffice is capable of preserving?
///
/// The one loosening in this loop, named here rather than hidden in a tolerance constant.
/// LO writes every ODF double at 15 significant digits, where a double needs 17 to
/// round-trip (doc/ods-format.md §3.4, citing `sal/rtl/math.cxx:364-366` — LO's own reader
/// special-cases the `DBL_MAX` its writer mangles). Comparing exactly here would not be a
/// stricter test of our writer; it would be a test of LibreOffice's, and one it fails on
/// `1/3`. Everything else compares exactly.
///
/// The tolerance follows from the 15 digits: rounding there costs up to half an ulp at
/// that precision, which is a relative 5e-15 when the leading digit is 1. `1e-14` is that
/// with one factor of two in hand — still four orders of magnitude tighter than any real
/// writer bug, which loses a digit or a decimal point rather than a fifteenth place.
fn same(a: &CellValue, b: &CellValue) -> bool {
    match (a, b) {
        (CellValue::Number(x), CellValue::Number(y)) => {
            x == y || (x - y).abs() <= 1e-14 * x.abs().max(y.abs())
        }
        _ => a == b,
    }
}

/// Every way two documents differ, as sentences. Not `assert_eq!` on the whole document:
/// the interesting output is *which cell* moved, and a `Debug` dump of two sheets is not
/// something anyone reads.
fn differences(label: &str, want: &Document, got: &Document) -> Vec<String> {
    let mut out = Vec::new();
    if want.sheets.len() != got.sheets.len() {
        out.push(format!(
            "{label}: {} sheets in, {} out",
            want.sheets.len(),
            got.sheets.len()
        ));
        return out;
    }
    // §5.11 names, which are document-level rather than per-sheet.
    if want.names != got.names {
        out.push(format!(
            "{label}: names {:?}, back as {:?}",
            want.names, got.names
        ));
    }
    // The epoch (§3.4 `HOST-NULL-DATE`), which changes what every serial number *means* —
    // a document that came back with a different one has silently moved all its dates.
    if (want.null_date, want.null_year) != (got.null_date, got.null_year) {
        out.push(format!(
            "{label}: epoch {:?}, back as {:?}",
            (want.null_date, want.null_year),
            (got.null_date, got.null_year)
        ));
    }
    // The document's own locale (`doc/ods-format.md` §5.2), which decides how every unmarked
    // number in it reads — a document that came back without it has changed every such number.
    // Compared where the document *states* one: LibreOffice gives a document that states none
    // its own machine's locale on save (measured, this loop), which is the oracle filling in a
    // default rather than the document losing anything — and what every cell *shows* is
    // compared below regardless.
    if want.locale.is_some() && want.locale != got.locale {
        out.push(format!(
            "{label}: locale {:?}, back as {:?}",
            want.locale, got.locale
        ));
    }
    if want.default_font_size != got.default_font_size {
        out.push(format!(
            "{label}: default font size {:?}, back as {:?}",
            want.default_font_size, got.default_font_size
        ));
    }
    for (i, (w, g)) in want.sheets.iter().zip(&got.sheets).enumerate() {
        if w.name != g.name {
            out.push(format!(
                "{label}: sheet {i} named {:?}, back as {:?}",
                w.name, g.name
            ));
        }
        // Checkboxes, exactly — the cell each is drawn in and the cell it is linked to. A name
        // is compared where the document gave one: LibreOffice names an unnamed control
        // `unnamedN` (measured, `doc/ods-format.md` §3.5), which is the oracle filling in a
        // default rather than the document losing anything.
        let unnamed = |sheet: &Sheet, other: &Sheet| -> Vec<(Pos, grind_sheet::Checkbox)> {
            sheet
                .checkboxes()
                .map(|(pos, c)| {
                    let mut c = c.clone();
                    if other.checkbox(pos).is_some_and(|o| o.name.is_none()) {
                        c.name = None;
                    }
                    (pos, c)
                })
                .collect()
        };
        if unnamed(w, w) != unnamed(g, w) {
            out.push(format!(
                "{label}: sheet {i} checkboxes {:?}, back as {:?}",
                w.checkboxes().collect::<Vec<_>>(),
                g.checkboxes().collect::<Vec<_>>()
            ));
        }
        // Comments. A date only where the document gave one: LibreOffice dates the others with the
        // moment it opened the file (measured, `doc/ods-format.md` §3.9).
        let dated = |sheet: &Sheet, other: &Sheet| -> Vec<(Pos, grind_sheet::Comment)> {
            let undated = |(pos, c): (Pos, &grind_sheet::Comment)| {
                let mut c = c.clone();
                if other.comment(pos).is_some_and(|o| o.date.is_none()) {
                    c.date = None;
                }
                (pos, c)
            };
            sheet.comments().map(undated).collect()
        };
        if dated(w, w) != dated(g, w) {
            out.push(format!(
                "{label}: sheet {i} comments {:?}, back as {:?}",
                w.comments().collect::<Vec<_>>(),
                g.comments().collect::<Vec<_>>()
            ));
        }
        if !grind_sheet::validation::same(w.validations(), g.validations()) {
            let only = |a: &Sheet, b: &Sheet| {
                let mut all = a.validations().to_vec();
                all.retain(|v| !b.validations().contains(v));
                all
            };
            out.push(format!(
                "{label}: sheet {i} accepts {:#?}, back as {:#?}",
                only(w, g),
                only(g, w)
            ));
        }
        // Links in cells' text (`doc/ods-format.md` §3.10): the characters and the addresses.
        if w.links().ne(g.links()) {
            out.push(format!(
                "{label}: sheet {i} links {:?}, back as {:?}",
                w.links().collect::<Vec<_>>(),
                g.links().collect::<Vec<_>>()
            ));
        }
        // Conditional-format rules (`doc/conditional-format.md`): the same rules, and on every cell
        // two of them share, the same one first. The file states no order between rules that
        // never meet on a cell (`doc/ods-format.md` §3.6), so that order is not compared.
        let sorted = |sheet: &Sheet| {
            let mut rules: Vec<String> = sheet.rules().iter().map(|r| format!("{r:?}")).collect();
            rules.sort();
            rules
        };
        let order = |sheet: &Sheet, pos: Pos| -> Vec<String> {
            sheet
                .rules()
                .iter()
                .filter(|r| r.covers(pos))
                .map(|r| format!("{r:?}"))
                .collect()
        };
        let shared = w.rules().iter().flat_map(|r| &r.ranges).flat_map(|(a, b)| {
            (a.row..=b.row.min(a.row + 50)).flat_map(move |row| {
                (a.col..=b.col.min(a.col + 50)).map(move |col| Pos::new(row, col))
            })
        });
        let misordered = shared
            .into_iter()
            .find(|pos| order(w, *pos) != order(g, *pos));
        if sorted(w) != sorted(g) || misordered.is_some() {
            out.push(format!(
                "{label}: sheet {i} rules {:?}, back as {:?}",
                w.rules(),
                g.rules()
            ));
        }
        // Merged ranges, exactly: a merge LibreOffice drops or moves draws a heading over the
        // wrong cells.
        if w.merges().collect::<Vec<_>>() != g.merges().collect::<Vec<_>>() {
            out.push(format!(
                "{label}: sheet {i} merges {:?}, back as {:?}",
                w.merges().collect::<Vec<_>>(),
                g.merges().collect::<Vec<_>>()
            ));
        }
        if w.matrices().collect::<Vec<_>>() != g.matrices().collect::<Vec<_>>() {
            out.push(format!(
                "{label}: sheet {i} array formulas {:?}, back as {:?}",
                w.matrices().collect::<Vec<_>>(),
                g.matrices().collect::<Vec<_>>()
            ));
        }
        // §5.4, compared as the measurement rather than as the string: LibreOffice respells
        // every length in centimetres and quantises it to 1/100 mm, so `2.5cm` comes back
        // `2.499cm`.
        //
        // Within the used extent only, and for the same reason number formats are compared
        // as display text rather than as a struct: outside it, a width is not something the
        // *document* says. ODF has no way to declare a column without declaring its width,
        // so an LO file spells its own default across every unused column to the sheet's
        // edge, and LO drops those again on the way back. Asserting there would test which
        // widths LibreOffice considers worth writing. A sized column past the content is
        // still written — `a_sized_track_past_the_used_extent_is_still_declared` in
        // `odf::write` is what holds that.
        for (col, width) in w.col_widths().filter(|(c, _)| *c < w.used_cols()) {
            if !same_length(width, g.col_width(col)) {
                out.push(format!(
                    "{label}: sheet {i} column {col} was {width:?} wide, back as {:?}",
                    g.col_width(col)
                ));
            }
        }
        for (row, height) in w.row_heights() {
            if w.row_measured(row) {
                if !g.row_measured(row) {
                    out.push(format!(
                        "{label}: sheet {i} row {row} measured its content, back as chosen"
                    ));
                }
                continue;
            }
            if !same_length(height, g.row_height(row)) {
                out.push(format!(
                    "{label}: sheet {i} row {row} was {height:?} high, back as {:?}",
                    g.row_height(row)
                ));
            }
        }
        // §9.4. Compared as the model rather than as XML, since the range address has
        // several legal spellings and LO picks its own.
        if w.filter() != g.filter() {
            out.push(format!(
                "{label}: sheet {i} filter was {:?}, back as {:?}",
                w.filter(),
                g.filter()
            ));
        }
        // What prints (§3.8). The page style is not compared: LibreOffice gives every sheet one.
        let mut print = g.print().clone();
        print.page.clone_from(&w.print().page);
        if *w.print() != print {
            out.push(format!(
                "{label}: sheet {i} prints {:?}, back as {print:?}",
                w.print()
            ));
        }
        out.extend(chart_differences(label, i, w, g));
        let rows = w.used_rows().max(g.used_rows());
        let cols = w.used_cols().max(g.used_cols());
        for row in 0..rows {
            for col in 0..cols {
                let pos = Pos::new(row, col);
                if !same(&w.get(pos), &g.get(pos)) {
                    out.push(format!(
                        "{label}: sheet {i} r{row}c{col} was {:?}, back as {:?}",
                        w.get(pos),
                        g.get(pos)
                    ));
                }
                if w.formula(pos) != g.formula(pos) {
                    out.push(format!(
                        "{label}: sheet {i} r{row}c{col} formula was {:?}, back as {:?}",
                        w.formula(pos),
                        g.formula(pos)
                    ));
                }
                // §4.3.2/§4.3.3: a date and a time are Numbers, so a lost `NumberKind` is
                // invisible to `same` above — and is exactly how a date document comes back
                // as a column of five-digit integers.
                if w.kind(pos) != g.kind(pos) {
                    out.push(format!(
                        "{label}: sheet {i} r{row}c{col} kind was {:?}, back as {:?}",
                        w.kind(pos),
                        g.kind(pos)
                    ));
                }
                // §5, compared as the text the user sees rather than as a `Format` struct.
                // Style *names* are LibreOffice's to renumber, and the struct is one step
                // too literal in the other direction: a date cell we write with no format of
                // its own comes back carrying the ISO date style the writer supplies for it,
                // which is not a difference in what the document says. What must not change
                // is the rendering.
                if !same_style(w.style(pos), g.style(pos)) {
                    out.push(format!(
                        "{label}: sheet {i} r{row}c{col} style was {:?}, back as {:?}",
                        w.style(pos),
                        g.style(pos)
                    ));
                }
                let (before, after) = (shown(w, pos, want), shown(g, pos, got));
                if before != after {
                    out.push(format!(
                        "{label}: sheet {i} r{row}c{col} displayed {before:?}, back as \
                         {after:?}"
                    ));
                }
                if out.len() > 20 {
                    out.push(format!("{label}: ... and more"));
                    return out;
                }
            }
        }
    }
    out
}

/// Every chart on one sheet, compared as what it *says* rather than as XML
/// (`doc/chart-format.md`). Ranges by the cells they name ([`range_key`]), since LibreOffice
/// respells every one absolute (`$A$2`); the frame at [`same_length`]'s tolerance; a direction
/// only on a pie, the one kind given one.
fn chart_differences(label: &str, i: usize, w: &Sheet, g: &Sheet) -> Vec<String> {
    let mut out = Vec::new();
    if w.charts().len() != g.charts().len() {
        out.push(format!(
            "{label}: sheet {i} had {} charts, back with {}",
            w.charts().len(),
            g.charts().len()
        ));
        return out;
    }
    for (n, (a, b)) in w.charts().iter().zip(g.charts()).enumerate() {
        let mut say = |what: &str, want: String, got: String| {
            if want != got {
                out.push(format!(
                    "{label}: sheet {i} chart {n} {what} was {want}, back as {got}"
                ));
            }
        };
        say("kind", format!("{:?}", a.kind), format!("{:?}", b.kind));
        say(
            "categories",
            format!("{:?}", a.categories.as_deref().map(range_key)),
            format!("{:?}", b.categories.as_deref().map(range_key)),
        );
        say(
            "axes",
            format!("{:?}", (&a.x_axis, &a.y_axis)),
            format!("{:?}", (&b.x_axis, &b.y_axis)),
        );
        say(
            "title and legend",
            format!("{:?}", (&a.title, a.legend)),
            format!("{:?}", (&b.title, b.legend)),
        );
        say(
            "stacking",
            format!("stacked {}", a.stacked),
            format!("stacked {}", b.stacked),
        );
        if a.kind == grind_sheet::ChartKind::Pie {
            say(
                "direction",
                format!("clockwise {}", a.clockwise),
                format!("clockwise {}", b.clockwise),
            );
        } else {
            say(
                "direction",
                format!("reversed {}", a.reversed),
                format!("reversed {}", b.reversed),
            );
        }
        let frame =
            |c: &grind_sheet::Chart| [c.x.clone(), c.y.clone(), c.width.clone(), c.height.clone()];
        for (want, got) in frame(a).iter().zip(frame(b)) {
            if !same_length(want, Some(&got)) {
                say(
                    "frame",
                    format!("{:?}", frame(a)),
                    format!("{:?}", frame(b)),
                );
                break;
            }
        }
        say(
            "series count",
            a.series.len().to_string(),
            b.series.len().to_string(),
        );
        for (s, (x, y)) in a.series.iter().zip(&b.series).enumerate() {
            let what = format!("series {s}");
            say(
                &what,
                format!(
                    "{:?}",
                    (range_key(&x.values), x.label.as_deref().map(range_key))
                ),
                format!(
                    "{:?}",
                    (range_key(&y.values), y.label.as_deref().map(range_key))
                ),
            );
            // The colours are what `doc/chart-format.md`'s Colour section measured LibreOffice
            // ignoring, and an override that comes back as the default (or the reverse) is
            // the same loss seen from this side.
            let colours = |series: &grind_sheet::ChartSeries| {
                let mut points = series.point_colors.clone();
                while points.last() == Some(&None) {
                    points.pop();
                }
                (series.color.clone(), points)
            };
            say(
                &format!("{what} colours"),
                format!("{:?}", colours(x)),
                format!("{:?}", colours(y)),
            );
            say(
                &format!("{what} kind"),
                format!("{:?}", x.kind),
                format!("{:?}", y.kind),
            );
            // A series' literal name is not compared: LibreOffice 26.8 reads no
            // `loext:label-string`, its own included (`doc/chart-format.md`, Area).
        }
    }
    out
}

/// A chart's stored range, as the cells it names — `Sheet1.A2:Sheet1.A5` and LibreOffice's
/// `Sheet1.$A$2:.$A$5` are the same key, and one cell is a range of itself.
fn range_key(addr: &str) -> String {
    let Ok(reference) = grind_sheet::a1::parse_bracketed(&format!("[{addr}]")) else {
        return format!("unparsed {addr:?}");
    };
    let end = reference
        .end
        .clone()
        .unwrap_or_else(|| reference.start.clone());
    let sheet = reference.start.sheet.clone();
    let cell = |c: &grind_sheet::formula::lex::CellRef| {
        (c.row.map(|r| r.index), c.col.map(|col| col.index))
    };
    format!("{sheet:?} {:?}:{:?}", cell(&reference.start), cell(&end))
}

/// The same length, in millimetres, to within LibreOffice's own quantisation.
///
/// A tenth of a millimetre: LO stores lengths in 1/100 mm and rounds to three decimal places
/// of a centimetre, so `0.9in` (22.86 mm) comes back as `2.286cm` and `21pt` as `0.741cm`.
fn same_length(want: &str, got: Option<&str>) -> bool {
    match (style::length_mm(want), got.and_then(style::length_mm)) {
        (Some(a), Some(b)) => (a - b).abs() < 0.1,
        _ => false,
    }
}

/// Are these the same cell style, allowing for LibreOffice's own normalisation?
///
/// The one place styles are not compared as written, and for a measured reason
/// (doc/ods-format.md §5.4): LO converts a border width to its internal unit and back, so
/// `0.5pt` returns as `0.51pt`, and an indent comes back in the machine's own unit. Everything
/// else about a border — the line style, the colour
/// — and every other property must come back exactly.
fn same_style(a: Option<&CellStyle>, b: Option<&CellStyle>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return a.is_none() && b.is_none();
    };
    let borders = a.borders.iter().zip(&b.borders).all(|(a, b)| {
        match (
            a.as_deref().and_then(style::border_parts),
            b.as_deref().and_then(style::border_parts),
        ) {
            (Some((wa, sa, ca)), Some((wb, sb, cb))) => {
                (wa - wb).abs() < 0.05 && sa == sb && ca == cb
            }
            _ => a == b,
        }
    });
    // An indent is a length LibreOffice respells in the converting machine's unit — `0.5cm`
    // back as `0.1965in` (measured, this loop) — so it is compared as the length it is.
    // A tenth of a millimetre either way: the same step converted on a cm machine came back
    // `0.265cm` and on an inch machine `0.1in`, which is 0.11mm apart.
    let indents = match (a.indent_mm(), b.indent_mm()) {
        (Some(x), Some(y)) => (x - y).abs() < 0.15,
        (x, y) => x == y,
    };
    borders
        && indents
        && CellStyle {
            borders: Default::default(),
            indent: None,
            ..a.clone()
        } == CellStyle {
            borders: Default::default(),
            indent: None,
            ..b.clone()
        }
}

/// What a cell displays: through its number format, or through the plain spelling of its
/// value when it has none.
fn shown(sheet: &Sheet, pos: Pos, doc: &Document) -> String {
    match sheet.format(pos) {
        // And the colour the format draws it in — a red negative is red in both or neither.
        Some(format) => {
            let value = sheet.get(pos);
            let text = format.render(&value, doc.null_date);
            match format.color_of(&value) {
                Some(color) => format!("{text} in {color}"),
                None => text,
            }
        }
        None => grind_sheet::numfmt::general(&sheet.get(pos), sheet.kind(pos), doc.null_date),
    }
}

// --- direction "out": ours -> LibreOffice -> ours ---------------------------------------

/// One named document to push through LO, built cell by cell.
fn case(name: &str, cells: &[(u32, u32, CellValue)]) -> (String, Document) {
    let mut doc = Document {
        sheets: vec![Sheet::new("Data")],
        ..Default::default()
    };
    let sheet = doc.sheet_mut(0).unwrap();
    for (row, col, value) in cells {
        sheet.set(Pos::new(*row, *col), value.clone());
    }
    (name.to_owned(), doc)
}

/// Dates and times — §4.3.2, §4.3.3, and the reason [`Sheet::kind`] exists.
///
/// A date is stored as a Number, so every one of these cells would survive `same()` as a
/// bare float. The check that matters is the `NumberKind` beside it: if LibreOffice gets a
/// serial number where the document meant a date, the user sees 30347 instead of a date and
/// the feature is not real.
fn dates() -> (String, Document) {
    let e = grind_sheet::formula::date::DEFAULT_NULL_DATE;
    let day = |y, m, d| grind_sheet::formula::date::serial(y, m, d, e).unwrap();

    let mut doc = Document {
        sheets: vec![Sheet::new("Data")],
        ..Default::default()
    };
    let sheet = doc.sheet_mut(0).unwrap();
    for (row, col, value, kind) in [
        (0, 0, day(1983, 1, 31), NumberKind::Date),
        // The epoch itself, and the day either side of it — where an off-by-one lands.
        (0, 1, day(1899, 12, 30), NumberKind::Date),
        (0, 2, day(1899, 12, 31), NumberKind::Date),
        // Before the epoch: a negative serial, which §4.3.3 says evaluators *may* support
        // and which the corpus contains.
        (0, 3, day(1899, 1, 1), NumberKind::Date),
        // 1900 is not a leap year here; a reader that thinks it is lands a day out.
        (0, 4, day(1900, 3, 1), NumberKind::Date),
        // A date carrying a time is a DateTime (§4.3.4) and takes the combined spelling.
        (1, 0, day(2026, 8, 16) + 0.5, NumberKind::Date),
        (2, 0, 0.5, NumberKind::Time),
        (2, 1, 0.0, NumberKind::Time),
        // Sub-second precision, and a duration longer than a day — both real corpus cells
        // and both things a naive formatter quietly rounds away.
        (
            2,
            2,
            (5.0 * 3600.0 + 35.0 * 60.0 + 31.2) / 86_400.0,
            NumberKind::Time,
        ),
        (2, 3, 1.40625, NumberKind::Time),
    ] {
        sheet.set(Pos::new(row, col), CellValue::Number(value));
        sheet.set_kind(Pos::new(row, col), kind);
    }
    ("dates".to_owned(), doc)
}

/// Number formats — §5.2, and the phase that makes a date print as a date.
///
/// Every family in the Small Group's reach, each on a cell whose *value* also has to
/// survive: a format that comes back changed shows the user something else, and a format
/// that comes back attached to a different cell is worse.
fn formats() -> (String, Document) {
    let mut doc = Document {
        sheets: vec![Sheet::new("Data")],
        ..Default::default()
    };
    let epoch = doc.null_date;

    let number = |decimals, min_decimals, grouping| {
        let mut f = Format::new(Kind::Number);
        f.push(Part::Number {
            decimals,
            min_decimals,
            min_int: 1,
            grouping,
            embedded: Vec::new(),
            display_factor: None,
        });
        f
    };
    let mut percent = Format::new(Kind::Percentage);
    percent.push(Part::Number {
        decimals: 1,
        min_decimals: 1,
        min_int: 1,
        grouping: false,
        embedded: Vec::new(),
        display_factor: None,
    });
    percent.push(Part::Text("%".into()));

    // §5.1's two-branch currency: the style itself is the negative case, spelling its own
    // minus, and a `style:map` switches to the plain one at zero and above. Both cells below
    // wear it, so the file has to carry the branch *and* apply the right one to each.
    let mut plain = Format::new(Kind::Currency);
    plain.push(Part::Number {
        decimals: 2,
        min_decimals: 2,
        min_int: 1,
        grouping: true,
        embedded: Vec::new(),
        display_factor: None,
    });
    plain.push(Part::Text("\u{a0}".into()));
    plain.push(Part::Currency("\u{20ac}".into()));
    let mut currency = Format::new(Kind::Currency);
    currency.push(Part::Text("-".into()));
    currency.parts.extend(plain.parts.iter().cloned());
    currency.maps.push(Map {
        op: Op::Ge,
        value: "0".into(),
        format: plain,
    });

    // A date spelled the way a European locale spells it — the case that proves the format
    // is carried rather than the value being re-derived from `office:date-value`.
    let mut date = Format::new(Kind::Date);
    date.push(Part::Day { long: true });
    date.push(Part::Text(".".into()));
    date.push(Part::Month {
        long: true,
        textual: false,
    });
    date.push(Part::Text(".".into()));
    date.push(Part::Year { long: true });

    let mut clock = Format::new(Kind::Time);
    clock.push(Part::Hours { long: true });
    clock.push(Part::Text(":".into()));
    clock.push(Part::Minutes { long: true });
    clock.push(Part::Text(" ".into()));
    clock.push(Part::AmPm);

    // The same shape of format in another locale: `1.234,50` rather than `1,234.50`, from
    // the same parts. Loop C compares what the cell *displays*, so a lost locale fails here.
    let german = number(2, 2, true).in_locale(Locale::parse("de-DE"));
    let mut thousands = Format::new(Kind::Number);
    thousands.push(Part::Number {
        decimals: 0,
        min_decimals: 0,
        min_int: 1,
        grouping: true,
        embedded: Vec::new(),
        display_factor: Some(1000),
    });

    let mut days = number(2, 0, false);
    days.push(Part::Text(" days".into()));

    let code = |code| grind_sheet::numfmt::of_code(code).format.unwrap();

    let sheet = doc.sheet_mut(0).unwrap();
    let cells: Vec<(CellValue, Option<NumberKind>, Format)> = vec![
        (CellValue::Number(1234.5), None, german),
        (CellValue::Number(1234.5), None, number(2, 2, true)),
        // The same family with different attributes: two styles, not one, and a pool that
        // conflates them shows one of the cells the wrong number of digits.
        (CellValue::Number(1234.5), None, number(0, 0, false)),
        (CellValue::Number(0.075), None, percent),
        (CellValue::Number(-19.99), None, currency.clone()),
        (CellValue::Number(19.99), None, currency),
        (
            CellValue::Number(grind_sheet::formula::date::serial(2026, 8, 16, epoch).unwrap()),
            Some(NumberKind::Date),
            date,
        ),
        (CellValue::Number(0.5), Some(NumberKind::Time), clock),
        // A table in thousands: 26232074.6 shows as 26,232.
        (CellValue::Number(26_232_074.6), None, thousands),
        // A typed duration's format: up to two decimals and a unit, `7 days` and `2.17 days`.
        (CellValue::Number(7.0), None, days.clone()),
        (CellValue::Number(2.0 + 4.0 / 24.0), None, days),
        // Time that counts past a day, from each unit it can start at, and below zero.
        (
            CellValue::Number(1.5625),
            Some(NumberKind::Time),
            code("[h]:mm"),
        ),
        (
            CellValue::Number(-1.5625),
            Some(NumberKind::Time),
            code("[h]:mm:ss"),
        ),
        (
            CellValue::Number(1.5625),
            Some(NumberKind::Time),
            code("[mm]:ss"),
        ),
        (
            CellValue::Number(0.5),
            Some(NumberKind::Time),
            code("[s].00"),
        ),
        (CellValue::Number(3.75), None, code("# ?/?")),
        (CellValue::Number(3.75), None, code("?/?")),
        (CellValue::Number(-1234.0625), None, code("#,##0 ??/??")),
        (CellValue::Number(0.5), None, code("# ??/16 \"in\"")),
        (CellValue::Number(3.0), None, code("# ?/8")),
    ];
    for (row, (value, kind, format)) in cells.into_iter().enumerate() {
        let pos = Pos::new(row as u32, 0);
        sheet.set(pos, value);
        if let Some(kind) = kind {
            sheet.set_kind(pos, kind);
        }
        sheet.set_format(pos, format);
    }
    // A formatted cell beside an unformatted one holding the same value: the style must not
    // spread sideways, which is the failure a repeated-cell optimisation introduces.
    sheet.set(Pos::new(0, 1), CellValue::Number(1234.5));

    ("formats".to_owned(), doc)
}

/// Cell styling — §5.1, and the half of phase 5 that is not about the value.
///
/// Deliberately no `fo:font-family`: LibreOffice replaces it with a `style:font-name`
/// pointing into `office:font-face-decls` (§5.4), so it is not something a document can
/// carry through unchanged and the model does not pretend otherwise.
fn styles() -> (String, Document) {
    let mut doc = Document {
        sheets: vec![Sheet::new("Data")],
        ..Default::default()
    };
    let sheet = doc.sheet_mut(0).unwrap();

    let header = CellStyle {
        font_weight: Some("bold".into()),
        background: Some("#ffff00".into()),
        align: Some("center".into()),
        ..Default::default()
    };
    let emphasis = CellStyle {
        font_style: Some("italic".into()),
        color: Some("#ff0000".into()),
        font_size: Some("14pt".into()),
        underline: Some("solid".into()),
        line_through: Some("solid".into()),
        ..Default::default()
    };
    let mut boxed = CellStyle {
        vertical_align: Some("middle".into()),
        wrap: Some("wrap".into()),
        indent: Some("0.5cm".into()),
        rotation: Some("45".into()),
        ..Default::default()
    };
    boxed.set_border(Some("0.5pt solid #000000".into()));
    // Edges that disagree, which is the case the `fo:border` shorthand cannot express.
    let mut ruled = CellStyle::default();
    ruled.borders[0] = Some("1pt solid #0000ff".into());
    ruled.borders[3] = Some("0.06pt dashed #00ff00".into());

    for (row, style) in [header, emphasis, boxed, ruled].into_iter().enumerate() {
        let pos = Pos::new(row as u32, 0);
        sheet.set(pos, CellValue::Text(format!("styled {row}")));
        sheet.set_style(pos, style);
    }
    // A styled cell that also carries a number format: one `style:style` holds both, and
    // the pool has to key on the pair or one of them is lost.
    let both = Pos::new(4, 0);
    sheet.set(both, CellValue::Number(0.5));
    sheet.set_format(
        both,
        Format {
            kind: Kind::Percentage,
            parts: vec![
                Part::Number {
                    decimals: 0,
                    min_decimals: 0,
                    min_int: 1,
                    grouping: false,
                    embedded: Vec::new(),
                    display_factor: None,
                },
                Part::Text("%".into()),
            ],
            locale: None,
            maps: Vec::new(),
            // A data style's own colour (`doc/ods-format.md` §5.2), beside the cell's bold.
            color: Some("#0000ff".into()),
            elapsed: false,
        },
    );
    sheet.set_style(
        both,
        CellStyle {
            font_weight: Some("bold".into()),
            ..Default::default()
        },
    );
    // The same styling on a second cell, so the pool is exercised rather than trusted.
    let twin = Pos::new(5, 0);
    sheet.set(twin, CellValue::Number(1.0));
    sheet.set_style(
        twin,
        CellStyle {
            font_weight: Some("bold".into()),
            ..Default::default()
        },
    );

    ("styles".to_owned(), doc)
}

/// Column widths and row heights (§5.4) — a `style:style` of family `table-column` or
/// `table-row`, named from the track declaration rather than from a cell.
///
/// Three units, because the model keeps the string the document wrote and LibreOffice
/// respells all of them in centimetres: what has to survive is the *measurement*, which is
/// why the comparison is in millimetres. A sized column past the last value is the case that
/// catches a writer bounding its declarations by the used extent.
fn tracks() -> (String, Document) {
    let mut doc = Document {
        sheets: vec![Sheet::new("Data")],
        ..Default::default()
    };
    let sheet = doc.sheet_mut(0).unwrap();
    for row in 0..3u32 {
        sheet.set(Pos::new(row, 0), CellValue::Text(format!("row {row}")));
    }
    sheet.set_col_width(0, Some("3.5cm".into()));
    sheet.set_col_width(1, Some("0.9in".into()));
    // Past the used extent: nothing is written in column E, and it is still 5cm wide.
    sheet.set_col_width(4, Some("5cm".into()));
    sheet.set_row_height(0, Some("14mm".into()));
    sheet.set_row_height(2, Some("21pt".into()));
    // A height that only measures the row, which LibreOffice measures again.
    sheet.set_row_measured(1, "8mm".into());
    ("tracks".to_owned(), doc)
}

/// Merged ranges: a heading across three columns, a block two rows tall, and a value in a
/// covered cell, which LibreOffice keeps out of sight rather than throwing away.
fn merged() -> (String, Document) {
    let mut doc = Document {
        sheets: vec![Sheet::new("Data")],
        ..Default::default()
    };
    let sheet = doc.sheet_mut(0).unwrap();
    sheet.set(Pos::new(1, 1), CellValue::Text("Heading".into()));
    sheet.set_merge(Pos::new(1, 1), Some(grind_sheet::Span { cols: 3, rows: 1 }));
    sheet.set(Pos::new(3, 3), CellValue::Text("tall".into()));
    sheet.set(Pos::new(4, 3), CellValue::Number(7.0));
    sheet.set_merge(Pos::new(3, 3), Some(grind_sheet::Span { cols: 1, rows: 3 }));
    sheet.set(Pos::new(6, 0), CellValue::Number(1.0));
    ("merged".to_owned(), doc)
}

/// What a sheet prints: some ranges, with a heading row and a column of names on every page; pages
/// that start where they are told to; and a sheet that stays off the paper.
fn printing() -> (String, Document) {
    let mut sheets = ["Ranges", "It's broken", "Notes"].map(Sheet::new);
    for sheet in &mut sheets {
        for (row, col) in (0..12).flat_map(|row| (0..6).map(move |col| (row, col))) {
            sheet.set(Pos::new(row, col), CellValue::Number((row * col).into()));
        }
    }
    let [ranges, broken, notes] = &mut sheets;
    ranges.set_print(Print {
        ranges: vec![
            (Pos::new(0, 0), Pos::new(5, 3)),
            (Pos::new(7, 1), Pos::new(11, 5)),
        ],
        repeat_rows: Some((0, 1)),
        repeat_cols: Some((0, 0)),
        ..Default::default()
    });
    broken.set_print(Print {
        ranges: vec![(Pos::new(1, 1), Pos::new(9, 4))],
        repeat_rows: Some((2, 2)),
        row_breaks: [4, 8].into(),
        col_breaks: [3].into(),
        ..Default::default()
    });
    notes.set_print(Print {
        withheld: true,
        ..Default::default()
    });
    let doc = Document {
        sheets: sheets.into(),
        ..Default::default()
    };
    ("printing".to_owned(), doc)
}

/// Array formulas: one filling a column, one in a single cell, one a short result leaves `#N/A`
/// in, each cell holding its element as the cached value.
fn arrays() -> (String, Document) {
    let mut doc = Document {
        sheets: vec![Sheet::new("Data")],
        ..Default::default()
    };
    let sheet = doc.sheet_mut(0).unwrap();
    for row in 0..4u32 {
        sheet.set(Pos::new(row, 0), CellValue::Number(f64::from(row + 1)));
        sheet.set(
            Pos::new(row, 1),
            CellValue::Number(f64::from(row + 1) * 10.0),
        );
        sheet.set(
            Pos::new(row, 2),
            CellValue::Number(f64::from((row + 1) * (row + 1)) * 10.0),
        );
    }
    sheet.set_formula(Pos::new(0, 2), "of:=[.A1:.A4]*[.B1:.B4]".into());
    sheet.set_matrix(Pos::new(0, 2), Some(grind_sheet::Span { cols: 1, rows: 4 }));
    sheet.set(Pos::new(0, 3), CellValue::Number(300.0));
    sheet.set_formula(Pos::new(0, 3), "of:=SUM([.A1:.A4]*[.B1:.B4])".into());
    sheet.set_matrix(Pos::new(0, 3), Some(grind_sheet::Span { cols: 1, rows: 1 }));
    sheet.set(Pos::new(0, 4), CellValue::Number(2.0));
    sheet.set(Pos::new(1, 4), CellValue::Number(4.0));
    sheet.set_formula(Pos::new(0, 4), "of:=[.A1:.A2]*2".into());
    sheet.set_matrix(Pos::new(0, 4), Some(grind_sheet::Span { cols: 1, rows: 2 }));
    sheet.set(Pos::new(0, 5), CellValue::Number(6.0));
    sheet.set_formula(
        Pos::new(0, 5),
        "of:=SUM({1;2|-3;4})+COUNTA({\"a\";TRUE})".into(),
    );
    sheet.set(Pos::new(0, 6), CellValue::Number(1.0));
    sheet.set(Pos::new(1, 6), CellValue::Number(3.0));
    sheet.set_formula(Pos::new(0, 6), "of:={1;2|3;4}".into());
    sheet.set_matrix(Pos::new(0, 6), Some(grind_sheet::Span { cols: 1, rows: 2 }));
    ("arrays".to_owned(), doc)
}

/// Checkboxes (`doc/ods-format.md` §3.5): one linked to a cell on its own sheet, one linked to
/// another sheet, and one holding its own state with a label.
fn checkboxes() -> (String, Document) {
    use grind_sheet::{Checkbox, Link};
    let mut doc = Document {
        sheets: vec![Sheet::new("List"), Sheet::new("Ticks")],
        ..Default::default()
    };
    let list = doc.sheet_mut(0).unwrap();
    list.set(Pos::new(0, 2), CellValue::Text("Pay rent".into()));
    list.set(Pos::new(0, 4), CellValue::Bool(true));
    list.set_checkbox(
        Pos::new(0, 1),
        Some(Checkbox {
            link: Some(Link {
                sheet: None,
                pos: Pos::new(0, 4),
            }),
            name: Some("Rent".into()),
            ..Default::default()
        }),
    );
    list.set_checkbox(
        Pos::new(1, 1),
        Some(Checkbox {
            link: Some(Link {
                sheet: Some("Ticks".into()),
                pos: Pos::new(1, 0),
            }),
            ..Default::default()
        }),
    );
    list.set_checkbox(
        Pos::new(2, 1),
        Some(Checkbox {
            checked: true,
            label: Some("Done".into()),
            ..Default::default()
        }),
    );
    doc.sheet_mut(1)
        .unwrap()
        .set(Pos::new(1, 0), CellValue::Bool(false));
    ("checkboxes".to_owned(), doc)
}

/// Comments (`doc/ods-format.md` §3.9): on a value, a formula, a blank past everything else and a
/// merge's covered cell; shown and not, signed and dated and neither.
fn comments() -> (String, Document) {
    use grind_sheet::Comment;
    let (name, mut doc) = case(
        "comments",
        &[
            (0, 0, CellValue::Number(4200.0)),
            (1, 0, CellValue::Text("Rent".into())),
            (2, 0, CellValue::Number(4200.0)),
        ],
    );
    let sheet = doc.sheet_mut(0).unwrap();
    sheet.set_formula(Pos::new(2, 0), "of:=SUM([.A1:.A1])".into());
    sheet.set_merge(Pos::new(4, 0), Some(grind_sheet::Span { cols: 2, rows: 1 }));
    let says = |text: &str| Comment {
        text: text.to_owned(),
        ..Comment::default()
    };
    let signed = Comment {
        author: Some("Ana & Ben".into()),
        date: Some("2026-03-04T05:06:07".into()),
        shown: true,
        ..says("Check  this\n\nwith <Ana>")
    };
    for (row, col, comment) in [
        (0, 0, signed),
        (1, 0, says("plain")),
        (2, 0, says("on a formula")),
        (4, 1, says("covered")),
        (8, 5, says("far")),
    ] {
        sheet.set_comment(Pos::new(row, col), Some(std::sync::Arc::new(comment)));
    }
    (name, doc)
}

/// Links in cells' text (`doc/ods-format.md` §3.10): the whole of one, two in one, one beginning
/// with a space, one after a run of spaces, one in a second line, and one to a place in the document.
fn links() -> (String, Document) {
    let text = |text: &str| CellValue::Text(text.into());
    let (name, mut doc) = case(
        "links",
        &[
            (0, 0, text("Tariffs")),
            (1, 0, text("é: one and two")),
            (2, 0, text("a  b\nsecond line")),
            (3, 0, text("back")),
        ],
    );
    let sheet = doc.sheet_mut(0).unwrap();
    let link = |chars, href: &str| grind_sheet::Hyperlink {
        chars,
        href: href.to_owned(),
    };
    let place = format!("#{}.A1", sheet.name);
    for (row, links) in [
        (0, vec![link(0..7, "https://example.org/?a=1&b=%20")]),
        (
            1,
            vec![
                link(2..6, "mailto:a@example.org"),
                link(11..14, "https://example.org/2"),
            ],
        ),
        (
            2,
            vec![
                link(3..4, "https://example.org/3"),
                link(5..11, "https://example.org/4"),
            ],
        ),
        (3, vec![link(0..4, &place)]),
    ] {
        sheet.set_links(Pos::new(row, 0), &links);
        assert_eq!(sheet.links_at(Pos::new(row, 0)), links);
    }
    (name, doc)
}

/// What cells accept (`doc/ods-format.md` §3.11): each condition with each message, one written from
/// a cell it is not on, one over cells holding things, and one past the data. A list without its
/// button is not here: LibreOffice reads the schema's word for it as one with.
fn validations() -> (String, Document) {
    use grind_sheet::validation::{Accepts, Listing, Message, Severity, Validation, placed};
    let (name, mut doc) = case(
        "validations",
        &[
            (0, 0, CellValue::Text("red".into())),
            (0, 5, CellValue::Number(3.0)),
            (1, 5, CellValue::Text("three".into())),
        ],
    );
    let sheet = doc.sheet_mut(0).unwrap();
    let place = format!("[${}.$F$1:.$F$2]", sheet.name);
    let message = |title: &str, text: &str| {
        Some(Message {
            title: title.into(),
            text: text.into(),
            shown: true,
        })
    };
    for (col, condition) in [
        r#"cell-content-is-in-list("red";"2.5";"a;b";"say ""x""")"#.to_owned(),
        format!("cell-content-is-in-list({place})"),
        "cell-content-is-whole-number() and cell-content-is-between(1,MAX(5;[.$F$1]))".into(),
        "cell-content-is-decimal-number() and cell-content()!=[.F1]".into(),
        "cell-content-is-date() and cell-content()>=46023".into(),
        "cell-content-is-time() and cell-content()<0.5".into(),
        "cell-content-text-length-is-not-between(2,5)".into(),
        "cell-content-text-length()<=5".into(),
        "is-true-formula([.B1]>[.$F$1])".into(),
        String::new(),
    ]
    .into_iter()
    .enumerate()
    {
        let col = col as u32;
        let accepts = Accepts::from_odf(&condition);
        assert!(!matches!(accepts, Accepts::Unread(_)), "{condition}");
        let base = Pos::new(1, 1);
        let rule = Validation {
            base,
            // LibreOffice forgets it of a rule that accepts anything.
            allow_empty: col % 2 == 0 || condition.is_empty(),
            listing: match col {
                1 => Listing::Sorted,
                _ => Listing::Unsorted,
            },
            help: (col % 3 == 0)
                .then(|| message("Help & more", "one\ntwo"))
                .flatten(),
            error: message("", if col == 4 { "" } else { "No." }),
            severity: match col {
                2 => Severity::Warning,
                3 => Severity::Information,
                _ => Severity::Stop,
            },
            ..Validation::over(Pos::new(0, col), Pos::new(3, col), accepts)
        };
        let held = placed(sheet.validations(), rule);
        sheet.set_validations(held);
    }
    let far = Accepts::from_odf("is-true-formula([.B1]>0)");
    let far = Validation::over(Pos::new(20, 2), Pos::new(4000, 3), far);
    let held = placed(sheet.validations(), far);
    sheet.set_validations(held);
    (name, doc)
}

/// Conditional-format rules (`doc/conditional-format.md`): two on one cell, whose order is the
/// whole question, and one over two ranges with a relative reference written from its base.
fn rules() -> (String, Document) {
    use grind_sheet::rule::Rule;
    use grind_sheet::style::CellStyle;
    let fill = |colour: &str| CellStyle {
        background: Some(colour.into()),
        ..CellStyle::default()
    };
    let mut doc = Document {
        sheets: vec![Sheet::new("Checklist")],
        ..Default::default()
    };
    let sheet = doc.sheet_mut(0).unwrap();
    for row in 0..6 {
        sheet.set(Pos::new(row, 0), CellValue::Text(format!("Item {row}")));
        sheet.set(Pos::new(row, 1), CellValue::Text("note".into()));
        sheet.set(Pos::new(row, 4), CellValue::Bool(row % 2 == 0));
    }
    sheet.set_rules(vec![
        Rule::over(Pos::new(0, 0), Pos::new(0, 0), "[.$E1]", fill("#ff0000")),
        Rule {
            ranges: vec![
                (Pos::new(0, 0), Pos::new(2, 1)),
                (Pos::new(4, 0), Pos::new(5, 1)),
            ],
            base: Pos::new(0, 0),
            condition: "[.$E1]=TRUE()".into(),
            style: CellStyle {
                font_weight: Some("bold".into()),
                ..fill("#97e8ca")
            },
        },
    ]);
    ("rules".to_owned(), doc)
}

/// Rules past the data (`doc/ods-format.md` §3.6): below it, over a whole column, a whole row and
/// blanks far away, and on a sheet with nothing else.
fn rules_past_the_data() -> (String, Document) {
    use grind_sheet::rule::Rule;
    use grind_sheet::style::CellStyle;
    let rule = |from: (u32, u32), to: (u32, u32), condition: &str, colour: &str| {
        let style = CellStyle {
            background: Some(colour.into()),
            ..CellStyle::default()
        };
        Rule::over(
            Pos::new(from.0, from.1),
            Pos::new(to.0, to.1),
            condition,
            style,
        )
    };
    let (rows, cols) = (grind_sheet::MAX_ROWS, grind_sheet::MAX_COLS);
    let mut doc = Document {
        sheets: vec![Sheet::new("Data"), Sheet::new("Empty"), Sheet::new("Row")],
        ..Default::default()
    };
    for (sheet, rules) in [
        (
            0,
            vec![
                rule((0, 0), (9, 0), "[.A1]>1", "#ff0000"),
                rule((0, 1), (rows - 1, 1), "[.B1]>2", "#00ff00"),
                rule((99, 3), (199, 4), "[.D100]>3", "#0000ff"),
            ],
        ),
        (1, vec![rule((1, 1), (4, 2), "[.B2]>4", "#ff0000")]),
        (2, vec![rule((1, 0), (1, cols - 1), "[.A2]>5", "#ff0000")]),
    ] {
        let sheet = doc.sheet_mut(sheet).unwrap();
        sheet.set_rules(rules);
        if sheet.name != "Empty" {
            for row in 0..3 {
                sheet.set(Pos::new(row, 0), CellValue::Number(f64::from(row)));
            }
        }
    }
    ("rules past the data".to_owned(), doc)
}

/// An autofilter (§9.4): the range, the values it keeps, and the rows it therefore hides.
fn filtered() -> (String, Document) {
    let mut doc = Document {
        sheets: vec![Sheet::new("Data")],
        ..Default::default()
    };
    let sheet = doc.sheet_mut(0).unwrap();
    for (row, product) in ["Product", "Chair", "Desk", "Lamp"].iter().enumerate() {
        sheet.set(
            Pos::new(row as u32, 0),
            CellValue::Text((*product).to_owned()),
        );
    }
    let mut filter = Filter::new("__Anonymous_Sheet_DB__0", Pos::new(0, 0), Pos::new(3, 0));
    filter
        .keep
        .insert(0, ["Chair".to_owned(), "Desk".to_owned()].into());
    sheet.set_filter(Some(filter));

    // One comparison, two of them, and one between days.
    let mut compared = Sheet::new("Compared");
    for (row, n) in [900.0, 1500.0, 6000.0].into_iter().enumerate() {
        for col in 0..3 {
            compared.set(Pos::new(row as u32 + 1, col), CellValue::Number(n));
        }
    }
    let mut filter = Filter::new("compared", Pos::new(0, 0), Pos::new(3, 2));
    for (field, typed) in ["<> 1000.5", "> 1000 <= 5000", ">= 1901-01-01"]
        .into_iter()
        .enumerate()
    {
        let when = grind_sheet::filter::Condition::read(typed, None, doc.null_date).unwrap();
        filter.when.insert(field as u32, when);
    }
    compared.set_filter(Some(filter));
    doc.sheets.push(compared);
    ("filtered".to_owned(), doc)
}

/// Charts (`doc/chart-format.md`): a bar of two series with one series and one bar coloured by
/// hand, a line drawn from the right, and a clockwise pie — built through `App`, the only thing that adds a chart,
/// and read back from its own bytes into the [`Document`] this loop compares.
fn charts() -> (String, Document) {
    let app = grind_sheet::App::new();
    let rows = [("Jan", 10.0, 4.0), ("Feb", 20.0, 6.0), ("Mar", 30.0, 9.0)];
    app.set_cell(0, Pos::new(0, 0), "Month").unwrap();
    app.set_cell(0, Pos::new(0, 1), "Sales").unwrap();
    app.set_cell(0, Pos::new(0, 2), "Costs").unwrap();
    for (r, (month, sales, costs)) in rows.iter().enumerate() {
        let row = r as u32 + 1;
        app.set_cell(0, Pos::new(row, 0), *month).unwrap();
        app.set_cell(0, Pos::new(row, 1), *sales).unwrap();
        app.set_cell(0, Pos::new(row, 2), *costs).unwrap();
    }
    let titled = |label: &str| grind_sheet::ChartAxis {
        label: Some(label.to_owned()),
        gridlines: true,
        ..grind_sheet::ChartAxis::default()
    };
    let ends = grind_sheet::ChartScale {
        min: Some(2.5),
        max: Some(35.0),
        log: false,
    };
    let log = grind_sheet::ChartScale {
        log: true,
        ..Default::default()
    };
    let series = [("B2:B4", Some("B1")), ("C2:C4", Some("C1"))];
    // A title and a legend at each of three edges, and none on the pie's — a chart without
    // either is what every chart was until they were in scope, and must stay one.
    let dressed = [
        (
            Some("Sales & costs, Q1"),
            Some(grind_sheet::ChartLegend::End),
        ),
        (
            Some("Month by month"),
            Some(grind_sheet::ChartLegend::Bottom),
        ),
        (None, None),
    ];
    for ((kind, series, at), (title, legend)) in [
        (grind_sheet::ChartKind::Bar, &series[..], "1cm"),
        (grind_sheet::ChartKind::Line, &series[..], "10cm"),
        (grind_sheet::ChartKind::Pie, &series[..1], "19cm"),
    ]
    .into_iter()
    .zip(dressed)
    {
        app.add_chart(
            0,
            &grind_sheet::ChartSpec {
                title: title.map(str::to_owned),
                legend,
                reversed: kind == grind_sheet::ChartKind::Line,
                ..spec(
                    kind,
                    Some("A2:A4"),
                    series,
                    titled("Month"),
                    grind_sheet::ChartAxis {
                        scale: match kind {
                            grind_sheet::ChartKind::Bar => ends,
                            grind_sheet::ChartKind::Line => log,
                            _ => grind_sheet::ChartScale::default(),
                        },
                        ..titled("Amount")
                    },
                )
            },
            at,
            "3cm",
            "8cm",
            "6cm",
        )
        .unwrap();
    }
    let mut bar = app.charts(0).unwrap()[0].series.clone();
    bar[0].color = Some("#112233".to_owned());
    bar[1].point_colors = vec![None, Some("#445566".to_owned())];
    app.set_chart_style(0, 0, titled("Month"), titled("Amount"), bar)
        .unwrap();
    let bytes = app.save_bytes(Form::Flat).unwrap();
    let doc = grind_sheet::read_bytes("charts.fods", &bytes).unwrap();
    ("charts".to_owned(), doc)
}

/// An Excel fan chart as the xlsx import makes one: stacked bands, translucent ones carried as
/// the colour they show, with a line among them under its own class.
fn fan() -> (String, Document) {
    let mut sheet = grind_sheet::Sheet::new("Sheet1");
    for row in 0..4 {
        for col in 0..4 {
            sheet.set(
                Pos::new(row, col),
                CellValue::Number(f64::from((row + 1) * (col + 2))),
            );
        }
    }
    let series = |col: &str, color: &str, kind| grind_sheet::ChartSeries {
        values: format!("Sheet1.{col}1:Sheet1.{col}4"),
        label: None,
        color: Some(color.to_owned()),
        point_colors: Vec::new(),
        name: None,
        kind,
    };
    let mut chart = grind_sheet::Chart::new(
        grind_sheet::ChartKind::Area,
        "1cm".into(),
        "6cm".into(),
        "12cm".into(),
        "8cm".into(),
    );
    chart.categories = Some("Sheet1.A1:Sheet1.A4".into());
    chart.series = vec![
        series("B", "#b3b3b3", None),
        series("C", "#8a8a8a", None),
        series("D", "#2c3a82", Some(grind_sheet::ChartKind::Line)),
    ];
    chart.stacked = true;
    chart.legend = Some(grind_sheet::ChartLegend::Bottom);
    // Named by text no cell holds, as an imported fan chart's bands are: LibreOffice reads past
    // the name, and must still read the chart.
    chart.series[1].name = Some("95% der Fälle & mehr".to_owned());
    sheet.insert_chart(0, chart);
    let doc = Document {
        sheets: vec![sheet],
        ..Default::default()
    };
    let bytes = grind_sheet::write_bytes(&doc, Form::Flat).unwrap();
    (
        "fan".to_owned(),
        grind_sheet::read_bytes("fan.fods", &bytes).unwrap(),
    )
}

/// A counter-clockwise pie — a file that says so, which is the only way one arises — so that
/// both values of `chart:reverse-direction` go through LibreOffice.
fn counter_clockwise_pie() -> (String, Document) {
    let app = grind_sheet::App::new();
    for (row, (name, votes)) in [("GRÜNE", 100.0), ("CDU", 80.0), ("AfD", 60.0)]
        .iter()
        .enumerate()
    {
        app.set_cell(0, Pos::new(row as u32, 0), *name).unwrap();
        app.set_cell(0, Pos::new(row as u32, 1), *votes).unwrap();
    }
    app.add_chart(
        0,
        &spec(
            grind_sheet::ChartKind::Pie,
            Some("A1:A3"),
            &[("B1:B3", None)],
            grind_sheet::ChartAxis::default(),
            grind_sheet::ChartAxis::default(),
        ),
        "1cm",
        "1cm",
        "8cm",
        "8cm",
    )
    .unwrap();
    let flat = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let turned = flat.replace(
        "chart:reverse-direction=\"true\"",
        "chart:reverse-direction=\"false\"",
    );
    assert_ne!(turned, flat, "the writer states a pie's direction");
    let doc = grind_sheet::read_bytes("pie.fods", turned.as_bytes()).unwrap();
    ("counter-clockwise-pie".to_owned(), doc)
}

/// A German document: its locale on the default cell style, a number with no format, and one
/// under a format that names no locale — the two the locale decides — beside one under a format
/// that names its own.
fn german() -> (String, Document) {
    let mut doc = Document {
        sheets: vec![Sheet::new("Daten")],
        locale: Locale::parse("de-DE"),
        ..Default::default()
    };
    let sheet = doc.sheet_mut(0).unwrap();
    for row in 0..3 {
        sheet.set(Pos::new(row, 0), CellValue::Number(1234.5));
    }
    let two =
        grind_sheet::numfmt::preset(Kind::Number, 2, true, grind_sheet::numfmt::DEFAULT_CURRENCY);
    sheet.set_format(Pos::new(1, 0), two.clone());
    sheet.set_format(Pos::new(2, 0), two.in_locale(Locale::parse("en-US")));
    ("german".to_owned(), doc)
}

/// A document whose default cell style is 11pt — an Excel workbook's Calibri 11 — with one cell
/// naming no size and one naming its own.
fn eleven_point() -> (String, Document) {
    let mut doc = Document {
        sheets: vec![Sheet::new("Sheet1")],
        default_font_size: Some("11pt".into()),
        ..Default::default()
    };
    let sheet = doc.sheet_mut(0).unwrap();
    sheet.set(Pos::new(0, 0), CellValue::Text("default".into()));
    sheet.set(Pos::new(1, 0), CellValue::Text("large".into()));
    sheet.set_style(
        Pos::new(1, 0),
        CellStyle {
            font_size: Some("16pt".into()),
            ..Default::default()
        },
    );
    ("eleven-point".to_owned(), doc)
}

fn cases() -> Vec<(String, Document)> {
    let n = |x: f64| CellValue::Number(x);
    let t = |s: &str| CellValue::Text(s.to_owned());

    let mut named = case(
        "named-expressions",
        &[(0, 0, n(1.0)), (1, 0, n(2.0)), (2, 0, n(3.0))],
    );
    // A named range and a named expression, which ODF spells differently and we store the
    // same way (§5.11, `Document::names`). LO has to give both back recognisably.
    named
        .1
        .names
        .insert("data_range".into(), "[$Data.$A$1:.$A$3]".into());
    named
        .1
        .names
        .insert("total".into(), "of:=SUM([$Data.$A$1:.$A$3])".into());

    let mut all = vec![
        // The degenerate document: one sheet, nothing in it. Legal, and the shape most
        // likely to be written as something LO rejects outright (§3.2).
        ("empty".to_owned(), Document::default()),
        named,
        formats(),
        styles(),
        tracks(),
        merged(),
        printing(),
        arrays(),
        checkboxes(),
        comments(),
        links(),
        validations(),
        rules(),
        rules_past_the_data(),
        filtered(),
        charts(),
        fan(),
        counter_clockwise_pie(),
        german(),
        eleven_point(),
        case(
            "numbers",
            &[
                (0, 0, n(0.0)),
                (0, 1, n(-1.5)),
                (0, 2, n(1e15)),
                (0, 3, n(0.1)),
                // Precision is the point: a double that needs all 17 significant digits
                // to survive is where a writer that formats with `{:.6}` gets caught.
                (0, 4, n(0.123_456_789_012_345_67)),
                (1, 0, n(1.0 / 3.0)),
            ],
        ),
        case(
            "text",
            &[
                (0, 0, t("plain")),
                // XML metacharacters, in an attribute and in text.
                (0, 1, t("<tag> & \"quoted\" 'single'")),
                (0, 2, t("Grüße — ünïcodé ✓")),
                // Whitespace: readers collapse runs inside text:p, so all three of these
                // come back wrong unless text:s is written.
                (0, 3, t("  leading")),
                (0, 4, t("trailing  ")),
                (1, 0, t("inner    spaces")),
                (1, 1, t("tab\there")),
                // Multi-line, including a blank line, which is the case that dies if
                // paragraphs are joined by testing whether the buffer is empty.
                (1, 2, t("line1\nline2")),
                (1, 3, t("\nleading blank")),
                (1, 4, t("a\n\nb")),
                // Text that looks like a number must stay text.
                (2, 0, t("42")),
                (2, 1, t("")),
            ],
        ),
        case(
            "booleans",
            &[
                (0, 0, CellValue::Bool(true)),
                (0, 1, CellValue::Bool(false)),
            ],
        ),
        dates(),
        // Sparse: gaps are written as repeats, and a repeat that is off by one moves every
        // later cell silently.
        case(
            "sparse",
            &[
                (0, 0, n(1.0)),
                (0, 7, n(2.0)),
                (40, 0, n(3.0)),
                (40, 7, n(4.0)),
            ],
        ),
    ];

    let mut many = Document {
        sheets: vec![
            Sheet::new("First"),
            Sheet::new("Second"),
            // A space is what `sheet add` lets a person type, and it is the character a
            // reference has to quote (§5.8) — so it is the one worth putting through
            // LibreOffice rather than assuming.
            Sheet::new("Q3 Actuals"),
        ],
        ..Default::default()
    };
    many.sheet_mut(0).unwrap().set(Pos::new(0, 0), n(1.0));
    many.sheet_mut(2).unwrap().set(Pos::new(2, 2), t("third"));
    all.push(("sheets".to_owned(), many));

    all
}

#[test]
fn documents_we_write_survive_libreoffice() {
    if !have_soffice() {
        eprintln!("skipping loop C: no soffice on PATH");
        return;
    }

    let lab = Lab::new("out");
    let cases = cases();
    // Both physical forms, every case. They share a content writer but not a container,
    // and the container is where §1.1's byte-level rules live.
    let staged: Vec<_> = cases
        .iter()
        .flat_map(|(name, doc)| {
            [(Form::Flat, "fods"), (Form::Package, "ods")].map(|(form, ext)| {
                let bytes = grind_sheet::write_bytes(doc, form).unwrap();
                // Distinct stems: LO names its output after the input's stem, so
                // `x.ods` and `x.fods` would both convert onto `x.fods`.
                let path = lab.input(&format!("{name}-{ext}.{ext}"), &bytes);
                (name.clone(), doc, path)
            })
        })
        .collect();

    let out = lab.convert(&staged.iter().map(|(_, _, p)| p.clone()).collect::<Vec<_>>());

    let mut failures = Vec::new();
    for (_, doc, path) in &staged {
        let label = path.file_name().unwrap().to_str().unwrap();
        failures.extend(differences(label, doc, &converted(&out, path)));
    }

    for f in &failures {
        eprintln!("  {f}");
    }
    assert!(
        failures.is_empty(),
        "loop C (out): {} differences",
        failures.len()
    );
}

/// LibreOffice reads no `style:map` of a document that has a `calcext:conditional-formats` on any
/// sheet (`doc/ods-format.md` §3.6): a rule added to such a file is still there afterwards, on
/// the sheet with a data bar, on one with rules alone and on one that had neither.
#[test]
fn a_rule_added_beside_libreoffices_own_formats_survives_libreoffice() {
    use grind_sheet::rule::Rule;
    use grind_sheet::style::CellStyle;
    if !have_soffice() {
        eprintln!("skipping loop C (rules beside bars): no soffice on PATH");
        return;
    }
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/samples/rules-beside-bars.fods");
    let app = grind_sheet::App::new();
    app.open_bytes("bars.fods", &std::fs::read(file).unwrap())
        .unwrap();
    app.add_sheet("My Sheet").unwrap();
    for sheet in 0..4 {
        let style = CellStyle {
            background: Some("#ffff00".into()),
            ..CellStyle::default()
        };
        let rule = Rule::over(Pos::new(0, 0), Pos::new(6, 1), "[.$A1]>1", style);
        app.add_rule(sheet, rule).unwrap();
    }
    app.rename_sheet(0, "Bars and rules").unwrap();
    let lab = Lab::new("beside");
    let staged: Vec<PathBuf> = [(Form::Flat, "fods"), (Form::Package, "ods")]
        .into_iter()
        .map(|(form, ext)| {
            lab.input(
                &format!("beside-{ext}.{ext}"),
                &app.save_bytes(form).unwrap(),
            )
        })
        .collect();
    let out = lab.convert(&staged);
    let rules = |doc: &Document| -> Vec<Vec<Rule>> {
        doc.sheets
            .iter()
            .map(|sheet| sheet.rules().to_vec())
            .collect()
    };
    let ours: Vec<Vec<Rule>> = (0..4).map(|sheet| app.rules(sheet).unwrap()).collect();
    assert_eq!(ours.iter().map(Vec::len).collect::<Vec<_>>(), [2, 3, 1, 1]);
    for path in &staged {
        assert_eq!(rules(&converted(&out, path)), ours, "{}", path.display());
        let name = path.file_stem().unwrap().to_str().unwrap();
        let text = std::fs::read_to_string(out.join(format!("{name}.fods"))).unwrap();
        assert!(text.contains("<calcext:data-bar"), "{name}: the bar");
        assert!(text.contains("top-elements(1)"), "{name}: the top element");
    }
}

/// Bars of every kind, as LibreOffice reads them and writes them again.
#[test]
fn data_bars_survive_libreoffice() {
    use grind_sheet::{BarAxis, BarEnd, DataBar};
    if !have_soffice() {
        eprintln!("skipping loop C (data bars): no soffice on PATH");
        return;
    }
    let app = grind_sheet::App::new();
    app.rename_sheet(0, "It's bars").unwrap();
    for row in 0..5 {
        for col in 0..9 {
            let value = CellValue::Number(f64::from(row) - f64::from(col));
            app.set_cell(0, Pos::new(row, col), value).unwrap();
        }
    }
    let bar = |col: u32| DataBar::over(Pos::new(0, col), Pos::new(4, col), "#3366cc");
    let ends = |col: u32, low: BarEnd, high: BarEnd| DataBar {
        ends: (low, high),
        ..bar(col)
    };
    let mut two = bar(8);
    two.ranges.push((Pos::new(6, 0), Pos::new(8, 1)));
    let bars = vec![
        bar(0),
        ends(1, BarEnd::Extreme, BarEnd::Extreme),
        ends(2, BarEnd::Number(-2.5), BarEnd::Number(3.0)),
        ends(3, BarEnd::Percent(10.0), BarEnd::Percent(90.0)),
        ends(4, BarEnd::Percentile(5.0), BarEnd::Percentile(95.0)),
        ends(5, BarEnd::Automatic, BarEnd::Formula("[.$A$5]*2".into())),
        DataBar {
            axis: BarAxis::None,
            lengths: (10.0, 90.0),
            gradient: false,
            show_value: false,
            ..bar(6)
        },
        DataBar {
            axis: BarAxis::Middle,
            negative: Some("#aa5500".into()),
            axis_color: Some("#777777".into()),
            ..bar(7)
        },
        two,
    ];
    app.set_bars(0, bars.clone()).unwrap();
    let lab = Lab::new("data-bars");
    let staged = [
        lab.input("flat.fods", &app.save_bytes(Form::Flat).unwrap()),
        lab.input("package.ods", &app.save_bytes(Form::Package).unwrap()),
    ];
    let out = lab.convert(&staged);
    for path in &staged {
        let found = converted(&out, path).sheets[0].bars().to_vec();
        for bar in &bars {
            assert!(
                found.contains(bar),
                "{}: {bar:?}\nnot in {found:#?}",
                path.display()
            );
        }
        assert_eq!(found.len(), bars.len(), "{}", path.display());
    }
}

// --- direction "back": LibreOffice -> ours -> LibreOffice -> ours ------------------------

/// How many cells in this document actually hold something.
fn values(doc: &Document) -> usize {
    doc.sheets
        .iter()
        .map(|s| {
            (0..s.used_rows())
                .flat_map(|r| (0..s.used_cols()).map(move |c| Pos::new(r, c)))
                .filter(|p| !s.get(*p).is_empty())
                .count()
        })
        .sum()
}

/// Corpus documents to push back out through the writer.
///
/// Formula-bearing documents are excluded, and this is the phase-3 exit criterion talking
/// (doc/plan.md: "loop C green for value-only documents"), not a convenience: LO
/// recalculates on load, so a formula cell's value after a round trip is a statement about
/// an evaluator that does not exist until phase 4. Phase 4 lifts this filter.
fn sample(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in ["ods", "fods"] {
        let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("ods" | "fods")
            ) {
                files.push(path);
            }
        }
    }
    let mut eligible: Vec<_> = files
        .iter()
        .filter_map(|path| {
            // Unreadable or encrypted: loop A owns that verdict, not this one.
            let doc = grind_sheet::read_file(path).ok()?;
            let biggest = doc
                .sheets
                .iter()
                .map(|s| u64::from(s.used_rows()) * u64::from(s.used_cols()))
                .max()?;
            let formula_free = doc.sheets.iter().all(|s| s.formula_count() == 0);
            (formula_free && biggest < MAX_COMPARED_CELLS).then(|| (values(&doc), path.clone()))
        })
        .collect();

    // Densest first. Taking the alphabetically first twenty instead gives a sample of
    // regression fixtures — single-cell documents that reproduce one import bug each — and
    // three hundred cells to check the whole writer against.
    eligible.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    eligible.truncate(SAMPLE);
    eligible.sort_by(|a, b| a.1.cmp(&b.1));
    eligible.into_iter().map(|(_, path)| path).collect()
}

#[test]
fn libreoffice_documents_survive_our_writer() {
    if !have_soffice() {
        eprintln!("skipping loop C: no soffice on PATH");
        return;
    }
    let root = PathBuf::from(
        std::env::var("GRIND_LO_CORPUS").unwrap_or_else(|_| DEFAULT_CHECKOUT.to_owned()),
    )
    .join(CORPUS);
    if !root.is_dir() {
        eprintln!(
            "skipping loop C (back): no LibreOffice corpus at {}",
            root.display()
        );
        return;
    }

    let files = sample(&root);
    assert!(
        !files.is_empty(),
        "no value-only documents found in {}",
        root.display()
    );

    let lab = Lab::new("back");
    let staged: Vec<_> = files
        .iter()
        .enumerate()
        .map(|(i, path)| {
            let doc = grind_sheet::read_file(path).unwrap();
            let bytes = grind_sheet::write_bytes(&doc, Form::Package).unwrap();
            // Numbered: corpus stems are not unique across `ods/` and `fods/`.
            let staged = lab.input(&format!("{i:03}.ods"), &bytes);
            // The original as well, untouched, for LibreOffice to round-trip on its own: what
            // it does to a file nobody else wrote is the oracle's behaviour, not ours.
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("ods");
            let own = lab.input(&format!("{i:03}-own.{ext}"), &std::fs::read(path).unwrap());
            (path.clone(), doc, staged, own)
        })
        .collect();

    // A comparison finds nothing in a document that holds nothing, so the sample has to be
    // shown to have substance — otherwise a drifting filter turns this into twenty empty
    // documents agreeing with twenty empty documents, which passes forever.
    let cells: usize = staged.iter().map(|(_, doc, _, _)| values(doc)).sum();
    eprintln!(
        "loop C (back): {} value-only documents, {cells} cells",
        files.len()
    );
    assert!(
        cells > 5_000,
        "sample holds only {cells} cells; it is not testing the writer"
    );

    let inputs: Vec<PathBuf> = staged
        .iter()
        .flat_map(|(_, _, ours, own)| [ours.clone(), own.clone()])
        .collect();
    let out = lab.convert(&inputs);

    let mut failures = Vec::new();
    for (original, doc, path, own) in &staged {
        let label = original.file_name().unwrap().to_str().unwrap();
        // What LibreOffice does to the original on its own is the oracle's behaviour, not a
        // fault in what we wrote. A save carries everything nobody edited as the file's own
        // bytes, so it gets the same treatment the original does — and two kinds of it are
        // measured on this sample: a row whose style says `use-optimal-row-height` is
        // re-measured on load against the fonts `styles.xml` names (`0.2083in` back as
        // `0.487cm`, `new_cond_format_test.ods`), and a date whose style states no language
        // is shown in the converting machine's locale (`16-07-12` back as `07/16/12`,
        // `pivot-table-shared-cache-with-group.ods`; `doc/ods-format.md` §5.2). A difference
        // counts only where LibreOffice's round-trip of the original does not show it too.
        let theirs = differences(label, doc, &converted(&out, own));
        failures.extend(
            differences(label, doc, &converted(&out, path))
                .into_iter()
                .filter(|difference| !theirs.contains(difference)),
        );
    }

    for f in failures.iter().take(30) {
        eprintln!("  {f}");
    }
    assert!(
        failures.is_empty(),
        "loop C (back): {} differences",
        failures.len()
    );
}

// --- R7's kb/ corpus: rendered, not just read -------------------------------------------

/// R7's hand-written half (`kb.rs`'s `KB`), named again rather than shared: each test binary
/// is its own crate, and eight file names is cheaper than a shared support module.
const KB: [&str; 8] = [
    "filter.fods",
    "fizzbuzz.fods",
    "formula.fods",
    "minimal.fods",
    "minimal-libreoffice.fods",
    "minimal-libreoffice-cleanup.fods",
    "minimal-with-styles.fods",
    "named-range.fods",
];

/// `minimal.fods`'s date, time and two booleans (`r0c5`, `r0c6`, `r0c10`, `r0c11`) carry no
/// `table:style-name` at all — the whole point of that fixture (`kb.rs`: "twelve cells, no
/// styles"). §5.2 leaves a styleless cell's display implementation-defined, and the two
/// implementations pick differently: we still honour `office:value-type` and show a date, a
/// time and a boolean; LibreOffice's own round trip degrades all four to a bare
/// `office:value-type="float"`, so it shows the serial number and `1`/`0`. Both are legal
/// readings of the same file, so this is the one named exception rather than a bug either
/// side needs to fix.
fn expected_render_gap(name: &str, sheet: usize, pos: Pos) -> bool {
    name == "minimal.fods" && sheet == 0 && pos.row == 0 && matches!(pos.col, 5 | 6 | 10 | 11)
}

/// `kb.rs` checks these eight read and round-trip; this checks they *display* the same as
/// LibreOffice shows them, cell by cell, formulas recalculated on both sides. Narrower than
/// [`differences`] on purpose — `fizzbuzz.fods` and `formula.fods` carry no cached values at
/// all, so what they have in common with LibreOffice is only ever the rendered text, never
/// the raw `CellValue` LO's own recalculation happens to produce.
///
/// **Not** a claim that a shell shows this the instant it opens one of these files. Neither
/// side auto-recalculates on open: `ui_sheet_gtk::main`'s `open_file` never calls `App::recalc`,
/// only F9/"Recalculate Now" does, and `a_document_of_formulas_with_no_cached_values_
/// recalculates` (`kb.rs`) documents LibreOffice doing the same — `fizzbuzz.fods` is blank
/// in both until something recalculates it. `soffice --convert-to`, which is what builds the
/// LibreOffice side here, recalculates as part of the conversion, and the explicit
/// `app.recalc()` a few lines down matches that on our side. So this test is "our formula
/// engine agrees with LibreOffice's once both have recalculated", not "opening the file
/// looks right" — the latter is a real, separate, as-designed gap and not what a green run
/// here says anything about.
#[test]
fn kb_documents_render_the_same_in_libreoffice() {
    if !have_soffice() {
        eprintln!("skipping loop C (kb render): no soffice on PATH");
        return;
    }

    let lab = Lab::new("kb-render");
    let staged: Vec<_> = KB
        .iter()
        .map(|name| {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/data/kb")
                .join(name);
            let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
            (*name, lab.input(name, &bytes))
        })
        .collect();
    let out = lab.convert(&staged.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>());

    let mut failures = Vec::new();
    for (name, path) in &staged {
        let app = grind_sheet::App::new();
        app.open_file(path)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        app.recalc().unwrap_or_else(|e| panic!("{name}: {e}"));

        let got = converted(&out, path);

        for sheet in 0..app.sheet_count().max(got.sheets.len()) {
            let (want_rows, want_cols) = app.used_extent(sheet).unwrap_or((0, 0));
            let got_sheet = got.sheet(sheet);
            let got_extent = got_sheet.map_or((0, 0), |s| (s.used_rows(), s.used_cols()));
            let rows = want_rows.max(got_extent.0);
            let cols = want_cols.max(got_extent.1);

            let ours = app
                .get_viewport(sheet, 0..rows, 0..cols)
                .unwrap_or_else(|e| panic!("{name} sheet {sheet}: {e}"));
            for row in 0..rows {
                for col in 0..cols {
                    let pos = Pos::new(row, col);
                    // The text, and the colour a number format drew it in where LibreOffice's
                    // file says one — the viewport's style is where a shell reads it.
                    let want = match got_sheet
                        .and_then(|s| s.format(pos).and_then(|f| f.color_of(&s.get(pos))))
                    {
                        Some(_) => format!(
                            "{} in {}",
                            ours.text(row, col).unwrap_or(""),
                            ours.style(row, col)
                                .and_then(|s| s.color.as_deref())
                                .unwrap_or("no colour")
                        ),
                        None => ours.text(row, col).unwrap_or("").to_owned(),
                    };
                    let theirs = match got_sheet {
                        Some(s) => shown(s, pos, &got),
                        None => String::new(),
                    };
                    if want != theirs && !expected_render_gap(name, sheet, pos) {
                        failures.push(format!(
                            "{name}: sheet {sheet} r{row}c{col} rendered {want:?}, \
                             LibreOffice shows {theirs:?}"
                        ));
                    }
                }
            }
        }
    }

    for f in failures.iter().take(30) {
        eprintln!("  {f}");
    }
    assert!(
        failures.is_empty(),
        "loop C (kb render): {} differences",
        failures.len()
    );
}
