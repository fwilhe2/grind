// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The key list, and the pane that shows it. **Written once, shown twice**: `grind-tui --help`
//! prints it before the terminal is taken over, and `:help` shows it inside. Each half owns its
//! section (`sheet::HELP`, `text::HELP`), this file what they share.

use std::fmt::Write as _;

use grind_core::{tr, tr_later};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};

/// Everything that means the same thing in both shells.
pub const COMMON: &str = tr_later!(
    "\
Normal mode, both document types (vi-style):
  h j k l / arrows   move
  Ctrl+f / Ctrl+b    page down / up
  0 / $              start / end of the line
  g / G              start / end of the document
  v                  select — Visual mode, a rectangle or a run of text
  y / p              yank the selection (to the clipboard too) / put it back
  terminal paste     put at the cursor, or into the line being typed
  n / N              the next / previous match of the last :find
  u / Ctrl+r         undo / redo
  :                  command line          :help  this page
  ↑ / ↓ on it        the commands run lately, newest first

Visual mode — one notation for emphasis, whichever document it is:
  *  bold       /  italic       _  underline     ~  strikethrough     -  no formatting
  >  <  one indent level in or out (a spreadsheet's cells)
  d / x  delete or clear what is selected   Esc  stop selecting

Saving and leaving, both:
  :w [file]   :q   :q!   :wq or :x       :about  which build this is
  :licences                              the third-party components and their licences
  :report                                what an imported file carried, and what it did not
  :properties                            what the document says about itself: title, author, …
  :meta <field> [text]                   set one — title, subject, description, keywords (with
                                         commas between) or author; no text removes it
  :new [sheet|text]   :open <file>       another document in this terminal, of either kind
  :welcome                               back to the pane that offers a new spreadsheet, a new
                                         text document or a file to open
                                         (:new! and :open! when unsaved work may go)
  :tape                                  the scratch calculator, whose lines become a spreadsheet
  :guide                                 the user guide, read-only
  :set [key [value]]                     your settings for every document: all of them, one, or
                                         one changed; Tab completes a key and its value
  :languages                             the language of messages, and what spelling and grammar
                                         are checked in
"
);

/// Which build this is, for `:about` — the same stamp `--version` prints and every other shell
/// in the suite shows in its About box, from `grind_core::build_info` rather than from a string
/// this shell keeps of its own.
pub fn about() -> String {
    format!(
        "grind-tui {}",
        grind_core::build_info::describe_version(env!("CARGO_PKG_VERSION"))
    )
}

/// Every third-party component and its licence, for `:licences` — the list every window's
/// About shows (`doc/third-party.md`), built once since it is long and never changes.
pub fn licences() -> &'static str {
    static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TEXT.get_or_init(grind_core::third_party::notices)
}

pub const LICENCES_TITLE: &str = tr_later!(" third-party licences — j/k scroll ");

pub const REPORT_TITLE: &str = tr_later!(" import report — j/k scroll ");

/// The properties pane's text: what the document says, and how to change it.
pub fn properties_text(meta: &grind_core::odf::Meta) -> String {
    let how = tr!(":meta <field> [text] sets title, subject, description, keywords or author.");
    format!("{}\n{how}", meta.text().trim_end())
}

/// `:meta <field> [text]` read against `meta`: the change, or what to say instead.
pub fn meta_command(
    meta: &grind_core::odf::Meta,
    rest: &str,
) -> Result<grind_core::odf::MetaChanges, String> {
    let (field, value) = rest.split_once(' ').unwrap_or((rest, ""));
    grind_core::odf::MetaChanges::one(meta, field, value.trim()).ok_or_else(|| {
        tr!(
            "{field}: not a property; title, subject, description, keywords or author",
            field = field
        )
    })
}

/// `:set`: every setting and its value; `:set <key>`, one and where it comes from; `:set <key>
/// <value>…`, it changed in the settings file. What to say either way.
pub fn set_command(rest: &str) -> String {
    use grind_core::Settings;
    use grind_spell::preference::{has_dictionary, settings};
    let var = |name: &str| std::env::var_os(name);
    let mut words = rest.split_whitespace();
    let Some(key) = words.next() else {
        let all = settings();
        let shown: Vec<String> = all
            .answers
            .iter()
            .map(|answer| format!("{} {}", answer.setting.key, answer.values.join(",")))
            .collect();
        return shown.join(" · ");
    };
    let values: Vec<String> = words.map(str::to_owned).collect();
    if values.is_empty() {
        if let Err(why) = Settings::changed("", &[(key, None)], has_dictionary) {
            return why;
        }
        let all = settings();
        let answer = all.answer(key);
        return tr!(
            "{key} {value} — from {source}",
            key = key,
            value = answer.values.join(" "),
            source = answer.source
        );
    }
    match Settings::change(var, &[(key, Some(values))], has_dictionary, false) {
        Err(why) => why,
        Ok(_) => {
            if let Some(name) = Settings::outranked(var, key) {
                tr!(
                    "{key} written, but {name} is set and decides",
                    key = key,
                    name = name
                )
            } else {
                tr!(
                    "{key} {value} — for every document",
                    key = key,
                    value = settings().answer(key).values.join(" ")
                )
            }
        }
    }
}

pub const LANGUAGES_TITLE: &str = tr_later!(" languages — any key closes ");

/// `:languages`: what the menus speak and what text is checked in, as the page of that name in
/// every window's Preferences has them, each with the `:set` that changes it.
pub fn languages_text() -> String {
    use grind_spell::preference::{Page, sections};
    let mut out = String::new();
    for section in sections().iter().filter(|one| one.page == Page::Languages) {
        let _ = writeln!(out, "{}", section.title);
        if let Some(about) = section.about {
            let _ = writeln!(out, "  {about}");
        }
        for row in &section.rows {
            let _ = writeln!(out, "  {}: {}", row.title, row.shown());
            let set = format!("      :set {} {}", row.key, row.value);
            let _ = writeln!(out, "{}", set.trim_end());
        }
        out.push('\n');
    }
    out.push_str(tr!(
        ":set <key> <value> changes one for every document; Tab completes both."
    ));
    out
}

/// The command line with Tab pressed: `:set`'s key or value completed as far as the choices agree,
/// or `None` when there is nothing to complete.
pub fn complete(line: &str) -> Option<String> {
    let rest = line.strip_prefix("set ")?;
    let (done, partial, choices): (&str, &str, Vec<&str>) = match rest.split_once(' ') {
        None => (
            "set ",
            rest,
            grind_core::SETTINGS
                .iter()
                .map(|setting| setting.key)
                .collect(),
        ),
        Some((key, value)) => {
            let setting = grind_core::SETTINGS
                .iter()
                .find(|setting| setting.key == key)?;
            (
                line.strip_suffix(value)?,
                value,
                setting.takes.choices().to_vec(),
            )
        }
    };
    let fitting: Vec<&str> = choices
        .into_iter()
        .filter(|choice| choice.starts_with(partial))
        .collect();
    let (first, more) = fitting.split_first()?;
    let mut common = (*first).to_owned();
    for other in more {
        while !other.starts_with(&common) {
            common.pop();
        }
    }
    let space = if more.is_empty() { " " } else { "" };
    Some(format!("{done}{common}{space}"))
}

pub const PROPERTIES_TITLE: &str = tr_later!(" document properties — any key closes ");

/// The status line after an import that lost something: the filter's sentence, and where the
/// whole report is.
pub fn import_warning(warning: &str) -> String {
    tr!("{warning} :report lists it all", warning = warning)
}

/// `:report` with nothing imported.
pub const NOT_IMPORTED: &str = tr_later!("this document was not imported");

/// A help pane's scroll position, and whether it is showing — presentation state, held by each
/// half so it can be tested twice in one process.
#[derive(Clone, Copy, Debug, Default)]
pub struct Help {
    open: bool,
    scroll: usize,
}

impl Help {
    pub fn is_open(self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
        self.scroll = 0;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// A key while the pane is open. Every key closes it except the ones that scroll, which is
    /// what a reader expects of something they opened to *read* — there is nothing to lose by
    /// pressing the wrong one.
    pub fn on_key(
        &mut self,
        code: ratatui::crossterm::event::KeyCode,
        lines: usize,
        height: usize,
    ) {
        use ratatui::crossterm::event::KeyCode;
        let page = height.saturating_sub(2).max(1);
        let last = lines.saturating_sub(height.saturating_sub(2));
        match code {
            KeyCode::Char('j') | KeyCode::Down => self.scroll = (self.scroll + 1).min(last),
            KeyCode::Char('k') | KeyCode::Up => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::PageDown | KeyCode::Char('f') => self.scroll = (self.scroll + page).min(last),
            KeyCode::PageUp | KeyCode::Char('b') => self.scroll = self.scroll.saturating_sub(page),
            KeyCode::Char('g') | KeyCode::Home => self.scroll = 0,
            KeyCode::Char('G') | KeyCode::End => self.scroll = last,
            _ => self.close(),
        }
    }

    /// Draw it over `area`, from `text` — the whole area, because a key list is what the
    /// reader asked to look at and half of one is worse than none.
    pub fn draw(self, frame: &mut Frame, area: Rect, text: &str) {
        self.draw_titled(frame, area, text, tr!(" grind-tui — keys and commands "));
    }

    /// [`Help::draw`] under a title of the caller's — the pane is a scrolling read-only text, and
    /// `:charts` is one too.
    pub fn draw_titled(self, frame: &mut Frame, area: Rect, text: &str, title: &str) {
        let height = usize::from(area.height);
        let lines: Vec<Line> = text
            .lines()
            .skip(self.scroll)
            .take(height.saturating_sub(2))
            .map(|line| {
                if line.starts_with(' ') || line.is_empty() {
                    Line::from(Span::raw(line.to_owned()))
                } else {
                    Line::from(Span::styled(
                        line.to_owned(),
                        Style::default().add_modifier(Modifier::BOLD),
                    ))
                }
            })
            .collect();
        let more = if self.scroll + height.saturating_sub(2) < text.lines().count() {
            tr!("  j/k scroll  ")
        } else {
            tr!("  any key closes  ")
        };
        frame.render_widget(
            Paragraph::new(lines).block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(title.to_owned())
                    .title_bottom(more)
                    .style(Style::default().bg(Color::Reset)),
            ),
            area,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyCode;

    #[test]
    fn tab_completes_a_settings_key_and_then_its_value() {
        assert_eq!(complete("set doc").as_deref(), Some("set document-form "));
        assert_eq!(
            complete("set document-form p").as_deref(),
            Some("set document-form package ")
        );
        assert_eq!(complete("set grammar.").as_deref(), Some("set grammar."));
        assert_eq!(
            complete("set grammar.c").as_deref(),
            Some("set grammar.check ")
        );
        assert_eq!(
            complete("set grammar.check o").as_deref(),
            Some("set grammar.check o")
        );
        assert_eq!(complete("set nothing x"), None);
        assert_eq!(complete("set document-form z"), None);
        assert_eq!(complete("w book"), None);
    }

    /// Every section is composed from the same strings `--help` prints, so a key documented in
    /// one place is documented in both. This checks the *shape* that guarantee relies on: a
    /// shell's own help holds its own section and the shared one.
    #[test]
    fn each_shell_shows_the_shared_keys_and_its_own() {
        let sheet = crate::sheet::help();
        let text = crate::text::help();
        for shared in ["h j k l / arrows", ":help  this page", ":wq or :x"] {
            assert!(sheet.contains(shared), "{shared} missing from the sheet's");
            assert!(
                text.contains(shared),
                "{shared} missing from the document's"
            );
        }
        assert!(sheet.contains(":recalc"), "the sheet's own");
        assert!(text.contains("**bold**"), "the document's own");
        assert!(!sheet.contains("**bold**"), "and not each other's");
    }

    #[test]
    fn scrolling_stops_at_both_ends() {
        let mut help = Help::default();
        help.open();
        assert!(help.is_open());
        // Ten lines in a window of six leaves four to scroll through.
        for _ in 0..20 {
            help.on_key(KeyCode::Char('j'), 10, 6);
        }
        assert_eq!(help.scroll, 6);
        for _ in 0..20 {
            help.on_key(KeyCode::Char('k'), 10, 6);
        }
        assert_eq!(help.scroll, 0);
        assert!(help.is_open(), "scrolling never closes it");
    }

    #[test]
    fn any_other_key_closes_it() {
        let mut help = Help::default();
        help.open();
        help.on_key(KeyCode::Esc, 10, 6);
        assert!(!help.is_open());
    }
}
