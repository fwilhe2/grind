// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Device-independent bitmaps, the masks an icon is drawn with, and clips over a bitmap.

use super::{Bytes, Rgb};

/// The part of a bitmap a record copies: `x`, `y`, `width` and `height` in its pixels, from
/// its top-left corner when `from_top`, else — as `StretchDIBits` counts in a bottom-up DIB —
/// from its bottom-left.
#[derive(Clone, Copy, Debug)]
pub(super) struct Source {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) from_top: bool,
}

/// A bitmap read out of a DIB: its pixels, or the JPEG or PNG it carries whole.
pub(super) enum Dib {
    Pixels(tiny_skia::Pixmap),
    Encoded(&'static str, Vec<u8>),
}

impl Dib {
    /// Only the part `source` copies, when it is within the bitmap and less than all of it.
    pub(super) fn cut(self, source: Option<Source>) -> Self {
        let (Dib::Pixels(pixels), Some(source)) = (&self, source) else {
            return self;
        };
        let y = if source.from_top {
            Some(source.y)
        } else {
            source
                .y
                .checked_add(source.height)
                .and_then(|top| (pixels.height() as i32).checked_sub(top))
        };
        y.and_then(|y| {
            let (width, height) = (
                source.width.try_into().ok()?,
                source.height.try_into().ok()?,
            );
            let part = tiny_skia::IntRect::from_xywh(source.x, y, width, height)?;
            let all = tiny_skia::IntRect::from_xywh(0, 0, pixels.width(), pixels.height())?;
            // `clone_rect` would copy what there is of a part that reaches past the bitmap.
            all.contains(&part).then(|| pixels.clone_rect(part))?
        })
        .map_or(self, Dib::Pixels)
    }

    /// As a picture's MIME type and bytes.
    pub(super) fn encoded(self) -> Option<(&'static str, Vec<u8>)> {
        match self {
            Dib::Pixels(pixels) => Some(("image/png", pixels.encode_png().ok()?)),
            Dib::Encoded(mime, data) => Some((mime, data)),
        }
    }
}

/// `pixels` made transparent where `mask`, stretched over it, is light.
pub(super) fn masked(pixels: &mut tiny_skia::Pixmap, mask: &tiny_skia::Pixmap) {
    let (width, height) = (pixels.width(), pixels.height());
    let (mw, mh) = (mask.width(), mask.height());
    let source = mask.data();
    for (index, pixel) in pixels
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (x, y) = (index as u32 % width, index as u32 / width);
        let along =
            |at: u32, of: u32, to: u32| (u64::from(at) * u64::from(to) / u64::from(of)) as usize;
        let at = (along(y, height, mh) * mw as usize + along(x, width, mw)) * 4;
        let light = source
            .get(at..at + 3)
            .is_some_and(|rgb| rgb.iter().map(|c| u32::from(*c)).sum::<u32>() > 3 * 127);
        if light {
            *pixel = [0, 0, 0, 0];
        }
    }
}

/// A PNG drawn into `rect` made transparent outside every path of `chain` (path data in the
/// picture's units), or `None` when it does not decode or a path is out of the rasteriser's reach.
/// An even-odd path is the holes in the whole.
pub(super) fn clipped(png: &[u8], rect: [f64; 4], chain: &[(&str, bool)]) -> Option<Vec<u8>> {
    let mut pixels = tiny_skia::Pixmap::decode_png(png).ok()?;
    let (width, height) = (pixels.width(), pixels.height());
    let to_pixels = tiny_skia::Transform::from_translate(-rect[0] as f32, -rect[1] as f32)
        .post_scale(
            width as f32 / rect[2] as f32,
            height as f32 / rect[3] as f32,
        );
    for (d, evenodd) in chain {
        let path = if *evenodd {
            path_of(&(super::around(rect) + d))?
        } else {
            path_of(d)?
        };
        if crate::raster::too_far(path.bounds(), to_pixels) {
            return None;
        }
        let mut mask = tiny_skia::Mask::new(width, height)?;
        let rule = if *evenodd {
            tiny_skia::FillRule::EvenOdd
        } else {
            tiny_skia::FillRule::Winding
        };
        // Cut-outs side by side would each leave a seam where they meet if smoothed.
        mask.fill_path(&path, rule, !*evenodd, to_pixels);
        pixels.apply_mask(&mask);
    }
    pixels.encode_png().ok()
}

/// Path data as this module writes it — `M`, `L`, `C` and `Z` with plain numbers — as a path.
pub(super) fn path_of(d: &str) -> Option<tiny_skia::Path> {
    let mut builder = tiny_skia::PathBuilder::new();
    let mut numbers: Vec<f32> = Vec::new();
    let mut command = ' ';
    for token in d.split_whitespace() {
        let mut rest = token;
        while let Some(first) = rest.chars().next()
            && first.is_ascii_alphabetic()
        {
            command = first;
            if first == 'Z' {
                builder.close();
            }
            rest = &rest[1..];
        }
        if let Ok(value) = rest.parse::<f32>() {
            numbers.push(value);
            match (command, numbers.as_slice()) {
                ('M', [x, y]) => builder.move_to(*x, *y),
                ('L', [x, y]) => builder.line_to(*x, *y),
                ('C', [a, b, c, d, e, f]) => builder.cubic_to(*a, *b, *c, *d, *e, *f),
                _ => continue,
            }
            numbers.clear();
        }
    }
    builder.finish()
}

/// A device-independent bitmap — a `BITMAPINFOHEADER` or `BITMAPCOREHEADER`, its colour table
/// and its rows, the bits after the table unless given apart — or the JPEG or PNG it carries
/// whole. `None` for compression this does not read (RLE).
pub(super) fn dib(info: &[u8], bits: Option<&[u8]>) -> Option<Dib> {
    /// More pixels than this are not worth their memory.
    const MOST: u64 = 64 << 20;
    let b = Bytes(info);
    let size = b.u32(0)? as usize;
    let (width, height, depth, compression, colors, table) = if size == 12 {
        (
            i32::from(b.u16(4)?),
            i32::from(b.u16(6)?),
            b.u16(10)?,
            0,
            0,
            3,
        )
    } else {
        (
            b.i32(4)?,
            b.i32(8)?,
            b.u16(14)?,
            b.u32(16)?,
            b.u32(32)? as usize,
            4,
        )
    };
    let colors = match (colors, depth) {
        (0, 1 | 4 | 8) => 1 << depth,
        (n, _) => n.min(256),
    };
    let masks = if compression == 3 && size == 40 {
        12
    } else {
        0
    };
    let table_at = size + masks;
    let bits_at = table_at + colors * table;
    let bits = match bits {
        Some(bits) => bits,
        None => info.get(bits_at..)?,
    };
    match compression {
        4 => return Some(Dib::Encoded("image/jpeg", bits.to_vec())),
        5 => return Some(Dib::Encoded("image/png", bits.to_vec())),
        0 | 3 => {}
        _ => return None,
    }
    let (w, h) = (width.unsigned_abs(), height.unsigned_abs());
    if !(1..=MOST).contains(&(u64::from(w) * u64::from(h))) {
        return None;
    }
    let palette: Vec<Rgb> = (0..colors)
        .map_while(|i| rgb_at(info, table_at + i * table))
        .collect();
    // `BI_BITFIELDS`' masks follow the first 40 bytes, whether the header says it is longer or not.
    let fields = match (compression, b.u32(40), b.u32(44), b.u32(48)) {
        (3, Some(red), Some(green), Some(blue)) => [red, green, blue],
        _ if depth == 16 => [0x7C00, 0x03E0, 0x001F],
        _ => [0xFF_0000, 0xFF00, 0xFF],
    };
    let channel = |value: u32, mask: u32| {
        let all = u64::from(mask);
        (u64::from(value & mask) * 255)
            .checked_div(all)
            .unwrap_or(0) as u8
    };
    let of_value = |value: u32| {
        let [red, green, blue] = fields.map(|mask| channel(value, mask));
        Rgb(red, green, blue)
    };
    let stride = (w as usize * usize::from(depth)).div_ceil(32) * 4;
    let mut rows: Vec<&[u8]> = (0..h as usize)
        .map(|row| bits.get(row * stride..(row + 1) * stride))
        .collect::<Option<_>>()?;
    // Bottom-up unless the height is negative.
    if height > 0 {
        rows.reverse();
    }
    let mut out = Vec::with_capacity(w as usize * h as usize * 4);
    for row in rows {
        for x in 0..w as usize {
            let Rgb(red, green, blue) = match depth {
                1 | 4 | 8 => {
                    let depth = usize::from(depth);
                    let from_left = x % (8 / depth) + 1;
                    let index = usize::from(row[x * depth / 8]) >> (8 - depth * from_left);
                    let index = index % (1 << depth);
                    *palette.get(index).unwrap_or(&Rgb::BLACK)
                }
                16 => of_value(u32::from(Bytes(row).u16(x * 2)?)),
                24 => rgb_at(row, x * 3)?,
                32 => of_value(Bytes(row).u32(x * 4)?),
                _ => return None,
            };
            out.extend([red, green, blue, 255]);
        }
    }
    let size = tiny_skia::IntSize::from_wh(w, h)?;
    tiny_skia::Pixmap::from_vec(out, size).map(Dib::Pixels)
}

/// Blue, green and red bytes, as a DIB orders them.
fn rgb_at(bytes: &[u8], at: usize) -> Option<Rgb> {
    let &[blue, green, red] = bytes.get(at..at + 3)? else {
        return None;
    };
    Some(Rgb(red, green, blue))
}
