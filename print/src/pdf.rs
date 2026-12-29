// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The display list, written as a PDF by krilla (`doc/pdf-export.md` §2). **The only file that
//! knows the PDF library**, so an upgrade of krilla — pre-1.0, pinned exactly — or another backend
//! touches nothing else.
//!
//! krilla subsets each face to the glyphs used, writes the CID font and its `ToUnicode` map (so
//! text copies and searches as text), and refuses to write a file breaking a standard it was asked
//! to meet.

use std::collections::HashMap;

use krilla::Document as Pdf;
use krilla::action::LinkAction;
use krilla::annotation::{LinkAnnotation, Target};
use krilla::color::rgb;
use krilla::destination::XyzDestination;
use krilla::geom::{PathBuilder, Point, Size, Transform};
use krilla::image::Image;
use krilla::num::NormalizedF32;
use krilla::outline::{Outline, OutlineNode};
use krilla::page::PageSettings;
use krilla::paint::{Fill, LinearGradient, SpreadMethod, Stop, Stroke};
use krilla::surface::Surface;
use krilla::tagging::{
    Artifact, ArtifactType, ContentTag, Identifier, ListNumbering, SpanTag, Tag, TagGroup, TagTree,
};
use krilla::text::{Font, GlyphId, KrillaGlyph};

use crate::fonts::{self, FaceId, Fonts};
use crate::ops::{Document, Element, Heading, Mark, Op, Rgb};

/// What each block's content was marked as, page by page: the leaves of the tag tree.
#[derive(Default)]
struct Leaves {
    content: HashMap<usize, Vec<Identifier>>,
    labels: HashMap<usize, Vec<Identifier>>,
}

/// What goes in the PDF's own metadata.
#[derive(Clone, Debug, Default)]
pub struct Metadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Vec<String>,
    pub language: Option<String>,
    pub created: Option<grind_core::Moment>,
    /// Where each `#` link in the document goes: a page, 0-based, and how far down it.
    pub anchors: HashMap<String, (usize, f32)>,
}

/// What clicking a link does: a link inside the document goes to its place; a web or mail
/// address opens; any other scheme is not followed from a PDF.
fn target(href: &str, anchors: &HashMap<String, (usize, f32)>) -> Option<Target> {
    if href.starts_with('#') {
        let (page, y) = anchors.get(href)?;
        return Some(Target::Destination(
            XyzDestination::new(*page, Point::from_xy(0.0, *y)).into(),
        ));
    }
    let scheme = href.split_once(':')?.0.to_ascii_lowercase();
    matches!(scheme.as_str(), "http" | "https" | "mailto")
        .then(|| Target::Action(LinkAction::new(href.to_owned()).into()))
}

/// Write `doc` as a PDF, with its glyphs taken from `fonts` — the same database the document
/// was typeset in, since a [`crate::fonts::FaceId`] means nothing in any other.
pub fn write(doc: &Document, fonts: &Fonts, metadata: &Metadata) -> Result<Vec<u8>, String> {
    // PDF/A-2b, which krilla checks as it writes: a file it cannot vouch for is refused rather
    // than written (`doc/pdf-export.md`).
    let configuration = krilla::configure::ConfigurationBuilder::new()
        .with_archival_validator(krilla::configure::Archival::A2_B)
        .finish()
        .map_err(|error| format!("{error:?}"))?;
    let mut pdf = Pdf::new_with(krilla::SerializeSettings {
        configuration,
        ..krilla::SerializeSettings::default()
    });
    let mut faces: HashMap<FaceId, Font> = HashMap::new();
    let mut leaves = Leaves::default();
    for page in &doc.pages {
        let settings = PageSettings::from_wh(page.width, page.height)
            .ok_or_else(|| format!("a page cannot be {} × {} pt", page.width, page.height))?;
        let mut sheet = pdf.start_page_with(settings);
        let mut surface = sheet.surface();
        for op in &page.ops {
            let tag = match op {
                Op::Text { mark, .. } | Op::Image { mark, .. } => *mark,
                Op::Rect { .. } | Op::Shade { .. } | Op::Line { .. } => Mark::Decoration,
                Op::Link { .. } => continue,
                Op::Clip {
                    x,
                    y,
                    width,
                    height,
                } => {
                    let mut path = PathBuilder::new();
                    if let Some(rect) = krilla::geom::Rect::from_xywh(*x, *y, *width, *height) {
                        path.push_rect(rect);
                    }
                    match path.finish() {
                        Some(path) => {
                            surface.push_clip_path(&path, &krilla::paint::FillRule::NonZero);
                        }
                        // Something to restore, for a box of no size.
                        None => surface.push_transform(&Transform::default()),
                    }
                    continue;
                }
                Op::Turn { degrees, about } => {
                    let (x, y) = *about;
                    surface.push_transform(&Transform::from_rotate_at(-degrees, x, y));
                    continue;
                }
                Op::Restore => {
                    surface.pop();
                    continue;
                }
            };
            let id = surface.start_tagged(match tag {
                Mark::Decoration => ContentTag::Artifact(Artifact::new(ArtifactType::Layout, None)),
                _ if matches!(op, Op::Image { .. }) => ContentTag::Other,
                _ => ContentTag::Span(SpanTag::empty()),
            });
            draw(&mut surface, op, fonts, &mut faces);
            surface.end_tagged();
            match tag {
                Mark::Content(block) => leaves.content.entry(block).or_default().push(id),
                Mark::Label(block) => leaves.labels.entry(block).or_default().push(id),
                Mark::Decoration => {}
            }
        }
        surface.finish();
        for op in &page.ops {
            if let Op::Link {
                x,
                y,
                width,
                height,
                href,
            } = op
                && let Some(target) = target(href, &metadata.anchors)
                && let Some(rect) = krilla::geom::Rect::from_xywh(*x, *y, *width, *height)
            {
                sheet.add_annotation(LinkAnnotation::new(rect, target).into());
            }
        }
        sheet.finish();
    }
    pdf.set_outline(outline(&doc.outline));
    pdf.set_tag_tree(tags(&doc.structure, &leaves));
    let mut meta = krilla::metadata::Metadata::new().producer("grind".to_owned());
    if let Some(title) = &metadata.title {
        meta = meta.title(title.clone());
    }
    if let Some(author) = &metadata.author {
        meta = meta.authors(vec![author.clone()]);
    }
    if let Some(subject) = &metadata.subject {
        meta = meta.description(subject.clone());
    }
    if !metadata.keywords.is_empty() {
        meta = meta.keywords(metadata.keywords.clone());
    }
    if let Some(language) = &metadata.language {
        meta = meta.language(language.clone());
    }
    // PDF/A wants a date, and the same document always writes the same bytes: one that states
    // none is dated as an anonymous one is.
    let at = metadata
        .created
        .unwrap_or_else(|| grind_core::Moment::fixed(|name| std::env::var_os(name)));
    meta = meta.creation_date(
        krilla::metadata::DateTime::new(at.year)
            .month(at.month)
            .day(at.day)
            .hour(at.hour)
            .minute(at.minute)
            .second(at.second),
    );
    pdf.set_metadata(meta);
    pdf.finish().map_err(|error| format!("{error:?}"))
}

fn paint(color: Rgb) -> krilla::paint::Paint {
    rgb::Color::new(color.0, color.1, color.2).into()
}

/// Each glyph of `run` as the box of a missing character ([`crate::metrics::MissingBox`]).
fn missing(
    surface: &mut Surface<'_>,
    run: &[crate::metrics::Glyph],
    x: f32,
    y: f32,
    size: f32,
    color: Rgb,
) {
    let mut pen = x;
    let mut path = PathBuilder::new();
    let mut outline = 0.0;
    for glyph in run {
        let shape = glyph.missing_box(pen, y, size);
        if let Some(rect) =
            krilla::geom::Rect::from_xywh(shape.left, shape.top, shape.width, shape.height)
        {
            path.push_rect(rect);
        }
        outline = shape.outline;
        pen += glyph.x_advance;
    }
    if let Some(path) = path.finish() {
        surface.set_fill(None);
        surface.set_stroke(Some(Stroke {
            paint: paint(color),
            width: outline,
            ..Stroke::default()
        }));
        surface.draw_path(&path);
        surface.set_stroke(None);
        // The run's text after the box is filled again.
        surface.set_fill(Some(Fill {
            paint: paint(color),
            ..Fill::default()
        }));
    }
}

fn draw(surface: &mut Surface<'_>, op: &Op, fonts: &Fonts, faces: &mut HashMap<FaceId, Font>) {
    match op {
        // Nothing to draw: a PDF annotates it. The others are the page's own to nest.
        Op::Link { .. } | Op::Clip { .. } | Op::Turn { .. } | Op::Restore => {}
        Op::Text {
            x,
            y,
            face,
            size,
            glyphs,
            text,
            color,
            ..
        } => {
            surface.set_fill(Some(Fill {
                paint: paint(*color),
                ..Fill::default()
            }));
            // One run per face and size: a glyph drawn from a fallback face, or a small
            // capital, is its own.
            // `.notdef` (glyph 0), a character no face has, is its own run too: PDF/A forbids
            // showing it, so it is drawn as the box a viewer would show.
            let mut pen = *x;
            for run in glyphs
                .chunk_by(|a, b| a.face == b.face && a.size == b.size && (a.id == 0) == (b.id == 0))
            {
                let advance: f32 = run.iter().map(|glyph| glyph.x_advance).sum();
                let id = run[0].face.unwrap_or(*face);
                let size = run[0].size.unwrap_or(*size);
                if run[0].id == 0 {
                    missing(surface, run, pen, *y, size, *color);
                    pen += advance;
                    continue;
                }
                // krilla takes advances in ems and scales them by the size itself.
                let em = size.max(f32::MIN_POSITIVE);
                if let Some(font) = font(fonts, id, faces) {
                    let run: Vec<KrillaGlyph> = run
                        .iter()
                        .map(|glyph| {
                            KrillaGlyph::new(
                                GlyphId::new(glyph.id),
                                glyph.x_advance / em,
                                glyph.x_offset / em,
                                glyph.y_offset / em,
                                0.0,
                                glyph.text.clone(),
                                None,
                            )
                        })
                        .collect();
                    surface.draw_glyphs(Point::from_xy(pen, *y), &run, font, text, size, false);
                }
                pen += advance;
            }
        }
        Op::Rect {
            x,
            y,
            width,
            height,
            color,
        } => {
            let mut path = PathBuilder::new();
            if let Some(rect) = krilla::geom::Rect::from_xywh(*x, *y, *width, *height) {
                path.push_rect(rect);
            }
            if let Some(path) = path.finish() {
                surface.set_stroke(None);
                surface.set_fill(Some(Fill {
                    paint: paint(*color),
                    ..Fill::default()
                }));
                surface.draw_path(&path);
            }
        }
        Op::Shade {
            x,
            y,
            width,
            height,
            left,
            right,
        } => {
            let mut path = PathBuilder::new();
            if let Some(rect) = krilla::geom::Rect::from_xywh(*x, *y, *width, *height) {
                path.push_rect(rect);
            }
            if let Some(path) = path.finish() {
                let stop = |offset, color: &Rgb| Stop {
                    offset,
                    color: rgb::Color::new(color.0, color.1, color.2).into(),
                    opacity: NormalizedF32::ONE,
                };
                let across = LinearGradient {
                    x1: *x,
                    y1: *y,
                    x2: x + width,
                    y2: *y,
                    transform: Transform::default(),
                    spread_method: SpreadMethod::Pad,
                    stops: vec![
                        stop(NormalizedF32::ZERO, left),
                        stop(NormalizedF32::ONE, right),
                    ],
                    anti_alias: false,
                };
                surface.set_stroke(None);
                surface.set_fill(Some(Fill {
                    paint: across.into(),
                    ..Fill::default()
                }));
                surface.draw_path(&path);
            }
        }
        Op::Line {
            from,
            to,
            width,
            color,
        } => {
            let mut path = PathBuilder::new();
            path.move_to(from.0, from.1);
            path.line_to(to.0, to.1);
            if let Some(path) = path.finish() {
                surface.set_fill(None);
                surface.set_stroke(Some(Stroke {
                    paint: paint(*color),
                    width: *width,
                    ..Stroke::default()
                }));
                surface.draw_path(&path);
                surface.set_stroke(None);
            }
        }
        Op::Image {
            x,
            y,
            width,
            height,
            mime,
            data,
            crop,
            ..
        } => {
            if *crop != [0.0; 4] {
                // Clipped to its box, the whole picture so much bigger and so far up and left
                // that what is left of it fills the box.
                let [top, right, bottom, left] = *crop;
                let w = *width / (1.0 - left - right).max(0.01);
                let h = *height / (1.0 - top - bottom).max(0.01);
                let mut path = PathBuilder::new();
                let Some(rect) = krilla::geom::Rect::from_xywh(*x, *y, *width, *height) else {
                    return;
                };
                path.push_rect(rect);
                let Some(path) = path.finish() else {
                    return;
                };
                surface.push_clip_path(&path, &krilla::paint::FillRule::NonZero);
                let whole = Op::Image {
                    x: x - left * w,
                    y: y - top * h,
                    width: w,
                    height: h,
                    mime: mime.clone(),
                    data: data.clone(),
                    crop: [0.0; 4],
                    mark: Mark::Decoration,
                    at: None,
                };
                draw(surface, &whole, fonts, faces);
                surface.pop();
                return;
            }
            if crate::metafile::is_metafile(mime)
                && let Some(metafile) = crate::metafile::read(data, fonts)
            {
                // Its layers in order, each scaled into the box.
                let (sx, sy) = (
                    *width / metafile.width as f32,
                    *height / metafile.height as f32,
                );
                let pieces = metafile.layers.into_iter().map(|layer| match layer {
                    crate::metafile::Layer::Bitmap(bitmap) => Op::Image {
                        x: x + bitmap.x as f32 * sx,
                        y: y + bitmap.y as f32 * sy,
                        width: bitmap.width as f32 * sx,
                        height: bitmap.height as f32 * sy,
                        mime: bitmap.mime.to_owned(),
                        data: std::sync::Arc::new(bitmap.data),
                        crop: [0.0; 4],
                        mark: Mark::Decoration,
                        at: None,
                    },
                    crate::metafile::Layer::Svg(svg) => Op::Image {
                        x: *x,
                        y: *y,
                        width: *width,
                        height: *height,
                        mime: "image/svg+xml".to_owned(),
                        data: std::sync::Arc::new(svg),
                        crop: [0.0; 4],
                        mark: Mark::Decoration,
                        at: None,
                    },
                });
                for piece in pieces {
                    draw(surface, &piece, fonts, faces);
                }
                return;
            }
            if mime == "image/svg+xml" {
                use krilla_svg::{SurfaceExt, SvgSettings};
                if let (Some(tree), Some(size)) = (
                    crate::svg::tree(data, fonts),
                    Size::from_wh(*width, *height),
                ) {
                    surface.push_transform(&Transform::from_translate(*x, *y));
                    surface.draw_svg(&tree, size, SvgSettings::default());
                    surface.pop();
                }
                return;
            }
            let data: krilla::Data = data.clone().into();
            let image = match mime.as_str() {
                "image/png" => Image::from_png(data, false),
                "image/jpeg" | "image/jpg" => Image::from_jpeg(data, false),
                "image/gif" => Image::from_gif(data, false),
                "image/webp" => Image::from_webp(data, false),
                _ => Err(String::new()),
            };
            let Some(size) = Size::from_wh(*width, *height) else {
                return;
            };
            if let Ok(image) = image {
                surface.push_transform(&Transform::from_translate(*x, *y));
                surface.draw_image(image, size);
                surface.pop();
                return;
            }
            // A picture nothing here reads is its box, as the screen draws it
            // (`raster::placeholder`): paper says a picture is missing rather than nothing.
            draw(
                surface,
                &Op::Rect {
                    x: *x,
                    y: *y,
                    width: *width,
                    height: *height,
                    color: crate::raster::PLACEHOLDER,
                },
                fonts,
                faces,
            );
        }
    }
}

/// The krilla font for a face, made once per face per document.
fn font(fonts: &Fonts, id: FaceId, faces: &mut HashMap<FaceId, Font>) -> Option<Font> {
    if let Some(font) = faces.get(&id) {
        return Some(font.clone());
    }
    let face = fonts.face(id);
    let data: krilla::Data = match &face.data {
        fonts::Data::Static(bytes) => (*bytes).into(),
        fonts::Data::Shared(bytes) => bytes.clone().into(),
    };
    let font = Font::new(data, face.index)?;
    faces.insert(id, font.clone());
    Some(font)
}

/// The document's structure as a tag tree, in reading order: a heading, a paragraph and a
/// figure each a group of their own content; a run of list items one list, an item deeper than
/// the one before it a list inside that item; a run of cells of one table one table, by row.
fn tags(structure: &[Element], leaves: &Leaves) -> TagTree {
    let mut tree = TagTree::new();
    let mut at = 0;
    while at < structure.len() {
        match &structure[at] {
            Element::ListItem {
                depth, numbered, ..
            } => {
                // Numbers beside bullets are another list.
                let end = run(structure, at, |e| {
                    matches!(e, Element::ListItem { depth: d, numbered: n, .. }
                        if d > depth || n == numbered)
                });
                tree.push(list(&structure[at..end], leaves));
                at = end;
            }
            Element::Cell { table, .. } => {
                let end = run(
                    structure,
                    at,
                    |e| matches!(e, Element::Cell { table: t, .. } if t == table),
                );
                tree.push(grid(&structure[at..end], leaves));
                at = end;
            }
            element => {
                let block = element.block();
                let mut group = match element {
                    Element::Heading { level, title, .. } => TagGroup::new(Tag::Hn(
                        std::num::NonZeroU16::new((*level).clamp(1, 6) as u16).expect("1 to 6"),
                        Some(title.clone()),
                    )),
                    Element::Figure { alt, .. } => TagGroup::new(Tag::Figure(alt.clone())),
                    _ => TagGroup::new(Tag::P),
                };
                fill(&mut group, leaves.content.get(&block));
                tree.push(group);
                at += 1;
            }
        }
    }
    tree
}

/// One past the last of the elements from `from` that `keep` accepts.
fn run(structure: &[Element], from: usize, keep: impl Fn(&Element) -> bool) -> usize {
    from + structure[from..].iter().take_while(|e| keep(e)).count()
}

fn fill(group: &mut TagGroup, ids: Option<&Vec<Identifier>>) {
    for id in ids.into_iter().flatten() {
        group.push(*id);
    }
}

/// A run of list items as `L`, each `LI` its label and its body, and a deeper run nested in the
/// body of the item before it.
fn list(items: &[Element], leaves: &Leaves) -> TagGroup {
    let depth_of = |e: &Element| match e {
        Element::ListItem { depth, .. } => *depth,
        _ => 1,
    };
    let base = items.iter().map(depth_of).min().unwrap_or(1);
    let numbered = items
        .iter()
        .any(|e| matches!(e, Element::ListItem { depth, numbered: true, .. } if *depth == base));
    let mut out = TagGroup::new(Tag::L(if numbered {
        ListNumbering::Decimal
    } else {
        ListNumbering::Disc
    }));
    let mut at = 0;
    while at < items.len() {
        let block = items[at].block();
        let mut label = TagGroup::new(Tag::Lbl);
        fill(&mut label, leaves.labels.get(&block));
        let mut body = TagGroup::new(Tag::LBody);
        fill(&mut body, leaves.content.get(&block));
        at += 1;
        let deeper = at
            + items[at..]
                .iter()
                .take_while(|e| depth_of(e) > base)
                .count();
        if deeper > at {
            body.push(list(&items[at..deeper], leaves));
            at = deeper;
        }
        let mut item = TagGroup::new(Tag::LI);
        item.push(label);
        item.push(body);
        out.push(item);
    }
    out
}

/// A run of one table's cells as `Table`, a `TR` per row, a `TD` per cell holding the label and
/// content of every block in it.
fn grid(cells: &[Element], leaves: &Leaves) -> TagGroup {
    use std::collections::BTreeMap;
    // Row, then column, then the cell's blocks in order — sorted by construction.
    let mut rows: BTreeMap<u32, BTreeMap<u32, Vec<usize>>> = BTreeMap::new();
    for cell in cells {
        if let Element::Cell {
            block, row, column, ..
        } = cell
        {
            rows.entry(*row)
                .or_default()
                .entry(*column)
                .or_default()
                .push(*block);
        }
    }
    let mut table = TagGroup::new(Tag::Table);
    for cells in rows.values() {
        let mut tr = TagGroup::new(Tag::TR);
        for blocks in cells.values() {
            let mut td = TagGroup::new(Tag::TD);
            for block in blocks {
                fill(&mut td, leaves.labels.get(block));
                fill(&mut td, leaves.content.get(block));
            }
            tr.push(td);
        }
        table.push(tr);
    }
    table
}

/// The headings as a tree: each one a child of the nearest shallower heading before it.
fn outline(headings: &[Heading]) -> Outline {
    fn node(heading: &Heading) -> OutlineNode {
        OutlineNode::new(
            heading.title.clone(),
            XyzDestination::new(heading.page, Point::from_xy(0.0, heading.y)),
        )
    }
    // Build bottom-up: a stack of open nodes with their levels, closed into their parent when a
    // heading at their level or shallower arrives.
    let mut outline = Outline::new();
    let mut open: Vec<(u32, OutlineNode)> = Vec::new();
    let close = |open: &mut Vec<(u32, OutlineNode)>, outline: &mut Outline| {
        let (_, done) = open.pop().expect("only called with something open");
        match open.last_mut() {
            Some((_, parent)) => parent.push_child(done),
            None => outline.push_child(done),
        }
    };
    for heading in headings {
        while open
            .last()
            .is_some_and(|(level, _)| *level >= heading.level)
        {
            close(&mut open, &mut outline);
        }
        open.push((heading.level, node(heading)));
    }
    while !open.is_empty() {
        close(&mut open, &mut outline);
    }
    outline
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::Typesetter;
    use crate::text::{Options, typeset};
    use grind_text::{App, BlockKind};

    fn sample() -> App {
        let app = App::new();
        app.insert(0, BlockKind::Heading { level: 1 }, "Grind on paper")
            .unwrap();
        app.insert(
            1,
            BlockKind::Paragraph,
            &"Office affine fjord — Ünïcödé. ".repeat(40),
        )
        .unwrap();
        app.insert(2, BlockKind::bullet(1), "an item").unwrap();
        app
    }

    fn pdf(app: &App) -> Vec<u8> {
        let setter = Typesetter::new(Fonts::bundled());
        let doc = typeset(app, &setter, &Options::default());
        write(
            &doc,
            setter.fonts(),
            &Metadata {
                title: Some("Sample".into()),
                ..Metadata::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn it_is_a_pdf_and_the_same_document_writes_the_same_bytes() {
        let app = sample();
        let first = pdf(&app);
        assert!(
            first.starts_with(b"%PDF-"),
            "{:?}",
            &first[..first.len().min(8)]
        );
        assert_eq!(
            first,
            pdf(&app),
            "deterministic, so a test can compare two exports"
        );
    }

    /// Every PDF is PDF/A-2b, and says so; one character no face has does not stop it.
    #[test]
    fn it_is_pdf_a_even_with_a_character_no_face_has() {
        let app = App::new();
        app.set_text(0, "A private-use \u{e3db} and a Lao \u{0ea5}.")
            .unwrap();
        let (bytes, _) = crate::export(&app, Fonts::bundled(), &crate::Options::default()).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            text.contains("<pdfaid:part>2</pdfaid:part>"),
            "no PDF/A claim"
        );
        assert!(text.contains("<pdfaid:conformance>B</pdfaid:conformance>"));
        assert!(
            text.contains("2026-01-01"),
            "dated, though the document states no date"
        );
    }

    /// A link is something to click: a web address opens, a bookmark goes to its page.
    #[test]
    fn a_link_is_an_annotation_and_a_bookmark_a_destination() {
        let app = App::new();
        app.set_text(0, "Intro").unwrap();
        app.set_bookmark("intro", Some(0)).unwrap();
        app.insert(1, BlockKind::Paragraph, "back to the top, or the web")
            .unwrap();
        let at = |offset| grind_text::Caret { block: 1, offset };
        app.set_link(at(0), at(11), Some("#intro")).unwrap();
        app.set_link(at(23), at(27), Some("https://example.invalid/"))
            .unwrap();
        app.insert(2, BlockKind::Paragraph, "and nowhere").unwrap();
        let caret = |offset| grind_text::Caret { block: 2, offset };
        app.set_link(caret(4), caret(11), Some("file:///etc/passwd"))
            .unwrap();
        let (bytes, _) = crate::export(&app, Fonts::bundled(), &crate::Options::default()).unwrap();
        let count = |needle: &[u8]| bytes.windows(needle.len()).filter(|w| w == &needle).count();
        assert_eq!(count(b"/Subtype/Link"), 2, "a file link is not followed");
        assert_eq!(count(b"(https://example.invalid/)"), 1);
        // `/Dest ` with its space: PDF/A's output intent has a `/DestOutputProfile`.
        assert_eq!(count(b"/Dest "), 1);
    }

    /// Each kind of thing drawn, on a page of its own: a PDF renderer's picture of our PDF and our
    /// own raster of the page agree on the mean colour of every square of two points. Every colour
    /// and size here is one krilla does not start from.
    #[test]
    fn a_page_is_drawn_in_the_pdf_as_on_screen() {
        use crate::metrics::Glyph;
        let setter = Typesetter::new(Fonts::bundled());
        let red = Rgb(230, 30, 30);
        let style = |size: &str| grind_core::style::TextStyle {
            font_size: Some(size.into()),
            ..Default::default()
        };
        let text = |text: &str, change: &dyn Fn(&mut [Glyph])| {
            let mut shaped = setter.shape(text, &style("40pt"));
            change(&mut shaped.glyphs);
            Op::Text {
                x: 6.0,
                y: 60.0,
                face: shaped.face,
                size: shaped.size,
                glyphs: shaped.glyphs,
                text: text.into(),
                color: red,
                mark: Mark::Decoration,
            }
        };
        let picture = |mime: &str, data: Vec<u8>, crop| Op::Image {
            x: 10.0,
            y: 20.0,
            width: 80.0,
            height: 60.0,
            mime: mime.into(),
            data: std::sync::Arc::new(data),
            crop,
            mark: Mark::Decoration,
            at: None,
        };
        // Sixteen squares by twelve of forty pixels, each its own colour.
        let mut squares = tiny_skia::Pixmap::new(64, 48).unwrap();
        for (at, pixel) in squares.pixels_mut().iter_mut().enumerate() {
            let (column, row) = ((at % 64 / 16) as u8, (at / 64 / 12) as u8);
            *pixel = tiny_skia::ColorU8::from_rgba(column * 80, row * 80, 120, 255).premultiply();
        }
        let squares = squares.encode_png().unwrap();
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/raster");
        let read = |name: &str| std::fs::read(data.join(name)).unwrap();
        // The left half red, then a green pixel over a quarter of what is left.
        let wmf = crate::metafile::tests::wmf(&[
            (0x02FC, vec![0, 0x00FF, 0x0000, 0]),
            (0x012D, vec![0]),
            (0x02FA, vec![5, 0, 0, 0, 0]),
            (0x012D, vec![1]),
            (0x041B, vec![1000, 500, 0, 0]),
            (0x0F43, {
                let mut words = vec![0x0020, 0x00CC, 0, 1, 1, 0, 0, 500, 250, 250, 600];
                words.extend([40, 0, 1, 0, 1, 0, 1, 24]);
                words.extend([0; 12]);
                words.extend([0xC800, 0]);
                words
            }),
        ]);
        let mut gif = Vec::new();
        let mut pixels = [200, 0, 0, 255, 0, 0, 200, 255];
        let frame = gif::Frame::from_rgba(2, 1, &mut pixels);
        gif::Encoder::new(&mut gif, 2, 1, &[])
            .and_then(|mut encoder| encoder.write_frame(&frame))
            .unwrap();
        let whole = [0.0; 4];
        let scenes = [
            ("text", text("Ab gx\u{301}", &|_| {})),
            (
                "moved glyphs",
                text("ab", &|glyphs| {
                    (glyphs[0].x_offset, glyphs[0].y_offset) = (8.0, 24.0);
                }),
            ),
            (
                "sizes of their own",
                text("abc", &|glyphs| {
                    glyphs[1].size = Some(80.0);
                }),
            ),
            ("a character no face has", text("a\u{E000}b", &|_| {})),
            (
                "a rectangle",
                Op::Rect {
                    x: 20.0,
                    y: 30.0,
                    width: 50.0,
                    height: 20.0,
                    color: red,
                },
            ),
            (
                "a line",
                Op::Line {
                    from: (10.0, 20.0),
                    to: (90.0, 70.0),
                    width: 8.0,
                    color: red,
                },
            ),
            ("a PNG", picture("image/png", squares.clone(), whole)),
            (
                "a PNG cut",
                picture("image/png", squares.clone(), [0.25, 0.25, 0.125, 0.0]),
            ),
            (
                "a PNG with room round it",
                picture("image/png", squares, [-0.25, 0.0, 0.25, -0.5]),
            ),
            (
                "a JPEG",
                picture("image/jpeg", read("four-by-two.jpg"), whole),
            ),
            (
                "a JPG",
                picture("image/jpg", read("four-by-two.jpg"), whole),
            ),
            ("a WebP", picture("image/webp", read("opaque.webp"), whole)),
            ("a GIF", picture("image/gif", gif, whole)),
            ("a metafile", picture("image/x-wmf", wmf, whole)),
            ("no picture", picture("image/png", b"no".to_vec(), whole)),
        ];
        let doc = Document {
            pages: scenes
                .iter()
                .map(|(_, op)| {
                    std::sync::Arc::new(crate::ops::Page {
                        width: 100.0,
                        height: 100.0,
                        ops: vec![op.clone()],
                        lines: vec![],
                        columns: vec![],
                        cells: vec![],
                        start: None,
                        end: None,
                    })
                })
                .collect(),
            ..Document::default()
        };
        let bytes = write(&doc, setter.fonts(), &Metadata::default()).unwrap();
        let pdf = hayro::hayro_syntax::Pdf::new(bytes).unwrap();
        for (number, (name, _)) in scenes.iter().enumerate() {
            let ours = crate::raster::render(&doc.pages[number], setter.fonts(), 4.0);
            let theirs = hayro::render(
                &pdf.pages()[number],
                &hayro::RenderCache::new(),
                &hayro::hayro_interpret::InterpreterSettings::default(),
                &hayro::RenderSettings::default(),
                &hayro::PixmapSettings {
                    x_scale: 4.0,
                    y_scale: 4.0,
                    bg_color: hayro::vello_cpu::color::palette::css::WHITE,
                },
            );
            assert_eq!((ours.width, theirs.width()), (400, 400));
            // The sum of each channel over each square, eight pixels a side.
            let squares = |rgba: &[u8]| {
                let mut sums = vec![[0_u32; 3]; 50 * 50];
                for (at, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
                    let sum = &mut sums[at / 400 / 8 * 50 + at % 400 / 8];
                    for (sum, channel) in sum.iter_mut().zip(pixel) {
                        *sum += u32::from(*channel);
                    }
                }
                sums
            };
            let (ours, theirs) = (squares(&ours.rgba), squares(theirs.data_as_u8_slice()));
            let inked = ours.iter().filter(|sum| **sum != [255 * 64; 3]).count();
            assert!(inked > 20, "{name}: something is drawn");
            // A picture of a few pixels is smoothed by one renderer and not the other, which
            // leaves the middle of each of its pixels nearly alone.
            let pixels = match *name {
                "a JPEG" | "a JPG" | "a WebP" => Some((4, 2)),
                "a GIF" => Some((2, 1)),
                _ => None,
            };
            let middle = |(x, y): (usize, usize)| {
                pixels.is_none_or(|(columns, rows)| {
                    let (width, height) = (80 / columns, 60 / rows);
                    (10..90).contains(&x)
                        && (20..80).contains(&y)
                        && ((x - 10) % width).abs_diff(width / 2) < 2
                        && ((y - 20) % height).abs_diff(height / 2) < 2
                })
            };
            let most = if pixels.is_some() { 80 } else { 40 };
            let mut compared = 0;
            for (at, (a, b)) in ours.iter().zip(&theirs).enumerate() {
                let place = (at % 50 * 2, at / 50 * 2);
                if !middle(place) {
                    continue;
                }
                compared += 1;
                let apart = (0..3).map(|c| a[c].abs_diff(b[c]) / 64).max().unwrap();
                assert!(apart < most, "{name}: {apart} apart at {place:?}");
            }
            assert!(compared >= 2, "{name}: something is compared");
        }
    }

    /// What a reader hears: each group, what is said of it, and the groups in it.
    #[test]
    fn the_structure_is_tagged_group_by_group() {
        use crate::ops::Element;
        fn told(nodes: &[krilla::tagging::Node], out: &mut String, depth: usize) {
            use std::fmt::Write as _;
            for node in nodes {
                let krilla::tagging::Node::Group(group) = node else {
                    continue;
                };
                // `L(Tag { …items: [List(Numbering(Disc))] …` as `L List(Numbering(Disc))`.
                let tag = format!("{:?}", group.tag);
                let (name, rest) = tag.split_once('(').unwrap();
                let (_, items) = rest.split_once("items: [").unwrap();
                let (items, _) = items.split_once("] }").unwrap();
                let _ = writeln!(out, "{:1$}{name} {items}", "", depth);
                told(&group.children, out, depth + 1);
            }
        }
        let item = |depth, numbered| Element::ListItem {
            block: 0,
            depth,
            numbered,
        };
        let cell = |table: &str, row, column| Element::Cell {
            block: 0,
            table: table.into(),
            row,
            column,
        };
        let heading = |level| Element::Heading {
            block: 0,
            level,
            title: format!("Level {level}"),
        };
        let of = |structure: &[Element]| {
            let mut out = String::new();
            told(&tags(structure, &Leaves::default()).children, &mut out, 0);
            out
        };
        let out = of(&[
            heading(1),
            heading(9),
            Element::Paragraph { block: 0 },
            Element::Figure {
                block: 0,
                alt: Some("A cat".into()),
            },
            item(2, false),
            item(3, true),
            item(3, true),
            item(2, false),
            item(2, true),
            item(3, false),
            cell("A", 0, 0),
            cell("A", 0, 0),
            cell("A", 0, 1),
            cell("A", 1, 0),
            cell("B", 0, 0),
        ]);
        let out: Vec<&str> = out.lines().map(str::trim_end).collect();
        assert_eq!(
            out,
            [
                r#"Hn Struct(Title("Level 1")), Struct(HeadingLevel(1))"#,
                r#"Hn Struct(Title("Level 9")), Struct(HeadingLevel(6))"#,
                "P",
                r#"Figure Struct(AltText("A cat"))"#,
                "L List(Numbering(Disc))",
                " LI",
                "  Lbl",
                "  LBody",
                "   L List(Numbering(Decimal))",
                "    LI",
                "     Lbl",
                "     LBody",
                "    LI",
                "     Lbl",
                "     LBody",
                " LI",
                "  Lbl",
                "  LBody",
                "L List(Numbering(Decimal))",
                " LI",
                "  Lbl",
                "  LBody",
                "   L List(Numbering(Disc))",
                "    LI",
                "     Lbl",
                "     LBody",
                "Table",
                " TR",
                "  TD",
                "  TD",
                " TR",
                "  TD",
                "Table",
                " TR",
                "  TD",
            ]
        );
    }

    #[test]
    fn a_heading_is_under_the_shallower_one_before_it() {
        let id = App::new().get_viewport(0..1).get(0).unwrap().id;
        let headings: Vec<Heading> = [(1, "a"), (2, "b"), (3, "c"), (2, "d"), (1, "e"), (3, "f")]
            .map(|(level, title)| Heading {
                level,
                title: title.into(),
                block: id,
                shown: "1".into(),
                page: level as usize,
                y: 10.0,
            })
            .to_vec();
        let told = format!("{:?}", outline(&headings));
        let told = [
            ("OutlineNode { children: ", ""),
            (", text: ", " "),
            (
                ", destination: XyzDestination(XyzDestRepr { page_index: ",
                " ",
            ),
            (", point: Point { x: 0.0, y: 10.0 } }), open: false }", ""),
        ]
        .into_iter()
        .fold(told, |told, (from, to)| told.replace(from, to));
        assert_eq!(
            told,
            r#"Outline { children: [[[[] "c" 3] "b" 2, [] "d" 2] "a" 1, [[] "f" 3] "e" 1] }"#
        );
    }

    #[test]
    fn it_has_the_pages_typeset_at_their_size() {
        let long: Vec<String> = (0..40).map(|_| "word ".repeat(80)).collect();
        let app = App::new();
        for (at, text) in long.iter().enumerate() {
            app.insert(at, BlockKind::Paragraph, text).unwrap();
        }
        let setter = Typesetter::new(Fonts::bundled());
        let doc = typeset(&app, &setter, &Options::default());
        let bytes = write(&doc, setter.fonts(), &Metadata::default()).unwrap();
        let read = hayro_syntax::Pdf::new(bytes).expect("it reads back");
        assert_eq!(read.pages().len(), doc.pages.len());
        for page in read.pages().iter() {
            let (w, h) = page.render_dimensions();
            assert!(
                (w - 595.2756).abs() < 0.01 && (h - 841.8898).abs() < 0.01,
                "{w} × {h}"
            );
        }
    }

    /// A tagged PDF: the structure a screen reader walks, and the reading order. Checked on the
    /// bytes for the structure types, and with poppler's `pdfinfo` where it is installed.
    #[test]
    fn it_is_tagged_with_the_documents_structure() {
        let app = sample();
        app.insert_table(3, 2, 2, Some("T".into())).unwrap();
        let bytes = pdf(&app);
        let has = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
        for tag in [
            &b"/StructTreeRoot"[..],
            b"/H1",
            b"/P",
            b"/L",
            b"/LI",
            b"/Lbl",
            b"/LBody",
            b"/Table",
            b"/TR",
            b"/TD",
        ] {
            assert!(has(tag), "{}", String::from_utf8_lossy(tag));
        }
        let dir = std::env::temp_dir().join(format!("grind-print-tagged-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("tagged.pdf");
        std::fs::write(&file, &bytes).unwrap();
        if let Ok(out) = std::process::Command::new("pdfinfo").arg(&file).output() {
            let info = String::from_utf8_lossy(&out.stdout);
            assert!(
                info.lines()
                    .any(|l| l.starts_with("Tagged:") && l.ends_with("yes")),
                "{info}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A list inside a table cell: its bullets are tagged in the cell, or krilla refuses a
    /// page whose marked content no structure element holds.
    #[test]
    fn a_list_in_a_table_cell_is_tagged_in_the_cell() {
        let app = App::new();
        app.open_bytes(
            "cell.fodt",
            br#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
                xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
                xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
                office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text">
              <office:body><office:text><table:table table:name="T">
                <table:table-column/><table:table-row><table:table-cell>
                  <text:list><text:list-item><text:p>a bullet</text:p></text:list-item></text:list>
                </table:table-cell></table:table-row>
              </table:table></office:text></office:body></office:document>"#,
        )
        .unwrap();
        assert!(pdf(&app).starts_with(b"%PDF-"));
    }

    #[test]
    fn its_fonts_are_subsets_far_smaller_than_the_faces() {
        // Four faces' worth of glyphs from a 400 KB family would be well over a megabyte.
        assert!(pdf(&sample()).len() < 60_000, "{}", pdf(&sample()).len());
    }

    /// `pdftotext` is poppler's, and on most machines and in the VM image; without it the
    /// structural tests above still run, and this one says why it did not.
    #[test]
    fn its_text_copies_as_the_text_it_was_set_from() {
        let dir = std::env::temp_dir().join(format!("grind-print-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sample.pdf");
        std::fs::write(&file, pdf(&sample())).unwrap();
        let Ok(out) = std::process::Command::new("pdftotext")
            .arg(&file)
            .arg("-")
            .output()
        else {
            eprintln!("pdftotext is not installed; skipping the text check");
            return;
        };
        let text = String::from_utf8_lossy(&out.stdout);
        let squashed: String = text.split_whitespace().collect();
        assert!(squashed.contains("Grindonpaper"), "{text}");
        assert!(squashed.contains("Officeaffinefjord—Ünïcödé."), "{text}");
        assert!(squashed.contains("anitem"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
