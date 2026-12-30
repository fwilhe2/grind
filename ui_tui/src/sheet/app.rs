// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Event routing and rendering for the spreadsheet. Holds no spreadsheet state: cells come from
//! [`grind_sheet::App::get_viewport`] every frame, and the fields here are presentation — the
//! active cell, the scroll offset, the mode, a status line.
//!
//! Three modes, vi-style: **Normal** navigates (`keymap.rs`), **Insert** (`i`/`a`/`c`) edits the
//! active cell's text, **Command** (`:`) runs a line. `Esc` returns to Normal, cancelling Insert,
//! since a cell's staged edit has somewhere honest to go back to.
//!
//! Six bands, top to bottom: the title bar (`crate::chrome`), the column headers, the grid, the
//! formula line, the completion band (`super::assist`, only while it is up) and the status bar.

use grind_core::{tr, tr_n};
use std::collections::{BTreeSet, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use grind_sheet::find::Search;
use grind_sheet::format::Toggle;
use grind_sheet::formula::eval::{Address, Area};
use grind_sheet::formula::{display, lex};
use grind_sheet::graph::{Listed, Mark, Section};
use grind_sheet::look::{self, Align};
use grind_sheet::nav;
use grind_sheet::numfmt::{self, Kind};
use grind_sheet::style::CellStyle;
use grind_sheet::{App as CoreApp, CellValue, Pos, Recalc, RecalcMode};

use grind_open::{Recalculated, Recalculating};

use crate::app::RedrawFlag;
use crate::chrome;

use super::assist::Assist;
use super::geom::{self, Tracks};
use super::keymap::{self, Action, Dir, Motion};

const ROW_HEADER_WIDTH: u16 = 7;

#[derive(Debug)]
enum Mode {
    Normal,
    /// Selecting a rectangle, from an anchor the active cell is being dragged away from —
    /// the terminal's answer to dragging one out with a pointer.
    Visual,
    Insert {
        buf: Vec<char>,
        cursor: usize,
    },
    Command {
        buf: String,
    },
}

/// A reference written by pointing: where its text is in the edit buffer (as characters) and the
/// cell it names. The arrows move it, anything typed ends it.
#[derive(Clone, Debug)]
struct Pointing {
    span: std::ops::Range<usize>,
    cell: Pos,
}

/// Where the last `:find` matched, and which match the cursor is on. A snapshot — searching walks
/// every used cell of every sheet — so an edit does not re-run it, and `n` names the count it was
/// taken with.
#[derive(Clone, Debug, Default)]
struct Find {
    needle: String,
    /// Every hit, in reading order across the document: which sheet, and where in it. Ordered,
    /// because `n` and `N` are defined in terms of the order.
    hits: Vec<(usize, Pos)>,
    /// The same hits as a set: `n` wants the next one, and the grid asks "is this cell a hit" once
    /// per visible cell per frame.
    marked: HashSet<(usize, Pos)>,
    at: usize,
}

impl Find {
    /// Build from the hits, in the order they were found.
    fn new(needle: &str, hits: Vec<(usize, Pos)>, at: usize) -> Self {
        Find {
            needle: needle.to_owned(),
            marked: hits.iter().copied().collect(),
            hits,
            at,
        }
    }

    fn is_on(&self) -> bool {
        !self.needle.is_empty() && !self.hits.is_empty()
    }

    /// Whether this cell is one of the matches — what the grid draws a mark on.
    fn matched(&self, sheet: usize, pos: Pos) -> bool {
        !self.needle.is_empty() && self.marked.contains(&(sheet, pos))
    }
}

/// A terminal's measure for a fit: a line is a default row, a cell a tenth of an inch.
const ROOM: grind_sheet::fit::Room = grind_sheet::fit::Room {
    mm_per_unit_down: grind_sheet::model::DEFAULT_ROW_MM,
    ..grind_sheet::fit::Room::new(geom::MM_PER_CELL, 1.0, 0.0)
};

pub struct App {
    core: Arc<CoreApp>,
    redraw: Arc<RedrawFlag>,
    path: Option<PathBuf>,
    /// [`RedrawFlag::edits`] as of the last open or save: a count past it is unsaved work.
    recovery: crate::recovery::Recovery,
    saved_at: u64,
    sheet: usize,
    active: Pos,
    top: Pos,
    visible_rows: u32,
    /// How many cells across the grid has for columns, once the row header has taken its share.
    /// The window's measure, in the unit [`super::geom`] does its arithmetic in.
    grid_width: u16,
    mode: Mode,
    /// The other corner of a Visual-mode rectangle. The active cell is this one's opposite.
    anchor: Option<Pos>,
    /// What `y` copied, as tab-separated text (`grind_sheet::clip`). A register rather than the
    /// system clipboard, which a terminal cannot reliably reach; vi's register is the convention a
    /// reader of this shell has.
    register: String,
    /// What `:yank-format` took: the sheet and rectangle `:put-format` lays the look of.
    format_source: Option<(usize, Pos, Pos)>,
    status: String,
    /// The `:` line's memory (↑, ↓).
    recall: crate::app::Recall,
    /// Which of `doc/view-modes.md`'s overlays this pane is drawing — presentation state
    /// like everything else here, because a view mode is a reading of the document and
    /// never a change to it.
    overlays: grind_sheet::view::Overlays,
    /// Whether a formula cell shows its formula instead of what it came to — `:formulas`, the
    /// reading `grind sheet view --formulas` prints. Presentation state; nothing is written.
    formulas: bool,
    /// The last `:find`, and where it matched.
    find: Find,
    /// The completion band, while a formula is being typed (`super::assist`).
    assist: Assist,
    /// `:functions`, when it is showing — one row per function, Enter starts a formula with it.
    functions: crate::pick::Pick,
    /// `:choose`, when it is showing — what the active cell's list offers, Enter types it.
    offered: crate::pick::Pick,
    /// `:calc`, when it is showing — every formula in the document, each row a jump.
    calculations: crate::pick::Pick,
    /// `:dict` — the personal dictionary (`crate::dict`).
    dict: crate::pick::Pick,
    /// `:rules`, when it is showing — the sheet's conditional-format rules, each row a jump.
    rules: crate::pick::Pick,
    /// `:explain`, when it is showing — the active cell's formula unfolded, one call a row.
    explained: crate::pick::Pick,
    /// `:dependencies`, when it is showing — what the active cell reads and what reads it.
    traced: crate::pick::Pick,
    /// The cell `:dependencies` traced and how deep, kept while its entries are visited so the
    /// grid marks them, and asked again each frame so an edit refreshes it.
    trace: Option<(usize, Pos, usize)>,
    /// Whether the formula line reads a formula at rest in plain words (`:friendly`) — on by
    /// default, as in the GNOME and Windows windows. Never while the cell is being typed into.
    friendly: bool,
    /// The reference being pointed at while a formula is typed (point mode), if one is.
    point: Option<Pointing>,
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
    /// `:chart preview` — the scrolling text pane, holding what [`super::chartview`] drew.
    charts: crate::help::Help,
    charts_text: String,
    /// `:charts` — the sheet's charts as a list to take hold of (`chartpane.rs`).
    chart_pane: super::chartpane::Charts,
    /// `:data-bar` — the bars of the selected cells, being chosen (`barpane.rs`).
    bar_pane: Option<super::barpane::Bars>,
    /// `:date` — the day the calendar is on, while it is open (`datepane.rs`).
    date_pane: Option<grind_sheet::calendar::Day>,
    /// The selected chart, as its sheet and its index there: what `:chart <words>`, `:chart here`
    /// and `:chart!` mean, else the sheet's last (`doc/chart-handling.md`).
    chart_selected: Option<(usize, usize)>,
    /// What the last undo or redo changed, marked until the next key: a terminal has no fade.
    touched: Option<grind_sheet::Footprint>,
    /// The matching text in the active column, while plain text is being entered.
    text_completion: Option<String>,
    /// Sheets already offered a header freeze in this pane, so each is offered once.
    freeze_offered: HashSet<String>,
    /// The code view and the projection it shows, projected when the pane opens and dropped when
    /// it closes — exact, since the pane is read-only and any other key closes it, so the document
    /// cannot change underneath.
    code: crate::code::Code,
    source: Option<grind_sheet::projection::Projection>,
    /// `grind sheet lint`'s findings while the pane shows them, taken when `:lint` is typed.
    problems: crate::problems::Problems,
    /// The window's height as of the last frame — what a page key in the help pane scrolls by.
    help_height: usize,
    /// The name an imported workbook goes by until `:w NAME` saves it. While
    /// set the document is unsaved, whatever the undo stack says — an import clears it.
    imported: Option<String>,
    quit: bool,
    /// Set by `:new` and `:open`; the event loop takes it and swaps the pane.
    switch: Option<crate::app::Switch>,
    /// Whether the event loop recalculates ([`App::take_recalculation`]) rather than each edit.
    deferring: bool,
    /// `:recalc` was typed, and the loop has not got to it.
    recalc_asked: bool,
    /// Spelling: what `:spell` last said (remembered for every spreadsheet,
    /// `grind_spell::preference`), what that came to here, and the dictionary `:spell ignore` adds
    /// to. `None` checks nothing until [`App::spelling`] attaches one, so a test's frame does not
    /// depend on the machine's setting.
    spelling: grind_spell::Setting,
    checked: Option<grind_spell::Choice>,
    speller: Option<Arc<grind_spell::Speller>>,
    /// The edit count spelling last looked at, and whether the guess has read all a guess reads.
    spelling_seen: u64,
    settled: bool,
    /// The misspelt word `]` or `[` last stopped on — what `:fix`, `:spell ignore` and
    /// `:spell add` mean while the cursor is still on its cell.
    misspelt_at: Option<grind_sheet::Misspelling>,
}

impl App {
    pub fn new(core: Arc<CoreApp>, redraw: Arc<RedrawFlag>, path: Option<PathBuf>) -> Self {
        // Registered here rather than by the caller, so that every pane — the tests' included —
        // counts its edits the same way. The document is already open: that load is not an edit.
        core.set_observer(redraw.clone());
        let saved_at = redraw.edits();
        let sheet = core.first_shown_sheet();
        App {
            core,
            redraw,
            path,
            saved_at,
            recovery: crate::recovery::Recovery::default(),
            sheet,
            active: Pos::new(0, 0),
            top: Pos::new(0, 0),
            visible_rows: 20,
            grid_width: 60,
            mode: Mode::Normal,
            anchor: None,
            register: String::new(),
            format_source: None,
            status: String::new(),
            recall: crate::app::Recall::default(),
            overlays: grind_sheet::view::Overlays::NONE,
            formulas: false,
            find: Find::default(),
            assist: Assist::default(),
            functions: crate::pick::Pick::default(),
            offered: crate::pick::Pick::default(),
            calculations: crate::pick::Pick::default(),
            dict: crate::pick::Pick::default(),
            rules: crate::pick::Pick::default(),
            explained: crate::pick::Pick::default(),
            traced: crate::pick::Pick::default(),
            trace: None,
            friendly: true,
            point: None,
            help: crate::help::Help::default(),
            licences: crate::help::Help::default(),
            report: crate::help::Help::default(),
            import_report: None,
            properties: crate::help::Help::default(),
            properties_text: String::new(),
            properties_title: crate::help::PROPERTIES_TITLE,
            charts: crate::help::Help::default(),
            charts_text: String::new(),
            chart_pane: super::chartpane::Charts::default(),
            bar_pane: None,
            date_pane: None,
            chart_selected: None,
            touched: None,
            text_completion: None,
            freeze_offered: HashSet::new(),
            code: crate::code::Code::default(),
            source: None,
            problems: crate::problems::Problems::default(),
            help_height: 20,
            imported: None,
            quit: false,
            switch: None,
            deferring: false,
            recalc_asked: false,
            spelling: grind_spell::Setting::Automatic,
            checked: None,
            speller: None,
            spelling_seen: 0,
            settled: false,
            misspelt_at: None,
        }
    }

    /// Say on the status line what is wrong with the person's settings, if anything is.
    pub fn warned(mut self) -> Self {
        if let Some(wrong) = grind_spell::preference::settings().notice() {
            self.status = wrong;
        }
        self
    }

    /// Leave recalculating to whoever takes [`App::take_recalculation`], who can go on drawing.
    pub fn deferring(mut self) -> Self {
        self.core.defer_recalc(true);
        self.deferring = true;
        self
    }

    /// The recalculation the last key asked for or owes, started; [`App::recalculated`] is told
    /// what it came to.
    pub fn take_recalculation(&mut self) -> Option<Recalculating> {
        let asked = std::mem::take(&mut self.recalc_asked);
        let owed = self.core.take_recalc_owed();
        (asked || owed).then(|| Recalculating::start(self.core.clone(), asked))
    }

    /// Say what a recalculation came to, where that is not what the edit was for.
    pub fn recalculated(&mut self, done: Recalculated) {
        self.redraw.raise();
        match done.result {
            Ok(Some(r)) if done.asked => self.say_recalculated(&r),
            Ok(Some(r)) if r.spoiled > 0 => self.status = not_recalculated(&r),
            Ok(Some(_)) => {}
            Ok(None) => self.recalc_asked = true,
            Err(why) => self.status = why,
        }
    }

    /// Recall the `:` commands the last session ran, and remember these for the next.
    pub fn recalling(mut self) -> Self {
        self.recall = crate::app::Recall::remembered();
        self
    }

    /// Start checking spelling as the person last said spreadsheets should be checked — the
    /// remembered setting, so `:spell off` in one session is off in the next.
    pub fn spelling(mut self) -> Self {
        self.spelling = grind_spell::preference::load(grind_core::DocumentKind::Spreadsheet);
        self.check_spelling();
        self
    }

    /// Start fitted on screen when the person's setting says so (`view.fit-on-open`).
    pub fn fitted(self) -> Self {
        if grind_sheet::fit::on_open() {
            self.show_fit();
        }
        self
    }

    /// Every sheet fitted as `:fit all` would fit it, shown and not written.
    fn show_fit(&self) {
        grind_sheet::fit::show_all(&self.core, |sheet, tracks| {
            grind_sheet::fit::plan_drawn(&self.core, sheet, tracks, &crate::text::Cells, ROOM)
        });
    }

    /// Start as an imported workbook: named after it, unsaved, with no path to write to, and a
    /// loss on the status bar; a clean import says nothing.
    pub fn imported(mut self, imported: Option<grind_open::Imported>) -> Self {
        if let Some(imported) = imported {
            if let Some(warning) = &imported.warning {
                self.status = crate::help::import_warning(warning);
            }
            self.import_report = Some(imported.report);
            self.imported = Some(imported.name);
        }
        self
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
            .keep(&now, || grind_open::copy_sheet(core.clone()));
    }

    /// The pane is left for good, its work saved or not wanted.
    pub fn let_go(&mut self) {
        self.recovery.let_go();
    }

    /// Start with work that was left behind: unsaved, and going on with its copy.
    pub fn recovered(mut self, from: crate::recovery::Recovered) -> Self {
        let copier = grind_open::copy_sheet(self.core.clone());
        self.recovery = crate::recovery::Recovery::resumed(from.taken, copier);
        self.saved_at = u64::MAX;
        self.imported = Some(from.name);
        self.status = from.said;
        self
    }

    /// Whether there is anything a quit would lose.
    fn unsaved(&self) -> bool {
        self.redraw.edits() != self.saved_at || self.imported.is_some()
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
            let text = crate::sheet::help();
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
        if self.on_date_pane_key(key.code) {
            return;
        }
        if self.on_bar_pane_key(key.code) {
            return;
        }
        if self.chart_pane.is_open() {
            self.on_chart_pane_key(key.code);
            return;
        }
        if self.charts.is_open() {
            self.charts.on_key(
                key.code,
                self.charts_text.lines().count(),
                self.help_height(),
            );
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
        if self.calculations.is_open() {
            let height = self.help_height();
            if let crate::pick::Nav::Chose(address) = self.calculations.on_key(key.code, height) {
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
        if self.rules.is_open() {
            let height = self.help_height();
            if let crate::pick::Nav::Chose(address) = self.rules.on_key(key.code, height) {
                self.cmd_jump(&address);
            }
            return;
        }
        if self.traced.is_open() {
            let height = self.help_height();
            match self.traced.on_key(key.code, height) {
                crate::pick::Nav::Chose(address) => {
                    self.cmd_jump(&address);
                    if self.status.is_empty() {
                        tr!("< reads  > read by — :dependencies! stops marking them")
                            .clone_into(&mut self.status);
                    }
                }
                crate::pick::Nav::Closed => self.trace = None,
                crate::pick::Nav::Stayed => {}
            }
            return;
        }
        if self.explained.is_open() {
            let height = self.help_height();
            if let crate::pick::Nav::Chose(_) = self.explained.on_key(key.code, height) {
                self.explained.close();
            }
            return;
        }
        if self.offered.is_open() {
            let height = self.help_height();
            if let crate::pick::Nav::Chose(number) = self.offered.on_key(key.code, height) {
                self.choose(&number);
            }
            return;
        }
        if self.functions.is_open() {
            let height = self.help_height();
            if let crate::pick::Nav::Chose(name) = self.functions.on_key(key.code, height) {
                self.begin_edit(true);
                if let Mode::Insert { buf, cursor } = &mut self.mode {
                    *buf = format!("={name}(").chars().collect();
                    *cursor = buf.len();
                }
                self.refresh_assist();
            }
            return;
        }
        match self.mode {
            Mode::Normal | Mode::Visual => self.on_normal_key(key.code, key.modifiers),
            Mode::Insert { .. } => self.on_insert_key(key.code),
            Mode::Command { .. } => self.on_command_key(key.code),
        }
    }

    // --- Normal mode ---

    fn on_normal_key(&mut self, code: KeyCode, mods: KeyModifiers) {
        let visual = matches!(self.mode, Mode::Visual);
        // Space on a checkbox's cell ticks it — the linked cell's value, one `u` to take back.
        if code == KeyCode::Char(' ')
            && !visual
            && self
                .core
                .checkboxes(self.sheet)
                .is_ok_and(|boxes| boxes.iter().any(|(pos, _)| *pos == self.active))
        {
            self.status = match self.core.toggle_checkbox(self.sheet, self.active) {
                Ok(true) => "ticked".to_owned(),
                Ok(false) => tr!("not ticked").to_owned(),
                Err(e) => e.to_string(),
            };
            return;
        }
        if code == KeyCode::Down && mods == KeyModifiers::ALT {
            self.cmd_choose();
            return;
        }
        let Some(action) = keymap::normal_action(code, mods, visual) else {
            return;
        };
        match action {
            Action::Move(motion) => self.go(motion),
            Action::Edge(dir) => self.edge(dir),
            Action::SelectRow => self.select_extent(true, false),
            Action::SelectColumn => self.select_extent(false, true),
            Action::SelectAll => {
                let current = grind_sheet::nav::Selection {
                    anchor: self.anchor.unwrap_or(self.active),
                    active: self.active,
                };
                let all = grind_sheet::nav::all(&self.core, self.sheet, current);
                self.anchor = Some(all.anchor);
                self.active = all.active;
                self.mode = Mode::Visual;
                self.status.clear();
            }
            Action::Insert => self.begin_edit(false),
            Action::Change => self.begin_edit(true),
            Action::Clear => self.clear_selection(),
            Action::Undo => self.step_back(true),
            Action::Redo => self.step_back(false),
            Action::Command => self.mode = Mode::Command { buf: String::new() },
            Action::Visual => self.toggle_visual(),
            Action::Yank => self.yank(),
            Action::Put => self.put(),
            Action::Bold => self.toggle_style(|style| toggle(&mut style.font_weight, "bold")),
            Action::Italic => self.toggle_style(|style| toggle(&mut style.font_style, "italic")),
            Action::Underline => self.flip(Toggle::Underline),
            Action::Strike => self.flip(Toggle::Strike),
            Action::Indent(step) => self.indent(step),
            Action::Plain => self.write_style(None),
            Action::Next(forward) => self.step_match(forward),
            Action::Misspelt(forward) => self.step_misspelt(forward),
            Action::InsertLines(side) => self.cmd_insert(nav_dir(side)),
            Action::Escape => {
                self.anchor = None;
                // Escape puts the search away as well as the selection: a grid still marked with
                // yesterday's matches is a grid lying about what is in it.
                self.find = Find::default();
                self.status.clear();
                self.mode = Mode::Normal;
            }
        }
    }

    // --- spelling (`doc/spelling.md`, "In a spreadsheet") ---

    /// Attach what [`App::spelling`] says to the core. A document in a language there is no
    /// dictionary for is not checked, and says so rather than underlining every word.
    fn check_spelling(&mut self) {
        self.spelling_seen = self.redraw.edits();
        self.settled = false;
        self.misspelt_at = None;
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
    /// first words typed into a new sheet deciding it (`grind_spell::reguess`) — until the
    /// document has more words than a guess reads, past which it cannot change.
    fn reconsider_spelling(&mut self) {
        let edits = self.redraw.edits();
        if edits == self.spelling_seen || self.settled {
            return;
        }
        self.spelling_seen = edits;
        let Some(choice) = self.checked else {
            return;
        };
        if self.spelling != grind_spell::Setting::Automatic
            || !matches!(
                choice.source,
                grind_spell::Source::Guessed | grind_spell::Source::Default
            )
        {
            return;
        }
        let words = grind_core::spell::Spelled::sample(&*self.core).len();
        if grind_spell::reguess(&self.core, self.spelling, choice, words) {
            self.check_spelling();
        } else if words >= grind_core::spell::GUESS_SAMPLE {
            self.settled = true;
        }
    }

    /// `:set <key> [value]`, this pane following what it changed.
    fn cmd_set(&mut self, rest: &str) {
        self.status = crate::help::set_command(rest);
        if rest.trim_start().starts_with("spelling.spreadsheet ") {
            self.spelling = grind_spell::preference::load(grind_core::DocumentKind::Spreadsheet);
            self.check_spelling();
        }
    }

    /// `:spell` — which language, and why; `:spell auto|<lang>|off` chooses, for every
    /// spreadsheet from now on; `:spell ignore` and `:spell add` accept the misspelt word here,
    /// for this session or for good.
    fn cmd_spell(&mut self, arg: &str) {
        match arg {
            "" => {
                self.status = match self.checked {
                    Some(choice) => {
                        let wrong = self.core.misspellings(None, None).unwrap_or_default().len();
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
                    let kept = grind_spell::preference::save(
                        grind_core::DocumentKind::Spreadsheet,
                        setting,
                    );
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

    /// The misspelt word the cursor is on: the one `]` stopped on while the cursor is still in
    /// its cell, else the cell's first.
    fn misspelt_here(&self) -> Option<grind_sheet::Misspelling> {
        let here = |m: &grind_sheet::Misspelling| m.sheet == self.sheet && m.pos == self.active;
        if let Some(wrong) = self.misspelt_at.as_ref().filter(|m| here(m)) {
            return Some(wrong.clone());
        }
        self.core
            .misspellings(Some(self.sheet), Some((self.active, self.active)))
            .ok()?
            .into_iter()
            .next()
    }

    /// `]` / `[` — the cursor to the next or previous misspelt word in reading order, across
    /// every sheet and wrapping as `n` does, and what it might have been on the status line.
    fn step_misspelt(&mut self, forward: bool) {
        if self.checked.is_none() {
            tr!("spelling is off — :spell auto turns it on").clone_into(&mut self.status);
            return;
        }
        let all = self.core.misspellings(None, None).unwrap_or_default();
        if all.is_empty() {
            tr!("no misspelt words").clone_into(&mut self.status);
            return;
        }
        let key = |m: &grind_sheet::Misspelling| (m.sheet, m.pos.row, m.pos.col, m.offset);
        let here = match self.misspelt_here() {
            Some(m) => key(&m),
            // Off any misspelt word: just before this cell going forward, just after it back.
            None => (
                self.sheet,
                self.active.row,
                self.active.col,
                if forward { 0 } else { usize::MAX },
            ),
        };
        let on_word = self.misspelt_here().is_some();
        let at = if forward {
            all.iter()
                .position(|m| key(m) > here || (!on_word && key(m) == here))
                .unwrap_or(0)
        } else {
            all.iter()
                .rposition(|m| key(m) < here)
                .unwrap_or(all.len() - 1)
        };
        let wrong = all[at].clone();
        self.sheet = wrong.sheet;
        self.active = wrong.pos;
        self.anchor = None;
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
        self.misspelt_at = Some(wrong);
    }

    /// `:fix N` or `:fix word` — the misspelt word here replaced by the Nth suggestion `]`
    /// offered, or by the word given, one undo step (`App::correct`); the cell stays text.
    fn cmd_fix(&mut self, with: &str) {
        let Some(wrong) = self.misspelt_here() else {
            tr!("no misspelt word here — ] goes to the next").clone_into(&mut self.status);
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
        match self
            .core
            .correct(wrong.sheet, wrong.pos, wrong.offset, &wrong.word, &with)
        {
            Ok(_) => {
                self.misspelt_at = None;
                self.status = format!("{} \u{2192} {with}", wrong.word);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Accept the misspelt word here: for this session, and with `forever` in the person's own
    /// word list too (`grind_spell::personal`), which no document carries.
    fn accept_misspelt(&mut self, forever: bool) {
        let (Some(wrong), Some(speller)) = (self.misspelt_here(), self.speller.clone()) else {
            tr!("no misspelt word here — ] goes to the next").clone_into(&mut self.status);
            return;
        };
        speller.accept(&wrong.word);
        self.misspelt_at = None;
        self.status = if forever {
            match grind_spell::personal::add(&wrong.word) {
                Ok(path) => tr!(
                    "“{word}” added to {path}",
                    word = wrong.word,
                    path = path.display()
                ),
                Err(e) => tr!("could not add {word}: {why}", word = wrong.word, why = e),
            }
        } else {
            tr!("“{word}” ignored for this session", word = wrong.word)
        };
    }

    // --- find (`:find`, then `n` / `N`) ---

    /// Every cell `App::find` reports for `needle`, across every sheet, in reading order —
    /// each cell's input text, ignoring case (`grind_sheet::find` is why), so this pane and
    /// `grind sheet find` cannot disagree about what a match is.
    fn cmd_find(&mut self, needle: &str) {
        if needle.is_empty() {
            self.find = Find::default();
            tr!("find cleared").clone_into(&mut self.status);
            return;
        }
        let hits: Vec<(usize, Pos)> = match self.core.find(&Search::new(needle)) {
            Ok(hits) => hits.into_iter().map(|hit| (hit.sheet, hit.pos)).collect(),
            Err(e) => {
                self.status = e.to_string();
                return;
            }
        };
        // Start on the first hit at or after the cursor, so `:find` from halfway down a column
        // goes forwards like every other search anybody has ever used.
        let here = (self.sheet, self.active.row, self.active.col);
        let at = hits
            .iter()
            .position(|(s, p)| (*s, p.row, p.col) >= here)
            .unwrap_or(0);
        self.find = Find::new(needle, hits, at);
        if self.find.hits.is_empty() {
            self.status = tr!("no cell holds {text}", text = needle);
        } else {
            self.go_to_match();
            self.status = chrome::found(self.find.at + 1, self.find.hits.len());
        }
    }

    /// `:s/old/new/` — every cell holding `old`, across every sheet, as one undo step. Each
    /// changed cell is read back by the typing rule; a formula it would break is left alone and
    /// named in the status line rather than silently turned into text.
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
        // The last `:find`'s marks would be lying about a grid the replace just rewrote.
        self.find = Find::default();
        self.status = match self
            .core
            .replace(&Search::new(needle), with, RecalcMode::Document)
        {
            Ok(done) => match done.refused.first() {
                None if done.cells == 0 => tr!("no cell holds {text}", text = needle),
                None => tr_n!(
                    "replaced in {count} cell",
                    "replaced in {count} cells",
                    done.cells
                ),
                Some((hit, _)) => tr!(
                    "replaced in {count} cell(s); {refused} formula(s) would not parse and were left alone — first {cell}",
                    count = done.cells,
                    refused = done.refused.len(),
                    cell = hit.address()
                ),
            },
            Err(e) => e.to_string(),
        };
    }

    /// `n` / `N` — the next or previous match, wrapping round the ends the way vi's do.
    fn step_match(&mut self, forward: bool) {
        if !self.find.is_on() {
            self.status = if self.find.needle.is_empty() {
                tr!("nothing to step — :find <text> first").to_owned()
            } else {
                tr!("no cell holds {text}", text = self.find.needle)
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

    /// What made the error under a lone cursor, and where that is (`verbs::error_status`).
    fn error_cause(&self) -> Option<(String, usize, Pos)> {
        if self.anchor.is_some() {
            return None;
        }
        grind_sheet::verbs::error_status(&self.core, self.sheet, self.active)
    }

    /// `:cause` — the cursor to the cell that made the error under it.
    fn cmd_cause(&mut self) {
        match self.error_cause() {
            Some((_, sheet, pos)) => {
                self.sheet = sheet;
                self.active = pos;
            }
            None => tr!("no traced cause for this cell").clone_into(&mut self.status),
        }
    }

    /// Put the cursor on the match the search is currently on.
    fn go_to_match(&mut self) {
        if let Some((sheet, pos)) = self.find.hits.get(self.find.at).copied() {
            self.sheet = sheet;
            self.active = pos;
            self.anchor = None;
        }
    }

    /// Every row the document does not show: `App::hidden_rows` (the filter's) and
    /// `App::manually_hidden_rows` together. Columns have no filter, so `App::hidden_cols` is the
    /// whole answer there.
    fn folded_rows(&self) -> HashSet<u32> {
        let filtered = self.core.hidden_rows(self.sheet).unwrap_or_default();
        let by_hand = self
            .core
            .manually_hidden_rows(self.sheet)
            .unwrap_or_default();
        filtered.into_iter().chain(by_hand).collect()
    }

    fn folded_cols(&self) -> HashSet<u32> {
        self.core
            .hidden_cols(self.sheet)
            .unwrap_or_default()
            .into_iter()
            .collect()
    }

    /// Apply a motion, counted in the tracks the document shows. The hidden sets are read per
    /// keystroke, since a filter can change under the cursor (`:show`, an undo).
    fn go(&mut self, motion: Motion) {
        let extent = self.core.used_extent(self.sheet).unwrap_or((0, 0));
        let (rows, cols) = (self.folded_rows(), self.folded_cols());
        let folded = keymap::Folded {
            rows: &rows,
            cols: &cols,
        };
        let before = self.active;
        self.active = keymap::moved(self.active, motion, extent, self.visible_rows, folded);
        // A merge is one cell: a step leaves it from its far edge (`nav::through_merges`).
        // Not while a Visual selection is growing — its corner goes where the keys put it.
        if let (keymap::Motion::By(dir), None) = (motion, self.anchor) {
            use grind_sheet::nav;
            let dir = match dir {
                Dir::Left => nav::Dir::Left,
                Dir::Right => nav::Dir::Right,
                Dir::Up => nav::Dir::Up,
                Dir::Down => nav::Dir::Down,
            };
            let merges = nav::merges(&self.core, self.sheet);
            self.active = nav::through_merges(
                nav::Selection::at(before),
                nav::Selection::at(self.active),
                nav::Motion::By(dir),
                &merges,
            )
            .active;
        }
    }

    /// `w` `b` `}` `{` — jump to the next edge of the data: `grind_sheet::nav`'s rule over the
    /// occupied cells, the same Ctrl+arrow every window answers. Extends the selection in Visual
    /// mode, as a motion does.
    fn edge(&mut self, dir: Dir) {
        let extent = self.core.used_extent(self.sheet).unwrap_or((0, 0));
        let moved = nav::moved(
            nav::Selection {
                anchor: self.active,
                active: self.active,
            },
            nav::Motion::Edge(nav_dir(dir)),
            false,
            nav::Extent {
                rows: extent.0,
                cols: extent.1,
                page: self.visible_rows.max(1),
            },
            &nav::occupied(&self.core, self.sheet),
        );
        self.active = moved.active;
    }

    /// `V`, Ctrl+V, Ctrl+A — the whole row, the whole column, or everything the sheet uses, as a
    /// selection. A row or column is cut to the used part, as every verb over one is
    /// (`nav::target`), so a verb over a "whole" column never walks a million cells.
    fn select_extent(&mut self, rows: bool, cols: bool) {
        let (used_rows, used_cols) = self.core.used_extent(self.sheet).unwrap_or((0, 0));
        let last = Pos::new(used_rows.saturating_sub(1), used_cols.saturating_sub(1));
        let (anchor, active) = match (rows, cols) {
            (true, true) => (Pos::new(0, 0), last),
            (true, false) => (
                Pos::new(self.active.row, 0),
                Pos::new(self.active.row, last.col),
            ),
            _ => (
                Pos::new(0, self.active.col),
                Pos::new(last.row, self.active.col),
            ),
        };
        self.anchor = Some(anchor);
        self.active = active;
        self.mode = Mode::Visual;
        self.status.clear();
    }

    // --- the code view ---

    /// `:source` — show the document as its projection, the cursor on the active cell's line. A
    /// `:` command, this shell's rule for a mode (`:roles`, `:names`), since keys are vi's
    /// motions; any other key turns it off.
    fn cmd_source(&mut self) {
        let projection = self.core.project();
        // The address the *projection* spells this cell as: sheet-qualified, because two sheets
        // have an `A1` and the span map has to tell them apart. `a1::format` is the one place
        // that spelling is made, here as everywhere else.
        let here = self
            .core
            .sheet_name(self.sheet)
            .ok()
            .map(|name| grind_sheet::a1::format(Some(&name), self.active));
        self.code.open(&projection, here.as_deref());
        self.source = Some(projection);
    }

    /// `:lint` — check the document and show what it says about itself.
    fn cmd_lint(&mut self, hints: bool) {
        let report = self.core.lint(&grind_sheet::lint::Options {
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

    /// A key while the problems pane is open. Enter selects the cell the finding is about,
    /// through the same `locate` the code view uses — one answer to "what is this address".
    fn on_problems_key(&mut self, code: KeyCode) {
        let height = self.help_height();
        if let crate::problems::Nav::Chose(address) = self.problems.on_key(code, height) {
            match self.locate(&address) {
                Some((sheet, pos)) => {
                    self.sheet = sheet;
                    self.active = pos;
                    self.status = address;
                }
                None => {
                    self.status = tr!("{address}: nothing here can show that", address = address);
                }
            }
        }
    }

    /// A key while the code view is open. Moving the cursor selects the cell that line projects.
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
        if nav == crate::code::Nav::Moved
            && let Some(address) = self.code.address(&projection)
            && let Some((sheet, pos)) = self.locate(address)
        {
            self.sheet = sheet;
            self.active = pos;
            self.anchor = None;
        }
        self.source = Some(projection);
    }

    /// An address the span map handed back, resolved to a place in this document. A **sheet's own
    /// name** is checked first: a bare name is also a cell address (`Sheet1` parses as column
    /// `SHEET`, row 1), and `sheet Sales {` should open the sheet, at its top-left. Otherwise
    /// `a1::parse` and `a1::resolve`, as `:{address}` uses.
    fn locate(&self, address: &str) -> Option<(usize, Pos)> {
        if let Ok(sheet) = grind_sheet::a1::sheet(&self.core, address) {
            return Some((sheet, Pos::new(0, 0)));
        }
        let reference = grind_sheet::a1::parse(address).ok()?;
        let (sheet, start, _end) = grind_sheet::a1::resolve(&self.core, &reference).ok()?;
        Some((sheet, start))
    }

    // --- Visual mode ---

    fn toggle_visual(&mut self) {
        if let Mode::Visual = self.mode {
            self.anchor = None;
            self.mode = Mode::Normal;
        } else {
            self.anchor = Some(self.active);
            self.mode = Mode::Visual;
        }
        self.status.clear();
    }

    /// The selected rectangle — the active cell alone when nothing is being dragged out, so
    /// every verb over a range works in both modes and `x` means the same thing in each.
    fn rect(&self) -> (Pos, Pos) {
        let other = self.anchor.unwrap_or(self.active);
        (
            Pos::new(
                self.active.row.min(other.row),
                self.active.col.min(other.col),
            ),
            Pos::new(
                self.active.row.max(other.row),
                self.active.col.max(other.col),
            ),
        )
    }

    fn selected(&self, pos: Pos) -> bool {
        let (start, end) = self.rect();
        self.anchor.is_some()
            && (start.row..=end.row).contains(&pos.row)
            && (start.col..=end.col).contains(&pos.col)
    }

    fn leave_visual(&mut self) {
        self.anchor = None;
        self.mode = Mode::Normal;
    }

    // --- the register ---

    /// The selection as tab-separated text, in reading order: each cell's *input* text, so a
    /// formula yanks as a formula and `put` feeds it back to `App::enter_range` losslessly
    /// (`grind_sheet::clip`).
    fn yank(&mut self) {
        let (start, end) = self.rect();
        let out = grind_sheet::clip::rect_text(
            &self.core,
            self.sheet,
            start,
            end,
            CoreApp::input_text,
            "\n",
        );
        let rows =
            (self.core.shown_rows(self.sheet, start.row, end.row)).map_or(0, |rows| rows.len());
        let cells = rows * (end.col - start.col + 1) as usize;
        crate::app::copy_to_terminal(&out);
        self.register = out;
        self.leave_visual();
        self.status = tr_n!("yanked {count} cell", "yanked {count} cells", cells);
    }

    /// The register back, as a rectangle from the active cell.
    fn put(&mut self) {
        if self.register.is_empty() {
            tr!("nothing yanked").clone_into(&mut self.status);
            return;
        }
        self.put_text(&self.register.clone());
    }

    /// A paste from the terminal, which arrives whole: typed into the line being edited, its
    /// newlines as spaces, else put at the active cell as `p` puts the register.
    pub fn on_paste(&mut self, text: &str) {
        self.redraw.raise();
        let line = crate::app::one_line(text);
        let overlay = self.overlay_open();
        match &mut self.mode {
            Mode::Insert { buf, cursor } => {
                let chars: Vec<char> = line.chars().collect();
                let n = chars.len();
                buf.splice(*cursor..*cursor, chars);
                *cursor += n;
                self.point = None;
                self.refresh_assist();
            }
            Mode::Command { buf } => buf.push_str(&line),
            Mode::Normal | Mode::Visual if !overlay => {
                self.put_text(&crate::app::unix_lines(text));
            }
            _ => {}
        }
    }

    /// Whether a pane over the grid has the keys.
    fn overlay_open(&self) -> bool {
        self.help.is_open()
            || self.licences.is_open()
            || self.report.is_open()
            || self.properties.is_open()
            || self.chart_pane.is_open()
            || self.bar_pane.is_some()
            || self.date_pane.is_some()
            || self.charts.is_open()
            || self.code.is_open()
            || self.problems.is_open()
            || self.calculations.is_open()
            || self.dict.is_open()
            || self.rules.is_open()
            || self.explained.is_open()
            || self.traced.is_open()
            || self.functions.is_open()
            || self.offered.is_open()
    }

    /// Tab-separated rows as a rectangle from the active cell — one undo step, because
    /// `App::paste_shown` is one action.
    fn put_text(&mut self, text: &str) {
        // Display syntax back to ODF's (`grind_sheet::clip`) — without it a formula yanked here
        // was put back as `#NAME?`.
        let rows = grind_sheet::clip::parse_rows(text);
        match self
            .core
            .paste_shown(self.sheet, self.active, &rows, RecalcMode::Document)
        {
            Ok((outcome, _)) => {
                self.leave_visual();
                self.status = if let Some(note) = outcome.note(self.core.locale().as_ref()) {
                    note
                } else {
                    tr_n!("put {count} cell", "put {count} cells", outcome.cells)
                };
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:extend` — the selection continued down as far as the filled column beside it goes, a
    /// series where it defines one (`nav::fill_down_to`, `App::extend_shown`): the fill handle's
    /// double-click. `:extend B20` continues it to that cell, as dragging the handle there does.
    fn cmd_extend(&mut self, to: Option<&str>) {
        let (start, end) = self.rect();
        let to = match to {
            None => {
                let (rows, _) = self.core.used_extent(self.sheet).unwrap_or((0, 0));
                grind_sheet::nav::fill_down_to(
                    start,
                    end,
                    rows,
                    grind_sheet::nav::occupied(&self.core, self.sheet),
                )
            }
            Some(address) => grind_sheet::a1::parse(address)
                .and_then(|r| grind_sheet::a1::resolve(&self.core, &r))
                .ok()
                .map(|(_, at, _)| at),
        };
        let Some(to) = to else {
            tr!("nothing beside the selection to fill along; :extend B20 names where")
                .clone_into(&mut self.status);
            return;
        };
        match self
            .core
            .extend_shown(self.sheet, start, end, to, RecalcMode::Document)
        {
            Ok(outcome) => {
                self.anchor = Some(start);
                self.active = Pos::new(to.row.max(end.row), to.col.max(end.col));
                self.mode = Mode::Visual;
                self.status = tr_n!(
                    "filled {count} cell — u takes it back",
                    "filled {count} cells — u takes it back",
                    outcome.cells
                );
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:put-transposed` — the register with its rows as columns, at the active cell; `:put-add`
    /// and its three siblings — its numbers combined with the cells under the selection
    /// (`App::paste_operation_shown`), a whole row or column cut to the part in use.
    fn cmd_put_special(&mut self, operation: Option<grind_sheet::clip::Operation>) {
        if self.register.is_empty() {
            tr!("nothing yanked").clone_into(&mut self.status);
            return;
        }
        let rows = grind_sheet::clip::parse_rows(&self.register);
        let done = match operation {
            None => (self.core)
                .paste_shown(
                    self.sheet,
                    self.active,
                    &grind_sheet::clip::transpose(&rows),
                    RecalcMode::Document,
                )
                .map(|(outcome, _)| outcome),
            Some(operation) => {
                let used = self.core.used_extent(self.sheet).unwrap_or((0, 0));
                let selection = grind_sheet::nav::Selection {
                    anchor: self.anchor.unwrap_or(self.active),
                    active: self.active,
                };
                let (start, end) = grind_sheet::nav::target(selection, used);
                self.core.paste_operation_shown(
                    self.sheet,
                    start,
                    end,
                    &rows,
                    operation,
                    RecalcMode::Document,
                )
            }
        };
        match done {
            Ok(outcome) => {
                self.leave_visual();
                self.status = tr_n!(
                    "put {count} cell — u takes it back",
                    "put {count} cells — u takes it back",
                    outcome.cells
                );
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    // --- styling ---

    /// Read the active cell's style, change one field, write the whole rectangle. `App::set_style`
    /// replaces rather than merges, so "bold as well" is decided here, from the cell under the
    /// cursor.
    fn toggle_style(&mut self, change: impl Fn(&mut CellStyle)) {
        let mut style = self
            .core
            .style_at(self.sheet, self.active)
            .ok()
            .flatten()
            .unwrap_or_default();
        change(&mut style);
        self.write_style(Some(style));
    }

    /// One of `grind_sheet::format`'s toggles pressed over the selection, read off the active cell
    /// — any underline already there, `dotted` included, reads as on and is taken off.
    fn flip(&mut self, toggle: Toggle) {
        self.toggle_style(|style| *style = toggle.flipped(style).unwrap_or_default());
    }

    /// One indent level in or out over the selection (`format::indented`), read off the active
    /// cell — the terminal draws it in whole columns.
    fn indent(&mut self, step: i8) {
        self.toggle_style(|style| {
            *style = grind_sheet::format::indented(style, step).unwrap_or_default();
        });
    }

    /// `:rotate 45|up|down|none` — kept and saved; the terminal draws the text level.
    fn cmd_rotate(&mut self, words: &str) {
        let Some(degrees) = grind_sheet::format::rotation_from_words(words) else {
            self.status = tr!(
                "{word} is not an angle — :rotate 45|up|down|none",
                word = words.trim()
            );
            return;
        };
        let style = self
            .core
            .style_at(self.sheet, self.active)
            .ok()
            .flatten()
            .unwrap_or_default();
        self.write_style(grind_sheet::format::rotated(&style, degrees));
    }

    fn write_style(&mut self, style: Option<CellStyle>) {
        let (start, end) = self.rect();
        match self.core.style_shown(self.sheet, start, end, style) {
            Ok(cells) => {
                self.leave_visual();
                self.status = formatted(cells);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:group` — the thousands separator on over the selection, or off when the cursor's cell
    /// has it (`format::grouped`), starting from what the cell shows when it has no format.
    fn cmd_group(&mut self) {
        let current = self.core.format_at(self.sheet, self.active).ok().flatten();
        let shown = self
            .core
            .value_text(self.sheet, self.active)
            .unwrap_or_default();
        let shown = grind_sheet::format::decimals_shown(&shown, self.core.locale().as_ref());
        match grind_sheet::format::grouped(current.as_ref(), shown, None) {
            Some(format) => self.write_format(Some(format)),
            None => {
                tr!("only a number, a percentage or a currency has thousands to group")
                    .clone_into(&mut self.status);
            }
        }
    }

    fn write_format(&mut self, format: Option<numfmt::Format>) {
        let (start, end) = self.rect();
        match self.core.format_shown(self.sheet, start, end, format) {
            Ok(cells) => {
                self.leave_visual();
                self.status = formatted(cells);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Empty every cell in the selection — `App::enter` with nothing in it, which is what
    /// clearing *is*, over a rectangle so it lands as one undo step.
    fn clear_selection(&mut self) {
        let (start, end) = self.rect();
        match self.core.clear_shown(self.sheet, start, end) {
            Ok(cells) => {
                self.leave_visual();
                self.status = match cells {
                    0 => String::new(),
                    n => tr_n!("cleared {count} cell", "cleared {count} cells", n),
                };
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    fn begin_edit(&mut self, from_empty: bool) {
        let text = if from_empty {
            String::new()
        } else {
            self.core
                .input_text(self.sheet, self.active)
                .unwrap_or_default()
        };
        let buf: Vec<char> = text.chars().collect();
        let cursor = buf.len();
        self.status.clear();
        self.mode = Mode::Insert { buf, cursor };
        self.refresh_assist();
    }

    /// Undo, or with `back` false redo, and mark what came back.
    fn step_back(&mut self, back: bool) {
        let name = if back {
            self.core.undo_name()
        } else {
            self.core.redo_name()
        };
        let changed = if back {
            self.core.undo()
        } else {
            self.core.redo()
        };
        self.touched = self.core.touched().filter(|_| changed);
        let nothing = if back {
            tr!("nothing to undo")
        } else {
            tr!("nothing to redo")
        };
        self.report(nothing, changed);
        if let Some(name) = name.filter(|_| changed) {
            self.status = if back {
                tr!("undid {step}", step = name)
            } else {
                tr!("redid {step}", step = name)
            };
        }
    }

    fn report(&mut self, when_nothing_happened: &str, changed: bool) {
        self.status = if changed {
            String::new()
        } else {
            when_nothing_happened.to_owned()
        };
    }

    // --- Insert mode ---

    fn on_insert_key(&mut self, code: KeyCode) {
        if self.text_completion.is_some() && code == KeyCode::Tab {
            if let (Some(completion), Mode::Insert { buf, cursor }) =
                (self.text_completion.take(), &mut self.mode)
            {
                *buf = completion.chars().collect();
                *cursor = buf.len();
            }
            self.refresh_assist();
            return;
        }
        // A list of offers claims Tab, Up, Down and Escape while it is up; Enter still commits
        // (`super::assist`).
        if self.assist.is_offering() {
            match code {
                KeyCode::Tab => return self.accept_offer(),
                KeyCode::Down => return self.assist.step(1),
                KeyCode::Up => return self.assist.step(-1),
                KeyCode::Esc => return self.assist.dismiss(),
                _ => {}
            }
        }
        // Point mode: where a reference could go, an arrow points at a cell instead of moving the
        // caret — `grind_sheet::formula::assist::ref_eligible` decides, as in the GNOME and Mac
        // windows. While one is being pointed at the arrows keep moving it; anything else ends it.
        if matches!(
            code,
            KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down
        ) && self.point_at(code)
        {
            self.refresh_assist();
            return;
        }
        if code == KeyCode::F(4) {
            self.cycle_absolute();
            self.refresh_assist();
            return;
        }
        if !matches!(code, KeyCode::Enter) {
            self.point = None;
        }
        let Mode::Insert { buf, cursor } = &mut self.mode else {
            return;
        };
        match code {
            KeyCode::Char(c) => {
                buf.insert(*cursor, c);
                *cursor += 1;
            }
            KeyCode::Backspace if *cursor > 0 => {
                *cursor -= 1;
                buf.remove(*cursor);
            }
            KeyCode::Delete if *cursor < buf.len() => {
                buf.remove(*cursor);
            }
            KeyCode::Left => *cursor = cursor.saturating_sub(1),
            KeyCode::Right => *cursor = (*cursor + 1).min(buf.len()),
            KeyCode::Home => *cursor = 0,
            KeyCode::End => *cursor = buf.len(),
            // Esc cancels: the buffer is a staged edit, not the document itself, so there is
            // an honest "never happened" to go back to — unlike real vi.
            KeyCode::Esc => {
                self.status.clear();
                self.mode = Mode::Normal;
                self.point = None;
            }
            KeyCode::Enter => {
                self.point = None;
                self.commit_edit();
            }
            _ => {}
        }
        self.refresh_assist();
    }

    /// An arrow in Insert mode as point mode: start a reference one cell off the edited cell, or
    /// move the one being pointed at. `false` when a reference could not go here, and the arrow
    /// is the caret's.
    fn point_at(&mut self, code: KeyCode) -> bool {
        let Mode::Insert { buf, cursor } = &mut self.mode else {
            return false;
        };
        let text: String = buf.iter().collect();
        let caret = text
            .char_indices()
            .nth(*cursor)
            .map_or(text.len(), |(at, _)| at);
        let eligible = grind_sheet::formula::assist::ref_eligible(&text, caret);
        if self.point.is_none() && !eligible {
            return false;
        }
        let from = self.point.as_ref().map_or(self.active, |p| p.cell);
        let cell = match code {
            KeyCode::Up => Pos::new(from.row.saturating_sub(1), from.col),
            KeyCode::Down => Pos::new((from.row + 1).min(super::MAX_ROWS - 1), from.col),
            KeyCode::Left => Pos::new(from.row, from.col.saturating_sub(1)),
            _ => Pos::new(from.row, (from.col + 1).min(super::MAX_COLS - 1)),
        };
        let reference: Vec<char> = grind_sheet::a1::format(None, cell).chars().collect();
        let span = match &self.point {
            Some(p) => p.span.clone(),
            None => *cursor..*cursor,
        };
        let end = span.start + reference.len();
        buf.splice(span.clone(), reference);
        *cursor = end;
        self.point = Some(Pointing {
            span: span.start..end,
            cell,
        });
        true
    }

    /// F4: `B2` → `$B$2` → `B$2` → `$B2` → `B2`, on the reference being pointed at or the one
    /// under the caret.
    fn cycle_absolute(&mut self) {
        let Mode::Insert { buf, cursor } = &mut self.mode else {
            return;
        };
        let text: String = buf.iter().collect();
        let at = self.point.as_ref().map_or(*cursor, |p| p.span.end);
        let byte = |chars: usize| {
            text.char_indices()
                .nth(chars)
                .map_or(text.len(), |(b, _)| b)
        };
        let Some((span, replacement)) =
            grind_sheet::formula::assist::cycle_absolute(&text, byte(at))
        else {
            return;
        };
        let start = text[..span.start].chars().count();
        let end = start + text[span].chars().count();
        let replacement: Vec<char> = replacement.chars().collect();
        let placed = start..start + replacement.len();
        buf.splice(start..end, replacement);
        *cursor = placed.end;
        if let Some(point) = self.point.as_mut() {
            point.span = placed;
        }
    }

    /// Ask [`Assist`] what to offer for the buffer as it now stands — recomputed per keystroke,
    /// since a remembered completion goes stale when the caret moves.
    fn refresh_assist(&mut self) {
        let Mode::Insert { buf, cursor } = &self.mode else {
            self.assist.clear();
            self.text_completion = None;
            return;
        };
        let text: String = buf.iter().collect();
        self.text_completion = if text.starts_with('=') || *cursor != buf.len() {
            None
        } else {
            self.core.text_completion(self.sheet, self.active, &text)
        };
        // `assist` counts bytes and the buffer counts characters — one conversion, here.
        let caret = text
            .char_indices()
            .nth(*cursor)
            .map_or(text.len(), |(at, _)| at);
        let names: Vec<String> = self
            .core
            .names()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        self.assist.refresh(&text, caret, &names);
    }

    /// Tab: put the highlighted offer into the buffer, with the caret where its first argument
    /// goes.
    fn accept_offer(&mut self) {
        let Some((span, insert)) = self.assist.accept() else {
            return;
        };
        if let Mode::Insert { buf, cursor } = &mut self.mode {
            let text: String = buf.iter().collect();
            if span.end > text.len()
                || !text.is_char_boundary(span.start)
                || !text.is_char_boundary(span.end)
            {
                return;
            }
            *cursor = text[..span.start].chars().count() + insert.chars().count();
            *buf = format!("{}{}{}", &text[..span.start], insert, &text[span.end..])
                .chars()
                .collect();
        }
        self.refresh_assist();
    }

    /// Display form back to canonical — the one step between what the editor holds and what
    /// `App::enter` takes. A formula that will not parse, or a value the core rejects, does
    /// **not** commit: Insert stays open with the text intact, rather than storing `=SUM(B2` as
    /// text.
    fn commit_edit(&mut self) {
        let Mode::Insert { buf, .. } = &self.mode else {
            return;
        };
        let text: String = buf.iter().collect();
        let before = self
            .core
            .input_text(self.sheet, self.active)
            .unwrap_or_default();
        if before == text {
            self.status.clear();
        } else {
            let input = match display::to_input(&text) {
                Ok(input) => input,
                Err(e) => {
                    self.status = tr!("{what} (at character {at})", what = e.message, at = e.at);
                    return;
                }
            };
            match self
                .core
                .enter(self.sheet, self.active, &input, RecalcMode::Document)
            {
                Ok(outcome) => {
                    self.status = match outcome.recalc.filter(|r| r.spoiled > 0) {
                        Some(r) => not_recalculated(&r),
                        // `1.5` in a German document was read as one and a half: say so, `u`
                        // takes it back and `'1.5` keeps it text.
                        None => outcome
                            .note(self.core.locale().as_ref())
                            .unwrap_or_default(),
                    };
                }
                Err(e) => {
                    self.status = e.to_string();
                    return;
                }
            }
        }
        self.mode = Mode::Normal;
        // Enter walks down, matching the habit typing into a spreadsheet already has — down to
        // the next row that is *drawn*, like every other downward motion here.
        self.go(Motion::By(Dir::Down));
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
        self.command(cmd);
        if let Some(offer) = self.core.undo_offer() {
            self.status = tr!("{said} — u takes it back", said = offer.said);
        }
    }

    fn command(&mut self, cmd: &str) {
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
            "recalc" => self.cmd_recalc(),
            // `doc/view-modes.md`'s two overlays. Verbs rather than keys because they are
            // *modes*, and this shell's keys are vi's motions; `:roles` off is `:roles`
            // again, which is the whole of turning one off — nothing was written.
            "source" => self.cmd_source(),
            // The rules are the core's; `:lint hints` is `--hints`, off by default.
            "lint" => self.cmd_lint(false),
            "lint hints" | "lint!" => self.cmd_lint(true),
            "roles" => self.cmd_overlay("roles", |o| &mut o.roles),
            "names" => self.cmd_overlay("names", |o| &mut o.names),
            "findings" => self.cmd_overlay("findings", |o| &mut o.findings),
            "formulas" => {
                self.formulas = !self.formulas;
                self.status = if self.formulas {
                    tr!("formulas shown instead of their results — :formulas again puts them back")
                        .to_owned()
                } else {
                    tr!("results shown again").to_owned()
                };
            }
            "bold" => self.toggle_style(|style| toggle(&mut style.font_weight, "bold")),
            "italic" => self.toggle_style(|style| toggle(&mut style.font_style, "italic")),
            "underline" => self.flip(Toggle::Underline),
            "strike" => self.flip(Toggle::Strike),
            "indent" => self.indent(1),
            "outdent" => self.indent(-1),
            "wrap" => self.toggle_style(|style| toggle(&mut style.wrap, "wrap")),
            "border" => self.toggle_style(|style| {
                style.set_border(Some(grind_sheet::format::BORDER.to_owned()));
            }),
            "plain" => self.write_style(None),
            "general" => self.write_format(None),
            "group" => self.cmd_group(),
            "sheet-new" | "sheet-add" => self.cmd_sheet_add(),
            "sheet-delete" => self.cmd_sheet_delete(),
            "sheet-hide" => self.cmd_sheet_hide(),
            "freeze" => self.cmd_freeze(None),
            _ if let Some(rest) = cmd.strip_prefix("freeze ") => self.cmd_freeze(Some(rest.trim())),
            _ if let Some(rest) = cmd.strip_prefix("sheet-show ") => {
                self.cmd_sheet_show(rest.trim());
            }
            // A fill in the two directions anybody means one in. `App::fill_shown` replicates *one*
            // cell, so a selection several lines across is one call per line.
            "down" => self.cmd_fill(true),
            "right" => self.cmd_fill(false),
            "across" => self.cmd_across(),
            "value" => self.cmd_value(),
            "explain" => self.cmd_explain(),
            "dependencies" => self.cmd_dependencies(""),
            "dependencies!" => self.trace = None,
            _ if let Some(rest) = cmd.strip_prefix("dependencies ") => {
                self.cmd_dependencies(rest.trim());
            }
            "friendly" => self.cmd_friendly(),
            "functions" => self.cmd_functions(""),
            "calc" => self.cmd_calc(""),
            _ if let Some(rest) = cmd.strip_prefix("calc ") => self.cmd_calc(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("functions ") => self.cmd_functions(rest.trim()),
            "filter" => self.cmd_filter(),
            _ if let Some(rest) = cmd.strip_prefix("filter ") => self.cmd_keep(rest.trim()),
            // Conditional formatting (`doc/conditional-format.md` §4): what each look writes and
            // how the condition becomes ODF are `grind_sheet::rule`'s, shared with every shell.
            "rules" => self.cmd_rules(),
            "rule" => self.cmd_rule(""),
            "rule!" => self.cmd_unrule(""),
            _ if let Some(rest) = cmd.strip_prefix("rule ") => self.cmd_rule(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("rule! ") => self.cmd_unrule(rest.trim()),
            "normalize-locale" => self.cmd_normalize_locale(),
            "locale" => self.cmd_locale(None),
            _ if let Some(rest) = cmd.strip_prefix("locale ") => self.cmd_locale(Some(rest.trim())),
            "chart" | "chart new" => self.cmd_chart(""),
            "charts" => self.cmd_charts(),
            "chart preview" => self.cmd_chart_preview(""),
            _ if let Some(rest) = cmd.strip_prefix("chart new ") => self.cmd_chart(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("chart preview ") => {
                self.cmd_chart_preview(rest.trim());
            }
            "chart!" => self.cmd_unchart(),
            "chart here" => self.cmd_move_chart(),
            _ if let Some(path) = cmd.strip_prefix("chart export ") => {
                self.cmd_export_chart(path.trim());
            }
            _ if let Some(rest) = cmd.strip_prefix("chart ") => self.cmd_restyle_chart(rest.trim()),
            "yank-values" => self.cmd_yank_values(),
            "yank-format" => self.cmd_yank_format(),
            "put-format" => self.cmd_put_format(),
            "extend" => self.cmd_extend(None),
            _ if let Some(rest) = cmd.strip_prefix("extend ") => self.cmd_extend(Some(rest.trim())),
            "put-transposed" => self.cmd_put_special(None),
            "put-add" => self.cmd_put_special(Some(grind_sheet::clip::Operation::Add)),
            "put-subtract" => self.cmd_put_special(Some(grind_sheet::clip::Operation::Subtract)),
            "put-multiply" => self.cmd_put_special(Some(grind_sheet::clip::Operation::Multiply)),
            "put-divide" => self.cmd_put_special(Some(grind_sheet::clip::Operation::Divide)),
            "find" => self.cmd_find(""),
            "spell" => self.cmd_spell(""),
            _ if let Some(rest) = cmd.strip_prefix("spell ") => self.cmd_spell(rest.trim()),
            "dict" => crate::dict::open(&mut self.dict, None),
            _ if let Some(rest) = cmd.strip_prefix("dict ") => {
                self.status = crate::dict::command(rest.trim(), self.speller.as_deref());
            }
            _ if let Some(rest) = cmd.strip_prefix("fix ") => self.cmd_fix(rest.trim()),
            "total" => self.cmd_copy_total(),
            "cause" => self.cmd_cause(),
            "sum-below" => self.cmd_total_below(grind_sheet::inspect::Total::Sum),
            "count-below" => self.cmd_total_below(grind_sheet::inspect::Total::Count),
            "average-below" => self.cmd_total_below(grind_sheet::inspect::Total::Average),
            "sort" | "sort asc" => self.cmd_sort(false),
            "sort desc" => self.cmd_sort(true),
            "insert-rows" => self.cmd_insert(nav::Dir::Up),
            "insert-rows-below" => self.cmd_insert(nav::Dir::Down),
            "insert-cols" => self.cmd_insert(nav::Dir::Left),
            "insert-cols-right" => self.cmd_insert(nav::Dir::Right),
            "delete-rows" => self.cmd_delete(false),
            "delete-cols" => self.cmd_delete(true),
            "comment" => self.cmd_comment(),
            "comment!" => self.cmd_set_comment(""),
            "choose" => self.cmd_choose(),
            "today" => self.enter_day(grind_sheet::calendar::Day::today()),
            "date" => self.cmd_date(),
            "accept" => self.cmd_accept(),
            "data-bar" => self.cmd_data_bar(),
            "data-bar!" => self.cmd_set_data_bar(""),
            "accept!" => self.cmd_set_accept(""),
            "link" => self.cmd_link(),
            "link!" => self.cmd_set_link(""),
            "follow" => self.cmd_follow(),
            "merge" => self.cmd_merge(true),
            "unmerge" => self.cmd_merge(false),
            "hide" => self.cmd_hide(true, false),
            "hide rows" => self.cmd_hide(true, true),
            "show" => self.cmd_hide(false, false),
            "show rows" => self.cmd_hide(false, true),
            "width" | "width auto" => self.cmd_width(None),
            "fit" => self.cmd_fit(""),
            "fit rows" => self.cmd_fit("rows"),
            "fit all" => self.cmd_fit("all"),
            "fit open" => self.cmd_fit("open"),
            "fit keep" => self.cmd_fit("keep"),
            "height" | "height auto" => self.cmd_height(None),
            "name!" => self.cmd_unname(),
            "format-table" => self.cmd_table(""),
            _ if let Some(rest) = cmd.strip_prefix("comment ") => self.cmd_set_comment(rest),
            _ if let Some(rest) = cmd.strip_prefix("accept ") => self.cmd_set_accept(rest),
            _ if let Some(rest) = cmd.strip_prefix("data-bar ") => self.cmd_set_data_bar(rest),
            _ if let Some(rest) = cmd.strip_prefix("link ") => self.cmd_set_link(rest),
            _ if let Some(rest) = cmd.strip_prefix("align ") => self.cmd_align(rest.trim()),
            _ if cmd == "rotate" || cmd.starts_with("rotate ") => self.cmd_rotate(&cmd[6..]),
            _ if let Some(rest) = cmd.strip_prefix("color ") => self.cmd_color(rest.trim(), false),
            _ if let Some(rest) = cmd.strip_prefix("fill ") => self.cmd_color(rest.trim(), true),
            _ if let Some(rest) = cmd.strip_prefix("find ") => self.cmd_find(rest.trim()),
            // vi's substitution, the text half's own spelling of the same verb: every cell,
            // one undo step, because that is what `App::replace` is.
            _ if let Some(rest) = cmd.strip_prefix("s/") => self.cmd_substitute(rest),
            _ if let Some(rest) = cmd.strip_prefix("format ") => self.cmd_format(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("eval ") => self.cmd_eval(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("width ") => self.cmd_width(Some(rest.trim())),
            _ if let Some(rest) = cmd.strip_prefix("height ") => self.cmd_height(Some(rest.trim())),
            _ if let Some(rest) = cmd.strip_prefix("name ") => self.cmd_name(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("rename ") => self.cmd_rename_name(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("inline ") => self.cmd_inline_name(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("format-table ") => self.cmd_table(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("csv-in ") => self.cmd_csv_in(rest.trim()),
            _ if let Some(rest) = cmd.strip_prefix("csv-out ") => self.cmd_csv_out(rest.trim()),
            "pdf" => tr!("usage: :pdf [--anonymous | --without-properties] <file>")
                .clone_into(&mut self.status),
            _ if let Some(rest) = cmd.strip_prefix("pdf ") => {
                self.status = crate::paper::export(rest.trim(), |options| self.pdf(options));
            }
            "print" => {
                let name = self.document_name();
                self.status = crate::paper::print(&name, |options| self.pdf(options));
            }
            "print-range" => {
                self.say_printed(grind_sheet::verbs::toggle_print_range);
            }
            "print-repeat" => {
                self.say_printed(grind_sheet::verbs::toggle_print_repeat);
            }
            _ if let Some(rest) = cmd.strip_prefix("sheet-move ") => {
                self.cmd_sheet_move(rest.trim());
            }
            _ if let Some(rest) = cmd.strip_prefix("sheet-rename ") => {
                self.cmd_sheet_rename(rest.trim());
            }
            _ if let Some(rest) = cmd.strip_prefix("w ") => {
                self.cmd_write(Some(rest.trim()));
            }
            _ if let Some(rest) = cmd.strip_prefix("sheet ") => self.cmd_sheet(rest.trim()),
            // Anything else is a cell, a range or a defined name — vi's `:{line}` counterpart.
            _ => self.cmd_jump(cmd),
        }
    }

    /// `:down` / `:right` — replicate the selection's leading line across the rest, relative
    /// references shifted (`grind_sheet::verbs::fill`).
    fn cmd_fill(&mut self, down: bool) {
        self.status = match grind_sheet::verbs::fill(&self.core, self.sheet, self.selection(), down)
        {
            Ok(cells) => {
                self.leave_visual();
                tr_n!("filled {count} cell", "filled {count} cells", cells)
            }
            Err(why) => why,
        };
    }

    /// `:across` — the active cell into the whole selection, references shifted: one
    /// `App::fill_shown` and so one undo step, where `:down` and `:right` are one per line.
    fn cmd_across(&mut self) {
        let (start, end) = self.rect();
        // The cell the selection grew *from*: here the active cell is the end being dragged,
        // where every other shell's is the one that stays put.
        let source = self.anchor.unwrap_or(self.active);
        self.status =
            match self
                .core
                .fill_shown(self.sheet, source, start, end, RecalcMode::Document)
            {
                Ok(outcome) => tr_n!("filled {count} cell", "filled {count} cells", outcome.cells),
                Err(e) => e.to_string(),
            };
        self.leave_visual();
    }

    /// `:value` — every formula in the selection dropped, each cell keeping the value it last
    /// computed (`grind_sheet::verbs::formulas_to_values`, the Mac's and the browser's too).
    fn cmd_value(&mut self) {
        let (start, end) = self.rect();
        self.status =
            match grind_sheet::verbs::formulas_to_values(&self.core, self.sheet, start, end) {
                Ok(0) => tr!("no formula in the selection").to_owned(),
                Ok(n) => tr_n!(
                    "{count} formula is a plain value now — u takes it back",
                    "{count} formulas are plain values now — u takes each back",
                    n
                ),
                Err(e) => e.to_string(),
            };
        self.leave_visual();
    }

    /// `:chart` — a chart of the table the selection means (`grind_sheet::verbs::insert_chart`);
    /// `:chart new bar|line|pie|area` makes it that kind. A terminal draws no chart on the grid, so it
    /// is placed at a default column width and row height.
    fn cmd_chart(&mut self, kind: &str) {
        let Some(kind) = chart_kind(kind) else {
            self.status = not_a_kind(kind);
            return;
        };
        let (start, end) = self.rect();
        let (col_mm, row_mm) = (25.0, 5.0);
        self.status = match grind_sheet::verbs::insert_chart(
            &self.core,
            self.sheet,
            start,
            end,
            kind,
            |col, row| (f64::from(col) * col_mm, f64::from(row) * row_mm),
        ) {
            Ok(_) => tr!("a chart beside the table, drawn by the other windows — u takes it back")
                .to_owned(),
            Err(e) => e.to_string(),
        };
        self.leave_visual();
    }

    /// `:chart preview` — the chart `:chart` would insert for this selection, drawn in the same
    /// pane as `:charts` and not written (`verbs::preview_insert_chart`); `:chart preview pie`
    /// draws it as that kind, and says the command that inserts what was drawn.
    fn cmd_chart_preview(&mut self, kind: &str) {
        let Some(kind) = chart_kind(kind) else {
            self.status = not_a_kind(kind);
            return;
        };
        let (start, end) = self.rect();
        match grind_sheet::verbs::preview_insert_chart(&self.core, self.sheet, start, end, kind) {
            Ok((chart, data)) => {
                let insert = match kind {
                    Some(kind) => format!(":chart new {}", kind.name().to_lowercase()),
                    None => ":chart".to_owned(),
                };
                let mut text = tr!(
                    "Preview — not inserted yet; {command} inserts it, :chart preview bar|line|pie|area draws another kind\n\n",
                    command = insert
                );
                for line in super::chartview::lines(&chart, &data, 72) {
                    text.push_str(&line);
                    text.push('\n');
                }
                self.charts_text = text;
                self.charts.open();
            }
            Err(error) => self.status = error.to_string(),
        }
    }

    /// The rough page geometry this shell places a chart by — a column 25 mm, a row 5 mm —
    /// since a terminal cell has no size on paper. `:chart` and `:chart here` use it too.
    const COL_MM: f64 = 25.0;
    const ROW_MM: f64 = 5.0;

    /// The selected chart's index, if it is on the sheet showing and still exists.
    fn chart_now(&self) -> Option<usize> {
        let (sheet, index) = self.chart_selected?;
        let count = self
            .core
            .charts(self.sheet)
            .map_or(0, |charts| charts.len());
        (sheet == self.sheet && index < count).then_some(index)
    }

    /// The chart a chart command means: the selected one, else the sheet's last.
    fn chart_target(&self) -> Option<usize> {
        self.chart_now().or_else(|| {
            self.core
                .charts(self.sheet)
                .ok()
                .and_then(|charts| charts.len().checked_sub(1))
        })
    }

    /// `:charts` — the sheet's charts as a list, the selected one drawn in characters under it
    /// (`chartpane.rs`). Reads and shows until a key asks for a change.
    fn cmd_charts(&mut self) {
        match self.chart_target() {
            None => tr!("no chart on this sheet — :chart makes one").clone_into(&mut self.status),
            Some(index) => {
                self.chart_selected = Some((self.sheet, index));
                self.chart_pane.open(index);
            }
        }
    }

    /// The pane's rows — one per chart, what it is and where — and the selected chart drawn in
    /// characters, `width` wide.
    fn chart_pane_text(&self, width: usize) -> (Vec<String>, Vec<String>) {
        let charts = self.core.charts(self.sheet).unwrap_or_default();
        let mm = |length: &str| grind_sheet::style::length_mm(length).unwrap_or(0.0);
        let rows = charts
            .iter()
            .enumerate()
            .map(|(index, chart)| {
                let at = Pos::new(
                    (mm(&chart.y) / Self::ROW_MM) as u32,
                    (mm(&chart.x) / Self::COL_MM) as u32,
                );
                let title = chart
                    .title
                    .as_deref()
                    .filter(|title| !title.is_empty())
                    .map_or_default(|title| format!(" \u{201c}{title}\u{201d}"));
                format!(
                    " {}  {}{title} \u{b7} {:.1} \u{d7} {:.1} cm \u{b7} {}",
                    index + 1,
                    grind_core::said(chart.kind.name()),
                    mm(&chart.width) / 10.0,
                    mm(&chart.height) / 10.0,
                    grind_sheet::a1::format(None, at),
                )
            })
            .collect();
        let index = self.chart_pane.selected();
        let drawing = match (charts.get(index), self.core.chart_data(self.sheet, index)) {
            (Some(chart), Ok(data)) => super::chartview::lines(chart, &data, width.min(72)),
            (_, Err(error)) => vec![error.to_string()],
            _ => Vec::new(),
        };
        (rows, drawing)
    }

    /// A key in `:charts`, and what it asks done to the selected chart — each change one undo
    /// step, the pane left open on it so the next key can follow.
    fn on_chart_pane_key(&mut self, code: KeyCode) {
        use super::chartpane::Reply;
        let count = self
            .core
            .charts(self.sheet)
            .map_or(0, |charts| charts.len());
        let reply = self.chart_pane.on_key(code, count);
        let mm = |length: &str| grind_sheet::style::length_mm(length).unwrap_or(0.0);
        let chart = |index: usize| {
            self.core
                .charts(self.sheet)
                .ok()
                .and_then(|charts| charts.get(index).cloned())
        };
        match reply {
            Reply::Stay => self.chart_selected = Some((self.sheet, self.chart_pane.selected())),
            Reply::Close => {}
            Reply::Release => self.chart_selected = None,
            Reply::Delete(index) => {
                self.chart_selected = None;
                self.status = match self.core.remove_chart(self.sheet, index) {
                    Ok(()) => grind_sheet::chart_frame::deleted_sentence("u"),
                    Err(error) => error.to_string(),
                };
                match count.saturating_sub(1) {
                    0 => self.chart_pane.close(),
                    left => {
                        let at = index.min(left - 1);
                        self.chart_pane.open(at);
                        self.chart_selected = Some((self.sheet, at));
                    }
                }
            }
            Reply::Move(index) => {
                self.chart_selected = Some((self.sheet, index));
                self.cmd_move_chart();
            }
            Reply::Kind(index, kind) => {
                self.chart_selected = Some((self.sheet, index));
                self.status =
                    match grind_sheet::verbs::set_chart_kind(&self.core, self.sheet, index, kind) {
                        Ok(said) => tr!("{said} u takes it back", said = said),
                        Err(why) => why,
                    };
            }
            Reply::Change(index) => {
                self.chart_selected = Some((self.sheet, index));
                self.status = tr!(
                    "change it — {hint}",
                    hint = grind_core::said(grind_sheet::verbs::CHART_HINT)
                );
                self.mode = Mode::Command {
                    buf: "chart ".to_owned(),
                };
            }
            Reply::Nudge(index, dc, dr) => {
                let Some(chart) = chart(index) else { return };
                let x = (mm(&chart.x) + f64::from(dc) * Self::COL_MM).max(0.0);
                let y = (mm(&chart.y) + f64::from(dr) * Self::ROW_MM).max(0.0);
                let (x, y) = (
                    grind_sheet::style::mm_length(x),
                    grind_sheet::style::mm_length(y),
                );
                self.reshape(
                    index,
                    &x,
                    &y,
                    &chart.width,
                    &chart.height,
                    tr!("chart moved — u takes it back"),
                );
            }
            Reply::Scale(index, factor) => {
                let Some(chart) = chart(index) else { return };
                let side =
                    |length: &str| grind_sheet::style::mm_length((mm(length) * factor).max(10.0));
                let (w, h) = (side(&chart.width), side(&chart.height));
                let word = if factor > 1.0 {
                    tr!("chart bigger — u takes it back")
                } else {
                    tr!("chart smaller — u takes it back")
                };
                self.reshape(index, &chart.x, &chart.y, &w, &h, word);
            }
        }
    }

    fn reshape(&mut self, index: usize, x: &str, y: &str, w: &str, h: &str, said: &str) {
        self.status = match self.core.reshape_chart(self.sheet, index, x, y, w, h) {
            Ok(()) => said.to_owned(),
            Err(error) => error.to_string(),
        };
    }

    /// `:chart <words>` — the chart changed (the selected one, else the sheet's last)
    /// (`grind_sheet::verbs::restyle_chart`).
    fn cmd_restyle_chart(&mut self, words: &str) {
        self.status = match self.chart_target() {
            None => tr!("no chart on this sheet — :chart makes one").to_owned(),
            Some(index) => {
                match grind_sheet::verbs::restyle_chart(&self.core, self.sheet, index, words) {
                    Ok(said) => tr!("{said} u takes it back", said = said),
                    Err(why) => why,
                }
            }
        };
    }

    /// `:chart here` — the chart (the selected one, else the sheet's last) moved so its corner is
    /// the cursor's cell, its size kept (`verbs::move_chart`), over the same rough geometry
    /// `:chart` places one with.
    fn cmd_move_chart(&mut self) {
        self.status = match self.chart_target() {
            None => tr!("no chart on this sheet — :chart makes one").to_owned(),
            Some(index) => match grind_sheet::verbs::move_chart(
                &self.core,
                self.sheet,
                index,
                self.active,
                |col, row| (f64::from(col) * Self::COL_MM, f64::from(row) * Self::ROW_MM),
            ) {
                Ok(said) => tr!("{said} u takes it back", said = said),
                Err(why) => why,
            },
        };
    }

    /// `:chart export <path>` — the chart (the selected one, else the sheet's last) as a picture,
    /// SVG or PNG by the path's ending (`grind_print::export_chart`).
    fn cmd_export_chart(&mut self, path: &str) {
        self.status = match self.chart_target() {
            None => tr!("no chart on this sheet — :chart makes one").to_owned(),
            Some(index) => {
                let fonts = grind_print::Fonts::bundled();
                let written = grind_print::export_chart(&self.core, self.sheet, index, path, fonts)
                    .and_then(|bytes| {
                        grind_core::atomic::write(path, bytes).map_err(|e| format!("{path}: {e}"))
                    });
                match written {
                    Ok(()) => tr!("wrote {path}", path = path),
                    Err(why) => why,
                }
            }
        };
    }

    /// `:chart!` — the chart (the selected one, else the sheet's last) removed.
    fn cmd_unchart(&mut self) {
        self.status = match self.chart_target() {
            None => tr!("no chart on this sheet").to_owned(),
            Some(index) => {
                self.chart_selected = None;
                match self.core.remove_chart(self.sheet, index) {
                    Ok(()) => grind_sheet::chart_frame::deleted_sentence("u"),
                    Err(e) => e.to_string(),
                }
            }
        };
    }

    /// `:calc [text]` — every formula in the document (`App::calculations`, the GNOME window's
    /// *Find a Calculation*), filtered by a sheet, address, formula or function name, each row a
    /// jump to its cell.
    fn cmd_calc(&mut self, needle: &str) {
        let rows: Vec<crate::pick::Row> = self
            .core
            .calculations()
            .into_iter()
            .filter(|calc| calc.matches(needle))
            .map(|calc| crate::pick::Row {
                address: calc.address(),
                label: format!("{} = {}", calc.formula, calc.value),
                depth: 0,
            })
            .collect();
        self.calculations.open(tr!("Calculations"), rows, None);
    }

    /// `:rule <look> <condition>` — a conditional-format rule over the selection, written from
    /// its top-left cell: `:rule red =B2>100`. Added after every rule the sheet has.
    fn cmd_rule(&mut self, args: &str) {
        use grind_sheet::rule::{self, Look};
        let (word, condition) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
        let Some(look) = Look::from_word(word) else {
            let words: Vec<&str> = Look::ALL.iter().map(|look| look.word()).collect();
            self.status = tr!(
                "usage: :rule <{looks}> <condition>",
                looks = words.join("|")
            );
            return;
        };
        let (start, end) = self.rect();
        self.status = match rule::add_from_input(
            &self.core,
            self.sheet,
            &rule::range_hint(start, end),
            condition,
            look,
        ) {
            Ok((_, index)) => {
                self.leave_visual();
                tr!(
                    "rule {number} added — :rules lists them, u takes it back",
                    number = index + 1
                )
            }
            Err(e) => e,
        };
    }

    /// `:rule! [n]` — the sheet's rule `n` removed, or with no number every rule touching the
    /// selection.
    fn cmd_unrule(&mut self, number: &str) {
        let rules = self.core.rules(self.sheet).unwrap_or_default();
        if number.is_empty() {
            let (start, end) = self.rect();
            let kept: Vec<_> = rules
                .iter()
                .filter(|r| !r.touches(start, end))
                .cloned()
                .collect();
            let dropped = rules.len() - kept.len();
            self.status = match dropped {
                0 => tr!("no rule touches the selection").to_owned(),
                n => match self.core.set_rules(self.sheet, kept) {
                    Ok(()) => tr_n!(
                        "dropped {count} rule — u brings it back",
                        "dropped {count} rules — u brings them back",
                        n
                    ),
                    Err(e) => e.to_string(),
                },
            };
            self.leave_visual();
            return;
        }
        self.status = match number.parse::<usize>() {
            Ok(n) if (1..=rules.len()).contains(&n) => {
                match self.core.remove_rule(self.sheet, n - 1) {
                    Ok(_) => tr!("dropped rule {number} — u brings it back", number = n),
                    Err(e) => e.to_string(),
                }
            }
            _ => tr!("no rule {number} — :rules lists them", number = number),
        };
    }

    /// `:rules` — the sheet's conditional-format rules, numbered in the order they are tried,
    /// each row a jump to the range it covers.
    fn cmd_rules(&mut self) {
        use grind_sheet::rule;
        let rules = self.core.rules(self.sheet).unwrap_or_default();
        if rules.is_empty() {
            tr!("no rule on this sheet — :rule red =B2>100 makes one").clone_into(&mut self.status);
            return;
        }
        let rows = rules
            .iter()
            .enumerate()
            .map(|(index, r)| crate::pick::Row {
                address: r
                    .ranges
                    .first()
                    .map_or_default(|&(a, b)| rule::range_hint(a, b)),
                label: format!(
                    "{}  {}  {}  {}",
                    index + 1,
                    rule::ranges_text(r),
                    rule::condition_to_display(r),
                    rule::look_text(&r.style)
                ),
                depth: 0,
            })
            .collect();
        self.rules.open(tr!("Rules"), rows, None);
    }

    /// `:functions [text]` — every function grind implements, with its plain-English name and
    /// summary (the catalog `grind sheet functions --long` prints), in a list pane; Enter starts a
    /// formula in the active cell with the one chosen.
    fn cmd_functions(&mut self, filter: &str) {
        let wanted = filter.to_uppercase();
        let mut rows: Vec<crate::pick::Row> = grind_sheet::formula::funcs::catalog()
            .iter()
            .filter_map(|info| {
                let friendly = grind_sheet::formula::friendly::signature(info.name)
                    .map_or_else(|| info.name.to_owned(), |(head, _)| head);
                (info.name.to_uppercase().contains(&wanted)
                    || friendly.to_uppercase().contains(&wanted))
                .then(|| crate::pick::Row {
                    address: info.name.to_owned(),
                    label: format!(
                        "{friendly} \u{2014} {} ({})",
                        info.brief,
                        grind_sheet::formula::funcs::category(info)
                    ),
                    depth: 0,
                })
            })
            .collect();
        rows.sort_by(|a, b| a.address.cmp(&b.address));
        self.functions.open(tr!("Functions"), rows, None);
    }

    /// `:locale [tag]` — the document's own locale (`de-DE`, `fr`): how it spells its numbers and
    /// reads the ones typed into it, one undo step. With nothing it says what it is now; `none`
    /// takes it away. `App::set_locale`, `grind sheet locale`'s call.
    fn cmd_locale(&mut self, tag: Option<&str>) {
        let Some(tag) = tag else {
            self.status = match self.core.locale() {
                Some(locale) => tr!("locale {tag}", tag = locale.tag()),
                None => tr!("no locale of its own — :locale <tag> sets one").to_owned(),
            };
            return;
        };
        let typed = if tag == "none" { "" } else { tag };
        match grind_sheet::verbs::locale(typed) {
            Ok(locale) => {
                self.status = match self.core.set_locale(locale) {
                    Ok(()) => tr!("locale {tag} — u takes it back", tag = tag),
                    Err(e) => e.to_string(),
                }
            }
            Err(_) => self.status = tr!("not a locale: {tag} (a tag such as de-DE)", tag = tag),
        }
    }

    /// `:normalize-locale` — every number spelled the document's way, one undo step
    /// (`App::normalize_locale`, `grind sheet normalize-locale`'s call).
    fn cmd_normalize_locale(&mut self) {
        self.status = match self
            .core
            .normalize_locale(None, grind_sheet::RecalcMode::Document)
        {
            Ok(done) => done.sentence(self.core.locale().as_ref()),
            Err(e) => e.to_string(),
        };
    }

    /// `:explain` — the active cell's formula unfolded in plain words, one call a row, in a
    /// pane (`friendly::explain`, the Windows window's *Explain Formula* and the GNOME one's);
    /// presentation only, nothing parses back. Enter or Esc closes it.
    fn cmd_explain(&mut self) {
        let text = self
            .core
            .input_text(self.sheet, self.active)
            .unwrap_or_default();
        let address = grind_sheet::a1::format(None, self.active);
        match grind_sheet::formula::friendly::explain(&text) {
            Ok(words) if text.starts_with('=') => {
                let rows = words
                    .lines()
                    .map(|line| crate::pick::Row {
                        address: address.clone(),
                        label: line.to_owned(),
                        depth: 0,
                    })
                    .collect();
                self.explained
                    .open(&tr!("{address} explained", address = address), rows, None);
            }
            _ => self.status = tr!("{address} holds no formula to explain", address = address),
        }
    }

    /// `:dependencies [levels]` — what the active cell reads and what reads it, three levels deep
    /// unless told otherwise, each row a jump to its cell.
    fn cmd_dependencies(&mut self, levels: &str) {
        use crate::pick::Row;
        let depth = match levels {
            "" => 3,
            _ => match levels.parse::<usize>() {
                Ok(depth) if depth > 0 => depth,
                _ => {
                    self.status = tr!("{levels}: how many levels, as a number", levels = levels);
                    return;
                }
            },
        };
        let traced = self
            .core
            .dependencies(self.sheet, self.active, depth)
            .and_then(|found| {
                let here = self.core.sheet_name(self.sheet)?;
                Ok((found, grind_sheet::a1::format(Some(&here), self.active)))
            });
        let (found, here) = match traced {
            Ok(traced) => traced,
            Err(e) => {
                self.status = e.to_string();
                return;
            }
        };
        let Ok(lines) = found.lines(&self.core) else {
            return;
        };
        let row = |label: String, depth: usize| Row {
            address: here.clone(),
            label,
            depth,
        };
        let mut rows = Vec::new();
        for section in Section::ALL {
            let mut listed = lines
                .iter()
                .filter(|line| line.section == section)
                .peekable();
            if section != Section::Incomplete {
                rows.push(row(section.title().to_owned(), 0));
            }
            if listed.peek().is_none() && section != Section::Incomplete {
                rows.push(row(tr!("nothing").to_owned(), 1));
            }
            for line in listed {
                let label = match line.listed {
                    Listed::Reason => tr!("incomplete: {place}", place = line.place),
                    _ => line.label(),
                };
                let address = line.goes_to().unwrap_or(&here).to_owned();
                let depth = match section {
                    Section::Incomplete => 0,
                    Section::Reads | Section::ReadBy => line.depth + 1,
                };
                rows.push(Row {
                    address,
                    label,
                    depth,
                });
            }
        }
        let title = format!(
            "{} dependencies",
            grind_sheet::a1::format(None, self.active)
        );
        self.traced.open(&title, rows, None);
        self.trace = Some((self.sheet, self.active, depth));
    }

    /// What the grid marks for the trace that is on, asked of the core again so an edit shows.
    fn trace_marks(&self) -> Vec<(Area, Mark)> {
        self.trace
            .and_then(|(sheet, pos, depth)| self.core.dependencies(sheet, pos, depth).ok())
            .map_or_else(Vec::new, |found| found.marks(self.sheet))
    }

    /// `:friendly` — the formula line's plain-words reading turned off, or back on.
    fn cmd_friendly(&mut self) {
        self.friendly = !self.friendly;
        if self.friendly {
            tr!("formulas read in plain words at rest — :friendly again shows them as stored")
        } else {
            tr!("formulas shown as stored — :friendly again reads them in plain words")
        }
        .clone_into(&mut self.status);
    }

    /// `:filter` — an autofilter over the selection (or the table round one cell), or off again
    /// (`grind_sheet::Filter::over_selection`).
    fn cmd_filter(&mut self) {
        self.status =
            match grind_sheet::verbs::toggle_filter(&self.core, self.sheet, self.selection()) {
                Ok(true) => tr!("filter on").to_owned(),
                Ok(false) => tr!("filter off").to_owned(),
                Err(why) => why,
            };
        self.leave_visual();
    }

    /// `:filter <words>` — keep the values of the cursor's column that hold every word, or for
    /// `:filter > 5000` its numbers above it, as typing in a filter's list and pressing Enter does
    /// (`grind_sheet::filter::Picker`).
    fn cmd_keep(&mut self, words: &str) {
        if self.core.filter(self.sheet).ok().flatten().is_none() {
            self.cmd_filter();
        }
        let Some(filter) = self.core.filter(self.sheet).ok().flatten() else {
            return;
        };
        let col = self.active.col;
        if !(filter.start.col..=filter.end.col).contains(&col) {
            tr!("the cursor is not in a filtered column").clone_into(&mut self.status);
            return;
        }
        let field = col - filter.start.col;
        let kept = (self.core.filter_list(self.sheet, field)).and_then(|list| {
            let Some(mut picker) = list else {
                return Ok(0);
            };
            picker.search(words);
            let Some(next) = picker.apply() else {
                return Ok(0);
            };
            let all = picker.rows().count() + picker.unlisted();
            let kept = next.keep.get(&field).map_or(all, BTreeSet::len);
            self.core.set_filter(self.sheet, Some(next)).map(|()| kept)
        });
        self.status = match kept {
            Ok(0) => tr!("nothing in this column has “{words}”", words = words),
            Ok(n) => tr_n!("{count} value kept", "{count} values kept", n),
            Err(e) => e.to_string(),
        };
    }

    /// `:rename <old> <new>` — a defined name renamed, every formula and name that uses it
    /// following (`App::rename_name`, one undo step).
    fn cmd_rename_name(&mut self, args: &str) {
        let mut words = args.split_whitespace();
        let (Some(from), Some(to), None) = (words.next(), words.next(), words.next()) else {
            tr!("usage: :rename <old> <new>").clone_into(&mut self.status);
            return;
        };
        self.status = match self.core.rename_name(from, to) {
            Ok(n) => tr_n!(
                "{from} is {to} now — {count} use rewritten",
                "{from} is {to} now — {count} uses rewritten",
                n,
                from = from,
                to = to
            ),
            Err(e) => e.to_string(),
        };
    }

    /// `:inline <name>` — the name's definition written into every use, and the name dropped
    /// (`App::inline_name`, one undo step).
    fn cmd_inline_name(&mut self, name: &str) {
        self.status = match self.core.inline_name(name) {
            Ok(n) => tr_n!(
                "{name} inlined — {count} use rewritten",
                "{name} inlined — {count} uses rewritten",
                n,
                name = name
            ),
            Err(e) => e.to_string(),
        };
    }

    /// `:yank-values` — the selection as it is *shown* into the register, a formula's result
    /// rather than its source (`App::value_text`), for pasting somewhere that is not a sheet.
    fn cmd_yank_values(&mut self) {
        let (start, end) = self.rect();
        self.register = grind_sheet::clip::rect_text(
            &self.core,
            self.sheet,
            start,
            end,
            CoreApp::value_text,
            "\n",
        );
        crate::app::copy_to_terminal(&self.register);
        self.leave_visual();
        tr!("yanked the values as shown").clone_into(&mut self.status);
    }

    /// `:yank-format` — remember the selection, whose cell styles and number formats
    /// `:put-format` lays on another.
    fn cmd_yank_format(&mut self) {
        let (start, end) = self.rect();
        self.format_source = Some((self.sheet, start, end));
        self.leave_visual();
        tr!("yanked the look — :put-format lays it on a selection").clone_into(&mut self.status);
    }

    /// `:put-format` — the yanked look over the selection, repeated to fill it; one undo step.
    fn cmd_put_format(&mut self) {
        let Some(source) = self.format_source else {
            tr!(":yank-format first, on the cells whose look you want")
                .clone_into(&mut self.status);
            return;
        };
        let (start, end) = self.rect();
        self.status = match self
            .core
            .clone_formatting_shown(source, (self.sheet, start, end))
        {
            Ok(0) => tr!("already looks like that").to_owned(),
            Ok(n) => tr_n!(
                "{count} cell restyled — u takes it back",
                "{count} cells restyled — u takes it back",
                n
            ),
            Err(e) => e.to_string(),
        };
        self.leave_visual();
    }

    /// `:eval <formula>` — what it would come to, storing nothing. Display syntax, evaluated at
    /// the active cell, as `grind sheet eval` does.
    fn cmd_eval(&mut self, formula: &str) {
        self.status =
            match grind_sheet::verbs::evaluated(&self.core, self.sheet, self.active, formula) {
                Ok(value) => format!("{formula} \u{2192} {value}"),
                Err(why) => why,
            };
    }

    /// `:width [n|auto]` — how many terminal cells wide the selection's columns are drawn, written
    /// as an **ODF length** (`super::geom::length`) so every other client honours it. `auto`
    /// removes the width.
    fn cmd_width(&mut self, cells: Option<&str>) {
        let width = match cells {
            None | Some("auto" | "default") => None,
            Some(n) => match n.parse::<u16>() {
                Ok(n) if n > 0 => Some(geom::length(n)),
                _ => {
                    self.status = tr!("not a width in cells: {typed}", typed = n);
                    return;
                }
            },
        };
        let (start, end) = self.rect();
        match self
            .core
            .set_col_width(self.sheet, start.col..end.col + 1, width.clone())
        {
            Ok(changed) => {
                self.leave_visual();
                self.status = if let Some(length) = width {
                    tr_n!(
                        "{count} column at {length}",
                        "{count} columns at {length}",
                        changed,
                        length = length
                    )
                } else {
                    tr_n!(
                        "{count} column back to the default width",
                        "{count} columns back to the default width",
                        changed
                    )
                };
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:fit` — each selected column as wide as what it holds in terminal cells
    /// (`grind_sheet::fit::plan`), plus the separator; an empty column keeps its width. `:fit rows`
    /// gives the selected rows back to their content; `:fit all` fits every used column, and every
    /// row whose height cuts or wastes lines of its text. Each is one `App::fit`, one `u`.
    fn cmd_fit(&mut self, what: &str) {
        let (start, end) = self.rect();
        let cells = |tracks| {
            grind_sheet::fit::plan_drawn(&self.core, self.sheet, tracks, &crate::text::Cells, ROOM)
        };
        let plan = match what {
            "" => cells((
                grind_sheet::fit::columns_in_use(&self.core, self.sheet, start.col..end.col + 1),
                0..0,
            )),
            "rows" => {
                grind_sheet::fit::Plan::rows(&self.core, self.sheet, &(start.row..end.row + 1))
            }
            "all" => cells((
                grind_sheet::fit::all_columns(&self.core, self.sheet),
                0..u32::MAX,
            )),
            "open" => return self.toggle_fit_on_open(),
            "keep" => return self.keep_fit(),
            _ => {
                self.status = tr!(
                    ":fit takes rows, all, open or keep, not “{what}”",
                    what = what
                );
                return;
            }
        };
        match self.core.fit(self.sheet, plan) {
            Ok(n) => {
                self.leave_visual();
                self.status = tr_n!(
                    "{count} row or column fitted to its content",
                    "{count} rows and columns fitted to their content",
                    n
                );
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:fit open` — fit every document on opening, shown and not written, or stop; what is open
    /// now follows at once.
    fn toggle_fit_on_open(&mut self) {
        let on = !grind_sheet::fit::on_open();
        if let Err(why) = grind_sheet::fit::remember_on_open(on) {
            self.status = why;
            return;
        }
        if on {
            self.show_fit();
            tr!("fit on open: on — :fit keep writes these sizes").clone_into(&mut self.status);
        } else {
            for sheet in 0..self.core.sheet_count() {
                self.core.hide_fit(sheet);
            }
            tr!("fit on open: off — the document's own sizes").clone_into(&mut self.status);
        }
    }

    /// `:fit keep` — write the sizes `:fit open` shows, one `u` per sheet.
    fn keep_fit(&mut self) {
        let sheets = 0..self.core.sheet_count();
        if !sheets.clone().any(|sheet| self.core.shows_fit(sheet)) {
            tr!("no fitted sizes to keep: :fit open shows them").clone_into(&mut self.status);
            return;
        }
        for sheet in sheets {
            if let Err(e) = self.core.keep_fit(sheet) {
                self.status = e.to_string();
                return;
            }
        }
        tr!("kept the fitted sizes").clone_into(&mut self.status);
    }

    /// `:height [n]` — the row twin of [`App::cmd_width`], in terminal lines of a default row's
    /// height each.
    fn cmd_height(&mut self, cells: Option<&str>) {
        let height = match cells {
            None | Some("auto" | "default") => None,
            Some(n) => match n.parse::<u16>() {
                Ok(n) if n > 0 => Some(geom::row_length(n)),
                _ => {
                    self.status = tr!("not a height in cells: {typed}", typed = n);
                    return;
                }
            },
        };
        let (start, end) = self.rect();
        match self
            .core
            .set_row_height(self.sheet, start.row..end.row + 1, height.clone())
        {
            Ok(changed) => {
                self.leave_visual();
                self.status = if let Some(length) = height {
                    tr_n!(
                        "{count} row at {length}",
                        "{count} rows at {length}",
                        changed,
                        length = length
                    )
                } else {
                    tr_n!(
                        "{count} row back to the default height",
                        "{count} rows back to the default height",
                        changed
                    )
                };
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:sort` / `:sort desc` — the selection, or the table around the cursor, by the cursor's
    /// column, a heading row kept in place (`nav::sort`). One undo step.
    /// `:total` — the status line's sum (or count) into the register and the terminal's clipboard.
    fn cmd_copy_total(&mut self) {
        let (start, end) = self.rect();
        let Some(number) = grind_sheet::inspect::copied(&self.core, self.sheet, start, end) else {
            tr!("nothing in the selection to add up").clone_into(&mut self.status);
            return;
        };
        crate::app::copy_to_terminal(&number);
        self.leave_visual();
        self.status = tr!("yanked {number}", number = number);
        self.register = number;
    }

    /// `:sum-below`, `:count-below`, `:average-below` — each selected column's total in the row
    /// under the selection, one undo step.
    fn cmd_total_below(&mut self, total: grind_sheet::inspect::Total) {
        let (start, end) = self.rect();
        match grind_sheet::inspect::insert_below(&self.core, self.sheet, start, end, total) {
            Ok(Some(at)) => {
                self.leave_visual();
                self.active = at;
                self.status = tr!("{said} — u takes it back", said = total.label());
            }
            Ok(None) => tr!("nothing in the selection to add up").clone_into(&mut self.status),
            Err(e) => self.status = e.to_string(),
        }
    }

    fn cmd_sort(&mut self, descending: bool) {
        let selection = grind_sheet::nav::Selection {
            anchor: self.anchor.unwrap_or(self.active),
            active: self.active,
        };
        match grind_sheet::nav::sort(&self.core, self.sheet, selection, descending) {
            Ok(sorted) => {
                self.anchor = Some(sorted.anchor);
                self.active = sorted.active;
                self.mode = Mode::Visual;
                tr!("sorted — u takes it back").clone_into(&mut self.status);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// As many empty rows or columns as the selection spans, on `side` of it, the cursor moving to
    /// the first of them (`nav::insert`).
    fn cmd_insert(&mut self, side: nav::Dir) {
        let selection = nav::Selection {
            anchor: self.anchor.unwrap_or(self.active),
            active: self.active,
        };
        match nav::insert(&self.core, self.sheet, selection, side) {
            Ok(inserted) => {
                let (start, end) = inserted.rect();
                let cols = matches!(side, nav::Dir::Left | nav::Dir::Right);
                let count = if cols {
                    end.col - start.col + 1
                } else {
                    end.row - start.row + 1
                };
                self.lines_changed(true, cols, count, start);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:delete-rows` / `:delete-cols`: the rows or columns the selection spans, taken away.
    fn cmd_delete(&mut self, cols: bool) {
        let (start, end) = self.rect();
        let (count, done) = if cols {
            let count = end.col - start.col + 1;
            (count, self.core.delete_cols(self.sheet, start.col, count))
        } else {
            let count = end.row - start.row + 1;
            (count, self.core.delete_rows(self.sheet, start.row, count))
        };
        match done {
            Ok(()) => self.lines_changed(false, cols, count, start),
            Err(e) => self.status = e.to_string(),
        }
    }

    fn lines_changed(&mut self, inserted: bool, cols: bool, count: u32, at: Pos) {
        self.leave_visual();
        self.active = at;
        let count = count as usize;
        self.status = match (inserted, cols) {
            (true, false) => tr_n!(
                "inserted {count} row — u takes it back",
                "inserted {count} rows — u takes it back",
                count
            ),
            (true, true) => tr_n!(
                "inserted {count} column — u takes it back",
                "inserted {count} columns — u takes it back",
                count
            ),
            (false, false) => tr_n!(
                "deleted {count} row — u takes it back",
                "deleted {count} rows — u takes it back",
                count
            ),
            (false, true) => tr_n!(
                "deleted {count} column — u takes it back",
                "deleted {count} columns — u takes it back",
                count
            ),
        };
    }

    /// `:comment` — the comment on the active cell, whole.
    fn cmd_comment(&mut self) {
        self.status = match grind_sheet::verbs::comment_at(&self.core, self.sheet, self.active) {
            Some(comment) => comment.said().replace('\n', " \u{b7} "),
            None => tr!("No comment here — :comment <text> puts one").to_owned(),
        };
    }

    /// `:comment <text>` / `:comment!` — put a comment on the active cell or give the one there
    /// another text, or take it away.
    fn cmd_set_comment(&mut self, text: &str) {
        let said = grind_sheet::verbs::comment_on(&self.core, self.sheet, self.active, text);
        self.status = said.map_or_else(|e| e.to_string(), str::to_owned);
    }

    /// `:date` — a calendar on the active cell's date, or on today.
    fn cmd_date(&mut self) {
        let day = grind_sheet::calendar::opens_on(&self.core, self.sheet, self.active);
        self.date_pane = Some(day);
    }

    /// A key while the calendar has them. `false` when there is none.
    fn on_date_pane_key(&mut self, code: KeyCode) -> bool {
        use super::datepane::Nav;
        let Some(day) = &mut self.date_pane else {
            return false;
        };
        match super::datepane::on_key(day, code) {
            Nav::Stayed => {}
            Nav::Closed => self.date_pane = None,
            Nav::Chose(day) => {
                self.date_pane = None;
                self.enter_day(day);
            }
        }
        true
    }

    /// `day` typed into the active cell.
    fn enter_day(&mut self, day: grind_sheet::calendar::Day) {
        let input = day.iso();
        let entered = (self.core).enter(self.sheet, self.active, &input, RecalcMode::Document);
        self.status = entered.map_or_else(|e| e.to_string(), |_| String::new());
    }

    /// `:choose` — the entries the active cell's list offers, numbered, in a pane, or the calendar
    /// of a cell that holds a date.
    fn cmd_choose(&mut self) {
        use grind_sheet::calendar;
        let here = nav::Selection::at(self.active);
        if calendar::drops(&self.core, self.sheet, here) == calendar::Drop::Calendar {
            self.cmd_date();
            return;
        }
        let Some(at) = grind_sheet::validation::offered_at(&self.core, self.sheet, here) else {
            tr!("No list for this cell — :accept red, green gives it one")
                .clone_into(&mut self.status);
            return;
        };
        let now = self.core.input_text(self.sheet, at).unwrap_or_default();
        let choices = grind_sheet::validation::choices(&self.core, self.sheet, at);
        let current = choices.iter().position(|choice| choice.input == now);
        let current = current.map(|index| (index + 1).to_string());
        let rows = (choices.into_iter().enumerate())
            .map(|(index, choice)| crate::pick::Row {
                address: (index + 1).to_string(),
                label: choice.shown,
                depth: 0,
            })
            .collect();
        let title = tr!(
            "Entries for {cell}",
            cell = grind_sheet::a1::format(None, at)
        );
        self.offered.open(&title, rows, current.as_deref());
        self.offered.says(
            tr!("The cells of this list are empty."),
            tr!("Enter types it"),
        );
    }

    /// The entry of that number typed into the active cell.
    fn choose(&mut self, number: &str) {
        let choices = grind_sheet::validation::choices(&self.core, self.sheet, self.active);
        let index = number.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
        let Some(choice) = index.and_then(|index| choices.get(index)) else {
            return;
        };
        let input = &choice.input;
        let entered = (self.core).enter(self.sheet, self.active, input, RecalcMode::Document);
        self.status = match entered {
            Ok(_) => String::new(),
            Err(e) => e.to_string(),
        };
    }

    fn rule_cells(&self) -> nav::Selection {
        let (anchor, active) = self.rect();
        nav::Selection { anchor, active }
    }

    /// `:accept` — what may be typed into the selected cells.
    fn cmd_accept(&mut self) {
        let line =
            grind_sheet::validation::accepted_line(&self.core, self.sheet, self.rule_cells());
        self.status = if line.is_empty() {
            tr!("No rule here — :accept red, green or :accept 1..5 sets one").to_owned()
        } else {
            format!(":accept {line}")
        };
    }

    /// `:accept <line>` / `:accept!` — say what may be typed into the selected cells, or let them
    /// hold anything again.
    fn cmd_set_accept(&mut self, line: &str) {
        let selection = self.rule_cells();
        let said = grind_sheet::validation::accept(&self.core, self.sheet, selection, line);
        self.status = said.map_or_else(|e| e.to_string(), str::to_owned);
        self.leave_visual();
    }

    /// `:data-bar` — the bars of the selection's cells, in a pane beside them.
    fn cmd_data_bar(&mut self) {
        match grind_sheet::BarChoice::at(&self.core, self.sheet, self.rule_cells()) {
            Ok(choice) => self.bar_pane = Some(super::barpane::Bars::new(choice)),
            Err(why) => self.status = why.to_string(),
        }
    }

    /// A key while that pane has them. `false` when there is none.
    fn on_bar_pane_key(&mut self, code: KeyCode) -> bool {
        let Some(pane) = &mut self.bar_pane else {
            return false;
        };
        self.status.clear();
        if code == KeyCode::Char('e') {
            let buf = ["data-bar", &pane.words()].join(" ");
            self.mode = Mode::Command { buf };
            self.bar_pane = None;
            return true;
        }
        match pane.on_key(&self.core, code) {
            Ok(true) => {}
            Ok(false) => {
                self.bar_pane = None;
                self.leave_visual();
            }
            Err(why) => self.status = why.to_string(),
        }
        true
    }

    /// `:data-bar <line>` / `:data-bar!` — bars behind the selected numbers, changed bars, or none.
    fn cmd_set_data_bar(&mut self, line: &str) {
        let said = grind_sheet::set_bar_line(&self.core, self.sheet, self.rule_cells(), line);
        self.status = said.map_or_else(|e| e.to_string(), str::to_owned);
        self.leave_visual();
    }

    /// `:link` — where the active cell's text links to, whole.
    fn cmd_link(&mut self) {
        self.status = grind_sheet::verbs::link_at(&self.core, self.sheet, self.active)
            .unwrap_or_else(|| tr!("No link here — :link <address> puts one").to_owned());
    }

    /// `:link <address>` / `:link!` — make the active cell's text a link, or plain text again.
    fn cmd_set_link(&mut self, address: &str) {
        let said = grind_sheet::verbs::link_on(&self.core, self.sheet, self.active, address);
        self.status = said.map_or_else(|e| e.to_string(), str::to_owned);
    }

    /// `:follow` — to where the active cell's link goes. An address outside the document is said
    /// whole, for the terminal to open: grind in a terminal starts no program.
    fn cmd_follow(&mut self) {
        use grind_sheet::place::Goes;
        match grind_sheet::place::follow(&self.core, self.sheet, self.active) {
            None => tr!("No link here").clone_into(&mut self.status),
            Some(Err(why)) => self.status = why,
            Some(Ok(Goes::Out(address))) => self.status = address,
            Some(Ok(Goes::Here(sheet, selection))) => {
                self.sheet = sheet;
                self.active = selection.active;
                self.status.clear();
            }
        }
    }

    /// `:merge` / `:unmerge` — the selection into one cell, or every merge in it taken away, one
    /// undo step either way. What the covered cells held stays, out of sight.
    fn cmd_merge(&mut self, merge: bool) {
        let (start, end) = self.rect();
        let done = if merge {
            self.core
                .merge(self.sheet, start, end)
                .map(|_| tr!("merged — u takes it back").to_owned())
        } else {
            self.core
                .unmerge(self.sheet, start, end)
                .map(|n| tr_n!("unmerged {count} range", "unmerged {count} ranges", n))
        };
        match done {
            Ok(said) => {
                self.leave_visual();
                self.active = start;
                self.status = said;
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:hide` / `:show`, over the selection's columns — or its rows, with `rows` after the verb.
    /// Explicit rather than guessed: a rectangle covers both axes.
    fn cmd_hide(&mut self, hidden: bool, rows: bool) {
        let (start, end) = self.rect();
        let done = if rows {
            self.core
                .set_row_hidden(self.sheet, start.row..end.row + 1, hidden)
        } else {
            self.core
                .set_col_hidden(self.sheet, start.col..end.col + 1, hidden)
        };
        match done {
            Ok(changed) => {
                self.leave_visual();
                // Hiding the cursor's track would leave it somewhere invisible, so it steps onto
                // the next one that is shown.
                if hidden && !rows {
                    let folded = self.folded_cols();
                    let past = self.active.col.max(end.col + 1).min(super::MAX_COLS - 1);
                    self.active.col = keymap::shown(past, &folded, super::MAX_COLS - 1);
                }
                if hidden && rows {
                    let folded = self.folded_rows();
                    let past = self.active.row.max(end.row + 1).min(super::MAX_ROWS - 1);
                    self.active.row = keymap::shown(past, &folded, super::MAX_ROWS - 1);
                }
                self.status = match (hidden, rows) {
                    (true, true) => tr_n!(
                        "hid {count} row — u brings it back",
                        "hid {count} rows — u brings them back",
                        changed
                    ),
                    (true, false) => tr_n!(
                        "hid {count} column — u brings it back",
                        "hid {count} columns — u brings them back",
                        changed
                    ),
                    (false, true) => tr_n!(
                        "showed {count} row — u takes it back",
                        "showed {count} rows — u takes it back",
                        changed
                    ),
                    (false, false) => tr_n!(
                        "showed {count} column — u takes it back",
                        "showed {count} columns — u takes it back",
                        changed
                    ),
                };
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:name <name>` — define a name over the selection, stored as `a1::as_definition`'s
    /// absolute, sheet-qualified form.
    fn cmd_name(&mut self, name: &str) {
        if name.is_empty() {
            tr!("usage: :name <name>").clone_into(&mut self.status);
            return;
        }
        let (start, end) = self.rect();
        let sheet = self.core.sheet_name(self.sheet).unwrap_or_default();
        let reference = grind_sheet::a1::reference(Some(&sheet), start, end);
        match grind_sheet::a1::as_definition(&self.core, &reference)
            .and_then(|definition| self.core.set_name(name, &definition).map(|()| definition))
        {
            Ok(definition) => {
                self.leave_visual();
                self.status = format!("{name} = {definition}");
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:name!` — drop whichever name covers the selection exactly.
    fn cmd_unname(&mut self) {
        let (start, end) = self.rect();
        let sheet = self.core.sheet_name(self.sheet).unwrap_or_default();
        let reference = grind_sheet::a1::reference(Some(&sheet), start, end);
        let Ok(wanted) = grind_sheet::a1::as_definition(&self.core, &reference) else {
            tr!("no name here").clone_into(&mut self.status);
            return;
        };
        // Exactly, not overlapping: a name is a handle on one range, and dropping one because the
        // cursor happened to sit inside it would delete something nobody pointed at.
        let found = self
            .core
            .names()
            .into_iter()
            .find(|(_, expression)| *expression == wanted);
        match found {
            Some((name, _)) => {
                self.core.clear_name(&name);
                self.status = tr!("dropped {name} — u brings it back", name = name);
            }
            None => tr!("no name covers exactly this").clone_into(&mut self.status),
        }
    }

    /// `:format-table [--no-header] [--totals [FUNC]] [--name NAME]` — format the selection as a
    /// table: autofilter, banded rows, an optional totals row and a named range, in one undo step
    /// (`App::format_table`). `--totals` alone is a sum; a mistyped function is answered from
    /// `TotalsFunction::ids()`. A single cell expands to the used extent. There is no un-table —
    /// ODF keeps no table object — so undoing it later means `:name!` and restyling, as after
    /// LibreOffice's AutoFormat.
    fn cmd_table(&mut self, what: &str) {
        const USAGE: &str = grind_core::tr_later!(
            "usage: :format-table [--no-header] [--totals [FUNC]] [--name NAME]"
        );
        let mut header = true;
        let mut totals = None;
        let mut name = None;
        // Peekable because `--totals` takes an *optional* argument: the next word is its
        // function only when it is not another option, so `--totals --name x` still means a
        // sum, the same reading `grind sheet format-table --totals` has.
        let mut words = what.split_whitespace().peekable();
        while let Some(word) = words.next() {
            match word {
                "--no-header" => header = false,
                "--totals" => {
                    let named = words.next_if(|w| !w.starts_with("--"));
                    totals = match named {
                        Some(w) => match w.parse::<grind_sheet::TotalsFunction>() {
                            Ok(function) => Some(function),
                            Err(say) => {
                                self.status = say;
                                return;
                            }
                        },
                        None => Some(grind_sheet::TotalsFunction::Sum),
                    };
                }
                "--name" => {
                    if let Some(n) = words.next() {
                        name = Some(n.to_owned());
                    } else {
                        grind_core::said(USAGE).clone_into(&mut self.status);
                        return;
                    }
                }
                _ => {
                    self.status = tr!(
                        "{word}: unknown option — {usage}",
                        word = word,
                        usage = grind_core::said(USAGE)
                    );
                    return;
                }
            }
        }
        let (start, mut end) = self.rect();
        if start == end
            && let Ok((rows, cols)) = self.core.used_extent(self.sheet)
        {
            end = Pos::new(rows.saturating_sub(1), cols.saturating_sub(1));
        }
        if end.row <= start.row {
            tr!("select the rows to format, including their headings").clone_into(&mut self.status);
            return;
        }
        let options = grind_sheet::TableOptions {
            header,
            totals,
            name,
        };
        match self.core.format_table(self.sheet, start, end, options) {
            Ok(settled) => {
                self.leave_visual();
                self.status = tr!("formatted as table \"{name}\"", name = settled);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:csv-in <file>` — a CSV or TSV read in at the cursor, the delimiter sniffed from the
    /// content (`csv::Import::sniffed`).
    fn cmd_csv_in(&mut self, rest: &str) {
        // `:csv-in data.txt with delimiter=semicolon locale=de-DE trim` — the words after `with`
        // are `csv::Import::amended`'s, the same options `grind sheet import-csv` has as flags.
        let (path, words) = rest.split_once(" with ").unwrap_or((rest, ""));
        let path = path.trim();
        let text = match std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| grind_sheet::csv::decode(bytes).map_err(str::to_owned))
        {
            Ok(text) => text,
            Err(e) => {
                self.status = format!("{path}: {e}");
                return;
            }
        };
        let options = match grind_sheet::csv::Import::sniffed(&text).amended(words) {
            Ok(options) => options,
            Err(why) => {
                self.status = why;
                return;
            }
        };
        match self.core.import_csv(
            self.sheet,
            self.active,
            &text,
            &options,
            RecalcMode::Document,
        ) {
            Ok(outcome) => {
                let said = tr_n!(
                    "read {count} cell from {path}",
                    "read {count} cells from {path}",
                    outcome.cells,
                    path = path
                );
                self.status = outcome.noted(said, self.core.locale().as_ref());
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// The selected rectangle, or the active cell alone.
    fn selection(&self) -> nav::Selection {
        nav::Selection {
            anchor: self.anchor.unwrap_or(self.active),
            active: self.active,
        }
    }

    /// Change what the sheet prints by the selection, and say what `verb` says of it.
    fn say_printed(
        &mut self,
        verb: fn(&CoreApp, usize, nav::Selection) -> grind_sheet::Result<String>,
    ) {
        let said = verb(&self.core, self.sheet, self.selection());
        self.status = said.unwrap_or_else(|e| e.to_string());
    }

    /// What the file says it prints, as a PDF.
    fn pdf(
        &self,
        options: &grind_print::Options,
    ) -> Result<(Vec<u8>, grind_print::Report), String> {
        let fonts = grind_print::fonts_for_sheets(&self.core);
        grind_print::export_sheets(&self.core, fonts, options, None)
    }

    /// `:csv-out <file>` — the selection, or the whole used sheet. The name picks the dialect:
    /// `data.tsv` writes tabs (`Dialect::for_name`).
    fn cmd_csv_out(&mut self, path: &str) {
        let (start, end) = if self.anchor.is_some() {
            self.rect()
        } else {
            let (rows, cols) = self.core.used_extent(self.sheet).unwrap_or((0, 0));
            if rows == 0 || cols == 0 {
                (Pos::new(0, 0), Pos::new(0, 0))
            } else {
                (Pos::new(0, 0), Pos::new(rows - 1, cols - 1))
            }
        };
        let options = grind_sheet::csv::Export {
            dialect: grind_sheet::csv::Dialect::for_name(path),
            ..grind_sheet::csv::Export::default()
        };
        match self
            .core
            .export_csv(self.sheet, start, end, &options)
            .map_err(|e| e.to_string())
            .and_then(|text| grind_core::atomic::write(path, text).map_err(|e| e.to_string()))
        {
            Ok(()) => {
                self.leave_visual();
                self.status = tr!("wrote {path}", path = path);
            }
            Err(e) => self.status = e,
        }
    }

    /// Turn one of `doc/view-modes.md`'s overlays on or off, and say which — a terminal has
    /// no toolbar to show a mode is on, so the status line does it (§9 asks for an
    /// indication that is always visible, and here that is the only place there is).
    fn cmd_overlay(&mut self, what: &str, flag: fn(&mut grind_sheet::view::Overlays) -> &mut bool) {
        let on = flag(&mut self.overlays);
        *on = !*on;
        let on = *on;
        self.status = if on {
            tr!("{what} on — :{what} to turn it off", what = what)
        } else {
            tr!("{what} off", what = what)
        };
    }

    /// Write the document; whether it was written.
    fn cmd_write(&mut self, path: Option<&str>) -> bool {
        let Some(target) = path.map(PathBuf::from).or_else(|| self.path.clone()) else {
            self.status = match &self.imported {
                // An imported workbook has no path on purpose; name the one it would take.
                Some(name) => tr!("no file name — :w {name}", name = name),
                None => tr!("no file name").to_owned(),
            };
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
                self.imported = None;
                self.saved_at = self.redraw.edits();
                true
            }
            Err(e) => {
                self.status = e.to_string();
                false
            }
        }
    }

    /// `:new [sheet|text]` — an empty document in this terminal, of this pane's kind unless one is
    /// named. Replaces this pane, so unsaved work is refused unless the verb is `:new!`.
    fn cmd_new(&mut self, which: &str, force: bool) {
        let kind = match which {
            "" | "sheet" => grind_core::DocumentKind::Spreadsheet,
            "text" => grind_core::DocumentKind::Text,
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

    fn cmd_recalc(&mut self) {
        if self.deferring {
            self.recalc_asked = true;
            return;
        }
        match self.core.recalc() {
            Ok(r) => self.say_recalculated(&r),
            Err(e) => self.status = e.to_string(),
        }
    }

    fn say_recalculated(&mut self, r: &Recalc) {
        self.status = if r.spoiled > 0 {
            tr_n!(
                "recalculated — {count} cell this program cannot compute",
                "recalculated — {count} cells this program cannot compute",
                r.spoiled
            )
        } else {
            tr_n!(
                "{count} cell recalculated",
                "{count} cells recalculated",
                r.changed
            )
        };
    }

    /// The alignments a cell has, in ODF's own words — `start`/`end` rather than left/right.
    fn cmd_align(&mut self, how: &str) {
        let value = match how {
            "l" | "left" | "start" => Some("start"),
            "c" | "centre" | "center" => Some("center"),
            "r" | "right" | "end" => Some("end"),
            "" | "auto" | "default" => None,
            _ => {
                self.status = tr!("not an alignment: {how}", how = how);
                return;
            }
        };
        self.toggle_style(|style| style.align = value.map(str::to_owned));
    }

    /// A colour by the core's own palette name or an `#rrggbb` — the same vocabulary
    /// `sheet style --color` takes, so a word here and a swatch in a window are one attribute.
    fn cmd_color(&mut self, name: &str, background: bool) {
        let value = match name {
            "" | "none" | "default" => None,
            name => match grind_sheet::style::palette(name) {
                Some(hex) => Some(hex.to_owned()),
                None if name.starts_with('#') => Some(name.to_owned()),
                None => {
                    self.status = tr!("not a colour: {name}", name = name);
                    return;
                }
            },
        };
        self.toggle_style(|style| {
            if background {
                style.background.clone_from(&value);
            } else {
                style.color.clone_from(&value);
            }
        });
    }

    /// One of the number-format presets, in the core's vocabulary (`grind_sheet::numfmt::preset`);
    /// there are no format-code strings.
    fn cmd_format(&mut self, what: &str) {
        match parse_format(what) {
            Ok(format) => self.write_format(format),
            Err(message) => self.status = message,
        }
    }

    /// What the active cell would show under the `:format` being typed — `App::shown_as`, and
    /// nothing written. `None` while the words are not yet a format, or the cell shows nothing.
    fn format_sample(&self, typed: &str) -> Option<String> {
        let what = typed.strip_prefix("format")?.trim_start();
        let format = parse_format(what).ok()?;
        self.core
            .shown_as(self.sheet, self.active, format.as_ref())
            .ok()
            .filter(|shown| !shown.is_empty())
    }

    fn cmd_sheet_add(&mut self) {
        let name = self.core.fresh_sheet_name();
        match self.core.add_sheet(&name) {
            Ok(index) => {
                self.sheet = index;
                self.active = Pos::new(0, 0);
                self.top = Pos::new(0, 0);
                self.status = tr!("added {name}", name = name);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    fn cmd_sheet_rename(&mut self, name: &str) {
        // A rename carries every formula, named expression and chart range that named the old
        // sheet, in one undo step; saying how many tells the user `u` undoes all of it.
        match self.core.rename_sheet(self.sheet, name) {
            Ok(0) => self.status = tr!("renamed to {name}", name = name),
            Ok(rewritten) => {
                self.status = tr_n!(
                    "renamed to {name} — {count} reference rewritten, u undoes all",
                    "renamed to {name} — {count} references rewritten, u undoes all",
                    rewritten,
                    name = name
                );
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:sheet-move 1` — this sheet to that place among the tabs, counting from 1.
    fn cmd_sheet_move(&mut self, place: &str) {
        let count = self.core.sheet_count();
        let Some(to) = place.parse::<usize>().ok().and_then(|n| n.checked_sub(1)) else {
            self.status = tr!("a place among the {count} sheets, from 1", count = count);
            return;
        };
        match self.core.move_sheet(self.sheet, to) {
            Ok(()) => {
                self.sheet = to;
                self.status = tr!("moved to place {place} — u moves it back", place = place);
            }
            Err(_) => self.status = tr!("there are {count} sheets", count = count),
        }
    }

    fn cmd_sheet_delete(&mut self) {
        let name = self.core.sheet_name(self.sheet).unwrap_or_default();
        match self.core.remove_sheet(self.sheet) {
            Ok(()) => {
                self.sheet = self.sheet.saturating_sub(1);
                self.active = Pos::new(0, 0);
                self.top = Pos::new(0, 0);
                self.status = tr!("deleted {name} — u brings it back", name = name);
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:sheet-hide` — this sheet loses its tab, and the cursor goes to the nearest one shown.
    fn cmd_sheet_hide(&mut self) {
        let name = self.core.sheet_name(self.sheet).unwrap_or_default();
        match self.core.set_sheet_hidden(self.sheet, true) {
            Ok(()) => {
                let shown = |i: &usize| !self.core.sheet_hidden(*i).unwrap_or(true);
                self.sheet = (self.sheet + 1..self.core.sheet_count())
                    .find(shown)
                    .or_else(|| (0..self.sheet).rev().find(shown))
                    .unwrap_or(0);
                self.active = Pos::new(0, 0);
                self.top = Pos::new(0, 0);
                self.status = tr!(
                    "hid {name} — :sheet-show {name} brings it back",
                    name = name
                );
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:sheet-show <name>` — a hidden sheet gets its tab back, and is shown.
    fn cmd_sheet_show(&mut self, name: &str) {
        let shown = grind_sheet::a1::sheet(&self.core, name)
            .and_then(|sheet| self.core.set_sheet_hidden(sheet, false).map(|()| sheet));
        match shown {
            Ok(sheet) => {
                self.sheet = sheet;
                self.active = Pos::new(0, 0);
                self.top = Pos::new(0, 0);
                self.status.clear();
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// `:freeze` — the rows above the cursor and the columns left of it stay put, or, on a
    /// sheet with a freeze, nothing does; `:freeze N` freezes `N` rows.
    fn cmd_freeze(&mut self, arg: Option<&str>) {
        let frozen = match arg.map(str::parse::<u32>) {
            None => grind_sheet::verbs::toggle_freeze(&self.core, self.sheet, self.active),
            Some(Ok(rows)) => (self.core.frozen(self.sheet))
                .and_then(|(_, cols)| {
                    self.core.set_frozen(self.sheet, rows, cols)?;
                    Ok((rows, cols))
                })
                .map_err(|e| e.to_string()),
            Some(Err(_)) => Err(tr!("usage: :freeze [rows]").to_owned()),
        };
        self.status = match frozen {
            Ok((0, 0)) => tr!("unfrozen").to_owned(),
            Ok((rows, cols)) => tr!(
                "frozen: rows {rows}, columns {columns}",
                rows = rows,
                columns = cols
            ),
            Err(why) => why,
        };
    }

    fn cmd_sheet(&mut self, target: &str) {
        let found = match target.parse::<usize>() {
            Ok(n) if n >= 1 && n <= self.core.sheet_count() => Some(n - 1),
            Ok(_) => None,
            Err(_) => grind_sheet::a1::sheet(&self.core, target).ok(),
        };
        match found {
            Some(i) => {
                self.sheet = i;
                self.active = Pos::new(0, 0);
                self.top = Pos::new(0, 0);
                self.status.clear();
            }
            None => self.status = tr!("no such sheet: {name}", name = target),
        }
    }

    /// `:{address}` — vi's `:{line}`, over the three things a place can be called. **A defined
    /// name is tried first**: `tax_rate` could parse as a cell address (`Sheet1` is column
    /// `SHEET`, row 1), and a name must win or naming a range would make it unreachable.
    fn cmd_jump(&mut self, addr: &str) {
        if let Some((_, expression)) = self
            .core
            .names()
            .into_iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(addr))
            && let Ok((sheet, start, _end)) = grind_sheet::a1::parse_bracketed(&expression)
                .and_then(|reference| grind_sheet::a1::resolve(&self.core, &reference))
        {
            self.sheet = sheet;
            self.active = start;
            self.status = format!("{addr} \u{2014} {expression}");
            return;
        }
        let here = self.sheet;
        match grind_sheet::a1::parse(addr)
            .and_then(|r| grind_sheet::a1::resolve_in(&self.core, here, &r))
        {
            Ok((sheet, start, _end)) => {
                self.sheet = sheet;
                self.active = start;
                self.status.clear();
            }
            Err(e) => self.status = tr!("not a command or address: {why}", why = e),
        }
    }

    // --- Rendering ---

    /// Scroll just far enough to keep the active cell on screen, one axis at a time, through
    /// [`super::geom`]: columns differ in width and a hidden row is not a row.
    ///
    /// `frozen` is how many rows and columns stay put: the view scrolls in the rows and the width
    /// they leave, and never onto them.
    fn follow_cursor(
        &mut self,
        tracks: &Tracks,
        hidden: &HashSet<u32>,
        (rows, room): (u32, u16),
        frozen: (u32, u32),
    ) {
        // The cell being pointed at is brought into sight, or pointing below the fold is typing
        // blind; otherwise it is the active one.
        let at = self.point.as_ref().map_or(self.active, |p| p.cell);
        let top = Pos::new(self.top.row.max(frozen.0), self.top.col.max(frozen.1));
        self.top.row = if at.row < frozen.0 {
            top.row
        } else {
            geom::follow_row(hidden, top.row, at.row, rows, super::MAX_ROWS).max(frozen.0)
        };
        self.top.col = if at.col < frozen.1 {
            top.col
        } else {
            geom::follow(tracks, top.col, at.col, room, super::MAX_COLS).max(frozen.1)
        };
    }

    /// What a title calls the document: its file's **name**, not the whole path, which pushed a
    /// pane's own word off its border. An imported workbook goes by the name `:w` would give it.
    fn document_name(&self) -> String {
        match (&self.path, &self.imported) {
            (None, Some(imported)) => chrome::file_name(Some(Path::new(imported))),
            (path, _) => chrome::file_name(path.as_deref()),
        }
    }

    /// Where the selection is and what it adds up to — the status bar's right end. The numbers are
    /// `grind_sheet::summary`'s, over [`grind_sheet::App::preview`], so they agree with a cell
    /// holding `=SUM(...)`; the spelling is the terminal's: `Avg`, four decimals, and a single
    /// cell saying where it is, since there is no name box.
    fn selection_summary(&self) -> String {
        use grind_sheet::a1::format as spell;
        let (start, end) = self.rect();
        if start == end {
            return spell(None, start);
        }
        let address = format!("{}:{}", spell(None, start), spell(None, end));
        let Some(summary) = grind_sheet::inspect::summarise(&self.core, self.sheet, start, end)
        else {
            return address;
        };
        let mut parts = vec![address];
        if let Some((sum, _)) = summary.totals {
            parts.push(tr!("Sum {number}", number = show(&self.core, sum)));
        }
        parts.push(tr!(
            "Count {number}",
            number = show(&self.core, summary.count)
        ));
        if let Some((_, average)) = summary.totals {
            parts.push(tr!("Avg {number}", number = show(&self.core, average)));
        }
        parts.join("  \u{00b7}  ")
    }

    /// How tall the help pane is, for the page keys — the whole window, which is what it
    /// takes when it is open.
    fn help_height(&self) -> usize {
        self.help_height.max(1)
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        self.reconsider_spelling();
        let area = frame.area();
        self.help_height = usize::from(area.height);
        if self.help.is_open() {
            self.help.draw(frame, area, &crate::sheet::help());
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
        // Wherever the cursor landed inside a merge — a jump, a search, a go-to — it is on the
        // merge, which is to say on its top-left cell. A Visual corner is left where it was.
        if self.anchor.is_none()
            && !matches!(self.mode, Mode::Insert { .. })
            && let Ok(Some((anchor, _))) = self.core.merge_at(self.sheet, self.active)
        {
            self.active = anchor;
        }
        if self.chart_pane.is_open() {
            let (rows, drawing) = self.chart_pane_text(usize::from(area.width.saturating_sub(4)));
            self.chart_pane.draw(frame, area, &rows, &drawing);
            return;
        }
        if self.charts.is_open() {
            self.charts.draw_titled(
                frame,
                area,
                &self.charts_text,
                tr!(" chart preview — j/k scroll "),
            );
            return;
        }
        if self.problems.is_open() {
            let title = self.document_name();
            self.problems.draw(frame, area, &title);
            return;
        }
        if self.offered.is_open() {
            self.offered
                .draw(frame, area, tr!("This cell has no list."));
            return;
        }
        if self.functions.is_open() {
            self.functions
                .draw(frame, area, tr!("No function is called that."));
            return;
        }
        if self.calculations.is_open() {
            self.calculations
                .draw(frame, area, tr!("This document has no calculations."));
            return;
        }
        if self.dict.is_open() {
            self.dict
                .draw(frame, area, tr!("This document has no words."));
            return;
        }
        if self.rules.is_open() {
            self.rules
                .draw(frame, area, tr!("This document has no rules."));
            return;
        }
        if self.traced.is_open() {
            self.traced
                .draw(frame, area, tr!("Nothing depends on this cell."));
            return;
        }
        if self.explained.is_open() {
            self.explained
                .draw(frame, area, tr!("There is no formula to explain."));
            return;
        }
        if let Some(projection) = self.source.take() {
            let title = self.document_name();
            self.code.draw(frame, area, &projection, &title);
            self.source = Some(projection);
            return;
        }
        // The completion band takes a row only while it has something to say, so a document
        // being read is never a row shorter than one being edited.
        let band = matches!(self.mode, Mode::Insert { .. })
            && (super::assist::showing(&self.assist) || self.text_completion.is_some());
        let [
            title_area,
            col_header_area,
            grid_area,
            formula_area,
            assist_area,
            status_area,
        ] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(u16::from(band)),
            Constraint::Length(1),
        ])
        .areas(area);

        // The document's own geometry, read fresh every frame like everything else here.
        let tracks = Tracks::new(
            self.core.col_widths(self.sheet).unwrap_or_default(),
            self.core.hidden_cols(self.sheet).unwrap_or_default(),
        );
        // Filtered *and* manually hidden — `folded_rows` unions the two, because the core does
        // not. A row the document says is not there is drawn as a fold rather than as a gap, and
        // it is the same set the motions step over, so the cursor cannot land on one.
        let hidden = self.folded_rows();

        let room = grid_area.width.saturating_sub(ROW_HEADER_WIDTH);
        let visible_rows = u32::from(grid_area.height).max(1);
        self.visible_rows = visible_rows;
        self.grid_width = room;
        // Frozen rows and columns are drawn first, whatever the scroll; the rest scroll in what
        // they leave.
        let (frozen_rows, frozen_cols) = self.core.frozen(self.sheet).unwrap_or_default();
        let frozen_part = if frozen_cols > 0 {
            geom::columns(&tracks, 0, room, frozen_cols)
        } else {
            Vec::new()
        };
        let frozen_w: u16 = frozen_part.iter().map(|(_, width)| *width).sum();
        let frozen_lines = geom::rows(&hidden, 0, visible_rows, frozen_rows);
        let scroll_room = room.saturating_sub(frozen_w).max(1);
        let scroll_rows = visible_rows
            .saturating_sub(frozen_lines.len() as u32)
            .max(1);
        self.follow_cursor(
            &tracks,
            &hidden,
            (scroll_rows, scroll_room),
            (frozen_rows, frozen_cols),
        );

        let mut cols = frozen_part;
        if frozen_w < room {
            cols.extend(geom::columns(
                &tracks,
                self.top.col,
                scroll_room,
                super::MAX_COLS,
            ));
        }
        let last_col = cols
            .last()
            .map_or(self.top.col + 1, |(col, _)| (col + 1).max(self.top.col));

        // A row takes the lines of its own height, or of its tallest wrapped cell, so the rows drawn
        // are those whose lines fit, and the view moves on until the cursor's row is one of them.
        let heights: std::collections::HashMap<u32, String> = self
            .core
            .row_heights(self.sheet)
            .unwrap_or_default()
            .into_iter()
            .collect();
        let at = self.point.as_ref().map_or(self.active, |p| p.cell).row;
        let (rows, viewport) = loop {
            let mut rows = frozen_lines.clone();
            rows.extend(geom::rows(
                &hidden,
                self.top.row,
                scroll_rows,
                super::MAX_ROWS,
            ));
            let last_row = rows
                .last()
                .map_or(self.top.row + 1, |row| (row + 1).max(self.top.row));
            // The frozen tracks and the ones scrolled to, which are not one rectangle.
            let spans = |frozen: u32, top: u32, last: u32| {
                [0..frozen, top..last]
                    .into_iter()
                    .filter(|span| !span.is_empty())
                    .collect::<Vec<_>>()
            };
            let viewport = self
                .core
                .get_viewports(
                    self.sheet,
                    &spans(frozen_rows, self.top.row, last_row),
                    &spans(frozen_cols, self.top.col, last_col),
                    self.overlays,
                )
                .ok();
            let rows = fitted(&rows, viewport.as_ref(), &cols, &heights, visible_rows);
            let next = rows
                .iter()
                .map(|(row, _)| *row)
                .find(|row| *row > self.top.row);
            match next {
                Some(next) if !rows.iter().any(|(row, _)| *row == at) && at >= self.top.row => {
                    self.top.row = next;
                }
                _ => break (rows, viewport),
            }
        };
        if self.top.row > 0
            && self.status.is_empty()
            && grind_sheet::verbs::should_offer_freeze_header(&self.core, self.sheet)
            && let Ok(name) = self.core.sheet_name(self.sheet)
            && self.freeze_offered.insert(name)
        {
            grind_core::said(grind_sheet::verbs::FREEZE_HEADER_TUI).clone_into(&mut self.status);
        }

        // --- the title bar: which document, and which of its sheets ---
        let name = match (&self.path, &self.imported) {
            (None, Some(imported)) => chrome::file_name(Some(Path::new(imported))),
            (path, _) => chrome::file_name(path.as_deref()),
        };
        let mut left = vec![chrome::badge("SHEET")];
        left.extend(chrome::document(&name, self.unsaved()));
        // A hidden sheet has no tab unless `:sheet` went to it by name.
        let shown: Vec<usize> = (0..self.core.sheet_count())
            .filter(|&index| index == self.sheet || !self.core.sheet_hidden(index).unwrap_or(false))
            .collect();
        let sheets: Vec<String> = shown
            .iter()
            .map(|&index| self.core.sheet_name(index).unwrap_or_default())
            .collect();
        let taken: usize = left.iter().map(Span::width).sum();
        let right = chrome::tabs(
            &sheets,
            shown
                .iter()
                .position(|&index| index == self.sheet)
                .unwrap_or(0),
            usize::from(title_area.width).saturating_sub(taken + 2),
        );
        frame.render_widget(
            chrome::bar(title_area.width, chrome::title_style(), left, right),
            title_area,
        );

        // --- the column headers, with the cursor's own column picked out ---
        let mut header = vec![Span::styled(" ".repeat(ROW_HEADER_WIDTH as usize), HEADER)];
        let mut painted = 0u16;
        for (col, width) in &cols {
            header.push(Span::styled(
                geom::pad(
                    &lex::column_name(*col),
                    usize::from(*width),
                    Align::Center,
                    geom::Fit::Text,
                ),
                if *col == self.active.col {
                    HEADER_ACTIVE
                } else {
                    HEADER
                },
            ));
            painted += width;
        }
        // A sheet narrower than the window leaves the band short; it is a band, so it is filled.
        header.push(Span::styled(
            " ".repeat(usize::from(room.saturating_sub(painted))),
            HEADER,
        ));
        frame.render_widget(Line::from(header), col_header_area);

        let traced = self.trace_marks();
        let mut lines = Vec::with_capacity(rows.len());
        for (r, height) in rows.iter().copied() {
            for k in 0..height {
                let number = match k {
                    0 => (r + 1).to_string(),
                    _ => String::new(),
                };
                let mut spans = vec![Span::styled(
                    format!(
                        "{:>width$} ",
                        number,
                        width = (ROW_HEADER_WIDTH - 1) as usize
                    ),
                    if r == self.active.row {
                        HEADER_ACTIVE
                    } else {
                        HEADER_ROW
                    },
                )];
                let mut index = 0;
                // What text running on from a cell to the left still has to show, cell by cell.
                let mut carry: Vec<(String, bool)> = Vec::new();
                while index < cols.len() {
                    let (c, width) = &cols[index];
                    index += 1;
                    // A merge is one cell: its top-left cell's text across every column of it on
                    // screen, on the first of its rows on screen, and nothing in the cells it
                    // covers.
                    if let Some(m) = viewport.as_ref().and_then(|v| v.merge_at(r, *c)) {
                        carry.clear();
                        let mut span = usize::from(*width);
                        while let Some((next, w)) = cols.get(index)
                            && *next <= m.end.col
                        {
                            span += usize::from(*w);
                            index += 1;
                        }
                        let first_row = rows
                            .iter()
                            .map(|(row, _)| *row)
                            .find(|row| (m.anchor.row..=m.end.row).contains(row));
                        let text = if first_row == Some(r) && k == 0 {
                            m.text.as_str()
                        } else {
                            ""
                        };
                        let numeric = matches!(m.value, CellValue::Number(_));
                        let mut style = terminal_style(m.style.as_ref());
                        if m.anchor == self.active || self.selected(m.anchor) {
                            style = style.add_modifier(Modifier::REVERSED);
                        }
                        spans.push(Span::styled(
                            geom::pad(
                                text,
                                span,
                                look::align(&m.value, m.style.as_ref()),
                                if numeric {
                                    geom::Fit::Number
                                } else {
                                    geom::Fit::Text
                                },
                            ),
                            style,
                        ));
                        let note = viewport
                            .as_ref()
                            .and_then(|v| v.comment(m.anchor.row, m.anchor.col));
                        if note.is_some() && first_row == Some(r) && k == 0 {
                            end_with(&mut spans, comment_span());
                        }
                        continue;
                    }
                    let (r, c, column) = (r, *c, *width);
                    let commented =
                        |c: u32| viewport.as_ref().is_some_and(|v| v.comment(r, c).is_some());
                    let shown_formula = self
                        .formulas
                        .then(|| self.core.formula(self.sheet, Pos::new(r, c)).ok().flatten())
                        .flatten()
                        .and_then(|_| self.core.input_text(self.sheet, Pos::new(r, c)).ok());
                    // A checkbox is drawn as one, ahead of whatever its cell holds.
                    let boxed = viewport
                        .as_ref()
                        .and_then(|v| v.checkbox(r, c))
                        .map(|ticked| {
                            let text = shown_formula
                                .as_deref()
                                .or_else(|| viewport.as_ref().and_then(|v| v.text(r, c)))
                                .unwrap_or("");
                            let mark = if ticked { "[x]" } else { "[ ]" };
                            if text.is_empty() {
                                mark.to_owned()
                            } else {
                                format!("{mark} {text}")
                            }
                        });
                    let bar = (viewport.as_ref().and_then(|v| v.bar(r, c)))
                        .filter(|_| shown_formula.is_none() && !self.overlays.roles);
                    let alone = bar.filter(|bar| !bar.show_value).map(|_| "");
                    let text = alone
                        .or(boxed.as_deref())
                        .or(shown_formula.as_deref())
                        .or_else(|| viewport.as_ref().and_then(|v| v.text(r, c)))
                        .unwrap_or("");
                    let cell = viewport.as_ref().and_then(|v| v.style(r, c));
                    let value =
                        (viewport.as_ref().and_then(|v| v.get(r, c))).unwrap_or(&CellValue::Empty);
                    let numeric = matches!(value, CellValue::Number(_));
                    let align = look::align(value, cell);
                    let role = viewport.as_ref().and_then(|v| v.role(r, c));
                    let traced = Mark::at(&traced, Address::new(self.sheet, Pos::new(r, c)));
                    // The document's styling, then the shell's marks over it — the active cell and the
                    // selection last. In role mode the document's colours are suppressed
                    // (`doc/view-modes.md` §4.5): colour means role alone.
                    let mut style = match role {
                        Some(role) => Style::default().fg(role_color(role)),
                        None => terminal_style(cell),
                    };
                    // The name overlay in the one channel a cell can spare: **underlined** means
                    // named, and the name is spelled on the formula line for the active cell (§3.2: a
                    // value never yields to a hint).
                    if viewport.as_ref().and_then(|v| v.name_at(r, c)).is_some() {
                        style = style.add_modifier(Modifier::UNDERLINED);
                    }
                    // A cell with findings is filled in the colour of its worst, which a find
                    // match and the cursor still draw over.
                    if let Some(worst) = viewport.as_ref().and_then(|v| v.findings(r, c).first()) {
                        style = style.bg(finding_color(worst.severity)).fg(Color::Black);
                    }
                    let pos = Pos::new(r, c);
                    // A `:find` match **replaces** the document's colours rather than adding to them,
                    // as the role overlay does: a mark over a yellow cell would be invisible. Drawn
                    // only while a search is live; `Esc` puts it away.
                    if self.find.matched(self.sheet, pos) {
                        style = MATCH;
                    }
                    // The cell a formula being typed points at (point mode), in a colour of its own
                    // so it is never mistaken for the selection.
                    if self.point.as_ref().is_some_and(|p| p.cell == pos) {
                        style = POINTED;
                    }
                    if self.touched.is_some_and(|t| t.contains(self.sheet, r, c)) {
                        style = TOUCHED;
                    }
                    if pos == self.active || self.selected(pos) {
                        style = style.add_modifier(Modifier::REVERSED);
                    }
                    // §4.6's second channel: a glyph says the role where eight ANSI colours cannot. It
                    // takes a column of the cell while the mode is on — except a column clipped at the
                    // window's edge, which keeps its text.
                    let marked = (role.is_some() || traced.is_some()) && *width >= 2;
                    match (marked, role, traced) {
                        (true, Some(role), _) => {
                            spans.push(Span::styled(role.marker().to_owned(), style));
                        }
                        (true, None, Some(mark)) => spans.push(trace_span(mark, style)),
                        _ => {}
                    }
                    let width = if marked {
                        usize::from(*width) - 1
                    } else {
                        usize::from(*width)
                    };
                    // A plain number too wide for its column narrows first — fewer decimals, then
                    // scientific — as LibreOffice's General format does (`Viewport::narrower`); only
                    // what still does not fit becomes `###` in `geom::pad`.
                    let room = width.saturating_sub(1);
                    let narrowed = match (boxed.is_none() && shown_formula.is_none(), &viewport) {
                        (true, Some(v)) if text.chars().count() > room => v
                            .narrower(r, c)
                            .into_iter()
                            .find(|shorter| shorter.len() <= room),
                        _ => None,
                    };
                    let text = narrowed.as_deref().unwrap_or(text);
                    // A wrapped cell shows its `k`th line, any other its whole text on the first.
                    let lines = if boxed.is_none() && shown_formula.is_none() {
                        viewport.as_ref().and_then(|v| cell_lines(v, r, c, column))
                    } else {
                        None
                    };
                    let line = match (&lines, k) {
                        (Some(lines), _) => lines.get(k).cloned().unwrap_or(0..0),
                        (None, 0) => 0..text.chars().count(),
                        (None, _) => 0..0,
                    };
                    let piece: String = text.chars().skip(line.start).take(line.len()).collect();
                    let text = piece.as_str();
                    // An indent (`fo:margin-left`) in whole terminal columns, ahead of text that is
                    // not set against the right edge.
                    let indent = indent_cells(cell, align);
                    let indented;
                    let text = match indent {
                        0 => text,
                        n => {
                            indented = format!("{}{text}", " ".repeat(n));
                            indented.as_str()
                        }
                    };
                    // A misspelt word is underlined in red, as in the word processor's half — but
                    // only in the text the core checked: not a formula shown in its place, not a
                    // checkbox's mark ahead of it. Shifted past the indent the text was given.
                    let marks: Vec<std::ops::Range<usize>> =
                        match (boxed.is_none() && shown_formula.is_none(), &viewport) {
                            (true, Some(v)) => v
                                .misspelt(r, c)
                                .iter()
                                .filter_map(|m| {
                                    let (from, to) = (m.start.max(line.start), m.end.min(line.end));
                                    (from < to).then(|| {
                                        from - line.start + indent..to - line.start + indent
                                    })
                                })
                                .collect(),
                            _ => Vec::new(),
                        };
                    // Text too wide runs on into the empty cells to its right, as every other
                    // window draws it, and each of them shows its share in its own style. A
                    // number never does.
                    let empty = |c: u32| {
                        viewport.as_ref().is_none_or(|v| {
                            v.get(r, c).is_none_or(CellValue::is_empty)
                                && v.merge_at(r, c).is_none()
                                && v.checkbox(r, c).is_none()
                                && v.comment(r, c).is_none()
                        }) && !(self.formulas
                            && self
                                .core
                                .formula(self.sheet, Pos::new(r, c))
                                .ok()
                                .flatten()
                                .is_some())
                    };
                    let pieces = if text.is_empty() && !carry.is_empty() {
                        let (here, rest) = geom::split_pieces(std::mem::take(&mut carry), width);
                        carry = rest;
                        here
                    } else {
                        carry.clear();
                        let reach = if k == 0
                            && lines.is_none()
                            && !numeric
                            && !commented(c)
                            && align == Align::Left
                            && unicode_width::UnicodeWidthStr::width(text) >= width
                        {
                            cols[index..]
                                .iter()
                                .take_while(|(next, _)| empty(*next))
                                .map(|(_, w)| usize::from(*w))
                                .sum()
                        } else {
                            0
                        };
                        let all = geom::pad_marked(
                            text,
                            width + reach,
                            align,
                            if numeric {
                                geom::Fit::Number
                            } else {
                                geom::Fit::Text
                            },
                            &marks,
                        );
                        if reach == 0 {
                            all
                        } else {
                            let (here, rest) = geom::split_pieces(all, width);
                            carry = rest;
                            here
                        }
                    };
                    let pieces =
                        if let Some(bar) = bar {
                            let line: String = pieces.into_iter().map(|(piece, _)| piece).collect();
                            let barred = geom::barred(&line, width.saturating_sub(1), bar);
                            spans.extend((barred.into_iter()).map(|(piece, ink)| {
                                Span::styled(piece, bar_style(style, bar, ink))
                            }));
                            Vec::new()
                        } else {
                            pieces
                        };
                    for (piece, marked) in pieces {
                        let style = if marked {
                            style
                                .add_modifier(Modifier::UNDERLINED)
                                .underline_color(Color::Red)
                        } else {
                            style
                        };
                        spans.push(Span::styled(piece, style));
                    }
                    // A border between this cell and the next, drawn in the separator column.
                    let next = cols.get(index).map(|(next, _)| *next);
                    let rule = ruled(cell, 1).or_else(|| {
                        let neighbour = viewport.as_ref()?.style(r, next?);
                        ruled(neighbour, 0)
                    });
                    // A comment's mark takes that column ahead of a border.
                    if commented(c) && k == 0 {
                        end_with(&mut spans, comment_span());
                    } else if let Some(rule) = rule {
                        end_with(&mut spans, Span::styled("\u{2502}", rule));
                    }
                }
                lines.push(Line::from(spans));
            }
        }
        frame.render_widget(Paragraph::new(lines), grid_area);

        let addr = grind_sheet::a1::format(None, self.active);
        let content = match &self.mode {
            Mode::Insert { buf, .. } => buf.iter().collect::<String>(),
            _ => self
                .core
                .input_text(self.sheet, self.active)
                .unwrap_or_default(),
        };
        // What the modes have to say about the cell the cursor is on, spelled out rather
        // than coloured — §4.6's floor, and in a terminal it is also the only place a long
        // name fits. `named_formula` is §3.3: the formula read through the names it uses.
        let mut reading = String::new();
        if self.overlays.names {
            if let Some(name) = viewport
                .as_ref()
                .and_then(|v| v.name_at(self.active.row, self.active.col))
            {
                let _ = write!(reading, "  \u{2039}{name}\u{203a}");
            }
            if let Ok(Some(formula)) = self.core.named_formula(self.sheet, self.active)
                && formula != content
            {
                let _ = write!(reading, "  {formula}");
            }
        }
        if let Some(role) = viewport
            .as_ref()
            .and_then(|v| v.role(self.active.row, self.active.col))
        {
            let _ = write!(reading, "  [{}]", role.name());
        }
        if let Some(viewport) = &viewport {
            if let Some(comment) = viewport.comment(self.active.row, self.active.col) {
                let _ = write!(reading, "  \u{25e5} {}", comment.line());
            }
            if let Some(link) = viewport.links(self.active.row, self.active.col).first() {
                let _ = write!(reading, "  {}", link.line());
            }
            if let Some(help) = grind_sheet::place::help(&self.core, self.sheet, self.active) {
                let _ = write!(reading, "  {help}");
            }
            for finding in viewport.findings(self.active.row, self.active.col) {
                let _ = write!(reading, "  {} [{}]", finding.message, finding.rule);
            }
        }
        // The name box, then what the cell holds — an `fx` badge when that is a formula, which is
        // the one thing a reader needs to know before reading the rest of the line.
        let mut formula_line = vec![Span::styled(format!(" {addr} "), NAME_BOX)];
        let is_formula = content.starts_with('=');
        if is_formula {
            formula_line.push(Span::styled(
                " fx ",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            formula_line.push(Span::raw(" "));
        }
        // At rest, a formula reads in plain words (`assist::friendly_line`, the GNOME and Windows
        // bars' own reading) — never while it is typed into, where the stored text is the answer.
        let shown = match (&self.mode, self.friendly) {
            (Mode::Insert { .. }, _) | (_, false) => None,
            _ => grind_sheet::formula::assist::friendly_line(&content),
        };
        formula_line.push(Span::raw(shown.unwrap_or(content)));
        formula_line.push(Span::styled(
            reading,
            Style::default().add_modifier(Modifier::DIM),
        ));
        frame.render_widget(Line::from(formula_line), formula_area);
        // The terminal's own cursor, at the insertion point, while a cell is being typed into —
        // without it Left and Right moved an insertion point nobody could see.
        if let Mode::Insert { buf, cursor } = &self.mode {
            use unicode_width::UnicodeWidthStr;
            let before: String = buf[..(*cursor).min(buf.len())].iter().collect();
            let badge = if is_formula { " fx ".width() } else { 1 };
            let x =
                usize::from(formula_area.x) + format!(" {addr} ").width() + badge + before.width();
            let right = usize::from(formula_area.x + formula_area.width.saturating_sub(1));
            frame.set_cursor_position((
                u16::try_from(x.min(right)).unwrap_or(formula_area.x),
                formula_area.y,
            ));
        }

        if band {
            let line = if let Some(completion) = &self.text_completion {
                vec![
                    Span::styled(" ▸ ", Style::default().add_modifier(Modifier::DIM)),
                    Span::styled(completion.clone(), Style::default().fg(Color::Cyan)),
                    Span::styled(
                        tr!("   Tab accepts"),
                        Style::default().add_modifier(Modifier::DIM),
                    ),
                ]
            } else {
                super::assist::line(&self.assist, false)
            };
            frame.render_widget(Line::from(line), assist_area);
        }

        let mode = match &self.mode {
            Mode::Normal => chrome::Mode::Normal,
            Mode::Visual => chrome::Mode::Visual,
            Mode::Insert { .. } => chrome::Mode::Insert,
            Mode::Command { .. } => chrome::Mode::Command,
        };
        let says = match &self.mode {
            Mode::Command { buf } => match self.format_sample(buf) {
                // The sample is what `:format` would make of the active cell, shown before Enter.
                Some(shown) => format!(":{buf}   → {shown}"),
                None => format!(":{buf}"),
            },
            Mode::Insert { .. } => tr!("Enter commits, Esc cancels").to_owned(),
            // Short on purpose: the right-hand end of this bar is carrying the arithmetic, which
            // is what a reader with a range selected is actually looking at. The rest of the
            // Visual-mode keys are in `:help` and in `--help`, written once (`crate::help`).
            Mode::Visual => {
                let (start, end) = self.rect();
                let size = format!("{}×{}", end.row - start.row + 1, end.col - start.col + 1);
                format!("{size}  {}", tr!("* bold  / italic  - plain"))
            }
            _ if !self.status.is_empty() => self.status.clone(),
            Mode::Normal if let Some((why, ..)) = self.error_cause() => {
                tr!("{why} — :cause goes there", why = why)
            }
            Mode::Normal => {
                tr!("hjkl move  i edit  v select  x clear  y/p yank put  u undo  :help").to_owned()
            }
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
                    // How this document spells a number (`grind_sheet::locale::badge`), first to
                    // give way when the bar is short; then the spelling language.
                    Span::styled(
                        format!(
                            "{}  \u{00b7}  {}  \u{00b7}  ",
                            grind_sheet::locale::badge(self.core.locale().as_ref()),
                            chrome::spelling(self.spelling)
                        ),
                        chrome::muted(),
                    ),
                    Span::styled(format!("{} ", self.selection_summary()), chrome::muted()),
                ],
            ))
            .style(chrome::status_style()),
            status_area,
        );
        if let Mode::Command { buf } = &self.mode {
            frame.set_cursor_position(chrome::command_cursor(status_area, mode, buf));
        }
        let before = cols.iter().take_while(|(col, _)| *col != self.active.col);
        let across: u16 = before.map(|(_, width)| width).sum();
        let cursor = grid_area.x + ROW_HEADER_WIDTH + across;
        if let Some(pane) = &self.bar_pane {
            pane.draw(frame, grid_area, cursor);
        }
        if let Some(day) = self.date_pane {
            super::datepane::draw(day, frame, grid_area, cursor);
        }
    }
}

fn formatted(cells: usize) -> String {
    tr_n!("formatted {count} cell", "formatted {count} cells", cells)
}

/// `:format`'s words as a number format — the core's own vocabulary
/// (`grind_sheet::numfmt::preset`), or the sentence that says what was not understood.
fn parse_format(what: &str) -> Result<Option<numfmt::Format>, String> {
    let mut words = what.split_whitespace();
    let kind = words.next().unwrap_or_default();
    // `:format number 3` — the decimals, where a preset takes any.
    let decimals: u8 = words.next().and_then(|n| n.parse().ok()).unwrap_or(2);
    Ok(match kind {
        "general" | "" => None,
        "int" | "integer" => Some(numfmt::preset(Kind::Number, 0, true, "")),
        "number" => Some(numfmt::preset(Kind::Number, decimals, true, "")),
        "percent" => Some(numfmt::preset(Kind::Percentage, 0, false, "")),
        // `:format currency usd` — a word, because `$` and `£` are keys and `€` often is
        // not; the euro when nothing is named (`numfmt::currency_named`).
        "currency" => {
            let symbol = match what.split_whitespace().nth(1) {
                None => CURRENCY,
                Some(word) => numfmt::currency_named(word).ok_or_else(|| {
                    tr!(
                        "not a currency: {word} — a code such as eur, usd, gbp or chf",
                        word = word
                    )
                })?,
            };
            Some(grind_sheet::format::currency(None, symbol, None))
        }
        "date" => Some(numfmt::preset(Kind::Date, 0, false, "")),
        "time" => Some(numfmt::preset(Kind::Time, 0, false, "")),
        "datetime" => Some(numfmt::datetime_preset()),
        "duration" => Some(numfmt::duration_preset()),
        "fraction" => Some(numfmt::fraction_preset()),
        other => {
            return Err(tr!(
                "not a format: {word} — general int number percent currency [code] date time datetime duration fraction",
                word = other
            ));
        }
    })
}

/// The header bands, the name box and a search mark — where this shell paints a ground of its own
/// inside the document area. Named colours (`crate::chrome`), picked out rather than merely bold:
/// which column and row the cursor is in is the read-out used most.
const HEADER: Style = Style::new().bg(Color::DarkGray).fg(Color::Gray);
const HEADER_ROW: Style = Style::new().fg(Color::DarkGray);
const HEADER_ACTIVE: Style = Style::new()
    .bg(Color::Cyan)
    .fg(Color::Black)
    .add_modifier(Modifier::BOLD);
const NAME_BOX: Style = Style::new()
    .bg(Color::Gray)
    .fg(Color::Black)
    .add_modifier(Modifier::BOLD);
/// How the grid marks a traced cell: a glyph for the direction, `<` read and `>` reading, bold
/// one level away and dim further, so neither difference rests on colour.
fn trace_span(mark: Mark, style: Style) -> Span<'static> {
    let glyph = if mark.reads { "<" } else { ">" };
    let strength = if mark.direct {
        Modifier::BOLD
    } else {
        Modifier::DIM
    };
    Span::styled(glyph, style.add_modifier(strength))
}

const POINTED: Style = Style::new().bg(Color::LightMagenta).fg(Color::Black);
const MATCH: Style = Style::new().bg(Color::LightYellow).fg(Color::Black);
const TOUCHED: Style = Style::new().bg(Color::LightCyan).fg(Color::Black);

/// A number as a status bar says it: at most four decimals, since a terminal is short of width,
/// spelled the document's way ([`CoreApp::display_number`]) — so a German document's sum reads
/// `1234,5`, as its cells do.
fn show(core: &CoreApp, n: f64) -> String {
    core.display_number((n * 1e4).round() / 1e4)
}

/// What `:format currency` spells: the suite's default currency, the euro, so a cell formatted
/// here looks the way the same command formats it everywhere else.
const CURRENCY: &str = grind_sheet::numfmt::DEFAULT_CURRENCY;

/// This shell's direction as the core's (`grind_sheet::nav`).
fn nav_dir(dir: Dir) -> nav::Dir {
    match dir {
        Dir::Left => nav::Dir::Left,
        Dir::Right => nav::Dir::Right,
        Dir::Up => nav::Dir::Up,
        Dir::Down => nav::Dir::Down,
    }
}

/// Turn a property on, or — when it is already that value — off. What a *toggle* means, as
/// opposed to a value a picker sets.
fn toggle(field: &mut Option<String>, value: &str) {
    *field = if field.as_deref() == Some(value) {
        None
    } else {
        Some(value.to_owned())
    };
}

/// The colour a role is drawn in — `doc/view-modes.md` §4.5's convention (inputs blue, formulas
/// the default ink, another sheet green) in the sixteen colours every terminal has, so the mode
/// works in `screen` over `ssh`.
fn role_color(role: grind_sheet::view::CellRole) -> Color {
    use grind_sheet::view::CellRole as R;
    match role {
        R::InputNamed => Color::LightBlue,
        R::InputUnnamed => Color::Cyan,
        R::ConstantUnnamed => Color::Yellow,
        // The terminal's own ink. Not `Color::White`, which erased every formula on a light
        // terminal; reversed, the default ink is what the ordinary cursor looks like.
        R::ComputedLocal | R::Empty => Color::Reset,
        R::ComputedCrossSheet => Color::Green,
        R::Label => Color::DarkGray,
        R::Error => Color::LightRed,
        R::Stale => Color::Magenta,
    }
}

/// The fill of a cell with findings, by the worst: the core's hue in sixteen colours.
fn finding_color(severity: grind_core::lint::Severity) -> Color {
    use grind_sheet::view::Hue;
    match grind_sheet::view::finding_hue(severity) {
        Hue::Palette("red") => Color::LightRed,
        Hue::Palette(_) => Color::Yellow,
        Hue::Ink | Hue::Quiet | Hue::None => Color::Gray,
    }
}

/// `mark` in the last column of what is drawn, when that is the space cells are kept apart by.
fn end_with(spans: &mut Vec<Span<'static>>, mark: Span<'static>) {
    if let Some(last) = spans.last_mut()
        && last.content.ends_with(' ')
    {
        let mut kept = last.content.to_string();
        kept.pop();
        last.content = kept.into();
        spans.push(mark);
    }
}

/// What marks a cell with a comment.
fn comment_span() -> Span<'static> {
    Span::styled("\u{25e5}", Style::default().fg(Color::Magenta))
}

/// A cell's own styling, as the attributes a terminal has: four of `CellStyle`'s nine properties.
/// A font size means nothing in a grid of one font, a border is [`ruled`]'s and a wrap is
/// [`cell_lines`]'s. Alignment is [`geom::pad`]'s, which knows the width.
fn terminal_style(style: Option<&CellStyle>) -> Style {
    let Some(style) = style else {
        return Style::default();
    };
    let on = |value: &Option<String>, off: &str| value.as_deref().is_some_and(|v| v != off);
    let mut out = Style::default();
    if on(&style.font_weight, "normal") {
        out = out.add_modifier(Modifier::BOLD);
    }
    if on(&style.font_style, "normal") {
        out = out.add_modifier(Modifier::ITALIC);
    }
    if style.is_underlined() {
        out = out.add_modifier(Modifier::UNDERLINED);
    }
    if style.is_struck() {
        out = out.add_modifier(Modifier::CROSSED_OUT);
    }
    // A cell's colours as `crate::ink` reads them: ones that hold on a light terminal and a dark
    // one, and ODF's automatic ink on a fill the document chose.
    let (ink, fill) = crate::ink::colours(style.color.as_deref(), style.background.as_deref());
    if let Some(color) = ink {
        out = out.fg(color);
    }
    if let Some(color) = fill {
        out = out.bg(color);
    }
    out
}

/// How a piece of a cell with a data bar is drawn over the cell's own `style`.
fn bar_style(style: Style, bar: &grind_sheet::Bar, ink: geom::Ink) -> Style {
    let color = crate::ink::bar(&bar.color);
    match ink {
        geom::Ink::Plain => style,
        geom::Ink::On => style.fg(Color::Black).bg(color),
        geom::Ink::End => style.fg(color),
        // Over the cursor or a selection, which are reversed already, it is turned back.
        geom::Ink::Start if style.add_modifier.contains(Modifier::REVERSED) => {
            style.fg(color).remove_modifier(Modifier::REVERSED)
        }
        geom::Ink::Start => style.fg(color).add_modifier(Modifier::REVERSED),
        geom::Ink::Axis => style.add_modifier(Modifier::DIM),
    }
}

/// How a cell's border on `edge` (`style::EDGES` order) is drawn as a separator, in its colour
/// as `crate::ink` reads one; `None` for no border, `none` and `hidden` included.
fn ruled(style: Option<&CellStyle>, edge: usize) -> Option<Style> {
    let border = style?.borders[edge].as_deref()?;
    let (points, line, color) = grind_sheet::style::border_parts(border)?;
    if matches!(line, "none" | "hidden") || points <= 0.0 {
        return None;
    }
    let (ink, _) = crate::ink::colours(Some(color), None);
    Some(ink.map_or_else(Style::default, |ink| Style::default().fg(ink)))
}

/// An indent (`fo:margin-left`) in whole terminal columns, for text not set against the right edge.
fn indent_cells(style: Option<&CellStyle>, align: Align) -> usize {
    match align {
        Align::Right => 0,
        _ => style
            .and_then(grind_sheet::style::CellStyle::indent_mm)
            .map_or(0, |mm| (mm / geom::MM_PER_CELL).round() as usize),
    }
}

/// A wrapping text cell's lines at its column's width, as ranges of its characters — `None` for a
/// cell drawn on one line. The room is what the drawing leaves: less a role's marker and the indent.
fn cell_lines(
    viewport: &grind_sheet::Viewports,
    r: u32,
    c: u32,
    width: u16,
) -> Option<Vec<std::ops::Range<usize>>> {
    let style = viewport.style(r, c);
    let value = viewport.get(r, c).unwrap_or(&CellValue::Empty);
    let numeric = matches!(value, CellValue::Number(_));
    if !look::wraps(style) || numeric || viewport.merge_at(r, c).is_some() {
        return None;
    }
    let text = viewport.text(r, c).filter(|text| !text.is_empty())?;
    let marker = u16::from(viewport.role(r, c).is_some() && width >= 2);
    let indent = u16::try_from(indent_cells(style, look::align(value, style))).unwrap_or(u16::MAX);
    Some(geom::wrapped(
        text,
        width.saturating_sub(marker).saturating_sub(indent),
    ))
}

/// What the status line says of an edit whose recalculation would have broken saved values.
fn not_recalculated(r: &Recalc) -> String {
    tr_n!(
        "{count} cell not recalculated — run :recalc",
        "{count} cells not recalculated — run :recalc",
        r.spoiled
    )
}

/// The rows from the top whose lines fit in `room` lines, each with its count of lines — its own
/// height's or its tallest wrapped cell's; the last may be cut by the window, and there is always
/// the first.
fn fitted(
    rows: &[u32],
    viewport: Option<&grind_sheet::Viewports>,
    cols: &[(u32, u16)],
    heights: &std::collections::HashMap<u32, String>,
    room: u32,
) -> Vec<(u32, usize)> {
    let mut out = Vec::new();
    let mut used = 0;
    for &row in rows {
        if used >= room as usize {
            break;
        }
        let height = cols
            .iter()
            .filter_map(|(col, width)| cell_lines(viewport?, row, *col, *width))
            .map(|lines| lines.len())
            .chain(heights.get(&row).map(|length| geom::lines(length)))
            .max()
            .unwrap_or(1);
        out.push((row, height));
        used += height;
    }
    out
}

/// A kind of chart as `:chart new` and `:chart preview` take one — `bar`, `line` or `pie`, and
/// nothing for the kind the cells want (`Some(None)`) — `None` for a word that is none of them.
fn chart_kind(word: &str) -> Option<Option<grind_sheet::ChartKind>> {
    if word.is_empty() {
        return Some(None);
    }
    grind_sheet::ChartKind::ALL
        .into_iter()
        .find(|kind| kind.name().eq_ignore_ascii_case(word))
        .map(Some)
}

fn not_a_kind(word: &str) -> String {
    tr!(
        "“{word}” is not a kind of chart — bar, line, pie or area",
        word = word
    )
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

    fn ctrl(app: &mut App, ch: char) {
        app.on_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL));
    }

    fn type_str(app: &mut App, s: &str) {
        for c in s.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    fn app() -> App {
        App::new(
            Arc::new(CoreApp::new()),
            Arc::new(RedrawFlag::default()),
            None,
        )
    }

    /// Until every formula has been calculated once, an edit leaves what it changes to the loop;
    /// after that what depends on it is there at once. Either way both are one undo step.
    #[test]
    fn an_edit_is_recalculated_by_the_loop_and_undone_with_it() {
        let mut app = app().deferring();
        let value = |app: &App, row| {
            let shown = app.core.get_viewport(0, row..row + 1, 0..1).unwrap();
            shown.text(row, 0).unwrap().to_owned()
        };
        let enter = |app: &mut App, at, text: &str| {
            app.active = Pos::new(at, 0);
            app.anchor = None;
            press(app, KeyCode::Char('c'));
            type_str(app, text);
            press(app, KeyCode::Enter);
        };
        let settle = |app: &mut App| {
            let work = app.take_recalculation().expect("one is owed or asked for");
            let done = work.wait(std::time::Duration::from_mins(1)).expect("done");
            app.recalculated(done);
            assert!(app.take_recalculation().is_none(), "paid");
        };
        for (at, text) in [(0, "2"), (1, "=A1*3"), (0, "5")] {
            enter(&mut app, at, text);
        }
        assert_eq!(value(&app, 1), "6", "the edit itself waits for nothing");
        settle(&mut app);
        assert_eq!(value(&app, 1), "15");
        press(&mut app, KeyCode::Char('u'));
        assert_eq!([value(&app, 0), value(&app, 1)], ["2", "6"]);

        enter(&mut app, 0, "7");
        assert_eq!(value(&app, 1), "21");
        assert!(app.take_recalculation().is_none(), "nothing is owed");
        press(&mut app, KeyCode::Char('u'));
        assert_eq!([value(&app, 0), value(&app, 1)], ["2", "6"]);

        type_str(&mut app, ":recalc");
        press(&mut app, KeyCode::Enter);
        settle(&mut app);
        assert_eq!(app.status, "0 cells recalculated");
    }

    /// No role is drawn in a colour one of the two grounds erases. `ComputedLocal` was white, and
    /// every formula vanished under `:roles` in a light terminal; blue and red are near-invisible
    /// on a dark one (`crate::ink`'s measurement).
    #[test]
    fn every_role_reads_on_a_light_terminal_and_a_dark_one() {
        for role in grind_sheet::view::CellRole::ALL {
            let colour = role_color(role);
            assert!(
                !matches!(
                    colour,
                    Color::White
                        | Color::Black
                        | Color::Blue
                        | Color::Red
                        | Color::LightGreen
                        | Color::LightYellow
                        | Color::LightCyan
                ),
                "{role:?} is {colour:?}"
            );
        }
    }

    /// Where the terminal's own cursor is after one frame, or `None` when it is hidden.
    fn cursor(app: &mut App, width: u16, height: u16) -> Option<(u16, u16)> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let backend = terminal.backend();
        let at = backend.cursor_position();
        backend.cursor_visible().then_some((at.x, at.y))
    }

    /// While a cell is typed into, the terminal's cursor stands at the insertion point on the
    /// formula line and follows Left. In Normal mode there is no cursor: the active cell is the
    /// cursor.
    #[test]
    fn the_insertion_point_is_the_terminals_own_cursor() {
        let mut app = app();
        assert_eq!(cursor(&mut app, 40, 12), None, "Normal mode draws none");
        type_str(&mut app, "i=SU");
        let (x, _) = cursor(&mut app, 40, 12).expect("shown while typing");
        // ` A1 ` (4 cells), the ` fx ` badge (4), then `=SU`.
        assert_eq!(x, 4 + 4 + 3);
        press(&mut app, KeyCode::Left);
        press(&mut app, KeyCode::Left);
        // The row is the formula line's, which is one lower once the completion band has gone.
        let (x, _) = cursor(&mut app, 40, 12).expect("still shown");
        assert_eq!(x, 4 + 4 + 1, "follows Left");
        press(&mut app, KeyCode::Esc);
        type_str(&mut app, ":wq");
        let (x, row) = cursor(&mut app, 40, 12).expect("the command line has one too");
        assert_eq!(row, 11, "on the status bar");
        // The chip (` COMMAND ` or whatever it says), a space, the colon, `wq`.
        let chip = chrome::Mode::Command.chip().content.chars().count() as u16;
        assert_eq!(x, chip + 2 + 2);
    }

    /// `:wq` quits once the write succeeded, and `:q` after a `:w` has nothing to lose.
    #[test]
    fn writing_then_quitting_quits() {
        let dir = std::env::temp_dir().join("grind-tui-wq");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("book.fods");
        let _ = std::fs::remove_file(&file);

        let mut app = app();
        type_str(&mut app, "i42");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Esc);
        type_str(&mut app, &format!(":w {}", file.display()));
        press(&mut app, KeyCode::Enter);
        assert!(file.exists(), "{}", app.status);
        type_str(&mut app, ":q");
        press(&mut app, KeyCode::Enter);
        assert!(app.should_quit(), ":q after :w — {}", app.status);

        let mut app = App::new(
            Arc::new(CoreApp::new()),
            Arc::new(RedrawFlag::default()),
            Some(file),
        );
        type_str(&mut app, "i7");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Esc);
        type_str(&mut app, ":wq");
        press(&mut app, KeyCode::Enter);
        assert!(app.should_quit(), ":wq — {}", app.status);
    }

    /// An imported workbook comes up unsaved with no path: `:q` will not lose it, and `:w` names
    /// the file it would take instead of guessing. A clean import says nothing.
    #[test]
    fn an_imported_workbook_is_unsaved_and_has_nowhere_to_write_yet() {
        let mut app = app().imported(Some(grind_open::Imported {
            kind: grind_core::DocumentKind::Spreadsheet,
            name: "/tmp/budget.fods".into(),
            odf: Vec::new(),
            warning: None,
            report: "budget.xlsx, imported from Excel\n\nNothing was lost.\n".into(),
        }));
        assert_eq!(app.status, "");
        assert_eq!(app.document_name(), "budget.fods");
        type_str(&mut app, ":q");
        press(&mut app, KeyCode::Enter);
        assert!(!app.should_quit(), "an import is unsaved");
        type_str(&mut app, ":w");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.status, "no file name — :w /tmp/budget.fods");
        assert!(app.path.is_none());
    }

    fn status_line(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..width)
            .map(|c| buffer[(c, height - 1)].symbol().to_owned())
            .collect::<String>()
            .trim_end()
            .to_owned()
    }

    /// The whole screen as lines, for the checks that are about what is *drawn*.
    fn screen(app: &mut App, width: u16, height: u16) -> Vec<String> {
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

    /// `:freeze` at C3 keeps rows 1–2 and columns A–B on screen however far the cursor goes, and
    /// `:freeze` again lets them scroll away.
    #[test]
    fn frozen_rows_and_columns_stay_on_screen() {
        let mut app = app();
        app.core.set_cell(0, Pos::new(0, 0), "corner").unwrap();
        app.core.set_cell(0, Pos::new(0, 40), "heading").unwrap();
        app.core.set_cell(0, Pos::new(200, 0), "label").unwrap();
        app.core.set_cell(0, Pos::new(200, 40), "far").unwrap();
        app.run_command("C3");
        app.run_command("freeze");
        assert_eq!(app.core.frozen(0).unwrap(), (2, 2));
        app.run_command("AO201");
        let shown = screen(&mut app, 80, 16).join("\n");
        for word in ["corner", "heading", "label", "far"] {
            assert!(shown.contains(word), "{word} in\n{shown}");
        }
        app.run_command("freeze");
        let shown = screen(&mut app, 80, 16).join("\n");
        assert!(!shown.contains("corner"), "{shown}");
    }

    #[test]
    fn an_error_cell_names_its_cause_and_cause_goes_there() {
        let mut app = app();
        app.core.set_cell(0, Pos::new(3, 1), "n/a").unwrap();
        app.core
            .enter(0, Pos::new(0, 0), "=[.B4]*2", RecalcMode::Document)
            .unwrap();
        let line = status_line(&mut app, 100, 12);
        assert!(line.contains(r#"B4 is text: "n/a""#), "{line}");
        app.run_command("cause");
        assert_eq!(app.active, Pos::new(3, 1));
        app.run_command("cause");
        assert_eq!(app.status, "no traced cause for this cell");
    }

    #[test]
    fn scrolling_past_a_header_row_offers_once_to_freeze_it() {
        let mut app = app();
        app.core.set_cell(0, Pos::new(0, 0), "Item").unwrap();
        app.core.set_cell(0, Pos::new(0, 1), "Amount").unwrap();
        for r in 1..25 {
            app.core
                .set_cell(0, Pos::new(r, 0), format!("Row {r}").as_str())
                .unwrap();
            app.core.set_cell(0, Pos::new(r, 1), f64::from(r)).unwrap();
        }
        app.run_command("A20");
        let status = status_line(&mut app, 80, 10);
        assert!(
            status.contains(":freeze 1"),
            "offered on scrolling past row 1: {status:?}"
        );
        // Clearing the status and scrolling again does not repeat the offer.
        app.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        app.run_command("A25");
        let status = status_line(&mut app, 80, 10);
        assert!(
            !status.contains(":freeze 1"),
            "offered only once: {status:?}"
        );
        // `:freeze 1` freezes the heading row.
        app.run_command("freeze 1");
        assert_eq!(app.core.frozen(0).unwrap(), (1, 0));
    }

    /// A wrapped cell takes as many lines as it needs, its row number on the first, and the next
    /// row starts below it; the cursor going below the window brings its row into view.
    #[test]
    fn a_wrapped_cell_grows_its_row_by_lines() {
        let mut app = app();
        app.core
            .set_cell(0, Pos::new(0, 0), "one two three four")
            .unwrap();
        app.core.set_cell(0, Pos::new(1, 0), "next").unwrap();
        app.run_command("wrap");
        let screen = screen(&mut app, 60, 12);
        let at = |word: &str| screen.iter().position(|line| line.contains(word)).unwrap();
        assert_eq!(at("three"), at("one") + 1, "{screen:#?}");
        assert_eq!(at("next"), at("four") + 1, "{screen:#?}");
        assert!(
            screen[at("three")].trim_start().starts_with("three"),
            "no row number: {screen:#?}"
        );

        for _ in 0..12 {
            press(&mut app, KeyCode::Char('j'));
        }
        let screen = super::tests::screen(&mut app, 60, 12);
        assert!(screen.iter().any(|line| line.trim() == "13"), "{screen:#?}");
    }

    /// A merge is one cell: its text across every column of it, nothing from the cells it
    /// covers, and the cursor stepping over it rather than into it.
    #[test]
    fn a_merge_is_drawn_across_its_columns_and_stepped_over() {
        let mut app = app();
        app.core
            .set_cell(0, Pos::new(0, 0), "Heading across")
            .unwrap();
        app.core.set_cell(0, Pos::new(0, 1), "hidden").unwrap();
        app.core
            .merge(0, Pos::new(0, 0), Pos::new(0, 2))
            .expect("a merge");
        let screen = screen(&mut app, 60, 8).join("\n");
        assert!(screen.contains("Heading across"), "{screen}");
        assert!(!screen.contains("hidden"), "{screen}");

        press(&mut app, KeyCode::Char('l'));
        assert_eq!(app.active, Pos::new(0, 3), "Right leaves from the far edge");
        press(&mut app, KeyCode::Char('h'));
        assert_eq!(
            app.active,
            Pos::new(0, 0),
            "and Left lands on the top-left cell"
        );

        // `:unmerge` over it shows what it covered again.
        app.run_command("unmerge");
        assert_eq!(app.core.merges(0).unwrap(), vec![]);
        let after = super::tests::screen(&mut app, 60, 8).join("\n");
        assert!(after.contains("hidden"), "{after}");
    }

    /// Only a misspelt word's letters are underlined in red, `]` goes to it with suggestions,
    /// `:fix 1` takes the first, and a number or a formula's result is never marked. Attached by
    /// language rather than by `:spell`, which would write the machine's remembered setting.
    #[test]
    fn a_misspelt_word_is_underlined_stepped_to_and_fixed() {
        let mut app = app();
        for (pos, value) in [
            (Pos::new(0, 0), "Recieve it"),
            (Pos::new(1, 0), "1200"),
            (Pos::new(2, 0), "=\"wrogn\""),
            (Pos::new(3, 1), "the goods"),
        ] {
            app.core
                .enter(0, pos, value, grind_sheet::RecalcMode::Document)
                .unwrap();
        }
        let underlined = |app: &mut App| -> String {
            let mut terminal = Terminal::new(TestBackend::new(60, 10)).unwrap();
            terminal.draw(|frame| app.draw(frame)).unwrap();
            let buffer = terminal.backend().buffer().clone();
            let mut out = String::new();
            for r in 0..10 {
                for c in 0..60 {
                    let cell = &buffer[(c, r)];
                    if cell.modifier.contains(Modifier::UNDERLINED)
                        && cell.underline_color == Color::Red
                    {
                        out.push_str(cell.symbol());
                    }
                }
            }
            out
        };
        assert_eq!(
            underlined(&mut app),
            "",
            "nothing is checked until spelling is on"
        );
        app.spelling = grind_spell::Setting::In(grind_spell::Language::English);
        app.check_spelling();
        assert_eq!(underlined(&mut app), "Recieve");

        app.active = Pos::new(5, 5);
        press(&mut app, KeyCode::Char(']'));
        assert_eq!(app.active, Pos::new(0, 0));
        assert!(app.status.contains("Receive"), "{}", app.status);
        app.run_command("fix 1");
        assert_eq!(
            value_at(&app.core, 0, Pos::new(0, 0)).unwrap(),
            CellValue::Text("Receive it".to_owned())
        );
        assert_eq!(underlined(&mut app), "");
        press(&mut app, KeyCode::Char(']'));
        assert_eq!(app.status, "no misspelt words");
    }

    /// A checkbox reads `[ ]` or `[x]` by its linked cell, and Space ticks it.
    #[test]
    fn a_checkbox_is_drawn_and_space_ticks_it() {
        let mut app = app();
        app.core
            .set_checkbox(
                0,
                Pos::new(0, 0),
                Some(grind_sheet::Checkbox {
                    link: Some(grind_sheet::Link {
                        sheet: None,
                        pos: Pos::new(0, 3),
                    }),
                    ..Default::default()
                }),
            )
            .unwrap();
        let before = super::tests::screen(&mut app, 60, 8).join("\n");
        assert!(before.contains("[ ]"), "{before}");
        press(&mut app, KeyCode::Char(' '));
        assert_eq!(
            value_at(&app.core, 0, Pos::new(0, 3)).unwrap(),
            CellValue::Bool(true)
        );
        let after = super::tests::screen(&mut app, 60, 8).join("\n");
        assert!(after.contains("[x]"), "{after}");
    }

    /// A comment is marked in its cell's last column, which text running on does not cover, and
    /// said on the formula line while the cursor is there.
    #[test]
    fn a_comment_is_put_marked_read_and_taken_away() {
        let mut app = app();
        app.core
            .enter(
                0,
                Pos::new(0, 0),
                "a text that runs on past its own cell",
                grind_sheet::RecalcMode::Document,
            )
            .unwrap();
        app.run_command("comment");
        assert!(app.status.starts_with("No comment here"), "{}", app.status);
        app.run_command("comment check the rate");
        let shown = screen(&mut app, 60, 8).join("\n");
        assert_eq!(shown.matches('\u{25e5}').count(), 2, "{shown}");
        assert!(shown.contains("check the rate"), "{shown}");
        press(&mut app, KeyCode::Char('j'));
        let shown = screen(&mut app, 60, 8).join("\n");
        assert_eq!(shown.matches('\u{25e5}').count(), 1, "{shown}");
        press(&mut app, KeyCode::Char('k'));
        app.run_command("comment!");
        assert!(!screen(&mut app, 60, 8).join("\n").contains('\u{25e5}'));
        app.run_command("comment!");
        assert_eq!(app.status, "No comment here");
        press(&mut app, KeyCode::Char('u'));
        assert!(screen(&mut app, 60, 8).join("\n").contains('\u{25e5}'));
    }

    /// `:source` shows the projection, the cursor lands on the active cell's line, moving it
    /// selects the cell that line projects, and any other key puts the grid back exactly as it
    /// was.
    #[test]
    fn the_code_view_shows_the_source_and_moving_in_it_selects_the_cell() {
        let mut app = app();
        for (pos, value) in [
            (Pos::new(0, 0), "North"),
            (Pos::new(0, 1), "4200"),
            (Pos::new(2, 1), "=[.B1]*2"),
        ] {
            app.core
                .enter(0, pos, value, grind_sheet::RecalcMode::Document)
                .unwrap();
        }
        app.active = Pos::new(2, 1);
        let before = screen(&mut app, 46, 10);

        app.run_command("source");
        let shown = screen(&mut app, 46, 10).join("\n");
        assert!(shown.contains("— source"), "{shown}");
        assert!(
            shown.contains("cell B3"),
            "the projection is drawn: {shown}"
        );
        assert!(
            shown.contains("Sheet1.B3"),
            "and it opened on the active cell's own line: {shown}"
        );

        // Up to the grid row, and the cell it projects becomes the selection — the half of
        // §6.2's map that a shell cannot fake.
        for _ in 0..3 {
            press(&mut app, KeyCode::Char('k'));
        }
        assert!(
            screen(&mut app, 46, 10).join("\n").contains("Sheet1.A1"),
            "the pane says which cell this line is"
        );

        press(&mut app, KeyCode::Esc);
        assert_eq!(app.active, Pos::new(0, 0), "and the grid went there");
        assert_eq!(
            screen(&mut app, 46, 10)[1],
            before[1],
            "closing puts the grid back"
        );
    }

    /// `:roles` draws the marker channel, and turning it off leaves the screen as it was — nothing
    /// to undo, nothing written.
    #[test]
    fn the_role_mode_marks_every_cell_and_puts_the_screen_back() {
        let mut app = app();
        app.core
            .enter(0, Pos::new(0, 0), "Total", grind_sheet::RecalcMode::No)
            .unwrap();
        app.core
            .enter(0, Pos::new(0, 1), "2", grind_sheet::RecalcMode::No)
            .unwrap();
        app.core
            .enter(
                0,
                Pos::new(0, 2),
                "=[.B1]*2",
                grind_sheet::RecalcMode::Document,
            )
            .unwrap();
        let before = screen(&mut app, 40, 8);

        app.run_command("roles");
        let with = screen(&mut app, 40, 8);
        // Row 0 is the title bar and row 1 the column headers, so the grid starts at 2.
        let row = &with[2];
        // One glyph per cell, and the glyphs are the core's — a label, an input, a formula.
        assert!(row.contains('T'), "no label marker in {row:?}");
        assert!(row.contains('\u{25c7}'), "no input marker in {row:?}");
        assert!(row.contains('='), "no formula marker in {row:?}");
        // And it says what the cell under the cursor is, for a reader who cannot see colour
        // and is not reading the grid a glyph at a time.
        assert!(with[6].contains("[label]"), "no role said: {:?}", with[6]);

        app.run_command("roles");
        assert_eq!(screen(&mut app, 40, 8)[2], before[2]);
    }

    /// `:findings` fills a cell lint finds something wrong with, and the formula line says what.
    #[test]
    fn the_findings_mode_marks_the_cell_and_says_why() {
        let mut app = app();
        for row in 0..3 {
            app.core
                .enter(0, Pos::new(row, 0), "100", grind_sheet::RecalcMode::No)
                .unwrap();
        }
        app.core
            .enter(0, Pos::new(3, 0), "'1,5", grind_sheet::RecalcMode::No)
            .unwrap();
        app.active = Pos::new(3, 0);
        let before = screen(&mut app, 60, 10);
        app.run_command("findings");
        let with = screen(&mut app, 60, 10);
        let line = with
            .iter()
            .find(|l| l.contains("as text, a number spelled"));
        assert!(line.is_some(), "the finding is not said: {with:?}");
        app.run_command("findings");
        let after = screen(&mut app, 60, 10);
        // All but the status line, which says the mode went off.
        assert_eq!(after[..9], before[..9]);
    }

    /// A named cell says so, and says *what* — the name in the formula line, since a
    /// ten-column cell has no room for one and §3.2 does not let the value yield.
    #[test]
    fn the_name_mode_spells_out_the_name_of_the_cell_under_the_cursor() {
        let mut app = app();
        app.core
            .enter(0, Pos::new(0, 0), "0.2", grind_sheet::RecalcMode::No)
            .unwrap();
        app.core.set_name("tax_rate", "[$Sheet1.$A$1]").unwrap();
        app.run_command("names");
        let screen = screen(&mut app, 40, 8);
        assert!(
            screen[6].contains("tax_rate"),
            "the name is not said: {:?}",
            screen[6]
        );
    }

    #[test]
    fn typing_into_a_cell_reaches_the_core() {
        let mut app = app();
        press(&mut app, KeyCode::Char('i'));
        type_str(&mut app, "42");
        press(&mut app, KeyCode::Enter);
        assert_eq!(value_at(&app.core, 0, Pos::new(0, 0)).unwrap(), 42.0.into());
        // Enter walked down after committing.
        assert_eq!(app.active, Pos::new(1, 0));
    }

    #[test]
    fn a_bad_formula_stays_in_insert_mode_with_the_text_intact() {
        let mut app = app();
        press(&mut app, KeyCode::Char('i'));
        type_str(&mut app, "=SUM(");
        press(&mut app, KeyCode::Enter);
        assert_matches!(
            app.mode,
            Mode::Insert { .. },
            "commit must not have succeeded"
        );
        assert_eq!(
            value_at(&app.core, 0, Pos::new(0, 0)).unwrap(),
            grind_sheet::CellValue::Empty
        );
    }

    #[test]
    fn escape_cancels_an_edit_without_touching_the_document() {
        let mut app = app();
        press(&mut app, KeyCode::Char('i'));
        type_str(&mut app, "hello");
        press(&mut app, KeyCode::Esc);
        assert_matches!(app.mode, Mode::Normal);
        assert_eq!(
            value_at(&app.core, 0, Pos::new(0, 0)).unwrap(),
            grind_sheet::CellValue::Empty
        );
    }

    /// `:extend` continues a series as far as the column beside it; `:extend A5` to a cell.
    #[test]
    fn extend_continues_a_series() {
        let mut app = app();
        for (row, text) in [(0, "1"), (1, "2"), (2, "x"), (3, "x")] {
            app.core
                .enter(0, Pos::new(row, 1), text, RecalcMode::Document)
                .expect("enters");
        }
        for (row, text) in [(0, "1"), (1, "2")] {
            app.core
                .enter(0, Pos::new(row, 0), text, RecalcMode::Document)
                .expect("enters");
        }
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('j'));
        app.run_command("extend");
        assert_eq!(
            value_at(&app.core, 0, Pos::new(3, 0)).unwrap(),
            4.0.into(),
            "{}",
            app.status
        );
        assert_eq!(
            value_at(&app.core, 0, Pos::new(4, 0)).unwrap(),
            grind_sheet::CellValue::Empty
        );
        app.run_command("extend A6");
        assert_eq!(
            value_at(&app.core, 0, Pos::new(5, 0)).unwrap(),
            6.0.into(),
            "{}",
            app.status
        );
    }

    /// `:put-transposed` lays the register's row down a column; `:put-multiply` scales the cells
    /// under the selection by it.
    #[test]
    fn the_register_puts_transposed_and_multiplied() {
        let mut app = app();
        app.register = "2\t3".into();
        app.run_command("put-transposed");
        assert_eq!(value_at(&app.core, 0, Pos::new(1, 0)).unwrap(), 3.0.into());
        app.register = "10".into();
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('j'));
        app.run_command("put-multiply");
        assert_eq!(value_at(&app.core, 0, Pos::new(0, 0)).unwrap(), 20.0.into());
        assert_eq!(value_at(&app.core, 0, Pos::new(1, 0)).unwrap(), 30.0.into());
    }

    /// `:total` yanks the selection's sum; `:sum-below` writes it under the selection.
    #[test]
    fn the_total_is_yanked_and_written_below() {
        let mut app = app();
        for (row, text) in [(0, "1"), (1, "2")] {
            app.core
                .enter(0, Pos::new(row, 0), text, RecalcMode::Document)
                .expect("enters");
        }
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('j'));
        app.run_command("total");
        assert_eq!(app.register, "3");
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('k'));
        app.run_command("sum-below");
        assert_eq!(app.active, Pos::new(2, 0), "{}", app.status);
        assert_eq!(
            app.core.formula(0, Pos::new(2, 0)).unwrap().as_deref(),
            Some("=SUM([.A1:.A2])")
        );
    }

    #[test]
    fn hjkl_moves_the_active_cell() {
        let mut app = app();
        press(&mut app, KeyCode::Char('l'));
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.active, Pos::new(1, 1));
        press(&mut app, KeyCode::Char('h'));
        press(&mut app, KeyCode::Char('k'));
        assert_eq!(app.active, Pos::new(0, 0));
    }

    #[test]
    fn x_clears_a_cell_and_u_undoes_it() {
        let mut app = app();
        press(&mut app, KeyCode::Char('i'));
        type_str(&mut app, "5");
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char('k')); // back onto A1
        press(&mut app, KeyCode::Char('x'));
        assert_eq!(
            value_at(&app.core, 0, Pos::new(0, 0)).unwrap(),
            grind_sheet::CellValue::Empty
        );
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(value_at(&app.core, 0, Pos::new(0, 0)).unwrap(), 5.0.into());
    }

    #[test]
    fn command_mode_jumps_to_an_address() {
        let mut app = app();
        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "C4");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.active, Pos::new(3, 2));
        assert_matches!(app.mode, Mode::Normal);
    }

    #[test]
    fn quit_without_unsaved_changes_is_immediate() {
        let mut app = app();
        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "q");
        press(&mut app, KeyCode::Enter);
        assert!(app.should_quit());
    }

    #[test]
    fn quit_with_unsaved_changes_needs_a_bang() {
        let mut app = app();
        press(&mut app, KeyCode::Char('i'));
        type_str(&mut app, "x");
        press(&mut app, KeyCode::Enter);

        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "q");
        press(&mut app, KeyCode::Enter);
        assert!(!app.should_quit(), "unsaved changes must block a plain :q");

        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "q!");
        press(&mut app, KeyCode::Enter);
        assert!(app.should_quit());
    }

    #[test]
    fn ctrl_f_and_b_page_and_the_status_line_shows_the_mode() {
        let mut app = app();
        ctrl(&mut app, 'f');
        assert!(app.active.row > 0);
        ctrl(&mut app, 'b');
        assert_eq!(app.active.row, 0);

        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "bogus");
        // The chip says which mode the keyboard is in, then what is being typed into it.
        let status = status_line(&mut app, 40, 6);
        assert!(status.starts_with(" COMMAND "), "{status:?}");
        assert!(status.contains(":bogus"), "{status:?}");
    }

    /// A link is said on the formula line, followed to its cells, and never opened when it leaves
    /// the document.
    #[test]
    fn a_link_is_put_said_followed_and_taken_away() {
        let mut app = app();
        app.core.add_sheet("Data").unwrap();
        app.run_command("link");
        assert!(app.status.starts_with("No link here"), "{}", app.status);
        app.run_command("link #Data.B2");
        assert!(
            screen(&mut app, 60, 8)
                .join("\n")
                .contains("\u{2192} #Data.B2")
        );
        app.run_command("follow");
        assert_eq!((app.sheet, app.active), (1, Pos::new(1, 1)));
        app.run_command("link https://example.org/");
        app.run_command("follow");
        assert_eq!(app.status, "https://example.org/");
        app.run_command("link!");
        app.run_command("follow");
        assert_eq!(app.status, "No link here");
    }

    /// A list is offered by number, and an entry that is not on it stays in the editor.
    #[test]
    fn a_rule_is_set_offered_and_refuses() {
        let mut app = app();
        app.active = Pos::new(9, 5);
        app.run_command("choose");
        assert!(app.status.starts_with("No list"), "{}", app.status);
        app.run_command("accept red, green");
        app.run_command("accept");
        assert_eq!(app.status, ":accept red, green");
        app.run_command("choose");
        assert!(screen(&mut app, 60, 8).join("\n").contains("green"));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.core.input_text(0, app.active).unwrap(), "green");
        press(&mut app, KeyCode::Char('i'));
        type_str(&mut app, "blue");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.status, "F10 accepts one of red, green");
        assert_matches!(app.mode, Mode::Insert { .. });
        press(&mut app, KeyCode::Esc);
        app.run_command("accept!");
        app.run_command("accept");
        assert!(app.status.starts_with("No rule"), "{}", app.status);
    }

    /// Today's date is a value that stays, and one step to take back.
    #[test]
    fn today_is_entered_and_undone() {
        let mut app = app();
        app.active = Pos::new(9, 5);
        app.run_command("today");
        let today = grind_sheet::calendar::Day::today().iso();
        assert_eq!(app.core.input_text(0, app.active).unwrap(), today);
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(app.core.input_text(0, app.active).unwrap(), "");
    }

    /// The calendar opens on the cell's date, with Alt+Down as well, and types the day it is
    /// moved to.
    #[test]
    fn a_date_is_picked_from_the_calendar() {
        let mut app = app();
        app.active = Pos::new(9, 5);
        (app.core)
            .enter(0, app.active, "2026-12-30", RecalcMode::Document)
            .unwrap();
        app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::ALT));
        let shown = screen(&mut app, 60, 12).join("\n");
        assert!(shown.contains("December 2026"), "{shown}");
        assert!(shown.contains("28 29 30 31  1  2  3"), "{shown}");
        press(&mut app, KeyCode::PageDown);
        press(&mut app, KeyCode::PageDown);
        press(&mut app, KeyCode::Down);
        assert!(screen(&mut app, 60, 12).join("\n").contains("March 2027"));
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.core.input_text(0, app.active).unwrap(), "2027-03-07");
        assert!(!screen(&mut app, 60, 12).join("\n").contains("March 2027"));
        app.run_command("date");
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.core.input_text(0, app.active).unwrap(), "2027-03-07");
    }

    #[test]
    fn data_bars_are_set_said_and_taken_away() {
        let mut app = app();
        app.active = Pos::new(9, 5);
        app.run_command("data-bar F10:F12 teal, solid");
        assert_eq!(app.status, "Data bars added");
        app.run_command("data-bar bluish");
        assert!(app.status.contains("bluish"), "{}", app.status);
        app.run_command("data-bar!");
        assert_eq!(app.core.bars(0).unwrap(), []);
    }

    #[test]
    fn data_bars_are_chosen_beside_the_cells() {
        let mut app = app();
        app.put_text("north\t30\t7\nsouth\t10\t5\nwest\t20\t9");
        app.active = Pos::new(1, 1);
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('l'));
        app.run_command("data-bar");
        let shown = screen(&mut app, 80, 24).join("\n");
        for word in ["B1:B3 C1:C3", "Teal", "Gradient", "Longest Bar", "30"] {
            assert!(shown.contains(word), "{word}: {shown}");
        }
        assert_eq!(app.core.bars(0).unwrap(), [], "opening it changes nothing");
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        let bars = app.core.bars(0).unwrap();
        assert_eq!(bars.len(), 2, "one for each column");
        assert_eq!(bars[0].color, "#2f9e8f");
        // The gradient, after the six colours.
        for _ in 0..5 {
            press(&mut app, KeyCode::Char('j'));
        }
        press(&mut app, KeyCode::Char(' '));
        assert!(app.core.bars(0).unwrap().iter().all(|bar| !bar.gradient));
        press(&mut app, KeyCode::Char('G'));
        press(&mut app, KeyCode::Right);
        let ends = app.core.bars(0).unwrap()[1].ends.clone();
        assert_eq!(ends.1, grind_sheet::BarEnd::Extreme);
        press(&mut app, KeyCode::Char('e'));
        assert_matches!(&app.mode, Mode::Command { buf } if buf == "data-bar teal, to largest, solid");
        type_str(&mut app, ", from 5");
        press(&mut app, KeyCode::Enter);
        let bars = app.core.bars(0).unwrap();
        assert_eq!(bars.len(), 2, "still both columns");
        for bar in bars {
            assert_eq!(bar.ends.0, grind_sheet::BarEnd::Number(5.0));
        }
        app.active = Pos::new(1, 2);
        app.run_command("data-bar");
        press(&mut app, KeyCode::Char('x'));
        assert_eq!(
            app.core.bars(0).unwrap().len(),
            1,
            "one cell is its own column"
        );
        assert!(!screen(&mut app, 80, 24).join("\n").contains("Teal"));
    }

    /// An address that names no sheet is on the one in front.
    #[test]
    fn a_bare_address_stays_on_the_sheet() {
        let mut app = app();
        app.sheet = app.core.add_sheet("Two").unwrap();
        app.run_command("C4");
        assert_eq!((app.sheet, app.active), (1, Pos::new(3, 2)));
        app.run_command("Sheet1.B2");
        assert_eq!((app.sheet, app.active), (0, Pos::new(1, 1)));
    }

    /// Fill a few cells the way a reader would, so the styling tests have something to look at.
    fn filled() -> App {
        let app = app();
        for (address, text) in [
            ("A1", "Party"),
            ("B1", "Votes"),
            ("A2", "CDU"),
            ("B2", "1200"),
        ] {
            let pos = grind_sheet::a1::parse(address)
                .and_then(|r| grind_sheet::a1::resolve(&app.core, &r))
                .expect("an address")
                .1;
            app.core
                .enter(0, pos, text, RecalcMode::No)
                .expect("enters");
        }
        app
    }

    /// Visual mode is the terminal's answer to dragging a rectangle out, and every verb over a
    /// range needs it first.
    #[test]
    fn visual_mode_selects_a_rectangle_and_the_marker_keys_style_it() {
        let mut app = filled();
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('l'));
        let (start, end) = app.rect();
        assert_eq!((start, end), (Pos::new(0, 0), Pos::new(0, 1)));

        press(&mut app, KeyCode::Char('*'));
        assert_matches!(app.mode, Mode::Normal, "the selection is spent");
        for col in 0..2 {
            let style = app
                .core
                .style_at(0, Pos::new(0, col))
                .expect("reads")
                .expect("styled");
            assert_eq!(style.font_weight.as_deref(), Some("bold"), "column {col}");
        }
        // And the cell below, outside the rectangle, is untouched.
        assert!(app.core.style_at(0, Pos::new(1, 0)).unwrap().is_none());
    }

    /// The register is tab-separated, which is the shape every other spreadsheet reads — and
    /// what `put` feeds back to `App::enter_range`, so a round trip is lossless.
    #[test]
    fn a_range_yanks_as_tab_separated_text_and_puts_back() {
        let mut app = filled();
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('l'));
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('y'));
        assert_eq!(app.register, "Party\tVotes\nCDU\t1200");

        // Put it three rows down: the rectangle lands from the active cell.
        app.active = Pos::new(4, 0);
        press(&mut app, KeyCode::Char('p'));
        assert_eq!(
            app.core.input_text(0, Pos::new(5, 1)).unwrap(),
            "1200",
            "the bottom-right of the rectangle"
        );
    }

    /// A paste is a rectangle from the active cell, and text inside a line being typed.
    #[test]
    fn a_paste_puts_a_rectangle_or_types_into_the_line() {
        let mut app = filled();
        app.active = Pos::new(4, 0);
        app.on_paste("a\tb\r=1+1\t4\r");
        assert_eq!(app.core.input_text(0, Pos::new(4, 1)).unwrap(), "b");
        assert!(app.core.formula(0, Pos::new(5, 0)).unwrap().is_some());
        assert_eq!(app.core.input_text(0, Pos::new(5, 1)).unwrap(), "4");

        press(&mut app, KeyCode::Char('i'));
        app.on_paste("two\rlines");
        assert_matches!(&app.mode, Mode::Insert { buf, .. } if buf.iter().collect::<String>().ends_with("two lines")
        );
    }

    /// `x` over a selection clears the selection, not one cell — which is the whole reason a
    /// range mode is worth having.
    #[test]
    fn clearing_covers_the_selection_and_undoes_in_one_step() {
        let mut app = filled();
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('l'));
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('x'));
        for pos in [Pos::new(0, 0), Pos::new(1, 1)] {
            assert_eq!(app.core.input_text(0, pos).unwrap(), "");
        }
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(app.core.input_text(0, Pos::new(0, 0)).unwrap(), "Party");
    }

    /// The command line carries the styling vocabulary the GTK shell's toolbar has.
    #[test]
    fn the_command_line_styles_and_formats() {
        let mut app = filled();
        for (command, check) in [
            ("bold", "bold"),
            ("italic", "italic"),
            ("underline", "underline"),
            ("strike", "strike"),
            ("indent", "indent"),
            ("rotate up", "rotate"),
            ("color red", "color"),
            ("fill yellow", "fill"),
            ("align center", "align"),
        ] {
            press(&mut app, KeyCode::Char(':'));
            type_str(&mut app, command);
            press(&mut app, KeyCode::Enter);
            let style = app
                .core
                .style_at(0, Pos::new(0, 0))
                .expect("reads")
                .expect("styled");
            let set = match check {
                "bold" => style.font_weight.is_some(),
                "italic" => style.font_style.is_some(),
                "underline" => style.is_underlined(),
                "strike" => style.is_struck(),
                "indent" => style.indent_mm().is_some(),
                "rotate" => style.rotation_degrees() == Some(90.0),
                "color" => style.color.as_deref() == grind_sheet::style::palette("red"),
                "fill" => style.background.as_deref() == grind_sheet::style::palette("yellow"),
                _ => style.align.as_deref() == Some("center"),
            };
            assert!(set, ":{command} — {style:?}");
        }

        // A number format is the core's own preset, not a format-code string.
        app.active = Pos::new(1, 1);
        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "format percent");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.core.value_text(0, Pos::new(1, 1)).unwrap(), "120000%");

        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "general");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.core.value_text(0, Pos::new(1, 1)).unwrap(), "1200");
    }

    /// `:charts` draws what `:chart` made, in characters, and says so when there is none.
    #[test]
    fn charts_draws_the_chart_the_terminal_inserted() {
        let mut app = filled();
        app.run_command("charts");
        assert!(app.status.contains("no chart"), "{}", app.status);
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('l'));
        press(&mut app, KeyCode::Char('j'));
        app.run_command("chart preview");
        let preview = screen(&mut app, 80, 14).join("\n");
        assert!(preview.contains("Preview"), "{preview}");
        assert!(
            app.core.charts(0).unwrap().is_empty(),
            "a preview writes nothing"
        );
        press(&mut app, KeyCode::Char('q')); // any key closes the pane
        app.run_command("chart");
        app.run_command("charts");
        let text = screen(&mut app, 80, 14).join("\n");
        assert!(text.contains("charts"), "{text}");
        assert!(text.contains("CDU"), "{text}");
        assert!(text.contains('█'), "{text}");
    }

    /// `:charts` is a list to take hold of a chart in: one selected, and the keys every window
    /// gives a selected chart acting on it, each one undo step.
    #[test]
    fn charts_pane_selects_a_chart_and_acts_on_it() {
        let mut app = filled();
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('l'));
        press(&mut app, KeyCode::Char('j'));
        app.run_command("chart");
        app.run_command("chart");
        assert_eq!(app.core.charts(0).unwrap().len(), 2, "{}", app.status);
        app.run_command("charts");
        let text = screen(&mut app, 100, 20).join("\n");
        assert!(
            text.contains(" 1  Bar") && text.contains(" 2  Bar"),
            "{text}"
        );
        assert!(text.contains("d delete"), "the keys are said: {text}");
        // It opens on the last; k selects the first, and L nudges that one a column right.
        press(&mut app, KeyCode::Char('k'));
        let x = |app: &App, i: usize| app.core.charts(0).unwrap()[i].x.clone();
        let (first, second) = (x(&app, 0), x(&app, 1));
        press(&mut app, KeyCode::Char('L'));
        assert_ne!(x(&app, 0), first, "{}", app.status);
        assert_eq!(x(&app, 1), second, "only the selected one moves");
        let wide = app.core.charts(0).unwrap()[0].width.clone();
        press(&mut app, KeyCode::Char('+'));
        assert_ne!(app.core.charts(0).unwrap()[0].width, wide);
        // d deletes it and says how to get it back; the pane stays on what is left.
        press(&mut app, KeyCode::Char('d'));
        assert_eq!(app.core.charts(0).unwrap().len(), 1);
        assert!(app.status.contains('u'), "{}", app.status);
        assert!(app.chart_pane.is_open());
        // Enter leaves the command line ready to change the selected chart.
        press(&mut app, KeyCode::Enter);
        assert!(!app.chart_pane.is_open());
        type_str(&mut app, "pie");
        press(&mut app, KeyCode::Enter);
        assert_eq!(
            app.core.charts(0).unwrap()[0].kind,
            grind_sheet::ChartKind::Pie,
            "{}",
            app.status
        );
        // Esc lets go of it: with nothing selected the commands mean the last chart again.
        app.run_command("charts");
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.chart_now(), None);
    }

    /// The GNOME dialog's kinds, here: `:chart new pie` inserts one, `:chart preview line` draws
    /// one without writing, and `b`/`l`/`p`/`a` in `:charts` turn the selected chart into one.
    #[test]
    fn a_chart_goes_in_as_a_chosen_kind_and_changes_kind_from_the_pane() {
        use grind_sheet::ChartKind;
        let mut app = filled();
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('l'));
        press(&mut app, KeyCode::Char('j'));
        app.run_command("chart preview line");
        assert!(
            app.core.charts(0).unwrap().is_empty(),
            "a preview writes nothing"
        );
        assert!(
            app.charts_text.contains(":chart new line"),
            "{}",
            app.charts_text
        );
        press(&mut app, KeyCode::Esc); // the preview pane put away
        app.run_command("chart new pie");
        assert_eq!(
            app.core.charts(0).unwrap()[0].kind,
            ChartKind::Pie,
            "{}",
            app.status
        );
        app.run_command("chart new donut");
        assert!(app.status.contains("not a kind"), "{}", app.status);
        assert_eq!(app.core.charts(0).unwrap().len(), 1);

        app.run_command("charts");
        let text = screen(&mut app, 140, 20).join("\n");
        assert!(text.contains("b/l/p/a"), "the keys are said: {text}");
        press(&mut app, KeyCode::Char('l'));
        assert_eq!(
            app.core.charts(0).unwrap()[0].kind,
            ChartKind::Line,
            "{}",
            app.status
        );
        assert!(app.chart_pane.is_open(), "the pane stays on it");
        press(&mut app, KeyCode::Char('a'));
        assert_eq!(app.core.charts(0).unwrap()[0].kind, ChartKind::Area);
        press(&mut app, KeyCode::Char('b'));
        assert_eq!(app.core.charts(0).unwrap()[0].kind, ChartKind::Bar);
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(
            app.core.charts(0).unwrap()[0].kind,
            ChartKind::Area,
            "one u, one change"
        );
    }

    /// While `:format percent` is still being typed the status bar says what it would make of the
    /// active cell, and nothing has been written.
    #[test]
    fn a_format_being_typed_shows_what_it_would_display() {
        let mut app = filled();
        app.active = Pos::new(1, 1); // B2, 1200
        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "format percent");
        let status = screen(&mut app, 80, 8).last().cloned().unwrap_or_default();
        assert!(status.contains("→ 120000%"), "{status:?}");
        assert_eq!(app.core.value_text(0, Pos::new(1, 1)).unwrap(), "1200");
    }

    /// Styling is *drawn*: bold is bold, and a number sits to the right of its column.
    #[test]
    fn a_styled_cell_is_drawn_with_the_terminals_own_attributes() {
        let mut app = filled();
        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "bold");
        press(&mut app, KeyCode::Enter);

        let mut terminal = Terminal::new(TestBackend::new(40, 8)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        // A1 is the first cell of the first grid row, past the title bar, the column headers
        // and the row header.
        let cell = buffer[(ROW_HEADER_WIDTH, 2)].style();
        assert!(
            cell.add_modifier.contains(Modifier::BOLD),
            "A1 draws bold: {cell:?}"
        );
        let plain = buffer[(ROW_HEADER_WIDTH, 3)].style();
        assert!(!plain.add_modifier.contains(Modifier::BOLD), "{plain:?}");
    }

    /// A plain number too wide for its column narrows as LibreOffice's General format narrows
    /// it — fewer decimals — and a formatted one is still `###` (`Viewport::narrower`).
    #[test]
    fn a_plain_number_narrows_to_its_column_and_a_formatted_one_is_hashes() {
        let core = Arc::new(CoreApp::new());
        core.set_cell(0, Pos::new(0, 0), CellValue::Number(154.719066107646))
            .unwrap();
        core.set_cell(0, Pos::new(1, 0), CellValue::Number(154.719066107646))
            .unwrap();
        core.set_format(
            0,
            Pos::new(1, 0),
            Pos::new(1, 0),
            Some(grind_sheet::numfmt::preset(
                grind_sheet::numfmt::Kind::Number,
                9,
                false,
                "",
            )),
        )
        .unwrap();
        let mut app = App::new(core, Arc::new(RedrawFlag::default()), None);
        let lines = screen(&mut app, 40, 8);
        let a1 = lines[2].trim_end();
        assert!(a1.contains("154.71"), "{a1:?}");
        assert!(
            !a1.contains('#') && !a1.contains("154.719066107646"),
            "{a1:?}"
        );
        assert!(lines[3].contains("###"), "{:?}", lines[3]);
    }

    /// Text left, numbers right, TRUE and errors centred, and a number whose style says `justify`
    /// where a number goes (`grind_sheet::look::align`).
    #[test]
    fn a_cell_sits_in_its_column_where_the_core_puts_it() {
        let mut app = filled();
        for (row, typed) in ["ab", "TRUE", "=1/0", "12"].into_iter().enumerate() {
            app.core
                .enter(0, Pos::new(row as u32, 0), typed, RecalcMode::No)
                .unwrap();
        }
        let justified = CellStyle {
            align: Some("justify".to_owned()),
            ..CellStyle::default()
        };
        app.core
            .set_style(0, Pos::new(3, 0), Pos::new(3, 0), Some(justified))
            .unwrap();
        app.core
            .set_col_width(0, 0..1, Some(geom::length(12)))
            .unwrap();
        let lines = screen(&mut app, 60, 12);
        let cell = |text: &str| {
            let line = lines.iter().find(|line| line.contains(text)).unwrap();
            let after = line.split_once(text).unwrap();
            (after.0.to_owned(), after.1.to_owned())
        };
        let left = |text: &str| cell(text).0.chars().rev().take_while(|c| *c == ' ').count();
        assert!(left("ab") < left("TRUE"), "{lines:#?}");
        assert!(left("ab") < left("#DIV/0!"), "{lines:#?}");
        assert!(left("TRUE") < left("12"), "{lines:#?}");
    }

    /// A column is as wide as the document says it is.
    #[test]
    fn the_document_s_own_column_widths_are_drawn() {
        let mut app = filled();
        app.core
            .set_col_width(0, 0..1, Some("2in".to_owned()))
            .expect("a width");
        let header = screen(&mut app, 60, 8).remove(1);
        // A is twenty cells wide now, so B's header sits at 7 + 20 rather than at 7 + 10.
        assert_eq!(
            header
                .char_indices()
                .find(|(_, c)| *c == 'B')
                .map(|(i, _)| i),
            Some(usize::from(ROW_HEADER_WIDTH) + 20 + 4),
            "B is centred in its own column, past a twenty-cell A: {header:?}"
        );

        app.core
            .set_col_width(0, 0..1, None)
            .expect("back to the default");
        let header = screen(&mut app, 60, 8).remove(1);
        assert_eq!(
            header
                .char_indices()
                .find(|(_, c)| *c == 'B')
                .map(|(i, _)| i),
            Some(usize::from(ROW_HEADER_WIDTH) + 10 + 4)
        );
    }

    /// `:fit` measures the widest text in terminal cells and writes the width back.
    #[test]
    fn fit_makes_a_column_as_wide_as_its_widest_text() {
        let mut app = filled();
        app.run_command("fit");
        let widths = app.core.col_widths(app.sheet).expect("widths");
        // "Party" is five cells, and one blank follows it.
        assert_eq!(widths, vec![(0, geom::length(6))]);
        assert!(app.status.starts_with("Fitted"), "{}", app.status);
    }

    /// `:group` puts the thousands separator in, and takes it out again.
    #[test]
    fn group_toggles_the_thousands_separator() {
        let mut app = filled();
        app.run_command("B2");
        app.run_command("group");
        assert_eq!(app.core.value_text(0, Pos::new(1, 1)).unwrap(), "1,200");
        app.run_command("group");
        assert_eq!(app.core.value_text(0, Pos::new(1, 1)).unwrap(), "1200");
    }

    /// A formula reads in plain words on the formula line at rest, `:friendly` shows it as
    /// stored, and `:explain` unfolds it in a pane, one call a row.
    #[test]
    fn a_formula_reads_friendly_and_explains_unfolded() {
        let mut app = filled();
        app.core
            .enter(
                0,
                Pos::new(2, 1),
                "=ROUND(SUM([.B2:.B2]);2)",
                RecalcMode::Document,
            )
            .unwrap();
        app.run_command("B3");
        let line = |app: &mut App| {
            screen(app, 100, 10)
                .into_iter()
                .find(|line| line.contains(" B3 "))
                .unwrap_or_default()
        };
        assert!(
            line(&mut app).contains("Round(Value: Sum(Number: B2:B2)"),
            "{:?}",
            line(&mut app)
        );
        app.run_command("friendly");
        assert!(
            line(&mut app).contains("=ROUND(SUM("),
            "{:?}",
            line(&mut app)
        );

        app.run_command("explain");
        assert!(app.explained.is_open());
        let pane = screen(&mut app, 100, 12).join("\n");
        assert!(pane.contains("Round") && pane.contains("Sum"), "{pane}");
        press(&mut app, KeyCode::Esc);
        assert!(!app.explained.is_open());
    }

    /// A mark says its direction in its glyph and its distance in its weight.
    #[test]
    fn a_trace_mark_is_bold_when_direct_and_dim_when_not() {
        let direct = trace_span(
            Mark {
                reads: true,
                direct: true,
            },
            Style::default(),
        );
        assert_eq!(direct.content, "<");
        assert!(direct.style.add_modifier.contains(Modifier::BOLD));
        let further = trace_span(
            Mark {
                reads: false,
                direct: false,
            },
            Style::default(),
        );
        assert_eq!(further.content, ">");
        assert!(further.style.add_modifier.contains(Modifier::DIM));
    }

    /// `:dependencies` lists both directions with what each cell shows, and Enter goes to one.
    #[test]
    fn dependencies_lists_both_ways_and_jumps() {
        let mut app = filled();
        app.core
            .enter(0, Pos::new(2, 1), "=[.B2]*2", RecalcMode::Document)
            .unwrap();
        app.core
            .enter(0, Pos::new(3, 1), "=[.B3]+[Nope.A1]", RecalcMode::Document)
            .unwrap();
        app.active = Pos::new(2, 1);
        app.run_command("dependencies");
        assert!(app.traced.is_open());
        let labels: Vec<(usize, &str)> = app
            .traced
            .rows()
            .iter()
            .map(|row| (row.depth, row.label.as_str()))
            .collect();
        assert_eq!(
            labels,
            [
                (0, "Reads"),
                (1, "Sheet1.B2  1200"),
                (0, "Read by"),
                (1, "Sheet1.B4  #REF!"),
            ]
        );
        let pane = screen(&mut app, 80, 12).join("\n");
        assert!(pane.contains("B3 dependencies"), "{pane}");
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Enter);
        assert!(!app.traced.is_open());
        assert_eq!(app.active, Pos::new(1, 1));
        // The trace stays on B3 while its entries are visited: B2 is read, B4 reads it.
        let row = |app: &mut App, number: &str| {
            screen(app, 80, 12)
                .into_iter()
                .find(|line| line.trim_start().starts_with(number))
                .unwrap_or_default()
        };
        assert!(row(&mut app, "2 ").contains('<'), "{}", row(&mut app, "2 "));
        assert!(row(&mut app, "4 ").contains('>'), "{}", row(&mut app, "4 "));
        assert!(
            !row(&mut app, "5 ").contains('>'),
            "{}",
            row(&mut app, "5 ")
        );
        app.core
            .enter(0, Pos::new(4, 1), "=[.B3]", RecalcMode::Document)
            .unwrap();
        assert!(
            row(&mut app, "5 ").contains('>'),
            "an edit refreshes the marks"
        );
        app.run_command("dependencies!");
        assert!(
            !row(&mut app, "2 ").contains('<'),
            "{}",
            row(&mut app, "2 ")
        );

        app.active = Pos::new(3, 1);
        app.run_command("dependencies 1");
        let labels: Vec<&str> = app
            .traced
            .rows()
            .iter()
            .map(|row| row.label.as_str())
            .collect();
        assert_eq!(
            labels,
            [
                "Reads",
                "Sheet1.B3  2400",
                "Nope.A1  refers to nothing",
                "Read by",
                "nothing"
            ]
        );
        press(&mut app, KeyCode::Esc);

        app.run_command("dependencies none");
        assert!(!app.traced.is_open());
        assert!(app.status.contains("as a number"), "{}", app.status);
    }

    /// `:fit rows` takes the selected rows' own heights away, and `:fit all` fits every column in
    /// use as one undo step, keeping the heights no wrapping text is cut or spread by.
    #[test]
    fn fit_rows_and_fit_all() {
        let mut app = filled();
        app.core
            .set_row_height(app.sheet, 0..3, Some("1cm".into()))
            .unwrap();
        app.run_command("fit rows");
        assert_eq!(
            app.core.row_heights(app.sheet).unwrap().len(),
            2,
            "row 1 only"
        );
        app.run_command("fit all");
        assert_eq!(
            app.core.row_heights(app.sheet).unwrap().len(),
            2,
            "the document's own choice"
        );
        assert!(
            !app.core.col_widths(app.sheet).unwrap().is_empty(),
            "no column was fitted"
        );
        assert!(app.core.undo());
        assert!(
            app.core.col_widths(app.sheet).unwrap().is_empty(),
            "one undo step"
        );
    }

    /// A fit shown on opening changes what is drawn and not the document; `:fit keep` writes it.
    #[test]
    fn a_shown_fit_is_kept_by_fit_keep() {
        let mut app = filled();
        app.run_command("fit keep");
        assert!(app.status.starts_with("no fitted sizes"), "{}", app.status);
        app.show_fit();
        assert!(
            !app.core.col_widths(app.sheet).unwrap().is_empty(),
            "the fit shows"
        );
        app.run_command("fit keep");
        assert!(!app.core.shows_fit(app.sheet));
        assert!(
            !app.core.col_widths(app.sheet).unwrap().is_empty(),
            "and is written"
        );
        assert!(app.core.undo());
        assert!(
            app.core.col_widths(app.sheet).unwrap().is_empty(),
            "in one undo step"
        );
    }

    /// A hidden column is *absent*, exactly as a filtered row already was — the other axis of
    /// the same rule.
    #[test]
    fn a_hidden_column_is_folded_away_and_show_brings_it_back() {
        let mut app = filled();
        press(&mut app, KeyCode::Char('l')); // onto B
        app.run_command("hide");
        let header = screen(&mut app, 60, 8).remove(1);
        assert!(!header.contains('B'), "B is gone: {header:?}");
        assert!(header.contains('A') && header.contains('C'), "{header:?}");
        assert_eq!(
            app.active.col, 2,
            "the cursor stepped off the hidden column"
        );

        // `:show` needs the hidden column selected, which `:B1` is how you say.
        app.run_command("B1");
        app.run_command("show");
        assert!(screen(&mut app, 60, 8).remove(1).contains('B'));
    }

    /// The title bar is this shell's only answer to "which sheets are there", which is why it
    /// costs a row.
    #[test]
    fn the_title_bar_names_the_document_and_lists_its_sheets() {
        let mut app = filled();
        app.path = Some(PathBuf::from("book.fods"));
        app.core.add_sheet("Data").expect("a second sheet");
        let title = screen(&mut app, 60, 8).remove(0);
        assert!(title.contains("SHEET"), "{title:?}");
        assert!(title.contains("book.fods"), "{title:?}");
        assert!(
            title.contains("Sheet1") && title.contains("Data"),
            "{title:?}"
        );
        assert!(
            title.contains('\u{25cf}'),
            "the fixture has unsaved changes and says so: {title:?}"
        );
    }

    /// `:find`, then vi's own two keys — the first client in the suite that can search cells at
    /// all (`doc/feature-matrix.md` §4 had a row of ○).
    #[test]
    fn substitute_replaces_in_every_cell_as_one_undo_step() {
        let mut app = filled();
        app.core
            .enter(0, Pos::new(2, 1), "=[.B2]*2", RecalcMode::No)
            .expect("a formula");
        app.run_command("s/1200/1300/");
        assert_eq!(app.status, "replaced in 1 cell");
        // A number stays a number, and the formula reading it was recalculated in the same step.
        assert_eq!(
            value_at(&app.core, 0, Pos::new(1, 1)).unwrap(),
            CellValue::Number(1300.0)
        );
        assert_eq!(
            value_at(&app.core, 0, Pos::new(2, 1)).unwrap(),
            CellValue::Number(2600.0)
        );
        assert!(app.core.undo());
        assert_eq!(
            value_at(&app.core, 0, Pos::new(1, 1)).unwrap(),
            CellValue::Number(1200.0)
        );

        // A formula the replace would break is named, and left as it was.
        app.run_command("s/*/ /");
        assert!(app.status.contains("first Sheet1.B3"), "{}", app.status);
        assert_eq!(app.core.input_text(0, Pos::new(2, 1)).unwrap(), "=B2*2");

        app.run_command("s/nowhere/x/");
        assert_eq!(app.status, "no cell holds nowhere");
    }

    #[test]
    fn find_marks_every_match_and_n_steps_through_them() {
        let mut app = filled();
        app.run_command("find 12");
        // B2 holds 1200; the cursor went to the first match at or after A1.
        assert_eq!(app.active, Pos::new(1, 1), "{}", app.status);
        assert!(app.status.starts_with("1 of 1"), "{}", app.status);

        app.core
            .enter(0, Pos::new(3, 0), "12 apples", RecalcMode::No)
            .expect("a second match");
        app.run_command("find 12");
        assert_eq!(app.find.hits.len(), 2);
        press(&mut app, KeyCode::Char('n'));
        assert_eq!(app.active, Pos::new(3, 0));
        press(&mut app, KeyCode::Char('n'));
        assert_eq!(app.active, Pos::new(1, 1), "and it wraps");
        press(&mut app, KeyCode::Char('N'));
        assert_eq!(app.active, Pos::new(3, 0), "backwards too");

        // The matches are marked in the grid, and Esc puts the marks away.
        let mut terminal = Terminal::new(TestBackend::new(40, 10)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let marked = terminal.backend().buffer()[(ROW_HEADER_WIDTH, 5)].style();
        assert_eq!(marked.bg, Some(Color::LightYellow), "{marked:?}");
        press(&mut app, KeyCode::Esc);
        assert!(
            !app.find.is_on(),
            "Esc puts the search away with the selection"
        );
    }

    /// An undo marks the cells it brought back until the next key — the terminal's flash.
    #[test]
    fn an_undo_marks_what_it_changed_until_the_next_key() {
        let mut app = app();
        app.core
            .enter(0, Pos::new(2, 0), "7", RecalcMode::Document)
            .unwrap();
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(app.status, "undid Typing in A3");
        let mut terminal = Terminal::new(TestBackend::new(40, 10)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let marked = terminal.backend().buffer()[(ROW_HEADER_WIDTH, 4)].style();
        assert_eq!(marked.bg, Some(Color::LightCyan), "{marked:?}");

        press(&mut app, KeyCode::Char('j'));
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let plain = terminal.backend().buffer()[(ROW_HEADER_WIDTH, 4)].style();
        assert_ne!(plain.bg, Some(Color::LightCyan), "{plain:?}");
    }

    /// A search finds a formula by what was *typed*, not only by what it came to.
    #[test]
    fn a_formula_is_found_by_its_own_text() {
        let mut app = app();
        app.core
            .enter(0, Pos::new(0, 0), "=SUM([.B1:.B4])", RecalcMode::Document)
            .expect("a formula");
        app.run_command("find sum");
        assert_eq!(app.find.hits.len(), 1, "{}", app.status);
        assert_eq!(app.active, Pos::new(0, 0));
    }

    /// Fill down, with the references shifting.
    #[test]
    fn filling_down_shifts_every_relative_reference() {
        let mut app = app();
        for (pos, text) in [
            (Pos::new(0, 0), "2"),
            (Pos::new(1, 0), "3"),
            (Pos::new(2, 0), "4"),
            (Pos::new(0, 1), "=[.A1]*10"),
        ] {
            app.core
                .enter(0, pos, text, RecalcMode::Document)
                .expect("enters");
        }
        // Select B1:B3 and fill down from B1.
        app.active = Pos::new(0, 1);
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('j'));
        app.run_command("down");
        assert_eq!(value_at(&app.core, 0, Pos::new(1, 1)).unwrap(), 30.0.into());
        assert_eq!(value_at(&app.core, 0, Pos::new(2, 1)).unwrap(), 40.0.into());
        assert!(app.status.starts_with("filled"), "{}", app.status);
    }

    /// `:calc` lists the document's formulas and Enter goes to the chosen one's cell.
    #[test]
    fn the_calculation_list_jumps_to_a_formula() {
        let mut app = app();
        for (pos, text) in [(Pos::new(0, 0), "2"), (Pos::new(3, 2), "=[.A1]*5")] {
            app.core
                .enter(0, pos, text, RecalcMode::Document)
                .expect("enters");
        }
        app.run_command("calc");
        assert!(app.calculations.is_open());
        press(&mut app, KeyCode::Enter);
        assert!(!app.calculations.is_open());
        assert_eq!(app.active, Pos::new(3, 2));
    }

    /// `:new` and `:open` ask the event loop to swap the pane, and refuse to lose unsaved work.
    #[test]
    fn new_and_open_ask_for_another_pane() {
        let mut app = app();
        app.run_command("new text");
        assert_eq!(
            app.take_switch(),
            Some(crate::app::Switch::New(grind_core::DocumentKind::Text))
        );
        app.run_command("welcome");
        assert_eq!(app.take_switch(), Some(crate::app::Switch::Welcome));
        app.run_command("open book.fods");
        assert_eq!(
            app.take_switch(),
            Some(crate::app::Switch::Open("book.fods".into()))
        );
        app.core
            .enter(0, Pos::new(0, 0), "1", RecalcMode::Document)
            .unwrap();
        app.run_command("new");
        assert!(
            app.take_switch().is_none(),
            "unsaved work is not thrown away"
        );
        assert!(app.status.contains("unsaved"), "{}", app.status);
        app.run_command("new!");
        assert!(app.take_switch().is_some());
    }

    /// `:rule` adds a rule over the selection, `:rules` lists it, `:rule!` takes it away.
    #[test]
    fn a_rule_is_added_listed_and_dropped() {
        let mut app = app();
        app.run_command("rule red =A1>0");
        assert_eq!(app.core.rules(0).unwrap().len(), 1, "{}", app.status);
        assert_eq!(app.core.rules(0).unwrap()[0].condition, "[.A1]>0");
        app.run_command("rule purple =A1>0");
        assert!(app.status.starts_with("usage"), "{}", app.status);
        app.run_command("rule bold =A1>");
        assert_eq!(app.core.rules(0).unwrap().len(), 1);
        app.run_command("rules");
        assert!(app.rules.is_open());
        press(&mut app, KeyCode::Enter);
        assert!(!app.rules.is_open());
        app.run_command("rule! 2");
        assert_eq!(app.core.rules(0).unwrap().len(), 1);
        app.run_command("rule!");
        assert!(app.core.rules(0).unwrap().is_empty(), "{}", app.status);
    }

    #[test]
    fn a_data_bar_is_drawn_behind_its_number() {
        let mut app = app();
        for row in 0..3 {
            let value = CellValue::Number(f64::from(row) + 1.0);
            app.core.set_cell(0, Pos::new(row, 1), value).unwrap();
        }
        let bar = grind_sheet::DataBar::over(Pos::new(0, 1), Pos::new(2, 1), "#4a86c8");
        app.core.set_bars(0, vec![bar.clone()]).unwrap();
        let filled = |app: &mut App| -> Vec<usize> {
            let mut terminal = Terminal::new(TestBackend::new(60, 10)).unwrap();
            terminal.draw(|frame| app.draw(frame)).unwrap();
            let buffer = terminal.backend().buffer().clone();
            (2..5)
                .map(|row| {
                    (0..60)
                        .filter(|c| buffer[(*c, row)].bg == Color::LightBlue)
                        .count()
                })
                .collect()
        };
        let widths = filled(&mut app);
        assert!(
            widths[0] > 0 && widths[0] < widths[1] && widths[1] < widths[2],
            "{widths:?}"
        );
        assert!(screen(&mut app, 60, 10)[4].contains('3'));
        let alone = grind_sheet::DataBar {
            show_value: false,
            ..bar
        };
        app.core.set_bars(0, vec![alone]).unwrap();
        assert_eq!(filled(&mut app), widths);
        let line = &screen(&mut app, 60, 10)[4];
        let mut cells = line.chars().skip(usize::from(ROW_HEADER_WIDTH));
        assert!(cells.all(|c| c != '3'), "{line}");
    }

    /// `:functions` is a pane of the catalog, and Enter starts an edit with the chosen function.
    #[test]
    fn the_function_list_starts_a_formula() {
        let mut app = app();
        app.run_command("functions sum");
        assert!(app.functions.is_open());
        press(&mut app, KeyCode::Enter);
        assert!(!app.functions.is_open());
        match &app.mode {
            Mode::Insert { buf, .. } => {
                let text: String = buf.iter().collect();
                assert!(text.starts_with('=') && text.ends_with('('), "{text}");
            }
            _ => panic!("an edit is open"),
        }
    }

    /// `w` jumps to the edge of the data, and `V`, Ctrl+V and Ctrl+A select a row, a column and
    /// everything the sheet uses.
    #[test]
    fn edges_and_whole_selections() {
        let mut app = app();
        for (pos, text) in [
            (Pos::new(0, 0), "a"),
            (Pos::new(0, 1), "b"),
            (Pos::new(0, 2), "c"),
            (Pos::new(2, 0), "d"),
        ] {
            app.core
                .enter(0, pos, text, RecalcMode::Document)
                .expect("enters");
        }
        app.active = Pos::new(0, 0);
        press(&mut app, KeyCode::Char('w'));
        assert_eq!(app.active, Pos::new(0, 2), "the end of the run");
        press(&mut app, KeyCode::Char('V'));
        assert_eq!(app.rect(), (Pos::new(0, 0), Pos::new(0, 2)));
        press(&mut app, KeyCode::Esc);
    }

    /// Point mode: in a formula where a reference could go, the arrows point at a cell and write
    /// its address; they keep moving it, and typing anything ends it.
    #[test]
    fn arrows_point_at_cells_inside_a_formula() {
        let mut app = app();
        app.active = Pos::new(0, 0);
        press(&mut app, KeyCode::Char('c'));
        press(&mut app, KeyCode::Char('='));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Right);
        match &app.mode {
            Mode::Insert { buf, .. } => assert_eq!(buf.iter().collect::<String>(), "=B2"),
            _ => panic!("still editing"),
        }
        press(&mut app, KeyCode::Char('+'));
        press(&mut app, KeyCode::Down);
        match &app.mode {
            Mode::Insert { buf, .. } => assert_eq!(buf.iter().collect::<String>(), "=B2+A2"),
            _ => panic!("still editing"),
        }
        // After a reference an arrow is the caret's again, not a second pointing.
        press(&mut app, KeyCode::Char('1'));
        press(&mut app, KeyCode::Left);
        match &app.mode {
            Mode::Insert { buf, cursor } => {
                assert_eq!(buf.iter().collect::<String>(), "=B2+A21");
                assert_eq!(*cursor, 6);
            }
            _ => panic!("still editing"),
        }
    }

    /// F4 cycles the `$` markers of the reference being pointed at, and of the one the caret is
    /// at the end of; the pointed reference keeps moving afterwards.
    #[test]
    fn f4_cycles_absolute_markers() {
        let text = |app: &App| match &app.mode {
            Mode::Insert { buf, .. } => buf.iter().collect::<String>(),
            _ => panic!("still editing"),
        };
        let mut app = app();
        app.active = Pos::new(0, 0);
        press(&mut app, KeyCode::Char('c'));
        press(&mut app, KeyCode::Char('='));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::F(4));
        assert_eq!(text(&app), "=$A$2");
        press(&mut app, KeyCode::Down);
        assert_eq!(text(&app), "=A3", "a moved pointer writes a plain address");
        press(&mut app, KeyCode::Char('+'));
        for c in "B1".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        for expected in ["=A3+$B$1", "=A3+B$1", "=A3+$B1", "=A3+B1"] {
            press(&mut app, KeyCode::F(4));
            assert_eq!(text(&app), expected);
        }
    }

    /// `:sort desc` with the cursor in a table orders it by the cursor's column, its heading kept.
    #[test]
    fn sort_orders_the_table_around_the_cursor() {
        let mut app = app();
        for (row, (name, score)) in [
            ("Name", "Score"),
            ("pear", "1"),
            ("fig", "3"),
            ("kiwi", "2"),
        ]
        .into_iter()
        .enumerate()
        {
            let row = u32::try_from(row).unwrap();
            app.core
                .enter(0, Pos::new(row, 0), name, RecalcMode::No)
                .expect("enters");
            app.core
                .enter(0, Pos::new(row, 1), score, RecalcMode::No)
                .expect("enters");
        }
        app.active = Pos::new(2, 1);
        app.run_command("sort desc");
        let names: Vec<String> = (0..4)
            .map(|row| app.core.value_text(0, Pos::new(row, 0)).unwrap())
            .collect();
        assert_eq!(names, ["Name", "fig", "kiwi", "pear"], "{}", app.status);
        assert_eq!(app.rect(), (Pos::new(0, 0), Pos::new(3, 1)));
        // The sorted table stays selected with the cursor in its first column, so again sorts by name.
        app.run_command("sort desc");
        assert_eq!(app.core.value_text(0, Pos::new(1, 0)).unwrap(), "pear");
    }

    /// `:insert-rows` makes as many empty rows as the selection spans, above it; `:delete-rows`
    /// takes the selected rows away; references follow both (`App::insert_rows`).
    #[test]
    fn insert_and_delete_rows_over_the_selection() {
        let mut app = app();
        for (row, text) in [(0, "1"), (1, "2"), (2, "=[.A2]*10")] {
            app.core
                .enter(0, Pos::new(row, 0), text, RecalcMode::Document)
                .expect("enters");
        }
        app.active = Pos::new(1, 0);
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('j'));
        app.run_command("insert-rows");
        assert_eq!(
            value_at(&app.core, 0, Pos::new(3, 0)).unwrap(),
            2.0.into(),
            "{}",
            app.status
        );
        assert_eq!(
            app.core.formula(0, Pos::new(4, 0)).unwrap().as_deref(),
            Some("=[.A4]*10")
        );
        app.active = Pos::new(1, 0);
        app.run_command("delete-rows");
        assert!(
            app.status.ends_with("\u{2014} u takes it back"),
            "{}",
            app.status
        );
        assert_eq!(
            app.core.formula(0, Pos::new(3, 0)).unwrap().as_deref(),
            Some("=[.A3]*10")
        );
        // vi's `o` and `O`, and Alt+Shift with an arrow: the cursor lands on the new line.
        app.active = Pos::new(0, 0);
        press(&mut app, KeyCode::Char('o'));
        assert_eq!(app.active, Pos::new(1, 0));
        press(&mut app, KeyCode::Char('O'));
        assert_eq!(app.active, Pos::new(1, 0));
        press(&mut app, KeyCode::Char('u'));
        press(&mut app, KeyCode::Char('u'));
        // The same sideways, over the selection's columns.
        app.active = Pos::new(0, 0);
        app.run_command("insert-cols");
        let moved = app.core.formula(0, Pos::new(3, 1)).unwrap();
        assert_eq!(moved.as_deref(), Some("=[.B3]*10"), "{}", app.status);
        app.active = Pos::new(0, 0);
        app.run_command("delete-cols");
        let back = app.core.formula(0, Pos::new(3, 0)).unwrap();
        assert_eq!(back.as_deref(), Some("=[.A3]*10"));
    }

    /// `:yank-format` then `:put-format` repeats a cell's look over a selection, as one undo.
    #[test]
    fn put_format_repeats_the_yanked_look() {
        let mut app = app();
        let bold = grind_sheet::style::CellStyle {
            font_weight: Some("bold".into()),
            ..Default::default()
        };
        let origin = Pos::new(0, 0);
        app.core
            .set_style(0, origin, origin, Some(bold.clone()))
            .unwrap();
        app.run_command("put-format");
        assert!(app.status.contains(":yank-format first"), "{}", app.status);
        app.run_command("yank-format");
        app.active = Pos::new(2, 1);
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('j'));
        app.run_command("put-format");
        assert_eq!(app.status, "2 cells restyled \u{2014} u takes it back");
        for row in [2, 3] {
            let style = app.core.style_at(0, Pos::new(row, 1)).unwrap();
            assert_eq!(style.as_ref(), Some(&bold));
        }
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(app.core.style_at(0, Pos::new(3, 1)).unwrap(), None);
    }

    /// What a filter hides is in no selection: `y` leaves it out and `x` leaves it alone.
    #[test]
    fn a_selection_in_a_filtered_table_is_the_rows_that_show() {
        let mut app = app();
        for (row, text) in ["Who", "a", "x", "b"].into_iter().enumerate() {
            let at = Pos::new(row as u32, 0);
            (app.core.enter(0, at, text, RecalcMode::Document)).expect("enters");
        }
        let mut filter = grind_sheet::Filter::new("f", Pos::new(0, 0), Pos::new(3, 0));
        filter.keep.insert(0, ["a", "b"].map(str::to_owned).into());
        app.core.set_filter(0, Some(filter)).unwrap();
        let select = |app: &mut App| {
            app.active = Pos::new(1, 0);
            press(app, KeyCode::Char('v'));
            press(app, KeyCode::Char('j'));
            assert_eq!(app.active, Pos::new(3, 0), "one step over the hidden row");
        };
        select(&mut app);
        press(&mut app, KeyCode::Char('y'));
        assert_eq!(app.register, "a\nb");
        assert!(app.status.contains("2 cells"), "{}", app.status);
        select(&mut app);
        press(&mut app, KeyCode::Char('x'));
        assert_eq!(app.core.input_text(0, Pos::new(2, 0)).unwrap(), "x");
        assert_eq!(app.core.input_text(0, Pos::new(3, 0)).unwrap(), "");
    }

    /// `:across` fills the whole selection from the active cell, `:value` freezes formulas into
    /// what they show, `:yank-values` copies the shown text, and `:filter` toggles an autofilter.
    #[test]
    fn across_value_yank_values_and_filter() {
        let mut app = app();
        for (pos, text) in [
            (Pos::new(0, 0), "Item"),
            (Pos::new(1, 0), "2"),
            (Pos::new(2, 0), "3"),
            (Pos::new(1, 1), "=[.A2]*10"),
        ] {
            app.core
                .enter(0, pos, text, RecalcMode::Document)
                .expect("enters");
        }
        app.active = Pos::new(1, 1);
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('j'));
        app.run_command("across");
        assert_eq!(
            value_at(&app.core, 0, Pos::new(2, 1)).unwrap(),
            30.0.into(),
            "{}",
            app.status
        );

        app.active = Pos::new(1, 1);
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('j'));
        app.run_command("yank-values");
        assert_eq!(app.register, "20\n30");
        app.run_command("value");
        assert_eq!(app.core.formula(0, Pos::new(2, 1)).unwrap(), None);
        assert_eq!(value_at(&app.core, 0, Pos::new(2, 1)).unwrap(), 30.0.into());

        app.active = Pos::new(0, 0);
        app.run_command("filter");
        assert!(app.core.filter(0).unwrap().is_some(), "{}", app.status);
        app.run_command("filter");
        assert!(app.core.filter(0).unwrap().is_none());

        // With words, it keeps what holds them in the cursor's column.
        app.active = Pos::new(0, 1);
        app.run_command("filter 20");
        assert_eq!(app.status, "1 value kept");
        assert!(app.core.hidden_rows(0).unwrap().contains(&2));
        app.run_command("filter nowhere");
        assert_eq!(app.status, "nothing in this column has “nowhere”");
        assert!(app.core.hidden_rows(0).unwrap().contains(&2), "as it was");
        app.run_command("filter");
        assert!(app.core.filter(0).unwrap().is_none());

        app.active = Pos::new(0, 0);
        app.run_command("chart");
        assert_eq!(app.core.charts(0).unwrap().len(), 1, "{}", app.status);
        let picture = std::env::temp_dir().join(format!("grind-tui-{}.svg", std::process::id()));
        app.run_command(&format!("chart export {}", picture.display()));
        assert!(app.status.starts_with("wrote "), "{}", app.status);
        assert!(std::fs::read(&picture).unwrap().starts_with(b"<svg"));
        std::fs::remove_file(&picture).unwrap();
        app.run_command("chart export chart.gif");
        assert!(app.status.contains(".svg or .png"), "{}", app.status);
        app.run_command("chart width=9cm");
        assert_eq!(
            app.core.charts(0).unwrap()[0].width,
            "9cm",
            "{}",
            app.status
        );
        app.active = Pos::new(10, 3);
        app.run_command("chart here");
        assert!(app.status.contains("D11"), "{}", app.status);
        assert_eq!(app.core.charts(0).unwrap()[0].x, "75.000mm");
        app.run_command("chart!");
        assert!(
            app.core.charts(0).unwrap().is_empty(),
            "{:?}",
            app.core.charts(0).unwrap()
        );
    }

    /// `:dict` opens the personal dictionary in a pane of its own, any key closes it, and a verb
    /// it does not know says what it does know. Reading only: adding and removing write the
    /// person's own list, which `grind-spell`'s tests and the CLI's cover against a scratch one.
    #[test]
    fn dict_opens_the_personal_dictionary_and_says_its_verbs() {
        let mut app = app();
        app.run_command("dict");
        assert!(app.dict.is_open());
        press(&mut app, KeyCode::Esc);
        assert!(!app.dict.is_open());
        app.run_command("dict frob");
        assert!(app.status.starts_with("usage: :dict"), "{}", app.status);
        app.run_command("dict add two words");
        assert_eq!(app.status, "one word at a time");
    }

    /// The status bar adds the selection up, through the evaluator rather than through a
    /// summing loop of this shell's own.
    #[test]
    fn the_status_bar_says_what_the_selection_comes_to() {
        let mut app = app();
        for (row, value) in [(0u32, "10"), (1, "20"), (2, "30")] {
            app.core
                .enter(0, Pos::new(row, 0), value, RecalcMode::No)
                .expect("enters");
        }
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('j'));
        let status = status_line(&mut app, 80, 8);
        assert!(status.contains("A1:A3"), "{status:?}");
        assert!(status.contains("Sum 60"), "{status:?}");
        assert!(status.contains("Count 3"), "{status:?}");
        assert!(status.contains("Avg 20"), "{status:?}");

        // A single cell says only where it is: it has nothing to add up — and, with the room,
        // how this document spells a number.
        press(&mut app, KeyCode::Esc);
        let status = status_line(&mut app, 80, 8);
        assert!(status.ends_with("A3"), "{status:?}");
        assert!(!status.contains("Sum"), "{status:?}");
        assert!(
            !status.contains("1,234.5"),
            "gives way at 80 columns: {status:?}"
        );
        let status = status_line(&mut app, 120, 8);
        assert!(
            status.ends_with("1,234.5  \u{00b7}  :spell all  \u{00b7}  A3"),
            "{status:?}"
        );
    }

    /// A German document adds up in German — the separator is the document's, the four-decimal
    /// cut is still this terminal's — and `:eval` answers the same way.
    #[test]
    fn a_german_document_adds_up_in_german() {
        let mut app = app();
        app.core
            .set_locale(grind_sheet::locale::Locale::parse("de-DE"))
            .expect("sets");
        for (row, value) in [(0u32, "10"), (1, "20"), (2, "0,5")] {
            app.core
                .enter(0, Pos::new(row, 0), value, RecalcMode::No)
                .expect("enters");
        }
        press(&mut app, KeyCode::Char('v'));
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('j'));
        // Wide enough for both halves: at 80 the Visual hint and a four-decimal average do not
        // fit together, in any locale, and the arithmetic is the half that gives way.
        let status = status_line(&mut app, 120, 8);
        assert!(status.contains("Sum 30,5"), "{status:?}");
        assert!(status.contains("Avg 10,1667"), "{status:?}");

        press(&mut app, KeyCode::Esc);
        app.run_command("eval 1/4");
        assert_eq!(app.status, "1/4 \u{2192} 0,25");
    }

    /// Autocomplete while typing a formula, over `grind_sheet::formula::assist` — so an offer
    /// here is a function the evaluator really has.
    #[test]
    fn typing_a_formula_offers_completions_and_tab_takes_one() {
        let mut app = app();
        press(&mut app, KeyCode::Char('i'));
        type_str(&mut app, "=SU");
        assert!(app.assist.is_offering(), "a half-typed name offers");
        let band = screen(&mut app, 60, 10);
        assert!(
            band.iter().any(|line| line.contains("SUM")),
            "the band is drawn: {band:?}"
        );

        let sum = app
            .assist
            .offers
            .iter()
            .position(|offer| offer.name == "SUM")
            .expect("SUM is offered");
        for _ in 0..sum {
            press(&mut app, KeyCode::Down);
        }
        press(&mut app, KeyCode::Tab);
        let Mode::Insert { buf, cursor } = &app.mode else {
            panic!("still editing");
        };
        assert_eq!(buf.iter().collect::<String>(), "=SUM(");
        assert_eq!(*cursor, 5, "the caret is where the first argument goes");

        // Enter is not the list's key: it commits, as it always does.
        type_str(&mut app, "1;2)");
        press(&mut app, KeyCode::Enter);
        assert_eq!(value_at(&app.core, 0, Pos::new(0, 0)).unwrap(), 3.0.into());
    }

    /// Escape with a list up is "not that completion", not "throw the edit away".
    #[test]
    fn escape_dismisses_the_offers_before_it_cancels_the_edit() {
        let mut app = app();
        press(&mut app, KeyCode::Char('i'));
        type_str(&mut app, "=SU");
        press(&mut app, KeyCode::Esc);
        assert_matches!(app.mode, Mode::Insert { .. }, "the edit is still open");
        assert!(!app.assist.is_offering());
        press(&mut app, KeyCode::Esc);
        assert_matches!(app.mode, Mode::Normal, "the second one cancels");
    }

    /// A name defined here is a name every other shell reads, and `:{name}` is a place to go.
    #[test]
    fn a_name_can_be_defined_over_the_selection_and_gone_to() {
        let mut app = filled();
        app.active = Pos::new(1, 1);
        app.run_command("name votes");
        assert_eq!(
            app.core.names(),
            vec![("votes".to_owned(), "[$Sheet1.$B$2]".to_owned())],
            "{}",
            app.status
        );

        app.active = Pos::new(0, 0);
        app.run_command("votes");
        assert_eq!(app.active, Pos::new(1, 1), "{}", app.status);

        app.run_command("name!");
        assert!(app.core.names().is_empty(), "{}", app.status);
    }

    /// `:format-table` over a selection applies the filter, the banding, the totals row and
    /// the name in one command — the same composite `App::format_table` builds for every
    /// shell.
    #[test]
    fn format_table_applies_filter_banding_totals_and_a_name() {
        let mut app = filled();
        app.active = Pos::new(0, 0);
        app.anchor = Some(Pos::new(1, 1));
        app.run_command("format-table --totals");
        assert!(app.core.filter(0).unwrap().is_some(), "{}", app.status);
        assert_eq!(app.core.names().len(), 1, "{}", app.status);
        assert_eq!(
            value_at(&app.core, 0, Pos::new(2, 0)).unwrap(),
            CellValue::Text("Total".to_owned()),
            "the totals row lands right after the selection"
        );
        assert_eq!(
            value_at(&app.core, 0, Pos::new(2, 1)).unwrap(),
            CellValue::Number(1200.0),
            "and sums the one numeric column"
        );
    }

    /// `--totals` takes the aggregate's own name, and a word that is not one of them says so
    /// rather than quietly summing.
    #[test]
    fn format_table_takes_the_aggregate_by_name() {
        let mut app = filled();
        app.active = Pos::new(0, 0);
        app.anchor = Some(Pos::new(1, 1));
        app.run_command("format-table --totals max");
        assert_eq!(
            value_at(&app.core, 0, Pos::new(2, 0)).unwrap(),
            CellValue::Text("Maximum".to_owned()),
            "{}",
            app.status
        );
        assert_eq!(
            app.core.input_text(0, Pos::new(2, 1)).unwrap(),
            "=MAX(B2)",
            "{}",
            app.status
        );

        let mut app = filled();
        app.active = Pos::new(0, 0);
        app.anchor = Some(Pos::new(1, 1));
        app.run_command("format-table --totals median");
        assert!(app.status.contains("expected one of"), "{}", app.status);
        assert!(app.core.filter(0).unwrap().is_none(), "and applies nothing");
    }

    /// The track verbs: a width in cells goes into the document as an ODF length, so a column
    /// sized here is a column every other shell draws the same.
    #[test]
    fn the_width_verb_writes_an_odf_length_the_rest_of_the_suite_reads() {
        let mut app = filled();
        app.run_command("width 20");
        let widths = app.core.col_widths(0).expect("widths");
        assert_eq!(widths.len(), 1);
        assert_eq!(geom::cells(&widths[0].1), Some(20));

        app.run_command("width auto");
        assert!(
            app.core.col_widths(0).expect("widths").is_empty(),
            "{:?}",
            app.core.col_widths(0).expect("widths")
        );

        app.run_command("width nonsense");
        assert!(app.status.starts_with("not a width"), "{}", app.status);
    }

    /// A left or right border is a rule in the column separator; a cell without one keeps a space.
    #[test]
    fn a_side_border_is_drawn_in_the_separator() {
        let mut app = filled();
        let mut style = CellStyle::default();
        style.borders[1] = Some("0.5pt solid #000000".to_owned());
        app.core
            .set_style(0, Pos::new(1, 0), Pos::new(1, 0), Some(style))
            .unwrap();
        app.active = Pos::new(4, 1);
        let rows = screen(&mut app, 60, 12);
        let cdu = rows.iter().find(|row| row.contains("CDU")).expect("row 2");
        let party = rows
            .iter()
            .find(|row| row.contains("Party"))
            .expect("row 1");
        assert_eq!(cdu.matches('\u{2502}').count(), 1, "{rows:#?}");
        assert_eq!(party.matches('\u{2502}').count(), 0, "{rows:#?}");
        assert_eq!(
            cdu.find('\u{2502}'),
            party.find("Votes").map(|at| at - 1),
            "{rows:#?}"
        );
    }

    /// A row height is lines of a default row's height: written so, and drawn so.
    #[test]
    fn a_row_height_is_drawn_as_that_many_lines() {
        let mut app = filled();
        app.run_command("height 3");
        let heights = app.core.row_heights(0).expect("heights");
        assert_eq!(heights.len(), 1);
        assert_eq!(geom::lines(&heights[0].1), 3);
        let rows = screen(&mut app, 60, 12);
        let first = rows
            .iter()
            .position(|row| row.contains("Party"))
            .expect("row 1");
        assert!(
            rows[first + 1].trim().is_empty() && rows[first + 2].trim().is_empty(),
            "{rows:#?}"
        );
        assert!(rows[first + 3].contains("CDU"), "{rows:#?}");
    }

    /// `:eval` evaluates against the document and stores nothing — no cell changes, and there
    /// is nothing to undo afterwards.
    #[test]
    fn eval_says_what_a_formula_would_come_to_and_writes_nothing() {
        let mut app = filled();
        app.run_command("eval =SUM(B2:B2)*2");
        assert!(app.status.contains("2400"), "{}", app.status);
        assert_eq!(app.core.input_text(0, Pos::new(0, 0)).unwrap(), "Party");
        app.run_command("eval B2*2");
        assert!(app.status.contains("2400"), "{}", app.status);

        app.run_command("eval =SUM(");
        assert!(
            !app.status.contains("2400"),
            "a bad formula says so instead"
        );
    }

    /// `:pdf <file>` writes what the spreadsheet prints and says what the export did.
    #[test]
    fn pdf_writes_the_spreadsheet_on_paper() {
        let dir = std::env::temp_dir().join(format!("grind-tui-sheet-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("out.pdf");
        let mut app = filled();
        app.run_command(&format!("pdf {}", file.display()));
        assert!(app.status.starts_with("1 page"), "{}", app.status);
        assert!(std::fs::read(&file).unwrap().starts_with(b"%PDF-"));
        app.run_command("pdf");
        assert!(app.status.starts_with("usage:"), "{}", app.status);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// `:print-range` and `:print-repeat` go by the selection, and the same word undoes either.
    #[test]
    fn what_prints_is_set_from_the_selection() {
        let mut app = filled();
        let print = |app: &App| app.core.printing(0).unwrap().print;
        app.run_command("print-range");
        assert_eq!(print(&app).ranges, [app.rect()]);
        assert!(app.status.starts_with("Only "), "{}", app.status);
        app.run_command("print-repeat");
        assert!(print(&app).repeat_rows.is_some());
        app.run_command("print-range");
        app.run_command("print-repeat");
        assert_eq!(print(&app), grind_sheet::Print::default());
    }

    /// CSV out and back in again, through the command line.
    #[test]
    fn csv_goes_out_and_comes_back_in() {
        let dir = std::env::temp_dir().join(format!("grind-tui-csv-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch directory");
        let file = dir.join("out.csv");
        let path = file.display().to_string();

        let mut app = filled();
        app.run_command(&format!("csv-out {path}"));
        assert!(app.status.starts_with("wrote"), "{}", app.status);
        let written = std::fs::read_to_string(&file).expect("the file");
        assert!(written.contains("Party"), "{written:?}");

        let mut back = App::new(
            Arc::new(CoreApp::new()),
            Arc::new(RedrawFlag::default()),
            None,
        );
        back.active = Pos::new(0, 0);
        back.run_command(&format!("csv-in {path}"));
        assert_eq!(back.core.input_text(0, Pos::new(1, 1)).unwrap(), "1200");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A filter folds rows away, and `j` must never step onto one: five presses would move the
    /// cursor one row and leave it invisible for four, which reads as dropped keystrokes.
    #[test]
    fn every_press_of_j_lands_on_a_row_that_is_actually_drawn() {
        let mut app = filled();
        for row in 2..7u32 {
            app.core
                .enter(0, Pos::new(row, 0), "SPD", RecalcMode::No)
                .expect("enters");
        }
        // A filter keeping only the CDU row, exactly as `examples/sample-sheet.sh` builds one.
        let mut filter =
            grind_sheet::Filter::new("__Anonymous_Sheet_DB__0", Pos::new(0, 0), Pos::new(6, 1));
        filter.contains_header = true;
        filter.keep.entry(0).or_default().insert("CDU".to_owned());
        app.core.set_filter(0, Some(filter)).expect("a filter");

        let mut seen = Vec::new();
        for _ in 0..4 {
            press(&mut app, KeyCode::Char('j'));
            seen.push(app.active.row);
            // Whatever row it landed on has to be one the frame really draws. The header is
            // right-aligned, so the prefix cannot match a different row by accident.
            let drawn = screen(&mut app, 40, 12);
            let header = format!(
                "{:>width$}",
                app.active.row + 1,
                width = usize::from(ROW_HEADER_WIDTH) - 1
            );
            assert!(
                drawn.iter().any(|line| line.starts_with(&header)),
                "row {} is not on screen: {drawn:?}",
                app.active.row + 1
            );
        }
        // One *drawn* row per press: 1, then straight over the folded run to 7.
        assert_eq!(seen, vec![1, 7, 8, 9], "a folded run is one step, not five");

        // And back up again, over the same run.
        for _ in 0..3 {
            press(&mut app, KeyCode::Char('k'));
        }
        assert_eq!(app.active.row, 1);
        press(&mut app, KeyCode::Char('k'));
        assert_eq!(app.active.row, 0);
    }

    /// The other axis, which `:hide` made reachable: a folded column is stepped over too.
    #[test]
    fn a_hidden_column_is_stepped_over_rather_than_landed_on() {
        let mut app = filled();
        app.core
            .set_col_hidden(0, 1..4, true)
            .expect("three columns away");
        app.active = Pos::new(0, 0);
        press(&mut app, KeyCode::Char('l'));
        assert_eq!(app.active.col, 4, "over B, C and D in one step");
        press(&mut app, KeyCode::Char('h'));
        assert_eq!(app.active.col, 0);
    }

    /// `App::hidden_rows` is the filter's answer alone; a row hidden by hand must fold away too.
    #[test]
    fn a_row_hidden_by_hand_folds_away_like_a_filtered_one() {
        let mut app = filled();
        press(&mut app, KeyCode::Char('j')); // onto row 2
        app.run_command("hide rows");
        let drawn = screen(&mut app, 40, 10);
        assert!(
            !drawn.iter().any(|line| line.contains("CDU")),
            "row 2 is hidden and must not be drawn: {drawn:?}"
        );
        assert_eq!(app.active.row, 2, "the cursor stepped off it");

        app.run_command("A2");
        app.run_command("show rows");
        assert!(screen(&mut app, 40, 10).iter().any(|l| l.contains("CDU")));
    }

    /// A sheet can be added, renamed and deleted without leaving the shell — the three verbs
    /// the tab bar in a window has.
    #[test]
    fn the_command_line_manages_sheets() {
        let mut app = app();
        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "sheet-new");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.core.sheet_count(), 2);
        assert_eq!(app.sheet, 1);

        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "sheet-rename Data");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.core.sheet_name(1).unwrap(), "Data");

        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "sheet-move 1");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.core.sheet_name(0).unwrap(), "Data");
        assert_eq!(app.sheet, 0, "the cursor goes with it");

        press(&mut app, KeyCode::Char(':'));
        type_str(&mut app, "sheet-delete");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.core.sheet_count(), 1);
        assert_eq!(app.sheet, 0);
    }

    /// One cell's value, read as everything outside the core reads cells: a 1×1 viewport.
    fn value_at(
        app: &grind_sheet::App,
        sheet: usize,
        pos: grind_sheet::Pos,
    ) -> grind_sheet::Result<grind_sheet::CellValue> {
        let view = app.get_viewport(sheet, pos.row..pos.row + 1, pos.col..pos.col + 1)?;
        Ok(view.get(pos.row, pos.col).cloned().unwrap_or_default())
    }
}
