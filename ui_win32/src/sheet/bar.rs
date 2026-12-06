// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the grid's command bar holds (`doc/native-chrome.md` §4.1): a fixed leading part, then the
//! verbs for what is selected, as File Explorer's bar changes with what is selected, and behind
//! `…` the formatting a window this size has no room for. Each is a menu [`Command`], so a press
//! reaches the handler the menu item would.

use grind_sheet::inspect::{Inspection, Subject, Verb};

use crate::commandbar::Slot;
use crate::menu::Command;
use crate::theme::space;

/// How a command is drawn on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// An icon alone, from the system's icon font, or its label where there is none.
    Icon,
    /// A square toggle showing a letter in its own style: B, I, U.
    Letter,
    /// The number-format picker, whose face says what the cell is formatted as.
    Picker,
    /// An icon, if the icon font has one, beside a label.
    Labelled,
}

/// One button on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button {
    pub command: Command,
    pub look: Look,
    pub group: bool,
    pub priority: u8,
}

/// What the pointer is over or holding down on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Button(Command),
    More,
    /// The Details pane's toggle at the bar's far end.
    Details,
}

/// The leading part, there whatever is selected.
const FIXED: [Button; 8] = [
    button(Command::Undo, Look::Icon, false, 9),
    button(Command::Cut, Look::Icon, true, 8),
    button(Command::Copy, Look::Icon, false, 8),
    button(Command::Paste, Look::Icon, false, 8),
    button(Command::Bold, Look::Letter, true, 7),
    button(Command::Italic, Look::Letter, false, 7),
    button(Command::Underline, Look::Letter, false, 7),
    button(Command::NumberFormat, Look::Picker, true, 6),
];

const fn button(command: Command, look: Look, group: bool, priority: u8) -> Button {
    Button {
        command,
        look,
        group,
        priority,
    }
}

/// How many verbs for the selection the bar shows at most; the rest are in the menus.
const CONTEXTUAL: usize = 5;

/// What is behind `…` whatever the width: the formatting the bar leaves out, in the Format menu's
/// order.
pub const SECONDARY: [Command; 13] = [
    Command::Strike,
    Command::AlignLeft,
    Command::AlignCenter,
    Command::AlignRight,
    Command::IndentLess,
    Command::IndentMore,
    Command::WrapText,
    Command::PickColor,
    Command::PickBackground,
    Command::FewerDecimals,
    Command::MoreDecimals,
    Command::GroupThousands,
    Command::ClearFormatting,
];

/// The bar for what is selected: the fixed part, then up to [`CONTEXTUAL`] of the inspection's
/// verbs that a bar carries, most likely first.
pub fn buttons(seen: &Inspection) -> Vec<Button> {
    let mut out = FIXED.to_vec();
    let chosen: Vec<Command> = seen
        .verbs
        .iter()
        .filter(|verb| on_bar(seen.subject, **verb))
        .filter_map(|verb| command(*verb))
        .take(CONTEXTUAL)
        .collect();
    let count = chosen.len();
    for (index, command) in chosen.into_iter().enumerate() {
        out.push(Button {
            command,
            look: Look::Labelled,
            group: index == 0,
            // The first stays longest; all of them go before the fixed part.
            priority: u8::try_from(count - index).unwrap_or(0),
        });
    }
    out
}

/// Whether a verb is one a bar shows for this subject, rather than one only the menus carry: the
/// clipboard is already on it, and clearing and the dialogs are a menu's.
fn on_bar(subject: Subject, verb: Verb) -> bool {
    match verb {
        Verb::SortAscending
        | Verb::SortDescending
        | Verb::Filter
        | Verb::InsertChart
        | Verb::Merge
        | Verb::Unmerge
        | Verb::FormulasToValues
        | Verb::ChartKind(_)
        | Verb::EditChart
        | Verb::DeleteChart => true,
        Verb::InsertColumns | Verb::DeleteColumns | Verb::HideColumns | Verb::ColumnWidth => {
            subject == Subject::Columns
        }
        Verb::InsertRows | Verb::DeleteRows | Verb::HideRows | Verb::RowHeight => {
            subject == Subject::Rows
        }
        _ => false,
    }
}

/// The menu command a verb is.
pub fn command(verb: Verb) -> Option<Command> {
    use grind_sheet::ChartKind;
    Some(match verb {
        Verb::Cut => Command::Cut,
        Verb::Copy => Command::Copy,
        Verb::Paste => Command::Paste,
        Verb::ClearContents => Command::ClearCells,
        Verb::ClearFormatting => Command::ClearFormatting,
        Verb::FillDown => Command::FillDown,
        Verb::FillRight => Command::FillRight,
        Verb::FormulasToValues => Command::FormulaToValue,
        Verb::SortAscending => Command::SortAscending,
        Verb::SortDescending => Command::SortDescending,
        Verb::Filter => Command::ToggleFilter,
        Verb::InsertChart => Command::InsertChart,
        Verb::FormatAsTable => Command::FormatTable,
        Verb::ConditionalFormats => Command::AddRule,
        Verb::Merge => Command::MergeCells,
        Verb::Unmerge => Command::UnmergeCells,
        Verb::NameRange => Command::DefineName,
        Verb::InsertRows => Command::InsertRows,
        Verb::DeleteRows => Command::DeleteRows,
        Verb::HideRows => Command::HideRows,
        Verb::ShowRows => Command::ShowRows,
        Verb::RowHeight => Command::RowHeight,
        Verb::InsertColumns => Command::InsertCols,
        Verb::DeleteColumns => Command::DeleteCols,
        Verb::HideColumns => Command::HideColumns,
        Verb::ShowColumns => Command::ShowColumns,
        Verb::ColumnWidth => Command::ColumnWidth,
        Verb::FitColumns => Command::FitColumns,
        Verb::ChartKind(ChartKind::Bar) => Command::ChartToBar,
        Verb::ChartKind(ChartKind::Line) => Command::ChartToLine,
        Verb::ChartKind(ChartKind::Pie) => Command::ChartToPie,
        Verb::ChartKind(ChartKind::Area) => Command::ChartToArea,
        Verb::EditChart => Command::RestyleChart,
        Verb::MoveChart => Command::MoveChart,
        Verb::DeleteChart => Command::DeleteChart,
        Verb::PasteSpecial => return None,
    })
}

/// What a button says, short as a bar's labels are; the menus keep the long names.
pub fn label(command: Command) -> &'static str {
    match command {
        Command::Undo => "Undo",
        Command::Cut => "Cut",
        Command::Copy => "Copy",
        Command::Paste => "Paste",
        Command::Bold => "B",
        Command::Italic => "I",
        Command::Underline => "U",
        Command::SortAscending => "Sort A–Z",
        Command::SortDescending => "Sort Z–A",
        Command::ToggleFilter => "Filter",
        Command::InsertChart => "Chart",
        Command::MergeCells => "Merge",
        Command::UnmergeCells => "Unmerge",
        Command::FormulaToValue => "To Values",
        Command::InsertCols | Command::InsertRows => "Insert",
        Command::DeleteCols | Command::DeleteRows | Command::DeleteChart => "Delete",
        Command::HideColumns | Command::HideRows => "Hide",
        Command::ColumnWidth => "Width…",
        Command::RowHeight => "Height…",
        Command::ChartToBar => "Bar",
        Command::ChartToLine => "Line",
        Command::ChartToPie => "Pie",
        Command::ChartToArea => "Area",
        Command::RestyleChart => "Edit…",
        _ => "",
    }
}

/// The command's glyph in Segoe Fluent Icons, which keeps Segoe MDL2 Assets' code points.
pub fn glyph(command: Command) -> Option<char> {
    Some(match command {
        Command::Undo => '\u{E7A7}',
        Command::Cut => '\u{E8C6}',
        Command::Copy => '\u{E8C8}',
        Command::Paste => '\u{E77F}',
        Command::SortAscending | Command::SortDescending => '\u{E8CB}',
        Command::ToggleFilter => '\u{E71C}',
        Command::InsertCols | Command::InsertRows => '\u{E710}',
        Command::DeleteCols | Command::DeleteRows | Command::DeleteChart => '\u{E74D}',
        Command::RestyleChart => '\u{E70F}',
        _ => return None,
    })
}

/// The width a button takes at 100%, with or without the icon font.
///
/// ponytail: a label's width is estimated at seven pixels a character, not measured; measuring it
/// in the bar's font is the upgrade once a label is seen to crowd.
pub fn width(button: Button, icons: bool) -> f64 {
    let square = space::CONTROL_H;
    let text = |label: &str| 7.0 * label.chars().count() as f64 + 20.0;
    match button.look {
        Look::Letter => square,
        Look::Picker => crate::sheet::geom::NUMBER_W,
        Look::Icon if icons && glyph(button.command).is_some() => square,
        Look::Icon => text(label(button.command)),
        Look::Labelled => {
            let icon = if icons && glyph(button.command).is_some() {
                20.0
            } else {
                0.0
            };
            text(label(button.command)) + icon
        }
    }
}

/// The bar's slots, for [`crate::commandbar::lay_out`].
pub fn slots(buttons: &[Button], icons: bool) -> Vec<Slot> {
    buttons
        .iter()
        .map(|&button| Slot {
            width: width(button, icons),
            group: button.group,
            priority: button.priority,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use grind_sheet::nav::Selection;
    use grind_sheet::{App, MAX_ROWS, Pos, RecalcMode};

    fn book() -> App {
        let app = App::new();
        for (row, text) in [(0, "Cost"), (1, "3"), (2, "4")] {
            app.enter(0, Pos::new(row, 0), text, RecalcMode::Document)
                .unwrap();
        }
        app
    }

    fn commands(buttons: &[Button]) -> Vec<Command> {
        buttons.iter().map(|b| b.command).collect()
    }

    #[test]
    fn one_cell_has_the_fixed_part_only() {
        let seen = grind_sheet::inspect::cells(&book(), 0, Selection::at(Pos::new(0, 0)));
        assert_eq!(commands(&buttons(&seen)), commands(&FIXED));
    }

    #[test]
    fn a_range_of_numbers_brings_sorting_filtering_and_a_chart() {
        let selection = Selection {
            anchor: Pos::new(0, 0),
            active: Pos::new(2, 0),
        };
        let seen = grind_sheet::inspect::cells(&book(), 0, selection);
        let bar = buttons(&seen);
        let extra = commands(&bar[FIXED.len()..]);
        assert_eq!(
            extra,
            [
                Command::SortAscending,
                Command::SortDescending,
                Command::ToggleFilter,
                Command::InsertChart,
                Command::MergeCells
            ]
        );
        assert!(bar[FIXED.len()].group);
        // The verbs give way before the fixed part, the last of them first.
        let priorities: Vec<u8> = bar[FIXED.len()..].iter().map(|b| b.priority).collect();
        assert_eq!(priorities, [5, 4, 3, 2, 1]);
        assert!(priorities.iter().all(|p| *p < FIXED[7].priority));
    }

    #[test]
    fn a_column_brings_the_columns_verbs_and_not_the_rows() {
        let selection = Selection {
            anchor: Pos::new(0, 0),
            active: Pos::new(MAX_ROWS - 1, 0),
        };
        let seen = grind_sheet::inspect::cells(&book(), 0, selection);
        let extra = commands(&buttons(&seen)[FIXED.len()..]);
        assert_eq!(
            extra,
            [
                Command::InsertCols,
                Command::DeleteCols,
                Command::HideColumns,
                Command::ColumnWidth,
                Command::SortAscending
            ]
        );
    }

    #[test]
    fn every_verb_but_paste_special_is_a_command_and_every_bar_command_has_a_label() {
        let mut every = Vec::new();
        for seen in [
            grind_sheet::inspect::cells(&book(), 0, Selection::at(Pos::new(0, 0))),
            grind_sheet::inspect::cells(
                &book(),
                0,
                Selection {
                    anchor: Pos::new(0, 0),
                    active: Pos::new(2, 0),
                },
            ),
        ] {
            every.extend(seen.verbs);
        }
        for verb in every {
            assert_eq!(
                command(verb).is_none(),
                verb == Verb::PasteSpecial,
                "{verb:?}"
            );
        }
        for subject in [Subject::Range, Subject::Columns, Subject::Rows] {
            for verb in [
                Verb::SortAscending,
                Verb::InsertColumns,
                Verb::InsertRows,
                Verb::HideRows,
                Verb::RowHeight,
                Verb::EditChart,
            ] {
                if on_bar(subject, verb) {
                    assert!(!label(command(verb).unwrap()).is_empty(), "{verb:?}");
                }
            }
        }
    }

    #[test]
    fn without_the_icon_font_an_icon_button_is_as_wide_as_its_label() {
        let undo = FIXED[0];
        assert_eq!(width(undo, true), space::CONTROL_H);
        assert!(width(undo, false) > space::CONTROL_H);
    }
}
