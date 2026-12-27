// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Pages, PDF and print preview for the word processor (`doc/pdf-export.md`). The font stack lives
//! here and nowhere else: `grind-core` stays font-free (`doc/text-layout.md`, decision 2), and so
//! does any build without this crate.

#![warn(unreachable_pub)]

mod chart;
mod faces;
pub mod fonts;
mod hyphen;
mod kept;
mod metafile;
mod metrics;
pub mod ops;
pub mod pdf;
pub mod place;
pub mod raster;
pub mod session;
mod sheet;
pub mod strip;
mod svg;
pub mod text;
pub mod view;

use grind_core::page::PageGeometry;
use grind_core::{tr, tr_later, tr_n};
use grind_text::App;

pub use chart::{chart_name, export_chart};
pub use fonts::Fonts;
pub use metrics::{Substitution, Typesetter};
pub use sheet::{export_sheets, fonts_for_sheets, typeset_sheets};

/// What the caller decides about an export.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Print on this paper instead of the page the document states ([`text::Options::paper`]).
    pub paper: Option<PageGeometry>,
    /// The PDF's title, shown in a viewer's title bar, when the document states none.
    pub title: Option<String>,
    /// How much of what the document says about itself the PDF carries.
    pub properties: Properties,
}

/// The document's properties in a PDF: title, author, subject, keywords, language and date.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Properties {
    /// All of them.
    #[default]
    All,
    /// No author and a fixed date ([`grind_core::Moment::fixed`]), whatever the document says.
    Anonymous,
    /// None, and a fixed date; [`Options::title`] is not used either.
    Without,
}

impl Properties {
    /// The choices an export offers, in the order a window lists them.
    pub const CHOICES: [Properties; 3] =
        [Properties::All, Properties::Anonymous, Properties::Without];

    /// What a window asks above [`Properties::CHOICES`].
    pub const QUESTION: &str = tr_later!("What should the PDF say about the document?");

    /// The choice, as a window lists it.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Properties::All => tr_later!("Every property: title, author, date and the rest"),
            Properties::Anonymous => tr_later!("Anonymous: no author, and a fixed date"),
            Properties::Without => tr_later!("No properties, and a fixed date"),
        }
    }

    /// [`Properties::Anonymous`] when the remembered identity is, else [`Properties::All`].
    #[must_use]
    pub fn remembered() -> Self {
        if grind_core::Person::remembered().anonymous {
            Properties::Anonymous
        } else {
            Properties::All
        }
    }
}

/// What an export did — part of the output, not an afterthought, as the xlsx filter's report is.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub pages: usize,
    /// The paper it was printed on.
    pub page: PageGeometry,
    /// Every family set in another face than the one it named.
    pub substitutions: Vec<Substitution>,
    /// Characters no face had a glyph for, drawn as the face's empty box.
    pub missing_glyphs: usize,
}

impl Report {
    /// The one sentence every client shows after an export.
    #[must_use]
    pub fn summary(&self) -> String {
        let paper = self.page.iso_name().unwrap_or_else(|| {
            let mm = |v: f64| (v * 10.0).round() / 10.0;
            format!("{} × {} mm", mm(self.page.width), mm(self.page.height))
        });
        let mut out = tr_n!(
            "{count} page, {paper}.",
            "{count} pages, {paper}.",
            self.pages,
            paper = paper
        );
        for sub in &self.substitutions {
            out.push(' ');
            out += &if sub.compatible {
                tr!(
                    "“{asked}” set in {used} (same metrics).",
                    asked = sub.asked,
                    used = sub.used
                )
            } else {
                tr!(
                    "“{asked}” set in {used}.",
                    asked = sub.asked,
                    used = sub.used
                )
            };
        }
        if self.missing_glyphs > 0 {
            out.push(' ');
            out += &tr_n!(
                "{count} character had no glyph in any font.",
                "{count} characters had no glyph in any font.",
                self.missing_glyphs
            );
        }
        out
    }
}

/// Every font family the document's runs and paragraph styles name, and its metafile pictures'
/// text, once each, in the order they first appear. The markdown marker for code (`monospace`)
/// is a generic, not a family to look for.
pub fn families(app: &App) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut named = app.font_families();
    app.visit_pictures(&mut |mime, data| {
        if metafile::is_metafile(mime) {
            named.extend(metafile::wants(data).0);
        }
    });
    for family in named {
        let family = family.trim();
        if family.is_empty()
            || family == grind_text::markdown::MONOSPACE
            || out.iter().any(|seen| seen.eq_ignore_ascii_case(family))
        {
            continue;
        }
        out.push(family.to_owned());
    }
    out
}

/// The fonts to set this document in: the bundled faces, and — where the build can look —
/// every installed face of a family the document names or of its metric-compatible twin.
pub fn fonts_for(app: &App) -> Fonts {
    fonts_using(app, &characters(app))
}

/// [`fonts_for`], given the characters the document uses ([`characters`]).
#[cfg(not(feature = "system-fonts"))]
pub(crate) fn fonts_using(_: &App, _: &[char]) -> Fonts {
    Fonts::bundled()
}

/// [`fonts_for`], given the characters the document uses ([`characters`]).
#[cfg(feature = "system-fonts")]
pub(crate) fn fonts_using(app: &App, used: &[char]) -> Fonts {
    fonts_from(app, used, Fonts::system_database)
}

/// [`fonts_using`], of a machine whose fonts are `installed`: asked once, and only when the
/// document names a family or uses a character the bundled faces have not.
#[cfg(feature = "system-fonts")]
pub(crate) fn fonts_from(app: &App, used: &[char], installed: fn() -> fontdb::Database) -> Fonts {
    let mut fonts = Fonts::bundled();
    let named = families(app);
    let wanted = fonts::wanted(named.iter().map(String::as_str));
    let db = std::cell::OnceCell::new();
    let db = || db.get_or_init(installed);
    if !wanted.is_empty() {
        fonts.add_families(db(), &wanted);
    }
    // Then a face for each character none of those has, when the machine has one.
    if used.iter().any(|&c| !fonts.has(c)) {
        fonts.add_fallbacks(db(), &fonts::FALLBACK, used);
    }
    fonts
}

/// Every character the document's text and list labels use, once each, in order.
pub(crate) fn characters(app: &App) -> Vec<char> {
    let mut used: std::collections::HashSet<char, foldhash::fast::FixedState> =
        std::collections::HashSet::default();
    for view in app.get_viewport(0..app.block_count()).iter() {
        used.extend(view.text.chars());
        used.extend(view.mark().into_iter().flat_map(str::chars));
    }
    app.visit_pictures(&mut |mime, data| {
        if metafile::is_metafile(mime) {
            used.extend(metafile::wants(data).1.chars());
        }
    });
    let mut used: Vec<char> = used
        .into_iter()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect();
    used.sort_unstable();
    used
}

/// Where each page begins and ends: the first character on it and one past the last, `None` for a
/// page with no text. Typeset exactly as [`export`] typesets, so these are the PDF's own page
/// breaks — what `grind text pages` prints.
pub fn pages(
    app: &App,
    fonts: Fonts,
    options: &Options,
) -> Vec<(Option<grind_text::Caret>, Option<grind_text::Caret>)> {
    let setter = Typesetter::new(fonts);
    let doc = text::typeset(
        app,
        &setter,
        &text::Options {
            paper: options.paper,
            column: None,
        },
    );
    doc.pages
        .iter()
        .map(|page| (page.start, page.end))
        .collect()
}

/// The document typeset, every page as a display list, for a client that shows pages: a preview
/// draws [`raster::render`] of the page it is on, typeset once rather than per page turned.
pub fn typeset(app: &App, fonts: Fonts, options: &Options) -> (ops::Document, Typesetter) {
    let setter = Typesetter::new(fonts);
    let doc = text::typeset(
        app,
        &setter,
        &text::Options {
            paper: options.paper,
            column: None,
        },
    );
    (doc, setter)
}

/// One page, 0-based, rasterised at `scale` pixels per point — or `Err` naming how many pages
/// there are when there is no such page.
pub fn preview(
    app: &App,
    fonts: Fonts,
    options: &Options,
    page: usize,
    scale: f32,
) -> Result<raster::Raster, String> {
    let (doc, setter) = typeset(app, fonts, options);
    let count = doc.pages.len();
    let page = doc.pages.get(page).ok_or_else(|| {
        tr_n!(
            "there is no page {page}: the document is {count} page",
            "there is no page {page}: the document is {count} pages",
            count,
            page = page + 1
        )
    })?;
    Ok(raster::render(page, setter.fonts(), scale))
}

/// Where each `#` link in `doc` lands: the page and height its target block starts at, found
/// through the bookmark or address the link names.
fn anchors(app: &App, doc: &ops::Document) -> std::collections::HashMap<String, (usize, f32)> {
    let mut out = std::collections::HashMap::new();
    for page in &doc.pages {
        for op in &page.ops {
            let ops::Op::Link { href, .. } = op else {
                continue;
            };
            if !href.starts_with('#') || out.contains_key(href) {
                continue;
            }
            let Some(block) = grind_text::loc::parse(href)
                .ok()
                .and_then(|loc| app.resolve(&loc).ok())
            else {
                continue;
            };
            let landing = doc.pages.iter().enumerate().find_map(|(at, page)| {
                let line = page.lines.iter().find(|line| line.block == block)?;
                Some((at, line.top))
            });
            if let Some(landing) = landing {
                out.insert(href.clone(), landing);
            }
        }
    }
    out
}

/// Make every table of contents in `app`'s document again, each entry with the number of the page
/// its heading is printed on. A table that grows moves what follows it, so the pages are set
/// again until the numbers stand still. `false` when there is none or each was right already.
pub fn update_contents(app: &App, fonts: Fonts, options: &Options) -> Result<bool, String> {
    if !app.has_contents() {
        return Ok(false);
    }
    let setter = Typesetter::new(fonts);
    let mut changed = false;
    for _ in 0..4 {
        let doc = text::typeset(
            app,
            &setter,
            &text::Options {
                paper: options.paper,
                column: None,
            },
        );
        let pages: std::collections::HashMap<_, String> = doc
            .outline
            .iter()
            .map(|heading| (heading.block, heading.shown.clone()))
            .collect();
        if !app
            .update_contents(&|id| pages.get(&id).cloned())
            .map_err(|e| e.to_string())?
        {
            break;
        }
        changed = true;
    }
    Ok(changed)
}

/// Typeset `app`'s document and write it as a PDF, in `fonts`.
pub fn export(app: &App, fonts: Fonts, options: &Options) -> Result<(Vec<u8>, Report), String> {
    let setter = Typesetter::new(fonts);
    let page = options.paper.or(app.page()).unwrap_or_default();
    // Only a paper somebody *asked for* overrides the master pages' own: the report below says
    // which one the first page is on, and every page is set on its own master.
    let doc = text::typeset(
        app,
        &setter,
        &text::Options {
            paper: options.paper,
            column: None,
        },
    );
    let metadata = pdf::Metadata {
        anchors: anchors(app, &doc),
        ..metadata(&app.meta(), options)
    };
    written(&doc, &setter, page, &metadata)
}

/// What a PDF says of itself: what the document does, as far as `options` lets it.
pub(crate) fn metadata(meta: &grind_core::odf::Meta, options: &Options) -> pdf::Metadata {
    let without = grind_core::odf::Meta::default();
    let (meta, title) = if options.properties == Properties::Without {
        (&without, None)
    } else {
        (meta, options.title.clone())
    };
    let (author, created) = if options.properties == Properties::All {
        let created = meta.created.as_deref().and_then(grind_core::Moment::parse);
        (meta.author().map(str::to_owned), created)
    } else {
        let fixed = grind_core::Moment::fixed(|name| std::env::var_os(name));
        (None, Some(fixed))
    };
    pdf::Metadata {
        title: meta.title.clone().or(title),
        author,
        subject: meta.subject.clone().or(meta.description.clone()),
        keywords: meta.keywords.clone(),
        language: meta.language.clone(),
        created,
        anchors: std::collections::HashMap::new(),
    }
}

/// Typeset pages as a PDF, and what there is to say about it.
pub(crate) fn written(
    doc: &ops::Document,
    setter: &Typesetter,
    page: PageGeometry,
    metadata: &pdf::Metadata,
) -> Result<(Vec<u8>, Report), String> {
    let missing_glyphs = doc
        .pages
        .iter()
        .flat_map(|page| &page.ops)
        .map(|op| match op {
            // Glyph 0 is `.notdef` in every OpenType face: the box a face draws for a character
            // it has no glyph for.
            ops::Op::Text { glyphs, .. } => glyphs.iter().filter(|g| g.id == 0).count(),
            _ => 0,
        })
        .sum();
    let bytes = pdf::write(doc, setter.fonts(), metadata)?;
    let report = Report {
        pages: doc.pages.len(),
        page,
        substitutions: setter.substitutions(),
        missing_glyphs,
    };
    Ok((bytes, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use grind_text::{BlockKind, Caret, CharStyle};

    #[test]
    fn an_export_reports_its_pages_and_its_paper() {
        let app = App::new();
        app.insert(0, BlockKind::Paragraph, "Hello").unwrap();
        let (bytes, report) = export(&app, Fonts::bundled(), &Options::default()).unwrap();
        assert!(bytes.starts_with(b"%PDF-"));
        assert_eq!(report.pages, 1);
        assert_eq!(report.page, PageGeometry::a4());
        assert_eq!(report.substitutions, vec![]);
        assert_eq!(report.missing_glyphs, 0);
        assert_eq!(report.summary(), "1 page, A4.");
    }

    #[test]
    fn a_substitution_and_a_missing_glyph_are_both_in_the_summary() {
        let app = App::new();
        app.insert(0, BlockKind::Paragraph, "Arial and 漢字")
            .unwrap();
        let arial = CharStyle {
            font_family: Some("Arial".into()),
            ..CharStyle::default()
        };
        app.set_char_style(
            Caret {
                block: 0,
                offset: 0,
            },
            Caret {
                block: 0,
                offset: 5,
            },
            &arial,
        )
        .unwrap();
        let options = Options {
            paper: PageGeometry::paper("a5"),
            ..Options::default()
        };
        let (_, report) = export(&app, Fonts::bundled(), &options).unwrap();
        assert_eq!(report.missing_glyphs, 2);
        assert_eq!(
            report.summary(),
            "1 page, A5. \u{201c}Arial\u{201d} set in Liberation Sans (same metrics). \
             2 characters had no glyph in any font."
        );
    }

    #[test]
    fn a_character_a_fallback_face_has_is_not_missing() {
        let app = App::new();
        app.insert(0, BlockKind::Paragraph, "Mercury ☿ rising")
            .unwrap();
        let (bytes, report) = export(&app, Fonts::bundled(), &Options::default()).unwrap();
        assert_eq!(report.missing_glyphs, 0);
        let fonts = hayro_syntax::Pdf::new(bytes).unwrap().pages()[0]
            .resources()
            .fonts
            .len();
        assert_eq!(fonts, 2, "the run's face and the one ☿ is drawn from");
    }

    #[test]
    fn the_families_a_document_names_are_listed_once_in_order() {
        let app = App::new();
        app.insert(0, BlockKind::Paragraph, "one two three four")
            .unwrap();
        let family = |name: &str| CharStyle {
            font_family: Some(name.into()),
            ..CharStyle::default()
        };
        let at = |offset| Caret { block: 0, offset };
        app.set_char_style(at(0), at(3), &family("Georgia"))
            .unwrap();
        app.set_char_style(at(4), at(7), &family("monospace"))
            .unwrap();
        app.set_char_style(at(8), at(13), &family("Calibri"))
            .unwrap();
        app.set_char_style(at(14), at(18), &family("Georgia"))
            .unwrap();
        assert_eq!(families(&app), vec!["Georgia", "Calibri"]);
    }

    /// A family no run names but a style does is still looked for, so a document in Calibri by
    /// its default style is set in an installed Carlito.
    #[test]
    fn the_families_a_documents_styles_name_are_listed_too() {
        let app = App::new();
        app.open_bytes(
            "a.fodt",
            br#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:mimetype="application/vnd.oasis.opendocument.text">
            <office:font-face-decls><style:font-face style:name="Calibri" svg:font-family="Calibri"/><style:font-face style:name="Cambria" svg:font-family="Cambria"/></office:font-face-decls>
            <office:styles><style:default-style style:family="paragraph"><style:text-properties style:font-name="Calibri"/></style:default-style>
            <style:style style:name="H" style:family="paragraph"><style:text-properties style:font-name="Cambria"/></style:style></office:styles>
            <office:body><office:text><text:p>one</text:p><text:p text:style-name="H">two</text:p></office:text></office:body></office:document>"#,
        )
        .unwrap();
        assert_eq!(families(&app), vec!["Calibri", "Cambria"]);
    }

    fn paragraph(text: &str) -> App {
        let app = App::new();
        app.set_text(0, text).unwrap();
        app
    }

    #[test]
    fn the_characters_a_document_uses_are_its_texts_and_its_labels() {
        let app = paragraph("b a\tb\u{a0}\n");
        app.insert(1, BlockKind::bullet(1), "c").unwrap();
        assert_eq!(characters(&app), ['a', 'b', 'c', '•']);
    }

    /// A machine is asked for its fonts only for a family or a character the bundled ones lack,
    /// and gives only what was missing.
    #[cfg(feature = "system-fonts")]
    #[test]
    fn a_machines_fonts_are_added_where_the_document_needs_them() {
        use fonts::made;
        fn installed() -> fontdb::Database {
            made::installed(
                "machine",
                &[
                    made::font("Carlito", 'C'),
                    made::font("DejaVu Sans", '\u{E00D}'),
                    made::font("Noto Sans", '\u{E00E}'),
                ],
            )
        }
        let added = |app: &App, machine| {
            let fonts = fonts_from(app, &characters(app), machine);
            let names = fonts
                .faces()
                .iter()
                .skip(12)
                .map(|face| face.family.clone());
            names.collect::<Vec<_>>()
        };
        let plain = paragraph("plain");
        assert_eq!(
            added(&plain, || panic!("nothing is missing")),
            Vec::<String>::new()
        );
        assert_eq!(added(&paragraph("a\u{E00E}"), installed), ["Noto Sans"]);
        let at = |offset| Caret { block: 0, offset };
        let calibri = CharStyle {
            font_family: Some("Calibri".into()),
            ..CharStyle::default()
        };
        plain.set_char_style(at(0), at(5), &calibri).unwrap();
        assert_eq!(added(&plain, installed), ["Carlito"]);
        assert!(fonts_for(&plain).has('a'), "whatever this machine has");
    }

    /// What the PDF says about the document, by what it was asked to say.
    #[test]
    fn a_pdf_says_of_its_document_what_it_is_asked_to() {
        let app = App::new();
        app.open_bytes(
            "a.fodt",
            br#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/" office:mimetype="application/vnd.oasis.opendocument.text">
            <office:meta><dc:title>A title</dc:title><meta:initial-creator>Somebody</meta:initial-creator><meta:keyword>one</meta:keyword><meta:keyword>two</meta:keyword><meta:creation-date>2024-05-06T07:08:09</meta:creation-date></office:meta>
            <office:body><office:text><text:p>text</text:p></office:text></office:body></office:document>"#,
        )
        .unwrap();
        let says = |properties: Properties| {
            let options = Options {
                properties,
                title: Some("The file's name".into()),
                ..Options::default()
            };
            let (bytes, _) = export(&app, Fonts::bundled(), &options).unwrap();
            let pdf = String::from_utf8_lossy(&bytes).into_owned();
            [
                "A title",
                "The file's name",
                "Somebody",
                "two",
                "2024-05-06",
            ]
            .map(|said| pdf.contains(said))
        };
        assert_eq!(says(Properties::All), [true, false, true, true, true]);
        assert_eq!(
            says(Properties::Anonymous),
            [true, false, false, true, false]
        );
        assert_eq!(says(Properties::Without), [false; 5]);
        let labels: Vec<&str> = Properties::CHOICES.map(Properties::label).to_vec();
        assert_eq!(
            labels,
            [
                "Every property: title, author, date and the rest",
                "Anonymous: no author, and a fixed date",
                "No properties, and a fixed date"
            ]
        );
    }

    /// A table of contents gets the pages its headings are on, and is told when they are right.
    #[test]
    fn contents_are_brought_up_to_date_once() {
        let app = paragraph("no contents");
        let update = |app: &App| update_contents(app, Fonts::bundled(), &Options::default());
        assert_eq!(update(&app), Ok(false));
        app.insert_contents(0, 1, "Contents").unwrap();
        for at in 0..60 {
            let kind = match at {
                59 => BlockKind::Heading { level: 1 },
                _ => BlockKind::Paragraph,
            };
            let end = app.block_count();
            app.insert(end, kind, "Far down").unwrap();
        }
        assert_eq!(update(&app), Ok(true));
        let shown = app.get_viewport(0..app.block_count());
        assert!(shown.iter().any(|view| view.text == "Far down\t2"));
        assert_eq!(update(&app), Ok(false));
    }

    #[test]
    fn a_page_is_where_its_text_begins_and_ends() {
        let app = paragraph("one");
        app.insert(1, BlockKind::Paragraph, "four").unwrap();
        let at = |block, offset| Some(Caret { block, offset });
        assert_eq!(
            pages(&app, Fonts::bundled(), &Options::default()),
            [(at(0, 0), at(1, 4))]
        );
    }

    /// A link to a bookmark goes to the line it is on, each place looked up once.
    #[test]
    fn an_anchor_is_the_page_and_the_line_of_its_bookmark() {
        let app = paragraph("to the end, to nowhere and to the web and p1");
        for at in 1..=60 {
            app.insert(at, BlockKind::Paragraph, "a line").unwrap();
        }
        app.set_bookmark("end", Some(60)).unwrap();
        let at = |offset| Caret { block: 0, offset };
        for (from, to, href) in [
            (3, 6, "#end"),
            (12, 14, "#nowhere"),
            (27, 29, "https://example.invalid/"),
            // A file beside this one, not the first paragraph.
            (42, 44, "p1"),
        ] {
            app.set_link(at(from), at(to), Some(href)).unwrap();
        }
        let (doc, _) = typeset(&app, Fonts::bundled(), &Options::default());
        let line = doc.pages[1]
            .lines
            .iter()
            .find(|line| line.block == 60)
            .unwrap();
        assert!(line.top > 100.0, "not the first of its page: {}", line.top);
        assert_eq!(
            anchors(&app, &doc),
            std::collections::HashMap::from([("#end".to_owned(), (1, line.top))])
        );
    }

    #[test]
    fn a_page_of_no_iso_size_is_given_in_millimetres() {
        let report = Report {
            pages: 3,
            page: PageGeometry {
                width: 215.9,
                height: 279.4,
                ..PageGeometry::a4()
            },
            substitutions: vec![Substitution {
                asked: "Fancy".into(),
                used: "Liberation Serif".into(),
                compatible: false,
            }],
            missing_glyphs: 1,
        };
        assert_eq!(
            report.summary(),
            "3 pages, 215.9 × 279.4 mm. \u{201c}Fancy\u{201d} set in Liberation Serif. \
             1 character had no glyph in any font."
        );
    }
}
