// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `grind-tui` — a vi-style terminal shell over the suite. **One binary, both document types**:
//! which half runs is decided by [`grind_core::kind()`] reading the bytes, never the name —
//! [`sheet`] for a spreadsheet, [`text`] for a text document, and for an empty invocation
//! whichever `--sheet` or `--text` asks for, else the welcome pane.
//!
//! The terminal is global state this process borrows: raw mode and the alternate screen must be
//! handed back on every exit path, panic included, or the user is left with a shell that no longer
//! echoes ([`restore_terminal`] and the panic hook).

mod app;
mod chrome;
mod code;
mod dict;
mod help;
mod ink;
mod opening;
mod paper;
mod pick;
mod problems;
mod recalculating;
mod recent;
mod recovery;
mod sheet;
mod tape;
mod text;
mod welcome;

use std::collections::VecDeque;
use std::io::{self, Stdout};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::cursor::SetCursorStyle;
use ratatui::crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};

use app::RedrawFlag;
use grind_core::{DocumentKind, said, tr};
use grind_open::RECOVERY_WORKER;
use opening::Opening;
use recalculating::{Recalculated, Recalculating};

type Tui = Terminal<CrosstermBackend<Stdout>>;

/// What `--help` prints: the invocation, then the same two help texts `:help` shows.
fn usage() -> String {
    [
        "usage: grind-tui [--sheet|--text|--tape] [file]\n",
        tr!(
            "The document type is read out of the file, not guessed from its name. With no file,\nthe welcome screen offers the choice; --sheet or --text skips it and starts that kind empty,\nand --tape starts the scratch calculator.\n"
        ),
        said(crate::help::COMMON),
        said(crate::sheet::HELP),
        said(crate::text::HELP),
        said(crate::tape::HELP),
    ]
    .join("\n")
}

/// musl's own allocator made the static Linux build 1.6–1.8x slower at import and recalc.
#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> ExitCode {
    grind_open::speak(grind_core::Settings::here().value("language"));
    let mut kind: Option<DocumentKind> = None;
    let mut path: Option<PathBuf> = None;
    let mut tape = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{}", usage());
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" => {
                println!(
                    "grind-tui {}",
                    grind_core::build_info::describe_version(env!("CARGO_PKG_VERSION"))
                );
                return ExitCode::SUCCESS;
            }
            "--sheet" => {
                kind = Some(DocumentKind::Spreadsheet);
            }
            "--tape" => tape = true,
            "--text" => {
                kind = Some(DocumentKind::Text);
            }
            other if other.starts_with('-') => {
                eprintln!(
                    "{}",
                    tr!("grind-tui: unknown option {option}", option = other)
                );
                return ExitCode::FAILURE;
            }
            other => path = Some(PathBuf::from(other)),
        }
    }

    let result = if tape {
        session(tape_pane())
    } else if let Some(path) = path {
        // The file decides for itself: `--sheet` and `--text` only answer the empty case, and one
        // that disagrees with the file is an error.
        session_on(Opening::start(path, kind))
    } else {
        // Nothing named at all is the welcome screen, not a guess.
        session(kind.map_or_else(welcome_pane, new_pane))
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("grind-tui: {error}");
            ExitCode::FAILURE
        }
    }
}

/// A session that starts with a file. The terminal is taken only once the file is there or is
/// taking its time, so one that will not open is, as a rule, an error on a normal screen.
fn session_on(opening: Opening) -> io::Result<()> {
    let soon = opening.wait(opening::SOON);
    let failed = |why: String| io::Error::other(why);
    if let Some(done) = soon {
        return session(done.map_err(failed)?);
    }
    let mut terminal = setup_terminal()?;
    let waited = wait(&mut terminal, None, &opening);
    let result = match waited {
        Ok(Some(Ok(first))) => panes(&mut terminal, first),
        Ok(Some(Err(why))) => Err(failed(why)),
        Ok(None) => Ok(()),
        Err(error) => Err(error),
    };
    restore_terminal();
    result
}

fn session(first: Pane) -> io::Result<()> {
    let mut terminal = setup_terminal()?;
    let result = panes(&mut terminal, first);
    restore_terminal();
    result
}

/// The panes that come and go in the terminal: `:new`, `:open` and the like (`app::Switch`)
/// replace one by the next, and one that cannot be made leaves the pane as it was, saying why.
fn panes(terminal: &mut Tui, mut pane: Pane) -> io::Result<()> {
    // An error on the way leaves the recovery copy where it is; every other way out has asked.
    while let Some(switch) = event_loop(terminal, &mut pane)? {
        let next = match switch {
            app::Switch::New(kind) => Ok(new_pane(kind)),
            app::Switch::Open(path) => over(terminal, &mut pane, &Opening::start(path, None))?,
            app::Switch::Recover(left) => over(terminal, &mut pane, &Opening::recover(left))?,
            app::Switch::Welcome => Ok(welcome_pane()),
            app::Switch::Tape => Ok(tape_pane()),
            app::Switch::Guide => guide_pane(),
            app::Switch::Starter(at) => starter_pane(at),
        };
        match next {
            Ok(next) => {
                pane.let_go();
                pane = next;
            }
            Err(why) => pane.shell().say(why),
        }
    }
    pane.let_go();
    Ok(())
}

/// The pane `opening` comes to, waited for over the one still open.
fn over(
    terminal: &mut Tui,
    pane: &mut Pane,
    opening: &Opening,
) -> io::Result<Result<Pane, String>> {
    if let Some(done) = opening.wait(opening::SOON) {
        return Ok(done);
    }
    let waited = wait(terminal, Some(pane.shell()), opening)?;
    Ok(waited.unwrap_or_else(|| Err(opening.given_up())))
}

/// Wait for `opening` over the pane that is still open, if one is. `None` when it was given up.
fn wait(
    terminal: &mut Tui,
    mut behind: Option<&mut dyn Shell>,
    opening: &Opening,
) -> io::Result<Option<Result<Pane, String>>> {
    /// How long a key waits to be read, and a finished open to be shown.
    const TICK: Duration = Duration::from_millis(50);
    let mut stale = true;
    loop {
        if std::mem::take(&mut stale) {
            terminal.draw(|frame| {
                if let Some(pane) = &mut behind {
                    pane.draw(frame);
                }
                opening.draw(frame);
            })?;
        }
        if let Some(done) = opening.wait(TICK) {
            return Ok(Some(done));
        }
        while event::poll(Duration::ZERO)? {
            match event::read()? {
                Event::Key(key) if Opening::stops(&key) => return Ok(None),
                Event::Resize(_, _) => stale = true,
                _ => {}
            }
        }
    }
}

/// A pane, built and loaded but not yet running.
enum Pane {
    Sheet(Box<sheet::app::App>),
    Text(Box<text::app::App>),
    Welcome(Box<welcome::Welcome>),
    Tape(Box<tape::TapePane>),
}

impl Pane {
    fn shell(&mut self) -> &mut dyn Shell {
        match self {
            Pane::Sheet(pane) => &mut **pane,
            Pane::Text(pane) => &mut **pane,
            Pane::Welcome(pane) => &mut **pane,
            Pane::Tape(pane) => &mut **pane,
        }
    }

    fn keep(&mut self) {
        match self {
            Pane::Sheet(pane) => pane.keep(),
            Pane::Text(pane) => pane.keep(),
            Pane::Welcome(_) | Pane::Tape(_) => {}
        }
    }

    fn let_go(&mut self) {
        match self {
            Pane::Sheet(pane) => pane.let_go(),
            Pane::Text(pane) => pane.let_go(),
            Pane::Welcome(_) | Pane::Tape(_) => {}
        }
    }
}

fn tape_pane() -> Pane {
    let redraw = Arc::new(RedrawFlag::default());
    redraw.raise();
    Pane::Tape(Box::new(tape::TapePane::new(redraw)))
}

fn welcome_pane() -> Pane {
    let redraw = Arc::new(RedrawFlag::default());
    redraw.raise();
    Pane::Welcome(Box::new(welcome::Welcome::new(redraw)))
}

/// The user guide in a text pane, every edit refused by the core.
fn guide_pane() -> Result<Pane, String> {
    let redraw = Arc::new(RedrawFlag::default());
    redraw.raise();
    let core = Arc::new(grind_text::App::new());
    core.open_read_only(grind_open::USER_GUIDE_NAME, grind_open::USER_GUIDE)
        .map_err(|error| error.to_string())?;
    let pane = text::app::App::new(core, redraw, None)
        .spelling()
        .grammar()
        .paged();
    Ok(Pane::Text(Box::new(pane)))
}

/// An empty document.
fn new_pane(kind: DocumentKind) -> Pane {
    if kind == DocumentKind::Text {
        text_pane(grind_text::App::new())
    } else {
        Pane::Sheet(Box::new(sheet_pane(grind_sheet::App::new(), None, None)))
    }
}

/// A new document from `grind_open::STARTERS[at]`, with no path for `:w` to write over.
fn starter_pane(at: usize) -> Result<Pane, String> {
    let starter = grind_open::STARTERS.get(at).ok_or("no such starter")?;
    let bytes = starter.document(None)?;
    if starter.kind == DocumentKind::Text {
        let core = grind_text::App::new();
        core.open_bytes(starter.name, &bytes)
            .map_err(|error| error.to_string())?;
        Ok(text_pane(core))
    } else {
        let core = grind_sheet::App::new();
        core.open_bytes(starter.name, &bytes)
            .map_err(|error| error.to_string())?;
        Ok(Pane::Sheet(Box::new(sheet_pane(core, None, None))))
    }
}

/// A text document no file holds yet.
fn text_pane(core: grind_text::App) -> Pane {
    let redraw = Arc::new(RedrawFlag::default());
    redraw.raise();
    let pane = text::app::App::new(Arc::new(core), redraw, None)
        .spelling()
        .grammar()
        .recalling()
        .paged()
        .warned();
    Pane::Text(Box::new(pane))
}

fn sheet_pane(
    core: grind_sheet::App,
    path: Option<PathBuf>,
    imported: Option<grind_open::Imported>,
) -> sheet::app::App {
    let redraw = Arc::new(RedrawFlag::default());
    redraw.raise(); // paint the first frame before waiting for input
    sheet::app::App::new(Arc::new(core), redraw, path)
        .imported(imported)
        .spelling()
        .recalling()
        .fitted()
        .deferring()
        .warned()
}

/// What the event loop needs of a shell — the loop's shape, not an abstraction over documents.
trait Shell {
    fn draw(&mut self, frame: &mut ratatui::Frame<'_>);
    fn on_key(&mut self, key: ratatui::crossterm::event::KeyEvent);
    /// A paste, whole — bracketed paste is on, so it does not arrive as keys.
    fn on_paste(&mut self, text: &str);
    fn should_quit(&self) -> bool;
    /// Say `message` where the pane has its status.
    fn say(&mut self, message: String);
    /// A request to be replaced by another pane, taken once.
    fn take_switch(&mut self) -> Option<app::Switch>;
    /// The redraw flag the loop waits on.
    fn redraw(&self) -> Arc<RedrawFlag>;
}

macro_rules! shell {
    ($t:ty) => {
        impl Shell for $t {
            fn draw(&mut self, frame: &mut ratatui::Frame<'_>) {
                <$t>::draw(self, frame);
            }
            fn on_key(&mut self, key: ratatui::crossterm::event::KeyEvent) {
                <$t>::on_key(self, key);
            }
            fn on_paste(&mut self, text: &str) {
                <$t>::on_paste(self, text);
            }
            fn should_quit(&self) -> bool {
                <$t>::should_quit(self)
            }
            fn say(&mut self, message: String) {
                <$t>::say(self, message);
            }
            fn take_switch(&mut self) -> Option<app::Switch> {
                <$t>::take_switch(self)
            }
            fn redraw(&self) -> Arc<RedrawFlag> {
                <$t>::redraw_flag(self)
            }
        }
    };
}

shell!(sheet::app::App);
shell!(text::app::App);
shell!(welcome::Welcome);
shell!(tape::TapePane);

fn event_loop(terminal: &mut Tui, pane: &mut Pane) -> io::Result<Option<app::Switch>> {
    let redraw = pane.shell().redraw();
    // Pressed while a recalculation ran, and still to be done.
    let mut waiting = VecDeque::new();
    // The terminal is shared by successive panes, and the last one's picture is still on it.
    terminal.clear()?;
    while !pane.shell().should_quit() {
        pane.keep();
        let shell = pane.shell();
        if redraw.take() {
            terminal.draw(|frame| shell.draw(frame))?;
        }
        // Block until something happens; a TUI has no reason to spin.
        let event = match waiting.pop_front() {
            Some(event) => event,
            None => event::read()?,
        };
        match event {
            Event::Key(key) => shell.on_key(key),
            Event::Paste(text) => shell.on_paste(&text),
            Event::Resize(_, _) => redraw.raise(),
            _ => {}
        }
        if let Pane::Sheet(sheet) = pane {
            while let Some(work) = sheet.take_recalculation() {
                let done = recalculate(terminal, sheet, &work, &mut waiting)?;
                sheet.recalculated(done);
            }
        }
        if let Some(switch) = pane.shell().take_switch() {
            return Ok(Some(switch));
        }
    }
    Ok(None)
}

/// Wait for `work` over the spreadsheet it is for, which is drawn with how far it has got once it
/// takes a while. What is typed meanwhile goes on `waiting`.
fn recalculate(
    terminal: &mut Tui,
    sheet: &mut sheet::app::App,
    work: &Recalculating,
    waiting: &mut VecDeque<Event>,
) -> io::Result<Recalculated> {
    const TICK: Duration = Duration::from_millis(100);
    if let Some(done) = work.wait(opening::SOON) {
        return Ok(done);
    }
    loop {
        terminal.draw(|frame| {
            sheet.draw(frame);
            chrome::waiting(frame, format!(" {}", work.progress()));
        })?;
        if let Some(done) = work.wait(TICK) {
            return Ok(done);
        }
        while event::poll(Duration::ZERO)? {
            waiting.push_back(event::read()?);
        }
    }
}

fn setup_terminal() -> io::Result<Tui> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    // The alternate screen keeps the user's scrollback. The cursor is a **bar**: it is shown only
    // where text is typed (the formula line, the `:` line), and an insertion point is a bar
    // between characters.
    execute!(
        stdout,
        EnterAlternateScreen,
        SetCursorStyle::BlinkingBar,
        EnableBracketedPaste
    )?;

    // From here on a panic would leave the terminal unusable, so teardown runs first — but for the
    // worker's, which end an open or a recovery copy and not the session.
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let here = std::thread::current();
        if !matches!(
            here.name(),
            Some(opening::WORKER | recalculating::WORKER | RECOVERY_WORKER)
        ) {
            restore_terminal();
            previous_hook(info);
        }
    }));

    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;
    terminal.clear()?;
    Ok(terminal)
}

/// Undo [`setup_terminal`]. Errors are swallowed on purpose: this runs while unwinding or on
/// the way out, and there is nothing useful left to do about them.
fn restore_terminal() {
    let _ = disable_raw_mode();
    let _ = execute!(
        io::stdout(),
        DisableBracketedPaste,
        SetCursorStyle::DefaultUserShape,
        LeaveAlternateScreen
    );
}
