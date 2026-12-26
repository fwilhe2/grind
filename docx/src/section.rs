// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `w:sectPr` — a section's page: its size, its margins, its header and footer, and how it starts
//! (§17.6). A Word document is a sequence of sections, each closed by a `w:sectPr` — in the last
//! paragraph's `w:pPr` for every section but the last, whose `w:sectPr` is the body's last child.
//! Each distinct page becomes a master page, named by the first block of a section whose page
//! differs from the one before.

use crate::xml::{Handled, Reader, Word as _, WordAttrs as _};

/// Which pages a header or footer reference applies to (§17.18.36, `ST_HdrFtr`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Which {
    Default,
    First,
    Even,
}

/// One section's page, in twips, as the file states it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Section {
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub landscape: bool,
    pub top: Option<i64>,
    pub bottom: Option<i64>,
    pub left: Option<i64>,
    pub right: Option<i64>,
    /// The distance from the page's edge to the header's top and to the footer's bottom.
    pub header: Option<i64>,
    pub footer: Option<i64>,
    pub gutter: Option<i64>,
    /// `w:headerReference`/`w:footerReference`: which pages, and the relationship id.
    pub headers: Vec<(Which, String)>,
    pub footers: Vec<(Which, String)>,
    /// `w:titlePg` — the first page has its own header and footer.
    pub title_page: bool,
    /// `w:type` — `nextPage` (the default), `continuous`, `evenPage`, `oddPage`, `nextColumn`.
    pub start: Option<String>,
    /// `w:cols/@w:num` above one.
    pub columns: Option<i64>,
    /// `w:lnNumType`: the section's lines are numbered in the margin.
    pub line_numbers: bool,
    /// `w:pgNumType/@w:start`: the number its first page takes (§17.6.12).
    pub page_start: Option<u32>,
    /// `w:pgNumType/@w:fmt`: how its page numbers are written, `ST_NumberFormat` (§17.18.59).
    pub page_format: Option<String>,
    /// `w:pgBorders` (§17.6.10): top, right, bottom and left.
    pub borders: [Option<PageBorder>; 4],
    /// `w:pgBorders/@w:offsetFrom="page"`: each border's space is from the paper's edge rather
    /// than from the text.
    pub borders_from_page: bool,
}

/// One side of `w:pgBorders`: ODF's line for it, its width and its `w:space`, in points.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PageBorder {
    pub line: String,
    pub width: f64,
    pub space: f64,
}

impl Eq for PageBorder {}

impl Section {
    /// Whether this section starts on a new page — every kind but `continuous` and
    /// `nextColumn` does, and `nextPage` is what an absent `w:type` means (§17.6.22).
    #[must_use]
    pub(crate) fn starts_a_page(&self) -> bool {
        !matches!(self.start.as_deref(), Some("continuous" | "nextColumn"))
    }

    /// ODF's `style:num-format` for its page numbers: `1` where it states none.
    #[must_use]
    pub(crate) fn page_numbers(&self) -> &str {
        crate::numbering::num_format(self.page_format.as_deref().unwrap_or("decimal"))
    }

    /// Whether two sections are set on the same page — the question a later section is
    /// asked, since the model has one page for the whole document.
    #[must_use]
    pub(crate) fn same_page(&self, other: &Section) -> bool {
        (
            self.width,
            self.height,
            self.top,
            self.bottom,
            self.left,
            self.right,
            &self.borders,
            self.borders_from_page,
        ) == (
            other.width,
            other.height,
            other.top,
            other.bottom,
            other.left,
            other.right,
            &other.borders,
            other.borders_from_page,
        )
    }
}

/// Read a `w:sectPr` the reader has just opened.
pub(crate) fn read(r: &mut Reader) -> grind_ooxml::Result<Section> {
    let mut s = Section::default();
    r.children(|r, name, attrs| {
        if name.w("pgSz") {
            s.width = attrs.int("w");
            s.height = attrs.int("h");
            s.landscape = attrs.w("orient") == Some("landscape");
        } else if name.w("pgMar") {
            s.top = attrs.int("top");
            s.bottom = attrs.int("bottom");
            s.left = attrs.int("left").or_else(|| attrs.int("start"));
            s.right = attrs.int("right").or_else(|| attrs.int("end"));
            s.header = attrs.int("header");
            s.footer = attrs.int("footer");
            s.gutter = attrs.int("gutter");
        } else if name.w("headerReference") || name.w("footerReference") {
            let which = match attrs.w("type") {
                Some("first") => Which::First,
                Some("even") => Which::Even,
                _ => Which::Default,
            };
            if let Some(id) = attrs.rel("id") {
                let list = if name.w("headerReference") {
                    &mut s.headers
                } else {
                    &mut s.footers
                };
                list.push((which, id.to_owned()));
            }
        } else if name.w("titlePg") {
            s.title_page = attrs.on();
        } else if name.w("type") {
            s.start = attrs.val().map(str::to_owned);
        } else if name.w("cols") {
            s.columns = attrs.int("num").filter(|n| *n > 1);
        } else if name.w("lnNumType") {
            s.line_numbers = true;
        } else if name.w("pgBorders") {
            s.borders_from_page = attrs.w("offsetFrom") == Some("page");
            r.children(|_, name, attrs| {
                let side = match name.local.as_str() {
                    "top" => 0,
                    "right" | "end" => 1,
                    "bottom" => 2,
                    "left" | "start" => 3,
                    _ => return Ok(Handled::No),
                };
                s.borders[side] = crate::props::border(attrs).map(|(line, space)| PageBorder {
                    line,
                    width: crate::props::border_width(attrs),
                    space: space.unwrap_or(0.0),
                });
                Ok(Handled::Yes)
            })?;
        } else if name.w("pgNumType") {
            s.page_start = attrs.w("start").and_then(|n| n.trim().parse().ok());
            s.page_format = attrs.w("fmt").map(str::to_owned);
        } else {
            return Ok(Handled::No);
        }
        Ok(Handled::Yes)
    })?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: &str = grind_ooxml::names::WORD_T;
    const R: &str = grind_ooxml::names::REL_T;

    #[test]
    fn a_section_reads_its_page_and_its_marginals() {
        let xml = format!(
            r#"<w:sectPr xmlns:w="{W}" xmlns:r="{R}">
                 <w:headerReference w:type="default" r:id="rId8"/>
                 <w:footerReference w:type="first" r:id="rId9"/>
                 <w:pgSz w:w="11906" w:h="16838"/>
                 <w:pgMar w:top="1417" w:right="1134" w:bottom="1134" w:left="1417" w:header="708" w:footer="708" w:gutter="0"/>
                 <w:cols w:space="708"/>
                 <w:titlePg/>
               </w:sectPr>"#
        );
        let mut reader = Reader::new(xml.as_bytes());
        reader.root().unwrap();
        let s = read(&mut reader).unwrap();
        assert_eq!((s.width, s.height), (Some(11906), Some(16838)));
        assert_eq!(
            (s.top, s.left, s.header),
            (Some(1417), Some(1417), Some(708))
        );
        assert_eq!(s.headers, vec![(Which::Default, "rId8".to_owned())]);
        assert_eq!(s.footers, vec![(Which::First, "rId9".to_owned())]);
        assert!(s.title_page);
        assert_eq!(s.columns, None, "one column is no columns");
        assert!(s.starts_a_page(), "an absent type is nextPage");
    }

    fn section(children: &str) -> Section {
        let xml = format!(r#"<w:sectPr xmlns:w="{W}" xmlns:r="{R}">{children}</w:sectPr>"#);
        let mut reader = Reader::new(xml.as_bytes());
        reader.root().unwrap();
        read(&mut reader).unwrap()
    }

    #[test]
    fn a_section_reads_its_orientation_columns_borders_and_even_pages() {
        let s = section(
            r#"<w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>
               <w:headerReference w:type="even" r:id="rId3"/>
               <w:cols w:num="2"/>
               <w:type w:val="continuous"/>
               <w:pgBorders w:offsetFrom="page">
                 <w:top w:val="single" w:sz="4" w:space="24"/>
                 <w:right w:val="single" w:sz="4" w:space="24"/>
                 <w:bottom w:val="single" w:sz="4" w:space="24"/>
               </w:pgBorders>"#,
        );
        assert!(s.landscape);
        assert_eq!(s.headers, vec![(Which::Even, "rId3".to_owned())]);
        assert_eq!(s.columns, Some(2));
        assert_eq!(section(r#"<w:cols w:num="1"/>"#).columns, None);
        assert!(!s.starts_a_page());
        assert!(s.borders_from_page);
        let sides: Vec<bool> = s.borders.iter().map(Option::is_some).collect();
        assert_eq!(sides, [true, true, true, false]);
        assert!(!section(r#"<w:pgSz w:w="11906" w:h="16838" w:orient="portrait"/>"#).landscape);
        assert!(!section(r#"<w:type w:val="nextColumn"/>"#).starts_a_page());
        assert!(section(r#"<w:type w:val="oddPage"/>"#).starts_a_page());
    }

    #[test]
    fn two_sections_share_a_page_only_when_its_size_margins_and_borders_agree() {
        let a = section(r#"<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1417"/>"#);
        assert!(a.same_page(&a.clone()));
        assert!(!a.same_page(&section(r#"<w:pgSz w:w="11906" w:h="16838"/>"#)));
        let bordered = section(
            r#"<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1417"/>
               <w:pgBorders><w:top w:val="single" w:sz="4"/></w:pgBorders>"#,
        );
        assert!(!a.same_page(&bordered));
    }
}
