// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The pane with no document in it — what `grind-tui` shows when given nothing to open and no kind
//! to start. Its choices are each a key: `s` a new spreadsheet, `t` a new text document, `o` a path
//! to open, `c` the scratch calculator, a letter of each starter's title for one from it; then the
//! work an earlier session left unsaved and the recent documents, `1` to `9` between them. The arrows and Enter work too, and the open prompt is the only
//! text it takes. It owns no document, so it hands back an
//! [`crate::app::Switch`].

use grind_core::tr;
use std::path::PathBuf;
use std::sync::Arc;

use grind_core::DocumentKind;
use grind_open::Left;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::{RedrawFlag, Switch};
use crate::chrome;

/// What a card does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Card {
    New(DocumentKind),
    Open,
    Tape,
    /// `grind_open::STARTERS[n]`.
    Starter(usize),
}

/// The cards, in the order they are drawn: the starters last, under a heading of their own.
fn cards() -> Vec<(Card, &'static str, char, &'static str)> {
    let mut cards = vec![
        (
            Card::New(DocumentKind::Spreadsheet),
            tr!("New Spreadsheet"),
            's',
            tr!("an empty workbook"),
        ),
        (
            Card::New(DocumentKind::Text),
            tr!("New Text Document"),
            't',
            tr!("an empty page"),
        ),
        (
            Card::Open,
            tr!("Open a Document…"),
            'o',
            tr!("a path: .ods .fods .odt .fodt .grind .xlsx .csv .md"),
        ),
        (
            Card::Tape,
            tr!("Scratch Calculator"),
            'c',
            tr!("lines that become a spreadsheet"),
        ),
    ];
    for (at, starter) in grind_open::STARTERS.iter().enumerate() {
        let taken = |c: char| "qjkx".contains(c) || cards.iter().any(|card| card.2 == c);
        let key = starter
            .title
            .chars()
            .map(|c| c.to_ascii_lowercase())
            .find(|c| c.is_ascii_lowercase() && !taken(*c))
            .unwrap_or(' ');
        cards.push((Card::Starter(at), starter.title, key, starter.detail));
    }
    cards
}

/// How many documents are listed, each on a digit key, and how many of them may be unsaved work.
const LISTED_MAX: usize = 9;
const LEFT_MAX: usize = 4;

pub struct Welcome {
    cards: Vec<(Card, &'static str, char, &'static str)>,
    redraw: Arc<RedrawFlag>,
    /// A card, or past the cards what [`Welcome::left`] and then [`Welcome::recent`] list.
    selected: usize,
    /// Work an earlier session left unsaved, newest first, and whether discarding the selected
    /// one is being asked about.
    left: Vec<Left>,
    discarding: bool,
    recent: Vec<PathBuf>,
    /// `Some` while the open prompt is up: the path typed so far.
    typing: Option<String>,
    message: String,
    switch: Option<Switch>,
    quit: bool,
}

impl Welcome {
    pub fn new(redraw: Arc<RedrawFlag>) -> Self {
        Self::listing(
            redraw,
            crate::recovery::left_behind(),
            crate::recent::list(),
        )
    }

    fn listing(redraw: Arc<RedrawFlag>, mut left: Vec<Left>, mut recent: Vec<PathBuf>) -> Self {
        left.truncate(LEFT_MAX);
        recent.truncate(LISTED_MAX - left.len());
        let cards = cards();
        Self {
            // Work that is nowhere else is what somebody is here for.
            selected: if left.is_empty() { 0 } else { cards.len() },
            cards,
            redraw,
            left,
            discarding: false,
            recent,
            typing: None,
            message: String::new(),
            switch: None,
            quit: false,
        }
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    /// Say `message` on the status line.
    pub fn say(&mut self, message: String) {
        self.message = message;
        self.redraw.raise();
    }

    pub fn take_switch(&mut self) -> Option<Switch> {
        self.switch.take()
    }

    pub fn redraw_flag(&self) -> Arc<RedrawFlag> {
        self.redraw.clone()
    }

    /// Nothing here takes text.
    #[expect(
        clippy::unused_self,
        reason = "every screen answers the same events (`Screen` in main.rs)"
    )]
    pub fn on_paste(&mut self, _text: &str) {}

    pub fn on_key(&mut self, key: KeyEvent) {
        self.redraw.raise();
        if self.typing.is_some() {
            return self.on_path_key(key);
        }
        if std::mem::take(&mut self.discarding) {
            self.message.clear();
            if key.code == KeyCode::Char('y') {
                self.discard();
            }
            return;
        }
        match key.code {
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => self.quit = true,
            KeyCode::Char(letter) if self.cards.iter().any(|card| card.2 == letter) => {
                self.choose(
                    self.cards
                        .iter()
                        .position(|card| card.2 == letter)
                        .unwrap_or(0),
                );
            }
            KeyCode::Char(digit @ '1'..='9') => {
                let n = digit as usize - '1' as usize;
                if n < self.left.len() + self.recent.len() {
                    self.choose(self.cards.len() + n);
                }
            }
            KeyCode::Char('x') | KeyCode::Delete => {
                if let Some(left) = self.left_at(self.selected) {
                    let name = left.name();
                    self.message = tr!(
                        "Discard {name}? It is kept nowhere else. y discards",
                        name = name
                    );
                    self.discarding = true;
                }
            }
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => {
                self.selected = (self.selected + 1) % self.targets();
            }
            KeyCode::Up | KeyCode::Char('k') | KeyCode::BackTab => {
                self.selected = (self.selected + self.targets() - 1) % self.targets();
            }
            KeyCode::Enter => self.choose(self.selected),
            _ => {}
        }
    }

    fn targets(&self) -> usize {
        self.cards.len() + self.left.len() + self.recent.len()
    }

    /// The unsaved work `target` names, if it names any.
    fn left_at(&self, target: usize) -> Option<&Left> {
        self.left.get(target.checked_sub(self.cards.len())?)
    }

    fn discard(&mut self) {
        if let Some(left) = self.left_at(self.selected) {
            left.discard();
            self.left.remove(self.selected - self.cards.len());
            self.selected = self.selected.min(self.targets() - 1);
        }
    }

    fn choose(&mut self, target: usize) {
        self.selected = target;
        self.message.clear();
        match self.cards.get(target).map(|card| card.0) {
            Some(Card::New(kind)) => self.switch = Some(Switch::New(kind)),
            Some(Card::Starter(at)) => self.switch = Some(Switch::Starter(at)),
            Some(Card::Open) => self.typing = Some(String::new()),
            Some(Card::Tape) => self.switch = Some(Switch::Tape),
            None => {
                if let Some(left) = self.left_at(target) {
                    self.switch = Some(Switch::Recover(left.clone()));
                    return;
                }
                let at = target - self.cards.len() - self.left.len();
                if let Some(path) = self.recent.get(at).cloned() {
                    self.open(path);
                }
            }
        }
    }

    fn open(&mut self, path: PathBuf) {
        self.switch = Some(Switch::Open(path));
    }

    fn on_path_key(&mut self, key: KeyEvent) {
        let Some(typed) = self.typing.as_mut() else {
            return;
        };
        match key.code {
            KeyCode::Esc => self.typing = None,
            KeyCode::Backspace => {
                typed.pop();
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => typed.push(c),
            KeyCode::Enter => {
                let path = PathBuf::from(typed.trim());
                if typed.trim().is_empty() {
                    self.typing = None;
                    return;
                }
                self.open(path);
            }
            _ => {}
        }
    }

    pub fn draw(&mut self, frame: &mut Frame<'_>) {
        let area = frame.area();
        let rows = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .split(area);
        frame.render_widget(
            Paragraph::new(Line::from(vec![chrome::badge("grind")])).style(chrome::title_style()),
            rows[0],
        );

        let mut lines = vec![
            Line::styled(
                tr!("What would you like to do?"),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Line::raw(""),
        ];
        for (i, (card, name, key, hint)) in self.cards.iter().enumerate() {
            if *card == Card::Starter(0) {
                lines.push(Line::raw(""));
                lines.push(Line::styled(
                    tr!("Start from"),
                    Style::default().add_modifier(Modifier::BOLD),
                ));
            }
            let name = format!("[{key}] {} ", grind_core::said(name));
            lines.push(entry(
                i == self.selected,
                &name,
                grind_core::said(hint).to_owned(),
            ));
        }
        if !self.left.is_empty() {
            let now = std::time::SystemTime::now();
            let mut work = vec![Line::styled(
                tr!("Unsaved work, from a session that ended without saving it"),
                Style::default().add_modifier(Modifier::BOLD),
            )];
            for (i, left) in self.left.iter().enumerate() {
                let name = format!("[{}] {} ", i + 1, left.name());
                let on = self.cards.len() + i == self.selected;
                let kind = grind_core::said(left.kind.label());
                work.push(entry(on, &name, format!("{kind}, {}", left.ago(now))));
            }
            work.push(Line::raw(""));
            // Above the cards, where a short terminal still shows it.
            lines.splice(..0, work);
        }
        if !self.recent.is_empty() {
            lines.push(Line::raw(""));
            lines.push(Line::styled(
                tr!("Recent"),
                Style::default().add_modifier(Modifier::BOLD),
            ));
        }
        for (i, path) in self.recent.iter().enumerate() {
            let at = self.left.len() + i;
            let name = path.file_name().unwrap_or(path.as_os_str());
            let name = format!("[{}] {} ", at + 1, name.to_string_lossy());
            let dir = path.parent().map(|dir| dir.display().to_string());
            let on = self.cards.len() + at == self.selected;
            lines.push(entry(on, &name, dir.unwrap_or_default()));
        }
        lines.push(Line::raw(""));
        match &self.typing {
            Some(typed) => lines.push(Line::raw(tr!("Open: {typed}▏", typed = typed))),
            None => lines.push(Line::raw(self.message.clone())),
        }
        let height = u16::try_from(lines.len()).unwrap_or(u16::MAX);
        let body = center(rows[1], 72, height);
        frame.render_widget(Paragraph::new(lines), body);

        let hint = match self.typing {
            Some(_) => tr!(" Enter opens · Esc goes back"),
            None if self.left_at(self.selected).is_some() => {
                tr!(" Enter recovers it · x discards it · ↑ ↓ choose something else · q quits")
            }
            None if !self.recent.is_empty() => {
                tr!(" s sheet · t text · o open · 1–9 recent · Enter chooses · q quits")
            }
            None => tr!(" s sheet · t text · o open · Enter chooses · q quits"),
        };
        frame.render_widget(
            Paragraph::new(Span::styled(hint, chrome::status_style()))
                .alignment(Alignment::Left)
                .style(chrome::status_style()),
            rows[2],
        );
    }
}

/// A line somebody can choose: its key and name, and a word about it.
fn entry(on: bool, name: &str, about: String) -> Line<'static> {
    let (marker, style) = if on {
        ("▸", Style::default().add_modifier(Modifier::REVERSED))
    } else {
        (" ", Style::default())
    };
    let quiet = Style::default().fg(ratatui::style::Color::DarkGray);
    Line::from(vec![
        Span::styled(format!(" {marker} {name}"), style),
        Span::raw("  "),
        Span::styled(about, quiet),
    ])
}

fn center(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn press(w: &mut Welcome, code: KeyCode) {
        w.on_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn welcome() -> Welcome {
        Welcome::new(Arc::new(RedrawFlag::default()))
    }

    #[test]
    fn s_and_t_start_an_empty_document_of_that_kind() {
        let mut w = welcome();
        press(&mut w, KeyCode::Char('s'));
        assert_eq!(
            w.take_switch(),
            Some(Switch::New(DocumentKind::Spreadsheet))
        );
        press(&mut w, KeyCode::Char('t'));
        assert_eq!(w.take_switch(), Some(Switch::New(DocumentKind::Text)));
    }

    /// Every starter has a card on a letter of its own title, and no two cards share a key.
    #[test]
    fn each_starter_starts_on_a_letter_of_its_title() {
        let mut w = welcome();
        let keys: Vec<char> = w.cards.iter().map(|card| card.2).collect();
        for (n, key) in keys.iter().enumerate() {
            assert!(!keys[..n].contains(key), "{key} is on two cards");
        }
        for (at, starter) in grind_open::STARTERS.iter().enumerate() {
            let (_, _, key, _) = w.cards[w.cards.len() - grind_open::STARTERS.len() + at];
            assert!(starter.title.to_lowercase().contains(key), "{key}");
            press(&mut w, KeyCode::Char(key));
            assert_eq!(w.take_switch(), Some(Switch::Starter(at)));
        }
    }

    #[test]
    fn the_arrows_and_enter_choose_as_the_letters_do() {
        let mut w = welcome();
        press(&mut w, KeyCode::Down);
        press(&mut w, KeyCode::Enter);
        assert_eq!(w.take_switch(), Some(Switch::New(DocumentKind::Text)));
    }

    #[test]
    fn open_takes_a_path_and_says_why_one_will_not_open() {
        let mut w = welcome();
        press(&mut w, KeyCode::Char('o'));
        for c in "/no/such/file.fods".chars() {
            press(&mut w, KeyCode::Char(c));
        }
        press(&mut w, KeyCode::Enter);
        let path = PathBuf::from("/no/such/file.fods");
        assert_eq!(w.take_switch(), Some(Switch::Open(path)));
        w.say("/no/such/file.fods: not there".to_owned());
        assert!(w.message.contains("not there"), "{}", w.message);
        assert!(w.typing.is_some(), "the path is still there to correct");
        press(&mut w, KeyCode::Esc);
        assert!(w.typing.is_none());
    }

    /// Unsaved work comes first: chosen already, on the first digits, and gone only when asked twice.
    #[test]
    fn work_left_behind_is_offered_before_anything_else() {
        let folder = std::env::temp_dir().join("grind-tui-welcome-left");
        let _ = std::fs::remove_dir_all(&folder);
        let core = Arc::new(grind_sheet::App::new());
        let copier = grind_open::copy_sheet(core);
        let keeper = grind_open::Keeper::new(folder.clone(), copier);
        keeper.belongs("Plan.fods", None);
        keeper.edited();
        drop(keeper);
        let left = grind_open::left_behind(&folder);
        assert_eq!(left.len(), 1);

        let recent = vec![PathBuf::from("/r.fods")];
        let mut w = Welcome::listing(Arc::new(RedrawFlag::default()), left.clone(), recent);
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| w.draw(frame)).unwrap();
        let shown = format!("{}", terminal.backend());
        assert!(
            shown.contains("[1] Plan.fods   spreadsheet, just now"),
            "{shown}"
        );
        assert!(shown.contains("[2] r.fods"), "{shown}");

        let recover = Some(Switch::Recover(left[0].clone()));
        press(&mut w, KeyCode::Enter);
        assert_eq!(w.take_switch(), recover);
        press(&mut w, KeyCode::Char('1'));
        assert_eq!(w.take_switch(), recover);
        press(&mut w, KeyCode::Char('2'));
        assert_eq!(w.take_switch(), Some(Switch::Open("/r.fods".into())));

        press(&mut w, KeyCode::Up);
        press(&mut w, KeyCode::Char('x'));
        press(&mut w, KeyCode::Char('n'));
        assert_eq!(grind_open::left_behind(&folder).len(), 1);
        press(&mut w, KeyCode::Char('x'));
        press(&mut w, KeyCode::Char('y'));
        assert_eq!(grind_open::left_behind(&folder), []);
        press(&mut w, KeyCode::Char('1'));
        assert_eq!(w.take_switch(), Some(Switch::Open("/r.fods".into())));
    }

    #[test]
    fn a_recent_document_opens_on_its_digit_and_by_the_arrows() {
        let dir = std::env::temp_dir().join("grind-tui-welcome-recent");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("r.fods");
        std::fs::write(
            &path,
            grind_sheet::App::new()
                .save_bytes(grind_core::Form::Flat)
                .unwrap(),
        )
        .unwrap();
        let mut w = Welcome::listing(
            Arc::new(RedrawFlag::default()),
            Vec::new(),
            vec![path.clone()],
        );
        let opened = Some(Switch::Open(path));
        press(&mut w, KeyCode::Char('2'));
        assert_eq!(w.take_switch(), None, "there is no second one");
        press(&mut w, KeyCode::Char('1'));
        assert_eq!(w.take_switch(), opened);
        w.selected = 0;
        press(&mut w, KeyCode::Up);
        press(&mut w, KeyCode::Enter);
        assert_eq!(
            w.take_switch(),
            opened,
            "Up from the first card wraps to it"
        );
    }

    #[test]
    fn it_draws_every_choice() {
        let mut w = welcome();
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| w.draw(frame)).unwrap();
        let text: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect();
        for (_, card, _, _) in &w.cards {
            assert!(text.contains(card), "{card} is on screen");
        }
    }
}
