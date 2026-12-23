// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Paragraph styles, resolved for layout and never written (`doc/pdf-export.md`). A printed page
//! must look the way the document says, and in a Writer document that lives in the style chain —
//! `P1` (automatic) → `Standard` → the default paragraph style — so the properties a page needs
//! are read verbatim and [`resolve`] walks the chain. A save keeps the styles because the envelope
//! carries `office:styles` untouched.
//!
//! Inheritance is ODF's (`style:parent-style-name`, rng:12081): an unstated property is the
//! parent's, with the default style (rng:12049) under every chain. A percentage font size is a
//! share of the parent's resolved size — `130%` of a 14 pt `Heading` is 18.2 pt.

use std::collections::HashMap;

use grind_core::style::length_mm;

use crate::style::CharStyle;

/// The properties of a paragraph style that decide how its text is laid out on a page, ODF values
/// verbatim.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParagraphProps {
    // `style:paragraph-properties`
    pub margin_top: Option<String>,
    pub margin_bottom: Option<String>,
    pub margin_left: Option<String>,
    pub margin_right: Option<String>,
    pub text_indent: Option<String>,
    pub line_height: Option<String>,
    /// `style:line-height-at-least`, ignored beside a `fo:line-height`.
    pub line_height_at_least: Option<String>,
    pub text_align: Option<String>,
    /// `fo:text-align-last` and `style:justify-single-word`: how a justified paragraph sets its
    /// last line, and a line with one word (`doc/odt-format.md` §5c fact 53).
    pub text_align_last: Option<String>,
    pub justify_single_word: Option<String>,
    pub break_before: Option<String>,
    pub break_after: Option<String>,
    pub keep_with_next: Option<String>,
    pub widows: Option<String>,
    pub orphans: Option<String>,
    /// `style:master-page-name` on the style: the master page a paragraph in it starts. Empty is
    /// none.
    pub master_page: Option<String>,
    /// `style:list-style-name` on the style: the list style its paragraphs are items of. Empty
    /// is none; a style naming one places its items by its own indents (`doc/odt-format.md` §5c
    /// fact 42).
    pub list_style: Option<String>,
    /// `style:page-number` on the style: `auto`, or the number the page it starts restarts the
    /// counting at (`doc/pdf-export.md`).
    pub page_number: Option<String>,
    /// `style:tab-stop-distance` — the interval between the default tab stops.
    pub tab_stop_distance: Option<String>,
    /// `style:tab-stops`, in order. A style stating its own replaces its parent's set whole.
    pub tab_stops: Option<Vec<TabStop>>,
    /// `fo:border-top`, `-right`, `-bottom`, `-left`, each from `fo:border` where unstated.
    pub border: [Option<String>; 4],
    /// A `double` border's widths by side ([`crate::table_look::CellLook::line_widths`]).
    pub border_widths: [Option<[f64; 3]>; 4],
    /// `fo:padding-top` and the rest, in the same order, each from `fo:padding` where unstated.
    pub padding: [Option<String>; 4],
    pub background_color: Option<String>,
    /// `style:join-border`: whether the box joins the next paragraph's equal one.
    pub join_border: Option<String>,
    /// `style:contextual-spacing`: no space between this and a neighbour of the same named style.
    pub contextual_spacing: Option<String>,
    // `style:text-properties` — the four that change how wide text is
    pub font_family: Option<String>,
    pub font_size: Option<String>,
    pub font_weight: Option<String>,
    pub font_style: Option<String>,
    /// `fo:letter-spacing` and `style:letter-kerning` (`doc/odt-format.md` §5c facts 51, 52).
    pub letter_spacing: Option<String>,
    pub letter_kerning: Option<String>,
    /// `fo:font-variant`: `small-caps` (`doc/odt-format.md` §5c fact 56).
    pub font_variant: Option<String>,
    /// `fo:text-transform` (`doc/odt-format.md` §5c fact 62).
    pub text_transform: Option<String>,
    /// `fo:hyphenate`, and the fewest letters a break leaves before and after it
    /// (`fo:hyphenation-remain-char-count`, `-push-char-count`; `doc/odt-format.md` §5c
    /// fact 55).
    pub hyphenate: Option<String>,
    pub hyphenation_remain: Option<String>,
    pub hyphenation_push: Option<String>,
    /// `fo:color`: the ink of the paragraph's text where a run states none.
    pub color: Option<String>,
    /// `fo:language` and `fo:country`: the language spelling is checked against
    /// (`doc/spelling.md`).
    pub language: Option<String>,
    pub country: Option<String>,
}

impl ParagraphProps {
    /// Every property `over` states replaces this one's, except a percentage size, a share of the
    /// size here.
    fn layer(&mut self, over: &ParagraphProps) {
        let size = match (over.font_size.as_deref(), self.font_size.as_deref()) {
            (Some(child), Some(base)) => {
                relative_size(child, base).or_else(|| Some(child.to_owned()))
            }
            (Some(child), None) => Some(child.to_owned()),
            (None, base) => base.map(str::to_owned),
        };
        // Space above, space below and contextual spacing are inherited as one
        // (`doc/odt-format.md` §5c fact 31).
        if over.margin_top.is_some()
            || over.margin_bottom.is_some()
            || over.contextual_spacing.is_some()
        {
            self.margin_top.clone_from(&over.margin_top);
            self.margin_bottom.clone_from(&over.margin_bottom);
            self.contextual_spacing.clone_from(&over.contextual_spacing);
        }
        // How tall a line is, stated either way, replaces both (§5c fact 96).
        if over.line_height.is_some() || over.line_height_at_least.is_some() {
            self.line_height.clone_from(&over.line_height);
            self.line_height_at_least
                .clone_from(&over.line_height_at_least);
        }
        let sides = self.border.iter_mut().zip(&over.border);
        for (mine, theirs) in sides.chain(self.padding.iter_mut().zip(&over.padding)) {
            if theirs.is_some() {
                mine.clone_from(theirs);
            }
        }
        for (mine, theirs) in self.border_widths.iter_mut().zip(over.border_widths) {
            *mine = theirs.or(*mine);
        }
        let fields: [(&mut Option<String>, &Option<String>); 26] = [
            (&mut self.font_variant, &over.font_variant),
            (&mut self.text_transform, &over.text_transform),
            (&mut self.hyphenate, &over.hyphenate),
            (&mut self.hyphenation_remain, &over.hyphenation_remain),
            (&mut self.hyphenation_push, &over.hyphenation_push),
            (&mut self.letter_spacing, &over.letter_spacing),
            (&mut self.letter_kerning, &over.letter_kerning),
            (&mut self.background_color, &over.background_color),
            (&mut self.join_border, &over.join_border),
            (&mut self.color, &over.color),
            (&mut self.language, &over.language),
            (&mut self.country, &over.country),
            (&mut self.margin_left, &over.margin_left),
            (&mut self.margin_right, &over.margin_right),
            (&mut self.text_indent, &over.text_indent),
            (&mut self.text_align, &over.text_align),
            (&mut self.text_align_last, &over.text_align_last),
            (&mut self.justify_single_word, &over.justify_single_word),
            (&mut self.break_before, &over.break_before),
            (&mut self.break_after, &over.break_after),
            (&mut self.keep_with_next, &over.keep_with_next),
            (&mut self.widows, &over.widows),
            (&mut self.orphans, &over.orphans),
            (&mut self.font_family, &over.font_family),
            (&mut self.font_weight, &over.font_weight),
            (&mut self.font_style, &over.font_style),
        ];
        for (mine, theirs) in fields {
            if theirs.is_some() {
                mine.clone_from(theirs);
            }
        }
        if over.master_page.is_some() {
            self.master_page.clone_from(&over.master_page);
        }
        if over.list_style.is_some() {
            self.list_style.clone_from(&over.list_style);
        }
        if over.page_number.is_some() {
            self.page_number.clone_from(&over.page_number);
        }
        if over.tab_stop_distance.is_some() {
            self.tab_stop_distance.clone_from(&over.tab_stop_distance);
        }
        if over.tab_stops.is_some() {
            self.tab_stops.clone_from(&over.tab_stops);
        }
        self.font_size = size;
    }
}

impl ParagraphProps {
    /// The least height of its lines in points, 0 when nothing asks for one.
    #[must_use]
    pub fn least_line(&self) -> f32 {
        self.line_height_at_least
            .as_deref()
            .filter(|_| self.line_height.is_none())
            .and_then(grind_core::style::length_mm)
            .map_or(0.0, |mm| (mm * 72.0 / 25.4) as f32)
    }

    /// The paragraph's box as a cell's look (`doc/odt-format.md` §5c fact 30): its borders,
    /// padding and fill. `None` when it draws nothing and takes no room.
    #[must_use]
    pub fn look(&self) -> Option<crate::table_look::CellLook> {
        let background = self
            .background_color
            .clone()
            .filter(|color| color.trim() != "transparent");
        let look = crate::table_look::CellLook {
            background,
            border: self.border.clone(),
            line_widths: self.border_widths,
            padding: self
                .padding
                .each_ref()
                .map(|pad| pad.as_deref().and_then(length_mm).unwrap_or(0.0).max(0.0)),
            ..Default::default()
        };
        let drawn = (0..4).any(|side| look.edge(side).is_some());
        (drawn || look.background.is_some() || look.padding.iter().any(|&pad| pad > 0.0))
            .then_some(look)
    }

    /// Whether this paragraph drops its space next to a neighbour of the same named style.
    #[must_use]
    pub fn contextual(&self) -> bool {
        self.contextual_spacing.as_deref() == Some("true")
    }

    /// Whether this paragraph's box may join the next one's (`style:join-border`, `true` unless
    /// stated otherwise).
    #[must_use]
    pub fn joins(&self) -> bool {
        self.join_border.as_deref() != Some("false")
    }
}

/// One `style:tab-stop` (rng:13905), its attributes verbatim.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabStop {
    /// `style:position` — a length from the paragraph's left edge.
    pub position: String,
    /// `style:type` — `left` (the default), `center`, `right` or `char`.
    pub kind: Option<String>,
    /// `style:char` — the character a `char` stop lines up, `.` when unstated.
    pub char: Option<String>,
    /// `style:leader-text`, else what `style:leader-style` draws — the gap's filling.
    pub leader: Option<String>,
}

impl ParagraphProps {
    /// Where this paragraph's tabs go, in points (`doc/odt-format.md` §5c fact 13): its own stops,
    /// then the default interval, 1.25 cm where no style states one (fact 54); unreadable ones
    /// are left out.
    #[must_use]
    pub fn tabs(&self) -> grind_core::layout::Tabs {
        use grind_core::layout::{TabAlign, Tabs};
        let points = |length: &str| length_mm(length).map(|mm| (mm * 72.0 / 25.4) as f32);
        let mut stops: Vec<grind_core::layout::TabStop> = self
            .tab_stops
            .iter()
            .flatten()
            .filter_map(|stop| {
                let align = match stop.kind.as_deref() {
                    Some("right") => TabAlign::Right,
                    Some("center") => TabAlign::Center,
                    Some("char") => TabAlign::Decimal(
                        stop.char
                            .as_deref()
                            .and_then(|c| c.chars().next())
                            .unwrap_or('.'),
                    ),
                    _ => TabAlign::Left,
                };
                Some(grind_core::layout::TabStop {
                    position: points(&stop.position)?,
                    align,
                    leader: stop.leader.as_deref().and_then(|l| l.chars().next()),
                })
            })
            .collect();
        stops.sort_by(|a, b| a.position.total_cmp(&b.position));
        Tabs {
            stops,
            interval: self
                .tab_stop_distance
                .as_deref()
                .and_then(points)
                .filter(|p| *p > 0.0)
                .unwrap_or(1.25 / 2.54 * 72.0),
            reach: 0.0,
        }
    }
}

/// `percent` (`"130%"`) of `base` (`"14pt"` or any ODF length) as points, or `None` when it is no
/// percentage or either is unreadable.
fn relative_size(percent: &str, base: &str) -> Option<String> {
    let share = percent
        .trim()
        .strip_suffix('%')?
        .trim()
        .parse::<f64>()
        .ok()?
        / 100.0;
    let points = length_mm(base)? * 72.0 / 25.4 * share;
    let rounded = (points * 1000.0).round() / 1000.0;
    Some(format!("{rounded}pt"))
}

/// A block's paragraph style, resolved, and whether the document declares the style it names: a
/// page sets a block in a declared style by that style, and otherwise by the screen's faces.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resolved {
    pub props: ParagraphProps,
    pub declared: bool,
    /// The named style the block is in: its own, or the one its automatic style derives from.
    pub named: Option<String>,
}

/// One `style:style` of family `paragraph`, as the document declared it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParagraphStyle {
    pub parent: Option<String>,
    pub props: ParagraphProps,
    /// Declared in `office:automatic-styles` — direct formatting, whose indents outrank its list
    /// level's where a named style's do not (`doc/odt-format.md` §5c fact 22).
    pub automatic: bool,
}

/// One named character style (`style:style style:family="text"` in `office:styles`): what it
/// formats and the style it inherits from. Read for showing, never written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NamedChar {
    pub parent: Option<String>,
    pub props: CharStyle,
}

/// What a run looks like: its named character styles (`names`, outermost first, space-separated),
/// each down its chain, with the run's direct formatting over them.
#[must_use]
pub(crate) fn shown(
    styles: &HashMap<String, NamedChar>,
    names: Option<&str>,
    direct: &CharStyle,
) -> CharStyle {
    let mut out = CharStyle::default();
    for name in names
        .unwrap_or_default()
        .split(' ')
        .filter(|n| !n.is_empty())
    {
        let (chain, _) = chain(styles, Some(name), |style| style.parent.as_deref());
        for style in chain.iter().rev() {
            out.layer(&style.props);
        }
    }
    out.layer(direct);
    out
}

/// How deep a chain is followed before it counts as a cycle — far past Writer's deepest, four.
pub(crate) const MAX_DEPTH: usize = 32;

/// The styles down `name`'s chain, itself first, and the name the chain stopped at when no style
/// has it. A looping chain stops where it comes round, and one past [`MAX_DEPTH`] there (R5).
fn chain<'a, T, S: std::hash::BuildHasher>(
    styles: &'a HashMap<String, T, S>,
    name: Option<&'a str>,
    parent: impl Fn(&'a T) -> Option<&'a str>,
) -> (Vec<&'a T>, Option<&'a str>) {
    let mut chain: Vec<&T> = Vec::new();
    let mut at = name;
    for _ in 0..MAX_DEPTH {
        let Some(name) = at else {
            break;
        };
        let Some(style) = styles.get(name) else {
            return (chain, Some(name));
        };
        if chain.iter().any(|seen| std::ptr::eq(*seen, style)) {
            break;
        }
        chain.push(style);
        at = parent(style);
    }
    (chain, None)
}

/// The properties of a paragraph styled `name`: the default style's, then each style from the
/// chain's root down to `name` laid over them. An undeclared name or a looping chain stops where
/// it stops (R5).
#[must_use]
pub fn resolve<S: std::hash::BuildHasher>(
    styles: &HashMap<String, ParagraphStyle, S>,
    default: &ParagraphProps,
    name: Option<&str>,
) -> ParagraphProps {
    let (chain, missing) = chain(styles, name, |style| style.parent.as_deref());
    let mut out = default.clone();
    if let Some(builtin) = missing.and_then(builtin) {
        out.layer(&builtin);
    }
    for style in chain.iter().rev() {
        out.layer(&style.props);
    }
    out
}

/// What Writer sets a style it has built in by, when the document does not declare it: a note's
/// paragraph style (`doc/odt-format.md` §5c fact 94).
fn builtin(name: &str) -> Option<ParagraphProps> {
    matches!(name, "Footnote" | "Endnote").then(|| ParagraphProps {
        margin_left: Some("0.6cm".to_owned()),
        text_indent: Some("-0.6cm".to_owned()),
        font_size: Some("10pt".to_owned()),
        ..ParagraphProps::default()
    })
}

/// Whether `name` is a style the document declares, for setting its blocks by it. The style this
/// suite writes for a page break on an unstyled paragraph (automatic, no parent, nothing but the
/// break) is not: its paragraph is spaced as the unstyled paragraph it was.
pub(crate) fn declared(styles: &HashMap<String, ParagraphStyle>, name: Option<&str>) -> bool {
    let Some(style) = name.and_then(|name| styles.get(name)) else {
        return false;
    };
    let only_break = ParagraphProps {
        break_before: Some("page".to_owned()),
        ..ParagraphProps::default()
    };
    !(style.automatic && style.parent.is_none() && style.props == only_break)
}

/// What the automatic styles at the head of `name`'s chain state: a paragraph's direct formatting,
/// over the named style [`named`] finds.
pub(crate) fn direct(
    styles: &HashMap<String, ParagraphStyle>,
    name: Option<&str>,
) -> ParagraphProps {
    let (chain, _) = chain(styles, name, |style| style.parent.as_deref());
    let own = chain.iter().take_while(|style| style.automatic).count();
    let mut out = ParagraphProps::default();
    for style in chain[..own].iter().rev() {
        out.layer(&style.props);
    }
    out
}

/// The first named style down `name`'s chain: `name` itself unless it is an automatic style.
pub(crate) fn named(
    styles: &HashMap<String, ParagraphStyle>,
    name: Option<&str>,
) -> Option<String> {
    let mut at = name;
    for _ in 0..MAX_DEPTH {
        let style = styles.get(at?)?;
        if !style.automatic {
            return at.map(str::to_owned);
        }
        at = style.parent.as_deref();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_is_declared_unless_it_is_an_automatic_page_break_alone() {
        let only_break = ParagraphProps {
            break_before: Some("page".to_owned()),
            ..ParagraphProps::default()
        };
        let style = |automatic, parent: Option<&str>| ParagraphStyle {
            parent: parent.map(str::to_owned),
            props: only_break.clone(),
            automatic,
        };
        let styles: HashMap<String, ParagraphStyle> = [
            ("P1".to_owned(), style(true, None)),
            ("P2".to_owned(), style(true, Some("Text"))),
            ("Break".to_owned(), style(false, None)),
        ]
        .into();
        assert!(!declared(&styles, Some("P1")));
        assert!(declared(&styles, Some("P2")));
        assert!(declared(&styles, Some("Break")));
        assert!(!declared(&styles, Some("Missing")));
    }

    fn props(size: Option<&str>, align: Option<&str>) -> ParagraphProps {
        ParagraphProps {
            font_size: size.map(str::to_owned),
            text_align: align.map(str::to_owned),
            ..ParagraphProps::default()
        }
    }

    #[test]
    fn a_percentage_is_of_the_size_beneath_it() {
        assert_eq!(relative_size("130%", "14pt").as_deref(), Some("18.2pt"));
        assert_eq!(relative_size("50%", "1cm").as_deref(), Some("14.173pt"));
        assert_eq!(relative_size("lots", "14pt"), None);
    }

    #[test]
    fn a_chain_that_loops_stops_where_it_comes_round() {
        let styles: HashMap<String, ParagraphStyle> = [("A", "B"), ("B", "A")]
            .map(|(name, parent)| {
                let style = ParagraphStyle {
                    parent: Some(parent.to_owned()),
                    props: props(Some("200%"), None),
                    automatic: false,
                };
                (name.to_owned(), style)
            })
            .into();
        let size = resolve(&styles, &props(Some("10pt"), None), Some("A")).font_size;
        assert_eq!(size.as_deref(), Some("40pt"), "each style once");
    }

    #[test]
    fn a_box_is_drawn_for_a_border_a_fill_or_padding_alone() {
        let nothing = ParagraphProps::default();
        assert_eq!(nothing.look(), None);
        let zero = ParagraphProps {
            padding: ["0cm", "0cm", "0cm", "0cm"].map(|pad| Some(pad.to_owned())),
            ..ParagraphProps::default()
        };
        assert_eq!(zero.look(), None);
        let mut border = nothing.clone();
        border.border[2] = Some("0.5pt solid #000000".to_owned());
        let mut fill = nothing.clone();
        fill.background_color = Some("#ffff00".to_owned());
        let mut padded = nothing;
        padded.padding[1] = Some("1cm".to_owned());
        for drawn in [border, fill, padded] {
            assert!(drawn.look().is_some(), "{drawn:?}");
        }
    }

    #[test]
    fn tab_stops_are_in_points_and_in_order() {
        use grind_core::layout::TabAlign;
        let stop = |position: &str, kind: Option<&str>, char: Option<&str>| TabStop {
            position: position.to_owned(),
            kind: kind.map(str::to_owned),
            char: char.map(str::to_owned),
            leader: None,
        };
        let props = ParagraphProps {
            tab_stops: Some(vec![
                stop("4in", Some("char"), Some(",")),
                stop("1in", None, None),
                stop("2in", Some("center"), None),
                stop("3in", Some("right"), None),
                stop("5in", Some("char"), None),
                stop("wide", None, None),
            ]),
            tab_stop_distance: Some("0.5in".to_owned()),
            ..ParagraphProps::default()
        };
        let tabs = props.tabs();
        let seen: Vec<(f32, TabAlign)> = tabs.stops.iter().map(|s| (s.position, s.align)).collect();
        assert_eq!(
            seen,
            [
                (72.0, TabAlign::Left),
                (144.0, TabAlign::Center),
                (216.0, TabAlign::Right),
                (288.0, TabAlign::Decimal(',')),
                (360.0, TabAlign::Decimal('.')),
            ]
        );
        assert!((tabs.interval - 36.0).abs() < 1e-4);
        for unstated in [None, Some("0cm".to_owned())] {
            let tabs = ParagraphProps {
                tab_stop_distance: unstated,
                ..ParagraphProps::default()
            }
            .tabs();
            assert!((tabs.interval - 35.433_07).abs() < 1e-4, "1.25 cm");
        }
    }

    #[test]
    fn a_child_states_what_it_states_and_inherits_the_rest() {
        let mut base = props(Some("12pt"), Some("start"));
        base.layer(&props(None, Some("center")));
        assert_eq!(base, props(Some("12pt"), Some("center")));
        base.layer(&props(Some("200%"), None));
        assert_eq!(base.font_size.as_deref(), Some("24pt"));
    }

    #[test]
    fn a_percentage_with_nothing_beneath_it_is_kept_as_it_is() {
        let mut base = ParagraphProps::default();
        base.layer(&props(Some("130%"), None));
        assert_eq!(base.font_size.as_deref(), Some("130%"));
    }
}
