// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Taking hold of a framed object — a chart on a sheet, a picture on a page: which handle is
//! under the pointer, and where a drag of it puts the frame (`doc/chart-handling.md`). All
//! arithmetic is in the shell's unit, with no toolkit.

/// A frame in the shell's own unit: its top-left corner and its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Frame {
    #[must_use]
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Frame { x, y, w, h }
    }

    #[must_use]
    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    #[must_use]
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

/// Which part of a frame the pointer has: its body, or one of its eight handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Grip {
    /// Anywhere inside the frame that is not a handle — a drag here moves what it frames.
    Body,
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
}

impl Grip {
    /// The eight handles, clockwise from the top-left corner — the order they are drawn in.
    pub const HANDLES: [Grip; 8] = [
        Grip::NorthWest,
        Grip::North,
        Grip::NorthEast,
        Grip::East,
        Grip::SouthEast,
        Grip::South,
        Grip::SouthWest,
        Grip::West,
    ];

    /// Which edges a drag of this grip moves: (left, top, right, bottom).
    fn edges(self) -> (bool, bool, bool, bool) {
        match self {
            Grip::Body => (true, true, true, true),
            Grip::North => (false, true, false, false),
            Grip::NorthEast => (false, true, true, false),
            Grip::East => (false, false, true, false),
            Grip::SouthEast => (false, false, true, true),
            Grip::South => (false, false, false, true),
            Grip::SouthWest => (true, false, false, true),
            Grip::West => (true, false, false, false),
            Grip::NorthWest => (true, true, false, false),
        }
    }

    /// Whether the grip is one of the four corners — the handles Shift keeps proportions on.
    #[must_use]
    pub fn is_corner(self) -> bool {
        matches!(
            self,
            Grip::NorthEast | Grip::SouthEast | Grip::SouthWest | Grip::NorthWest
        )
    }

    /// The pointer this grip shows, as a CSS cursor name, which each shell maps to its own.
    #[must_use]
    pub fn cursor(self) -> &'static str {
        match self {
            Grip::Body => "move",
            Grip::North | Grip::South => "ns-resize",
            Grip::East | Grip::West => "ew-resize",
            Grip::NorthEast | Grip::SouthWest => "nesw-resize",
            Grip::NorthWest | Grip::SouthEast => "nwse-resize",
        }
    }

    /// The handle's centre on `frame`.
    fn centre(self, frame: &Frame) -> (f64, f64) {
        let (cx, cy) = (frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
        match self {
            Grip::Body => (cx, cy),
            Grip::North => (cx, frame.y),
            Grip::NorthEast => (frame.right(), frame.y),
            Grip::East => (frame.right(), cy),
            Grip::SouthEast => (frame.right(), frame.bottom()),
            Grip::South => (cx, frame.bottom()),
            Grip::SouthWest => (frame.x, frame.bottom()),
            Grip::West => (frame.x, cy),
            Grip::NorthWest => (frame.x, frame.y),
        }
    }
}

/// The rules' numbers and arithmetic, as `Frame`'s own.
impl Frame {
    /// How big a handle is drawn, in CSS pixels at 1×; a shell scales it.
    pub const HANDLE: f64 = 9.0;

    /// How far past its square a handle still answers the pointer.
    pub const HANDLE_SLOP: f64 = 4.0;

    /// The smallest a resize makes a frame, in CSS pixels at 1× — large enough that its handles never
    /// overlap.
    pub const MIN_SIZE: f64 = 32.0;

    /// Below this movement, in CSS pixels at 1×, a press and release is a click that selects.
    pub const CLICK_SLOP: f64 = 4.0;

    /// Every handle's square on `frame`, `size` across, centred on its edge or corner so
    /// half of it sits outside it.
    #[must_use]
    pub fn handles(&self, size: f64) -> [(Grip, Frame); 8] {
        let frame = self;
        Grip::HANDLES.map(|grip| {
            let (cx, cy) = grip.centre(frame);
            (
                grip,
                Frame::new(cx - size / 2.0, cy - size / 2.0, size, size),
            )
        })
    }

    /// What the point `(x, y)` has of `frame`: a handle when `selected`, its body when
    /// inside it, or nothing. `size` and `slop` are [`Frame::HANDLE`] and [`Frame::HANDLE_SLOP`] in the shell's
    /// unit.
    #[must_use]
    pub fn grip_at(&self, selected: bool, x: f64, y: f64, size: f64, slop: f64) -> Option<Grip> {
        let frame = self;
        if selected {
            let reach = size / 2.0 + slop;
            // Corners first: where a corner and an edge handle overlap, the corner is more useful.
            let mut order = Grip::HANDLES;
            order.sort_by_key(|grip| !grip.is_corner());
            for grip in order {
                let (cx, cy) = grip.centre(frame);
                if (x - cx).abs() <= reach && (y - cy).abs() <= reach {
                    return Some(grip);
                }
            }
        }
        frame.contains(x, y).then_some(Grip::Body)
    }

    /// Which of several frames the point has, topmost (last in document order) first, with the grip.
    /// The `selected` one is asked first, since its handles reach outside its frame.
    #[must_use]
    pub fn hit(
        frames: &[Option<Frame>],
        selected: Option<usize>,
        x: f64,
        y: f64,
        size: f64,
        slop: f64,
    ) -> Option<(usize, Grip)> {
        if let Some(index) = selected
            && let Some(Some(frame)) = frames.get(index)
            && let Some(grip) = frame.grip_at(true, x, y, size, slop)
            && grip != Grip::Body
        {
            return Some((index, grip));
        }
        frames.iter().enumerate().rev().find_map(|(index, frame)| {
            let frame = frame.as_ref()?;
            frame.contains(x, y).then_some((index, Grip::Body))
        })
    }

    /// Where a drag of `grip` by `(dx, dy)` puts a frame that started at `start`. The body moves the
    /// frame; a handle moves its own edges, never shrinking it below `min` (the dragged edge
    /// stops). With `keep_ratio` a corner keeps the proportions, following the axis the pointer moved
    /// further along.
    #[must_use]
    pub fn dragged(&self, grip: Grip, dx: f64, dy: f64, min: f64, keep_ratio: bool) -> Frame {
        let start = self;
        if grip == Grip::Body {
            return Frame::new(start.x + dx, start.y + dy, start.w, start.h);
        }
        let (left, top, right, bottom) = grip.edges();
        let mut w = start.w
            + match (left, right) {
                (true, _) => -dx,
                (_, true) => dx,
                _ => 0.0,
            };
        let mut h = start.h
            + match (top, bottom) {
                (true, _) => -dy,
                (_, true) => dy,
                _ => 0.0,
            };
        if keep_ratio && grip.is_corner() && start.w > 0.0 && start.h > 0.0 {
            let ratio = start.w / start.h;
            // The axis the pointer moved further along (relative to the frame's size) leads.
            if (w / start.w - 1.0).abs() >= (h / start.h - 1.0).abs() {
                h = w / ratio;
            } else {
                w = h * ratio;
            }
            if w < min || h < min {
                let scale = (min / w).max(min / h);
                w *= scale;
                h *= scale;
            }
        }
        let w = w.max(min);
        let h = h.max(min);
        let x = if left { start.right() - w } else { start.x };
        let y = if top { start.bottom() - h } else { start.y };
        Frame::new(x, y, w, h)
    }

    /// Whether a drag of this far is a move at all, or a click that selects.
    #[must_use]
    pub fn is_click(dx: f64, dy: f64, slop: f64) -> bool {
        dx.abs() < slop && dy.abs() < slop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Frame {
        Frame::new(100.0, 100.0, 200.0, 100.0)
    }

    #[test]
    fn an_unselected_chart_has_only_a_body() {
        let f = frame();
        assert_eq!(
            Frame::grip_at(&f, false, 150.0, 150.0, 9.0, 4.0),
            Some(Grip::Body)
        );
        // Its corner, just outside, is nothing until it is selected.
        assert_eq!(Frame::grip_at(&f, false, 302.0, 202.0, 9.0, 4.0), None);
        assert_eq!(
            Frame::grip_at(&f, true, 302.0, 202.0, 9.0, 4.0),
            Some(Grip::SouthEast)
        );
    }

    #[test]
    fn every_handle_is_found_where_it_is_drawn() {
        let f = frame();
        for (grip, square) in Frame::handles(&f, 9.0) {
            let (x, y) = (square.x + square.w / 2.0, square.y + square.h / 2.0);
            assert_eq!(
                Frame::grip_at(&f, true, x, y, 9.0, 4.0),
                Some(grip),
                "{grip:?}"
            );
            assert!((square.w - 9.0).abs() < 1e-9);
        }
    }

    #[test]
    fn a_handle_resizes_from_its_own_edge_and_holds_the_other() {
        let f = frame();
        let east = Frame::dragged(&f, Grip::East, 50.0, 30.0, 32.0, false);
        assert_eq!(
            east,
            Frame::new(100.0, 100.0, 250.0, 100.0),
            "only the width"
        );
        let west = Frame::dragged(&f, Grip::West, 50.0, 0.0, 32.0, false);
        assert_eq!(
            west,
            Frame::new(150.0, 100.0, 150.0, 100.0),
            "the right edge held"
        );
        let nw = Frame::dragged(&f, Grip::NorthWest, -20.0, -10.0, 32.0, false);
        assert_eq!(nw, Frame::new(80.0, 90.0, 220.0, 110.0));
        let moved = Frame::dragged(&f, Grip::Body, -30.0, 5.0, 32.0, false);
        assert_eq!(moved, Frame::new(70.0, 105.0, 200.0, 100.0));
    }

    #[test]
    fn a_resize_stops_at_the_smallest_size_without_moving_the_far_edge() {
        let f = frame();
        let crushed = Frame::dragged(&f, Grip::West, 500.0, 0.0, 32.0, false);
        assert_eq!(crushed.w, 32.0);
        assert_eq!(crushed.right(), f.right(), "the right edge never moves");
        let flat = Frame::dragged(&f, Grip::South, 0.0, -500.0, 32.0, false);
        assert_eq!((flat.y, flat.h), (100.0, 32.0));
    }

    #[test]
    fn shift_on_a_corner_keeps_the_proportions() {
        let f = frame();
        let wider = Frame::dragged(&f, Grip::SouthEast, 100.0, 0.0, 32.0, true);
        assert_eq!((wider.w, wider.h), (300.0, 150.0));
        let nw = Frame::dragged(&f, Grip::NorthWest, 0.0, -50.0, 32.0, true);
        assert_eq!((nw.w, nw.h), (300.0, 150.0));
        assert_eq!((nw.right(), nw.bottom()), (f.right(), f.bottom()));
        // An edge has nothing to keep in proportion.
        assert_eq!(
            Frame::dragged(&f, Grip::East, 100.0, 0.0, 32.0, true).h,
            100.0
        );
    }

    #[test]
    fn the_selected_charts_handles_answer_before_any_body() {
        let a = Some(Frame::new(0.0, 0.0, 100.0, 100.0));
        let b = Some(Frame::new(98.0, 0.0, 100.0, 100.0));
        // On the shared edge, b is on top — until a is selected and its handle is there.
        assert_eq!(
            Frame::hit(&[a, b], None, 99.0, 50.0, 9.0, 4.0),
            Some((1, Grip::Body))
        );
        assert_eq!(
            Frame::hit(&[a, b], Some(0), 99.0, 50.0, 9.0, 4.0),
            Some((0, Grip::East))
        );
        assert_eq!(Frame::hit(&[a, None, b], None, 500.0, 50.0, 9.0, 4.0), None);
    }

    #[test]
    fn a_small_movement_is_a_click() {
        assert!(Frame::is_click(2.0, -3.0, Frame::CLICK_SLOP));
        assert!(!Frame::is_click(5.0, 0.0, Frame::CLICK_SLOP));
    }

    #[test]
    fn a_frame_holds_its_left_and_top_edges_and_not_its_right_and_bottom() {
        let f = frame();
        assert!(f.contains(100.0, 100.0));
        assert!(!f.contains(300.0, 150.0));
        assert!(!f.contains(150.0, 200.0));
        assert!(!f.contains(99.9, 150.0));
    }

    #[test]
    fn each_handle_is_centred_on_its_edge_or_corner() {
        let squares = frame()
            .handles(10.0)
            .map(|(_, square)| (square.x, square.y));
        assert_eq!(
            squares,
            [
                (95.0, 95.0),
                (195.0, 95.0),
                (295.0, 95.0),
                (295.0, 145.0),
                (295.0, 195.0),
                (195.0, 195.0),
                (95.0, 195.0),
                (95.0, 145.0),
            ]
        );
    }

    /// Half the handle and the slop, and not a hair more; where two handles reach, the corner.
    #[test]
    fn a_handle_reaches_exactly_its_half_and_the_slop() {
        let f = frame();
        let at = |x, y| f.grip_at(true, x, y, 9.0, 4.0);
        assert_eq!(at(200.0 + 8.5, 100.0 - 8.5), Some(Grip::North));
        assert_eq!(at(200.0, 100.0 - 8.6), None);
        assert_eq!(at(200.0 + 8.6, 120.0), Some(Grip::Body));
        let small = Frame::new(0.0, 0.0, 10.0, 10.0);
        assert_eq!(
            small.grip_at(true, 3.0, 0.0, 9.0, 4.0),
            Some(Grip::NorthWest)
        );
    }

    /// A frame with no width or no height has no proportions to keep.
    #[test]
    fn a_frame_of_no_size_resizes_freely() {
        for start in [
            Frame::new(0.0, 0.0, 0.0, 100.0),
            Frame::new(0.0, 0.0, 100.0, 0.0),
        ] {
            let resized = start.dragged(Grip::SouthEast, 10.0, 10.0, 32.0, true);
            assert_eq!(
                (resized.w, resized.h),
                ((start.w + 10.0).max(32.0), (start.h + 10.0).max(32.0))
            );
        }
    }

    /// Kept in proportion, a corner stops where the first side reaches the smallest size.
    #[test]
    fn a_proportional_resize_stops_at_the_smallest_size_on_either_side() {
        let wide = frame();
        let both = wide.dragged(Grip::SouthEast, -190.0, 0.0, 32.0, true);
        assert_eq!((both.w, both.h), (64.0, 32.0));
        let height = wide.dragged(Grip::SouthEast, -150.0, 0.0, 32.0, true);
        assert_eq!((height.w, height.h), (64.0, 32.0));
        let tall = Frame::new(0.0, 0.0, 100.0, 200.0);
        let width = tall.dragged(Grip::SouthEast, -80.0, 0.0, 32.0, true);
        assert_eq!((width.w, width.h), (32.0, 64.0));
    }

    #[test]
    fn a_movement_of_the_slop_itself_is_a_drag() {
        assert!(!Frame::is_click(4.0, 0.0, 4.0));
        assert!(!Frame::is_click(0.0, -4.0, 4.0));
    }

    #[test]
    fn every_grip_has_a_cursor() {
        assert_eq!(Grip::Body.cursor(), "move");
        for grip in Grip::HANDLES {
            assert!(grip.cursor().ends_with("-resize"), "{grip:?}");
        }
    }
}
