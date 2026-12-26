// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a formatting control reads off the active cell, and what it writes over the selection —
//! the part of a format strip that is not a toolbar. A toggle is one field of [`CellStyle`] and a
//! step one [`numfmt::preset`], so a cell formatted from any shell and one formatted by `grind
//! sheet style`/`format` with the same arguments are the same document.
//!
//! * Every read is of the active cell, as every spreadsheet's toolbar shows it: Bold over a range
//!   whose first cell is plain makes the whole range bold.
//! * A write is read, change one field, write ([`restyled`]), because [`crate::App::set_style`]
//!   replaces rather than merges.
//! * A style that sets nothing is no style, so un-bolding the only bold cell leaves no empty
//!   `style:style`.

use crate::kinds::Currency;
use crate::locale::Locale;
use crate::numfmt::{self, Format, Kind};
use crate::style::CellStyle;

/// A formatting control that is on or off for a cell — one field of [`CellStyle`] and the value
/// meaning "on". The three alignments are one field: turning one on turns the others off, and
/// turning the active one off leaves the cell aligned by its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Toggle {
    Bold,
    Italic,
    /// `style:text-underline-style` — written `solid`; any style but `none` reads as on.
    Underline,
    /// `style:text-line-through-style`, the same way.
    Strike,
    /// `fo:wrap-option` — lines broken at the column's width.
    Wrap,
    AlignStart,
    AlignCenter,
    AlignEnd,
}

impl Toggle {
    pub const ALL: [Toggle; 8] = [
        Toggle::Bold,
        Toggle::Italic,
        Toggle::Underline,
        Toggle::Strike,
        Toggle::Wrap,
        Toggle::AlignStart,
        Toggle::AlignCenter,
        Toggle::AlignEnd,
    ];

    /// Whether the control is on for a cell styled `style`. ODF's alignments are writing-direction
    /// relative, so `start`/`end` are written and `left`/`right` read the same; `oblique` reads as
    /// italic.
    #[must_use]
    pub fn is_on(self, style: &CellStyle) -> bool {
        let align = style.align.as_deref();
        match self {
            Toggle::Bold => style.font_weight.as_deref() == Some("bold"),
            Toggle::Italic => matches!(style.font_style.as_deref(), Some("italic" | "oblique")),
            Toggle::Underline => style.is_underlined(),
            Toggle::Strike => style.is_struck(),
            Toggle::Wrap => style.wrap.as_deref() == Some("wrap"),
            Toggle::AlignStart => matches!(align, Some("start" | "left")),
            Toggle::AlignCenter => align == Some("center"),
            Toggle::AlignEnd => matches!(align, Some("end" | "right")),
        }
    }

    /// The style to write over a cell styled `style` to turn the control `on` or off: that one
    /// field set or removed, everything else kept, `None` when nothing is left — for a control
    /// that already knows its new state.
    #[must_use]
    pub fn set(self, style: &CellStyle, on: bool) -> Option<CellStyle> {
        let value = |value: &str| on.then(|| value.to_owned());
        restyled(style, |style| match self {
            Toggle::Bold => style.font_weight = value("bold"),
            Toggle::Italic => style.font_style = value("italic"),
            Toggle::Underline => style.underline = value("solid"),
            Toggle::Strike => style.line_through = value("solid"),
            Toggle::Wrap => style.wrap = value("wrap"),
            Toggle::AlignStart => style.align = value("start"),
            Toggle::AlignCenter => style.align = value("center"),
            Toggle::AlignEnd => style.align = value("end"),
        })
    }

    /// The style a press writes — [`Toggle::set`] to the opposite of [`Toggle::is_on`].
    #[must_use]
    pub fn flipped(self, style: &CellStyle) -> Option<CellStyle> {
        self.set(style, !self.is_on(style))
    }
}

/// A colour written into the text or (with `background`) the fill. `None` is Automatic: the
/// attribute removed.
#[must_use]
pub fn coloured(style: &CellStyle, background: bool, value: Option<String>) -> Option<CellStyle> {
    restyled(style, |style| {
        if background {
            style.background = value;
        } else {
            style.color = value;
        }
    })
}

/// The border a Borders control draws: LibreOffice's own hairline, in ODF's three-part form
/// (`doc/ods-format.md` §5.4).
pub const BORDER: &str = "0.06pt solid #000000";

/// A hairline round the cell (`on`), or every edge taken away — *All Borders* and *No Borders*.
#[must_use]
pub fn bordered(style: &CellStyle, on: bool) -> Option<CellStyle> {
    restyled(style, |style| {
        style.set_border(on.then(|| BORDER.to_owned()));
    })
}

/// One indent level in millimetres: ten pixels at 96 dpi, what the oracle writes for Excel's
/// `indent="1"` (`doc/xlsx-format.md` §4.14), so indents match an imported workbook's.
pub(crate) const INDENT_STEP_MM: f64 = 2.645_83;

/// `steps` indent levels as a stored length — `0.265cm`, `0.529cm`, … — as the oracle spells it.
#[must_use]
pub fn indent_length(steps: i64) -> String {
    let cm = steps as f64 * INDENT_STEP_MM / 10.0;
    let text = format!("{cm:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text}cm")
}

/// How many indent levels a cell styled `style` is in, to the nearest level, whatever unit its
/// `fo:margin-left` uses.
#[must_use]
pub(crate) fn indent_level(style: &CellStyle) -> i64 {
    style
        .indent_mm()
        .map_or(0, |mm| (mm / INDENT_STEP_MM).round() as i64)
}

/// Increase Indent (`step` 1) or Decrease Indent (-1), in whole levels and never below none, where
/// the attribute is removed.
#[must_use]
pub fn indented(style: &CellStyle, step: i8) -> Option<CellStyle> {
    let level = (indent_level(style) + i64::from(step)).max(0);
    restyled(style, |style| {
        style.indent = (level > 0).then(|| indent_length(level));
    })
}

/// The rotations a window offers, anticlockwise in degrees as `style:rotation-angle` is written,
/// with their names in Excel's Orientation menu.
pub const ROTATIONS: [(Option<u16>, &str); 5] = [
    (None, "No Rotation"),
    (Some(45), "Angle Counterclockwise"),
    (Some(315), "Angle Clockwise"),
    (Some(90), "Rotate Text Up"),
    (Some(270), "Rotate Text Down"),
];

/// Text turned `degrees` anticlockwise, or level again.
#[must_use]
pub fn rotated(style: &CellStyle, degrees: Option<u16>) -> Option<CellStyle> {
    restyled(style, |style| {
        style.rotation = degrees
            .map(|d| d % 360)
            .filter(|d| *d != 0)
            .map(|d| d.to_string());
    })
}

/// Which of [`ROTATIONS`] a cell styled `style` is turned by, if any is.
#[must_use]
pub fn rotation_chosen(style: &CellStyle) -> Option<usize> {
    let degrees = style.rotation_degrees();
    ROTATIONS
        .iter()
        .position(|(preset, _)| preset.map(f64::from) == degrees)
}

/// A typed rotation — `45`, `up`, `down`, `none` — as [`rotated`] takes it.
#[must_use]
pub fn rotation_from_words(words: &str) -> Option<Option<u16>> {
    match words.trim() {
        "" | "none" | "level" | "0" => Some(None),
        "up" => Some(Some(90)),
        "down" => Some(Some(270)),
        number => {
            let degrees: i32 = number.trim_end_matches("deg").parse().ok()?;
            Some(
                u16::try_from(degrees.rem_euclid(360))
                    .ok()
                    .filter(|d| *d != 0),
            )
        }
    }
}

/// Read, change, and hand back what to write — `None` meaning no style.
pub fn restyled(style: &CellStyle, change: impl FnOnce(&mut CellStyle)) -> Option<CellStyle> {
    let mut style = style.clone();
    change(&mut style);
    (!style.is_plain()).then_some(style)
}

/// The most decimals the steps go to; beyond it General already prints the float's precision.
pub(crate) const MAX_DECIMALS: u8 = 10;

/// One decimal more (`step > 0`) or fewer over a cell formatted `current` — Increase and Decrease
/// Decimal. A number keeps its kind, grouping, symbol and locale, its decimals clamped to
/// `0..=MAX_DECIMALS`. A cell with no format starts from the `shown` decimals of its display
/// ([`decimals_shown`]), so `1.5` becomes `1.50` or `2`. A date, time, boolean, text or foreign
/// format answers `None`. `locale` is used only when there is no format to keep one from.
#[must_use]
pub fn stepped(
    current: Option<&Format>,
    step: i8,
    shown: u8,
    locale: Option<Locale>,
) -> Option<Format> {
    let (kind, decimals, grouping, symbol) = match current {
        None => (Kind::Number, shown, false, String::new()),
        Some(format) if format.is_preset() => format.preset_params(),
        Some(_) => return None,
    };
    if !matches!(kind, Kind::Number | Kind::Percentage | Kind::Currency) {
        return None;
    }
    let next = (i16::from(decimals) + i16::from(step)).clamp(0, i16::from(MAX_DECIMALS)) as u8;
    if current.is_some() && next == decimals {
        return None;
    }
    Some(numfmt::preset(kind, next, grouping, &symbol).in_locale(own_locale(current, locale)))
}

/// Group Thousands over a cell formatted `current`: the separator toggled, everything else kept. A
/// cell with no format starts from what it shows, as [`stepped`] does. Anything but a number,
/// percentage or currency answers `None`.
#[must_use]
pub fn grouped(current: Option<&Format>, shown: u8, locale: Option<Locale>) -> Option<Format> {
    let (kind, decimals, grouping, symbol) = match current {
        None => (Kind::Number, shown, false, String::new()),
        Some(format) if format.is_preset() => format.preset_params(),
        Some(_) => return None,
    };
    if !matches!(kind, Kind::Number | Kind::Percentage | Kind::Currency) {
        return None;
    }
    Some(numfmt::preset(kind, decimals, !grouping, &symbol).in_locale(own_locale(current, locale)))
}

/// Whether a cell formatted `current` groups its thousands — what *Group Thousands* is ticked by.
#[must_use]
pub fn is_grouped(current: Option<&Format>) -> bool {
    current
        .filter(|format| format.is_preset())
        .is_some_and(|format| format.preset_params().2)
}

/// The format a currency choice ([`numfmt::CURRENCIES`]) writes over a cell formatted `current`:
/// as many decimals as the currency has (two for a franc, none for a yen), grouped, in `locale`. A
/// currency keeps its grouping, its locale and the decimals someone chose for it.
#[must_use]
pub fn currency(current: Option<&Format>, symbol: &str, locale: Option<Locale>) -> Format {
    let minor = |symbol: &str| Currency::named(symbol).map_or(2, |currency| currency.decimals);
    match current.filter(|f| f.is_preset()) {
        Some(format) if format.preset_params().0 == Kind::Currency => {
            let (_, decimals, grouping, old) = format.preset_params();
            let decimals = if decimals == minor(&old) {
                minor(symbol)
            } else {
                decimals
            };
            numfmt::preset(Kind::Currency, decimals, grouping, symbol)
                .in_locale(format.locale.clone())
        }
        _ => numfmt::preset(Kind::Currency, minor(symbol), true, symbol).in_locale(locale),
    }
}

/// Which of [`numfmt::CURRENCIES`] a cell is formatted as, by index — the one menu item with a
/// check. `None` for no currency or another one (a document's `CHF`).
#[must_use]
pub fn currency_chosen(current: Option<&Format>) -> Option<usize> {
    let format = current.filter(|f| f.is_preset())?;
    let (kind, _, _, symbol) = format.preset_params();
    if kind != Kind::Currency {
        return None;
    }
    numfmt::CURRENCIES.iter().position(|(s, _)| *s == symbol)
}

/// How many decimals `text` shows, read in `locale`'s spelling: the digits after its decimal
/// character. Zero when there is none.
pub fn decimals_shown(text: &str, locale: Option<&Locale>) -> u8 {
    let point = locale.map_or('.', Locale::decimal);
    let Some((_, after)) = text.rsplit_once(point) else {
        return 0;
    };
    let digits = after.chars().take_while(char::is_ascii_digit).count();
    u8::try_from(digits)
        .unwrap_or(MAX_DECIMALS)
        .min(MAX_DECIMALS)
}

/// The locale a new format is written in: the cell's own format's, else the caller's fallback.
#[must_use]
pub(crate) fn own_locale(current: Option<&Format>, fallback: Option<Locale>) -> Option<Locale> {
    match current.and_then(|f| f.locale.clone()) {
        Some(own) => Some(own),
        None => fallback,
    }
}

/// The number formats a picker offers, each one click: [`numfmt::preset`]'s kinds, plus General
/// (no format), Date and Time ([`numfmt::datetime_preset`]), Duration and Fraction — the same, in
/// the same order, as `grind sheet format`'s argument. What each is called is the shell's; what it writes is this.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preset {
    General,
    Number,
    Percent,
    Currency,
    Date,
    DateTime,
    Time,
    Duration,
    Fraction,
    Boolean,
    Text,
}

impl Preset {
    pub const ALL: [Preset; 11] = [
        Preset::General,
        Preset::Number,
        Preset::Percent,
        Preset::Currency,
        Preset::Date,
        Preset::DateTime,
        Preset::Time,
        Preset::Duration,
        Preset::Fraction,
        Preset::Boolean,
        Preset::Text,
    ];

    /// The format of a preset that has no settings and is not a `numfmt` kind.
    #[must_use]
    pub fn fixed(self) -> Option<Format> {
        match self {
            Preset::DateTime => Some(numfmt::datetime_preset()),
            Preset::Duration => Some(numfmt::duration_preset()),
            Preset::Fraction => Some(numfmt::fraction_preset()),
            _ => None,
        }
    }

    /// The `numfmt` kind this preset builds, for the seven that are one.
    #[must_use]
    pub fn kind(self) -> Option<Kind> {
        match self {
            Preset::General | Preset::DateTime | Preset::Duration | Preset::Fraction => None,
            Preset::Number => Some(Kind::Number),
            Preset::Percent => Some(Kind::Percentage),
            Preset::Currency => Some(Kind::Currency),
            Preset::Date => Some(Kind::Date),
            Preset::Time => Some(Kind::Time),
            Preset::Boolean => Some(Kind::Boolean),
            Preset::Text => Some(Kind::Text),
        }
    }

    /// Which preset a cell formatted `format` is — what a picker opens on. `None` for a format
    /// this build did not write.
    #[must_use]
    pub fn of(format: Option<&Format>) -> Option<Preset> {
        let Some(format) = format else {
            return Some(Preset::General);
        };
        let same = |fixed: Format| fixed.in_locale(format.locale.clone()) == *format;
        if let Some(fixed) = (Preset::ALL.into_iter()).find(|p| p.fixed().is_some_and(same)) {
            return Some(fixed);
        }
        if !format.is_preset() {
            return None;
        }
        let kind = format.preset_params().0;
        Preset::ALL
            .into_iter()
            .find(|preset| preset.kind() == Some(kind))
    }

    /// The format this preset writes over a cell formatted `current`; `None` for General. One
    /// click is the whole request: a number keeps its decimals, grouping and locale where the new
    /// kind has them, and a currency its symbol. Anything else gets the usual buttons' defaults —
    /// a number two decimals grouped, a percentage none, a currency two grouped in the default
    /// currency.
    pub fn format(self, current: Option<&Format>, locale: Option<Locale>) -> Option<Format> {
        if let Some(fixed) = self.fixed() {
            return Some(fixed.in_locale(own_locale(current, locale)));
        }
        let kind = self.kind()?;
        let numeric = current
            .filter(|f| f.is_preset())
            .map(Format::preset_params)
            .filter(|(k, ..)| matches!(k, Kind::Number | Kind::Percentage | Kind::Currency));
        let (decimals, grouping, symbol) = match (kind, numeric) {
            (Kind::Number | Kind::Percentage | Kind::Currency, Some((_, d, g, s))) => (d, g, s),
            (Kind::Number | Kind::Currency, None) => (2, true, String::new()),
            _ => (0, false, String::new()),
        };
        let symbol = match (kind, symbol.as_str()) {
            (Kind::Currency, "") => numfmt::DEFAULT_CURRENCY.to_owned(),
            (Kind::Currency, _) => symbol,
            _ => String::new(),
        };
        // A percentage keeps the grouping it had; one from nothing gets none.
        Some(
            numfmt::preset(kind, decimals, grouping, &symbol)
                .in_locale(own_locale(current, locale)),
        )
    }

    /// What a picker's face says about a cell formatted `format`: `123`, `%`, the currency symbol,
    /// `Date`, `Time`, `Duration`, `1/2`, `T/F`, `Abc`, or `Custom` for a format this build did not write.
    #[must_use]
    pub fn face(format: Option<&Format>) -> String {
        let preset = match Preset::of(format) {
            None => return "Custom".to_owned(),
            Some(Preset::General) => return "General".to_owned(),
            Some(Preset::DateTime) => return "Date Time".to_owned(),
            Some(preset) => preset,
        };
        let symbol = format.map_or_default(|f| f.preset_params().3);
        match preset {
            Preset::Number => "123".to_owned(),
            Preset::Percent => "%".to_owned(),
            Preset::Currency if symbol.is_empty() => numfmt::DEFAULT_CURRENCY.to_owned(),
            Preset::Currency => symbol,
            Preset::Date => "Date".to_owned(),
            Preset::Time => "Time".to_owned(),
            Preset::Duration => "Duration".to_owned(),
            Preset::Fraction => "1/2".to_owned(),
            Preset::Boolean => "T/F".to_owned(),
            _ => "Abc".to_owned(),
        }
    }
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
        assert!(!Toggle::Bold.is_on(&plain));
        assert_eq!(Toggle::Bold.flipped(&plain), Some(bold()));
        assert!(Toggle::Bold.is_on(&bold()));
        // Un-bolding the only thing a style set leaves no style — not an empty one.
        assert_eq!(Toggle::Bold.flipped(&bold()), None);
        assert_eq!(Toggle::Bold.set(&bold(), true), Some(bold()), "already on");
    }

    /// Bold as well, not bold instead: the write is a read-change-write, since `set_style`
    /// replaces.
    #[test]
    fn a_toggle_keeps_every_other_field() {
        let styled = CellStyle {
            color: Some("#ff0000".into()),
            align: Some("center".into()),
            ..CellStyle::default()
        };
        let written = Toggle::Italic.flipped(&styled).unwrap();
        assert_eq!(written.font_style.as_deref(), Some("italic"));
        assert_eq!(written.color.as_deref(), Some("#ff0000"));
        assert_eq!(written.align.as_deref(), Some("center"));
    }

    /// Pressing Italic on an oblique cell turns it off.
    #[test]
    fn oblique_is_italic_and_left_is_start() {
        let oblique = CellStyle {
            font_style: Some("oblique".into()),
            ..CellStyle::default()
        };
        assert!(Toggle::Italic.is_on(&oblique));
        assert_eq!(Toggle::Italic.flipped(&oblique), None);
        let left = CellStyle {
            align: Some("left".into()),
            ..CellStyle::default()
        };
        assert!(Toggle::AlignStart.is_on(&left));
        let right = CellStyle {
            align: Some("right".into()),
            ..CellStyle::default()
        };
        assert!(Toggle::AlignEnd.is_on(&right));
    }

    /// The three alignments are one field with three answers: pressing one takes the others out,
    /// and pressing the one that is in takes it out too.
    #[test]
    fn the_alignments_are_one_field() {
        let centred = Toggle::AlignCenter.flipped(&CellStyle::default()).unwrap();
        assert!(Toggle::AlignCenter.is_on(&centred));
        assert!(!Toggle::AlignStart.is_on(&centred));
        let right = Toggle::AlignEnd.flipped(&centred).unwrap();
        assert_eq!(right.align.as_deref(), Some("end"));
        assert!(!Toggle::AlignCenter.is_on(&right));
        assert_eq!(Toggle::AlignEnd.flipped(&right), None);
    }

    /// Any underline but `none` is underlined — another producer's `dotted` included — and a
    /// press takes it off rather than respelling it `solid`.
    #[test]
    fn any_underline_reads_as_on() {
        let dotted = CellStyle {
            underline: Some("dotted".into()),
            ..Default::default()
        };
        assert!(Toggle::Underline.is_on(&dotted));
        assert_eq!(Toggle::Underline.flipped(&dotted), None);
        let none = CellStyle {
            line_through: Some("none".into()),
            ..Default::default()
        };
        assert!(!Toggle::Strike.is_on(&none));
        let struck = Toggle::Strike.flipped(&none).unwrap();
        assert_eq!(struck.line_through.as_deref(), Some("solid"));
    }

    /// Grouping flips the thousands separator and keeps the rest; a plain cell starts from what
    /// it shows; a date has nothing to group.
    #[test]
    fn grouping_flips_the_separator_and_keeps_the_rest() {
        let two = numfmt::preset(Kind::Number, 2, false, "");
        let on = grouped(Some(&two), 0, None).unwrap();
        assert_eq!(on, numfmt::preset(Kind::Number, 2, true, ""));
        assert!(is_grouped(Some(&on)));
        assert_eq!(grouped(Some(&on), 0, None).unwrap(), two);
        assert_eq!(
            grouped(None, 1, None).unwrap(),
            numfmt::preset(Kind::Number, 1, true, "")
        );
        let date = numfmt::preset(Kind::Date, 0, false, "");
        assert_eq!(grouped(Some(&date), 0, None), None);
        assert!(!is_grouped(None));
    }

    fn currency_of(symbol: &str, decimals: u8, grouping: bool) -> Format {
        numfmt::preset(Kind::Currency, decimals, grouping, symbol)
    }

    #[test]
    fn a_plain_cell_gets_two_decimals_grouped() {
        assert_eq!(currency(None, "$", None), currency_of("$", 2, true));
        let percent = numfmt::preset(Kind::Percentage, 1, false, "");
        assert_eq!(
            currency(Some(&percent), "£", None),
            currency_of("£", 2, true)
        );
        let de = Locale::parse("de-DE");
        assert_eq!(
            currency(None, "€", de.clone()),
            currency_of("€", 2, true).in_locale(de)
        );
    }

    /// Changing the symbol changes the symbol and nothing else a person chose.
    #[test]
    fn a_currency_keeps_its_own_digits_and_locale() {
        let de = Locale::parse("de-DE");
        let own = currency_of("€", 0, false).in_locale(de.clone());
        let other = Locale::parse("en-GB");
        assert_eq!(
            currency(Some(&own), "$", other),
            currency_of("$", 0, false).in_locale(de)
        );
    }

    #[test]
    fn a_currency_brings_its_own_decimals_unless_some_were_chosen() {
        assert_eq!(currency(None, "¥", None), currency_of("¥", 0, true));
        let euro = currency_of("€", 2, true);
        assert_eq!(currency(Some(&euro), "¥", None), currency_of("¥", 0, true));
        let exact = currency_of("€", 4, true);
        assert_eq!(currency(Some(&exact), "¥", None), currency_of("¥", 4, true));
        let yen = currency_of("¥", 0, true);
        assert_eq!(
            currency(Some(&yen), "CHF", None),
            currency_of("CHF", 2, true)
        );
    }

    #[test]
    fn the_currency_check_follows_the_cell() {
        assert_eq!(currency_chosen(None), None);
        assert_eq!(currency_chosen(Some(&currency_of("€", 2, true))), Some(0));
        assert_eq!(currency_chosen(Some(&currency_of("$", 0, false))), Some(1));
        assert_eq!(currency_chosen(Some(&currency_of("£", 2, true))), Some(2));
        assert_eq!(currency_chosen(Some(&currency_of("Fr.", 2, true))), None);
        let number = numfmt::preset(Kind::Number, 2, true, "");
        assert_eq!(currency_chosen(Some(&number)), None);
        for (index, (symbol, _)) in numfmt::CURRENCIES.iter().enumerate() {
            assert_eq!(
                currency_chosen(Some(&currency(None, symbol, None))),
                Some(index)
            );
        }
    }

    /// A preset turns the text and reads back as itself; none takes the attribute away.
    #[test]
    fn a_rotation_is_written_and_read_back() {
        let up = rotated(&CellStyle::default(), Some(90)).unwrap();
        assert_eq!(up.rotation.as_deref(), Some("90"));
        assert_eq!(rotation_chosen(&up), Some(3));
        assert_eq!(rotation_chosen(&CellStyle::default()), Some(0));
        assert_eq!(rotated(&up, None), None, "level again is no style");
        assert_eq!(rotation_from_words("-45"), Some(Some(315)));
        assert_eq!(rotation_from_words("down"), Some(Some(270)));
        assert_eq!(rotation_from_words("none"), Some(None));
        assert_eq!(rotation_from_words("sideways"), None);
    }

    /// An indent steps by whole levels, in the oracle's spelling, from wherever the cell's own
    /// indent is, and never below none.
    #[test]
    fn an_indent_steps_by_levels() {
        let once = indented(&CellStyle::default(), 1).unwrap();
        assert_eq!(once.indent.as_deref(), Some("0.265cm"));
        let twice = indented(&once, 1).unwrap();
        assert_eq!(twice.indent.as_deref(), Some("0.529cm"));
        assert_eq!(indent_level(&twice), 2);
        assert_eq!(indented(&once, -1), None, "back to no style");
        assert_eq!(
            indented(&CellStyle::default(), -1),
            None,
            "never below none"
        );
        let inch = CellStyle {
            indent: Some("0.1in".into()),
            ..Default::default()
        };
        assert_eq!(
            indent_level(&inch),
            1,
            "another spelling of about one level"
        );
        assert_eq!(indent_length(3), "0.794cm");
    }

    /// Every toggle turned on is on, and turned off again is no style at all.
    #[test]
    fn every_toggle_round_trips_to_no_style() {
        for toggle in Toggle::ALL {
            let on = toggle.set(&CellStyle::default(), true).expect("a style");
            assert!(toggle.is_on(&on), "{toggle:?}");
            assert_eq!(toggle.set(&on, false), None, "{toggle:?}");
        }
    }

    #[test]
    fn a_colour_goes_in_its_own_field_and_automatic_removes_it() {
        let red = coloured(&CellStyle::default(), false, Some("#ff0000".into())).unwrap();
        assert_eq!(red.color.as_deref(), Some("#ff0000"));
        let filled = coloured(&red, true, Some("#ffff00".into())).unwrap();
        assert_eq!(filled.background.as_deref(), Some("#ffff00"));
        assert_eq!(filled.color.as_deref(), Some("#ff0000"), "kept");
        assert_eq!(coloured(&red, false, None), None, "automatic: nothing left");
    }

    #[test]
    fn decimals_step_one_at_a_time_and_stop_at_the_ends() {
        let two = numfmt::preset(Kind::Currency, 2, true, "$");
        let three = stepped(Some(&two), 1, 0, None).unwrap();
        assert_eq!(three.preset_params(), (Kind::Currency, 3, true, "$".into()));
        let one = stepped(Some(&two), -1, 0, None).unwrap();
        assert_eq!(one.preset_params().1, 1);
        let none = numfmt::preset(Kind::Number, 0, false, "");
        assert_eq!(stepped(Some(&none), -1, 0, None), None, "nothing to write");
        let most = numfmt::preset(Kind::Number, MAX_DECIMALS, false, "");
        assert_eq!(stepped(Some(&most), 1, 0, None), None);
    }

    /// Over a plain cell the step starts from what the cell shows, which is what the button means.
    #[test]
    fn a_plain_cell_steps_from_what_it_shows() {
        let more = stepped(None, 1, decimals_shown("1.5", None), None).unwrap();
        assert_eq!(
            more.preset_params(),
            (Kind::Number, 2, false, String::new())
        );
        let fewer = stepped(None, -1, decimals_shown("1.5", None), None).unwrap();
        assert_eq!(fewer.preset_params().1, 0);
        // A plain whole number stepped down is still a request — for no decimals, stated.
        assert!(stepped(None, -1, 0, None).is_some());
    }

    #[test]
    fn a_date_or_a_foreign_format_has_no_decimals_to_step() {
        let date = numfmt::preset(Kind::Date, 0, false, "");
        assert_eq!(stepped(Some(&date), 1, 0, None), None);
        let text = numfmt::preset(Kind::Text, 0, false, "");
        assert_eq!(stepped(Some(&text), -1, 0, None), None);
        // Two decimals, one of them only when it is not zero: a step would lose that.
        let mut foreign = numfmt::preset(Kind::Number, 2, false, "");
        let Some(numfmt::Part::Number { min_decimals, .. }) = foreign.parts.first_mut() else {
            panic!("a number's first part");
        };
        *min_decimals = 1;
        assert_eq!(stepped(Some(&foreign), 1, 0, None), None);
        assert_eq!(grouped(Some(&foreign), 0, None), None);
    }

    /// A step keeps the cell in the locale its format already states.
    #[test]
    fn a_step_keeps_the_cells_own_locale() {
        let de = Locale::parse("de-DE");
        let own = numfmt::preset(Kind::Number, 1, true, "").in_locale(de.clone());
        let next = stepped(Some(&own), 1, 0, Locale::parse("en-US")).unwrap();
        assert_eq!(next.locale, de);
    }

    #[test]
    fn decimals_are_counted_the_way_the_locale_spells_a_number() {
        assert_eq!(decimals_shown("1,234.567", None), 3);
        assert_eq!(
            decimals_shown("1.234,5 €", Locale::parse("de-DE").as_ref()),
            1
        );
        assert_eq!(decimals_shown("12", None), 0);
        assert_eq!(decimals_shown("Groceries", None), 0);
    }
    /// Every preset is one `numfmt` builds, and each reads back as the preset that wrote it.
    #[test]
    fn every_preset_reads_back_as_the_one_that_wrote_it() {
        assert_eq!(Preset::of(None), Some(Preset::General));
        assert_eq!(Preset::General.format(None, None), None);
        for preset in Preset::ALL.into_iter().skip(1) {
            let format = preset.format(None, None).expect("a format");
            assert_eq!(Preset::of(Some(&format)), Some(preset), "{preset:?}");
        }
    }

    #[test]
    fn a_number_keeps_its_own_digits_when_it_changes_preset() {
        let de = Locale::parse("de-DE");
        let own = numfmt::preset(Kind::Number, 3, false, "").in_locale(de.clone());
        let percent = Preset::Percent
            .format(Some(&own), Locale::parse("en-US"))
            .unwrap();
        assert_eq!(
            percent,
            numfmt::preset(Kind::Percentage, 3, false, "").in_locale(de)
        );
        let currency = Preset::Currency.format(Some(&percent), None).unwrap();
        assert_eq!(currency.preset_params().3, numfmt::DEFAULT_CURRENCY);
        let dollar = numfmt::preset(Kind::Currency, 0, true, "$");
        assert_eq!(
            Preset::Currency
                .format(Some(&dollar), None)
                .unwrap()
                .preset_params(),
            (Kind::Currency, 0, true, "$".to_owned())
        );
        let date = numfmt::preset(Kind::Date, 0, false, "");
        assert_eq!(
            Preset::Number
                .format(Some(&date), None)
                .unwrap()
                .preset_params(),
            (Kind::Number, 2, true, String::new())
        );
    }

    #[test]
    fn the_face_says_what_the_cell_is() {
        let faces: Vec<String> = Preset::ALL
            .iter()
            .map(|preset| Preset::face(preset.format(None, None).as_ref()))
            .collect();
        assert_eq!(
            faces,
            [
                "General",
                "123",
                "%",
                "€",
                "Date",
                "Date Time",
                "Time",
                "Duration",
                "1/2",
                "T/F",
                "Abc"
            ]
        );
        let pound = numfmt::preset(Kind::Currency, 2, true, "£");
        assert_eq!(Preset::face(Some(&pound)), "£");
        let bare = numfmt::preset(Kind::Currency, 2, true, "");
        assert_eq!(Preset::face(Some(&bare)), numfmt::DEFAULT_CURRENCY);
        let unnamed = numfmt::Format {
            parts: vec![pound.parts[1].clone()],
            ..pound
        };
        assert_eq!(Preset::face(Some(&unnamed)), "Custom");
    }

    #[test]
    fn borders_go_round_every_edge_and_back_to_no_style() {
        let boxed = bordered(&CellStyle::default(), true).expect("a style with borders");
        assert_eq!(boxed.uniform_border(), Some(BORDER));
        assert_eq!(bordered(&boxed, false), None, "nothing else set: no style");
    }
}
