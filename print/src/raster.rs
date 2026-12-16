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
    held: usize,
    /// Bytes of pictures held, which past [`Rasteriser::PICTURES`] are dropped: on their own,
    /// since a few large pictures would otherwise push every glyph out with them.
    pictured: usize,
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
        let Some(mut pixmap) = Pixmap::new(width, height) else {
            return Raster {
                width,
                height,
                rgba: vec![255; (width * height * 4) as usize],
            };
        };
        pixmap.fill(tiny_skia::Color::WHITE);
        let scaled = Transform::from_scale(scale, scale);
        for op in &page.ops {
            self.draw(&mut pixmap, op, fonts, scaled);
        }
        Raster {
            width,
            height,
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
            let made = Pixmap::new(width, height).map(|mut out| {
                // The whole picture, so much bigger and so far up and left that what is left
                // of it fills the box.
                let [top, right, bottom, left] = crop;
                let w = width as f32 / (1.0 - left - right).max(0.01);
                let h = height as f32 / (1.0 - top - bottom).max(0.01);
                let (dx, dy) = (-left * w, -top * h);
                let whole = ((w.round() as u32).max(1), (h.round() as u32).max(1));
                let fit =
                    |iw: f32, ih: f32| Transform::from_scale(w / iw, h / ih).post_translate(dx, dy);
                match mime {
                    "image/svg+xml" => {
                        if let Some(tree) = crate::svg::tree(data, fonts) {
                            let size = tree.size();
                            let at = fit(size.width(), size.height());
                            resvg::render(&tree, at, &mut out.as_mut());
                        }
                    }
                    "image/png" => {
                        if let Ok(image) = Pixmap::decode_png(data) {
                            resample(&mut out, &shrunk(image, whole), (w, h), (dx, dy));
                        }
                    }
                    mime if crate::metafile::is_metafile(mime) => {
                        match crate::metafile::read(data, fonts) {
                            Some(metafile) => {
                                let (sx, sy) =
                                    (w / metafile.width as f32, h / metafile.height as f32);
                                for layer in &metafile.layers {
                                    match layer {
                                        crate::metafile::Layer::Svg(svg) => {
                                            if let Some(tree) = crate::svg::tree(svg, fonts) {
                                                let size = tree.size();
                                                let at = fit(size.width(), size.height());
                                                resvg::render(&tree, at, &mut out.as_mut());
                                            }
                                        }
                                        crate::metafile::Layer::Bitmap(bitmap) => {
                                            let image = match bitmap.mime {
                                                "image/png" => {
                                                    Pixmap::decode_png(&bitmap.data).ok()
                                                }
                                                mime => decoded(mime, &bitmap.data),
                                            };
                                            let Some(image) = image else {
                                                continue;
                                            };
                                            let (bw, bh) = (
                                                bitmap.width as f32 * sx,
                                                bitmap.height as f32 * sy,
                                            );
                                            let at = Transform::from_scale(
                                                bw / image.width() as f32,
                                                bh / image.height() as f32,
                                            )
                                            .post_translate(
                                                dx + bitmap.x as f32 * sx,
                                                dy + bitmap.y as f32 * sy,
                                            );
                                            out.draw_pixmap(
                                                0,
                                                0,
                                                image.as_ref(),
                                                &smooth(),
                                                at,
                                                None,
                                            );
                                        }
                                    }
                                }
                            }
                            None => out.fill(placeholder()),
                        }
                    }
                    "image/jpeg" | "image/jpg" | "image/gif" => match decoded(mime, data) {
                        Some(image) => {
                            resample(&mut out, &shrunk(image, whole), (w, h), (dx, dy));
                        }
                        None => out.fill(placeholder()),
                    },
                    // A picture nothing here reads is its box, in the grey a viewer uses for a
                    // picture still loading; the PDF carries it as it is.
                    _ => out.fill(placeholder()),
                }
                out
            });
            if self.pictured > Self::PICTURES {
                self.pictures.clear();
                self.pictured = 0;
            }
            self.pictured += made.as_ref().map_or(0, |made| made.data().len()) + 32;
            self.pictures.insert(key, made);
        }
        self.pictures.get(&key)?.as_ref()
    }

    /// Count `bytes` more coverage held, dropping all of it first when that is past the ceiling.
    fn keep(&mut self, bytes: usize) {
        if self.held > Self::CEILING {
            self.masks.clear();
            self.held = 0;
        }
        self.held += bytes + 32;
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
                let (left, top) = (
                    bounds.left().floor() as i32 - 1,
                    bounds.top().floor() as i32 - 1,
                );
                let width = u32::try_from(bounds.right().ceil() as i32 + 1 - left).ok()?;
                let height = u32::try_from(bounds.bottom().ceil() as i32 + 1 - top).ok()?;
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
            self.keep(made.as_ref().map_or(0, |made| made.alpha.len()));
            self.masks.insert(key, made);
        }
        self.masks.get(&key)?.as_ref()
    }
}

/// A line thinner than a pixel is drawn one pixel wide — tiny-skia's hairline, width zero — as
/// PDF viewers draw one, rather than as a faint grey: a Writer `double` border's lines are 0.06 pt
/// each.
fn hairline(width: f32, scaled: Transform) -> f32 {
    if width * scaled.sx < 1.0 { 0.0 } else { width }
}

fn paint(color: Rgb) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.0, color.1, color.2, 255);
    paint.anti_alias = true;
    paint
}

impl Rasteriser {
    fn draw(&mut self, pixmap: &mut Pixmap, op: &Op, fonts: &Fonts, scaled: Transform) {
        match op {
            // Nothing to draw: a PDF annotates it.
            Op::Link { .. } => {}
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
                    let (across, x_phase) = quarters((pen + glyph.x_offset) * scaled.sx);
                    let (down, y_phase) = quarters((*y - glyph.y_offset) * scaled.sy);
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
                let left = (*x * scaled.sx).round() as i32;
                let top = (*y * scaled.sy).round() as i32;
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
            if total.abs() > f32::EPSILON {
                for weight in &mut weights {
                    *weight /= total;
                }
            }
            (first, weights)
        })
        .collect()
}

/// The Mitchell–Netravali cubic with B = C = 1/3, zero from 2 out.
fn mitchell(x: f32) -> f32 {
    let x = x.abs();
    if x < 1.0 {
        (7.0 * x * x * x - 12.0 * x * x + 16.0 / 3.0) / 6.0
    } else if x < 2.0 {
        (-7.0 / 3.0 * x * x * x + 12.0 * x * x - 20.0 * x + 32.0 / 3.0) / 6.0
    } else {
        0.0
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

/// A JPEG's or a GIF's pixels, or `None` for bytes that do not decode as one.
fn decoded(mime: &str, data: &[u8]) -> Option<Pixmap> {
    if mime == "image/gif" {
        gif(data)
    } else {
        jpeg(data)
    }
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
        // Straight alpha, which a pixmap holds premultiplied.
        let alpha = u32::from(pixel[3]);
        for c in 0..3 {
            canvas[at + c] = ((u32::from(pixel[c]) * alpha + 127) / 255) as u8;
        }
        canvas[at + 3] = pixel[3];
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
            let face = fonts.face(face);
            skrifa::FontRef::from_index(face.bytes(), face.index)
                .ok()
                .map_or(1000.0, |font| {
                    f32::from(font.head().map_or(1000, |h| h.units_per_em()))
                })
        })
    }

    fn outline(&mut self, fonts: &Fonts, face: FaceId, glyph: u32) -> Option<&tiny_skia::Path> {
        self.paths
            .entry((face, glyph))
            .or_insert_with(|| {
                let face = fonts.face(face);
                let font = skrifa::FontRef::from_index(face.bytes(), face.index).ok()?;
                let outlines = font.outline_glyphs();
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
            start: None,
            end: None,
        }
    }

    fn dark(raster: &Raster, x: u32, y: u32) -> bool {
        raster.pixel(x, y)[0] < 128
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
}
