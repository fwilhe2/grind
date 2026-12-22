// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Windows metafiles: an optional placeable header, then records of a size in 16-bit words.

use super::{Bytes, Canvas, Font, Fonts, Metafile, Object, Source, brush, latin1, pen};

/// How a placeable header starts.
const PLACEABLE: [u8; 4] = [0xD7, 0xCD, 0xC6, 0x9A];

/// A Windows metafile, with or without the placeable header that gives its bounds: records
/// of a size in 16-bit words, a function and parameters, many of them in reverse order.
pub(super) fn wmf(data: &[u8], fonts: &Fonts) -> Option<Metafile> {
    let b = Bytes(data);
    let bounds = if data.starts_with(&PLACEABLE) {
        Some((
            f64::from(b.i16(6)?),
            f64::from(b.i16(8)?),
            f64::from(b.i16(10)?),
            f64::from(b.i16(12)?),
        ))
    } else {
        None
    };
    let mut canvas = Canvas::new(fonts);
    // The window's size, as the records leave it, for a metafile with no bounds of its own.
    let mut size = (0.0, 0.0);
    if let Some((left, top, right, bottom)) = bounds {
        canvas.state.map.window = ((left, top), (right - left, bottom - top));
        size = ((right - left).abs(), (bottom - top).abs());
    }
    for (function, record) in records(data) {
        canvas.state.map.wmf = Some(size);
        wmf_record(&mut canvas, function, &record);
        if bounds.is_none() && function == 0x020C {
            let (width, height) = canvas.state.map.window.1;
            size = (width.abs(), height.abs());
        }
    }
    canvas.finish(size.0, size.1)
}

/// The records after the header, each its function and its parameters, up to the end record or
/// the first that is cut off; none for bytes with no metafile header.
pub(super) fn records(data: &[u8]) -> impl Iterator<Item = (u16, Bytes<'_>)> {
    let placeable = data.starts_with(&PLACEABLE);
    let header = data.get(if placeable { 22 } else { 0 }..).unwrap_or(&[]);
    let mut rest = match header.split_at_checked(18) {
        // A type of 1 or 2, and a header of nine words.
        Some(([1 | 2, 0, 9, 0, ..], rest)) => rest,
        _ => &[],
    };
    std::iter::from_fn(move || {
        let (size, function) = (Bytes(rest).u32(0)? as usize * 2, Bytes(rest).u16(4)?);
        if function == 0 {
            return None;
        }
        let (record, after) = rest.split_at_checked(size)?;
        rest = after;
        Some((function, Bytes(record.get(6..)?)))
    })
}

/// The face a record makes a font of and the text it draws, empty for any other record.
pub(super) fn names(function: u16, r: &Bytes<'_>) -> (String, String) {
    let names = match function {
        0x02FB => font(r).map(|font| (font.face, String::new())),
        0x0521 => text_out(r).map(|(text, _)| (String::new(), text)),
        0x0A32 => ext_text_out(r).map(|(text, _)| (String::new(), text)),
        _ => None,
    };
    names.unwrap_or_default()
}

/// `META_CREATEFONTINDIRECT`'s font.
fn font(r: &Bytes<'_>) -> Option<Font> {
    Some(Font {
        height: f64::from(r.i16(0)?),
        escapement: f64::from(r.i16(4)?),
        weight: i32::from(r.i16(8)?),
        italic: *r.0.get(10)? != 0,
        underline: *r.0.get(11)? != 0,
        family: *r.0.get(17)?,
        face: latin1(r.0.get(18..)?),
    })
}

/// `META_TEXTOUT`'s string, and the word after it.
fn text_out(r: &Bytes<'_>) -> Option<(String, usize)> {
    let count = usize::from(r.u16(0)?);
    let text = latin1(r.0.get(2..2 + count)?);
    Some((text, 1 + count.div_ceil(2)))
}

/// `META_EXTTEXTOUT`'s string, and its advances when it has them: after the rectangle there is
/// with `ETO_OPAQUE` or `ETO_CLIPPED`.
fn ext_text_out(r: &Bytes<'_>) -> Option<(String, Option<Vec<f64>>)> {
    let count = usize::from(r.u16(4)?);
    let at = if r.u16(6)? & 0x6 != 0 { 16 } else { 8 };
    let text = latin1(r.0.get(at..at + count)?);
    let advances = at + count.next_multiple_of(2);
    let advances = (0..count)
        .map(|i| r.i16(advances + i * 2).map(f64::from))
        .collect();
    Some((text, advances))
}

fn wmf_record(canvas: &mut Canvas, function: u16, r: &Bytes<'_>) -> Option<()> {
    let w = |i: usize| r.i16(i * 2).map(f64::from);
    let points = |count: usize, at: usize| -> Option<Vec<(f64, f64)>> {
        (0..count)
            .map(|i| Some((w(at + i * 2)?, w(at + i * 2 + 1)?)))
            .collect()
    };
    let state = &mut canvas.state;
    match function {
        0x001E => canvas.save(),
        0x0127 => canvas.restore(i32::from(r.i16(0)?)),
        0x0106 => state.evenodd = r.u16(0)? != 2,
        0x012E => state.align = u32::from(r.u16(0)?),
        0x0209 => state.text = r.color(0)?,
        0x0201 => state.background = r.color(0)?,
        0x020B => state.map.window.0 = (w(1)?, w(0)?),
        0x020C => state.map.window.1 = (w(1)?, w(0)?),
        0x0214 => canvas.move_to((w(1)?, w(0)?)),
        0x0213 => canvas.line_to((w(1)?, w(0)?)),
        0x012D => {
            let index = usize::from(r.u16(0)?);
            if let Some(Some(object)) = canvas.objects.get(index).cloned() {
                canvas.select(&object);
            }
        }
        0x01F0 => {
            if let Some(slot) = canvas.objects.get_mut(usize::from(r.u16(0)?)) {
                *slot = None;
            }
        }
        0x02FA => {
            let pen = pen(u32::from(r.u16(0)?), w(1)?, r.color(6)?);
            wmf_create(&mut canvas.objects, Object::Pen(pen));
        }
        0x02FC => {
            let brush = brush(u32::from(r.u16(0)?), r.color(2)?);
            wmf_create(&mut canvas.objects, Object::Brush(brush));
        }
        0x02FB => {
            wmf_create(&mut canvas.objects, Object::Font(font(r)?));
        }
        // CreatePalette, CreatePatternBrush, CreateRegion, DIBCreatePatternBrush: a slot each.
        0x00F7 | 0x01F9 | 0x06FF | 0x0142 => wmf_create(&mut canvas.objects, Object::Other),
        0x0324 => {
            let count = usize::from(r.u16(0)?);
            canvas.polygon(&points(count, 1)?);
        }
        0x0325 => {
            let count = usize::from(r.u16(0)?);
            canvas.polyline(&points(count, 1)?);
        }
        0x0538 => {
            let polys = usize::from(r.u16(0)?);
            let mut at = 1 + polys;
            let mut d = String::new();
            for i in 0..polys {
                let count = usize::from(r.u16((1 + i) * 2)?);
                d.push_str(&canvas.data(&points(count, at)?, true));
                at += count * 2;
            }
            canvas.shape(&d, true);
        }
        0x041B | 0x061C => canvas.rectangle((w(3)?, w(2)?), (w(1)?, w(0)?)),
        0x0416 => canvas.clip_rect((w(3)?, w(2)?), (w(1)?, w(0)?)),
        0x0415 => canvas.exclude((w(3)?, w(2)?), (w(1)?, w(0)?)),
        // A region this does not keep: the clip it selects is taken as none.
        0x012C => canvas.state.clip = None,
        0x0418 => canvas.ellipse((w(3)?, w(2)?), (w(1)?, w(0)?)),
        0x0521 => {
            let (text, after) = text_out(r)?;
            canvas.text((w(after + 1)?, w(after)?), &text, None);
        }
        0x0A32 => {
            let (text, dx) = ext_text_out(r)?;
            if r.u16(6)? & 0x2 != 0 {
                let background = canvas.state.background;
                canvas.block((w(4)?, w(5)?), (w(6)?, w(7)?), background);
            }
            canvas.text((w(1)?, w(0)?), &text, dx.as_deref());
        }
        0x061D => {
            let rop = r.u32(0)?;
            let (height, width, y, x) = (w(2)?, w(3)?, w(4)?, w(5)?);
            canvas.pattern(rop, [(x, y), (x + width, y + height)]);
        }
        0x0B41 | 0x0F43 | 0x0940 => wmf_blt(canvas, function, r)?,
        _ => {}
    }
    Some(())
}

/// `META_DIBSTRETCHBLT`, `META_STRETCHDIB` and `META_DIBBITBLT`: a bitmap copied into a
/// rectangle, or with no bitmap a fill by raster operation.
fn wmf_blt(canvas: &mut Canvas, function: u16, r: &Bytes<'_>) -> Option<()> {
    let w = |i: usize| r.i16(i * 2).map(f64::from);
    let rop = r.u32(0)?;
    let i = |at: usize| r.i16(at * 2).map(i32::from);
    // Words after the raster operation: the destination's corner and size, the source's, and
    // where the DIB starts, by function. `META_STRETCHDIB` counts its source as `StretchDIBits`
    // does; the others copy from a device context, from its top.
    let (dest, size, source, dib) = match function {
        0x0F43 => (
            (w(10)?, w(9)?),
            (w(8)?, w(7)?),
            (i(6)?, i(5)?, i(4)?, i(3)?, false),
            22,
        ),
        0x0B41 => (
            (w(9)?, w(8)?),
            (w(7)?, w(6)?),
            (i(5)?, i(4)?, i(3)?, i(2)?, true),
            20,
        ),
        _ => (
            (w(7)?, w(6)?),
            (w(5)?, w(4)?),
            (i(3)?, i(2)?, i(5)?, i(4)?, true),
            16,
        ),
    };
    let (x, y, width, height, from_top) = source;
    let source = Source {
        x,
        y,
        width,
        height,
        from_top,
    };
    let corners = [dest, (dest.0 + size.0, dest.1 + size.1)];
    match r.0.get(dib..) {
        Some(info) if info.len() > 12 => canvas.blit((rop, Some(source)), info, None, corners),
        _ => canvas.pattern(rop, corners),
    }
    Some(())
}

/// A WMF object takes the lowest free slot.
fn wmf_create(objects: &mut Vec<Option<Object>>, object: Object) {
    match objects.iter().position(Option::is_none) {
        Some(at) => objects[at] = Some(object),
        None if objects.len() < 1 << 16 => objects.push(Some(object)),
        None => {}
    }
}
