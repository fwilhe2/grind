// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Cell styling — the `style:style` of family `table-cell` (`doc/ods-format.md` §5.1). **\[ODS\]**
//! A number format says how a value is spelled; this says how the cell looks. The two share one
//! `style:style` and are pooled together. The pieces — font weight, lengths, colours, borders —
//! are `grind_core::style`'s; this is which of them a cell carries, verbatim.
//!
//! Not carried, because LibreOffice does not give them back as written (§5.4, measured):
//! `fo:font-family`, which it replaces with a `style:font-name` reference. Border widths are
//! re-quantised (`0.5pt` comes back `0.51pt`), so loop C compares them numerically.

use serde::{Deserialize, Serialize};

/// The styling vocabulary, from the crate that has no opinion about document types.
pub use grind_core::style::{
    EDGES, PALETTE, border, border_parts, color, length_mm, mm_length, palette,
};

/// How one cell looks. Every field is an ODF attribute value; `None` means absent, which differs
/// from ODF's `"none"`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CellStyle {
    /// `fo:font-weight` — `normal`, `bold`, or a hundreds number.
    pub font_weight: Option<String>,
    /// `fo:font-style` — `normal`, `italic`, `oblique`.
    pub font_style: Option<String>,
    /// `fo:font-size` — a length, e.g. `12pt`, or a percentage.
    pub font_size: Option<String>,
    /// `fo:color` — the text colour, `#rrggbb`.
    pub color: Option<String>,
    /// `fo:background-color` — `#rrggbb` or `transparent`.
    pub background: Option<String>,
    /// `fo:text-align`, on `style:paragraph-properties` rather than on the cell.
    pub align: Option<String>,
    /// `style:vertical-align` — `top`, `middle`, `bottom`, `automatic`.
    pub vertical_align: Option<String>,
    /// `fo:wrap-option` — `wrap` or `no-wrap`.
    pub wrap: Option<String>,
    /// `style:text-underline-style` — `none`, `solid`, `dotted`, … — the text half of a cell's
    /// style, spelled as `grind_text::CharStyle` spells it for a run.
    #[serde(default)]
    pub underline: Option<String>,
    /// `style:text-line-through-style` — the same vocabulary, struck through instead.
    #[serde(default)]
    pub line_through: Option<String>,
    /// `fo:margin-left` on the paragraph properties — an indent, an ODF length (`0.265cm`).
    #[serde(default)]
    pub indent: Option<String>,
    /// `style:rotation-angle` — the text turned anticlockwise by this many degrees (`45`).
    #[serde(default)]
    pub rotation: Option<String>,
    /// `fo:border-{left,right,top,bottom}`, in [`EDGES`] order. The `fo:border` shorthand is
    /// expanded into all four on reading and collapsed back when they agree, so two spellings of
    /// one style are equal.
    pub borders: [Option<String>; 4],
}

impl CellStyle {
    /// Nothing set at all — a cell style that is worth neither writing nor pooling.
    #[must_use]
    pub fn is_plain(&self) -> bool {
        *self == CellStyle::default()
    }

    /// The `fo:border` shorthand, when every edge agrees and is present.
    #[must_use]
    pub fn uniform_border(&self) -> Option<&str> {
        let first = self.borders[0].as_deref()?;
        self.borders
            .iter()
            .all(|edge| edge.as_deref() == Some(first))
            .then_some(first)
    }

    /// Whether the text is underlined: anything but `none`.
    #[must_use]
    pub fn is_underlined(&self) -> bool {
        !matches!(self.underline.as_deref(), None | Some("none"))
    }

    /// The indent in millimetres, when there is one that is not zero.
    pub fn indent_mm(&self) -> Option<f64> {
        self.indent
            .as_deref()
            .and_then(length_mm)
            .filter(|mm| *mm > 0.0)
    }

    /// The rotation in degrees, anticlockwise, normalised to `0..360` — `None` for none.
    #[must_use]
    pub fn rotation_degrees(&self) -> Option<f64> {
        let degrees = self.rotation.as_deref()?.trim();
        // ODF's angle may carry a unit (`deg`, `rad`, `grad`); a bare number is degrees.
        let (number, factor) = if let Some(n) = degrees.strip_suffix("grad") {
            (n, 0.9)
        } else if let Some(n) = degrees.strip_suffix("rad") {
            (n, 180.0 / std::f64::consts::PI)
        } else if let Some(n) = degrees.strip_suffix("deg") {
            (n, 1.0)
        } else {
            (degrees, 1.0)
        };
        let d = (number.trim().parse::<f64>().ok()? * factor).rem_euclid(360.0);
        (d != 0.0).then_some(d)
    }

    /// Whether the text is struck through — [`CellStyle::is_underlined`]'s twin.
    #[must_use]
    pub fn is_struck(&self) -> bool {
        !matches!(self.line_through.as_deref(), None | Some("none"))
    }

    pub fn set_border(&mut self, value: Option<String>) {
        self.borders = [value.clone(), value.clone(), value.clone(), value];
    }

    /// This style drawn over `under`: what this one sets wins, the rest is `under`'s — how a
    /// conditional-format rule's style is applied (`doc/conditional-format.md` §1).
    #[must_use]
    pub fn over(&self, under: Option<&CellStyle>) -> CellStyle {
        let Some(under) = under else {
            return self.clone();
        };
        let pick = |top: &Option<String>, bottom: &Option<String>| top.clone().or(bottom.clone());
        CellStyle {
            font_weight: pick(&self.font_weight, &under.font_weight),
            font_style: pick(&self.font_style, &under.font_style),
            font_size: pick(&self.font_size, &under.font_size),
            color: pick(&self.color, &under.color),
            background: pick(&self.background, &under.background),
            align: pick(&self.align, &under.align),
            vertical_align: pick(&self.vertical_align, &under.vertical_align),
            wrap: pick(&self.wrap, &under.wrap),
            underline: pick(&self.underline, &under.underline),
            line_through: pick(&self.line_through, &under.line_through),
            indent: pick(&self.indent, &under.indent),
            rotation: pick(&self.rotation, &under.rotation),
            borders: std::array::from_fn(|i| pick(&self.borders[i], &under.borders[i])),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_border_shorthand_is_four_edges_that_agree() {
        let mut style = CellStyle::default();
        assert_eq!(style.uniform_border(), None);

        style.set_border(Some("0.5pt solid #000000".into()));
        assert_eq!(style.uniform_border(), Some("0.5pt solid #000000"));

        // One edge differing is no longer the shorthand.
        style.borders[1] = Some("1pt solid #ff0000".into());
        assert_eq!(style.uniform_border(), None);
        // Nor is a missing edge, which is not the same as an edge set to "none".
        style.borders[1] = None;
        assert_eq!(style.uniform_border(), None);
    }

    #[test]
    fn an_angle_is_read_in_its_unit_and_no_indent_is_none() {
        let turned = |angle: &str| {
            CellStyle {
                rotation: Some(angle.into()),
                ..Default::default()
            }
            .rotation_degrees()
            .map(|degrees| (degrees * 1e6).round() / 1e6)
        };
        assert_eq!(turned("100grad"), Some(90.0));
        assert_eq!(turned("0.5rad"), Some(28.647_89));
        assert_eq!(turned("-45deg"), Some(315.0));
        assert_eq!(turned("360"), None);
        let indented = |indent: &str| {
            CellStyle {
                indent: Some(indent.into()),
                ..Default::default()
            }
            .indent_mm()
        };
        assert_eq!((indented("0cm"), indented("1cm")), (None, Some(10.0)));
    }
}
