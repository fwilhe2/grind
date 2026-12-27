// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! *Keyboard shortcuts* (F1): every key a pane answers, in a `<dialog>`. The moves are listed
//! here, as each pane's `keymap.rs` answers them; the rest are the command tables' own `keys`, so
//! a shortcut added to a row is listed without being written twice.

use crate::about::escape;
use crate::command::Command;
use grind_core::{said, tr, tr_later};
use std::fmt::Write as _;

/// The keys the palette itself answers, over either pane.
const CHROME: &[(&str, &str)] = &[
    (
        "Ctrl+K",
        tr_later!("Commands, cells and places — type to search"),
    ),
    ("Ctrl+F", tr_later!("The same list, to find text")),
    ("F1", tr_later!("These shortcuts")),
];

const GRID: &[(&str, &str)] = &[
    (
        "Arrows",
        tr_later!("Move one cell; with Shift, extend the selection"),
    ),
    ("Ctrl+Arrows", tr_later!("Jump to the edge of the data")),
    ("Home, End", tr_later!("Start or end of the row")),
    (
        "Ctrl+Home, Ctrl+End",
        tr_later!("Start or end of the sheet"),
    ),
    ("Page Up, Page Down", tr_later!("Move a screen")),
    (
        "Enter, Tab",
        tr_later!("Commit and move down or right; with Shift, up or left"),
    ),
    ("F2", tr_later!("Edit the cell")),
    ("Escape", tr_later!("Cancel the edit")),
    ("Del", tr_later!("Clear the selection")),
    ("F3, Shift+F3", tr_later!("Next or previous match")),
    ("F9", tr_later!("Recalculate")),
    ("Ctrl+D, Ctrl+R", tr_later!("Fill down, fill right")),
    ("Ctrl+Shift+L", tr_later!("Filter rows")),
    (
        "Ctrl+Plus, Ctrl+Minus, Ctrl+0",
        tr_later!("Zoom in, out, back to 100%"),
    ),
];

const PAGE: &[(&str, &str)] = &[
    (
        "Arrows",
        tr_later!("Move by character or line; with Shift, extend the selection"),
    ),
    ("Home, End", tr_later!("Start or end of the line")),
    (
        "Ctrl+Home, Ctrl+End",
        tr_later!("Start or end of the document"),
    ),
    ("Page Up, Page Down", tr_later!("Move a screen")),
    (
        "Tab, Shift+Tab",
        tr_later!("A list item one level deeper or shallower; elsewhere Tab is a tab"),
    ),
    ("F3, Shift+F3", tr_later!("Next or previous match")),
    ("Ctrl+0 … Ctrl+3", tr_later!("Paragraph, Heading 1 to 3")),
];

/// The keys that are called something else on another keyboard.
const NAMED: [&str; 11] = [
    tr_later!("Ctrl"),
    tr_later!("Shift"),
    tr_later!("Page Up"),
    tr_later!("Page Down"),
    tr_later!("Home"),
    tr_later!("End"),
    tr_later!("Enter"),
    tr_later!("Escape"),
    tr_later!("Arrows"),
    tr_later!("Del"),
    tr_later!("Plus"),
];

/// A shortcut as the person's keyboard spells it: `Ctrl+Shift+Z`, `Strg+Umschalt+Z`.
pub fn spelled(keys: &str) -> String {
    NAMED
        .iter()
        .fold(keys.to_owned(), |keys, name| keys.replace(name, said(name)))
}

/// The dialog's content for a pane: its moves (`grid`), then the table's rows that have a key.
pub fn html(table: &[Command], grid: bool) -> String {
    let moves = if grid { GRID } else { PAGE };
    let mut out = format!(
        "<h2>{}</h2><table class=\"keys\">",
        tr!("Keyboard shortcuts")
    );
    let rows = CHROME.iter().chain(moves).copied().chain(
        table
            .iter()
            .filter(|command| !command.keys.is_empty())
            .map(|command| (command.keys, command.title)),
    );
    let mut seen = Vec::new();
    for (keys, what) in rows {
        if seen.contains(&keys) {
            continue;
        }
        seen.push(keys);
        let _ = write!(
            out,
            "<tr><th><kbd>{}</kbd></th><td>{}</td></tr>",
            escape(&spelled(keys)),
            escape(said(what))
        );
    }
    out.push_str("</table>");
    out.push_str(&crate::about::closing());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{SHEET, TEXT};

    #[test]
    fn each_pane_lists_its_moves_and_its_rows_keys_once() {
        let sheet = html(SHEET, true);
        assert!(sheet.contains("Ctrl+Arrows") && sheet.contains("Ctrl+S"));
        assert_eq!(sheet.matches("<kbd>Ctrl+H</kbd>").count(), 1);
        let text = html(TEXT, false);
        assert!(text.contains("Ctrl+Shift+E"), "from the table's own row");
        assert!(!text.contains("Ctrl+Arrows"));
    }
}
