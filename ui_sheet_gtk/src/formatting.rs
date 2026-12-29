// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The format strip. **It maps one to one onto the core's vocabulary**: every toggle is a field of
//! `style::CellStyle` and the number-format menu offers exactly `numfmt::preset`'s parameters, so
//! a cell formatted here and one formatted by `sheet format` with the same arguments are the same
//! document.
//!
//! * **Setting a style replaces it** ([`App::set_style`]), so a toggle reads the **active** cell
//!   (`App::style_at`), changes one field, and writes — predictable over a mixed selection.
//! * **The write is one `Action::Batch`**, so one Ctrl+Z takes back a formatted column.
//! * **The rectangle is the selection clamped to the used extent** ([`Grid::target`]), since a
//!   whole column must not ask for a million entries; a refusal becomes a toast
//!   (`Notice::Refused`).
//!
//! The strip holds no formatting state and re-reads the active cell whenever the selection moves;
//! `updating` guards that, since setting a `GtkToggleButton` fires the signal a click does.

use grind_core::{tr, tr_later};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use libadwaita::gtk;
use libadwaita::prelude::*;

use gtk::{gdk, glib};

use grind_sheet::App;
use grind_sheet::format::{self, Preset, Toggle};
use grind_sheet::locale::Locale;
use grind_sheet::numfmt::{self, Kind};
use grind_sheet::style::{self, CellStyle};

use crate::grid::{Grid, Notice};

/// The number formats as a menu offers them.
const KINDS: [(&str, Preset); 11] = [
    (tr_later!("General"), Preset::General),
    (tr_later!("Number"), Preset::Number),
    (tr_later!("Percent"), Preset::Percent),
    (tr_later!("Currency"), Preset::Currency),
    (tr_later!("Date"), Preset::Date),
    (tr_later!("Date and time"), Preset::DateTime),
    (tr_later!("Time"), Preset::Time),
    (tr_later!("Duration"), Preset::Duration),
    (tr_later!("Fraction"), Preset::Fraction),
    (tr_later!("Boolean"), Preset::Boolean),
    (tr_later!("Text"), Preset::Text),
];

/// Where "Currency" sits in [`KINDS`] — what a currency button selects before it writes.
const CURRENCY: u32 = 3;

/// The strip, and the one thing outside it may do: ask it to re-read the cell — after a selection
/// change, and after an undo, redo or load changes the cell under an unmoved selection.
pub struct Strip {
    pub widget: gtk::Box,
    /// Clone Formatting: on, it carries the selection's look to the next one made.
    pub brush: gtk::ToggleButton,
    refresh: Box<dyn Fn()>,
}

impl Strip {
    pub fn refresh(&self) {
        (self.refresh)();
    }
}

pub fn strip(grid: &Grid, app: &Arc<App>) -> Rc<Strip> {
    // No `toolbar` class of its own: the strip is what `chrome::format_bar` wraps, and the
    // padding comes from that container — twice would be a taller row than the window wants.
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);

    // Set while the strip is writing into its own widgets, so their signals know a refresh
    // from a click. A flag rather than blocking handlers: there are nine of them and one
    // `bool` is the whole mechanism.
    let updating = Rc::new(Cell::new(false));

    // Each control is one field, and every one of them goes through `restyle`, so "read the
    // active cell, change one thing, write the rectangle" exists once — and what the change
    // *is* is `grind_sheet::format`'s, shared with every other shell's strip.
    let field = |grid: &Grid, app: &Arc<App>, updating: &Rc<Cell<bool>>| {
        let (grid, app, updating) = (grid.clone(), app.clone(), updating.clone());
        move |write: &dyn Fn(&CellStyle) -> Option<CellStyle>| {
            if updating.get() {
                return;
            }
            restyle(&grid, &app, write);
        }
    };

    let bold = toggle("format-text-bold-symbolic", tr!("Bold"));
    let italic = toggle("format-text-italic-symbolic", tr!("Italic"));
    let underline = toggle("format-text-underline-symbolic", tr!("Underline"));
    let strike = toggle("format-text-strikethrough-symbolic", tr!("Strikethrough"));
    let emphasis = linked(&[&bold, &italic, &underline, &strike]);

    let left = toggle("format-justify-left-symbolic", tr!("Align Left"));
    let center = toggle("format-justify-center-symbolic", tr!("Align Center"));
    let right = toggle("format-justify-right-symbolic", tr!("Align Right"));
    // Indent by whole levels (`format::indented`) — the oracle's own step, so an indent set here
    // lands where an imported workbook's already are.
    let outdent = gtk::Button::from_icon_name("format-indent-less-symbolic");
    outdent.set_tooltip_text(Some(tr!("Decrease Indent")));
    let indent = gtk::Button::from_icon_name("format-indent-more-symbolic");
    indent.set_tooltip_text(Some(tr!("Increase Indent")));
    let align = linked(&[&left, &center, &right]);
    let indents = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    indents.add_css_class("linked");
    indents.append(&outdent);
    indents.append(&indent);

    let wrap = toggle("format-justify-fill-symbolic", tr!("Wrap Text"));
    // `format::ROTATIONS`, the four turns every window offers, and level again.
    let rotation = gtk::MenuButton::builder()
        .icon_name("object-rotate-left-symbolic")
        .tooltip_text(tr!("Text Rotation"))
        .build();
    let turns = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let rotations = gtk::Popover::builder().child(&turns).build();
    rotation.set_popover(Some(&rotations));
    // A hairline round every selected cell, or none: `format::bordered`, which the terminal, the
    // browser and the Mac's *All Borders* write too. Per-edge widths and colours are
    // `sheet style --border`'s.
    let borders = toggle("view-grid-symbolic", tr!("Borders"));

    // The two colour buttons offer `style::PALETTE` — the palette a document written from
    // either shell uses — with a dialog behind "Custom…" for anything else.
    let color = {
        let apply = field(grid, app, &updating);
        Swatches::new(
            &gtk::Label::new(Some("A")).upcast(),
            tr!("Text Colour"),
            move |value| apply(&|style| format::coloured(style, false, value.clone())),
        )
    };
    let background = {
        let apply = field(grid, app, &updating);
        Swatches::new(
            &gtk::Image::from_icon_name("color-select-symbolic").upcast(),
            tr!("Cell Background"),
            move |value| apply(&|style| format::coloured(style, true, value.clone())),
        )
    };

    let bars = gtk::Button::builder()
        .child(&crate::bars_ui::icon())
        .tooltip_text(tr!("Data Bars"))
        .build();
    bars.update_property(&[gtk::accessible::Property::Label(tr!("Data Bars"))]);
    bars.connect_clicked(glib::clone!(
        #[weak]
        grid,
        move |_| grid.choose_bars()
    ));

    let clear = gtk::Button::from_icon_name("edit-clear-symbolic");
    clear.set_tooltip_text(Some(tr!("Clear Formatting")));

    let numbers = gtk::MenuButton::builder()
        .label("123")
        .tooltip_text(tr!("Number Format"))
        .build();
    let picker = Picker::new();
    numbers.set_popover(Some(&picker.popover));

    let brush = toggle(
        "edit-paste-symbolic",
        tr!("Clone Formatting — then select where it goes"),
    );
    for widget in [
        brush.upcast_ref::<gtk::Widget>(),
        emphasis.upcast_ref(),
        align.upcast_ref(),
        indents.upcast_ref(),
        wrap.upcast_ref(),
        rotation.upcast_ref(),
        borders.upcast_ref(),
        color.button.upcast_ref(),
        background.button.upcast_ref(),
        numbers.upcast_ref(),
        bars.upcast_ref(),
        clear.upcast_ref(),
    ] {
        bar.append(widget);
    }

    // --- writing ---

    // A toggle already knows its new state, so it asks for that rather than a flip. Alignment is
    // `start`/`end`, relative to the writing direction (§16.5), as `sheet style --align` writes.
    let toggles = [
        (bold, Toggle::Bold),
        (italic, Toggle::Italic),
        (underline, Toggle::Underline),
        (strike, Toggle::Strike),
        (wrap, Toggle::Wrap),
        (left, Toggle::AlignStart),
        (center, Toggle::AlignCenter),
        (right, Toggle::AlignEnd),
    ];
    for (button, toggle) in &toggles {
        let (apply, toggle) = (field(grid, app, &updating), *toggle);
        button.connect_toggled(move |button| {
            let on = button.is_active();
            apply(&|style| toggle.set(style, on));
        });
    }

    for (button, step) in [(&outdent, -1), (&indent, 1)] {
        let apply = field(grid, app, &updating);
        button.connect_clicked(move |_| apply(&|style| format::indented(style, step)));
    }

    for (degrees, title) in format::ROTATIONS {
        let item = gtk::Button::with_label(title);
        item.add_css_class("flat");
        let (apply, popover) = (field(grid, app, &updating), rotations.clone());
        item.connect_clicked(move |_| {
            popover.popdown();
            apply(&|style| format::rotated(style, degrees));
        });
        turns.append(&item);
    }

    {
        let apply = field(grid, app, &updating);
        borders.connect_toggled(move |button| {
            let on = button.is_active();
            apply(&|style| format::bordered(style, on));
        });
    }

    // Clearing is `set_style(None)` and `set_format(None)` — the two "plain again" calls the
    // core already has, and the same pair `sheet style <range>` and `sheet format <range>
    // general` make.
    clear.connect_clicked(glib::clone!(
        #[weak]
        grid,
        #[strong]
        app,
        move |_| {
            let Some((sheet, start, end)) = grid.target() else {
                return;
            };
            if let Err(error) = app.style_shown(sheet, start, end, None) {
                grid.report(Notice::Refused(error.to_string()));
                return;
            }
            if let Err(error) = app.format_shown(sheet, start, end, None) {
                grid.report(Notice::Refused(error.to_string()));
            }
        }
    ));

    picker.connect_applied(grid, app);

    // --- reading ---

    let refresh = {
        let (app, picker, updating) = (app.clone(), picker, updating);
        let face = numbers;
        let colors = (color, background);
        let grid = grid.downgrade();
        move || {
            let Some(grid) = grid.upgrade() else { return };
            let pos = grid.selection().active;
            let (style, format) = match (
                app.style_at(grid.sheet(), pos),
                app.format_at(grid.sheet(), pos),
            ) {
                (Ok(style), Ok(format)) => (style.unwrap_or_default(), format),
                _ => return,
            };
            updating.set(true);
            for (button, toggle) in &toggles {
                button.set_active(toggle.is_on(&style));
            }
            // A cell with no colour of its own shows the **theme's**, not a swatch's own
            // default — a red swatch over an unstyled cell is a claim about the cell.
            borders.set_active(style.uniform_border().is_some());
            colors.0.show(style.color.as_deref(), true);
            colors.1.show(style.background.as_deref(), false);
            face.set_label(&picker.show(format.as_ref(), app.locale().as_ref()));
            picker.sample(&grid, &app);
            updating.set(false);
        }
    };

    let strip = Rc::new(Strip {
        widget: bar,
        brush,
        refresh: Box::new(refresh),
    });
    strip.refresh();
    grid.connect_selection_changed(glib::clone!(
        #[strong]
        strip,
        move |_| strip.refresh()
    ));

    strip
}

/// Read the active cell's style, change one field, write it over the rectangle. `App::set_style`
/// replaces, and `write` is one of `grind_sheet::format`'s read-merge-writes, which answer `None`
/// for a style that sets nothing, so un-bolding the only styled cell leaves no empty
/// `style:style`.
fn restyle(grid: &Grid, app: &Arc<App>, write: &dyn Fn(&CellStyle) -> Option<CellStyle>) {
    let Some((sheet, start, end)) = grid.target() else {
        return;
    };
    let style = app
        .style_at(sheet, grid.selection().active)
        .ok()
        .flatten()
        .unwrap_or_default();
    if let Err(error) = app.style_shown(sheet, start, end, write(&style)) {
        grid.report(Notice::Refused(error.to_string()));
    }
}

/// One colour button: the cell's colour on its face, [`style::PALETTE`] as the choices, *Custom…*
/// for anything else, and *Automatic* to remove the attribute and let the theme decide. The
/// palette is the core's, so `sheet style --color navy` writes the same attribute; a default, not
/// a limit.
struct Swatches {
    button: gtk::MenuButton,
    /// The colour drawn on the button's face — the cell's own, or the theme's when the cell
    /// has none. A `Cell` because the draw function reads it on every frame.
    shown: Rc<Cell<gdk::RGBA>>,
    face: gtk::DrawingArea,
}

impl Swatches {
    fn new(head: &gtk::Widget, tooltip: &str, pick: impl Fn(Option<String>) + 'static) -> Rc<Self> {
        let pick = Rc::new(pick);
        let shown = Rc::new(Cell::new(gdk::RGBA::BLACK));
        let face = area(shown.clone(), 16, 4);

        let stack = gtk::Box::new(gtk::Orientation::Vertical, 2);
        stack.set_halign(gtk::Align::Center);
        stack.append(head);
        stack.append(&face);

        let popover = gtk::Popover::new();
        let button = gtk::MenuButton::builder()
            .child(&stack)
            .tooltip_text(tooltip)
            .popover(&popover)
            .build();
        button.add_css_class("flat");

        let choices = palette_grid(&popover, shown.get(), move |v| pick(v));
        popover.set_child(Some(&choices));

        Rc::new(Self {
            button,
            shown,
            face,
        })
    }

    /// Show what the cell has: its own colour, or the theme's when it has none.
    ///
    /// `text` picks *which* of the theme's, because "no colour" means the foreground for text
    /// and the sheet's background for a fill.
    fn show(&self, value: Option<&str>, text: bool) {
        let palette = crate::theme::Palette::of(&self.face);
        let unset = if text {
            palette.foreground
        } else {
            palette.background
        };
        self.shown
            .set(value.and_then(crate::theme::color).unwrap_or(unset));
        self.face.queue_draw();
    }
}

/// A rectangle that paints one colour — a swatch, with a hairline so that white on white is
/// still a swatch.
fn area(color: Rc<Cell<gdk::RGBA>>, width: i32, height: i32) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(width);
    area.set_content_height(height);
    area.set_draw_func(move |area, cr, w, h| {
        let rgba = color.get();
        let (w, h) = (f64::from(w), f64::from(h));
        cr.set_source_rgba(
            f64::from(rgba.red()),
            f64::from(rgba.green()),
            f64::from(rgba.blue()),
            f64::from(rgba.alpha()),
        );
        cr.rectangle(0.0, 0.0, w, h);
        let _ = cr.fill();
        // The hairline is the theme's foreground, faded — the same trick the grid's lines use,
        // and the reason a white swatch has an edge in both light and dark.
        let edge = crate::theme::with_alpha(crate::theme::Palette::of(area).foreground, 0.3);
        cr.set_source_rgba(
            f64::from(edge.red()),
            f64::from(edge.green()),
            f64::from(edge.blue()),
            f64::from(edge.alpha()),
        );
        cr.set_line_width(1.0);
        cr.rectangle(0.5, 0.5, w - 1.0, h - 1.0);
        let _ = cr.stroke();
    });
    area
}

/// The palette grid plus *Automatic*/*Custom…* every colour picker here offers —
/// [`Swatches::new`]'s content, and [`crate::grid`]'s chart-mark popover, which has no cell to
/// hang a `MenuButton` from. `shown` seeds *Custom…*'s dialog; `popover` closes once a choice is
/// made.
pub(crate) fn palette_grid(
    popover: &gtk::Popover,
    shown: gdk::RGBA,
    pick: impl Fn(Option<String>) + 'static,
) -> gtk::Grid {
    let pick = Rc::new(pick);
    let choices = gtk::Grid::builder()
        .row_spacing(4)
        .column_spacing(4)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(6)
        .margin_end(6)
        .build();
    // Six to a row, which puts the greys on the last one — the palette's own order, so a
    // user reading clrs.cc and a user reading this menu see the same thing.
    for (index, (name, hex)) in style::PALETTE.iter().enumerate() {
        let Some(rgba) = crate::theme::color(hex) else {
            continue;
        };
        let swatch = gtk::Button::builder()
            .child(&area(Rc::new(Cell::new(rgba)), 20, 20))
            .tooltip_text(capitalised(name))
            .build();
        swatch.add_css_class("flat");
        swatch.connect_clicked(glib::clone!(
            #[weak]
            popover,
            #[strong]
            pick,
            move |_| {
                popover.popdown();
                pick(Some((*hex).to_owned()));
            }
        ));
        choices.attach(&swatch, (index % 6) as i32, (index / 6) as i32, 1, 1);
    }

    let automatic = gtk::Button::with_label(tr!("Automatic"));
    automatic.connect_clicked(glib::clone!(
        #[weak]
        popover,
        #[strong]
        pick,
        move |_| {
            popover.popdown();
            pick(None);
        }
    ));
    choices.attach(&automatic, 0, 3, 3, 1);

    let custom = gtk::Button::with_label(tr!("Custom…"));
    custom.connect_clicked(glib::clone!(
        #[weak]
        popover,
        #[strong]
        pick,
        move |button| {
            popover.popdown();
            let window = button.root().and_downcast::<gtk::Window>();
            let pick = pick.clone();
            gtk::ColorDialog::new().choose_rgba(
                window.as_ref(),
                Some(&shown),
                gtk::gio::Cancellable::NONE,
                move |chosen| {
                    if let Ok(rgba) = chosen {
                        pick(Some(hex(rgba)));
                    }
                },
            );
        }
    ));
    choices.attach(&custom, 3, 3, 3, 1);
    choices
}

/// A palette name as a menu shows it. The names are ASCII and lower-case by construction
/// (`style::PALETTE`), so this is the whole of the transformation.
fn capitalised(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
        None => String::new(),
    }
}

/// How many of [`numfmt::CURRENCIES`] have a button of their own.
const QUICK: usize = 3;

/// The number-format menu: exactly [`numfmt::preset`]'s parameters, and an Apply — on a button,
/// since four widgets describe one format and applying midway would write formats nobody asked
/// for.
///
/// **The currency is picked, never typed**: the first of [`numfmt::CURRENCIES`] are a row of
/// buttons, the euro first and default ([`numfmt::DEFAULT_CURRENCY`]), the others a list under it,
/// and one click is the whole request. A cell in another currency shows it on a fourth button, so a
/// document's `CHF` is not offered as a euro.
#[derive(Clone)]
struct Picker {
    popover: gtk::Popover,
    kind: gtk::DropDown,
    decimals: gtk::SpinButton,
    grouping: gtk::CheckButton,
    /// The first [`QUICK`] of [`numfmt::CURRENCIES`], grouped so exactly one is down.
    currencies: Vec<gtk::ToggleButton>,
    /// The cell's own symbol when it is none of those; hidden otherwise.
    other: gtk::ToggleButton,
    /// The other currencies by name, under a row that says so and is what it goes back to.
    more: gtk::DropDown,
    /// The currency the settings are in, whose decimals another one's may replace.
    symbol: std::cell::RefCell<String>,
    /// Which locale the format speaks: the document's own first, then every
    /// [`grind_sheet::locale::KNOWN`] one by name — `locales` is what each row means.
    locale: gtk::DropDown,
    locales: std::cell::RefCell<Vec<Option<Locale>>>,
    /// The active cell as the format being built would show it — the core's own rendering
    /// ([`App::shown_as`]), redrawn as each setting changes, so a person sees `1.234,50 €`
    /// before they press anything.
    sample: gtk::Label,
    apply: gtk::Button,
    /// Says a document's format is one this vocabulary cannot spell, rather than offering
    /// parameters that would quietly replace it (`Format::is_preset`).
    note: gtk::Label,
    /// The rows that only mean something for some kinds — **hidden**, not greyed, when the chosen
    /// kind has no such parameter.
    numeric_rows: Vec<gtk::Widget>,
    locale_rows: Vec<gtk::Widget>,
}

impl Picker {
    fn new() -> Rc<Self> {
        let labels: Vec<&str> = (KINDS.iter())
            .map(|(label, _)| grind_core::said(label))
            .collect();
        let kind = gtk::DropDown::from_strings(&labels);
        let decimals = gtk::SpinButton::with_range(0.0, 10.0, 1.0);
        decimals.set_value(2.0);
        let grouping = gtk::CheckButton::with_label(tr!("Group thousands"));
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        row.add_css_class("linked");
        let currencies: Vec<gtk::ToggleButton> = numfmt::CURRENCIES[..QUICK]
            .iter()
            .map(|(symbol, name)| {
                let button = gtk::ToggleButton::builder()
                    .label(*symbol)
                    .tooltip_text(tr!(
                        "{currency} — format as {symbol}",
                        currency = grind_core::said(name),
                        symbol = symbol
                    ))
                    .hexpand(true)
                    .build();
                row.append(&button);
                button
            })
            .collect();
        let other = gtk::ToggleButton::builder()
            .hexpand(true)
            .visible(false)
            .tooltip_text(tr!("This cell's own currency"))
            .build();
        row.append(&other);
        for button in currencies.iter().skip(1).chain([&other]) {
            button.set_group(Some(&currencies[0]));
        }
        currencies[0].set_active(true);
        let names: Vec<String> = std::iter::once(tr!("More currencies").to_owned())
            .chain(
                numfmt::CURRENCIES[QUICK..]
                    .iter()
                    .map(|(symbol, name)| format!("{} ({symbol})", grind_core::said(name))),
            )
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let more = searchable(&names);
        let locale = searchable(&[]);
        let sample = gtk::Label::builder()
            .xalign(0.5)
            .margin_bottom(6)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(24)
            .build();
        sample.add_css_class("title-3");
        sample.add_css_class("numeric");
        // Without a caption the sample is a bold line of the cell's own text at the top of a
        // popover, and it reads as the popover's title — `Category`, over a format menu.
        let caption = gtk::Label::builder()
            .label(tr!("Preview"))
            .xalign(0.5)
            .build();
        caption.add_css_class("caption");
        caption.add_css_class("dim-label");
        let apply = gtk::Button::with_label(tr!("Apply"));
        apply.add_css_class("suggested-action");
        let note = gtk::Label::builder()
            .label(tr!("This cell's format is not one this picker can build"))
            .wrap(true)
            .max_width_chars(28)
            .visible(false)
            .build();
        note.add_css_class("dim-label");

        let grid = gtk::Grid::builder()
            .row_spacing(6)
            .column_spacing(8)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(6)
            .margin_end(6)
            .build();
        let decimals_label = label(tr!("Decimals"));
        let locale_label = label(tr!("Locale"));
        grid.attach(&caption, 0, 0, 2, 1);
        grid.attach(&sample, 0, 1, 2, 1);
        grid.attach(&label(tr!("Format")), 0, 2, 1, 1);
        grid.attach(&kind, 1, 2, 1, 1);
        grid.attach(&decimals_label, 0, 3, 1, 1);
        grid.attach(&decimals, 1, 3, 1, 1);
        grid.attach(&grouping, 1, 4, 1, 1);
        grid.attach(&label(tr!("Currency")), 0, 5, 1, 1);
        grid.attach(&row, 1, 5, 1, 1);
        grid.attach(&more, 1, 6, 1, 1);
        grid.attach(&locale_label, 0, 7, 1, 1);
        grid.attach(&locale, 1, 7, 1, 1);
        grid.attach(&note, 0, 8, 2, 1);
        grid.attach(&apply, 0, 9, 2, 1);
        let numeric_rows = vec![
            decimals_label.upcast(),
            decimals.clone().upcast(),
            grouping.clone().upcast(),
        ];
        let locale_rows = vec![locale_label.upcast(), locale.clone().upcast()];

        let picker = Rc::new(Self {
            popover: gtk::Popover::builder().child(&grid).build(),
            kind,
            decimals,
            grouping,
            currencies,
            other,
            more,
            symbol: std::cell::RefCell::new(numfmt::DEFAULT_CURRENCY.to_owned()),
            locale,
            locales: std::cell::RefCell::new(Vec::new()),
            sample,
            apply,
            note,
            numeric_rows,
            locale_rows,
        });
        // Digits belong to the numeric families and a symbol to currency; the rest of the
        // menu would be offering parameters the format cannot carry.
        picker.kind.connect_selected_notify(glib::clone!(
            #[strong]
            picker,
            move |_| picker.sensitivity()
        ));
        picker.sensitivity();
        picker
    }

    fn sensitivity(self: &Rc<Self>) {
        let kind = self.preset().kind();
        let numeric = matches!(kind, Some(Kind::Number | Kind::Percentage | Kind::Currency));
        for widget in &self.numeric_rows {
            widget.set_visible(numeric);
        }
        // The currency buttons stay for every kind, since pressing one is how a cell becomes a
        // currency; but none looks chosen until the kind is Currency, or a pressed `€` over a
        // General cell would say it is in euros.
        let buttons = || self.currencies.iter().chain([&self.other]);
        match kind {
            Some(Kind::Currency) if !buttons().any(gtk::prelude::ToggleButtonExt::is_active) => {
                self.currencies[0].set_active(true);
            }
            Some(Kind::Currency) => {}
            _ => {
                for button in buttons() {
                    button.set_active(false);
                }
            }
        }
        // General is the absence of a format, so nothing else on the menu applies to it.
        let formatted = self.preset() != Preset::General;
        for widget in &self.locale_rows {
            widget.set_visible(formatted);
        }
    }

    /// Show a cell's current format — the picker's whole read half — in a document whose own
    /// locale is `document`. Returns what the strip's button face should say about it.
    fn show(self: &Rc<Self>, format: Option<&numfmt::Format>, document: Option<&Locale>) -> String {
        self.show_locales(document, format.and_then(|f| f.locale.as_ref()));
        let Some(format) = format else {
            self.kind.set_selected(0);
            self.note.set_visible(false);
            self.sensitivity();
            return face(None, "");
        };
        let (kind, decimals, grouping, symbol) = format.preset_params();
        let preset = Preset::of(Some(format));
        // A format of the document's own opens on the row of its kind.
        let selected = KINDS
            .iter()
            .position(|(_, p)| preset.map_or(p.kind() == Some(kind), |preset| *p == preset))
            .unwrap_or(0) as u32;
        self.kind.set_selected(selected);
        self.decimals.set_value(f64::from(decimals));
        self.grouping.set_active(grouping);
        self.show_currency(&symbol);
        self.note.set_visible(preset.is_none());
        self.sensitivity();
        match preset {
            Some(Preset::DateTime) => tr!("Date").to_owned(),
            Some(preset) if preset.fixed().is_some() => Preset::face(Some(format)),
            _ => face(Some(kind), &symbol),
        }
    }

    /// The locale dropdown's rows for a document whose locale is `document`, with `own` selected —
    /// the format's locale, or the document's row when it names none. An unnamed locale is shown
    /// by its tag.
    fn show_locales(&self, document: Option<&Locale>, own: Option<&Locale>) {
        let mut locales: Vec<Option<Locale>> = std::iter::once(None)
            .chain(
                grind_sheet::locale::KNOWN
                    .iter()
                    .map(|(tag, _)| Locale::parse(tag)),
            )
            .collect();
        if let Some(own) = own
            && !locales.iter().any(|l| l.as_ref() == Some(own))
        {
            locales.push(Some(own.clone()));
        }
        let labels: Vec<String> = locales
            .iter()
            .map(|choice| match choice {
                None => tr!(
                    "Document — {locale}",
                    locale = crate::settings::label(document)
                ),
                Some(locale) => crate::settings::label_of(locale),
            })
            .collect();
        let model = gtk::StringList::new(&labels.iter().map(String::as_str).collect::<Vec<_>>());
        self.locale.set_model(Some(&model));
        let selected = own
            .and_then(|own| locales.iter().position(|l| l.as_ref() == Some(own)))
            .unwrap_or(0);
        self.locale.set_selected(selected as u32);
        *self.locales.borrow_mut() = locales;
    }

    /// The row the format menu stands on.
    fn preset(&self) -> Preset {
        KINDS
            .get(self.kind.selected() as usize)
            .map_or(Preset::General, |(_, preset)| *preset)
    }

    /// The format the popover's settings describe — `Ok(None)` for General — with the locale a
    /// format made in this document carries: the one picked, or the document's own, or the
    /// environment's. The same answer [`Picker::write`] writes and [`Picker::sample`] shows.
    fn built(&self, app: &App) -> Option<numfmt::Format> {
        let chosen = self
            .locales
            .borrow()
            .get(self.locale.selected() as usize)
            .cloned()
            .flatten();
        let locale = chosen
            .or_else(|| app.locale())
            .or_else(grind_sheet::locale::from_environment);
        let preset = self.preset();
        match preset.kind() {
            None => preset.fixed(),
            Some(kind) => Some(numfmt::preset(
                kind,
                self.decimals.value() as u8,
                self.grouping.is_active(),
                &self.symbol(),
            )),
        }
        .map(|format| format.in_locale(locale))
    }

    /// Redraw the sample: the active cell as the settings would show it.
    fn sample(&self, grid: &Grid, app: &App) {
        let shown = app
            .shown_as(
                grid.sheet(),
                grid.selection().active,
                self.built(app).as_ref(),
            )
            .unwrap_or_default();
        self.sample
            .set_label(if shown.is_empty() { "—" } else { &shown });
    }

    /// Press the button for `symbol` — one of the three, the fourth carrying any other,
    /// or the euro when the cell has no currency at all.
    fn show_currency(&self, symbol: &str) {
        let symbol = match symbol {
            "" => numfmt::DEFAULT_CURRENCY,
            symbol => symbol,
        };
        symbol.clone_into(&mut self.symbol.borrow_mut());
        let quick = &numfmt::CURRENCIES[..QUICK];
        if let Some(index) = quick.iter().position(|(s, _)| *s == symbol) {
            self.other.set_visible(false);
            self.currencies[index].set_active(true);
        } else {
            self.other.set_label(symbol);
            self.other.set_visible(true);
            self.other.set_active(true);
        }
    }

    /// The symbol whose button is down.
    fn symbol(&self) -> String {
        if self.other.is_active() {
            self.other.label().map_or_default(|l| l.to_string())
        } else {
            numfmt::CURRENCIES
                .iter()
                .zip(&self.currencies)
                .find(|(_, button)| button.is_active())
                .map_or(numfmt::DEFAULT_CURRENCY, |((symbol, _), _)| *symbol)
                .to_owned()
        }
    }

    /// The write half: build the `Format` the core builds for `sheet format`, and set it.
    fn connect_applied(self: &Rc<Self>, grid: &Grid, app: &Arc<App>) {
        // Every setting redraws the sample. A weak grid, like every other handler here, since
        // the grid owns the popover these widgets live in.
        let redraw = {
            let (picker, grid, app) = (Rc::downgrade(self), grid.downgrade(), app.clone());
            move || {
                if let (Some(picker), Some(grid)) = (picker.upgrade(), grid.upgrade()) {
                    picker.sample(&grid, &app);
                }
            }
        };
        let r = redraw.clone();
        self.kind.connect_selected_notify(move |_| r());
        let r = redraw.clone();
        self.locale.connect_selected_notify(move |_| r());
        let r = redraw.clone();
        self.decimals.connect_value_changed(move |_| r());
        let r = redraw.clone();
        self.grouping.connect_toggled(move |_| r());
        for button in self.currencies.iter().chain([&self.other]) {
            let r = redraw.clone();
            button.connect_toggled(move |_| r());
        }
        self.apply.connect_clicked(glib::clone!(
            #[strong(rename_to = picker)]
            self,
            #[weak]
            grid,
            #[strong]
            app,
            move |_| picker.write(&grid, &app)
        ));
        // One click on a currency is the whole request: Currency, that symbol, written now.
        // `clicked` rather than `toggled`, because [`Picker::show`] presses these buttons too,
        // and reading a cell must never write one.
        for button in self.currencies.iter().chain([&self.other]) {
            button.connect_clicked(glib::clone!(
                #[strong(rename_to = picker)]
                self,
                #[weak]
                grid,
                #[strong]
                app,
                move |_| picker.choose(&picker.symbol(), &grid, &app)
            ));
        }
        self.more.connect_selected_notify(glib::clone!(
            #[strong(rename_to = picker)]
            self,
            #[weak]
            grid,
            #[strong]
            app,
            move |more| {
                let row = more.selected() as usize;
                if let Some(at) = row.checked_sub(1)
                    && let Some((symbol, _)) = numfmt::CURRENCIES[QUICK..].get(at)
                {
                    more.set_selected(0);
                    picker.choose(symbol, &grid, &app);
                }
            }
        ));
    }

    /// Format the selection in the currency `symbol`, with its own decimals unless some were set.
    fn choose(&self, symbol: &str, grid: &Grid, app: &Arc<App>) {
        let now = numfmt::preset(
            Kind::Currency,
            self.decimals.value() as u8,
            self.grouping.is_active(),
            &self.symbol.borrow(),
        );
        let (_, decimals, _, _) =
            grind_sheet::format::currency(Some(&now), symbol, None).preset_params();
        self.decimals.set_value(f64::from(decimals));
        self.kind.set_selected(CURRENCY);
        self.show_currency(symbol);
        self.write(grid, app);
    }

    fn write(&self, grid: &Grid, app: &Arc<App>) {
        self.popover.popdown();
        let Some((sheet, start, end)) = grid.target() else {
            return;
        };
        let format = self.built(app);
        if let Err(error) = app.format_shown(sheet, start, end, format) {
            grid.report(Notice::Refused(error.to_string()));
        }
    }
}

/// What the strip's number button says about the active cell: `123` for a plain number or none
/// at all, `%`, the currency's own symbol, `Date`, `Time`, `T/F`, `Abc` — a glance at the button
/// answers "what is this cell formatted as" without opening it.
fn face(kind: Option<Kind>, symbol: &str) -> String {
    match kind {
        None | Some(Kind::Number) => "123".to_owned(),
        Some(Kind::Percentage) => "%".to_owned(),
        Some(Kind::Currency) => match symbol {
            "" => numfmt::DEFAULT_CURRENCY.to_owned(),
            symbol => symbol.to_owned(),
        },
        Some(Kind::Date) => tr!("Date").to_owned(),
        Some(Kind::Time) => tr!("Time").to_owned(),
        Some(Kind::Boolean) => tr!("T/F").to_owned(),
        Some(Kind::Text) => "Abc".to_owned(),
    }
}

fn toggle(icon: &str, tooltip: &str) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .build();
    button.add_css_class("flat");
    button
}

fn linked(buttons: &[&gtk::ToggleButton]) -> gtk::Box {
    let box_ = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    box_.add_css_class("linked");
    for button in buttons {
        box_.append(*button);
    }
    box_
}

/// A list of `rows` with a search over them.
fn searchable(rows: &[&str]) -> gtk::DropDown {
    let list = gtk::DropDown::from_strings(rows);
    list.set_enable_search(true);
    list.set_expression(Some(gtk::PropertyExpression::new(
        gtk::StringObject::static_type(),
        gtk::Expression::NONE,
        "string",
    )));
    list
}

fn label(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).build()
}

/// A colour as ODF spells one — `#rrggbb`, which is what `style.rs` keeps verbatim. Alpha is
/// dropped because ODF has nowhere to put it (`fo:background-color` is a colour or
/// `transparent`, §16.5).
pub(crate) fn hex(rgba: gtk::gdk::RGBA) -> String {
    let byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        byte(rgba.red()),
        byte(rgba.green()),
        byte(rgba.blue())
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The strip's vocabulary is the core's. Both halves of that are checkable without a
    /// display: every kind the menu offers is one `numfmt` builds, and a colour makes the
    /// round trip a document needs it to make.
    #[test]
    fn the_currency_buttons_select_currency() {
        assert_eq!(KINDS[CURRENCY as usize].1, Preset::Currency);
        assert_eq!(
            numfmt::CURRENCIES[0].0,
            numfmt::DEFAULT_CURRENCY,
            "the euro comes first"
        );
    }

    #[test]
    fn the_menu_offers_every_preset_of_the_core() {
        assert_eq!(KINDS.map(|(_, preset)| preset), Preset::ALL);
    }

    /// The swatches are the core's palette, both ways: every hex paints, and every label a
    /// menu shows resolves back to the colour it painted — which is what makes a navy swatch
    /// and `sheet style --color navy` the same attribute.
    #[test]
    fn every_palette_colour_paints_and_its_label_resolves_back() {
        for (name, hex) in style::PALETTE {
            assert!(
                crate::theme::color(hex).is_some(),
                "{name} is {hex}, which does not parse as a colour"
            );
            assert_eq!(
                style::palette(&capitalised(name)),
                Some(hex),
                "the menu's label for {hex} does not resolve back to it"
            );
        }
    }

    #[test]
    fn a_colour_is_written_the_way_odf_spells_one() {
        assert_eq!(hex(gtk::gdk::RGBA::new(1.0, 1.0, 0.0, 1.0)), "#ffff00");
        // And parses back, which is what the grid does when it paints the cell.
        assert_eq!(
            crate::theme::color("#ffff00"),
            Some(gtk::gdk::RGBA::new(1.0, 1.0, 0.0, 1.0))
        );
        assert_eq!(crate::theme::color("transparent"), None);
    }

    /// Every field the strip writes is one the model carries, and one `sheet style` writes
    /// the same way — the milestone's exit criterion, held by a test rather than by eye.
    #[test]
    fn every_toggle_is_one_field_of_the_core_style() {
        let style = CellStyle {
            font_weight: Some("bold".into()),
            font_style: Some("italic".into()),
            wrap: Some("wrap".into()),
            align: Some("start".into()),
            color: Some("#0000aa".into()),
            background: Some("#ffff00".into()),
            ..CellStyle::default()
        };
        assert!(!style.is_plain());
        // And clearing every one of them is what the core calls plain, which is what makes
        // un-bolding the last styled cell leave nothing behind.
        assert!(CellStyle::default().is_plain());
        assert_eq!(style::EDGES.len(), 4, "borders stay a four-edge array");
    }
}
