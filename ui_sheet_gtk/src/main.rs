// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `grind-sheet-gtk` — the GNOME spreadsheet. A renderer and an event forwarder that owns nothing:
//! all state is in `grind-sheet`'s [`App`]; this crate holds a window, a grid drawing what
//! [`App::get_viewport`] returns, and the editing around it. A field here that is not presentation
//! means the core is missing something.
//!
//! `doc/sheet-shell.md`'s **"Four surfaces"** governs the chrome, and [`actions`] enforces it: one
//! table of verbs read by the wiring, the menus, the shortcuts window and the command palette, so
//! no feature can be added without becoming findable. `chrome_tests` is the check.
//!
//! **The core pushes; this never polls** (rule 3). The observer is a channel sender — it must be
//! `Send`, and a widget is not — drained by one local future that coalesces a burst of changes
//! into one refresh.

mod bars_ui;
mod chart;
mod chart_dialog;
mod chrome;
mod code;
mod explore;
mod filter_ui;
mod find;
mod formatting;
mod formula_ux;
mod geom;
mod grid;
mod keymap;
mod licences;
mod lint;
mod palette;
mod preferences;
// The word processor's file: the same three commands over another `Ui`.
#[path = "../../ui_text_gtk/src/print.rs"]
mod print;
mod recovery;
mod report;
mod rules;
mod settings;
mod sibling;
mod state;
mod tape;
mod theme;
mod unsaved;
mod utility;
mod words;

use grind_core::{tr, tr_later, tr_n};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;

use libadwaita as adw;
use libadwaita::gtk;
use libadwaita::prelude::*;

use grind_open::Unopened;
use grind_sheet::clip::Operation;
use grind_sheet::{App, DocumentKind, Form, Observer, Pos, RecalcMode, a1, csv};
use gtk::{gio, glib};

use grid::{Grid, Notice};

/// The reverse-DNS identity GNOME keys a window, its icon and its settings on.
const APP_ID: &str = "io.github.fwilhe2.Sheet";

/// What this shell edits. The one input `save_name` needs beyond the form.
const KIND: DocumentKind = DocumentKind::Spreadsheet;

/// The word processor's window — what a text document opened here is handed to, the way
/// `grind-text-gtk` hands a spreadsheet to this one (`doc/suite.md`'s cross-app handoff).
const TEXT_APP: &str = "grind-text-gtk";
/// And its application id, which the handoff asks for on the session bus (`sibling`).
const TEXT_ID: &str = "io.github.fwilhe2.Text";

fn main() -> ExitCode {
    grind_open::speak(grind_core::Settings::here().value("language"));
    let app = Arc::new(App::new());

    // The document is opened before the toolkit starts, so a bad path is a shell error
    // with an exit code rather than an empty window with a dialog in front of it. Like
    // every other shell here, a missing file is an error and not a new document.
    let mut args = std::env::args_os().skip(1);
    let mut path: Option<PathBuf> = None;
    // `--render-to <png>` draws one frame, writes it and exits — not a user feature, but how a
    // machine checks a custom-drawn widget still draws.
    let mut render_to: Option<PathBuf> = None;
    // `--overlay names|roles|findings|all` turns the overlays on for that frame, so the modes are
    // assertable too.
    let mut overlays = grind_sheet::view::Overlays::NONE;
    // `--trace <cell>` traces that cell's dependencies on the frame.
    let mut trace: Option<String> = None;
    // `--preview` opens Print Preview over the document, and is then the window drawn.
    let mut preview = false;
    let mut tape = false;
    // `--tape-from <file>`: the tape opened with the file's lines typed into it.
    let mut tape_lines: Option<String> = None;
    // Started by the session bus to open a file the word processor handed over (`sibling`).
    let mut service = false;
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("-V" | "--version") => {
                println!(
                    "grind-sheet-gtk {}",
                    grind_sheet::build_info::describe_version(env!("CARGO_PKG_VERSION"))
                );
                return ExitCode::SUCCESS;
            }
            Some("--tape") => tape = true,
            Some("--preview") => preview = true,
            Some("--gapplication-service") => service = true,
            Some("--tape-from") => {
                let file = args.next().unwrap_or_default();
                match std::fs::read_to_string(&file) {
                    Ok(lines) => {
                        tape = true;
                        tape_lines = Some(lines);
                    }
                    Err(error) => {
                        eprintln!("grind-sheet-gtk: {}: {error}", file.to_string_lossy());
                        return ExitCode::FAILURE;
                    }
                }
            }
            Some("--render-to") => {
                render_to = Some(PathBuf::from(
                    args.next().unwrap_or_else(|| "grid.png".into()),
                ));
            }
            Some("--trace") => trace = args.next().and_then(|cell| cell.into_string().ok()),
            Some("--overlay") => {
                overlays = match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
                    Some("names") => grind_sheet::view::Overlays::NAMES,
                    Some("roles") => grind_sheet::view::Overlays::ROLES,
                    Some("findings") => grind_sheet::view::Overlays::FINDINGS,
                    Some("all") => grind_sheet::view::Overlays::ALL,
                    other => {
                        eprintln!(
                            "grind-sheet-gtk: --overlay takes names, roles, findings or all, not {}",
                            other.unwrap_or("nothing")
                        );
                        return ExitCode::FAILURE;
                    }
                };
            }
            _ if path.is_none() => path = Some(PathBuf::from(flag)),
            _ => {}
        }
    }
    // A file on the command line is opened by the window once it exists (`Ui::load`): a large
    // workbook takes a minute to import, and a process that has not shown a window by then is one
    // the desktop offers to kill.
    let given = path.take();
    // A window with no file is a new document, and a new document here speaks the desktop's
    // language (`fresh_document`).
    if given.is_none() {
        let _ = app.open_bytes("untitled.fods", &fresh_document());
    }

    let mut flags = gio::ApplicationFlags::HANDLES_OPEN;
    if service {
        flags |= gio::ApplicationFlags::IS_SERVICE;
    }
    let application = adw::Application::builder()
        .application_id(APP_ID)
        .flags(flags)
        .build();
    application.connect_startup(|_| theme::install());
    // A file handed over by the word processor, or by a second start of this one: a window of
    // its own.
    application.connect_open(|application, files, _| {
        for path in files.iter().filter_map(gio::prelude::FileExt::path) {
            let app = Arc::new(App::new());
            let _ = app.open_bytes("untitled.fods", &fresh_document());
            let ui = Ui::build(application, &app, None);
            ui.window.present();
            ui.load(&path);
        }
    });
    // A file given while a window of this application is already open goes to that one, which
    // opens it in a window of its own (`connect_open` above); this process has nothing more to do.
    if let Some(file) = &given
        && application.register(None::<&gio::Cancellable>).is_ok()
        && application.is_remote()
    {
        let file = gio::File::for_path(file).uri();
        return match application.run_with_args(&["grind-sheet-gtk", file.as_str()]) {
            code if code == glib::ExitCode::SUCCESS => ExitCode::SUCCESS,
            _ => ExitCode::FAILURE,
        };
    }
    // The document made above is the first window's; a later activation — the desktop's
    // launcher again — is a new, empty one.
    let first = Cell::new(true);
    application.connect_activate(move |application| {
        if !first.replace(false) {
            let app = Arc::new(App::new());
            let _ = app.open_bytes("untitled.fods", &fresh_document());
            let ui = Ui::build(application, &app, None);
            ui.window.present();
            ui.offer_recovery();
            return;
        }
        let ui = Ui::build(application, &app, path.clone());
        if overlays != grind_sheet::view::Overlays::NONE {
            ui.grid.set_overlays(overlays);
        }
        // A frame to compare is the default size, whatever screen it is drawn on, and drawn at
        // rest: a pane sliding in would be caught wherever it had got to.
        ui.window.set_maximized(render_to.is_none());
        if render_to.is_some()
            && let Some(settings) = gtk::Settings::default()
        {
            settings.set_gtk_enable_animations(false);
        }
        ui.window.present();
        // The tape reads numbers as the document spells them, so it opens once the file is in.
        let open_tape = {
            let lines = tape_lines.clone();
            move |ui: &Rc<Ui>| {
                if tape {
                    ui.open_tape();
                }
                if let (Some(lines), Some(dialog)) = (&lines, ui.open_tape_dialog()) {
                    dialog.replay(lines);
                }
            }
        };
        if let Some(given) = given.clone() {
            let render_to = render_to.clone();
            let trace = trace.clone();
            ui.load_then(&given, move |ui| {
                open_tape(ui);
                if let Some(cell) = &trace {
                    ui.trace_cell(cell);
                }
                let previewed = preview.then(|| print::preview(ui)).flatten();
                if let Some(target) = render_to {
                    render_once(ui.window.upcast_ref(), previewed.as_ref(), target);
                }
            });
        } else {
            open_tape(&ui);
            if let Some(target) = render_to.clone() {
                render_once(ui.window.upcast_ref(), None, target);
            } else if !tape {
                ui.offer_recovery();
            }
        }
    });

    // The file argument was consumed above; GApplication must not try to parse it.
    match application.run_with_args::<&str>(&[]) {
        code if code == glib::ExitCode::SUCCESS => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

/// The window and the pieces that have to be told when something changes.
///
/// Everything here is presentation: which file this is, whether it has unsaved changes, and
/// the widgets. The document lives in `App`.
struct Ui {
    app: Arc<App>,
    window: adw::ApplicationWindow,
    grid: Grid,
    /// The two pages of the window: the grid, and its projection.
    stack: gtk::Stack,
    source: gtk::TextView,
    /// Raised while the code view is being filled, so placing its cursor does not read back as
    /// the reader moving it — `formatting::Strip`'s latch, for the same reason.
    updating: Cell<bool>,
    /// The code view line the selection is on, as last marked. The latch above is not enough: GTK
    /// does not always deliver `notify::cursor-position` inside the call that caused it, so the
    /// handler is made idempotent — the same line twice does nothing.
    marked: Cell<Option<usize>>,
    title: adw::WindowTitle,
    toasts: adw::ToastOverlay,
    /// The last `App::undo_offer` toasted, so a refresh toasts each one once, and its toast,
    /// dismissed when the offer no longer stands.
    offered: RefCell<Option<(grind_sheet::UndoOffer, adw::Toast)>>,
    /// Sheets already offered a header freeze in this document, so each is offered once.
    freeze_offered: RefCell<std::collections::HashSet<String>>,
    banner: adw::Banner,
    /// The status bar's number spelling — `1.234,5 · de-DE` — refreshed with the document.
    spelling_badge: gtk::Button,
    /// Beside it, the spelling language, `Spelling: DE` — a menu over the `spell-language` action.
    spelling_picker: gtk::MenuButton,
    tabs: Rc<chrome::Tabs>,
    strip: Rc<formatting::Strip>,
    /// The utility pane, and the split it trails in.
    utility: utility::Utility,
    split: adw::OverlaySplitView,
    formula_bar: Rc<chrome::FormulaBar>,
    /// Ctrl+F and Ctrl+H (`find.rs`).
    find: Rc<find::Find>,
    undo: gtk::Button,
    redo: gtk::Button,
    path: RefCell<Option<PathBuf>>,
    /// The scratch calculator, once opened: kept, so closing it keeps its lines.
    tape: RefCell<Option<Rc<tape::TapeDialog>>>,
    /// The name an imported workbook goes by until it is saved — shown as the
    /// title and offered by Save As. `None` for every document that came from ODF.
    imported: RefCell<Option<String>>,
    /// The full report of the import the open document came from; `None` for one that was not.
    import_report: RefCell<Option<String>>,
    /// Whether there is something to save, as of the last change heeded: see [`Ui::settle`].
    dirty: Cell<bool>,
    /// The changes the core has told of and the window has not heeded.
    changes: async_channel::Receiver<()>,
    recovery: recovery::Recovery,
    /// Set by a load, and consumed by the change it is about to cause — opening a document
    /// notifies like any other change, and it must not leave the new one marked as modified.
    loading: Cell<bool>,
    /// A file is being read on a worker thread (`load_then`).
    opening: Cell<bool>,
    /// A recalculation is running on a worker thread (`recalc_in_background`).
    recalculating: Cell<bool>,
    /// A file to write once that is done, or it would hold results from before the last edit.
    write_after: RefCell<Option<PathBuf>>,
    /// The actions `set_busy` switched off, to switch back on.
    parked: RefCell<Vec<gio::SimpleAction>>,
    /// The widget that had the keyboard when `set_busy` shut the page — an insensitive widget
    /// loses it — to be given it back, or the next key typed goes nowhere.
    refocus: RefCell<Option<gtk::Widget>>,
    /// `editor`'s latch: a close that is waiting on a save must not ask again.
    closing: Cell<bool>,
    /// A text document somebody tried to open here, waiting on the banner's *Open in Text* —
    /// and while it is set, the banner's button means that rather than *Recalculate Anyway*.
    handoff: RefCell<Option<PathBuf>>,
    /// Whether spelling is checked, and in what — remembered across windows and sessions
    /// (`grind_spell::preference`, `doc/spelling.md` "In a spreadsheet"), so turning it off once
    /// keeps it off.
    spelling: Cell<grind_spell::Setting>,
    /// What the last setting that was not *Off* was, so Check Spelling turns back on to the
    /// language somebody chose rather than to Automatic.
    spelling_on: Cell<grind_spell::Setting>,
    /// What that setting came to for this document — `None` while nothing is checked.
    checked: Cell<Option<grind_spell::Choice>>,
    /// The guess has read all a guess reads and cannot change, so the document is no longer
    /// sampled on every edit. Cleared whenever a dictionary is attached afresh.
    settled: Cell<bool>,
    /// What Copy Formatting or the brush picked up: the cells whose look Paste Formatting
    /// carries.
    format_source: Cell<Option<(usize, Pos, Pos)>>,
}

impl Ui {
    fn build(application: &adw::Application, app: &Arc<App>, path: Option<PathBuf>) -> Rc<Self> {
        let grid = Grid::new(app.clone());
        let scroller = gtk::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .child(&grid)
            .build();

        // The code view, on the other page of a stack. A stack rather than a split: a split is a
        // second viewport to keep in step, and one page at a time carries the correspondence.
        let source = code::build();
        let source_scroller = gtk::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .child(&source)
            .build();
        let stack = gtk::Stack::new();
        stack.add_named(&scroller, Some("grid"));
        stack.add_named(&source_scroller, Some("source"));

        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&stack));

        let title = adw::WindowTitle::new(&document_name(path.as_deref()), "");
        let header = adw::HeaderBar::new();
        header.set_title_widget(Some(&title));

        header.pack_start(&icon_button(
            "document-open-symbolic",
            "win.open",
            tr!("Open"),
        ));
        header.pack_start(&icon_button(
            "document-save-symbolic",
            "win.save",
            tr!("Save"),
        ));

        let undo = icon_button("edit-undo-symbolic", "win.undo", tr!("Undo"));
        let redo = icon_button("edit-redo-symbolic", "win.redo", tr!("Redo"));
        let history = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        history.add_css_class("linked");
        history.append(&undo);
        history.append(&redo);
        header.pack_start(&history);

        // The end of the bar, packed right to left: the primary menu outermost, then the two
        // buttons that are about *looking* rather than about the document — which is the
        // HIG's split between the two ends of a header bar.
        let menu = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(&primary_menu())
            .tooltip_text(tr!("Main Menu"))
            .primary(true)
            .build();
        header.pack_end(&menu);
        // The utility pane's toggle, beside the primary menu: what it shows is the selection's,
        // but opening it is a way of looking, like the View menu next to it.
        let details = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-right-symbolic")
            .tooltip_text(tr!("Details"))
            .build();
        header.pack_end(&details);
        header.pack_end(&chrome::view_menu(&grid));

        for (icon, action, tooltip) in HEADER_BUTTONS {
            header.pack_end(&icon_button(icon, action, grind_core::said(tooltip)));
        }

        let banner = adw::Banner::new("");
        let spelling_badge = chrome::number_badge();
        let spelling_picker = chrome::spelling_picker();
        let add_sheet = icon_button("list-add-symbolic", "win.sheet-add", tr!("Add Sheet"));
        add_sheet.add_css_class("flat");
        let tabs = chrome::Tabs::new(&grid, app, &add_sheet);
        let strip = formatting::strip(&grid, app);

        let utility = utility::Utility::new();
        let split = adw::OverlaySplitView::builder()
            .sidebar_position(gtk::PackType::End)
            .show_sidebar(false)
            .content(&toasts)
            .sidebar(&utility.widget)
            .build();
        details
            .bind_property("active", &split, "show-sidebar")
            .bidirectional()
            .sync_create()
            .build();

        let view = adw::ToolbarView::builder().content(&split).build();
        view.add_top_bar(&header);
        // The window's only toolbar: a control belongs there when it reads and writes a property
        // of the selection (`doc/sheet-shell.md`, "Four surfaces"); verbs go to the context menu
        // and the palette. In a narrow window it moves to the bottom, where a thumb reaches it.
        // In a scroller, so a window narrower than the bar still fits: the bar scrolls sideways.
        let format_bar = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_width(true)
            .propagate_natural_height(true)
            .child(&chrome::format_bar(&strip.widget))
            .build();
        let top_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
        top_slot.append(&format_bar);
        let bottom_slot = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .visible(false)
            .build();
        view.add_top_bar(&top_slot);
        let formula_bar = chrome::formula_bar(&grid, app, true);
        view.add_top_bar(&formula_bar.widget);
        // Under the formula bar, so the bar that shows a found cell's formula is directly
        // above the one that found it. Hidden until Ctrl+F: it is not a fifth surface.
        let find = find::Find::new(app, &grid);
        view.add_top_bar(&find.bar);
        view.add_top_bar(&banner);
        view.add_bottom_bar(&bottom_slot);
        view.add_bottom_bar(&chrome::bottom_bar(
            &tabs.widget,
            &chrome::status_bar(&grid, app, &spelling_badge, &spelling_picker),
        ));

        let window = adw::ApplicationWindow::builder()
            .application(application)
            .default_width(1100)
            .default_height(700)
            .maximized(true)
            .content(&view)
            .build();
        // The grid is what the keys are for, so it starts focused rather than waiting for a
        // click to make the arrow keys work. Two traits spell `set_focus`; this is the one.
        gtk::prelude::GtkWindowExt::set_focus(&window, Some(&grid));
        window.add_breakpoint(narrow_layout(&split, &format_bar, &top_slot, &bottom_slot));

        let remembered = grind_spell::preference::load(grind_core::DocumentKind::Spreadsheet);
        // The bridge. `Observer` is `Send + Sync` and a widget is neither, so what crosses
        // is a token; the window does the reading, *after* the mutation that sent it has
        // released the lock.
        let (sender, changes) = async_channel::unbounded::<()>();
        app.set_observer(Arc::new(Bridge(sender)));
        let ui = Rc::new(Self {
            app: app.clone(),
            window,
            grid,
            stack,
            source,
            updating: Cell::new(false),
            marked: Cell::new(None),
            title,
            toasts,
            offered: RefCell::new(None),
            freeze_offered: RefCell::new(std::collections::HashSet::new()),
            banner,
            spelling_badge,
            spelling_picker,
            tabs,
            strip,
            utility,
            split,
            formula_bar,
            find,
            undo,
            redo,
            path: RefCell::new(path),
            tape: RefCell::new(None),
            dirty: Cell::new(false),
            changes,
            recovery: recovery::Recovery::new(grind_open::copy_sheet(app.clone())),
            loading: Cell::new(false),
            opening: Cell::new(false),
            recalculating: Cell::new(false),
            write_after: RefCell::new(None),
            parked: RefCell::new(Vec::new()),
            refocus: RefCell::new(None),
            imported: RefCell::new(None),
            import_report: RefCell::new(None),
            closing: Cell::new(false),
            handoff: RefCell::new(None),
            spelling: Cell::new(remembered),
            spelling_on: Cell::new(match remembered {
                grind_spell::Setting::Off => grind_spell::Setting::Automatic,
                on => on,
            }),
            checked: Cell::new(None),
            settled: Cell::new(false),
            format_source: Cell::new(None),
        });
        ui.wire(application);
        ui.check_spelling(false);
        ui.check_settings();
        ui.refresh();
        // Nothing has moved yet, so the status bar and the formula bar would otherwise stay
        // empty until the first keystroke.
        ui.grid.set_selection(ui.grid.selection());
        ui
    }

    /// *Copy Formatting*: remember the selection, whose look *Paste Formatting* carries.
    fn copy_formatting(self: &Rc<Self>) {
        self.format_source.set(self.grid.target());
    }

    /// *Paste Formatting*: the remembered cells' style and number format onto the selection,
    /// repeated across it (`App::clone_formatting_shown`).
    fn paste_formatting(self: &Rc<Self>) {
        let (Some(source), Some(target)) = (self.format_source.get(), self.grid.target()) else {
            self.toast(tr!(
                "Copy Formatting first, from the cells whose look you want."
            ));
            return;
        };
        if let Err(error) = self.app.clone_formatting_shown(source, target) {
            self.toast(&error.to_string());
        }
    }

    fn wire(self: &Rc<Self>, application: &adw::Application) {
        self.accept_drops();
        self.grid.connect_selection_changed(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |_| ui.show_details()
        ));
        self.split.connect_show_sidebar_notify(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |_| ui.show_details()
        ));
        // The brush: on, it picks up the selection's look; the next selection made gets it, and
        // the brush goes off again.
        self.strip.brush.connect_toggled(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move |brush| {
                if brush.is_active() {
                    ui.copy_formatting();
                }
            }
        ));
        self.grid.connect_selection_released(glib::clone!(
            #[weak(rename_to = ui)]
            self,
            move || {
                if ui.strip.brush.is_active() {
                    ui.strip.brush.set_active(false);
                    ui.paste_formatting();
                }
            }
        ));

        // An edit's ripple is a recalculation of the whole document, which for a big one is
        // minutes: it is owed rather than done inside the edit, and paid for here, off this
        // thread, with the window still drawn (`recalc_in_background`).
        self.app.defer_recalc(true);
        glib::spawn_future_local(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            async move {
                while ui.changes.recv().await.is_ok() {
                    ui.heed_changes();
                }
            }
        ));

        // A finished replace is announced with an Undo button, the window's own toast for
        // an edit that touched more than the cell in front of somebody.
        let weak = Rc::downgrade(self);
        self.find.connect_said(move |text| {
            if let Some(ui) = weak.upgrade() {
                ui.undoable_toast(text);
            }
        });

        self.grid.connect_notice(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |notice| ui.notice(notice)
        ));

        self.banner.connect_button_clicked(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |_| if ui.handoff.borrow().is_some() {
                ui.hand_over();
            } else {
                ui.recalculate();
            }
        ));

        let starter = gio::SimpleAction::new(TARGETED[1], Some(glib::VariantTy::UINT32));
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

        // Friendly formulas are a *view*, so the action carries the state a checkbox in the
        // menu reads — the one action here that is not a verb.
        let friendly = gio::SimpleAction::new_stateful(
            "friendly-formulas",
            None,
            &self.formula_bar.friendly().to_variant(),
        );
        friendly.connect_activate(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |action, _| {
                let on = !ui.formula_bar.friendly();
                ui.formula_bar.set_friendly(on);
                action.set_state(&on.to_variant());
            }
        ));
        self.window.add_action(&friendly);

        // The overlays, stateful: a way of looking at the document, so the toggle carries its
        // own state, and neither writes a byte — no confirmation, no dirty flag, no undo entry.
        type Flag = fn(&mut grind_sheet::view::Overlays) -> &mut bool;
        let flags: [(&str, Flag); 3] = [
            ("show-names", |o| &mut o.names),
            ("show-roles", |o| &mut o.roles),
            ("show-findings", |o| &mut o.findings),
        ];
        for (name, flag) in flags {
            let on = *flag(&mut self.grid.overlays());
            let action = gio::SimpleAction::new_stateful(name, None, &on.to_variant());
            action.connect_activate(glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |action, _| {
                    let mut overlays = ui.grid.overlays();
                    let on = flag(&mut overlays);
                    *on = !*on;
                    let on = *on;
                    ui.grid.set_overlays(overlays);
                    action.set_state(&on.to_variant());
                    // The formula bar reads the name overlay too (§3.3), and it refreshes
                    // on a selection change rather than on a repaint — so tell it the
                    // selection it already has.
                    ui.grid.set_selection(ui.grid.selection());
                }
            ));
            self.window.add_action(&action);
            accelerate(application, name);
        }

        // The third reading: each formula shown instead of its result, as `grind sheet view
        // --formulas` prints it. Stateful and written to nothing, like the two above.
        let shown = gio::SimpleAction::new_stateful(
            "show-formulas",
            None,
            &self.grid.formulas().to_variant(),
        );
        shown.connect_activate(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |action, _| {
                let on = !ui.grid.formulas();
                ui.grid.set_formulas(on);
                action.set_state(&on.to_variant());
            }
        ));
        self.window.add_action(&shown);

        // Fitting on opening: the person's setting, like spelling. Turned on, it fits what is open
        // now as well; turned off, the document's own sizes come back. Neither writes the file.
        let fit = gio::SimpleAction::new_stateful(
            "fit-on-open",
            None,
            &grind_sheet::fit::on_open().to_variant(),
        );
        fit.connect_activate(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |action, _| {
                let on = !grind_sheet::fit::on_open();
                if let Err(why) = grind_sheet::fit::remember_on_open(on) {
                    return ui.toast(&why);
                }
                action.set_state(&on.to_variant());
                if on {
                    ui.grid.show_fit();
                } else {
                    ui.grid.hide_fit();
                }
            }
        ));
        self.window.add_action(&fit);

        // Spelling: one toggle, Shift+F7 as in every office suite, and a language choice beside
        // it. Both write the person's remembered setting, not the document — no undo entry, no
        // dirty flag — and apply to every spreadsheet window from then on, so *off* stays off.
        let check = gio::SimpleAction::new_stateful(
            "spell-check",
            None,
            &(self.spelling.get() != grind_spell::Setting::Off).to_variant(),
        );
        check.connect_activate(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |_, _| {
                let next = match ui.spelling.get() {
                    grind_spell::Setting::Off => ui.spelling_on.get(),
                    _ => grind_spell::Setting::Off,
                };
                ui.set_spelling(next);
            }
        ));
        self.window.add_action(&check);
        accelerate(application, "spell-check");
        let language = gio::SimpleAction::new_stateful(
            TARGETED[0],
            Some(glib::VariantTy::STRING),
            &self.spelling.get().tag().to_variant(),
        );
        language.connect_activate(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |_, target| {
                if let Some(setting) = target
                    .and_then(gtk::glib::Variant::get::<String>)
                    .and_then(|tag| grind_spell::Setting::from_tag(&tag))
                {
                    ui.set_spelling(setting);
                }
            }
        ));
        self.window.add_action(&language);

        // The document as its projection, on the other page of the stack — stateful like the
        // overlays: a reading, turned off by the same item.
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

        // Moving the cursor in the source selects the cell that line projects — §6.2's map in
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
                details: self.split.shows_sidebar(),
                zoom: self.grid.zoom(),
            },
        );
    }

    /// Show `path` as a window last showed it, if one did.
    fn recall_window(&self, path: &Path) {
        let Some(seen) = grind_core::recall_window(path) else {
            return;
        };
        self.window.set_default_size(seen.width, seen.height);
        self.window.set_maximized(seen.maximized);
        self.split.set_show_sidebar(seen.details);
        self.grid.set_zoom(seen.zoom);
    }

    // --- the code view ---

    /// Switch between the grid and its source.
    fn show_source(self: &Rc<Self>, on: bool) {
        self.stack
            .set_visible_child_name(if on { "source" } else { "grid" });
        if on {
            self.fill_source();
            let _ = self.source.grab_focus();
        } else {
            gtk::prelude::GtkWindowExt::set_focus(&self.window, Some(&self.grid));
        }
    }

    /// Paint the projection, with the active cell's own line marked.
    fn fill_source(self: &Rc<Self>) {
        let projection = self.app.project();
        let line = self
            .app
            .sheet_name(self.grid.sheet())
            .ok()
            .map(|name| a1::format(Some(&name), self.grid.selection().active))
            .and_then(|address| projection.line_of(&address));
        self.updating.set(true);
        code::fill(&self.source, &projection, line);
        self.marked.set(line);
        self.updating.set(false);
    }

    /// The source's cursor moved: select the cell that line projects. A **sheet's own name** is
    /// checked first: a bare name is also a cell address (`Sheet1` is column `SHEET`, row 1), and
    /// `sheet Sales {` should open the sheet.
    fn source_moved(self: &Rc<Self>) {
        if self.updating.get() || self.stack.visible_child_name().as_deref() != Some("source") {
            return;
        }
        let line = code::line_at_cursor(&self.source);
        // Already answered. Without this the window hangs: `set_selection` below leads to a
        // repaint, GTK delivers the cursor notify again afterwards, and the handler answers a
        // move that never happened.
        if self.marked.get() == Some(line) {
            return;
        }
        self.marked.set(Some(line));
        let projection = self.app.project();
        let Some(address) = projection.address_on_line(line) else {
            return;
        };
        if let Ok(sheet) = a1::sheet(&self.app, address) {
            self.grid.set_sheet(sheet);
        } else if let Ok((sheet, start, _end)) =
            a1::parse(address).and_then(|reference| a1::resolve(&self.app, &reference))
        {
            self.grid.set_sheet(sheet);
            self.grid.set_selection(keymap::Selection::at(start));
        }
        // The tag only — moving the cursor from the handler that runs because the cursor moved
        // is the loop this whole guard exists for. See `code::mark`.
        code::mark(&self.source, line);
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
        self.title.set_title(&self.name());
        self.title.set_subtitle(if self.dirty.get() {
            tr!("Unsaved changes")
        } else {
            ""
        });
        self.undo.set_sensitive(self.app.can_undo());
        self.redo.set_sensitive(self.app.can_redo());
        self.undo
            .set_tooltip_text(Some(&palette::undo(self.app.undo_name().as_deref())));
        self.redo
            .set_tooltip_text(Some(&palette::redo(self.app.redo_name().as_deref())));
        match self.app.undo_offer() {
            Some(offer) if self.offered.borrow().as_ref().map(|(o, _)| o) != Some(&offer) => {
                let toast = self.undo_toast(&offer.said);
                self.offered.replace(Some((offer, toast)));
            }
            Some(_) => {}
            // Its Undo would take back some other edit now.
            None => {
                if let Some((_, toast)) = self.offered.take() {
                    toast.dismiss();
                }
            }
        }
        self.tabs.refresh();
        self.spelling_badge
            .set_label(&grind_sheet::locale::badge(self.app.locale().as_ref()));
        // Undo, redo and a load all change the cell under an unmoved selection, which is
        // what the format strip is showing.
        self.strip.refresh();
        self.show_details();
    }

    /// The utility pane says what is selected, when it is open.
    fn show_details(&self) {
        if self.split.shows_sidebar() {
            let traced = self.grid.trace().and_then(|(sheet, pos, _)| {
                let found = self.app.dependencies(sheet, pos, 3).ok()?;
                let name = self.app.sheet_name(sheet).ok()?;
                Some((found, grind_sheet::a1::format(Some(&name), pos)))
            });
            let grid = self.grid.downgrade();
            let go: Rc<dyn Fn(usize, grind_sheet::Pos)> = Rc::new(move |sheet, pos| {
                if let Some(grid) = grid.upgrade() {
                    grid.set_sheet(sheet);
                    grid.set_selection(keymap::Selection::at(pos));
                }
            });
            self.utility.show(
                &self.app,
                self.grid.sheet(),
                self.grid.selection(),
                self.grid.selected_chart(),
                traced.as_ref().map(|(found, name)| (found, name.clone())),
                &go,
            );
        }
    }

    /// Write the sizes Fit on Open shows, one undo step per sheet.
    fn keep_fit(&self) {
        let sheets = 0..self.app.sheet_count();
        if !sheets.clone().any(|sheet| self.app.shows_fit(sheet)) {
            return self.toast(tr!("No fitted sizes to keep: turn on View ▸ Fit on Open"));
        }
        for sheet in sheets {
            if let Err(error) = self.app.keep_fit(sheet) {
                return self.toast(&tr!("Could not keep them: {error}", error = error));
            }
        }
    }

    /// `--trace`: trace the cell at `address` on the sheet it names, with the cursor on it, as
    /// choosing *Trace Dependencies* there leaves the window.
    fn trace_cell(&self, address: &str) {
        if let Ok((sheet, pos, _)) = grind_sheet::a1::parse(address)
            .and_then(|reference| grind_sheet::a1::resolve(&self.app, &reference))
        {
            if sheet == self.grid.sheet() {
                self.grid.set_selection(keymap::Selection::at(pos));
            }
            self.grid.set_trace(Some((sheet, pos, 2)));
            self.split.set_show_sidebar(true);
            self.show_details();
        }
    }

    /// Trace Dependencies on the active cell, two levels deep, or stop when it is the cell traced.
    fn toggle_trace(&self) {
        let (sheet, active) = (self.grid.sheet(), self.grid.selection().active);
        match self.grid.trace() {
            Some((traced, at, _)) if (traced, at) == (sheet, active) => self.grid.set_trace(None),
            _ => {
                self.grid.set_trace(Some((sheet, active, 2)));
                self.split.set_show_sidebar(true);
            }
        }
        self.show_details();
    }

    /// What the document is called, for a PDF of it: its file's name without the ending, or the
    /// workbook's it was imported from.
    fn stem(&self) -> Option<String> {
        let imported = self.imported.borrow().as_deref().map(PathBuf::from);
        let path = self.path.borrow().clone().or(imported)?;
        Some(path.file_stem()?.to_string_lossy().into_owned())
    }

    /// The document as a PDF, for `print.rs`.
    fn pdf(
        &self,
        options: &grind_print::Options,
    ) -> Result<(Vec<u8>, grind_print::Report), String> {
        let fonts = grind_print::fonts_for_sheets(&self.app);
        grind_print::export_sheets(&self.app, fonts, options, None)
    }

    /// The pages that PDF has, for `print.rs`.
    fn pages(
        &self,
        options: &grind_print::Options,
    ) -> Result<(grind_print::ops::Document, grind_print::Typesetter), String> {
        let setter = grind_print::Typesetter::new(grind_print::fonts_for_sheets(&self.app));
        let doc = grind_print::typeset_sheets(&self.app, &setter, options, None);
        Ok((doc.map_err(|e| e.to_string())?, setter))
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

    // --- spelling (`doc/spelling.md`, "In a spreadsheet") ---

    /// Attach a dictionary for what the Spelling setting says — on every open, and when the
    /// setting changes — and hand the grid the speller its cell menu teaches words to. `say`
    /// announces the outcome, which a change of setting wants and an open does not; a document
    /// in a language there is no dictionary for always says so, once, rather than underlining
    /// every word.
    fn check_spelling(self: &Rc<Self>, say: bool) {
        self.settled.set(false);
        let setting = self.spelling.get();
        self.spelling_picker.set_label(&setting.chip());
        self.spelling_picker.set_tooltip_text(Some(&tr!(
            "Spelling: {language} — click to choose",
            language = grind_core::said(setting.label())
        )));
        let outcome = setting.apply(&self.app);
        let speller = match outcome {
            Ok(Some((choice, speller))) => {
                self.checked.set(Some(choice));
                if say {
                    self.toast(&tr!(
                        "Checking spelling in {language}",
                        language = choice.describe()
                    ));
                }
                Some(speller)
            }
            Ok(None) => {
                self.checked.set(None);
                if say {
                    self.toast(tr!(
                        "Spelling is off in every spreadsheet until it is turned back on"
                    ));
                }
                None
            }
            Err(why) => {
                self.checked.set(None);
                self.toast(&tr!("Spelling is not checked: {why}", why = why));
                None
            }
        };
        self.grid.set_speller(speller);
        if let Some(action) = self.window.lookup_action("spell-check") {
            action.change_state(&self.checked.get().is_some().to_variant());
        }
    }

    /// Choose a spelling setting, remember it for every spreadsheet window, and apply it.
    fn set_spelling(self: &Rc<Self>, setting: grind_spell::Setting) {
        if let Err(why) =
            grind_spell::preference::save(grind_core::DocumentKind::Spreadsheet, setting)
        {
            self.toast(&why);
        }
        self.adopt_spelling(setting);
    }

    /// Check spelling here as `setting` says.
    fn adopt_spelling(self: &Rc<Self>, setting: grind_spell::Setting) {
        self.spelling.set(setting);
        if setting != grind_spell::Setting::Off {
            self.spelling_on.set(setting);
        }
        if let Some(action) = self.window.lookup_action("spell-language") {
            action.change_state(&setting.tag().to_variant());
        }
        self.check_spelling(true);
    }

    /// Preferences at `page`, this window following a setting changed there.
    fn preferences(self: &Rc<Self>, page: preferences::Page) {
        let ui = self.clone();
        preferences::present(&self.window, page, move |key| {
            if key == "spelling.spreadsheet" {
                ui.adopt_spelling(grind_spell::preference::load(
                    grind_core::DocumentKind::Spreadsheet,
                ));
            }
        });
    }

    /// While the language is only a guess — a new document, or one stating none — guess again
    /// as it fills, so the first words typed into an empty sheet decide it rather than the
    /// desktop's language (`grind_spell::reguess`). Settled once the document has more words
    /// than a guess reads, so a large sheet is not sampled on every edit.
    fn reconsider_spelling(self: &Rc<Self>) {
        use grind_spell::Source;
        let Some(choice) = self.checked.get() else {
            return;
        };
        if self.settled.get()
            || self.spelling.get() != grind_spell::Setting::Automatic
            || !matches!(choice.source, Source::Guessed | Source::Default)
        {
            return;
        }
        let words = grind_core::spell::Spelled::sample(&*self.app).len();
        if grind_spell::reguess(&self.app, self.spelling.get(), choice, words) {
            self.check_spelling(false);
        } else if words >= grind_core::spell::GUESS_SAMPLE {
            // A guess cannot change past the sample, so stop asking.
            self.settled.set(true);
        }
    }

    /// A toast with an Undo button — the HIG pattern for anything destructive that is
    /// cheaper to do and take back than to confirm first.
    fn undoable_toast(self: &Rc<Self>, text: &str) {
        self.undo_toast(text);
    }

    /// [`Ui::undoable_toast`], handing the toast back.
    fn undo_toast(self: &Rc<Self>, text: &str) -> adw::Toast {
        let toast = adw::Toast::builder()
            .title(text)
            .button_label(tr!("Undo"))
            .build();
        toast.connect_button_clicked(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |_| {
                ui.step_back(true);
            }
        ));
        self.toasts.add_toast(toast.clone());
        toast
    }

    /// A toast whose button enters what the entry may have been meant as (`App::entry_offer`).
    fn offer_toast(self: &Rc<Self>, text: &str, label: &str) {
        let toast = adw::Toast::builder()
            .title(text)
            .button_label(label)
            .build();
        toast.connect_button_clicked(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move |_| {
                if let Some(Err(error)) = ui.app.take_entry_offer(RecalcMode::Document) {
                    ui.toast(&error.to_string());
                }
            }
        ));
        self.toasts.add_toast(toast);
    }

    /// Undo, or with `back` false redo, and light up what came back.
    fn step_back(&self, back: bool) {
        let stepped = if back {
            self.app.undo()
        } else {
            self.app.redo()
        };
        if let Some(footprint) = self.app.touched().filter(|_| stepped) {
            self.grid.flash(footprint);
        }
    }

    fn notice(self: &Rc<Self>, notice: Notice) {
        match notice {
            Notice::BadFormula(message, _) => {
                self.toast(&tr!("Not a formula: {message}", message = message));
            }
            Notice::Refused(message) => self.toast(&message),
            // A toast with Undo: the entry landed, and taking it back is the other answer.
            Notice::Read(sentence) => match self.app.entry_offer() {
                Some(offer) => self.offer_toast(&sentence, offer.label),
                None => self.undoable_toast(&sentence),
            },
            // A banner rather than a toast: this is a *state* the document is in, not an
            // event that happened, and it stays true until something recalculates.
            Notice::RecalcSkipped(spoiled) => {
                self.handoff.borrow_mut().take();
                self.banner.set_title(&tr_n!(
                    "{count} formula uses a function this build does not have — \
                     recalculating would replace its saved value",
                    "{count} formulas use functions this build does not have — \
                     recalculating would replace their saved values",
                    spoiled
                ));
                self.banner
                    .set_button_label(Some(tr!("Recalculate Anyway")));
                self.banner.set_revealed(true);
            }
            Notice::EditChart(index) => self.chart_dialog(Some(index)),
            Notice::ExportChart(index) => self.export_chart(index),
            Notice::DeleteChart(index) => self.delete_chart(index),
            Notice::FollowLink(at) => {
                self.follow_link(at);
            }
            Notice::FreezeHeader(sheet) => {
                if grind_sheet::verbs::should_offer_freeze_header(&self.app, sheet)
                    && let Ok(name) = self.app.sheet_name(sheet)
                    && self.freeze_offered.borrow_mut().insert(name)
                {
                    let toast = adw::Toast::builder()
                        .title(grind_core::said(grind_sheet::verbs::FREEZE_HEADER_OFFER))
                        .button_label(grind_core::said(grind_sheet::verbs::FREEZE_HEADER_BUTTON))
                        .build();
                    toast.connect_button_clicked(glib::clone!(
                        #[strong(rename_to = ui)]
                        self,
                        move |_| {
                            if let Err(error) = grind_sheet::verbs::freeze_first_row(&ui.app, sheet)
                            {
                                ui.toast(&error.to_string());
                            }
                        }
                    ));
                    self.toasts.add_toast(toast);
                }
            }
        }
    }

    fn recalculate(self: &Rc<Self>) {
        self.banner.set_revealed(false);
        self.recalc_in_background(false, true);
    }

    /// Recalculate the whole document on a worker thread (`App::recalc_in_place`), with a toast
    /// that says how far it has got. `merge` folds the result into the undo entry of the edit
    /// that owed it; `force` writes it even where it would turn a saved value into an error,
    /// which is what asking for a recalculation (F9, the banner) means and an edit's ripple
    /// does not.
    ///
    /// The window stays drawn, because the worker holds only a read lock; it is `set_busy` that
    /// keeps it from being written to, since a writer waiting behind that lock would stop every
    /// repaint behind it.
    fn recalc_in_background(self: &Rc<Self>, merge: bool, force: bool) {
        if self.recalculating.replace(true) {
            return;
        }
        let notice = adw::Toast::builder()
            .title(tr!("Recalculating…"))
            .timeout(0)
            .build();
        self.toasts.add_toast(notice.clone());
        self.set_busy(true);

        let progress = Arc::new((
            std::sync::atomic::AtomicUsize::new(0),
            std::sync::atomic::AtomicUsize::new(0),
        ));
        let finished = Rc::new(Cell::new(false));
        glib::timeout_add_local(
            std::time::Duration::from_millis(150),
            glib::clone!(
                #[strong]
                notice,
                #[strong]
                progress,
                #[strong]
                finished,
                move || {
                    if finished.get() {
                        return glib::ControlFlow::Break;
                    }
                    let done = progress.0.load(std::sync::atomic::Ordering::Relaxed);
                    let total = progress.1.load(std::sync::atomic::Ordering::Relaxed);
                    if let Some(percent) = (done * 100).checked_div(total) {
                        notice.set_title(&tr!("Recalculating… {percent}%", percent = percent));
                    }
                    glib::ControlFlow::Continue
                }
            ),
        );

        let ui = self.clone();
        glib::spawn_future_local(async move {
            let app = ui.app.clone();
            let result = gio::spawn_blocking(move || {
                app.recalc_in_place(merge, force, |done, total| {
                    progress.0.store(done, std::sync::atomic::Ordering::Relaxed);
                    progress
                        .1
                        .store(total, std::sync::atomic::Ordering::Relaxed);
                })
            })
            .await;
            finished.set(true);
            notice.dismiss();
            ui.set_busy(false);
            ui.recalculating.set(false);
            match result {
                // The document changed while it was being computed: ask again, on the new one.
                Ok(Ok(None)) => ui.recalc_in_background(false, force),
                Ok(Ok(Some(recalc))) if !force => {
                    if recalc.spoiled > 0 {
                        ui.grid.report(Notice::RecalcSkipped(recalc.spoiled));
                    }
                }
                Ok(Ok(Some(recalc))) if recalc.spoiled > 0 => ui.undoable_toast(&tr_n!(
                    "{count} cell became an error",
                    "{count} cells became errors",
                    recalc.spoiled
                )),
                Ok(Ok(Some(recalc))) if recalc.changed > 0 => ui.toast(&tr_n!(
                    "{count} cell recalculated",
                    "{count} cells recalculated",
                    recalc.changed
                )),
                Ok(Ok(Some(_))) => ui.toast(tr!("Already up to date")),
                Ok(Err(error)) => ui.toast(&error.to_string()),
                Err(_) => ui.toast(tr!("Recalculation failed")),
            }
            ui.refresh();
            ui.grid.invalidate();
            let path = ui.write_after.take();
            if let Some(path) = path {
                ui.write(&path);
            }
        });
    }

    /// Shut the window against edits while a worker thread has the document: the page, the bars
    /// and every action — which takes the menus, the buttons and the accelerators with it. The
    /// close button stays, and so do scrolling and the tabs of the grid it is showing.
    fn set_busy(&self, busy: bool) {
        if busy {
            let focused = gtk::prelude::GtkWindowExt::focus(&self.window);
            self.refocus.replace(focused);
        }
        self.stack.set_sensitive(!busy);
        self.strip.widget.set_sensitive(!busy);
        self.formula_bar.widget.set_sensitive(!busy);
        self.find.bar.set_sensitive(!busy);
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

    /// Take in what has changed. N changes are one repaint, which is what keeps a recalculation
    /// of a thousand cells from queueing a thousand frames.
    fn heed_changes(self: &Rc<Self>) {
        while self.changes.try_recv().is_ok() {}
        let opened = self.loading.replace(false);
        self.dirty.set(!opened);
        if !opened {
            self.recovery
                .edited(&self.name(), self.path.borrow().as_deref());
        }
        self.refresh();
        self.grid.invalidate();
        // A document just opened is checked in its own language; one being edited
        // may still be deciding what its language is.
        if opened {
            self.check_spelling(false);
        } else {
            self.reconsider_spelling();
        }
        if self.app.take_recalc_owed() {
            self.recalc_in_background(true, false);
        }
    }

    /// [`Ui::heed_changes`], when there is one.
    fn heed_waiting(self: &Rc<Self>) {
        if !self.changes.is_empty() {
            self.heed_changes();
        }
    }

    /// Store the cell being typed and heed the change, after which `dirty` is right. `false` when
    /// the cell stays open, because it cannot be stored as it is.
    fn settle(self: &Rc<Self>) -> bool {
        self.grid.commit(None);
        self.heed_waiting();
        !self.grid.is_editing()
    }

    // --- files ---

    fn save(self: &Rc<Self>) {
        if !self.settle() {
            return self.closing.set(false);
        }
        let path = self.path.borrow().clone();
        match path {
            Some(path) => self.write(&path),
            None => self.save_as(),
        }
    }

    fn write(self: &Rc<Self>, path: &Path) {
        self.heed_waiting();
        if self.recalculating.get() {
            *self.write_after.borrow_mut() = Some(path.to_owned());
            return;
        }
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
                // No "Saved" toast: the subtitle's "Unsaved changes" clearing is the
                // confirmation, and routine success asking to be noticed is noise. A save
                // that *fails* still says so below.
                self.refresh();
                remember_recent(path);
                if self.closing.get() {
                    self.window.close();
                }
            }
            Err(error) => {
                // A failed save cancels the close, or the work is gone.
                self.closing.set(false);
                self.toast(&tr!("Could not save: {error}", error = error));
            }
        }
    }

    fn save_as(self: &Rc<Self>) {
        if !self.settle() {
            return self.closing.set(false);
        }
        let form = grind_core::Settings::here().document_form();
        let dialog = gtk::FileDialog::builder()
            .title(tr!("Save As"))
            .filters(&spreadsheet_save_filters(form))
            .initial_name(save_name(
                self.path.borrow().as_deref(),
                (self.imported.borrow().clone())
                    .or_else(|| grind_open::named_after_sheet(&self.app))
                    .as_deref(),
                form,
            ))
            .build();
        dialog.save(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |result| match result.ok().and_then(|file| file.path()) {
                    Some(path) => ui.write(&path),
                    // Cancelled: whatever was waiting on the save is off too.
                    None => ui.closing.set(false),
                }
            ),
        );
    }

    fn open(self: &Rc<Self>) {
        self.confirm_discard(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            move || {
                let dialog = gtk::FileDialog::builder()
                    .title(tr!("Open"))
                    .filters(&spreadsheet_filters())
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

    fn load(self: &Rc<Self>, path: &Path) {
        self.load_then(path, |_| {});
    }

    /// A file dropped on the window opens as File ▸ Open would open it, and one grind does not
    /// open is refused in words (`grind_open::dropped`).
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
        let onto = Some(DocumentKind::Spreadsheet);
        match grind_open::dropped(&name, &bytes, onto) {
            grind_open::Dropped::Open | grind_open::Dropped::Insert => {
                let path = path.to_owned();
                self.confirm_discard(glib::clone!(
                    #[strong(rename_to = ui)]
                    self,
                    move || ui.load(&path)
                ));
            }
            grind_open::Dropped::Refuse => self.toast(&grind_open::refusal(&name, onto)),
        }
    }

    /// Open `path`, then call `done`. Everything slow — reading, importing, parsing — runs on a
    /// worker thread (which touches no `App` and no widget), so the window stays
    /// drawn and answers the desktop's pings however large the file is; only handing the
    /// finished document over happens here.
    fn load_then(self: &Rc<Self>, path: &Path, done: impl FnOnce(&Rc<Self>) + 'static) {
        if self.opening.replace(true) {
            return self.toast(tr!("Still opening another file"));
        }
        let notice = adw::Toast::builder()
            .title(tr!(
                "Opening {file} — a large file takes a while…",
                file = path.file_name().unwrap_or_default().to_string_lossy()
            ))
            .timeout(0)
            .build();
        // Said only when the open is still going after a moment, or every small file flashes it.
        let pending = Rc::new(Cell::new(true));
        {
            let (ui, notice, pending) = (self.clone(), notice.clone(), pending.clone());
            glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
                if pending.get() {
                    ui.toasts.add_toast(notice);
                }
            });
        }
        self.set_busy(true);
        let ui = self.clone();
        let path = path.to_owned();
        glib::spawn_future_local(async move {
            let worker_path = path.clone();
            let opened = gio::spawn_blocking(move || {
                // The ODS reader is tolerant by construction and would hand back a text document
                // with no sheets in it, so the kind is asked for.
                grind_open::open(&worker_path, Some(DocumentKind::Spreadsheet))
            })
            .await;
            pending.set(false);
            notice.dismiss();
            ui.set_busy(false);
            ui.opening.set(false);
            match opened {
                Ok(
                    Ok(grind_open::Opened {
                        document: grind_open::Document::Text(_),
                        ..
                    })
                    | Err(Unopened::Other(DocumentKind::Text)),
                ) => ui.offer_handoff(&path),
                Ok(Ok(grind_open::Opened {
                    document: grind_open::Document::Sheet(document),
                    imported,
                })) => {
                    // The open's own notification is swallowed so an ODF document comes up
                    // unmodified. An imported workbook or CSV is *meant* to come up modified —
                    // nothing has saved it — so for one the notification is let through.
                    ui.loading.set(imported.is_none());
                    ui.remember_window();
                    match ui.app.open_document(*document) {
                        Ok(()) => {
                            ui.recovery.let_go();
                            // An import has never been saved: Save asks where the ODF goes.
                            *ui.path.borrow_mut() = imported.is_none().then(|| path.clone());
                            *ui.imported.borrow_mut() = None;
                            *ui.import_report.borrow_mut() = None;
                            ui.freeze_offered.borrow_mut().clear();
                            ui.grid.set_sheet(ui.app.first_shown_sheet());
                            if grind_sheet::fit::on_open() {
                                ui.grid.show_fit();
                            }
                            if let Some(imported) = imported {
                                ui.adopt_import(imported);
                            } else {
                                remember_recent(&path);
                                ui.recall_window(&path);
                                ui.check_whole(&path);
                                ui.offer_recovery();
                            }
                        }
                        Err(error) => {
                            ui.loading.set(false);
                            ui.toast(&tr!("Could not open: {error}", error = error));
                        }
                    }
                }
                Ok(Err(error)) => ui.toast(&tr!("Could not open: {error}", error = error)),
                Err(_) => ui.toast(tr!("Could not open: the file was too much for the reader")),
            }
            done(&ui);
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
            return self.toast(tr!("Still opening another file"));
        }
        self.set_busy(true);
        let ui = self.clone();
        glib::spawn_future_local(async move {
            let work = left.clone();
            let opened = gio::spawn_blocking(move || work.open()).await;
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
        (document, taken): (grind_open::Document, grind_open::Taken),
    ) {
        let grind_open::Document::Sheet(document) = document else {
            return;
        };
        if let Err(error) = self.app.open_document(*document) {
            return self.toast(&tr!("Could not recover: {error}", error = error));
        }
        let copier = grind_open::copy_sheet(self.app.clone());
        self.recovery.resume(taken, copier);
        *self.path.borrow_mut() = left.saves_to().map(Path::to_owned);
        *self.imported.borrow_mut() = Some(left.title());
        *self.import_report.borrow_mut() = None;
        self.freeze_offered.borrow_mut().clear();
        self.grid.set_sheet(self.app.first_shown_sheet());
        self.dirty.set(true);
        self.toast(left.said());
    }

    /// The banner that says "this is a text document", with the button that opens it in the
    /// word processor — `grind-text-gtk`'s own banner, the other way round.
    fn offer_handoff(self: &Rc<Self>, path: &Path) {
        *self.handoff.borrow_mut() = Some(path.to_owned());
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.banner
            .set_title(&tr!("{name} is a text document.", name = name));
        self.banner.set_button_label(Some(tr!("Open in Text")));
        self.banner.set_revealed(true);
    }

    fn hand_over(self: &Rc<Self>) {
        let Some(path) = self.handoff.borrow_mut().take() else {
            return;
        };
        self.banner.set_revealed(false);
        let ui = self.clone();
        let spawned = path.clone();
        sibling::open(TEXT_ID, &path, move || {
            if std::process::Command::new(TEXT_APP)
                .arg(&spawned)
                .spawn()
                .is_err()
            {
                // Saying plainly that the sibling is not installed — a button that silently
                // does nothing is the alternative.
                ui.toast(&tr!("{program} is not installed", program = TEXT_APP));
            }
        });
    }

    /// An imported workbook: named after it and unsaved. A loss is a toast that stays until it
    /// is dismissed, with the whole report a click away; a clean import says nothing. Not added
    /// to the recent files — reopening it would import it again rather than open what was saved.
    fn adopt_import(self: &Rc<Self>, imported: grind_open::Imported) {
        // The file alone, which is what the title shows and Save As offers.
        let name = Path::new(&imported.name).file_name().unwrap_or_default();
        *self.imported.borrow_mut() = Some(name.to_string_lossy().into_owned());
        *self.import_report.borrow_mut() = Some(imported.report);
        self.dirty.set(true);
        self.refresh();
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
    fn import_report(self: &Rc<Self>) {
        match &*self.import_report.borrow() {
            Some(report) => {
                report::dialog(tr!("Import Report"), report).present(Some(&self.window));
            }
            None => self.toast(tr!("This document was not imported")),
        }
    }

    // --- CSV, the one non-ODF format (`doc/not-doing.md` §2) ---

    /// *Import CSV…* — a delimited file read in **at the cursor**, one undo step. A picker and
    /// nothing else: the delimiter comes from the file's content and the destination from the
    /// selection, so there is no dialog to get wrong. The other knobs are `grind sheet
    /// import-csv`'s; `csv::Import::sniffed` is which a window sets.
    fn import_csv(self: &Rc<Self>) {
        self.pick_csv(String::new());
    }

    /// *Import CSV with Options…* — the options asked first, in words (`csv::Import::amended`:
    /// `delimiter=semicolon locale=de-DE text formulas trim no-dates`), then the same picker.
    fn import_csv_with(self: &Rc<Self>) {
        let entry = gtk::Entry::builder()
            .placeholder_text("delimiter=semicolon locale=de-DE text formulas trim no-dates")
            .activates_default(true)
            .build();
        let dialog = adw::AlertDialog::new(
            Some(tr!("Import CSV with Options")),
            Some(tr!("Leave empty to let the file decide the delimiter.")),
        );
        dialog.set_extra_child(Some(&entry));
        dialog.add_response("cancel", tr!("Cancel"));
        dialog.add_response("choose", tr!("Choose File…"));
        dialog.set_response_appearance("choose", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("choose"));
        dialog.set_close_response("cancel");
        dialog.choose(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |response| {
                    if response == "choose" {
                        ui.pick_csv(entry.text().to_string());
                    }
                }
            ),
        );
    }

    fn pick_csv(self: &Rc<Self>, words: String) {
        let dialog = gtk::FileDialog::builder()
            .title(tr!("Import CSV"))
            .filters(&csv_filters())
            .build();
        dialog.open(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |result| {
                    if let Some(path) = result.ok().and_then(|file| file.path()) {
                        ui.read_csv(&path, &words);
                    }
                }
            ),
        );
    }

    fn read_csv(self: &Rc<Self>, path: &Path, words: &str) {
        let text = match std::fs::read(path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| csv::decode(bytes).map_err(str::to_owned))
        {
            Ok(text) => text,
            // Both failures name the file, because the picker has closed by now and the
            // sentence is all that is left of it.
            Err(why) => return self.toast(&format!("{}: {why}", document_name(Some(path)))),
        };
        let sheet = self.grid.sheet();
        let at = self.grid.selection().active;
        let options = match csv::Import::sniffed(&text).amended(words) {
            Ok(options) => options,
            Err(why) => return self.toast(&why),
        };
        match self
            .app
            .import_csv(sheet, at, &text, &options, RecalcMode::Document)
        {
            Ok(outcome) => {
                if let Some(recalc) = outcome.recalc.filter(|recalc| recalc.spoiled > 0) {
                    self.grid.report(Notice::RecalcSkipped(recalc.spoiled));
                }
                let said = tr_n!(
                    "{count} cell imported at {place}",
                    "{count} cells imported at {place}",
                    outcome.cells,
                    place = a1::format(None, at)
                );
                self.toast(&outcome.noted(said, self.app.locale().as_ref()));
            }
            Err(error) => self.toast(&error.to_string()),
        }
    }

    /// *Export CSV…* — the selection, or everything the sheet uses when one cell is selected, as
    /// each cell **shows**. The name picks the dialect: `.tsv` writes tabs
    /// (`csv::Dialect::for_name`).
    fn export_csv(self: &Rc<Self>) {
        let suggested = match self.path.borrow().as_deref().and_then(Path::file_stem) {
            Some(stem) => format!("{}.csv", stem.to_string_lossy()),
            None => "Untitled.csv".to_owned(),
        };
        let dialog = gtk::FileDialog::builder()
            .title(tr!("Export CSV"))
            .filters(&save_filters(&[
                (tr!("Comma-separated values"), "*.csv"),
                (tr!("Tab-separated values"), "*.tsv"),
            ]))
            .initial_name(suggested)
            .build();
        dialog.save(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |result| {
                    if let Some(path) = result.ok().and_then(|file| file.path()) {
                        ui.write_csv(&path);
                    }
                }
            ),
        );
    }

    fn write_csv(self: &Rc<Self>, path: &Path) {
        let sheet = self.grid.sheet();
        let (mut start, mut end) = self.grid.selection().rect();
        // One cell is a cursor, not a range — the same reading `Format as Table` gives it.
        if start == end {
            let Ok((rows, cols)) = self.app.used_extent(sheet) else {
                return self.toast(tr!("No such sheet"));
            };
            if rows == 0 || cols == 0 {
                return self.toast(tr!("There is nothing in this sheet to export"));
            }
            (start, end) = (
                grind_sheet::Pos::new(0, 0),
                grind_sheet::Pos::new(rows - 1, cols - 1),
            );
        }
        let name = document_name(Some(path));
        let options = csv::Export {
            dialect: csv::Dialect::for_name(&name),
            ..csv::Export::default()
        };
        match self
            .app
            .export_csv(sheet, start, end, &options)
            .map_err(|error| error.to_string())
            .and_then(|text| {
                grind_core::atomic::write(path, text).map_err(|error| error.to_string())
            }) {
            Ok(()) => self.toast(&tr!(
                "{start}:{end} exported to {file}",
                start = a1::format(None, start),
                end = a1::format(None, end),
                file = name
            )),
            Err(why) => self.toast(&tr!("Could not export: {why}", why = why)),
        }
    }

    fn new_document(self: &Rc<Self>) {
        // There is no `App::reset`, and there does not need to be: an empty document written and
        // read back is one, through the same path a file takes.
        self.replace_with("untitled.fods", fresh_document());
    }

    /// *New from Starter*: `grind_open::STARTERS[at]`, unsaved, in place of this document.
    fn new_from_starter(self: &Rc<Self>, at: usize) {
        let Some(starter) = grind_open::STARTERS
            .get(at)
            .filter(|starter| starter.kind == KIND)
        else {
            return;
        };
        match starter.document(grind_sheet::locale::from_environment()) {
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
                    *ui.path.borrow_mut() = None;
                    *ui.import_report.borrow_mut() = None;
                    ui.freeze_offered.borrow_mut().clear();
                    ui.grid.set_sheet(0);
                }
            }
        ));
    }

    // --- the tape (`doc/calc.md`) ---

    /// *Scratch Calculator*: the tape over this window, reading numbers as this document spells
    /// them. The same tape every time, until the window closes.
    fn open_tape(self: &Rc<Self>) {
        let existing = self.tape.borrow().clone();
        let tape = existing.unwrap_or_else(|| {
            let weak = Rc::downgrade(self);
            let tape = tape::new(
                self.app.locale(),
                Rc::new(move |doc| {
                    if let Some(ui) = weak.upgrade() {
                        ui.adopt_tape(doc);
                    }
                }),
            );
            *self.tape.borrow_mut() = Some(tape.clone());
            tape
        });
        tape.present(&self.window);
    }

    /// The tape, when its dialog is showing — whose Undo and Redo the window's then are, so
    /// Ctrl+Z over the tape never reaches the sheet.
    fn open_tape_dialog(&self) -> Option<Rc<tape::TapeDialog>> {
        self.tape.borrow().clone().filter(|tape| tape.is_open())
    }

    /// A promoted tape in this window, as an import arrives: unsaved, with no path, and Save
    /// offering `tape.fods`.
    fn adopt_tape(self: &Rc<Self>, doc: grind_sheet::Document) {
        self.confirm_discard(glib::clone!(
            #[strong(rename_to = ui)]
            self,
            #[strong]
            doc,
            move || {
                if let Err(error) = ui.app.open_document(doc.clone()) {
                    return ui.toast(&error.to_string());
                }
                ui.recovery.let_go();
                *ui.path.borrow_mut() = None;
                *ui.imported.borrow_mut() = Some("tape.fods".to_owned());
                ui.freeze_offered.borrow_mut().clear();
                ui.grid.set_sheet(0);
                ui.refresh();
                ui.window.present();
            }
        ));
    }

    /// *Extract a Number into a Named Cell…*: a number in the active cell's formula moves into
    /// an empty cell, which is named, and the formula reads the name (`App::extract_constant`).
    fn extract_constant(self: &Rc<Self>) {
        let sheet = self.grid.sheet();
        let at = self.grid.selection().active;
        let here = a1::format(None, at);
        let Some(formula) = self.app.formula(sheet, at).ok().flatten() else {
            return self.toast(&tr!(
                "{here} holds no formula to take a number out of",
                here = here
            ));
        };
        let shown = grind_sheet::formula::display::to_display(&formula).unwrap_or(formula);
        let number = gtk::Entry::builder()
            .placeholder_text(tr!("The number, as the formula writes it: 0.19"))
            .activates_default(true)
            .build();
        let name = gtk::Entry::builder()
            .placeholder_text(tr!("Its name: vat"))
            .activates_default(true)
            .build();
        let target = gtk::Entry::builder()
            .text(a1::format(None, grind_sheet::Pos::new(at.row, at.col + 1)))
            .activates_default(true)
            .build();
        let nth = gtk::Entry::builder()
            .placeholder_text(tr!("Which one, if it is there twice: 2"))
            .activates_default(true)
            .build();
        let fields = gtk::Box::new(gtk::Orientation::Vertical, 6);
        for (label, entry) in [
            (tr!("Number"), &number),
            (tr!("Name"), &name),
            (tr!("Into the empty cell"), &target),
            (tr!("Occurrence"), &nth),
        ] {
            let caption = gtk::Label::builder().label(label).xalign(0.0).build();
            caption.add_css_class("caption-heading");
            fields.append(&caption);
            fields.append(entry);
        }
        let dialog = adw::AlertDialog::new(
            Some(tr!("Extract a Number into a Named Cell")),
            Some(&format!("{here}: {shown}")),
        );
        dialog.set_extra_child(Some(&fields));
        dialog.add_response("cancel", tr!("Cancel"));
        dialog.add_response("extract", tr!("Extract"));
        dialog.set_response_appearance("extract", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("extract"));
        dialog.set_close_response("cancel");
        dialog.choose(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |response| {
                    if response != "extract" {
                        return;
                    }
                    let into = a1::parse(target.text().trim())
                        .and_then(|reference| a1::resolve_in(&ui.app, sheet, &reference));
                    let into = match into {
                        Ok((into_sheet, into, _)) if into_sheet == sheet => into,
                        Ok(_) => return ui.toast(tr!("The cell has to be on the same sheet")),
                        Err(error) => return ui.toast(&error.to_string()),
                    };
                    let which = nth.text().trim().parse().ok();
                    match ui.app.extract_constant(
                        sheet,
                        at,
                        number.text().trim(),
                        which,
                        into,
                        name.text().trim(),
                    ) {
                        Ok(()) => ui.toast(&tr!(
                            "{cell} now reads {name}",
                            cell = here,
                            name = name.text().trim()
                        )),
                        Err(error) => ui.toast(&error.to_string()),
                    }
                }
            ),
        );
    }

    // --- names ---

    /// The names dialog: every defined name, editable in place, and a row to add one. Each row is
    /// an `adw::EntryRow` over the definition, so editing is the same gesture as reading; the core
    /// does every refusal, and its message is the toast.
    fn manage_names(self: &Rc<Self>) {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        list.add_css_class("boxed-list");
        let empty = gtk::Label::builder()
            .label(tr!(
                "No names yet. Name a range to use it in a formula: SUM(expenses)."
            ))
            .wrap(true)
            .xalign(0.0)
            .build();
        empty.add_css_class("dim-label");

        let toasts = adw::ToastOverlay::new();
        // The window's own toast overlay is *under* the dialog, so a refusal shown there
        // would be invisible exactly when it matters.
        let say: Rc<dyn Fn(&str)> = {
            let toasts = toasts.clone();
            Rc::new(move |text: &str| toasts.add_toast(adw::Toast::new(text)))
        };

        // Adding: a name and a definition, prefilled with the selection, because naming what
        // is selected is why the dialog was opened nine times in ten.
        let (start, end) = self.grid.selection().rect();
        let selected = if start == end {
            a1::format(None, start)
        } else {
            format!("{}:{}", a1::format(None, start), a1::format(None, end))
        };
        let new_name = adw::EntryRow::builder().title(tr!("Name")).build();
        let new_definition = adw::EntryRow::builder()
            .title(tr!("Definition"))
            .text(&selected)
            .build();
        let add_list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        add_list.add_css_class("boxed-list");
        add_list.append(&new_name);
        add_list.append(&new_definition);
        let add = gtk::Button::with_label(tr!("Add"));
        add.add_css_class("suggested-action");
        add.set_halign(gtk::Align::End);

        // Whether the list has anything in it is the only thing two places both need to
        // know, and a row deletes itself, so this is all the shared state there is.
        let sync_empty: Rc<dyn Fn()> = {
            let (list, empty, app) = (list.clone(), empty.clone(), self.app.clone());
            Rc::new(move || {
                let any = !app.names().is_empty();
                list.set_visible(any);
                empty.set_visible(!any);
            })
        };
        for (name, expression) in self.app.names() {
            list.append(&name_row(&self.app, &name, &expression, &say, &sync_empty));
        }
        sync_empty();

        add.connect_clicked(glib::clone!(
            #[strong(rename_to = app)]
            self.app,
            #[weak]
            list,
            #[strong]
            new_name,
            #[strong]
            new_definition,
            #[strong]
            say,
            #[strong]
            sync_empty,
            move |_| {
                let name = new_name.text();
                match define(&app, &name, &new_definition.text()) {
                    Ok(expression) => {
                        // Redefining an existing name edits its row rather than adding a
                        // second one with the same title.
                        match row_named(&list, &name) {
                            Some(row) => row.set_text(&definition_text(&expression)),
                            None => {
                                list.append(&name_row(&app, &name, &expression, &say, &sync_empty));
                            }
                        }
                        new_name.set_text("");
                        sync_empty();
                    }
                    Err(error) => say(&error),
                }
            }
        ));

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        for widget in [
            empty.upcast_ref::<gtk::Widget>(),
            list.upcast_ref(),
            add_list.upcast_ref(),
            add.upcast_ref(),
        ] {
            content.append(widget);
        }
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&content)
            .build();
        toasts.set_child(Some(&scroller));

        let view = adw::ToolbarView::builder().content(&toasts).build();
        view.add_top_bar(&adw::HeaderBar::new());
        let dialog = adw::Dialog::builder()
            .title(tr!("Names"))
            .content_width(480)
            .content_height(420)
            .child(&view)
            .build();
        dialog.present(Some(&self.window));
    }

    // --- calculations ---

    /// The calculations dialog: every formula in the document, searchable, each row a jump to its
    /// cell — the one question a grid cannot answer, what in here is computed and from what. Plain
    /// arithmetic is listed beside function calls, and the search matches a function name as
    /// readily as an address, so it also answers "where is TODAY used". Rebuilt per keystroke:
    /// `App::calculations` walks formulas already in memory.
    fn explore_calculations(self: &Rc<Self>) {
        let search = gtk::SearchEntry::builder()
            .placeholder_text(tr!("Search formulas, addresses, functions"))
            .build();
        let summary = gtk::Label::builder().wrap(true).xalign(0.0).build();
        summary.add_css_class("dim-label");
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        list.add_css_class("boxed-list");

        let dialog = adw::Dialog::builder()
            .title(tr!("Calculations"))
            .content_width(560)
            .content_height(520)
            .build();

        let refresh: Rc<dyn Fn()> = {
            let (list, summary, search) = (list.clone(), summary.clone(), search.clone());
            let (app, grid, dialog) = (self.app.clone(), self.grid.clone(), dialog.clone());
            Rc::new(move || {
                while let Some(row) = list.first_child() {
                    list.remove(&row);
                }
                let needle = search.text();
                let found: Vec<_> = app
                    .calculations()
                    .into_iter()
                    .filter(|calc| calc.matches(&needle))
                    .collect();
                for calc in &found {
                    let row = adw::ActionRow::builder()
                        .title(glib::markup_escape_text(&headline(calc)))
                        .subtitle(glib::markup_escape_text(&format!(
                            "{} = {}",
                            calc.address(),
                            calc.value
                        )))
                        .activatable(true)
                        .build();
                    row.connect_activated(glib::clone!(
                        #[weak]
                        grid,
                        #[weak]
                        dialog,
                        #[strong(rename_to = sheet)]
                        calc.sheet,
                        #[strong(rename_to = pos)]
                        calc.pos,
                        move |_| {
                            grid.set_sheet(sheet);
                            grid.set_selection(keymap::Selection::at(pos));
                            dialog.close();
                        }
                    ));
                    list.append(&row);
                }
                summary.set_label(&tally(&found));
            })
        };
        refresh();
        search.connect_search_changed(glib::clone!(
            #[strong]
            refresh,
            move |_| refresh()
        ));

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        for widget in [
            search.upcast_ref::<gtk::Widget>(),
            summary.upcast_ref(),
            list.upcast_ref(),
        ] {
            content.append(widget);
        }
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&content)
            .build();
        let view = adw::ToolbarView::builder().content(&scroller).build();
        view.add_top_bar(&adw::HeaderBar::new());
        dialog.set_child(Some(&view));
        dialog.present(Some(&self.window));
    }

    /// *Replace Formulas with Values* over the selection.
    fn formulas_to_values(self: &Rc<Self>) {
        let used = self.app.used_extent(self.grid.sheet()).unwrap_or((0, 0));
        let (start, end) = grind_sheet::nav::target(self.grid.selection(), used);
        match grind_sheet::verbs::formulas_to_values(&self.app, self.grid.sheet(), start, end) {
            Ok(0) => self.toast(tr!("There was no formula in the selection.")),
            Ok(n) => self.toast(&tr_n!(
                "{count} formula is now a plain value.",
                "{count} formulas are now plain values.",
                n
            )),
            Err(error) => self.toast(&error.to_string()),
        }
    }

    /// The status bar's summary, pressed: its number on the clipboard.
    fn copy_total(self: &Rc<Self>) {
        let (start, end) = self.grid.selection().rect();
        match grind_sheet::inspect::copied(&self.app, self.grid.sheet(), start, end) {
            Some(number) => {
                self.window.clipboard().set_text(&number);
                self.toast(&tr!("Copied {number}", number = number));
            }
            None => self.toast(tr!("Nothing in the selection to add up")),
        }
    }

    /// The summary's menu: each selected column's total in the row under the selection.
    fn insert_total(self: &Rc<Self>, total: grind_sheet::inspect::Total) {
        let (start, end) = self.grid.selection().rect();
        match grind_sheet::inspect::insert_below(&self.app, self.grid.sheet(), start, end, total) {
            Ok(Some(at)) => self.grid.set_selection(keymap::Selection::at(at)),
            Ok(None) => self.toast(tr!("Nothing in the selection to add up")),
            Err(error) => self.toast(&error.to_string()),
        }
    }

    /// *Normalize Number Locale*: every number spelled the document's way, as one undo step.
    fn normalize_locale(self: &Rc<Self>) {
        match self
            .app
            .normalize_locale(None, grind_sheet::RecalcMode::Document)
        {
            // A change says itself, with Undo, when the window refreshes.
            Ok(done) if done.changed => {}
            Ok(done) => self.toast(&done.sentence(self.app.locale().as_ref())),
            Err(error) => self.toast(&error.to_string()),
        }
    }

    /// The function list: every function with its plain-English name and what it does — `grind
    /// sheet functions --long`'s columns from the same catalog — searchable; picking one starts
    /// an edit in the active cell seeded `=NAME(`.
    fn explore_functions(self: &Rc<Self>) {
        let search = gtk::SearchEntry::builder()
            .placeholder_text(tr!("Search functions by name or plain-English name"))
            .build();
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        list.add_css_class("boxed-list");
        let dialog = adw::Dialog::builder()
            .title(tr!("Functions"))
            .content_width(560)
            .content_height(520)
            .build();

        let refresh: Rc<dyn Fn()> = {
            let (list, search) = (list.clone(), search.clone());
            let (grid, dialog) = (self.grid.clone(), dialog.clone());
            Rc::new(move || {
                while let Some(row) = list.first_child() {
                    list.remove(&row);
                }
                let wanted = search.text().to_uppercase();
                let mut shown: Vec<_> = grind_sheet::formula::funcs::catalog()
                    .iter()
                    .filter_map(|info| {
                        let friendly = grind_sheet::formula::friendly::signature(info.name)
                            .map_or_else(|| info.name.to_owned(), |(head, _)| head);
                        (info.name.to_uppercase().contains(&wanted)
                            || friendly.to_uppercase().contains(&wanted))
                        .then_some((info, friendly))
                    })
                    .collect();
                shown.sort_by_key(|(info, _)| info.name);
                for (info, friendly) in shown {
                    let row = adw::ActionRow::builder()
                        .title(glib::markup_escape_text(&format!(
                            "{} \u{2014} {friendly}",
                            info.name
                        )))
                        .subtitle(glib::markup_escape_text(&format!(
                            "{} ({})",
                            info.brief,
                            grind_sheet::formula::funcs::category(info)
                        )))
                        .activatable(true)
                        .build();
                    row.connect_activated(glib::clone!(
                        #[weak]
                        grid,
                        #[weak]
                        dialog,
                        #[to_owned(rename_to = name)]
                        info.name,
                        move |_| {
                            dialog.close();
                            grid.begin_with(&format!("={name}("));
                        }
                    ));
                    list.append(&row);
                }
            })
        };
        refresh();
        search.connect_search_changed(glib::clone!(
            #[strong]
            refresh,
            move |_| refresh()
        ));

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        content.append(&search);
        content.append(&list);
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&content)
            .build();
        let view = adw::ToolbarView::builder().content(&scroller).build();
        view.add_top_bar(&adw::HeaderBar::new());
        dialog.set_child(Some(&view));
        dialog.present(Some(&self.window));
    }

    // --- charts ---

    /// The chart dialog (`chart_dialog.rs`): `None` inserts a chart of the selection,
    /// `Some(index)` edits that one.
    fn chart_dialog(self: &Rc<Self>, editing: Option<usize>) {
        chart_dialog::present(&self.window, &self.app, &self.grid, editing);
    }

    /// *Edit a Chart…* — the keyboard's way to a chart, which until this verb had none: a
    /// chart is otherwise reached by double-clicking it. One chart on the sheet is edited
    /// straight away; several are offered by name first.
    fn choose_chart(self: &Rc<Self>) {
        let sheet = self.grid.sheet();
        let charts = self.app.charts(sheet).unwrap_or_default();
        match charts.len() {
            0 => self.toast(tr!("There is no chart on this sheet")),
            1 => self.chart_dialog(Some(0)),
            _ => {
                let list = gtk::ListBox::builder()
                    .selection_mode(gtk::SelectionMode::None)
                    .build();
                list.add_css_class("boxed-list");
                let dialog = adw::AlertDialog::new(Some(tr!("Edit a Chart")), None);
                for (index, chart) in charts.iter().enumerate() {
                    let row = adw::ActionRow::builder()
                        .title(glib::markup_escape_text(&chart_name(chart)))
                        .subtitle(glib::markup_escape_text(
                            &chart.categories.clone().unwrap_or_default(),
                        ))
                        .activatable(true)
                        .build();
                    row.connect_activated(glib::clone!(
                        #[strong(rename_to = ui)]
                        self,
                        #[weak]
                        dialog,
                        move |_| {
                            dialog.close();
                            ui.chart_dialog(Some(index));
                        }
                    ));
                    list.append(&row);
                }
                dialog.set_extra_child(Some(&list));
                dialog.add_response("cancel", tr!("Cancel"));
                dialog.set_close_response("cancel");
                dialog.present(Some(&self.window));
            }
        }
    }

    /// Deleting a chart is immediate, with an Undo toast — the inverse carries the whole
    /// chart, exactly as deleting a sheet does.
    /// *Export Chart…* — the chart as a picture, SVG or PNG by the name's ending
    /// (`grind_print::export_chart`).
    fn export_chart(self: &Rc<Self>, index: usize) {
        let sheet = self.grid.sheet();
        let dialog = gtk::FileDialog::builder()
            .title(tr!("Export Chart"))
            .filters(&save_filters(&[
                (tr!("PNG picture"), "*.png"),
                (tr!("SVG drawing"), "*.svg"),
            ]))
            .initial_name(grind_print::chart_name(&self.app, sheet, index))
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
                    let name = document_name(Some(&path));
                    let fonts = grind_print::Fonts::bundled();
                    let written = grind_print::export_chart(&ui.app, sheet, index, &name, fonts)
                        .and_then(|bytes| {
                            grind_core::atomic::write(&path, bytes).map_err(|e| e.to_string())
                        });
                    ui.toast(&match written {
                        Ok(()) => tr!("Chart exported to {name}", name = name),
                        Err(why) => tr!("Could not export: {why}", why = why),
                    });
                }
            ),
        );
    }

    fn delete_chart(self: &Rc<Self>, index: usize) {
        match self.app.remove_chart(self.grid.sheet(), index) {
            Ok(()) => self.undoable_toast(tr!("Deleted chart")),
            Err(error) => self.toast(&error.to_string()),
        }
    }

    // --- sheets ---

    fn add_sheet(self: &Rc<Self>) {
        let name = self.app.fresh_sheet_name();
        match self.app.add_sheet(&name) {
            Ok(index) => self.grid.set_sheet(index),
            Err(error) => self.toast(&error.to_string()),
        }
    }

    fn rename_sheet(self: &Rc<Self>) {
        let sheet = self.grid.sheet();
        let Ok(current) = self.app.sheet_name(sheet) else {
            return;
        };
        let entry = gtk::Entry::builder()
            .text(&current)
            .activates_default(true)
            .build();
        let dialog = adw::AlertDialog::new(Some(tr!("Rename Sheet")), None);
        dialog.set_extra_child(Some(&entry));
        dialog.add_response("cancel", tr!("Cancel"));
        dialog.add_response("rename", tr!("Rename"));
        dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("rename"));
        dialog.set_close_response("cancel");
        dialog.choose(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |response| {
                    if response != "rename" {
                        return;
                    }
                    // A rename carries every formula, named expression and chart range with it, in
                    // one undo step; the toast says how many, since an edit nobody saw happen is
                    // one they cannot trust.
                    match ui.app.rename_sheet(sheet, entry.text().trim()) {
                        Ok(0) => {}
                        Ok(rewritten) => {
                            ui.toast(&tr_n!(
                                "{count} reference rewritten",
                                "{count} references rewritten",
                                rewritten
                            ));
                        }
                        Err(error) => ui.toast(&error.to_string()),
                    }
                }
            ),
        );
    }

    /// The comment on the active cell, or a new one, in a one-line dialog; emptied, it goes.
    fn comment_dialog(self: &Rc<Self>) {
        let (sheet, at) = (self.grid.sheet(), self.grid.selection().active);
        let was = grind_sheet::verbs::comment_at(&self.app, sheet, at);
        self.ask_line(
            &tr!(
                "Comment on {cell}",
                cell = grind_sheet::a1::format(None, at)
            ),
            None,
            &was.map_or_default(|comment| comment.text),
            move |app, text| grind_sheet::verbs::comment_on(app, sheet, at, text),
        );
    }

    /// Where the active cell's text links to, in a one-line dialog; emptied, it is plain text.
    fn link_dialog(self: &Rc<Self>) {
        let (sheet, at) = (self.grid.sheet(), self.grid.selection().active);
        self.ask_line(
            &tr!("Link {cell}", cell = grind_sheet::a1::format(None, at)),
            Some(tr!(
                "A web or mail address, or #Sheet1.A1 for a cell of this spreadsheet"
            )),
            &grind_sheet::verbs::link_at(&self.app, sheet, at).unwrap_or_default(),
            move |app, text| grind_sheet::verbs::link_on(app, sheet, at, text),
        );
    }

    /// What may be typed into the selected cells, in a one-line dialog; emptied, anything.
    fn accept_dialog(self: &Rc<Self>) {
        let (sheet, selection) = (self.grid.sheet(), self.grid.selection());
        self.ask_line(
            tr!("Accepted Entries"),
            Some(grind_core::said(grind_sheet::validation::LINE_HELP)),
            &grind_sheet::validation::accepted_line(&self.app, sheet, selection),
            move |app, text| grind_sheet::validation::accept(app, sheet, selection, text),
        );
    }

    /// One line asked for, given to `set`, and what that says.
    fn ask_line(
        self: &Rc<Self>,
        title: &str,
        detail: Option<&str>,
        was: &str,
        set: impl Fn(&App, &str) -> grind_sheet::Result<&'static str> + 'static,
    ) {
        let entry = gtk::Entry::builder()
            .text(was)
            .activates_default(true)
            .build();
        let dialog = adw::AlertDialog::new(Some(title), detail);
        dialog.set_extra_child(Some(&entry));
        dialog.add_response("cancel", tr!("Cancel"));
        dialog.add_response("set", tr!("Set"));
        dialog.set_response_appearance("set", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("set"));
        dialog.set_close_response("cancel");
        dialog.choose(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |response| {
                    if response == "set" {
                        match set(&ui.app, &entry.text()) {
                            Ok(said) => ui.toast(said),
                            Err(error) => ui.toast(&error.to_string()),
                        }
                    }
                }
            ),
        );
    }

    /// Follow the link of the cell at `at` (`place::follow`): to its cells, or with the desktop.
    /// Whether it has one.
    fn follow_link(self: &Rc<Self>, at: grind_sheet::Pos) -> bool {
        use grind_sheet::place::Goes;
        match grind_sheet::place::follow(&self.app, self.grid.sheet(), at) {
            None => return false,
            Some(Err(why)) => self.toast(&why),
            Some(Ok(Goes::Here(sheet, selection))) => {
                self.grid.set_sheet(sheet);
                self.grid.set_selection(selection);
            }
            Some(Ok(Goes::Out(address))) => gtk::UriLauncher::new(&address).launch(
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
            ),
        }
        true
    }

    /// Format the selection as a table: autofilter, banded rows, an optional totals row and a
    /// name, in [`grind_sheet::App::format_table`]'s one undo step. There is no table object to
    /// reopen (`sheet/src/table_format.rs`), so this is only ever the apply step; run again over a
    /// styled range, it restyles.
    fn format_table_dialog(self: &Rc<Self>) {
        let (start, mut end) = self.grid.selection().rect();
        let sheet = self.grid.sheet();
        // A single cell is a click, not a range: format the used table around it, the same
        // rule `Grid::toggle_filter` uses.
        if start == end
            && let Ok((rows, cols)) = self.app.used_extent(sheet)
        {
            end = grind_sheet::Pos::new(rows.saturating_sub(1), cols.saturating_sub(1));
        }
        if end.row <= start.row {
            return self.toast(tr!("Select the rows to format, including their headings"));
        }

        // A boxed list of Adwaita rows, the shape every other dialog in this window has — a
        // switch, a choice and an entry, each a row a reader can take in at a glance.
        let header = adw::SwitchRow::builder()
            .title(tr!("Header row"))
            .subtitle(tr!("The first row names the columns"))
            .active(true)
            .build();
        // The totals row's aggregate, "None" first — one dropdown, since "no totals row" is one
        // more entry. The labels are `TotalsFunction::label`.
        let mut totals_labels = vec![tr!("None").to_owned()];
        totals_labels.extend(
            grind_sheet::TotalsFunction::ALL
                .iter()
                .map(|f| grind_core::said(f.label()).to_owned()),
        );
        let totals = adw::ComboRow::builder()
            .title(tr!("Totals row"))
            .model(&gtk::StringList::new(
                &totals_labels.iter().map(String::as_str).collect::<Vec<_>>(),
            ))
            .build();
        let name = adw::EntryRow::builder()
            .title(tr!("Name (optional)"))
            .activates_default(true)
            .build();
        let body = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        body.add_css_class("boxed-list");
        body.append(&header);
        body.append(&totals);
        body.append(&name);

        let dialog = adw::AlertDialog::new(Some(tr!("Format as Table")), None);
        dialog.set_extra_child(Some(&body));
        dialog.add_response("cancel", tr!("Cancel"));
        dialog.add_response("format", tr!("Format"));
        dialog.set_response_appearance("format", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("format"));
        dialog.set_close_response("cancel");
        dialog.choose(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |response| {
                    if response != "format" {
                        return;
                    }
                    let typed = name.text();
                    // Row 0 is "None"; every row after it is `TotalsFunction::ALL` in order.
                    let chosen = totals.selected() as usize;
                    let options = grind_sheet::TableOptions {
                        header: header.is_active(),
                        totals: chosen
                            .checked_sub(1)
                            .and_then(|i| grind_sheet::TotalsFunction::ALL.get(i).copied()),
                        name: (!typed.trim().is_empty()).then(|| typed.trim().to_owned()),
                    };
                    match ui.app.format_table(sheet, start, end, options) {
                        Ok(settled) => {
                            ui.toast(&tr!("Formatted as table “{settled}”", settled = settled));
                        }
                        Err(error) => ui.toast(&error.to_string()),
                    }
                }
            ),
        );
    }

    /// Deleting is immediate, with an Undo toast — the inverse carries the whole sheet, so
    /// taking it back really does bring the cells with it.
    fn delete_sheet(self: &Rc<Self>) {
        let sheet = self.grid.sheet();
        let name = self.app.sheet_name(sheet).unwrap_or_default();
        match self.app.remove_sheet(sheet) {
            Ok(()) => {
                self.grid.set_sheet(sheet.saturating_sub(1));
                self.undoable_toast(&tr!("Deleted “{name}”", name = name));
            }
            Err(error) => self.toast(&error.to_string()),
        }
    }

    /// Take this sheet's tab away, and show the nearest one still shown.
    fn hide_sheet(self: &Rc<Self>) {
        let sheet = self.grid.sheet();
        let name = self.app.sheet_name(sheet).unwrap_or_default();
        match self.app.set_sheet_hidden(sheet, true) {
            Ok(()) => {
                let shown = |i: &usize| !self.app.sheet_hidden(*i).unwrap_or(true);
                let next = (sheet + 1..self.app.sheet_count())
                    .find(shown)
                    .or_else(|| (0..sheet).rev().find(shown))
                    .unwrap_or(0);
                self.grid.set_sheet(next);
                self.undoable_toast(&tr!("Hid “{name}”", name = name));
            }
            Err(error) => self.toast(&error.to_string()),
        }
    }

    /// Ask which hidden sheet to show, show it and go to it.
    fn show_sheet(self: &Rc<Self>) {
        let hidden: Vec<usize> = (0..self.app.sheet_count())
            .filter(|&i| self.app.sheet_hidden(i).unwrap_or(false))
            .collect();
        if hidden.is_empty() {
            self.toast(tr!("No sheet is hidden"));
            return;
        }
        let names: Vec<String> = hidden
            .iter()
            .map(|&i| self.app.sheet_name(i).unwrap_or_default())
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let choice = gtk::DropDown::builder()
            .model(&gtk::StringList::new(&names))
            .build();
        let dialog = adw::AlertDialog::new(Some(tr!("Show Sheet")), None);
        dialog.set_extra_child(Some(&choice));
        dialog.add_response("cancel", tr!("Cancel"));
        dialog.add_response("show", tr!("Show"));
        dialog.set_response_appearance("show", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("show"));
        dialog.set_close_response("cancel");
        dialog.choose(
            Some(&self.window),
            gio::Cancellable::NONE,
            glib::clone!(
                #[strong(rename_to = ui)]
                self,
                move |response| {
                    if response != "show" {
                        return;
                    }
                    let Some(&sheet) = hidden.get(choice.selected() as usize) else {
                        return;
                    };
                    match ui.app.set_sheet_hidden(sheet, false) {
                        Ok(()) => ui.grid.set_sheet(sheet),
                        Err(error) => ui.toast(&error.to_string()),
                    }
                }
            ),
        );
    }

    /// Change what the sheet prints by the selection, and say what `verb` says of it.
    fn say_printed(&self, verb: fn(&App, usize, keymap::Selection) -> grind_sheet::Result<String>) {
        let said = verb(&self.app, self.grid.sheet(), self.grid.selection());
        self.toast(&said.unwrap_or_else(|error| error.to_string()));
    }

    /// Freeze the rows above the active cell and the columns left of it, or unfreeze a sheet that
    /// has a freeze — one command, as in LibreOffice.
    fn toggle_freeze(self: &Rc<Self>) {
        let at = self.grid.selection().active;
        if let Err(why) = grind_sheet::verbs::toggle_freeze(&self.app, self.grid.sheet(), at) {
            self.toast(&why);
        }
    }

    // --- closing ---

    /// Ask before throwing work away. `then` runs when there is nothing to lose, or once
    /// the user has said so.
    fn confirm_discard(self: &Rc<Self>, then: impl Fn() + 'static) {
        if self.settle() && !self.dirty.get() {
            then();
            return;
        }
        let ui = self.clone();
        unsaved::discard(&self.window, move || {
            ui.give_up();
            then();
        });
    }

    /// The work goes: with it the cell being typed and a save that was waiting.
    fn give_up(&self) {
        self.grid.cancel_edit();
        self.write_after.take();
    }

    fn confirm_close(self: &Rc<Self>) -> glib::Propagation {
        // A save still waiting for a recalculation has not happened: ask again, to offer Discard.
        let saved = self.closing.get() && self.write_after.borrow().is_none();
        if saved || (self.settle() && !self.dirty.get()) {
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
                    ui.give_up();
                    ui.dirty.set(false);
                    ui.window.close();
                }
            ),
        );
        glib::Propagation::Stop
    }

    /// The shortcuts dialog, built from the table the window wires up — titles included — so it
    /// cannot list a binding the keyboard lacks, plus the grid's own keys (`keymap.rs`), which
    /// have no `GAction`.
    /// The user guide is a text document, so the word processor shows it, read-only.
    fn user_guide(self: &Rc<Self>) {
        let ui = self.clone();
        let parameters = (
            "user-guide",
            Vec::<glib::Variant>::new(),
            HashMap::<String, glib::Variant>::new(),
        );
        let parameters = parameters.to_variant();
        sibling::call(TEXT_ID, "ActivateAction", parameters, move || {
            if std::process::Command::new(TEXT_APP)
                .arg("--user-guide")
                .spawn()
                .is_err()
            {
                ui.toast(&tr!("{program} is not installed", program = TEXT_APP));
            }
        });
    }

    fn shortcuts(&self) {
        let window = gtk::ShortcutsWindow::builder()
            .transient_for(&self.window)
            .modal(true)
            .build();

        let group = gtk::ShortcutsGroup::builder().title(tr!("General")).build();
        // Everything with a key and a name, in the table's own order. A verb reached only
        // from a menu has no row here, which is what `accels.is_empty()` says.
        for row in palette_rows() {
            if row.accels.is_empty() || row.title.is_empty() {
                continue;
            }
            group.add_shortcut(
                &gtk::ShortcutsShortcut::builder()
                    .title(row.title)
                    .accelerator(row.accels.join(" "))
                    .build(),
            );
        }
        let navigation = gtk::ShortcutsGroup::builder()
            .title(tr!("Navigation & Editing"))
            .build();
        for (accelerator, title) in [
            ("Left Right Up Down", tr!("Move selection")),
            (
                "<Control>Left <Control>Right <Control>Up <Control>Down",
                tr!("Jump to data edge"),
            ),
            (
                "<Shift>Left <Shift>Right <Shift>Up <Shift>Down",
                tr!("Extend selection"),
            ),
            ("<Control>a", tr!("Select all")),
            ("Tab ISO_Left_Tab", tr!("Move within a row")),
            ("Return <Shift>Return", tr!("Move within a column")),
            ("Delete BackSpace", tr!("Clear selection")),
            ("F2", tr!("Edit cell")),
            ("F4", tr!("Cycle $ in a reference")),
            ("Escape", tr!("Cancel edit")),
            ("<Control>c <Control>x <Control>v", tr!("Copy, cut, paste")),
            ("<Control><Shift>c", tr!("Copy value")),
            ("<Control>d", tr!("Fill down")),
            ("<Control>r", tr!("Fill right")),
        ] {
            navigation.add_shortcut(
                &gtk::ShortcutsShortcut::builder()
                    .title(title)
                    .accelerator(accelerator)
                    .build(),
            );
        }

        let section = gtk::ShortcutsSection::builder()
            .section_name("main")
            .build();
        section.add_group(&group);
        section.add_group(&navigation);
        window.add_section(&section);
        window.present();
    }

    fn about(&self) {
        let about = adw::AboutDialog::builder()
            .application_name("Sheet")
            .application_icon(APP_ID)
            .developer_name("Florian Wilhelm")
            .version(env!("CARGO_PKG_VERSION"))
            .website("https://github.com/fwilhe2/grind")
            .license_type(gtk::License::Agpl30)
            .comments(tr!("A simple spreadsheet."))
            .debug_info(grind_sheet::build_info::describe(
                "grind-sheet-gtk",
                env!("CARGO_PKG_VERSION"),
            ))
            .build();
        licences::add_to(&about);
        about.present(Some(&self.window));
    }
}

type Handler = fn(&Rc<Ui>);

/// One verb this window has: a `win.` action, its name, and what runs it. **The one table**, with
/// four readers: `wire` builds the actions and accelerators, the menus name them, the shortcuts
/// window lists them and the palette searches them. A verb that is here is in the palette, which
/// makes "a feature does not get a button" structural.
struct Verb {
    /// The action's name, without the `win.` prefix.
    name: &'static str,
    accels: &'static [&'static str],
    /// How the palette and the shortcuts window name it. `""` for the handful that exist only
    /// so a widget can reach them and that nobody would ever go looking for by name.
    title: &'static str,
    group: &'static str,
    run: Handler,
}

/// The **readings** — ways of looking at the document (`doc/view-modes.md`, `doc/dsl.md` §6).
/// Stateful, so `wire` builds them by hand; named here so the View menu, the palette and the
/// shortcuts window read the list the wiring does. None writes a byte.
const READINGS: [(&str, &str, &str); 8] = [
    (
        "friendly-formulas",
        tr_later!("Read Formulas as Sentences"),
        "", // No accelerator: it is a preference, not a gesture.
    ),
    (
        "show-names",
        tr_later!("Show Where Names Live"),
        "<Control><Shift>n",
    ),
    (
        "show-roles",
        tr_later!("Show What Each Cell Is"),
        "<Control><Shift>r",
    ),
    // Beside F8, Check the Document: the same findings, on the cells rather than in a list.
    (
        "show-findings",
        tr_later!("Mark Cells with Findings"),
        "<Shift>F8",
    ),
    (
        "show-formulas",
        tr_later!("Show Formulas Instead of Results"),
        "",
    ),
    (
        "show-source",
        tr_later!("Show the Source"),
        "<Control><Shift>u",
    ),
    // Shift+F7 is *Automatic Spell Checking* in LibreOffice, so the key a person already has
    // in their fingers turns it off here too.
    ("spell-check", tr_later!("Check Spelling"), "<Shift>F7"),
    ("fit-on-open", tr_later!("Fit on Open"), ""),
];

/// The actions a menu reaches **with a target** — the spelling picker's radio items,
/// one per `grind_spell::Setting`, and New from Starter's, one per starter — and so the ones the
/// palette, which activates an action with none, cannot offer. Check Spelling is the first's
/// palette half.
const TARGETED: [&str; 2] = ["spell-language", "new-from-starter"];

/// Bind a reading's accelerator as [`READINGS`] spells it, so the palette, the shortcuts window
/// and the keyboard agree about what Ctrl+Shift+N does.
fn accelerate(application: &adw::Application, name: &str) {
    for (verb, _, accel) in READINGS {
        if verb == name && !accel.is_empty() {
            application.set_accels_for_action(&format!("win.{name}"), &[accel]);
        }
    }
}

/// Every verb as the palette takes them — the plain ones and the readings. `OnceLock` because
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
            .chain(READINGS.iter().map(|(name, title, accel)| palette::Row {
                name,
                title: grind_core::said(title),
                group: tr!("View"),
                // A slice of one, or none — the same shape `Verb::accels` has, built from the
                // single accelerator a reading carries.
                accels: if accel.is_empty() {
                    &[]
                } else {
                    std::slice::from_ref(accel)
                },
            }))
            .collect()
    })
}

/// One name as a row: its definition editable in place, and buttons that rename, inline or remove
/// it. `set_name` over the same name replaces it, so an edit is a definition. **Rename** and
/// **Inline** carry every use of the name (`App::rename_name`, `App::inline_name`), each one undo
/// step saying how many uses it rewrote. The row's name is a cell, since a rename changes it under
/// the closures.
fn name_row(
    app: &Arc<App>,
    name: &str,
    expression: &str,
    say: &Rc<dyn Fn(&str)>,
    sync_empty: &Rc<dyn Fn()>,
) -> adw::EntryRow {
    let current = Rc::new(std::cell::RefCell::new(name.to_owned()));
    let row = adw::EntryRow::builder()
        .title(name)
        .text(definition_text(expression))
        .show_apply_button(true)
        .build();
    row.connect_apply(glib::clone!(
        #[strong]
        app,
        #[strong]
        say,
        #[strong]
        current,
        move |row| {
            if let Err(error) = define(&app, &current.borrow(), &row.text()) {
                say(&error);
            }
        }
    ));

    let rename = gtk::Button::from_icon_name("document-edit-symbolic");
    rename.set_tooltip_text(Some(tr!("Rename, carrying every use")));
    rename.set_valign(gtk::Align::Center);
    rename.add_css_class("flat");
    rename.connect_clicked(glib::clone!(
        #[strong]
        app,
        #[strong]
        say,
        #[strong]
        current,
        #[weak]
        row,
        move |_| {
            let entry = gtk::Entry::builder()
                .text(current.borrow().as_str())
                .activates_default(true)
                .build();
            let dialog = adw::AlertDialog::new(Some(tr!("Rename Name")), None);
            dialog.set_body(tr!("Every formula and name that uses it follows."));
            dialog.set_extra_child(Some(&entry));
            dialog.add_response("cancel", tr!("Cancel"));
            dialog.add_response("rename", tr!("Rename"));
            dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
            dialog.set_default_response(Some("rename"));
            dialog.set_close_response("cancel");
            dialog.choose(
                Some(&row),
                gio::Cancellable::NONE,
                glib::clone!(
                    #[strong]
                    app,
                    #[strong]
                    say,
                    #[strong]
                    current,
                    #[weak]
                    row,
                    move |response| {
                        if response != "rename" {
                            return;
                        }
                        let to = entry.text();
                        match app.rename_name(&current.borrow(), to.trim()) {
                            Ok(uses) => {
                                to.trim().clone_into(&mut current.borrow_mut());
                                row.set_title(to.trim());
                                say(&tr_n!(
                                    "Renamed — {count} use rewritten",
                                    "Renamed — {count} uses rewritten",
                                    uses
                                ));
                            }
                            Err(error) => say(&error.to_string()),
                        }
                    }
                ),
            );
        }
    ));
    row.add_suffix(&rename);

    let inline = gtk::Button::from_icon_name("go-jump-symbolic");
    inline.set_tooltip_text(Some(tr!("Inline into every use, then delete the name")));
    inline.set_valign(gtk::Align::Center);
    inline.add_css_class("flat");
    inline.connect_clicked(glib::clone!(
        #[strong]
        app,
        #[strong]
        say,
        #[strong]
        sync_empty,
        #[strong]
        current,
        #[weak]
        row,
        move |_| match app.inline_name(&current.borrow()) {
            Ok(uses) => {
                if let Some(list) = row.parent().and_downcast::<gtk::ListBox>() {
                    list.remove(&row);
                }
                sync_empty();
                say(&tr_n!(
                    "Inlined — {count} use rewritten",
                    "Inlined — {count} uses rewritten",
                    uses
                ));
            }
            Err(error) => say(&error.to_string()),
        }
    ));
    row.add_suffix(&inline);

    let delete = gtk::Button::from_icon_name("user-trash-symbolic");
    delete.set_tooltip_text(Some(tr!("Delete")));
    delete.set_valign(gtk::Align::Center);
    delete.add_css_class("flat");
    delete.connect_clicked(glib::clone!(
        #[strong]
        app,
        #[strong]
        sync_empty,
        #[strong]
        current,
        #[weak]
        row,
        move |_| {
            // A formula that mentions a deleted name goes stale rather than being rewritten
            // — `App::clear_name`'s documented answer, and the banner counts it.
            app.clear_name(&current.borrow());
            if let Some(list) = row.parent().and_downcast::<gtk::ListBox>() {
                list.remove(&row);
            }
            sync_empty();
        }
    ));
    row.add_suffix(&delete);
    row
}

/// A chart as a list names it: its own title, or what kind of chart of what it is.
fn chart_name(chart: &grind_sheet::Chart) -> String {
    if let Some(title) = &chart.title {
        return title.clone();
    }
    tr!(
        "{kind} chart of {data}",
        kind = grind_core::said(chart.kind.name()),
        data = chart
            .series
            .iter()
            .map(|s| s.values.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// What a calculation's row says first: the friendly rendering of its formula, else the formula —
/// `Round(Value: A1; Digits: 2)` says what a cell does quicker, and the address line still names
/// the cell.
fn headline(calc: &grind_sheet::Calculation) -> String {
    chrome::friendly_line(&calc.formula).unwrap_or_else(|| calc.formula.clone())
}

/// The line above the list: how many were found, and which functions they call.
fn tally(found: &[grind_sheet::Calculation]) -> String {
    if found.is_empty() {
        return tr!("Nothing here is calculated. A cell starting with = is.").to_owned();
    }
    let counted = tr_n!("{count} calculation", "{count} calculations", found.len());
    let functions = grind_sheet::function_tally(found);
    if functions.is_empty() {
        counted
    } else {
        format!(
            "{counted} — {}",
            functions
                .iter()
                .map(|(name, count)| format!("{name} ×{count}"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

/// The row for a name, if the list already has one — names are case-insensitive, as they
/// are everywhere else.
fn row_named(list: &gtk::ListBox, name: &str) -> Option<adw::EntryRow> {
    let mut child = list.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if let Ok(row) = widget.downcast::<adw::EntryRow>()
            && row.title().eq_ignore_ascii_case(name.trim())
        {
            return Some(row);
        }
    }
    None
}

/// Define `name` as `target`, returning what was stored. `a1::definition` is the shared
/// rule — a leading `=` is a formula, anything else an address — and `App::set_name` does
/// every refusal, so its message is what a user sees.
fn define(app: &App, name: &str, target: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(tr!("A name is needed").to_owned());
    }
    let expression = a1::definition(app, target).map_err(|e| e.to_string())?;
    app.set_name(name, &expression)
        .map(|()| expression)
        .map_err(|e| e.to_string())
}

/// A stored definition in the form the dialog takes back.
///
/// A reference arrives bracketed, which `a1::definition` accepts as it stands; anything else
/// is a *formula* and needs the `=` that says so, or retyping what was shown would be read
/// as an address.
fn definition_text(expression: &str) -> String {
    if expression.starts_with('[') {
        expression.to_owned()
    } else {
        format!("={expression}")
    }
}

/// Select what a diagnostic is about; `false` when the address names nothing the grid can show,
/// and the row then leaves the dialog open. Sheet name first: `Sheet1` also parses as column
/// `SHEET`, row 1.
fn go_to_finding(app: &Arc<App>, grid: &Grid, address: &str) -> bool {
    if address.is_empty() {
        return false;
    }
    if let Ok(sheet) = a1::sheet(app, address) {
        grid.set_sheet(sheet);
        return true;
    }
    match a1::parse(address).and_then(|reference| a1::resolve(app, &reference)) {
        Ok((sheet, start, _end)) => {
            grid.set_sheet(sheet);
            grid.set_selection(keymap::Selection::at(start));
            true
        }
        Err(_) => false,
    }
}

/// Every verb, in the order the palette offers them with nothing typed — grouped by what they
/// are about rather than alphabetically, because that empty list is one to *read*.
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
            |ui| {
                ui.open();
            },
        ),
        verb(
            "save",
            &["<Control>s"],
            tr!("Save"),
            tr!("Document"),
            Ui::save,
        ),
        verb(
            "import-report",
            &[],
            tr!("Import Report"),
            tr!("Document"),
            Ui::import_report,
        ),
        verb(
            "properties",
            &[],
            tr!("Document Properties"),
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
            "save-as",
            &["<Control><Shift>s"],
            tr!("Save As…"),
            tr!("Document"),
            Ui::save_as,
        ),
        // The one non-ODF format (`doc/not-doing.md` §2), and the only interchange this suite
        // has. No accelerator: neither is a verb anybody presses twice a minute, and the
        // palette is the growth valve this window put verbs in.
        verb(
            "csv-import",
            &[],
            tr!("Import CSV…"),
            tr!("Document"),
            |ui| {
                ui.import_csv();
            },
        ),
        verb(
            "csv-import-with",
            &[],
            tr!("Import CSV with Options…"),
            tr!("Document"),
            Ui::import_csv_with,
        ),
        verb(
            "csv-export",
            &[],
            tr!("Export CSV…"),
            tr!("Document"),
            |ui| {
                ui.export_csv();
            },
        ),
        // No accelerator: the word processor's Ctrl+Shift+E is taken here.
        verb(
            "export-pdf",
            &[],
            tr!("Export PDF…"),
            tr!("Document"),
            print::export_pdf,
        ),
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
            "print-range",
            &[],
            tr!("Print Only the Selection, or the Whole Sheet Again"),
            tr!("Document"),
            |ui| ui.say_printed(grind_sheet::verbs::toggle_print_range),
        ),
        verb(
            "print-repeat",
            &[],
            tr!("Repeat Rows or Columns on Every Printed Page"),
            tr!("Document"),
            |ui| ui.say_printed(grind_sheet::verbs::toggle_print_repeat),
        ),
        verb(
            "undo",
            &["<Control>z"],
            tr!("Undo"),
            tr!("Document"),
            |ui| match ui.open_tape_dialog() {
                Some(tape) => tape.step(true),
                None => ui.step_back(true),
            },
        ),
        verb(
            "redo",
            &["<Control><Shift>z", "<Control>y"],
            tr!("Redo"),
            tr!("Document"),
            |ui| match ui.open_tape_dialog() {
                Some(tape) => tape.step(false),
                None => ui.step_back(false),
            },
        ),
        verb(
            "recalc",
            &["F9"],
            tr!("Recalculate"),
            tr!("Document"),
            |ui| {
                ui.recalculate();
            },
        ),
        // F8 is the "next problem" key every IDE has; nothing in the grid's own key map
        // claims it. `doc/dsl.md` §4.3 — the rules are the core's, this is a list in front
        // of them.
        verb(
            "lint",
            &["F8"],
            tr!("Check the Document"),
            tr!("Document"),
            |ui| {
                let (checked, app, grid) = (ui.app.clone(), ui.app.clone(), ui.grid.clone());
                lint::dialog(
                    move |options| checked.lint(options),
                    move |address| go_to_finding(&app, &grid, address),
                )
                .present(Some(&ui.window));
            },
        ),
        // Ctrl+F and Ctrl+H, the two keys every spreadsheet gives them — Ctrl+H is the same
        // bar with its replace row already open, not a second dialog.
        verb(
            "find",
            &["<Control>f"],
            tr!("Find…"),
            tr!("Document"),
            |ui| {
                ui.find.open(false);
            },
        ),
        verb(
            "find-replace",
            &["<Control>h"],
            tr!("Find and Replace…"),
            tr!("Document"),
            |ui| ui.find.open(true),
        ),
        verb(
            "calculations",
            &["<Control><Shift>f"],
            tr!("Find a Calculation…"),
            tr!("Document"),
            Ui::explore_calculations,
        ),
        verb(
            "names",
            &[],
            tr!("Names…"),
            tr!("Document"),
            Ui::manage_names,
        ),
        verb(
            "extract-constant",
            &[],
            tr!("Extract a Number into a Named Cell…"),
            tr!("Selection"),
            Ui::extract_constant,
        ),
        verb(
            "tape",
            &[],
            tr!("Scratch Calculator"),
            tr!("Window"),
            Ui::open_tape,
        ),
        // Alt+Return, the GNOME HIG's key for an item's properties.
        verb(
            "details",
            &["<Alt>Return"],
            tr!("Details"),
            tr!("Window"),
            |ui| {
                ui.split.set_show_sidebar(!ui.split.shows_sidebar());
            },
        ),
        // A palette verb rather than a format-bar control: a rule is something the sheet has,
        // not a property of the selection (`doc/conditional-format.md` §4).
        verb(
            "conditional-formats",
            &[],
            tr!("Conditional Formatting…"),
            tr!("Document"),
            |ui| {
                rules::present(
                    &ui.window,
                    &ui.app,
                    ui.grid.sheet(),
                    ui.grid.selection().rect(),
                );
            },
        ),
        verb(
            "data-bars",
            &[],
            tr!("Data Bars…"),
            tr!("Document"),
            |ui| ui.grid.choose_bars(),
        ),
        // Each formula in the selection dropped, the cell keeping the value it last computed —
        // `verbs::formulas_to_values`, one undo step per formula (the core has no range form).
        verb(
            "formulas-to-values",
            &[],
            tr!("Replace Formulas with Values"),
            tr!("Document"),
            Ui::formulas_to_values,
        ),
        verb(
            "normalize-locale",
            &[],
            tr!("Normalize Number Locale"),
            tr!("Document"),
            Ui::normalize_locale,
        ),
        verb(
            "functions",
            &[],
            tr!("Functions…"),
            tr!("Document"),
            |ui| {
                ui.explore_functions();
            },
        ),
        verb(
            "personal-dictionary",
            &[],
            tr!("Personal Dictionary…"),
            tr!("View"),
            |ui| {
                let again = ui.clone();
                words::present(&ui.window, move || again.check_spelling(false));
            },
        ),
        verb(
            "document-settings",
            &[],
            tr!("Document Settings…"),
            tr!("Document"),
            |ui| settings::present(&ui.window, &ui.app),
        ),
        // --- the selection ---
        //
        // The clipboard four have no accelerator here: `keymap.rs` owns Ctrl+C/X/V and Delete in
        // the grid, and two bindings for one key is how a shortcut does two things. They are
        // `win.` actions so the context menu and the palette reach them.
        verb("copy", &[], tr!("Copy"), tr!("Selection"), |ui| {
            ui.grid.copy(false);
        }),
        verb("cut", &[], tr!("Cut"), tr!("Selection"), |ui| {
            ui.grid.copy(true);
        }),
        verb("paste", &[], tr!("Paste"), tr!("Selection"), |ui| {
            ui.grid.paste(false);
        }),
        verb(
            "paste-transposed",
            &[],
            tr!("Paste Transposed"),
            tr!("Selection"),
            |ui| ui.grid.paste(true),
        ),
        verb(
            "paste-add",
            &[],
            tr!("Paste Adding"),
            tr!("Selection"),
            |ui| {
                ui.grid.paste_operation(Operation::Add);
            },
        ),
        verb(
            "paste-subtract",
            &[],
            tr!("Paste Subtracting"),
            tr!("Selection"),
            |ui| {
                ui.grid.paste_operation(Operation::Subtract);
            },
        ),
        verb(
            "paste-multiply",
            &[],
            tr!("Paste Multiplying"),
            tr!("Selection"),
            |ui| {
                ui.grid.paste_operation(Operation::Multiply);
            },
        ),
        verb(
            "paste-divide",
            &[],
            tr!("Paste Dividing"),
            tr!("Selection"),
            |ui| {
                ui.grid.paste_operation(Operation::Divide);
            },
        ),
        verb(
            "copy-formatting",
            &[],
            tr!("Copy Formatting"),
            tr!("Selection"),
            Ui::copy_formatting,
        ),
        verb(
            "paste-formatting",
            &[],
            tr!("Paste Formatting"),
            tr!("Selection"),
            Ui::paste_formatting,
        ),
        verb(
            "copy-value",
            &[],
            tr!("Copy Value"),
            tr!("Selection"),
            |ui| {
                ui.grid.copy_value();
            },
        ),
        verb(
            "clear",
            &[],
            tr!("Clear Contents"),
            tr!("Selection"),
            |ui| {
                ui.grid.clear();
            },
        ),
        verb("merge", &[], tr!("Merge Cells"), tr!("Selection"), |ui| {
            ui.grid.merge(true);
        }),
        verb(
            "unmerge",
            &[],
            tr!("Unmerge Cells"),
            tr!("Selection"),
            |ui| {
                ui.grid.merge(false);
            },
        ),
        verb(
            "comment",
            &[],
            tr!("Comment on This Cell…"),
            tr!("Selection"),
            Ui::comment_dialog,
        ),
        verb(
            "choose",
            &["<Alt>Down"],
            tr!("Choose from List"),
            tr!("Selection"),
            |ui| {
                if !ui.grid.choose() {
                    ui.toast(tr!("No list for this cell"));
                }
            },
        ),
        verb(
            "today",
            &["<Control>semicolon"],
            tr!("Insert Today's Date"),
            tr!("Selection"),
            |ui| ui.grid.insert_today(),
        ),
        verb(
            "pick-date",
            &[],
            tr!("Pick a Date…"),
            tr!("Selection"),
            |ui| ui.grid.pick_date(),
        ),
        verb(
            "accept",
            &[],
            tr!("Accepted Entries…"),
            tr!("Selection"),
            Ui::accept_dialog,
        ),
        verb(
            "link",
            &[],
            tr!("Link This Cell…"),
            tr!("Selection"),
            Ui::link_dialog,
        ),
        verb(
            "follow-link",
            &[],
            tr!("Open Link"),
            tr!("Selection"),
            |ui| {
                if !ui.follow_link(ui.grid.selection().active) {
                    ui.toast(tr!("No link in this cell"));
                }
            },
        ),
        verb(
            "select-all",
            &[],
            tr!("Select the Whole Sheet"),
            tr!("Selection"),
            |ui| ui.grid.select_all(),
        ),
        verb(
            "sort-ascending",
            &[],
            tr!("Sort Ascending"),
            tr!("Selection"),
            |ui| {
                ui.grid.sort(false);
            },
        ),
        verb(
            "sort-descending",
            &[],
            tr!("Sort Descending"),
            tr!("Selection"),
            |ui| {
                ui.grid.sort(true);
            },
        ),
        // The side the arrow points to is where the new rows or columns go.
        verb(
            "insert-rows",
            &["<Alt><Shift>Up"],
            tr!("Insert Rows Above"),
            tr!("Selection"),
            |ui| ui.grid.insert_lines(keymap::Dir::Up),
        ),
        verb(
            "insert-rows-below",
            &["<Alt><Shift>Down"],
            tr!("Insert Rows Below"),
            tr!("Selection"),
            |ui| ui.grid.insert_lines(keymap::Dir::Down),
        ),
        verb(
            "insert-cols",
            &["<Alt><Shift>Left"],
            tr!("Insert Columns Left"),
            tr!("Selection"),
            |ui| ui.grid.insert_lines(keymap::Dir::Left),
        ),
        verb(
            "insert-cols-right",
            &["<Alt><Shift>Right"],
            tr!("Insert Columns Right"),
            tr!("Selection"),
            |ui| ui.grid.insert_lines(keymap::Dir::Right),
        ),
        verb(
            "delete-rows",
            &[],
            tr!("Delete Rows"),
            tr!("Selection"),
            |ui| {
                ui.grid.delete_lines(false);
            },
        ),
        verb(
            "delete-cols",
            &[],
            tr!("Delete Columns"),
            tr!("Selection"),
            |ui| {
                ui.grid.delete_lines(true);
            },
        ),
        verb("hide-rows", &[], tr!("Hide Rows"), tr!("Selection"), |ui| {
            ui.grid.hide_lines(false, true);
        }),
        verb(
            "show-rows",
            &[],
            tr!("Show Hidden Rows"),
            tr!("Selection"),
            |ui| {
                ui.grid.hide_lines(false, false);
            },
        ),
        verb(
            "hide-cols",
            &[],
            tr!("Hide Columns"),
            tr!("Selection"),
            |ui| {
                ui.grid.hide_lines(true, true);
            },
        ),
        verb(
            "show-cols",
            &[],
            tr!("Show Hidden Columns"),
            tr!("Selection"),
            |ui| {
                ui.grid.hide_lines(true, false);
            },
        ),
        verb("fill-down", &[], tr!("Fill Down"), tr!("Selection"), |ui| {
            ui.grid.fill(keymap::Dir::Down);
        }),
        verb(
            "fill-right",
            &[],
            tr!("Fill Right"),
            tr!("Selection"),
            |ui| {
                ui.grid.fill(keymap::Dir::Right);
            },
        ),
        // Ctrl+Shift+L is the filter key both other spreadsheets use, and nothing in the
        // grid's own key map claims it.
        verb(
            "filter",
            &["<Control><Shift>l"],
            tr!("Filter Rows"),
            tr!("Selection"),
            |ui| ui.grid.toggle_filter(),
        ),
        verb(
            "chart-insert",
            &[],
            tr!("Insert a Chart…"),
            tr!("Selection"),
            |ui| {
                ui.chart_dialog(None);
            },
        ),
        verb(
            "chart-edit",
            &[],
            tr!("Edit a Chart…"),
            tr!("Selection"),
            |ui| {
                ui.choose_chart();
            },
        ),
        verb(
            "format-table",
            &[],
            tr!("Format as Table…"),
            tr!("Selection"),
            Ui::format_table_dialog,
        ),
        verb(
            "trace-dependencies",
            &[],
            tr!("Trace Dependencies"),
            tr!("Selection"),
            |ui| ui.toggle_trace(),
        ),
        verb(
            "explain-formula",
            &["<Control><Shift>e"],
            tr!("Explain This Formula"),
            tr!("Selection"),
            |ui| ui.formula_bar.explain.popup(),
        ),
        // --- the sheets ---
        verb("sheet-add", &[], tr!("Add a Sheet"), tr!("Sheets"), |ui| {
            ui.add_sheet();
        }),
        verb(
            "sheet-rename",
            &[],
            tr!("Rename This Sheet…"),
            tr!("Sheets"),
            |ui| {
                ui.rename_sheet();
            },
        ),
        verb(
            "sheet-delete",
            &[],
            tr!("Delete This Sheet"),
            tr!("Sheets"),
            |ui| {
                ui.delete_sheet();
            },
        ),
        verb(
            "sheet-hide",
            &[],
            tr!("Hide This Sheet"),
            tr!("Sheets"),
            |ui| {
                ui.hide_sheet();
            },
        ),
        verb(
            "sheet-show",
            &[],
            tr!("Show Hidden Sheet…"),
            tr!("Sheets"),
            |ui| {
                ui.show_sheet();
            },
        ),
        // --- the view ---
        //
        // Both spellings of the key, because a keyboard's `+` is `plus` with Shift and
        // `equal` without, and a user pressing Ctrl and the key next to Backspace means one
        // thing by it either way.
        verb(
            "zoom-in",
            &["<Control>plus", "<Control>equal", "<Control>KP_Add"],
            tr!("Zoom In"),
            tr!("View"),
            |ui| ui.grid.set_zoom(ui.grid.zoom() * grid::ZOOM_STEP),
        ),
        verb(
            "zoom-out",
            &["<Control>minus", "<Control>KP_Subtract"],
            tr!("Zoom Out"),
            tr!("View"),
            |ui| ui.grid.set_zoom(ui.grid.zoom() / grid::ZOOM_STEP),
        ),
        verb(
            "zoom-reset",
            &["<Control>0", "<Control>KP_0"],
            tr!("Normal Size"),
            tr!("View"),
            |ui| ui.grid.set_zoom(1.0),
        ),
        verb(
            "freeze",
            &[],
            tr!("Freeze Rows and Columns"),
            tr!("View"),
            |ui| {
                ui.toggle_freeze();
            },
        ),
        verb(
            "autofit-all",
            &[],
            tr!("Fit Content to Cells"),
            tr!("View"),
            |ui| {
                ui.grid.autofit_all();
            },
        ),
        verb(
            "keep-fit",
            &[],
            tr!("Keep These Sizes"),
            tr!("View"),
            |ui| {
                ui.keep_fit();
            },
        ),
        verb(
            "copy-total",
            &[],
            tr!("Copy the Selection's Total"),
            tr!("Edit"),
            |ui| {
                ui.copy_total();
            },
        ),
        verb(
            "insert-sum",
            &[],
            tr!("Insert Sum Below"),
            tr!("Edit"),
            |ui| {
                ui.insert_total(grind_sheet::inspect::Total::Sum);
            },
        ),
        verb(
            "insert-count",
            &[],
            tr!("Insert Count Below"),
            tr!("Edit"),
            |ui| {
                ui.insert_total(grind_sheet::inspect::Total::Count);
            },
        ),
        verb(
            "insert-average",
            &[],
            tr!("Insert Average Below"),
            tr!("Edit"),
            |ui| {
                ui.insert_total(grind_sheet::inspect::Total::Average);
            },
        ),
        verb(
            "fit-cols",
            &[],
            tr!("Fit Column Width"),
            tr!("View"),
            |ui| {
                ui.grid.fit_selection(false);
            },
        ),
        verb("fit-rows", &[], tr!("Fit Row Height"), tr!("View"), |ui| {
            ui.grid.fit_selection(true);
        }),
        // --- the window ---
        //
        // The palette cannot list itself: a row that opens the box it is being read in is a
        // row that does nothing, which is why this one has no title.
        // Ctrl+Shift+P is the word processor's key for it, where Ctrl+K is Insert Link, so
        // one key opens the palette in both windows.
        verb(
            "palette",
            &["<Control>k", "<Control><Shift>p"],
            "",
            tr!("Window"),
            |ui| palette::present(&ui.window, palette_rows(), "sheet"),
        ),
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
            |ui| {
                ui.preferences(preferences::Page::General);
            },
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
        verb("about", &[], tr!("About Sheet"), tr!("Window"), |ui| {
            ui.about();
        }),
    ]
}

/// The header bar's plain buttons after View, packed right to left. The palette's own comes
/// first: a header bar has no room to teach Ctrl+K, and a verb nobody can find does not exist
/// (`doc/sheet-shell.md`, "Four surfaces"). The tape's is there by the author's call.
const HEADER_BUTTONS: &[(&str, &str, &str)] = &[
    (
        "system-search-symbolic",
        "win.palette",
        tr_later!("Find a command (Ctrl+K)"),
    ),
    (
        "accessories-calculator-symbolic",
        "win.tape",
        tr_later!("Scratch Calculator"),
    ),
];

/// The primary menu: **the document and the window, nothing about the selection** — the HIG's
/// rule. Cell verbs are in the grid's context menu, how the document is shown in the View menu,
/// the sheet verbs on the tab. What is left is the file verbs, what is done to a document as a
/// whole, and the window items. *Find a Command* is here because a menu is where a reader goes
/// when they do not know where something is.
fn primary_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    let files = gio::Menu::new();
    files.append(Some(tr!("New")), Some("win.new"));
    files.append_submenu(Some(tr!("New from Starter")), &starters());
    files.append(Some(tr!("Open…")), Some("win.open"));
    files.append(Some(tr!("Save")), Some("win.save"));
    files.append(Some(tr!("Save As…")), Some("win.save-as"));
    menu.append_section(None, &files);

    // CSV is a *file* verb and belongs in this menu for the same reason the four above do —
    // its own section, because importing is not another way of saving the document.
    let interchange = gio::Menu::new();
    interchange.append(Some(tr!("Import CSV…")), Some("win.csv-import"));
    interchange.append(Some(tr!("Export CSV…")), Some("win.csv-export"));
    interchange.append(Some(tr!("Export PDF…")), Some("win.export-pdf"));
    interchange.append(Some(tr!("Import Report")), Some("win.import-report"));
    menu.append_section(None, &interchange);

    let paper = gio::Menu::new();
    paper.append(Some(tr!("Print Preview")), Some("win.print-preview"));
    paper.append(Some(tr!("Print…")), Some("win.print"));
    paper.append(
        Some(tr!("Print Only the Selection")),
        Some("win.print-range"),
    );
    paper.append(
        Some(tr!("Repeat Rows on Every Page")),
        Some("win.print-repeat"),
    );
    menu.append_section(None, &paper);

    let document = gio::Menu::new();
    document.append(Some(tr!("Find and Replace…")), Some("win.find-replace"));
    document.append(Some(tr!("Recalculate")), Some("win.recalc"));
    document.append(Some(tr!("Check the Document")), Some("win.lint"));
    document.append(
        Some(tr!("Normalize Number Locale")),
        Some("win.normalize-locale"),
    );
    document.append(Some(tr!("Find a Calculation…")), Some("win.calculations"));
    document.append(Some(tr!("Names…")), Some("win.names"));
    document.append(Some(tr!("Scratch Calculator")), Some("win.tape"));
    document.append(
        Some(tr!("Document Settings…")),
        Some("win.document-settings"),
    );
    document.append(Some(tr!("Document Properties")), Some("win.properties"));
    menu.append_section(None, &document);

    let rest = gio::Menu::new();
    rest.append(Some(tr!("Find a Command…")), Some("win.palette"));
    rest.append(Some(tr!("Preferences")), Some("win.preferences"));
    rest.append(Some(tr!("Languages…")), Some("win.languages"));
    rest.append(Some(tr!("User Guide")), Some("win.user-guide"));
    rest.append(Some(tr!("Keyboard Shortcuts")), Some("win.shortcuts"));
    rest.append(Some(tr!("About Sheet")), Some("win.about"));
    menu.append_section(None, &rest);
    menu
}

/// The open filter, in the words a user knows the format by; nothing user-facing names another
/// program (`CONTRIBUTING.md`). One filter for all three extensions: packaged, flat and projected
/// are one document to everyone but the writer.
fn spreadsheet_filters() -> gio::ListStore {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(tr!("OpenDocument Spreadsheet")));
    filter.add_pattern("*.fods");
    filter.add_pattern("*.ods");
    // The third physical form (`doc/dsl.md` §9). The window needed no other change to open
    // one — `App::open_bytes` sniffs it — but a file a dialog filters out is a file the user
    // cannot reach, so the pattern is not optional.
    filter.add_pattern("*.grind");

    let filters = gio::ListStore::new::<gtk::FileFilter>();
    // A workbook and a CSV are imported, so each is a filter of its own, named as a
    // person knows it; everything together first, so the default shows every file this window
    // opens.
    let mut patterns = vec!["*.fods", "*.ods", "*.grind"];
    let mut imports = Vec::new();
    let workbooks = gtk::FileFilter::new();
    workbooks.set_name(Some(tr!("Excel Workbook")));
    for pattern in ["*.xlsx", "*.xlsm"] {
        workbooks.add_pattern(pattern);
        patterns.push(pattern);
    }
    imports.push(workbooks);
    let delimited = gtk::FileFilter::new();
    delimited.set_name(Some(tr!("CSV and TSV")));
    for pattern in ["*.csv", "*.tsv", "*.tab"] {
        delimited.add_pattern(pattern);
        patterns.push(pattern);
    }
    imports.push(delimited);
    let everything = gtk::FileFilter::new();
    everything.set_name(Some(tr!("All Spreadsheets")));
    for pattern in patterns {
        everything.add_pattern(pattern);
    }
    filters.append(&everything);
    filters.append(&filter);
    for import in &imports {
        filters.append(import);
    }
    filters
}

/// What an import opens: both spellings of the one format — the delimiter is a field of
/// `csv::Dialect` — and `.txt`, which many exports are called, since the delimiter is sniffed from
/// the content.
fn csv_filters() -> gio::ListStore {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(tr!("Delimited text")));
    for pattern in ["*.csv", "*.tsv", "*.tab", "*.txt"] {
        filter.add_pattern(pattern);
    }
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    filters
}

/// Exporting is the other direction, and here the spellings **are** a choice: the name decides the
/// delimiter (`csv::Dialect::for_name`). Comma first, as the verb says.
fn save_filters(kinds: &[(&str, &str)]) -> gio::ListStore {
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    for (name, pattern) in kinds {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(name));
        filter.add_pattern(pattern);
        filters.append(&filter);
    }
    filters
}

/// Saving has an answer (`doc/flat-first.md`): three filters, `first` the form the setting
/// `document-form` chooses. The projection is last: it diffs better still, but nothing else
/// reads it.
pub(crate) fn spreadsheet_save_filters(first: Form) -> gio::ListStore {
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    let mut forms = [
        (tr!("OpenDocument Spreadsheet (flat XML)"), "*.fods"),
        (tr!("OpenDocument Spreadsheet (package)"), "*.ods"),
        (tr!("Grind projection"), "*.grind"),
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

/// A button that is an icon running a window's action.
fn icon_button(icon: &str, action: &str, tooltip: &str) -> gtk::Button {
    gtk::Button::builder()
        .icon_name(icon)
        .action_name(action)
        .tooltip_text(tooltip)
        .build()
}

/// A token crossing from wherever a change was made to the main loop.
struct Bridge(async_channel::Sender<()>);

impl Observer for Bridge {
    fn changed(&self) {
        // Unbounded and coalesced on the other side, so a full channel cannot happen and a
        // dropped receiver is just a window that has gone away.
        let _ = self.0.try_send(());
    }
}

/// Recent files, the native way: `gtk::FileDialog`'s own "Recent" section already reads
/// `GtkRecentManager`, so opening or saving a document only has to register it there — no
/// custom "Open Recent" menu to build or keep in sync.
fn remember_recent(path: &Path) {
    gtk::RecentManager::default().add_item(&gio::File::for_path(path).uri());
}

/// An empty document as bytes — what *New* opens and a window started without a file shows. It
/// states the environment's locale, so a spreadsheet begun on a German desktop spells `1234,5`
/// (`doc/ods-format.md` §5.2).
/// One item for each spreadsheet among `grind_open::STARTERS`, naming it by its index.
fn starters() -> gio::Menu {
    let menu = gio::Menu::new();
    for (at, starter) in grind_open::STARTERS.iter().enumerate() {
        if starter.kind == KIND {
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

fn fresh_document() -> Vec<u8> {
    let doc = grind_sheet::Document {
        locale: grind_sheet::locale::from_environment(),
        ..Default::default()
    };
    grind_sheet::write_bytes(&doc, Form::Flat).expect("an empty document always writes")
}

/// The document's name, or what an unsaved one is called until it has one.
fn document_name(path: Option<&Path>) -> String {
    path.and_then(|p| p.file_name()).map_or_else(
        || tr!("Untitled").to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// What Save As puts in its name field: a document's own name, so nothing converts it behind
/// somebody's back, and for a new one, untitled or `called` something, the extension of `form`.
fn save_name(path: Option<&Path>, called: Option<&str>, form: Form) -> String {
    match path {
        Some(_) => document_name(path),
        None => grind_open::save_name(called.unwrap_or(tr!("Untitled")), KIND, form),
    }
}

/// A narrow window's layout (`doc/native-chrome.md` §4.3): the utility pane overlays the grid,
/// and the format bar moves from the top to the bottom.
fn narrow_layout(
    split: &adw::OverlaySplitView,
    bar: &gtk::ScrolledWindow,
    top: &gtk::Box,
    bottom: &gtk::Box,
) -> adw::Breakpoint {
    let narrow = adw::Breakpoint::new(
        adw::BreakpointCondition::parse("max-width: 640sp").expect("a valid condition"),
    );
    narrow.add_setter(split, "collapsed", Some(&true.to_value()));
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

/// Draw one frame to a PNG and quit — `--render-to`. It waits a beat for the window to be mapped
/// and allocated, or the grid would not know how many cells fit and the image would be blank, and
/// then for a first frame: a large document's first layout can take longer than the beat. A
/// preview is drawn in the window's place, which goes with it.
fn render_once(window: &gtk::Window, preview: Option<&adw::Window>, target: PathBuf) {
    let preview = preview.map(|preview| preview.clone().upcast());
    render_after(window.clone(), preview, target, 20);
}

fn render_after(main: gtk::Window, preview: Option<gtk::Window>, target: PathBuf, tries: u32) {
    glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
        let window = preview.as_ref().unwrap_or(&main);
        // Destroyed rather than closed: an imported workbook is unsaved, and closing would ask.
        let end = || {
            if let Some(preview) = &preview {
                preview.destroy();
            }
            main.destroy();
        };
        let width = window.width();
        let height = window.height();
        let paintable = gtk::WidgetPaintable::new(Some(window));
        let snapshot = gtk::Snapshot::new();
        paintable.snapshot(&snapshot, f64::from(width), f64::from(height));
        let Some(node) = snapshot.to_node() else {
            match tries {
                0 => {
                    eprintln!("grind-sheet-gtk: --render-to: nothing was drawn");
                    end();
                }
                _ => render_after(main.clone(), preview.clone(), target, tries - 1),
            }
            return;
        };

        // The window's own renderer when it has one; otherwise a cairo renderer realized with no
        // surface, which draws offscreen.
        let offscreen = || {
            let renderer = gtk::gsk::CairoRenderer::new();
            renderer.realize(None::<&gtk::gdk::Surface>).ok()?;
            Some(renderer.upcast::<gtk::gsk::Renderer>())
        };
        let result = window
            .native()
            .and_then(|native| native.renderer())
            .or_else(offscreen)
            .map(|renderer| renderer.render_texture(&node, None))
            .ok_or_else(|| "no renderer".to_owned())
            .and_then(|texture| texture.save_to_png(&target).map_err(|e| e.to_string()));

        match result {
            Ok(()) => println!("{}", target.display()),
            Err(error) => eprintln!("grind-sheet-gtk: --render-to: {error}"),
        }
        end();
    });
}

/// Whether a widget test may use GTK: initialised once, by the first test thread that asks,
/// and `false` there without a display and on every other thread. GTK lives on one thread, and two
/// tests initialising it at once crashed the test binary.
#[cfg(test)]
fn gtk_for_test() -> bool {
    static FIRST: std::sync::OnceLock<(std::thread::ThreadId, bool)> = std::sync::OnceLock::new();
    let (thread, ready) = *FIRST.get_or_init(|| {
        (
            std::thread::current().id(),
            gtk::init().is_ok() && adw::init().is_ok(),
        )
    });
    ready && thread == std::thread::current().id()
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
            let _ = app.open_bytes("untitled.fods", &fresh_document());
            let ui = Ui::build(application, &app, None);
            ui.window.present();
            then(ui);
        });
        application.run_with_args::<&str>(&[]);
    }

    /// `then` over a window, in a process of its own: GTK keeps to the thread that began it.
    pub fn in_a_process(test: &str, then: impl Fn(Rc<Ui>) + 'static) {
        const CHILD: &str = "GRIND_TEST_WINDOW";
        const NO_DISPLAY: i32 = 77;
        if std::env::var_os(CHILD).is_some() {
            if gtk::init().is_err() || adw::init().is_err() {
                std::process::exit(NO_DISPLAY);
            }
            return with_window(then);
        }
        let home = std::env::temp_dir().join(concat!(env!("CARGO_PKG_NAME"), "-window"));
        let ended = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env(CHILD, "1")
            .env("XDG_STATE_HOME", &home)
            .env("XDG_CONFIG_HOME", &home)
            .env("XDG_DATA_HOME", &home)
            .status()
            .unwrap();
        if ended.code() == Some(NO_DISPLAY) {
            return eprintln!("skipped: no display");
        }
        assert!(ended.success());
    }

    #[test]
    fn a_window_killed_after_an_edit_finds_the_work_again() {
        recovery::tests::killed_and_recovered(
            "recovery_tests::a_window_killed_after_an_edit_finds_the_work_again",
            || with_window(|ui| ui.app.set_cell(0, Pos::new(1, 1), 4711.0).unwrap()),
            || {
                let recovered = Rc::new(Cell::new(false));
                let seen = recovered.clone();
                with_window(move |ui| {
                    let folder = grind_open::recovery_folder().unwrap();
                    ui.recover(grind_open::left_behind(&folder).remove(0));
                    let seen = seen.clone();
                    let wait = std::time::Duration::from_millis(20);
                    glib::timeout_add_local(wait, move || {
                        if ui.app.input_text(0, Pos::new(1, 1)).unwrap() != "4711" {
                            return glib::ControlFlow::Continue;
                        }
                        assert!(ui.dirty.get());
                        assert_eq!(recovery::tests::copies(), 1);
                        ui.write(&folder.join("kept.fods"));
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
mod closing_tests {
    use super::*;

    /// A cell still being typed is work like any other: a close asks about it and a save has it.
    #[test]
    fn a_cell_being_typed_is_asked_about_and_saved() {
        recovery_tests::in_a_process(
            "closing_tests::a_cell_being_typed_is_asked_about_and_saved",
            |ui| {
                let typed = || ui.app.input_text(0, Pos::new(0, 0)).unwrap();
                ui.grid.begin_with("4711");
                assert!(!ui.dirty.get());
                assert_eq!(ui.confirm_close(), glib::Propagation::Stop);
                assert!(ui.dirty.get());
                assert_eq!(typed(), "4711");

                let path = grind_open::recovery_folder()
                    .unwrap()
                    .with_file_name("typed.fods");
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                *ui.path.borrow_mut() = Some(path.clone());
                ui.app.set_formula(0, Pos::new(0, 1), "=[.A1]*2").unwrap();
                ui.grid.begin_with("4712");
                ui.save();
                while ui.recalculating.get() {
                    glib::MainContext::default().iteration(true);
                }
                while glib::MainContext::default().iteration(false) {}
                assert!(!ui.dirty.get(), "the save is the last word");
                let saved = std::fs::read_to_string(&path).unwrap();
                assert!(saved.contains("\"4712\""));
                assert!(saved.contains("\"9424\""), "with what depends on it");

                ui.grid.begin_with("=SUM(B2");
                ui.save();
                assert!(ui.grid.is_editing(), "what is no formula stays open");
                assert_eq!(ui.confirm_close(), glib::Propagation::Stop);
                assert_eq!(typed(), "4712");
                ui.window.destroy();
            },
        );
    }
}

#[cfg(test)]
mod chrome_tests {
    use super::*;

    /// Every `win.` action a menu model names, found by walking it — no display needed, since
    /// `gio::Menu` is GIO, which is why the menus are built by functions returning one.
    fn targets(model: &gio::MenuModel) -> Vec<String> {
        let mut found = Vec::new();
        for item in 0..model.n_items() {
            if let Some(action) = model
                .item_attribute_value(item, gio::MENU_ATTRIBUTE_ACTION, None)
                .and_then(|value| value.get::<String>())
            {
                found.push(action);
            }
            for link in [gio::MENU_LINK_SECTION, gio::MENU_LINK_SUBMENU] {
                if let Some(child) = model.item_link(item, link) {
                    found.extend(targets(&child));
                }
            }
        }
        found
    }

    /// Every action this window answers to: the verbs, plus the four readings `wire` builds
    /// by hand.
    fn every_action() -> Vec<&'static str> {
        actions()
            .into_iter()
            .map(|verb| verb.name)
            .chain(READINGS.iter().map(|(name, _, _)| *name))
            .chain(TARGETED)
            .collect()
    }

    /// The cell menu's spelling sections name the grid's own `spell.` actions, one section per
    /// word, and the language submenu offers every dictionary and both ends.
    #[test]
    fn the_spelling_menus_reach_the_grids_actions_and_every_dictionary() {
        let model = grid::spelling_menu_model(&[
            ("recieve".to_owned(), vec!["receive".to_owned()]),
            ("teh".to_owned(), Vec::new()),
        ]);
        assert_eq!(model.n_items(), 2, "one section per word");
        assert_eq!(
            targets(&model.upcast()),
            [
                "spell.correct",
                "spell.ignore",
                "spell.add",
                "spell.none",
                "spell.ignore",
                "spell.add"
            ]
        );
        let languages = chrome::spelling_menu_model();
        assert_eq!(
            languages.n_items() as usize,
            grind_spell::Setting::ALL.len()
        );
        assert!(
            targets(&languages.upcast())
                .iter()
                .all(|action| action == "win.spell-language")
        );
    }

    /// A menu item naming an action that does not exist is silent — GTK greys it, so it looks
    /// merely unavailable. This says so, over every menu in the window.
    #[test]
    fn every_menu_item_names_an_action_the_window_has() {
        let known = every_action();
        for (where_, model) in [
            ("the primary menu", primary_menu()),
            ("the View menu", chrome::view_menu_model()),
            ("the sheet tab menu", chrome::tab_menu_model()),
            ("the cell menu", grid::cell_menu_model()),
            ("a column's menu", grid::header_menu_model(true)),
            ("a row's menu", grid::header_menu_model(false)),
        ] {
            for action in targets(&model.upcast()) {
                let name = action.trim_prefix("win.");
                assert!(
                    known.contains(&name),
                    "{where_} points at win.{name}, which no verb declares"
                );
            }
        }
    }

    /// The same for the header bar's buttons, which a missing action greys just as silently.
    #[test]
    fn every_header_button_names_an_action_the_window_has() {
        let known = every_action();
        for (_, action, tooltip) in HEADER_BUTTONS {
            let name = action.trim_prefix("win.");
            assert!(known.contains(&name), "{tooltip} points at {action}");
        }
        assert!(
            HEADER_BUTTONS
                .iter()
                .any(|(_, action, _)| *action == "win.tape"),
            "the scratch calculator has a button"
        );
    }

    /// The surfaces divide the verbs rather than repeat them; the two exceptions mean different
    /// things where they are asked from, and are listed.
    #[test]
    fn a_verb_lives_in_one_menu() {
        let mut seen: Vec<(String, &str)> = Vec::new();
        for (where_, model) in [
            ("the primary menu", primary_menu()),
            ("the View menu", chrome::view_menu_model()),
            ("the sheet tab menu", chrome::tab_menu_model()),
            ("the cell menu", grid::cell_menu_model()),
        ] {
            for action in targets(&model.upcast()) {
                // `names` is the one verb that is both: naming *this range* from the cells,
                // and managing every name from the document menu.
                if action == "win.names" {
                    continue;
                }
                if let Some((_, first)) = seen.iter().find(|(seen, _)| *seen == action) {
                    // A radio group is one action under several targets: one verb, one menu.
                    let targeted = TARGETED.iter().any(|t| action == format!("win.{t}"));
                    if targeted && *first == where_ {
                        continue;
                    }
                    panic!("{action} is in {first} and again in {where_}");
                }
                seen.push((action, where_));
            }
        }
    }

    /// **The growth rule, made mechanical**: every verb is in the palette, which is built from the
    /// table `wire` is, so a feature cannot be added without becoming findable. The one exception
    /// is the command that opens the palette.
    #[test]
    fn every_verb_is_in_the_palette_or_is_the_palette() {
        let listed: Vec<&str> = palette_rows().iter().map(|row| row.name).collect();
        for name in every_action() {
            if TARGETED.contains(&name) {
                assert!(
                    !listed.contains(&name),
                    "{name} needs a target the palette cannot give"
                );
                continue;
            }
            if name == "palette" {
                assert!(
                    !listed.contains(&name),
                    "the palette must not offer to open itself"
                );
                continue;
            }
            assert!(
                listed.contains(&name),
                "win.{name} is a verb this window has and the palette does not offer — \
                 give it a title in `actions()`, or say here why it has none"
            );
        }
    }

    /// One action, one row. Two verbs sharing a name is one shadowing the other at
    /// `add_action`, and the loser simply never runs.
    #[test]
    fn no_two_verbs_share_a_name() {
        let mut names = every_action();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "a duplicate action name");
    }

    /// A reading is wired by hand, so it must not also be in `actions()` — `add_action` would
    /// replace the stateful one with a plain verb and the check marks would stop working.
    #[test]
    fn a_reading_is_never_also_a_plain_verb() {
        let verbs: Vec<&str> = actions().into_iter().map(|verb| verb.name).collect();
        for (name, _, _) in READINGS {
            assert!(
                !verbs.contains(&name),
                "{name} is both a reading and a verb"
            );
        }
    }

    /// Every verb a person can find is one they can read. A title with no group would sort
    /// into a palette section that does not exist.
    #[test]
    fn every_findable_verb_says_what_it_is_and_what_it_is_about() {
        for verb in actions() {
            if verb.title.is_empty() {
                continue;
            }
            assert!(!verb.group.is_empty(), "{} has no group", verb.name);
            // Sentence case with the shell's own capitals, never a trailing full stop: these
            // are labels, and a label that ends in a stop reads as a sentence cut short.
            assert!(
                !verb.title.ends_with('.'),
                "{}'s title ends in a stop: {:?}",
                verb.name,
                verb.title
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use grind_sheet::{Calculation, Pos};

    fn calc(formula: &str, functions: &[&str]) -> Calculation {
        Calculation {
            sheet: 0,
            sheet_name: "Sheet1".to_owned(),
            pos: Pos::new(0, 0),
            formula: formula.to_owned(),
            value: "1".to_owned(),
            functions: functions.iter().map(|f| (*f).to_owned()).collect(),
        }
    }

    #[test]
    fn the_summary_counts_the_cells_and_names_the_functions() {
        let found = [
            calc("=SUM(A1:A9)", &["SUM"]),
            calc("=ROUND(SUM(B1:B9);2)", &["ROUND", "SUM"]),
        ];
        assert_eq!(super::tally(&found), "2 calculations — SUM ×2, ROUND ×1");
        // Arithmetic is a calculation with no functions in it, and one is not "1 calculations".
        assert_eq!(super::tally(&found[..1]), "1 calculation — SUM ×1");
        assert_eq!(super::tally(&[calc("=A1/2", &[])]), "1 calculation");
        assert!(super::tally(&[]).starts_with("Nothing here is calculated"));
    }

    #[test]
    fn a_row_reads_in_the_friendly_spelling_when_there_is_one() {
        assert_eq!(
            super::headline(&calc("=ROUND(A1;2)", &["ROUND"])),
            "Round(Value: A1, Digits: 2)"
        );
        // A formula that will not parse is shown exactly as it is stored.
        assert_eq!(super::headline(&calc("=SUM(", &[])), "=SUM(");
    }

    /// `doc/flat-first.md`, at the one keystroke that matters: the name a Save As dialog offers
    /// for a document that has never been saved. A document that already has a path keeps it,
    /// so nothing is ever converted behind somebody's back.
    #[test]
    fn an_unnamed_document_is_offered_the_extension_of_the_form_chosen() {
        use super::{Form, save_name};
        use std::path::Path;
        assert_eq!(save_name(None, None, Form::Flat), "Untitled.fods");
        assert_eq!(save_name(None, None, Form::Package), "Untitled.ods");
        assert_eq!(
            save_name(None, Some("costs.fods"), Form::Package),
            "costs.ods"
        );
        let named = Some(Path::new("/tmp/book.fods"));
        assert_eq!(
            save_name(named, Some("costs.fods"), Form::Package),
            "book.fods"
        );
        assert_eq!(
            save_name(Some(Path::new("/tmp/book.ods")), None, Form::Flat),
            "book.ods"
        );
    }
}
