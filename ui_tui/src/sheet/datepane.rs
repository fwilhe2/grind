// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! **`:date`** — a month beside the cursor's cell to pick a date from: the arrows move by day and
//! by week, Page Up and Page Down by month, Enter types the day.

use grind_core::tr;
use grind_sheet::calendar::{Day, Step};
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

/// Seven days of three columns each, a space before them and the frame.
const WIDTH: u16 = 24;
/// The names of the days, six weeks and the frame.
const HEIGHT: u16 = 9;

/// What a key left behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Stayed,
    Closed,
    Chose(Day),
}

/// Move `day`, choose it or close.
pub fn on_key(day: &mut Day, code: KeyCode) -> Nav {
    let step = match code {
        KeyCode::Left | KeyCode::Char('h') => Step::Days(-1),
        KeyCode::Right | KeyCode::Char('l') => Step::Days(1),
        KeyCode::Up | KeyCode::Char('k') => Step::Days(-7),
        KeyCode::Down | KeyCode::Char('j') => Step::Days(7),
        KeyCode::PageUp | KeyCode::Char('<') => Step::Months(-1),
        KeyCode::PageDown | KeyCode::Char('>') => Step::Months(1),
        KeyCode::Char('{') => Step::Months(-12),
        KeyCode::Char('}') => Step::Months(12),
        KeyCode::Char('t') => {
            *day = Day::today();
            return Nav::Stayed;
        }
        KeyCode::Enter | KeyCode::Char(' ') => return Nav::Chose(*day),
        _ => return Nav::Closed,
    };
    *day = day.moved(step);
    Nav::Stayed
}

/// Draw the month of `day` over the side of `grid` that `cursor`, a column of the screen, is not on.
pub fn draw(day: Day, frame: &mut Frame, grid: Rect, cursor: u16) {
    let width = WIDTH.min(grid.width);
    let left = cursor > grid.x + grid.width / 2;
    let x = if left { grid.x } else { grid.right() - width };
    let area = Rect::new(x, grid.y, width, HEIGHT.min(grid.height));
    let (faint, today) = (Style::default().add_modifier(Modifier::DIM), Day::today());
    let mut lines = vec![Line::styled(
        format!(" {}", tr!("Mo Tu We Th Fr Sa Su")),
        faint,
    )];
    lines.extend(day.weeks().into_iter().map(|week| {
        let mut spans = vec![Span::raw(" ")];
        for other in week {
            let mut style = if other.month() == day.month() {
                Style::default()
            } else {
                faint
            };
            if other == today {
                style = style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
            }
            if other == day {
                style = style.add_modifier(Modifier::REVERSED);
            }
            spans.push(Span::styled(format!("{:>2}", other.ymd().2), style));
            spans.push(Span::raw(" "));
        }
        Line::from(spans)
    }));
    let block = Block::default()
        .borders(Borders::ALL)
        .title(format!(" {} ", day.month()))
        .title_style(Style::default().add_modifier(Modifier::BOLD));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block), area);
}
