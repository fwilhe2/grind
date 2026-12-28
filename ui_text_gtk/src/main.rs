// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `grind-text-gtk` — the GNOME shell for the word processor. A renderer and an event forwarder
//! that owns nothing: all state is in `grind-text`'s [`App`]; this crate holds a window, a view
//! that draws what [`App::get_viewport`] and [`App::layout_block`] return, and the controls around
//! it. What it does and does not do is `doc/text-shell.md`.
//!
//! **A second binary, not a mode**: a `.desktop` file's `MimeType=` is how a desktop associates an
//! application with a file type, and one entry claiming both spreadsheets and text documents makes
//! "Open With" useless. So this is `io.github.fwilhe2.Text` beside `io.github.fwilhe2.Sheet`, and
//! opening a spreadsheet here offers to hand it over.

mod alt;
#[path = "../../ui_sheet_gtk/src/code.rs"]
mod code;
mod find;
mod format;
#[path = "../../ui_sheet_gtk/src/licences.rs"]
mod licences;
mod link;
#[path = "../../ui_sheet_gtk/src/lint.rs"]
mod lint;
mod menus;
mod outline;
mod page_setup;
#[path = "../../ui_sheet_gtk/src/palette.rs"]
mod palette;
#[path = "../../ui_sheet_gtk/src/preferences.rs"]
mod preferences;
mod print;
#[path = "../../ui_sheet_gtk/src/recovery.rs"]
mod recovery;
#[path = "../../ui_sheet_gtk/src/report.rs"]
mod report;
#[path = "../../ui_sheet_gtk/src/sibling.rs"]
mod sibling;
mod theme;
#[path = "../../ui_sheet_gtk/src/unsaved.rs"]
mod unsaved;
mod utility;
mod view;
#[path = "../../ui_sheet_gtk/src/words.rs"]
mod words;

use grind_core::{tr, tr_later, tr_n};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;

use libadwaita as adw;
use libadwaita::gtk;
use libadwaita::prelude::*;

use grind_core::{DocumentKind, Observer};
use grind_open::{Imported, Unopened};
use grind_print::session::Prepared;
use grind_text::caret::Editor;
use grind_text::table_look::Axis;
use grind_text::{App, BlockKind, Form};
use gtk::{gio, glib};

use view::Doc;

/// The reverse-DNS identity GNOME keys a window, its icon and its settings on. Its own,
/// beside the spreadsheet's, for the reason at the top of this file.
const APP_ID: &str = "io.github.fwilhe2.Text";

/// What this shell edits. The one input `save_name` needs beyond the form.
const KIND: DocumentKind = DocumentKind::Text;

/// The sibling shell, launched by name when a spreadsheet is opened here — when the session bus
/// cannot start it by its application id (`sibling`).
const SHEET_APP: &str = "grind-sheet-gtk";
const SHEET_ID: &str = "io.github.fwilhe2.Sheet";

/// Said to a second open while a first one is under way.
const STILL_OPENING: &str = tr_later!("Still opening another file");

type Handler = fn(&Rc<Ui>);

fn main() -> ExitCode {
    grind_open::speak(grind_core::Settings::here().value("language"));
    let app = Arc::new(App::new());

    // One optional document, and `--render-to <png>`, which draws one frame, writes it and exits —
    // a custom-drawn widget's assertable output. Either order.
    let mut path: Option<PathBuf> = None;
    let mut render_to: Option<PathBuf> = None;
    // `--overlay names` turns `doc/view-modes.md` §3.6's bookmark anchors on for that frame,
    // so the mode is assertable the same way the rest of this widget is. Not a user feature
    // either — the window's own menu item is.
    let mut names = false;
    // `--preview` opens Print Preview over the document; with `--render-to` the preview window is
    // what is drawn.
    let mut preview = false;
    // `--page n` scrolls page n, from 1, to the top of that frame; `--goto <address>` jumps
    // there as the outline pane does.
    let mut page: Option<usize> = None;
    let mut goto: Option<String> = None;
    // `--user-guide` opens the guide instead of a document: what the spreadsheet window's Help
    // starts.
    let mut guide = false;
    // Started by the session bus to open a file or the guide for the spreadsheet (`sibling`).
    let mut service = false;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg {
            arg if arg == "--render-to" => {
                render_to = Some(PathBuf::from(
                    args.next().unwrap_or_else(|| "document.png".into()),
                ));
            }
            arg if arg == "-V" || arg == "--version" => {
                println!(
                    "grind-text-gtk {}",
                    grind_core::build_info::describe_version(env!("CARGO_PKG_VERSION"))
                );
                return ExitCode::SUCCESS;
            }
            arg if arg == "--preview" => preview = true,
            arg if arg == "--user-guide" => guide = true,
            arg if arg == "--gapplication-service" => service = true,
            arg if arg == "--goto" => goto = args.next().map(|a| a.to_string_lossy().into_owned()),
            arg if arg == "--page" => {
                match args.next().and_then(|a| a.to_str()?.parse::<usize>().ok()) {
                    Some(n) if n > 0 => page = Some(n - 1),
                    _ => {
                        eprintln!("grind-text-gtk: --page takes a page number, from 1");
                        return ExitCode::FAILURE;
                    }
                }
            }
            arg if arg == "--overlay" => match args.next().as_deref().and_then(|a| a.to_str()) {
                Some("names") => names = true,
                other => {
                    eprintln!(
                        "grind-text-gtk: --overlay takes names, not {}",
                        other.unwrap_or("nothing")
                    );
                    return ExitCode::FAILURE;
                }
            },
            arg if path.is_none() => path = Some(PathBuf::from(arg)),
            arg => {
                eprintln!(
                    "grind-text-gtk: unexpected argument {}",
                    arg.to_string_lossy()
                );
                return ExitCode::FAILURE;
            }
        }
    }

    // The document is opened before the toolkit starts, so a bad path is a shell error with
    // an exit code rather than an empty window with a dialog in front of it.
    let mut notice = None;
    let named = path.is_some();
    let named_path = path.clone();
    if let Some(given) = path.clone() {
        let read = read(&given).and_then(|(opened, imported)| {
            let taken = app.take_over(opened);
            taken.map_err(|error| Unopened::Failed(error.to_string()))?;
            Ok(imported)
        });
        match read {
            Ok(Some(imported)) => {
                notice = Some(imported);
                path = None;
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!("grind-text-gtk: {}: {error}", given.display());
                if error == Unopened::Other(DocumentKind::Spreadsheet) {
                    eprintln!(
                        "grind-text-gtk: that is a spreadsheet — try: {SHEET_APP} {}",
                        given.display()
                    );
                }
                return ExitCode::FAILURE;
            }
        }
    }
    if guide {
        if let Err(error) = app.open_read_only(grind_open::USER_GUIDE_NAME, grind_open::USER_GUIDE)
        {
            eprintln!("grind-text-gtk: the user guide: {error}");
            return ExitCode::FAILURE;
        }
    } else if !named {
        // An empty document still needs a paragraph to type into.
        let _ = app.insert(0, BlockKind::Paragraph, "");
    }

    let mut flags = gio::ApplicationFlags::HANDLES_OPEN;
    // A running window would take the activation and show its own document instead of the guide.
    if guide {
        flags |= gio::ApplicationFlags::NON_UNIQUE;
    }
    if service {
        flags |= gio::ApplicationFlags::IS_SERVICE;
    }
    let application = adw::Application::builder()
        .application_id(APP_ID)
        .flags(flags)
        .build();
    // What the spreadsheet asks for over the bus: the guide, and a file in a window of its own.
    application.connect_startup(|application| {
        let action = gio::SimpleAction::new("user-guide", None);
        action.connect_activate(glib::clone!(
            #[weak]
            application,
            move |_, _| {
                if let Err(error) = open_guide(&application) {
                    eprintln!("grind-text-gtk: the user guide: {error}");
                }
            }
        ));
        application.add_action(&action);
    });
    application.connect_open(|application, files, _| {
        for path in files.iter().filter_map(gio::prelude::FileExt::path) {
            // Held, or an application without a window yet would end before it has one.
            let held = application.hold();
            let application = application.clone();
            glib::spawn_future_local(async move {
                match open_on_worker(&path).await {
                    Ok(opened) => {
                        let named = opened.imported.is_none().then(|| path.clone());
                        let app = Arc::new(opened.app);
                        let ui = Ui::build(&application, &app, named, Some(opened.pages));
                        if let Some(imported) = opened.imported {
                            ui.adopt_import(imported);
                            ui.window.present();
                        } else {
                            ui.window.present();
                            ui.offer_recovery();
                        }
                    }
                    Err(error) => eprintln!("grind-text-gtk: {}: {error}", path.display()),
                }
                drop(held);
            });
        }
    });
    // A file given while a window of this application is already open goes to that one, which
    // opens it in a window of its own (`connect_open` above); this process has nothing more to do.
    if let Some(given) = &named_path
        && application.register(None::<&gio::Cancellable>).is_ok()
        && application.is_remote()
    {
        let file = gio::File::for_path(given).uri();
        return match application.run_with_args(&["grind-text-gtk", file.as_str()]) {
            code if code == glib::ExitCode::SUCCESS => ExitCode::SUCCESS,
            _ => ExitCode::FAILURE,
        };
    }
    // The document read above is the first window's; a later activation — the desktop's
    // launcher again — is a new, empty one.
    let first = Cell::new(true);
    // Its pages too, so that window never stands there without them.
    let pages = Cell::new(named.then(|| Prepared::new(&app, false)));
    application.connect_activate(move |application| {
        if !first.replace(false) {
            let app = Arc::new(App::new());
            let _ = app.insert(0, BlockKind::Paragraph, "");
            let ui = Ui::build(application, &app, None, None);
            ui.window.present();
            ui.offer_recovery();
            return;
        }
        let ui = Ui::build(application, &app, path.clone(), pages.take());
        if let Some(imported) = notice.clone() {
            ui.adopt_import(imported);
        }
        if names {
            ui.doc.set_names(true);
        }
        if let Some(page) = page {
            ui.doc.show_page(page);
        }
        if let Some(caret) = goto
            .as_deref()
            .and_then(|at| view::caret_of(&ui.app, at).ok())
        {
            ui.doc.go_to_top(caret);
        }
        // A frame to compare is the default size, whatever screen it is drawn on.
        ui.window.set_maximized(render_to.is_none());
        // Drawn at rest: a pane sliding in would be caught wherever it had got to.
        if render_to.is_some()
            && let Some(settings) = gtk::Settings::default()
        {
            settings.set_gtk_enable_animations(false);
        }
        ui.window.present();
        let previewed = preview.then(|| print::preview(&ui)).flatten();
        if let Some(target) = render_to.clone() {
            match &previewed {
                Some(window) => render_once(window.upcast_ref(), target, &ui.window),
                None => render_once(ui.window.upcast_ref(), target, &ui.window),
            }
        } else if notice.is_none() && !guide {
            ui.offer_recovery();
        }
    });

    match application.run_with_args::<&str>(&[]) {
        code if code == glib::ExitCode::SUCCESS => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

/// The window and the pieces that have to be told when something changes.
///
/// Everything here is presentation. The document lives in `App`.
struct Ui {
    app: Arc<App>,
    window: adw::ApplicationWindow,
    /// The bars above and below the page, which focus mode hides.
    bars: adw::ToolbarView,
    /// In focus mode, whether the outline and the Details pane showed before it, to show again.
    focused: Cell<Option<(bool, bool)>>,
    doc: Doc,
    title: adw::WindowTitle,
    toasts: adw::ToastOverlay,
    banner: adw::Banner,
    status: gtk::Label,
    /// At the status line's end, the spelling language, `Spelling: DE` — a menu over `spell-language` and the personal dictionary, the
    /// spreadsheet window's picker (`doc/spelling.md`, "The picker on the status bar").
    spelling_picker: gtk::MenuButton,
    /// Beside it, how large the pages are drawn, as a menu of the zoom actions.
    zoom: gtk::MenuButton,
    address: gtk::Entry,
    goto: gtk::MenuButton,
    undo: gtk::Button,
    redo: gtk::Button,
    /// The formatting bar (`crate::format`), reading and writing through
    /// `App::char_style`/`set_char_style`.
    format: Rc<format::Bar>,
    /// Ctrl+F (`find.rs`).
    find: Rc<find::Find>,
    /// Ctrl+K (`link.rs`).
    link: Rc<link::Editor>,
    /// Guards the code view's own writes from being read back as a cursor move — without it,
    /// painting the projection would immediately move the caret it is reporting on. The
    /// formatting bar keeps its own latch for the same reason, in `format.rs`.
    updating: Cell<bool>,
    /// The two pages of the window: the document, and its projection.
    stack: gtk::Stack,
    /// The navigation pane beside them, and the split that shows or hides it.
    outline: outline::Pane,
    split: adw::OverlaySplitView,
    /// The utility pane, and the split it trails in.
    utility: utility::Utility,
    details: adw::OverlaySplitView,
    source: gtk::TextView,
    /// The code view line the caret's block is on, as last marked. `updating` is not enough: GTK
    /// does not always deliver `notify::cursor-position` inside the call that caused it, so the
    /// handler is made idempotent instead — the same line twice does nothing.
    marked: Cell<Option<usize>>,
    path: RefCell<Option<PathBuf>>,
    /// The full report of the import the open document came from; `None` for one that was not.
    import_report: RefCell<Option<String>>,
    /// The document a banner is offering to hand to the spreadsheet.
    handoff: RefCell<Option<PathBuf>>,
    dirty: Cell<bool>,
    recovery: recovery::Recovery,
    /// The name an imported or recovered document goes by until it is saved.
    imported: RefCell<Option<String>>,
    /// Set by a load and consumed by the change it causes: opening notifies like any other
    /// change and must not leave the new document marked as modified.
    loading: Cell<bool>,
    /// A file is being read and its pages set on a worker thread ([`Ui::load`]).
    opening: Cell<bool>,
    /// The actions [`Ui::set_busy`] switched off, to switch back on.
    parked: RefCell<Vec<gio::SimpleAction>>,
    /// What had the keyboard when [`Ui::set_busy`] shut the window, to be given it back.
    refocus: RefCell<Option<gtk::Widget>>,
    /// A close waiting on a save must not ask again.
    closing: Cell<bool>,
    /// Set by Save and Export Markdown: the next successful save also writes its `.md` twin.
    markdown_twin: Cell<bool>,
    /// Which language spelling is checked in — the person's choice in the menu — and what that
    /// came to for this document (`doc/spelling.md`).
    spelling: Cell<grind_spell::Setting>,
    checked: Cell<Option<grind_spell::Choice>>,
}

impl Ui {
    /// A window on `app`'s document, its `pages` already set or, with `None`, set as it draws.
    fn build(
        application: &adw::Application,
        app: &Arc<App>,
        path: Option<PathBuf>,
        pages: Option<Prepared>,
    ) -> Rc<Self> {
        let doc = Doc::new(app.clone());
        if let Some(pages) = pages {
            doc.adopt(pages);
        }
        let scroller = gtk::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&doc)
            .build();

        // The code view, on the other page of a stack. A stack rather than a paned split: a split
        // is what a person eventually wants, but it is a second viewport to keep in step, and one
        // page at a time carries the correspondence.
        let source = code::build();
        let source_scroller = gtk::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .child(&source)
            .build();
        let stack = gtk::Stack::new();
        stack.add_named(&scroller, Some("document"));
        stack.add_named(&source_scroller, Some("source"));

        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&stack));

        let title = adw::WindowTitle::new(&document_name(path.as_deref()), "");
        let header = adw::HeaderBar::new();
        header.set_title_widget(Some(&title));

        // The navigation pane's own button, first, where GNOME puts a sidebar's.
        let pane = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-symbolic")
            .tooltip_text(tr!("Outline"))
            .action_name("win.outline")
            .build();
        header.pack_start(&pane);

        let open = gtk::Button::from_icon_name("document-open-symbolic");
        open.set_tooltip_text(Some(tr!("Open")));
        open.set_action_name(Some("win.open"));
        header.pack_start(&open);
        let save = gtk::Button::from_icon_name("document-save-symbolic");
        save.set_tooltip_text(Some(tr!("Save")));
        save.set_action_name(Some("win.save"));
        header.pack_start(&save);

        let undo = gtk::Button::from_icon_name("edit-undo-symbolic");
        undo.set_action_name(Some("win.undo"));
        undo.set_tooltip_text(Some(tr!("Undo")));
        let redo = gtk::Button::from_icon_name("edit-redo-symbolic");
        redo.set_action_name(Some("win.redo"));
        redo.set_tooltip_text(Some(tr!("Redo")));
        let history = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        history.add_css_class("linked");
        history.append(&undo);
        history.append(&redo);
        header.pack_start(&history);

        // The differentiator, in the smallest UI it fits in: a document address — `p12`,
        // `#intro`, `§2.1.3` — typed into a popover. `loc.rs` was designed for this, and
        // `§2.1` surviving edits above it is what no other word processor's UI offers.
        let address = gtk::Entry::builder()
            .placeholder_text("p12, #intro, \u{a7}2.1")
            .width_chars(18)
            .build();
        let popover = gtk::Popover::builder().child(&address).build();
        let goto = gtk::MenuButton::builder()
            .icon_name("find-location-symbolic")
            .tooltip_text(tr!("Go to Address"))
            .popover(&popover)
            .build();
        header.pack_start(&goto);
        header.pack_start(&menus::insert_menu());

        let menu = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(&menus::primary_menu())
            .tooltip_text(tr!("Main Menu"))
            .primary(true)
            .build();
        header.pack_end(&menu);
        // The utility pane's toggle, beside the primary menu, as the spreadsheet window has it.
        let details_button = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-right-symbolic")
            .tooltip_text(tr!("Details"))
            .action_name("win.details")
            .build();
        header.pack_end(&details_button);
        let view_button = menus::view_menu(&doc);
        header.pack_end(&view_button);
        // A header bar has no room to teach a key, and a verb nobody can find does not exist.
        let find_command = gtk::Button::builder()
            .icon_name("system-search-symbolic")
            .action_name("win.palette")
            .tooltip_text(tr!("Find a Command (Shift+Ctrl+P)"))
            .build();
        header.pack_end(&find_command);

        // The formatting bar, a second top bar under the header. It is connected to the document
        // in `wire`, because the `Ui` it writes through does not exist yet.
        let format = format::Bar::new(&doc.pango_context());
        let find = find::Find::new(app, &doc);
        let link = link::Editor::new(app, &doc);

        let banner = adw::Banner::new("");
        let status = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        status.add_css_class("dim-label");
        status.set_hexpand(true);
        let spelling_picker = menus::spelling_picker();
        let zoom = gtk::MenuButton::builder()
            .label("100%")
            .tooltip_text(tr!("Zoom"))
            .menu_model(&menus::zoom_menu())
            .direction(gtk::ArrowType::Up)
            .build();
        zoom.add_css_class("flat");
        let status_bar = gtk::Box::builder()
            .margin_start(12)
            .margin_end(6)
            .margin_top(2)
            .margin_bottom(2)
            .build();
        status_bar.append(&status);
        status_bar.append(&zoom);
        status_bar.append(&spelling_picker);

        let utility = utility::Utility::new();
        let details = adw::OverlaySplitView::builder()
            .sidebar_position(gtk::PackType::End)
            .show_sidebar(false)
            .content(&toasts)
            .sidebar(&utility.widget)
            .build();

        // In a scroller, so a window narrower than the bar still fits: the bar scrolls sideways.
        // In a narrow window it moves to the bottom, where a thumb reaches it.
        let format_bar = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_width(true)
            .propagate_natural_height(true)
            .child(&format.widget)
            .build();
        let top_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
        top_slot.append(&format_bar);
        let bottom_slot = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .visible(false)
            .build();
        let content = adw::ToolbarView::builder().content(&details).build();
        content.add_top_bar(&header);
        content.add_top_bar(&top_slot);
        content.add_top_bar(&find.bar);
        content.add_top_bar(&banner);
        content.add_bottom_bar(&bottom_slot);
        content.add_bottom_bar(&status_bar);

        let outline = outline::Pane::new();
        let split = adw::OverlaySplitView::builder()
            .sidebar(&outline.widget)
            .content(&content)
            .min_sidebar_width(180.0)
            .max_sidebar_width(300.0)
            .build();

        let window = adw::ApplicationWindow::builder()
            .application(application)
            .default_width(1100)
            .default_height(760)
            .maximized(true)
            .content(&split)
            .build();
        let narrow = narrow_layout([&split, &details], &format_bar, &top_slot, &bottom_slot);
        // Below 640sp the header keeps the outline, undo, go to, insert and the main menu, which
        // takes in what the hidden buttons did: Open and Save are in it already, Find a Command
        // too, and the View menu, Details included, becomes its submenu.
        for hidden in [
            open.upcast_ref::<gtk::Widget>(),
            save.upcast_ref(),
            find_command.upcast_ref(),
            view_button.upcast_ref(),
            details_button.upcast_ref(),
        ] {
            narrow.add_setter(hidden, "visible", Some(&false.to_value()));
        }
        narrow.add_setter(
            &menu,
            "menu-model",
            Some(&menus::primary_menu_folding_view().to_value()),
        );
        window.add_breakpoint(narrow);
        // The document is what the keys are for, so it starts focused rather than waiting
        // for a click to make the arrows work.
        gtk::prelude::GtkWindowExt::set_focus(&window, Some(&doc));

        let ui = Rc::new(Self {
            app: app.clone(),
            window,
            bars: content,
            focused: Cell::new(None),
            doc,
            stack,
            outline,
            split,
            utility,
            details,
            source,
            marked: Cell::new(None),
            title,
            toasts,
            banner,
            status,
            spelling_picker,
            zoom,
            address,
            goto,
            undo,
            redo,
            format,
            find,
            link,
            updating: Cell::new(false),
            path: RefCell::new(path),
            import_report: RefCell::new(None),
            handoff: RefCell::new(None),
            dirty: Cell::new(false),
            recovery: recovery::Recovery::new(grind_open::copy_text(app.clone())),
            imported: RefCell::new(None),
            loading: Cell::new(false),
            opening: Cell::new(false),
            parked: RefCell::default(),
            refocus: RefCell::new(None),
            closing: Cell::new(false),
            markdown_twin: Cell::new(false),
            // The person's own choice for text documents, remembered across windows and
            // sessions (`grind_spell::preference`) — never the document's.
            spelling: Cell::new(grind_spell::preference::load(
                grind_core::DocumentKind::Text,
            )),
            checked: Cell::new(None),
        });
        ui.wire(application);
        ui.check_spelling();
        ui.check_grammar();
        ui.check_settings();
        let shown = ui.path.borrow().clone();
        if let Some(path) = shown {
            ui.check_whole(&path);
        }
        if ui.app.is_read_only() {
            ui.banner.set_title(tr!("The user guide is read-only."));
            ui.banner.set_button_label(None);
            ui.banner.set_revealed(true);
        }
        ui.refresh();
        ui
    }

    fn wire(self: &Rc<Self>, application: &adw::Application) {
        // The bridge. `Observer` is `Send + Sync` and a widget is neither, so what crosses is
        // a token; the local future does the reading, *after* the mutation that sent it has
        // released the lock (doc/plan.md rule 3).
        let (sender, receiver) = async_channel::unbounded::<()>();
        self.app.set_observer(Arc::new(Bridge(sender)));
        glib::spawn_future_local(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            async move {
                while receiver.recv().await.is_ok() {
                    // Drain: N changes are one repaint, which is what keeps a replace-all
                    // over a long document from queueing a frame per paragraph.
                    while receiver.try_recv().is_ok() {}
                    let edited = !ui.loading.replace(false);
                    ui.dirty.set(edited);
                    if edited {
                        ui.recovery.edited(&ui.name(), ui.path.borrow().as_deref());
                    }
                    ui.doc.invalidate();
                    ui.refresh();
                }
            }
        ));

        self.accept_drops();

        self.outline.connect_go(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |block| {
                ui.doc.go_to_top(grind_text::Caret { block, offset: 0 });
                ui.doc.grab_focus();
            }
        ));
        self.outline.connect_move(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |from, onto| match ui.app.move_section(from, onto) {
                Ok(moved) => ui.doc.go_to_top(grind_text::Caret {
                    block: moved.start,
                    offset: 0,
                }),
                Err(error) => ui.toast(&error.to_string()),
            }
        ));
        self.doc.connect_notice(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |message| ui.toast(&message)
        ));
        self.doc.connect_link(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |href| ui.follow(&href)
        ));
        self.doc.connect_moved(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |_| ui.refresh()
        ));
        self.details.connect_show_sidebar_notify(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |_| ui.show_details()
        ));
        self.doc.connect_zoomed(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |zoom| ui.zoom.set_label(&menus::zoom_label(zoom))
        ));

        self.address.connect_activate(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |entry| {
                match view::caret_of(&ui.app, entry.text().trim()) {
                    Ok(caret) => {
                        entry.set_text("");
                        ui.goto.popdown();
                        ui.doc.go_to(caret);
                        ui.doc.grab_focus();
                    }
                    // Said in the box, which is where the reader is looking — a toast would
                    // land behind the popover it is about. The popover stays open to be fixed.
                    Err(error) => {
                        entry.add_css_class("error");
                        entry.set_tooltip_text(Some(&error));
                    }
                }
            }
        ));
        self.address.connect_changed(|entry| {
            entry.remove_css_class("error");
            entry.set_tooltip_text(None);
        });
        // Opened on where the caret *is*, selected, so the notation is taught by the box that
        // takes it: `p14+11` is visibly the address of here, and typing replaces it.
        if let Some(popover) = self.goto.popover() {
            popover.connect_show(glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |_| {
                    let caret = ui.doc.caret();
                    ui.address
                        .set_text(&grind_text::loc::format_offset(caret.block, caret.offset));
                    ui.address.select_region(0, -1);
                }
            ));
        }

        self.format.connect(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |change| ui.apply_char_style(change)
        ));

        // The banner's one button: hand this document to the shell that does open it.
        self.banner.connect_button_clicked(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |_| ui.hand_over()
        ));

        let starter = gio::SimpleAction::new("new-from-starter", Some(glib::VariantTy::UINT32));
        starter.connect_activate(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |_, at| {
                if let Some(at) = at.and_then(u32::from_variant) {
                    ui.new_from_starter(at as usize);
                }
            }
        ));
        self.window.add_action(&starter);

        for verb in actions() {
            let action = gio::SimpleAction::new(verb.name, None);
            let run = verb.run;
            action.connect_activate(glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |_, _| run(&ui)
            ));
            self.window.add_action(&action);
            if !verb.accels.is_empty() {
                application.set_accels_for_action(&format!("win.{}", verb.name), verb.accels);
            }
        }

        // The two panes and focus mode, as check items: each action's state follows the pane
        // itself, however it was opened — its button, a swipe, focus mode putting it away.
        for (name, split) in [("outline", &self.split), ("details", &self.details)] {
            let action =
                gio::SimpleAction::new_stateful(name, None, &split.shows_sidebar().to_variant());
            action.connect_activate(glib::clone!(
                #[weak]
                split,
                move |_, _| split.set_show_sidebar(!split.shows_sidebar())
            ));
            split.connect_show_sidebar_notify(glib::clone!(
                #[weak]
                action,
                move |split| action.set_state(&split.shows_sidebar().to_variant())
            ));
            self.window.add_action(&action);
            accelerate(application, name);
        }
        let focus = gio::SimpleAction::new_stateful("focus", None, &false.to_variant());
        focus.connect_activate(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |action, _| {
                ui.focus();
                action.set_state(&ui.focused.get().is_some().to_variant());
            }
        ));
        self.window.add_action(&focus);
        accelerate(application, "focus");

        // `doc/view-modes.md` §3.6, stateful because it is a *mode* rather than a verb: the
        // menu item carries its own checkmark, and the same key turns it off. Nothing is
        // written either way, which is why it needs no confirmation and leaves no undo entry.
        let names =
            gio::SimpleAction::new_stateful("show-names", None, &self.doc.names().to_variant());
        names.connect_activate(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |action, _| {
                let on = !ui.doc.names();
                ui.doc.set_names(on);
                action.set_state(&on.to_variant());
            }
        ));
        self.window.add_action(&names);
        accelerate(application, "show-names");

        // The document as its projection, on the other page of the stack. Stateful like
        // `show-names`: a reading that writes nothing, turned off by the same item.
        let source = gio::SimpleAction::new_stateful("show-source", None, &false.to_variant());
        source.connect_activate(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |action, _| {
                let on = ui.stack.visible_child_name().as_deref() != Some("source");
                ui.show_source(on);
                action.set_state(&on.to_variant());
            }
        ));
        self.window.add_action(&source);
        accelerate(application, "show-source");

        // The spelling picker's radio items: one string-valued action whose state is the
        // choice, so the menu ticks the one in effect with no bookkeeping of its own.
        let spelling = gio::SimpleAction::new_stateful(
            "spell-language",
            Some(glib::VariantTy::STRING),
            &grind_spell::preference::load(grind_core::DocumentKind::Text)
                .tag()
                .to_variant(),
        );
        spelling.connect_activate(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |_, target| {
                let Some(target) = target.and_then(gtk::glib::Variant::get::<String>) else {
                    return;
                };
                let setting = grind_spell::Setting::from_tag(&target).unwrap_or_default();
                if let Err(why) =
                    grind_spell::preference::save(grind_core::DocumentKind::Text, setting)
                {
                    ui.toast(&why);
                }
                ui.adopt_spelling(setting);
            }
        ));
        self.window.add_action(&spelling);

        // Grammar's two switches, both settings (`doc/grammar.md` decision 5).
        let setting = grind_grammar::setting::Setting::load();
        for (name, on) in [
            ("check-grammar", setting.check),
            ("grammar-style", setting.style),
        ] {
            let action = gio::SimpleAction::new_stateful(name, None, &on.to_variant());
            action.connect_activate(glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |action, _| {
                    let on = !action
                        .state()
                        .and_then(|s| s.get::<bool>())
                        .unwrap_or(false);
                    action.set_state(&on.to_variant());
                    let mut setting = grind_grammar::setting::Setting::load();
                    let kept = setting.change(|setting| match action.name().as_str() {
                        "check-grammar" => setting.check = on,
                        _ => setting.style = on,
                    });
                    if let Err(why) = kept {
                        ui.toast(&why);
                    }
                    ui.check_grammar();
                }
            ));
            self.window.add_action(&action);
        }

        // Moving the cursor in the source selects the block that line projects — §6.2's map in
        // the direction that has to be built rather than assumed. `notify::cursor-position`
        // rather than a key handler, so a click, a drag and an arrow all reach it.
        self.source
            .buffer()
            .connect_cursor_position_notify(glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |_| ui.source_moved()
            ));

        self.window.connect_close_request(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |_| {
                ui.remember_window();
                ui.confirm_close()
            }
        ));
    }

    /// Keep this window's size, Details pane and zoom for the document it shows.
    fn remember_window(&self) {
        let Some(path) = self.path.borrow().clone() else {
            return;
        };
        let _ = grind_core::remember_window(
            &path,
            grind_core::Remembered {
                width: self.window.default_width(),
                height: self.window.default_height(),
                maximized: self.window.is_maximized(),
                details: self
                    .focused
                    .get()
                    .map_or_else(|| self.details.shows_sidebar(), |(_, details)| details),
                zoom: self.doc.zoom(),
            },
        );
    }

    /// Focus mode, on or off: the bars and the panes go, the window fills the screen and the
    /// line being typed stays at the middle of it. Off, everything comes back as it was.
    fn focus(&self) {
        let on = self.focused.get().is_none();
        self.bars.set_reveal_top_bars(!on);
        self.bars.set_reveal_bottom_bars(!on);
        self.doc.set_centred(on);
        if on {
            self.focused.set(Some((
                self.split.shows_sidebar(),
                self.details.shows_sidebar(),
            )));
            self.split.set_show_sidebar(false);
            self.details.set_show_sidebar(false);
            self.window.fullscreen();
            self.toast(tr!("Focus mode. F11 leaves it."));
        } else if let Some((outline, details)) = self.focused.take() {
            self.split.set_show_sidebar(outline);
            self.details.set_show_sidebar(details);
            self.window.unfullscreen();
        }
    }

    /// Show `path` as a window last showed it, if one did.
    fn recall_window(&self, path: &Path) {
        let Some(seen) = grind_core::recall_window(path) else {
            return;
        };
        self.window.set_default_size(seen.width, seen.height);
        self.window.set_maximized(seen.maximized);
        self.details.set_show_sidebar(seen.details);
        self.doc.set_zoom(seen.zoom, None);
    }

    // --- the code view ---

    /// Switch between the document and its source.
    fn show_source(self: &Rc<Self>, on: bool) {
        self.stack
            .set_visible_child_name(if on { "source" } else { "document" });
        if on {
            self.fill_source();
            let _ = self.source.grab_focus();
        } else {
            gtk::prelude::GtkWindowExt::set_focus(&self.window, Some(&self.doc));
        }
    }

    /// Paint the projection with the caret's block marked. `updating` is raised because placing
    /// the buffer's cursor fires `cursor-position`, and moving the document's caret in answer
    /// would be the view rewriting what it reports on.
    fn fill_source(self: &Rc<Self>) {
        let projection = self.app.project();
        let line = projection.line_of(&grind_text::loc::format(self.doc.caret().block));
        self.updating.set(true);
        code::fill(&self.source, &projection, line);
        self.marked.set(line);
        self.updating.set(false);
    }

    /// The source's cursor moved: put the document's caret in the block that line projects. The
    /// span map hands back `p12`, `#intro` or `§2.1.3`, all of which `loc::parse` takes.
    fn source_moved(self: &Rc<Self>) {
        if self.updating.get() || self.stack.visible_child_name().as_deref() != Some("source") {
            return;
        }
        let line = code::line_at_cursor(&self.source);
        // Already answered — see `marked`. Without this the window hangs.
        if self.marked.get() == Some(line) {
            return;
        }
        self.marked.set(Some(line));
        let projection = self.app.project();
        let Some(address) = projection.address_on_line(line) else {
            return;
        };
        let Ok(caret) = view::caret_of(&self.app, address) else {
            return;
        };
        self.doc.go_to(caret);
        // The tag only — moving the cursor from the handler that runs because the cursor moved
        // is the loop this guard exists for. See `code::mark`.
        code::mark(&self.source, line);
        self.refresh();
    }

    /// The utility pane says what is selected, when it is open.
    fn show_details(&self) {
        if self.details.shows_sidebar() {
            let caret = self.doc.caret();
            let (from, to) = self.doc.selection().unwrap_or((caret, caret));
            self.utility.show(&self.app, from, to);
        }
    }

    /// What the document is called: its file's name, or the one an import goes by until it is saved.
    fn name(&self) -> String {
        match (&*self.path.borrow(), &*self.imported.borrow()) {
            (None, Some(name)) => name.clone(),
            (path, _) => document_name(path.as_deref()),
        }
    }

    /// Everything derived from the document, in one place, run after every change.
    fn refresh(self: &Rc<Self>) {
        self.title.set_title(&if self.app.is_read_only() {
            tr!("User Guide").to_owned()
        } else {
            self.name()
        });
        self.title.set_subtitle(if self.dirty.get() {
            tr!("Unsaved changes")
        } else {
            ""
        });
        self.format.widget.set_sensitive(!self.app.is_read_only());
        self.format.set_markdown(self.app.is_markdown());
        self.outline.update(&self.app, self.doc.caret().block);
        self.undo.set_sensitive(self.app.can_undo());
        self.redo.set_sensitive(self.app.can_redo());
        self.undo
            .set_tooltip_text(Some(&palette::undo(self.app.undo_name())));
        self.redo
            .set_tooltip_text(Some(&palette::redo(self.app.redo_name())));
        self.refresh_formatting();
        self.show_details();
        if let Some(action) = self
            .window
            .lookup_action("alt-text")
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_enabled(self.picture_here().is_some());
        }
        if let Some(action) = self
            .window
            .lookup_action("replace-picture")
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_enabled(self.picture_here().is_some() && !self.app.is_read_only());
        }
        for name in PAGE_ONLY {
            if let Some(action) = self
                .window
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                action.set_enabled(!self.app.is_markdown());
            }
        }
        let table = self.app.table(self.doc.caret().block).is_some();
        for name in [
            "header-row",
            "equal-columns",
            "merge-cells",
            "unmerge-cells",
            "insert-rows",
            "insert-rows-below",
            "insert-cols",
            "insert-cols-right",
            "delete-rows",
            "delete-cols",
        ] {
            if let Some(action) = self
                .window
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                action.set_enabled(table && !self.app.is_read_only());
            }
        }

        let caret = self.doc.caret();
        let counts = self.app.counts();
        let viewport = self.app.get_viewport(caret.block..caret.block + 1);
        let here = match viewport.get(caret.block) {
            Some(block) => {
                self.format
                    .show_block(format::block_style(&block.kind, block.style.as_deref()));
                describe_kind(&block.kind, block.style.as_deref())
            }
            None => String::new(),
        };
        // In words, for a reader: what kind of paragraph this is and how long the document is. The
        // caret's address is the go-to box's, shown when it opens.
        let selected = self
            .doc
            .selection()
            .map_or_default(|(from, to)| self.app.counts_between(from, to));
        let words = length(counts, selected);
        // The language is the picker's to say, at the line's end.
        self.reconsider_spelling(counts.words);
        let parts: Vec<String> = [
            self.doc
                .page_of_caret()
                .map(|(page, of)| tr!("Page {page} of {of}", page = page, of = of)),
            (!here.is_empty()).then_some(here),
            Some(words),
        ]
        .into_iter()
        .flatten()
        .collect();
        self.status.set_text(&parts.join("  ·  "));
        self.status.set_tooltip_text(Some(&tr!(
            "At {place} — {count} blocks",
            place = grind_text::loc::format_offset(caret.block, caret.offset),
            count = counts.blocks
        )));
    }

    /// Attach a dictionary for the language the Spelling menu says — on every open, and when
    /// the menu changes (`doc/spelling.md`). A document in a language there is no dictionary for
    /// is not checked, and says so once rather than underlining every word.
    fn check_spelling(self: &Rc<Self>) {
        // A document opened to be read has no misspellings anybody could correct.
        self.spelling_picker.set_visible(!self.app.is_read_only());
        if self.app.is_read_only() {
            self.app.set_lexicon(None);
            self.doc.set_speller(None);
            return;
        }
        let setting = self.spelling.get();
        self.spelling_picker.set_label(&setting.chip());
        self.spelling_picker.set_tooltip_text(Some(&tr!(
            "Spelling: {language} — click to choose",
            language = grind_core::said(setting.label())
        )));
        match setting.apply(&self.app) {
            Ok(Some((choice, speller))) => {
                self.checked.set(Some(choice));
                self.doc.set_speller(Some(speller));
            }
            Ok(None) => {
                self.checked.set(None);
                self.doc.set_speller(None);
            }
            Err(why) => {
                self.checked.set(None);
                self.doc.set_speller(None);
                self.toast(&tr!("Spelling is not checked: {why}", why = why));
            }
        }
    }

    /// Check spelling here as `setting` says.
    fn adopt_spelling(self: &Rc<Self>, setting: grind_spell::Setting) {
        self.spelling.set(setting);
        if let Some(action) = self.window.lookup_action("spell-language") {
            action.change_state(&setting.tag().to_variant());
        }
        self.check_spelling();
        self.refresh();
    }

    /// Preferences at `page`, this window following a setting changed there.
    fn preferences(self: &Rc<Self>, page: preferences::Page) {
        let ui = self.clone();
        preferences::present(&self.window, page, move |key| {
            if key == "spelling.text" {
                ui.adopt_spelling(grind_spell::preference::load(
                    grind_core::DocumentKind::Text,
                ));
            } else if key.starts_with("grammar.") {
                let setting = grind_grammar::setting::Setting::load();
                for (name, on) in [
                    ("check-grammar", setting.check),
                    ("grammar-style", setting.style),
                ] {
                    if let Some(action) = ui.window.lookup_action(name) {
                        action.change_state(&on.to_variant());
                    }
                }
                ui.check_grammar();
            }
        });
    }

    /// Attach the built-in grammar checker as the remembered setting says, with the person's
    /// ignored rules left undrawn (`doc/grammar.md`).
    fn check_grammar(self: &Rc<Self>) {
        let setting = grind_grammar::setting::Setting::load();
        let checker = grind_grammar::checker(&setting).filter(|_| !self.app.is_read_only());
        self.app.set_checker(checker);
        self.doc.queue_draw();
    }

    /// While the language is only a guess — a new document, or one stating none — guess again
    /// as it grows, so the first sentences typed into an empty window decide it rather than
    /// the desktop's language (`grind_spell::reguess`).
    fn reconsider_spelling(self: &Rc<Self>, words: usize) {
        if let Some(choice) = self.checked.get()
            && grind_spell::reguess(&self.app, self.spelling.get(), choice, words)
        {
            self.check_spelling();
        }
    }

    /// What the document is called, for a PDF of it: its file's name without the ending.
    fn stem(&self) -> Option<String> {
        let path = self.path.borrow();
        let stem = path.as_deref()?.file_stem()?;
        Some(stem.to_string_lossy().into_owned())
    }

    /// The document as a PDF, for `print.rs`.
    fn pdf(
        &self,
        options: &grind_print::Options,
    ) -> Result<(Vec<u8>, grind_print::Report), String> {
        grind_print::export(&self.app, grind_print::fonts_for(&self.app), options)
    }

    /// The pages that PDF has, for `print.rs`.
    fn pages(
        &self,
        options: &grind_print::Options,
    ) -> Result<(grind_print::ops::Document, grind_print::Typesetter), String> {
        let fonts = grind_print::fonts_for(&self.app);
        Ok(grind_print::typeset(&self.app, fonts, options))
    }

    fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(text));
    }

    /// Say what is wrong with the person's settings, if anything is, until it is dismissed.
    fn check_settings(&self) {
        if let Some(wrong) = grind_spell::preference::settings().notice() {
            self.stay(&wrong);
        }
    }

    /// Say that the file just opened from `path` ended in the middle, if it did.
    fn check_whole(&self, path: &Path) {
        if self.app.is_cut_short() {
            self.stay(&grind_open::cut_short(&path.display().to_string()));
        }
    }

    /// A toast that stays until it is dismissed, however long it is.
    fn stay(&self, text: &str) {
        let said = gtk::Label::builder().label(text).wrap(true).build();
        self.toasts
            .add_toast(adw::Toast::builder().custom_title(&said).timeout(0).build());
    }

    /// Undo, or with `back` false redo, and light up what came back.
    fn step_back(&self, back: bool) {
        let stepped = if back {
            self.app.undo()
        } else {
            self.app.redo()
        };
        if !stepped {
            return;
        }
        if let Some(blocks) = self.app.touched() {
            self.doc.flash(blocks);
        }
        if let Some(caret) = self.app.landed() {
            self.doc.go_to(caret);
        }
    }

    /// An imported document's report kept for *Import Report*, and a loss as a toast that stays
    /// until it is dismissed; a clean import says nothing.
    fn adopt_import(&self, imported: Imported) {
        let name = Path::new(&imported.name).file_name().unwrap_or_default();
        *self.imported.borrow_mut() = Some(name.to_string_lossy().into_owned());
        *self.import_report.borrow_mut() = Some(imported.report);
        self.title.set_title(&self.name());
        if let Some(warning) = imported.warning {
            let toast = adw::Toast::builder()
                .title(&warning)
                .timeout(0)
                .button_label(tr!("Details"))
                .action_name("win.import-report")
                .build();
            self.toasts.add_toast(toast);
        }
    }

    /// *Import Report*: everything the import carried and did not.
    fn import_report(&self) {
        match &*self.import_report.borrow() {
            Some(report) => {
                report::dialog(tr!("Import Report"), report).present(Some(&self.window));
            }
            None => self.toast(tr!("This document was not imported")),
        }
    }

    // --- files ---

    fn save(self: &Rc<Self>) {
        let path = self.path.borrow().clone();
        match path {
            Some(path) => self.write(&path),
            None => self.save_as(),
        }
    }

    fn write(self: &Rc<Self>, path: &Path) {
        self.app
            .set_anonymous(grind_core::Person::remembered().anonymous);
        match self
            .app
            .save_file(path, grind_core::Settings::here().document_form())
        {
            Ok(()) => {
                *self.path.borrow_mut() = Some(path.to_owned());
                *self.imported.borrow_mut() = None;
                self.dirty.set(false);
                self.recovery.let_go();
                // No "Saved" toast: the subtitle clearing is the confirmation, and routine
                // success asking to be noticed is noise. A save that *fails* still says so.
                self.refresh();
                remember_recent(path);
                // A Markdown document's save is its Markdown already.
                if self.markdown_twin.take() && !self.app.is_markdown() {
                    self.write_markdown_twin(path);
                }
                if self.closing.get() {
                    self.window.close();
                }
            }
            Err(error) => {
                // A failed save cancels the close, or the work is gone.
                self.closing.set(false);
                self.markdown_twin.set(false);
                self.toast(&tr!("Could not save: {error}", error = error));
            }
        }
    }

    fn save_as(self: &Rc<Self>) {
        let form = grind_core::Settings::here().document_form();
        let dialog = gtk::FileDialog::builder()
            .title(tr!("Save As"))
            .filters(&text_save_filters(form))
            .initial_name(save_name(
                self.path.borrow().as_deref(),
                self.imported.borrow().as_deref(),
                form,
            ))
            .build();
        dialog.save(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |result| if let Some(path) = result.ok().and_then(|file| file.path()) {
                    ui.write(&path);
                } else {
                    ui.closing.set(false);
                    ui.markdown_twin.set(false);
                }
            ),
        );
    }

    /// File ▸ Save and Export Markdown — Save, then the whole document as CommonMark beside it
    /// under the same stem (`notes.fodt` → `notes.md`), overwriting what is there; `grind text
    /// export-md` from the CLI. A document with no path asks for one first.
    fn save_and_export_markdown(self: &Rc<Self>) {
        self.markdown_twin.set(true);
        self.save();
    }

    fn write_markdown_twin(&self, path: &Path) {
        let twin = path.with_extension("md");
        let pictures = grind_text::commonmark::Pictures::beside(&document_name(Some(&twin)));
        match self
            .app
            .export_markdown(0..self.app.block_count(), &pictures)
            .map_err(|error| error.to_string())
            .and_then(|exported| {
                exported.save(&twin)?;
                Ok(exported.summary(&document_name(Some(&twin))))
            }) {
            Ok(said) => self.toast(&tr!("Saved. {report}", report = said)),
            Err(error) => self.toast(&tr!("Saved, but could not export: {error}", error = error)),
        }
    }

    fn open(self: &Rc<Self>) {
        self.confirm_discard(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move || {
                let dialog = gtk::FileDialog::builder()
                    .title(tr!("Open"))
                    .filters(&text_filters())
                    .build();
                dialog.open(
                    Some(&ui.window),
                    gio::Cancellable::NONE,
                    glib::clone!(
                        #[strong]
                        ui,
                        move |result| {
                            if let Some(path) = result.ok().and_then(|file| file.path()) {
                                ui.load(&path);
                            }
                        }
                    ),
                );
            }
        ));
    }

    /// A file dropped on the window: a document opens as File ▸ Open would open it, a picture
    /// goes in at the caret, and anything else is refused in words (`grind_open::dropped`).
    fn accept_drops(self: &Rc<Self>) {
        let target = gtk::DropTarget::new(
            gtk::gdk::FileList::static_type(),
            gtk::gdk::DragAction::COPY,
        );
        let ui = Rc::downgrade(self);
        target.connect_drop(move |_, value, _, _| {
            let (Some(ui), Ok(files)) = (ui.upgrade(), value.get::<gtk::gdk::FileList>()) else {
                return false;
            };
            let Some(path) = files.files().first().and_then(gio::prelude::FileExt::path) else {
                return false;
            };
            // After the drop has finished: an open rebuilds what the pointer is over.
            glib::idle_add_local_once(move || ui.drop_file(&path));
            true
        });
        self.window.add_controller(target);
    }

    fn drop_file(self: &Rc<Self>, path: &Path) {
        if self.opening.get() {
            return self.toast(grind_core::said(STILL_OPENING));
        }
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                return self.toast(&tr!(
                    "Could not read {file}: {error}",
                    file = path.display(),
                    error = error
                ));
            }
        };
        let name = path.display().to_string();
        match grind_open::dropped(&name, &bytes, Some(DocumentKind::Text)) {
            grind_open::Dropped::Open => {
                let path = path.to_owned();
                self.confirm_discard(glib::clone!(
                    #[strong(rename_to = ui)]
                    self,
                    move || ui.load(&path)
                ));
            }
            grind_open::Dropped::Insert => self.embed_image(path),
            grind_open::Dropped::Refuse => {
                self.toast(&grind_open::refusal(&name, Some(DocumentKind::Text)));
            }
        }
    }

    /// Open `path` in this window. Reading, importing and setting the pages run on a worker
    /// thread with an `App` of their own, so the window stays drawn however long the document
    /// is, and keeps the one it has when the open fails.
    fn load(self: &Rc<Self>, path: &Path) {
        if self.opening.replace(true) {
            return self.toast(grind_core::said(STILL_OPENING));
        }
        let notice = adw::Toast::builder()
            .title(tr!(
                "Opening {file} — a large file takes a while…",
                file = document_name(Some(path))
            ))
            .timeout(0)
            .build();
        // Said only when the open is still going after a moment, or every small file flashes it.
        let pending = Rc::new(Cell::new(true));
        glib::timeout_add_local_once(
            std::time::Duration::from_millis(400),
            glib::clone!(
                #[strong(rename_to = toasts)]
                self.toasts,
                #[strong]
                notice,
                #[strong]
                pending,
                move || {
                    if pending.get() {
                        toasts.add_toast(notice);
                    }
                }
            ),
        );
        self.set_busy(true);
        let (ui, path) = (self.clone(), path.to_owned());
        glib::spawn_future_local(async move {
            let opened = open_on_worker(&path).await;
            pending.set(false);
            notice.dismiss();
            ui.set_busy(false);
            ui.opening.set(false);
            match opened {
                Ok(opened) => ui.show_opened(&path, opened),
                // Cross-app handoff (`doc/suite.md`): opening a spreadsheet here must not
                // fail obscurely.
                Err(Unopened::Other(DocumentKind::Spreadsheet)) => ui.offer_handoff(&path),
                Err(error) => ui.toast(&tr!("Could not open: {error}", error = error)),
            }
            ui.refresh();
        });
    }

    /// Say what an earlier session left unsaved, when it left anything.
    fn offer_recovery(self: &Rc<Self>) {
        let path = self.path.borrow().clone();
        recovery::offer(
            &self.window,
            &self.toasts,
            KIND,
            path.as_deref(),
            glib::clone!(
                #[weak(rename_to = ui)]
                self,
                move |left| ui.confirm_discard(glib::clone!(
                    #[strong]
                    ui,
                    move || ui.recover(left.clone())
                ))
            ),
        );
    }

    /// Show what `left` holds: unsaved, and going on with its copy.
    fn recover(self: &Rc<Self>, left: grind_open::Left) {
        if self.opening.replace(true) {
            return self.toast(grind_core::said(STILL_OPENING));
        }
        self.set_busy(true);
        let ui = self.clone();
        glib::spawn_future_local(async move {
            let work = left.clone();
            let opened = gio::spawn_blocking(move || {
                let (document, taken) = work.open()?;
                let grind_open::Document::Text(app) = document else {
                    return Err(Unopened::Other(work.kind));
                };
                let pages = Prepared::new(&app, false);
                Ok((*app, pages, taken))
            })
            .await;
            ui.set_busy(false);
            ui.opening.set(false);
            match opened {
                Ok(Ok(opened)) => ui.show_recovered(&left, opened),
                Ok(Err(error)) => ui.toast(&tr!("Could not recover: {error}", error = error)),
                Err(_) => ui.toast(tr!(
                    "Could not recover: the work was too much for the reader"
                )),
            }
            ui.refresh();
        });
    }

    fn show_recovered(
        self: &Rc<Self>,
        left: &grind_open::Left,
        (app, pages, taken): (App, Prepared, grind_open::Taken),
    ) {
        if let Err(error) = self.app.take_over(app) {
            return self.toast(&tr!("Could not recover: {error}", error = error));
        }
        let copier = grind_open::copy_text(self.app.clone());
        self.recovery.resume(taken, copier);
        self.doc.adopt(pages);
        *self.path.borrow_mut() = left.saves_to().map(Path::to_owned);
        *self.imported.borrow_mut() = Some(left.title());
        *self.import_report.borrow_mut() = None;
        self.banner.set_revealed(false);
        self.doc.reset();
        self.check_spelling();
        self.dirty.set(true);
        self.toast(recovery::said(left));
    }

    fn show_opened(self: &Rc<Self>, path: &Path, opened: Opened) {
        self.remember_window();
        // An open is no edit, but an import has never been saved: it leaves the window dirty.
        self.loading.set(opened.imported.is_none());
        if let Err(error) = self.app.take_over(opened.app) {
            self.loading.set(false);
            return self.toast(&tr!("Could not open: {error}", error = error));
        }
        self.recovery.let_go();
        self.doc.adopt(opened.pages);
        *self.imported.borrow_mut() = None;
        *self.path.borrow_mut() = opened.imported.is_none().then(|| path.to_owned());
        self.banner.set_revealed(false);
        *self.import_report.borrow_mut() = None;
        self.doc.reset();
        self.check_spelling();
        if let Some(imported) = opened.imported {
            self.adopt_import(imported);
        } else {
            remember_recent(path);
            self.recall_window(path);
            self.check_whole(path);
            self.offer_recovery();
        }
    }

    /// Shut the window against edits while a worker thread opens another document: the page, the
    /// bars, the panes and every action, which takes the menus, the buttons and the accelerators
    /// with it. The caller refreshes once it is open again.
    fn set_busy(&self, busy: bool) {
        if busy {
            self.refocus
                .replace(gtk::prelude::GtkWindowExt::focus(&self.window));
        }
        for widget in [
            self.stack.upcast_ref::<gtk::Widget>(),
            self.format.widget.upcast_ref(),
            self.find.bar.upcast_ref(),
            &self.outline.widget,
            self.utility.widget.upcast_ref(),
        ] {
            widget.set_sensitive(!busy);
        }
        if busy {
            self.undo.set_sensitive(false);
            self.redo.set_sensitive(false);
            let mut parked = self.parked.borrow_mut();
            for name in self.window.list_actions() {
                if let Some(action) = self
                    .window
                    .lookup_action(&name)
                    .and_downcast::<gio::SimpleAction>()
                    && action.is_enabled()
                {
                    action.set_enabled(false);
                    parked.push(action);
                }
            }
        } else {
            for action in self.parked.borrow_mut().drain(..) {
                action.set_enabled(true);
            }
            // Only into a window nothing else has taken the keyboard in meanwhile.
            if let Some(widget) = self.refocus.take()
                && gtk::prelude::GtkWindowExt::focus(&self.window).is_none()
            {
                widget.grab_focus();
            }
        }
    }

    /// File ▸ Import Markdown… — a markdown file read in before the caret's block, one undo
    /// step (`App::import_markdown`), where Open would make it a document of its own.
    fn import_markdown(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder()
            .title(tr!("Import Markdown"))
            .filters(&markdown_filters())
            .build();
        dialog.open(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |result| {
                    let Some(path) = result.ok().and_then(|file| file.path()) else {
                        return;
                    };
                    let text = match std::fs::read(&path) {
                        Ok(bytes) => String::from_utf8(bytes)
                            .map_err(|_| tr!("{file}: not UTF-8", file = path.display())),
                        Err(error) => Err(format!("{}: {error}", path.display())),
                    };
                    let block = ui.doc.caret().block;
                    let resolve = grind_text::commonmark::beside(&path);
                    match text.and_then(|text| {
                        ui.app
                            .import_markdown(block, &text, &resolve)
                            .map_err(|error| error.to_string())
                    }) {
                        Ok(count) => {
                            ui.doc.go_to(grind_text::Caret { block, offset: 0 });
                            ui.toast(&tr_n!(
                                "Imported {count} block from Markdown",
                                "Imported {count} blocks from Markdown",
                                count
                            ));
                        }
                        Err(error) => ui.toast(&tr!("Could not import: {error}", error = error)),
                    }
                }
            ),
        );
    }

    /// File ▸ Export Markdown… — the blocks the selection touches, or the whole document with
    /// none, as CommonMark. Writes a file and changes nothing.
    fn export_markdown(self: &Rc<Self>) {
        let stem = self
            .path
            .borrow()
            .as_deref()
            .and_then(Path::file_stem)
            .map_or_else(
                || tr!("Untitled").to_owned(),
                |s| s.to_string_lossy().into_owned(),
            );
        let dialog = gtk::FileDialog::builder()
            .title(tr!("Export Markdown"))
            .filters(&markdown_filters())
            .initial_name(format!("{stem}.md"))
            .build();
        dialog.save(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |result| {
                    let Some(path) = result.ok().and_then(|file| file.path()) else {
                        return;
                    };
                    let blocks = match ui.doc.selection() {
                        Some((from, to)) => from.block..to.block + 1,
                        None => 0..ui.app.block_count(),
                    };
                    let pictures =
                        grind_text::commonmark::Pictures::beside(&path.display().to_string());
                    match ui
                        .app
                        .export_markdown(blocks, &pictures)
                        .map_err(|error| error.to_string())
                        .and_then(|exported| exported.save(&path))
                    {
                        Ok(said) => ui.toast(&said),
                        Err(error) => ui.toast(&tr!("Could not export: {error}", error = error)),
                    }
                }
            ),
        );
    }

    /// Follow a link: `#name` is a bookmark in this document and a jump; a web or mail address is
    /// handed to the desktop, which knows what opens it. Any other scheme (`file:`, `smb:`, an
    /// application's own) came from the document, so it is shown and asked about first.
    fn follow(self: &Rc<Self>, href: &str) {
        if href.starts_with('#') {
            match view::caret_of(&self.app, href) {
                Ok(caret) => self.doc.go_to(caret),
                Err(error) => self.toast(&error),
            }
            return;
        }
        if grind_core::is_web_or_mail(href) {
            return self.launch(href);
        }
        let dialog = adw::AlertDialog::new(
            Some(tr!("Open This Link?")),
            Some(&tr!(
                "It is not a web or mail address, and opening it may start another program:\n\n{href}",
                href = href
            )),
        );
        dialog.add_response("cancel", tr!("Cancel"));
        dialog.add_response("open", tr!("Open"));
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let href = href.to_owned();
        dialog.choose(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |response| {
                    if response == "open" {
                        ui.launch(&href);
                    }
                }
            ),
        );
    }

    fn launch(self: &Rc<Self>, href: &str) {
        gtk::UriLauncher::new(href).launch(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |result| {
                    if let Err(error) = result {
                        ui.toast(&tr!("Could not open the link: {error}", error = error));
                    }
                }
            ),
        );
    }

    /// The banner that says "this is a spreadsheet", with the button that opens it there.
    fn offer_handoff(self: &Rc<Self>, path: &Path) {
        *self.handoff.borrow_mut() = Some(path.to_owned());
        self.banner.set_title(&tr!(
            "{file} is a spreadsheet.",
            file = document_name(Some(path))
        ));
        self.banner.set_button_label(Some(tr!("Open in Sheet")));
        self.banner.set_revealed(true);
    }

    fn hand_over(self: &Rc<Self>) {
        let Some(path) = self.handoff.borrow_mut().take() else {
            return;
        };
        self.banner.set_revealed(false);
        let ui = self.clone();
        let spawned = path.clone();
        sibling::open(SHEET_ID, &path, move || {
            match std::process::Command::new(SHEET_APP).arg(&spawned).spawn() {
                Ok(_) => {}
                // Saying plainly that the sibling is not installed, which is what
                // `doc/suite.md` asks for — the alternative is a button that silently does
                // nothing.
                Err(_) => ui.toast(&tr!("{program} is not installed", program = SHEET_APP)),
            }
        });
    }

    fn new_document(self: &Rc<Self>) {
        // There is no `App::reset`, and there does not need to be: an empty document written
        // and read back is one, through the same path a file takes.
        let Ok(bytes) = grind_text::write_bytes(&grind_text::Document::default(), Form::Flat)
        else {
            return;
        };
        self.replace_with("untitled.fodt", bytes);
    }

    /// *New from Starter*: `grind_open::STARTERS[at]`, unsaved, in place of this document.
    fn new_from_starter(self: &Rc<Self>, at: usize) {
        let Some(starter) = grind_open::STARTERS
            .get(at)
            .filter(|starter| starter.kind == KIND)
        else {
            return;
        };
        match starter.document(None) {
            Ok(bytes) => self.replace_with(starter.name, bytes),
            Err(error) => self.toast(&error),
        }
    }

    /// `bytes` in place of this document, with no path for Save to write over — once unsaved work
    /// has been dealt with.
    fn replace_with(self: &Rc<Self>, name: &'static str, bytes: Vec<u8>) {
        self.confirm_discard(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move || {
                ui.loading.set(true);
                if ui.app.open_bytes(name, &bytes).is_ok() {
                    ui.recovery.let_go();
                    *ui.imported.borrow_mut() = None;
                    *ui.path.borrow_mut() = None;
                    ui.banner.set_revealed(false);
                    if ui.app.block_count() == 0 {
                        let _ = ui.app.insert(0, BlockKind::Paragraph, "");
                    }
                    ui.doc.reset();
                    ui.check_spelling();
                }
            }
        ));
    }

    fn confirm_discard(self: &Rc<Self>, then: impl Fn() + 'static) {
        if !self.dirty.get() {
            then();
            return;
        }
        unsaved::discard(&self.window, then);
    }

    // --- the document, as a whole ---

    /// `grind text lint` with a list in front of it. A jump goes through `view::caret_of`, as the
    /// outline dialog and the go-to box do.
    fn lint(self: &Rc<Self>) {
        let app = self.app.clone();
        lint::dialog(
            move |options| app.lint(options),
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |address: &str| {
                    if let Ok(caret) = view::caret_of(&ui.app, address) {
                        ui.doc.go_to(caret);
                        ui.doc.grab_focus();
                    }
                    true
                }
            ),
        )
        .present(Some(&self.window));
    }

    /// The other half of `grind text words`: what is in this document, counted.
    fn word_count(self: &Rc<Self>) {
        let counts = self.app.counts();
        self.toast(&tr!("{words} words · {characters} characters · {blocks} blocks · {headings} headings · {minutes} min read", words = counts.words, characters = counts.characters, blocks = counts.blocks, headings = counts.headings, minutes = counts.reading_minutes()));
    }

    /// Make the caret's block this kind, wearing this named paragraph style — `grind text kind`
    /// and `grind text style` in one gesture.
    ///
    /// **The style is only taken off when this window put it on**: `Title` and `Subtitle` are the
    /// names it applies, so choosing Paragraph after one clears it; a document's own `Quotations`
    /// is kept, not thrown away by a menu item.
    ///
    /// Two calls where both change, and so two undo steps in that case: a third core method
    /// batching them would have no CLI verb (rule 4).
    fn set_kind(self: &Rc<Self>, kind: BlockKind, style: Option<&str>) {
        let index = self.doc.caret().block;
        let viewport = self.app.get_viewport(index..index + 1);
        let Some(block) = viewport.get(index) else {
            return;
        };
        let was = block.style.clone();
        let ours = matches!(was.as_deref(), Some("Title" | "Subtitle"));
        let wanted = match (style, ours) {
            (Some(name), _) => Some(name.to_owned()),
            (None, true) => None,
            // Somebody else's name on the block: left exactly as it is.
            (None, false) => was.clone(),
        };
        if block.kind != kind
            && let Err(error) = self.app.set_kind(index, kind)
        {
            return self.toast(&error.to_string());
        }
        if wanted != was
            && let Err(error) = self.app.set_style(index..index + 1, wanted)
        {
            self.toast(&error.to_string());
        }
    }

    /// Make the caret's block a heading at this level.
    fn heading(self: &Rc<Self>, level: u32) {
        self.set_kind(BlockKind::Heading { level }, None);
    }

    /// Make a list of the touched blocks, or switch the one they are in (`App::set_list`).
    fn list(self: &Rc<Self>, numbered: bool) {
        let (first, last) = self.touched().into_inner();
        if let Err(error) = self.app.set_list(first..last + 1, numbered) {
            self.toast(&error.to_string());
        }
    }

    /// The two menu items beside Tab and Shift+Tab. Same call the keys make, and it says so
    /// when there is nothing to indent — a menu item that silently does nothing is one the
    /// user reports as broken.
    fn indent(self: &Rc<Self>, by: i32) {
        if !self.doc.indent(by) {
            self.toast(tr!(
                "Only a list item can be indented — make one first (Ctrl+L)."
            ));
        }
    }

    /// The blocks a paragraph verb acts on: every one the selection touches, or the caret's.
    fn touched(&self) -> std::ops::RangeInclusive<usize> {
        match self.doc.selection() {
            Some((from, to)) => from.block..=to.block,
            None => self.doc.caret().block..=self.doc.caret().block,
        }
    }

    /// *Move Paragraph Up / Down*, with the selection going along.
    fn shift_paragraphs(self: &Rc<Self>, up: bool) {
        let selection = self.doc.selection();
        let caret = self.doc.caret();
        if let Err(why) = grind_text::blocks::shift(&self.app, self.touched(), up) {
            return self.toast(&why);
        }
        let step = |c: grind_text::Caret| grind_text::Caret {
            block: if up { c.block - 1 } else { c.block + 1 },
            ..c
        };
        match selection {
            Some((from, to)) => self.doc.select(step(from), step(to)),
            None => self.doc.go_to(step(caret)),
        }
    }

    /// *Delete Paragraph*, the caret at the start of what followed.
    fn delete_paragraphs(self: &Rc<Self>) {
        match grind_text::blocks::remove(&self.app, self.touched()) {
            Ok(block) => self.doc.go_to(grind_text::Caret { block, offset: 0 }),
            Err(why) => self.toast(&why),
        }
    }

    /// One question with an entry in an alert, the answer handed to `then` when it is confirmed.
    fn ask(
        self: &Rc<Self>,
        title: &str,
        body: &str,
        default: &str,
        then: impl Fn(&Rc<Self>, String) + 'static,
    ) {
        let entry = gtk::Entry::builder()
            .text(default)
            .activates_default(true)
            .build();
        let dialog = adw::AlertDialog::new(Some(title), Some(body));
        dialog.set_extra_child(Some(&entry));
        dialog.add_response("cancel", tr!("Cancel"));
        dialog.add_response("ok", tr!("OK"));
        dialog.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("ok"));
        dialog.set_close_response("cancel");
        dialog.choose(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |response| {
                    if response == "ok" {
                        then(&ui, entry.text().trim().to_owned());
                    }
                }
            ),
        );
    }

    /// *Bookmark Here…* — a name, then `App::set_bookmark` on the caret's block, and the bookmark
    /// overlay on so it can be seen.
    fn add_bookmark(self: &Rc<Self>) {
        self.ask(
            tr!("Bookmark"),
            tr!("A name for this paragraph, to go to by address (#name)."),
            "",
            |ui, name| {
                let name = name.trim_start_matches('#').to_owned();
                if name.is_empty() {
                    return;
                }
                match ui.app.set_bookmark(&name, Some(ui.doc.caret().block)) {
                    Ok(_) => ui.toast(&tr!("#{name} anchored here", name = name)),
                    Err(error) => ui.toast(&error.to_string()),
                }
            },
        );
    }

    /// *Insert Footnote…* and *Insert Endnote…* — the note's text, cited at the caret.
    fn insert_note(self: &Rc<Self>, endnote: bool) {
        let title = if endnote {
            tr!("Endnote")
        } else {
            tr!("Footnote")
        };
        self.ask_lines(
            title,
            tr!("The note's text, a line per paragraph."),
            "",
            move |ui, text| {
                if let Err(error) = ui.app.insert_note(ui.doc.caret(), endnote, &text) {
                    ui.toast(&error.to_string());
                }
            },
        );
    }

    /// *Edit Note…* — the text of the note cited at the caret or just before it.
    fn edit_note(self: &Rc<Self>) {
        let Some((mark, text)) = self.app.note_near(self.doc.caret()) else {
            self.toast(tr!("No footnote or endnote is cited at the caret"));
            return;
        };
        self.ask_lines(
            tr!("Note"),
            tr!("A line per paragraph."),
            &text,
            move |ui, text| {
                if let Err(error) = ui.app.set_note_text(mark, &text) {
                    ui.toast(&error.to_string());
                }
            },
        );
    }

    /// [`Self::ask`] with a field of several lines, for a note's paragraphs.
    fn ask_lines(
        self: &Rc<Self>,
        title: &str,
        body: &str,
        default: &str,
        then: impl Fn(&Rc<Self>, String) + 'static,
    ) {
        let field = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .accepts_tab(false)
            .height_request(96)
            .width_request(320)
            .build();
        field.buffer().set_text(default);
        let dialog = adw::AlertDialog::new(Some(title), Some(body));
        dialog.set_extra_child(Some(
            &gtk::ScrolledWindow::builder()
                .child(&field)
                .has_frame(true)
                .build(),
        ));
        dialog.add_response("cancel", tr!("Cancel"));
        dialog.add_response("ok", tr!("OK"));
        dialog.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        dialog.set_close_response("cancel");
        dialog.choose(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |response| {
                    if response == "ok" {
                        let buffer = field.buffer();
                        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
                        then(&ui, text.trim_end().to_owned());
                    }
                }
            ),
        );
    }

    /// *Paragraph Style Name…* — `App::set_style` over the touched blocks; empty removes it.
    fn name_style(self: &Rc<Self>) {
        let current = self
            .app
            .get_viewport(self.touched().start().to_owned()..self.touched().start() + 1)
            .iter()
            .next()
            .and_then(|block| block.style.clone())
            .unwrap_or_default();
        self.ask(
            tr!("Paragraph Style"),
            tr!("A style name, kept in the document and not interpreted. Empty removes it."),
            &current,
            |ui, name| {
                let touched = ui.touched();
                let style = (!name.is_empty()).then_some(name);
                if let Err(error) = ui.app.set_style(*touched.start()..touched.end() + 1, style) {
                    ui.toast(&error.to_string());
                }
            },
        );
    }

    /// Insert a table below the caret's block — `grind text table`. Two spin buttons and nothing
    /// else: a table's size is all this window authors about one, since a table's own style is
    /// read from a file and never written.
    fn insert_table(self: &Rc<Self>) {
        let rows = gtk::SpinButton::with_range(1.0, 64.0, 1.0);
        rows.set_value(3.0);
        let columns = gtk::SpinButton::with_range(1.0, 16.0, 1.0);
        columns.set_value(3.0);

        let grid = gtk::Grid::builder()
            .row_spacing(8)
            .column_spacing(12)
            .margin_top(6)
            .build();
        for (row, (label, spin)) in [(tr!("Rows"), &rows), (tr!("Columns"), &columns)]
            .iter()
            .enumerate()
        {
            let caption = gtk::Label::builder().label(*label).xalign(1.0).build();
            grid.attach(&caption, 0, row as i32, 1, 1);
            grid.attach(*spin, 1, row as i32, 1, 1);
        }

        let dialog = adw::AlertDialog::new(Some(tr!("Insert Table")), None);
        dialog.set_extra_child(Some(&grid));
        dialog.add_response("cancel", tr!("Cancel"));
        dialog.add_response("insert", tr!("Insert"));
        dialog.set_response_appearance("insert", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("insert"));
        dialog.set_close_response("cancel");
        dialog.choose(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |response| {
                    if response == "insert" {
                        ui.add_table(rows.value() as u32, columns.value() as u32);
                    }
                }
            ),
        );
    }

    fn add_table(self: &Rc<Self>, rows: u32, columns: u32) {
        // Below the caret's block, never last: `grind_text::table::insert_below`, which is also
        // what the browser and the Windows pane ask.
        let at =
            match grind_text::table::insert_below(&self.app, self.doc.caret().block, rows, columns)
            {
                Ok(at) => at,
                Err(error) => return self.toast(&error.to_string()),
            };
        self.doc.go_to(grind_text::Caret {
            block: at,
            offset: 0,
        });
        self.doc.grab_focus();
    }

    /// Insert a picture — `grind text image` — in a **paragraph of its own** below the caret's
    /// block (`grind_text::picture`), since a picture mid-sentence draws as the placeholder
    /// character (`doc/text-shell.md`). An already empty block is used as it is, so Return and
    /// then Insert does what it looks like.
    fn insert_image(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder()
            .title(tr!("Insert Picture"))
            .filters(&image_filters())
            .build();
        dialog.open(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |result| {
                    if let Some(path) = result.ok().and_then(|file| file.path()) {
                        ui.embed_image(&path);
                    }
                }
            ),
        );
    }

    /// The picture beside the caret, and where it is — what *Alt Text…* edits
    /// (`grind_text::picture::at`).
    fn picture_here(&self) -> Option<(grind_text::Caret, grind_text::ImageView)> {
        let caret = self.doc.caret();
        let viewport = self.app.get_viewport(caret.block..caret.block + 1);
        let block = viewport.get(caret.block)?;
        let (offset, image) = grind_text::picture::at(block, caret.offset)?;
        Some((
            grind_text::Caret {
                block: caret.block,
                offset,
            },
            image.clone(),
        ))
    }

    /// *Replace Picture…* — `grind text image --replace`: a file picked for the picture beside the
    /// caret, which keeps its width and its alternative text.
    fn replace_picture(self: &Rc<Self>) {
        let Some((at, image)) = self.picture_here() else {
            return self.toast(tr!("Put the caret beside a picture first"));
        };
        let dialog = gtk::FileDialog::builder()
            .title(tr!("Replace Picture"))
            .filters(&image_filters())
            .build();
        dialog.open(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |result| {
                    let Some(path) = result.ok().and_then(|file| file.path()) else {
                        return;
                    };
                    let data = match std::fs::read(&path) {
                        Ok(data) => data,
                        Err(error) => {
                            return ui.toast(&tr!(
                                "Could not read {file}: {error}",
                                file = path.display(),
                                error = error
                            ));
                        }
                    };
                    let mime = image_mime(&path, &data);
                    match ui.app.replace_image(at, mime, data) {
                        // Alt text that said what the old picture showed may not say what this
                        // one does.
                        Ok(()) => {
                            let toast = adw::Toast::builder()
                                .title(if image.title.is_some() {
                                    tr!("Picture replaced; its alt text was kept")
                                } else {
                                    tr!("Picture replaced")
                                })
                                .button_label(if image.title.is_some() {
                                    tr!("Edit Alt Text")
                                } else {
                                    tr!("Add Alt Text")
                                })
                                .action_name("win.alt-text")
                                .build();
                            ui.toasts.add_toast(toast);
                        }
                        Err(error) => ui.toast(&error.to_string()),
                    }
                }
            ),
        );
    }

    /// *Alt Text…* — the window's `grind text alt`, in `alt.rs`'s dialog.
    fn edit_alt(self: &Rc<Self>) {
        let Some((at, image)) = self.picture_here() else {
            return self.toast(tr!("Put the caret beside a picture first"));
        };
        alt::present(
            &self.window,
            &self.app,
            at,
            &image,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |error| match error {
                    Some(error) => ui.toast(&error),
                    None => {
                        ui.doc.grab_focus();
                    }
                }
            ),
        );
    }

    fn embed_image(self: &Rc<Self>, path: &Path) {
        let data = match std::fs::read(path) {
            Ok(data) => data,
            Err(error) => {
                return self.toast(&tr!(
                    "Could not read {file}: {error}",
                    file = path.display(),
                    error = error
                ));
            }
        };
        let mime = image_mime(path, &data);
        match grind_text::picture::insert_below(&self.app, self.doc.caret().block, &mime, data) {
            // Past the picture, which is one caret position — so the next thing typed is a
            // caption rather than text wrapped around a frame nothing lays out yet.
            Ok(at) => {
                self.doc.go_to(grind_text::Caret {
                    block: at,
                    offset: 1,
                });
                // The moment alt text is cheapest to write is the moment the picture went in.
                let toast = adw::Toast::builder()
                    .title(tr!("Picture inserted"))
                    .button_label(tr!("Add Alt Text"))
                    .action_name("win.alt-text")
                    .build();
                self.toasts.add_toast(toast);
            }
            Err(error) => self.toast(&error.to_string()),
        }
    }

    /// The toolbar's other half of `refresh`: what the bar shows, read from the selection
    /// rather than kept as state of its own — there is exactly one fact anywhere about whether
    /// a run is bold, and it is in the document (`App::char_style`).
    fn refresh_formatting(self: &Rc<Self>) {
        self.format.show(&self.style_here());
    }

    /// What the bar shows and what a control changes: the selection's agreed style, or — with
    /// nothing selected — what the next character typed will carry. That is the style pending
    /// at the caret if a control or a markdown span left one, and otherwise `char_style`'s own
    /// answer for a bare caret.
    fn style_here(&self) -> grind_text::CharStyle {
        grind_text::format::here(
            &self.app,
            self.doc.selection(),
            self.doc.caret(),
            self.doc.pending().as_ref(),
        )
    }

    /// One control of the formatting bar, applied to the selection. The [`format::Change`] sets
    /// the one property its control owns on top of what the selection agrees about, so Italic on a
    /// bold-italic run leaves the bold.
    ///
    /// With nothing selected the document is untouched: it sets the style the next character typed
    /// at the caret carries (`Doc::set_pending`) — Bold, then type, is bold — forgotten if the
    /// caret moves first.
    fn apply_char_style(self: &Rc<Self>, change: format::Change) {
        let landed = grind_text::format::apply(
            &self.app,
            self.doc.selection(),
            self.doc.caret(),
            self.doc.pending().as_ref(),
            &change,
        );
        match landed {
            Ok(grind_text::format::Landed::Written) => {}
            Ok(grind_text::format::Landed::Pending(style)) => self.doc.set_pending(style),
            Err(error) => self.toast(&error.to_string()),
        }
    }

    /// The keyboard shortcuts window — [`shortcut_rows`], which a test holds to every
    /// accelerator this window declares.
    /// The user guide in a window of its own, over its own read-only document.
    fn user_guide(&self) {
        let Some(application) = self.window.application().and_downcast::<adw::Application>() else {
            return;
        };
        if let Err(error) = open_guide(&application) {
            self.toast(&tr!("The user guide did not open: {error}", error = error));
        }
    }

    fn shortcuts(&self) {
        let window = gtk::ShortcutsWindow::builder()
            .transient_for(&self.window)
            .modal(true)
            .build();
        let section = gtk::ShortcutsSection::builder()
            .section_name("main")
            .build();
        for (title, rows) in shortcut_rows() {
            let group = gtk::ShortcutsGroup::builder().title(title).build();
            for (title, accelerator) in rows {
                group.add_shortcut(
                    &gtk::ShortcutsShortcut::builder()
                        .title(title)
                        .accelerator(accelerator)
                        .build(),
                );
            }
            section.add_group(&group);
        }
        window.add_section(&section);
        window.present();
    }

    fn about(&self) {
        let about = adw::AboutDialog::builder()
            .application_name("Text")
            .application_icon(APP_ID)
            .developer_name("Florian Wilhelm")
            .version(env!("CARGO_PKG_VERSION"))
            .website("https://github.com/fwilhe2/grind")
            .license_type(gtk::License::Agpl30)
            .comments(tr!("A simple word processor."))
            .debug_info(grind_core::build_info::describe(
                "grind-text-gtk",
                env!("CARGO_PKG_VERSION"),
            ))
            .build();
        licences::add_to(&about);
        about.present(Some(&self.window));
    }

    fn confirm_close(self: &Rc<Self>) -> glib::Propagation {
        if !self.dirty.get() || self.closing.get() {
            self.recovery.close();
            return glib::Propagation::Proceed;
        }
        // The latch: the close is resumed by whichever of these finishes, and a failed save
        // clears it so the window stays open with the work in it.
        unsaved::close(
            &self.window,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move || {
                    ui.closing.set(true);
                    ui.save();
                }
            ),
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move || {
                    ui.dirty.set(false);
                    ui.window.close();
                }
            ),
        );
        glib::Propagation::Stop
    }
}

/// One verb this window has: a `win.` action, its name, and what runs it. **The one table**, with
/// four readers: `wire` builds the actions and accelerators, the menus name them, the shortcuts
/// window is held to them and the palette searches them, so a verb that is here is findable.
struct Verb {
    /// The action's name, without the `win.` prefix.
    name: &'static str,
    accels: &'static [&'static str],
    /// How the palette names it. `""` only for the palette itself, which cannot list itself.
    title: &'static str,
    /// What it is about, as the palette shows it. Edit, Insert and Format act at the caret, so
    /// the main menu holds none of them.
    group: &'static str,
    run: Handler,
}

/// The stateful actions, as `(name, title, group, accelerator)`: ways of looking at the document
/// and the window, and the grammar checker's two switches. `wire` builds them by hand, since each
/// keeps its state where it lives; named here so the menus, the palette and the shortcuts window
/// read the list the wiring does. None writes to the document.
const READINGS: [(&str, &str, &str, &str); 7] = [
    // F9, the HIG's sidebar key; Ctrl+Shift+O is Print Preview, as in LibreOffice Writer.
    ("outline", tr_later!("Outline"), tr_later!("View"), "F9"),
    // Alt+Return, the GNOME HIG's key for an item's properties.
    (
        "details",
        tr_later!("Details"),
        tr_later!("View"),
        "<Alt>Return",
    ),
    ("focus", tr_later!("Focus Mode"), tr_later!("View"), "F11"),
    (
        "show-names",
        tr_later!("Show Bookmarks"),
        tr_later!("View"),
        "<Control><Shift>n",
    ),
    (
        "show-source",
        tr_later!("Show Source"),
        tr_later!("View"),
        "<Control><Shift>u",
    ),
    (
        "check-grammar",
        tr_later!("Check Grammar"),
        tr_later!("Spelling and Grammar"),
        "",
    ),
    (
        "grammar-style",
        tr_later!("Style Suggestions"),
        tr_later!("Spelling and Grammar"),
        "",
    ),
];

/// Bind a reading's accelerator as [`READINGS`] spells it.
fn accelerate(application: &adw::Application, name: &str) {
    for (reading, _, _, accel) in READINGS {
        if reading == name && !accel.is_empty() {
            application.set_accels_for_action(&format!("win.{name}"), &[accel]);
        }
    }
}

/// What a document without paper has no use for: its menus and palette leave these out.
const PAGE_ONLY: [&str; 3] = ["page-setup", "print-preview", "zoom-page"];

/// [`palette_rows`] less [`PAGE_ONLY`].
fn paperless_rows() -> &'static [palette::Row] {
    static ROWS: std::sync::OnceLock<Vec<palette::Row>> = std::sync::OnceLock::new();
    ROWS.get_or_init(|| {
        let rows = palette_rows().iter();
        rows.filter(|row| !PAGE_ONLY.contains(&row.name))
            .copied()
            .collect()
    })
}

/// Every verb as the palette takes them, the plain ones and the readings. `OnceLock` because
/// [`palette::present`] holds the rows for the dialog's life, and `actions()` builds from function
/// pointers, which a `const` cannot hold.
fn palette_rows() -> &'static [palette::Row] {
    static ROWS: std::sync::OnceLock<Vec<palette::Row>> = std::sync::OnceLock::new();
    ROWS.get_or_init(|| {
        actions()
            .into_iter()
            .filter(|verb| !verb.title.is_empty())
            .map(|verb| palette::Row {
                name: verb.name,
                title: verb.title,
                group: verb.group,
                accels: verb.accels,
            })
            .chain(
                READINGS
                    .iter()
                    .map(|(name, title, group, accel)| palette::Row {
                        name,
                        title: grind_core::said(title),
                        group: grind_core::said(group),
                        accels: if accel.is_empty() {
                            &[]
                        } else {
                            std::slice::from_ref(accel)
                        },
                    }),
            )
            .collect()
    })
}

/// Every verb, in the order the palette offers them with nothing typed: grouped by what they are
/// about, because that empty list is one to read.
fn actions() -> Vec<Verb> {
    // A row per verb, which is one line of noise per verb less than a struct literal.
    const fn verb(
        name: &'static str,
        accels: &'static [&'static str],
        title: &'static str,
        group: &'static str,
        run: Handler,
    ) -> Verb {
        Verb {
            name,
            accels,
            title,
            group,
            run,
        }
    }
    vec![
        // --- the document ---
        verb(
            "new",
            &["<Control>n"],
            tr!("New Document"),
            tr!("Document"),
            |ui| {
                ui.new_document();
            },
        ),
        verb(
            "open",
            &["<Control>o"],
            tr!("Open…"),
            tr!("Document"),
            Ui::open,
        ),
        verb(
            "save",
            &["<Control>s"],
            tr!("Save"),
            tr!("Document"),
            Ui::save,
        ),
        verb(
            "save-as",
            &["<Control><Shift>s"],
            tr!("Save As…"),
            tr!("Document"),
            Ui::save_as,
        ),
        verb(
            "import-markdown",
            &[],
            tr!("Import Markdown…"),
            tr!("Document"),
            |ui| {
                ui.import_markdown();
            },
        ),
        verb(
            "export-markdown",
            &[],
            tr!("Export Markdown…"),
            tr!("Document"),
            |ui| {
                ui.export_markdown();
            },
        ),
        verb(
            "save-markdown",
            &["<Control><Alt>s"],
            tr!("Save and Export Markdown"),
            tr!("Document"),
            Ui::save_and_export_markdown,
        ),
        // The page, three ways (`doc/pdf-export.md`): one typesetting for all of them.
        verb(
            "export-pdf",
            &["<Control><Shift>e"],
            tr!("Export PDF…"),
            tr!("Document"),
            print::export_pdf,
        ),
        // LibreOffice Writer's key for it.
        verb(
            "print-preview",
            &["<Control><Shift>o"],
            tr!("Print Preview"),
            tr!("Document"),
            |ui| {
                print::preview(ui);
            },
        ),
        verb(
            "print",
            &["<Control>p"],
            tr!("Print…"),
            tr!("Document"),
            print::print,
        ),
        verb(
            "page-setup",
            &[],
            tr!("Page Setup…"),
            tr!("Document"),
            |ui| {
                let told = ui.clone();
                page_setup::present(&ui.window, &ui.app, move |message| told.toast(&message));
            },
        ),
        verb(
            "properties",
            &[],
            tr!("Document Properties…"),
            tr!("Document"),
            |ui| {
                let edited = ui.clone();
                report::properties(&ui.app.meta(), move |changes| {
                    if let Err(error) = edited.app.set_meta(&changes) {
                        edited.toast(&tr!("Could not set the properties: {error}", error = error));
                    }
                })
                .present(Some(&ui.window));
            },
        ),
        verb(
            "import-report",
            &[],
            tr!("Import Report"),
            tr!("Document"),
            |ui| {
                ui.import_report();
            },
        ),
        verb(
            "undo",
            &["<Control>z"],
            tr!("Undo"),
            tr!("Document"),
            |ui| {
                ui.step_back(true);
            },
        ),
        verb(
            "redo",
            &["<Control><Shift>z", "<Control>y"],
            tr!("Redo"),
            tr!("Document"),
            |ui| ui.step_back(false),
        ),
        verb(
            "find",
            &["<Control>f"],
            tr!("Find…"),
            tr!("Document"),
            |ui| {
                ui.find.open();
            },
        ),
        verb(
            "goto",
            &["<Control>g"],
            tr!("Go to Address…"),
            tr!("Document"),
            |ui| {
                ui.goto.popup();
            },
        ),
        verb(
            "words",
            &[],
            tr!("Word Count"),
            tr!("Document"),
            Ui::word_count,
        ),
        // F8, the same key as `grind-sheet-gtk`'s.
        verb(
            "lint",
            &["F8"],
            tr!("Check Document"),
            tr!("Document"),
            Ui::lint,
        ),
        verb(
            "personal-dictionary",
            &[],
            tr!("Personal Dictionary…"),
            tr!("Spelling and Grammar"),
            |ui| {
                let again = ui.clone();
                words::present(&ui.window, move || again.check_spelling());
            },
        ),
        // --- at the caret ---
        //
        // The clipboard. Plain text both ways — see `Doc::copy` — and the three keys every
        // other application uses, so nothing here needs learning.
        verb("cut", &["<Control>x"], tr!("Cut"), tr!("Edit"), |ui| {
            ui.doc.cut();
        }),
        verb("copy", &["<Control>c"], tr!("Copy"), tr!("Edit"), |ui| {
            ui.doc.copy();
        }),
        verb("paste", &["<Control>v"], tr!("Paste"), tr!("Edit"), |ui| {
            ui.doc.paste();
        }),
        verb(
            "select-all",
            &["<Control>a"],
            tr!("Select All"),
            tr!("Edit"),
            |ui| {
                ui.doc.select_all();
            },
        ),
        // Whole paragraphs: the touched blocks swapped past their neighbour or deleted
        // (`grind_text::blocks`), and a bookmark anchored on the caret's block. No
        // accelerators: Alt+Up is the toolkit's.
        verb(
            "paragraph-up",
            &[],
            tr!("Move Paragraph Up"),
            tr!("Edit"),
            |ui| {
                ui.shift_paragraphs(true);
            },
        ),
        verb(
            "paragraph-down",
            &[],
            tr!("Move Paragraph Down"),
            tr!("Edit"),
            |ui| {
                ui.shift_paragraphs(false);
            },
        ),
        verb(
            "paragraph-delete",
            &[],
            tr!("Delete Paragraph"),
            tr!("Edit"),
            |ui| {
                ui.delete_paragraphs();
            },
        ),
        verb("bookmark", &[], tr!("Bookmark Here…"), tr!("Edit"), |ui| {
            ui.add_bookmark();
        }),
        verb(
            "edit-note",
            &[],
            tr!("Edit Note…"),
            tr!("Edit"),
            Ui::edit_note,
        ),
        verb(
            "alt-text",
            &["<Control><Alt>a"],
            tr!("Picture Alt Text…"),
            tr!("Edit"),
            Ui::edit_alt,
        ),
        verb(
            "replace-picture",
            &[],
            tr!("Replace Picture…"),
            tr!("Edit"),
            |ui| {
                ui.replace_picture();
            },
        ),
        verb(
            "image",
            &["<Control><Shift>i"],
            tr!("Insert Picture…"),
            tr!("Insert"),
            Ui::insert_image,
        ),
        verb(
            "table",
            &["<Control><Shift>t"],
            tr!("Insert Table…"),
            tr!("Insert"),
            Ui::insert_table,
        ),
        verb(
            "header-row",
            &[],
            tr!("Repeat Header Row"),
            tr!("Edit"),
            |ui| {
                let block = ui.doc.caret().block;
                match grind_text::table::toggle_header_row(&ui.app, block) {
                    Ok(said) => ui.toast(said),
                    Err(error) => ui.toast(&error.to_string()),
                }
            },
        ),
        verb(
            "equal-columns",
            &[],
            tr!("Equal Column Widths"),
            tr!("Edit"),
            |ui| {
                if let Err(error) = ui.app.equal_columns(ui.doc.caret().block) {
                    ui.toast(&error.to_string());
                }
            },
        ),
        verb("merge-cells", &[], tr!("Merge Cells"), tr!("Edit"), |ui| {
            ui.doc.edit(Editor::merge_cells);
        }),
        verb(
            "unmerge-cells",
            &[],
            tr!("Unmerge Cells"),
            tr!("Edit"),
            |ui| {
                ui.doc.edit(Editor::unmerge_cells);
            },
        ),
        verb(
            "insert-rows",
            &[],
            tr!("Insert Rows Above"),
            tr!("Edit"),
            |ui| {
                ui.doc
                    .edit(|editor, app| editor.insert_table_lines(app, Axis::Rows, false));
            },
        ),
        verb(
            "insert-rows-below",
            &[],
            tr!("Insert Rows Below"),
            tr!("Edit"),
            |ui| {
                ui.doc
                    .edit(|editor, app| editor.insert_table_lines(app, Axis::Rows, true));
            },
        ),
        verb(
            "insert-cols",
            &[],
            tr!("Insert Columns Left"),
            tr!("Edit"),
            |ui| {
                ui.doc
                    .edit(|editor, app| editor.insert_table_lines(app, Axis::Columns, false));
            },
        ),
        verb(
            "insert-cols-right",
            &[],
            tr!("Insert Columns Right"),
            tr!("Edit"),
            |ui| {
                ui.doc
                    .edit(|editor, app| editor.insert_table_lines(app, Axis::Columns, true));
            },
        ),
        verb("delete-rows", &[], tr!("Delete Rows"), tr!("Edit"), |ui| {
            ui.doc
                .edit(|editor, app| editor.delete_table_lines(app, Axis::Rows));
        }),
        verb(
            "delete-cols",
            &[],
            tr!("Delete Columns"),
            tr!("Edit"),
            |ui| {
                ui.doc
                    .edit(|editor, app| editor.delete_table_lines(app, Axis::Columns));
            },
        ),
        verb(
            "link",
            &["<Control>k"],
            tr!("Insert Link…"),
            tr!("Insert"),
            |ui| {
                ui.link.open();
            },
        ),
        verb(
            "footnote",
            &[],
            tr!("Insert Footnote…"),
            tr!("Insert"),
            |ui| {
                ui.insert_note(false);
            },
        ),
        verb(
            "endnote",
            &[],
            tr!("Insert Endnote…"),
            tr!("Insert"),
            |ui| {
                ui.insert_note(true);
            },
        ),
        // The three keys every word processor has, over the same call the bar's toggles make —
        // on when the selection (or the caret's pending style) is not already, off when it is.
        verb("bold", &["<Control>b"], tr!("Bold"), tr!("Format"), |ui| {
            let on = !ui.style_here().is_bold();
            ui.apply_char_style(format::Change::Bold(on));
        }),
        verb(
            "italic",
            &["<Control>i"],
            tr!("Italic"),
            tr!("Format"),
            |ui| {
                let on = !ui.style_here().is_italic();
                ui.apply_char_style(format::Change::Italic(on));
            },
        ),
        verb(
            "underline",
            &["<Control>u"],
            tr!("Underline"),
            tr!("Format"),
            |ui| {
                let on = !ui.style_here().is_underlined();
                ui.apply_char_style(format::Change::Underline(on));
            },
        ),
        verb(
            "paragraph",
            &["<Control>0"],
            tr!("Paragraph"),
            tr!("Format"),
            |ui| {
                ui.set_kind(BlockKind::Paragraph, None);
            },
        ),
        verb(
            "heading-1",
            &["<Control>1"],
            tr!("Heading 1"),
            tr!("Format"),
            |ui| {
                ui.heading(1);
            },
        ),
        verb(
            "heading-2",
            &["<Control>2"],
            tr!("Heading 2"),
            tr!("Format"),
            |ui| {
                ui.heading(2);
            },
        ),
        verb(
            "heading-3",
            &["<Control>3"],
            tr!("Heading 3"),
            tr!("Format"),
            |ui| {
                ui.heading(3);
            },
        ),
        // Four to six have no accelerator: Ctrl+4…6 are free here, and a key for a level
        // nobody reaches for is a key somebody hits by accident.
        verb("heading-4", &[], tr!("Heading 4"), tr!("Format"), |ui| {
            ui.heading(4);
        }),
        verb("heading-5", &[], tr!("Heading 5"), tr!("Format"), |ui| {
            ui.heading(5);
        }),
        verb("heading-6", &[], tr!("Heading 6"), tr!("Format"), |ui| {
            ui.heading(6);
        }),
        // The two named paragraph styles this window can both apply and draw
        // (`grind_text::look::TITLE_SCALE`), and the only two it will ever apply — see `set_kind`.
        verb("title", &[], tr!("Title"), tr!("Format"), |ui| {
            ui.set_kind(BlockKind::Paragraph, Some("Title"));
        }),
        verb("subtitle", &[], tr!("Subtitle"), tr!("Format"), |ui| {
            ui.set_kind(BlockKind::Paragraph, Some("Subtitle"));
        }),
        verb(
            "bulleted-list",
            &["<Control>l"],
            tr!("Bulleted List"),
            tr!("Format"),
            |ui| {
                ui.list(false);
            },
        ),
        verb(
            "numbered-list",
            &["<Control><Shift>l"],
            tr!("Numbered List"),
            tr!("Format"),
            |ui| ui.list(true),
        ),
        verb("indent", &[], tr!("Indent"), tr!("Format"), |ui| {
            ui.indent(1);
        }),
        verb("outdent", &[], tr!("Outdent"), tr!("Format"), |ui| {
            ui.indent(-1);
        }),
        verb(
            "style-name",
            &[],
            tr!("Paragraph Style Name…"),
            tr!("Format"),
            |ui| {
                ui.name_style();
            },
        ),
        // --- how it is shown ---
        //
        // Ctrl+0 is Paragraph, as in every word processor, so 100% has no key.
        verb(
            "zoom-in",
            &["<Control>plus", "<Control>equal"],
            tr!("Zoom In"),
            tr!("View"),
            |ui| ui.doc.zoom_step(true),
        ),
        verb(
            "zoom-out",
            &["<Control>minus"],
            tr!("Zoom Out"),
            tr!("View"),
            |ui| {
                ui.doc.zoom_step(false);
            },
        ),
        verb("zoom-fit", &[], tr!("Fit Width"), tr!("View"), |ui| {
            ui.doc.fit_width();
        }),
        verb("zoom-page", &[], tr!("Fit Page"), tr!("View"), |ui| {
            ui.doc.fit_page();
        }),
        verb("zoom-reset", &[], tr!("Actual Size"), tr!("View"), |ui| {
            ui.doc.set_zoom(1.0, None);
        }),
        // --- the window ---
        //
        // Ctrl+Shift+P, since Ctrl+K is Insert Link here as in every word processor. The
        // palette cannot list itself: a row that opens the box it is read in does nothing.
        verb("palette", &["<Control><Shift>p"], "", tr!("Window"), |ui| {
            let rows = if ui.app.is_markdown() {
                paperless_rows()
            } else {
                palette_rows()
            };
            palette::present(&ui.window, rows, "text");
        }),
        verb(
            "user-guide",
            &["F1"],
            tr!("User Guide"),
            tr!("Window"),
            |ui| {
                ui.user_guide();
            },
        ),
        verb(
            "preferences",
            &["<Control>comma"],
            tr!("Preferences"),
            tr!("Window"),
            |ui| ui.preferences(preferences::Page::General),
        ),
        verb("languages", &[], tr!("Languages…"), tr!("Window"), |ui| {
            ui.preferences(preferences::Page::Languages);
        }),
        verb(
            "shortcuts",
            &["<Control>question"],
            tr!("Keyboard Shortcuts"),
            tr!("Window"),
            |ui| ui.shortcuts(),
        ),
        verb("about", &[], tr!("About Text"), tr!("Window"), |ui| {
            ui.about();
        }),
    ]
}

/// Every key this window answers, in the groups a reader looks for them in. Written out rather
/// than read from [`actions`], since half of it is no action — Ctrl+Left, Tab, `**bold**`;
/// `every_declared_accelerator_is_in_the_shortcuts_window` keeps the two in step.
type ShortcutGroup = (&'static str, Vec<(&'static str, &'static str)>);
fn shortcut_rows() -> Vec<ShortcutGroup> {
    vec![
        (
            tr!("Document"),
            vec![
                (tr!("New"), "<Control>n"),
                (tr!("Open"), "<Control>o"),
                (tr!("Save"), "<Control>s"),
                (tr!("Save As"), "<Control><Shift>s"),
                (tr!("Save and export Markdown"), "<Control><Alt>s"),
                (tr!("Export PDF"), "<Control><Shift>e"),
                (tr!("Print preview"), "<Control><Shift>o"),
                (tr!("Print"), "<Control>p"),
                (tr!("Undo"), "<Control>z"),
                (tr!("Redo"), "<Control><Shift>z <Control>y"),
                (tr!("Find"), "<Control>f"),
                (tr!("Go to an address"), "<Control>g"),
                (tr!("Show or hide the outline"), "F9"),
                (tr!("Show or hide the details"), "<Alt>Return"),
                (tr!("Open the main menu"), "F10"),
                (tr!("Find a command"), "<Control><Shift>p"),
                (tr!("Check the document"), "F8"),
                (tr!("Show bookmarks"), "<Control><Shift>n"),
                (tr!("Show the source"), "<Control><Shift>u"),
                (tr!("Focus mode"), "F11"),
                (tr!("Zoom in"), "<Control>plus <Control>equal"),
                (tr!("Zoom out"), "<Control>minus"),
                (tr!("Insert a picture"), "<Control><Shift>i"),
                (tr!("Alt text for the picture"), "<Control><Alt>a"),
                (tr!("Insert a table"), "<Control><Shift>t"),
                (tr!("Insert or edit a link"), "<Control>k"),
                (tr!("User guide"), "F1"),
                (tr!("Keyboard shortcuts"), "<Control>question"),
                (tr!("Preferences"), "<Control>comma"),
            ],
        ),
        (
            tr!("Moving and selecting"),
            vec![
                (tr!("By character, by line"), "Left Right Up Down"),
                (tr!("By word"), "<Control>Left <Control>Right"),
                (tr!("To the start or end of the line"), "Home End"),
                (
                    tr!("To the start or end of the document"),
                    "<Control>Home <Control>End",
                ),
                (
                    tr!("Extend the selection"),
                    "<Shift>Left <Shift>Right <Shift>Up <Shift>Down",
                ),
                (tr!("Select all"), "<Control>a"),
            ],
        ),
        (
            tr!("Editing"),
            vec![
                (tr!("Cut, copy, paste"), "<Control>x <Control>c <Control>v"),
                (tr!("Erase a word"), "<Control>BackSpace <Control>Delete"),
                (tr!("New paragraph"), "Return"),
                (tr!("Nest or un-nest a list item"), "Tab <Shift>Tab"),
            ],
        ),
        (
            tr!("Formatting"),
            vec![
                (
                    tr!("Bold, italic, underline"),
                    "<Control>b <Control>i <Control>u",
                ),
                (tr!("Paragraph"), "<Control>0"),
                (tr!("Heading 1, 2, 3"), "<Control>1 <Control>2 <Control>3"),
                (tr!("Bulleted list"), "<Control>l"),
                (tr!("Numbered list"), "<Control><Shift>l"),
            ],
        ),
    ]
}

/// The observer's end of the bridge: a token, because nothing from the page may cross a
/// `Send + Sync` trait.
struct Bridge(async_channel::Sender<()>);

impl Observer for Bridge {
    fn changed(&self) {
        let _ = self.0.send_blocking(());
    }
}

/// One filter, all three extensions — an *open* dialog must not ask which physical form a
/// document the user is looking for happens to be in, because they do not know and it does not
/// matter.
fn text_filters() -> gio::ListStore {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(tr!("OpenDocument Text")));
    filter.add_pattern("*.fodt");
    filter.add_pattern("*.odt");
    // `App::open_bytes` sniffs a projection, but a file a dialog filters out cannot be reached, so
    // the pattern is needed.
    filter.add_pattern("*.grind");

    // A markdown file opens as a document of its own (`open_path`), so Open has to reach one.
    let markdown = gtk::FileFilter::new();
    markdown.set_name(Some(tr!("Markdown")));
    markdown.add_pattern("*.md");
    markdown.add_pattern("*.markdown");

    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    filters.append(&markdown);
    // A Word document opens imported (`open_path`).
    let word = gtk::FileFilter::new();
    word.set_name(Some(tr!("Word Document")));
    for pattern in ["*.docx", "*.docm", "*.dotx"] {
        word.add_pattern(pattern);
    }
    filters.append(&word);
    filters
}

/// What Import and Export Markdown show.
fn markdown_filters() -> gio::ListStore {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(tr!("Markdown")));
    for pattern in ["*.md", "*.markdown", "*.mdown", "*.txt"] {
        filter.add_pattern(pattern);
    }
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    filters
}

/// Saving does have an answer (`doc/flat-first.md`): `first` the form the setting
/// `document-form` chooses, then the other ODF form. The projection follows: it diffs better
/// still, but nothing else reads it, whereas both ODF forms open in other software.
fn text_save_filters(first: Form) -> gio::ListStore {
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    let mut forms = [
        (tr!("OpenDocument Text (flat XML)"), "*.fodt"),
        (tr!("OpenDocument Text (package)"), "*.odt"),
        (tr!("Grind projection"), "*.grind"),
        (tr!("Markdown"), "*.md"),
    ];
    if first == Form::Package {
        forms.swap(0, 1);
    }
    for (name, pattern) in forms {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(name));
        filter.add_pattern(pattern);
        filters.append(&filter);
    }
    filters
}

/// What the Insert Picture dialog shows: the raster formats gdk-pixbuf has loaders for, since
/// a picture this window cannot decode is one it would embed and then draw as nothing.
fn image_filters() -> gio::ListStore {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(tr!("Images")));
    for pattern in [
        "*.png", "*.jpg", "*.jpeg", "*.gif", "*.webp", "*.bmp", "*.tif", "*.tiff",
    ] {
        filter.add_pattern(pattern);
    }
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    filters
}

/// The MIME type to store on the frame — asked of GIO rather than of a table of extensions
/// this file would then own a second copy of. The bytes are offered as well as the name, so a
/// `.png` that is really a JPEG is stored as what it is.
fn image_mime(path: &Path, data: &[u8]) -> String {
    let (content_type, _) = gio::content_type_guess(Some(path), data);
    gio::content_type_get_mime_type(&content_type)
        .map(|mime| mime.to_string())
        .filter(|mime| mime.starts_with("image/"))
        .unwrap_or_else(|| "image/png".to_owned())
}

fn remember_recent(path: &Path) {
    gtk::RecentManager::default().add_item(&gio::File::for_path(path).uri());
}

/// The user guide in a window of its own, over its own read-only document.
fn open_guide(application: &adw::Application) -> grind_text::Result<()> {
    let app = Arc::new(App::new());
    app.open_read_only(grind_open::USER_GUIDE_NAME, grind_open::USER_GUIDE)?;
    Ui::build(application, &app, None, None).window.present();
    Ok(())
}

/// A document read and its pages set, for a window to show.
struct Opened {
    app: App,
    pages: Prepared,
    /// For a file imported as a new, unsaved document: no path for Save to write back over.
    imported: Option<Imported>,
}

/// [`open_path`] on a worker thread.
async fn open_on_worker(path: &Path) -> Result<Opened, Unopened> {
    let path = path.to_owned();
    gio::spawn_blocking(move || open_path(&path))
        .await
        .unwrap_or_else(|_| {
            Err(Unopened::Failed(
                tr!("the file was too much for the reader").to_owned(),
            ))
        })
}

/// Everything slow about opening `path`: reading it, importing it, and setting its pages. Needs
/// no window and no toolkit.
fn open_path(path: &Path) -> Result<Opened, Unopened> {
    let (app, imported) = read(path)?;
    let pages = Prepared::new(&app, false);
    Ok(Opened {
        app,
        pages,
        imported,
    })
}

/// The text document at `path`, and what its import says of one that was imported.
fn read(path: &Path) -> Result<(App, Option<Imported>), Unopened> {
    let opened = grind_open::open(path, Some(DocumentKind::Text))?;
    match opened.document {
        grind_open::Document::Text(app) => Ok((*app, opened.imported)),
        grind_open::Document::Sheet(_) => Err(Unopened::Other(DocumentKind::Spreadsheet)),
    }
}

fn document_name(path: Option<&Path>) -> String {
    path.and_then(|p| p.file_name()).map_or_else(
        || tr!("Untitled").to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// How long the document is and how much of it is selected: `90 words  ·  1 min read  ·  12
/// words selected`; a selection without a word is counted in characters.
fn length(counts: grind_text::Counts, selected: grind_text::Counts) -> String {
    let words = match (counts.words, counts.reading_minutes()) {
        (_, 0) => tr!("0 words").to_owned(),
        (n, minutes) => tr_n!(
            "{count} word  ·  {minutes} min read",
            "{count} words  ·  {minutes} min read",
            n,
            minutes = minutes
        ),
    };
    match (selected.words, selected.characters) {
        (_, 0) => words,
        (0, n) => tr_n!(
            "{words}  ·  {count} character selected",
            "{words}  ·  {count} characters selected",
            n,
            words = words
        ),
        (n, _) => tr_n!(
            "{words}  ·  {count} word selected",
            "{words}  ·  {count} words selected",
            n,
            words = words
        ),
    }
}

fn describe_kind(kind: &BlockKind, style: Option<&str>) -> String {
    let name = match (kind, style) {
        (BlockKind::Paragraph, Some(named @ ("Title" | "Subtitle"))) => {
            return grind_core::said(named).to_owned();
        }
        (BlockKind::Paragraph, _) => tr!("Paragraph").to_owned(),
        (BlockKind::Heading { level }, _) => tr!("Heading {level}", level = level),
        (BlockKind::ListItem { depth, numbered }, _) => BlockKind::item_name(*depth, *numbered),
    };
    match style {
        Some(style) => format!("{name} — {}", grind_text::style::readable_name(style)),
        None => name,
    }
}

/// A narrow window's layout (`doc/native-chrome.md` §4.3): the outline and the utility pane
/// overlay the page, and the format bar moves from the top to the bottom.
fn narrow_layout(
    splits: [&adw::OverlaySplitView; 2],
    bar: &gtk::ScrolledWindow,
    top: &gtk::Box,
    bottom: &gtk::Box,
) -> adw::Breakpoint {
    let narrow = adw::Breakpoint::new(
        adw::BreakpointCondition::parse("max-width: 640sp").expect("a valid condition"),
    );
    for split in splits {
        narrow.add_setter(split, "collapsed", Some(&true.to_value()));
    }
    let (to_bottom, to_top) = (
        (bar.clone(), top.clone(), bottom.clone()),
        (bar.clone(), bottom.clone(), top.clone()),
    );
    narrow.connect_apply(move |_| move_bar(&to_bottom.0, &to_bottom.1, &to_bottom.2));
    narrow.connect_unapply(move |_| move_bar(&to_top.0, &to_top.1, &to_top.2));
    narrow
}

/// `bar` out of `from`, which hides, into `to`, which shows.
fn move_bar(bar: &gtk::ScrolledWindow, from: &gtk::Box, to: &gtk::Box) {
    if bar.parent().as_ref() != Some(from.upcast_ref()) {
        return;
    }
    from.remove(bar);
    from.set_visible(false);
    to.append(bar);
    to.set_visible(true);
}

/// What Save As puts in its name field: a document's own name, so nothing converts it behind
/// somebody's back, and for a new one, untitled or `imported`, the extension of `form`.
fn save_name(path: Option<&Path>, imported: Option<&str>, form: Form) -> String {
    match path {
        Some(_) => document_name(path),
        None => grind_open::save_name(imported.unwrap_or(tr!("Untitled")), KIND, form),
    }
}

/// Draw one frame, write it and quit — how a machine checks that the view still draws.
///
/// Not a user feature. A refactor is proved one when the PNG comes back byte-identical.
fn render_once(window: &gtk::Window, target: PathBuf, main: &adw::ApplicationWindow) {
    let window = window.clone();
    let main = main.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
        let width = window.width();
        let height = window.height();
        let paintable = gtk::WidgetPaintable::new(Some(&window));
        let snapshot = gtk::Snapshot::new();
        paintable.snapshot(&snapshot, f64::from(width), f64::from(height));

        // The window's own renderer when it has one; otherwise a cairo renderer realized with
        // no surface, which draws offscreen — what a display with no compositor attached
        // (Broadway with no browser on it) needs.
        let offscreen = || {
            let renderer = gtk::gsk::CairoRenderer::new();
            renderer.realize(None::<&gtk::gdk::Surface>).ok()?;
            Some(renderer.upcast::<gtk::gsk::Renderer>())
        };
        let result = window
            .native()
            .and_then(|native| native.renderer())
            .or_else(offscreen)
            .ok_or_else(|| "the window has no renderer yet".to_owned())
            .and_then(|renderer| {
                snapshot
                    .to_node()
                    .map(|node| renderer.render_texture(&node, None))
                    .ok_or_else(|| format!("nothing was drawn in {width} × {height}"))
            })
            .and_then(|texture| texture.save_to_png(&target).map_err(|e| e.to_string()));

        match result {
            Ok(()) => println!("{}", target.display()),
            Err(error) => eprintln!("grind-text-gtk: --render-to: {error}"),
        }
        // Destroyed rather than closed: an imported document is unsaved, and closing would ask.
        window.destroy();
        main.destroy();
    });
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    /// A window over an empty document, in an application of its own, handed to `then`.
    fn with_window(then: impl Fn(Rc<Ui>) + 'static) {
        let application = adw::Application::builder()
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        application.connect_activate(move |application| {
            let app = Arc::new(App::new());
            let _ = app.insert(0, BlockKind::Paragraph, "");
            let ui = Ui::build(application, &app, None, None);
            ui.window.present();
            then(ui);
        });
        application.run_with_args::<&str>(&[]);
    }

    #[test]
    fn a_window_killed_after_an_edit_finds_the_work_again() {
        recovery::tests::killed_and_recovered(
            "recovery_tests::a_window_killed_after_an_edit_finds_the_work_again",
            || with_window(|ui| ui.app.set_text(0, "4711").unwrap()),
            || {
                let recovered = Rc::new(Cell::new(false));
                let seen = recovered.clone();
                with_window(move |ui| {
                    let folder = grind_open::recovery_folder().unwrap();
                    ui.recover(grind_open::left_behind(&folder).remove(0));
                    let seen = seen.clone();
                    let wait = std::time::Duration::from_millis(20);
                    glib::timeout_add_local(wait, move || {
                        if ui.app.input_text(0).unwrap() != "4711" {
                            return glib::ControlFlow::Continue;
                        }
                        assert!(ui.dirty.get());
                        assert_eq!(recovery::tests::copies(), 1);
                        ui.write(&folder.join("kept.fodt"));
                        assert_eq!(recovery::tests::copies(), 0);
                        seen.set(true);
                        ui.window.destroy();
                        glib::ControlFlow::Break
                    });
                });
                assert!(recovered.get());
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_line_counts_the_selection_too() {
        let counts = |words, characters| grind_text::Counts {
            words,
            characters,
            ..grind_text::Counts::default()
        };
        let none = grind_text::Counts::default();
        assert_eq!(length(counts(90, 500), none), "90 words  ·  1 min read");
        assert_eq!(
            length(counts(90, 500), counts(12, 70)),
            "90 words  ·  1 min read  ·  12 words selected"
        );
        assert_eq!(
            length(counts(1, 3), counts(1, 2)),
            "1 word  ·  1 min read  ·  1 word selected"
        );
        assert_eq!(
            length(counts(2, 7), counts(0, 1)),
            "2 words  ·  1 min read  ·  1 character selected"
        );
    }

    /// The status bar's vocabulary — the one thing in this file that is not a widget call.
    #[test]
    fn a_block_is_described_by_its_kind_and_its_style() {
        assert_eq!(describe_kind(&BlockKind::Paragraph, None), "Paragraph");
        assert_eq!(
            describe_kind(&BlockKind::Heading { level: 2 }, None),
            "Heading 2"
        );
        assert_eq!(
            describe_kind(&BlockKind::Paragraph, Some("Title")),
            "Title",
            "the two names this window draws are kinds to a reader"
        );
        assert_eq!(
            describe_kind(&BlockKind::bullet(2), Some("Quote")),
            "List item, level 2 — Quote"
        );
        assert_eq!(
            describe_kind(&BlockKind::Paragraph, Some("Text_20_body")),
            "Paragraph — Text body",
            "a file format's escaping is not shown to a person"
        );
    }

    /// The bar's first control and the block it describes agree, and every entry names an
    /// action this window declares — a picker row that activates nothing is silent.
    #[test]
    fn the_paragraph_style_picker_covers_every_kind_and_every_row_is_an_action() {
        use format::{BLOCK_STYLES, block_style};
        assert_eq!(block_style(&BlockKind::Paragraph, None), 0);
        assert_eq!(block_style(&BlockKind::Paragraph, Some("Subtitle")), 2);
        assert_eq!(block_style(&BlockKind::Paragraph, Some("Quote")), 0);
        for level in 1..=6 {
            let row = block_style(&BlockKind::Heading { level }, None) as usize;
            assert_eq!(BLOCK_STYLES[row].0, format!("Heading {level}"));
        }
        assert_eq!(
            BLOCK_STYLES[block_style(&BlockKind::bullet(3), None) as usize].0,
            "Bulleted List"
        );
        let declared: Vec<String> = actions()
            .iter()
            .map(|verb| format!("win.{}", verb.name))
            .collect();
        for (label, action) in BLOCK_STYLES {
            assert!(
                declared.iter().any(|d| d == action),
                "{label} names {action}, which nothing declares"
            );
        }
    }

    /// A key somebody can press and nobody can look up is a key that does not exist.
    #[test]
    fn every_declared_accelerator_is_in_the_shortcuts_window() {
        let listed: Vec<&str> = shortcut_rows()
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .flat_map(|(_, accels)| accels.split(' ').collect::<Vec<_>>())
            .collect();
        for (name, accel) in every_accelerator() {
            assert!(
                listed.contains(&accel),
                "{name}'s {accel} is in no shortcuts row"
            );
        }
    }

    /// Two actions on one key is one of them never running, whichever GTK prefers.
    #[test]
    fn no_key_does_two_things() {
        let mut seen: Vec<(&str, &str)> = Vec::new();
        for (name, accel) in every_accelerator() {
            if let Some((other, _)) = seen.iter().find(|(_, key)| *key == accel) {
                panic!("{accel} is both {other} and {name}");
            }
            seen.push((name, accel));
        }
    }

    fn every_accelerator() -> Vec<(&'static str, &'static str)> {
        actions()
            .into_iter()
            .flat_map(|verb| verb.accels.iter().map(move |accel| (verb.name, *accel)))
            .chain(
                READINGS
                    .iter()
                    .filter(|(_, _, _, accel)| !accel.is_empty())
                    .map(|(name, _, _, accel)| (*name, *accel)),
            )
            .collect()
    }

    /// The actions a menu reaches with a target: the Spelling submenu's radio items and New from
    /// Starter's, which the palette, activating an action with none, cannot offer.
    const TARGETED: [&str; 2] = ["spell-language", "new-from-starter"];

    /// The groups whose verbs act at the caret or on the selection.
    const AT_THE_CARET: [&str; 3] = ["Edit", "Insert", "Format"];

    /// Every action this window answers to: the verbs, the readings and the targeted two.
    fn every_action() -> Vec<&'static str> {
        actions()
            .into_iter()
            .map(|verb| verb.name)
            .chain(READINGS.iter().map(|(name, _, _, _)| *name))
            .chain(TARGETED)
            .collect()
    }

    /// The page's right-click menu with everything it can hold.
    fn page_menu() -> gio::Menu {
        view::context_menu_model(view::Here {
            picture: true,
            note: true,
            table: true,
        })
    }

    /// A menu item naming an action that does not exist is silent: GTK greys it, so it looks
    /// merely unavailable.
    #[test]
    fn every_menu_item_names_an_action_the_window_has() {
        let known = every_action();
        for (menu, model) in [
            ("the main menu", menus::primary_menu()),
            ("the View menu", menus::view_menu_model()),
            ("the Insert menu", menus::insert_menu_model(true)),
            ("the page's menu", page_menu()),
            ("the status bar's zoom menu", menus::zoom_menu()),
        ] {
            for action in menu_actions(model.upcast_ref()) {
                let name = action.trim_prefix("win.");
                assert!(
                    known.contains(&name),
                    "{menu} names {action}, which nothing declares"
                );
            }
        }
    }

    /// The surfaces divide the verbs rather than repeat them. The one exception is inserting: on
    /// the header bar's Insert button and in the page's menu, by `doc/text-shell.md`'s decision,
    /// which no other verb takes as precedent. The status bar's zoom and spelling buttons are
    /// read-outs whose menus repeat the View and main menus', and are not walked here.
    #[test]
    fn a_verb_lives_in_one_menu() {
        const INSERTED: [&str; 5] = [
            "win.image",
            "win.table",
            "win.link",
            "win.footnote",
            "win.endnote",
        ];
        let mut seen: Vec<(String, &str)> = Vec::new();
        for (menu, model) in [
            ("the main menu", menus::primary_menu()),
            ("the View menu", menus::view_menu_model()),
            ("the Insert menu", menus::insert_menu_model(true)),
            ("the page's menu", page_menu()),
        ] {
            for action in menu_actions(model.upcast_ref()) {
                if let Some((_, first)) = seen.iter().find(|(seen, _)| *seen == action) {
                    // A radio group is one action under several targets: one verb, one menu.
                    let targeted = TARGETED.iter().any(|t| action == format!("win.{t}"));
                    let inserted = INSERTED.contains(&action.as_str())
                        && *first == "the Insert menu"
                        && menu == "the page's menu";
                    if (targeted && *first == menu) || inserted {
                        continue;
                    }
                    panic!("{action} is in {first} and again in {menu}");
                }
                seen.push((action, menu));
            }
        }
    }

    /// The HIG's rule for a main menu: the document and the window, nothing about the selection.
    #[test]
    fn the_main_menu_holds_nothing_about_the_selection() {
        let verbs = actions();
        for action in menu_actions(menus::primary_menu().upcast_ref()) {
            let name = action.trim_prefix("win.");
            if let Some(verb) = verbs.iter().find(|verb| verb.name == name) {
                assert!(
                    !AT_THE_CARET.contains(&verb.group),
                    "{action} acts at the caret ({}) and is in the main menu",
                    verb.group
                );
            }
        }
    }

    /// A picture's, a note's and a table's verbs are offered where there is one, and only there.
    #[test]
    fn the_page_menu_offers_what_is_at_the_caret() {
        let offered = |here| menu_actions(view::context_menu_model(here).upcast_ref());
        let plain = offered(view::Here::default());
        for absent in [
            "win.alt-text",
            "win.replace-picture",
            "win.edit-note",
            "win.header-row",
            "win.equal-columns",
            "win.merge-cells",
            "win.unmerge-cells",
            "win.insert-rows",
            "win.delete-cols",
        ] {
            assert!(!plain.iter().any(|a| a == absent), "{absent} in {plain:?}");
        }
        let picture = offered(view::Here {
            picture: true,
            ..view::Here::default()
        });
        assert!(picture.iter().any(|a| a == "win.alt-text"));
        assert!(picture.iter().any(|a| a == "win.replace-picture"));
        assert!(!picture.iter().any(|a| a == "win.edit-note"));
        let note = offered(view::Here {
            note: true,
            ..view::Here::default()
        });
        assert!(note.iter().any(|a| a == "win.edit-note"));
        let table = offered(view::Here {
            table: true,
            ..view::Here::default()
        });
        assert!(table.iter().any(|a| a == "win.header-row"));
        assert!(table.iter().any(|a| a == "win.equal-columns"));
        assert!(table.iter().any(|a| a == "win.merge-cells"));
        assert!(table.iter().any(|a| a == "win.insert-rows"));
        assert!(table.iter().any(|a| a == "win.delete-cols"));
        for inserted in ["win.image", "win.table", "win.footnote", "win.endnote"] {
            assert!(
                plain.iter().any(|a| a == inserted),
                "{inserted} in {plain:?}"
            );
        }
    }

    /// **The growth rule, made mechanical**: every verb is in the palette, which is built from the
    /// table `wire` is, so a feature cannot be added without becoming findable. The exceptions
    /// are the command that opens the palette and the targeted two.
    #[test]
    fn every_verb_is_in_the_palette_or_is_the_palette() {
        let listed: Vec<&str> = palette_rows().iter().map(|row| row.name).collect();
        for name in every_action() {
            if TARGETED.contains(&name) || name == "palette" {
                assert!(!listed.contains(&name), "the palette offers {name}");
                continue;
            }
            assert!(
                listed.contains(&name),
                "win.{name} is a verb this window has and the palette does not offer"
            );
        }
    }

    /// One action, one row: two verbs sharing a name is one shadowing the other at `add_action`.
    #[test]
    fn no_two_verbs_share_a_name() {
        let mut names = every_action();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "a duplicate action name");
    }

    /// Every verb a person can find says what it is and what it is about, as a label.
    #[test]
    fn every_findable_verb_says_what_it_is_and_what_it_is_about() {
        for row in palette_rows() {
            assert!(!row.group.is_empty(), "{} has no group", row.name);
            assert!(
                !row.title.ends_with('.'),
                "{}'s title ends in a stop: {:?}",
                row.name,
                row.title
            );
        }
    }

    /// Grammar has its two switches beside Spelling, the built-in checker and its style rules
    /// (`doc/grammar.md` §7).
    #[test]
    fn the_primary_menu_switches_grammar() {
        let actions = menu_actions(menus::primary_menu().upcast_ref());
        for wanted in ["win.check-grammar", "win.grammar-style"] {
            assert!(
                actions.iter().any(|a| a == wanted),
                "{wanted} in {actions:?}"
            );
        }
    }

    #[test]
    fn the_spelling_menu_offers_every_dictionary_and_reads_back_its_own_targets() {
        let menu = menus::spelling_menu();
        assert_eq!(
            menu.n_items() as usize,
            grind_spell::Language::ALL.len() + 2
        );
        let spelling = view::spelling_menu_model(&["receive".to_owned()]);
        assert_eq!(
            menu_actions(spelling.upcast_ref()),
            ["spell.correct", "spell.ignore", "spell.add"]
        );
    }

    fn menu_actions(model: &gio::MenuModel) -> Vec<String> {
        let mut out = Vec::new();
        for item in 0..model.n_items() {
            if let Some(action) = model
                .item_attribute_value(item, "action", Some(glib::VariantTy::STRING))
                .and_then(|value| value.get::<String>())
            {
                out.push(action);
            }
            for link in ["section", "submenu"] {
                if let Some(child) = model.item_link(item, link) {
                    out.extend(menu_actions(&child));
                }
            }
        }
        out
    }

    #[test]
    fn a_document_is_named_by_its_file_and_untitled_without_one() {
        assert_eq!(
            document_name(Some(Path::new("/tmp/report.fodt"))),
            "report.fodt"
        );
        assert_eq!(document_name(None), "Untitled");
    }

    fn is_spreadsheet(path: &Path) -> bool {
        matches!(read(path), Err(Unopened::Other(DocumentKind::Spreadsheet)))
    }

    /// What a worker thread hands a window: the document, what an import says, and its pages.
    #[test]
    fn a_document_is_opened_and_its_pages_set_away_from_the_window() {
        let sample = concat!(env!("CARGO_MANIFEST_DIR"), "/../doc/user-guide.fodt");
        let opened = std::thread::spawn(move || open_path(Path::new(sample)))
            .join()
            .expect("the worker finishes")
            .expect("it opens");
        assert!(opened.imported.is_none(), "an ODF document keeps its path");
        let app = App::new();
        app.take_over(opened.app).expect("a window's app holds it");
        assert!(app.block_count() > 100);
        let session = grind_print::session::Session::new(false);
        session.adopt(opened.pages);
        assert!(session.document(&app).pages.len() > 10);

        let missing = open_path(Path::new("/nowhere/at-all.fodt"));
        assert!(matches!(missing, Err(Unopened::Failed(_))));
    }

    /// The cross-app handoff decides on the *bytes*, never the extension — a `.odt` that is
    /// really a spreadsheet is still a spreadsheet (`core/src/kind.rs`).
    #[test]
    fn a_spreadsheet_is_recognised_by_its_content() {
        let dir = std::env::temp_dir().join("grind-text-gtk-tests");
        std::fs::create_dir_all(&dir).expect("a temp directory");
        let path = dir.join("liar.fodt");
        let bytes = grind_sheet_bytes();
        std::fs::write(&path, bytes).expect("writes");
        assert!(is_spreadsheet(&path));

        let text = grind_text::write_bytes(&grind_text::Document::default(), Form::Flat)
            .expect("writes a text document");
        std::fs::write(&path, text).expect("writes");
        assert!(!is_spreadsheet(&path));
        let _ = std::fs::remove_file(&path);
        assert!(
            is_spreadsheet(Path::new(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../xlsx/tests/data/sample.xlsx"
            ))),
            "a workbook is handed to the spreadsheet window, which imports it"
        );
        let csv = dir.join("prices.CSV");
        std::fs::write(&csv, "item,price\nnut,0.5\n").expect("writes");
        assert!(is_spreadsheet(&csv), "a CSV is handed over too");
        let notes = dir.join("notes.txt");
        std::fs::write(&notes, "item,price\n").expect("writes");
        assert!(!is_spreadsheet(&notes), "by a delimited name only");
        let _ = std::fs::remove_file(&csv);
        let _ = std::fs::remove_file(&notes);
    }

    /// A flat spreadsheet, spelled out rather than depended on: this crate must not have
    /// `grind-sheet` in its manifest, and the whole point of `kind` is that recognising one
    /// needs nothing but the bytes.
    fn grind_sheet_bytes() -> &'static str {
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    office:version="1.4"
    office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
  <office:body><office:spreadsheet/></office:body>
</office:document>"#
    }

    /// `doc/flat-first.md`, at the one keystroke that matters: the name a Save As dialog offers
    /// for a document that has never been saved. A document that already has a path keeps it,
    /// so nothing is ever converted behind somebody's back.
    #[test]
    fn an_unnamed_document_is_offered_the_extension_of_the_form_chosen() {
        assert_eq!(save_name(None, None, Form::Flat), "Untitled.fodt");
        assert_eq!(save_name(None, None, Form::Package), "Untitled.odt");
        let named = Some(Path::new("/tmp/report.fodt"));
        assert_eq!(save_name(named, None, Form::Package), "report.fodt");
        assert_eq!(
            save_name(Some(Path::new("/tmp/report.odt")), None, Form::Flat),
            "report.odt"
        );
    }
}
