// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A worksheet's DrawingML drawing (`doc/xlsx-format.md` §4.15): every chart it anchors that the
//! model can hold is read into a [`Chart`] where it sits; a chart it cannot hold is counted as
//! `Dropped::Chart`, and a drawing anchoring anything else — a picture, a shape — as
//! `Dropped::Drawing`, once per drawing part. A chart's values are always its cells': the cache
//! beside each reference is never read.

use grind_sheet::chart::{Axis, Chart, ChartKind, Legend, Series};
use grind_sheet::formula::parse::Expr;
use grind_sheet::{ChartScale, Pos, Sheet};

use crate::names::{Ns, RelType, Seen};
use crate::package::Package;
use crate::report::{Dropped, Report};
use crate::xml::{Handled, Name, Reader};

/// DrawingML's unit: 36,000 to the millimetre, 914,400 to the inch.
const EMU_PER_MM: f64 = 36_000.0;

/// A column no `<col>` sizes is Excel's 64 pixels wide (§4.15).
const DEFAULT_COL_MM: f64 = 64.0 * 25.4 / 96.0;

/// Read every chart the worksheet `sheet_part`'s drawings anchor into `sheet`, which has its
/// tracks sized already, so a chart lands over the cells it was anchored to.
pub(crate) fn read(
    package: &mut Package,
    sheet_part: &str,
    sheet: &mut Sheet,
    renames: &[(String, String)],
    theme: &[[u8; 3]],
    report: &mut Report,
    seen: &mut Seen,
) {
    for rel in package.rels(sheet_part, seen) {
        if rel.external || rel.kind != RelType::Drawing {
            continue;
        }
        let Some(bytes) = package.part(&rel.target) else {
            continue;
        };
        // A drawing whose every shape is a form control's DrawingML twin is not a drawing anybody
        // made: the controls are read from VML (`controls.rs`).
        if only_control_twins(&bytes) {
            continue;
        }
        let charts = package.rels(&rel.target, seen);
        let mut other = false;
        for anchor in anchors(&bytes) {
            match anchor.content {
                Content::Chart(id) => {
                    let read = charts
                        .iter()
                        .find(|r| r.id == id && r.kind == RelType::Chart && !r.external)
                        .and_then(|r| package.part(&r.target))
                        .and_then(|bytes| chart(&bytes, &sheet.name, renames, theme));
                    match read {
                        Some(mut chart) => {
                            place(&mut chart, &anchor.place, sheet);
                            let index = sheet.charts().len();
                            sheet.insert_chart(index, chart);
                        }
                        None => report.drop_one(Dropped::Chart),
                    }
                }
                Content::Other => other = true,
                Content::Nothing => {}
            }
        }
        if other {
            report.drop_one(Dropped::Drawing);
        }
    }
}

/// Whether every anchored shape in a DrawingML drawing is the twin of a VML form control —
/// marked by an `a14:compatExt` naming the VML shape (`doc/xlsx-format.md` §4.11). Counted on
/// the bytes: one anchor element per shape, one `compatExt` per twin, and a drawing with no
/// anchors at all is still a drawing.
fn only_control_twins(bytes: &[u8]) -> bool {
    let count = |needle: &[u8]| bytes.windows(needle.len()).filter(|w| *w == needle).count();
    let anchors = count(b"twoCellAnchor") + count(b"oneCellAnchor") + count(b"absoluteAnchor");
    // Each anchor element's name appears twice, in its start tag and its end tag.
    let anchors = anchors / 2;
    anchors > 0 && count(b"compatExt") >= anchors
}

/// A cell and an offset into it, in EMU — an anchor's `xdr:from` or `xdr:to`.
#[derive(Clone, Copy, Debug, Default)]
struct Corner {
    col: u32,
    col_off: f64,
    row: u32,
    row_off: f64,
}

/// Where an anchor puts its shape, as each of the three anchors says it.
#[derive(Debug)]
enum Place {
    /// `xdr:twoCellAnchor`: from one corner to another.
    Cells(Corner, Corner),
    /// `xdr:oneCellAnchor`: from a corner, `cx` × `cy` EMU.
    Sized(Corner, f64, f64),
    /// `xdr:absoluteAnchor`: from the sheet's corner, all in EMU.
    Absolute(f64, f64, f64, f64),
}

#[derive(Debug)]
enum Content {
    /// A chart, by the drawing's relationship id.
    Chart(String),
    /// A picture, a shape, a connector, a group.
    Other,
    Nothing,
}

#[derive(Debug)]
struct Anchor {
    place: Place,
    content: Content,
}

/// Every anchor in a drawing part. A part that will not parse anchors nothing.
fn anchors(bytes: &[u8]) -> Vec<Anchor> {
    let mut reader = Reader::new(bytes);
    let mut out = Vec::new();
    if !matches!(reader.root(), Ok(Some((ref root, _))) if root.in_ns(Ns::SpreadsheetDrawing, "wsDr"))
    {
        return out;
    }
    let _ = reader.children(|reader, name, _| {
        if name.ns != Ns::SpreadsheetDrawing
            || !matches!(
                name.local.as_str(),
                "oneCellAnchor" | "twoCellAnchor" | "absoluteAnchor"
            )
        {
            return Ok(Handled::No);
        }
        let (mut from, mut to) = (Corner::default(), Corner::default());
        let (mut size, mut at) = ((0.0, 0.0), (0.0, 0.0));
        let mut content = Content::Nothing;
        reader.children(|reader, child, attrs| {
            let emu = |local: &str| {
                attrs
                    .plain(local)
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .unwrap_or(0.0)
            };
            match (child.ns, child.local.as_str()) {
                (Ns::SpreadsheetDrawing, "from") => from = corner(reader)?,
                (Ns::SpreadsheetDrawing, "to") => to = corner(reader)?,
                (Ns::SpreadsheetDrawing, "ext") => size = (emu("cx"), emu("cy")),
                (Ns::SpreadsheetDrawing, "pos") => at = (emu("x"), emu("y")),
                (Ns::SpreadsheetDrawing, "graphicFrame") => {
                    content = match chart_id(reader)? {
                        Some(id) => Content::Chart(id),
                        None => Content::Other,
                    };
                }
                (Ns::SpreadsheetDrawing, "sp" | "pic" | "grpSp" | "cxnSp" | "contentPart") => {
                    content = Content::Other;
                }
                _ => return Ok(Handled::No),
            }
            Ok(Handled::Yes)
        })?;
        let place = match name.local.as_str() {
            "twoCellAnchor" => Place::Cells(from, to),
            "oneCellAnchor" => Place::Sized(from, size.0, size.1),
            _ => Place::Absolute(at.0, at.1, size.0, size.1),
        };
        out.push(Anchor { place, content });
        Ok(Handled::Yes)
    });
    out
}

/// `xdr:from` or `xdr:to`: `xdr:col`, `xdr:colOff`, `xdr:row`, `xdr:rowOff`, columns and rows
/// 0-based.
fn corner(reader: &mut Reader<'_>) -> grind_ooxml::Result<Corner> {
    let mut corner = Corner::default();
    reader.children(|reader, name, _| {
        if name.ns != Ns::SpreadsheetDrawing {
            return Ok(Handled::No);
        }
        let text = reader.text()?;
        let number = text.trim().parse::<f64>().unwrap_or(0.0);
        match name.local.as_str() {
            "col" => corner.col = number as u32,
            "colOff" => corner.col_off = number,
            "row" => corner.row = number as u32,
            "rowOff" => corner.row_off = number,
            _ => {}
        }
        Ok(Handled::Yes)
    })?;
    Ok(corner)
}

/// The relationship id of the `c:chart` inside a graphic frame, if what it frames is a chart.
fn chart_id(reader: &mut Reader<'_>) -> grind_ooxml::Result<Option<String>> {
    let mut id = None;
    descend(reader, &mut |name, attrs| {
        if name.in_ns(Ns::Chart, "chart") {
            id = attrs.get(Ns::Relationships, "id").map(str::to_owned);
        }
    })?;
    Ok(id)
}

/// Hand every element below the current one to `visit`, depth first.
fn descend(
    reader: &mut Reader<'_>,
    visit: &mut dyn FnMut(&Name, &crate::xml::Attrs),
) -> grind_ooxml::Result<()> {
    reader.children(|reader, name, attrs| {
        visit(name, attrs);
        descend(reader, visit)?;
        Ok(Handled::Yes)
    })
}

/// Where the anchor puts the chart: the cells' sizes up to its corner, plus the offset into it.
fn place(chart: &mut Chart, place: &Place, sheet: &Sheet) {
    let x = |corner: &Corner| {
        (0..corner.col)
            .map(|col| {
                sheet
                    .col_width(col)
                    .and_then(grind_sheet::style::length_mm)
                    .unwrap_or(DEFAULT_COL_MM)
            })
            .sum::<f64>()
            + corner.col_off / EMU_PER_MM
    };
    let y = |corner: &Corner| {
        (0..corner.row)
            .map(|row| {
                sheet
                    .row_height(row)
                    .and_then(grind_sheet::style::length_mm)
                    .unwrap_or(grind_sheet::model::DEFAULT_ROW_MM)
            })
            .sum::<f64>()
            + corner.row_off / EMU_PER_MM
    };
    let (left, top, width, height) = match place {
        Place::Cells(from, to) => (x(from), y(from), x(to) - x(from), y(to) - y(from)),
        Place::Sized(from, cx, cy) => (x(from), y(from), cx / EMU_PER_MM, cy / EMU_PER_MM),
        Place::Absolute(ax, ay, cx, cy) => (
            ax / EMU_PER_MM,
            ay / EMU_PER_MM,
            cx / EMU_PER_MM,
            cy / EMU_PER_MM,
        ),
    };
    let mm = grind_sheet::style::mm_length;
    (chart.x, chart.y, chart.width, chart.height) =
        (mm(left), mm(top), mm(width.max(0.0)), mm(height.max(0.0)));
}

/// One chart type element of a plot area — `c:areaChart` — and its series.
struct Group {
    kind: ChartKind,
    stacked: bool,
    series: Vec<RawSeries>,
}

/// A `c:ser` as the part spells it: references in the workbook's formula syntax.
#[derive(Default)]
struct RawSeries {
    name: Option<String>,
    /// A name given as text, `c:tx/c:v`, rather than a cell.
    text: Option<String>,
    categories: Option<String>,
    values: Option<String>,
    fill: Option<String>,
    line: Option<String>,
}

/// Everything a chart part says that the model holds.
#[derive(Default)]
struct Found {
    title: Option<String>,
    legend: Option<Legend>,
    groups: Vec<Group>,
    x_axis: Option<Axis>,
    y_axis: Option<Axis>,
    value_axes: usize,
    /// Something the model cannot draw as it is meant: a kind not built, percent stacking, a
    /// second value axis.
    refused: bool,
}

/// A chart part as a [`Chart`] on the sheet named `own`, or `None` when the model cannot hold it.
fn chart(
    bytes: &[u8],
    own: &str,
    renames: &[(String, String)],
    theme: &[[u8; 3]],
) -> Option<Chart> {
    let mut reader = Reader::new(bytes);
    if !matches!(reader.root(), Ok(Some((ref root, _))) if root.in_ns(Ns::Chart, "chartSpace")) {
        return None;
    }
    let mut found = Found::default();
    reader
        .children(|reader, name, _| {
            if !name.in_ns(Ns::Chart, "chart") {
                return Ok(Handled::No);
            }
            reader.children(|reader, name, _| {
                match (name.ns, name.local.as_str()) {
                    (Ns::Chart, "title") => found.title = rich_text(reader)?,
                    (Ns::Chart, "legend") => {
                        let mut position = Legend::End;
                        reader.children(|_, name, attrs| {
                            if name.in_ns(Ns::Chart, "legendPos") {
                                position = match attrs.plain("val") {
                                    Some("b") => Legend::Bottom,
                                    Some("t") => Legend::Top,
                                    Some("l") => Legend::Start,
                                    _ => Legend::End,
                                };
                            }
                            Ok(Handled::No)
                        })?;
                        found.legend = Some(position);
                    }
                    (Ns::Chart, "plotArea") => plot_area(reader, &mut found, theme)?,
                    _ => return Ok(Handled::No),
                }
                Ok(Handled::Yes)
            })?;
            Ok(Handled::Yes)
        })
        .ok()?;
    build(found, own, renames)
}

fn plot_area(
    reader: &mut Reader<'_>,
    found: &mut Found,
    theme: &[[u8; 3]],
) -> grind_ooxml::Result<()> {
    reader.children(|reader, name, _| {
        if name.ns != Ns::Chart {
            return Ok(Handled::No);
        }
        let kind = match name.local.as_str() {
            // A 3D chart is drawn flat: the same numbers, without the depth.
            "barChart" | "bar3DChart" => ChartKind::Bar,
            "lineChart" | "line3DChart" => ChartKind::Line,
            "pieChart" | "pie3DChart" => ChartKind::Pie,
            "areaChart" | "area3DChart" => ChartKind::Area,
            "catAx" | "dateAx" => {
                found.x_axis = Some(axis(reader)?);
                return Ok(Handled::Yes);
            }
            "valAx" => {
                found.value_axes += 1;
                let axis = axis(reader)?;
                found.y_axis.get_or_insert(axis);
                return Ok(Handled::Yes);
            }
            other if other.ends_with("Chart") || other == "serAx" => {
                found.refused = true;
                return Ok(Handled::No);
            }
            _ => return Ok(Handled::No),
        };
        let mut group = Group {
            kind,
            stacked: false,
            series: Vec::new(),
        };
        reader.children(|reader, name, attrs| {
            match (name.ns, name.local.as_str()) {
                (Ns::Chart, "grouping") => match attrs.plain("val") {
                    Some("stacked") => group.stacked = true,
                    Some("percentStacked") => found.refused = true,
                    _ => {}
                },
                (Ns::Chart, "ser") => group.series.push(series(reader, theme)?),
                _ => return Ok(Handled::No),
            }
            Ok(Handled::Yes)
        })?;
        found.groups.push(group);
        Ok(Handled::Yes)
    })
}

fn series(reader: &mut Reader<'_>, theme: &[[u8; 3]]) -> grind_ooxml::Result<RawSeries> {
    let mut raw = RawSeries::default();
    reader.children(|reader, name, _| {
        match (name.ns, name.local.as_str()) {
            (Ns::Chart, "tx") => (raw.name, raw.text) = source(reader)?,
            (Ns::Chart, "cat") => raw.categories = source(reader)?.0,
            (Ns::Chart, "val") => raw.values = source(reader)?.0,
            (Ns::Chart, "spPr") => (raw.fill, raw.line) = colours(reader, theme)?,
            _ => return Ok(Handled::No),
        }
        Ok(Handled::Yes)
    })?;
    Ok(raw)
}

/// Where a series' name or data comes from: the `c:f` inside a `c:strRef`, `c:numRef` or
/// `c:multiLvlStrRef`, and the literal text of a `c:v`.
fn source(reader: &mut Reader<'_>) -> grind_ooxml::Result<(Option<String>, Option<String>)> {
    let (mut formula, mut text) = (None, None);
    reader.children(|reader, name, _| {
        if name.in_ns(Ns::Chart, "v") {
            text = Some(reader.text()?);
            return Ok(Handled::Yes);
        }
        if name.ns != Ns::Chart || !name.local.ends_with("Ref") {
            return Ok(Handled::No);
        }
        reader.children(|reader, name, _| {
            if name.in_ns(Ns::Chart, "f") {
                formula = Some(reader.text()?.trim().to_owned());
                return Ok(Handled::Yes);
            }
            Ok(Handled::No)
        })?;
        Ok(Handled::Yes)
    })?;
    Ok((formula, text))
}

/// A shape's fill and its outline's colour, each an `a:solidFill` ([`solid`]).
fn colours(
    reader: &mut Reader<'_>,
    theme: &[[u8; 3]],
) -> grind_ooxml::Result<(Option<String>, Option<String>)> {
    let (mut fill, mut line) = (None, None);
    reader.children(|reader, name, _| {
        match (name.ns, name.local.as_str()) {
            (Ns::Drawing, "solidFill") => fill = solid(reader, theme)?,
            (Ns::Drawing, "ln") => {
                reader.children(|reader, name, _| {
                    if name.in_ns(Ns::Drawing, "solidFill") {
                        line = solid(reader, theme)?;
                        return Ok(Handled::Yes);
                    }
                    Ok(Handled::No)
                })?;
            }
            _ => return Ok(Handled::No),
        }
        Ok(Handled::Yes)
    })?;
    Ok((fill, line))
}

/// The `theme` attribute order's slot a scheme colour names — `tx1` and `bg1` are `dk1` and
/// `lt1` by another name.
fn slot(name: &str) -> Option<usize> {
    Some(match name {
        "lt1" | "bg1" => 0,
        "dk1" | "tx1" => 1,
        "lt2" | "bg2" => 2,
        "dk2" | "tx2" => 3,
        "accent1" => 4,
        "accent2" => 5,
        "accent3" => 6,
        "accent4" => 7,
        "accent5" => 8,
        "accent6" => 9,
        "hlink" => 10,
        "folHlink" => 11,
        _ => return None,
    })
}

/// An `a:solidFill`'s colour: an `a:srgbClr`, or an `a:schemeClr` read from the workbook's
/// theme; its `a:lumMod` and `a:lumOff` move its lightness, as the oracle does, and its
/// `a:alpha` (thousandths of a percent) is seen over white. Any other modifier is not measured,
/// so such a colour is none rather than a guess (`doc/xlsx-format.md` §4.15).
fn solid(reader: &mut Reader<'_>, theme: &[[u8; 3]]) -> grind_ooxml::Result<Option<String>> {
    let mut color = None;
    reader.children(|reader, name, attrs| {
        let base = match (name.ns, name.local.as_str()) {
            (Ns::Drawing, "srgbClr") => attrs.plain("val").and_then(crate::color::argb),
            (Ns::Drawing, "schemeClr") => attrs
                .plain("val")
                .and_then(slot)
                .and_then(|at| theme.get(at).copied()),
            _ => return Ok(Handled::No),
        };
        let (mut lum_mod, mut lum_off, mut alpha, mut unread) = (1.0, 0.0, 1.0, false);
        reader.children(|_, name, attrs| {
            let value = attrs
                .plain("val")
                .and_then(|v| v.trim().parse::<f64>().ok())
                .map(|v| v / 100_000.0);
            match (name.ns, name.local.as_str(), value) {
                (Ns::Drawing, "lumMod", Some(v)) => lum_mod = v,
                (Ns::Drawing, "lumOff", Some(v)) => lum_off = v,
                (Ns::Drawing, "alpha", Some(v)) => alpha = v,
                _ => unread = true,
            }
            Ok(Handled::No)
        })?;
        color = base.filter(|_| !unread).map(|[r, g, b]| {
            let (h, s, l) = grind_core::color::hsl((r, g, b));
            let (r, g, b) = grind_core::color::from_hsl(h, s, l * lum_mod + lum_off);
            let (r, g, b) = grind_core::color::mix((255, 255, 255), (r, g, b), alpha);
            format!("#{r:02x}{g:02x}{b:02x}")
        });
        Ok(Handled::Yes)
    })?;
    Ok(color)
}

/// A category or value axis: hidden by `c:delete`, its labels by `c:tickLblPos val="none"`, its
/// gridlines by `c:majorGridlines`, its scale by `c:scaling`, and its title's text.
fn axis(reader: &mut Reader<'_>) -> grind_ooxml::Result<Axis> {
    let mut axis = Axis {
        tick_labels: true,
        ..Axis::bare()
    };
    reader.children(|reader, name, attrs| {
        match (name.ns, name.local.as_str()) {
            (Ns::Chart, "delete") => {
                if matches!(attrs.plain("val"), Some("1" | "true")) {
                    axis.tick_labels = false;
                }
            }
            (Ns::Chart, "tickLblPos") => {
                if attrs.plain("val") == Some("none") {
                    axis.tick_labels = false;
                }
            }
            (Ns::Chart, "majorGridlines") => axis.gridlines = true,
            (Ns::Chart, "scaling") => {
                axis.scale = scaling(reader)?;
                return Ok(Handled::Yes);
            }
            (Ns::Chart, "title") => {
                axis.label = rich_text(reader)?;
                return Ok(Handled::Yes);
            }
            _ => {}
        }
        Ok(Handled::No)
    })?;
    Ok(axis)
}

/// `c:scaling`: its ends, and a logarithm of any base as ODF's one kind (`doc/xlsx-format.md`).
fn scaling(reader: &mut Reader<'_>) -> grind_ooxml::Result<ChartScale> {
    let mut scale = ChartScale::default();
    reader.children(|_, name, attrs| {
        if name.ns == Ns::Chart {
            let end = || ChartScale::parse(attrs.plain("val").unwrap_or_default()).ok()?;
            match name.local.as_str() {
                "min" => scale.min = end(),
                "max" => scale.max = end(),
                "logBase" => scale.log = true,
                _ => {}
            }
        }
        Ok(Handled::No)
    })?;
    Ok(scale)
}

/// A title's text: every `a:t` below it, joined; nothing at all is no title.
fn rich_text(reader: &mut Reader<'_>) -> grind_ooxml::Result<Option<String>> {
    let mut text = String::new();
    collect_text(reader, &mut text)?;
    let text = text.trim();
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

fn collect_text(reader: &mut Reader<'_>, out: &mut String) -> grind_ooxml::Result<()> {
    reader.children(|reader, name, _| {
        if name.in_ns(Ns::Drawing, "t") {
            out.push_str(&reader.text()?);
        } else {
            collect_text(reader, out)?;
        }
        Ok(Handled::Yes)
    })
}

/// The chart the parts make, when the model can hold it: one value axis, a pie alone, stacking
/// only in the first chart type — the one whose series the model stacks (`doc/chart-format.md`,
/// Area) — and every series' values in cells.
fn build(found: Found, own: &str, renames: &[(String, String)]) -> Option<Chart> {
    let main = found.groups.first()?;
    let pie_among_others =
        found.groups.len() > 1 && found.groups.iter().any(|g| g.kind == ChartKind::Pie);
    if found.refused
        || found.value_axes > 1
        || pie_among_others
        || found.groups.iter().skip(1).any(|g| g.stacked)
    {
        return None;
    }
    let mut chart = Chart::new(
        main.kind,
        String::new(),
        String::new(),
        String::new(),
        String::new(),
    );
    chart.stacked = main.stacked;
    chart.title = found.title;
    chart.legend = found.legend;
    chart.x_axis = found.x_axis.unwrap_or_else(Axis::bare);
    // Categories have no scale, whatever a date axis says.
    chart.x_axis.scale = ChartScale::default();
    chart.y_axis = found.y_axis.unwrap_or_else(Axis::bare);
    for group in &found.groups {
        for raw in &group.series {
            let values = address(raw.values.as_deref()?, own, renames)?;
            if chart.categories.is_none() {
                chart.categories = raw
                    .categories
                    .as_deref()
                    .and_then(|f| address(f, own, renames));
            }
            let color = match group.kind {
                ChartKind::Line => raw.line.clone(),
                _ => raw.fill.clone(),
            };
            chart.series.push(Series {
                values,
                label: raw.name.as_deref().and_then(|f| address(f, own, renames)),
                color,
                point_colors: Vec::new(),
                name: raw.text.clone(),
                kind: (group.kind != main.kind).then_some(group.kind),
            });
        }
    }
    (!chart.series.is_empty()).then_some(chart)
}

/// A chart's reference (`Calc!$B$2:$B$5`) as the address a chart stores (`Calc.B2:Calc.B5`),
/// following the sheets the import renamed. `None` for anything but one cell or one rectangle.
fn address(formula: &str, own: &str, renames: &[(String, String)]) -> Option<String> {
    let expr = crate::formula::translate_in(formula, None).ok()?;
    let Expr::Ref(reference) = crate::workbook::renamed(&expr, renames) else {
        return None;
    };
    if reference.source.is_some() {
        return None;
    }
    let sheet = reference
        .start
        .sheet
        .clone()
        .unwrap_or_else(|| own.to_owned());
    let spell = |cell: &grind_sheet::formula::lex::CellRef| {
        let pos = Pos::new(cell.row?.index, cell.col?.index);
        Some(grind_sheet::a1::format(
            Some(cell.sheet.as_deref().unwrap_or(&sheet)),
            pos,
        ))
    };
    let start = spell(&reference.start)?;
    Some(match &reference.end {
        Some(end) => format!("{start}:{}", spell(end)?),
        None => start,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Office theme's scheme, in `theme` attribute order (`theme::read`).
    const THEME: [[u8; 3]; 12] = [
        [0xff, 0xff, 0xff],
        [0x00, 0x00, 0x00],
        [0xe7, 0xe6, 0xe6],
        [0x44, 0x54, 0x6a],
        [0x44, 0x72, 0xc4],
        [0xed, 0x7d, 0x31],
        [0xa5, 0xa5, 0xa5],
        [0xff, 0xc0, 0x00],
        [0x5b, 0x9b, 0xd5],
        [0x70, 0xad, 0x47],
        [0x05, 0x63, 0xc1],
        [0x95, 0x4f, 0x72],
    ];

    fn fill(inner: &str) -> Option<String> {
        let xml = format!(
            r#"<a:solidFill xmlns:a="{}">{inner}</a:solidFill>"#,
            crate::names::DRAWING_T
        );
        let mut reader = Reader::new(xml.as_bytes());
        reader.root().unwrap();
        solid(&mut reader, &THEME).unwrap()
    }

    /// Measured against LibreOffice 26.8's conversion (`doc/xlsx-format.md` §4.15).
    #[test]
    fn a_theme_colour_is_its_slot_with_its_luminance_moved() {
        assert_eq!(
            fill(r#"<a:schemeClr val="accent1"/>"#).as_deref(),
            Some("#4472c4")
        );
        assert_eq!(
            fill(r#"<a:schemeClr val="accent2"><a:lumMod val="75000"/></a:schemeClr>"#).as_deref(),
            Some("#c55a11")
        );
        assert_eq!(
            fill(r#"<a:schemeClr val="accent6"><a:lumMod val="60000"/><a:lumOff val="40000"/></a:schemeClr>"#)
                .as_deref(),
            Some("#a9d18e")
        );
        assert_eq!(
            fill(r#"<a:schemeClr val="tx1"><a:lumMod val="50000"/><a:lumOff val="50000"/></a:schemeClr>"#)
                .as_deref(),
            Some("#808080")
        );
        // 50% of #ffc000 over white.
        assert_eq!(
            fill(r#"<a:schemeClr val="accent4"><a:alpha val="50000"/></a:schemeClr>"#).as_deref(),
            Some("#ffe080")
        );
        // Shade and tint are not measured exactly: no colour rather than a guessed one.
        assert_eq!(
            fill(r#"<a:schemeClr val="accent1"><a:shade val="50000"/></a:schemeClr>"#),
            None
        );
        assert_eq!(fill(r#"<a:schemeClr val="nosuch"/>"#), None);
        assert_eq!(
            fill(r#"<a:srgbClr val="2C3A82"/>"#).as_deref(),
            Some("#2c3a82")
        );
    }

    /// A 3D chart is its flat kind drawn flat: the same numbers, without the depth.
    #[test]
    fn a_three_dimensional_chart_is_read_as_its_flat_kind() {
        let part = |kind: &str| {
            format!(
                r#"<c:chartSpace xmlns:c="{}"><c:chart><c:plotArea><c:{kind}>
                     <c:ser><c:val><c:numRef><c:f>Data!$B$1:$B$4</c:f></c:numRef></c:val></c:ser>
                   </c:{kind}></c:plotArea></c:chart></c:chartSpace>"#,
                grind_ooxml::names::CHART_T
            )
        };
        for (three, flat) in [
            ("pie3DChart", ChartKind::Pie),
            ("bar3DChart", ChartKind::Bar),
            ("line3DChart", ChartKind::Line),
            ("area3DChart", ChartKind::Area),
        ] {
            let chart = chart(part(three).as_bytes(), "Data", &[], &THEME).expect(three);
            assert_eq!(chart.kind, flat, "{three}");
        }
    }

    fn ws_dr(inner: &str) -> String {
        format!(
            r#"<xdr:wsDr xmlns:xdr="{}" xmlns:c="{}" xmlns:r="{}">{inner}</xdr:wsDr>"#,
            grind_ooxml::names::SPREADSHEET_DRAWING_T,
            grind_ooxml::names::CHART_T,
            grind_ooxml::names::REL_T,
        )
    }

    fn corner_xml(tag: &str, col: u32, col_off: u32, row: u32, row_off: u32) -> String {
        format!(
            "<xdr:{tag}><xdr:col>{col}</xdr:col><xdr:colOff>{col_off}</xdr:colOff>\
             <xdr:row>{row}</xdr:row><xdr:rowOff>{row_off}</xdr:rowOff></xdr:{tag}>"
        )
    }

    /// Where each anchor puts a chart on a sheet of default tracks, in millimetres.
    fn placed(anchor: &str) -> [f64; 4] {
        let found = anchors(ws_dr(anchor).as_bytes());
        assert_eq!(found.len(), 1, "{found:?}");
        let mut chart = Chart::new(
            ChartKind::Bar,
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        );
        place(&mut chart, &found[0].place, &Sheet::new("S"));
        let mm = |l: &str| grind_sheet::style::length_mm(l).unwrap();
        [
            mm(&chart.x),
            mm(&chart.y),
            mm(&chart.width),
            mm(&chart.height),
        ]
    }

    fn near(got: [f64; 4], want: [f64; 4]) {
        assert!(
            got.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.01),
            "{got:?} against {want:?}"
        );
    }

    #[test]
    fn each_anchor_places_its_shape() {
        let (col, row) = (DEFAULT_COL_MM, grind_sheet::model::DEFAULT_ROW_MM);
        assert!((col - 16.933).abs() < 0.001, "64 pixels");
        near(
            placed(&format!(
                "<xdr:twoCellAnchor>{}{}<xdr:graphicFrame/></xdr:twoCellAnchor>",
                corner_xml("from", 1, 36_000, 2, 72_000),
                corner_xml("to", 3, 0, 5, 36_000),
            )),
            [col + 1.0, 2.0 * row + 2.0, 2.0 * col - 1.0, 3.0 * row - 1.0],
        );
        near(
            placed(&format!(
                r#"<xdr:oneCellAnchor>{}<xdr:ext cx="360000" cy="720000"/><xdr:sp/></xdr:oneCellAnchor>"#,
                corner_xml("from", 2, 0, 1, 0),
            )),
            [2.0 * col, row, 10.0, 20.0],
        );
        near(
            placed(
                r#"<xdr:absoluteAnchor><xdr:pos x="36000" y="72000"/><xdr:ext cx="108000" cy="144000"/></xdr:absoluteAnchor>"#,
            ),
            [1.0, 2.0, 3.0, 4.0],
        );
    }

    #[test]
    fn only_anchors_are_anchors() {
        let found = anchors(
            ws_dr(r#"<xdr:other/><x:twoCellAnchor xmlns:x="urn:x"/><xdr:oneCellAnchor><xdr:pic/></xdr:oneCellAnchor>"#)
                .as_bytes(),
        );
        assert_eq!(found.len(), 1);
        assert!(matches!(found[0].content, Content::Other));
        let found = anchors(
            ws_dr(r#"<xdr:oneCellAnchor><xdr:graphicFrame><c:chart r:id="rId7"/></xdr:graphicFrame></xdr:oneCellAnchor>"#)
                .as_bytes(),
        );
        assert!(matches!(&found[0].content, Content::Chart(id) if id == "rId7"));
    }

    #[test]
    fn a_drawing_of_control_twins_counts_every_anchor() {
        let twin = "<xdr:twoCellAnchor><a14:compatExt/></xdr:twoCellAnchor>";
        let plain = "<xdr:oneCellAnchor><xdr:pic/></xdr:oneCellAnchor>";
        let absolute = "<xdr:absoluteAnchor><xdr:sp/></xdr:absoluteAnchor>";
        assert!(only_control_twins(ws_dr(&twin.repeat(2)).as_bytes()));
        let twins = "<xdr:oneCellAnchor><a14:compatExt/></xdr:oneCellAnchor>\
                     <xdr:absoluteAnchor><a14:compatExt/></xdr:absoluteAnchor>";
        assert!(only_control_twins(ws_dr(twins).as_bytes()));
        assert!(!only_control_twins(
            ws_dr(&format!("{twin}{plain}")).as_bytes()
        ));
        assert!(!only_control_twins(
            ws_dr(&format!("{twin}{absolute}")).as_bytes()
        ));
        assert!(!only_control_twins(
            ws_dr(&format!("{twin}{twin}{plain}")).as_bytes()
        ));
        assert!(
            !only_control_twins(ws_dr("").as_bytes()),
            "no anchors is a drawing"
        );
    }

    #[test]
    fn every_scheme_name_has_its_slot() {
        let names = [
            "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5",
            "accent6", "hlink", "folHlink",
        ];
        for (at, name) in names.iter().enumerate() {
            assert_eq!(slot(name), Some(at), "{name}");
        }
        for (alias, name) in [
            ("bg1", "lt1"),
            ("tx1", "dk1"),
            ("bg2", "lt2"),
            ("tx2", "dk2"),
        ] {
            assert_eq!(slot(alias), slot(name), "{alias}");
        }
    }

    fn chart_of(plot: &str, rest: &str) -> Option<Chart> {
        let xml = format!(
            r#"<c:chartSpace xmlns:c="{}" xmlns:a="{}"><c:chart>{rest}<c:plotArea>{plot}</c:plotArea></c:chart></c:chartSpace>"#,
            grind_ooxml::names::CHART_T,
            crate::names::DRAWING_T,
        );
        chart(xml.as_bytes(), "Data", &[], &THEME)
    }

    const SER: &str =
        "<c:ser><c:val><c:numRef><c:f>Data!$B$1:$B$4</c:f></c:numRef></c:val></c:ser>";

    #[test]
    fn a_chart_takes_its_title_legend_and_axes() {
        let chart = chart_of(
            &format!(
                r#"<c:barChart>{SER}</c:barChart>
                   <c:catAx><c:delete val="1"/></c:catAx>
                   <c:valAx><c:tickLblPos val="none"/></c:valAx>"#
            ),
            r#"<c:title><c:tx><c:rich><a:p><a:r><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title>
               <c:legend><c:legendPos val="t"/></c:legend>"#,
        )
        .expect("a chart");
        assert_eq!(chart.title.as_deref(), Some("Sales"));
        assert_eq!(chart.legend, Some(Legend::Top));
        assert!(!chart.x_axis.tick_labels, "deleted");
        assert!(!chart.y_axis.tick_labels, "no labels");
        let legend = |pos: &str| {
            chart_of(
                &format!("<c:barChart>{SER}</c:barChart>"),
                &format!(r#"<c:legend><c:legendPos val="{pos}"/></c:legend>"#),
            )
            .unwrap()
            .legend
        };
        assert_eq!(legend("l"), Some(Legend::Start));
        assert_eq!(legend("b"), Some(Legend::Bottom));
        assert_eq!(legend("r"), Some(Legend::End));
        let plain = chart_of(
            &format!(r#"<c:barChart>{SER}</c:barChart><c:catAx><c:delete val="0"/></c:catAx><c:valAx><c:tickLblPos val="nextTo"/></c:valAx>"#),
            "",
        )
        .unwrap();
        assert!(plain.x_axis.tick_labels && plain.y_axis.tick_labels);
    }

    #[test]
    fn what_the_model_cannot_draw_is_no_chart() {
        let bar = format!("<c:barChart>{SER}</c:barChart>");
        for refused in [
            format!(r#"<c:barChart><c:grouping val="percentStacked"/>{SER}</c:barChart>"#),
            format!("{bar}<c:scatterChart>{SER}</c:scatterChart>"),
            format!("{bar}<c:serAx/>"),
            format!("{bar}<c:valAx/><c:valAx/>"),
            format!("{bar}<c:pieChart>{SER}</c:pieChart>"),
            format!(r#"{bar}<c:lineChart><c:grouping val="stacked"/>{SER}</c:lineChart>"#),
            "<c:barChart><c:ser><c:val><c:numLit><c:f>Data!$B$1:$B$4</c:f></c:numLit></c:val></c:ser></c:barChart>".to_owned(),
        ] {
            assert!(chart_of(&refused, "").is_none(), "{refused}");
        }
        for drawn in [
            bar.clone(),
            format!("<c:pieChart>{SER}</c:pieChart>"),
            format!(r#"<c:areaChart><c:grouping val="stacked"/>{SER}</c:areaChart>{bar}"#),
            format!("{bar}<c:valAx/><c:dateAx/><x:otherChart xmlns:x=\"urn:x\"/>"),
        ] {
            assert!(chart_of(&drawn, "").is_some(), "{drawn}");
        }
    }
}
