// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Every colour the document view draws, resolved from the running theme in one place. **Nothing
//! here is a literal**: a custom-drawn widget that picks its own colours stays white in a dark
//! theme. Rebuilt on every style change.
//!
//! `lookup_color` is deprecated in GTK 4.10 with no replacement, and is the only way to read a
//! named theme colour; it is called here alone, with fallbacks. The one exception is the paper:
//! a page is white in either theme (`doc/page-model.md` decision 5), so what is drawn on it
//! is read against white.

use libadwaita::gtk;
use libadwaita::prelude::*;

use gtk::gdk;

const BLACK: gdk::RGBA = gdk::RGBA::BLACK;
const WHITE: gdk::RGBA = gdk::RGBA::WHITE;

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    /// The view's own ground, which the desk is drawn over.
    pub background: gdk::RGBA,
    /// The desk the pages lie on, laid over `background`.
    pub desk: gdk::RGBA,
    /// A page's shadow on the desk.
    pub shadow: gdk::RGBA,
    /// Marks on the paper that the document does not contain — a bookmark's name.
    pub on_paper: gdk::RGBA,
    /// The text itself.
    pub foreground: gdk::RGBA,
    /// Anything the shell draws that the document does not contain — a list's bullet.
    pub dim: gdk::RGBA,
    /// The caret.
    pub accent: gdk::RGBA,
    /// The band behind selected text.
    pub selection: gdk::RGBA,
    /// A misspelt word's wavy underline — the theme's own error colour, the red libadwaita
    /// uses for a field that will not take what was typed.
    pub misspelt: gdk::RGBA,
    /// A grammar or punctuation finding's wavy underline — the theme's accent, blue by default,
    /// so it is never mistaken for spelling's red (`doc/grammar.md` decision 2).
    pub grammar: gdk::RGBA,
    /// Every find hit in view, quieter than the selection the current one is.
    pub found: gdk::RGBA,
}

impl Palette {
    /// Read the palette out of `widget`'s current style.
    pub fn of(widget: &impl IsA<gtk::Widget>) -> Self {
        let widget = widget.as_ref();
        let foreground = named(widget, "view_fg_color")
            .or_else(|| named(widget, "theme_fg_color"))
            .unwrap_or(BLACK);
        let accent = named(widget, "accent_color")
            .or_else(|| named(widget, "theme_selected_bg_color"))
            .unwrap_or(foreground);
        Palette {
            background: named(widget, "view_bg_color")
                .or_else(|| named(widget, "theme_base_color"))
                .unwrap_or(WHITE),
            desk: with_alpha(foreground, 0.08),
            shadow: with_alpha(BLACK, 0.3),
            on_paper: with_alpha(BLACK, 0.55),
            foreground,
            dim: with_alpha(foreground, 0.55),
            accent,
            selection: with_alpha(accent, 0.35),
            misspelt: named(widget, "error_color").unwrap_or(gdk::RGBA::new(0.88, 0.11, 0.14, 1.0)),
            grammar: accent,
            found: with_alpha(accent, 0.15),
        }
    }

    /// What the code view is painted with.
    pub fn inks(&self) -> crate::code::Inks {
        crate::code::Inks {
            foreground: self.foreground,
            accent: self.accent,
            comment: self.dim,
            current: self.selection,
        }
    }
}

/// Whether an announcement from `widget` reaches anybody. GTK's fallback accessibility context —
/// used with no AT-SPI bus, as in a container, a VM or a minimal session — has no `announce` hook
/// and `gtk_accessible_announce` calls it anyway, a jump to address zero (measured on GTK 4.18
/// under Xvfb). With `GTK_A11Y=none` there is no context at all, which the generated binding
/// asserts against. The raw call is the one spelling that can say "none".
#[expect(unsafe_code, reason = "the safe binding cannot return no context")]
pub fn heard(widget: &impl IsA<gtk::Accessible>) -> bool {
    use gtk::glib::translate::{ToGlibPtr, from_glib_full};
    // SAFETY: the call is transfer-full and documented to return NULL when accessibility is off;
    // `from_glib_full` into an `Option` takes the reference and maps NULL to `None`.
    let context: Option<gtk::ATContext> = unsafe {
        from_glib_full(gtk::ffi::gtk_accessible_get_at_context(
            widget.as_ref().to_glib_none().0,
        ))
    };
    context.is_some_and(|context| context.type_().name() != "GtkTestATContext")
}

#[expect(
    deprecated,
    reason = "the only way to read a named theme colour; GTK has no replacement"
)]
fn named(widget: &gtk::Widget, name: &str) -> Option<gdk::RGBA> {
    widget.style_context().lookup_color(name)
}

pub fn with_alpha(color: gdk::RGBA, alpha: f32) -> gdk::RGBA {
    gdk::RGBA::new(color.red(), color.green(), color.blue(), alpha)
}
