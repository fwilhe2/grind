// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which face a block is set in on paper, and at what width. A block whose paragraph style the
//! document declares is set as that style says; otherwise in [`Role::of`]'s face, the choice every
//! shell makes, at [`BODY_PT`] times that role's scale. A run's direct formatting wins property by
//! property, as on screen. [`Column`] measures each block in its face, at its cell's width inside
//! a table and the column less its indent elsewhere.

use std::collections::HashMap;

use grind_core::layout::Metrics;
use grind_core::style::TextStyle;
use grind_text::BlockKind;
use grind_text::flow::{Across, Spacing};
use grind_text::look::Role;
use grind_text::table_look::TableLook;

use crate::metrics::Typesetter;

/// The body's size in points: Writer's default.
pub const BODY_PT: f64 = 12.0;

/// How a printed page is spaced, in points. Writer's numbers where it has an obvious one — a list
/// level indents a quarter inch (0.635 cm) — and round ones where it does not.
pub const SPACING: Spacing = Spacing {
    top: 0.0,
    gap: 6.0,
    heading: 12.0,
    indent: 18.0,
    cell_pad: 4.0,
};

/// One block's face on paper: a [`Metrics`] that sets a run in its own formatting where it has
/// some, in its paragraph style's where the run says nothing (`stated`), and in the role's
/// where neither does.
pub struct RoleFace<'a> {
    setter: &'a Typesetter,
    role: Role,
    /// What the block's paragraph style states — family, size, weight, slant — resolved down its
    /// chain (`grind_text::paragraph`). Empty for a role's own face.
    stated: TextStyle,
    /// The block's own line height, when its paragraph style states one.
    line: Option<LineRule>,
}

/// `fo:line-height` (`doc/odt-format.md` §5c, fact 10).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineRule {
    /// A share of the face's natural line, the extra below the text.
    Proportional(f32),
    /// A line exactly this many points tall.
    Fixed(f32),
}

impl LineRule {
    /// `"150%"` or a length; `normal`, anything unreadable or nothing at all is the natural line.
    #[must_use]
    pub fn parse(value: Option<&str>) -> Option<LineRule> {
        let value = value?.trim();
        match share(value) {
            Some(share) => Some(LineRule::Proportional(share as f32)),
            None => length(value).map(|points| LineRule::Fixed(points as f32)),
        }
    }
}

impl<'a> RoleFace<'a> {
    /// The same face with its paragraph style's line height.
    #[must_use]
    pub(crate) fn with_line(mut self, line: Option<LineRule>) -> Self {
        self.line = line;
        self
    }

    /// What a proportional line rule above 100% adds below each line, in points; nothing for
    /// any other.
    #[must_use]
    pub(crate) fn extra_below(&self) -> f32 {
        match self.line {
            Some(LineRule::Proportional(share)) => {
                let natural = self.setter.line_height(&self.style(&TextStyle::default()));
                natural * (share - 1.0).max(0.0)
            }
            _ => 0.0,
        }
    }

    pub fn new(setter: &'a Typesetter, role: Role) -> Self {
        RoleFace::stating(setter, role, TextStyle::default())
    }

    /// A role's face under what a paragraph style states.
    pub fn stating(setter: &'a Typesetter, role: Role, stated: TextStyle) -> Self {
        RoleFace {
            setter,
            role,
            stated,
            line: None,
        }
    }

    #[must_use]
    pub fn setter(&self) -> &'a Typesetter {
        self.setter
    }

    /// What a run formatted `run` is really set in, in a block of this role: every property the
    /// run leaves unsaid filled in from the role, and a percentage size made absolute.
    pub fn style(&self, run: &TextStyle) -> TextStyle {
        let role = BODY_PT * self.role.scale();
        let of = |style: &TextStyle, base: f64| {
            let size = style.font_size.as_deref()?;
            share(size).map(|share| share * base).or(length(size))
        };
        let base = of(&self.stated, role).unwrap_or(role);
        self.with_role(run, points(of(run, base).unwrap_or(base)))
    }

    /// `run` with the role's family, weight and slant wherever it states none, at `size`.
    fn with_role(&self, run: &TextStyle, size: String) -> TextStyle {
        let stated = &self.stated;
        TextStyle {
            font_family: run
                .font_family
                .clone()
                .or_else(|| {
                    self.role
                        .mono()
                        .then(|| grind_text::markdown::MONOSPACE.to_owned())
                })
                .or_else(|| stated.font_family.clone()),
            font_size: Some(size),
            font_weight: run
                .font_weight
                .clone()
                .or_else(|| stated.font_weight.clone())
                .or_else(|| self.role.bold().then(|| "bold".to_owned())),
            font_style: run
                .font_style
                .clone()
                .or_else(|| stated.font_style.clone())
                .or_else(|| self.role.italic().then(|| "italic".to_owned())),
            letter_spacing: run
                .letter_spacing
                .clone()
                .or_else(|| stated.letter_spacing.clone()),
            letter_kerning: run
                .letter_kerning
                .clone()
                .or_else(|| stated.letter_kerning.clone()),
            text_position: run.text_position.clone(),
            font_variant: run
                .font_variant
                .clone()
                .or_else(|| stated.font_variant.clone()),
            text_transform: run
                .text_transform
                .clone()
                .or_else(|| stated.text_transform.clone()),
            mid_word: run.mid_word,
        }
    }
}

impl Metrics for RoleFace<'_> {
    fn advances(&self, text: &str, style: &TextStyle, out: &mut Vec<f32>) {
        self.setter.advances(text, &self.style(style), out);
    }

    fn line_height(&self, style: &TextStyle) -> f32 {
        let natural = self.setter.line_height(&self.style(style));
        match self.line {
            None => natural,
            Some(LineRule::Proportional(share)) => natural * share,
            Some(LineRule::Fixed(height)) => height,
        }
    }

    fn hyphens(&self, language: &str, word: &str, head: usize, tail: usize) -> Vec<usize> {
        self.setter.hyphens(language, word, head, tail)
    }

    fn identity(&self) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let mut state = std::collections::hash_map::DefaultHasher::new();
        let RoleFace {
            setter,
            role,
            stated,
            line,
        } = self;
        setter.id().hash(&mut state);
        (role, stated).hash(&mut state);
        match line {
            None => 0u8.hash(&mut state),
            Some(LineRule::Proportional(share)) => (1u8, share.to_bits()).hash(&mut state),
            Some(LineRule::Fixed(height)) => (2u8, height.to_bits()).hash(&mut state),
        }
        Some(state.finish())
    }

    /// A proportional line keeps its text where a natural one has it; a fixed one shares the
    /// difference above and below the baseline as the face's ascent shares its natural line —
    /// the approximation `doc/odt-format.md` §5c fact 10 measures, within half a point.
    fn ascent(&self, style: &TextStyle) -> f32 {
        let set = self.style(style);
        let ascent = self.setter.ascent(&set);
        match self.line {
            Some(LineRule::Fixed(height)) => {
                let natural = self.setter.line_height(&set);
                ascent + (height - natural) * ascent / natural.max(f32::MIN_POSITIVE)
            }
            _ => ascent,
        }
    }
}

/// `"130%"` as 1.3, when it is a percentage above zero.
fn share(value: &str) -> Option<f64> {
    let percent: f64 = value.trim().strip_suffix('%')?.trim().parse().ok()?;
    (percent > 0.0).then_some(percent / 100.0)
}

/// A length above zero, in points.
fn length(value: &str) -> Option<f64> {
    let mm = grind_core::style::length_mm(value.trim())?;
    (mm > 0.0).then_some(mm * 72.0 / 25.4)
}

/// A size in points as an ODF length, without the float noise a scale leaves (`21.6pt`, not
/// `21.6000000000000014pt`).
fn points(size: f64) -> String {
    let rounded = (size * 1000.0).round() / 1000.0;
    format!("{rounded}pt")
}

/// One [`RoleFace`] per role, in [`Role::ALL`]'s order.
pub(crate) fn role_faces(setter: &Typesetter) -> Vec<RoleFace<'_>> {
    Role::ALL
        .iter()
        .map(|role| RoleFace::new(setter, *role))
        .collect()
}

/// Tables' looks as a [`grind_text::Faces`] for the parts of one that are about tables — what
/// `grind_text::flow::across_with` lays cells out by before the page's own [`Column`] exists.
/// Every length in points.
pub struct TableLooks<'a>(pub &'a HashMap<String, TableLook>);

impl grind_text::Faces for TableLooks<'_> {
    fn of(&self, _: usize, _: &BlockKind, _: Option<&str>) -> (f32, &dyn Metrics) {
        (1.0, &grind_text::Fixed)
    }

    fn columns(&self, table: &str) -> Option<Vec<Option<f64>>> {
        let look = self.0.get(table)?;
        let points: Vec<Option<f64>> = look
            .columns
            .iter()
            .map(|w| w.map(|mm| mm * 72.0 / 25.4))
            .collect();
        points.iter().any(Option::is_some).then_some(points)
    }

    fn table_span(&self, table: &str, column: f64) -> Option<(f64, f64)> {
        self.0.get(table)?.placement.as_ref()?.span(column)
    }

    /// A cell's padding, and above and below it the room its borders take: Writer stacks a
    /// row's top border, padding, content and padding, and the table's bottom border under its
    /// last row, but sets text in from a column's edge by the padding alone, whatever the border
    /// (`doc/odt-format.md` §5c fact 18).
    fn cell_pad(&self, table: &str, row: u32, column: u32) -> Option<[f64; 4]> {
        let look = self.0.get(table)?;
        // A cell with no style of its own in a table whose document styles its cells has no
        // padding, as Writer sets one (`doc/odt-format.md` §5c fact 73).
        let padding = match look.cell(row, column) {
            Some(cell) => cell.padding,
            None if !look.cells.is_empty() => [0.0; 4],
            None => return None,
        };
        let [top, right, bottom, left] = padding.map(|mm| mm * 72.0 / 25.4);
        Some([
            top + look.band_above(row, column),
            right,
            bottom + look.band_below(row, column),
            left,
        ])
    }

    fn cell_drop(&self, table: &str, row: u32, column: u32) -> f64 {
        let look = self.0.get(table).and_then(|look| look.cell(row, column));
        match look.and_then(|cell| cell.vertical_align.as_deref()) {
            Some("middle") => 0.5,
            Some("bottom") => 1.0,
            _ => 0.0,
        }
    }

    fn header_row(&self, table: &str, row: u32) -> bool {
        self.0
            .get(table)
            .is_some_and(|look| look.header_rows.contains(&row))
    }

    fn row_kept(&self, table: &str, row: u32) -> bool {
        self.0
            .get(table)
            .is_some_and(|look| look.kept_rows.contains(&row))
    }

    fn row_height(&self, table: &str, row: u32) -> Option<f64> {
        self.0
            .get(table)?
            .row_heights
            .get(&row)
            .copied()
            .map(grind_core::page::pt)
    }
}

/// The room a declared paragraph style gives its block on paper, in points: the flow's
/// [`grind_text::flow::Space`], and the right margin, which only narrows the measure.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Room {
    pub space: grind_text::flow::Space,
    pub right: f64,
}

/// The face the block at `index`, of `kind` and `style`, is set in: its own where its paragraph
/// style states one, its role's otherwise.
#[must_use]
pub(crate) fn face_for<'a>(
    faces: &'a [RoleFace<'a>],
    blocks: &'a HashMap<usize, RoleFace<'a>>,
    index: usize,
    kind: &BlockKind,
    style: Option<&str>,
) -> &'a RoleFace<'a> {
    if let Some(face) = blocks.get(&index) {
        return face;
    }
    let role = Role::of(kind, style);
    let slot = Role::ALL.iter().position(|each| *each == role).unwrap_or(0);
    &faces[slot]
}

/// A paragraph's alignment, how a justified one sets its last line, and whether it spreads
/// a line of one word (`grind_core::layout::Setting`).
pub type Aligned = (grind_core::layout::Align, grind_core::layout::Align, bool);

/// The page's [`grind_text::Faces`]. The cell map is built before this is, because
/// `Faces::of` is called while `App` holds its read lock ([`grind_text::flow::across`]).
pub struct Column<'a> {
    pub faces: &'a [RoleFace<'a>],
    /// A face of its own for each block whose paragraph style states something about its text,
    /// by block index; every other block is set in its role's face.
    pub blocks: &'a HashMap<usize, RoleFace<'a>>,
    /// The space above and below each block whose declared paragraph style decides it, in
    /// points ([`grind_text::Faces::spacing`]); every other block is spaced as on screen.
    pub spacing: &'a HashMap<usize, Room>,
    /// What each block's paragraph style says about page breaks around it
    /// ([`grind_text::Faces::breaks`]); a block with nothing to say keeps the paginator's rules.
    pub breaks: &'a HashMap<usize, grind_text::page::Breaks>,
    /// What each spaced block keeps at the top and the foot of a page
    /// ([`grind_text::Faces::kept`]).
    pub kept: &'a HashMap<usize, grind_text::page::Kept>,
    /// Each block's first-line indent in points, where its paragraph style states one.
    pub indents: &'a HashMap<usize, f32>,
    /// Each block's tab stops in points, where its paragraph style places any.
    pub tabs: &'a HashMap<usize, grind_core::layout::Tabs>,
    /// Each block's alignment, where its paragraph style states one other than the start.
    pub aligns: &'a HashMap<usize, Aligned>,
    /// Each block's least line height, in points.
    pub leasts: &'a HashMap<usize, f32>,
    /// Each block's hyphenation, where its paragraph style asks for it.
    pub hyphenations: &'a HashMap<usize, grind_core::layout::Hyphenate>,
    /// Each block's pictures set as characters, by character offset.
    pub objects: &'a HashMap<usize, Vec<(usize, grind_core::layout::Object)>>,
    /// How far above and below its baseline each block's label reaches, where it has one.
    pub labels: &'a HashMap<usize, grind_core::layout::Object>,
    /// The footnotes each block cites — the character each is cited at and its height, in
    /// points — and the height of the rule over a page's.
    pub notes: &'a HashMap<usize, Vec<(usize, f64)>>,
    pub rule: f64,
    /// Each table's look, by name ([`grind_text::table_look`]).
    pub looks: &'a HashMap<String, TableLook>,
    /// The text area's width, in points.
    pub width: f64,
    pub across: &'a HashMap<usize, Across>,
}

impl Column<'_> {
    /// The face the block at `index`, of `kind` and `style`, is set in.
    #[must_use]
    pub fn face(&self, index: usize, kind: &BlockKind, style: Option<&str>) -> &RoleFace<'_> {
        face_for(self.faces, self.blocks, index, kind, style)
    }
}

impl grind_text::Faces for Column<'_> {
    fn of(&self, index: usize, kind: &BlockKind, style: Option<&str>) -> (f32, &dyn Metrics) {
        let width = match (self.across.get(&index), self.spacing.get(&index)) {
            (Some(cell), room) => {
                cell.width - room.map_or(0.0, |room| room.space.left + room.right)
            }
            (None, Some(room)) => SPACING.measure(kind, self.width) - room.space.left - room.right,
            (None, None) => SPACING.measure(kind, self.width),
        };
        ((width as f32).max(1.0), self.face(index, kind, style))
    }

    fn spacing(&self, index: usize) -> Option<grind_text::flow::Space> {
        self.spacing.get(&index).map(|room| room.space)
    }

    fn breaks(&self, index: usize) -> Option<grind_text::page::Breaks> {
        self.breaks.get(&index).copied()
    }

    fn kept(&self, index: usize) -> grind_text::page::Kept {
        self.kept.get(&index).copied().unwrap_or_default()
    }

    fn setting(&self, index: usize) -> grind_core::layout::Setting {
        grind_core::layout::Setting {
            first: self.indents.get(&index).copied().unwrap_or(0.0),
            tabs: self.tabs.get(&index).cloned().unwrap_or_default(),
            align: self.aligns.get(&index).map_or_default(|a| a.0),
            last: self.aligns.get(&index).map_or_default(|a| a.1),
            single_word: self.aligns.get(&index).is_some_and(|a| a.2),
            hyphenate: self.hyphenations.get(&index).cloned(),
            objects: self.objects.get(&index).cloned().unwrap_or_default(),
            label: self.labels.get(&index).copied().unwrap_or_default(),
            least: self.leasts.get(&index).copied().unwrap_or(0.0),
        }
    }

    fn columns(&self, table: &str) -> Option<Vec<Option<f64>>> {
        TableLooks(self.looks).columns(table)
    }

    fn footnotes(&self, index: usize) -> Vec<(usize, f64)> {
        self.notes.get(&index).cloned().unwrap_or_default()
    }

    fn footnote_rule(&self) -> f64 {
        self.rule
    }

    fn table_span(&self, table: &str, column: f64) -> Option<(f64, f64)> {
        TableLooks(self.looks).table_span(table, column)
    }

    fn cell_pad(&self, table: &str, row: u32, column: u32) -> Option<[f64; 4]> {
        TableLooks(self.looks).cell_pad(table, row, column)
    }

    fn cell_drop(&self, table: &str, row: u32, column: u32) -> f64 {
        TableLooks(self.looks).cell_drop(table, row, column)
    }

    fn header_row(&self, table: &str, row: u32) -> bool {
        TableLooks(self.looks).header_row(table, row)
    }

    fn row_kept(&self, table: &str, row: u32) -> bool {
        TableLooks(self.looks).row_kept(table, row)
    }

    fn row_height(&self, table: &str, row: u32) -> Option<f64> {
        TableLooks(self.looks).row_height(table, row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fonts::Fonts;
    use grind_text::Faces;

    fn run(family: Option<&str>, size: Option<&str>, bold: bool) -> TextStyle {
        TextStyle {
            font_family: family.map(str::to_owned),
            font_size: size.map(str::to_owned),
            font_weight: bold.then(|| "bold".to_owned()),
            font_style: None,
            ..TextStyle::default()
        }
    }

    #[test]
    fn a_plain_run_takes_its_blocks_face() {
        let setter = Typesetter::new(Fonts::bundled());
        let body = RoleFace::new(&setter, Role::Body).style(&TextStyle::default());
        assert_eq!(body.font_size.as_deref(), Some("12pt"));
        assert_eq!(body.font_weight, None);
        let heading = RoleFace::new(&setter, Role::Heading(1)).style(&TextStyle::default());
        assert_eq!(heading.font_size.as_deref(), Some("21.6pt"));
        assert_eq!(heading.font_weight.as_deref(), Some("bold"));
        let subtitle = RoleFace::new(&setter, Role::Subtitle).style(&TextStyle::default());
        assert_eq!(subtitle.font_style.as_deref(), Some("italic"));
        let code = RoleFace::new(&setter, Role::Code).style(&TextStyle::default());
        assert_eq!(code.font_family.as_deref(), Some("monospace"));
    }

    #[test]
    fn a_runs_own_formatting_wins_property_by_property() {
        let setter = Typesetter::new(Fonts::bundled());
        let heading = RoleFace::new(&setter, Role::Heading(2));
        let set = heading.style(&run(Some("Liberation Sans"), Some("9pt"), false));
        assert_eq!(set.font_family.as_deref(), Some("Liberation Sans"));
        assert_eq!(set.font_size.as_deref(), Some("9pt"));
        assert_eq!(
            set.font_weight.as_deref(),
            Some("bold"),
            "the heading's weight stays"
        );
    }

    #[test]
    fn a_percentage_size_is_of_the_blocks_own_size() {
        let setter = Typesetter::new(Fonts::bundled());
        let set = RoleFace::new(&setter, Role::Heading(1)).style(&run(None, Some("50%"), false));
        assert_eq!(set.font_size.as_deref(), Some("10.8pt"));
    }

    /// A run's size, else its paragraph style's, else its role's: a percentage is of the next.
    #[test]
    fn a_size_is_the_runs_then_the_styles_then_the_roles() {
        let setter = Typesetter::new(Fonts::bundled());
        let size = |stated: Option<&str>, own: Option<&str>| {
            let stated = run(None, stated, false);
            let face = RoleFace::stating(&setter, Role::Body, stated);
            face.style(&run(None, own, false)).font_size.unwrap()
        };
        for (stated, own, set) in [
            (None, None, "12pt"),
            (Some("20pt"), None, "20pt"),
            (Some("150%"), None, "18pt"),
            (Some("150%"), Some("50%"), "9pt"),
            (Some("20pt"), Some("1in"), "72pt"),
            (Some("20pt"), Some("0.5cm"), "14.173pt"),
            (Some("20pt"), Some("0%"), "20pt"),
            (Some("20pt"), Some("0pt"), "20pt"),
            (Some("20pt"), Some("large"), "20pt"),
            (Some("0%"), None, "12pt"),
            (Some("0pt"), None, "12pt"),
        ] {
            assert_eq!(size(stated, own), set, "{stated:?} {own:?}");
        }
    }

    /// What a face measures is kept under its identity: another where anything of it differs.
    #[test]
    fn a_face_is_told_from_every_other() {
        let setters = [(); 2].map(|()| Typesetter::new(Fonts::bundled()));
        let of = |setter, role, size, line| {
            let face = RoleFace::stating(setter, role, run(None, size, false));
            face.with_line(LineRule::parse(line)).identity().unwrap()
        };
        let one = || of(&setters[0], Role::Body, None, None);
        assert_eq!(one(), one());
        let mut all = vec![
            one(),
            of(&setters[1], Role::Body, None, None),
            of(&setters[0], Role::Heading(1), None, None),
            of(&setters[0], Role::Body, Some("9pt"), None),
            of(&setters[0], Role::Body, None, Some("100%")),
            of(&setters[0], Role::Body, None, Some("200%")),
            of(&setters[0], Role::Body, None, Some("1pt")),
        ];
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 7);
    }

    #[test]
    fn a_heading_measures_wider_than_a_paragraph_of_the_same_text() {
        let setter = Typesetter::new(Fonts::bundled());
        let faces = role_faces(&setter);
        let width = |role: usize| {
            let mut out = Vec::new();
            faces[role].advances("Grind", &TextStyle::default(), &mut out);
            *out.last().unwrap()
        };
        assert!(width(1) > width(0) * 1.7);
    }

    /// `doc/odt-format.md` §5c fact 10: a proportional line height scales the line and leaves
    /// the text where it was, the extra below; a fixed one is the line's whole height.
    #[test]
    fn a_line_height_scales_or_fixes_the_line() {
        let setter = Typesetter::new(Fonts::bundled());
        let natural = RoleFace::new(&setter, Role::Body);
        let doubled =
            RoleFace::new(&setter, Role::Body).with_line(Some(LineRule::Proportional(2.0)));
        let fixed = RoleFace::new(&setter, Role::Body).with_line(Some(LineRule::Fixed(28.35)));
        let plain = TextStyle::default();
        assert!((doubled.line_height(&plain) - 2.0 * natural.line_height(&plain)).abs() < 1e-4);
        assert_eq!(doubled.ascent(&plain), natural.ascent(&plain));
        assert!((fixed.line_height(&plain) - 28.35).abs() < 1e-4);
        let ascent = fixed.ascent(&plain);
        assert!(ascent > 21.0 && ascent < 23.0, "22.14 measured: {ascent}");
        assert_eq!(
            LineRule::parse(Some("200%")),
            Some(LineRule::Proportional(2.0))
        );
        assert_eq!(LineRule::parse(Some("1in")), Some(LineRule::Fixed(72.0)));
        assert_eq!(
            LineRule::parse(Some(" 90 % ")),
            Some(LineRule::Proportional(0.9))
        );
        for none in ["normal", "0%", "-10%", "0cm", "-1cm", "%"] {
            assert_eq!(LineRule::parse(Some(none)), None, "{none}");
        }
        assert_eq!(doubled.extra_below(), natural.line_height(&plain));
        let tight = LineRule::parse(Some("90%"));
        let tight = RoleFace::new(&setter, Role::Body).with_line(tight);
        assert_eq!((tight.extra_below(), fixed.extra_below()), (0.0, 0.0));
        assert_eq!(LineRule::parse(None), None);
    }

    #[test]
    fn a_list_item_is_set_narrower_and_a_cell_at_its_own_width() {
        let setter = Typesetter::new(Fonts::bundled());
        let faces = role_faces(&setter);
        let across = HashMap::from([(
            3,
            Across {
                left: 100.0,
                width: 120.0,
            },
        )]);
        let blocks = HashMap::new();
        let spacing = HashMap::new();
        let breaks = HashMap::new();
        let indents = HashMap::new();
        let tabs = HashMap::new();
        let aligns = HashMap::new();
        let leasts = HashMap::new();
        let hyphenations = HashMap::new();
        let objects = HashMap::new();
        let labels = HashMap::new();
        let notes = HashMap::new();
        let looks = HashMap::new();
        let kept = HashMap::new();
        let column = Column {
            kept: &kept,
            indents: &indents,
            tabs: &tabs,
            aligns: &aligns,
            leasts: &leasts,
            hyphenations: &hyphenations,
            objects: &objects,
            labels: &labels,
            notes: &notes,
            rule: 0.0,
            looks: &looks,
            faces: &faces,
            blocks: &blocks,
            spacing: &spacing,
            breaks: &breaks,
            width: 480.0,
            across: &across,
        };
        assert_eq!(column.of(0, &BlockKind::Paragraph, None).0, 480.0);
        assert_eq!(column.of(1, &BlockKind::bullet(2), None).0, 444.0);
        assert_eq!(column.of(3, &BlockKind::Paragraph, None).0, 120.0);
    }
}
