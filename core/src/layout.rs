// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Breaking styled text into lines. **\[GENERIC\]**
//!
//! `doc/text-layout.md` is normative. Down-arrow, Home, End, click-to-caret and selection extents
//! are all defined in terms of a line, so line layout lives here rather than in each shell: where
//! a line may break (UAX #14), how lines are filled, and every caret operation on a line. Font
//! measurement is the shell's, through [`Metrics`].
//!
//! The input is a flat sequence of [`Fragment`]s, which a paragraph's runs and a wrapped
//! spreadsheet cell both produce. There are no pages here, and layout is left-to-right only
//! (`doc/text-layout.md`, decision 1).

use std::sync::Arc;

use unicode_linebreak::{BreakOpportunity, linebreaks};

use crate::style::TextStyle;

/// How wide is a piece of text, and how tall is a line of it? Implemented with Pango, the
/// browser's canvas, terminal cells, GDI, CoreText, and [`Fixed`].
///
/// The unit is the caller's own and the core never converts: the `width` handed to [`wrap`] just
/// has to be in the same one.
pub trait Metrics {
    /// The cumulative advance after each character of `text`, appended to `out`: exactly
    /// `text.chars().count()` values, never decreasing, the last being the width of the whole
    /// string.
    ///
    /// Cumulative and in one call because `advance("a") + advance("b")` is not `advance("ab")`
    /// once kerning and ligatures are involved. It also leaves the resulting [`Layout`]
    /// metric-free: hit-testing and caret movement are array lookups.
    fn advances(&self, text: &str, style: &TextStyle, out: &mut Vec<f32>);

    /// The height of one line set in `style`, in the same unit.
    fn line_height(&self, style: &TextStyle) -> f32;

    /// How far below a line's top its baseline sits, for text set in `style`. Only something that
    /// places glyphs itself needs it (the PDF); the default is four fifths of the line.
    fn ascent(&self, style: &TextStyle) -> f32 {
        self.line_height(style) * 0.8
    }

    /// A number two providers share only if they measure everything alike, for a caller that
    /// keeps layouts it has already made. `None`, the default, says nothing and nothing is kept.
    fn identity(&self) -> Option<u64> {
        None
    }

    /// Where `word` may be hyphenated in `language` (`fo:language`): each character offset a
    /// hyphen may go before, leaving at least `head` letters before it and `tail` after. The
    /// default knows no language and never hyphenates.
    fn hyphens(&self, _language: &str, _word: &str, _head: usize, _tail: usize) -> Vec<usize> {
        Vec::new()
    }
}

/// One character wide per character, one unit tall: what the CLI measures with (`grind text view
/// --width 72`) and what tests use, since it makes line breaking exactly assertable.
///
/// Not right for a terminal, where an ideograph takes two cells and a combining mark none; a
/// terminal shell implements [`Metrics`] itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct Fixed;

impl Metrics for Fixed {
    fn advances(&self, text: &str, _style: &TextStyle, out: &mut Vec<f32>) {
        for (i, _) in text.chars().enumerate() {
            out.push((i + 1) as f32);
        }
    }

    fn line_height(&self, _style: &TextStyle) -> f32 {
        1.0
    }
}

/// A run of text that shares one set of metrics.
#[derive(Clone, Copy, Debug)]
pub struct Fragment<'a> {
    pub text: &'a str,
    pub style: &'a TextStyle,
}

/// One laid-out line: a range of character offsets into the concatenated fragments.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// First character offset on the line.
    pub start: usize,
    /// One past the last, **including any trailing spaces** that the break ate. A caret may sit
    /// at `end`, which is what makes End meaningful on a wrapped line.
    pub end: usize,
    /// Width up to `end`, trailing spaces included.
    pub width: f32,
    pub height: f32,
    /// Distance from the top of the whole layout to the top of this line.
    pub top: f32,
    /// How far right of the measure's left edge alignment starts the line ([`Align`]).
    pub shift: f32,
    /// How much wider justification sets each space between the line's first and last visible
    /// characters; [`Layout::x_at`] already counts it.
    pub stretch: f32,
    /// How much wider justification sets each of its letters but the last, where it spreads a
    /// word that has no space to widen (`style:justify-single-word`); [`Layout::x_at`] counts it.
    pub letters: f32,
    /// The width of the hyphen drawn at its end when it breaks at a soft hyphen (U+00AD), which
    /// is otherwise invisible; zero for any other line. Past `width`, and no caret's.
    pub hyphen: f32,
    /// How much further down its baseline is than [`Layout::baseline`] says — the paragraph's
    /// tallest ascent — for its own text and any [`Object`] on it reaching higher; negative for
    /// a line of smaller text.
    pub raise: f32,
}

impl Line {
    /// One past the last visible character of the line, and one past what counts when it is
    /// aligned. A space the line was broken at hangs past the measure; on a paragraph's last
    /// line, and before a line break, Writer counts them (`doc/odt-format.md` §5c fact 19).
    #[must_use]
    pub fn ends(&self, chars: &[char], last: bool) -> (usize, usize) {
        let held = &chars[self.start..self.end];
        let visible = (held.iter().rposition(|c| !c.is_whitespace())).map_or(0, |i| i + 1);
        let spaces = if last || held.last() == Some(&'\n') {
            held[visible..].iter().take_while(|c| **c == ' ').count()
        } else {
            0
        };
        (self.start + visible, self.start + visible + spaces)
    }
}

impl Line {
    #[must_use]
    pub fn len(&self) -> usize {
        self.end - self.start
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// Whether `offset` is one of the caret positions on this line — `start..=end`.
    #[must_use]
    pub fn holds(&self, offset: usize) -> bool {
        (self.start..=self.end).contains(&offset)
    }
}

/// The result of breaking one paragraph's worth of fragments at a width. It carries the x of every
/// caret position, so nothing below needs [`Metrics`] again. Cloning one shares it.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    lines: Arc<[Line]>,
    /// Cumulative advance at every caret offset `0..=len`, measured from the start of the whole
    /// text rather than of its line. Line-relative x is a subtraction (see [`Layout::x_at`]).
    xs: Arc<[f32]>,
    /// Distance from each line's top to its baseline: the largest ascent of any fragment, by
    /// the same rule that makes every line as tall as the tallest one ([`wrap`]).
    baseline: f32,
    /// How far the first line starts in from the others ([`Setting::first`]); negative hangs.
    first: f32,
}

impl Layout {
    /// How far below the top of each line its baseline sits ([`Metrics::ascent`]).
    #[must_use]
    pub fn baseline(&self) -> f32 {
        self.baseline
    }

    /// Distance from `line`'s top to its own baseline: [`Layout::baseline`], lowered for an
    /// [`Object`] on it.
    #[must_use]
    pub fn baseline_of(&self, line: &Line) -> f32 {
        self.baseline + line.raise
    }

    #[must_use]
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// How many characters were laid out.
    #[must_use]
    pub fn len(&self) -> usize {
        self.xs.len() - 1
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Total height — what a shell advances by before drawing the next block.
    #[must_use]
    pub fn height(&self) -> f32 {
        self.lines.last().map_or(0.0, |l| l.top + l.height)
    }

    /// Which line a caret offset is on.
    ///
    /// At a soft break the offset is ambiguous — it is both the end of one line and the start
    /// of the next — and this resolves it to **the later line**, which is where a person
    /// watching a cursor walk off the end of a wrapped line expects it to appear. The one
    /// exception is the very last offset, which has no later line to go to.
    #[must_use]
    pub fn line_at(&self, offset: usize) -> usize {
        let offset = offset.min(self.len());
        self.lines
            .iter()
            .position(|line| offset < line.end)
            .unwrap_or(self.lines.len().saturating_sub(1))
    }

    /// Which line a height `y` below the layout's top is on — the vertical half of hit-testing a
    /// click, [`Layout::offset_at`] being the horizontal one.
    ///
    /// **Nearest, never nothing**: above the first line is the first line and below the last is
    /// the last, since a click in the space around a paragraph means the line nearest it.
    #[must_use]
    pub fn line_at_y(&self, y: f32) -> usize {
        self.lines
            .iter()
            .position(|line| y < line.top + line.height)
            .unwrap_or(self.lines.len().saturating_sub(1))
    }

    /// The x of a caret offset, **relative to the start of its line**.
    #[must_use]
    pub fn x_at(&self, offset: usize) -> f32 {
        let offset = offset.min(self.len());
        let line = &self.lines[self.line_at(offset)];
        self.xs[offset] - self.xs[line.start] + self.indent_of(line.start) + line.shift
    }

    /// The x of a caret offset on `line`, which must hold it. Unlike [`Layout::x_at`] this can
    /// say where a soft-broken line *ends*: the offset it shares with the next line's start.
    #[must_use]
    pub fn x_on(&self, line: usize, offset: usize) -> f32 {
        let Some(line) = self.lines.get(line) else {
            return 0.0;
        };
        let offset = offset.clamp(line.start, line.end);
        self.xs[offset] - self.xs[line.start] + self.indent_of(line.start) + line.shift
    }

    /// The first-line indent for the line starting at `start`, and nothing for any other.
    fn indent_of(&self, start: usize) -> f32 {
        match start {
            0 => self.first,
            _ => 0.0,
        }
    }

    /// The caret offset nearest to `x` on `line` — hit-testing a click. Rounds rather than
    /// truncates: a click on the right half of a letter puts the caret after it.
    #[must_use]
    pub fn offset_at(&self, line: usize, x: f32) -> usize {
        let Some(line) = self.lines.get(line) else {
            return self.len();
        };
        let origin = self.xs[line.start];
        let x = x - self.indent_of(line.start) - line.shift;
        // The first of equally near offsets, which `min_by` keeps.
        (line.start..=line.end)
            .min_by(|&a, &b| {
                let distance = |offset: usize| (self.xs[offset] - origin - x).abs();
                distance(a).total_cmp(&distance(b))
            })
            .unwrap_or(line.start)
    }

    /// Move a caret `delta` lines, keeping as close to `goal_x` as the target line allows. `None`
    /// when the move would leave the layout, the caller's cue to carry on into the neighbouring
    /// block.
    ///
    /// `goal_x` is the caller's to remember, so that walking down through a short line returns to
    /// the starting column; a shell keeps it until the caret moves horizontally.
    #[must_use]
    pub fn step(&self, offset: usize, delta: isize, goal_x: f32) -> Option<usize> {
        let from = self.line_at(offset) as isize;
        let to = from.checked_add(delta)?;
        if to < 0 || to as usize >= self.lines.len() {
            return None;
        }
        Some(self.offset_at(to as usize, goal_x))
    }
}

/// Break `fragments` into lines no wider than `width`, greedily, at UAX #14 break opportunities. A
/// `width` of zero or less means do not wrap: one line per mandatory break.
pub fn wrap(fragments: &[Fragment<'_>], width: f32, metrics: &dyn Metrics) -> Layout {
    wrap_set(fragments, width, metrics, &Setting::default())
}

/// Where a line sits across its measure (`fo:text-align`, `doc/odt-format.md` §5c fact 8), left
/// to right only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
    Justify,
}

impl Align {
    /// ODF's spelling: `start`/`left`, `center`, `end`/`right`, `justify`; anything else, or
    /// nothing, is the start.
    #[must_use]
    pub fn parse(value: Option<&str>) -> Align {
        match value.map(str::trim) {
            Some("center") => Align::Center,
            Some("end" | "right") => Align::End,
            Some("justify") => Align::Justify,
            _ => Align::Start,
        }
    }

    /// How far right a line whose text is `content` wide starts in a measure `available` wide,
    /// and how much wider each of its `spaces` interior spaces is set; `last` is the paragraph's
    /// last line, which justification leaves alone.
    #[must_use]
    pub fn fit(self, available: f32, content: f32, spaces: usize, last: bool) -> (f32, f32) {
        let slack = (available - content).max(0.0);
        match self {
            Align::Start => (0.0, 0.0),
            Align::Center => (slack / 2.0, 0.0),
            Align::End => (slack, 0.0),
            Align::Justify if last || spaces == 0 => (0.0, 0.0),
            Align::Justify => (0.0, slack / spaces as f32),
        }
    }
}

/// How a paragraph is set, beyond its text and its measure. The default is what a plain screen
/// draws: no indent, a tab as wide as the provider says, every line at the start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setting {
    /// How far the first line starts in from the others, breaking that much shorter
    /// (`fo:text-indent`, `doc/odt-format.md` §5c fact 11). A negative indent hangs.
    pub first: f32,
    pub tabs: Tabs,
    pub align: Align,
    /// How a justified paragraph's last line is set (`fo:text-align-last`): at the start, centred
    /// or justified too (`doc/odt-format.md` §5c fact 53). Any other alignment ignores it.
    pub last: Align,
    /// Whether a justified line with no space to widen spreads its letters instead
    /// (`style:justify-single-word`).
    pub single_word: bool,
    /// Whether words may be hyphenated at the end of a line, and how (`fo:hyphenate`,
    /// `doc/odt-format.md` §5c fact 55).
    pub hyphenate: Option<Hyphenate>,
    /// The objects set at their own size rather than measured — a picture set as a character —
    /// each by the character offset of the fragment it is.
    pub objects: Vec<(usize, Object)>,
    /// What stands in front of the first line, outside its text — a list label in a face of its
    /// own: the first line grows to hold it as it would an object.
    pub label: Object,
    /// The least height of every line (`style:line-height-at-least`), what it adds above the
    /// text (`doc/odt-format.md` §5c fact 96).
    pub least: f32,
}

/// Something set as a character of its line: as wide as it is, reaching `above` the baseline
/// and `below` it. A line holding one grows to hold it, the rest of the paragraph's do not.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Object {
    pub width: f32,
    pub above: f32,
    pub below: f32,
}

/// Hyphenation as a paragraph asks for it: its language, and the fewest letters a break leaves
/// before it and after it (`fo:hyphenation-remain-char-count`, `-push-char-count`; zero for
/// whatever the language's patterns ask).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Hyphenate {
    pub language: String,
    pub head: usize,
    pub tail: usize,
}

/// How a tab character's text lines up against its stop (`style:type`, rng:13921).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TabAlign {
    /// The text after the tab starts at the stop.
    Left,
    /// It ends at the stop.
    Right,
    /// It is centred on the stop.
    Center,
    /// Its first occurrence of this character sits at the stop — a column of figures.
    Decimal(char),
}

/// One tab stop: where, in the caller's unit from the paragraph's left edge, and how text meets it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabStop {
    pub position: f32,
    pub align: TabAlign,
    /// What fills the gap the tab leaves — `style:leader-text`, the dots of a table of
    /// contents. Drawing it is the caller's; it changes nothing about where text goes.
    pub leader: Option<char>,
}

/// Where a paragraph's tabs go (`doc/odt-format.md` §5c, fact 13): its own stops in order, then a
/// stop every `interval` past the last of them — `style:tab-stop-distance`, measured from the
/// paragraph's left edge as the explicit stops are. The default, no stops and no interval, leaves
/// a tab as wide as the provider says it is, which is what every screen draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tabs {
    pub stops: Vec<TabStop>,
    pub interval: f32,
    /// How far past the end of the line a stop is still where it says (`doc/odt-format.md` §5c
    /// fact 32): none, unless the document lets tabs run into the margin.
    pub reach: f32,
}

impl Tabs {
    /// Whether this places a tab at all, rather than leaving it the provider's width.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.stops.is_empty() && self.interval <= 0.0
    }

    /// The first stop past `x`: one of the paragraph's own, else the next whole interval past
    /// both `x` and the last of its own. `None` when there is neither. Left of the paragraph's
    /// edge — a hanging first line — the edge is a stop too (`doc/odt-format.md` §5c fact 76).
    #[must_use]
    pub fn next(&self, x: f32) -> Option<TabStop> {
        const EPS: f32 = 1e-3;
        let own = self.stops.iter().find(|stop| stop.position > x + EPS);
        if x < -EPS && own.is_none_or(|stop| stop.position > EPS) {
            return Some(TabStop {
                position: 0.0,
                align: TabAlign::Left,
                leader: None,
            });
        }
        if let Some(stop) = own {
            return Some(*stop);
        }
        if self.interval <= 0.0 {
            return None;
        }
        let from = self.stops.last().map_or(x, |stop| stop.position.max(x));
        let n = ((from + EPS) / self.interval).floor() + 1.0;
        Some(TabStop {
            position: n * self.interval,
            align: TabAlign::Left,
            leader: None,
        })
    }
}

/// How much wider than its room a line may come out and still fit: LibreOffice measures in whole
/// twips, so text exactly as wide as a cell rounded up to them fits where the exact sum is a
/// hair short (`doc/odt-format.md` §5c fact 72) — a twentieth of a point, in the unit points
/// are measured in, and nothing visible in any other.
const FIT_SLACK: f32 = 0.05;

/// Everything that decides a layout, the floats by their bits.
impl std::hash::Hash for Setting {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        // Destructured, so a field added to `Setting` does not compile until it is fed.
        let Setting {
            first,
            tabs,
            align,
            last,
            single_word,
            hyphenate,
            objects,
            label,
            least,
        } = self;
        first.to_bits().hash(state);
        least.to_bits().hash(state);
        [label.width, label.above, label.below]
            .map(f32::to_bits)
            .hash(state);
        for (at, object) in objects {
            at.hash(state);
            [object.width, object.above, object.below]
                .map(f32::to_bits)
                .hash(state);
        }
        align.hash(state);
        last.hash(state);
        single_word.hash(state);
        hyphenate.hash(state);
        tabs.interval.to_bits().hash(state);
        tabs.reach.to_bits().hash(state);
        for stop in &tabs.stops {
            stop.position.to_bits().hash(state);
            stop.align.hash(state);
            stop.leader.hash(state);
        }
    }
}

/// U+00AD: where a word may break, shown as a hyphen only when it does.
pub(crate) const SOFT_HYPHEN: char = '\u{AD}';

/// U+200B: where a line may break, with no width whatever a face gives it — a face without the
/// character would measure its missing-glyph box.
pub const ZERO_WIDTH_SPACE: char = '\u{200B}';

/// Take every [`ZERO_WIDTH_SPACE`]'s width out of `advances`, one cumulative advance per character
/// of `text`.
fn without_zero_widths(text: &str, advances: &mut [f32]) {
    let mut removed = 0.0;
    let mut before = 0.0;
    for (c, advance) in text.chars().zip(advances.iter_mut()) {
        let own = *advance - before;
        before = *advance;
        if c == ZERO_WIDTH_SPACE {
            removed += own;
        }
        *advance -= removed;
    }
}

/// Where a line may end, by byte: UAX #14 as Writer tailors it (`doc/odt-format.md` §5c fact
/// 57). An en dash is read as an em dash, the same length in UTF-8; nothing breaks right after
/// a solidus, and something does between a space and one; a hyphen-minus between digits is a
/// break.
fn breaks(text: &str) -> Vec<(usize, BreakOpportunity)> {
    let tailored = text.replace('\u{2013}', "\u{2014}");
    let bytes = text.as_bytes();
    let mut out: Vec<(usize, BreakOpportunity)> = linebreaks(&tailored)
        .filter(|&(at, _)| at == text.len() || !text[..at].ends_with('/'))
        .collect();
    let mut added = false;
    for (at, _) in text.match_indices('-') {
        let digit = |i: Option<usize>| i.and_then(|i| bytes.get(i)).is_some_and(u8::is_ascii_digit);
        if digit(at.checked_sub(1)) && digit(Some(at + 1)) {
            out.push((at + 1, BreakOpportunity::Allowed));
            added = true;
        }
    }
    for (at, _) in text.match_indices(" /") {
        out.push((at + 1, BreakOpportunity::Allowed));
        added = true;
    }
    if added {
        out.sort_by_key(|&(at, _)| at);
        out.dedup_by_key(|&mut (at, _)| at);
    }
    out
}

/// Whether `c` belongs with the character before it, so that a word broken inside is never
/// broken before it: a combining mark, a joiner, a variation selector or a skin tone.
// ponytail: ranges rather than grapheme clusters; a spacing mark in an Indic script is not
// among them.
fn joins(c: char) -> bool {
    matches!(c,
        '\u{0300}'..='\u{036F}'
        | '\u{1AB0}'..='\u{1AFF}'
        | '\u{1DC0}'..='\u{1DFF}'
        | '\u{200C}'..='\u{200D}'
        | '\u{20D0}'..='\u{20FF}'
        | '\u{FE00}'..='\u{FE0F}'
        | '\u{FE20}'..='\u{FE2F}'
        | '\u{1F3FB}'..='\u{1F3FF}'
        | '\u{E0100}'..='\u{E01EF}')
}

/// [`wrap`], set as `setting` says. Every tab character is advanced to its stop on its own line —
/// which depends on where the line starts, so tabs are placed *while* breaking rather than
/// measured once beforehand — and each line is then aligned, so every caret x is where the ink is.
pub fn wrap_set(
    fragments: &[Fragment<'_>],
    width: f32,
    metrics: &dyn Metrics,
    setting: &Setting,
) -> Layout {
    let (first, tabs) = (setting.first, &setting.tabs);
    // One `advances` call per fragment, concatenated into a single cumulative array over the
    // whole text. `xs[i]` is the x of caret offset `i`, before any line breaking.
    let mut xs = Vec::with_capacity(64);
    xs.push(0.0);
    let mut text = String::new();
    let mut heights: Vec<f32> = Vec::new();
    let mut ascents: Vec<f32> = Vec::new();
    let mut fragment_advances = Vec::new();
    // Each soft hyphen, by character offset, with the width of the hyphen it shows as when a
    // line breaks after it.
    let mut hyphens: Vec<(usize, f32)> = Vec::new();
    // Where each fragment starts, in characters, for finding the style a hyphen is set in.
    let mut starts: Vec<usize> = Vec::with_capacity(fragments.len());
    // Each object, by the character offset it is at.
    let mut objects: Vec<(usize, Object)> = Vec::new();
    // Each fragment's ascent and what its line has below the baseline, `None` for an object.
    let mut vertical: Vec<Option<(f32, f32)>> = Vec::with_capacity(fragments.len());
    for fragment in fragments {
        starts.push(xs.len() - 1);
        let origin = *xs.last().expect("xs starts with one element");
        fragment_advances.clear();
        let object = setting
            .objects
            .iter()
            .find(|(at, _)| *at == xs.len() - 1 && !fragment.text.is_empty());
        if let Some(&(_, object)) = object {
            objects.push((xs.len() - 1, object));
            let count = fragment.text.chars().count().max(1) as f32;
            for (at, _) in fragment.text.chars().enumerate() {
                xs.push(origin + object.width * (at + 1) as f32 / count);
            }
            text.push_str(fragment.text);
            vertical.push(None);
            continue;
        }
        metrics.advances(fragment.text, fragment.style, &mut fragment_advances);
        if fragment.text.contains(ZERO_WIDTH_SPACE) {
            without_zero_widths(fragment.text, &mut fragment_advances);
        }
        for advance in &fragment_advances {
            xs.push(origin + advance);
        }
        if fragment.text.contains(SOFT_HYPHEN) {
            let mut hyphen = Vec::new();
            metrics.advances("-", fragment.style, &mut hyphen);
            let width = hyphen.last().copied().unwrap_or(0.0);
            let base = xs.len() - 1 - fragment_advances.len();
            for (at, c) in fragment.text.chars().enumerate() {
                if c == SOFT_HYPHEN {
                    hyphens.push((base + at, width));
                }
            }
        }
        text.push_str(fragment.text);
        let (line, ascent) = (
            metrics.line_height(fragment.style),
            metrics.ascent(fragment.style),
        );
        heights.push(line);
        ascents.push(ascent);
        vertical.push(Some((ascent, line - ascent)));
    }
    let len = xs.len() - 1;
    // What a line is set by when it has nothing to say: the tallest fragment of the paragraph.
    let only_objects = !objects.is_empty() && heights.is_empty();
    let height = if only_objects {
        0.0
    } else {
        heights.iter().copied().fold(0.0_f32, f32::max).max(1.0)
    };
    // An empty paragraph has no fragment to ask, and still has a line to sit on; one of objects
    // alone is only as tall as they are (`doc/odt-format.md` §5c fact 29).
    let baseline = match ascents.iter().copied().reduce(f32::max) {
        Some(ascent) => ascent,
        None if only_objects => 0.0,
        None => metrics.ascent(&TextStyle::default()),
    };

    // UAX #14 hands back *byte* indices; everything else here counts characters, so map once.
    let mut char_of_byte = vec![0usize; text.len() + 1];
    for (index, (byte, _)) in text.char_indices().enumerate() {
        char_of_byte[byte] = index;
    }
    char_of_byte[text.len()] = len;
    let chars: Vec<char> = text.chars().collect();

    // Every place a line may end, in characters: UAX #14's, and inside a word where the
    // paragraph is hyphenated and the language's patterns allow.
    let mut opportunities: Vec<(usize, BreakOpportunity)> = breaks(&text)
        .into_iter()
        .map(|(byte, opportunity)| (char_of_byte[byte], opportunity))
        .collect();
    if let Some(hyphenate) = &setting.hyphenate {
        let width_at = |at: usize| {
            let fragment = &fragments[starts.partition_point(|&start| start <= at) - 1];
            let mut hyphen = Vec::new();
            metrics.advances("-", fragment.style, &mut hyphen);
            hyphen.last().copied().unwrap_or(0.0)
        };
        let mut word = 0;
        while word < chars.len() {
            if !chars[word].is_alphabetic() {
                word += 1;
                continue;
            }
            let end = (word..chars.len())
                .find(|&at| !chars[at].is_alphabetic())
                .unwrap_or(chars.len());
            // A word the document hyphenates itself is left as it says.
            let manual = hyphens.iter().any(|&(at, _)| (word..end).contains(&at));
            if !manual {
                let letters: String = chars[word..end].iter().collect();
                for point in metrics.hyphens(
                    &hyphenate.language,
                    &letters,
                    hyphenate.head,
                    hyphenate.tail,
                ) {
                    let at = word + point;
                    hyphens.push((at - 1, width_at(at - 1)));
                    opportunities.push((at, BreakOpportunity::Allowed));
                }
            }
            word = end;
        }
        opportunities.sort_by_key(|&(at, _)| at);
        opportunities.dedup_by_key(|&mut (at, _)| at);
    }

    // The hyphen a line ending at `end` shows: a soft hyphen's, when the line breaks right after
    // one, and never on the paragraph's last line.
    let hyphen_at = |end: usize| -> f32 {
        if end >= len {
            return 0.0;
        }
        hyphens
            .iter()
            .find(|&&(at, _)| at + 1 == end)
            .map_or(0.0, |&(_, width)| width)
    };
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut last_fit: Option<usize> = None;
    let mut top = 0.0;
    // A line's ascent and what it has below its baseline: the largest of the fragments it shows
    // characters of, a line break aside — a 12 pt break ending a line of 8 pt words does not
    // make it a 12 pt line (`doc/odt-format.md` §5c fact 70) — or, showing none, of those it
    // touches.
    let extents = |start: usize, end: usize| -> (f32, f32) {
        let wider = |a: Option<(f32, f32)>, (ascent, descent): (f32, f32)| {
            Some(a.map_or((ascent, descent), |(x, y)| (x.max(ascent), y.max(descent))))
        };
        let (mut shown, mut touched) = (None, None);
        for (index, extent) in vertical.iter().enumerate() {
            let Some(extent) = *extent else {
                continue;
            };
            let from = starts[index];
            let to = starts.get(index + 1).copied().unwrap_or(len);
            if from == to {
                if from == start {
                    touched = wider(touched, extent);
                }
                continue;
            }
            let (lo, hi) = (from.max(start), to.min(end));
            if lo >= hi {
                continue;
            }
            if (lo..hi).any(|c| chars[c] != '\n') {
                shown = wider(shown, extent);
            } else {
                touched = wider(touched, extent);
            }
        }
        shown.or(touched).unwrap_or((baseline, height - baseline))
    };
    let push = |start: usize, end: usize, top: &mut f32, lines: &mut Vec<Line>| {
        let (ascent, descent) = extents(start, end);
        // Taller where an object on it, or the label before the first, reaches past its text.
        let label = lines.is_empty().then_some(&setting.label);
        let (up, down) = objects
            .iter()
            .filter(|(at, _)| (start..end).contains(at))
            .map(|(_, object)| object)
            .chain(label)
            .fold((0.0_f32, 0.0_f32), |(up, down), object| {
                (
                    up.max(object.above - ascent),
                    down.max(object.below - descent),
                )
            });
        let natural = ascent + descent + up + down;
        let up = up + (setting.least - natural).max(0.0);
        let height = natural.max(setting.least).max(1.0);
        lines.push(Line {
            start,
            end,
            width: xs[end] - xs[start],
            height,
            top: *top,
            shift: 0.0,
            stretch: 0.0,
            letters: 0.0,
            hyphen: hyphen_at(end),
            raise: ascent + up - baseline,
        });
        *top += height;
    };

    let text_chars = &chars;
    let tabbed = !tabs.is_empty() && chars.contains(&'\t');
    let advance: Vec<f32> = if tabbed {
        xs.array_windows().map(|[prev, next]| next - prev).collect()
    } else {
        Vec::new()
    };
    // The cumulative x of each character from `start` to `end`, on a line that begins `origin`
    // in from the paragraph's left edge, with every tab on it at its stop.
    //
    // A stop is kept up to `tabs.reach` past the end of the line, and the text set against it
    // hangs there: the answer is how far, which fitting the line leaves out. Further out, a
    // right stop stands at the end of the line, and a tab to any other fills the rest of it, so
    // the text after it goes to the next (`doc/odt-format.md` §5c fact 32).
    let place = |start: usize, end: usize, origin: f32, out: &mut Vec<f32>| -> f32 {
        let room = if width > 0.0 {
            width - origin
        } else {
            f32::INFINITY
        };
        out.clear();
        out.push(0.0);
        let mut x = 0.0_f32;
        let mut hang = 0.0_f32;
        for i in start..end {
            let step = match chars[i] {
                '\t' => match tabs.next(origin + x) {
                    None => advance[i],
                    Some(stop)
                        if stop.position - origin > room + tabs.reach + 1e-3
                            && stop.align != TabAlign::Right =>
                    {
                        (room - x).max(0.0)
                    }
                    Some(stop) => {
                        let position = (stop.position - origin).min(room + tabs.reach);
                        // What lines up against the stop: the text after the tab, to the next
                        // tab or the line's end, trailing spaces aside — or to the decimal sign.
                        let mut run = 0.0_f32;
                        let mut visible = 0.0_f32;
                        for j in i + 1..end {
                            match (chars[j], stop.align) {
                                ('\t', _) => break,
                                (c, TabAlign::Decimal(sign)) if c == sign => break,
                                _ => {}
                            }
                            run += advance[j];
                            if !chars[j].is_whitespace() {
                                visible = run;
                            }
                        }
                        let lead = match stop.align {
                            TabAlign::Left => 0.0,
                            TabAlign::Center => visible / 2.0,
                            TabAlign::Right | TabAlign::Decimal(_) => visible,
                        };
                        let step = (position - lead - x).max(0.0);
                        // Only a stop past the end lets its text hang; after one inside the
                        // line, the text wraps at the edge.
                        hang = if position > room { tabs.reach } else { 0.0 };
                        step
                    }
                },
                _ => advance[i],
            };
            x += step;
            out.push(x);
        }
        hang
    };
    let scratch = std::cell::RefCell::new(Vec::new());
    let span = |from: usize, to: usize, first_line: bool| {
        if tabbed {
            let mut out = scratch.borrow_mut();
            let hang = place(from, to, if first_line { first } else { 0.0 }, &mut out);
            out.last().copied().unwrap_or(0.0) - hang
        } else {
            xs[to] - xs[from]
        }
    };

    // The first line has the indent less room; every other line the whole width.
    let room_on = |first_line: bool| width - if first_line { first } else { 0.0 };
    // The spaces a break would end the line with hang past the margin, as they do in every word
    // processor: they are part of the line and take no room on it.
    let fits = |from: usize, to: usize, first_line: bool| {
        let visible = (from..to)
            .rev()
            .find(|&i| !text_chars[i].is_whitespace())
            .map_or(from, |i| i + 1);
        width <= 0.0
            || span(from, visible, first_line) + hyphen_at(to) <= room_on(first_line) + FIT_SLACK
    };

    // After a run of spaces where UAX #14 has no opportunity: a break there only when one of the
    // spaces is the first thing past the measure, as Writer breaks.
    let mut spaced: Vec<(usize, Option<BreakOpportunity>)> = Vec::new();
    for at in 1..len {
        if chars[at - 1] == ' '
            && chars[at] != ' '
            && opportunities
                .binary_search_by_key(&at, |&(at, _)| at)
                .is_err()
        {
            spaced.push((at, None));
        }
    }
    let mut points: Vec<(usize, Option<BreakOpportunity>)> = opportunities
        .into_iter()
        .map(|(at, opportunity)| (at, Some(opportunity)))
        .collect();
    if !spaced.is_empty() {
        points.extend(spaced);
        points.sort_by_key(|&(at, _)| at);
    }

    // A run too wide for a line of its own, broken after as many characters as fit, at least
    // one a line, until what is left fits (`doc/odt-format.md` §5c fact 61).
    let split = |start: &mut usize, at: usize, top: &mut f32, lines: &mut Vec<Line>| {
        while *start < at && !fits(*start, at, lines.is_empty()) {
            let first_line = lines.is_empty();
            let room = room_on(first_line);
            let from = *start;
            let end = (from + 2..at)
                .take_while(|&end| span(from, end, first_line) <= room + FIT_SLACK)
                .filter(|&end| !joins(chars[end]))
                .last()
                .unwrap_or(from + 1);
            push(from, end, top, lines);
            *start = end;
        }
    };
    for (at, opportunity) in points {
        if at <= start {
            continue;
        }
        let Some(opportunity) = opportunity else {
            let first_line = lines.is_empty();
            let room = room_on(first_line);
            if width > 0.0 && fits(start, at, first_line) && span(start, at, first_line) > room {
                push(start, at, &mut top, &mut lines);
                start = at;
                last_fit = None;
            }
            continue;
        };
        // Overflowed the line in hand. Close it at the last opportunity that fitted — and if
        // none did, this run is wider than the whole line, so it gets a line of its own further
        // down. A mandatory break is checked here too: the end of a paragraph is still allowed
        // to be the moment a line turns out not to fit.
        if !fits(start, at, lines.is_empty())
            && let Some(end) = last_fit
        {
            push(start, end, &mut top, &mut lines);
            start = end;
        }

        // Writer does not break before a solidus that is itself the first thing past the measure.
        let overflowing_solidus = || {
            let first_line = lines.is_empty();
            let room = room_on(first_line);
            chars.get(at) == Some(&'/')
                && span(start, at, first_line) <= room
                && span(start, at + 1, first_line) > room
        };
        if opportunity == BreakOpportunity::Mandatory {
            split(&mut start, at, &mut top, &mut lines);
            if at > start {
                push(start, at, &mut top, &mut lines);
            }
            start = at;
            last_fit = None;
        } else if overflowing_solidus() {
        } else if fits(start, at, lines.is_empty()) {
            last_fit = Some(at);
        } else {
            split(&mut start, at, &mut top, &mut lines);
            last_fit = (at > start).then_some(at);
        }
    }
    // Every text ends in a mandatory break but an empty one.
    if lines.is_empty() {
        push(0, 0, &mut top, &mut lines);
    }

    // The tabs are placed line by line now the lines are known: every caret x on a line is then
    // measured past its tabs' stops, which is what a caret, a click and the ink all read.
    let xs = if tabbed {
        let mut placed = Vec::with_capacity(xs.len());
        placed.push(0.0);
        let mut out = Vec::new();
        for (i, line) in lines.iter_mut().enumerate() {
            place(
                line.start,
                line.end,
                if i == 0 { first } else { 0.0 },
                &mut out,
            );
            let base = *placed.last().expect("starts with one element");
            placed.extend(out[1..].iter().map(|x| base + x));
            line.width = out.last().copied().unwrap_or(0.0);
        }
        placed
    } else {
        xs
    };

    let mut layout = Layout {
        lines: lines.into(),
        xs: xs.into(),
        baseline,
        first,
    };
    if setting.align != Align::Start {
        layout.align(setting, width, &chars);
    }
    layout
}

impl Layout {
    /// Place every line across a measure `width` wide. What is aligned is the line up to what
    /// [`Line::ends`] counts, its first line's indent included.
    fn align(&mut self, setting: &Setting, width: f32, chars: &[char]) {
        let natural = self.xs.to_vec();
        let mut xs = natural.clone();
        let mut lines = self.lines.to_vec();
        let count = lines.len();
        // How much wider everything before the line in hand has been set.
        let mut added = 0.0_f32;
        for (at, slot) in lines.iter_mut().enumerate() {
            let line = *slot;
            let last = at + 1 == count;
            let indent = self.indent_of(line.start);
            let (visible_end, end) = line.ends(chars, last);
            let content = (natural[end] - natural[line.start] + indent + line.hyphen).min(width);
            let spaces = (line.start..visible_end)
                .filter(|&i| chars[i] == ' ')
                .count();
            // A justified paragraph's last line is set as `fo:text-align-last` says.
            let (align, last) = match (setting.align, last, setting.last) {
                (Align::Justify, true, Align::Justify) => (Align::Justify, false),
                (Align::Justify, true, Align::Center) => (Align::Center, true),
                (align, last, _) => (align, last),
            };
            let (shift, stretch) = align.fit(width, content, spaces, last);
            // A line with no space to widen spreads its letters, when its style says so: an
            // equal gap after every one but the last.
            let letters = match visible_end.saturating_sub(line.start) {
                n if setting.single_word
                    && align == Align::Justify
                    && !last
                    && spaces == 0
                    && n > 1 =>
                {
                    (width - content).max(0.0) / (n - 1) as f32
                }
                _ => 0.0,
            };
            let mut interior = 0usize;
            for i in line.start..line.end {
                if i < visible_end && chars[i] == ' ' {
                    interior += 1;
                }
                let spread = (i + 1)
                    .min(visible_end.saturating_sub(1))
                    .saturating_sub(line.start);
                xs[i + 1] += added + stretch * interior as f32 + letters * spread as f32;
            }
            let spread = visible_end.saturating_sub(line.start + 1);
            let wider = stretch * interior as f32 + letters * spread as f32;
            added += wider;
            slot.shift = shift;
            slot.stretch = stretch;
            slot.letters = letters;
            slot.width += wider;
        }
        self.xs = xs.into();
        self.lines = lines.into();
    }
}

/// Where a scroll must be for a stretch `from..from + length` to sit at the middle of a view
/// `view` long over content `content` long — focus mode's line being typed. Held back at either
/// end of the content, so the first and last lines stay where they can be.
#[must_use]
pub fn centre(view: f64, content: f64, from: f64, length: f64) -> f64 {
    (from + length / 2.0 - view / 2.0).clamp(0.0, (content - view).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_centred_stretch_sits_at_the_middle_until_an_end_holds_it() {
        assert_eq!(centre(400.0, 2000.0, 990.0, 20.0), 800.0, "the middle");
        assert_eq!(centre(400.0, 2000.0, 50.0, 20.0), 0.0, "the start");
        assert_eq!(centre(400.0, 2000.0, 1950.0, 20.0), 1600.0, "the end");
        assert_eq!(centre(400.0, 300.0, 250.0, 20.0), 0.0, "nothing to scroll");
    }

    /// An object is as wide as it says and makes only its own line taller, lowering that line's
    /// baseline by what it reaches above the text; a paragraph of objects alone is only as tall
    /// as they are (`doc/odt-format.md` §5c facts 29 and 66).
    #[test]
    fn an_object_takes_its_own_room_on_its_own_line() {
        let style = TextStyle::default();
        let fragments = [
            Fragment {
                text: "ab ",
                style: &style,
            },
            Fragment {
                text: "\u{fffc}",
                style: &style,
            },
            Fragment {
                text: " cd ef gh",
                style: &style,
            },
        ];
        let object = Object {
            width: 3.0,
            above: 2.0,
            below: 0.5,
        };
        let setting = Setting {
            objects: vec![(3, object)],
            ..Setting::default()
        };
        let layout = wrap_set(&fragments, 9.0, &Fixed, &setting);
        let lines = layout.lines();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(layout.x_at(4) - layout.x_at(3), 3.0);
        // Fixed's lines are 1 tall with the baseline 0.8 down: 1.2 more above, 0.3 more below.
        assert!((lines[0].height - 2.5).abs() < 1e-5, "{}", lines[0].height);
        assert!((layout.baseline_of(&lines[0]) - 2.0).abs() < 1e-5);
        assert!((lines[1].height - 1.0).abs() < 1e-5);
        assert!((lines[1].top - 2.5).abs() < 1e-5);
        assert_eq!(layout.baseline_of(&lines[1]), layout.baseline());

        let alone = [Fragment {
            text: "\u{fffc}",
            style: &style,
        }];
        let setting = Setting {
            objects: vec![(0, object)],
            ..Setting::default()
        };
        let layout = wrap_set(&alone, 9.0, &Fixed, &setting);
        assert!((layout.lines()[0].height - 2.5).abs() < 1e-5);
        assert!((layout.baseline_of(&layout.lines()[0]) - 2.0).abs() < 1e-5);
    }

    fn plain(text: &str) -> Layout {
        let style = TextStyle::default();
        let fragments = [Fragment {
            text,
            style: &style,
        }];
        wrap(&fragments, 0.0, &Fixed)
    }

    fn indent(first: f32) -> Setting {
        Setting {
            first,
            ..Setting::default()
        }
    }

    fn aligned(text: &str, width: f32, align: Align, first: f32) -> Layout {
        let style = TextStyle::default();
        let fragments = [Fragment {
            text,
            style: &style,
        }];
        let setting = Setting {
            first,
            tabs: Tabs::default(),
            align,
            ..Setting::default()
        };
        wrap_set(&fragments, width, &Fixed, &setting)
    }

    #[test]
    fn a_zero_width_space_takes_no_room_and_keeps_its_place() {
        let layout = plain("a\u{200B}b");
        assert_eq!(layout.x_at(1), 1.0);
        assert_eq!(layout.x_at(2), 1.0, "after it is where before it was");
        assert_eq!(layout.x_at(3), 2.0);
        assert_eq!(
            plain("\u{200B}").lines().len(),
            1,
            "alone it is still a line"
        );
    }

    #[test]
    fn odfs_spellings_of_an_alignment_are_read_and_anything_else_is_the_start() {
        assert_eq!(Align::parse(Some("center")), Align::Center);
        assert_eq!(Align::parse(Some("end")), Align::End);
        assert_eq!(Align::parse(Some("right")), Align::End);
        assert_eq!(Align::parse(Some("justify")), Align::Justify);
        assert_eq!(Align::parse(Some("left")), Align::Start);
        assert_eq!(Align::parse(Some("start")), Align::Start);
        assert_eq!(Align::parse(Some("sideways")), Align::Start);
        assert_eq!(Align::parse(None), Align::Start);
    }

    #[test]
    fn centre_and_end_shift_a_line_and_widen_nothing() {
        assert_eq!(Align::Center.fit(100.0, 40.0, 3, false), (30.0, 0.0));
        assert_eq!(Align::End.fit(100.0, 40.0, 3, true), (60.0, 0.0));
        assert_eq!(Align::Start.fit(100.0, 40.0, 3, false), (0.0, 0.0));
        // A line wider than its measure starts at the margin.
        assert_eq!(Align::Center.fit(100.0, 140.0, 2, false), (0.0, 0.0));
    }

    #[test]
    fn justification_shares_the_slack_between_the_spaces_except_on_the_last_line() {
        assert_eq!(Align::Justify.fit(100.0, 70.0, 3, false), (0.0, 10.0));
        assert_eq!(Align::Justify.fit(100.0, 70.0, 3, true), (0.0, 0.0));
        assert_eq!(Align::Justify.fit(100.0, 70.0, 0, false), (0.0, 0.0));
        assert_eq!(Align::Justify.fit(100.0, 140.0, 2, false), (0.0, 0.0));
    }

    #[test]
    fn a_centred_line_puts_its_carets_and_its_clicks_where_the_ink_is() {
        // "aaaa " / "bb": four visible on a measure of six, then two.
        let layout = aligned("aaaa bb", 6.0, Align::Center, 0.0);
        let lines: Vec<(usize, usize)> = layout.lines().iter().map(|l| (l.start, l.end)).collect();
        assert_eq!(lines, vec![(0, 5), (5, 7)]);
        assert_eq!(layout.lines()[0].shift, 1.0);
        assert_eq!(layout.lines()[1].shift, 2.0);
        assert_eq!(layout.x_at(0), 1.0);
        assert_eq!(layout.x_at(2), 3.0);
        assert_eq!(layout.x_at(5), 2.0, "the second line's first caret");
        assert_eq!(layout.x_at(7), 4.0);
        assert_eq!(layout.offset_at(0, 3.2), 2);
        assert_eq!(layout.offset_at(1, 0.0), 5, "left of the line is its start");
        assert_eq!(layout.step(1, 1, layout.x_at(1)), Some(5));
    }

    #[test]
    fn a_soft_broken_lines_end_has_an_x_of_its_own() {
        let layout = at("aaaa bb", 6.0);
        assert_eq!(
            layout.x_at(5),
            0.0,
            "the shared offset reads as the next line's start"
        );
        assert_eq!(layout.x_on(0, 5), 5.0);
        assert_eq!(layout.x_on(1, 5), 0.0);
        assert_eq!(layout.x_on(1, 7), 2.0);
    }

    #[test]
    fn an_end_aligned_last_line_counts_its_trailing_spaces() {
        // `doc/odt-format.md` §5c fact 19.
        assert_eq!(aligned("X", 10.0, Align::End, 0.0).x_at(0), 9.0);
        assert_eq!(aligned("X ", 10.0, Align::End, 0.0).x_at(0), 8.0);
    }

    #[test]
    fn a_justified_line_widens_its_interior_spaces_and_leaves_the_last_line() {
        // "aa bb " is five visible on a measure of nine: the one space takes the four spare.
        let layout = aligned("aa bb cccc", 9.0, Align::Justify, 0.0);
        let lines: Vec<(usize, usize)> = layout.lines().iter().map(|l| (l.start, l.end)).collect();
        assert_eq!(lines, vec![(0, 6), (6, 10)]);
        assert_eq!(layout.lines()[0].stretch, 4.0);
        assert_eq!(layout.x_at(2), 2.0, "before the space");
        assert_eq!(layout.x_at(3), 7.0, "after it");
        assert_eq!(
            layout.x_at(5),
            9.0,
            "the last visible character ends at the measure"
        );
        assert_eq!(layout.offset_at(0, 6.9), 3);
        assert_eq!(layout.offset_at(0, 3.0), 2);
        // The last line is set as it would be unjustified.
        assert_eq!(layout.lines()[1].stretch, 0.0);
        assert_eq!(layout.x_at(6), 0.0);
        assert_eq!(layout.x_at(10), 4.0);
    }

    #[test]
    fn every_justified_line_reaches_the_measure_not_only_the_first() {
        let layout = aligned("aa bb cc dd ee", 7.0, Align::Justify, 0.0);
        let lines: Vec<(usize, usize)> = layout.lines().iter().map(|l| (l.start, l.end)).collect();
        assert_eq!(lines, vec![(0, 6), (6, 12), (12, 14)]);
        assert_eq!(layout.lines()[0].stretch, 2.0);
        assert_eq!(layout.lines()[1].stretch, 2.0);
        assert_eq!(layout.x_at(5), 7.0);
        assert_eq!(layout.x_at(11), 7.0);
        assert_eq!(layout.x_at(6), 0.0);
        assert_eq!(layout.x_at(14), 2.0);
    }

    #[test]
    fn a_first_line_indent_is_part_of_what_is_aligned() {
        let layout = aligned("aaaa", 10.0, Align::End, 2.0);
        assert_eq!(layout.x_at(4), 10.0, "the text ends at the measure");
        assert_eq!(layout.x_at(0), 6.0);
    }

    #[test]
    fn no_alignment_and_no_measure_leave_a_layout_as_it_was() {
        assert_eq!(
            aligned("aaaa bb", 10.0, Align::Start, 0.0),
            at("aaaa bb", 10.0)
        );
        assert_eq!(
            aligned("aaaa bb", 0.0, Align::Center, 0.0),
            plain("aaaa bb")
        );
    }

    fn at(text: &str, width: f32) -> Layout {
        let style = TextStyle::default();
        let fragments = [Fragment {
            text,
            style: &style,
        }];
        wrap(&fragments, width, &Fixed)
    }

    /// The lines as strings, which is what every assertion below is really about.
    fn rendered(text: &str, layout: &Layout) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        layout
            .lines()
            .iter()
            .map(|line| chars[line.start..line.end].iter().collect())
            .collect()
    }

    /// A provider whose text is ten units tall with an ascent of seven, unless the style asks
    /// for a size, in which case both scale with it — enough to tell max-of-ascents from
    /// anything else.
    struct Tall;

    impl Metrics for Tall {
        fn advances(&self, text: &str, style: &TextStyle, out: &mut Vec<f32>) {
            Fixed.advances(text, style, out);
        }
        fn line_height(&self, style: &TextStyle) -> f32 {
            10.0 * scale(style)
        }
        fn ascent(&self, style: &TextStyle) -> f32 {
            7.0 * scale(style)
        }
    }

    fn scale(style: &TextStyle) -> f32 {
        if style.font_size.is_some() { 2.0 } else { 1.0 }
    }

    /// `doc/odt-format.md` §5c fact 72: text a hair wider than its room still fits.
    #[test]
    fn text_a_hair_too_wide_still_fits() {
        assert_eq!(at("abc", 2.98).lines().len(), 1);
        assert_eq!(
            at("abc", 2.9).lines().len(),
            2,
            "more than a hair is too wide"
        );
    }

    /// `doc/odt-format.md` §5c fact 70: small words, a big break ending their line, then big
    /// words — the first line is as tall as its small words, the second as its big ones.
    #[test]
    fn each_line_is_as_tall_as_what_it_shows() {
        let small = TextStyle::default();
        let big = TextStyle {
            font_size: Some("24pt".into()),
            ..TextStyle::default()
        };
        let layout = wrap(
            &[
                Fragment {
                    text: "ab",
                    style: &small,
                },
                Fragment {
                    text: "\n",
                    style: &big,
                },
                Fragment {
                    text: "CD",
                    style: &big,
                },
            ],
            0.0,
            &Tall,
        );
        let lines = layout.lines();
        assert_eq!(lines.len(), 2);
        assert_eq!(
            (lines[0].height, layout.baseline_of(&lines[0])),
            (10.0, 7.0)
        );
        assert_eq!((lines[1].top, lines[1].height), (10.0, 20.0));
        assert_eq!(layout.baseline_of(&lines[1]), 14.0);
    }

    #[test]
    fn a_line_sits_on_the_largest_ascent_in_it() {
        let small = TextStyle::default();
        let big = TextStyle {
            font_size: Some("24pt".into()),
            ..TextStyle::default()
        };
        let one = wrap(
            &[Fragment {
                text: "ab",
                style: &small,
            }],
            0.0,
            &Tall,
        );
        assert_eq!(one.baseline(), 7.0);
        let mixed = wrap(
            &[
                Fragment {
                    text: "ab",
                    style: &small,
                },
                Fragment {
                    text: "CD",
                    style: &big,
                },
            ],
            0.0,
            &Tall,
        );
        assert_eq!(mixed.baseline(), 14.0);
        assert_eq!(mixed.lines()[0].height, 20.0);
    }

    #[test]
    fn a_provider_that_knows_no_ascent_puts_the_baseline_four_fifths_down() {
        assert_eq!(plain("x").baseline(), 0.8);
        assert_eq!(
            plain("").baseline(),
            0.8,
            "an empty block still has a line to sit on"
        );
    }

    /// `doc/odt-format.md` §5c fact 11: a first-line indent starts the first line further in and
    /// breaks it shorter by as much; every other line is as it was. A negative one hangs.
    #[test]
    fn a_first_line_indent_moves_and_shortens_the_first_line_alone() {
        let style = TextStyle::default();
        let text = "aaaa bbbb cccc dd";
        let fragments = [Fragment {
            text,
            style: &style,
        }];
        let indented = wrap_set(&fragments, 10.0, &Fixed, &indent(3.0));
        let lines: Vec<(usize, usize)> =
            indented.lines().iter().map(|l| (l.start, l.end)).collect();
        // "aaaa " fits the seven left on the first line; "aaaa bbbb" would not.
        assert_eq!(lines, vec![(0, 5), (5, 15), (15, 17)]);
        assert_eq!(indented.x_at(0), 3.0);
        assert_eq!(indented.x_at(2), 5.0);
        assert_eq!(
            indented.x_at(6),
            1.0,
            "the second line starts at the margin"
        );
        assert_eq!(
            indented.offset_at(0, 3.5),
            0,
            "a click at the indent is the first character"
        );
        assert_eq!(indented.offset_at(0, 5.0), 2);
        let hanging = wrap_set(&fragments, 10.0, &Fixed, &indent(-2.0));
        assert_eq!(hanging.lines()[0].end, 10, "twelve wide: \"aaaa bbbb \"");
        assert_eq!(
            wrap_set(&fragments, 10.0, &Fixed, &indent(0.0)),
            wrap(&fragments, 10.0, &Fixed)
        );
    }

    #[test]
    fn a_width_of_zero_means_one_line() {
        let layout = plain("the cat sat on the mat");
        assert_eq!(layout.lines().len(), 1);
        assert_eq!(layout.len(), 22);
        assert_eq!(
            layout.lines()[0],
            Line {
                start: 0,
                end: 22,
                width: 22.0,
                height: 1.0,
                top: 0.0,
                shift: 0.0,
                stretch: 0.0,
                letters: 0.0,
                hyphen: 0.0,
                raise: 0.0,
            }
        );
    }

    /// A click's height finds its line, and a click above or below the paragraph finds the
    /// nearest one rather than nothing.
    #[test]
    fn a_height_finds_the_nearest_line() {
        let layout = at("the cat sat on the mat", 10.0);
        assert_eq!(layout.lines().len(), 3);
        assert_eq!(layout.line_at_y(0.0), 0);
        assert_eq!(layout.line_at_y(1.5), 1, "one unit per line under Fixed");
        assert_eq!(layout.line_at_y(-50.0), 0, "above the block");
        assert_eq!(layout.line_at_y(500.0), 2, "below it");
        assert_eq!(
            plain("").line_at_y(3.0),
            0,
            "an empty block has its one line"
        );
    }

    #[test]
    fn text_breaks_at_the_last_opportunity_that_fits() {
        let text = "the cat sat on the mat";
        let layout = at(text, 10.0);
        // "the cat " is 8 and fits; "the cat sat" is 11 and does not. "sat on the" is 10 and
        // fits, the space after it hanging past the margin as it does in every word processor.
        assert_eq!(
            rendered(text, &layout),
            vec!["the cat ", "sat on the ", "mat"]
        );
        // Trailing spaces stay on the line they ended, so End puts the caret after them.
        assert_eq!(layout.lines()[0].end, 8);
    }

    /// Writer's tailoring of UAX #14, `doc/odt-format.md` §5c fact 57.
    #[test]
    fn a_line_breaks_where_writer_breaks_it() {
        let ends = |text: &str| -> Vec<usize> {
            breaks(text)
                .into_iter()
                .filter(|&(at, _)| at < text.len())
                .map(|(at, _)| at)
                .collect()
        };
        assert_eq!(ends("and/or x"), [7], "no break after a solidus");
        assert_eq!(ends("a / b"), [2, 4], "but between a space and one");
        assert_eq!(ends("2019–2020"), [4, 7], "before and after an en dash");
        assert_eq!(
            ends("10-12 A-1 x -5"),
            [3, 6, 10, 12],
            "after a hyphen between digits"
        );
    }

    /// A space past the measure breaks the line after it even where UAX #14 has no break, and a
    /// solidus past it takes the word before down with it.
    #[test]
    fn a_space_past_the_measure_is_a_break_whatever_follows() {
        let text = "cc aa ! b";
        assert_eq!(rendered(text, &at(text, 5.5)), ["cc aa ", "! b"]);
        assert_eq!(rendered(text, &at(text, 6.0)), ["cc ", "aa ! b"]);
        assert_eq!(rendered(text, &at(text, 6.5)), ["cc ", "aa ! b"]);
        assert_eq!(rendered(text, &at(text, 0.0)), [text], "with no measure");
        let text = "cc aa /b";
        assert_eq!(rendered(text, &at(text, 6.5)), ["cc ", "aa /b"]);
        assert_eq!(rendered(text, &at(text, 6.0)), ["cc ", "aa /b"]);
        assert_eq!(rendered(text, &at(text, 7.0)), ["cc aa ", "/b"]);
        assert_eq!(rendered(text, &at(text, 7.5)), ["cc aa ", "/b"]);
    }

    /// `doc/odt-format.md` §5c fact 61: a word wider than the line takes a line of its own and is
    /// broken inside after as many characters as fit; what follows its last piece sets on.
    #[test]
    fn a_word_wider_than_the_line_is_broken_where_the_line_ends() {
        let text = "a supercalifragilistic b";
        assert_eq!(
            rendered(text, &at(text, 6.0)),
            ["a ", "superc", "alifra", "gilist", "ic b"]
        );
        // The paragraph's end is no exception, nor a line narrower than one letter.
        assert_eq!(rendered("abcde", &at("abcde", 2.0)), ["ab", "cd", "e"]);
        assert_eq!(rendered("abc", &at("abc", 0.5)), ["a", "b", "c"]);
        // A soft hyphen left over from a word just broken is no line of its own.
        let broken = at("ab\u{AD}cd", 0.5);
        let ends: Vec<_> = broken.lines().iter().map(|l| (l.start, l.end)).collect();
        assert_eq!(ends, [(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)]);
        // Never between a letter and its combining mark.
        assert_eq!(
            rendered("abe\u{301}cd", &at("abe\u{301}cd", 3.0)),
            ["ab", "e\u{301}c", "d"]
        );
    }

    /// UAX #14, not "split on spaces" — the difference is the point of taking the dependency.
    #[test]
    fn breaking_follows_unicode_rather_than_ascii_spaces() {
        // A hyphen is a break opportunity and there is no space anywhere in this string.
        let text = "well-known-example";
        let layout = at(text, 12.0);
        assert_eq!(rendered(text, &layout), vec!["well-known-", "example"]);

        // A no-break space is not one, so the words it joins go down together.
        let text = "a aaa\u{a0}bbb";
        assert_eq!(rendered(text, &at(text, 7.5)), ["a ", "aaa\u{a0}bbb"]);
    }

    #[test]
    fn a_mandatory_break_ends_a_line_however_short_it_is() {
        let text = "a\nbb\nccc";
        let layout = at(text, 100.0);
        assert_eq!(layout.lines().len(), 3);
        // The newline stays on the line it ended, exactly as a trailing space does.
        assert_eq!(rendered(text, &layout), vec!["a\n", "bb\n", "ccc"]);
    }

    #[test]
    fn an_empty_text_is_one_empty_line_rather_than_none() {
        // A shell still has to put a caret somewhere and draw a cursor of some height.
        let layout = plain("");
        assert_eq!(layout.lines().len(), 1);
        assert!(layout.is_empty());
        assert_eq!(layout.height(), 1.0);
        assert_eq!(layout.line_at(0), 0);
        assert_eq!(layout.x_at(0), 0.0);
    }

    #[test]
    fn every_caret_offset_has_an_x_relative_to_its_own_line() {
        let text = "the cat sat on the mat";
        let layout = at(text, 10.0);
        // Offset 0 and the start of the second line are both at x 0.
        assert_eq!(layout.x_at(0), 0.0);
        assert_eq!(layout.x_at(8), 0.0, "start of line 2, not 8 units in");
        assert_eq!(layout.x_at(11), 3.0, "\"sat\" is three characters along");
    }

    #[test]
    fn a_caret_at_a_soft_break_belongs_to_the_later_line() {
        let text = "the cat sat on the mat";
        let layout = at(text, 10.0);
        assert_eq!(layout.line_at(7), 0);
        assert_eq!(
            layout.line_at(8),
            1,
            "walking off the end lands on the next line"
        );
        // Except at the very end, which has nowhere later to go.
        assert_eq!(layout.line_at(layout.len()), layout.lines().len() - 1);
    }

    #[test]
    fn hit_testing_rounds_to_the_nearer_caret() {
        let text = "the cat sat on the mat";
        let layout = at(text, 10.0);
        assert_eq!(layout.offset_at(0, 0.0), 0);
        assert_eq!(layout.offset_at(0, 2.4), 2, "left half of a character");
        assert_eq!(layout.offset_at(0, 2.6), 3, "right half puts it after");
        assert_eq!(
            layout.offset_at(0, 999.0),
            8,
            "past the end clamps to the line"
        );
    }

    #[test]
    fn stepping_by_lines_keeps_the_goal_column_and_reports_leaving() {
        let text = "the cat sat on the mat";
        let layout = at(text, 10.0);
        let start = 3; // "the|"
        let goal = layout.x_at(start);
        let down = layout.step(start, 1, goal).expect("there is a line below");
        assert_eq!(layout.line_at(down), 1);
        assert_eq!(layout.x_at(down), goal, "same column");

        // Up from the top and down from the bottom leave the layout, which is the caller's cue
        // to carry into the neighbouring block.
        assert!(layout.step(start, -1, goal).is_none());
        assert!(layout.step(layout.len(), 1, goal).is_none());
    }

    #[test]
    fn fragments_are_measured_separately_and_laid_out_as_one_text() {
        // Two character styles in one paragraph: the offsets run across both, which is what
        // lets a caret address the paragraph rather than a run.
        let a = TextStyle::default();
        let b = TextStyle {
            font_weight: Some("bold".to_owned()),
            ..TextStyle::default()
        };
        let fragments = [
            Fragment {
                text: "the cat ",
                style: &a,
            },
            Fragment {
                text: "sat down",
                style: &b,
            },
        ];
        let layout = wrap(&fragments, 10.0, &Fixed);
        assert_eq!(layout.len(), 16);
        assert_eq!(layout.lines().len(), 2);
        assert_eq!(layout.lines()[0].end, 8);
        assert_eq!(
            layout.x_at(11),
            3.0,
            "three characters into the second line"
        );
    }

    /// Bidi is excluded (`doc/text-layout.md`, decision 1); this asserts only that RTL text does
    /// not crash or lose characters.
    #[test]
    fn right_to_left_text_lays_out_left_to_right_without_losing_anything() {
        let text = "\u{5e9}\u{5dc}\u{5d5}\u{5dd} world";
        let layout = at(text, 5.0);
        let total: usize = layout.lines().iter().map(Line::len).sum();
        assert_eq!(
            total,
            text.chars().count(),
            "every character is on some line"
        );
    }

    fn tabbed(text: &str, width: f32, first: f32, tabs: &Tabs) -> Layout {
        let style = TextStyle::default();
        let fragments = [Fragment {
            text,
            style: &style,
        }];
        let setting = Setting {
            first,
            tabs: tabs.clone(),
            ..Setting::default()
        };
        wrap_set(&fragments, width, &Fixed, &setting)
    }

    fn stop(position: f32, align: TabAlign) -> TabStop {
        TabStop {
            position,
            align,
            leader: None,
        }
    }

    /// `doc/odt-format.md` §5c fact 13: with no stops of its own a paragraph's tabs go to the
    /// next whole interval — `A` and `Longer` reach the same column.
    #[test]
    fn a_tab_goes_to_the_next_interval() {
        let tabs = Tabs {
            stops: vec![],
            interval: 4.0,
            reach: 0.0,
        };
        let short = tabbed("A\tB", 0.0, 0.0, &tabs);
        assert_eq!(short.x_at(2), 4.0, "B at the first stop");
        let long = tabbed("Longer\tB", 0.0, 0.0, &tabs);
        assert_eq!(long.x_at(7), 8.0, "past 6, the next stop is 8");
        let exact = tabbed("Four\tB", 0.0, 0.0, &tabs);
        assert_eq!(exact.x_at(5), 8.0, "a stop already reached is no stop");
    }

    #[test]
    fn a_paragraphs_own_stops_come_first_and_the_interval_after_them() {
        let tabs = Tabs {
            stops: vec![stop(10.0, TabAlign::Left)],
            interval: 4.0,
            reach: 0.0,
        };
        let layout = tabbed("a\tb\tc", 0.0, 0.0, &tabs);
        assert_eq!(layout.x_at(2), 10.0, "its own stop, not the interval's 4");
        assert_eq!(layout.x_at(4), 12.0, "then the interval past the last stop");
    }

    /// `doc/odt-format.md` §5c fact 32: past the end of the line, a right stop stands at the end,
    /// and what is set against it fills the line up to there before the rest wraps.
    #[test]
    fn a_right_stop_past_the_end_of_the_line_stands_at_its_end() {
        let at = |position| Tabs {
            stops: vec![stop(position, TabAlign::Right)],
            interval: 0.0,
            reach: 0.0,
        };
        let short = tabbed("Guidance\t2", 40.0, 0.0, &at(100.0));
        assert_eq!(short.lines().len(), 1);
        assert!(
            (short.x_at(9) - 39.0).abs() < 1e-3,
            "ending at 40: {}",
            short.x_at(9)
        );
        // On a line of 10, `x`, its tab and three `ab`s fit only with the tab one wide: the
        // words end flush at 10, and the last two wrap.
        let long = tabbed("x\tab ab ab ab ab", 10.0, 0.0, &at(100.0));
        let lines: Vec<_> = long.lines().iter().map(|l| (l.start, l.end)).collect();
        assert_eq!(lines, [(0, 11), (11, 16)], "{lines:?}");
        assert_eq!(long.x_at(2), 2.0);
    }

    /// A document that lets tabs run into the margin keeps a stop up to its reach past the end,
    /// a right stop's text hanging out to it on the same line, and no further.
    #[test]
    fn a_stop_within_reach_of_the_line_is_kept_there() {
        let at = |position, align| Tabs {
            stops: vec![stop(position, align)],
            interval: 0.0,
            reach: 20.0,
        };
        let near = tabbed("Guidance\t2", 40.0, 0.0, &at(50.0, TabAlign::Right));
        assert_eq!(near.lines().len(), 1);
        assert_eq!(near.x_at(9), 49.0, "ending at the stop, in the margin");
        let far = tabbed("Guidance\t2", 40.0, 0.0, &at(100.0, TabAlign::Right));
        assert_eq!(far.x_at(9), 59.0, "held at the reach");
        let left = tabbed("AAA\tshort", 40.0, 0.0, &at(45.0, TabAlign::Left));
        assert_eq!(left.lines().len(), 1);
        assert_eq!(left.x_at(4), 45.0, "a left stop's text starts at it");
        let hair = tabbed("AAA\tshort", 40.0, 0.0, &at(60.0 + 1e-3, TabAlign::Left));
        assert_eq!(hair.lines()[0].width, 60.0, "a hair past the reach");
        let past = tabbed("AAA\tshort", 40.0, 0.0, &at(61.0, TabAlign::Left));
        assert_eq!(past.lines()[0].width, 40.0, "the tab fills its line");
        assert_eq!(past.x_at(4), 0.0, "and the text starts the next");
    }

    /// Text against a stop past the end of the line hangs by as much as it overflows, as far as the
    /// reach and no further; a stop on the end itself is inside the line.
    #[test]
    fn text_hangs_past_the_line_by_its_overflow_and_up_to_the_reach() {
        let at = |position| Tabs {
            stops: vec![stop(position, TabAlign::Left)],
            interval: 0.0,
            reach: 20.0,
        };
        let lines = |text, position| tabbed(text, 40.0, 0.0, &at(position)).lines().len();
        assert_eq!(lines("aa AAA\tshortish", 45.0), 1, "13 over, within reach");
        assert_eq!(
            lines("\tshortish more", 45.0),
            1,
            "18 over, from the start of the line"
        );
        assert_eq!(lines("aa AAA\tshortish words more", 45.0), 2, "26 over");
        assert_eq!(
            lines("aa AAA\tshort", 40.0),
            2,
            "a stop on the end is no hanging one"
        );
    }

    /// Only text against a stop past the end of the line hangs into the reach: after a stop
    /// inside it, a paragraph wraps at its edge as it would with no reach at all (`doc/odt-format.md`
    /// §5c fact 32).
    #[test]
    fn text_after_a_stop_inside_the_line_wraps_at_its_edge() {
        let tabs = Tabs {
            stops: Vec::new(),
            interval: 4.0,
            reach: 20.0,
        };
        let layout = tabbed("\taaaa bbbb cccc dddd", 20.0, 0.0, &tabs);
        assert_eq!(layout.lines().len(), 2);
        assert!(
            layout.lines()[0].width <= 20.0,
            "the first line, {}, ends at the edge",
            layout.lines()[0].width
        );
    }

    /// Past the end of the line, a left stop's tab fills the line, and the text after it starts
    /// the next one.
    #[test]
    fn a_left_stop_past_the_end_of_the_line_sends_its_text_to_the_next() {
        let tabs = Tabs {
            stops: vec![stop(60.0, TabAlign::Left)],
            interval: 0.0,
            reach: 0.0,
        };
        let layout = tabbed("AAA\tshort", 40.0, 0.0, &tabs);
        let lines: Vec<_> = layout.lines().iter().map(|l| (l.start, l.end)).collect();
        assert_eq!(lines, [(0, 4), (4, 9)]);
        assert_eq!(layout.x_at(4), 0.0);
    }

    #[test]
    fn right_centre_and_decimal_stops_line_their_text_up_against_the_stop() {
        let at = |align| Tabs {
            stops: vec![stop(20.0, align)],
            interval: 0.0,
            reach: 0.0,
        };
        let right = tabbed("x\tPage 3", 0.0, 0.0, &at(TabAlign::Right));
        assert_eq!(right.x_at(2), 14.0, "six characters ending at 20");
        assert_eq!(right.lines()[0].width, 20.0);
        let centre = tabbed("x\tmid", 0.0, 0.0, &at(TabAlign::Center));
        assert_eq!(centre.x_at(2), 18.5);
        let decimal = tabbed("x\t123.45", 0.0, 0.0, &at(TabAlign::Decimal('.')));
        assert_eq!(decimal.x_at(5), 20.0, "the point at the stop");
        let two = Tabs {
            stops: vec![stop(20.0, TabAlign::Right), stop(30.0, TabAlign::Left)],
            ..Tabs::default()
        };
        let two = tabbed("x\tab\tcd", 0.0, 0.0, &two);
        assert_eq!((two.x_at(4), two.x_at(5)), (20.0, 30.0), "to the next tab");
        let out = tabbed("a\tb", 20.0, 5.0, &at_far());
        assert_eq!(out.x_at(3), 20.0, "at the end of an indented line");
    }

    /// A right stop past the end of any line here.
    fn at_far() -> Tabs {
        Tabs {
            stops: vec![stop(40.0, TabAlign::Right)],
            ..Tabs::default()
        }
    }

    /// A stop is measured from the paragraph's left edge, so on a first line set in by its indent
    /// the tab is that much shorter — and on the next line it starts from the edge again.
    #[test]
    fn stops_are_from_the_paragraphs_edge_on_every_line() {
        let tabs = Tabs {
            stops: vec![],
            interval: 4.0,
            reach: 0.0,
        };
        let layout = tabbed("a\tb c\td", 6.0, 2.0, &tabs);
        let lines: Vec<_> = layout.lines().iter().map(|l| (l.start, l.end)).collect();
        assert_eq!(lines, [(0, 4), (4, 7)]);
        assert_eq!(
            layout.x_at(2),
            4.0,
            "the first line: 2 in, `a`, the tab to 4"
        );
        assert_eq!(layout.x_at(6), 4.0, "the second: `c` at 0, the tab to 4");
    }

    /// `doc/odt-format.md` §5c fact 76: on a first line hanging out of its paragraph, the
    /// paragraph's edge is a stop too, in order with its own — a table of contents' number, its
    /// tab, and the entry's text lined up with the lines below.
    #[test]
    fn a_hanging_first_line_tabs_to_the_paragraphs_edge() {
        let right = stop(100.0, TabAlign::Right);
        let with = |stops: Vec<TabStop>| Tabs {
            stops,
            interval: 0.0,
            reach: 0.0,
        };
        let entry = tabbed("15N\tText\t33", 0.0, -10.0, &with(vec![right]));
        assert_eq!(entry.x_at(4), 0.0, "the text at the edge");
        assert_eq!(entry.x_at(9), 98.0, "the page number against its stop");
        let before = tabbed(
            "N\tText",
            0.0,
            -10.0,
            &with(vec![stop(-5.0, TabAlign::Left), right]),
        );
        assert_eq!(
            before.x_at(2),
            -5.0,
            "a stop of its own before the edge comes first"
        );
        let after = tabbed(
            "N\tText",
            0.0,
            -10.0,
            &with(vec![stop(5.0, TabAlign::Left), right]),
        );
        assert_eq!(after.x_at(2), 0.0, "the edge comes before a stop past it");
        let level = tabbed("N\tText", 0.0, 0.0, &with(vec![right]));
        assert_eq!(
            level.x_at(2),
            96.0,
            "a line that does not hang has no such stop"
        );
    }

    #[test]
    fn with_no_stops_a_tab_is_as_wide_as_the_provider_says() {
        let plain = tabbed("a\tb", 0.0, 0.0, &Tabs::default());
        assert_eq!(plain.x_at(2), 2.0);
        assert_eq!(
            plain,
            wrap(
                &[Fragment {
                    text: "a\tb",
                    style: &TextStyle::default()
                }],
                0.0,
                &Fixed
            )
        );
    }

    /// A soft hyphen is a place a word may break: a line broken there shows a hyphen, which
    /// must fit on it, and a line not broken there shows nothing.
    #[test]
    fn a_line_broken_at_a_soft_hyphen_makes_room_for_its_hyphen() {
        let style = TextStyle::default();
        let set = |text: &str, width: f32| {
            wrap(
                &[Fragment {
                    text,
                    style: &style,
                }],
                width,
                &Fixed,
            )
            .lines()
            .iter()
            .map(|line| (line.start, line.end, line.hyphen))
            .collect::<Vec<_>>()
        };
        // `xy abc` and a hyphen are seven, one more than the six there are room for, so the line
        // breaks at the space; `abc` and its hyphen then fit on the next.
        assert_eq!(
            set("xy abc\u{AD}def", 6.0),
            [(0, 3, 0.0), (3, 7, 1.0), (7, 10, 0.0)]
        );
        // Without the hyphen's width `xy abc` and the soft hyphen would have fitted in seven.
        assert_eq!(set("xy abc\u{AD}def", 7.0)[0], (0, 3, 0.0));
        assert_eq!(set("xy abc\u{AD}def", 8.0)[0], (0, 7, 1.0));
        // Unbroken, it shows nothing; and the paragraph's end is never hyphenated.
        assert_eq!(set("abc\u{AD}def", 100.0), [(0, 7, 0.0)]);
        assert_eq!(set("abc\u{AD}", 3.0).last().map(|l| l.2), Some(0.0));
        // In a column no wider than the hyphen, every character is still on one line only.
        for text in ["ab\u{AD}cd", "a\u{AD}b", "abc\u{AD}\u{AD}d e"] {
            let lines = set(text, 0.5);
            let joined = lines.array_windows().all(|[a, b]| a.1 == b.0 && a.0 < a.1);
            assert!(joined, "{text:?}: {lines:?}");
            assert_eq!(lines.last().unwrap().1, text.chars().count(), "{text:?}");
        }
    }

    #[test]
    fn a_hyphen_wider_than_the_column_leaves_the_next_line_full() {
        struct LongHyphen;
        impl Metrics for LongHyphen {
            fn advances(&self, text: &str, style: &TextStyle, out: &mut Vec<f32>) {
                Fixed.advances(text, style, out);
                if text == "-" {
                    *out = vec![3.0];
                }
            }
            fn line_height(&self, style: &TextStyle) -> f32 {
                Fixed.line_height(style)
            }
        }
        let style = TextStyle::default();
        let text = "ab\u{AD}cd";
        let layout = wrap(
            &[Fragment {
                text,
                style: &style,
            }],
            2.0,
            &LongHyphen,
        );
        assert_eq!(rendered(text, &layout).last().unwrap(), "cd");
    }

    #[test]
    fn a_solidus_ends_a_line_only_at_the_end_of_the_text() {
        let text = "aaaa/bb cc/";
        assert_eq!(rendered(text, &at(text, 6.0)), ["aaaa/b", "b cc/"]);
        assert_eq!(rendered("aaa/", &at("aaa/", 2.0)), ["aa", "a/"]);
    }

    /// `doc/odt-format.md` §5c fact 53: a justified paragraph's last line set as
    /// `fo:text-align-last` says, and a line of one word spread only when its style says so.
    #[test]
    fn a_justified_last_line_is_set_as_its_style_says() {
        let style = TextStyle::default();
        let set = |text: &str, last: Align, single_word: bool| {
            let setting = Setting {
                align: Align::Justify,
                last,
                single_word,
                ..Setting::default()
            };
            wrap_set(
                &[Fragment {
                    text,
                    style: &style,
                }],
                20.0,
                &Fixed,
                &setting,
            )
        };
        // `aa bb cc`, eight wide, in twenty: twelve to spread over two spaces, or six each side.
        let start = set("aa bb cc", Align::Start, false);
        assert_eq!((start.lines()[0].shift, start.x_at(8)), (0.0, 8.0));
        let centred = set("aa bb cc", Align::Center, false);
        assert_eq!(centred.lines()[0].shift, 6.0);
        let justified = set("aa bb cc", Align::Justify, false);
        assert_eq!((justified.x_at(3), justified.x_at(8)), (9.0, 20.0));
        // One word: left alone, or its letters spread with a gap after each but the last.
        let word = set("abcde", Align::Justify, false);
        assert_eq!(word.x_at(5), 5.0);
        let spread = set("abcde", Align::Justify, true);
        assert_eq!(spread.lines()[0].letters, 15.0 / 4.0);
        assert_eq!(
            (spread.x_at(1), spread.x_at(4), spread.x_at(5)),
            (4.75, 19.0, 20.0)
        );
        // Two words, a line each: each spread to the measure.
        let two = set("abcde fghijklmnopqrst", Align::Justify, true);
        let lines: Vec<_> = two.lines().iter().map(|l| (l.start, l.letters)).collect();
        assert_eq!(lines, [(0, 15.0 / 4.0), (6, 5.0 / 14.0)]);
        assert_eq!((two.x_at(5), two.x_at(6), two.x_at(21)), (20.0, 0.0, 20.0));
        assert_eq!((two.lines()[0].width, two.lines()[1].width), (21.0, 20.0));
    }

    /// `Fixed`, knowing that `hyphenation` breaks as `hy-phen-ation`.
    struct Hyphenating;

    impl Metrics for Hyphenating {
        fn advances(&self, text: &str, style: &TextStyle, out: &mut Vec<f32>) {
            Fixed.advances(text, style, out);
        }
        fn line_height(&self, style: &TextStyle) -> f32 {
            Fixed.line_height(style)
        }
        fn hyphens(&self, language: &str, word: &str, head: usize, tail: usize) -> Vec<usize> {
            if language != "en" || word != "hyphenation" {
                return Vec::new();
            }
            [2, 6]
                .into_iter()
                .filter(|&p| p >= head && 11 - p >= tail)
                .collect()
        }
    }

    /// A hyphenated paragraph breaks inside a word at the last point that fits with its hyphen
    /// (`doc/odt-format.md` §5c fact 55); an unhyphenated one never does.
    #[test]
    fn a_hyphenated_paragraph_breaks_a_word_at_its_last_point_that_fits() {
        let style = TextStyle::default();
        let set = |hyphenate: Option<Hyphenate>, width: f32| {
            let setting = Setting {
                hyphenate,
                ..Setting::default()
            };
            wrap_set(
                &[Fragment {
                    text: "so hyphenation",
                    style: &style,
                }],
                width,
                &Hyphenating,
                &setting,
            )
            .lines()
            .iter()
            .map(|line| (line.start, line.end, line.hyphen))
            .collect::<Vec<_>>()
        };
        let en = |head, tail| {
            Some(Hyphenate {
                language: "en".into(),
                head,
                tail,
            })
        };
        // `so hyphen-` is ten wide: it fits in ten. In six, `so hy-`, then `phen-` and `ation`.
        assert_eq!(set(en(0, 0), 10.0), [(0, 9, 1.0), (9, 14, 0.0)]);
        assert_eq!(set(en(0, 0), 6.0), [(0, 5, 1.0), (5, 9, 1.0), (9, 14, 0.0)]);
        // Three letters before a break at the least: in seven, `so hy-` is not a line, so the
        // break is at the space and `hyphen-` fits on the next.
        assert_eq!(set(en(0, 0), 7.0), [(0, 5, 1.0), (5, 9, 1.0), (9, 14, 0.0)]);
        assert_eq!(set(en(3, 0), 7.0), [(0, 3, 0.0), (3, 9, 1.0), (9, 14, 0.0)]);
        // Unhyphenated, `hyphenation` is wider than ten and broken where the line ends.
        assert_eq!(set(None, 10.0), [(0, 3, 0.0), (3, 13, 0.0), (13, 14, 0.0)]);
        assert_eq!(
            set(
                Some(Hyphenate {
                    language: "fr".into(),
                    head: 0,
                    tail: 0
                }),
                10.0
            ),
            [(0, 3, 0.0), (3, 13, 0.0), (13, 14, 0.0)]
        );
    }

    #[test]
    fn a_provider_says_nothing_of_identity_and_never_hyphenates_unless_it_knows_how() {
        assert_eq!(Fixed.identity(), None);
        assert_eq!(
            Fixed.hyphens("en", "hyphenation", 2, 2),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn a_line_holds_its_ends_and_nothing_outside_them() {
        let line = Line {
            start: 2,
            end: 5,
            width: 3.0,
            height: 1.0,
            top: 0.0,
            shift: 0.0,
            stretch: 0.0,
            letters: 0.0,
            hyphen: 0.0,
            raise: 0.0,
        };
        assert!(!line.is_empty());
        assert!(Line { end: 2, ..line }.is_empty());
        assert!(line.holds(2) && line.holds(5));
        assert!(!line.holds(1) && !line.holds(6));
    }

    #[test]
    fn a_layout_is_as_long_and_as_tall_as_its_text() {
        assert!(plain("").is_empty());
        assert!(!plain("a").is_empty());
        assert_eq!(plain("a\nb\nc").height(), 3.0);
        let two = plain("a\nb");
        assert_eq!(two.line_at_y(0.99), 0);
        assert_eq!(two.line_at_y(1.0), 1, "the next line starts where one ends");
    }

    #[test]
    fn a_lines_end_is_where_its_indent_and_alignment_put_it() {
        let layout = aligned("ab", 10.0, Align::Center, 2.0);
        // The indent, then half of what is left of ten after the indent and two letters.
        assert_eq!(layout.x_on(0, 0), 5.0);
        assert_eq!(layout.x_on(0, 2), 7.0);
        assert_eq!(layout.x_on(9, 0), 0.0, "no such line");
    }

    #[test]
    fn a_step_reaches_the_first_line_and_no_further() {
        let layout = plain("ab\ncd");
        assert_eq!(layout.step(4, -1, 1.0), Some(1));
        assert_eq!(layout.step(1, -1, 1.0), None);
        assert_eq!(layout.step(1, 0, 2.0), Some(2));
    }

    #[test]
    fn tabs_place_nothing_without_stops_or_an_interval() {
        assert!(Tabs::default().is_empty());
        assert!(
            !Tabs {
                interval: 1.0,
                ..Tabs::default()
            }
            .is_empty()
        );
        assert!(
            !Tabs {
                stops: vec![stop(1.0, TabAlign::Left)],
                ..Tabs::default()
            }
            .is_empty()
        );
        let layout = tabbed("\tx", 20.0, -2.0, &Tabs::default());
        assert_eq!(
            layout.x_at(2) - layout.x_at(1),
            1.0,
            "a hanging line's tab is the provider's width too"
        );
    }

    #[test]
    fn the_next_stop_is_strictly_past_where_the_text_is() {
        let tabs = Tabs {
            stops: vec![stop(1.0, TabAlign::Left), stop(3.0, TabAlign::Left)],
            ..Tabs::default()
        };
        assert_eq!(tabs.next(1.0).map(|s| s.position), Some(3.0));
        assert_eq!(tabs.next(1.0 - 1e-3).map(|s| s.position), Some(3.0));
        assert_eq!(
            tabs.next(-1e-3).map(|s| s.position),
            Some(1.0),
            "not past the edge"
        );
        assert_eq!(
            tabs.next(-1.0).map(|s| s.position),
            Some(0.0),
            "the edge first"
        );
        let at_the_edge = Tabs {
            stops: vec![stop(1e-3, TabAlign::Left)],
            ..Tabs::default()
        };
        assert_eq!(
            at_the_edge.next(-1.0).map(|s| s.position),
            Some(1e-3),
            "a stop at the edge is the edge"
        );
    }

    #[test]
    fn every_part_of_a_setting_tells_two_apart() {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        let hash =
            |setting: &Setting| BuildHasherDefault::<DefaultHasher>::default().hash_one(setting);
        let plain = Setting::default();
        for other in [
            indent(1.0),
            Setting {
                align: Align::Center,
                ..Setting::default()
            },
            Setting {
                tabs: Tabs {
                    interval: 2.0,
                    ..Tabs::default()
                },
                ..Setting::default()
            },
        ] {
            assert_ne!(hash(&plain), hash(&other), "{other:?}");
        }
        assert_eq!(hash(&plain), hash(&Setting::default()));
    }

    #[test]
    fn a_hyphen_between_digits_breaks_only_before_a_digit() {
        let at = |text: &str| {
            breaks(text)
                .into_iter()
                .map(|(at, _)| at)
                .collect::<Vec<_>>()
        };
        assert!(at("12-34").contains(&3));
        assert!(!at("1-.5").contains(&2), "{:?}", at("1-.5"));
    }

    #[test]
    fn a_last_word_ending_in_a_solidus_is_still_broken_to_fit() {
        let layout = at("abcdef/", 3.0);
        assert!(
            layout.lines().iter().all(|line| line.width <= 3.0),
            "{:?}",
            layout.lines()
        );
    }

    /// The lines of fragments set as `setting` says, in a face of ten units a line, twenty
    /// where `true` marks a fragment as big.
    fn mixed(parts: &[(&str, bool)], width: f32, setting: &Setting) -> Layout {
        let small = TextStyle::default();
        let big = TextStyle {
            font_size: Some("24pt".into()),
            ..TextStyle::default()
        };
        let fragments: Vec<Fragment> = parts
            .iter()
            .map(|&(text, large)| Fragment {
                text,
                style: if large { &big } else { &small },
            })
            .collect();
        wrap_set(&fragments, width, &Tall, setting)
    }

    fn heights(layout: &Layout) -> Vec<f32> {
        layout.lines().iter().map(|line| line.height).collect()
    }

    #[test]
    fn a_line_is_measured_by_the_fragments_on_it_alone() {
        let plain = Setting::default();
        let layout = mixed(&[("aaa ", true), ("bbb", false)], 4.0, &plain);
        assert_eq!(heights(&layout), [20.0, 10.0]);
        // A line showing nothing is as tall as what it touches, an empty run at its start too.
        let layout = mixed(&[("a\n", false), ("", true), ("\n", false)], 9.0, &plain);
        assert_eq!(heights(&layout), [10.0, 20.0]);
        assert_eq!(mixed(&[], 9.0, &plain).baseline(), 7.0, "no text at all");
    }

    #[test]
    fn an_object_alone_on_its_line_sits_on_a_line_of_text() {
        let object = Object {
            width: 4.0,
            above: 1.0,
            below: 1.0,
        };
        let setting = Setting {
            objects: vec![(4, object)],
            ..Setting::default()
        };
        let layout = mixed(&[("aaa ", false), ("\u{fffc}", false)], 4.0, &setting);
        assert_eq!(heights(&layout), [10.0, 10.0]);
        // One in a paragraph with no text at all stands on its own line, one above it.
        let setting = Setting {
            objects: vec![(0, object)],
            ..Setting::default()
        };
        let alone = mixed(&[("\u{fffc}", false)], 9.0, &setting);
        assert_eq!((alone.baseline(), alone.lines()[0].raise), (0.0, 1.0));
        // An object standing for two characters shares its width between them.
        let setting = Setting {
            objects: vec![(0, object)],
            ..Setting::default()
        };
        let layout = mixed(&[("ab", false)], 9.0, &setting);
        assert_eq!((layout.x_at(1), layout.x_at(2)), (2.0, 4.0));
    }

    #[test]
    fn a_least_height_is_added_above_the_text_of_every_line_shorter_than_it() {
        let setting = Setting {
            least: 15.0,
            ..Setting::default()
        };
        let layout = mixed(&[("aaa bbb ", false), ("ccc", true)], 4.0, &setting);
        assert_eq!(heights(&layout), [15.0, 15.0, 20.0]);
        let natural = mixed(
            &[("aaa bbb ", false), ("ccc", true)],
            4.0,
            &Setting::default(),
        );
        let raised = layout.lines().iter().zip(natural.lines());
        let raised: Vec<f32> = raised.map(|(set, line)| set.raise - line.raise).collect();
        assert_eq!(raised, [5.0, 5.0, 0.0]);
        let empty = mixed(&[("", false)], 4.0, &setting);
        assert_eq!(heights(&empty), [15.0]);
    }

    #[test]
    fn a_hyphen_is_as_wide_as_in_the_style_it_follows() {
        struct Sized;
        impl Metrics for Sized {
            fn advances(&self, text: &str, style: &TextStyle, out: &mut Vec<f32>) {
                let wide = |at: usize| (at + 1) as f32 * scale(style);
                out.extend((0..text.chars().count()).map(wide));
            }
            fn line_height(&self, _: &TextStyle) -> f32 {
                1.0
            }
            fn hyphens(&self, _: &str, _: &str, _: usize, _: usize) -> Vec<usize> {
                vec![2]
            }
        }
        let small = TextStyle::default();
        let big = TextStyle {
            font_size: Some("24pt".into()),
            ..TextStyle::default()
        };
        let setting = Setting {
            hyphenate: Some(Hyphenate::default()),
            ..Setting::default()
        };
        let hyphen = |parts: [(&str, &TextStyle); 2]| {
            let fragments = parts.map(|(text, style)| Fragment { text, style });
            wrap_set(&fragments, 7.0, &Sized, &setting).lines()[0].hyphen
        };
        assert_eq!(hyphen([("ab", &big), ("cdefgh", &small)]), 2.0);
        assert_eq!(hyphen([("abc", &small), ("defgh", &big)]), 1.0);
    }

    #[test]
    fn an_indent_takes_its_room_wherever_a_first_line_is_broken() {
        let lines = |text: &str, width: f32, first: f32| {
            let style = TextStyle::default();
            let fragments = [Fragment {
                text,
                style: &style,
            }];
            rendered(text, &wrap_set(&fragments, width, &Fixed, &indent(first)))
        };
        assert_eq!(lines("abcdefgh", 6.0, 2.0), ["abcd", "efgh"]);
        // A space past the measure and a solidus past it, both nearer by the indent.
        assert_eq!(lines("cc aa ! b", 7.5, 2.0), ["cc aa ", "! b"]);
        assert_eq!(lines("cc aa /b", 8.5, 2.0), ["cc ", "aa /b"]);
        assert_eq!(lines("cc aa /b", 9.5, 2.0), ["cc aa ", "/b"]);
    }

    #[test]
    fn a_hyphen_is_part_of_the_line_an_alignment_places() {
        let style = TextStyle::default();
        let fragments = [Fragment {
            text: "ab\u{AD}cdef",
            style: &style,
        }];
        let setting = Setting {
            align: Align::End,
            ..Setting::default()
        };
        // Two letters, a soft hyphen as wide as one, and the hyphen it shows.
        let layout = wrap_set(&fragments, 6.0, &Fixed, &setting);
        assert_eq!(layout.lines()[0].shift, 2.0);
    }

    #[test]
    fn a_justified_line_widens_nothing_past_its_last_word() {
        let layout = aligned("a b cc", 5.0, Align::Justify, 0.0);
        let line = layout.lines()[0];
        assert_eq!((line.stretch, line.width), (2.0, 6.0), "and its space");
        let style = TextStyle::default();
        let fragments = [Fragment {
            text: "a\nbb",
            style: &style,
        }];
        let setting = Setting {
            align: Align::Justify,
            single_word: true,
            ..Setting::default()
        };
        let layout = wrap_set(&fragments, 5.0, &Fixed, &setting);
        assert_eq!(layout.lines()[0].letters, 0.0, "one letter has no gap");
        assert_eq!(layout.x_at(1), 1.0);
    }
}
