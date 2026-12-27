// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The command bar's layout (`doc/native-chrome.md` §4.1): WinUI's `CommandBar` shape, one row of
//! buttons in groups and a `…` at the end that holds whatever the window is too narrow for. Which
//! goes first is each slot's priority, lowest first and the later of two equal ones before the
//! earlier, as a `CommandBar` moves its primary commands into the overflow from the end.

use crate::menu::Command;
use crate::sheet::geom::{Rect, scale};
use crate::strip::{Placed, lay_out as lay_strip};
use crate::theme::space;
use grind_core::tr;

/// How a command is drawn on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// An icon alone, from the system's icon font, or its label where there is none.
    Icon,
    /// A square toggle showing a letter in its own style: B, I, U.
    Letter,
    /// A picker whose face says what the selection is set to: the number format, the font, the
    /// size.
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

pub const fn button(command: Command, look: Look, group: bool, priority: u8) -> Button {
    Button {
        command,
        look,
        group,
        priority,
    }
}

/// What a button says, short as a bar's labels are; the menus keep the long names.
pub fn label(command: Command) -> &'static str {
    match command {
        Command::Save => tr!("Save"),
        Command::Undo => tr!("Undo"),
        Command::Cut => tr!("Cut"),
        Command::Copy => tr!("Copy"),
        Command::Paste => tr!("Paste"),
        Command::Bold => "B",
        Command::Italic => "I",
        Command::Underline => "U",
        Command::Strike => "S",
        Command::SortAscending => tr!("Sort A–Z"),
        Command::SortDescending => tr!("Sort Z–A"),
        Command::ToggleFilter => tr!("Filter"),
        Command::InsertChart => tr!("Chart"),
        Command::MergeCells => tr!("Merge"),
        Command::UnmergeCells => tr!("Unmerge"),
        Command::FormulaToValue => tr!("To Values"),
        Command::InsertCols | Command::InsertRows => tr!("Insert"),
        Command::DeleteCols | Command::DeleteRows | Command::DeleteChart => tr!("Delete"),
        Command::HideColumns | Command::HideRows => tr!("Hide"),
        Command::ColumnWidth => tr!("Width…"),
        Command::RowHeight => tr!("Height…"),
        Command::ChartToBar => tr!("Bar"),
        Command::ChartToLine => tr!("Line"),
        Command::ChartToPie => tr!("Pie"),
        Command::ChartToArea => tr!("Area"),
        Command::RestyleChart => tr!("Edit…"),
        Command::InsertTable => tr!("Table"),
        Command::InsertPicture => tr!("Picture"),
        Command::Bookmark => tr!("Bookmark…"),
        Command::InsertFootnote => tr!("Footnote…"),
        Command::InsertEndnote => tr!("Endnote…"),
        Command::EditNote => tr!("Edit Note…"),
        Command::AltText => tr!("Describe…"),
        Command::Link => tr!("Link…"),
        Command::RemoveLink => tr!("Remove Link"),
        _ => "",
    }
}

/// The command's glyph in Segoe Fluent Icons, which keeps Segoe MDL2 Assets' code points.
pub fn glyph(command: Command) -> Option<char> {
    Some(match command {
        Command::Save => '\u{E74E}',
        Command::Undo => '\u{E7A7}',
        Command::Cut => '\u{E8C6}',
        Command::Copy => '\u{E8C8}',
        Command::Paste => '\u{E77F}',
        Command::SortAscending | Command::SortDescending => '\u{E8CB}',
        Command::ToggleFilter => '\u{E71C}',
        Command::InsertCols | Command::InsertRows => '\u{E710}',
        Command::DeleteCols | Command::DeleteRows | Command::DeleteChart => '\u{E74D}',
        Command::RestyleChart => '\u{E70F}',
        Command::Link => '\u{E71B}',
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
        Look::Picker => match button.command {
            Command::PickFamily => crate::text::geom::PICKER_W,
            Command::PickSize => crate::text::geom::SIZE_W,
            _ => crate::sheet::geom::NUMBER_W,
        },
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

/// One button or picker on the bar, as its owner describes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    /// Its width at 100%.
    pub width: f64,
    /// Whether a new group, and so a separator, starts before it.
    pub group: bool,
    /// Higher stays longer when the window narrows.
    pub priority: u8,
}

/// Where everything went: each slot's place in the order given, `None` for one in the overflow,
/// and the `…` button when anything is.
#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    pub placed: Vec<Option<Placed>>,
    pub more: Option<Rect>,
}

impl Laid {
    /// The slots in the overflow, in their order on the bar.
    pub fn overflow(&self) -> Vec<usize> {
        (0..self.placed.len())
            .filter(|&index| self.placed[index].is_none())
            .collect()
    }

    /// The slot a point is on, or `None`; the `…` button is [`Laid::on_more`].
    pub fn hit(&self, x: f64, y: f64) -> Option<usize> {
        self.placed
            .iter()
            .position(|place| place.is_some_and(|place| place.rect.contains(x, y)))
    }

    pub fn on_more(&self, x: f64, y: f64) -> bool {
        self.more.is_some_and(|more| more.contains(x, y))
    }
}

/// Lay `slots` out on `band` at `dpi`, leaving `trailing` pixels at its end for what sits there
/// whatever the width (a pane's toggle). With `secondary`, the bar has commands only `…` holds, so
/// `…` is there however wide the window is.
pub fn lay_out(band: Rect, dpi: u32, slots: &[Slot], trailing: f64, secondary: bool) -> Laid {
    let room = band.x + band.w - trailing;
    let mut shown: Vec<bool> = vec![true; slots.len()];
    let more_w = scale(space::CONTROL_H, dpi) + scale(space::GROUP, dpi);
    loop {
        let placed = place(band, dpi, slots, &shown);
        let hidden = secondary || shown.iter().any(|on| !on);
        let end = placed
            .iter()
            .flatten()
            .map(|p| p.rect.x + p.rect.w)
            .fold(band.x, f64::max);
        let limit = if hidden { room - more_w } else { room };
        if end <= limit || !shown.contains(&true) {
            let more = hidden.then(|| {
                let h = scale(space::CONTROL_H, dpi).min(band.h);
                Rect {
                    x: (end + scale(space::GAP / 2.0, dpi))
                        .min(room - h)
                        .max(band.x),
                    y: band.y + ((band.h - h) / 2.0).max(0.0),
                    w: h,
                    h,
                }
            });
            return Laid { placed, more };
        }
        // The lowest priority goes first, and of equals the one furthest along the bar.
        let Some(drop) = (0..slots.len())
            .filter(|&index| shown[index])
            .min_by_key(|&index| (slots[index].priority, std::cmp::Reverse(index)))
        else {
            return Laid { placed, more: None };
        };
        shown[drop] = false;
    }
}

/// [`crate::strip::lay_out`] over the slots still shown, the result spread back over all of them.
fn place(band: Rect, dpi: u32, slots: &[Slot], shown: &[bool]) -> Vec<Option<Placed>> {
    let kept: Vec<(f64, bool)> = slots
        .iter()
        .zip(shown)
        .filter(|(_, on)| **on)
        .map(|(slot, _)| (slot.width, slot.group))
        .collect();
    let mut laid = lay_strip(band, dpi, &kept).into_iter();
    shown
        .iter()
        .map(|&on| if on { laid.next() } else { None })
        .collect()
}

#[cfg(windows)]
pub use paint::{Paint, draw};

#[cfg(windows)]
mod paint {
    use windows::Win32::Graphics::Gdi::HDC;

    use super::{Button, Laid, Look, Target, glyph, label};
    use crate::gdi::{self, Font, Selected};
    use crate::menu::Command;
    use crate::sheet::draw::{Align, draw_text};
    use crate::sheet::geom::{Rect, scale};
    use crate::strip;
    use crate::theme::{Interaction, Theme};

    /// What a pane's bar is, to draw it: its band, its buttons and where they went, and the pane's
    /// answers about the selection.
    pub struct Paint<'a> {
        pub band: Rect,
        pub dpi: u32,
        pub theme: Theme,
        pub face: &'a str,
        pub body_px: i32,
        pub buttons: &'a [Button],
        pub laid: &'a Laid,
        pub hover: Option<Target>,
        pub pressed: Option<Target>,
        /// The Details pane's toggle, at the bar's far end, and whether the pane is open.
        pub toggle: Rect,
        pub details_open: bool,
        /// Whether a letter toggle (B, I, U, S) is pressed in.
        pub on: &'a dyn Fn(Command) -> bool,
        /// A picker's face, and whether it says a setting rather than its placeholder.
        pub picker: &'a dyn Fn(Command) -> (String, bool),
    }

    /// The bar: each button at the place `lay_out` gave it, painted by the `crate::strip`
    /// functions, then `…` and the Details toggle. B, I, U and S show what they do in their own
    /// style; an icon comes from the system's icon font, and where there is none the button says
    /// its word.
    pub fn draw(dc: HDC, bar: &Paint) {
        let theme = bar.theme;
        let band = bar.band;
        if band.h <= 0.0 {
            return;
        }
        {
            let (left, top, right, bottom) = band.edges();
            gdi::fill(dc, left, top, right, bottom, theme.backdrop);
        }
        let look = |target: Target| strip::Look {
            theme,
            dpi: bar.dpi,
            state: match (bar.pressed == Some(target), bar.hover == Some(target)) {
                (true, _) => Interaction::Pressed,
                (false, true) => Interaction::Hover,
                (false, false) => Interaction::Rest,
            },
        };
        let icons = gdi::icon_face();
        let icon_px = scale(16.0, bar.dpi).round() as i32;
        let icon_font = icons.map(|face| Font::new(face, icon_px, false));
        let label_font = Font::new(bar.face, bar.body_px, false);
        for (button, place) in bar.buttons.iter().zip(&bar.laid.placed) {
            let Some(place) = place else { continue };
            if let Some(rule) = place.separator {
                strip::separator(dc, rule, theme);
            }
            let rect = place.rect;
            let target = Target::Button(button.command);
            match button.look {
                Look::Letter => {
                    let on = (bar.on)(button.command);
                    strip::button_ground(dc, rect, look(target), on, false);
                    let ink = if on { theme.accent } else { theme.text };
                    let font = Font::styled(
                        bar.face,
                        bar.body_px,
                        button.command == Command::Bold,
                        button.command == Command::Italic,
                        button.command == Command::Underline,
                        button.command == Command::Strike,
                    );
                    strip::label(dc, rect, label(button.command), &font, ink);
                }
                Look::Picker => {
                    let (face, set) = (bar.picker)(button.command);
                    strip::picker(dc, rect, look(target), &face, set);
                }
                Look::Icon | Look::Labelled => {
                    strip::button_ground(dc, rect, look(target), false, false);
                    let glyph = icon_font.as_ref().zip(glyph(button.command));
                    let word = label(button.command);
                    match (glyph, button.look) {
                        (Some((font, glyph)), Look::Icon) => {
                            strip::label(dc, rect, &glyph.to_string(), font, theme.text);
                        }
                        (Some((font, glyph)), _) => {
                            let icon_w = scale(28.0, bar.dpi);
                            let icon = Rect { w: icon_w, ..rect };
                            strip::label(dc, icon, &glyph.to_string(), font, theme.text);
                            let (_, top, right, bottom) = rect.edges();
                            let _font = Selected::font(dc, &label_font);
                            draw_text(
                                dc,
                                word,
                                (rect.x + icon_w).round() as i32,
                                top,
                                right,
                                bottom,
                                Align::Left,
                                theme.text,
                                0.0,
                            );
                        }
                        (None, _) => strip::label(dc, rect, word, &label_font, theme.text),
                    }
                }
            }
        }
        if let Some(more) = bar.laid.more {
            strip::button_ground(dc, more, look(Target::More), false, false);
            match &icon_font {
                Some(font) => strip::label(dc, more, "\u{E712}", font, theme.text),
                None => strip::label(dc, more, "\u{2026}", &label_font, theme.text),
            }
        }
        // The Details pane's toggle, held in while the pane is open: DockRight, a pane on the
        // right, or a letter where there is no icon font.
        let open = bar.details_open;
        strip::button_ground(dc, bar.toggle, look(Target::Details), open, false);
        let ink = if open { theme.accent } else { theme.text };
        match &icon_font {
            Some(font) => strip::label(dc, bar.toggle, "\u{E90D}", font, ink),
            None => strip::label(dc, bar.toggle, "D", &label_font, ink),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn band(w: f64) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            w,
            h: 48.0,
        }
    }

    const SLOTS: [Slot; 5] = [
        Slot {
            width: 32.0,
            group: false,
            priority: 9,
        },
        Slot {
            width: 32.0,
            group: false,
            priority: 9,
        },
        Slot {
            width: 80.0,
            group: true,
            priority: 5,
        },
        Slot {
            width: 80.0,
            group: false,
            priority: 5,
        },
        Slot {
            width: 96.0,
            group: true,
            priority: 1,
        },
    ];

    #[test]
    fn everything_fits_on_a_wide_window_and_there_is_no_overflow() {
        let laid = lay_out(band(1000.0), 96, &SLOTS, 0.0, false);
        assert!(laid.placed.iter().all(Option::is_some));
        assert_eq!(laid.more, None);
        assert_eq!(laid.overflow(), Vec::<usize>::new());
    }

    #[test]
    fn a_narrow_window_sends_the_lowest_priority_and_then_the_last_of_equals_to_the_overflow() {
        let full = lay_out(band(1000.0), 96, &SLOTS, 0.0, false);
        let end = full.placed[4].unwrap().rect;
        let laid = lay_out(band(end.x + end.w - 1.0), 96, &SLOTS, 0.0, false);
        assert_eq!(laid.overflow(), [4]);
        let more = laid.more.unwrap();
        let last = laid.placed[3].unwrap().rect;
        assert!(more.x >= last.x + last.w, "{more:?} after {last:?}");
        assert!(more.x + more.w <= end.x + end.w);
        // Narrower still: the two equals go last-first, and the leading pair stays.
        let laid = lay_out(band(220.0), 96, &SLOTS, 0.0, false);
        assert_eq!(laid.overflow(), [3, 4]);
        let laid = lay_out(band(150.0), 96, &SLOTS, 0.0, false);
        assert_eq!(laid.overflow(), [2, 3, 4]);
        assert!(laid.placed[0].is_some() && laid.placed[1].is_some());
    }

    #[test]
    fn the_trailing_room_is_kept_free() {
        let full = lay_out(band(1000.0), 96, &SLOTS, 0.0, false);
        let end = full.placed[4].unwrap().rect;
        let width = end.x + end.w + 10.0;
        assert_eq!(lay_out(band(width), 96, &SLOTS, 0.0, false).more, None);
        assert_eq!(
            lay_out(band(width), 96, &SLOTS, 40.0, false).overflow(),
            [4]
        );
    }

    #[test]
    fn a_point_finds_its_slot_or_the_more_button() {
        let laid = lay_out(band(200.0), 96, &SLOTS, 0.0, false);
        let first = laid.placed[0].unwrap().rect;
        assert_eq!(laid.hit(first.x + 1.0, first.y + 1.0), Some(0));
        let more = laid.more.unwrap();
        assert!(laid.on_more(more.x + 1.0, more.y + 1.0));
        assert_eq!(laid.hit(more.x + 1.0, more.y + 1.0), None);
    }

    #[test]
    fn without_the_icon_font_an_icon_button_is_as_wide_as_its_label() {
        let undo = button(Command::Undo, Look::Icon, false, 9);
        assert_eq!(width(undo, true), space::CONTROL_H);
        assert!(width(undo, false) > space::CONTROL_H);
    }

    #[test]
    fn a_bar_with_secondary_commands_always_has_its_more_button() {
        let laid = lay_out(band(1000.0), 96, &SLOTS, 0.0, true);
        assert!(laid.placed.iter().all(Option::is_some));
        let more = laid.more.unwrap();
        let last = laid.placed[4].unwrap().rect;
        assert!(more.x > last.x + last.w);
    }
}
