// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The real [`Metrics`]: text measured by shaping it in the font file the PDF embeds.
//!
//! **One engine measures and draws**, or the ink lands where the layout did not put it:
//! [`Typesetter::shape`] is what both [`Metrics::advances`] and the PDF call, with the same face,
//! size and text. The unit is the PostScript point, the PDF's own.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use grind_core::layout::Metrics;
use grind_core::style::{TextStyle, length_mm};

use crate::fonts::{Data, FaceId, Fonts, Match, Resolved};
use crate::kept::Held;

/// The size a run gets when it states none: Writer's default body text.
pub const DEFAULT_SIZE: f32 = 12.0;

/// One shaped glyph, in points.
#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    pub id: u32,
    pub x_advance: f32,
    pub x_offset: f32,
    pub y_offset: f32,
    /// The bytes of the shaped text this glyph came from — its cluster — which is what a PDF's
    /// `ToUnicode` needs to make the glyph copy as the text it stands for.
    pub text: Range<usize>,
    /// The face it is drawn from when that is not its run's: a character the run's face has no
    /// glyph for, set in a face that has one ([`Fonts::fallback_for`]).
    pub face: Option<FaceId>,
    /// Its size when that is not its run's: a small capital (`fo:font-variant`).
    pub size: Option<f32>,
}

/// The box drawn for a character no face has (`.notdef`, glyph 0), on paper and on screen alike,
/// in points: outlined within the glyph's advance, from the baseline to cap height.
pub(crate) struct MissingBox {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub outline: f32,
}

impl Glyph {
    pub(crate) fn missing_box(&self, pen: f32, baseline: f32, size: f32) -> MissingBox {
        let inset = self.x_advance * 0.1;
        MissingBox {
            left: pen + inset + self.x_offset,
            top: baseline - 0.7 * size,
            width: (self.x_advance - 2.0 * inset).max(0.0),
            height: 0.7 * size,
            outline: size / 20.0,
        }
    }
}

/// A piece of text set in one face at one size.
#[derive(Clone, Debug, PartialEq)]
pub struct Shaped {
    pub face: FaceId,
    pub size: f32,
    pub glyphs: Vec<Glyph>,
}

/// A family that was not set in the face it named — a line of the export's report.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Substitution {
    /// What the document asked for; `None` when a run named no family at all is not a
    /// substitution, so this is always a name.
    pub asked: String,
    /// The family it was set in.
    pub used: String,
    /// Whether the two share their metrics, so lines break where they would have.
    pub compatible: bool,
}

/// What a [`harfrust::ShapePlan`] is made for: a face, a direction, script and language, and
/// whether kerning is on.
type Plan = (
    FaceId,
    harfrust::Direction,
    Option<harfrust::Script>,
    Option<harfrust::Language>,
    bool,
);

/// A family as a run asks for it: the name, bold, italic.
type Asked = (Option<String>, bool, bool);

/// Shapes text in the faces of a [`Fonts`], and remembers what it had to substitute.
pub struct Typesetter {
    fonts: Fonts,
    /// What kind of face each family the document declares is (`style:font-family-generic`), for
    /// falling back on a family that is not here ([`Fonts::resolve_hinted`]).
    generics: RefCell<HashMap<String, String>>,
    /// Each face as harfrust reads it, with its layout tables cached; `None` when it cannot.
    shapers: RefCell<HashMap<FaceId, Option<harfrust::Font>>>,
    /// What harfrust compiles from a face's layout tables for a run's direction, script and
    /// language and whether it is kerned — the same for every run that shares them.
    plans: RefCell<HashMap<Plan, Rc<harfrust::ShapePlan>>>,
    resolved: RefCell<BTreeMap<Asked, Resolved>>,
    /// The advances of text already shaped, each the sum of those before it. A document is
    /// measured several times over — to stack its blocks, to cut its pages, to draw them.
    measured: RefCell<Kept<f32>>,
    /// What [`Typesetter::shape`] returned, by face, size and text: a page drawn again after
    /// an edit is all but one paragraph the glyphs it was.
    shaped: RefCell<Kept<Glyph>>,
    /// The face each character a run's face lacks is drawn from, by weight and slant.
    fallbacks: RefCell<HashMap<(char, bool, bool), Option<FaceId>>>,
    /// Which typesetter this is, of all the process has made ([`Typesetter::id`]).
    id: u64,
}

static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A size, as bits, and how the letters at it are set: [`Letters::set`].
type Set = (u32, u32, bool, Case);

/// How a style sets its letters past what its face does (`doc/odt-format.md` §5c facts 51 and
/// 52): the space after every character, in points, and whether the face's kerning applies.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Letters {
    spacing: f32,
    kern: bool,
    case: Case,
}

impl Letters {
    fn of(style: &TextStyle) -> Self {
        let spacing = style
            .letter_spacing
            .as_deref()
            .filter(|value| value.trim() != "normal")
            .and_then(grind_core::style::length_mm)
            .map_or(0.0, |mm| (mm * 72.0 / 25.4) as f32);
        Letters {
            spacing,
            kern: style.letter_kerning.as_deref() != Some("false"),
            case: Case::of(style),
        }
    }

    fn set(self, size: f32) -> Set {
        (size.to_bits(), self.spacing.to_bits(), self.kern, self.case)
    }
}

/// How a style shows its letters' case: small capitals (`fo:font-variant`, §5c fact 56), which
/// win over `fo:text-transform`, or as that says (fact 62).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Case {
    AsTyped,
    SmallCaps,
    Upper,
    Lower,
    /// The first letter of every word; of the first word only when the text does not carry on
    /// one begun before it.
    Capitalize {
        mid_word: bool,
    },
}

impl Case {
    fn of(style: &TextStyle) -> Self {
        if style.font_variant.as_deref() == Some("small-caps") {
            return Case::SmallCaps;
        }
        match style.text_transform.as_deref() {
            Some("uppercase") => Case::Upper,
            Some("lowercase") => Case::Lower,
            Some("capitalize") => Case::Capitalize {
                mid_word: style.mid_word,
            },
            _ => Case::AsTyped,
        }
    }

    /// `text` as shown, and the byte in `text` of the character each shown one stands for;
    /// `None` where it shows as typed. One character at a time, as Writer cases it.
    fn shown(self, text: &str) -> Option<(String, Vec<usize>)> {
        let upper = |c: char, out: &mut String| match c {
            'ß' => out.push('ẞ'),
            c => out.extend(c.to_uppercase()),
        };
        let mut shown = String::with_capacity(text.len());
        let mut from = Vec::with_capacity(text.len());
        let mut word_start = !matches!(self, Case::Capitalize { mid_word: true });
        let mut chars = text.char_indices().peekable();
        let mut previous: Option<char> = None;
        while let Some((at, c)) = chars.next() {
            let before = shown.len();
            match self {
                Case::AsTyped | Case::SmallCaps => return None,
                Case::Upper => upper(c, &mut shown),
                Case::Lower if c == 'İ' => shown.push(c),
                // A sigma ending a word is the final one.
                Case::Lower
                    if c == 'Σ'
                        && previous.is_some_and(char::is_alphabetic)
                        && !chars.peek().is_some_and(|&(_, next)| next.is_alphabetic()) =>
                {
                    shown.push('ς');
                }
                Case::Lower => shown.extend(c.to_lowercase()),
                Case::Capitalize { .. } if word_start && c.is_alphabetic() => {
                    upper(c, &mut shown);
                }
                Case::Capitalize { .. } => shown.push(c),
            }
            word_start = c.is_whitespace();
            previous = Some(c);
            from.extend(shown[before..].chars().map(|_| at));
        }
        (shown != text).then_some((shown, from))
    }
}

/// What was made of each text.
type Made<T> = HashMap<Box<str>, Rc<[T]>>;

/// What was made of texts, by their face, their size and how their letters are set.
struct Kept<T> {
    by_face: HashMap<(FaceId, Set), Made<T>>,
    held: Held,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Kept {
            by_face: HashMap::new(),
            held: Held::default(),
        }
    }
}

impl<T: Clone> Kept<T> {
    /// How many bytes may be held.
    const MOST: usize = 256 << 20;

    fn get(&self, face: FaceId, set: Set, text: &str) -> Option<Rc<[T]>> {
        self.by_face.get(&(face, set))?.get(text).cloned()
    }

    fn keep(&mut self, face: FaceId, set: Set, text: &str, made: &[T]) {
        if self.held.add(size_of_val(made), Self::MOST) {
            self.by_face.clear();
        }
        self.by_face
            .entry((face, set))
            .or_default()
            .insert(text.into(), made.into());
    }
}

impl Typesetter {
    #[must_use]
    pub fn new(fonts: Fonts) -> Self {
        Typesetter {
            fonts,
            generics: RefCell::new(HashMap::new()),
            shapers: RefCell::new(HashMap::new()),
            plans: RefCell::new(HashMap::new()),
            resolved: RefCell::new(BTreeMap::new()),
            measured: RefCell::default(),
            shaped: RefCell::default(),
            fallbacks: RefCell::default(),
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }

    /// A number no other typesetter in the process has: two may hold different fonts, so what
    /// one measured is not what the other would ([`Metrics::identity`]).
    #[must_use]
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn fonts(&self) -> &Fonts {
        &self.fonts
    }

    /// Tell the typesetter what kind of face each of the document's families is, before it sets
    /// any of them — `grind_text::App::font_generics`.
    pub fn hint(&self, generics: HashMap<String, String>) {
        *self.generics.borrow_mut() = generics;
    }

    /// Which face and size `style` sets text in. Remembered, so the report can say afterwards
    /// what was substituted.
    pub(crate) fn face_of(&self, style: &TextStyle) -> (FaceId, f32) {
        let bold = style.font_weight.as_deref().is_some_and(is_bold);
        let italic = matches!(style.font_style.as_deref(), Some("italic" | "oblique"));
        let key = (style.font_family.clone(), bold, italic);
        let face = self
            .resolved
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| {
                let family = style.font_family.as_deref();
                let generics = self.generics.borrow();
                let generic = family.and_then(|f| generics.get(f)).map(String::as_str);
                self.fonts.resolve_hinted(family, bold, italic, generic)
            })
            .face;
        (face, size_of(style))
    }

    /// Shape `text` as `style` sets it.
    pub fn shape(&self, text: &str, style: &TextStyle) -> Shaped {
        let (face, size) = self.face_of(style);
        let letters = Letters::of(style);
        let set = letters.set(size);
        if let Some(glyphs) = self.shaped.borrow().get(face, set, text) {
            return Shaped {
                face,
                size,
                glyphs: glyphs.to_vec(),
            };
        }
        let small_caps =
            letters.case == Case::SmallCaps && text.chars().any(|c| small_capital(c).is_some());
        let mut shaped = if small_caps {
            Shaped {
                face,
                size,
                glyphs: self.small_caps(face, size, letters.kern, text),
            }
        } else if let Some((shown, from)) = letters.case.shown(text) {
            self.cased(face, size, letters.kern, text, (&shown, &from))
        } else {
            self.shape_in(face, size, letters.kern, text)
        };
        // The spacing follows every character, so a cluster of several takes it once for each.
        if letters.spacing != 0.0 {
            let glyphs = &mut shaped.glyphs;
            for at in 0..glyphs.len() {
                let last = glyphs
                    .get(at + 1)
                    .is_none_or(|next| next.text != glyphs[at].text);
                if last {
                    let chars = text
                        .get(glyphs[at].text.clone())
                        .map_or(1, |c| c.chars().count());
                    glyphs[at].x_advance += letters.spacing * chars as f32;
                }
            }
        }
        self.shaped
            .borrow_mut()
            .keep(face, set, text, &shaped.glyphs);
        shaped
    }

    fn fallback_for(&self, c: char, bold: bool, italic: bool) -> Option<FaceId> {
        *self
            .fallbacks
            .borrow_mut()
            .entry((c, bold, italic))
            .or_insert_with(|| self.fonts.fallback_for(c, bold, italic))
    }

    /// Shape `text` in `face` alone, `.notdef` where it has no glyph.
    fn shape_once(&self, face: FaceId, size: f32, kern: bool, text: &str) -> Shaped {
        let mut glyphs = Vec::new();
        let mut shapers = self.shapers.borrow_mut();
        let font = shapers.entry(face).or_insert_with(|| {
            let found = self.fonts.face(face);
            match &found.data {
                Data::Static(bytes) => harfrust::Font::new(*bytes, found.index),
                Data::Shared(bytes) => {
                    let bytes: Arc<dyn AsRef<[u8]> + Send + Sync> = bytes.clone();
                    harfrust::Font::new(bytes, found.index)
                }
            }
        });
        if let Some(font) = font.as_ref()
            && !text.is_empty()
        {
            let mut out = harfrust::Buffer::new();
            out.push_str(text);
            out.guess_segment_properties();
            let shaper = harfrust::ShaperFont::new(font);
            let unkerned = [harfrust::Feature::new(harfrust::Tag::new(b"kern"), 0, ..)];
            let features: &[harfrust::Feature] = if kern { &[] } else { &unkerned };
            let (direction, script) = (out.direction(), out.script());
            let language = out.language().cloned();
            let plan = Rc::clone(
                self.plans
                    .borrow_mut()
                    .entry((face, direction, script, language.clone(), kern))
                    .or_insert_with(|| {
                        let plan = harfrust::ShapePlan::new(
                            font,
                            direction,
                            script,
                            language.as_ref(),
                            features,
                        );
                        Rc::new(plan)
                    }),
            );
            let options = harfrust::ShapeOptions::new()
                .features(features)
                .plan(Some(&plan));
            if harfrust::shape(&shaper, &mut out, options).is_err() {
                return Shaped { face, size, glyphs };
            }
            let scale = size / f32::from(font.units_per_em().max(1));
            let infos = out.glyph_infos();
            // A cluster runs from its own byte to the next larger cluster's — they arrive in text
            // order for left-to-right text.
            let mut starts: Vec<usize> = infos.iter().map(|info| info.cluster as usize).collect();
            starts.sort_unstable();
            starts.dedup();
            for (info, position) in infos.iter().zip(out.glyph_positions()) {
                let start = info.cluster as usize;
                let next = starts.partition_point(|&at| at <= start);
                let end = starts.get(next).copied().unwrap_or(text.len());
                glyphs.push(Glyph {
                    id: info.glyph_id,
                    x_advance: position.x_advance as f32 * scale,
                    x_offset: position.x_offset as f32 * scale,
                    y_offset: position.y_offset as f32 * scale,
                    text: start..end,
                    face: None,
                    size: None,
                });
            }
        }
        Shaped { face, size, glyphs }
    }

    /// [`Typesetter::shape_once`], with each run of characters its face has no glyph for set
    /// again in a face that has one — per cluster, so what is measured is what is drawn.
    fn shape_in(&self, face: FaceId, size: f32, kern: bool, text: &str) -> Shaped {
        let mut shaped = self.shape_once(face, size, kern, text);
        if !shaped.glyphs.iter().any(|glyph| glyph.id == 0) {
            return shaped;
        }
        let (bold, italic) = {
            let face = self.fonts.face(face);
            (face.bold, face.italic)
        };
        let mut out = Vec::with_capacity(shaped.glyphs.len());
        let mut glyphs = std::mem::take(&mut shaped.glyphs).into_iter().peekable();
        while let Some(glyph) = glyphs.next() {
            if glyph.id != 0 {
                out.push(glyph);
                continue;
            }
            // The run of `.notdef` clusters this one starts, as one stretch of the text.
            let mut stretch = glyph.text.clone();
            while let Some(next) = glyphs.next_if(|next| next.id == 0) {
                stretch.start = stretch.start.min(next.text.start);
                stretch.end = stretch.end.max(next.text.end);
            }
            let Some(missing) = text.get(stretch.clone()) else {
                continue;
            };
            // Split where the face that has the character changes; a character none has stays
            // the run face's empty box.
            let mut from = 0;
            let mut chars = missing.char_indices().peekable();
            while let Some((_, c)) = chars.next() {
                let here = self.fallback_for(c, bold, italic);
                let end = chars.peek().map_or(missing.len(), |&(next, _)| next);
                let same = chars
                    .peek()
                    .is_some_and(|&(_, next)| self.fallback_for(next, bold, italic) == here);
                if same {
                    continue;
                }
                let piece = &missing[from..end];
                let offset = stretch.start + from;
                let set = self.shape_once(here.unwrap_or(face), size, kern, piece);
                out.extend(set.glyphs.into_iter().map(|mut glyph| {
                    glyph.text = glyph.text.start + offset..glyph.text.end + offset;
                    glyph.face = here;
                    glyph
                }));
                from = end;
            }
        }
        shaped.glyphs = out;
        shaped
    }

    /// `text` shaped as `shown`, which [`Case::shown`] made of it: each glyph's cluster is the
    /// bytes of `text` its characters stand for, so a caret and a click see the text as typed.
    fn cased(
        &self,
        face: FaceId,
        size: f32,
        kern: bool,
        text: &str,
        (shown, from): (&str, &[usize]),
    ) -> Shaped {
        let starts: Vec<usize> = shown.char_indices().map(|(byte, _)| byte).collect();
        let original = |byte: usize| {
            from.get(starts.partition_point(|&start| start < byte))
                .copied()
                .unwrap_or(text.len())
        };
        let mut shaped = self.shape_in(face, size, kern, shown);
        for glyph in &mut shaped.glyphs {
            let start = original(glyph.text.start);
            let end = original(glyph.text.end);
            // A character shown as several (`ﬁ` as `FI`): each of them stands for all of it.
            let end = if end > start {
                end
            } else {
                text[start..]
                    .chars()
                    .next()
                    .map_or(start, |c| start + c.len_utf8())
            };
            glyph.text = start..end;
        }
        shaped
    }

    /// `text` in small capitals (`doc/odt-format.md` §5c fact 56): each stretch of lowercase
    /// letters set as their capitals at 80 % of `size`, the rest as it is; each glyph's cluster
    /// still the bytes of `text` it stands for.
    fn small_caps(&self, face: FaceId, size: f32, kern: bool, text: &str) -> Vec<Glyph> {
        let small = size * 0.8;
        let mut out = Vec::new();
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let mut at = 0;
        while at < chars.len() {
            let lower = small_capital(chars[at].1).is_some();
            let end = (at..chars.len())
                .find(|&i| small_capital(chars[i].1).is_some() != lower)
                .unwrap_or(chars.len());
            let from = chars[at].0;
            let to = chars.get(end).map_or(text.len(), |&(byte, _)| byte);
            if lower {
                let upper: String = chars[at..end]
                    .iter()
                    .filter_map(|&(_, c)| small_capital(c))
                    .collect();
                // One capital a letter: a cluster's offset in `upper` is the same letter's in
                // `text`.
                let starts: Vec<usize> = upper.char_indices().map(|(byte, _)| byte).collect();
                let back = |byte: usize| {
                    let index = starts.partition_point(|&start| start < byte);
                    chars.get(at + index).map_or(to, |&(original, _)| original)
                };
                for mut glyph in self.shape_in(face, small, kern, &upper).glyphs {
                    glyph.text = back(glyph.text.start)..back(glyph.text.end);
                    glyph.size = Some(small);
                    out.push(glyph);
                }
            } else {
                for mut glyph in self.shape_in(face, size, kern, &text[from..to]).glyphs {
                    glyph.text = glyph.text.start + from..glyph.text.end + from;
                    out.push(glyph);
                }
            }
            at = end;
        }
        out
    }

    /// Every family set in another face than the one it named, in name order.
    pub fn substitutions(&self) -> Vec<Substitution> {
        let mut out: Vec<Substitution> = self
            .resolved
            .borrow()
            .iter()
            .filter_map(|((asked, _, _), resolved)| {
                let asked = asked.clone()?;
                let compatible = match resolved.how {
                    Match::Compatible => true,
                    // A generic family *names* no face, so setting it in one substitutes nothing.
                    Match::Exact | Match::Generic => return None,
                    Match::Fallback => false,
                };
                Some(Substitution {
                    asked,
                    used: self.fonts.face(resolved.face).family.clone(),
                    compatible,
                })
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// How far below the top of a line set in `style` its baseline is, and how tall the line:
    /// the face's own ascent, and ascent plus descent plus its line gap.
    fn vertical(&self, style: &TextStyle) -> (f32, f32) {
        let (ascent, descent, gap) = self.extents(style);
        (ascent, ascent + descent + gap)
    }

    /// The face's ascent, descent and line gap at `style`'s size, each a positive distance.
    fn extents(&self, style: &TextStyle) -> (f32, f32, f32) {
        use skrifa::MetadataProvider;
        let (face, size) = self.face_of(style);
        let m = self.fonts.face(face).font().metrics(
            skrifa::instance::Size::new(size),
            skrifa::instance::LocationRef::default(),
        );
        (m.ascent, -m.descent, m.leading)
    }

    /// How far above the line's baseline text set in `style` sits: its `style:text-position`
    /// (`doc/odt-format.md` §5c fact 56), zero for none. Negative is below.
    #[must_use]
    pub fn rise(&self, style: &TextStyle) -> f32 {
        let Some((rise, _)) = position(style) else {
            return 0.0;
        };
        let full = TextStyle {
            text_position: None,
            ..style.clone()
        };
        let ((ascent, descent, gap), (small_ascent, small_descent, small_gap)) =
            (self.extents(&full), self.extents(style));
        match rise {
            Rise::Share(share) => share * (ascent + descent + gap),
            Rise::Super => ascent + gap - small_ascent - small_gap,
            Rise::Sub => small_descent - descent,
        }
    }
}

/// `fo:font-weight`: `bold`, or a number from 600 up.
fn is_bold(weight: &str) -> bool {
    weight == "bold" || weight.parse::<f32>().is_ok_and(|w| w >= 600.0)
}

/// `fo:font-size` in points, when it is an absolute length, times a raised or lowered run's
/// share of it. A percentage is relative to a parent style that is not read, so it counts as no
/// size.
fn size_of(style: &TextStyle) -> f32 {
    let size = style
        .font_size
        .as_deref()
        .and_then(length_mm)
        .map(|mm| grind_core::page::pt(mm) as f32)
        .filter(|pt| *pt > 0.0)
        .unwrap_or(DEFAULT_SIZE);
    size * position(style).map_or(1.0, |(_, share)| share)
}

/// The capital a lowercase letter is set as in small capitals, when it is one letter.
fn small_capital(c: char) -> Option<char> {
    if !c.is_lowercase() {
        return None;
    }
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(capital), None) => Some(capital),
        _ => None,
    }
}

/// Where `style:text-position` moves the baseline.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Rise {
    /// A share of the line's natural height, up for a positive one.
    Share(f32),
    /// The face's top at the full size and the small one lined up.
    Super,
    /// Its bottom, the same way.
    Sub,
}

/// `style:text-position` read (rng:13379): where the baseline goes, and the share of the size
/// the text is set at — the second percentage, 58 % without one (`doc/odt-format.md` §5c
/// fact 56). `None` for none, or a value that is not one.
fn position(style: &TextStyle) -> Option<(Rise, f32)> {
    let percent = |word: &str| {
        word.strip_suffix('%')
            .and_then(|n| n.trim().parse::<f32>().ok())
            .map(|n| n / 100.0)
    };
    let mut words = style.text_position.as_deref()?.split_whitespace();
    let rise = match words.next()? {
        "super" => Rise::Super,
        "sub" => Rise::Sub,
        word => Rise::Share(percent(word)?),
    };
    let share = words.next().and_then(percent).unwrap_or(0.58);
    Some((rise, share))
}

impl Metrics for Typesetter {
    fn hyphens(&self, language: &str, word: &str, head: usize, tail: usize) -> Vec<usize> {
        crate::hyphen::bundled(language)
            .map_or_default(|patterns| patterns.points(word, head, tail))
    }

    /// The shaped advances, cumulative per **character**: a cluster's advance (a ligature, a
    /// base with its marks) is shared evenly between the characters it covers, so a caret
    /// inside `fi` lands halfway across it rather than nowhere.
    fn advances(&self, text: &str, style: &TextStyle, out: &mut Vec<f32>) {
        if text.is_empty() {
            return;
        }
        let (face, size) = self.face_of(style);
        let set = Letters::of(style).set(size);
        if let Some(known) = self.measured.borrow().get(face, set, text) {
            out.extend_from_slice(&known);
            return;
        }
        let from = out.len();
        let shaped = self.shape(text, style);
        let mut per_byte = vec![0.0_f32; text.len() + 1];
        let mut starts: Vec<usize> = Vec::with_capacity(shaped.glyphs.len());
        for glyph in &shaped.glyphs {
            per_byte[glyph.text.start] += glyph.x_advance;
            starts.push(glyph.text.start);
        }
        starts.sort_unstable();
        starts.dedup();
        // Each character belongs to the cluster starting at or before it, by its place in
        // `starts`; one pass to count the characters per cluster, one to hand each its share.
        let mut next = 0;
        let cluster_of: Vec<Option<usize>> = text
            .char_indices()
            .map(|(at, _)| {
                while starts.get(next).is_some_and(|&start| start <= at) {
                    next += 1;
                }
                next.checked_sub(1)
            })
            .collect();
        let mut count = vec![0_usize; starts.len()];
        for &cluster in cluster_of.iter().flatten() {
            count[cluster] += 1;
        }
        let each = cluster_of.iter().map(|cluster| match cluster {
            Some(cluster) => per_byte[starts[*cluster]] / count[*cluster] as f32,
            None => 0.0,
        });
        let mut sum = 0.0;
        for advance in each {
            sum += advance.max(0.0);
            out.push(sum);
        }
        self.measured
            .borrow_mut()
            .keep(face, set, text, &out[from..]);
    }

    fn line_height(&self, style: &TextStyle) -> f32 {
        self.vertical(style).1
    }

    fn ascent(&self, style: &TextStyle) -> f32 {
        self.vertical(style).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setter() -> Typesetter {
        Typesetter::new(Fonts::bundled())
    }

    fn style(family: &str, size: &str, bold: bool) -> TextStyle {
        TextStyle {
            font_family: Some(family.to_owned()),
            font_size: Some(size.to_owned()),
            font_weight: bold.then(|| "bold".to_owned()),
            font_style: None,
            ..TextStyle::default()
        }
    }

    fn width(t: &Typesetter, text: &str, style: &TextStyle) -> f32 {
        let mut out = Vec::new();
        t.advances(text, style, &mut out);
        out.last().copied().unwrap_or(0.0)
    }

    fn serif() -> TextStyle {
        style("Liberation Serif", "12pt", false)
    }

    #[test]
    fn a_missing_character_is_a_box_inside_its_advance() {
        let glyph = Glyph {
            id: 0,
            x_advance: 10.0,
            x_offset: 0.5,
            y_offset: 0.0,
            text: 0..1,
            face: None,
            size: None,
        };
        let drawn = glyph.missing_box(100.0, 50.0, 20.0);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(near(drawn.left, 101.5), "{}", drawn.left);
        assert!(near(drawn.top, 36.0), "{}", drawn.top);
        assert!(near(drawn.width, 8.0), "{}", drawn.width);
        assert!(near(drawn.height, 14.0), "{}", drawn.height);
        assert!(near(drawn.outline, 1.0), "{}", drawn.outline);
    }

    /// `doc/odt-format.md` §5c facts 51 and 52: kerning unless a style turns it off, and letter
    /// spacing after every character, on top of the kerning.
    #[test]
    fn kerning_is_on_unless_turned_off_and_spacing_follows_every_character() {
        let t = setter();
        let at = |kerning: Option<&str>, spacing: Option<&str>| TextStyle {
            letter_kerning: kerning.map(str::to_owned),
            letter_spacing: spacing.map(str::to_owned),
            ..style("Liberation Serif", "24pt", false)
        };
        let kerned = width(&t, "AVATAR", &at(None, None));
        assert_eq!(kerned, width(&t, "AVATAR", &at(Some("true"), None)));
        let plain = width(&t, "AVATAR", &at(Some("false"), None));
        assert!(plain - kerned > 10.0, "{plain} unkerned, {kerned} kerned");
        let spaced = width(&t, "AVATAR", &at(None, Some("0.1cm")));
        assert!(
            (spaced - kerned - 6.0 * 0.1 / 2.54 * 72.0).abs() < 0.01,
            "{spaced}"
        );
        assert_eq!(width(&t, "AVATAR", &at(None, Some("normal"))), kerned);
        // Drawn as measured.
        let shaped = t.shape("AVATAR", &at(None, Some("0.1cm")));
        let drawn: f32 = shaped.glyphs.iter().map(|glyph| glyph.x_advance).sum();
        assert!((drawn - spaced).abs() < 1e-3);
    }

    /// `doc/odt-format.md` §5c fact 56, at 12 pt Liberation Serif: 58 % of the size unless a
    /// second percentage says otherwise, a percentage's share of the 13.8 pt line, and `super`
    /// and `sub` lining up the tops and the bottoms.
    #[test]
    fn a_raised_or_lowered_run_is_set_smaller_where_writer_sets_it() {
        let t = setter();
        let at = |position: &str| TextStyle {
            text_position: Some(position.to_owned()),
            ..serif()
        };
        assert!((t.face_of(&at("super")).1 - 6.96).abs() < 1e-3);
        assert!((t.face_of(&at("33%")).1 - 6.96).abs() < 1e-3);
        assert!((t.face_of(&at("-33% 100%")).1 - 12.0).abs() < 1e-3);
        let near = |got: f32, want: f32| assert!((got - want).abs() < 0.02, "{got}, not {want}");
        near(t.rise(&at("super 58%")), 4.70);
        near(t.rise(&at("sub 58%")), -1.09);
        near(t.rise(&at("33% 58%")), 4.55);
        near(t.rise(&at("-33% 100%")), -4.55);
        assert_eq!(t.rise(&serif()), 0.0);
        assert_eq!(t.rise(&at("nowhere")), 0.0);
    }

    #[test]
    fn text_is_cased_as_writer_cases_it() {
        let shown = |case: Case, text: &str| {
            case.shown(text)
                .map_or_else(|| text.to_owned(), |(shown, _)| shown)
        };
        assert_eq!(shown(Case::Upper, "straße ǆemal"), "STRAẞE ǄEMAL");
        assert_eq!(shown(Case::Lower, "ΣΟΦΟΣ İSTANBUL"), "σοφος İstanbul");
        let capitalize = Case::Capitalize { mid_word: false };
        assert_eq!(
            shown(capitalize, "o'neil e-mail 3rd (paren) wORLD x.y"),
            "O'neil E-mail 3rd (paren) WORLD X.y"
        );
        assert_eq!(
            shown(Case::Capitalize { mid_word: true }, "lo world"),
            "lo World"
        );
        // Each shown character traces back to the one it stands for.
        let (_, from) = Case::Upper.shown("aﬁb").unwrap();
        assert_eq!(from, [0, 1, 1, 4]);
    }

    /// `doc/odt-format.md` §5c fact 62: the glyphs are the capitals', their clusters the text's.
    #[test]
    fn an_uppercase_run_is_drawn_in_capitals_and_measured_so() {
        let t = setter();
        let upper = TextStyle {
            text_transform: Some("uppercase".to_owned()),
            ..serif()
        };
        let plain = t.shape("ab ﬁ", &serif());
        let shaped = t.shape("ab ﬁ", &upper);
        let capitals = t.shape("AB FI", &serif());
        let ids = |s: &Shaped| s.glyphs.iter().map(|g| g.id).collect::<Vec<_>>();
        assert_eq!(ids(&shaped), ids(&capitals));
        assert_ne!(
            ids(&shaped),
            ids(&plain),
            "a plain shape is not handed out again"
        );
        let clusters: Vec<_> = shaped.glyphs.iter().map(|g| g.text.clone()).collect();
        assert_eq!(clusters, [0..1, 1..2, 2..3, 3..6, 3..6]);
        let mut wide = Vec::new();
        t.advances("ab", &upper, &mut wide);
        let mut narrow = Vec::new();
        t.advances("ab", &serif(), &mut narrow);
        assert!(
            wide[1] > narrow[1],
            "measured as drawn: {wide:?} {narrow:?}"
        );
    }

    /// `doc/odt-format.md` §5c fact 56: in small capitals a lowercase letter is its capital at
    /// 80 % of the size, a capital and a space keep the size, and each glyph still stands for
    /// the letter it was.
    #[test]
    fn small_capitals_are_capitals_at_four_fifths_of_the_size() {
        let t = setter();
        let caps = TextStyle {
            font_variant: Some("small-caps".to_owned()),
            ..serif()
        };
        let shaped = t.shape("Sm C", &caps);
        assert_eq!(shaped.glyphs.len(), 4);
        let sizes: Vec<Option<f32>> = shaped.glyphs.iter().map(|g| g.size).collect();
        assert_eq!(sizes, [None, Some(9.6), None, None]);
        assert_eq!(shaped.glyphs[1].text, 1..2, "`m`, drawn as `M`");
        let small = TextStyle {
            font_size: Some("9.6pt".to_owned()),
            ..serif()
        };
        assert_eq!(shaped.glyphs[1].id, t.shape("M", &small).glyphs[0].id);
        let m = width(&t, "M", &small);
        assert!((width(&t, "Sm C", &caps) - width(&t, "S C", &serif()) - m).abs() < 1e-3);
    }

    /// Liberation Serif has no ☿ and the bundled Mono or Sans has: it is drawn from that face,
    /// measured as drawn, and the letters round it stay the run's.
    #[test]
    fn a_character_the_face_lacks_is_drawn_from_one_that_has_it() {
        let t = setter();
        let fonts = t.fonts();
        let serif_face = t.face_of(&serif()).0;
        assert!(!fonts.covers(serif_face, '☿'), "the fixture needs a gap");
        let shaped = t.shape("a☿b", &serif());
        assert_eq!(shaped.glyphs.len(), 3);
        assert!(
            shaped.glyphs.iter().all(|glyph| glyph.id != 0),
            "no empty box"
        );
        let mercury = &shaped.glyphs[1];
        let other = mercury.face.expect("drawn from another face");
        assert!(fonts.covers(other, '☿'));
        assert_eq!(mercury.text, 1..4, "its cluster is its own bytes");
        assert_eq!((shaped.glyphs[0].face, shaped.glyphs[2].face), (None, None));
        let drawn: f32 = shaped.glyphs.iter().map(|glyph| glyph.x_advance).sum();
        assert!((width(&t, "a☿b", &serif()) - drawn).abs() < 1e-3);
    }

    #[test]
    fn one_cumulative_advance_per_character_never_decreasing() {
        let t = setter();
        let mut out = Vec::new();
        t.advances("Grüße, Œuvre — fi", &serif(), &mut out);
        assert_eq!(out.len(), "Grüße, Œuvre — fi".chars().count());
        assert!(
            out.array_windows().all(|[prev, next]| next >= prev),
            "{out:?}"
        );
        assert!(out[0] > 0.0);
    }

    #[test]
    fn a_width_is_the_fonts_own_advance_at_the_size() {
        use skrifa::MetadataProvider;
        let t = setter();
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/fonts/LiberationSerif-Regular.ttf"
        ))
        .unwrap();
        let font = skrifa::FontRef::new(&bytes).unwrap();
        let glyph = font.charmap().map('M').unwrap();
        let expected = font
            .glyph_metrics(
                skrifa::instance::Size::new(12.0),
                skrifa::instance::LocationRef::default(),
            )
            .advance_width(glyph)
            .unwrap();
        assert!((width(&t, "M", &serif()) - expected).abs() < 1e-3);
        assert!(
            (width(&t, "M", &style("Liberation Serif", "24pt", false)) - 2.0 * expected).abs()
                < 1e-3
        );
    }

    #[test]
    fn kerning_is_applied_because_the_text_is_shaped_whole() {
        let t = setter();
        let s = serif();
        assert!(width(&t, "AV", &s) < width(&t, "A", &s) + width(&t, "V", &s));
    }

    #[test]
    fn a_ligature_shares_its_advance_between_its_characters() {
        let t = setter();
        let shaped = t.shape("fi", &serif());
        let mut out = Vec::new();
        t.advances("fi", &serif(), &mut out);
        assert_eq!(out.len(), 2);
        assert!(out[0] > 0.0 && out[1] > out[0]);
        let total: f32 = shaped.glyphs.iter().map(|g| g.x_advance).sum();
        assert!((out[1] - total).abs() < 1e-4);
    }

    #[test]
    fn bold_is_set_in_the_bold_face() {
        let t = setter();
        let regular = t.shape("Office", &serif());
        let bold = t.shape("Office", &style("Liberation Serif", "12pt", true));
        assert_ne!(regular.face, bold.face);
        assert!(t.fonts().face(bold.face).bold);
        assert!(
            width(&t, "Office", &style("Liberation Serif", "12pt", true))
                > width(&t, "Office", &serif())
        );
    }

    #[test]
    fn a_run_with_no_size_is_twelve_points() {
        let t = setter();
        let shaped = t.shape("x", &TextStyle::default());
        assert_eq!(shaped.size, DEFAULT_SIZE);
        assert_eq!(t.fonts().face(shaped.face).family, "Liberation Serif");
    }

    #[test]
    fn a_line_is_a_little_taller_than_its_size_and_sits_on_its_ascent() {
        let t = setter();
        let height = t.line_height(&serif());
        let ascent = t.ascent(&serif());
        assert!((13.0..15.0).contains(&height), "{height}");
        assert!(ascent > 0.0 && ascent < height, "{ascent}");
    }

    /// Every glyph of texts set every way a style says, with its face, its place and its size.
    #[test]
    fn text_is_shaped_glyph_by_glyph() {
        use std::fmt::Write as _;
        let t = setter();
        t.hint(HashMap::from([("Nowhere".into(), "modern".into())]));
        let n = |v: f32| (f64::from(v) * 1000.0).round() / 1000.0 + 0.0;
        let named = |face: FaceId| {
            let face = t.fonts().face(face);
            let set = |on: bool, name: &'static str| if on { name } else { "" };
            format!(
                "{}{}{}",
                face.family,
                set(face.bold, " bold"),
                set(face.italic, " italic")
            )
        };
        let mut out = String::new();
        for scene in include_str!("../tests/data/metrics/shaped.txt").lines() {
            let Some((says, text)) = scene.split_once(" | ") else {
                continue;
            };
            // `\\u{…}` for what a file would not show.
            let mut parts = text.split("\\u{");
            let mut text = parts.next().unwrap().to_owned();
            for part in parts {
                let (code, rest) = part.split_once('}').unwrap();
                text.push(char::from_u32(u32::from_str_radix(code, 16).unwrap()).unwrap());
                text.push_str(rest);
            }
            let mut style = serif();
            for word in says.split("; ") {
                let (key, value) = word.split_once(' ').unwrap_or((word, ""));
                let value = Some(value.to_owned());
                match key {
                    "plain" => {}
                    "family" => style.font_family = value,
                    "size" => style.font_size = value,
                    "weight" => style.font_weight = value,
                    "style" => style.font_style = value,
                    "spacing" => style.letter_spacing = value,
                    "kerning" => style.letter_kerning = value,
                    "position" => style.text_position = value,
                    "variant" => style.font_variant = value,
                    "transform" => style.text_transform = value,
                    "mid-word" => style.mid_word = true,
                    _ => panic!("{key}?"),
                }
            }
            let shaped = t.shape(&text, &style);
            let mut advances = Vec::new();
            t.advances(&text, &style, &mut advances);
            let _ = writeln!(out, "### {scene}");
            let _ = writeln!(
                out,
                "{} {}, line {} on {}, raised {}",
                named(shaped.face),
                n(shaped.size),
                n(t.line_height(&style)),
                n(t.ascent(&style)),
                n(t.rise(&style)),
            );
            let _ = writeln!(
                out,
                "carets {:?}",
                advances.iter().map(|&a| n(a)).collect::<Vec<_>>()
            );
            for glyph in &shaped.glyphs {
                let of = &text[glyph.text.clone()];
                let _ = write!(out, "  {:?} {of:?} {}", glyph.text, n(glyph.x_advance));
                if (glyph.x_offset, glyph.y_offset) != (0.0, 0.0) {
                    let _ = write!(out, " off {} {}", n(glyph.x_offset), n(glyph.y_offset));
                }
                if let Some(size) = glyph.size {
                    let _ = write!(out, " at {}", n(size));
                }
                if let Some(face) = glyph.face {
                    let _ = write!(out, " in {}", named(face));
                }
                if glyph.id == 0 {
                    let b = glyph.missing_box(100.0, 50.0, glyph.size.unwrap_or(shaped.size));
                    let place = [b.left, b.top, b.width, b.height, b.outline].map(n);
                    let _ = write!(out, " missing {place:?}");
                }
                out.push('\n');
            }
        }
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/metrics/shaped.out");
        if std::fs::read_to_string(path).unwrap_or_default() != out {
            let new = concat!(env!("CARGO_MANIFEST_DIR"), "/../target/shaped.out");
            std::fs::write(new, &out).unwrap();
            panic!("not shaped as {path} says: {new} is what it is now");
        }
    }

    /// What was shaped and measured is kept, until that is too much.
    #[test]
    fn what_was_shaped_is_kept_until_it_is_too_much() {
        let t = setter();
        let get = |text: &str| {
            let (face, size) = t.face_of(&serif());
            let set = Letters::of(&serif()).set(size);
            (
                t.shaped
                    .borrow()
                    .get(face, set, text)
                    .map(|made| made.len()),
                t.measured
                    .borrow()
                    .get(face, set, text)
                    .map(|made| made.len()),
            )
        };
        assert_eq!(get("abc"), (None, None));
        width(&t, "abc", &serif());
        assert_eq!(get("abc"), (Some(3), Some(3)));
        assert_eq!(t.measured.borrow().held.bytes(), 3 * 4 + 32);
        t.measured.borrow_mut().held = Held::of(255 << 20);
        t.shaped.borrow_mut().held = Held::of(257 << 20);
        width(&t, "de", &serif());
        assert_eq!(
            (get("abc"), get("de")),
            ((None, Some(3)), (Some(2), Some(2)))
        );
    }

    #[test]
    fn no_two_typesetters_are_one() {
        let (one, other) = (setter(), setter());
        assert_eq!(one.id(), one.id());
        assert_ne!(one.id(), other.id());
    }

    #[test]
    fn a_substituted_family_is_reported_once_and_an_exact_one_never() {
        let t = setter();
        width(&t, "a", &style("Arial", "12pt", false));
        width(&t, "b", &style("Arial", "12pt", true));
        width(&t, "c", &style("Wingdings Deluxe", "12pt", false));
        width(&t, "d", &serif());
        width(&t, "e", &TextStyle::default());
        assert_eq!(
            t.substitutions(),
            vec![
                Substitution {
                    asked: "Arial".into(),
                    used: "Liberation Sans".into(),
                    compatible: true
                },
                Substitution {
                    asked: "Wingdings Deluxe".into(),
                    used: "Liberation Serif".into(),
                    compatible: false
                },
            ]
        );
    }

    #[test]
    fn nothing_to_measure_appends_nothing() {
        let t = setter();
        let mut out = vec![1.0];
        t.advances("", &serif(), &mut out);
        assert_eq!(out, vec![1.0]);
    }
}
