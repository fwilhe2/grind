// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The size of a page and where its text goes (`doc/pdf-export.md`). **\[GENERIC\]**
//!
//! A `style:page-layout` (rng:12213) and its `style:page-layout-properties` (rng:12248): page
//! width, height and four margins. Pagination is not here; it needs each document type's own
//! vocabulary.
//!
//! Paper is ISO 216: a document that states no page gets [`PageGeometry::a4`], never a size chosen
//! by locale. A document that says US Letter is still read as US Letter.

use crate::style::length_mm;
use crate::tr;

/// Millimetres per PostScript point, the unit a PDF's user space is in.
const MM_PER_PT: f64 = 25.4 / 72.0;

/// One page's size and margins, in millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageGeometry {
    pub width: f64,
    pub height: f64,
    pub top: f64,
    pub bottom: f64,
    pub left: f64,
    pub right: f64,
}

impl Default for PageGeometry {
    fn default() -> Self {
        PageGeometry::a4()
    }
}

impl PageGeometry {
    /// A4 portrait with 2 cm margins all round: the page a document gets when it states none.
    #[must_use]
    pub fn a4() -> Self {
        PageGeometry::iso_a(4).expect("A4 is in the series")
    }

    /// ISO 216's A series, `A0` through `A10`, portrait, with 2 cm margins — derived as the
    /// standard defines it: A0 is 841 × 1189 mm, and each next size halves the longer side,
    /// rounded down to a whole millimetre.
    #[must_use]
    pub(crate) fn iso_a(n: u8) -> Option<Self> {
        if n > 10 {
            return None;
        }
        let (mut short, mut long) = (841u32, 1189u32);
        for _ in 0..n {
            (short, long) = (long / 2, short);
        }
        Some(PageGeometry {
            width: f64::from(short),
            height: f64::from(long),
            top: 20.0,
            bottom: 20.0,
            left: 20.0,
            right: 20.0,
        })
    }

    /// A paper name as a person types it — `a4`, `A3`, `a4-landscape`. Only the A series.
    #[must_use]
    pub fn paper(name: &str) -> Option<Self> {
        let name = name.trim().to_ascii_lowercase();
        let (size, landscape) = match name.strip_suffix("-landscape") {
            Some(size) => (size, true),
            None => (name.as_str(), false),
        };
        let page = PageGeometry::iso_a(size.strip_prefix('a')?.parse().ok()?)?;
        Some(if landscape { page.landscape() } else { page })
    }

    /// The same page turned on its side: the longer edge across.
    #[must_use]
    pub fn landscape(self) -> Self {
        if self.width >= self.height {
            return self;
        }
        PageGeometry {
            width: self.height,
            height: self.width,
            ..self
        }
    }

    /// Another paper's size, this page's margins — what choosing a paper in a page setup does.
    #[must_use]
    pub fn with_paper(self, paper: PageGeometry) -> Self {
        PageGeometry {
            width: paper.width,
            height: paper.height,
            ..self
        }
    }

    /// The page lying on its side when `landscape`, upright when not.
    #[must_use]
    pub fn turned(self, landscape: bool) -> Self {
        let (short, long) = (self.width.min(self.height), self.width.max(self.height));
        let (width, height) = if landscape {
            (long, short)
        } else {
            (short, long)
        };
        PageGeometry {
            width,
            height,
            ..self
        }
    }

    /// All four margins `mm` wide.
    #[must_use]
    pub fn with_margins(self, mm: f64) -> Self {
        PageGeometry {
            top: mm,
            bottom: mm,
            left: mm,
            right: mm,
            ..self
        }
    }

    /// The page in a line: its paper by name where it has one, how it lies, and its margins —
    /// `A5 landscape, margins 15 15 15 15 mm (top, right, bottom, left)`.
    #[must_use]
    pub fn describe(&self) -> String {
        let mm = |value: f64| format!("{}", (value * 10.0).round() / 10.0);
        let paper = self
            .iso_name()
            .unwrap_or_else(|| format!("{} × {} mm", mm(self.width), mm(self.height)));
        let lies = if self.width > self.height {
            "landscape"
        } else {
            "portrait"
        };
        format!(
            "{paper} {lies}, margins {} {} {} {} mm (top, right, bottom, left)",
            mm(self.top),
            mm(self.right),
            mm(self.bottom),
            mm(self.left)
        )
    }

    /// The page in the words [`PageGeometry::set_up`] reads, which leave it as it is — `a4 portrait
    /// 20mm`. The paper only where it has a name, the margin only where all four are the same.
    #[must_use]
    pub fn words(&self) -> String {
        let mut words = Vec::new();
        words.extend(self.iso_name().map(|name| name.to_lowercase()));
        let lies = if self.width > self.height {
            "landscape"
        } else {
            "portrait"
        };
        words.push(lies.to_owned());
        if [self.right, self.bottom, self.left] == [self.top; 3] {
            words.push(format!("{}mm", self.top));
        }
        words.join(" ")
    }

    /// The page a page setup said in words makes: each a paper (`a5`, `a4-landscape`), `landscape`
    /// or `portrait`, or a length for all four margins (`15mm`, `2cm`), in any order —
    /// `a5 landscape 15mm`. A paper keeps the margins. Refused, in a sentence, when a word is none
    /// of those or the margins leave no room.
    pub fn set_up(self, words: &str) -> Result<Self, String> {
        let mut page = self;
        for word in words.split_whitespace() {
            if let Some(paper) = PageGeometry::paper(word) {
                // The paper it is already on keeps the file's own measure of it, 210.01 mm say.
                page = if page.iso_name() == paper.iso_name() {
                    page.turned(paper.width > paper.height)
                } else {
                    page.with_paper(paper)
                };
            } else if word == "landscape" || word == "portrait" {
                page = page.turned(word == "landscape");
            } else if let Some(mm) = crate::style::length_mm(word).filter(|mm| *mm >= 0.0) {
                page = page.with_margins(mm);
            } else {
                return Err(tr!(
                    "{word}: not a paper, an orientation or a length like 2cm",
                    word = word
                ));
            }
        }
        if !page.has_room() {
            return Err("the margins leave no room on the page".to_owned());
        }
        Ok(page)
    }

    /// Whether the margins leave room on the page to set text in.
    #[must_use]
    pub fn has_room(&self) -> bool {
        self.left + self.right < self.width && self.top + self.bottom < self.height
    }

    /// Read from `style:page-layout-properties`, through `get`, which answers an `fo:` attribute
    /// by its local name.
    ///
    /// A missing or unreadable size falls back to A4's, side by side. A missing margin is zero,
    /// XSL-FO's initial value. `fo:margin` sets all four, and a side stated on its own wins over
    /// it.
    pub fn from_properties<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Self {
        let a4 = PageGeometry::a4();
        let length = |name: &str| get(name).and_then(length_mm).filter(|mm| *mm >= 0.0);
        let all = length("margin").unwrap_or(0.0);
        let side = |name: &str| length(name).unwrap_or(all);
        PageGeometry {
            width: length("page-width")
                .filter(|w| *w > 0.0)
                .unwrap_or(a4.width),
            height: length("page-height")
                .filter(|h| *h > 0.0)
                .unwrap_or(a4.height),
            top: side("margin-top"),
            bottom: side("margin-bottom"),
            left: side("margin-left"),
            right: side("margin-right"),
        }
    }

    /// The width text is set in: the page less its side margins, never negative.
    #[must_use]
    pub fn text_width(&self) -> f64 {
        (self.width - self.left - self.right).max(0.0)
    }

    /// The height text is set in: the page less its top and bottom margins, never negative.
    #[must_use]
    pub fn text_height(&self) -> f64 {
        (self.height - self.top - self.bottom).max(0.0)
    }

    /// The ISO 216 name of this size if it is one, either way up: `"A4"`, `"A5"`.
    #[must_use]
    pub fn iso_name(&self) -> Option<String> {
        let (short, long) = (self.width.min(self.height), self.width.max(self.height));
        (0..=10u8).find_map(|n| {
            let a = PageGeometry::iso_a(n)?;
            ((short - a.width).abs() < 0.5 && (long - a.height).abs() < 0.5)
                .then(|| format!("A{n}"))
        })
    }
}

/// Millimetres to PostScript points.
#[must_use]
pub fn pt(mm: f64) -> f64 {
    mm / MM_PER_PT
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_page_setup_changes_the_paper_turns_it_and_sets_margins() {
        let page = PageGeometry::a4().with_margins(15.0);
        let a5 = page.with_paper(PageGeometry::iso_a(5).unwrap());
        assert_eq!((a5.width, a5.height, a5.left), (148.0, 210.0, 15.0));
        let lying = a5.turned(true);
        assert_eq!((lying.width, lying.height), (210.0, 148.0));
        assert_eq!(lying.turned(false), a5);
        assert!(a5.has_room());
        assert!(!a5.with_margins(80.0).has_room());
    }

    #[test]
    fn a_pages_own_words_leave_it_as_it_is() {
        let uneven = PageGeometry {
            top: 45.0,
            ..PageGeometry::a4()
        };
        assert_eq!(uneven.words(), "a4 portrait");
        assert_eq!(PageGeometry::a4().words(), "a4 portrait 20mm");
        let measured = PageGeometry {
            width: 297.01,
            height: 210.01,
            ..PageGeometry::a4()
        };
        assert_eq!(measured.words(), "a4 landscape 20mm");
        let letter = PageGeometry {
            width: 215.9,
            height: 279.4,
            ..uneven
        };
        assert_eq!(letter.words(), "portrait");
        for page in [
            uneven,
            measured,
            letter,
            letter.turned(true),
            letter.with_margins(25.4),
        ] {
            assert_eq!(page.set_up(&page.words()), Ok(page));
        }
    }

    use super::*;

    fn props<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<&'a str> {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| *v)
    }

    #[test]
    fn the_a_series_follows_the_standard_halving_rule() {
        let sizes: Vec<(f64, f64)> = (0..=10)
            .map(|n| {
                let p = PageGeometry::iso_a(n).unwrap();
                (p.width, p.height)
            })
            .collect();
        assert_eq!(sizes[0], (841.0, 1189.0));
        assert_eq!(sizes[3], (297.0, 420.0));
        assert_eq!(sizes[4], (210.0, 297.0));
        assert_eq!(sizes[5], (148.0, 210.0));
        assert_eq!(sizes[10], (26.0, 37.0));
        assert_eq!(PageGeometry::iso_a(11), None);
    }

    #[test]
    fn a_document_with_no_page_gets_a4_with_two_centimetre_margins() {
        let page = PageGeometry::default();
        assert_eq!((page.width, page.height), (210.0, 297.0));
        assert_eq!(
            (page.top, page.bottom, page.left, page.right),
            (20.0, 20.0, 20.0, 20.0)
        );
        assert_eq!(page.text_width(), 170.0);
        assert_eq!(page.text_height(), 257.0);
    }

    #[test]
    fn paper_names_are_the_a_series_and_nothing_else() {
        assert_eq!(PageGeometry::paper("a4"), Some(PageGeometry::a4()));
        assert_eq!(PageGeometry::paper(" A3 ").map(|p| p.width), Some(297.0));
        let landscape = PageGeometry::paper("a4-landscape").unwrap();
        assert_eq!((landscape.width, landscape.height), (297.0, 210.0));
        assert_eq!(PageGeometry::paper("letter"), None);
        assert_eq!(PageGeometry::paper("legal"), None);
        assert_eq!(PageGeometry::paper("a11"), None);
        assert_eq!(PageGeometry::paper("b5"), None);
    }

    #[test]
    fn a_page_layout_is_read_in_whatever_units_it_was_written() {
        let page = PageGeometry::from_properties(props(&[
            ("page-width", "21.001cm"),
            ("page-height", "29.7cm"),
            ("margin-top", "2cm"),
            ("margin-bottom", "20mm"),
            ("margin-left", "1in"),
            ("margin-right", "72pt"),
        ]));
        assert!((page.width - 210.01).abs() < 1e-9);
        assert!((page.height - 297.0).abs() < 1e-9);
        assert!((page.top - 20.0).abs() < 1e-9);
        assert!((page.bottom - 20.0).abs() < 1e-9);
        assert!((page.left - 25.4).abs() < 1e-9);
        assert!((page.right - 25.4).abs() < 1e-9);
        assert_eq!(page.iso_name().as_deref(), Some("A4"));
    }

    #[test]
    fn a_missing_margin_is_zero_and_a_missing_size_is_a4s() {
        let page = PageGeometry::from_properties(props(&[("margin-left", "1cm")]));
        assert_eq!((page.width, page.height), (210.0, 297.0));
        assert_eq!(
            (page.top, page.bottom, page.left, page.right),
            (0.0, 0.0, 10.0, 0.0)
        );
    }

    #[test]
    fn the_margin_shorthand_covers_every_side_not_stated_on_its_own() {
        let page =
            PageGeometry::from_properties(props(&[("margin", "1cm"), ("margin-top", "3cm")]));
        assert_eq!(
            (page.top, page.bottom, page.left, page.right),
            (30.0, 10.0, 10.0, 10.0)
        );
    }

    #[test]
    fn nonsense_is_ignored_rather_than_believed() {
        let page = PageGeometry::from_properties(props(&[
            ("page-width", "wide"),
            ("page-height", "-3cm"),
            ("margin-top", "-1cm"),
        ]));
        assert_eq!((page.width, page.height, page.top), (210.0, 297.0, 0.0));
    }

    #[test]
    fn us_letter_is_kept_when_the_document_says_so_but_has_no_iso_name() {
        let page = PageGeometry::from_properties(props(&[
            ("page-width", "8.5in"),
            ("page-height", "11in"),
        ]));
        assert!((page.width - 215.9).abs() < 1e-9);
        assert_eq!(page.iso_name(), None);
        assert_eq!(
            PageGeometry::a4().landscape().iso_name().as_deref(),
            Some("A4")
        );
    }

    #[test]
    fn a_page_is_described_in_a_line() {
        let a5 = PageGeometry::iso_a(5).unwrap().with_margins(15.0);
        assert_eq!(
            a5.turned(true).describe(),
            "A5 landscape, margins 15 15 15 15 mm (top, right, bottom, left)"
        );
        let odd = PageGeometry {
            width: 100.0,
            height: 100.0,
            top: 1.25,
            bottom: 2.0,
            left: 3.0,
            right: 4.0,
        };
        assert_eq!(
            odd.describe(),
            "100 × 100 mm portrait, margins 1.3 4 2 3 mm (top, right, bottom, left)"
        );
    }

    #[test]
    fn a_page_set_up_in_words() {
        let a4 = PageGeometry::default();
        let page = a4.set_up("a5 landscape 15mm").unwrap();
        assert_eq!(
            (
                page.width,
                page.height,
                page.top,
                page.bottom,
                page.left,
                page.right
            ),
            (210.0, 148.0, 15.0, 15.0, 15.0, 15.0)
        );
        assert_eq!(page.set_up("portrait").unwrap().width, 148.0);
        assert_eq!(a4.set_up("0mm").unwrap().top, 0.0);
        assert_eq!(a4.set_up("").unwrap(), a4);
        assert_eq!(
            a4.set_up("-1cm").unwrap_err(),
            "-1cm: not a paper, an orientation or a length like 2cm"
        );
        assert!(a4.set_up("sideways").is_err());
        assert_eq!(
            a4.set_up("a5 80mm").unwrap_err(),
            "the margins leave no room on the page"
        );
    }

    #[test]
    fn margins_that_meet_leave_no_room() {
        let a5 = PageGeometry::iso_a(5).unwrap().with_margins(0.0);
        let sides = PageGeometry {
            left: 100.0,
            right: 48.0,
            ..a5
        };
        assert!(!sides.has_room());
        let ends = PageGeometry {
            top: 110.0,
            bottom: 100.0,
            ..a5
        };
        assert!(!ends.has_room());
        assert!(
            !PageGeometry {
                left: 100.0,
                right: 100.0,
                ..a5
            }
            .has_room()
        );
        assert!(
            PageGeometry {
                left: 74.0,
                right: 73.0,
                top: 105.0,
                bottom: 104.0,
                ..a5
            }
            .has_room()
        );
    }

    #[test]
    fn a_page_is_the_size_it_states() {
        let stated = props(&[("page-width", "10cm"), ("page-height", "12cm")]);
        let page = PageGeometry::from_properties(stated);
        assert_eq!((page.width, page.height), (100.0, 120.0));
    }

    #[test]
    fn a_page_of_no_size_is_a4s() {
        let page =
            PageGeometry::from_properties(props(&[("page-width", "0cm"), ("page-height", "0cm")]));
        assert_eq!((page.width, page.height), (210.0, 297.0));
    }

    #[test]
    fn an_iso_name_allows_less_than_half_a_millimetre_each_way() {
        let near = |width, height| {
            PageGeometry {
                width,
                height,
                ..PageGeometry::a4()
            }
            .iso_name()
        };
        assert_eq!(near(148.4, 210.4).as_deref(), Some("A5"));
        assert_eq!(near(148.5, 210.0), None);
        assert_eq!(near(148.0, 210.5), None);
        assert_eq!(near(148.0, 300.0), None);
        assert_eq!(near(200.0, 210.0), None);
    }

    #[test]
    fn a_millimetre_is_about_two_point_eight_points() {
        assert!((pt(25.4) - 72.0).abs() < 1e-9);
        assert!((pt(210.0) - 595.275_590_551_181_2).abs() < 1e-9);
    }
}
