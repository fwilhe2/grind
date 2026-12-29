// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The data bars of the selected cells, in a popover beside them: the colours as small bars, the
//! rest behind *More Options*. Every choice is made in the document at once, so the cells are the
//! preview; which cells they are is [`BarChoice`]'s to say.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use grind_core::{said, tr};
use grind_sheet::nav::Selection;
use grind_sheet::{App, BarAxis, BarChoice, BarEnd, BarSide, DataBar};
use libadwaita::gtk::{self, gdk, glib};
use libadwaita::prelude::*;
use libadwaita::{self as adw};

use crate::formatting::hex;
use crate::geom::Rect;
use crate::theme;

/// The most the popover takes; past it the options scroll.
const TALL: i32 = 640;

/// One of the bars' two ends: the list of what it can be, and the field for what that needs.
struct EndRows {
    which: BarSide,
    kind: adw::ComboRow,
    value: adw::EntryRow,
}

pub struct BarsMenu {
    popover: gtk::Popover,
    cells: gtk::Label,
    tiles: Vec<(gtk::ToggleButton, gtk::DrawingArea)>,
    /// The bar the tiles are drawn like.
    look: Rc<RefCell<DataBar>>,
    gradient: adw::SwitchRow,
    number: adw::SwitchRow,
    together: adw::SwitchRow,
    axis: adw::ComboRow,
    ends: [EndRows; 2],
    lengths: [adw::SpinRow; 2],
    custom: gtk::ColorDialogButton,
    negative: gtk::ColorDialogButton,
    range: adw::EntryRow,
    more: adw::ExpanderRow,
    scroller: gtk::ScrolledWindow,
    remove: gtk::Button,
    wrong: gtk::Label,
    open: RefCell<Option<(Arc<App>, BarChoice)>>,
    /// Set while the rows are filled in rather than used.
    settling: Cell<bool>,
}

impl BarsMenu {
    pub fn new(parent: &impl IsA<gtk::Widget>) -> Rc<Self> {
        let look = DataBar::over(
            grind_sheet::Pos::new(0, 0),
            grind_sheet::Pos::new(0, 0),
            DataBar::COLORS[0].1,
        );
        let look = Rc::new(RefCell::new(look));

        let title = gtk::Label::builder()
            .label(tr!("Data Bars"))
            .css_classes(["heading"])
            .halign(gtk::Align::Start)
            .build();
        let cells = gtk::Label::builder()
            .css_classes(["dim-label", "caption"])
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(1)
            .hexpand(true)
            .xalign(0.0)
            .build();

        let grid = gtk::Grid::builder()
            .row_spacing(6)
            .column_spacing(6)
            .column_homogeneous(true)
            .build();
        let mut tiles = Vec::new();
        for (at, (name, color, _)) in DataBar::COLORS.into_iter().enumerate() {
            let area = tile(&look, color);
            let name = said(name);
            let button = gtk::ToggleButton::builder()
                .child(&area)
                .tooltip_text(name)
                .css_classes(["flat"])
                .build();
            button.update_property(&[gtk::accessible::Property::Label(name)]);
            grid.attach(&button, (at % 3) as i32, (at / 3) as i32, 1, 1);
            tiles.push((button, area));
        }

        let switch = |title: &str, about: &str| {
            adw::SwitchRow::builder()
                .title(title)
                .subtitle(about)
                .build()
        };
        let gradient = switch(tr!("Gradient"), "");
        let number = switch(tr!("Show the Numbers"), "");
        let together = switch(
            tr!("One Scale for All Columns"),
            tr!("Compare the columns with each other"),
        );
        let list = |titles: &[&str]| gtk::StringList::new(titles);
        let axis = adw::ComboRow::builder()
            .title(tr!("Bars Start"))
            .model(&list(&BarAxis::ALL.map(BarAxis::label)))
            .build();
        let end = |which, title: &str| EndRows {
            which,
            kind: adw::ComboRow::builder()
                .title(title)
                .model(&list(&BarEnd::kinds(which)))
                .build(),
            value: adw::EntryRow::builder().show_apply_button(true).build(),
        };
        let ends = [
            end(BarSide::Shortest, tr!("Shortest Bar")),
            end(BarSide::Longest, tr!("Longest Bar")),
        ];
        let length = |title: &str| {
            let row = adw::SpinRow::with_range(0.0, 100.0, 5.0);
            row.set_title(title);
            row
        };
        let lengths = [
            length(tr!("Shortest Length in Percent")),
            length(tr!("Longest Length in Percent")),
        ];
        let (custom, customs) = color_row(tr!("Custom Colour"));
        let (negative, negatives) = color_row(tr!("Negative Numbers"));
        let range = adw::EntryRow::builder()
            .title(tr!("Cells"))
            .show_apply_button(true)
            .build();

        let main = boxed();
        main.append(&customs);
        for row in [&gradient, &number, &together] {
            main.append(row);
        }
        let more = adw::ExpanderRow::builder()
            .title(tr!("More Options"))
            .build();
        more.add_row(&negatives);
        more.add_row(&axis);
        for (end, length) in ends.iter().zip(&lengths) {
            more.add_row(&end.kind);
            more.add_row(&end.value);
            more.add_row(length);
        }
        more.add_row(&range);
        main.append(&more);

        let wrong = gtk::Label::builder()
            .css_classes(["error", "caption"])
            .wrap(true)
            .max_width_chars(1)
            .hexpand(true)
            .xalign(0.0)
            .visible(false)
            .build();
        let remove = gtk::Button::builder()
            .label(tr!("Remove Data Bars"))
            .css_classes(["destructive-action"])
            .build();

        let content = gtk::Box::new(gtk::Orientation::Vertical, 9);
        content.set_width_request(330);
        content.set_margin_top(6);
        content.set_margin_bottom(6);
        content.set_margin_start(6);
        content.set_margin_end(6);
        let head = gtk::Box::new(gtk::Orientation::Vertical, 0);
        head.append(&title);
        head.append(&cells);
        content.append(&head);
        content.append(&grid);
        content.append(&main);
        content.append(&wrong);
        content.append(&remove);
        let scroller = gtk::ScrolledWindow::builder()
            .child(&content)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(TALL)
            .build();
        let popover = gtk::Popover::builder()
            .child(&scroller)
            .position(gtk::PositionType::Right)
            .build();
        popover.set_parent(parent);

        let menu = Rc::new(Self {
            popover,
            cells,
            tiles,
            look,
            gradient,
            number,
            together,
            axis,
            ends,
            lengths,
            custom,
            negative,
            range,
            more,
            scroller,
            remove,
            wrong,
            open: RefCell::new(None),
            settling: Cell::new(false),
        });
        menu.wire();
        menu
    }

    fn wire(self: &Rc<Self>) {
        self.more.connect_expanded_notify(glib::clone!(
            #[weak(rename_to = menu)]
            self,
            move |_| menu.resize()
        ));
        for ((button, _), (_, color, _)) in self.tiles.iter().zip(DataBar::COLORS) {
            button.connect_clicked(self.told(move |menu| menu.change(|bar| bar.set_color(color))));
        }
        self.custom.connect_rgba_notify(self.told(|menu| {
            let color = hex(menu.custom.rgba());
            menu.change(|bar| bar.set_color(color.clone()));
        }));
        self.gradient.connect_active_notify(self.told(|menu| {
            let on = menu.gradient.is_active();
            menu.change(|bar| bar.gradient = on);
        }));
        self.number.connect_active_notify(self.told(|menu| {
            let on = menu.number.is_active();
            menu.change(|bar| bar.show_value = on);
        }));
        self.together.connect_active_notify(self.told(|menu| {
            let on = menu.together.is_active();
            menu.apply(|app, choice| choice.together(app, on));
        }));
        self.axis.connect_selected_notify(self.told(|menu| {
            if let Some(axis) = BarAxis::ALL.get(menu.axis.selected() as usize) {
                menu.change(|bar| bar.axis = *axis);
            }
        }));
        for at in 0..self.ends.len() {
            let end = &self.ends[at];
            end.kind.connect_selected_notify(self.told(move |menu| {
                let end = &menu.ends[at];
                let kind = end.kind.selected() as usize;
                if let Some(first) = BarEnd::first(kind, end.which) {
                    menu.change(|bar| *side(bar, at) = first.clone());
                } else {
                    // A formula is there once it is typed.
                    end.value.set_text("=");
                    end.value.set_title(BarEnd::kinds(end.which)[kind]);
                    end.value.set_visible(true);
                    end.value.grab_focus();
                }
            }));
            end.value.connect_apply(self.told(move |menu| {
                let end = &menu.ends[at];
                let kind = end.kind.selected() as usize;
                match BarEnd::typed(kind, &end.value.text(), end.which) {
                    Ok(typed) => menu.change(|bar| *side(bar, at) = typed.clone()),
                    Err(why) => menu.refuse(Some(&why.to_string())),
                }
            }));
            self.lengths[at].connect_value_notify(self.told(move |menu| {
                let value = menu.lengths[at].value();
                menu.change(|bar| {
                    let length = [&mut bar.lengths.0, &mut bar.lengths.1];
                    *length[at] = value;
                });
            }));
        }
        self.negative.connect_rgba_notify(self.told(|menu| {
            let color = hex(menu.negative.rgba());
            menu.change(|bar| bar.negative = Some(color.clone()));
        }));
        self.range.connect_apply(self.told(|menu| {
            let cells = menu.range.text();
            menu.apply(|app, choice| choice.over(app, &cells));
        }));
        self.remove.connect_clicked(glib::clone!(
            #[weak(rename_to = menu)]
            self,
            move |_| {
                menu.apply(|app, choice| choice.remove(app));
                menu.popover.popdown();
            }
        ));
    }

    /// `f` for a signal that a filled in row sends as well as a used one.
    fn told<W>(self: &Rc<Self>, f: impl Fn(&Self) + 'static) -> impl Fn(&W) + 'static {
        let menu = Rc::downgrade(self);
        move |_| {
            if let Some(menu) = menu.upgrade().filter(|menu| !menu.settling.get()) {
                f(&menu);
            }
        }
    }

    fn resize(&self) {
        let tall = if self.more.is_expanded() { TALL } else { -1 };
        self.scroller.set_min_content_height(tall);
        self.popover.queue_resize();
        self.popover.present();
    }

    fn change(&self, change: impl Fn(&mut DataBar)) {
        self.apply(|app, choice| choice.change(app, change));
    }

    fn apply(&self, act: impl FnOnce(&App, &BarChoice) -> grind_sheet::Result<()>) {
        let done = (self.open.borrow().as_ref()).map(|(app, choice)| act(app, choice));
        match done {
            Some(Err(why)) => self.refuse(Some(&why.to_string())),
            _ => self.refresh(),
        }
    }

    fn refuse(&self, why: Option<&str>) {
        self.wrong.set_label(why.unwrap_or_default());
        self.wrong.set_visible(why.is_some());
    }

    /// Show what the document has now.
    fn refresh(&self) {
        let now = match self.open.borrow().as_ref() {
            Some((app, choice)) => choice.again(app),
            None => return,
        };
        let choice = match now {
            Ok(choice) => choice,
            Err(why) => return self.refuse(Some(&why.to_string())),
        };
        self.settling.set(true);
        self.refuse(None);
        let look = &choice.look;
        self.cells.set_label(&if choice.numbers {
            choice.cells.clone()
        } else {
            tr!("{cells}: no numbers yet", cells = choice.cells)
        });
        self.cells.set_tooltip_text(Some(&choice.cells));
        *self.look.borrow_mut() = look.clone();
        for ((button, area), (_, color, _)) in self.tiles.iter().zip(DataBar::COLORS) {
            button.set_active(choice.there && color == look.color);
            area.queue_draw();
        }
        self.gradient.set_active(look.gradient);
        self.number.set_active(look.show_value);
        self.together.set_visible(choice.columns > 1);
        self.together.set_active(choice.together);
        let axis = BarAxis::ALL.iter().position(|axis| *axis == look.axis);
        self.axis.set_selected(axis.unwrap_or(0) as u32);
        for (end, is) in self.ends.iter().zip([&look.ends.0, &look.ends.1]) {
            end.kind.set_selected(is.kind() as u32);
            end.value.set_title(BarEnd::kinds(end.which)[is.kind()]);
            end.value.set_text(&is.value());
            end.value.set_visible(!is.value().is_empty());
        }
        for (row, length) in self.lengths.iter().zip([look.lengths.0, look.lengths.1]) {
            row.set_value(length);
            row.set_visible(look.axis == BarAxis::None);
        }
        let negative = look.negative.as_ref().unwrap_or(&look.color);
        for (button, color) in [(&self.custom, &look.color), (&self.negative, negative)] {
            if let Some(rgba) = theme::color(color) {
                button.set_rgba(&rgba);
            }
        }
        self.range.set_text(&choice.cells);
        self.remove.set_sensitive(choice.there);
        self.settling.set(false);
        if let Some((_, open)) = self.open.borrow_mut().as_mut() {
            *open = choice;
        }
    }

    /// Offer the bars of `selection`, beside `at`.
    pub fn open(&self, at: Rect, app: &Arc<App>, sheet: usize, selection: Selection) {
        let Ok(choice) = BarChoice::at(app, sheet, selection) else {
            return;
        };
        *self.open.borrow_mut() = Some((app.clone(), choice));
        self.refresh();
        self.popover.set_pointing_to(Some(&gdk::Rectangle::new(
            at.x as i32,
            at.y as i32,
            at.w as i32,
            at.h as i32,
        )));
        self.popover.popup();
    }

    /// A popover has to be unparented before its parent goes away.
    pub fn dispose(&self) {
        self.popover.unparent();
    }
}

fn boxed() -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    list
}

fn side(bar: &mut DataBar, at: usize) -> &mut BarEnd {
    if at == 0 {
        &mut bar.ends.0
    } else {
        &mut bar.ends.1
    }
}

/// A row that shows a colour and asks for another.
fn color_row(title: &str) -> (gtk::ColorDialogButton, adw::ActionRow) {
    let dialog = gtk::ColorDialog::builder().with_alpha(false).build();
    let button = gtk::ColorDialogButton::new(Some(dialog));
    button.set_valign(gtk::Align::Center);
    let row = adw::ActionRow::builder()
        .title(title)
        .activatable_widget(&button)
        .build();
    row.add_suffix(&button);
    (button, row)
}

/// Three small bars in one colour.
fn tile(look: &Rc<RefCell<DataBar>>, color: &'static str) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(84);
    area.set_content_height(45);
    let look = look.clone();
    area.set_draw_func(move |area, cr, w, h| {
        let look = look.borrow();
        let palette = theme::Palette::of(area);
        let ground = theme::rgb8(palette.background);
        let ink = theme::rgb8(palette.foreground);
        let scale = f64::from(area.scale_factor());
        let (w, h) = (f64::from(w), f64::from(h));
        let fill = |[x, y, w, h]: [f64; 4], (r, g, b): grind_core::color::Rgb| {
            let part = |v: u8| f64::from(v) / 255.0;
            cr.set_source_rgb(part(r), part(g), part(b));
            cr.rectangle(x, y, w, h);
            let _ = cr.fill();
        };
        let row = h / 3.0;
        for (at, bar) in look.sample(color).iter().enumerate() {
            let paint = bar.paint([0.0, row * at as f64, w, row], ground, ink, scale);
            for (area, color) in paint.fills(scale) {
                fill(area, color);
            }
        }
    });
    area
}

/// Three bars in the text's colour, for a button.
pub fn icon() -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(16);
    area.set_content_height(16);
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);
    area.set_draw_func(|area, cr, _, _| {
        let ink = area.color();
        let part = f64::from;
        cr.set_source_rgba(
            part(ink.red()),
            part(ink.green()),
            part(ink.blue()),
            part(ink.alpha()),
        );
        for (at, width) in [14.0, 6.0, 10.0].into_iter().enumerate() {
            cr.rectangle(1.0, 2.0 + 4.5 * at as f64, width, 3.0);
        }
        let _ = cr.fill();
    });
    area
}
