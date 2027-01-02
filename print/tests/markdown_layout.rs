// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What LibreOffice makes of a Markdown file saved as ODT: pictures, table columns and list
//! indents are where grind's own pages have them. The model can be right and the file still leave
//! out what LibreOffice needs to draw it, which no reading back finds.
//!
//! Both sides are PDFs read by one reader, and compared by where a word starts and where a picture
//! lies, never by pixels. Every line is short: where a paragraph breaks is another question.
//! Needs a `soffice` with Writer on `PATH` and skips with a notice without one.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use grind_print::{Fonts, Options};
use grind_text::{App, Form, commonmark};
use hayro::hayro_interpret::font::GlyphRun;
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, interpret_page, util::TransformExt,
};
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::{BezPath, Point, Rect};

/// What a page shows, in points from its top left corner.
#[derive(Default)]
struct Shown {
    /// Every glyph that says what it is, in the order drawn.
    glyphs: Vec<(char, Point)>,
    pictures: Vec<Rect>,
}

impl Shown {
    /// Where `word` starts.
    fn word(&self, word: &str) -> Option<Point> {
        let text: Vec<char> = self.glyphs.iter().map(|(c, _)| *c).collect();
        let word: Vec<char> = word.chars().collect();
        let at = text.windows(word.len()).position(|w| w == word)?;
        Some(self.glyphs[at].1)
    }
}

impl<'a> Device<'a> for Shown {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for glyph in run.glyphs() {
            let at = props.transform * glyph.transform() * Point::ORIGIN;
            match glyph.as_unicode() {
                Some(BfString::Char(c)) => self.glyphs.push((c, at)),
                Some(BfString::String(text)) => {
                    self.glyphs.extend(text.chars().map(|c| (c, at)));
                }
                None => {}
            }
        }
    }
    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        let pixels = Rect::new(0.0, 0.0, image.width().into(), image.height().into());
        self.pictures
            .push(props.transform.transform_rect_bbox(pixels));
    }
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// Every page of a PDF.
fn read(pdf: Vec<u8>) -> Vec<Shown> {
    let pdf = Pdf::new(pdf).unwrap();
    pdf.pages()
        .iter()
        .map(|page| {
            let (width, height) = page.render_dimensions();
            let mut context = Context::new(
                page.initial_transform(true).to_kurbo(),
                Rect::new(0.0, 0.0, f64::from(width), f64::from(height)),
                &InterpreterCache::new(),
                page.xref(),
                InterpreterSettings::default(),
            );
            let mut shown = Shown::default();
            interpret_page(page, &mut context, &mut shown);
            shown
        })
        .collect()
}

/// A picture of one colour, `width` × `height` pixels.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut picture = tiny_skia::Pixmap::new(width, height).unwrap();
    picture.fill(tiny_skia::Color::from_rgba8(200, 80, 40, 255));
    picture.encode_png().unwrap()
}

/// A Markdown document, and the words to look for in it, each in it once.
struct Case {
    name: &'static str,
    markdown: &'static str,
    words: &'static [&'static str],
}

const CASES: &[Case] = &[
    Case {
        name: "gallery",
        markdown: "Before\n\n| Left | Right |\n| --- | --- |\n| ![](wide.png) | ![](wide.png) |\n| ![](small.png) | ![](small.png) |\n\nAfter\n",
        words: &["Before", "Left", "Right", "After"],
    },
    Case {
        name: "table",
        markdown: "| Alpha | Beta | Gamma |\n| --- | --- | --- |\n| one | two | three |\n| four<br>five | six | |\n\nAfter\n",
        words: &[
            "Alpha", "Beta", "Gamma", "one", "two", "three", "four", "five", "six", "After",
        ],
    },
    Case {
        name: "lists",
        markdown: "- alpha\n  - beta\n    - gamma\n- delta\n\n  epsilon\n\n1. ruby\n   1. opal\n\n   topaz\n2. pearl\n\nAfter\n",
        words: &[
            "alpha", "beta", "gamma", "delta", "epsilon", "ruby", "opal", "topaz", "pearl", "After",
        ],
    },
    Case {
        name: "pictures",
        markdown: "Before\n\n![](small.png)\n\nBetween ![](small.png) words\n\n![](wide.png)\n\nAfter\n",
        words: &["Before", "Between", "words", "After"],
    },
    Case {
        name: "code",
        markdown: "# Title\n\nBefore\n\n```\nlet\n\n    indented\n```\n\n## Second\n\nAfter\n",
        words: &["Title", "Before", "let", "indented", "Second", "After"],
    },
];

/// How far apart the two may put a thing across the page, and how much they may differ in a
/// picture's size, in points.
const ACROSS: f64 = 1.5;
/// How much further one may go down from a thing to the next. grind leaves room between two
/// paragraphs and around a cell's where the file states none, and LibreOffice does not.
const DOWN: f64 = 12.5;
/// What grind leaves around a cell's text in a table that states no padding.
const CELL: f64 = 4.0;

fn have_writer(dir: &std::path::Path) -> bool {
    Command::new("soffice")
        .arg("--version")
        .current_dir(dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[test]
fn libreoffice_lays_a_markdown_document_out_as_grind_does() {
    let dir = std::env::temp_dir().join(format!("markdown-layout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    if !have_writer(&dir) {
        eprintln!("skipping the Markdown layout comparison: no soffice on PATH");
        return;
    }
    let resolve = |name: &str| match name {
        "wide.png" => Some(png(1600, 800)),
        "small.png" => Some(png(120, 60)),
        _ => None,
    };
    let mut files: Vec<PathBuf> = Vec::new();
    let mut ours = Vec::new();
    for case in CASES {
        let doc = commonmark::document(case.markdown, &resolve);
        let odt = grind_text::write_bytes(&doc, Form::Package).unwrap();
        let app = App::new();
        app.open_bytes("case.odt", &odt).unwrap();
        let (pdf, _) = grind_print::export(&app, Fonts::bundled(), &Options::default()).unwrap();
        ours.push(read(pdf));
        let path = dir.join(format!("{}.odt", case.name));
        std::fs::write(&path, odt).unwrap();
        files.push(path);
    }
    let status = Command::new("soffice")
        .arg("--headless")
        .arg(format!(
            "-env:UserInstallation=file://{}",
            dir.join("profile").display()
        ))
        .args(["--convert-to", "pdf:writer_pdf_Export", "--outdir"])
        .arg(dir.join("out"))
        .args(&files)
        .status()
        .unwrap();
    assert!(status.success(), "soffice exited with {status}");
    let mut wrong = Vec::new();
    for (case, ours) in CASES.iter().zip(&ours) {
        let theirs = read(std::fs::read(dir.join(format!("out/{}.pdf", case.name))).unwrap());
        assert_eq!(
            (ours.len(), theirs.len()),
            (1, 1),
            "{}: one page",
            case.name
        );
        wrong.extend(
            apart(case, &ours[0], &theirs[0])
                .into_iter()
                .map(|why| format!("{}: {why}", case.name)),
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Where LibreOffice's page is not grind's, said.
fn apart(case: &Case, ours: &Shown, theirs: &Shown) -> Vec<String> {
    let mut wrong = Vec::new();
    // Each thing's place on both: a word's start, and a picture's corner on its line.
    let mut things: Vec<(String, Point, Point)> = Vec::new();
    for word in case.words {
        match (ours.word(word), theirs.word(word)) {
            (Some(a), Some(b)) => things.push((format!("{word:?}"), a, b)),
            found => wrong.push(format!("{word:?} is missing: {found:?}")),
        }
    }
    if ours.pictures.len() != theirs.pictures.len() {
        let (a, b) = (ours.pictures.len(), theirs.pictures.len());
        wrong.push(format!("{a} pictures in grind, {b} in LibreOffice"));
    }
    for (n, (a, b)) in ours.pictures.iter().zip(&theirs.pictures).enumerate() {
        let name = format!("picture {}", n + 1);
        let (a_size, b_size) = (a.size(), b.size());
        if (a_size.width - b_size.width).abs() > 2.0 * ACROSS
            || (a_size.height - b_size.height).abs() > 2.0 * ACROSS
        {
            wrong.push(format!(
                "{name} is {a_size:?} in grind, {b_size:?} in LibreOffice"
            ));
        }
        things.push((name, Point::new(a.x0, a.y1), Point::new(b.x0, b.y1)));
    }
    for (name, a, b) in &things {
        let inset = a.x - b.x;
        if inset.abs() > ACROSS && (inset - CELL).abs() > ACROSS {
            wrong.push(format!(
                "{name} is at {:.1} in grind, {:.1} in LibreOffice",
                a.x, b.x
            ));
        }
    }
    things.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    for pair in things.windows(2) {
        let [(above, a, b), (below, a2, b2)] = pair else {
            continue;
        };
        let (ours, theirs) = (a2.y - a.y, b2.y - b.y);
        if (ours - theirs).abs() > DOWN {
            wrong.push(format!(
                "{below} is {ours:.1} under {above} in grind, {theirs:.1} in LibreOffice"
            ));
        }
    }
    wrong
}
