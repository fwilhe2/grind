// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! **\[GENERIC\]** Colour arithmetic every shell draws with — WCAG contrast, hue-keeping lightness
//! moves, and ODF's automatic ink — so that no two shells disagree about what can be read on what.
//! A colour is `(r, g, b)`; each shell converts at its edge. Nothing here is written into a
//! document.

/// A colour as three bytes, red, green, blue.
pub type Rgb = (u8, u8, u8);

/// WCAG's floor for small text — what a cell's ink has to reach against the ground it sits on.
pub const TEXT: f64 = 4.5;

/// WCAG's floor for a line or a shape a reader has to be able to see.
pub const VISIBLE: f64 = 3.0;

/// A colour parsed from `#rrggbb`, the only form ODF stores (§5.1).
#[must_use]
pub fn parse(hex: &str) -> Option<Rgb> {
    let digits = hex.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some((byte(0)?, byte(2)?, byte(4)?))
}

/// WCAG relative luminance — the perceptual weight of a colour, on 0.0 to 1.0.
#[must_use]
pub fn luminance((r, g, b): Rgb) -> f64 {
    let channel = |value: u8| {
        let v = f64::from(value) / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
}

/// The WCAG contrast ratio between two colours, from 1.0 (identical) to 21.0 (black on white).
#[must_use]
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    let (light, dark) = if a > b { (a, b) } else { (b, a) };
    (light + 0.05) / (dark + 0.05)
}

/// Hue (degrees), saturation and lightness — the space a colour is moved in when it has to
/// stay recognisably itself.
#[must_use]
pub fn hsl((r, g, b): Rgb) -> (f64, f64, f64) {
    let (r, g, b) = (
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = f64::midpoint(max, min);
    if (max - min).abs() < f64::EPSILON {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if (max - r).abs() < f64::EPSILON {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < f64::EPSILON {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

/// [`hsl`]'s inverse.
#[must_use]
pub fn from_hsl(h: f64, s: f64, l: f64) -> Rgb {
    let (h, s, l) = (h.rem_euclid(360.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match h as u32 / 60 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let byte = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (byte(r), byte(g), byte(b))
}

/// `a` moved toward `b` by `t`, from 0 (all `a`) to 1 (all `b`), per channel.
#[must_use]
pub fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let channel = |x: u8, y: u8| (f64::from(x) + (f64::from(y) - f64::from(x)) * t).round() as u8;
    (channel(a.0, b.0), channel(a.1, b.1), channel(a.2, b.2))
}

/// A fill as a dark window draws it. Light fills move toward the page so they do not glare; the
/// document's colour is never changed. Dark fills keep their colour.
#[must_use]
pub fn display_fill(fill: Rgb, page: Rgb, dark: bool) -> Rgb {
    if dark && luminance(fill) > luminance(page) + 0.15 {
        mix(fill, page, 0.4)
    } else {
        fill
    }
}

/// The ink for text the document did not colour, on a ground the document did choose — ODF's
/// automatic colour: the theme's `ink` where it reads, else black or white, whichever reads
/// better. Without the fallback, a dark theme's near-white text on a document's pale heading row
/// is unreadable.
#[must_use]
pub fn automatic_ink(ground: Rgb, ink: Rgb) -> Rgb {
    if contrast(ink, ground) >= TEXT {
        return ink;
    }
    let (black, white) = ((0, 0, 0), (0xff, 0xff, 0xff));
    if contrast(black, ground) > contrast(white, ground) {
        black
    } else {
        white
    }
}

/// The ink for a cell's or a run's text, drawn with `ink` on `page`:
///
/// - No colour of its own, no fill: `ink`.
/// - No colour of its own, on a fill of its own: [`automatic_ink`] on that fill.
/// - A colour of its own on a `dark` page: lifted along its own hue until it reads ([`legible`]).
/// - Anything else: the document's colour, as it is.
#[must_use]
pub fn document_ink(own: Option<Rgb>, fill: Option<Rgb>, page: Rgb, ink: Rgb, dark: bool) -> Rgb {
    match (own, fill) {
        (None, None) => ink,
        (None, Some(fill)) => automatic_ink(fill, ink),
        (Some(own), None) if dark => legible(own, page, TEXT),
        (Some(own), _) => own,
    }
}

/// `color`, moved along its own hue — lighter on a dark ground, darker on a light one — until it
/// reaches `floor` against `ground`. Lightness rather than a blend towards white or black, which
/// would desaturate it. When no lightness on that hue reads, the nearest comes back.
#[must_use]
pub fn legible(color: Rgb, ground: Rgb, floor: f64) -> Rgb {
    if contrast(color, ground) >= floor {
        return color;
    }
    let (h, s, l) = hsl(color);
    let step = if luminance(ground) < 0.5 { 0.02 } else { -0.02 };
    let mut best = color;
    for n in 1..=50 {
        let candidate = from_hsl(h, s, l + step * f64::from(n));
        best = candidate;
        if contrast(candidate, ground) >= floor {
            break;
        }
    }
    best
}

/// How long a change stays lit after an undo or a redo, in milliseconds.
pub const FLASH_MS: u64 = 900;

/// How strong the light over a just-undone change is, `ms` after it landed: full for a moment,
/// then easing out to nothing at [`FLASH_MS`]. `None` once it is over, so a shell stops its timer.
#[must_use]
pub fn flash(ms: u64) -> Option<f64> {
    const HOLD: u64 = 250;
    if ms >= FLASH_MS {
        return None;
    }
    let t = ms.saturating_sub(HOLD) as f64 / (FLASH_MS - HOLD) as f64;
    Some(1.0 - t * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mix_moves_from_one_colour_toward_the_other() {
        let (black, white) = ((0, 0, 0), (255, 255, 255));
        assert_eq!(mix(black, white, 0.0), black);
        assert_eq!(mix(black, white, 1.0), white);
        assert_eq!(mix(black, white, 0.2), (51, 51, 51));
        assert_eq!(mix(black, white, 7.0), white, "clamped");
    }

    #[test]
    fn a_documents_ink_follows_the_four_rules() {
        let (page, ink) = (DARK, WHITE);
        let navy = (0x00, 0x1f, 0x3f);
        let silver = (0xdd, 0xdd, 0xdd);
        assert_eq!(
            document_ink(None, None, page, ink, true),
            ink,
            "the page's own"
        );
        assert_eq!(
            document_ink(None, Some(silver), page, ink, true),
            BLACK,
            "automatic on a pale fill, even on a dark page"
        );
        let lifted = document_ink(Some(navy), None, page, ink, true);
        assert!(
            contrast(lifted, page) >= TEXT,
            "the navy reads on the dark page"
        );
        assert_eq!(
            hsl(lifted).0.round(),
            hsl(navy).0.round(),
            "and is still navy"
        );
        assert_eq!(
            document_ink(Some(navy), Some(silver), page, ink, true),
            navy,
            "on its own fill, the document's decision"
        );
        assert_eq!(
            document_ink(Some(navy), None, WHITE, BLACK, false),
            navy,
            "on a light page, as it is"
        );
    }

    const WHITE: Rgb = (0xff, 0xff, 0xff);
    const BLACK: Rgb = (0, 0, 0);
    /// Adwaita's dark view background, roughly — the ground a dark GNOME sheet is drawn on.
    const DARK: Rgb = (0x1e, 0x1e, 0x1e);

    #[test]
    fn contrast_is_wcags() {
        assert!((contrast(BLACK, WHITE) - 21.0).abs() < 1e-9);
        assert!((contrast(WHITE, WHITE) - 1.0).abs() < 1e-9);
        assert_eq!(parse("#0074d9"), Some((0x00, 0x74, 0xd9)));
        assert_eq!(parse("navy"), None);
    }

    #[test]
    fn hsl_round_trips() {
        for color in [
            (0x00, 0x74, 0xd9),
            (0xff, 0x41, 0x36),
            (0x3d, 0x99, 0x70),
            (0x80, 0x80, 0x80),
        ] {
            let (h, s, l) = hsl(color);
            let back = from_hsl(h, s, l);
            let near = |a: u8, b: u8| a.abs_diff(b) <= 1;
            assert!(near(back.0, color.0) && near(back.1, color.1) && near(back.2, color.2));
        }
    }

    /// The theme's ink where it reads; black or white where the document's own fill makes it not.
    #[test]
    fn automatic_ink_reads_on_whatever_ground_the_document_chose() {
        let light_ink = (0xee, 0xee, 0xee);
        let silver = (0xdd, 0xdd, 0xdd);
        assert_eq!(automatic_ink(DARK, light_ink), light_ink);
        assert_eq!(automatic_ink(silver, light_ink), BLACK);
        assert_eq!(automatic_ink((0x00, 0x1f, 0x3f), BLACK), WHITE);
    }

    /// Every colour a document can pick from the suite's palette reads on a dark sheet once it is
    /// lifted — and keeps its hue doing so.
    #[test]
    fn every_palette_colour_is_lifted_until_it_reads_on_a_dark_sheet() {
        for (name, hex) in crate::style::PALETTE {
            let color = parse(hex).unwrap();
            let lifted = legible(color, DARK, TEXT);
            assert!(
                contrast(lifted, DARK) >= TEXT,
                "{name} lifted to {lifted:?} still does not read"
            );
            if contrast(color, DARK) >= TEXT {
                assert_eq!(lifted, color, "{name} already read and was moved anyway");
            } else if hsl(color).1 > 0.1 {
                let hue = |c: Rgb| hsl(c).0;
                let turned = (hue(lifted) - hue(color)).abs();
                assert!(turned.min(360.0 - turned) < 12.0, "{name} changed hue");
            }
        }
    }

    #[test]
    fn only_six_hex_digits_are_a_colour() {
        assert_eq!(parse("#AbCdEf"), Some((0xab, 0xcd, 0xef)));
        for odd in ["#12345", "#1234567", "#12345g", "abcdef", "#"] {
            assert_eq!(parse(odd), None, "{odd}");
        }
    }

    #[test]
    fn a_dark_channel_weighs_on_the_linear_part_of_the_curve() {
        // 10/255 is below the knee: 10 / 255 / 12.92.
        assert!((luminance((10, 10, 10)) - 0.003_035).abs() < 1e-6);
        assert!((luminance((255, 0, 0)) - 0.2126).abs() < 1e-9);
    }

    #[test]
    fn a_hue_is_measured_from_red_round_to_magenta() {
        let hue = |c| hsl(c).0;
        assert_eq!(hue((255, 0, 0)), 0.0);
        assert_eq!(hue((255, 0, 128)).round(), 330.0);
        assert_eq!(hue((0, 255, 0)), 120.0);
        assert_eq!(hue((0, 0, 255)), 240.0);
        assert_eq!(from_hsl(90.0, 1.0, 0.5), (128, 255, 0));
        assert_eq!(from_hsl(30.0, 1.0, 0.5), (255, 128, 0));
    }

    #[test]
    fn a_mix_moves_down_as_well_as_up() {
        assert_eq!(mix(WHITE, BLACK, 0.2), (204, 204, 204));
    }

    /// Only a fill clearly lighter than a dark page is toned down; a dark window's own grey, a
    /// light window's anything, stays.
    #[test]
    fn a_dark_window_tones_down_only_a_light_fill() {
        let pale = (0xff, 0xee, 0xaa);
        assert_eq!(display_fill(pale, DARK, true), mix(pale, DARK, 0.4));
        assert_ne!(display_fill(pale, DARK, true), pale);
        let grey = (90, 90, 90);
        assert_eq!(display_fill(grey, DARK, true), grey);
        assert_eq!(display_fill(pale, WHITE, false), pale);
    }

    /// On a light page a colour of its own is the document's, however pale; `legible` darkens
    /// on a light ground.
    #[test]
    fn a_light_page_keeps_a_pale_colour_and_legible_darkens_on_it() {
        let pale = (0x99, 0xcc, 0xff);
        assert_eq!(document_ink(Some(pale), None, WHITE, BLACK, false), pale);
        let darker = legible(pale, WHITE, TEXT);
        assert!(contrast(darker, WHITE) >= TEXT, "{darker:?}");
        assert!(luminance(darker) < luminance(pale));
    }

    #[test]
    fn a_flash_holds_then_fades_out() {
        assert_eq!(flash(0), Some(1.0));
        assert_eq!(flash(200), Some(1.0));
        let mid = flash(600).unwrap();
        assert!(0.0 < mid && mid < 1.0);
        assert!(flash(FLASH_MS - 1).unwrap() < 0.01);
        assert_eq!(flash(FLASH_MS), None);
    }
}
