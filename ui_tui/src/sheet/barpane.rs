// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! **`:data-bar`** — the data bars of the selected cells, chosen in a pane beside them: the colours
//! as bars, and a row for everything else. Every choice is made in the document at once, so the
//! cells are the preview; which cells they are is [`BarChoice`]'s to say. `e` puts them on the
//! command line, for what has to be typed: a number, or another colour.

use grind_core::{said, tr};
use grind_sheet::{App, BarAxis, BarChoice, BarEnd, BarSide, DataBar, Result};
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

const WIDTH: u16 = 46;
/// Where a row's choice stands, after its name.
const CHOICE: usize = 22;
/// How long a colour's bar is.
const SAMPLE: usize = 18;

/// What a row chooses.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Color(usize),
    Gradient,
    Number,
    Together,
    Axis,
    End(usize),
}

const SIDES: [BarSide; 2] = [BarSide::Shortest, BarSide::Longest];

/// The pane, while it is open.
#[derive(Clone, Debug)]
pub struct Bars {
    choice: BarChoice,
    selected: usize,
}

/// `at` moved one place, round the ends of `count`.
fn step(at: usize, count: usize, back: bool) -> usize {
    (at + if back { count - 1 } else { 1 }) % count
}

impl Bars {
    /// Open on `choice`, at the colour its bars have.
    pub fn new(choice: BarChoice) -> Self {
        let mut colors = DataBar::COLORS.iter();
        let own = colors.position(|(_, color, _)| choice.there && *color == choice.look.color);
        Bars {
            choice,
            selected: own.unwrap_or(0),
        }
    }

    /// How the bars look, as `:data-bar <line>` takes it.
    pub fn words(&self) -> String {
        self.choice.line()
    }

    fn rows(&self) -> Vec<Row> {
        let mut rows: Vec<Row> = (0..DataBar::COLORS.len()).map(Row::Color).collect();
        rows.extend([Row::Gradient, Row::Number]);
        if self.choice.columns > 1 {
            rows.push(Row::Together);
        }
        rows.extend([Row::Axis, Row::End(0), Row::End(1)]);
        rows
    }

    /// A key while the pane is up. `false` closes it.
    pub fn on_key(&mut self, app: &App, code: KeyCode) -> Result<bool> {
        let last = self.rows().len() - 1;
        match code {
            KeyCode::Char('j') | KeyCode::Down => self.selected = (self.selected + 1).min(last),
            KeyCode::Char('k') | KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Char('g') | KeyCode::Home => self.selected = 0,
            KeyCode::Char('G') | KeyCode::End => self.selected = last,
            KeyCode::Enter | KeyCode::Char(' ' | 'l') | KeyCode::Right => {
                self.choose(app, false)?;
            }
            KeyCode::Char('h') | KeyCode::Left => {
                self.choose(app, true)?;
            }
            KeyCode::Char('x' | 'd') | KeyCode::Delete => {
                self.choice.remove(app)?;
                return Ok(false);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Make the selected row's choice, or go to the next one it has.
    fn choose(&mut self, app: &App, back: bool) -> Result<()> {
        let (choice, look) = (&self.choice, &self.choice.look);
        match self.rows()[self.selected] {
            Row::Color(at) => choice.change(app, |bar| bar.set_color(DataBar::COLORS[at].1)),
            Row::Gradient => choice.change(app, |bar| bar.gradient = !look.gradient),
            Row::Number => choice.change(app, |bar| bar.show_value = !look.show_value),
            Row::Together => choice.together(app, !choice.together),
            Row::Axis => {
                let now = BarAxis::ALL.iter().position(|axis| *axis == look.axis);
                let next = step(now.unwrap_or(0), BarAxis::ALL.len(), back);
                choice.change(app, |bar| bar.axis = BarAxis::ALL[next])
            }
            Row::End(at) => {
                let ends = [&look.ends.0, &look.ends.1];
                // Past a formula, which has to be typed.
                let mut kind = step(ends[at].kind(), 6, back);
                let end = loop {
                    if let Some(end) = BarEnd::first(kind, SIDES[at]) {
                        break end;
                    }
                    kind = step(kind, 6, back);
                };
                choice.change(app, |bar| {
                    let ends = [&mut bar.ends.0, &mut bar.ends.1];
                    *ends[at] = end.clone();
                })
            }
        }?;
        self.choice = self.choice.again(app)?;
        Ok(())
    }

    fn line(&self, row: Row) -> Vec<Span<'static>> {
        let look = &self.choice.look;
        let named = |name: &str, choice: String| {
            vec![Span::raw(format!(" {name:<w$} {choice}", w = CHOICE - 2))]
        };
        let ticked = |name: &str, on: bool| {
            let tick = if on { " [x] " } else { " [ ] " };
            vec![Span::raw([tick, name].concat())]
        };
        match row {
            Row::Color(at) => {
                let (name, color, _) = DataBar::COLORS[at];
                let on = self.choice.there && look.color == color;
                let mark = if on { '\u{25cf}' } else { '\u{25cb}' };
                let ink = Style::default().fg(crate::ink::bar(color));
                vec![
                    Span::raw(format!(" {mark} {:<w$} ", said(name), w = CHOICE - 4)),
                    Span::styled("\u{2588}".repeat(SAMPLE), ink),
                ]
            }
            Row::Gradient => ticked(tr!("Gradient"), look.gradient),
            Row::Number => ticked(tr!("Show the Numbers"), look.show_value),
            Row::Together => ticked(tr!("One Scale for All Columns"), self.choice.together),
            Row::Axis => named(tr!("Bars Start"), look.axis.label().to_owned()),
            Row::End(at) => {
                let end = [&look.ends.0, &look.ends.1][at];
                let name = [tr!("Shortest Bar"), tr!("Longest Bar")][at];
                let kind = BarEnd::kinds(SIDES[at])[end.kind()];
                named(
                    name,
                    format!("{kind} {}", end.value()).trim_end().to_owned(),
                )
            }
        }
    }

    /// Draw it over the side of `grid` that `cursor`, a column of the screen, is not on.
    pub fn draw(&self, frame: &mut Frame, grid: Rect, cursor: u16) {
        let rows = self.rows();
        let width = WIDTH.min(grid.width);
        let height = (rows.len() as u16 + 2).min(grid.height);
        let left = cursor > grid.x + grid.width / 2;
        let x = if left { grid.x } else { grid.right() - width };
        let area = Rect::new(x, grid.y, width, height);
        let inner = usize::from(width.saturating_sub(2));
        let shown = usize::from(height.saturating_sub(2)).max(1);
        let first = (self.selected + 1).saturating_sub(shown);
        let lines = rows.into_iter().enumerate().skip(first).take(shown);
        let lines = lines.map(|(at, row)| {
            let mut spans = self.line(row);
            if at != self.selected {
                return Line::from(spans);
            }
            // A colour keeps its bar, which is what is being chosen.
            let bar = spans.split_off(1);
            let room = if bar.is_empty() { inner } else { CHOICE };
            let mut line = crate::pick::selected_row(spans, room);
            let reversed = std::mem::take(&mut line.style);
            for span in &mut line.spans {
                span.style = reversed;
            }
            line.spans.extend(bar);
            line
        });
        let cells = if self.choice.numbers {
            self.choice.cells.clone()
        } else {
            tr!("{cells}: no numbers yet", cells = self.choice.cells)
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .title(format!(" {cells} "))
            .title_style(Style::default().add_modifier(Modifier::BOLD))
            .title_bottom(tr!(" Enter chooses · x removes · e as text "));
        frame.render_widget(Clear, area);
        frame.render_widget(Paragraph::new(lines.collect::<Vec<_>>()).block(block), area);
    }
}
