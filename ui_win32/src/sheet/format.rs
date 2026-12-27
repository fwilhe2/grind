// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The grid's **format strip** — what each control reads off the active cell and writes over the
//! selection. A control goes here when it **reads and writes a property of the selection**
//! (decision 4), so `CellStyle` and `numfmt::Format` bound it. Portable; the window's half is the
//! drawing and one `App::set_style` or `App::set_format` per click.
//!
//! It maps onto the core's vocabulary and adds nothing: a bold button is one field of
//! [`CellStyle`], the number picker offers exactly `numfmt::preset`'s kinds, and a cell formatted
//! here and by `grind sheet style`/`format` with the same arguments are the same document. What a
//! toggle, a colour or a decimal step writes is `grind_sheet::format`'s; what is here is which
//! controls the strip has, in which order and shape, what each is called, and the number picker's
//! rows and face. Wrap and the borders are Format-menu verbs (`WrapText`, `BordersAll`) rather
//! than strip controls.

use grind_core::{tr, tr_later};
use grind_sheet::format::{Preset, Toggle};
use grind_sheet::locale::Locale;
use grind_sheet::numfmt::Format;
use grind_sheet::style::CellStyle;

pub use grind_sheet::format::{coloured, decimals_shown, stepped};

/// One control on the strip, in the order it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    Bold,
    Italic,
    /// `style:text-underline-style` and `style:text-line-through-style`, which the grid has
    /// drawn since the cell style carried them.
    Underline,
    Strike,
    AlignLeft,
    AlignCenter,
    AlignRight,
    /// One indent level out or in (`grind_sheet::format::indented`): square, drawn as an icon
    /// like the alignments, and never pressed.
    Outdent,
    Indent,
    /// `fo:color` — the text's own colour.
    Color,
    /// `fo:background-color` — the cell's fill.
    Background,
    /// The number format, as a picker whose face says what the cell is formatted as.
    Number,
    FewerDecimals,
    MoreDecimals,
    /// Both "plain again" calls the core has — `set_style(None)` and `set_format(None)`.
    Clear,
}

impl Control {
    /// What the control is called — the title of the chooser it opens, and the name its menu item
    /// carries. Title case, as every command label in this shell is.
    pub fn name(self) -> &'static str {
        match self {
            Control::Bold => tr!("Bold"),
            Control::Italic => tr!("Italic"),
            Control::Underline => tr!("Underline"),
            Control::Strike => tr!("Strikethrough"),
            Control::AlignLeft => tr!("Align Left"),
            Control::AlignCenter => tr!("Center"),
            Control::AlignRight => tr!("Align Right"),
            Control::Outdent => tr!("Decrease Indent"),
            Control::Indent => tr!("Increase Indent"),
            Control::Color => tr!("Text Colour"),
            Control::Background => tr!("Cell Background"),
            Control::Number => tr!("Number Format"),
            Control::FewerDecimals => tr!("Decrease Decimals"),
            Control::MoreDecimals => tr!("Increase Decimals"),
            Control::Clear => tr!("Clear Formatting"),
        }
    }
}

impl Control {
    /// The core's toggle this control is, when it is one.
    pub fn toggle(self) -> Option<Toggle> {
        match self {
            Control::Bold => Some(Toggle::Bold),
            Control::Italic => Some(Toggle::Italic),
            Control::Underline => Some(Toggle::Underline),
            Control::Strike => Some(Toggle::Strike),
            Control::AlignLeft => Some(Toggle::AlignStart),
            Control::AlignCenter => Some(Toggle::AlignCenter),
            Control::AlignRight => Some(Toggle::AlignEnd),
            _ => None,
        }
    }
}

/// Whether a control is pressed in for a cell styled `style` — [`Toggle::is_on`], and never for
/// a control that is not a toggle.
pub fn pressed(style: &CellStyle, control: Control) -> bool {
    control.toggle().is_some_and(|toggle| toggle.is_on(style))
}

/// The style a toggle writes over a cell styled `style` — [`Toggle::flipped`], `None` inside when
/// nothing is left set. The outer `None` is a control that is not a toggle, so no style can be
/// written for a click this has no answer to.
pub fn toggled(style: &CellStyle, control: Control) -> Option<Option<CellStyle>> {
    control.toggle().map(|toggle| toggle.flipped(style))
}

/// The number formats the picker offers, as (label, preset) — `grind_sheet::format::Preset`, in
/// `grind sheet format`'s order and this window's title case.
pub const KINDS: [(&str, Preset); 11] = [
    (tr_later!("General"), Preset::General),
    (tr_later!("Number"), Preset::Number),
    (tr_later!("Percent"), Preset::Percent),
    (tr_later!("Currency"), Preset::Currency),
    (tr_later!("Date"), Preset::Date),
    (tr_later!("Date and Time"), Preset::DateTime),
    (tr_later!("Time"), Preset::Time),
    (tr_later!("Duration"), Preset::Duration),
    (tr_later!("Fraction"), Preset::Fraction),
    (tr_later!("Boolean"), Preset::Boolean),
    (tr_later!("Text"), Preset::Text),
];

/// Which row of [`KINDS`] a cell formatted `format` is — where the picker opens. `None` for a
/// format the presets cannot spell, which no row may claim ([`Preset::of`]).
pub fn kind_of(format: Option<&Format>) -> Option<usize> {
    let preset = Preset::of(format)?;
    KINDS.iter().position(|(_, p)| *p == preset)
}

/// A picker row: its label, and after a dash the cell's own value as that row would show
/// it. Nothing is added for an empty sample (an empty cell shows nothing under any row).
pub fn row_label(label: &str, sample: Option<&str>) -> String {
    match sample.filter(|s| !s.is_empty()) {
        Some(sample) => format!("{label} \u{2014} {sample}"),
        None => label.to_owned(),
    }
}

/// What the picker's face says about a cell formatted `format` ([`Preset::face`]).
pub fn face(format: Option<&Format>) -> String {
    Preset::face(format)
}

/// The format picking row `index` of [`KINDS`] writes over a cell formatted `current`
/// ([`Preset::format`]) — `None` for *General*, and for an index past the end.
pub fn format_for_kind(
    current: Option<&Format>,
    index: usize,
    locale: Option<Locale>,
) -> Option<Format> {
    KINDS.get(index)?.1.format(current, locale)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bold() -> CellStyle {
        CellStyle {
            font_weight: Some("bold".into()),
            ..CellStyle::default()
        }
    }

    #[test]
    fn a_toggle_reads_one_field_and_flips_it() {
        let plain = CellStyle::default();
        assert!(!pressed(&plain, Control::Bold));
        assert_eq!(toggled(&plain, Control::Bold), Some(Some(bold())));
        assert!(pressed(&bold(), Control::Bold));
        // Un-bolding the only thing a style set leaves no style — not an empty one.
        assert_eq!(toggled(&bold(), Control::Bold), Some(None));
    }

    /// The three alignments are one field with three answers: pressing one takes the others out,
    /// and pressing the one that is in takes it out too.
    #[test]
    fn the_alignments_are_one_field() {
        let centred = toggled(&CellStyle::default(), Control::AlignCenter)
            .unwrap()
            .unwrap();
        assert!(pressed(&centred, Control::AlignCenter));
        assert!(!pressed(&centred, Control::AlignLeft));
        let right = toggled(&centred, Control::AlignRight).unwrap().unwrap();
        assert_eq!(right.align.as_deref(), Some("end"));
        assert!(!pressed(&right, Control::AlignCenter));
        assert_eq!(toggled(&right, Control::AlignRight), Some(None));
        // What other producers write reads the same.
        let left = CellStyle {
            align: Some("left".into()),
            ..CellStyle::default()
        };
        assert!(pressed(&left, Control::AlignLeft));
    }

    const ALL: [Control; 15] = [
        Control::Bold,
        Control::Italic,
        Control::Underline,
        Control::Strike,
        Control::AlignLeft,
        Control::AlignCenter,
        Control::AlignRight,
        Control::Outdent,
        Control::Indent,
        Control::Color,
        Control::Background,
        Control::Number,
        Control::FewerDecimals,
        Control::MoreDecimals,
        Control::Clear,
    ];

    #[test]
    fn only_a_toggle_answers_toggled() {
        for control in ALL {
            assert_eq!(
                toggled(&CellStyle::default(), control).is_some(),
                control.toggle().is_some(),
                "{control:?}"
            );
        }
    }

    #[test]
    fn a_row_carries_its_sample_only_when_there_is_one() {
        assert_eq!(
            row_label("Number", Some("1,234.50")),
            "Number \u{2014} 1,234.50"
        );
        assert_eq!(row_label("Number", Some("")), "Number");
        assert_eq!(row_label("Number", None), "Number");
    }

    /// The picker's rows are the core's presets, all of them, in the core's order — and each
    /// reads back as the row that wrote it. What a preset writes is `grind_sheet::format`'s test.
    #[test]
    fn every_row_is_a_preset_and_reads_back_as_itself() {
        let presets: Vec<Preset> = KINDS.iter().map(|(_, preset)| *preset).collect();
        assert_eq!(presets, Preset::ALL);
        assert_eq!(kind_of(None), Some(0));
        for (index, (label, _)) in KINDS.iter().enumerate().skip(1) {
            let format = format_for_kind(None, index, None);
            assert_eq!(kind_of(format.as_ref()), Some(index), "{label}");
        }
        assert_eq!(
            format_for_kind(None, KINDS.len(), None),
            None,
            "past the end"
        );
        assert_eq!(face(None), "General");
    }

    #[test]
    fn every_control_has_a_name() {
        for control in ALL {
            assert!(!control.name().is_empty(), "{control:?} has no name");
        }
    }
}
