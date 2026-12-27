// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The window's menus, each a function returning its `gio::Menu` so a test walks it without a
//! display. Which verb goes in which is `doc/text-shell.md`, "Four surfaces".

use grind_core::tr;
use libadwaita::gtk;
use libadwaita::prelude::*;

use gtk::{gio, glib};

use crate::view::Doc;

/// The main menu: **the document and the window, nothing about the selection** — the HIG's rule.
/// What the caret acts on is on the Insert button, the format bar and the page's right-click
/// menu; how the document is shown is the View menu's. *Find a Command* is here because a menu
/// is where a reader goes when they do not know where something is.
pub fn primary_menu() -> gio::Menu {
    primary_menu_with(None)
}

/// The main menu of a narrow window, whose header bar has no room for the View button: the View
/// menu is its submenu, the zoom row spelt as items.
pub fn primary_menu_folding_view() -> gio::Menu {
    primary_menu_with(Some(view_items(false)))
}

fn primary_menu_with(view: Option<gio::Menu>) -> gio::Menu {
    let menu = gio::Menu::new();
    let files = gio::Menu::new();
    files.append(Some(tr!("New")), Some("win.new"));
    files.append_submenu(Some(tr!("New from Starter")), &starters());
    files.append(Some(tr!("Open…")), Some("win.open"));
    files.append(Some(tr!("Save")), Some("win.save"));
    files.append(Some(tr!("Save As…")), Some("win.save-as"));
    menu.append_section(None, &files);

    let document = gio::Menu::new();
    let exchange = gio::Menu::new();
    exchange.append(Some(tr!("Import Markdown…")), Some("win.import-markdown"));
    exchange.append(Some(tr!("Export Markdown…")), Some("win.export-markdown"));
    exchange.append(
        Some(tr!("Save and Export Markdown")),
        Some("win.save-markdown"),
    );
    exchange.append(Some(tr!("Export PDF…")), Some("win.export-pdf"));
    document.append_submenu(Some(tr!("Import and Export")), &exchange);
    document.append(Some(tr!("Print…")), Some("win.print"));
    document.append_item(&for_paper(tr!("Page Setup…"), "win.page-setup"));
    document.append(Some(tr!("Document Properties…")), Some("win.properties"));
    menu.append_section(None, &document);

    let tools = gio::Menu::new();
    if let Some(view) = &view {
        tools.append_submenu(Some(tr!("View")), view);
    }
    tools.append(Some(tr!("Find a Command…")), Some("win.palette"));
    tools.append(Some(tr!("Check Document")), Some("win.lint"));
    let spelling = spelling_menu();
    let words = gio::Menu::new();
    words.append(
        Some(tr!("Personal Dictionary…")),
        Some("win.personal-dictionary"),
    );
    spelling.append_section(None, &words);
    tools.append_submenu(Some(tr!("Spelling")), &spelling);
    let grammar = gio::Menu::new();
    grammar.append(Some(tr!("Check Grammar")), Some("win.check-grammar"));
    grammar.append(Some(tr!("Style Suggestions")), Some("win.grammar-style"));
    tools.append_submenu(Some(tr!("Grammar")), &grammar);
    tools.append(Some(tr!("Word Count")), Some("win.words"));
    menu.append_section(None, &tools);

    let rest = gio::Menu::new();
    rest.append(Some(tr!("Preferences")), Some("win.preferences"));
    rest.append(Some(tr!("Interface Language…")), Some("win.language"));
    rest.append(Some(tr!("Keyboard Shortcuts")), Some("win.shortcuts"));
    rest.append(Some(tr!("User Guide")), Some("win.user-guide"));
    rest.append(Some(tr!("About Text")), Some("win.about"));
    menu.append_section(None, &rest);
    menu
}

/// What can be put in at the caret: the header bar's Insert button, and the page's right-click
/// menu's Insert submenu, which leaves out `link` because Link… is that menu's own item.
pub fn insert_menu_model(link: bool) -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append(Some(tr!("Picture…")), Some("win.image"));
    menu.append(Some(tr!("Table…")), Some("win.table"));
    if link {
        menu.append(Some(tr!("Link…")), Some("win.link"));
    }
    let notes = gio::Menu::new();
    notes.append(Some(tr!("Footnote…")), Some("win.footnote"));
    notes.append(Some(tr!("Endnote…")), Some("win.endnote"));
    menu.append_section(None, &notes);
    menu
}

/// The header bar's Insert button. Inserting is what a writer does most after typing, so it has
/// a button, which no other verb about the caret gets (`doc/text-shell.md`, "Four surfaces").
pub fn insert_menu() -> gtk::MenuButton {
    gtk::MenuButton::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text(tr!("Insert"))
        .menu_model(&insert_menu_model(true))
        .build()
}

/// The header bar's View button: the zoom row, then the panes and the readings as check items
/// over their stateful actions. Nothing in it writes to the document.
pub fn view_menu(doc: &Doc) -> gtk::MenuButton {
    let out = gtk::Button::builder()
        .icon_name("zoom-out-symbolic")
        .action_name("win.zoom-out")
        .tooltip_text(tr!("Zoom Out"))
        .build();
    let level = gtk::Button::builder()
        .label(zoom_label(doc.zoom()))
        .action_name("win.zoom-reset")
        .tooltip_text(tr!("Actual Size"))
        .hexpand(true)
        .build();
    level.add_css_class("numeric");
    let in_ = gtk::Button::builder()
        .icon_name("zoom-in-symbolic")
        .action_name("win.zoom-in")
        .tooltip_text(tr!("Zoom In"))
        .build();
    doc.connect_zoomed(glib::clone!(
        #[weak]
        level,
        move |zoom| level.set_label(&zoom_label(zoom))
    ));
    let zoom = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    zoom.add_css_class("linked");
    zoom.set_margin_top(6);
    zoom.set_margin_bottom(6);
    zoom.set_margin_start(6);
    zoom.set_margin_end(6);
    for button in [&out, &level, &in_] {
        button.add_css_class("flat");
        zoom.append(button);
    }

    let popover = gtk::PopoverMenu::from_model(Some(&view_menu_model()));
    // `add_child` answers whether the model had a slot by that name; a silent `false` is a zoom
    // row that is simply not there.
    let placed = popover.add_child(&zoom, "zoom");
    debug_assert!(placed, "the View menu has no custom slot called `zoom`");
    gtk::MenuButton::builder()
        .icon_name("view-reveal-symbolic")
        .tooltip_text(tr!("View"))
        .popover(&popover)
        .build()
}

/// What the View button holds, without the widgets.
pub fn view_menu_model() -> gio::Menu {
    view_items(true)
}

/// The View menu, with the zoom row as the button's widget or, where no widget can be put, as
/// items.
fn view_items(zoom_row: bool) -> gio::Menu {
    let model = gio::Menu::new();
    let sizing = gio::Menu::new();
    if zoom_row {
        // `PopoverMenu::add_child` supplies the widget for this item's `custom`.
        let slot = gio::MenuItem::new(None, None);
        slot.set_attribute_value("custom", Some(&"zoom".to_variant()));
        sizing.append_item(&slot);
    } else {
        sizing.append(Some(tr!("Zoom In")), Some("win.zoom-in"));
        sizing.append(Some(tr!("Zoom Out")), Some("win.zoom-out"));
        sizing.append(Some(tr!("Actual Size")), Some("win.zoom-reset"));
    }
    sizing.append(Some(tr!("Fit Width")), Some("win.zoom-fit"));
    sizing.append_item(&for_paper(tr!("Fit Page"), "win.zoom-page"));
    model.append_section(None, &sizing);

    let panes = gio::Menu::new();
    panes.append(Some(tr!("Outline")), Some("win.outline"));
    panes.append(Some(tr!("Details")), Some("win.details"));
    panes.append(Some(tr!("Focus Mode")), Some("win.focus"));
    model.append_section(None, &panes);

    let readings = gio::Menu::new();
    readings.append(Some(tr!("Show Bookmarks")), Some("win.show-names"));
    readings.append(Some(tr!("Show Source")), Some("win.show-source"));
    model.append_section(None, &readings);
    model
}

/// A row that is not there while its action is off: one for a document on paper alone.
fn for_paper(label: &str, action: &str) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), Some(action));
    item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
    item
}

/// The status bar's zoom menu, under the button that says how large the pages are drawn.
pub fn zoom_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    let steps = gio::Menu::new();
    steps.append(Some(tr!("Zoom In")), Some("win.zoom-in"));
    steps.append(Some(tr!("Zoom Out")), Some("win.zoom-out"));
    menu.append_section(None, &steps);
    let sizes = gio::Menu::new();
    sizes.append(Some(tr!("Fit Width")), Some("win.zoom-fit"));
    sizes.append_item(&for_paper(tr!("Fit Page"), "win.zoom-page"));
    sizes.append(Some(tr!("Actual Size")), Some("win.zoom-reset"));
    menu.append_section(None, &sizes);
    menu
}

/// `125%`, as both zoom buttons say it.
pub fn zoom_label(zoom: f64) -> String {
    format!("{:.0}%", zoom * 100.0)
}

/// One item for each text document among `grind_open::STARTERS`, naming it by its index.
fn starters() -> gio::Menu {
    let menu = gio::Menu::new();
    for (at, starter) in grind_open::STARTERS.iter().enumerate() {
        if starter.kind == crate::KIND {
            let item = gio::MenuItem::new(Some(grind_core::said(starter.title)), None);
            item.set_action_and_target_value(
                Some("win.new-from-starter"),
                Some(&u32::try_from(at).unwrap_or(u32::MAX).to_variant()),
            );
            menu.append_item(&item);
        }
    }
    menu
}

/// The Spelling submenu: Automatic, each dictionary by its own name, and Off — radio items over
/// the one `spell-language` action.
pub fn spelling_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    for choice in grind_spell::Setting::ALL {
        let item = gio::MenuItem::new(Some(choice.label()), None);
        item.set_action_and_target_value(
            Some("win.spell-language"),
            Some(&choice.tag().to_variant()),
        );
        menu.append_item(&item);
    }
    menu
}

/// The status line's spelling picker: the setting as the button, the languages and the
/// personal dictionary under it, and the way to the other language somebody may be looking for. `check_spelling` sets the label.
pub fn spelling_picker() -> gtk::MenuButton {
    let menu = gio::Menu::new();
    menu.append_section(Some(tr!("Check Spelling In")), &spelling_menu());
    let words = gio::Menu::new();
    words.append(
        Some(tr!("Personal Dictionary…")),
        Some("win.personal-dictionary"),
    );
    menu.append_section(None, &words);
    let interface = gio::Menu::new();
    interface.append(Some(tr!("Interface Language…")), Some("win.language"));
    menu.append_section(None, &interface);
    let picker = gtk::MenuButton::builder()
        .menu_model(&menu)
        .direction(gtk::ArrowType::Up)
        .build();
    picker.add_css_class("flat");
    picker
}
