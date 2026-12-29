// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The preview: a page of the display list rasterised (`doc/pdf-export.md` §4). **Never
//! re-laid-out with a shell's own fonts**: it draws the very glyphs the PDF embeds, from the same
//! faces at the same positions — outlines from skrifa, filled by tiny-skia. A test holds it
//! against `hayro`'s raster of our own PDF.

use std::collections::HashMap;

use skrifa::MetadataProvider;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use tiny_skia::{FillRule, Mask, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

use crate::fonts::{FaceId, Fonts};
use crate::kept::Held;
use crate::ops::{Op, Page, Rgb};

/// A page as pixels: RGBA, eight bits a channel, **premultiplied**, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Raster {
    /// The pixel at `(x, y)` as `[r, g, b, a]`.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * self.width + x) * 4) as usize;
        [
            self.rgba[at],
            self.rgba[at + 1],
            self.rgba[at + 2],
            self.rgba[at + 3],
        ]
    }

    /// The raster as a PNG file.
    #[must_use]
    pub fn png(&self) -> Vec<u8> {
        Pixmap::from_vec(
            self.rgba.clone(),
            tiny_skia::IntSize::from_wh(self.width.max(1), self.height.max(1)).expect("non-zero"),
        )
        .and_then(|pixmap| pixmap.encode_png().ok())
        .unwrap_or_default()
    }
}

/// Rasterise `page` at `scale` pixels per point (1.0 is 72 dpi; a screen at 100% wants 96/72).
#[must_use]
pub fn render(page: &Page, fonts: &Fonts, scale: f32) -> Raster {
    Rasteriser::default().render(page, fonts, scale)
}

/// What rasterising keeps from one page to the next: each glyph's outline, its coverage at each
/// size and quarter-pixel phase it was drawn at, and each picture as drawn — so what was drawn
/// before is a blend rather than a path filled or an image decoded again (`doc/page-model.md`).
/// For one [`Fonts`]: a face is its index.
#[derive(Default)]
pub struct Rasteriser {
    glyphs: Glyphs,
    masks: HashMap<MaskKey, Option<Coverage>>,
    /// Each picture as drawn, by its bytes' hash and its size in pixels.
    pictures: HashMap<(u64, u32, u32), Option<Pixmap>>,
    /// Bytes of coverage held, which past [`Rasteriser::CEILING`] are dropped.
    held: Held,
    /// Bytes of pictures held, which past [`Rasteriser::PICTURES`] are dropped: on their own,
    /// since a few large pictures would otherwise push every glyph out with them.
    pictured: Held,
}

/// A glyph of a face, at a size in pixels per em (as bits), at a quarter-pixel phase across and
/// down.
type MaskKey = (FaceId, u32, u32, u8, u8);

/// A glyph's coverage: one alpha byte a pixel, its top-left corner from the glyph's origin.
struct Coverage {
    left: i32,
    top: i32,
    width: usize,
    alpha: Vec<u8>,
}

impl Rasteriser {
    const CEILING: usize = 32 << 20;
    const PICTURES: usize = 128 << 20;

    /// [`render`], keeping what it learns for the next page.
    #[must_use]
    pub fn render(&mut self, page: &Page, fonts: &Fonts, scale: f32) -> Raster {
        // Whole pixels, rounding down, as a PDF renderer sizes the same page.
        let width = ((page.width * scale) as u32).max(1);
        let height = ((page.height * scale) as u32).max(1);
        // A page no memory holds is one white pixel.
        let mut pixmap = Pixmap::new(width, height)
            .unwrap_or_else(|| Pixmap::new(1, 1).expect("one pixel is no empty page"));
        pixmap.fill(tiny_skia::Color::WHITE);
        let scaled = Transform::from_scale(scale, scale);
        self.draw_all(&mut pixmap, &mut page.ops.iter(), fonts, scaled);
        Raster {
            width: pixmap.width(),
            height: pixmap.height(),
            rgba: pixmap.take(),
        }
    }

    /// A picture drawn `size` pixels wide and tall, less what `crop` cuts ([`Op::Image`]), made
    /// the first time it is asked for.
    fn picture(
        &mut self,
        data: &[u8],
        mime: &str,
        (width, height): (u32, u32),
        crop: [f32; 4],
        fonts: &Fonts,
    ) -> Option<&Pixmap> {
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            data.hash(&mut hasher);
            crop.map(f32::to_bits).hash(&mut hasher);
            (hasher.finish(), width, height)
        };
        if !self.pictures.contains_key(&key) {
            let mut made = Pixmap::new(width, height);
            if let Some(out) = &mut made {
                draw_picture(out, data, mime, crop, fonts);
            }
            let bytes = made.as_ref().map_or(0, |made| made.data().len());
            if self.pictured.add(bytes, Self::PICTURES) {
                self.pictures.clear();
            }
            self.pictures.insert(key, made);
        }
        self.pictures.get(&key)?.as_ref()
    }

    /// The coverage of `glyph` at `ppem` pixels per em with its origin a phase of quarters
    /// of a pixel into one, made the first time it is asked for.
    fn coverage(
        &mut self,
        fonts: &Fonts,
        (face, glyph): (FaceId, u32),
        ppem: f32,
        (across, down): (u8, u8),
    ) -> Option<&Coverage> {
        let key = (face, glyph, ppem.to_bits(), across, down);
        if !self.masks.contains_key(&key) {
            let k = ppem / self.glyphs.units_per_em(fonts, face);
            let at = Transform::from_row(
                k,
                0.0,
                0.0,
                -k,
                f32::from(across) / 4.0,
                f32::from(down) / 4.0,
            );
            let made = self.glyphs.outline(fonts, face, glyph).and_then(|path| {
                let bounds = path.clone().transform(at)?.bounds();
                let (left, top) = (bounds.left().floor() as i32, bounds.top().floor() as i32);
                let width = u32::try_from(bounds.right().ceil() as i32 - left).ok()?;
                let height = u32::try_from(bounds.bottom().ceil() as i32 - top).ok()?;
                let mut mask = Mask::new(width, height)?;
                let shift = at.post_translate(-left as f32, -top as f32);
                mask.fill_path(path, FillRule::Winding, true, shift);
                let curve = contrast(ppem);
                Some(Coverage {
                    left,
                    top,
                    width: width as usize,
                    alpha: mask.data().iter().map(|&a| curve[usize::from(a)]).collect(),
                })
            });
            let bytes = made.as_ref().map_or(0, |made| made.alpha.len());
            if self.held.add(bytes, Self::CEILING) {
                self.masks.clear();
            }
            self.masks.insert(key, made);
        }
        self.masks.get(&key)?.as_ref()
    }
}

/// An SVG `size` big as a PNG, `scale` pixels to each of its own.
pub(crate) fn svg_png(svg: &[u8], size: (f64, f64), scale: f64, fonts: &Fonts) -> Vec<u8> {
    let pixels = |length: f64| (length * scale).round().max(1.0) as u32;
    let Some(mut out) = Pixmap::new(pixels(size.0), pixels(size.1)) else {
        return Vec::new();
    };
    draw_picture(&mut out, svg, "image/svg+xml", [0.0; 4], fonts);
    out.encode_png().unwrap_or_default()
}

/// Whether `bounds`, drawn through `at`, reach further than the rasteriser can follow. Up to a
/// million pixels nothing goes wrong; from ten million a wide stroke takes it minutes, and
/// further out still it panics (`doc/pdf-export.md`).
pub(crate) fn too_far(bounds: tiny_skia::Rect, at: Transform) -> bool {
    const FARTHEST: f32 = 1e6;
    !bounds.transform(at).is_some_and(|b| {
        [b.left(), b.top(), b.right(), b.bottom()]
            .iter()
            .all(|edge| edge.abs() <= FARTHEST)
    })
}

/// [`too_far`] for anything in `group`, what it is clipped to and masked by included.
fn out_of_reach(group: &usvg::Group, at: Transform) -> bool {
    if too_far(group.abs_stroke_bounding_box(), at) {
        return true;
    }
    let here = at.pre_concat(group.abs_transform());
    let clips = std::iter::successors(group.clip_path(), |clip| clip.clip_path());
    let masks = std::iter::successors(group.mask(), |mask| mask.mask());
    clips
        .map(|clip| (clip.root(), here.pre_concat(clip.transform())))
        .chain(masks.map(|mask| (mask.root(), here)))
        .any(|(root, at)| out_of_reach(root, at))
        || group.children().iter().any(|node| match node {
            usvg::Node::Group(group) => out_of_reach(group, at),
            _ => false,
        })
}

/// Draw a picture over all of `out`, which is transparent, less what `crop` cuts ([`Op::Image`]).
fn draw_picture(out: &mut Pixmap, data: &[u8], mime: &str, crop: [f32; 4], fonts: &Fonts) {
    use crate::metafile::{self, Layer};
    // The whole picture, so much bigger and so far up and left that what is left of it fills
    // the box.
    let [top, right, bottom, left] = crop;
    let w = out.width() as f32 / (1.0 - left - right).max(0.01);
    let h = out.height() as f32 / (1.0 - top - bottom).max(0.01);
    let (dx, dy) = (-left * w, -top * h);
    let vectors = |out: &mut Pixmap, svg: &[u8]| {
        if let Some(tree) = crate::svg::tree(svg, fonts) {
            let size = tree.size();
            let fit =
                Transform::from_scale(w / size.width(), h / size.height()).post_translate(dx, dy);
            if out_of_reach(tree.root(), fit) {
                out.fill(placeholder());
            } else {
                resvg::render(&tree, fit, &mut out.as_mut());
            }
        }
    };
    if mime == "image/svg+xml" {
        vectors(out, data);
    } else if metafile::is_metafile(mime)
        && let Some(picture) = metafile::read(data, fonts)
    {
        let (sx, sy) = (w / picture.width as f32, h / picture.height as f32);
        for layer in &picture.layers {
            match layer {
                Layer::Svg(svg) => vectors(out, svg),
                Layer::Bitmap(bitmap) => {
                    let Some(image) = decoded(bitmap.mime, &bitmap.data) else {
                        continue;
                    };
                    let fit = Transform::from_scale(
                        bitmap.width as f32 * sx / image.width() as f32,
                        bitmap.height as f32 * sy / image.height() as f32,
                    );
                    let at =
                        fit.post_translate(dx + bitmap.x as f32 * sx, dy + bitmap.y as f32 * sy);
                    out.draw_pixmap(0, 0, image.as_ref(), &smooth(), at, None);
                }
            }
        }
    } else if let Some(image) = decoded(mime, data) {
        if crop == [0.0; 4] && (image.width(), image.height()) == (out.width(), out.height()) {
            // Pixel for pixel: a filter would only blur it.
            *out = image;
            return;
        }
        let whole = ((w.round() as u32).max(1), (h.round() as u32).max(1));
        resample(out, &shrunk(image, whole), (w, h), (dx, dy));
    } else {
        // A picture nothing here reads is its box, in the grey a viewer uses for a picture still
        // loading.
        out.fill(placeholder());
    }
}

/// A line thinner than a pixel is drawn one pixel wide — tiny-skia's hairline, width zero — as
/// PDF viewers draw one, rather than as a faint grey: a Writer `double` border's lines are 0.06 pt
/// each.
fn hairline(width: f32, scaled: Transform) -> f32 {
    if width * scaled.get_scale().0 < 1.0 {
        0.0
    } else {
        width
    }
}

fn paint(color: Rgb) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.0, color.1, color.2, 255);
    paint.anti_alias = true;
    paint
}

impl Rasteriser {
    /// Draw `ops` up to the end of the clip or turn they are in, or all of them.
    fn draw_all(
        &mut self,
        pixmap: &mut Pixmap,
        ops: &mut std::slice::Iter<Op>,
        fonts: &Fonts,
        at: Transform,
    ) {
        while let Some(op) = ops.next() {
            match op {
                Op::Clip {
                    x,
                    y,
                    width,
                    height,
                } => {
                    // The pixels of the box on a canvas of their own, put back after.
                    let edge = |edge: f32, end: u32| (edge.round().max(0.0) as u32).min(end);
                    let left = edge(x * at.sx + at.tx, pixmap.width());
                    let right = edge((x + width) * at.sx + at.tx, pixmap.width());
                    let top = edge(y * at.sy + at.ty, pixmap.height());
                    let bottom = edge((y + height) * at.sy + at.ty, pixmap.height());
                    let rect = tiny_skia::IntRect::from_ltrb(
                        left as i32,
                        top as i32,
                        right as i32,
                        bottom as i32,
                    );
                    let inside = rect.and_then(|rect| pixmap.as_ref().clone_rect(rect));
                    if let Some(mut inside) = inside {
                        let moved = at.post_translate(-(left as f32), -(top as f32));
                        self.draw_all(&mut inside, ops, fonts, moved);
                        place(pixmap, &inside, (left as i32, top as i32));
                    } else {
                        // Nothing shows; what is in it is still gone through.
                        let mut nothing = Pixmap::new(1, 1).expect("one pixel is no empty page");
                        self.draw_all(&mut nothing, ops, fonts, at);
                    }
                }
                Op::Turn { degrees, about } => {
                    let turned = at.pre_rotate_at(-degrees, about.0, about.1);
                    self.draw_all(pixmap, ops, fonts, turned);
                }
                Op::Restore => return,
                op => self.draw(pixmap, op, fonts, at),
            }
        }
    }

    fn draw(&mut self, pixmap: &mut Pixmap, op: &Op, fonts: &Fonts, scaled: Transform) {
        match op {
            // Nothing to draw: a PDF annotates it.
            Op::Link { .. } | Op::Clip { .. } | Op::Turn { .. } | Op::Restore => {}
            Op::Text {
                x,
                y,
                face,
                size,
                glyphs: run,
                color,
                ..
            } => {
                // Each glyph lands on a whole pixel plus a quarter-pixel phase, at which its
                // coverage is kept; a quarter is the most a position moves, an eighth of a pixel.
                let mut pen = *x;
                for glyph in run {
                    let ppem = glyph.size.unwrap_or(*size) * scaled.sx;
                    let (across, x_phase) =
                        quarters((pen + glyph.x_offset) * scaled.sx + scaled.tx);
                    let (down, y_phase) = quarters((*y - glyph.y_offset) * scaled.sy + scaled.ty);
                    let face = glyph.face.unwrap_or(*face);
                    if glyph.id == 0 {
                        let size = glyph.size.unwrap_or(*size);
                        let shape = glyph.missing_box(pen, *y, size);
                        let mut path = PathBuilder::new();
                        if let Some(rect) = tiny_skia::Rect::from_xywh(
                            shape.left,
                            shape.top,
                            shape.width,
                            shape.height,
                        ) {
                            path.push_rect(rect);
                        }
                        if let Some(path) = path.finish() {
                            let stroke = Stroke {
                                width: hairline(shape.outline, scaled),
                                ..Stroke::default()
                            };
                            pixmap.stroke_path(&path, &paint(*color), &stroke, scaled, None);
                        }
                    } else if scaled.has_skew() {
                        let em =
                            glyph.size.unwrap_or(*size) / self.glyphs.units_per_em(fonts, face);
                        let on = scaled
                            .pre_translate(pen + glyph.x_offset, *y - glyph.y_offset)
                            .pre_scale(em, -em);
                        if let Some(path) = self.glyphs.outline(fonts, face, glyph.id) {
                            let ink = paint(*color);
                            pixmap.fill_path(path, &ink, FillRule::Winding, on, None);
                        }
                    } else if let Some(coverage) =
                        self.coverage(fonts, (face, glyph.id), ppem, (x_phase, y_phase))
                    {
                        blend(pixmap, coverage, (across, down), *color);
                    }
                    pen += glyph.x_advance;
                }
            }
            Op::Rect {
                x,
                y,
                width,
                height,
                color,
            } => {
                if let Some(rect) = tiny_skia::Rect::from_xywh(*x, *y, *width, *height) {
                    pixmap.fill_rect(rect, &paint(*color), scaled, None);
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
                let stop = |at, c: &Rgb| {
                    let color = tiny_skia::Color::from_rgba8(c.0, c.1, c.2, 255);
                    tiny_skia::GradientStop::new(at, color)
                };
                let shader = tiny_skia::LinearGradient::new(
                    tiny_skia::Point::from_xy(*x, *y),
                    tiny_skia::Point::from_xy(x + width, *y),
                    vec![stop(0.0, left), stop(1.0, right)],
                    tiny_skia::SpreadMode::Pad,
                    Transform::identity(),
                );
                let rect = tiny_skia::Rect::from_xywh(*x, *y, *width, *height);
                if let (Some(rect), Some(shader)) = (rect, shader) {
                    let shaded = Paint {
                        shader,
                        ..paint(*left)
                    };
                    pixmap.fill_rect(rect, &shaded, scaled, None);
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
                    let stroke = Stroke {
                        width: hairline(*width, scaled),
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&path, &paint(*color), &stroke, scaled, None);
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
                // On whole pixels, at the size it is drawn: a picture is kept drawn, and placed
                // again rather than decoded and scaled again.
                let left = (*x * scaled.sx + scaled.tx).round() as i32;
                let top = (*y * scaled.sy + scaled.ty).round() as i32;
                let size = (
                    (*width * scaled.sx).round().max(1.0) as u32,
                    (*height * scaled.sy).round().max(1.0) as u32,
                );
                if let Some(drawn) = self.picture(data, mime, size, *crop, fonts) {
                    place(pixmap, drawn, (left, top));
                }
            }
        }
    }
}

/// `picture` over `pixmap` with its corner at `(left, top)`: `draw_pixmap` at whole pixels with
/// no transform, both premultiplied, without its pipeline.
fn place(pixmap: &mut Pixmap, picture: &Pixmap, (left, top): (i32, i32)) {
    let (width, height) = (pixmap.width() as i32, pixmap.height() as i32);
    let (pw, ph) = (picture.width() as i32, picture.height() as i32);
    let (x0, x1) = (left.max(0), (left + pw).min(width));
    if x0 >= x1 {
        return;
    }
    let stride = picture.width() as usize * 4;
    let from = picture.data();
    let into = pixmap.data_mut();
    for y in top.max(0)..(top + ph).min(height) {
        let source = &from[(y - top) as usize * stride + (x0 - left) as usize * 4..]
            [..(x1 - x0) as usize * 4];
        let row = &mut into[(y * width + x0) as usize * 4..][..(x1 - x0) as usize * 4];
        for (to, over) in row
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(source.as_chunks::<4>().0)
        {
            match over[3] {
                255 => to.copy_from_slice(over),
                0 => {}
                alpha => {
                    let keep = 255 - u32::from(alpha);
                    for (to, &over) in to.iter_mut().zip(over) {
                        *to = (u32::from(over) + (u32::from(*to) * keep + 127) / 255) as u8;
                    }
                }
            }
        }
    }
}

/// How a picture is scaled to its box: sampled smoothly, so a photograph drawn smaller than its
/// pixels does not break into jagged dots.
fn smooth() -> PixmapPaint {
    PixmapPaint {
        quality: tiny_skia::FilterQuality::Bicubic,
        ..PixmapPaint::default()
    }
}

/// Draw `image` stretched to `w` by `h` pixels with its corner at `(dx, dy)` onto `out`, which is
/// transparent: what `draw_pixmap` with [`smooth`] does for a picture that is only scaled and
/// moved, a tenth of the work. Each axis is filtered on its own with the Mitchell–Netravali
/// cubic (B = C = 1/3), widened when the picture is drawn smaller than its pixels.
fn resample(out: &mut Pixmap, image: &Pixmap, (w, h): (f32, f32), (dx, dy): (f32, f32)) {
    let (iw, ih) = (image.width() as usize, image.height() as usize);
    let (ow, oh) = (out.width() as usize, out.height() as usize);
    let (from, into) = (image.data(), out.data_mut());
    let across = taps(iw, ow, w, dx);
    let down = taps(ih, oh, h, dy);
    // Across first: every row of the picture, into the output's columns.
    let mut rows = vec![0f32; ih * ow * 4];
    for (source, row) in from.chunks_exact(iw * 4).zip(rows.chunks_exact_mut(ow * 4)) {
        for ((first, weights), sum) in across.iter().zip(row.as_chunks_mut::<4>().0) {
            let source = &source[first * 4..][..weights.len() * 4];
            for (weight, pixel) in weights.iter().zip(source.as_chunks::<4>().0) {
                for (total, &channel) in sum.iter_mut().zip(pixel) {
                    *total += f32::from(channel) * weight;
                }
            }
        }
    }
    // Then down, a whole row at a time.
    let reached: Vec<bool> = across
        .iter()
        .map(|(_, weights)| !weights.is_empty())
        .collect();
    let mut sum = vec![0f32; ow * 4];
    for ((first, weights), out) in down.iter().zip(into.chunks_exact_mut(ow * 4)) {
        if weights.is_empty() {
            continue;
        }
        sum.fill(0.0);
        for (k, weight) in weights.iter().enumerate() {
            let row = &rows[(first + k) * ow * 4..][..ow * 4];
            for (total, value) in sum.iter_mut().zip(row) {
                *total += value * weight;
            }
        }
        for ((pixel, sum), &reached) in out
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(sum.as_chunks::<4>().0)
            .zip(&reached)
        {
            if !reached {
                continue;
            }
            // A cubic overshoots at a hard edge; premultiplied, no channel may pass the alpha.
            let alpha = sum[3].clamp(0.0, 255.0);
            for c in 0..3 {
                pixel[c] = (sum[c].clamp(0.0, alpha) + 0.5) as u8;
            }
            pixel[3] = (alpha + 0.5) as u8;
        }
    }
}

/// For each of `out` pixels along one axis, the first of the `size` source pixels it reads and
/// their weights, the picture stretched to `length` pixels from `offset`. A pixel the picture
/// does not reach reads none.
fn taps(size: usize, out: usize, length: f32, offset: f32) -> Vec<(usize, Vec<f32>)> {
    let ratio = size as f32 / length.max(f32::EPSILON);
    // Drawn smaller, the filter spans as many source pixels as one output pixel covers.
    let widen = ratio.max(1.0);
    let reach = 2.0 * widen;
    (0..out)
        .map(|at| {
            let centre = at as f32 + 0.5 - offset;
            if !(0.0..length).contains(&centre) {
                return (0, Vec::new());
            }
            let u = centre * ratio - 0.5;
            let first = (u - reach).ceil().max(0.0) as usize;
            let last = ((u + reach).floor() as usize).min(size - 1);
            let mut weights: Vec<f32> = (first..=last)
                .map(|i| mitchell((i as f32 - u) / widen))
                .collect();
            let total: f32 = weights.iter().sum();
            for weight in &mut weights {
                *weight /= total;
            }
            (first, weights)
        })
        .collect()
}

/// The Mitchell–Netravali cubic with B = C = 1/3, zero from 2 out.
fn mitchell(x: f32) -> f32 {
    match x.abs() {
        x @ ..1.0 => (7.0 * x * x * x - 12.0 * x * x + 16.0 / 3.0) / 6.0,
        x @ 1.0..2.0 => (-7.0 / 3.0 * x * x * x + 12.0 * x * x - 20.0 * x + 32.0 / 3.0) / 6.0,
        _ => 0.0,
    }
}

/// `image` averaged down by the largest whole factor that keeps it at least as big as `box_`,
/// when that is two or more: a picture many times its box's size, sampled straight down,
/// loses every line thinner than the factor; averaged, a thin line stays as a lighter one.
fn shrunk(image: Pixmap, (width, height): (u32, u32)) -> Pixmap {
    let factor = (image.width() / width.max(1)).min(image.height() / height.max(1));
    if factor < 2 {
        return image;
    }
    let (w, h) = (image.width() / factor, image.height() / factor);
    let Some(mut out) = Pixmap::new(w, h) else {
        return image;
    };
    let from = image.data();
    let stride = image.width() as usize * 4;
    let area = factor * factor;
    for (index, pixel) in out.data_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (index as u32 % w, index as u32 / w);
        let mut sum = [0u32; 4];
        for dy in 0..factor {
            let row = (y * factor + dy) as usize * stride;
            for dx in 0..factor {
                let at = row + (x * factor + dx) as usize * 4;
                for (total, &channel) in sum.iter_mut().zip(&from[at..at + 4]) {
                    *total += u32::from(channel);
                }
            }
        }
        for (channel, total) in pixel.iter_mut().zip(sum) {
            *channel = ((total + area / 2) / area) as u8;
        }
    }
    out
}

/// The box a picture this preview cannot read is drawn as — and the PDF, which cannot either.
pub(crate) const PLACEHOLDER: Rgb = Rgb(0xdd, 0xdd, 0xdd);

fn placeholder() -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(PLACEHOLDER.0, PLACEHOLDER.1, PLACEHOLDER.2, 0xff)
}

/// A PNG's, a JPEG's, a GIF's or a WebP's pixels, or `None` for any other picture and for bytes that do not
/// decode as one.
fn decoded(mime: &str, data: &[u8]) -> Option<Pixmap> {
    match mime {
        "image/png" => Pixmap::decode_png(data).ok(),
        "image/jpeg" | "image/jpg" => jpeg(data),
        "image/gif" => gif(data),
        "image/webp" => webp(data),
        _ => None,
    }
}

/// A pixel of straight alpha as a pixmap holds it, premultiplied.
fn premultiplied([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    let scaled = |c: u8| ((u32::from(c) * u32::from(a) + 127) / 255) as u8;
    [scaled(r), scaled(g), scaled(b), a]
}

/// A WebP's pixels, or its first picture's when it is an animation.
fn webp(data: &[u8]) -> Option<Pixmap> {
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(data)).ok()?;
    let (width, height) = decoder.dimensions();
    let mut pixels = vec![0; decoder.output_buffer_size()?];
    decoder.read_image(&mut pixels).ok()?;
    let rgba = if decoder.has_alpha() {
        let pixels = pixels.as_chunks::<4>().0.iter();
        pixels.flat_map(|&pixel| premultiplied(pixel)).collect()
    } else {
        let pixels = pixels.as_chunks::<3>().0.iter();
        pixels.flat_map(|&[r, g, b]| [r, g, b, 255]).collect()
    };
    Pixmap::from_vec(rgba, tiny_skia::IntSize::from_wh(width, height)?)
}

/// A GIF's first frame, on its own canvas: what a document shows of an animation.
fn gif(data: &[u8]) -> Option<Pixmap> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut decoder = options.read_info(data).ok()?;
    let (width, height) = (u32::from(decoder.width()), u32::from(decoder.height()));
    let mut out = Pixmap::new(width, height)?;
    let frame = decoder.read_next_frame().ok()??;
    let (left, top) = (u32::from(frame.left), u32::from(frame.top));
    let canvas = out.data_mut();
    for (index, pixel) in frame.buffer.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (
            left + index as u32 % u32::from(frame.width),
            top + index as u32 / u32::from(frame.width),
        );
        if x >= width || y >= height {
            continue;
        }
        let at = (y * width + x) as usize * 4;
        canvas[at..at + 4].copy_from_slice(&premultiplied(*pixel));
    }
    Some(out)
}

/// A JPEG's pixels, or `None` for bytes that do not decode as one. Opaque, so its RGBA is
/// already the premultiplied kind a pixmap holds.
fn jpeg(data: &[u8]) -> Option<Pixmap> {
    use zune_jpeg::zune_core::bytestream::ZCursor;
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(data), options);
    let pixels = decoder.decode().ok()?;
    let info = decoder.info()?;
    let size = tiny_skia::IntSize::from_wh(u32::from(info.width), u32::from(info.height))?;
    Pixmap::from_vec(pixels, size)
}

/// A position in pixels as a whole pixel and the nearest quarter past it.
fn quarters(at: f32) -> (i32, u8) {
    let quarters = (at * 4.0).round() as i64;
    (
        (quarters.div_euclid(4)) as i32,
        quarters.rem_euclid(4) as u8,
    )
}

/// How a glyph's coverage is darkened at `ppem` pixels per em, as a table from coverage to ink:
/// partly covered pixels made darker at text sizes, where an unhinted stem spreads over two
/// pixels and reads grey, and left alone from [`CONTRAST_TO`] up, where a stem is many pixels
/// wide. The outline and the PDF are untouched; only how much ink a pixel gets changes
/// (`doc/page-model.md`).
fn contrast(ppem: f32) -> [u8; 256] {
    let share = ((CONTRAST_TO - ppem) / (CONTRAST_TO - CONTRAST_FROM)).clamp(0.0, 1.0);
    let exponent = 1.0 / (1.0 + (CONTRAST_GAMMA - 1.0) * share);
    std::array::from_fn(|a| ((a as f32 / 255.0).powf(exponent) * 255.0).round() as u8)
}

/// The sizes, in pixels per em, below which the contrast is whole and from which there is none,
/// and how strong it is.
const CONTRAST_FROM: f32 = 20.0;
const CONTRAST_TO: f32 = 40.0;
const CONTRAST_GAMMA: f32 = 1.2;

/// Lay `coverage` in `ink` over the pixmap with the glyph's origin at the pixel `at`.
fn blend(pixmap: &mut Pixmap, coverage: &Coverage, at: (i32, i32), ink: Rgb) {
    let (columns, rows) = (pixmap.width() as i32, pixmap.height() as i32);
    let ink = [u32::from(ink.0), u32::from(ink.1), u32::from(ink.2), 255];
    let data = pixmap.data_mut();
    for (row, alphas) in coverage.alpha.chunks(coverage.width.max(1)).enumerate() {
        let y = at.1 + coverage.top + row as i32;
        if !(0..rows).contains(&y) {
            continue;
        }
        for (column, &alpha) in alphas.iter().enumerate() {
            let x = at.0 + coverage.left + column as i32;
            if alpha == 0 || !(0..columns).contains(&x) {
                continue;
            }
            let (alpha, keep) = (u32::from(alpha), u32::from(255 - alpha));
            let pixel = (y * columns + x) as usize * 4;
            for (channel, ink) in data[pixel..pixel + 4].iter_mut().zip(ink) {
                *channel = ((ink * alpha + u32::from(*channel) * keep + 127) / 255) as u8;
            }
        }
    }
}

/// Glyph outlines, each built once rather than once per occurrence.
#[derive(Default)]
struct Glyphs {
    paths: HashMap<(FaceId, u32), Option<tiny_skia::Path>>,
    units: HashMap<FaceId, f32>,
}

impl Glyphs {
    fn units_per_em(&mut self, fonts: &Fonts, face: FaceId) -> f32 {
        *self.units.entry(face).or_insert_with(|| {
            let head = fonts.face(face).font().head();
            f32::from(head.map_or(1000, |head| head.units_per_em()))
        })
    }

    fn outline(&mut self, fonts: &Fonts, face: FaceId, glyph: u32) -> Option<&tiny_skia::Path> {
        self.paths
            .entry((face, glyph))
            .or_insert_with(|| {
                let outlines = fonts.face(face).font().outline_glyphs();
                let outline = outlines.get(skrifa::GlyphId::new(glyph))?;
                let mut pen = Pen(PathBuilder::new());
                outline
                    .draw(
                        DrawSettings::unhinted(Size::unscaled(), LocationRef::default()),
                        &mut pen,
                    )
                    .ok()?;
                pen.0.finish()
            })
            .as_ref()
    }
}

/// skrifa's outline, in font units, into tiny-skia's path.
struct Pen(PathBuilder);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to(cx, cy, x, y);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.cubic_to(a, b, c, d, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    #[test]
    fn small_text_is_darkened_and_large_text_is_not() {
        let large = contrast(CONTRAST_TO);
        assert!(large.iter().enumerate().all(|(a, &b)| usize::from(b) == a));
        let body = contrast(16.0);
        assert_eq!((body[0], body[255]), (0, 255), "empty and full stay so");
        assert!(body[128] > 128, "half covered is darker: {}", body[128]);
        assert!(
            body.array_windows().all(|[a, b]| a <= b),
            "and the order is kept"
        );
        assert!(
            contrast(30.0)[128] < body[128],
            "fading towards the large sizes"
        );
    }

    use super::*;
    use crate::metrics::Typesetter;
    use crate::ops::{Op, Rgb};
    use crate::text::{Options, typeset};
    use grind_text::{App, BlockKind};

    fn blank() -> Page {
        Page {
            width: 100.0,
            height: 50.0,
            ops: Vec::new(),
            lines: Vec::new(),
            columns: Vec::new(),
            cells: Vec::new(),
            start: None,
            end: None,
        }
    }

    fn dark(raster: &Raster, x: u32, y: u32) -> bool {
        raster.pixel(x, y)[0] < 128
    }

    /// Every pixel, a row to a line: `--` paper, two digits a grey, six a colour.
    fn shown(raster: &Raster) -> String {
        let mut out = String::new();
        for row in raster.rgba.chunks(raster.width as usize * 4) {
            for (at, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
                let &[r, g, b, a] = pixel;
                assert_eq!(a, 255, "paper is opaque");
                out += if at == 0 { " " } else { "" };
                let _ = match (r, g, b) {
                    (255, 255, 255) => write!(out, " --"),
                    _ if r == g && g == b => write!(out, " {r:02x}"),
                    _ => write!(out, " {r:02x}{g:02x}{b:02x}"),
                };
            }
            out.push('\n');
        }
        out
    }

    /// A PNG of `width` columns, each pixel its colour and alpha as `0xRRGGBBAA`.
    fn png(width: u32, pixels: &[u32]) -> Vec<u8> {
        let mut image = Pixmap::new(width, pixels.len() as u32 / width).unwrap();
        for (to, from) in image.pixels_mut().iter_mut().zip(pixels) {
            let [r, g, b, a] = from.to_be_bytes();
            *to = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
        }
        image.encode_png().unwrap()
    }

    /// A GIF whose canvas is `canvas` and whose first frame is at `(left, top)`, `width` wide,
    /// each pixel `0xRRGGBBAA`.
    fn animation(canvas: (u16, u16), at: (u16, u16), width: u16, pixels: &[u32]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut bytes: Vec<u8> = pixels.iter().flat_map(|p| p.to_be_bytes()).collect();
        let height = pixels.len() as u16 / width;
        let mut frame = gif::Frame::from_rgba(width, height, &mut bytes);
        (frame.left, frame.top) = at;
        let mut encoder = gif::Encoder::new(&mut out, canvas.0, canvas.1, &[]).unwrap();
        encoder.write_frame(&frame).unwrap();
        let mut second = gif::Frame::from_rgba(1, 1, &mut [9, 9, 9, 255]);
        second.left = 0;
        encoder.write_frame(&second).unwrap();
        drop(encoder);
        out
    }

    /// Small pages of each thing drawn, and in `tests/data/raster/drawn.out` every pixel of them.
    /// A failing test writes what it is now under `target/`: read it, then copy it over.
    #[test]
    fn everything_is_drawn_to_the_pixel() {
        use crate::metrics::Glyph;
        const RED: u32 = 0xFF00_00FF;
        const BLUE: u32 = 0x0000_FFFF;
        const GREEN: u32 = 0x00FF_00FF;
        let fonts = Fonts::bundled();
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/raster");
        let mut out = String::new();
        let mut page = |title: &str, (width, height): (f32, f32), scale: f32, ops: Vec<Op>| {
            let page = Page {
                width,
                height,
                ops,
                ..blank()
            };
            let _ = write!(out, "### {title}\n{}", shown(&render(&page, &fonts, scale)));
        };
        let image =
            |(x, y, width, height): (f32, f32, f32, f32), mime: &str, data: &[u8]| Op::Image {
                x,
                y,
                width,
                height,
                mime: mime.into(),
                data: std::sync::Arc::new(data.to_vec()),
                crop: [0.0; 4],
                mark: crate::ops::Mark::Decoration,
                at: None,
            };
        let cut = |op: Op, to: [f32; 4]| match op {
            Op::Image {
                x,
                y,
                width,
                height,
                mime,
                data,
                mark,
                at,
                ..
            } => Op::Image {
                x,
                y,
                width,
                height,
                mime,
                data,
                mark,
                at,
                crop: to,
            },
            op => op,
        };
        let line = |y: f32, width: f32| Op::Line {
            from: (1.0, y),
            to: (3.0, y),
            width,
            color: Rgb::BLACK,
        };

        page(
            "lines thinner than a pixel, as wide as one, and wider",
            (4.0, 8.0),
            1.0,
            vec![line(1.5, 0.1), line(3.5, 1.0), line(6.0, 2.0)],
        );
        page(
            "the same at twice the size: half a point is a pixel",
            (4.0, 4.0),
            2.0,
            vec![line(0.75, 0.4), line(1.75, 0.5), line(3.0, 0.75)],
        );

        // Pictures at their own size, over a red rectangle, half through, off each edge.
        let four = png(2, &[RED, GREEN, BLUE, 0x8080_80FF]);
        let faint = png(
            3,
            &[0xFF00_0080, 0, 0x0000_FF80, 0x0000_0040, 0xFFFF_FFC0, RED],
        );
        let under = Op::Rect {
            x: 0.0,
            y: 0.0,
            width: 2.0,
            height: 4.0,
            color: Rgb(0, 200, 100),
        };
        page(
            "a picture over paper and a colour, some of it transparent",
            (5.0, 4.0),
            1.0,
            vec![under, image((1.0, 1.0, 3.0, 2.0), "image/png", &faint)],
        );
        for (title, x, y) in [
            ("off the left and the top", -1.0, -1.0),
            ("off the right and the bottom", 4.0, 2.0),
            ("wholly off the left", -2.0, 0.0),
            ("wholly off the right", 5.0, 0.0),
            ("wholly off the top", 1.0, -2.0),
            ("wholly off the bottom", 1.0, 3.0),
            ("between pixels", 1.4, 0.6),
        ] {
            let at = (x, y, 2.0, 2.0);
            page(
                &format!("a picture {title}"),
                (5.0, 3.0),
                1.0,
                vec![image(at, "image/png", &four)],
            );
        }
        page(
            "a picture at the scale of the page",
            (5.0, 3.0),
            2.0,
            vec![image((1.0, 0.5, 1.0, 2.0), "image/png", &four)],
        );
        page(
            "a picture thinner than a pixel",
            (3.0, 3.0),
            1.0,
            vec![image((1.0, 0.0, 0.1, 3.0), "image/png", &four)],
        );

        // Bigger and smaller than its pixels.
        page(
            "a picture drawn larger",
            (8.0, 8.0),
            1.0,
            vec![image((1.0, 1.0, 6.0, 7.0), "image/png", &four)],
        );
        let ramp: Vec<u32> = (0..12 * 6u32)
            .map(|i| ((i % 12 * 20) << 24) | ((i / 12 * 40) << 16) | 0xFF)
            .collect();
        let ramp = png(12, &ramp);
        for (width, height) in [(6.0, 3.0), (4.0, 3.0), (7.0, 4.0), (3.0, 6.0), (5.0, 1.0)] {
            page(
                &format!("12 by 6 pixels drawn {width} by {height}"),
                (8.0, 6.0),
                1.0,
                vec![image((0.0, 0.0, width, height), "image/png", &ramp)],
            );
        }
        // One dark pixel in white, and a checked board: what averaging keeps of each.
        let mut dot = [0xFFFF_FFFF; 7 * 7];
        dot[3 * 7 + 2] = 0xFF;
        page(
            "a dark pixel in seven by seven, drawn two by three",
            (3.0, 4.0),
            1.0,
            vec![image((0.0, 0.0, 2.0, 3.0), "image/png", &png(7, &dot))],
        );

        // Averaged over three by three, and over two by two, a half rounded up.
        page(
            "12 by 6 pixels drawn 4 by 2",
            (5.0, 3.0),
            1.0,
            vec![image((0.0, 0.0, 4.0, 2.0), "image/png", &ramp)],
        );
        let mut nearly = [0xFF; 8];
        nearly[..3].fill(0x0101_01FF);
        page(
            "4 by 2 pixels of the darkest greys drawn 2 by 1",
            (3.0, 2.0),
            1.0,
            vec![image((0.0, 0.0, 2.0, 1.0), "image/png", &png(4, &nearly))],
        );

        // Cut, and with room left.
        let rows = png(4, &{
            let mut rows = [0; 16];
            for (at, pixel) in rows.iter_mut().enumerate() {
                *pixel = (at as u32 * 16) << 24 | (at as u32 % 4 * 80) << 8 | 0xFF;
            }
            rows
        });
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="8"><rect width="1" height="8" fill="#f00"/><rect x="1" y="2" width="3" height="4" fill="#00f"/><rect x="3" y="6" width="1" height="2" fill="#0a0"/></svg>"##;
        for crop in [
            [0.25, 0.0, 0.0, 0.0],
            [0.0, 0.25, 0.0, 0.0],
            [0.0, 0.0, 0.25, 0.0],
            [0.0, 0.0, 0.0, 0.25],
            [0.25, 0.25, 0.5, 0.5],
            [-0.5, -0.25, -0.25, -0.5],
        ] {
            let at = (1.0, 1.0, 6.0, 4.0);
            page(
                &format!("a picture cut {crop:?}"),
                (8.0, 6.0),
                1.0,
                vec![cut(image(at, "image/png", &rows), crop)],
            );
            page(
                &format!("a drawing cut {crop:?}"),
                (8.0, 6.0),
                1.0,
                vec![cut(image(at, "image/svg+xml", svg), crop)],
            );
        }

        // Every format, and what is not one.
        let jpeg = std::fs::read(data.join("four-by-two.jpg")).unwrap();
        let webp = std::fs::read(data.join("four-by-two.webp")).unwrap();
        let opaque = std::fs::read(data.join("opaque.webp")).unwrap();
        let gif = animation((4, 3), (1, 1), 2, &[RED, 0, BLUE, GREEN]);
        let wide = animation((3, 2), (2, 1), 2, &[RED, GREEN, BLUE, 0xFF]);
        // Its middle half across and lower half down.
        let copy = [
            0x20, 0x00CC, 2, 2, 0, 0, 667, 500, 333, 250, 40, 0, 2, 0, 2, 0, 1, 24, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF, 0, 0xFF, 0, 0, 0,
        ];
        let metafile = crate::metafile::tests::wmf(&[(0x0B41, copy.to_vec())]);
        for (mime, data) in [
            ("image/jpeg", &jpeg),
            ("image/jpg", &jpeg),
            ("image/gif", &gif),
            ("image/gif", &wide),
            ("image/png", &jpeg),
            ("image/jpeg", &gif),
            ("image/gif", &four),
            ("image/svg+xml", &four),
            ("image/webp", &webp),
            ("image/webp", &opaque),
            ("image/webp", &four),
            ("image/x-wmf", &four),
            ("image/x-wmf", &metafile),
            ("image/png", &metafile),
        ] {
            page(
                &format!("{mime}, {} bytes", data.len()),
                (5.0, 4.0),
                1.0,
                vec![image((0.0, 0.0, 4.0, 3.0), mime, data)],
            );
        }

        // Glyphs: at each quarter of a pixel, moved from the pen, in a size of their own.
        let setter = Typesetter::new(Fonts::bundled());
        let shaped = setter.shape("i", &grind_core::style::TextStyle::default());
        let glyph = |glyph: Glyph| Op::Text {
            x: 1.0,
            y: 8.0,
            face: shaped.face,
            size: 9.0,
            glyphs: vec![glyph.clone(), glyph],
            text: "ii".into(),
            color: Rgb(200, 0, 100),
            mark: crate::ops::Mark::Decoration,
        };
        let plain = Glyph {
            x_advance: 4.25,
            ..shaped.glyphs[0].clone()
        };
        for (title, given) in [
            ("a glyph, and again a quarter of a pixel on", plain.clone()),
            (
                "glyphs moved from their pen",
                Glyph {
                    x_offset: 1.5,
                    y_offset: 1.75,
                    ..plain.clone()
                },
            ),
            (
                "glyphs of a size of their own",
                Glyph {
                    size: Some(5.0),
                    ..plain.clone()
                },
            ),
            (
                "characters no face has",
                Glyph {
                    id: 0,
                    x_advance: 5.0,
                    ..plain.clone()
                },
            ),
            (
                "glyphs over every edge",
                Glyph {
                    size: Some(30.0),
                    x_offset: -4.0,
                    y_offset: -8.0,
                    ..plain.clone()
                },
            ),
        ] {
            page(title, (10.0, 10.0), 1.0, vec![glyph(given.clone())]);
            page(
                &format!("{title}, larger"),
                (10.0, 10.0),
                1.5,
                vec![glyph(given)],
            );
        }

        let table: Vec<String> = [10.0, 20.0, 25.0, 30.0, 39.0, 40.0, 60.0]
            .iter()
            .map(|ppem| {
                let table = contrast(*ppem);
                let some: Vec<u8> = (0..256).step_by(15).map(|at| table[at]).collect();
                format!("  {ppem}: {some:?}\n")
            })
            .collect();
        let _ = write!(
            out,
            "### coverage darkened, by pixels per em\n{}",
            table.concat()
        );

        if std::fs::read_to_string(data.join("drawn.out")).unwrap_or_default() != out {
            let now = data.join("../../../../target/raster-drawn.out");
            std::fs::write(&now, out).unwrap();
            panic!("something else is drawn: {}", now.display());
        }
    }

    /// A face with cubic outlines (an installed OpenType one; the bundled have none) is drawn by
    /// its curves, and each outline is closed.
    #[test]
    fn an_outline_is_drawn_curve_by_curve() {
        let mut pen = Pen(PathBuilder::new());
        pen.move_to(1.0, 2.0);
        pen.curve_to(3.0, 4.0, 5.0, 6.0, 7.0, 8.0);
        pen.close();
        let mut path = PathBuilder::new();
        path.move_to(1.0, 2.0);
        path.cubic_to(3.0, 4.0, 5.0, 6.0, 7.0, 8.0);
        path.close();
        assert_eq!(pen.0.finish(), path.finish());
    }

    /// A picture only scaled is drawn as tiny-skia's own bicubic draws it: the same filter, by a
    /// shorter way.
    #[test]
    fn a_picture_drawn_larger_is_what_tiny_skia_makes_of_it() {
        let pixels: Vec<u32> = (0..35u32)
            .map(|i| {
                (i * 7919 % 256) << 24 | (i * 104_729 % 256) << 16 | (i * 31 % 256) << 8 | 0xFF
            })
            .collect();
        let image = Pixmap::decode_png(&png(7, &pixels)).unwrap();
        let (width, height) = (23, 17);
        let mut ours = Pixmap::new(width, height).unwrap();
        let (w, h) = (width as f32, height as f32);
        resample(&mut ours, &image, (w, h), (0.0, 0.0));
        let mut theirs = Pixmap::new(width, height).unwrap();
        let scale = Transform::from_scale(w / 7.0, h / 5.0);
        theirs.draw_pixmap(0, 0, image.as_ref(), &smooth(), scale, None);
        // Two source pixels in from the edge, beyond which each repeats the edge its own way.
        for y in 7..height - 7 {
            for x in 7..width - 7 {
                let (a, b) = (ours.pixel(x, y).unwrap(), theirs.pixel(x, y).unwrap());
                for (a, b) in [
                    (a.red(), b.red()),
                    (a.green(), b.green()),
                    (a.blue(), b.blue()),
                ] {
                    assert!(a.abs_diff(b) <= 2, "{a} and {b} at {x}, {y}");
                }
            }
        }
    }

    #[test]
    fn what_was_drawn_is_kept_until_it_is_too_much() {
        let mut page = blank();
        let setter = Typesetter::new(Fonts::bundled());
        let shaped = setter.shape("abc", &grind_core::style::TextStyle::default());
        page.ops.push(Op::Text {
            x: 10.0,
            y: 30.0,
            face: shaped.face,
            size: shaped.size,
            glyphs: shaped.glyphs,
            text: "abc".into(),
            color: Rgb::BLACK,
            mark: crate::ops::Mark::Decoration,
        });
        page.ops.push(Op::Image {
            x: 0.0,
            y: 0.0,
            width: 2.0,
            height: 2.0,
            mime: "image/png".into(),
            data: std::sync::Arc::new(png(1, &[0xFF])),
            crop: [0.0; 4],
            mark: crate::ops::Mark::Decoration,
            at: None,
        });
        let mut raster = Rasteriser::default();
        let first = raster.render(&page, setter.fonts(), 1.0);
        let made = (raster.masks.len(), raster.pictures.len());
        let bytes: usize = raster
            .masks
            .values()
            .flatten()
            .map(|m| m.alpha.len() + 32)
            .sum();
        assert_eq!(
            (made, raster.held.bytes(), raster.pictured.bytes()),
            ((3, 1), bytes, 48)
        );
        assert_eq!(first, raster.render(&page, setter.fonts(), 1.0));
        assert_eq!(
            (raster.masks.len(), raster.pictures.len()),
            made,
            "drawn from what is kept"
        );
        raster.held = Held::of(33 << 20);
        raster.pictured = Held::of(129 << 20);
        let _ = raster.render(&page, setter.fonts(), 2.0);
        assert_eq!(
            (raster.masks.len(), raster.pictures.len()),
            made,
            "the larger ones alone"
        );
        raster.held = Held::of(31 << 20);
        raster.pictured = Held::of(127 << 20);
        let _ = raster.render(&page, setter.fonts(), 1.0);
        assert_eq!(
            (raster.masks.len(), raster.pictures.len()),
            (6, 2),
            "both sizes fit"
        );
    }

    #[test]
    fn a_page_too_large_for_memory_is_one_pixel() {
        let page = Page {
            width: 1e9,
            height: 1e9,
            ..blank()
        };
        let raster = render(&page, &Fonts::bundled(), 1.0);
        assert_eq!((raster.width, raster.height, raster.rgba.len()), (1, 1, 4));
    }

    #[test]
    fn a_page_is_white_paper_at_its_size_times_the_scale() {
        let raster = render(&blank(), &Fonts::bundled(), 2.0);
        assert_eq!((raster.width, raster.height), (200, 100));
        assert_eq!(raster.rgba.len(), 200 * 100 * 4);
        assert!(raster.rgba.chunks(4).all(|p| p == [255, 255, 255, 255]));
    }

    #[test]
    fn a_rect_and_a_line_are_drawn_where_they_are() {
        let mut page = blank();
        page.ops.push(Op::Rect {
            x: 10.0,
            y: 10.0,
            width: 20.0,
            height: 10.0,
            color: Rgb(255, 0, 0),
        });
        page.ops.push(Op::Line {
            from: (50.0, 25.0),
            to: (90.0, 25.0),
            width: 2.0,
            color: Rgb::BLACK,
        });
        let raster = render(&page, &Fonts::bundled(), 1.0);
        assert_eq!(raster.pixel(20, 15), [255, 0, 0, 255]);
        assert_eq!(raster.pixel(5, 5), [255, 255, 255, 255]);
        assert!(dark(&raster, 70, 25));
        assert!(!dark(&raster, 70, 35));
    }

    #[test]
    fn a_shade_goes_from_one_colour_to_the_other() {
        let mut page = blank();
        page.ops.push(Op::Shade {
            x: 10.0,
            y: 10.0,
            width: 80.0,
            height: 10.0,
            left: Rgb(0, 0, 200),
            right: Rgb(200, 0, 0),
        });
        let raster = render(&page, &Fonts::bundled(), 1.0);
        let red = |x| raster.pixel(x, 15)[0];
        assert!(red(11) < 10 && (90..=110).contains(&red(50)) && red(88) > 190);
        assert_eq!(raster.pixel(5, 15), [255, 255, 255, 255]);
    }

    #[test]
    fn text_is_inked_on_its_baseline_and_nowhere_else() {
        let setter = Typesetter::new(Fonts::bundled());
        let style = grind_core::style::TextStyle::default();
        let shaped = setter.shape("MMMM", &style);
        let mut page = blank();
        page.ops.push(Op::Text {
            x: 10.0,
            y: 30.0,
            face: shaped.face,
            size: shaped.size,
            glyphs: shaped.glyphs,
            text: "MMMM".into(),
            color: Rgb::BLACK,
            mark: crate::ops::Mark::Decoration,
        });
        let raster = render(&page, setter.fonts(), 1.0);
        let inked = |x0: u32, y0: u32, x1: u32, y1: u32| {
            (y0..y1)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .filter(|&(x, y)| dark(&raster, x, y))
                .count()
        };
        assert!(
            inked(10, 20, 50, 31) > 40,
            "the capitals between cap height and baseline"
        );
        assert_eq!(inked(0, 0, 100, 18), 0, "nothing above them");
        assert_eq!(inked(60, 0, 100, 50), 0, "nothing after them");
    }

    #[test]
    fn the_same_page_rasterises_to_the_same_pixels() {
        let app = App::new();
        app.insert(0, BlockKind::Heading { level: 1 }, "Preview")
            .unwrap();
        let setter = Typesetter::new(Fonts::bundled());
        let doc = typeset(&app, &setter, &Options::default());
        let a = render(&doc.pages[0], setter.fonts(), 1.0);
        assert_eq!(a, render(&doc.pages[0], setter.fonts(), 1.0));
        assert!(a.png().starts_with(b"\x89PNG"));
    }

    /// A red square in an SVG, drawn into a box: the box is red in the preview and in the PDF a
    /// renderer reads back, and outside it the page is white.
    #[test]
    fn an_svg_picture_is_drawn_in_its_box_in_the_preview_and_the_pdf() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#ff0000"/></svg>"##;
        let mut page = blank();
        page.ops.push(Op::Image {
            x: 20.0,
            y: 10.0,
            width: 30.0,
            height: 30.0,
            mime: "image/svg+xml".into(),
            data: std::sync::Arc::new(svg.to_vec()),
            crop: [0.0; 4],
            mark: crate::ops::Mark::Decoration,
            at: None,
        });
        let fonts = Fonts::bundled();
        let raster = render(&page, &fonts, 1.0);
        assert_eq!(raster.pixel(35, 25), [255, 0, 0, 255]);
        assert_eq!(raster.pixel(5, 5), [255, 255, 255, 255]);

        let doc = crate::ops::Document {
            continuous: false,
            pages: vec![page.into()],
            outline: vec![],
            structure: vec![],
            keys: vec![],
            cut: None,
        };
        let bytes = crate::pdf::write(&doc, &fonts, &crate::pdf::Metadata::default()).unwrap();
        let pdf = hayro::hayro_syntax::Pdf::new(bytes).unwrap();
        let theirs = hayro::render(
            &pdf.pages()[0],
            &hayro::RenderCache::new(),
            &hayro::hayro_interpret::InterpreterSettings::default(),
            &hayro::RenderSettings::default(),
            &hayro::PixmapSettings {
                bg_color: hayro::vello_cpu::color::palette::css::WHITE,
                ..hayro::PixmapSettings::default()
            },
        );
        let at = |x: usize, y: usize| {
            let i = (y * theirs.width() as usize + x) * 4;
            theirs.data_as_u8_slice()[i..i + 3].to_vec()
        };
        assert_eq!(at(35, 25), vec![255, 0, 0]);
        assert_eq!(at(5, 5), vec![255, 255, 255]);
    }

    /// A picture cut to its middle, red between blue and green: its box is red alone, edge to
    /// edge, in the preview and in the PDF a renderer reads back; a negative cut leaves the
    /// picture smaller and room beside it.
    #[test]
    fn a_cropped_picture_shows_what_is_left_in_its_box_in_the_preview_and_the_pdf() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="10" height="20" fill="#0000ff"/><rect x="10" width="20" height="20" fill="#ff0000"/><rect x="30" width="10" height="20" fill="#00ff00"/></svg>"##;
        let picture = |x: f32, width: f32, crop: [f32; 4]| Op::Image {
            x,
            y: 10.0,
            width,
            height: 20.0,
            mime: "image/svg+xml".into(),
            data: std::sync::Arc::new(svg.to_vec()),
            crop,
            mark: crate::ops::Mark::Decoration,
            at: None,
        };
        let mut page = blank();
        page.ops.push(picture(10.0, 40.0, [0.0, 0.25, 0.0, 0.25]));
        page.ops.push(picture(60.0, 50.0, [0.0, -0.25, 0.0, 0.0]));
        let fonts = Fonts::bundled();
        let raster = render(&page, &fonts, 1.0);
        let red = [255, 0, 0, 255];
        for x in [11, 30, 48] {
            assert_eq!(raster.pixel(x, 20), red, "at {x}");
        }
        assert_eq!(
            raster.pixel(8, 20),
            [255, 255, 255, 255],
            "nothing outside the box"
        );
        assert_eq!(
            raster.pixel(52, 20),
            [255, 255, 255, 255],
            "nothing outside the box"
        );
        assert_eq!(
            raster.pixel(65, 20),
            [0, 0, 255, 255],
            "uncut, at its scale"
        );
        assert_eq!(raster.pixel(98, 20), [0, 255, 0, 255]);
        assert_eq!(
            raster.pixel(105, 20),
            [255, 255, 255, 255],
            "the room it adds"
        );

        let doc = crate::ops::Document {
            continuous: false,
            pages: vec![page.into()],
            outline: vec![],
            structure: vec![],
            keys: vec![],
            cut: None,
        };
        let bytes = crate::pdf::write(&doc, &fonts, &crate::pdf::Metadata::default()).unwrap();
        let pdf = hayro::hayro_syntax::Pdf::new(bytes).unwrap();
        let theirs = hayro::render(
            &pdf.pages()[0],
            &hayro::RenderCache::new(),
            &hayro::hayro_interpret::InterpreterSettings::default(),
            &hayro::RenderSettings::default(),
            &hayro::PixmapSettings {
                bg_color: hayro::vello_cpu::color::palette::css::WHITE,
                ..hayro::PixmapSettings::default()
            },
        );
        let at = |x: usize, y: usize| {
            let i = (y * theirs.width() as usize + x) * 4;
            theirs.data_as_u8_slice()[i..i + 3].to_vec()
        };
        for x in [11, 30, 48] {
            assert_eq!(at(x, 20), vec![255, 0, 0], "at {x}");
        }
        assert_eq!(at(8, 20), vec![255, 255, 255]);
        assert_eq!(at(52, 20), vec![255, 255, 255]);
        assert_eq!(at(65, 20), vec![0, 0, 255]);
        assert_eq!(at(98, 20), vec![0, 255, 0]);
        assert_eq!(at(105, 20), vec![255, 255, 255]);
    }

    /// The preview is the PDF: our raster of a page against `hayro`'s raster of the PDF we
    /// wrote of it. Antialiasing differs between any two rasterisers, so the claim is that
    /// almost every pixel agrees closely, not that every one does.
    #[test]
    fn the_preview_agrees_with_a_pdf_renderer_reading_our_pdf() {
        let app = App::new();
        app.insert(0, BlockKind::Heading { level: 1 }, "Grind on paper")
            .unwrap();
        app.insert(
            1,
            BlockKind::Paragraph,
            // ☿ is in none of the run's face, drawn from a fallback in both.
            &"Office affine fjord — ÄÖÜ ☿. ".repeat(30),
        )
        .unwrap();
        app.insert(2, BlockKind::bullet(1), "an item").unwrap();
        let setter = Typesetter::new(Fonts::bundled());
        let doc = typeset(&app, &setter, &Options::default());
        let ours = render(&doc.pages[0], setter.fonts(), 1.0);
        let bytes =
            crate::pdf::write(&doc, setter.fonts(), &crate::pdf::Metadata::default()).unwrap();

        let pdf = hayro::hayro_syntax::Pdf::new(bytes).unwrap();
        let page = &pdf.pages()[0];
        let theirs = hayro::render(
            page,
            &hayro::RenderCache::new(),
            &hayro::hayro_interpret::InterpreterSettings::default(),
            // Outline against outline: hinting snaps hayro's glyphs to the pixel grid, and a
            // cached glyph is reused at a rounded position; this preview does neither.
            &hayro::RenderSettings {
                hinting: false,
                glyph_caching: false,
                ..hayro::RenderSettings::default()
            },
            &hayro::PixmapSettings {
                bg_color: hayro::vello_cpu::color::palette::css::WHITE,
                ..hayro::PixmapSettings::default()
            },
        );
        assert_eq!(
            (u32::from(theirs.width()), u32::from(theirs.height())),
            (ours.width, ours.height)
        );
        let theirs = theirs.data_as_u8_slice();
        let pixels = (ours.width * ours.height) as usize;
        let apart = (0..pixels)
            .filter(|&i| (0..3).any(|c| ours.rgba[i * 4 + c].abs_diff(theirs[i * 4 + c]) > 96))
            .count();
        let inked = (0..pixels).filter(|&i| ours.rgba[i * 4] < 128).count();
        assert!(inked > 2000, "there is text to compare: {inked}");
        // Measured at none apart on the day this was written; one in a hundred leaves room for
        // either rasteriser's antialiasing to change, and none for a glyph in the wrong place.
        assert!(apart * 100 < inked, "{apart} pixels apart of {inked} inked");
    }

    /// A shape, or what one is clipped to or masked by, further out than the rasteriser can
    /// follow: the picture is the box of one nothing reads.
    #[test]
    fn a_picture_past_the_rasterisers_reach_is_its_box() {
        let is_box = |body: &str| {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9">{body}</svg>"#
            );
            let mut out = Pixmap::new(9, 9).unwrap();
            let fonts = Fonts::default();
            draw_picture(&mut out, svg.as_bytes(), "image/svg+xml", [0.0; 4], &fonts);
            let mut boxed = Pixmap::new(9, 9).unwrap();
            boxed.fill(placeholder());
            out == boxed
        };
        let shape = |far: &str| format!(r#"<path d="M0 0L{far} 0L0 9Z"/>"#);
        assert!(!is_box(&shape("900000")));
        assert!(is_box(&shape("1100000")));
        let larger = format!("<g transform=\"scale(99)\">{}</g>", shape("90000"));
        assert!(is_box(&larger));
        for (tag, by) in [("clipPath", "clip-path"), ("mask", "mask")] {
            let within = |far: &str| {
                let shape = shape(far);
                format!(
                    r#"<{tag} id="c">{shape}</{tag}><g {by}="url(#c)"><path d="M0 0L9 9L0 9Z"/></g>"#
                )
            };
            assert!(!is_box(&within("900000")), "{tag}");
            assert!(is_box(&within("1100000")), "{tag}");
        }
    }
}
