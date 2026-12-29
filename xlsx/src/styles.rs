// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `xl/styles.xml` — every cell format, translated once: its number format and its look, a
//! `grind_sheet::style::CellStyle` plus what that could not hold. A cell's `s="12"` indexes
//! `<cellXfs>`, whose `<xf>` names a `numFmtId`, `fontId`, `fillId` and `borderId` and may carry
//! an `<alignment>`. Read before the sheets, since a serial is not a date until its format is
//! known.
//!
//! - **The cell format's own ids are in effect**, whatever its `applyFont`/`applyFill` flags say
//!   (`doc/xlsx-format.md` §3.3, §4.4) — as the oracle draws it (`styles/named-styles.xlsx` A5).
//!   An id it leaves out comes from the named style its `xfId` names.
//! - **The default cell format is the document's default, written onto no cell**: a property equal
//!   to index 0's is the absence of one, as in ODF's automatic styles. The model has no document
//!   default (`grind_sheet::odf::read`'s ponytail on `style:default-style`), so a shell draws
//!   those as its own — Excel's bottom alignment included.
//! - **What the model has no property for is counted, never approximated** ([`Appearance`]): a
//!   pattern fill is not a background, a diagonal not a border. The oracle approximates both, and
//!   loop D says so.
//!
//! The mapping tables — border widths, alignment values — are the oracle's conversion read back
//! (`doc/xlsx-format.md` §4).

use grind_core::tr_later;
use std::collections::BTreeMap;
use std::sync::Arc;

use grind_sheet::model::NumberKind;
use grind_sheet::numfmt::Format;
use grind_sheet::style::CellStyle;

use crate::color::{self, Color, Missing, Palette, Resolved};
use crate::names::Ns;
use crate::numfmt::{self, Translation, Unspellable};
use crate::xml::{Attrs, Handled, Reader, Spreadsheet as _};

/// A piece of the workbook's look the model cannot express — counted per **cell**, per **track**
/// for [`Appearance::ZeroSize`], once per **sheet** for the three sheet-wide ones. A font family
/// is `Dropped::FontFamily` and an unresolvable theme colour `Dropped::ThemeColor` instead: the
/// report and the corpus named those first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Appearance {
    /// `<u val="double"/>` or `doubleAccounting`. The underline is carried, single:
    /// `CellStyle` spells the line's style and not `style:text-underline-type`, the oracle's
    /// spelling of a second line (`doc/xlsx-format.md` §4.13).
    Underline,
    /// `<vertAlign val="superscript"/>` or `subscript` — a text position, which a cell's
    /// style does not carry.
    Script,
    /// A two-colour pattern (`darkGrid`, `lightTrellis`, `gray125`, …): ink and paper and a
    /// texture, where ODF's cell background is one flat colour.
    PatternFill,
    /// `<gradientFill>` — not a colour at all.
    GradientFill,
    /// `dashDot`, `dashDotDot`, `mediumDashDot`, `mediumDashDotDot` or `slantDashDot`. The
    /// border is carried, as `dashed`, which is the nearest line XSL-FO names; the pattern is
    /// what is lost.
    BorderPattern,
    /// A diagonal rule. ODF has `style:diagonal-bl-tr` and `-tl-br`; `CellStyle` does not.
    Diagonal,
    /// `horizontal="fill"`: the content repeated to the cell's width. Carried as `start`.
    Fill,
    /// `horizontal="centerContinuous"`: centred across the empty cells to its right without
    /// merging them. Carried as `center`, within its own cell.
    CenterAcross,
    /// `horizontal="distributed"`: justified, with the space spread between the letters as
    /// well. Carried as `justify`.
    Distributed,
    /// `vertical="justify"` or `"distributed"`, which `style:vertical-align` has no value
    /// for — its whole vocabulary is top, middle, bottom and automatic.
    VerticalJustify,
    /// `shrinkToFit`.
    Shrink,
    /// `indent` on right-aligned text, which Excel measures from the right edge: ODF's
    /// paragraph margin is the left one, so it is not carried there (`doc/xlsx-format.md`
    /// §4.14). An indent anywhere else is `fo:margin-left`.
    Indent,
    /// `textRotation="255"`, which is not a rotation but stacked letters — ODF's
    /// `style:direction="ttb"`, which `CellStyle` has no field for. Every other angle is
    /// `style:rotation-angle`.
    Rotation,
    /// An `indexed` colour past the workbook's palette.
    UnknownColour,
    /// A row with `ht="0"` or a column with `width="0"`: invisible, and not hidden. ODF's
    /// sizes are positive lengths, so the track is carried **hidden** instead — which unhides
    /// to the default size rather than to nothing. Per track.
    ZeroSize,
    /// Rows or columns grouped into an outline (`outlineLevel`). What a collapsed group
    /// hides is carried, as hidden tracks; the grouping is not. Per sheet.
    Outline,
    /// Panes split but not frozen. Per sheet. The selection, the zoom and whether gridlines and
    /// headers show are view state rather than document content, and are not counted.
    Pane,
    /// An autofilter criterion other than a set of values — a custom comparison, a top-ten
    /// rule, a dynamic date band, a colour. The rows Excel hid for it stay hidden; the rule
    /// that hid them is gone. Per filtered column.
    FilterCriterion,
    /// A sheet default width derived from `baseColWidth` with no `defaultColWidth` beside it —
    /// arithmetic not measured — or a hidden or author-sized `<col>` run to the sheet's edge,
    /// carried only as far as the content. Per sheet.
    SheetDefaultWidth,
    /// A number format a conditional-format rule's `dxf` applies while it holds. The rule is
    /// carried and draws what else it says; its style is a `CellStyle`, which holds no format
    /// (`doc/conditional-format.md` §1). Per rule.
    RuleFormat,
}

impl Appearance {
    /// Whether this piece would show on a cell with nothing in it — a fill or a diagonal does,
    /// an underline or an indent does not.
    #[must_use]
    pub(crate) fn shows_when_empty(self) -> bool {
        matches!(
            self,
            Appearance::PatternFill | Appearance::GradientFill | Appearance::Diagonal
        )
    }

    /// A plain-English name, for a report a person reads.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Appearance::Underline => tr_later!("double underline (drawn single)"),
            Appearance::Script => tr_later!("superscript or subscript"),
            Appearance::PatternFill => tr_later!("pattern fill"),
            Appearance::GradientFill => tr_later!("gradient fill"),
            Appearance::BorderPattern => tr_later!("dash-dot border (drawn dashed)"),
            Appearance::Diagonal => tr_later!("diagonal border"),
            Appearance::Fill => tr_later!("fill alignment (repeated content)"),
            Appearance::CenterAcross => tr_later!("centred across a selection"),
            Appearance::Distributed => tr_later!("distributed alignment"),
            Appearance::VerticalJustify => tr_later!("justified vertical alignment"),
            Appearance::Shrink => tr_later!("shrink to fit"),
            Appearance::Indent => tr_later!("indent from the right"),
            Appearance::Rotation => tr_later!("stacked text"),
            Appearance::UnknownColour => tr_later!("colour outside the palette"),
            Appearance::ZeroSize => tr_later!("zero-size row or column (carried hidden)"),
            Appearance::Outline => tr_later!("row or column outline (per sheet)"),
            Appearance::Pane => tr_later!("split panes (per sheet)"),
            Appearance::FilterCriterion => tr_later!("autofilter criterion (per column)"),
            Appearance::SheetDefaultWidth => tr_later!("sheet default column width (per sheet)"),
            Appearance::RuleFormat => {
                tr_later!("number format applied by a conditional rule (per rule)")
            }
        }
    }
}

/// What one cell format looks like, translated.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// `None` when there is nothing to carry: a plain cell has no style rather than an empty
    /// one, as in `odf/read.rs`.
    pub style: Option<CellStyle>,
    /// Sorted, each class once.
    pub lost: Vec<Appearance>,
    /// The font names a family other than the workbook's default font's — `Dropped::FontFamily`.
    pub family: bool,
    /// A theme colour with no theme to resolve it in — `Dropped::ThemeColor`.
    pub unresolved_theme: bool,
}

impl Look {
    /// Whether this look can be *seen* on a cell with nothing in it: a background or a border,
    /// carried or counted. A bold font or an alignment on an empty cell shows nothing, and
    /// dropping it from one loses nothing a person could have noticed.
    #[must_use]
    pub(crate) fn shows_when_empty(&self) -> bool {
        let carried = self.style.as_ref().is_some_and(|style| {
            style.background.is_some() || style.borders.iter().any(Option::is_some)
        });
        carried || self.lost.iter().any(|lost| lost.shows_when_empty())
    }
}

/// What the styles part says.
#[derive(Debug, Default)]
pub struct Styles {
    /// Per `<cellXfs>` entry, in order: what its number format translated to.
    xfs: Vec<Translation>,
    /// Per `<cellXfs>` entry, in order: what it looks like.
    looks: Vec<Look>,
    /// Per `<dxfs>` entry, in order: what a conditional-format rule naming it draws.
    dxfs: Vec<Look>,
    /// The default font's maximum digit width, in pixels; `None` where no part said.
    digit_px: Option<f64>,
    /// The default font's size in points; `None` where no part said.
    size: Option<f64>,
    /// Per `<cellXfs>` entry: its style and number format as every cell naming it shares them.
    shared: Vec<Shared>,
    palette: Palette,
}

/// One cell format's style and number format, shared by the cells naming it.
type Shared = (Option<Arc<CellStyle>>, Option<Arc<Format>>);

impl Styles {
    /// `#rrggbb` of a colour the workbook names outside its styles; `None` for the automatic one and
    /// one it does not define.
    #[must_use]
    pub(crate) fn color(&self, color: &Color) -> Option<String> {
        self.palette.resolve(color).hex().map(str::to_owned)
    }

    /// The kind a cell with `s="index"` holds — `None` for a plain number, and for an index
    /// the part does not have. An out-of-range `s` is a claim about a style nobody wrote, and
    /// reading it as "no format" is what every consumer does.
    #[must_use]
    pub fn kind(&self, index: usize) -> Option<NumberKind> {
        self.xfs.get(index).and_then(|xf| xf.kind)
    }

    /// What that cell's format lost on the way — empty where nothing did.
    #[must_use]
    pub fn lost(&self, index: usize) -> &[Unspellable] {
        static NONE: &[Unspellable] = &[];
        self.xfs.get(index).map_or(NONE, |xf| &xf.lost)
    }

    /// What a cell with `s="index"` looks like. `None` for an index the part does not have.
    #[must_use]
    pub fn look(&self, index: usize) -> Option<&Look> {
        self.looks.get(index)
    }

    /// What a conditional-format rule with `dxfId="index"` draws over a cell
    /// (`doc/xlsx-format.md` §4.12): **only what the `dxf` states**, nothing compared with the
    /// workbook's default, since a rule's style is drawn over the cell's own rather than
    /// instead of it.
    #[must_use]
    pub fn dxf(&self, index: usize) -> Option<&Look> {
        self.dxfs.get(index)
    }

    /// The style a cell with `s="index"` carries, shared with every other cell naming it.
    #[must_use]
    pub(crate) fn shared_style(&self, index: usize) -> Option<&Arc<CellStyle>> {
        self.shared.get(index).and_then(|(style, _)| style.as_ref())
    }

    /// The number format a cell with `s="index"` carries, shared the same way.
    #[must_use]
    pub(crate) fn shared_format(&self, index: usize) -> Option<&Arc<Format>> {
        self.shared
            .get(index)
            .and_then(|(_, format)| format.as_ref())
    }

    /// The default font's size in points — what a cell naming none is set in.
    #[must_use]
    pub(crate) fn default_size(&self) -> f64 {
        self.size.unwrap_or(DEFAULT_SIZE)
    }

    /// The unit of a column's width: the default font's digit, in pixels at 96 dpi.
    #[must_use]
    pub(crate) fn digit_px(&self) -> f64 {
        self.digit_px.unwrap_or(crate::sheet::DIGIT_PX)
    }
}

// ---- what the part says, before anything is resolved ----

#[derive(Clone, Debug, Default)]
struct Font {
    bold: bool,
    italic: bool,
    underline: bool,
    double: bool,
    strike: bool,
    script: bool,
    size: Option<f64>,
    color: Option<Color>,
    /// `<name val>`, or the theme's font scheme a `<scheme val>` names instead — either way a
    /// family, and the model carries none.
    family: Option<String>,
}

#[derive(Clone, Debug, Default)]
enum Fill {
    #[default]
    None,
    Solid(Option<Color>),
    Pattern,
    Gradient,
}

#[derive(Clone, Debug, Default)]
struct Border {
    /// In [`grind_sheet::style::EDGES`] order: `(style, colour)`.
    edges: [Option<(String, Option<Color>)>; 4],
    diagonal: bool,
}

#[derive(Clone, Debug, Default)]
struct Align {
    horizontal: Option<String>,
    vertical: Option<String>,
    wrap: bool,
    shrink: bool,
    /// `indent`, in Excel's steps.
    indent: i64,
    /// `textRotation`: 0–90 up, 91–180 down by `n - 90`, 255 stacked.
    rotation: i64,
}

#[derive(Clone, Debug, Default)]
struct Xf {
    num_fmt: Option<u32>,
    font: Option<usize>,
    fill: Option<usize>,
    border: Option<usize>,
    align: Option<Align>,
    /// `applyAlignment="0"`: on a named style's entry, that the style sets no alignment, whatever
    /// `<alignment>` it carries (`doc/xlsx-format.md` §4.4).
    no_alignment: bool,
    parent: Option<usize>,
}

/// One `<dxf>` — a *differential* format: each piece present only when it is stated.
#[derive(Clone, Debug, Default)]
struct Dxf {
    bold: Option<bool>,
    italic: Option<bool>,
    underline: bool,
    double: bool,
    strike: bool,
    script: bool,
    size: Option<f64>,
    color: Option<Color>,
    family: bool,
    fill: Fill,
    border: Border,
    num_fmt: bool,
}

#[derive(Default)]
struct Part {
    codes: BTreeMap<u32, String>,
    dxfs: Vec<Dxf>,
    fonts: Vec<Font>,
    fills: Vec<Fill>,
    borders: Vec<Border>,
    style_xfs: Vec<Xf>,
    cell_xfs: Vec<Xf>,
    indexed: Option<Vec<[u8; 3]>>,
}

/// Read the styles part, with the theme's colour scheme in `theme` attribute order. Never fails: a
/// styles part that will not parse leaves every cell a plain number with no look, and losing one
/// part is no reason to refuse a workbook.
#[must_use]
pub(crate) fn read(bytes: &[u8], theme: &[[u8; 3]]) -> Styles {
    let mut reader = Reader::new(bytes);
    if !matches!(reader.root(), Ok(Some((ref root, _))) if root.is("styleSheet")) {
        return Styles::default();
    }
    // Every table collected first and resolved after: ECMA-376 orders them `numFmts, fonts,
    // fills, borders, cellStyleXfs, cellXfs`, and a reader that relied on that order would be
    // relying on a producer doing what the schema says.
    let mut part = Part::default();
    let _ = reader.children(|reader, name, _| {
        if name.ns != Ns::Spreadsheet {
            return Ok(Handled::No);
        }
        match name.local.as_str() {
            "numFmts" => reader.children(|_, name, attrs| {
                if !name.is("numFmt") {
                    return Ok(Handled::No);
                }
                if let (Some(id), Some(code)) = (
                    attrs.plain("numFmtId").and_then(|id| id.parse().ok()),
                    attrs.plain("formatCode"),
                ) {
                    part.codes.insert(id, code.to_owned());
                }
                Ok(Handled::Yes)
            })?,
            "fonts" => reader.children(|reader, name, _| {
                if !name.is("font") {
                    return Ok(Handled::No);
                }
                part.fonts.push(font(reader)?);
                Ok(Handled::Yes)
            })?,
            "fills" => reader.children(|reader, name, _| {
                if !name.is("fill") {
                    return Ok(Handled::No);
                }
                part.fills.push(fill(reader)?);
                Ok(Handled::Yes)
            })?,
            "borders" => reader.children(|reader, name, attrs| {
                if !name.is("border") {
                    return Ok(Handled::No);
                }
                part.borders.push(border(reader, attrs)?);
                Ok(Handled::Yes)
            })?,
            "cellStyleXfs" => part.style_xfs = xfs(reader)?,
            "cellXfs" => part.cell_xfs = xfs(reader)?,
            "colors" => part.indexed = color::read_indexed(reader)?,
            "dxfs" => reader.children(|reader, name, _| {
                if !name.is("dxf") {
                    return Ok(Handled::No);
                }
                part.dxfs.push(dxf(reader)?);
                Ok(Handled::Yes)
            })?,
            _ => return Ok(Handled::No),
        }
        Ok(Handled::Yes)
    });
    part.resolve(theme)
}

impl Part {
    fn resolve(self, theme: &[[u8; 3]]) -> Styles {
        let palette = Palette {
            indexed: self
                .indexed
                .clone()
                .unwrap_or_else(|| color::PALETTE.to_vec()),
            theme: theme.to_vec(),
        };
        // What an id the cell format leaves out means: its named style's, then the first
        // entry of the table, which is what every producer puts there for "nothing".
        let pick = |xf: &Xf, id: fn(&Xf) -> Option<usize>| -> usize {
            id(xf)
                .or_else(|| self.style_xfs.get(xf.parent.unwrap_or(0)).and_then(id))
                .unwrap_or(0)
        };
        let default_font = self
            .cell_xfs
            .first()
            .and_then(|xf| self.fonts.get(pick(xf, |x| x.font)))
            .cloned()
            .unwrap_or_default();
        let base = Base {
            size: default_font.size.unwrap_or(DEFAULT_SIZE),
            color: default_font
                .color
                .as_ref()
                .map_or(Resolved::Automatic, |c| palette.resolve(c)),
            family: default_font.family.clone(),
        };
        let digit_px = Some(crate::sheet::digit_px(base.family.as_deref(), base.size));
        let size = Some(base.size);

        let none = Fill::None;
        let blank = Border::default();
        let mut xfs = Vec::with_capacity(self.cell_xfs.len());
        let mut looks = Vec::with_capacity(self.cell_xfs.len());
        for xf in &self.cell_xfs {
            // A file's own code wins over the built-in table, including for an id below 164:
            // the spec reserves those, and producers redefine them anyway. `applyNumberFormat`
            // is not consulted — §3.3.
            xfs.push(match xf.num_fmt {
                None => Translation::default(),
                Some(id) => match self.codes.get(&id) {
                    Some(code) => numfmt::of_code(code),
                    None => numfmt::of_builtin(id),
                },
            });
            let align = xf.align.as_ref().or_else(|| {
                self.style_xfs
                    .get(xf.parent.unwrap_or(0))
                    .filter(|p| !p.no_alignment)
                    .and_then(|p| p.align.as_ref())
            });
            looks.push(look(
                self.fonts
                    .get(pick(xf, |x| x.font))
                    .unwrap_or(&default_font),
                self.fills.get(pick(xf, |x| x.fill)).unwrap_or(&none),
                self.borders.get(pick(xf, |x| x.border)).unwrap_or(&blank),
                align,
                &base,
                &palette,
            ));
        }
        // A bottom on the default cell format is where text sits when nothing says
        // (`grind_sheet::look::valign`), so no cell carries it — `sample.xlsx`'s named style puts
        // it on every one. Anything else the default format sets is drawn on each cell: ODF has
        // no document default for an alignment, a fill or a border.
        let bottom = Some("bottom".to_owned());
        if looks
            .first()
            .and_then(|l| l.style.as_ref())
            .map(|s| &s.vertical_align)
            == Some(&bottom)
        {
            for look in &mut looks {
                if let Some(style) = look.style.as_mut().filter(|s| s.vertical_align == bottom) {
                    style.vertical_align = None;
                    if style.is_plain() {
                        look.style = None;
                    }
                }
            }
        }
        let dxfs = self.dxfs.iter().map(|d| dxf_look(d, &palette)).collect();
        let shared = looks
            .iter()
            .zip(&xfs)
            .map(|(look, xf): (&Look, &Translation)| {
                (
                    look.style.clone().map(Arc::new),
                    xf.format.clone().map(Arc::new),
                )
            })
            .collect();
        Styles {
            xfs,
            looks,
            dxfs,
            digit_px,
            size,
            shared,
            palette,
        }
    }
}

/// A `dxf` as the partial style a rule draws (`doc/xlsx-format.md` §4.12). Only what it states
/// is set: `<b val="0"/>` is `normal`, an override, where an absent `<b>` leaves the cell's own.
fn dxf_look(d: &Dxf, palette: &Palette) -> Look {
    let mut style = CellStyle::default();
    let mut lost = Vec::new();
    let mut unresolved_theme = false;
    let mut resolve = |color: &Color, lost: &mut Vec<Appearance>| match palette.resolve(color) {
        Resolved::Unknown(Missing::Theme) => {
            unresolved_theme = true;
            None
        }
        Resolved::Unknown(Missing::Index) => {
            lost.push(Appearance::UnknownColour);
            None
        }
        resolved => resolved.hex().map(str::to_owned),
    };
    style.font_weight = d.bold.map(|b| if b { "bold" } else { "normal" }.to_owned());
    style.font_style = d
        .italic
        .map(|i| if i { "italic" } else { "normal" }.to_owned());
    style.underline = d.underline.then(|| "solid".to_owned());
    style.line_through = d.strike.then(|| "solid".to_owned());
    style.font_size = d.size.map(|size| format!("{size}pt"));
    style.color = d.color.as_ref().and_then(|c| resolve(c, &mut lost));
    for (on, class) in [
        (d.double, Appearance::Underline),
        (d.script, Appearance::Script),
        (d.num_fmt, Appearance::RuleFormat),
    ] {
        if on {
            lost.push(class);
        }
    }
    match &d.fill {
        Fill::None => {}
        Fill::Solid(color) => {
            style.background = color.as_ref().and_then(|c| resolve(c, &mut lost));
        }
        Fill::Pattern => lost.push(Appearance::PatternFill),
        Fill::Gradient => lost.push(Appearance::GradientFill),
    }
    for (slot, edge) in style.borders.iter_mut().zip(&d.border.edges) {
        let Some((name, color)) = edge else { continue };
        let Some((width, line, pattern)) = line(name) else {
            continue;
        };
        if pattern {
            lost.push(Appearance::BorderPattern);
        }
        let color = color
            .as_ref()
            .and_then(|c| resolve(c, &mut lost))
            .unwrap_or_else(|| "#000000".to_owned());
        *slot = Some(format!("{width} {line} {color}"));
    }
    if d.border.diagonal {
        lost.push(Appearance::Diagonal);
    }
    lost.sort();
    lost.dedup();
    Look {
        style: (!style.is_plain()).then_some(style),
        lost,
        family: d.family,
        unresolved_theme,
    }
}

/// One `<dxf>`. Its font says only what it changes, its solid fill is its **`bgColor`** and a
/// `patternFill` with no `patternType` is solid — both the opposite of a cell format's
/// (`doc/xlsx-format.md` §4.12, measured).
fn dxf(reader: &mut Reader<'_>) -> crate::Result<Dxf> {
    let mut out = Dxf::default();
    reader.children(|reader, name, attrs| {
        if name.ns != Ns::Spreadsheet {
            return Ok(Handled::No);
        }
        match name.local.as_str() {
            "font" => reader.children(|_, name, attrs| {
                if name.ns != Ns::Spreadsheet {
                    return Ok(Handled::No);
                }
                match name.local.as_str() {
                    "b" => out.bold = Some(on(attrs)),
                    "i" => out.italic = Some(on(attrs)),
                    "strike" => out.strike = on(attrs),
                    "u" => (out.underline, out.double) = underline(attrs),
                    "vertAlign" => {
                        out.script =
                            matches!(attrs.plain("val"), Some("superscript" | "subscript"));
                    }
                    "sz" => {
                        out.size = attrs
                            .plain("val")
                            .and_then(|v| v.trim().parse::<f64>().ok())
                            .filter(|v| v.is_finite() && *v > 0.0);
                    }
                    "color" => out.color = Some(color::read(attrs)),
                    "name" => out.family = true,
                    _ => return Ok(Handled::No),
                }
                Ok(Handled::Yes)
            })?,
            "fill" => reader.children(|reader, name, attrs| {
                if name.is("gradientFill") {
                    out.fill = Fill::Gradient;
                    return Ok(Handled::No);
                }
                if !name.is("patternFill") {
                    return Ok(Handled::No);
                }
                let kind = attrs.plain("patternType").map(str::to_owned);
                let (mut fg, mut bg) = (None, None);
                reader.children(|_, name, attrs| {
                    if name.is("fgColor") {
                        fg = Some(color::read(attrs));
                    } else if name.is("bgColor") {
                        bg = Some(color::read(attrs));
                    }
                    Ok(Handled::No)
                })?;
                out.fill = match kind.as_deref() {
                    None | Some("solid") => Fill::Solid(bg.or(fg)),
                    Some("none") => Fill::None,
                    Some(_) => Fill::Pattern,
                };
                Ok(Handled::Yes)
            })?,
            "border" => out.border = border(reader, attrs)?,
            "numFmt" => out.num_fmt = true,
            _ => return Ok(Handled::No),
        }
        Ok(Handled::Yes)
    })?;
    Ok(out)
}

/// `<sz>` when a font states none: 11pt, the size Excel has given its default font since 2007
/// and the size the oracle writes for a workbook whose default font says nothing.
const DEFAULT_SIZE: f64 = 11.0;

/// The workbook's default font — what the cell format at index 0 is set in, which is what a
/// cell with no `s` gets. A size, colour or family equal to it is the document's default
/// rather than a property of the cell.
struct Base {
    size: f64,
    color: Resolved,
    family: Option<String>,
}

fn look(
    font: &Font,
    fill: &Fill,
    border: &Border,
    align: Option<&Align>,
    base: &Base,
    palette: &Palette,
) -> Look {
    let mut style = CellStyle::default();
    let mut lost = Vec::new();
    let mut unresolved_theme = false;
    let mut resolve = |color: &Color, lost: &mut Vec<Appearance>| match palette.resolve(color) {
        Resolved::Unknown(Missing::Theme) => {
            unresolved_theme = true;
            Resolved::Automatic
        }
        Resolved::Unknown(Missing::Index) => {
            lost.push(Appearance::UnknownColour);
            Resolved::Automatic
        }
        resolved => resolved,
    };

    // The font.
    style.font_weight = font.bold.then(|| "bold".to_owned());
    style.font_style = font.italic.then(|| "italic".to_owned());
    style.underline = font.underline.then(|| "solid".to_owned());
    style.line_through = font.strike.then(|| "solid".to_owned());
    let size = font.size.unwrap_or(base.size);
    if size != base.size {
        style.font_size = Some(format!("{size}pt"));
    }
    let ink = font
        .color
        .as_ref()
        .map_or(Resolved::Automatic, |c| resolve(c, &mut lost));
    if ink != base.color {
        style.color = ink.hex().map(str::to_owned);
    }
    for (on, class) in [
        (font.double, Appearance::Underline),
        (font.script, Appearance::Script),
    ] {
        if on {
            lost.push(class);
        }
    }
    let family = font.family.is_some() && font.family != base.family;

    // The fill: only `solid` has a translation, and its colour is the *foreground* — a
    // pattern's ink — whatever the name `bgColor` suggests.
    match fill {
        Fill::None => {}
        Fill::Solid(color) => {
            style.background = color
                .as_ref()
                .map(|c| resolve(c, &mut lost))
                .and_then(|r| r.hex().map(str::to_owned));
        }
        Fill::Pattern => lost.push(Appearance::PatternFill),
        Fill::Gradient => lost.push(Appearance::GradientFill),
    }

    // The border. An edge whose colour is automatic is drawn in the ink, which for a line is
    // black: ODF's border has no automatic colour, and the oracle writes `#000000` there.
    for (slot, edge) in style.borders.iter_mut().zip(&border.edges) {
        let Some((name, color)) = edge else { continue };
        let Some((width, line, pattern)) = line(name) else {
            continue;
        };
        if pattern {
            lost.push(Appearance::BorderPattern);
        }
        let color = color
            .as_ref()
            .map(|c| resolve(c, &mut lost))
            .and_then(|r| r.hex().map(str::to_owned))
            .unwrap_or_else(|| "#000000".to_owned());
        *slot = Some(format!("{width} {line} {color}"));
    }
    if border.diagonal {
        lost.push(Appearance::Diagonal);
    }

    // The alignment.
    if let Some(align) = align {
        let (horizontal, class) = match align.horizontal.as_deref() {
            Some("left") => (Some("start"), None),
            Some("center") => (Some("center"), None),
            Some("right") => (Some("end"), None),
            Some("justify") => (Some("justify"), None),
            Some("fill") => (Some("start"), Some(Appearance::Fill)),
            Some("centerContinuous") => (Some("center"), Some(Appearance::CenterAcross)),
            Some("distributed") => (Some("justify"), Some(Appearance::Distributed)),
            // `general` — text to the start, numbers to the end — is ODF's own default
            // (`style:text-align-source="value-type"`), which is no value at all.
            _ => (None, None),
        };
        style.align = horizontal.map(str::to_owned);
        lost.extend(class);
        style.vertical_align = match align.vertical.as_deref() {
            Some("top") => Some("top".to_owned()),
            Some("center") => Some("middle".to_owned()),
            Some("bottom") => Some("bottom".to_owned()),
            Some("justify" | "distributed") => {
                lost.push(Appearance::VerticalJustify);
                None
            }
            _ => None,
        };
        style.wrap = align.wrap.then(|| "wrap".to_owned());
        if align.shrink {
            lost.push(Appearance::Shrink);
        }
        // One step of Excel's indent is the oracle's 0.265cm — ten pixels at 96 dpi
        // (`doc/xlsx-format.md` §4.14). Measured from the right edge on right-aligned text,
        // which a left margin cannot say.
        if align.indent > 0 {
            match align.horizontal.as_deref() {
                Some("right") => lost.push(Appearance::Indent),
                _ => style.indent = Some(indent_length(align.indent)),
            }
        }
        style.rotation = match align.rotation {
            255 => {
                lost.push(Appearance::Rotation);
                None
            }
            up @ 1..=90 => Some(up.to_string()),
            down @ 91..=180 => Some((360 - (down - 90)).to_string()),
            _ => None,
        };
    }

    lost.sort();
    lost.dedup();
    Look {
        style: (!style.is_plain()).then_some(style),
        lost,
        family,
        unresolved_theme,
    }
}

/// `indent="n"` as the length the oracle writes for it: `n` × 0.2646cm, three decimals — the core's
/// own indent level, which every window's Increase Indent steps by.
fn indent_length(steps: i64) -> String {
    grind_sheet::format::indent_length(steps)
}

/// A border style's name as ODF's three parts: width, line, and whether a dash pattern was
/// lost. `None` for `none` and for a name ECMA-376 does not define.
///
/// The widths are the oracle's, read back from its conversion of `styles/borders.xlsx`
/// (`doc/xlsx-format.md` §4.3): 0.74pt for Excel's thin weight, 1.76pt for medium, 2.49pt for
/// thick and 0.06pt for hair. The lines are XSL-FO's, which `fo:border` takes (§20.183) —
/// `solid`, `dotted`, `dashed`, `double` — where the oracle writes LibreOffice's own
/// `fine-dashed`, `dash-dot`, `dash-dot-dot` and `double-thin`.
fn line(name: &str) -> Option<(&'static str, &'static str, bool)> {
    Some(match name {
        "thin" => ("0.74pt", "solid", false),
        "medium" => ("1.76pt", "solid", false),
        "thick" => ("2.49pt", "solid", false),
        "hair" => ("0.06pt", "solid", false),
        "double" => ("1.76pt", "double", false),
        "dotted" => ("0.74pt", "dotted", false),
        "dashed" => ("0.74pt", "dashed", false),
        "mediumDashed" => ("1.76pt", "dashed", false),
        "dashDot" | "dashDotDot" => ("0.74pt", "dashed", true),
        "mediumDashDot" | "mediumDashDotDot" | "slantDashDot" => ("1.76pt", "dashed", true),
        _ => return None,
    })
}

// ---- the readers, one per table ----

/// `<u>`: whether there is a line, and whether it is double. `single` when `val` is absent;
/// `none` is the one spelling of no underline, and the accounting kinds are their plain
/// namesakes set lower, which the oracle does not distinguish either (`doc/xlsx-format.md`
/// §4.13).
fn underline(attrs: &Attrs) -> (bool, bool) {
    match attrs.plain("val") {
        Some("none") => (false, false),
        Some("double" | "doubleAccounting") => (true, true),
        _ => (true, false),
    }
}

/// `<b/>`, `<i/>`, `<strike/>`: on unless `val` says otherwise (§18.8.2's `CT_BooleanProperty`,
/// whose `val` defaults to true).
fn on(attrs: &Attrs) -> bool {
    attrs.plain("val").is_none() || attrs.flag("val")
}

fn font(reader: &mut Reader<'_>) -> crate::Result<Font> {
    let mut font = Font::default();
    reader.children(|_, name, attrs| {
        if name.ns != Ns::Spreadsheet {
            return Ok(Handled::No);
        }
        match name.local.as_str() {
            "b" => font.bold = on(attrs),
            "i" => font.italic = on(attrs),
            "strike" => font.strike = on(attrs),
            "u" => (font.underline, font.double) = underline(attrs),
            "vertAlign" => {
                font.script = matches!(attrs.plain("val"), Some("superscript" | "subscript"));
            }
            "sz" => {
                font.size = attrs
                    .plain("val")
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.0);
            }
            "color" => font.color = Some(color::read(attrs)),
            "name" => font.family = attrs.plain("val").map(str::to_owned),
            "scheme" if font.family.is_none() => {
                font.family = attrs
                    .plain("val")
                    .filter(|v| *v != "none")
                    .map(|v| format!("scheme:{v}"));
            }
            _ => return Ok(Handled::No),
        }
        Ok(Handled::Yes)
    })?;
    Ok(font)
}

fn fill(reader: &mut Reader<'_>) -> crate::Result<Fill> {
    let mut fill = Fill::None;
    reader.children(|reader, name, attrs| {
        if name.is("gradientFill") {
            fill = Fill::Gradient;
            return Ok(Handled::No);
        }
        if !name.is("patternFill") {
            return Ok(Handled::No);
        }
        // §18.8.32: an absent `patternType` is `none`.
        match attrs.plain("patternType").unwrap_or("none") {
            "none" => {}
            "solid" => {
                let mut fg = None;
                reader.children(|_, name, attrs| {
                    if name.is("fgColor") {
                        fg = Some(color::read(attrs));
                    }
                    Ok(Handled::No)
                })?;
                fill = Fill::Solid(fg);
            }
            _ => fill = Fill::Pattern,
        }
        Ok(Handled::Yes)
    })?;
    Ok(fill)
}

fn border(reader: &mut Reader<'_>, attrs: &Attrs) -> crate::Result<Border> {
    let mut out = Border::default();
    let runs_either_way = attrs.flag("diagonalUp") || attrs.flag("diagonalDown");
    reader.children(|reader, name, attrs| {
        if name.ns != Ns::Spreadsheet {
            return Ok(Handled::No);
        }
        // `start` and `end` are the 2nd edition's names for left and right.
        let slot = match name.local.as_str() {
            "left" | "start" => Some(0),
            "right" | "end" => Some(1),
            "top" => Some(2),
            "bottom" => Some(3),
            "diagonal" => None,
            _ => return Ok(Handled::No),
        };
        let style = attrs.plain("style").unwrap_or("none").to_owned();
        let mut ink = None;
        reader.children(|_, name, attrs| {
            if name.is("color") {
                ink = Some(color::read(attrs));
            }
            Ok(Handled::No)
        })?;
        match slot {
            // `none`, like any other name [`line`] does not know, draws nothing.
            Some(i) => out.edges[i] = Some((style, ink)),
            // The `<diagonal>` supplies the line and the two flags say which way it runs; a
            // line with neither flag is drawn nowhere.
            None => out.diagonal = style != "none" && runs_either_way,
        }
        Ok(Handled::Yes)
    })?;
    Ok(out)
}

fn xfs(reader: &mut Reader<'_>) -> crate::Result<Vec<Xf>> {
    let mut out = Vec::new();
    reader.children(|reader, name, attrs| {
        if !name.is("xf") {
            return Ok(Handled::No);
        }
        let id = |local: &str| attrs.plain(local).and_then(|v| v.trim().parse().ok());
        let mut xf = Xf {
            num_fmt: id("numFmtId").and_then(|v: usize| u32::try_from(v).ok()),
            font: id("fontId"),
            fill: id("fillId"),
            border: id("borderId"),
            align: None,
            no_alignment: attrs.plain("applyAlignment").map(str::trim) == Some("0"),
            parent: id("xfId"),
        };
        reader.children(|_, name, attrs| {
            if !name.is("alignment") {
                return Ok(Handled::No);
            }
            let number = |local: &str| {
                attrs
                    .plain(local)
                    .and_then(|v| v.trim().parse::<i64>().ok())
                    .unwrap_or(0)
            };
            xf.align = Some(Align {
                horizontal: attrs.plain("horizontal").map(str::to_owned),
                vertical: attrs.plain("vertical").map(str::to_owned),
                wrap: attrs.flag("wrapText"),
                shrink: attrs.flag("shrinkToFit"),
                indent: number("indent").max(0),
                rotation: number("textRotation"),
            });
            Ok(Handled::Yes)
        })?;
        out.push(xf);
        Ok(Handled::Yes)
    })?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: &str = crate::names::MAIN_T;

    #[test]
    fn a_cell_format_is_a_date_through_its_number_format() {
        let xml = format!(
            r#"<styleSheet xmlns="{MAIN}">
                 <cellXfs count="4">
                   <xf numFmtId="0"/>
                   <xf numFmtId="14"/>
                   <xf numFmtId="164"/>
                   <xf numFmtId="165" applyNumberFormat="0"/>
                 </cellXfs>
                 <numFmts>
                   <numFmt numFmtId="164" formatCode="hh:mm:ss"/>
                   <numFmt numFmtId="165" formatCode="0.00"/>
                 </numFmts>
               </styleSheet>"#
        );
        let styles = read(xml.as_bytes(), &[]);
        assert_eq!(styles.kind(0), None);
        assert_eq!(styles.kind(1), Some(NumberKind::Date));
        // `numFmts` after `cellXfs` — against the schema's order, and still read.
        assert_eq!(styles.kind(2), Some(NumberKind::Time));
        assert_eq!(styles.kind(3), None);
        assert_eq!(styles.kind(99), None, "an index past the table");
    }

    #[test]
    fn a_file_may_redefine_a_built_in_id() {
        let xml = format!(
            r#"<styleSheet xmlns="{MAIN}">
                 <numFmts><numFmt numFmtId="14" formatCode="0.00"/></numFmts>
                 <cellXfs><xf numFmtId="14"/></cellXfs>
               </styleSheet>"#
        );
        assert_eq!(read(xml.as_bytes(), &[]).kind(0), None);
    }

    /// A styles part with the given tables, and cell formats whose `fontId`/`fillId`/
    /// `borderId` and alignment are given per entry. Entry 0 is the workbook's default.
    fn part(tables: &str, xfs: &str) -> Styles {
        let xml =
            format!(r#"<styleSheet xmlns="{MAIN}">{tables}<cellXfs>{xfs}</cellXfs></styleSheet>"#);
        read(xml.as_bytes(), &[])
    }

    fn style(styles: &Styles, index: usize) -> Option<CellStyle> {
        styles.look(index).and_then(|look| look.style.clone())
    }

    /// The workbook's default font is 11pt and black; a cell in it carries nothing, and a cell
    /// that differs carries exactly the difference.
    #[test]
    fn a_font_carries_what_differs_from_the_default_one() {
        let styles = part(
            r#"<fonts>
                 <font><sz val="11"/><color rgb="FF000000"/><name val="Calibri"/></font>
                 <font><b/><sz val="11"/><color rgb="FF000000"/><name val="Calibri"/></font>
                 <font><i val="0"/><sz val="14"/><color rgb="FFFF0000"/><name val="Calibri"/></font>
                 <font><u/><strike/><vertAlign val="superscript"/><name val="Georgia"/></font>
               </fonts>"#,
            r#"<xf fontId="0"/><xf fontId="1"/><xf fontId="2"/><xf fontId="3"/>"#,
        );
        assert_eq!(style(&styles, 0), None);
        assert_eq!(
            style(&styles, 1),
            Some(CellStyle {
                font_weight: Some("bold".into()),
                ..CellStyle::default()
            })
        );
        assert_eq!(
            style(&styles, 2),
            Some(CellStyle {
                font_size: Some("14pt".into()),
                color: Some("#ff0000".into()),
                ..CellStyle::default()
            }),
            "`<i val=\"0\"/>` is not italic"
        );
        let look = styles.look(3).unwrap();
        assert!(look.family, "Georgia is not the default Calibri");
        let carried = look.style.as_ref().unwrap();
        assert!(carried.is_underlined() && carried.is_struck());
        assert_eq!(look.lost, [Appearance::Script]);
        assert!(
            !styles.look(1).unwrap().family,
            "the default family costs nothing"
        );
    }

    /// `applyFont="0"` does not switch the cell format's own font off — `doc/xlsx-format.md`
    /// §4.4 — and an id the cell format leaves out comes from its named style.
    #[test]
    fn a_cell_format_uses_its_own_ids_and_inherits_the_missing_ones() {
        let styles = part(
            r#"<fonts><font/><font><b/></font><font><i/></font></fonts>
               <fills><fill><patternFill/></fill>
                 <fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/><bgColor indexed="64"/></patternFill></fill>
               </fills>
               <cellStyleXfs><xf fontId="0"/><xf fontId="2" fillId="1"/></cellStyleXfs>"#,
            r#"<xf fontId="0"/><xf fontId="1" xfId="1" applyFont="0"/>"#,
        );
        assert_eq!(
            style(&styles, 1),
            Some(CellStyle {
                font_weight: Some("bold".into()),
                background: Some("#ffff00".into()),
                ..CellStyle::default()
            }),
            "its own bold font, its named style's fill — the *foreground* of a solid one"
        );
    }

    #[test]
    fn only_a_solid_fill_is_a_background() {
        let styles = part(
            r#"<fills><fill><patternFill patternType="none"/></fill>
                 <fill><patternFill patternType="darkGrid"><fgColor rgb="FF0000FF"/></patternFill></fill>
                 <fill><gradientFill degree="90"><stop position="0"><color rgb="FFFFFFFF"/></stop></gradientFill></fill>
               </fills>"#,
            r#"<xf fillId="0"/><xf fillId="1"/><xf fillId="2"/>"#,
        );
        assert_eq!(style(&styles, 1), None, "a pattern is not its foreground");
        assert_eq!(styles.look(1).unwrap().lost, [Appearance::PatternFill]);
        assert_eq!(styles.look(2).unwrap().lost, [Appearance::GradientFill]);
    }

    /// Excel names a border; ODF spells one. The widths are the oracle's (§4.3).
    #[test]
    fn a_border_is_a_width_a_line_and_a_colour() {
        let styles = part(
            r#"<borders><border/>
                 <border><left style="thin"><color rgb="FFFF0000"/></left><right style="medium"/>
                   <top style="dashDot"/><bottom style="double"><color indexed="12"/></bottom></border>
                 <border diagonalUp="1"><diagonal style="thin"/></border>
               </borders>"#,
            r#"<xf borderId="0"/><xf borderId="1"/><xf borderId="2"/>"#,
        );
        let got = style(&styles, 1).unwrap();
        assert_eq!(
            got.borders,
            [
                Some("0.74pt solid #ff0000".into()),
                Some("1.76pt solid #000000".into()),
                Some("0.74pt dashed #000000".into()),
                Some("1.76pt double #0000ff".into()),
            ]
        );
        assert_eq!(styles.look(1).unwrap().lost, [Appearance::BorderPattern]);
        assert_eq!(style(&styles, 2), None);
        assert_eq!(styles.look(2).unwrap().lost, [Appearance::Diagonal]);
    }

    #[test]
    fn alignment_is_odfs_where_odf_has_a_word_for_it() {
        let styles = part(
            "",
            r#"<xf/>
               <xf><alignment horizontal="right" vertical="center" wrapText="1"/></xf>
               <xf><alignment horizontal="general" vertical="bottom"/></xf>
               <xf><alignment horizontal="centerContinuous" vertical="distributed" indent="2" textRotation="255"/></xf>"#,
        );
        assert_eq!(
            style(&styles, 1),
            Some(CellStyle {
                align: Some("end".into()),
                vertical_align: Some("middle".into()),
                wrap: Some("wrap".into()),
                ..CellStyle::default()
            })
        );
        assert_eq!(
            style(&styles, 2),
            Some(CellStyle {
                vertical_align: Some("bottom".into()),
                ..CellStyle::default()
            }),
            "general is no alignment; an explicit bottom is one"
        );
        assert_eq!(
            styles.look(3).unwrap().lost,
            [
                Appearance::CenterAcross,
                Appearance::VerticalJustify,
                Appearance::Rotation
            ]
        );
        assert_eq!(
            styles
                .look(3)
                .unwrap()
                .style
                .as_ref()
                .unwrap()
                .indent
                .as_deref(),
            Some("0.529cm")
        );
        let turned = part(
            "",
            r#"<xf/>
               <xf><alignment textRotation="45"/></xf>
               <xf><alignment textRotation="135"/></xf>
               <xf><alignment horizontal="right" indent="1"/></xf>"#,
        );
        let rotation = |i| style(&turned, i).and_then(|s| s.rotation);
        assert_eq!(rotation(1).as_deref(), Some("45"));
        assert_eq!(rotation(2).as_deref(), Some("315"), "135 is 45 down");
        assert_eq!(turned.look(3).unwrap().lost, [Appearance::Indent]);
    }

    /// Whatever the default cell format says, a cell saying the same carries nothing — the
    /// shape of `sample.xlsx`, whose named style bottom-aligns every cell.
    #[test]
    fn the_default_cell_format_is_the_documents_default() {
        let styles = part(
            r#"<fonts><font/><font><b/></font></fonts>
               <cellStyleXfs><xf><alignment vertical="bottom"/></xf></cellStyleXfs>"#,
            r#"<xf fontId="0" xfId="0"/><xf fontId="1" xfId="0"/><xf xfId="0"><alignment vertical="top"/></xf>"#,
        );
        assert_eq!(style(&styles, 0), None);
        assert_eq!(
            style(&styles, 1),
            Some(CellStyle {
                font_weight: Some("bold".into()),
                ..CellStyle::default()
            }),
            "bold, and not bottom-aligned by inheritance"
        );
        assert_eq!(
            style(&styles, 2).and_then(|s| s.vertical_align),
            Some("top".into())
        );
    }

    /// What else the default cell format sets is the cell's own: ODF's default cell is bottom-aligned
    /// and unfilled, so a workbook top-aligning everything says so on every cell.
    #[test]
    fn a_default_cell_format_that_is_not_odfs_default_is_on_every_cell() {
        let styles = part(
            r#"<fonts><font/></fonts>
               <fills><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/></patternFill></fill></fills>
               <cellStyleXfs><xf><alignment vertical="top"/></xf></cellStyleXfs>"#,
            r#"<xf xfId="0"/><xf xfId="0" fillId="1"/><xf xfId="0"><alignment vertical="bottom"/></xf>"#,
        );
        let top = Some("top".to_owned());
        assert_eq!(style(&styles, 0).and_then(|s| s.vertical_align), top);
        assert_eq!(style(&styles, 1).and_then(|s| s.vertical_align), top);
        assert_eq!(
            style(&styles, 2).and_then(|s| s.vertical_align),
            Some("bottom".into())
        );
    }

    /// Excel's `Hyperlink` style carries a top alignment it says it does not set (§4.4).
    #[test]
    fn a_style_that_sets_no_alignment_gives_none() {
        let styles = part(
            r#"<fonts><font/></fonts>
               <cellStyleXfs><xf/><xf applyAlignment="0"><alignment vertical="top"/></xf><xf><alignment vertical="top"/></xf></cellStyleXfs>"#,
            r#"<xf xfId="0"/><xf xfId="1" applyAlignment="1"/><xf xfId="2"/>"#,
        );
        assert_eq!(style(&styles, 1).and_then(|s| s.vertical_align), None);
        assert_eq!(
            style(&styles, 2).and_then(|s| s.vertical_align),
            Some("top".into())
        );
    }

    #[test]
    fn a_theme_colour_resolves_through_the_theme_or_is_counted() {
        let xml = format!(
            r#"<styleSheet xmlns="{MAIN}"><fonts><font/><font><color theme="4" tint="-0.25"/></font></fonts>
                 <cellXfs><xf fontId="0"/><xf fontId="1"/></cellXfs></styleSheet>"#
        );
        let mut theme = vec![
            [0xFF, 0xFF, 0xFF],
            [0, 0, 0],
            [0xE7, 0xE6, 0xE6],
            [0x44, 0x54, 0x6A],
        ];
        theme.push([0x44, 0x72, 0xC4]);
        let styles = read(xml.as_bytes(), &theme);
        assert_eq!(
            style(&styles, 1).and_then(|s| s.color),
            Some("#2f5597".into())
        );
        assert!(!styles.look(1).unwrap().unresolved_theme);

        let styles = read(xml.as_bytes(), &[]);
        assert_eq!(style(&styles, 1), None, "no theme: the ink, not a guess");
        assert!(styles.look(1).unwrap().unresolved_theme);
    }

    #[test]
    fn a_broken_part_is_no_formats_rather_than_no_workbook() {
        assert_eq!(read(b"not xml at all <<<", &[]).kind(0), None);
        assert_eq!(read(b"", &[]).kind(0), None);
    }

    #[test]
    fn only_a_fill_or_a_diagonal_shows_on_an_empty_cell() {
        for (class, shows) in [
            (Appearance::PatternFill, true),
            (Appearance::GradientFill, true),
            (Appearance::Diagonal, true),
            (Appearance::Underline, false),
            (Appearance::Script, false),
            (Appearance::BorderPattern, false),
        ] {
            assert_eq!(class.shows_when_empty(), shows, "{class:?}");
        }
        let styles = part(
            r#"<fonts><font/><font><b/></font></fonts>
               <fills><fill/><fill/><fill><patternFill patternType="solid"><fgColor rgb="FFFF0000"/></patternFill></fill>
                 <fill><patternFill patternType="gray125"/></fill></fills>
               <borders><border/><border><left style="thin"/></border></borders>"#,
            r#"<xf/><xf fontId="1"/><xf fillId="2"/><xf borderId="1"/><xf fillId="3"/>"#,
        );
        let shows: Vec<_> = (0..5)
            .map(|i| styles.look(i).unwrap().shows_when_empty())
            .collect();
        assert_eq!(shows, [false, false, true, true, true]);
    }

    #[test]
    fn an_indexed_palette_of_the_files_own_is_used() {
        let styles = part(
            r#"<colors><indexedColors><rgbColor rgb="FF123456"/></indexedColors></colors>
               <fonts><font/><font><color indexed="0"/></font></fonts>"#,
            r#"<xf/><xf fontId="1"/>"#,
        );
        assert_eq!(style(&styles, 1).unwrap().color.as_deref(), Some("#123456"));
    }

    fn dxf_of(font: &str) -> Look {
        let xml = format!(
            r#"<styleSheet xmlns="{MAIN}"><dxfs><dxf><font>{font}</font></dxf></dxfs></styleSheet>"#
        );
        read(xml.as_bytes(), &[]).dxf(0).unwrap().clone()
    }

    #[test]
    fn a_rules_font_states_each_of_its_parts() {
        let look = dxf_of(
            r#"<i/><strike/><vertAlign val="superscript"/><sz val="14"/><name val="Arial"/>"#,
        );
        let style = look.style.unwrap();
        assert_eq!(style.font_style.as_deref(), Some("italic"));
        assert_eq!(style.line_through.as_deref(), Some("solid"));
        assert_eq!(style.font_size.as_deref(), Some("14pt"));
        assert_eq!(look.lost, [Appearance::Script]);
        assert!(look.family);
        for size in ["0", "-2", "INF"] {
            assert_eq!(
                dxf_of(&format!(r#"<sz val="{size}"/>"#)).style,
                None,
                "{size}"
            );
        }
    }

    /// What a rule's look keeps, and what of it the model has no place for.
    #[test]
    fn a_rules_look_is_its_fill_its_borders_and_what_is_lost() {
        let of = |dxf: &str| {
            let xml =
                format!(r#"<styleSheet xmlns="{MAIN}"><dxfs><dxf>{dxf}</dxf></dxfs></styleSheet>"#);
            read(xml.as_bytes(), &[]).dxf(0).unwrap().clone()
        };
        let red = r#"<color rgb="FFFF0000"/>"#;
        for (dxf, lost) in [
            (
                r#"<font><b/><u val="double"/></font>"#,
                Appearance::Underline,
            ),
            (
                r#"<font><b/></font><numFmt numFmtId="200" formatCode="0"/>"#,
                Appearance::RuleFormat,
            ),
            (
                "<font><b/></font><fill><gradientFill/></fill>",
                Appearance::GradientFill,
            ),
            (
                r#"<font><b/></font><fill><patternFill patternType="darkGrid"/></fill>"#,
                Appearance::PatternFill,
            ),
            (
                r#"<font><b/><color indexed="200"/></font>"#,
                Appearance::UnknownColour,
            ),
            (
                r#"<font><b/></font><border><top style="dashDot"/></border>"#,
                Appearance::BorderPattern,
            ),
            (
                r#"<font><b/></font><border diagonalUp="1"><diagonal style="thin"/></border>"#,
                Appearance::Diagonal,
            ),
        ] {
            let look = of(dxf);
            assert_eq!(look.lost, [lost], "{dxf}");
            assert_eq!(look.style.unwrap().font_weight.as_deref(), Some("bold"));
            assert!(!look.unresolved_theme && !look.family);
        }

        let edges = format!(
            r#"<border><left style="thin">{red}</left><right style="none"/><top style="medium"/><bottom style="wavy"/></border>"#
        );
        let look = of(&edges);
        assert_eq!(
            look.style.unwrap().borders,
            [
                Some("0.74pt solid #ff0000".to_owned()),
                None,
                Some("1.76pt solid #000000".to_owned()),
                None,
            ]
        );
        assert_eq!(look.lost, []);

        // The mixed dashes of the medium weight stay medium.
        for name in ["mediumDashDot", "mediumDashDotDot", "slantDashDot"] {
            let look = of(&format!(
                r#"<border><top style="{name}">{red}</top></border>"#
            ));
            assert_eq!(
                look.style.unwrap().borders[2].as_deref(),
                Some("1.76pt dashed #ff0000"),
                "{name}"
            );
            assert_eq!(look.lost, [Appearance::BorderPattern], "{name}");
        }

        // Its solid fill is the background colour, and the other only where there is none.
        let fill = |inside: &str| {
            let look = of(&format!("<fill><patternFill{inside}</patternFill></fill>"));
            look.style.and_then(|style| style.background)
        };
        let (fg, bg) = (
            r#"<fgColor rgb="FF00FF00"/>"#,
            r#"<bgColor rgb="FF0000FF"/>"#,
        );
        assert_eq!(fill(&format!(">{fg}{bg}")).as_deref(), Some("#0000ff"));
        let solid = format!(r#" patternType="solid">{fg}"#);
        assert_eq!(fill(&solid).as_deref(), Some("#00ff00"));
        assert_eq!(fill(&format!(r#" patternType="none">{bg}"#)), None);

        let look = of(r#"<font><b val="0"/><i val="0"/><color theme="4"/></font>"#);
        assert!(look.unresolved_theme && look.lost.is_empty());
        let style = look.style.unwrap();
        assert_eq!(
            (style.font_weight.as_deref(), style.font_style.as_deref()),
            (Some("normal"), Some("normal"))
        );
        assert_eq!(style.color, None);
    }

    #[test]
    fn a_font_size_must_be_a_size_and_a_named_family_outranks_its_scheme() {
        let styles = part(
            r#"<fonts><font><sz val="11"/><name val="Calibri"/><scheme val="minor"/></font>
                 <font><sz val="0"/></font><font><sz val="INF"/></font><font><sz val="-3"/></font>
                 <font><sz val="11"/><name val="Georgia"/><scheme val="minor"/></font>
                 <font><u val="none"/></font></fonts>"#,
            r#"<xf/><xf fontId="1"/><xf fontId="2"/><xf fontId="3"/><xf fontId="4"/><xf fontId="5"/>"#,
        );
        for i in 1..=3 {
            assert_eq!(
                style(&styles, i).and_then(|s| s.font_size),
                None,
                "font {i}"
            );
        }
        assert!(
            styles.look(4).unwrap().family,
            "Georgia, whatever its scheme"
        );
        assert_eq!(style(&styles, 5).and_then(|s| s.underline), None);
    }

    #[test]
    fn every_line_has_its_width_and_style() {
        let styles = part(
            r#"<borders><border/>
                 <border><left style="hair"/><right style="dotted"/><top style="dashed"/><bottom style="mediumDashed"/></border>
                 <border><left style="none"/><diagonal style="thin"/></border>
               </borders>"#,
            r#"<xf/><xf borderId="1"/><xf borderId="2"/>"#,
        );
        assert_eq!(
            style(&styles, 1).unwrap().borders,
            [
                Some("0.06pt solid #000000".into()),
                Some("0.74pt dotted #000000".into()),
                Some("0.74pt dashed #000000".into()),
                Some("1.76pt dashed #000000".into()),
            ]
        );
        assert_eq!(
            style(&styles, 2),
            None,
            "none, and a diagonal running nowhere"
        );
        assert_eq!(styles.look(2).unwrap().lost, []);
    }
}
