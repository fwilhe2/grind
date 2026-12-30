// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Event routing and rendering for the word processor. Holds no document state: blocks come from
//! [`grind_text::App::get_viewport`] and lines from [`grind_text::App::layout_block`] every frame;
//! the fields here are presentation — the caret, the scroll offset, the mode, a status line.
//!
//! Every motion is answered by the core: `j` is `App::caret_line`, `0` and `$`
//! `App::caret_line_bounds`, typing `App::insert_text`, Enter `App::split_block`, Backspace at a
//! block's front `App::join_block`. This file decides which question to ask and where to draw the
//! answer (`doc/text-layout.md`).
//!
//! Three modes, vi-style: **Normal** ([`super::keymap`]), **Insert**, **Command** (`:`). Unlike
//! the spreadsheet half, Insert edits the document itself, so `Esc` undoes nothing — `u` takes a
//! sentence back, as in vi: a half-typed formula is not a value, a half-typed sentence is a
//! sentence.

use grind_core::{tr, tr_n};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout as Rects};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use grind_text::style::CharStyle;
use grind_text::table_look::Axis;
use grind_text::{App as CoreApp, BlockKind, BlockView, Caret, Metrics};

use super::Cells;
use super::keymap::{self, Action, Motion};
use crate::app::RedrawFlag;
use crate::chrome;
use grind_text::markdown::{self, Emphasis};

/// Room for `p12 h1 ` down the left, so a reader can see the structure the outline is made of.
const GUTTER: u16 = 8;

/// How far one nesting level of a list indents its text, in terminal cells: two, the width of the
/// bullet, so a depth-1 item's marker fills the indent.
const INDENT: u16 = 2;

/// How far a block's text starts from the left of the text column. Only a list item has a depth in
/// the model; a heading is not indented, since outline structure is implied by level alone.
fn indent_of(kind: &BlockKind) -> u16 {
    match kind {
        // Bounded, because a document may legitimately carry a deeply nested list and a window
        // is only so wide — past this the text would have nowhere left to go.
        BlockKind::ListItem { depth, .. } => INDENT * (*depth).clamp(1, 8) as u16,
        _ => 0,
    }
}

/// How wide each block is measured — this shell's [`grind_text::Faces`]. A list item's depth
/// arrives with its kind; a **table cell** does not, so cells are a map built once per frame from
/// the blocks in and around the view, since `Faces::of` runs under `App`'s read lock and must not
/// ask the document anything.
///
/// ponytail: the map covers the view and any table it touches. A motion leaping into a table never
/// drawn measures its first block at full width for one frame. The upgrade is a flow over the
/// whole document, which a terminal showing thirty lines of a thousand-block report should not
/// build.
#[derive(Clone, Debug, Default)]
struct Measures {
    /// The text column, in terminal cells.
    width: f32,
    /// Every block in a table the view touches, and the measure its own cell gives it.
    cells: HashMap<usize, f32>,
    /// The tables the view touches, in document order.
    tables: Vec<TableBox>,
}

/// One table, as this shell lays it out: which blocks it is made of, how big it is, and how wide
/// one of its columns is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TableBox {
    blocks: Range<usize>,
    rows: u32,
    columns: u32,
    /// The text inside one cell, in cells — the rules either side are not part of it.
    cell_width: u16,
}

impl Measures {
    fn measure(&self, index: usize, kind: &BlockKind) -> f32 {
        match self.cells.get(&index) {
            Some(width) => *width,
            None => (self.width - f32::from(indent_of(kind))).max(1.0),
        }
    }

    /// The table `index` is anywhere inside.
    fn table_of(&self, index: usize) -> Option<&TableBox> {
        self.tables
            .iter()
            .find(|table| table.blocks.contains(&index))
    }
}

impl grind_text::Faces for Measures {
    fn of(&self, index: usize, kind: &BlockKind, _style: Option<&str>) -> (f32, &dyn Metrics) {
        // One font at one size, so the *provider* never varies — only the measure does. That is
        // the whole of what a terminal contributes to layout, and the reason it was the sharpest
        // test of `doc/text-layout.md`'s decision.
        (self.measure(index, kind), &Cells)
    }
}

/// One screen row: a line of an ordinary block, one line across a table's row, or a table's rule.
/// A table's cells are placed by coordinate, the one place the flat sequence of blocks stops being
/// a stack of lines.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Row {
    /// A line of an ordinary block: which block, which of its lines, the characters it covers,
    /// and how far in its text starts.
    Line {
        block: usize,
        line: usize,
        range: Range<usize>,
        indent: u16,
    },
    /// One line across a table's row: what each column contributes, if anything.
    Cells {
        pieces: Vec<Option<(usize, usize, Range<usize>)>>,
        width: u16,
    },
    /// A table's own horizontal rule, and the block its address is spelled from.
    Rule {
        kind: RuleKind,
        columns: usize,
        width: u16,
        at: usize,
    },
    /// Where page `number` (from 1) of the printed document begins: above the line holding its
    /// first character, which a column of cells breaks elsewhere than paper.
    Page { number: usize },
}

/// Which of a table's three rules this is — they differ only in the corner and junction glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RuleKind {
    Top,
    Between,
    Bottom,
}

impl RuleKind {
    /// The left end, the junction and the right end, in that order.
    fn glyphs(self) -> (char, char, char) {
        match self {
            RuleKind::Top => ('\u{250c}', '\u{252c}', '\u{2510}'),
            RuleKind::Between => ('\u{251c}', '\u{253c}', '\u{2524}'),
            RuleKind::Bottom => ('\u{2514}', '\u{2534}', '\u{2518}'),
        }
    }
}

impl Row {
    /// Whether this row draws line `line` of block `block` — what "is the caret on screen" means.
    fn holds(&self, block: usize, line: usize) -> bool {
        match self {
            Row::Line {
                block: at,
                line: which,
                ..
            } => *at == block && *which == line,
            Row::Cells { pieces, .. } => pieces
                .iter()
                .flatten()
                .any(|(at, which, _)| *at == block && *which == line),
            Row::Rule { .. } | Row::Page { .. } => false,
        }
    }

    /// The first document line this row draws — where `top` goes when the view scrolls onto it.
    /// `None` for a rule, which belongs to the table rather than to any one line of it.
    fn first_line(&self) -> Option<(usize, usize)> {
        match self {
            Row::Line { block, line, .. } => Some((*block, *line)),
            Row::Cells { pieces, .. } => pieces
                .iter()
                .flatten()
                .map(|(block, line, _)| (*block, *line))
                .min(),
            Row::Rule { .. } | Row::Page { .. } => None,
        }
    }

    /// Every block this row reads from, so one viewport call can cover the whole window.
    fn blocks(&self) -> Vec<usize> {
        match self {
            Row::Line { block, .. } => vec![*block],
            Row::Cells { pieces, .. } => pieces.iter().flatten().map(|(at, _, _)| *at).collect(),
            Row::Rule { at, .. } => vec![*at],
            Row::Page { .. } => Vec::new(),
        }
    }
}

/// Where the last `:find` matched, and which hit the caret is on — a snapshot, since `App::find`
/// walks every block.
#[derive(Clone, Debug, Default)]
struct Find {
    needle: String,
    /// Each hit as the block it is in and the character offset of its first character. Ordered,
    /// because `n` and `N` are defined in terms of the order.
    hits: Vec<(usize, usize)>,
    /// The same hits grouped by block: `n` wants the next one, and the renderer asks what each
    /// drawn block matches at.
    by_block: HashMap<usize, Vec<usize>>,
    at: usize,
}

impl Find {
    fn new(needle: &str, hits: Vec<(usize, usize)>, at: usize) -> Self {
        let mut by_block: HashMap<usize, Vec<usize>> = HashMap::new();
        for (block, offset) in &hits {
            by_block.entry(*block).or_default().push(*offset);
        }
        Find {
            needle: needle.to_owned(),
            hits,
            by_block,
            at,
        }
    }

    fn is_on(&self) -> bool {
        !self.needle.is_empty() && !self.hits.is_empty()
    }

    /// The character ranges this block's matches cover — what a line is marked over.
    fn spans(&self, block: usize) -> Vec<Range<usize>> {
        let len = self.needle.chars().count();
        match self.by_block.get(&block) {
            Some(offsets) => offsets.iter().map(|at| *at..at + len).collect(),
            None => Vec::new(),
        }
    }
}

#[derive(Debug)]
enum Mode {
    Normal,
    /// Selecting, from an anchor the caret is being dragged away from — vi's own Visual, and
    /// this shell's answer to Shift+arrow.
    Visual,
    Insert,
    Command {
        buf: String,
    },
}

pub struct App {
    core: Arc<CoreApp>,
    redraw: Arc<RedrawFlag>,
    path: Option<PathBuf>,
    /// [`RedrawFlag::edits`] as of the last open or save: a count past it is unsaved work.
    recovery: crate::recovery::Recovery,
    /// The name an imported document goes by until it is saved.
    imported: Option<String>,
    saved_at: u64,
    caret: Caret,
    /// The blocks the last undo or redo wrote, marked until the next key.
    touched: Option<std::ops::Range<usize>>,
    /// The first document line on screen, as a block and a line within it. Scrolling by line
    /// rather than by block, because one paragraph can be taller than the window.
    top: (usize, usize),
    /// `:focus`, while it is on: the title bar and the gutter go and the caret's line is kept at
    /// the middle, with where the caret was and how tall the window, when it last was — a
    /// scroll that moved neither is left alone.
    focus: Option<Option<(Caret, usize)>>,
    /// The column the caret is trying to keep while moving by lines — see
    /// `grind_text::App::caret_line`. Cleared by any horizontal move, which is what makes
    /// walking down through a short line and out the other side come back to where it started.
    goal_x: Option<f32>,
    /// How wide each block is measured, rebuilt every frame — this shell's `Faces`.
    measures: Measures,
    height: usize,
    mode: Mode,
    /// What [`grind_text::App::type_markdown`] said the next character must be set in — see
    /// there for why a notation needs it to end where its marker does. Handed straight back on
    /// the next keystroke and never read here.
    resume: Option<CharStyle>,
    /// Where a Visual-mode selection started. The caret is its other end.
    anchor: Option<Caret>,
    /// What `y` copied, as plain text. A register rather than the system clipboard: a
    /// terminal cannot reach one without a protocol the host may not speak, and vi's own
    /// register is the convention every reader of this shell already has.
    register: String,
    status: String,
    /// The `:` line's memory (↑, ↓).
    recall: crate::app::Recall,
    /// Whether the bookmark anchors are being drawn — `doc/view-modes.md` §3.6, and
    /// presentation state like everything else here, since it is a reading of the document
    /// rather than a change to it.
    names: bool,
    /// The last `:find`, and where it matched.
    find: Find,
    /// The outline, when it is showing — one row per heading, each a jump.
    outline: crate::pick::Pick,
    /// `:dict` — the personal dictionary (`crate::dict`).
    dict: crate::pick::Pick,
    /// The key list, when it is showing. Presentation state like everything else here.
    help: crate::help::Help,
    /// `:licences` — the third-party list, read-only.
    licences: crate::help::Help,
    /// `:report` — the import report, read-only, and the report itself for an imported document.
    report: crate::help::Help,
    import_report: Option<String>,
    /// `:properties` — the document's metadata, read when the pane opens — or `:languages`, and
    /// which of them by the title.
    properties: crate::help::Help,
    properties_text: String,
    properties_title: &'static str,
    /// The code view and the projection it shows, projected when the pane opens — exact, since the
    /// pane is read-only and any other key closes it.
    code: crate::code::Code,
    source: Option<grind_text::projection::Projection>,
    /// `grind text lint`'s findings while the pane shows them.
    problems: crate::problems::Problems,
    /// The window's height as of the last frame — what a page key in the help pane scrolls by.
    help_height: usize,
    quit: bool,
    /// Set by `:new` and `:open`; the event loop takes it and swaps the pane.
    switch: Option<crate::app::Switch>,
    /// Spelling: what `:spell` last said, what that came to here, and the dictionary `:spell
    /// ignore` adds to. `None` checks nothing until [`App::spelling`] attaches one, so a test's
    /// frame is the document's alone.
    spelling: grind_spell::Setting,
    /// Whether a `:spell` choice is written to the person's remembered setting — on for a pane opened
    /// on a file (`spelling()`), off in a test.
    remember_spelling: bool,
    checked: Option<grind_spell::Choice>,
    speller: Option<Arc<grind_spell::Speller>>,
    /// [`RedrawFlag::edits`] as of the last time the language was reconsidered.
    spelling_seen: u64,
    /// Grammar: the remembered setting (`doc/grammar.md` decision 5), and whether `:grammar`
    /// writes it — on for a pane opened on a file, off in a test.
    grammar: grind_grammar::setting::Setting,
    remember_grammar: bool,
    /// Each printed page after the first that has text, by its number from 1 and where it
    /// begins, and how many pages there are, as of [`App::paged`]'s last setting: none when the
    /// pane does not show pages.
    pages: Vec<(usize, Caret)>,
    page_count: usize,
    paged: Option<Paged>,
}

/// The printed document's pages, kept for a pane that rules them into its column.
struct Paged {
    session: grind_print::session::Session,
    /// [`RedrawFlag::edits`] as of the last setting.
    seen: Option<u64>,
}

impl App {
    pub fn new(core: Arc<CoreApp>, redraw: Arc<RedrawFlag>, path: Option<PathBuf>) -> Self {
        // Registered here rather than by the caller, so that every pane — the tests' included —
        // counts its edits the same way. The document is already open: that load is not an edit.
        core.set_observer(redraw.clone());
        let saved_at = redraw.edits();
        App {
            core,
            redraw,
            path,
            saved_at,
            recovery: crate::recovery::Recovery::default(),
            imported: None,
            caret: Caret {
                block: 0,
                offset: 0,
            },
            top: (0, 0),
            focus: None,
            goal_x: None,
            measures: Measures {
                width: 60.0,
                ..Measures::default()
            },
            height: 20,
            mode: Mode::Normal,
            resume: None,
            anchor: None,
            register: String::new(),
            status: String::new(),
            recall: crate::app::Recall::default(),
            names: false,
            find: Find::default(),
            touched: None,
            outline: crate::pick::Pick::default(),
            dict: crate::pick::Pick::default(),
            help: crate::help::Help::default(),
            licences: crate::help::Help::default(),
            report: crate::help::Help::default(),
            import_report: None,
            properties: crate::help::Help::default(),
            properties_text: String::new(),
            properties_title: crate::help::PROPERTIES_TITLE,
            code: crate::code::Code::default(),
            source: None,
            problems: crate::problems::Problems::default(),
            help_height: 20,
            quit: false,
            switch: None,
            spelling: grind_spell::Setting::Automatic,
            remember_spelling: false,
            checked: None,
            speller: None,
            spelling_seen: 0,
            grammar: grind_grammar::setting::Setting {
                check: false,
                ..Default::default()
            },
            remember_grammar: false,
            pages: Vec::new(),
            page_count: 0,
            paged: None,
        }
    }

    /// Rule where each printed page begins, set in the machine's fonts as `:pdf` prints them.
    pub fn paged(self) -> Self {
        self.paged_in(false)
    }

    /// Rule the pages, set in the bundled faces when `bundled` — what a test wants.
    fn paged_in(mut self, bundled: bool) -> Self {
        self.paged = Some(Paged {
            session: grind_print::session::Session::new(bundled),
            seen: None,
        });
        self
    }

    /// [`App::paged`], over pages already set.
    pub fn paged_with(mut self, pages: grind_print::session::Prepared) -> Self {
        self = self.paged();
        if let Some(paged) = &self.paged {
            paged.session.adopt(pages);
        }
        self
    }

    /// Set the pages again if the document changed since they were.
    fn repaginate(&mut self) {
        if let Some(paged) = &mut self.paged {
            let edits = self.redraw.edits();
            if paged.seen != Some(edits) {
                if paged.seen.replace(edits).is_some() {
                    paged.session.changed();
                }
                let set = paged.session.document(&self.core);
                self.page_count = set.pages.len();
                self.pages = set
                    .pages
                    .iter()
                    .enumerate()
                    .skip(1)
                    .filter_map(|(at, page)| Some((at + 1, page.start?)))
                    .collect();
            }
        }
    }

    /// The printed page the caret is on, from 1, and how many there are; `None` when the pane
    /// does not show pages.
    fn page_here(&self) -> Option<(usize, usize)> {
        (self.page_count > 0).then(|| {
            let on = self
                .pages
                .iter()
                .rfind(|(_, start)| *start <= self.caret)
                .map_or(1, |(number, _)| *number);
            (on, self.page_count)
        })
    }

    /// The pages that begin on line `line` of block `block`, laid out as `layout`.
    fn pages_on(
        &self,
        block: usize,
        line: usize,
        layout: &grind_core::layout::Layout,
    ) -> Vec<usize> {
        self.pages
            .iter()
            .filter(|(_, start)| start.block == block && layout.line_at(start.offset) == line)
            .map(|(number, _)| *number)
            .collect()
    }

    /// Check grammar as the person last said — the remembered setting — and remember what
    /// `:grammar` chooses from here on. What a pane opened on a file does.
    pub fn grammar(mut self) -> Self {
        self.grammar = grind_grammar::setting::Setting::load();
        self.remember_grammar = true;
        self.check_grammar();
        self
    }

    /// Check grammar under `setting`, remembering nothing: what a test wants.
    #[cfg(test)]
    fn grammar_in(mut self, setting: grind_grammar::setting::Setting) -> Self {
        self.grammar = setting;
        self.check_grammar();
        self
    }

    /// Say on the status line what is wrong with the person's settings, if anything is.
    pub fn warned(mut self) -> Self {
        if let Some(wrong) = grind_spell::preference::settings().notice() {
            self.status = wrong;
        }
        self
    }

    /// Recall the `:` commands the last session ran, and remember these for the next.
    pub fn recalling(mut self) -> Self {
        self.recall = crate::app::Recall::remembered();
        self
    }

    /// Start checking spelling as the person last said text documents should be checked — the
    /// remembered setting, so `:spell de` in one session is German in the next — and remember
    /// what they choose from here on. What a pane opened on a file does.
    pub fn spelling(mut self) -> Self {
        self.spelling = grind_spell::preference::load(grind_core::DocumentKind::Text);
        self.remember_spelling = true;
        self.check_spelling();
        self
    }

    /// Check spelling under `setting`, remembering nothing: what a test wants, since a test that
    /// remembered would write the developer's own configuration.
    #[cfg(test)]
    fn spelling_in(mut self, setting: grind_spell::Setting) -> Self {
        self.spelling = setting;
        self.check_spelling();
        self
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    /// Say `message` on the status line.
    pub fn say(&mut self, message: String) {
        self.status = message;
        self.redraw.raise();
    }

    /// The pane this one asked to be replaced by, once.
    pub fn take_switch(&mut self) -> Option<crate::app::Switch> {
        self.switch.take()
    }

    /// The flag the event loop repaints on.
    pub fn redraw_flag(&self) -> Arc<RedrawFlag> {
        self.redraw.clone()
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        // Windows reports press *and* release; acting on both double-handles every key.
        if key.kind != KeyEventKind::Press {
            return;
        }
        self.redraw.raise();
        self.touched = None;
        if self.help.is_open() {
            let text = crate::text::help();
            self.help
                .on_key(key.code, text.lines().count(), self.help_height());
            return;
        }
        if self.licences.is_open() {
            let lines = crate::help::licences().lines().count();
            self.licences.on_key(key.code, lines, self.help_height());
            return;
        }
        if self.report.is_open() {
            let lines = self
                .import_report
                .as_deref()
                .map_or(0, |r| r.lines().count());
            self.report.on_key(key.code, lines, self.help_height());
            return;
        }
        if self.properties.is_open() {
            let lines = self.properties_text.lines().count();
            self.properties.on_key(key.code, lines, self.help_height());
            return;
        }
        if self.code.is_open() {
            self.on_code_key(key.code, key.modifiers);
            return;
        }
        if self.problems.is_open() {
            self.on_problems_key(key.code);
            return;
        }
        if self.outline.is_open() {
            if let KeyCode::Char(c @ ('J' | 'K')) = key.code {
                self.move_outline_section(c == 'J');
                return;
            }
            let height = self.help_height();
            if let crate::pick::Nav::Chose(address) = self.outline.on_key(key.code, height) {
                self.cmd_jump(&address);
            }
            return;
        }
        if self.dict.is_open() {
            let height = self.help_height();
            if let crate::pick::Nav::Chose(word) = self.dict.on_key(key.code, height) {
                self.status = crate::dict::remove(&word, self.speller.as_deref());
                crate::dict::open(&mut self.dict, None);
            }
            return;
        }
        match self.mode {
            Mode::Normal | Mode::Visual => self.on_normal_key(key.code, key.modifiers),
            Mode::Insert => self.on_insert_key(key.code),
            Mode::Command { .. } => self.on_command_key(key.code),
        }
    }

    // --- Normal mode ---

    fn on_normal_key(&mut self, code: KeyCode, mods: KeyModifiers) {
        let visual = matches!(self.mode, Mode::Visual);
        let Some(action) = keymap::normal_action(code, mods, visual) else {
            return;
        };
        match action {
            Action::Move(motion) => self.go(motion),
            Action::Insert => self.begin_insert(),
            Action::Append => {
                self.go(Motion::Char(1));
                self.begin_insert();
            }
            Action::OpenBelow => self.open_below(),
            // Over a selection the erase keys mean the selection, which is what makes `v`
            // worth having: `d` is "delete this", not "delete one character".
            Action::EraseChar => {
                if !self.erase_selection() {
                    self.erase_forward();
                }
            }
            Action::DeleteBlock => self.delete_block(),
            Action::Join => self.join(),
            Action::Undo => {
                let name = self.core.undo_name();
                let changed = self.core.undo();
                self.history(changed, tr!("nothing to undo"));
                if let Some(name) = name.filter(|_| changed) {
                    self.status = tr!("undid {step}", step = name);
                }
            }
            Action::Redo => {
                let name = self.core.redo_name();
                let changed = self.core.redo();
                self.history(changed, tr!("nothing to redo"));
                if let Some(name) = name.filter(|_| changed) {
                    self.status = tr!("redid {step}", step = name);
                }
            }
            Action::Command => self.mode = Mode::Command { buf: String::new() },
            Action::Visual => self.toggle_visual(),
            Action::Yank => self.yank(),
            Action::Put => self.put(),
            Action::Emphasise(emphasis) => self.emphasise_selection(emphasis),
            Action::Plain => self.set_selection_style(&CharStyle::default()),
            Action::Next(forward) => self.step_match(forward),
            Action::Misspelt(forward) => self.step_misspelt(forward),
            Action::Grammar(forward) => self.step_grammar(forward),
            Action::Escape => {
                self.anchor = None;
                // Escape puts the search away as well as the selection: a document still marked
                // with yesterday's matches is a document lying about what is in it.
                self.find = Find::default();
                self.status.clear();
                self.mode = Mode::Normal;
            }
        }
    }

    fn begin_insert(&mut self) {
        self.anchor = None;
        self.mode = Mode::Insert;
    }

    // --- Visual mode ---

    fn toggle_visual(&mut self) {
        if let Mode::Visual = self.mode {
            self.anchor = None;
            self.mode = Mode::Normal;
        } else {
            self.anchor = Some(self.caret);
            self.mode = Mode::Visual;
        }
        self.status.clear();
    }

    /// The selection, in document order — `None` when the anchor is where the caret is, which
    /// is what "nothing selected" *is* rather than a second state to keep in step.
    pub fn selection(&self) -> Option<(Caret, Caret)> {
        grind_text::caret::selection(self.anchor, self.caret)
    }

    /// Erase whatever is selected, leaving the caret where the selection started. `false` when
    /// there was nothing selected, so the caller can fall back to its one-character meaning.
    fn erase_selection(&mut self) -> bool {
        let Some((from, to)) = self.selection() else {
            return false;
        };
        match self.core.erase(from, to) {
            Ok(_) => {
                self.caret = from;
                self.anchor = None;
                self.mode = Mode::Normal;
                self.status.clear();
            }
            Err(e) => self.status = e.to_string(),
        }
        true
    }

    /// The selected text, as plain text — formatting is not carried, because a register that
    /// held it would be a second model of a run and this shell has none.
    fn selected_text(&self) -> Option<String> {
        let (from, to) = self.selection()?;
        let mut out = String::new();
        for index in from.block..=to.block {
            let chars: Vec<char> = self.core.input_text(index).ok()?.chars().collect();
            let start = if index == from.block { from.offset } else { 0 };
            let end = if index == to.block {
                to.offset
            } else {
                chars.len()
            };
            if index > from.block {
                out.push('\n');
            }
            out.extend(&chars[start.min(chars.len())..end.min(chars.len())]);
        }
        Some(out)
    }

    fn yank(&mut self) {
        let Some((from, _)) = self.selection() else {
            tr!("nothing selected — v starts a selection").clone_into(&mut self.status);
            return;
        };
        match self.selected_text() {
            Some(text) => {
                let count = text.chars().count();
                crate::app::copy_to_terminal(&text);
                self.register = text;
                self.anchor = None;
                self.mode = Mode::Normal;
                // Where the selection started, which is vi's own answer and the place a `p`
                // straight afterwards would want to be.
                self.caret = from;
                self.goal_x = None;
                self.status = tr_n!(
                    "yanked {count} character",
                    "yanked {count} characters",
                    count
                );
            }
            None => tr!("nothing selected — v starts a selection").clone_into(&mut self.status),
        }
    }

    /// Put the register back at the caret, replacing a selection if there is one. A newline in
    /// it splits a block, since a block *is* the paragraph and there is no character for one.
    fn put(&mut self) {
        if self.register.is_empty() {
            tr!("nothing yanked").clone_into(&mut self.status);
            return;
        }
        self.put_text(&self.register.clone());
    }

    /// `text` at the caret, replacing a selection if there is one.
    fn put_text(&mut self, text: &str) {
        self.erase_selection();
        for (index, piece) in text.split('\n').enumerate() {
            if index > 0 {
                self.split();
            }
            if !piece.is_empty() {
                self.insert_at_caret(piece);
            }
        }
        self.status.clear();
    }

    /// A paste from the terminal, which arrives whole: onto the `:` line as one line, else at the
    /// caret as `p` puts the register.
    pub fn on_paste(&mut self, text: &str) {
        self.redraw.raise();
        let overlay = self.overlay_open();
        match &mut self.mode {
            Mode::Command { buf } => buf.push_str(&crate::app::one_line(text)),
            _ if overlay => {}
            _ => self.put_text(&crate::app::unix_lines(text)),
        }
    }

    /// Whether a pane over the page has the keys.
    fn overlay_open(&self) -> bool {
        self.help.is_open()
            || self.licences.is_open()
            || self.report.is_open()
            || self.properties.is_open()
            || self.code.is_open()
            || self.problems.is_open()
            || self.outline.is_open()
            || self.dict.is_open()
    }

    fn insert_at_caret(&mut self, text: &str) {
        match self.core.insert_text(self.caret, text) {
            Ok(()) => self.caret.offset += text.chars().count(),
            Err(e) => self.status = e.to_string(),
        }
    }

    // --- formatting ---

    /// Turn one emphasis on across the selection, or off when the whole of it already has it —
    /// `App::char_style` reports only what a span *agrees* about, which is exactly the question
    /// a toggle asks, and `grind_text::format::Change::toggle` is every shell's answer to it.
    fn emphasise_selection(&mut self, emphasis: Emphasis) {
        let Some((from, to)) = self.selection() else {
            tr!("nothing selected — v starts a selection").clone_into(&mut self.status);
            return;
        };
        let mut style = self.core.char_style(from, to).unwrap_or_default();
        grind_text::format::Change::toggle(emphasis, &style).apply(&mut style);
        self.set_selection_style(&style);
    }

    fn set_selection_style(&mut self, style: &CharStyle) {
        let Some((from, to)) = self.selection() else {
            tr!("nothing selected — v starts a selection").clone_into(&mut self.status);
            return;
        };
        match self.core.set_char_style(from, to, style) {
            Ok(_) => {
                self.status = tr_n!(
                    "formatted {count} character",
                    "formatted {count} characters",
                    span_len(from, to)
                );
                self.anchor = None;
                self.mode = Mode::Normal;
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// How each block is set, for motions crossing between blocks: one font at one size, but not
    /// one measure — a list item is indented and a table cell is a column — so [`Measures`] rather
    /// than [`grind_text::Uniform`].
    fn faces(&self) -> &Measures {
        &self.measures
    }

    /// How wide the block at `index` is laid out — [`Measures::measure`] with the kind read for
    /// it, which is what every layout call in this file needs before it can ask.
    fn measure(&self, index: usize) -> f32 {
        let kind = self.kind_at(index).unwrap_or(BlockKind::Paragraph);
        self.measures.measure(index, &kind)
    }

    /// Every motion, routed to the core. The horizontal ones are arithmetic over characters, not
    /// layout: walking off a block onto the next is a document fact.
    fn go(&mut self, motion: Motion) {
        let blocks = self.core.block_count();
        if blocks == 0 {
            return;
        }
        match motion {
            Motion::Char(delta) => {
                self.goal_x = None;
                self.caret = self.stepped(delta);
            }
            Motion::Line(delta) => {
                // Remembered across a run of j/k, which is what `goal_x` is for.
                let goal = match self.goal_x {
                    Some(x) => x,
                    None => self.core.caret_x(self.caret, self.faces()).unwrap_or(0.0),
                };
                self.goal_x = Some(goal);
                if let Ok(moved) =
                    self.core
                        .caret_line(self.caret, delta as isize, goal, self.faces())
                {
                    self.caret = moved;
                }
            }
            Motion::LineStart | Motion::LineEnd => {
                self.goal_x = None;
                if let Ok((start, end)) = self.core.caret_line_bounds(self.caret, self.faces()) {
                    self.caret = match motion {
                        Motion::LineStart => start,
                        _ => end,
                    };
                }
            }
            Motion::DocStart => {
                self.goal_x = None;
                self.caret = grind_text::caret::START;
            }
            Motion::DocEnd => {
                self.goal_x = None;
                self.caret = grind_text::caret::end(&self.core);
            }
        }
    }

    /// One character left or right, rolling onto the neighbouring block at either end —
    /// `grind_text::caret::step`, which every shell's page shares.
    fn stepped(&self, delta: i32) -> Caret {
        grind_text::caret::step(&self.core, self.caret, delta)
    }

    fn block_len(&self, index: usize) -> usize {
        grind_text::caret::block_len(&self.core, index)
    }

    fn open_below(&mut self) {
        let kind = match self.kind_at(self.caret.block) {
            // A new paragraph under a heading, not another heading — the same rule
            // `App::split_block` follows at the end of one.
            Some(item @ BlockKind::ListItem { .. }) => item,
            _ => BlockKind::Paragraph,
        };
        let at = self.caret.block + 1;
        match self.core.insert(at, kind, "") {
            Ok(()) => {
                self.caret = Caret {
                    block: at,
                    offset: 0,
                };
                self.mode = Mode::Insert;
                self.status.clear();
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    fn kind_at(&self, index: usize) -> Option<BlockKind> {
        self.core
            .get_viewport(index..index + 1)
            .get(index)
            .map(|b| b.kind.clone())
    }

    /// `x`, and Delete in Insert mode: erase the character *at* the caret, joining the next
    /// block when there is no character left to erase.
    fn erase_forward(&mut self) {
        self.erase_to(self.stepped(1));
    }

    /// Backspace: erase the character *before* the caret, and at the front of a block join it
    /// onto the one above — which is what `App::erase` across a boundary already does.
    fn erase_back(&mut self) {
        self.erase_to(self.stepped(-1));
    }

    fn erase_to(&mut self, other: Caret) {
        match grind_text::caret::erase_to(&self.core, self.caret, other) {
            Ok(at) => self.caret = at,
            Err(e) => self.status = e.to_string(),
        }
    }

    fn delete_block(&mut self) {
        let at = self.caret.block;
        match self.core.delete(at..at + 1) {
            Ok(_) => {
                let blocks = self.core.block_count();
                self.caret = Caret {
                    block: at.min(blocks.saturating_sub(1)),
                    offset: 0,
                };
                self.status.clear();
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    fn join(&mut self) {
        let at = self.caret.block;
        // The caret lands where the seam was, which is where a person expects to carry on.
        let seam = self.block_len(at);
        match self.core.join_block(at) {
            Ok(()) => {
                self.caret = Caret {
                    block: at,
                    offset: seam,
                };
                self.status.clear();
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    fn history(&mut self, changed: bool, when_nothing_happened: &str) {
        self.status = if changed {
            String::new()
        } else {
            when_nothing_happened.to_owned()
        };
        self.touched = self.core.touched().filter(|_| changed);
        // Where the change was, or at least somewhere that exists: history moves blocks around
        // underneath the caret.
        if let Some(caret) = self.core.landed().filter(|_| changed) {
            self.caret = caret;
        }
        self.clamp_caret();
    }

    fn clamp_caret(&mut self) {
        let blocks = self.core.block_count();
        self.caret.block = self.caret.block.min(blocks.saturating_sub(1));
        self.caret.offset = self.caret.offset.min(self.block_len(self.caret.block));
    }

    // --- Insert mode ---

    fn on_insert_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char(c) => self.type_char(c),
            KeyCode::Tab => self.type_char('\t'),
            KeyCode::Backspace => self.erase_back(),
            KeyCode::Delete => self.erase_forward(),
            KeyCode::Enter => self.split(),
            KeyCode::Left => self.go(Motion::Char(-1)),
            KeyCode::Right => self.go(Motion::Char(1)),
            KeyCode::Up => self.go(Motion::Line(-1)),
            KeyCode::Down => self.go(Motion::Line(1)),
            KeyCode::Home => self.go(Motion::LineStart),
            KeyCode::End => self.go(Motion::LineEnd),
            // Esc leaves Insert and changes nothing: the text is already in the document, and
            // `u` is how it comes back out. Unlike a cell's staged edit, which has an honest
            // "never happened" to return to.
            KeyCode::Esc => {
                self.status.clear();
                self.mode = Mode::Normal;
            }
            _ => {}
        }
    }

    fn type_char(&mut self, c: char) {
        // One core call, one undo step: the notation, the erasing of its markers and the
        // formatting are `App::type_markdown`'s.
        match self
            .core
            .type_markdown(self.caret, &c.to_string(), self.resume.as_ref())
        {
            Ok(typed) => {
                self.caret = typed.caret;
                self.resume = typed.resume;
                self.goal_x = None;
                self.status.clear();
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    fn split(&mut self) {
        // A code block continues over Enter with nothing done here: `App::split_block` already
        // carries a named paragraph style to the second block, so a run of preformatted
        // paragraphs is what a fence opens and `` ``` `` is what ends it.
        match self.core.enter(self.caret) {
            Ok(to) => {
                self.caret = to;
                self.resume = None;
                self.goal_x = None;
                self.status.clear();
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:break` — the split Enter makes, the second part starting a page (`App::break_page`):
    /// Ctrl+Enter, which a terminal cannot tell from Enter.
    fn cmd_break(&mut self) {
        match self.core.break_page(self.caret) {
            Ok(()) => {
                self.caret = Caret {
                    block: self.caret.block + 1,
                    offset: 0,
                };
                self.anchor = None;
                self.resume = None;
                self.goal_x = None;
                self.status.clear();
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:page-setup [paper] [landscape|portrait] [margins]` — e.g. `a5 landscape 15mm`; bare, says
    /// the page as it is. A paper keeps the margins, as a page setup does.
    fn cmd_page_setup(&mut self, args: &str) {
        let before = self.core.page().unwrap_or_default();
        if args.trim().is_empty() {
            self.status = before.describe();
            return;
        }
        let page = match before.set_up(args) {
            Ok(page) => page,
            Err(why) => {
                self.status = why;
                return;
            }
        };
        match self.core.set_page(page) {
            Ok(()) => self.status = page.describe(),
            Err(e) => self.status = e.to_string(),
        }
    }

    // --- Command mode ---

    fn on_command_key(&mut self, code: KeyCode) {
        let Mode::Command { buf } = &mut self.mode else {
            return;
        };
        match code {
            KeyCode::Char(c) => {
                buf.push(c);
                return;
            }
            KeyCode::Backspace => {
                if buf.is_empty() {
                    self.mode = Mode::Normal;
                } else {
                    buf.pop();
                }
                return;
            }
            KeyCode::Esc => {
                self.status.clear();
                self.mode = Mode::Normal;
                return;
            }
            KeyCode::Up | KeyCode::Down => {
                if let Some(line) = self.recall.step(code == KeyCode::Up) {
                    *buf = line;
                }
                return;
            }
            KeyCode::Tab => {
                if let Some(line) = crate::help::complete(buf) {
                    *buf = line;
                }
                return;
            }
            KeyCode::Enter => {}
            _ => return,
        }
        let Mode::Command { buf } = std::mem::replace(&mut self.mode, Mode::Normal) else {
            unreachable!("checked above");
        };
        self.recall.ran(buf.trim());
        self.run_command(buf.trim());
    }

    fn run_command(&mut self, cmd: &str) {
        if cmd.is_empty() {
            return;
        }
        match cmd {
            "help" | "h?" => self.help.open(),
            "about" | "version" => self.status = crate::help::about(),
            "licences" | "licenses" => self.licences.open(),
            "languages" => {
                self.properties_text = crate::help::languages_text();
                self.properties_title = crate::help::LANGUAGES_TITLE;
                self.properties.open();
            }
            "properties" | "meta" => {
                self.properties_text = crate::help::properties_text(&self.core.meta());
                self.properties_title = crate::help::PROPERTIES_TITLE;
                self.properties.open();
            }
            _ if let Some(rest) = cmd.strip_prefix("meta ") => {
                let set = crate::help::meta_command(&self.core.meta(), rest.trim())
                    .and_then(|changes| self.core.set_meta(&changes).map_err(|e| e.to_string()));
                self.status = match set {
                    Ok(()) => tr!("properties set — :properties shows them").to_owned(),
                    Err(why) => why,
                };
            }
            "report" => match self.import_report {
                Some(_) => self.report.open(),
                None => grind_core::said(crate::help::NOT_IMPORTED).clone_into(&mut self.status),
            },
            "set" => self.status = crate::help::set_command(""),
            _ if let Some(rest) = cmd.strip_prefix("set ") => {
                self.cmd_set(rest);
            }
            "q" => self.cmd_quit(false),
            "welcome" => self.cmd_welcome(false),
            "tape" => self.cmd_tape(false),
            "tape!" => self.cmd_tape(true),
            "guide" => self.cmd_guide(false),
            "guide!" => self.cmd_guide(true),
            "welcome!" => self.cmd_welcome(true),
            "new" => self.cmd_new("", false),
            "new!" => self.cmd_new("", true),
            _ if let Some(rest) = cmd.strip_prefix("new ") => self.cmd_new(rest.trim(), false),
            _ if let Some(rest) = cmd.strip_prefix("new! ") => self.cmd_new(rest.trim(), true),
            _ if let Some(rest) = cmd.strip_prefix("open ") => self.cmd_open(rest.trim(), false),
            _ if let Some(rest) = cmd.strip_prefix("open! ") => self.cmd_open(rest.trim(), true),
            "q!" => self.cmd_quit(true),
            "w" => {
                self.cmd_write(None);
            }
            "wq" | "x" => {
                if self.cmd_write(None) {
                    self.quit = true;
                }
            }
            "source" => self.cmd_source(),
            "lint" => self.cmd_lint(false),
            "lint hints" | "lint!" => self.cmd_lint(true),
            "outline" => self.cmd_outline(),
            _ if let Some(rest) = cmd.strip_prefix("image! ") => {
                self.cmd_replace_image(rest.trim());
            }
            _ if let Some(rest) = cmd.strip_prefix("image ") => self.cmd_image(rest.trim()),
            "alt" => self.cmd_alt_edit(false),
            "note" => self.cmd_note_edit(),
            _ if let Some(rest) = cmd.strip_prefix("note ") => self.cmd_note(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("footnote ") => {
                self.cmd_insert_note(false, rest.trim());
            }
            _ if let Some(rest) = cmd.strip_prefix("endnote ") => {
                self.cmd_insert_note(true, rest.trim());
            }
            "desc" => self.cmd_alt_edit(true),
            "alt!" => self.cmd_alt(Some(""), Some("")),
            _ if let Some(rest) = cmd.strip_prefix("alt ") => self.cmd_alt(Some(rest.trim()), None),
            _ if let Some(rest) = cmd.strip_prefix("desc ") => {
                self.cmd_alt(None, Some(rest.trim()));
            }
            // The word processor's half of inline names (§3.6). A verb rather than a key,
            // and the same word turns it off: nothing is written either way.
            "names" => {
                self.names = !self.names;
                self.status = if self.names {
                    tr!("names on — :names to turn it off").to_owned()
                } else {
                    tr!("names off").to_owned()
                };
            }
            "words" => self.cmd_words(),
            "focus" => {
                self.focus = match self.focus {
                    Some(_) => None,
                    None => Some(None),
                };
                self.status.clear();
            }
            "spell" => self.cmd_spell(""),
            _ if let Some(rest) = cmd.strip_prefix("spell ") => self.cmd_spell(rest.trim()),
            "dict" => crate::dict::open(&mut self.dict, None),
            _ if let Some(rest) = cmd.strip_prefix("dict ") => {
                self.status = crate::dict::command(rest.trim(), self.speller.as_deref());
            }
            _ if let Some(rest) = cmd.strip_prefix("fix ") => self.cmd_fix(rest.trim()),
            "grammar" => self.cmd_grammar(""),
            _ if let Some(rest) = cmd.strip_prefix("grammar ") => self.cmd_grammar(rest.trim()),
            "plain" => self.set_selection_style(&CharStyle::default()),
            "find" => self.cmd_find(""),
            "mark!" => self.cmd_unmark(),
            "link" => self.cmd_link(""),
            "link!" => self.cmd_unlink(),
            _ if let Some(rest) = cmd.strip_prefix("link ") => self.cmd_link(rest.trim()),
            "table" => self.cmd_table("2 2"),
            "header-row" => {
                match grind_text::table::toggle_header_row(&self.core, self.caret.block) {
                    Ok(said) => said.clone_into(&mut self.status),
                    Err(e) => self.status = e.to_string(),
                }
            }
            "equal-columns" => {
                if let Err(e) = self.core.equal_columns(self.caret.block) {
                    self.status = e.to_string();
                }
            }
            "merge" => self.cmd_merge(true),
            "unmerge" => self.cmd_merge(false),
            "insert-rows" => self.cmd_insert_lines(Axis::Rows, false),
            "insert-rows-below" => self.cmd_insert_lines(Axis::Rows, true),
            "insert-cols" => self.cmd_insert_lines(Axis::Columns, false),
            "insert-cols-right" => self.cmd_insert_lines(Axis::Columns, true),
            "delete-rows" => self.cmd_delete_lines(Axis::Rows),
            "delete-cols" => self.cmd_delete_lines(Axis::Columns),
            _ if let Some(rest) = cmd.strip_prefix("column-width ") => self.cmd_column_width(rest),
            "column-width" => self.cmd_column_width(""),
            "pdf" => tr!("usage: :pdf [--anonymous | --without-properties] <file>")
                .clone_into(&mut self.status),
            _ if let Some(rest) = cmd.strip_prefix("pdf ") => self.cmd_pdf(rest.trim()),
            "pages" => self.cmd_pages(),
            "break" => self.cmd_break(),
            "page-setup" => self.cmd_page_setup(""),
            _ if let Some(rest) = cmd.strip_prefix("page-setup ") => self.cmd_page_setup(rest),
            _ if let Some(rest) = cmd.strip_prefix("page ") => self.cmd_page(rest.trim()),
            "print" => self.cmd_print(),
            _ if let Some(rest) = cmd.strip_prefix("md-in ") => self.cmd_md_in(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("md-out ") => self.cmd_md_out(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("mark ") => self.cmd_mark(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("table ") => self.cmd_table(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("move ") => self.cmd_move(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("find ") => self.cmd_find(rest.trim()),
            // vi's substitution, a document edit: `App::replace` changes every match, which is
            // what `/g` means.
            _ if let Some(rest) = cmd.strip_prefix("s/") => self.cmd_substitute(rest),
            _ if let Some(rest) = cmd.strip_prefix("font ") => {
                self.cmd_char(grind_text::format::Change::Family(non_empty(rest)));
            }
            "font" => self.cmd_char(grind_text::format::Change::Family(None)),
            _ if let Some(rest) = cmd.strip_prefix("size ") => {
                self.cmd_char(grind_text::format::Change::Size(non_empty(rest)));
            }
            "size" => self.cmd_char(grind_text::format::Change::Size(None)),
            _ if let Some(rest) = cmd.strip_prefix("color ") => self.cmd_color(rest.trim(), false),
            _ if let Some(rest) = cmd.strip_prefix("highlight ") => {
                self.cmd_color(rest.trim(), true);
            }
            _ if let Some(rest) = cmd.strip_prefix("li") => self.cmd_list(rest.trim(), false),
            _ if let Some(rest) = cmd.strip_prefix("ol") => self.cmd_list(rest.trim(), true),
            _ if let Some(rest) = cmd.strip_prefix("w ") => {
                self.cmd_write(Some(rest.trim()));
            }
            _ if let Some(rest) = cmd.strip_prefix("style ") => self.cmd_style(Some(rest.trim())),
            "style" => self.cmd_style(None),
            _ if let Some(rest) = cmd.strip_prefix("h ") => self.cmd_kind(rest.trim()),
            // Anything else is an address, vi's `:{line}` counterpart — and here it may be
            // `p12`, `#intro` or `§2.1`, which is the thing no word processor's UI offers.
            _ => self.cmd_jump(cmd),
        }
    }

    /// Start as an imported document, with no path to write to: a loss on the status bar, and
    /// the whole report for `:report`; a clean import says nothing.
    pub fn noticed(mut self, imported: Option<grind_open::Imported>) -> Self {
        if let Some(imported) = imported {
            if let Some(warning) = &imported.warning {
                self.status = crate::help::import_warning(warning);
            }
            self.import_report = Some(imported.report);
            self.imported = Some(imported.name);
        }
        self
    }

    /// `:md-in <file>` — markdown inserted before the caret's block, one undo step.
    fn cmd_md_in(&mut self, path: &str) {
        let text = match std::fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy_owned(bytes),
            Err(e) => {
                self.status = format!("{path}: {e}");
                return;
            }
        };
        let resolve = grind_text::commonmark::beside(std::path::Path::new(path));
        match self.core.import_markdown(self.caret.block, &text, &resolve) {
            Ok(n) => {
                self.caret.offset = 0;
                self.goal_x = None;
                self.status = tr_n!(
                    "{count} block from {path} — u takes it back",
                    "{count} blocks from {path} — u takes them back",
                    n,
                    path = path
                );
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:pdf [--anonymous | --without-properties] <file>` — the document typeset on its own page
    /// (A4 when it states none) and written as a PDF.
    fn cmd_pdf(&mut self, rest: &str) {
        self.status = crate::paper::export(rest, |options| self.pdf(options));
    }

    /// `:print` — the PDF `:pdf` would write, sent to the printer.
    fn cmd_print(&mut self) {
        self.status = crate::paper::print(&self.document_name(), |options| self.pdf(options));
    }

    fn pdf(
        &self,
        options: &grind_print::Options,
    ) -> Result<(Vec<u8>, grind_print::Report), String> {
        grind_print::export(&self.core, grind_print::fonts_for(&self.core), options)
    }

    /// `:pages` — where each page of the PDF begins, in the outline's pane: a terminal cannot show
    /// a page, but it can say where one starts and go there.
    fn cmd_pages(&mut self) {
        let options = grind_print::Options::default();
        let pages = grind_print::pages(&self.core, grind_print::fonts_for(&self.core), &options);
        let mut here = None;
        let rows: Vec<crate::pick::Row> = pages
            .iter()
            .enumerate()
            .filter_map(|(number, (start, _))| {
                let start = (*start)?;
                let address = grind_text::loc::format_offset(start.block, start.offset);
                if start <= self.caret {
                    here = Some(address.clone());
                }
                Some(crate::pick::Row {
                    address,
                    label: tr!("Page {number}", number = number + 1),
                    depth: 0,
                })
            })
            .collect();
        let count = pages.len();
        self.outline.open(
            &tr!("Pages ({count})", count = count),
            rows,
            here.as_deref(),
        );
        self.status.clear();
    }

    /// `:page <n>` — the caret to where printed page `n` begins, with its rule at the top.
    fn cmd_page(&mut self, number: &str) {
        self.repaginate();
        let Some(number) = number.parse::<usize>().ok().filter(|&n| n > 0) else {
            tr!("usage: :page <n>").clone_into(&mut self.status);
            return;
        };
        let start = if number == 1 {
            Some(Caret {
                block: 0,
                offset: 0,
            })
        } else {
            self.pages
                .iter()
                .find(|(at, _)| *at == number)
                .map(|(_, start)| *start)
        };
        match start {
            Some(start) if number <= self.page_count => {
                self.caret = start;
                self.anchor = None;
                self.goal_x = None;
                let line = self
                    .core
                    .layout_block(start.block, self.measure(start.block), &Cells)
                    .map_or(0, |layout| layout.line_at(start.offset));
                self.top = (start.block, line);
                self.status.clear();
            }
            _ => {
                self.status = tr!(
                    "no page {number}: {count} pages",
                    number = number,
                    count = self.page_count
                );
            }
        }
    }

    /// `:md-out <file>` — the selection's blocks, or the whole document, as CommonMark.
    fn cmd_md_out(&mut self, path: &str) {
        if path.is_empty() {
            tr!("usage: :md-out <file>").clone_into(&mut self.status);
            return;
        }
        let blocks = match self.anchor {
            Some(anchor) => {
                let (a, b) = (anchor.block, self.caret.block);
                a.min(b)..a.max(b) + 1
            }
            None => 0..self.core.block_count(),
        };
        // The pictures go in a directory beside it (`notes.images/`), named for their bytes.
        let pictures = grind_text::commonmark::Pictures::beside(path);
        let result = self
            .core
            .export_markdown(blocks, &pictures)
            .map_err(|e| e.to_string())
            .and_then(|exported| exported.save(std::path::Path::new(path)));
        self.status = match result {
            Ok(said) => said,
            Err(e) => e,
        };
    }

    /// Write the document; whether it was written.
    fn cmd_write(&mut self, path: Option<&str>) -> bool {
        let Some(target) = path.map(PathBuf::from).or_else(|| self.path.clone()) else {
            tr!("no file name").clone_into(&mut self.status);
            return false;
        };
        self.core
            .set_anonymous(grind_core::Person::remembered().anonymous);
        match self
            .core
            .save_file(&target, grind_core::Settings::here().document_form())
        {
            Ok(()) => {
                crate::recent::note(&target);
                self.status = tr!("wrote {path}", path = target.display());
                self.path = Some(target);
                self.saved_at = self.redraw.edits();
                true
            }
            Err(e) => {
                self.status = e.to_string();
                false
            }
        }
    }

    /// Tell the recovery copy how the document stands after an event.
    pub fn keep(&mut self) {
        let name = self.document_name();
        let now = crate::recovery::Now {
            edits: self.redraw.edits(),
            unsaved: self.unsaved(),
            name: &name,
            path: self.path.as_deref(),
        };
        let core = &self.core;
        self.recovery
            .keep(&now, || grind_open::copy_text(core.clone()));
    }

    /// The pane is left for good, its work saved or not wanted.
    pub fn let_go(&mut self) {
        self.recovery.let_go();
    }

    /// Start with work that was left behind: unsaved, and going on with its copy.
    pub fn recovered(mut self, from: crate::recovery::Recovered) -> Self {
        let copier = grind_open::copy_text(self.core.clone());
        self.recovery = crate::recovery::Recovery::resumed(from.taken, copier);
        self.saved_at = u64::MAX;
        self.imported = Some(from.name);
        self.status = from.said;
        self
    }

    /// Whether there is anything a quit would lose.
    fn unsaved(&self) -> bool {
        self.redraw.edits() != self.saved_at
    }

    /// `:new [sheet|text]` — an empty document in this terminal, of this pane's kind unless one is
    /// named. Replaces this pane, so unsaved work is refused unless the verb is `:new!`.
    fn cmd_new(&mut self, which: &str, force: bool) {
        let kind = match which {
            "sheet" => grind_core::DocumentKind::Spreadsheet,
            "" | "text" => grind_core::DocumentKind::Text,
            other => {
                self.status = tr!("not a document kind: {word} (sheet or text)", word = other);
                return;
            }
        };
        if !force && self.unsaved() {
            tr!("unsaved changes — :new! to discard, :w to save").clone_into(&mut self.status);
            return;
        }
        self.switch = Some(crate::app::Switch::New(kind));
    }

    /// `:tape` — the scratch calculator in place of this pane, refused over unsaved work unless
    /// the verb is `:tape!`.
    fn cmd_tape(&mut self, force: bool) {
        if !force && self.unsaved() {
            tr!("unsaved changes — :tape! to discard, :w to save").clone_into(&mut self.status);
            return;
        }
        self.switch = Some(crate::app::Switch::Tape);
    }

    /// `:guide` — the user guide, read-only, in place of this pane; refused over unsaved work
    /// unless the verb is `:guide!`.
    fn cmd_guide(&mut self, force: bool) {
        if !force && self.unsaved() {
            tr!("unsaved changes — :guide! to discard, :w to save").clone_into(&mut self.status);
            return;
        }
        self.switch = Some(crate::app::Switch::Guide);
    }

    /// `:welcome` — back to the pane with no document in it, where either kind starts. Replaces
    /// this pane, so unsaved work is refused unless the verb is `:welcome!`.
    fn cmd_welcome(&mut self, force: bool) {
        if !force && self.unsaved() {
            tr!("unsaved changes — :welcome! to discard, :w to save").clone_into(&mut self.status);
            return;
        }
        self.switch = Some(crate::app::Switch::Welcome);
    }

    /// `:open <path>` — that file in this terminal, whichever kind its bytes say it is. Replaces
    /// this pane, so unsaved work is refused unless the verb is `:open!`.
    fn cmd_open(&mut self, path: &str, force: bool) {
        if path.is_empty() {
            tr!("usage: :open <path>").clone_into(&mut self.status);
            return;
        }
        if !force && self.unsaved() {
            tr!("unsaved changes — :open! to discard, :w to save").clone_into(&mut self.status);
            return;
        }
        let path = std::path::PathBuf::from(path);
        self.switch = Some(crate::app::Switch::Open(path));
    }

    fn cmd_quit(&mut self, force: bool) {
        if !force && self.unsaved() {
            tr!("unsaved changes — :q! to discard, :w to save").clone_into(&mut self.status);
            return;
        }
        self.quit = true;
    }

    /// `:image <file>` — a picture below the caret's paragraph (`grind_text::picture`, the placement
    /// every window shares). The terminal cannot draw one, so it shows as the placeholder
    /// character here and as a picture in the other windows; what it does is put one in.
    fn cmd_image(&mut self, path: &str) {
        let data = match std::fs::read(path) {
            Ok(data) => data,
            Err(error) => {
                self.status = format!("{path}: {error}");
                return;
            }
        };
        let Some(mime) = grind_text::picture::mime(&data) else {
            self.status = tr!(
                "{path} is not a picture (PNG, JPEG, GIF, WebP, BMP or SVG)",
                path = path
            );
            return;
        };
        match grind_text::picture::insert_below(&self.core, self.caret.block, mime, data) {
            Ok(block) => {
                self.caret = Caret { block, offset: 1 };
                self.anchor = None;
                self.goal_x = None;
                tr!("a picture — :alt says what it shows to someone who cannot see it; u takes it back")
                    .clone_into(&mut self.status);
            }
            Err(error) => self.status = error.to_string(),
        }
    }

    /// `:image! <file>` — the picture beside the caret replaced by the file's, as wide as it was,
    /// its alternative text kept (`App::replace_image`).
    fn cmd_replace_image(&mut self, path: &str) {
        let Some((at, image)) = self.picture_here() else {
            tr!("no picture beside the caret").clone_into(&mut self.status);
            return;
        };
        let data = match std::fs::read(path) {
            Ok(data) => data,
            Err(error) => {
                self.status = format!("{path}: {error}");
                return;
            }
        };
        let Some(mime) = grind_text::picture::mime(&data) else {
            self.status = tr!(
                "{path} is not a picture (PNG, JPEG, GIF, WebP, BMP or SVG)",
                path = path
            );
            return;
        };
        self.status = match self.core.replace_image(at, mime.to_owned(), data) {
            Ok(()) if image.title.is_some() => {
                tr!("picture replaced, its alt text kept — :alt to change it; u takes it back")
                    .to_owned()
            }
            Ok(()) => tr!("picture replaced — u takes it back").to_owned(),
            Err(error) => error.to_string(),
        };
    }

    /// The picture beside the caret and where it sits (`grind_text::picture::at`).
    fn picture_here(&self) -> Option<(Caret, grind_text::ImageView)> {
        let block = self.caret.block;
        let viewport = self.core.get_viewport(block..block + 1);
        let (offset, image) = grind_text::picture::at(viewport.get(block)?, self.caret.offset)?;
        Some((Caret { block, offset }, image.clone()))
    }

    /// `:alt` and `:desc` with nothing after them — the command line again, holding what the
    /// picture already says, so it is edited in place the way vi's own history is rather than
    /// typed again from nothing.
    fn cmd_alt_edit(&mut self, long: bool) {
        let Some((_, image)) = self.picture_here() else {
            tr!("no picture beside the caret").clone_into(&mut self.status);
            return;
        };
        let (verb, now) = if long {
            ("desc", image.description)
        } else {
            ("alt", image.title)
        };
        let now = now.unwrap_or_default();
        self.mode = Mode::Command {
            buf: format!("{verb} {now}"),
        };
    }

    /// `:footnote <text>` and `:endnote <text>` — a new note cited at the caret.
    fn cmd_insert_note(&mut self, endnote: bool, text: &str) {
        self.status = match self.core.insert_note(self.caret, endnote, text) {
            Ok(()) => tr!("note inserted — :note beside its number changes it").to_owned(),
            Err(e) => e.to_string(),
        };
    }

    /// `:note` bare — the command line again, holding the text of the note cited at the caret
    /// or just before it. A note of several paragraphs does not fit on one line.
    fn cmd_note_edit(&mut self) {
        match self.core.note_near(self.caret) {
            None => {
                tr!("no footnote or endnote is cited at the caret").clone_into(&mut self.status);
            }
            Some((_, text)) if text.contains('\n') => {
                tr!("this note has several paragraphs — grind text set changes them")
                    .clone_into(&mut self.status);
            }
            Some((_, text)) => {
                self.mode = Mode::Command {
                    buf: format!("note {text}"),
                };
            }
        }
    }

    /// `:note <text>` — the text of the note cited at the caret or just before it.
    fn cmd_note(&mut self, text: &str) {
        let Some((mark, _)) = self.core.note_near(self.caret) else {
            tr!("no footnote or endnote is cited at the caret").clone_into(&mut self.status);
            return;
        };
        self.status = match self.core.set_note_text(mark, text) {
            Ok(()) => tr!("note changed — u takes it back").to_owned(),
            Err(e) => e.to_string(),
        };
    }

    /// `:alt <text>`, `:desc <text>`, `:alt!` — the picture beside the caret's alternative text,
    /// short or long, each half given or kept (`grind_text::picture::set_alt`).
    fn cmd_alt(&mut self, title: Option<&str>, description: Option<&str>) {
        let Some((at, image)) = self.picture_here() else {
            tr!("no picture beside the caret").clone_into(&mut self.status);
            return;
        };
        let title = title.map_or_else(|| image.title.unwrap_or_default(), str::to_owned);
        let description =
            description.map_or_else(|| image.description.unwrap_or_default(), str::to_owned);
        self.status = match grind_text::picture::set_alt(&self.core, at, &title, &description) {
            Ok(()) if title.trim().is_empty() => {
                tr!("the picture has no alt text — :alt <text> gives it some").to_owned()
            }
            Ok(()) => match grind_text::picture::advice(&title) {
                Some(advice) => tr!("alt text set — {advice}", advice = advice),
                None => tr!("alt text set — u takes it back").to_owned(),
            },
            Err(e) => e.to_string(),
        };
    }

    /// `:outline` — every heading indented by its level in a [`crate::pick`] pane, each row a
    /// jump, opening on the section the caret is in.
    fn cmd_outline(&mut self) {
        let rows: Vec<crate::pick::Row> = self
            .core
            .outline()
            .into_iter()
            .map(|heading| crate::pick::Row {
                address: heading.address(),
                label: heading.text,
                depth: heading.path.len().saturating_sub(1),
            })
            .collect();
        // Which section the caret is in: the last heading at or before it.
        let here = self
            .core
            .outline()
            .into_iter()
            .rfind(|heading| heading.index <= self.caret.block)
            .map(|heading| heading.address());
        self.outline.open(tr!("Outline"), rows, here.as_deref());
        self.status.clear();
    }

    /// `J` and `K` in the outline: the highlighted section past the next one or the heading above
    /// it (`App::move_section_by`), one `u` back.
    fn move_outline_section(&mut self, down: bool) {
        let Some(from) = self.outline.selected().and_then(|row| {
            self.core
                .outline()
                .into_iter()
                .find(|h| h.address() == row.address)
                .map(|h| h.index)
        }) else {
            return;
        };
        match self.core.move_section_by(from, down) {
            Ok(moved) => {
                self.caret = Caret {
                    block: moved.start,
                    offset: 0,
                };
                self.goal_x = None;
                self.cmd_outline();
                tr!("moved — u takes it back").clone_into(&mut self.status);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:mark <name>` — a bookmark at the caret's block: what makes `#intro` an address that
    /// survives an edit above it.
    fn cmd_mark(&mut self, name: &str) {
        if name.is_empty() {
            tr!("usage: :mark <name>").clone_into(&mut self.status);
            return;
        }
        match self.core.set_bookmark(name, Some(self.caret.block)) {
            Ok(moved) => {
                self.names = true;
                self.status = if moved {
                    tr!("#{name} moved here — :names shows where", name = name)
                } else {
                    tr!("#{name} anchored here — :names shows where", name = name)
                };
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// The selection, or the caret twice.
    fn span(&self) -> (Caret, Caret) {
        self.selection().unwrap_or((self.caret, self.caret))
    }

    /// `:link <address>` — the selection, or the link the caret is on, linked to it; with neither,
    /// the address goes in as its own linked text (`App::link_here`). Alone, says the link here.
    fn cmd_link(&mut self, href: &str) {
        let (from, to) = self.span();
        if href.is_empty() {
            let here = self
                .core
                .link_span(from, to)
                .ok()
                .flatten()
                .and_then(|(from, to)| self.core.link(from, to).ok().flatten());
            self.status = here.map_or_else(
                || tr!("no link here — :link <address> makes one").to_owned(),
                |href| tr!("links to {href} — :link! takes it away", href = href),
            );
            return;
        }
        match self.core.link_here(from, to, href) {
            Ok(end) => {
                self.caret = end;
                self.goal_x = None;
                self.anchor = None;
                self.mode = Mode::Normal;
                self.status = tr!("linked to {href} — u takes it back", href = href);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:link!` — unlink the selection, or the whole link the caret is on.
    fn cmd_unlink(&mut self) {
        let (from, to) = self.span();
        match self.core.link_span(from, to) {
            Ok(Some((from, to))) => match self.core.set_link(from, to, None) {
                Ok(_) => {
                    self.anchor = None;
                    self.mode = Mode::Normal;
                    tr!("unlinked — u brings it back").clone_into(&mut self.status);
                }
                Err(e) => self.status = e.to_string(),
            },
            Ok(None) => tr!("no link here").clone_into(&mut self.status),
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:mark!` — drop whichever bookmark anchors in the caret's block.
    fn cmd_unmark(&mut self) {
        let here = self
            .core
            .bookmarks()
            .into_iter()
            .find(|(_, index)| *index == self.caret.block);
        match here {
            Some((name, _)) => match self.core.set_bookmark(&name, None) {
                Ok(_) => self.status = tr!("dropped #{name} — u brings it back", name = name),
                Err(e) => self.status = e.to_string(),
            },
            None => tr!("no bookmark anchors here").clone_into(&mut self.status),
        }
    }

    /// `:merge` / `:unmerge` — the table cells the selection reaches made one, or the merged one
    /// the caret is in made several again.
    fn cmd_merge(&mut self, merge: bool) {
        let (from, to) = self.span();
        let done = if merge {
            let merged = self.core.merge_cells(from.block, to.block);
            merged.map(|block| {
                self.caret = Caret { block, offset: 0 };
                tr!("merged — u takes it back")
            })
        } else {
            let split = self.core.unmerge_cells(self.caret.block);
            split.map(|()| tr!("unmerged — u brings it back"))
        };
        self.reshaped(done);
    }

    /// `:insert-rows` and its like — as many rows or columns of the table as the selection covers,
    /// put in beside it.
    fn cmd_insert_lines(&mut self, axis: Axis, after: bool) {
        let (from, to) = self.span();
        let done = (self.core).insert_table_lines(axis, from.block, to.block, after);
        let done = done.map(|block| {
            self.caret = Caret { block, offset: 0 };
            tr!("inserted — u takes it back")
        });
        self.reshaped(done);
    }

    /// `:delete-rows` / `:delete-cols` — the rows or columns of the table the selection covers,
    /// taken out.
    fn cmd_delete_lines(&mut self, axis: Axis) {
        let (from, to) = self.span();
        let done = self
            .core
            .delete_table_lines(axis, from.block, to.block)
            .map(|block| {
                self.caret = Caret { block, offset: 0 };
                tr!("deleted — u brings it back")
            });
        self.reshaped(done);
    }

    /// The selection let go after an edit of a table's shape, and what came of it said.
    fn reshaped(&mut self, done: grind_text::Result<&'static str>) {
        match done {
            Ok(said) => {
                self.goal_x = None;
                self.anchor = None;
                self.mode = Mode::Normal;
                said.clone_into(&mut self.status);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:column-width [column width]` — a column of the caret's table given a width, or every
    /// column's width said.
    fn cmd_column_width(&mut self, words: &str) {
        let mut words = words.split_whitespace();
        let block = self.caret.block;
        let (column, width) = (words.next(), words.next());
        if column.is_none() {
            self.status = match self.core.column_widths(block) {
                Some(widths) => {
                    let cm = widths.iter().map(|mm| format!("{:.2}cm", mm / 10.0));
                    cm.collect::<Vec<_>>().join("  ")
                }
                None => tr!("the caret is not in a table").to_owned(),
            };
            return;
        }
        let column = column.and_then(|n| n.parse::<u32>().ok()?.checked_sub(1));
        let width = width.and_then(grind_core::style::length_mm);
        let (Some(column), Some(width)) = (column, width) else {
            tr!("usage: :column-width <column> <width>, as in 1 3cm").clone_into(&mut self.status);
            return;
        };
        match self.core.set_column_width(block, column, width) {
            Ok(()) => self.cmd_column_width(""),
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:table [rows cols]` — a table before the caret's block. A cell holds blocks, so every
    /// other key already works inside one.
    fn cmd_table(&mut self, size: &str) {
        let mut words = size.split_whitespace();
        let rows = words
            .next()
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or(2);
        let columns = words
            .next()
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or(2);
        if rows == 0 || columns == 0 {
            tr!("usage: :table <rows> <columns>").clone_into(&mut self.status);
            return;
        }
        let at = self.caret.block;
        match self.core.insert_table(at, rows, columns, None) {
            Ok(()) => {
                self.caret = Caret {
                    block: at,
                    offset: 0,
                };
                self.goal_x = None;
                self.status = tr!(
                    "a {rows}×{columns} table — u takes it back",
                    rows = rows,
                    columns = columns
                );
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:move <address>` — the caret's block, moved before the block that address names; one
    /// `App::move_blocks`, so one `u`.
    fn cmd_move(&mut self, address: &str) {
        let to = match grind_text::loc::parse(address)
            .map_err(|e| e.to_string())
            .and_then(|loc| self.core.resolve(&loc).map_err(|e| e.to_string()))
        {
            Ok(index) => index,
            Err(e) => {
                self.status = tr!("not an address: {why}", why = e);
                return;
            }
        };
        let from = self.caret.block;
        match self.core.move_blocks(from..from + 1, to) {
            Ok(_) => {
                // Follow the block rather than staying where it was: a move you cannot see the
                // result of is a move you have to go looking for.
                self.caret = Caret {
                    block: to.min(self.core.block_count().saturating_sub(1)),
                    offset: 0,
                };
                self.goal_x = None;
                self.status = tr!(
                    "moved to {address}",
                    address = grind_text::loc::format(self.caret.block)
                );
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    fn cmd_words(&mut self) {
        let c = self.core.counts();
        self.status = tr!(
            "{blocks} blocks  {headings} headings  {words} words  {characters} characters  {minutes} min read",
            blocks = c.blocks,
            headings = c.headings,
            words = c.words,
            characters = c.characters,
            minutes = c.reading_minutes()
        );
    }

    fn cmd_style(&mut self, name: Option<&str>) {
        let at = self.caret.block;
        match self.core.set_style(
            at..at + 1,
            name.map(str::to_owned).filter(|s| !s.is_empty()),
        ) {
            Ok(_) => self.status.clear(),
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:h 2` makes the caret's block, or every one selected, a level-2 heading; `:h 0` makes it
    /// a paragraph again.
    fn cmd_kind(&mut self, level: &str) {
        let kind = match level.parse::<u32>() {
            Ok(0) => BlockKind::Paragraph,
            Ok(level) => BlockKind::Heading { level },
            Err(_) => {
                self.status = tr!("not an outline level: {level}", level = level);
                return;
            }
        };
        let (from, to) = self.span();
        match self.core.set_kinds(from.block..to.block + 1, &kind, None) {
            Ok(_) => {
                self.anchor = None;
                self.mode = Mode::Normal;
                self.status.clear();
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:find` — **every** match marked, and the caret on the first at or after where it was; `n`
    /// and `N` step from there.
    fn cmd_find(&mut self, needle: &str) {
        if needle.is_empty() {
            self.find = Find::default();
            tr!("find cleared").clone_into(&mut self.status);
            return;
        }
        let hits: Vec<(usize, usize)> = self
            .core
            .find(needle)
            .into_iter()
            .filter(|found| found.note.is_none())
            .map(|found| (found.index, found.offset))
            .collect();
        let here = (self.caret.block, self.caret.offset);
        let at = hits.iter().position(|hit| *hit >= here).unwrap_or(0);
        self.find = Find::new(needle, hits, at);
        if self.find.hits.is_empty() {
            self.status = tr!("no match for {text}", text = needle);
        } else {
            self.go_to_match();
            self.status = chrome::found(self.find.at + 1, self.find.hits.len());
        }
    }

    /// `n` / `N` — the next or previous match, wrapping round the ends the way vi's do.
    fn step_match(&mut self, forward: bool) {
        if !self.find.is_on() {
            self.status = if self.find.needle.is_empty() {
                tr!("nothing to step — :find <text> first").to_owned()
            } else {
                tr!("no match for {text}", text = self.find.needle)
            };
            return;
        }
        let count = self.find.hits.len();
        self.find.at = if forward {
            (self.find.at + 1) % count
        } else {
            (self.find.at + count - 1) % count
        };
        self.go_to_match();
        self.status = tr!(
            "{number} of {count}",
            number = self.find.at + 1,
            count = count
        );
    }

    fn go_to_match(&mut self) {
        if let Some((block, offset)) = self.find.hits.get(self.find.at).copied() {
            self.caret = Caret { block, offset };
            self.anchor = None;
            self.goal_x = None;
        }
    }

    // --- spelling (`doc/spelling.md`) ---

    /// Attach what [`App::spelling`] says to the core. A document in a language there is no
    /// dictionary for is not checked, and says so rather than underlining every word.
    fn check_spelling(&mut self) {
        self.spelling_seen = self.redraw.edits();
        match self.spelling.apply(&self.core) {
            Ok(Some((choice, speller))) => {
                self.checked = Some(choice);
                self.speller = Some(speller);
            }
            Ok(None) => {
                self.checked = None;
                self.speller = None;
            }
            Err(why) => {
                self.checked = None;
                self.speller = None;
                self.status = tr!("spelling is not checked: {why}", why = why);
            }
        }
    }

    /// While the language is only a guess, guess again once the document has changed — the
    /// first sentences typed into a new document deciding it (`grind_spell::reguess`).
    fn reconsider_spelling(&mut self) {
        let edits = self.redraw.edits();
        if edits == self.spelling_seen {
            return;
        }
        self.spelling_seen = edits;
        if let Some(choice) = self.checked
            && matches!(
                choice.source,
                grind_spell::Source::Guessed | grind_spell::Source::Default
            )
            && grind_spell::reguess(&self.core, self.spelling, choice, self.core.counts().words)
        {
            self.check_spelling();
        }
    }

    /// `:set <key> [value]`, this pane following what it changed.
    fn cmd_set(&mut self, rest: &str) {
        self.status = crate::help::set_command(rest);
        if let Some((key, _)) = rest.trim().split_once(' ') {
            if key == "spelling.text" {
                self.spelling = grind_spell::preference::load(grind_core::DocumentKind::Text);
                self.check_spelling();
            } else if key.starts_with("grammar.") {
                self.grammar = grind_grammar::setting::Setting::load();
                self.check_grammar();
            }
        }
    }

    /// `:spell` — which language, and why; `:spell auto|<lang>|off` chooses; `:spell ignore` and
    /// `:spell add` accept the misspelt word at the caret, for this session or for good.
    fn cmd_spell(&mut self, arg: &str) {
        match arg {
            "" => {
                self.status = match self.checked {
                    Some(choice) => {
                        let wrong = self.core.misspellings(0..usize::MAX).len();
                        tr!(
                            "spelling in {language} — {count} misspelt, ] goes to the next",
                            language = choice.describe(),
                            count = wrong
                        )
                    }
                    None => tr!("spelling is off — :spell auto turns it on").to_owned(),
                }
            }
            "ignore" | "add" => self.accept_misspelt(arg == "add"),
            _ => {
                if let Some(setting) = grind_spell::Setting::from_tag(arg) {
                    self.spelling = setting;
                    self.status.clear();
                    let kept = self
                        .remember_spelling
                        .then(|| {
                            grind_spell::preference::save(grind_core::DocumentKind::Text, setting)
                        })
                        .transpose();
                    self.check_spelling();
                    if self.status.is_empty() {
                        self.cmd_spell("");
                    }
                    if let Err(why) = kept {
                        self.status = format!("{} \u{2014} {why}", self.status);
                    }
                } else {
                    let have: Vec<&str> = grind_spell::Language::ALL
                        .iter()
                        .map(|l| l.tag().split('-').next().unwrap_or(""))
                        .collect();
                    self.status = tr!(
                        "no dictionary for {language} — :spell auto|{known}|off",
                        language = arg,
                        known = have.join("|")
                    );
                }
            }
        }
    }

    /// The misspelt word the caret is in or at the end of, if any.
    fn misspelt_here(&self) -> Option<grind_text::Misspelling> {
        let at = self.caret;
        self.core
            .misspellings(at.block..at.block + 1)
            .into_iter()
            .find(|m| m.offset <= at.offset && at.offset <= m.offset + m.len)
    }

    /// `]` / `[` — put the caret on the next or previous misspelt word, wrapping as `n` does
    /// (`grind_text::find::step`), and say what it might have been.
    fn step_misspelt(&mut self, forward: bool) {
        if self.checked.is_none() {
            tr!("spelling is off — :spell auto turns it on").clone_into(&mut self.status);
            return;
        }
        let all = self.core.misspellings(0..usize::MAX);
        let carets: Vec<Caret> = all.iter().map(grind_text::Misspelling::caret).collect();
        let towards = if forward {
            grind_text::find::Towards::Next
        } else {
            grind_text::find::Towards::Previous
        };
        let Some(at) = grind_text::find::step(&carets, self.caret, towards) else {
            tr!("no misspelt words").clone_into(&mut self.status);
            return;
        };
        self.caret = carets[at];
        self.anchor = None;
        self.goal_x = None;
        let wrong = &all[at];
        let offers: Vec<String> = self
            .core
            .suggest(&wrong.word)
            .into_iter()
            .take(5)
            .enumerate()
            .map(|(i, word)| format!("{} {word}", i + 1))
            .collect();
        self.status = tr!(
            "{number} of {count}: “{word}” — {offers}  (:fix N, :spell ignore, :spell add)",
            number = at + 1,
            count = all.len(),
            word = wrong.word,
            offers = if offers.is_empty() {
                tr!("no suggestions").to_owned()
            } else {
                offers.join("  ")
            }
        );
    }

    /// `:fix N` or `:fix word` — the misspelt word at the caret replaced by the Nth suggestion
    /// `]` offered, or by the word given, one undo step (`App::correct`).
    fn cmd_fix(&mut self, with: &str) {
        let Some(wrong) = self.misspelt_here() else {
            if let Some(flag) = self.grammar_here() {
                self.fix_grammar(&flag, with);
                return;
            }
            tr!("nothing to fix here — ] or } goes to the next").clone_into(&mut self.status);
            return;
        };
        let with = match with.parse::<usize>() {
            Ok(n) => {
                if let Some(word) = self.core.suggest(&wrong.word).get(n.wrapping_sub(1)) {
                    word.clone()
                } else {
                    self.status = tr!(
                        "no suggestion {number} for {word}",
                        number = n,
                        word = wrong.word
                    );
                    return;
                }
            }
            Err(_) => with.to_owned(),
        };
        match self.core.correct(wrong.caret(), &wrong.word, &with) {
            Ok(()) => {
                self.caret = Caret {
                    block: wrong.block,
                    offset: wrong.offset + with.chars().count(),
                };
                self.anchor = None;
                self.goal_x = None;
                self.status = format!("{} \u{2192} {with}", wrong.word);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Accept the misspelt word at the caret: for this session, and with `forever` in the
    /// person's own word list too (`grind_spell::personal`), which no document carries.
    fn accept_misspelt(&mut self, forever: bool) {
        let (Some(wrong), Some(speller)) = (self.misspelt_here(), self.speller.clone()) else {
            tr!("no misspelt word here — ] goes to the next").clone_into(&mut self.status);
            return;
        };
        speller.accept(&wrong.word);
        self.status = if forever {
            match grind_spell::personal::add(&wrong.word) {
                Ok(path) => tr!(
                    "“{word}” added to {path}",
                    word = wrong.word,
                    path = path.display()
                ),
                Err(e) => tr!(
                    "“{word}” is ignored, but not saved: {why}",
                    word = wrong.word,
                    why = e
                ),
            }
        } else {
            tr!("“{word}” ignored for this session", word = wrong.word)
        };
    }

    // --- grammar (`doc/grammar.md`) ---

    /// Attach the built-in checker as [`App::grammar`] says, or none.
    fn check_grammar(&mut self) {
        self.core.set_checker(grind_grammar::checker(&self.grammar));
        self.redraw.raise();
    }

    /// Every grammar finding in `blocks`; the checker leaves out the ignored rules.
    fn grammar_flags(&self, blocks: Range<usize>) -> Vec<grind_text::grammar::Flag> {
        self.core.grammar(blocks)
    }

    /// The grammar finding the caret is in, if any.
    fn grammar_here(&self) -> Option<grind_text::grammar::Flag> {
        let at = self.caret;
        self.grammar_flags(at.block..at.block + 1)
            .into_iter()
            .find(|f| f.finding.range.start <= at.offset && at.offset <= f.finding.range.end)
    }

    fn grammar_on(&self) -> bool {
        self.grammar.check
    }

    /// `}` / `{` — put the caret on the next or previous grammar finding, wrapping, and say what
    /// is wrong and what it might be.
    fn step_grammar(&mut self, forward: bool) {
        if !self.grammar_on() {
            tr!("grammar is off — :grammar on turns it on").clone_into(&mut self.status);
            return;
        }
        let all = self.grammar_flags(0..usize::MAX);
        let carets: Vec<Caret> = all.iter().map(grind_text::grammar::Flag::caret).collect();
        let towards = if forward {
            grind_text::find::Towards::Next
        } else {
            grind_text::find::Towards::Previous
        };
        let Some(at) = grind_text::find::step(&carets, self.caret, towards) else {
            tr!("no grammar findings").clone_into(&mut self.status);
            return;
        };
        self.caret = carets[at];
        self.anchor = None;
        self.goal_x = None;
        let finding = &all[at].finding;
        let offers: Vec<String> = finding
            .replacements
            .iter()
            .take(5)
            .enumerate()
            .map(|(i, with)| {
                if with.trim().is_empty() {
                    tr!("{number} (remove)", number = i + 1)
                } else {
                    format!("{} {with}", i + 1)
                }
            })
            .collect();
        self.status = tr!(
            "{number} of {count}: {finding} — {offers}  (:fix N, :grammar ignore)",
            number = at + 1,
            count = all.len(),
            finding = finding.message,
            offers = if offers.is_empty() {
                tr!("no replacement").to_owned()
            } else {
                offers.join("  ")
            }
        );
    }

    /// `:fix N` or `:fix text` on a grammar finding: its Nth replacement, or the text given.
    fn fix_grammar(&mut self, flag: &grind_text::grammar::Flag, with: &str) {
        let with = match with.parse::<usize>() {
            Ok(n) => {
                if let Some(with) = flag.finding.replacements.get(n.wrapping_sub(1)) {
                    with.clone()
                } else {
                    self.status = tr!("no replacement {number} here", number = n);
                    return;
                }
            }
            Err(_) => with.to_owned(),
        };
        let range = flag.finding.range.clone();
        let covered: String = self
            .core
            .get_viewport(flag.block..flag.block + 1)
            .get(flag.block)
            .map_or_default(|view| {
                view.text
                    .chars()
                    .skip(range.start)
                    .take(range.len())
                    .collect()
            });
        match self.core.correct(flag.caret(), &covered, &with) {
            Ok(()) => {
                self.caret = Caret {
                    block: flag.block,
                    offset: range.start + with.chars().count(),
                };
                self.anchor = None;
                self.goal_x = None;
                self.status = format!("\u{201c}{covered}\u{201d} \u{2192} \u{201c}{with}\u{201d}");
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:grammar` — whether the checker runs: `:grammar on|off`, `style on|off`, and `ignore`
    /// for the finding here.
    fn cmd_grammar(&mut self, arg: &str) {
        let mut words = arg.split_whitespace();
        match (words.next(), words.next()) {
            (None, _) => {
                self.status = if self.grammar.check {
                    tr!("grammar by the built-in checker").to_owned()
                } else {
                    tr!("grammar is off — :grammar on turns it on").to_owned()
                };
                return;
            }
            (Some("on"), _) => self.change_grammar(|grammar| grammar.check = true),
            (Some("off"), _) => self.change_grammar(|grammar| grammar.check = false),
            (Some("style"), Some(on)) => self.change_grammar(|grammar| grammar.style = on == "on"),
            (Some("ignore"), _) => {
                let Some(flag) = self.grammar_here() else {
                    tr!("no grammar finding here — } goes to the next")
                        .clone_into(&mut self.status);
                    return;
                };
                let rule = flag.finding.rule;
                self.status = tr!("{rule} is ignored", rule = rule);
                self.change_grammar(|grammar| grammar.ignored.push(rule));
                return;
            }
            (Some(word), _) => {
                self.status = tr!("{word}? — :grammar on|off|style on|off|ignore", word = word);
                return;
            }
        }
        let said = std::mem::take(&mut self.status);
        self.cmd_grammar("");
        if !said.is_empty() {
            self.status = format!("{} \u{2014} {said}", self.status);
        }
    }

    /// Change the grammar setting and check by it, remembering it when this pane does. The status
    /// line says when it was not remembered.
    fn change_grammar(&mut self, change: impl FnOnce(&mut grind_grammar::setting::Setting)) {
        if self.remember_grammar {
            if let Err(why) = self.grammar.change(change) {
                self.status = why;
            }
        } else {
            change(&mut self.grammar);
        }
        self.check_grammar();
    }

    /// `:s/old/new/` — every occurrence, one undo step, because that is what `App::replace` is.
    fn cmd_substitute(&mut self, rest: &str) {
        let mut parts = rest.splitn(2, '/');
        let (Some(needle), Some(with)) = (parts.next(), parts.next()) else {
            tr!("usage: :s/old/new/").clone_into(&mut self.status);
            return;
        };
        let with = with.trim_suffix('/');
        if needle.is_empty() {
            tr!("usage: :s/old/new/").clone_into(&mut self.status);
            return;
        }
        match self.core.replace(needle, with) {
            Ok(0) => self.status = tr!("no match for {text}", text = needle),
            Ok(n) => {
                self.clamp_caret();
                self.status = tr!("replaced {count}", count = n);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:font <family>` and `:size <length>` — the family or size over the selection, as the
    /// document stores them; with no argument the document's own is put back. Nothing changes on
    /// screen, since a terminal has one font.
    fn cmd_char(&mut self, change: grind_text::format::Change) {
        let Some((from, to)) = self.selection() else {
            tr!("nothing selected — v starts a selection").clone_into(&mut self.status);
            return;
        };
        let mut style = self.core.char_style(from, to).unwrap_or_default();
        change.apply(&mut style);
        self.set_selection_style(&style);
    }

    /// A colour over the selection, by the core's own palette name or an `#rrggbb` — the same
    /// vocabulary `grind text format --color` takes, so a swatch in a window and a word here
    /// are the same attribute.
    fn cmd_color(&mut self, name: &str, background: bool) {
        let Some((from, to)) = self.selection() else {
            tr!("nothing selected — v starts a selection").clone_into(&mut self.status);
            return;
        };
        let value = match name {
            "" | "none" | "default" => None,
            name => match grind_core::style::palette(name) {
                Some(hex) => Some(hex.to_owned()),
                None if name.starts_with('#') => Some(name.to_owned()),
                None => {
                    self.status = tr!("not a colour: {name}", name = name);
                    return;
                }
            },
        };
        let mut style = self.core.char_style(from, to).unwrap_or_default();
        if background {
            style.background = value;
        } else {
            style.color = value;
        }
        self.set_selection_style(&style);
    }

    /// `:li` makes the caret's block a list item, or the numbered list it is in a bulleted one;
    /// `:li 2` puts this one item at the second level. `:ol` is the same with numbers.
    fn cmd_list(&mut self, depth: &str, numbered: bool) {
        let at = self.caret.block;
        let done = match depth.parse::<u32>() {
            _ if depth.is_empty() => self.core.set_list(at..at + 1, numbered),
            Ok(depth) if depth >= 1 => self
                .core
                .set_kind(at, BlockKind::ListItem { depth, numbered }),
            _ => {
                self.status = tr!("not a list depth: {depth}", depth = depth);
                return;
            }
        };
        match done {
            Ok(()) => self.status.clear(),
            Err(e) => self.status = e.to_string(),
        }
    }

    // --- the code view ---

    /// `:source` — the document as its projection, the cursor on the caret's block. A `:` command
    /// because it is a mode. This is not drawing markdown inline (`doc/tui-shell.md`, decision 2):
    /// it is a separate pane in a different notation.
    fn cmd_source(&mut self) {
        let projection = self.core.project();
        // `p12` — the address every block has, whatever else it answers to.
        self.code.open(
            &projection,
            Some(&grind_text::loc::format(self.caret.block)),
        );
        self.source = Some(projection);
    }

    /// A key while the code view is open. Moving puts the caret in the block that line projects,
    /// which is §6.2's map in the direction that makes the pane worth having.
    fn on_code_key(&mut self, code: KeyCode, mods: KeyModifiers) {
        let Some(projection) = self.source.take() else {
            self.code.close();
            return;
        };
        let height = self.help_height();
        let nav = match (code, mods.contains(KeyModifiers::CONTROL)) {
            (KeyCode::Char('f'), true) => self.code.page(true, &projection, height),
            (KeyCode::Char('b'), true) => self.code.page(false, &projection, height),
            _ => self.code.on_key(code, &projection, height),
        };
        if nav == crate::code::Nav::Closed {
            self.status.clear();
            return;
        }
        // A block answers to `p12`, `#intro` and `§2.1.3` alike, and `loc::parse` takes all
        // three — so whichever spelling the span map hands back resolves, and this needs no
        // vocabulary of its own.
        if nav == crate::code::Nav::Moved
            && let Some(address) = self.code.address(&projection)
            && let Ok(caret) = self.core.caret_of(address)
        {
            self.caret = caret;
            self.anchor = None;
            self.goal_x = None;
        }
        self.source = Some(projection);
    }

    /// `:lint` — check the document and show what it says about itself (`doc/dsl.md` §4.3).
    fn cmd_lint(&mut self, hints: bool) {
        // Spelling is in it whenever a dictionary is attached (`:spell`), as `misspelt`.
        let report = self.core.lint(&grind_text::lint::Options {
            hints,
            off: Vec::new(),
        });
        self.status = if report.is_empty() {
            tr!("no problems found").to_owned()
        } else {
            tr_n!(
                "{count} finding — Enter goes to it",
                "{count} findings — Enter goes to one",
                report.len()
            )
        };
        self.problems.open(report);
    }

    /// A key while the problems pane is open. Enter puts the caret where the finding is,
    /// through `cmd_jump` — the same one `:p12` and the go-to box use, so a diagnostic's
    /// address is an address like any other.
    fn on_problems_key(&mut self, code: KeyCode) {
        let height = self.help_height();
        if let crate::problems::Nav::Chose(address) = self.problems.on_key(code, height) {
            self.cmd_jump(&address);
        }
    }

    fn cmd_jump(&mut self, addr: &str) {
        match grind_text::loc::parse(grind_text::loc::in_body(addr)).map_err(|e| e.to_string()) {
            Ok(loc) => match self.core.resolve_caret(&loc) {
                Ok(caret) => {
                    self.caret = caret;
                    self.goal_x = None;
                    self.status.clear();
                }
                Err(e) => self.status = e.to_string(),
            },
            Err(e) => self.status = tr!("not a command or address: {why}", why = e),
        }
    }

    // --- Rendering ---

    /// Every screen row from `top`, as far as the window needs — offsets rather than strings,
    /// since a run may be bold, part selected, part a search match, with the caret between two
    /// characters; [`App::draw`] cuts them up. A table is laid out here: its cells sit side by
    /// side, placed by coordinate, which is what [`Row`] carries.
    fn visible(&self, height: usize) -> Vec<Row> {
        let blocks = self.core.block_count();
        let mut out: Vec<Row> = Vec::with_capacity(height);
        let mut block = self.top.0.min(blocks.saturating_sub(1));
        let mut skip = self.top.1;
        // One viewport read for the whole walk: `height` blocks is the most `height` rows can
        // reach. Only each block's kind is wanted, for its indent; table cells get their measure
        // from `Measures`.
        let kinds = self
            .core
            .get_viewport(block..(block + height + 1).min(blocks));
        while block < blocks && out.len() < height {
            // A block in a table draws as part of the whole table, from its first cell — a grid
            // cannot be entered halfway across.
            if let Some(table) = self.measures.table_of(block) {
                let rows = self.table_rows(table);
                // Opening mid-table (scrolled into it from above) starts on the row the top of
                // the window is actually on rather than at the table's own first rule.
                let from = if out.is_empty() {
                    rows.iter()
                        .position(|row| row.holds(block, skip))
                        .unwrap_or(0)
                } else {
                    0
                };
                for row in rows.into_iter().skip(from) {
                    if out.len() == height {
                        break;
                    }
                    out.push(row);
                }
                block = table.blocks.end;
                skip = 0;
                continue;
            }
            let kind = kinds
                .get(block)
                .map_or(BlockKind::Paragraph, |view| view.kind.clone());
            let indent = indent_of(&kind);
            let measure = self.measures.measure(block, &kind);
            if let Ok(layout) = self.core.layout_block(block, measure, &Cells) {
                for (n, line) in layout.lines().iter().enumerate().skip(skip) {
                    for number in self.pages_on(block, n, &layout) {
                        if out.len() < height {
                            out.push(Row::Page { number });
                        }
                    }
                    if out.len() == height {
                        break;
                    }
                    out.push(Row::Line {
                        block,
                        line: n,
                        range: line.start..line.end,
                        indent,
                    });
                }
            }
            skip = 0;
            block += 1;
        }
        out
    }

    /// One table as the rows a terminal draws: a rule, each row's lines side by side, a rule
    /// between rows and one under the last. Every cell is laid out at its own measure, which
    /// `Measures` gave its blocks, so layout, `App::caret_line` and this break the same text
    /// alike.
    fn table_rows(&self, table: &TableBox) -> Vec<Row> {
        let views = self.core.get_viewport(table.blocks.clone());
        let mut out = Vec::new();
        for row in 0..table.rows {
            // What each column contributes, as the lines of the blocks in that cell one after
            // another — a cell holds blocks, and several of them stack inside it.
            let mut columns: Vec<Vec<(usize, usize, Range<usize>)>> =
                vec![Vec::new(); table.columns as usize];
            for index in table.blocks.clone() {
                let Some(view) = views.get(index) else {
                    continue;
                };
                let Some(cell) = &view.cell else { continue };
                if cell.row != row {
                    continue;
                }
                let Some(column) = columns.get_mut(cell.column as usize) else {
                    continue;
                };
                if let Ok(layout) =
                    self.core
                        .layout_block(index, f32::from(table.cell_width), &Cells)
                {
                    for (n, line) in layout.lines().iter().enumerate() {
                        column.push((index, n, line.start..line.end));
                    }
                }
            }
            let tall = columns.iter().map(Vec::len).max().unwrap_or(1).max(1);
            out.push(Row::Rule {
                kind: match row {
                    0 => RuleKind::Top,
                    _ => RuleKind::Between,
                },
                columns: table.columns as usize,
                width: table.cell_width,
                at: table.blocks.start,
            });
            for line in 0..tall {
                out.push(Row::Cells {
                    pieces: columns
                        .iter()
                        .map(|column| column.get(line).cloned())
                        .collect(),
                    width: table.cell_width,
                });
            }
        }
        out.push(Row::Rule {
            kind: RuleKind::Bottom,
            columns: table.columns as usize,
            width: table.cell_width,
            at: table.blocks.start,
        });
        out
    }

    /// Where each block in and around the view is measured, rebuilt every frame: one viewport
    /// read, and one `App::table` per table, since a table's extent is derived from its cells in
    /// the core.
    fn measures_for(&self, width: f32, height: usize) -> Measures {
        let blocks = self.core.block_count();
        // A page either side of the view, so a `Ctrl+f` that lands in a table has already
        // measured it. See the `ponytail` on `Measures` for what the bound costs.
        let lo = self.top.0.saturating_sub(height);
        let hi = (self.top.0 + 2 * height + 1).min(blocks);
        let mut measures = Measures {
            width,
            ..Measures::default()
        };
        if lo >= hi {
            return measures;
        }
        let views = self.core.get_viewport(lo..hi);
        let mut index = lo;
        while index < hi {
            let in_a_table = views.get(index).is_some_and(|view| view.cell.is_some());
            if !in_a_table {
                index += 1;
                continue;
            }
            let Some(table) = self.core.table(index) else {
                index += 1;
                continue;
            };
            // Every column the same width — the table's own column widths are not drawn here. One
            // rule down each side of each column comes out first.
            let columns = table.columns.max(1) as u16;
            let cell_width = ((width as u16).saturating_sub(columns + 1) / columns).max(1);
            for block in table.blocks.clone() {
                measures.cells.insert(block, f32::from(cell_width));
            }
            let end = table.blocks.end;
            measures.tables.push(TableBox {
                blocks: table.blocks,
                rows: table.rows,
                columns: table.columns,
                cell_width,
            });
            index = end.max(index + 1);
        }
        measures
    }

    /// Slide `top` just far enough to keep the caret's line on screen.
    fn follow_caret(&mut self, height: usize) {
        let line = self
            .core
            .layout_block(self.caret.block, self.measure(self.caret.block), &Cells)
            .map_or(0, |l| l.line_at(self.caret.offset));
        let here = (self.caret.block, line);
        if let Some(last) = self.focus {
            if last != Some((self.caret, height)) {
                self.focus = Some(Some((self.caret, height)));
                self.top = self.lines_above(here, height / 2);
            }
            return;
        }
        if here < self.top {
            self.top = here;
            return;
        }
        // Walk the window forward one row at a time until the caret is inside it. Bounded by the
        // document, and only ever a few steps in practice because the caret moves by one.
        while !self
            .visible(height)
            .iter()
            .any(|row| row.holds(here.0, here.1))
        {
            let top = self.top;
            let Some(next) = self
                .visible(height)
                .iter()
                .filter_map(Row::first_line)
                .find(|&line| line > top)
            else {
                return;
            };
            if next <= self.top {
                return;
            }
            self.top = next;
        }
    }

    /// The line `n` lines above `here`, counted in the document's laid-out lines, or the first.
    fn lines_above(&self, mut here: (usize, usize), n: usize) -> (usize, usize) {
        for _ in 0..n {
            here = match here {
                (block, line) if line > 0 => (block, line - 1),
                (0, _) => break,
                (block, _) => {
                    let lines = self
                        .core
                        .layout_block(block - 1, self.measure(block - 1), &Cells)
                        .map_or(1, |layout| layout.lines().len());
                    (block - 1, lines.saturating_sub(1))
                }
            };
        }
        here
    }

    /// One laid-out line, cut into drawable pieces at every boundary of the **formatting**, the
    /// **selection** and the **caret**, none of which line up.
    ///
    /// **Formatting is drawn, not spelled**: bold is bold, not `**bold**`, since markers would be
    /// characters the core never measured and every caret after one would be off.
    fn line_spans(
        &self,
        view: &BlockView,
        line: Range<usize>,
        selection: Option<&(Caret, Caret)>,
        caret: Option<usize>,
        (misspelt, flagged): (&[grind_text::Misspelling], &[grind_text::grammar::Flag]),
    ) -> Vec<Span<'static>> {
        let marks = self.find.spans(view.index);
        let misspelt: Vec<Range<usize>> = misspelt
            .iter()
            .filter(|m| m.block == view.index)
            .map(|m| m.offset..m.offset + m.len)
            .collect();
        // A finding covering nothing (a missing comma) is marked on the character before it.
        let flagged: Vec<(Range<usize>, bool)> = flagged
            .iter()
            .filter(|f| f.block == view.index)
            .map(|f| {
                let range = f.finding.range.clone();
                let quiet = matches!(
                    f.finding.kind,
                    grind_text::grammar::Kind::Typography | grind_text::grammar::Kind::Style
                );
                if range.is_empty() {
                    (range.start.saturating_sub(1)..range.end, quiet)
                } else {
                    (range, quiet)
                }
            })
            .collect();
        let chars: Vec<char> = view.text.chars().collect();
        // The selection, clipped to this block — it may start pages above and end below.
        let within = selection.as_ref().and_then(|(from, to)| {
            (from.block <= view.index && view.index <= to.block).then(|| {
                let start = if from.block == view.index {
                    from.offset
                } else {
                    0
                };
                let end = if to.block == view.index {
                    to.offset
                } else {
                    chars.len()
                };
                start..end
            })
        });

        let mut bounds = vec![line.start, line.end];
        let mut mark = |at: usize| {
            if at > line.start && at < line.end {
                bounds.push(at);
            }
        };
        for run in &view.runs {
            mark(run.start);
            mark(run.start + run.text.chars().count());
        }
        if let Some(range) = &within {
            mark(range.start);
            mark(range.end);
        }
        if let Some(caret) = caret {
            mark(caret);
            mark(caret + 1);
        }
        for span in marks
            .iter()
            .chain(&misspelt)
            .chain(flagged.iter().map(|(range, _)| range))
        {
            mark(span.start);
            mark(span.end);
        }
        bounds.sort_unstable();
        bounds.dedup();

        let heading = matches!(view.kind, BlockKind::Heading { .. })
            || matches!(view.style.as_deref(), Some("Title" | "Subtitle"));
        // A whole block of code is drawn the way a run of it is — the fence set a paragraph
        // style, and what it means is "all of this is code".
        let block_code = markdown::is_preformatted(view.style.as_deref());
        let mut spans = Vec::new();
        let mut drawn_caret = false;
        for &[start, end] in bounds.array_windows() {
            let run = view.runs.iter().find(|run| {
                (run.start..run.start + run.text.chars().count().max(1)).contains(&start)
            });
            let piece: String = chars[start.min(chars.len())..end.min(chars.len())]
                .iter()
                .collect();
            // A line break ends the line; it is not a character to draw. A tab is one, but a
            // terminal draws it as nothing, so it is drawn as the cells `Cells` measured it at.
            let piece = piece
                .trim_end_matches('\n')
                .replace('\t', &" ".repeat(crate::text::TAB));
            let selected = within
                .as_ref()
                .is_some_and(|sel| sel.start <= start && end <= sel.end);
            let under_caret = caret == Some(start);
            drawn_caret |= under_caret;
            let mut style = run.map_or_default(|run| terminal_style(&run.shown));
            if heading {
                style = style.add_modifier(Modifier::BOLD);
            }
            if block_code {
                style = style.add_modifier(Modifier::DIM);
            }
            // A `:find` match **replaces** the run's colours rather than adding to them, or a
            // match over yellow text would be invisible. Drawn only while a search is live.
            if marks
                .iter()
                .any(|span| span.start <= start && end <= span.end)
            {
                style = MATCH;
            }
            if self
                .touched
                .as_ref()
                .is_some_and(|t| t.contains(&view.index))
            {
                style = TOUCHED;
            }
            // A misspelt word is underlined in red. A terminal that cannot colour an underline
            // draws it in the text's ink, like the document's own underline; `]` says which words
            // they are.
            // A grammar finding is underlined in blue, a style one in grey; spelling's red is
            // drawn after, so a misspelt word inside a finding stays red.
            if let Some((_, quiet)) = flagged
                .iter()
                .find(|(span, _)| span.start <= start && end <= span.end)
            {
                style = style
                    .add_modifier(Modifier::UNDERLINED)
                    .underline_color(if *quiet { Color::DarkGray } else { Color::Blue });
            }
            if misspelt
                .iter()
                .any(|span| span.start <= start && end <= span.end)
            {
                style = style
                    .add_modifier(Modifier::UNDERLINED)
                    .underline_color(Color::Red);
            }
            if selected || under_caret {
                style = style.add_modifier(Modifier::REVERSED);
            }
            spans.push(Span::styled(piece, style));
        }
        // At the end of a line, and in an empty one, the caret has no character to sit on.
        if caret.is_some() && !drawn_caret {
            spans.push(Span::styled(
                " ".to_owned(),
                Style::default().add_modifier(Modifier::REVERSED),
            ));
        }
        spans
    }

    /// How tall the help pane is, for the page keys — the whole window, which is what it
    /// takes when it is open.
    fn help_height(&self) -> usize {
        self.help_height.max(1)
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        self.help_height = usize::from(area.height);
        if self.help.is_open() {
            self.help.draw(frame, area, &crate::text::help());
            return;
        }
        if self.licences.is_open() {
            self.licences.draw_titled(
                frame,
                area,
                crate::help::licences(),
                grind_core::said(crate::help::LICENCES_TITLE),
            );
            return;
        }
        if self.report.is_open() {
            self.report.draw_titled(
                frame,
                area,
                self.import_report.as_deref().unwrap_or_default(),
                grind_core::said(crate::help::REPORT_TITLE),
            );
            return;
        }
        if self.properties.is_open() {
            self.properties.draw_titled(
                frame,
                area,
                &self.properties_text,
                grind_core::said(self.properties_title),
            );
            return;
        }
        if self.problems.is_open() {
            let title = self.document_name();
            self.problems.draw(frame, area, &title);
            return;
        }
        if self.outline.is_open() {
            self.outline
                .draw(frame, area, tr!("This document has no headings."));
            return;
        }
        if self.dict.is_open() {
            self.dict
                .draw(frame, area, tr!("This document has no words."));
            return;
        }
        if let Some(projection) = self.source.take() {
            let title = self.document_name();
            self.code.draw(frame, area, &projection, &title);
            self.source = Some(projection);
            return;
        }
        let [title_area, body, status_area] = Rects::vertical([
            Constraint::Length(u16::from(self.focus.is_none())),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .areas(area);

        let width = f32::from(body.width.saturating_sub(GUTTER)).max(1.0);
        self.height = usize::from(body.height).max(1);
        self.clamp_caret();
        self.repaginate();
        // Twice, either side of following the caret: once for the window the view is on, once for
        // where it moved, or a `G` into a table draws one frame at full width.
        self.measures = self.measures_for(width, self.height);
        self.follow_caret(self.height);
        self.measures = self.measures_for(width, self.height);

        let caret_line = self
            .core
            .layout_block(self.caret.block, self.measure(self.caret.block), &Cells)
            .map_or(0, |layout| layout.line_at(self.caret.offset));

        // --- the title bar: which document, and which section of it the caret is in ---
        let name = self.document_name();
        let mut left = vec![chrome::badge("TEXT")];
        left.extend(chrome::document(&name, self.unsaved()));
        let right = match self.section_here() {
            Some(section) => vec![Span::styled(
                format!("{section}  "),
                chrome::title_style().fg(Color::Gray),
            )],
            None => Vec::new(),
        };
        frame.render_widget(
            chrome::bar(title_area.width, chrome::title_style(), left, right),
            title_area,
        );

        self.reconsider_spelling();
        let rows = self.visible(self.height);
        let selection = self.selection();
        // One viewport read for the window: the blocks the rows touch are contiguous, since the
        // document is a sequence.
        let touched: Vec<usize> = rows.iter().flat_map(Row::blocks).collect();
        let views = match (touched.iter().min(), touched.iter().max()) {
            (Some(lo), Some(hi)) => self.core.get_viewport(*lo..hi + 1),
            _ => self.core.get_viewport(0..0),
        };
        // The word still being typed is not underlined: the caret at its end in Insert mode is
        // somebody halfway through it, and every word processor waits.
        let typing = matches!(self.mode, Mode::Insert);
        let misspelt: Vec<grind_text::Misspelling> =
            match (touched.iter().min(), touched.iter().max()) {
                (Some(lo), Some(hi)) => self
                    .core
                    .misspellings(*lo..hi + 1)
                    .into_iter()
                    .filter(|m| !(typing && m.being_typed(self.caret)))
                    .collect(),
                _ => Vec::new(),
            };

        // Grammar findings, but not one ending at the caret while typing.
        let flagged: Vec<grind_text::grammar::Flag> =
            match (touched.iter().min(), touched.iter().max()) {
                (Some(lo), Some(hi)) => self
                    .grammar_flags(*lo..hi + 1)
                    .into_iter()
                    .filter(|f| {
                        !(typing
                            && f.block == self.caret.block
                            && f.finding.range.end == self.caret.offset)
                    })
                    .collect(),
                _ => Vec::new(),
            };

        let mut lines = Vec::with_capacity(self.height);
        for row in &rows {
            lines.push(match row {
                Row::Line {
                    block,
                    line,
                    range,
                    indent,
                } => {
                    let Some(view) = views.get(*block) else {
                        continue;
                    };
                    // Only the first line of a block carries its mark and its bullet, so a
                    // wrapped paragraph reads as one paragraph.
                    let first = *line == 0;
                    let mut spans = vec![Span::styled(
                        if first && self.focus.is_none() {
                            format!(
                                "{:<4}{:<3} ",
                                grind_text::loc::format(*block),
                                describe_block(&view.kind, view.style.as_deref())
                            )
                        } else {
                            " ".repeat(GUTTER as usize)
                        },
                        gutter_style(&view.kind, view.style.as_deref()),
                    )];
                    if *indent > 0 {
                        spans.push(Span::styled(
                            indent_text(view.mark().filter(|_| first), *indent),
                            Style::default().add_modifier(Modifier::DIM),
                        ));
                    }
                    let caret = ((*block, *line) == (self.caret.block, caret_line))
                        .then_some(self.caret.offset);
                    spans.extend(self.line_spans(
                        view,
                        range.clone(),
                        selection.as_ref(),
                        caret,
                        (&misspelt, &flagged),
                    ));
                    // With `:names` on, a block holding a bookmark says so after its text, not
                    // inside it: a mark inside the line would be an offset the caret counts
                    // (`doc/view-modes.md` §3.6).
                    if self.names && first && !view.marks.is_empty() {
                        let marks: Vec<String> = view
                            .marks
                            .iter()
                            .map(|(at, name)| format!("\u{2039}{name}\u{203a}+{at}"))
                            .collect();
                        spans.push(Span::styled(
                            format!("  {}", marks.join(" ")),
                            Style::default().add_modifier(Modifier::DIM),
                        ));
                    }
                    Line::from(spans)
                }
                Row::Cells { pieces, width } => {
                    let mut spans = vec![Span::raw(" ".repeat(GUTTER as usize))];
                    for piece in pieces {
                        spans.push(Span::styled("\u{2502}", RULE));
                        let cell = match piece {
                            Some((block, line, range)) => match views.get(*block) {
                                Some(view) => {
                                    let caret = ((*block, *line) == (self.caret.block, caret_line))
                                        .then_some(self.caret.offset);
                                    self.line_spans(
                                        view,
                                        range.clone(),
                                        selection.as_ref(),
                                        caret,
                                        (&misspelt, &flagged),
                                    )
                                }
                                None => Vec::new(),
                            },
                            None => Vec::new(),
                        };
                        spans.extend(fit(cell, usize::from(*width)));
                    }
                    spans.push(Span::styled("\u{2502}", RULE));
                    Line::from(spans)
                }
                Row::Rule {
                    kind,
                    columns,
                    width,
                    at,
                } => {
                    let (start, join, end) = kind.glyphs();
                    let mut drawn = String::from(start);
                    for column in 0..*columns {
                        drawn.push_str(&"\u{2500}".repeat(usize::from(*width)));
                        drawn.push(if column + 1 == *columns { end } else { join });
                    }
                    Line::from(vec![
                        Span::styled(
                            match kind {
                                RuleKind::Top => {
                                    format!("{:<4}{:<3} ", grind_text::loc::format(*at), "tbl")
                                }
                                _ => " ".repeat(GUTTER as usize),
                            },
                            gutter_style(&BlockKind::Paragraph, None),
                        ),
                        Span::styled(drawn, RULE),
                    ])
                }
                Row::Page { number } => {
                    let label = tr!("── page {number} ", number = number);
                    let rest = usize::from(body.width)
                        .saturating_sub(usize::from(GUTTER) + label.chars().count());
                    Line::from(vec![
                        Span::raw(" ".repeat(usize::from(GUTTER))),
                        Span::styled(label + &"\u{2500}".repeat(rest), RULE),
                    ])
                }
            });
        }
        frame.render_widget(Paragraph::new(lines), body);

        let where_ = grind_text::loc::format_offset(self.caret.block, self.caret.offset);
        let mode = match &self.mode {
            Mode::Normal => chrome::Mode::Normal,
            Mode::Visual => chrome::Mode::Visual,
            Mode::Insert => chrome::Mode::Insert,
            Mode::Command { .. } => chrome::Mode::Command,
        };
        let says = match &self.mode {
            Mode::Command { buf } => format!(":{buf}"),
            Mode::Insert => {
                tr!("**bold** *italic* __under__ ~~struck~~  `code`  # heading  - list").to_owned()
            }
            Mode::Visual => {
                tr!("* bold  / italic  _ under  ~ struck  - plain  y yank  d delete").to_owned()
            }
            _ if !self.status.is_empty() => self.status.clone(),
            Mode::Normal => {
                tr!("hjkl move  i/a/o insert  v select  x erase  X delete  J join  u undo  :help")
                    .to_owned()
            }
        };
        // The caret's own address at the far end, and how many words the document has or the
        // selection covers — the numbers a writer glances at, in the place they stay put.
        let at = if let Some((from, to)) = self.selection() {
            match self.core.counts_between(from, to) {
                grind_text::Counts {
                    words: 0,
                    characters,
                    ..
                } => tr_n!(
                    "{count} character selected · {address}",
                    "{count} characters selected · {address}",
                    characters,
                    address = where_
                ),
                grind_text::Counts { words, .. } => tr_n!(
                    "{count} word selected · {address}",
                    "{count} words selected · {address}",
                    words,
                    address = where_
                ),
            }
        } else {
            tr_n!(
                "{count} word · {address}",
                "{count} words · {address}",
                self.core.counts().words,
                address = where_
            )
        };
        let at = match self.page_here() {
            Some((page, count)) => tr!(
                "page {page} of {count} · {rest}",
                page = page,
                count = count,
                rest = at
            ),
            None => at,
        };
        frame.render_widget(
            Paragraph::new(chrome::bar(
                status_area.width,
                chrome::status_style(),
                vec![
                    mode.chip(),
                    Span::styled(format!(" {says}"), chrome::status_style()),
                ],
                vec![
                    // First to give way when the bar is short.
                    Span::styled(
                        format!("{} \u{00b7} ", chrome::spelling(self.spelling)),
                        chrome::muted(),
                    ),
                    Span::styled(format!("{at} "), chrome::muted()),
                ],
            ))
            .style(chrome::status_style()),
            status_area,
        );
        if let Mode::Command { buf } = &self.mode {
            frame.set_cursor_position(chrome::command_cursor(status_area, mode, buf));
        }
    }

    /// What a title calls the document: its file's **name**, not the whole path, which pushed a
    /// pane's own word off its border.
    fn document_name(&self) -> String {
        if self.core.is_read_only() {
            return tr!("User Guide (read-only)").to_owned();
        }
        let imported = self.imported.as_deref().map(Path::new);
        chrome::file_name(self.path.as_deref().or(imported))
    }

    /// Which section the caret is in — the last heading at or before it, as `\u{a7}2.1 Costs` —
    /// for the title bar's right end. One outline walk per frame.
    fn section_here(&self) -> Option<String> {
        let heading = self
            .core
            .outline()
            .into_iter()
            .rfind(|heading| heading.index <= self.caret.block)?;
        Some(format!("{} {}", heading.address(), heading.text))
    }
}

/// A table's rules, and a `:find` match — the two grounds this pane paints that are not the
/// document's. A rule is quiet: it is the table's shape, not its content.
const RULE: Style = Style::new().fg(Color::DarkGray);
const MATCH: Style = Style::new().bg(Color::LightYellow).fg(Color::Black);
const TOUCHED: Style = Style::new().bg(Color::LightCyan).fg(Color::Black);

/// The indent a block's line starts with, with a list item's mark — its number or its style's
/// bullet (`BlockView::mark`) — and a space at the end of the first one.
fn indent_text(mark: Option<&str>, indent: u16) -> String {
    match mark {
        Some(mark) => {
            // Drawn, not inserted: a marker in the text would be a character the core never
            // measured (`doc/tui-shell.md`, decision 2). A label wider than the indent takes the
            // cells it needs.
            let mark = format!("{mark} ");
            format!(
                "{}{mark}",
                " ".repeat(usize::from(indent).saturating_sub(mark.chars().count()))
            )
        }
        None => " ".repeat(usize::from(indent)),
    }
}

/// The gutter's colour — the shell's own space, so the one place a structural colour is allowed. A
/// run's `fo:color` is drawn as itself in the text, where a shell colour would be
/// indistinguishable from the document's; the gutter holds only an address and three letters this
/// shell wrote.
fn gutter_style(kind: &BlockKind, style: Option<&str>) -> Style {
    let color = match kind {
        _ if markdown::is_preformatted(style) => Color::Magenta,
        BlockKind::Heading { .. } => Color::Cyan,
        BlockKind::ListItem { .. } => Color::Green,
        BlockKind::Paragraph => Color::DarkGray,
    };
    Style::default().fg(color)
}

/// Cut or pad a row of spans to exactly `width` cells, so the rule after a table cell lands in the
/// same column on every line — even when the caret past a full line makes the cell one wider.
fn fit(spans: Vec<Span<'static>>, width: usize) -> Vec<Span<'static>> {
    use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
    let mut out = Vec::with_capacity(spans.len() + 1);
    let mut used = 0usize;
    for span in spans {
        let span_width = span.width();
        if used + span_width <= width {
            used += span_width;
            out.push(span);
            continue;
        }
        let room = width - used;
        let style = span.style;
        let mut kept = String::new();
        for c in span.content.chars() {
            // Whole characters only: a wide one half-landing in the last cell would put the rule
            // after it a column out.
            if kept.width() + c.width().unwrap_or(0) > room {
                break;
            }
            kept.push(c);
        }
        used += kept.width();
        if !kept.is_empty() {
            out.push(Span::styled(kept, style));
        }
        break;
    }
    if used < width {
        out.push(Span::raw(" ".repeat(width - used)));
    }
    out
}

/// How many characters a selection covers, for the status line. Across blocks it counts the
/// boundaries as one character each, which is what erasing the same span would take out.
fn span_len(from: Caret, to: Caret) -> usize {
    if from.block == to.block {
        to.offset.saturating_sub(from.offset)
    } else {
        to.block - from.block + to.offset
    }
}

/// A run's own formatting as terminal attributes: four of `CharStyle`'s eight. Family and size
/// mean nothing at one font and size; a colour becomes the nearest of the sixteen by hue.
fn terminal_style(props: &CharStyle) -> Style {
    let on = |value: &Option<String>, off: &str| value.as_deref().is_some_and(|v| v != off);
    let mut style = Style::default();
    if on(&props.font_weight, "normal") {
        style = style.add_modifier(Modifier::BOLD);
    }
    if on(&props.font_style, "normal") {
        style = style.add_modifier(Modifier::ITALIC);
    }
    if on(&props.underline, "none") {
        style = style.add_modifier(Modifier::UNDERLINED);
    }
    if on(&props.line_through, "none") {
        style = style.add_modifier(Modifier::CROSSED_OUT);
    }
    // A terminal has one font, so a monospace run is **dimmed** — and SGR 2 is optional, so on
    // some terminals a `` `code` `` run does not show. Every alternative is worse:
    //
    // * a colour or background would be indistinguishable from the run's own `fo:color`, and
    //   overwrite it;
    // * bold, italic, underline and strikethrough are each already a property of the run;
    // * reverse video is the selection and the caret;
    // * a `` ` `` marker in the line is a character the core never measured (`doc/tui-shell.md`,
    //   decision 2).
    //
    // A code *block* does not depend on SGR 2: its gutter says `pre` (`describe_block`).
    if props.font_family.is_some() {
        style = style.add_modifier(Modifier::DIM);
    }
    // A run's colour and highlight as `crate::ink` reads them — ones that hold on a light
    // terminal and a dark one, and ODF's automatic ink on a highlight with no colour of its own.
    let (ink, fill) = crate::ink::colours(props.color.as_deref(), props.background.as_deref());
    if let Some(color) = ink {
        style = style.fg(color);
    }
    if let Some(color) = fill {
        style = style.bg(color);
    }
    style
}

/// What the gutter calls a block: its kind, or the one named paragraph style with a spelling here.
/// **The gutter is where a code block shows**: a fence sets a paragraph style and changes no
/// character, and a marker in the line would be a character the core never measured; three plain
/// letters in the gutter draw on every terminal. `Title` and `Subtitle` are drawn bold and get no
/// spelling of their own.
fn describe_block(kind: &BlockKind, style: Option<&str>) -> String {
    if markdown::is_preformatted(style) {
        return "pre".to_owned();
    }
    match kind {
        BlockKind::Paragraph => "p".to_owned(),
        BlockKind::Heading { level } => format!("h{level}"),
        BlockKind::ListItem {
            depth,
            numbered: false,
        } => format!("li{depth}"),
        BlockKind::ListItem { depth, .. } => format!("ol{depth}"),
    }
}

/// A command argument, or `None` when there is nothing in it.
fn non_empty(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use std::assert_matches;

    fn press(app: &mut App, code: KeyCode) {
        app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn type_str(app: &mut App, s: &str) {
        for c in s.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    /// A shell over a document of `paragraphs`, with a window already measured — `draw` sets
    /// the width, and a test that never draws would wrap at the default.
    fn app(paragraphs: &[&str]) -> App {
        let core = Arc::new(CoreApp::new());
        // The first paragraph is typed into the one a new document already has: a new
        // `grind_text` document is one empty paragraph rather than zero blocks, so that a caret
        // has somewhere to be (`Document::default`).
        for (i, text) in paragraphs.iter().enumerate() {
            match i {
                0 => core.set_text(0, text).expect("sets"),
                _ => core.insert(i, BlockKind::Paragraph, text).expect("inserts"),
            }
        }
        App::new(core, Arc::new(RedrawFlag::default()), None)
    }

    /// `:source` shows the projection, opens on the caret's block, and moving in it puts the caret
    /// in the block that line projects.
    #[test]
    fn the_code_view_shows_the_source_and_moving_in_it_moves_the_caret() {
        let mut app = app(&["first", "second", "third"]);
        app.caret = Caret {
            block: 2,
            offset: 0,
        };
        let before = render(&mut app, 46, 10);

        app.run_command("source");
        let shown = render(&mut app, 46, 10).join("\n");
        assert!(shown.contains("— source"), "{shown}");
        assert!(shown.contains("p \"third\""), "the projection: {shown}");
        assert!(
            shown.contains("p3"),
            "opened on the caret's own block, named the way every block is: {shown}"
        );

        press(&mut app, KeyCode::Char('k'));
        assert!(
            render(&mut app, 46, 10).join("\n").contains("p2"),
            "the pane says which block this line is"
        );
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.caret.block, 1, "and the caret went there");
        assert_eq!(
            render(&mut app, 46, 10)[0],
            before[0],
            "closing puts the document back"
        );
    }

    /// A lossy import warns on the status line and `:report` shows the whole report; any key
    /// closes it.
    #[test]
    fn a_lossy_import_warns_and_report_shows_it_all() {
        let mut app = app(&["body"]).noticed(Some(grind_open::Imported {
            kind: grind_core::DocumentKind::Text,
            name: "/tmp/letter.fodt".into(),
            odf: Vec::new(),
            warning: Some("Not everything in letter.docx came across: equation ×1.".into()),
            report: "letter.docx, imported from Word\n\nNot carried:\n  equation ×1\n".into(),
        }));
        assert!(
            app.status.ends_with(":report lists it all"),
            "{}",
            app.status
        );
        app.run_command("report");
        let shown = render(&mut app, 70, 12).join("\n");
        assert!(shown.contains("import report"), "{shown}");
        assert!(shown.contains("equation ×1"), "{shown}");
        press(&mut app, KeyCode::Esc);
        assert!(render(&mut app, 70, 12).join("\n").contains("body"));
    }

    /// `:properties` shows what the document says about itself, or that it says nothing.
    #[test]
    fn properties_show_the_documents_metadata() {
        let mut app = app(&["body"]);
        app.run_command("properties");
        let shown = render(&mut app, 100, 12).join("\n");
        assert!(shown.contains("document properties"), "{shown}");
        assert!(shown.contains("states no title"), "{shown}");
        press(&mut app, KeyCode::Esc);
        assert!(render(&mut app, 100, 12).join("\n").contains("body"));
    }

    /// `:meta <field> <text>` sets one property, as one undo step; no text removes it.
    #[test]
    fn meta_sets_one_property() {
        let mut app = app(&["body"]);
        app.run_command("meta title Quarterly report");
        assert_eq!(app.core.meta().title.as_deref(), Some("Quarterly report"));
        app.run_command("meta Keywords money, plan");
        assert_eq!(app.core.meta().keywords, ["money", "plan"]);
        app.run_command("meta title");
        assert_eq!(app.core.meta().title, None);
        app.run_command("meta colour blue");
        assert!(app.status.contains("not a property"), "{}", app.status);
        assert!(app.core.undo());
        assert_eq!(app.core.meta().title.as_deref(), Some("Quarterly report"));
    }

    /// `:report` on a document that was not imported says so.
    #[test]
    fn report_without_an_import_says_so() {
        let mut app = app(&["body"]);
        app.run_command("report");
        assert_eq!(app.status, crate::help::NOT_IMPORTED);
    }

    /// `:licences` is the third-party list every window's About shows, scrolled like `:help`.
    #[test]
    fn licences_shows_the_third_party_list_and_any_key_closes_it() {
        let mut app = app(&["body"]);
        app.run_command("licences");
        let shown = render(&mut app, 70, 12).join("\n");
        assert!(shown.contains("third-party licences"), "{shown}");
        assert!(shown.contains("GNU Affero"), "{shown}");
        press(&mut app, KeyCode::Char('j'));
        assert!(
            render(&mut app, 70, 12)
                .join("\n")
                .contains("third-party licences")
        );
        press(&mut app, KeyCode::Esc);
        assert!(render(&mut app, 70, 12).join("\n").contains("body"));
    }

    fn render(app: &mut App, width: u16, height: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..height)
            .map(|r| {
                (0..width)
                    .map(|c| buffer[(c, r)].symbol().to_owned())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect()
    }

    fn text(app: &App) -> String {
        app.core
            .get_viewport(0..app.core.block_count())
            .iter()
            .map(|b| b.text.clone())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// `doc/view-modes.md` §3.6 in this shell. A bookmark contributes no characters, so
    /// without the mode there is nothing on screen to say it exists — and with it on, the
    /// text is untouched, because the mark goes after the line rather than into it.
    #[test]
    fn a_bookmark_is_invisible_until_the_name_mode_says_where_it_is() {
        let mut app = app(&["Introduction"]);
        app.core.set_bookmark("intro", Some(0)).unwrap();
        // Row 0 is the title bar, so the document starts at 1.
        let plain = render(&mut app, 40, 6);
        assert!(!plain[1].contains("intro"), "{:?}", plain[1]);

        app.run_command("names");
        let shown = render(&mut app, 40, 6);
        assert!(shown[1].contains("intro"), "{:?}", shown[1]);
        assert!(shown[1].contains("Introduction"), "the text yielded");
        assert_eq!(text(&app), "Introduction", "a reading changed the document");

        app.run_command("names");
        assert_eq!(render(&mut app, 40, 6)[1], plain[1]);
    }

    /// A table is drawn as a grid with box rules, and every cell is laid out at its own measure,
    /// so the caret lands where the ink is.
    #[test]
    fn a_table_is_drawn_as_a_grid_and_its_cells_are_measured_narrower() {
        let mut app = app(&["before", "after"]);
        app.core.insert_table(1, 2, 3, None).expect("a table");
        for (index, text) in [(1, "Region"), (2, "Q1"), (3, "Q2"), (4, "North")] {
            app.core.set_text(index, text).expect("fills a cell");
        }
        let lines = render(&mut app, 76, 14);
        let shown = lines.join("\n");
        assert!(
            shown.contains('\u{250c}') && shown.contains('\u{252c}'),
            "a top rule: {shown}"
        );
        assert!(
            shown.contains('\u{251c}'),
            "a rule between the rows: {shown}"
        );
        assert!(shown.contains('\u{2514}'), "a rule under it: {shown}");
        // Three columns side by side on one line, which is the whole point.
        let row = lines
            .iter()
            .find(|line| line.contains("Region"))
            .expect("the header row");
        assert!(row.contains("Q1") && row.contains("Q2"), "{row:?}");
        assert!(
            row.matches('\u{2502}').count() == 4,
            "a rule either side of each: {row:?}"
        );
        // The table's own address is in the gutter, and the blocks after it are back to normal.
        assert!(shown.contains("p2  tbl"), "{shown}");
        assert!(
            lines.iter().any(|line| line.starts_with("p8  p   after")),
            "{lines:?}"
        );

        // A cell's blocks are measured at the cell's width, not the window's: this one wraps.
        let measure = app.measure(1);
        assert!(
            measure < 30.0,
            "a cell is far narrower than the window: {measure}"
        );
        assert_eq!(app.measure(0), 68.0, "and a block outside it is not");
    }

    /// Every caret motion already worked inside a cell before the grid was drawn — this is the
    /// half that was missing, and it must keep working with the narrower measure.
    #[test]
    fn the_caret_moves_inside_a_table_cell_by_its_own_lines() {
        let mut app = app(&["before"]);
        app.core.insert_table(1, 1, 2, None).expect("a table");
        app.core
            .set_text(1, "the cat sat on the mat and then it slept again")
            .expect("a long cell");
        render(&mut app, 60, 12);
        let lines = app
            .core
            .layout_block(1, app.measure(1), &Cells)
            .expect("laid out")
            .lines()
            .len();
        assert!(lines > 1, "the cell has to wrap or this proves nothing");

        app.caret = Caret {
            block: 1,
            offset: 0,
        };
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.caret.block, 1, "still in the same cell");
        assert!(app.caret.offset > 0, "and further down it");
        // And typing lands in the cell, not beside it.
        press(&mut app, KeyCode::Char('i'));
        type_str(&mut app, "X");
        assert!(app.core.input_text(1).unwrap().contains('X'));
    }

    /// `:table` makes a table, and `u` takes it back.
    #[test]
    fn the_command_line_sets_a_columns_width() {
        let mut app = app(&["one"]);
        app.run_command("column-width 1 3cm");
        assert!(app.status.contains("not in a table"), "{}", app.status);
        app.run_command("table 1 2");
        app.run_command("column-width 1 3cm");
        assert_eq!(app.status, "3.00cm  14.00cm");
        app.run_command("column-width 3");
        assert!(app.status.starts_with("usage"), "{}", app.status);
        app.run_command("column-width 3 3cm");
        assert!(app.status.contains("only 2 columns"), "{}", app.status);
        app.run_command("equal-columns");
        app.run_command("column-width");
        assert_eq!(app.status, "8.50cm  8.50cm");
    }

    #[test]
    fn the_command_line_merges_the_selected_cells() {
        let mut app = app(&["one"]);
        app.run_command("table 2 2");
        app.run_command("merge");
        assert!(app.status.contains("select the cells"), "{}", app.status);
        press(&mut app, KeyCode::Char('v'));
        app.caret = Caret {
            block: 3,
            offset: 0,
        };
        app.run_command("merge");
        assert!(app.status.starts_with("merged"), "{}", app.status);
        assert_eq!((app.core.block_count(), app.caret.block), (2, 0));
        assert!(matches!(app.mode, Mode::Normal));
        app.run_command("unmerge");
        assert!(app.status.starts_with("unmerged"), "{}", app.status);
        assert_eq!(app.core.block_count(), 5);
        app.run_command("unmerge");
        assert!(app.status.contains("not merged"), "{}", app.status);
    }

    #[test]
    fn the_command_line_gives_a_table_rows_and_columns_and_takes_them() {
        let mut app = app(&["one"]);
        app.run_command("insert-rows");
        assert!(app.status.contains("not in a table"), "{}", app.status);
        app.run_command("table 2 2");
        let size = |app: &App| {
            let table = app.core.table(app.caret.block).unwrap();
            (table.rows, table.columns, app.caret.block)
        };
        app.run_command("insert-rows-below");
        assert_eq!(size(&app), (3, 2, 2));
        app.run_command("insert-rows");
        app.run_command("insert-cols-right");
        assert_eq!(size(&app), (4, 3, 4));
        app.run_command("insert-cols");
        app.run_command("delete-rows");
        assert_eq!(size(&app), (3, 4, 5));
        app.run_command("delete-cols");
        assert_eq!(size(&app), (3, 3, 4));
        assert!(app.status.starts_with("deleted"), "{}", app.status);
    }

    #[test]
    fn the_command_line_inserts_a_table_and_u_takes_it_back() {
        let mut app = app(&["only"]);
        app.run_command("table 2 3");
        assert_eq!(app.core.block_count(), 7, "{}", app.status);
        assert!(app.core.table(0).is_some(), "the caret's block is in it");
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(app.core.block_count(), 1, "one action, one undo");

        app.run_command("table 0 3");
        assert!(app.status.starts_with("usage:"), "{}", app.status);
    }

    /// `:md-out` writes CommonMark and `:md-in` reads it back before the caret's block.
    #[test]
    fn markdown_goes_out_and_comes_back_in() {
        let dir = std::env::temp_dir().join(format!("grind-tui-md-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("out.md");
        let path = file.display().to_string();
        let mut app = app(&["one", "two"]);
        app.run_command(&format!("md-out {path}"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one\n\ntwo\n");
        app.run_command(&format!("md-in {path}"));
        assert_eq!(app.core.block_count(), 4, "{}", app.status);
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(app.core.block_count(), 2, "one import, one undo");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// `:pdf <file>` writes the document as a PDF and says what the export did, the way every
    /// other client shows `grind_print::Report::summary` (`doc/pdf-export.md`).
    #[test]
    fn pdf_writes_the_document_on_paper() {
        let dir = std::env::temp_dir().join(format!("grind-tui-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("out.pdf");
        let mut app = app(&["one", "two"]);
        app.run_command(&format!("pdf {}", file.display()));
        assert!(app.status.starts_with("1 page, A4."), "{}", app.status);
        assert!(std::fs::read(&file).unwrap().starts_with(b"%PDF-"));
        app.run_command("pdf");
        assert!(app.status.starts_with("usage:"), "{}", app.status);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// `:pdf --without-properties` leaves the title out too, even the file's name the PDF would
    /// otherwise carry as one.
    #[test]
    fn pdf_without_properties_carries_no_title() {
        let dir = std::env::temp_dir().join(format!("grind-tui-bare-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = app(&["one"]);
        let named = dir.join("quarterly.pdf");
        app.run_command(&format!("pdf {}", named.display()));
        let bare = dir.join("quarterly-bare.pdf");
        app.run_command(&format!("pdf --without-properties {}", bare.display()));
        assert!(app.status.starts_with("1 page"), "{}", app.status);
        let has_title = |pdf: &std::path::Path| {
            let bytes = std::fs::read(pdf).unwrap();
            bytes.windows(9).any(|w| w == b"quarterly")
        };
        assert!(has_title(&named));
        assert!(!has_title(&bare));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// `:pages` lists where each page begins, in the pane the outline uses, so Enter on a row is
    /// a jump to the top of that page.
    #[test]
    fn pages_lists_each_page_as_a_jump() {
        let long = "The quick brown fox jumps over the lazy dog. ".repeat(60);
        let mut app = app(&[&long, &long, &long, &long]);
        app.run_command("pages");
        let rows = app.outline.rows();
        assert!(rows.len() >= 2, "{} rows", rows.len());
        assert_eq!(rows[0].address, "p1+0");
        assert_eq!(rows[0].label, "Page 1");
        assert!(rows[1].address.starts_with('p') && rows[1].address.contains('+'));
    }

    /// `:page-setup` sets the paper, how it lies and the margins, and bare says them.
    #[test]
    fn page_setup_sets_the_page_and_says_it() {
        let mut app = app(&["one"]);
        app.run_command("page-setup a5 landscape 15mm");
        let page = app.core.page().expect("a page now");
        assert_eq!((page.width, page.height, page.top), (210.0, 148.0, 15.0));
        assert!(app.status.starts_with("A5 landscape"), "{}", app.status);
        app.run_command("page-setup");
        assert!(
            app.status.contains("margins 15 15 15 15 mm"),
            "{}",
            app.status
        );
        app.run_command("page-setup a5 80mm");
        assert!(app.status.contains("no room"), "{}", app.status);
        app.run_command("page-setup b5");
        assert!(app.status.starts_with("b5:"), "{}", app.status);
    }

    /// A paged pane rules where each printed page begins, says which page the caret is on, and
    /// `:page n` goes to one with its rule at the top.
    #[test]
    fn pages_are_ruled_into_the_column_and_page_n_goes_to_one() {
        let long = "The quick brown fox jumps over the lazy dog. ".repeat(60);
        let mut app = app(&[&long, &long, &long, &long]).paged_in(true);
        let first = render(&mut app, 140, 12);
        assert!(first.last().unwrap().contains("page 1 of "), "{first:?}");
        app.run_command("page 2");
        let second = render(&mut app, 140, 12);
        assert!(second[1].contains("\u{2500} page 2 \u{2500}"), "{second:?}");
        assert!(second.last().unwrap().contains("page 2 of "), "{second:?}");
        app.run_command("page 99");
        assert!(app.status.starts_with("no page 99"), "{}", app.status);
        // Typing moves the text, and the pages are set again.
        let before = app.pages.clone();
        app.core
            .insert(0, BlockKind::Paragraph, "A short one.")
            .expect("a paragraph");
        render(&mut app, 140, 12);
        assert_ne!(app.pages, before);
    }

    /// A list item is indented and wears a bullet, and the bullet is **drawn** rather than typed
    /// — the text is untouched, so no caret after it moves.
    #[test]
    fn a_list_item_is_indented_and_wears_a_drawn_bullet() {
        let mut app = app(&["shallow", "deeper"]);
        app.core
            .set_kind(0, BlockKind::bullet(1))
            .expect("a list item");
        app.core
            .set_kind(1, BlockKind::bullet(2))
            .expect("a nested one");
        let lines = render(&mut app, 40, 8);
        assert!(lines[1].contains("\u{2022} shallow"), "{lines:?}");
        assert!(
            lines[2].ends_with("  \u{25e6} deeper"),
            "one level further in, with its own bullet: {:?}",
            lines[2]
        );
        assert_eq!(text(&app), "shallow\ndeeper", "nothing was inserted");
        // And the measure shrank by the indent, which is what puts the wrap in the right place.
        assert_eq!(app.measure(0), 30.0);
        assert_eq!(app.measure(1), 28.0);
    }

    /// `:find` marks every match and `n`/`N` walk them — vi's own two keys, and the same pair
    /// the spreadsheet half binds.
    #[test]
    fn find_marks_every_match_and_n_steps_through_them() {
        let mut app = app(&["one two", "two three", "and two more"]);
        render(&mut app, 40, 8);
        app.run_command("find two");
        assert_eq!(app.find.hits.len(), 3, "{}", app.status);
        assert_eq!(app.caret.block, 0);

        press(&mut app, KeyCode::Char('n'));
        assert_eq!(app.caret.block, 1);
        press(&mut app, KeyCode::Char('n'));
        assert_eq!(app.caret.block, 2);
        press(&mut app, KeyCode::Char('n'));
        assert_eq!(app.caret.block, 0, "and it wraps");
        press(&mut app, KeyCode::Char('N'));
        assert_eq!(app.caret.block, 2, "backwards too");

        // The matches are marked where they are, not just counted.
        let mut terminal = Terminal::new(TestBackend::new(40, 8)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let marked = buffer[(GUTTER + 4, 1)].style();
        assert_eq!(
            marked.bg,
            Some(Color::LightYellow),
            "the `two` in `one two`: {marked:?}"
        );
        let plain = buffer[(GUTTER, 1)].style();
        assert_ne!(plain.bg, Some(Color::LightYellow), "and only the match");

        press(&mut app, KeyCode::Esc);
        assert!(!app.find.is_on(), "Esc puts the search away");
    }

    /// An undo marks the paragraph it brought back until the next key.
    #[test]
    fn an_undo_marks_what_it_changed_until_the_next_key() {
        let mut app = app(&["one", "two", "three"]);
        app.core.set_text(1, "TWO").unwrap();
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(app.status, "undid Typing");
        let mut terminal = Terminal::new(TestBackend::new(40, 8)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let marked = terminal.backend().buffer()[(GUTTER + 1, 2)].style();
        assert_eq!(marked.bg, Some(Color::LightCyan), "{marked:?}");
        let other = terminal.backend().buffer()[(GUTTER + 1, 3)].style();
        assert_ne!(other.bg, Some(Color::LightCyan), "{other:?}");

        press(&mut app, KeyCode::Char('j'));
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let plain = terminal.backend().buffer()[(GUTTER + 1, 2)].style();
        assert_ne!(plain.bg, Some(Color::LightCyan), "{plain:?}");
    }

    /// `:mark` — the verb that makes a bookmark, which is what turns `#intro` into an address
    /// that survives an edit above it.
    #[test]
    fn the_command_line_anchors_and_drops_a_bookmark() {
        let mut app = app(&["Introduction", "body"]);
        app.run_command("mark intro");
        assert_eq!(app.core.bookmarks(), vec![("intro".to_owned(), 0)]);
        // It turned the overlay on, so the reader can see what they just made.
        assert!(render(&mut app, 40, 8)[1].contains("intro"));

        // And it is an address like any other, straight away.
        app.run_command("#intro");
        assert_eq!(app.caret.block, 0);

        app.run_command("mark!");
        assert!(app.core.bookmarks().is_empty(), "{}", app.status);
    }

    /// `:link` — links the selection, retargets the link the caret is on, says where it goes,
    /// and `:link!` takes it away.
    #[test]
    fn the_command_line_links_and_unlinks() {
        let mut app = app(&["read the spec"]);
        app.anchor = Some(Caret {
            block: 0,
            offset: 9,
        });
        app.caret = Caret {
            block: 0,
            offset: 13,
        };
        app.run_command("link https://x.org");
        assert_eq!(
            app.core
                .link(
                    Caret {
                        block: 0,
                        offset: 9
                    },
                    Caret {
                        block: 0,
                        offset: 13
                    }
                )
                .unwrap()
                .as_deref(),
            Some("https://x.org"),
            "{}",
            app.status
        );
        app.caret = Caret {
            block: 0,
            offset: 11,
        };
        app.run_command("link");
        assert!(app.status.contains("https://x.org"), "{}", app.status);
        app.run_command("link!");
        assert_eq!(
            app.core
                .link_at(Caret {
                    block: 0,
                    offset: 11
                })
                .unwrap(),
            None
        );
    }

    /// `:alt` — a picture's alternative text from the command line: set, edited in place,
    /// given a long description, and taken away.
    #[test]
    fn the_command_line_gives_a_picture_alt_text() {
        let mut app = app(&["words"]);
        app.run_command("alt A heron");
        assert_eq!(app.status, "no picture beside the caret");
        let at = grind_text::picture::insert_below(&app.core, 0, "image/png", b"\x89PNG".to_vec())
            .unwrap();
        app.caret = Caret {
            block: at,
            offset: 1,
        };
        let said = |app: &App| app.picture_here().map(|(_, i)| (i.title, i.description));

        app.run_command("alt Image of a heron");
        assert!(app.status.contains("screen reader"), "{}", app.status);
        app.run_command("alt A grey heron");
        app.run_command("desc Standing on one leg.");
        assert_eq!(
            said(&app),
            Some((
                Some("A grey heron".into()),
                Some("Standing on one leg.".into())
            ))
        );
        // Bare, it is the command line again with the text in it, ready to edit.
        app.run_command("alt");
        assert_matches!(&app.mode, Mode::Command { buf } if buf == "alt A grey heron");
        app.mode = Mode::Normal;
        app.run_command("alt!");
        assert_eq!(said(&app), Some((None, None)));
    }

    /// `:footnote`, `:endnote` and `:note` — a note cited at the caret, and its text edited in
    /// place on the command line.
    #[test]
    fn the_command_line_inserts_and_edits_a_note() {
        let mut app = app(&["words"]);
        app.run_command("note x");
        assert_eq!(app.status, "no footnote or endnote is cited at the caret");
        app.caret = Caret {
            block: 0,
            offset: 5,
        };
        app.run_command("footnote A source.");
        assert!(app.status.starts_with("note inserted"), "{}", app.status);
        app.run_command("note");
        assert_matches!(&app.mode, Mode::Command { buf } if buf == "note A source.");
        app.mode = Mode::Normal;
        app.run_command("note Another source.");
        assert_eq!(
            app.core.note_near(app.caret),
            Some((app.caret, "Another source.".into()))
        );
        app.run_command("endnote Later.");
        assert_eq!(app.core.notes().len(), 2);
    }

    /// `:move` — a block put somewhere else, in one action and so one press of `u`.
    #[test]
    fn the_command_line_moves_a_block() {
        let mut app = app(&["first", "second", "third"]);
        app.caret = Caret {
            block: 2,
            offset: 0,
        };
        app.run_command("move p1");
        assert_eq!(text(&app), "third\nfirst\nsecond", "{}", app.status);
        assert_eq!(app.caret.block, 0, "the caret followed it");
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(text(&app), "first\nsecond\nthird");
    }

    /// `:font` and `:size` write the family and the size over the selection.
    #[test]
    fn font_and_size_are_written_over_the_selection() {
        let mut app = app(&["hello world"]);
        press(&mut app, KeyCode::Char('v'));
        for _ in 0..4 {
            press(&mut app, KeyCode::Char('l'));
        }
        app.run_command("font Georgia");
        let style = app
            .core
            .char_style(
                Caret {
                    block: 0,
                    offset: 0,
                },
                Caret {
                    block: 0,
                    offset: 4,
                },
            )
            .unwrap();
        assert_eq!(
            style.font_family.as_deref(),
            Some("Georgia"),
            "{}",
            app.status
        );
        press(&mut app, KeyCode::Char('0'));
        press(&mut app, KeyCode::Char('v'));
        for _ in 0..4 {
            press(&mut app, KeyCode::Char('l'));
        }
        app.run_command("size 14pt");
        let style = app
            .core
            .char_style(
                Caret {
                    block: 0,
                    offset: 0,
                },
                Caret {
                    block: 0,
                    offset: 4,
                },
            )
            .unwrap();
        assert_eq!(style.font_size.as_deref(), Some("14pt"));
    }

    /// `:image` puts a picture below the caret's paragraph and refuses what is not one.
    #[test]
    fn an_image_goes_in_below_and_a_non_picture_is_refused() {
        let dir = std::env::temp_dir().join("grind-tui-image-test");
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("p.png");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\n....").unwrap();
        let text = dir.join("t.txt");
        std::fs::write(&text, b"hello").unwrap();
        let mut app = app(&["one"]);
        app.run_command(&format!("image {}", text.display()));
        assert!(app.status.contains("not a picture"), "{}", app.status);
        assert_eq!(app.core.block_count(), 1);
        app.run_command(&format!("image {}", png.display()));
        assert_eq!(app.core.block_count(), 2, "{}", app.status);
        assert_eq!(app.caret.block, 1);
    }

    /// `:image!` puts a file's picture in place of the one beside the caret, and wants one there.
    #[test]
    fn image_bang_replaces_the_picture_beside_the_caret() {
        let dir = std::env::temp_dir().join("grind-tui-replace-image-test");
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("p.png");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\n-new-").unwrap();
        let mut app = app(&["one"]);
        app.run_command(&format!("image! {}", png.display()));
        assert_eq!(app.status, "no picture beside the caret");
        let at = grind_text::picture::insert_below(&app.core, 0, "image/png", b"\x89PNG".to_vec())
            .unwrap();
        app.caret = Caret {
            block: at,
            offset: 0,
        };
        app.run_command(&format!("image! {}", png.display()));
        assert!(app.status.starts_with("picture replaced"), "{}", app.status);
        let (_, image) = app.picture_here().unwrap();
        assert_eq!(image.data, b"\x89PNG\r\n\x1a\n-new-");
    }

    /// `:outline` opens a pane rather than printing into the status bar, and every row is a jump.
    #[test]
    fn the_outline_is_a_pane_and_every_row_is_a_jump() {
        let mut app = app(&["One", "under it", "Two"]);
        app.core
            .set_kind(0, BlockKind::Heading { level: 1 })
            .unwrap();
        app.core
            .set_kind(2, BlockKind::Heading { level: 1 })
            .unwrap();
        app.run_command("outline");
        assert!(app.outline.is_open());
        let shown = render(&mut app, 44, 8).join("\n");
        assert!(shown.contains("Outline"), "{shown}");
        assert!(shown.contains("One") && shown.contains("Two"), "{shown}");

        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Enter);
        assert!(!app.outline.is_open(), "going there closes it");
        assert_eq!(app.caret.block, 2, "and it went there");
    }

    /// `J` and `K` in the outline move the highlighted section, which stays highlighted.
    #[test]
    fn j_and_k_in_the_outline_move_a_section() {
        let mut app = app(&["One", "under it", "Two"]);
        for block in [0, 2] {
            app.core
                .set_kind(block, BlockKind::Heading { level: 1 })
                .unwrap();
        }
        app.caret = Caret {
            block: 0,
            offset: 0,
        };
        app.run_command("outline");
        press(&mut app, KeyCode::Char('J'));
        let text = |app: &App| -> Vec<String> {
            (0..3).map(|b| app.core.input_text(b).unwrap()).collect()
        };
        assert_eq!(text(&app), ["Two", "One", "under it"]);
        assert!(app.outline.is_open());
        assert_eq!(app.outline.selected().unwrap().label, "One");
        press(&mut app, KeyCode::Char('K'));
        assert_eq!(text(&app), ["One", "under it", "Two"]);
    }

    /// The title bar says which document is open, whether it has unsaved changes, and which
    /// section of it the caret is in — the last of which nothing else on screen could say.
    #[test]
    fn the_title_bar_names_the_document_and_the_section_the_caret_is_in() {
        let mut app = app(&["Costs", "some prose"]);
        app.path = Some(PathBuf::from("report.fodt"));
        app.core
            .set_kind(0, BlockKind::Heading { level: 1 })
            .unwrap();
        app.caret = Caret {
            block: 1,
            offset: 0,
        };
        let title = render(&mut app, 60, 8).remove(0);
        assert!(title.contains("TEXT"), "{title:?}");
        assert!(title.contains("report.fodt"), "{title:?}");
        assert!(title.contains("\u{a7}1 Costs"), "{title:?}");
        assert!(title.contains('\u{25cf}'), "unsaved: {title:?}");
    }

    /// Exactly `width` cells, whatever is in them — what keeps a table's rules in one column.
    #[test]
    fn a_table_cell_is_cut_and_padded_to_its_own_width() {
        use unicode_width::UnicodeWidthStr;
        let width_of = |spans: &[Span<'static>]| -> usize {
            spans.iter().map(|span| span.content.as_ref().width()).sum()
        };
        for text in [
            "",
            "short",
            "far too long to fit in here",
            "\u{4e16}\u{754c}\u{4e16}",
        ] {
            let fitted = fit(vec![Span::raw(text.to_owned())], 6);
            assert_eq!(width_of(&fitted), 6, "{text:?}");
        }
        // A wide character is never left half in the last cell.
        let fitted = fit(vec![Span::raw("\u{4e16}\u{754c}".to_owned())], 3);
        assert_eq!(width_of(&fitted), 3);
    }

    #[test]
    fn typing_reaches_the_document_immediately() {
        let mut app = app(&["hello world"]);
        press(&mut app, KeyCode::Char('i'));
        type_str(&mut app, "oh ");
        assert_eq!(text(&app), "oh hello world");
        // Esc changes nothing — the text is already in, and `u` is how it comes out.
        press(&mut app, KeyCode::Esc);
        assert_eq!(text(&app), "oh hello world");
        for _ in 0..3 {
            press(&mut app, KeyCode::Char('u'));
        }
        assert_eq!(text(&app), "hello world");
    }

    #[test]
    fn enter_splits_a_block_and_backspace_at_the_front_joins_it_back() {
        let mut app = app(&["one two"]);
        press(&mut app, KeyCode::Char('i'));
        for _ in 0..3 {
            press(&mut app, KeyCode::Right);
        }
        press(&mut app, KeyCode::Enter);
        assert_eq!(text(&app), "one\n two");
        assert_eq!(
            app.caret,
            Caret {
                block: 1,
                offset: 0
            }
        );

        press(&mut app, KeyCode::Backspace);
        assert_eq!(text(&app), "one two", "backspace at the front joins");
        assert_eq!(
            app.caret,
            Caret {
                block: 0,
                offset: 3
            }
        );
    }

    /// `j` is the next *line*, not the next block — the core's answer, measured in terminal cells.
    #[test]
    fn j_moves_by_a_wrapped_line_not_by_a_block() {
        let mut app = app(&["the cat sat on the mat and then it slept"]);
        // A 28-cell window minus the gutter wraps this paragraph into several lines.
        render(&mut app, 28, 10);
        assert!(
            app.core
                .layout_block(0, app.measure(0), &Cells)
                .unwrap()
                .lines()
                .len()
                > 1,
            "the fixture has to actually wrap or this proves nothing"
        );

        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.caret.block, 0, "still inside the same paragraph");
        assert!(app.caret.offset > 0, "but further down it");
    }

    #[test]
    fn j_and_k_keep_the_goal_column_across_a_short_line() {
        let mut app = app(&["aaaaaaaa", "bb", "cccccccc"]);
        render(&mut app, 40, 10);
        press(&mut app, KeyCode::Char('$')); // end of the first line
        let want = app.caret.offset;
        press(&mut app, KeyCode::Char('j')); // onto "bb", which is shorter
        press(&mut app, KeyCode::Char('j')); // and on again
        assert_eq!(app.caret.block, 2);
        assert_eq!(
            app.caret.offset, want,
            "the column survived the short line in between"
        );
    }

    #[test]
    fn home_and_end_are_the_visual_line() {
        let mut app = app(&["the cat sat on the mat and then it slept"]);
        render(&mut app, 28, 10);
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('0'));
        let start = app.caret.offset;
        assert!(start > 0, "the start of line 2, not of the paragraph");
        press(&mut app, KeyCode::Char('$'));
        assert!(app.caret.offset > start);
    }

    #[test]
    fn x_erases_a_character_and_capital_x_deletes_the_block() {
        let mut app = app(&["abc", "def"]);
        press(&mut app, KeyCode::Char('x'));
        assert_eq!(text(&app), "bc\ndef");
        press(&mut app, KeyCode::Char('X'));
        assert_eq!(text(&app), "def");
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(text(&app), "bc\ndef");
    }

    #[test]
    fn o_opens_a_paragraph_below_and_starts_typing() {
        let mut app = app(&["first"]);
        press(&mut app, KeyCode::Char('o'));
        assert_matches!(app.mode, Mode::Insert);
        type_str(&mut app, "second");
        assert_eq!(text(&app), "first\nsecond");
    }

    #[test]
    fn shift_j_joins_and_leaves_the_caret_at_the_seam() {
        let mut app = app(&["one", "two"]);
        press(&mut app, KeyCode::Char('J'));
        assert_eq!(text(&app), "onetwo");
        assert_eq!(
            app.caret,
            Caret {
                block: 0,
                offset: 3
            }
        );
    }

    /// The addressing no word processor's UI offers: `#intro` and `§2.1` survive edits above
    /// them, so `:` here is vi's `:{line}` with a memory.
    #[test]
    fn the_command_line_jumps_by_every_kind_of_address() {
        let mut app = app(&["Title", "body", "more"]);
        app.core
            .set_kind(0, BlockKind::Heading { level: 1 })
            .expect("heading");
        app.core.set_bookmark("here", Some(2)).expect("bookmark");

        for (address, block) in [("p2", 1), ("#here", 2), ("\u{a7}1", 0)] {
            press(&mut app, KeyCode::Char(':'));
            type_str(&mut app, address);
            press(&mut app, KeyCode::Enter);
            assert_eq!(app.caret.block, block, "{address}");
            assert_matches!(app.mode, Mode::Normal);
        }
    }

    #[test]
    fn the_command_line_sets_a_heading_level_and_a_style() {
        let mut app = app(&["Title"]);
        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "h 2");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.kind_at(0), Some(BlockKind::Heading { level: 2 }));

        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "style Quote");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.core.formatting().len(), 1);
    }

    #[test]
    fn quit_with_unsaved_changes_needs_a_bang() {
        let mut opened = app(&["a"]);
        press(&mut opened, KeyCode::Char(':'));
        type_str(&mut opened, "q");
        press(&mut opened, KeyCode::Enter);
        assert!(
            opened.should_quit(),
            "a document as it was opened has nothing to lose"
        );

        let mut edited = app(&["a"]);
        type_str(&mut edited, "ib");
        press(&mut edited, KeyCode::Esc);
        press(&mut edited, KeyCode::Char(':'));
        type_str(&mut edited, "q");
        press(&mut edited, KeyCode::Enter);
        assert!(!edited.should_quit(), "an edit is unsaved");

        press(&mut edited, KeyCode::Char(':'));
        type_str(&mut edited, "q!");
        press(&mut edited, KeyCode::Enter);
        assert!(edited.should_quit());
    }

    /// A save is what makes a document safe to leave — not an empty undo stack, which a save
    /// does not empty. `:q` after `:w` quits, and so does `:wq`.
    #[test]
    fn writing_then_quitting_quits() {
        let dir = std::env::temp_dir().join("grind-tui-text-wq");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("note.fodt");
        let mut unnamed = app(&["a"]);
        type_str(&mut unnamed, "ib");
        press(&mut unnamed, KeyCode::Esc);
        press(&mut unnamed, KeyCode::Char(':'));
        type_str(&mut unnamed, &format!("w {}", file.display()));
        press(&mut unnamed, KeyCode::Enter);
        press(&mut unnamed, KeyCode::Char(':'));
        type_str(&mut unnamed, "q");
        press(&mut unnamed, KeyCode::Enter);
        assert!(unnamed.should_quit(), "{}", unnamed.status);

        let mut named = app(&["a"]);
        named.path = Some(file);
        type_str(&mut named, "ic");
        press(&mut named, KeyCode::Esc);
        press(&mut named, KeyCode::Char(':'));
        type_str(&mut named, "wq");
        press(&mut named, KeyCode::Enter);
        assert!(named.should_quit(), "{}", named.status);
    }

    #[test]
    fn the_gutter_marks_where_a_block_starts_and_a_wrapped_line_is_not_one() {
        let mut app = app(&["the cat sat on the mat and then it slept", "next"]);
        let lines = render(&mut app, 28, 8);
        assert!(lines[1].starts_with("p1  p"), "{lines:?}");
        assert!(
            lines[2].starts_with("        "),
            "a continuation line carries no mark: {lines:?}"
        );
    }

    #[test]
    fn an_empty_document_draws_and_navigates_without_panicking() {
        let mut app = app(&[]);
        let _ = render(&mut app, 40, 6);
        for key in ['j', 'k', 'h', 'l', 'x', 'X', 'J', '0', '$', 'G', 'g'] {
            press(&mut app, KeyCode::Char(key));
        }
        let _ = render(&mut app, 40, 6);
    }

    /// The markdown ask, end to end: the markers are typed as ordinary characters and are
    /// gone by the time the closing one lands, leaving the *document* formatted.
    #[test]
    fn typing_markdown_formats_the_span_and_takes_the_markers_back_out() {
        for (typed, want, check) in [
            ("**bold**", "bold", "font_weight"),
            ("*slant*", "slant", "font_style"),
            ("__under__", "under", "underline"),
            ("~~struck~~", "struck", "line_through"),
        ] {
            let mut app = app(&[""]);
            press(&mut app, KeyCode::Char('i'));
            type_str(&mut app, typed);
            assert_eq!(text(&app), want, "{typed}: the markers are gone");

            let view = app.core.get_viewport(0..1);
            let block = view.get(0).expect("the block");
            let props = &block.runs.first().expect("one run").props;
            let set = match check {
                "font_weight" => props.font_weight.is_some(),
                "font_style" => props.font_style.is_some(),
                "underline" => props.underline.is_some(),
                _ => props.line_through.is_some(),
            };
            assert!(set, "{typed}: the span carries {check} — {props:?}");
        }
    }

    /// Backticks, both halves: `` `code` `` is a monospace run, and three backticks are a code *block* —
    /// a named paragraph style, which is what ODF has for one.
    #[test]
    fn backticks_make_code_inline_and_a_fence_makes_a_block() {
        let mut inline = app(&[""]);
        press(&mut inline, KeyCode::Char('i'));
        type_str(&mut inline, "run `ls -l` first");
        assert_eq!(text(&inline), "run ls -l first", "the backticks are gone");
        let view = inline.core.get_viewport(0..1);
        let code = view
            .get(0)
            .expect("the block")
            .runs
            .iter()
            .find(|run| run.props.font_family.is_some())
            .expect("a monospace run");
        assert_eq!(code.text, "ls -l");
        assert_eq!(code.props.font_family.as_deref(), Some(markdown::MONOSPACE));

        // A fence turns the block into a code paragraph, and Enter keeps it that way.
        let mut fenced = app(&[""]);
        press(&mut fenced, KeyCode::Char('i'));
        type_str(&mut fenced, "```");
        let preformatted = |app: &App, index: usize| {
            app.core
                .get_viewport(index..index + 1)
                .get(index)
                .and_then(|block| block.style.clone())
                .as_deref()
                == Some(markdown::PREFORMATTED)
        };
        assert!(preformatted(&fenced, 0), "the fence opened a code block");
        assert_eq!(text(&fenced), "", "and took its own markers back out");
        type_str(&mut fenced, "one");
        press(&mut fenced, KeyCode::Enter);
        type_str(&mut fenced, "two");
        assert!(preformatted(&fenced, 1), "Enter continues the block");

        // And a second fence ends it.
        press(&mut fenced, KeyCode::Enter);
        type_str(&mut fenced, "```");
        assert!(!preformatted(&fenced, 2), "the closing fence ends it");
    }

    /// A character typed after a closing marker does not join the emphasised run, for all five
    /// notations: `say **this** and` must not carry on bold.
    #[test]
    fn typing_after_a_closing_marker_is_not_emphasised() {
        for typed in [
            "**b** tail",
            "*i* tail",
            "__u__ tail",
            "~~s~~ tail",
            "`c` tail",
        ] {
            let mut app = app(&[""]);
            press(&mut app, KeyCode::Char('i'));
            type_str(&mut app, typed);
            let view = app.core.get_viewport(0..1);
            let block = view.get(0).expect("the block");
            let last = block.runs.last().expect("a run");
            assert!(
                last.props.is_plain(),
                "{typed}: the tail is plain — {:?}",
                last.props
            );
            assert!(
                last.text.ends_with("tail"),
                "{typed}: and it is the tail — {:?}",
                last.text
            );
        }
    }

    /// And the rules that keep prose out of it hold through the shell, not just in the
    /// notation: `2*3*4` is arithmetic and stays as it was typed.
    #[test]
    fn typing_arithmetic_is_not_formatting() {
        let mut app = app(&[""]);
        press(&mut app, KeyCode::Char('i'));
        type_str(&mut app, "2*3*4");
        assert_eq!(text(&app), "2*3*4");
        let view = app.core.get_viewport(0..1);
        assert!(!view.get(0).expect("the block").styled);
    }

    /// The block half of the same notation.
    #[test]
    fn typing_a_hash_makes_the_block_a_heading_and_a_dash_a_list_item() {
        let mut heading = app(&["title"]);
        press(&mut heading, KeyCode::Char('i'));
        type_str(&mut heading, "## ");
        assert_eq!(text(&heading), "title", "the prefix is gone");
        assert_eq!(heading.kind_at(0), Some(BlockKind::Heading { level: 2 }));

        let mut item = app(&["item"]);
        press(&mut item, KeyCode::Char('i'));
        type_str(&mut item, "- ");
        assert_eq!(item.kind_at(0), Some(BlockKind::bullet(1)));
    }

    /// Visual mode is the terminal's Shift+arrow: an anchor, a caret, and every verb that
    /// needs a range.
    #[test]
    fn focus_mode_drops_the_title_and_the_addresses_and_centres_the_caret() {
        let paragraphs: Vec<String> = (1..=40).map(|n| format!("line {n}")).collect();
        let mut app = app(&paragraphs.iter().map(String::as_str).collect::<Vec<_>>());
        render(&mut app, 60, 12);
        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "focus");
        press(&mut app, KeyCode::Enter);
        for _ in 0..20 {
            press(&mut app, KeyCode::Char('j'));
        }
        let lines = render(&mut app, 60, 12);
        assert!(!lines[0].contains("TEXT"), "{lines:?}");
        assert!(!lines.iter().any(|line| line.contains("p21")), "{lines:?}");
        let at = lines.iter().position(|line| line.trim() == "line 21");
        assert_eq!(at, Some(5), "the middle of eleven rows: {lines:?}");

        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "focus");
        press(&mut app, KeyCode::Enter);
        let lines = render(&mut app, 60, 12);
        assert!(lines[0].contains("TEXT"), "{lines:?}");
    }

    #[test]
    fn the_status_line_counts_the_words_or_the_selection() {
        let mut app = app(&["hello wide world"]);
        let lines = render(&mut app, 120, 6);
        assert!(lines[5].contains("3 words \u{00b7} p1+0"), "{lines:?}");
        press(&mut app, KeyCode::Char('v'));
        for _ in 0..7 {
            press(&mut app, KeyCode::Char('l'));
        }
        assert!(render(&mut app, 120, 6)[5].contains("2 words selected"));
    }

    #[test]
    fn visual_mode_selects_and_the_marker_keys_format_what_is_selected() {
        let mut app = app(&["hello world"]);
        render(&mut app, 40, 6);
        press(&mut app, KeyCode::Char('v'));
        for _ in 0..5 {
            press(&mut app, KeyCode::Char('l'));
        }
        assert_eq!(
            app.selection(),
            Some((
                Caret {
                    block: 0,
                    offset: 0
                },
                Caret {
                    block: 0,
                    offset: 5
                }
            ))
        );

        press(&mut app, KeyCode::Char('*'));
        assert_matches!(app.mode, Mode::Normal, "the selection is spent");
        let view = app.core.get_viewport(0..1);
        let runs = &view.get(0).expect("the block").runs;
        assert_eq!(runs[0].text, "hello");
        assert_eq!(runs[0].props.font_weight.as_deref(), Some("bold"));
        assert!(runs[1].props.font_weight.is_none(), "and only that far");
    }

    #[test]
    fn a_selection_yanks_and_puts_and_deletes() {
        let mut app = app(&["hello world"]);
        render(&mut app, 40, 6);
        press(&mut app, KeyCode::Char('v'));
        for _ in 0..5 {
            press(&mut app, KeyCode::Char('l'));
        }
        press(&mut app, KeyCode::Char('y'));
        assert_eq!(app.register, "hello");

        // `d` over a selection deletes the selection, not one character.
        press(&mut app, KeyCode::Char('v'));
        for _ in 0..5 {
            press(&mut app, KeyCode::Char('l'));
        }
        press(&mut app, KeyCode::Char('d'));
        assert_eq!(text(&app), " world");

        press(&mut app, KeyCode::Char('p'));
        assert_eq!(text(&app), "hello world", "the register puts it back");
    }

    /// A paste goes in at the caret, a pasted line break splitting the block; on the `:` line it
    /// is one line.
    #[test]
    fn a_paste_goes_in_at_the_caret() {
        let mut app = app(&["ab"]);
        render(&mut app, 40, 6);
        app.caret.offset = 1;
        app.on_paste("X\rY");
        assert_eq!(app.core.input_text(0).unwrap(), "aX");
        assert_eq!(app.core.input_text(1).unwrap(), "Yb");
        press(&mut app, KeyCode::Char(':'));
        app.on_paste("w\r");
        assert_matches!(&app.mode, Mode::Command { buf } if buf == "w");
    }

    /// A tab is drawn as the cells it was measured at, and a caret after it sits on the character
    /// it is before.
    #[test]
    fn a_tab_is_drawn_as_wide_as_it_was_measured() {
        let mut app = app(&["name\tvalue"]);
        let rows = render(&mut app, 40, 6);
        assert!(rows[1].contains("name    value"), "{:?}", rows[1]);
        // The caret on the `v`, just after the tab: the reversed cell is the one holding `v`.
        app.caret = Caret {
            block: 0,
            offset: 5,
        };
        let mut terminal = Terminal::new(TestBackend::new(40, 6)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let at = GUTTER + 4 + crate::text::TAB as u16;
        assert_eq!(buffer[(at, 1)].symbol(), "v");
        assert!(
            buffer[(at, 1)]
                .style()
                .add_modifier
                .contains(Modifier::REVERSED),
            "the caret is on the v"
        );
    }

    #[test]
    fn a_bold_run_is_drawn_bold_and_no_markers_are_shown() {
        let mut app = app(&["hello world"]);
        render(&mut app, 40, 6);
        app.core
            .set_char_style(
                Caret {
                    block: 0,
                    offset: 0,
                },
                Caret {
                    block: 0,
                    offset: 5,
                },
                &Emphasis::Bold.style(),
            )
            .expect("bold");

        let mut terminal = Terminal::new(TestBackend::new(40, 6)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let row: String = (0..40)
            .map(|c| buffer[(c, 1)].symbol().to_owned())
            .collect();
        assert!(row.contains("hello world"), "{row:?}");
        assert!(!row.contains('*'), "no markers on screen: {row:?}");

        // The cell under "e" — past the title bar, the gutter and the caret's reversed "h".
        let bold = buffer[(GUTTER + 1, 1)].style();
        assert!(
            bold.add_modifier.contains(Modifier::BOLD),
            "the run draws bold: {bold:?}"
        );
        let plain = buffer[(GUTTER + 7, 1)].style();
        assert!(!plain.add_modifier.contains(Modifier::BOLD), "{plain:?}");
    }

    /// Spelling (`doc/spelling.md`): a misspelt word is underlined in red, `]` goes to it with
    /// suggestions on the status line, `:fix 1` takes the first, and `:spell off` stops it all.
    #[test]
    fn a_misspelt_word_is_underlined_stepped_to_and_fixed() {
        let mut app = app(&["We recieve the letter.", "All good here."])
            .spelling_in(grind_spell::Setting::In(grind_spell::Language::English));
        let underlined = |app: &mut App, col: u16| {
            let mut terminal = Terminal::new(TestBackend::new(50, 6)).unwrap();
            terminal.draw(|frame| app.draw(frame)).unwrap();
            let cell = terminal.backend().buffer()[(GUTTER + col, 1)].clone();
            cell.style().add_modifier.contains(Modifier::UNDERLINED)
        };
        assert!(underlined(&mut app, 4), "the e of recieve");
        assert!(!underlined(&mut app, 0), "We is spelled right");

        press(&mut app, KeyCode::Char(']'));
        assert_eq!(
            app.caret,
            Caret {
                block: 0,
                offset: 3
            }
        );
        assert!(app.status.contains("1 receive"), "{}", app.status);
        press(&mut app, KeyCode::Char(']'));
        assert_eq!(
            app.caret.offset, 3,
            "one misspelling, so ] wraps onto itself"
        );

        app.run_command("fix 1");
        assert_eq!(
            app.core.get_viewport(0..1).get(0).unwrap().text,
            "We receive the letter."
        );
        assert!(!underlined(&mut app, 4));
        press(&mut app, KeyCode::Char('u'));
        assert!(underlined(&mut app, 4), "one undo step");

        app.run_command("spell off");
        assert!(!underlined(&mut app, 4));
        press(&mut app, KeyCode::Char(']'));
        assert!(app.status.contains("spelling is off"), "{}", app.status);
    }

    /// Grammar (`doc/grammar.md` §7): the built-in checker's finding is underlined in blue, `}`
    /// goes to it with the message and replacements on the status line, `:fix 1` takes the
    /// first, `:grammar ignore` stops drawing its rule, and `:grammar off` stops it all.
    #[test]
    fn a_grammar_finding_is_underlined_stepped_to_and_fixed() {
        let mut app = app(&["We saw the the cat on the mat.", "All good here."])
            .grammar_in(grind_grammar::setting::Setting::default());
        let underline = |app: &mut App, col: u16| {
            let mut terminal = Terminal::new(TestBackend::new(50, 6)).unwrap();
            terminal.draw(|frame| app.draw(frame)).unwrap();
            let style = terminal.backend().buffer()[(GUTTER + col, 1)].style();
            style
                .add_modifier
                .contains(Modifier::UNDERLINED)
                .then_some(style.underline_color)
        };
        assert_eq!(
            underline(&mut app, 11),
            Some(Some(Color::Blue)),
            "the second the"
        );
        assert_eq!(underline(&mut app, 0), None);

        press(&mut app, KeyCode::Char('}'));
        assert_eq!(
            app.caret,
            Caret {
                block: 0,
                offset: 10
            }
        );
        assert!(app.status.contains("twice"), "{}", app.status);
        assert!(app.status.contains("1 (remove)"), "{}", app.status);

        app.run_command("fix 1");
        assert_eq!(
            app.core.get_viewport(0..1).get(0).unwrap().text,
            "We saw the cat on the mat."
        );
        press(&mut app, KeyCode::Char('u'));
        app.caret = Caret {
            block: 0,
            offset: 11,
        };
        app.run_command("grammar ignore");
        assert_eq!(underline(&mut app, 11), None, "its rule is ignored");
        press(&mut app, KeyCode::Char('}'));
        assert!(app.status.contains("no grammar findings"), "{}", app.status);

        app.run_command("grammar off");
        press(&mut app, KeyCode::Char('}'));
        assert!(app.status.contains("grammar is off"), "{}", app.status);
    }

    #[test]
    fn the_word_being_typed_is_not_underlined_and_ignore_accepts_one() {
        let mut app =
            app(&[""]).spelling_in(grind_spell::Setting::In(grind_spell::Language::English));
        press(&mut app, KeyCode::Char('i'));
        type_str(&mut app, "Ths");
        let underlined = |app: &mut App| {
            let mut terminal = Terminal::new(TestBackend::new(50, 6)).unwrap();
            terminal.draw(|frame| app.draw(frame)).unwrap();
            let cell = terminal.backend().buffer()[(GUTTER, 1)].clone();
            cell.style().add_modifier.contains(Modifier::UNDERLINED)
        };
        assert!(!underlined(&mut app), "still being typed");
        type_str(&mut app, " ");
        assert!(underlined(&mut app), "finished");
        press(&mut app, KeyCode::Esc);
        app.caret = Caret {
            block: 0,
            offset: 1,
        };
        app.run_command("spell ignore");
        assert!(!underlined(&mut app), "{}", app.status);
    }

    #[test]
    fn the_command_line_finds_and_substitutes() {
        let mut app = app(&["one two", "two three"]);
        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "find two");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.caret.block, 0);
        assert!(app.status.starts_with("1 of 2"), "{}", app.status);

        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "s/two/2/");
        press(&mut app, KeyCode::Enter);
        assert_eq!(text(&app), "one 2\n2 three");
    }

    /// A colour goes through the core's own palette, so `red` here and a swatch in a window
    /// are the same attribute.
    #[test]
    fn the_command_line_colours_a_selection() {
        let mut app = app(&["hello"]);
        render(&mut app, 40, 6);
        press(&mut app, KeyCode::Char('v'));
        for _ in 0..5 {
            press(&mut app, KeyCode::Char('l'));
        }
        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "color red");
        press(&mut app, KeyCode::Enter);
        let view = app.core.get_viewport(0..1);
        assert_eq!(
            view.get(0).expect("the block").runs[0]
                .props
                .color
                .as_deref(),
            grind_core::style::palette("red")
        );
    }

    #[test]
    fn the_caret_scrolls_into_view_in_a_short_window() {
        let paragraphs: Vec<String> = (0..40).map(|i| format!("line {i}")).collect();
        let refs: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
        let mut app = app(&refs);
        render(&mut app, 40, 6);
        press(&mut app, KeyCode::Char('G'));
        let lines = render(&mut app, 40, 6);
        assert!(
            lines.iter().any(|l| l.contains("line 39")),
            "the last block should be on screen: {lines:?}"
        );
    }
}
