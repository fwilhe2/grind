// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The word processor half of the terminal shell. [`Cells`] is all it contributes to layout — how
//! wide text is, in terminal columns; line breaking and every line-based caret motion come from
//! `grind_core::layout` through `grind_text::App`.

use grind_core::{said, tr_later};

pub mod app;
pub mod keymap;

/// The word processor's own keys and commands — `--help` prints it, `:help` shows it.
pub const HELP: &str = tr_later!(
    "\
Word processor:
  i  type here    a  type after    o  new paragraph below
  x  erase a character    X  delete the block    J  join with the next
  Visual mode also: _  underline    ~  strikethrough    `  monospace

  Markdown as you type:
    **bold**   *italic*   __underline__   ~~struck~~   `code`
    \"# \" a heading (to \"###### \")     \"- \" or \"1. \" a list item
    ``` on its own — a code block; ``` again ends it

  :color <name>  :highlight <name>  :plain
  :font <family>  :size <length>    over the selection (14pt); none to put the document's own back
  :h <level>     :li [depth]        :ol [depth]       :style [name]
                                   — :li bullets, :ol numbers; with no depth, the whole list
                                      the caret is in switches
  :find <text>   :s/old/new/        :words
  :focus         — the title bar and the addresses go, and the line being typed stays at the
                   middle; :focus again brings them back
  ]  [           — the next or previous misspelt word, underlined in red, with suggestions
  :fix N         :fix <word>       — replace the misspelt word here with suggestion N, or that
  :spell [auto|<lang>|off]         — which language: en de fr es it pt pl; :spell ignore and
                                      :spell add accept a word
  }  {                             — the next or previous grammar finding; :fix N takes its
                                      Nth replacement
  :grammar [on|off|style on|off|ignore]
                                   — the grammar checker, on or off; ignore stops drawing the
                                      rule here
  :dict          :dict add|rm WORD — your own dictionary: Enter on a word removes it
  :outline       — every heading, indented; Enter goes to one, J and K move its section
  :table [rows cols]                — a table before this block, drawn as a grid
  :header-row    — this table's first row repeats on every page it prints over, or no longer
  :column-width [column width]      — how wide this table's column is, as in 1 3cm, which the
                                      next column gives or takes; alone, every column's width
  :equal-columns — this table's columns equally wide
  :insert-rows  :insert-rows-below  :delete-rows
  :insert-cols  :insert-cols-right  :delete-cols
                                    — this table's rows and columns, as many as are selected
  :merge  :unmerge — the selected cells of a table made one, and the one here made several again
  :md-in <file>  :md-out <file>     — markdown read in before this block, or the selection
                                      (else the whole document) written out as CommonMark
  :image <file>                     — a picture below this block (drawn by the other windows)
  :image! <file>                    — the picture here replaced, its width and alt text kept
  :alt [text]    :desc [text]       — the picture here: what a screen reader says, and its long
                                      description; bare, edit what it says now; :alt! removes both
  :footnote <text>  :endnote <text> — a note cited here, numbered with the others
  :note [text]                      — the note numbered here: bare, edit what it says now
  :pdf <file>    :pages             — the document as a PDF, ready to print; where each of its
                                      pages begins, Enter goes to one
  :pdf --anonymous <file>           — no author and a fixed date in it; --without-properties,
                                      nothing the document says about itself
  :page <n>                         — the top of printed page n; each page's start is ruled in
  :break                            — split here and start a page with the rest (Ctrl+Enter)
  :page-setup [a5] [landscape] [2cm] — the paper, how it lies, the margins; bare, says them
  :print                            — that PDF, sent to the printer through lp
  :move <address>                   — this block, put before that one
  :mark <name>   :mark!             — anchor a bookmark here, or drop the one that is
  :link <address> :link!            — link the selection or the link here to a URL or #name,
                                      or unlink it; bare, says where it goes
  :names         — show where each bookmark anchors, which is otherwise invisible
  :source        — the document as its projection, read-only; j/k moves and puts the
                   caret in the block that line is
  :lint  :lint hints
                 — what the document says about itself; Enter goes to a finding
  :<address>     — p12, p12+40, #bookmark or §2.1.3
"
);

/// What `:help` shows: what this shell shares with the other, then its own.
pub fn help() -> String {
    format!("{}\n{}", said(crate::help::COMMON), said(HELP))
}

use grind_core::style::TextStyle;
use grind_text::Metrics;
use unicode_width::UnicodeWidthChar;

/// Text measured in **terminal cells**, with `unicode-width`: a CJK ideograph occupies two, a
/// combining mark none, and getting that wrong puts every caret off by the difference. Family,
/// size, weight and style are ignored: a terminal has one font at one size.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cells;

/// How many cells a `text:tab` is, the same four as the browser and the Windows pane. Drawn as
/// that many spaces (`text/app.rs`), since a terminal draws a tab character as nothing, and every
/// caret after it would be a column off.
pub const TAB: usize = 4;

impl Metrics for Cells {
    fn advances(&self, text: &str, _style: &TextStyle, out: &mut Vec<f32>) {
        let mut x = 0.0;
        for c in text.chars() {
            // A control character has no width here; `\t` and `\n` reach us as themselves. A
            // break is one cell so that a caret can sit either side of it, and a tab is [`TAB`].
            x += match c {
                '\t' => TAB as f32,
                '\n' => 1.0,
                _ => c.width().unwrap_or(0) as f32,
            };
            out.push(x);
        }
    }

    fn line_height(&self, _style: &TextStyle) -> f32 {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn widths(text: &str) -> Vec<f32> {
        let mut out = Vec::new();
        Cells.advances(text, &TextStyle::default(), &mut out);
        out
    }

    #[test]
    fn an_ascii_character_is_one_cell() {
        assert_eq!(widths("abc"), vec![1.0, 2.0, 3.0]);
    }

    /// The reason this is not `chars().count()`. A terminal that believed an ideograph were one
    /// cell wide would wrap a line short and draw every caret after it in the wrong column.
    #[test]
    fn a_wide_character_is_two_cells_and_a_combining_mark_is_none() {
        assert_eq!(widths("\u{4e16}\u{754c}"), vec![2.0, 4.0], "CJK");
        // "e" then a combining acute: one cell between them, not two.
        assert_eq!(widths("e\u{301}"), vec![1.0, 1.0]);
    }

    #[test]
    fn a_tab_is_four_cells_and_a_break_one_so_a_caret_can_sit_beside_it() {
        assert_eq!(widths("a\tb"), vec![1.0, 5.0, 6.0]);
        assert_eq!(widths("a\nb"), vec![1.0, 2.0, 3.0]);
    }

    #[test]
    fn every_character_contributes_exactly_one_advance() {
        // The trait's contract, and the one thing the layout engine relies on.
        for text in ["", "plain", "\u{4e16}x\u{301}\t"] {
            assert_eq!(widths(text).len(), text.chars().count(), "{text:?}");
        }
    }
}
