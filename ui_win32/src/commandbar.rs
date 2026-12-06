// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The command bar's layout (`doc/native-chrome.md` §4.1): WinUI's `CommandBar` shape, one row of
//! buttons in groups and a `…` at the end that holds whatever the window is too narrow for. Which
//! goes first is each slot's priority, lowest first and the later of two equal ones before the
//! earlier, as a `CommandBar` moves its primary commands into the overflow from the end.

use crate::sheet::geom::{Rect, scale};
use crate::strip::{Placed, lay_out as lay_strip};
use crate::theme::space;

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
    fn a_bar_with_secondary_commands_always_has_its_more_button() {
        let laid = lay_out(band(1000.0), 96, &SLOTS, 0.0, true);
        assert!(laid.placed.iter().all(Option::is_some));
        let more = laid.more.unwrap();
        let last = laid.placed[4].unwrap().rect;
        assert!(more.x > last.x + last.w);
    }
}
