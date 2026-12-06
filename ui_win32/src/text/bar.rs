// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the text pane's command bar holds (`doc/native-chrome.md` §4.1): save, undo, the clipboard,
//! bold, italic, underline and the font's two pickers, then what can be put at a caret or done to
//! a picture, and behind `…` the rest of the formatting. Each is a menu [`Command`].

use grind_text::inspect::{Inspection, Verb};

use crate::commandbar::{Button, Look, button};
use crate::menu::Command;

/// The leading part, there whatever is selected.
const FIXED: [Button; 10] = [
    button(Command::Save, Look::Icon, false, 9),
    button(Command::Undo, Look::Icon, false, 9),
    button(Command::Cut, Look::Icon, true, 8),
    button(Command::Copy, Look::Icon, false, 8),
    button(Command::Paste, Look::Icon, false, 8),
    button(Command::Bold, Look::Letter, true, 7),
    button(Command::Italic, Look::Letter, false, 7),
    button(Command::Underline, Look::Letter, false, 7),
    button(Command::PickFamily, Look::Picker, true, 6),
    button(Command::PickSize, Look::Picker, false, 6),
];

/// How many verbs for the selection the bar shows at most.
const CONTEXTUAL: usize = 4;

/// What is behind `…` whatever the width, in the Format menu's order.
pub const SECONDARY: [Command; 5] = [
    Command::Strike,
    Command::Code,
    Command::PickColor,
    Command::PickHighlight,
    Command::ClearFormatting,
];

/// The bar for what is selected: the fixed part, then the inspection's verbs a bar carries.
pub fn buttons(seen: &Inspection) -> Vec<Button> {
    let mut out = FIXED.to_vec();
    let chosen: Vec<Command> = seen
        .verbs
        .iter()
        .filter(|verb| on_bar(**verb))
        .filter_map(|verb| command(*verb))
        .take(CONTEXTUAL)
        .collect();
    let count = chosen.len();
    for (index, command) in chosen.into_iter().enumerate() {
        out.push(Button {
            command,
            look: Look::Labelled,
            group: index == 0,
            priority: u8::try_from(count - index).unwrap_or(0),
        });
    }
    out
}

/// Whether the bar shows a verb: the clipboard is already on it and Clear is behind `…`.
fn on_bar(verb: Verb) -> bool {
    matches!(
        verb,
        Verb::Link
            | Verb::EditLink
            | Verb::RemoveLink
            | Verb::InsertTable
            | Verb::InsertPicture
            | Verb::InsertBookmark
            | Verb::DescribePicture
    )
}

/// The menu command a verb is.
pub fn command(verb: Verb) -> Option<Command> {
    Some(match verb {
        Verb::Cut => Command::Cut,
        Verb::Copy => Command::Copy,
        Verb::Paste => Command::Paste,
        Verb::ClearFormatting => Command::ClearFormatting,
        Verb::InsertTable => Command::InsertTable,
        Verb::InsertPicture => Command::InsertPicture,
        Verb::InsertBookmark => Command::Bookmark,
        Verb::DescribePicture => Command::AltText,
        Verb::Link | Verb::EditLink => Command::Link,
        Verb::RemoveLink => Command::RemoveLink,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use grind_text::{App, Caret};

    fn doc() -> App {
        let app = App::new();
        app.set_text(0, "Some words here.").unwrap();
        app
    }

    fn commands(buttons: &[Button]) -> Vec<Command> {
        buttons.iter().map(|b| b.command).collect()
    }

    fn caret(offset: usize) -> Caret {
        Caret { block: 0, offset }
    }

    #[test]
    fn a_caret_offers_what_can_be_put_there() {
        let seen = grind_text::inspect::at(&doc(), caret(4), caret(4)).unwrap();
        let bar = buttons(&seen);
        assert_eq!(
            commands(&bar[FIXED.len()..]),
            [
                Command::InsertTable,
                Command::InsertPicture,
                Command::Bookmark
            ]
        );
        assert!(bar[FIXED.len()].group);
    }

    #[test]
    fn a_span_offers_a_link() {
        let seen = grind_text::inspect::at(&doc(), caret(0), caret(4)).unwrap();
        assert_eq!(commands(&buttons(&seen)[FIXED.len()..]), [Command::Link]);
    }

    #[test]
    fn a_caret_on_a_link_leads_with_it() {
        let app = doc();
        app.set_link(caret(5), caret(10), Some("https://example.org"))
            .unwrap();
        let seen = grind_text::inspect::at(&app, caret(7), caret(7)).unwrap();
        assert_eq!(
            commands(&buttons(&seen)[FIXED.len()..]),
            [
                Command::Link,
                Command::RemoveLink,
                Command::InsertTable,
                Command::InsertPicture
            ]
        );
    }

    #[test]
    fn every_bar_command_has_a_label_and_a_menu_item() {
        for verb in [
            Verb::InsertTable,
            Verb::InsertPicture,
            Verb::InsertBookmark,
            Verb::DescribePicture,
        ] {
            let command = command(verb).unwrap();
            assert!(!crate::commandbar::label(command).is_empty(), "{verb:?}");
            assert!(crate::menu::label_for(command).is_some(), "{verb:?}");
        }
        for command in SECONDARY {
            assert!(crate::menu::label_for(command).is_some(), "{command:?}");
        }
    }
}
