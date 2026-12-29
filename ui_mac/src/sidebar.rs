// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The sidebar: *where you can go* (decision 3) — sheets, defined names and Problems for a
//! spreadsheet; outline, bookmarks and Problems for a page. An `NSSplitViewController` whose first
//! item is the platform's sidebar — collapsed and restored by View ▸ Show Sidebar (⌃⌘S,
//! `toggleSidebar:`) with nothing here answering — holding one source-list table; the second is
//! the document. What the rows are is `places.rs`'s; this is the one list over them, through
//! [`Places`]. A section heading is an unselectable group row, and any other row goes where it
//! says.
//!
//! The rows are re-read when the document changes, not when the cursor moves, and only once changes
//! pause ([`SETTLE`]). Problems is `grind lint` over the whole document, which can take as long as a
//! recalculation: a worker finds them, and the list shows those found before until it has.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use grind_core::lint::{Options, Report};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSControlTextEditingDelegate, NSDragOperation, NSDraggingInfo, NSMenu, NSMenuDelegate,
    NSMenuItem, NSPasteboardItem, NSPasteboardWriting, NSScrollView, NSSplitViewController,
    NSSplitViewItem, NSTableColumn, NSTableView, NSTableViewDataSource, NSTableViewDelegate,
    NSTableViewDropOperation, NSTableViewStyle, NSView, NSViewController,
};
use objc2_foundation::{
    NSArray, NSIndexSet, NSInteger, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect,
    NSSize, NSString, NSTimer,
};

use crate::grid_view::Pane;
use crate::notice;
use crate::page_view::TextPane;
use crate::places::{self, Go, NameVerb, Row};

/// The sidebar's width when it first opens.
const WIDTH: f64 = 200.0;

/// How long changes must pause before the rows are read again, in seconds.
const SETTLE: f64 = 0.25;

/// How often to look whether the worker has found the problems, in seconds.
const LOOK: f64 = 0.03;

/// A document's problems, found on whatever thread it is called on.
type Check = Box<dyn FnOnce() -> Report + Send>;

/// What the sidebar lists and where its rows go — both panes answer it.
pub trait Places {
    /// The rows, with the problems of `report`.
    fn rows(&self, report: &Report) -> Vec<Row>;
    /// The search for the problems of the document as it is now.
    fn check(&self) -> Check;
    fn go(&self, go: &Go);
    /// The row that says where the document is — the sheet showing — kept selected.
    fn here(&self, rows: &[Row]) -> Option<usize>;
    /// Call `listener` whenever the rows may have changed.
    fn watch(&self, listener: Box<dyn Fn()>);
    /// A defined name's context menu chose `verb` for `name` — a spreadsheet's only.
    fn name_verb(&self, _verb: NameVerb, _name: &str, _mtm: MainThreadMarker) {}
    /// A sheet's row dragged to another place: the sheet moves there. Answers whether it did.
    fn move_sheet(&self, _from: usize, _to: usize) -> bool {
        false
    }
    /// A heading's row dropped on another's: its section moves there (`App::move_section`). Both
    /// are outline addresses. Answers whether it did.
    fn move_section(&self, _from: &str, _onto: &str) -> bool {
        false
    }
}

/// What a dragged heading row carries: its outline address (`§2.1`).
fn heading_type() -> Retained<NSString> {
    NSString::from_str(&format!("{}.heading", crate::plist::BUNDLE_ID))
}

/// A row's outline address, when it is a heading's.
fn heading_of(row: &Row) -> Option<&str> {
    match &row.go {
        Some(Go::Address(address)) if address.starts_with('\u{a7}') => Some(address),
        _ => None,
    }
}

/// What a dragged sheet row carries: its sheet's index, as text, under a type only this list
/// reads.
fn sheet_type() -> Retained<NSString> {
    NSString::from_str(&format!("{}.sheet", crate::plist::BUNDLE_ID))
}

/// What the list holds.
pub struct List {
    places: Rc<dyn Places>,
    rows: RefCell<Vec<Row>>,
    table: RefCell<Option<Weak<NSTableView>>>,
    /// A selection the list is making itself, which is not a choice to act on.
    quiet: Cell<bool>,
    /// The name the context menu was opened on.
    menu_name: RefCell<Option<String>>,
    /// The refresh waiting for changes to pause.
    pending: RefCell<Option<Retained<NSTimer>>>,
    /// The problems last found.
    report: RefCell<Report>,
    /// Where the worker looking for problems answers.
    checking: RefCell<Option<Receiver<Report>>>,
    /// The document changed since that worker started.
    again: Cell<bool>,
}

// SAFETY: `NSObject` is the real superclass, each `#[unsafe(method)]` below has the Rust types of
// its selector's Objective-C signature, and each delegate method is the protocol's own.
define_class!(
    /// The sidebar's data source and delegate.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindSidebar"]
    #[ivars = List]
    pub struct Sidebar;

    unsafe impl NSObjectProtocol for Sidebar {}

    unsafe impl NSTableViewDataSource for Sidebar {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
            self.ivars().rows.borrow().len() as NSInteger
        }

        #[unsafe(method_id(tableView:objectValueForTableColumn:row:))]
        fn value(
            &self,
            _table: &NSTableView,
            _column: Option<&NSTableColumn>,
            row: NSInteger,
        ) -> Option<Retained<AnyObject>> {
            self.title(row)
        }

        /// A sheet's row can be picked up; nothing else in the list can.
        #[unsafe(method_id(tableView:pasteboardWriterForRow:))]
        fn writer_for_row(
            &self,
            _table: &NSTableView,
            row: NSInteger,
        ) -> Option<Retained<ProtocolObject<dyn NSPasteboardWriting>>> {
            self.writer(row)
        }

        /// A sheet is dropped between rows, above the sheet it goes before.
        #[unsafe(method(tableView:validateDrop:proposedRow:proposedDropOperation:))]
        fn validate_drop(
            &self,
            table: &NSTableView,
            info: &ProtocolObject<dyn NSDraggingInfo>,
            row: NSInteger,
            _operation: NSTableViewDropOperation,
        ) -> NSDragOperation {
            if self.section_drop(info, row).is_some() {
                table.setDropRow_dropOperation(row, NSTableViewDropOperation::On);
                return NSDragOperation::Move;
            }
            if self.drop_place(info, row).is_none() {
                return NSDragOperation::None;
            }
            table.setDropRow_dropOperation(row, NSTableViewDropOperation::Above);
            NSDragOperation::Move
        }

        #[unsafe(method(tableView:acceptDrop:row:dropOperation:))]
        fn accept_drop(
            &self,
            _table: &NSTableView,
            info: &ProtocolObject<dyn NSDraggingInfo>,
            row: NSInteger,
            _operation: NSTableViewDropOperation,
        ) -> bool {
            match self.section_drop(info, row) {
                Some((from, onto)) => self.ivars().places.move_section(&from, &onto),
                None => self
                    .drop_place(info, row)
                    .is_some_and(|(from, to)| self.ivars().places.move_sheet(from, to)),
            }
        }
    }

    unsafe impl NSControlTextEditingDelegate for Sidebar {}

    unsafe impl NSMenuDelegate for Sidebar {
        /// The context menu, rebuilt for the row it was opened on: a defined name's verbs, or
        /// nothing — an empty menu is not shown.
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            self.fill_menu(menu);
        }
    }

    unsafe impl NSTableViewDelegate for Sidebar {
        #[unsafe(method(tableView:isGroupRow:))]
        fn is_group_row(&self, _table: &NSTableView, row: NSInteger) -> bool {
            self.row(row).is_some_and(|row| row.is_heading())
        }

        #[unsafe(method(tableView:shouldSelectRow:))]
        fn should_select_row(&self, _table: &NSTableView, row: NSInteger) -> bool {
            self.row(row).is_some_and(|row| !row.is_heading())
        }

        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selection_did_change(&self, notification: &NSNotification) {
            self.chosen(notification);
        }
    }

    impl Sidebar {
        #[unsafe(method(refreshSettled:))]
        fn refresh_settled(&self, _timer: &NSTimer) {
            self.ivars().pending.borrow_mut().take();
            // Values about to be recalculated are not problems.
            if crate::recalculating::running() {
                self.refresh_soon();
            } else {
                self.refresh();
            }
        }

        #[unsafe(method(checked:))]
        fn checked(&self, timer: &NSTimer) {
            self.take_report(timer);
        }

        #[unsafe(method(nameVerb:))]
        fn name_verb_chosen(&self, sender: &NSMenuItem) {
            self.name_verb(sender.tag());
        }
    }
);

impl Sidebar {
    fn fill_menu(&self, menu: &NSMenu) {
        menu.removeAllItems();
        let list = self.ivars();
        let clicked = list
            .table
            .borrow()
            .as_ref()
            .and_then(Weak::load)
            .map_or(-1, |table| table.clickedRow());
        let name = self.row(clicked).and_then(|row| row.name);
        let Some(name) = name else {
            *list.menu_name.borrow_mut() = None;
            return;
        };
        *list.menu_name.borrow_mut() = Some(name);
        let mtm = self.mtm();
        for (tag, verb) in NameVerb::ALL.iter().enumerate() {
            // SAFETY: an item made with its title, this list's own action and no key.
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(verb.title()),
                    Some(sel!(nameVerb:)),
                    &NSString::from_str(""),
                )
            };
            // SAFETY: the list outlives the table and so the menu.
            unsafe { item.setTarget(Some(self)) };
            item.setTag(tag as isize);
            if *verb == NameVerb::Delete {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
            }
            menu.addItem(&item);
        }
    }

    fn name_verb(&self, tag: isize) {
        let list = self.ivars();
        let Some(verb) = usize::try_from(tag)
            .ok()
            .and_then(|at| NameVerb::ALL.get(at))
        else {
            return;
        };
        let Some(name) = list.menu_name.borrow().clone() else {
            return;
        };
        list.places.name_verb(*verb, &name, self.mtm());
    }

    fn writer(&self, row: NSInteger) -> Option<Retained<ProtocolObject<dyn NSPasteboardWriting>>> {
        let row = self.row(row)?;
        let item = NSPasteboardItem::new();
        if let Some(address) = heading_of(&row) {
            item.setString_forType(&NSString::from_str(address), &heading_type());
            return Some(ProtocolObject::from_retained(item));
        }
        let Some(Go::Sheet(sheet)) = row.go else {
            return None;
        };
        item.setString_forType(&NSString::from_str(&sheet.to_string()), &sheet_type());
        Some(ProtocolObject::from_retained(item))
    }

    /// The heading a drag carries and the one at `row` it would be dropped on.
    fn section_drop(
        &self,
        info: &ProtocolObject<dyn NSDraggingInfo>,
        row: NSInteger,
    ) -> Option<(String, String)> {
        let from = info
            .draggingPasteboard()
            .stringForType(&heading_type())?
            .to_string();
        let onto = heading_of(&self.row(row)?)?.to_owned();
        (from != onto).then_some((from, onto))
    }

    /// The sheet a drag carries and where it would go dropped above `row`.
    fn drop_place(
        &self,
        info: &ProtocolObject<dyn NSDraggingInfo>,
        row: NSInteger,
    ) -> Option<(usize, usize)> {
        let carried = info.draggingPasteboard().stringForType(&sheet_type())?;
        let from: usize = carried.to_string().parse().ok()?;
        let to = places::drop_place(
            &self.ivars().rows.borrow(),
            from,
            usize::try_from(row).ok()?,
        )?;
        Some((from, to))
    }

    fn row(&self, row: NSInteger) -> Option<Row> {
        let at = usize::try_from(row).ok()?;
        self.ivars().rows.borrow().get(at).cloned()
    }

    fn title(&self, row: NSInteger) -> Option<Retained<AnyObject>> {
        let row = self.row(row)?;
        Some(NSString::from_str(&row.title).into_super().into())
    }

    fn chosen(&self, notification: &NSNotification) {
        if self.ivars().quiet.get() {
            return;
        }
        let row = notification
            .object()
            .and_then(|object| object.downcast::<NSTableView>().ok())
            .map_or(-1, |table| table.selectedRow());
        if let Some(go) = self.row(row).and_then(|row| row.go) {
            self.ivars().places.go(&go);
        }
    }

    /// Choose the first row whose title holds `text`, as a click would — what a drive's
    /// `sidebar` step does.
    pub fn choose(&self, text: &str) -> Result<(), String> {
        let at = self
            .ivars()
            .rows
            .borrow()
            .iter()
            .position(|row| !row.is_heading() && row.title.contains(text))
            .ok_or_else(|| format!("no sidebar row says {text}"))?;
        let table = self
            .ivars()
            .table
            .borrow()
            .as_ref()
            .and_then(Weak::load)
            .ok_or("the sidebar has no table")?;
        // Selecting a row posts the same notification a click does, which goes where it says.
        table.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(at), false);
        Ok(())
    }

    /// Read the rows again once changes have paused for [`SETTLE`] — each change starts the wait
    /// over.
    pub fn refresh_soon(&self) {
        if let Some(timer) = self.ivars().pending.borrow_mut().take() {
            timer.invalidate();
        }
        // SAFETY: `refreshSettled:` is this list's own method, taking the timer; the timer holds
        // the list only until it fires or the next change invalidates it.
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                SETTLE,
                self,
                sel!(refreshSettled:),
                None,
                false,
            )
        };
        *self.ivars().pending.borrow_mut() = Some(timer);
    }

    /// Read the rows again, and have a worker look for problems.
    pub fn refresh(&self) {
        self.show();
        let list = self.ivars();
        if list.checking.borrow().is_some() {
            list.again.set(true);
            return;
        }
        let (send, answer) = channel();
        let check = list.places.check();
        let worker = std::thread::Builder::new()
            .name("checking".to_owned())
            .stack_size(grind_open::READER_STACK)
            // Nobody is listening when the window has closed.
            .spawn(move || drop(send.send(check())));
        if worker.is_err() {
            return;
        }
        list.checking.replace(Some(answer));
        // SAFETY: `checked:` is this list's own method, taking the timer; the timer holds the
        // list only until the worker has answered.
        unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                LOOK,
                self,
                sel!(checked:),
                None,
                true,
            )
        };
    }

    /// Show the problems the worker found, once it has, and look again if the document changed.
    fn take_report(&self, timer: &NSTimer) {
        let list = self.ivars();
        let answer = match list.checking.borrow().as_ref().map(Receiver::try_recv) {
            Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(report)) => Some(report),
            Some(Err(TryRecvError::Disconnected)) | None => None,
        };
        timer.invalidate();
        list.checking.replace(None);
        if let Some(report) = answer {
            list.report.replace(report);
            self.show();
        }
        if list.again.take() {
            self.refresh();
        }
    }

    /// Show the rows as they are now, and keep the row that says where the document is selected.
    fn show(&self) {
        let list = self.ivars();
        let rows = list.places.rows(&list.report.borrow());
        let here = list.places.here(&rows);
        let changed = list.rows.replace(rows) != *list.rows.borrow();
        let Some(table) = list.table.borrow().as_ref().and_then(Weak::load) else {
            return;
        };
        list.quiet.set(true);
        if changed {
            table.reloadData();
        }
        match here {
            Some(at) => table
                .selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(at), false),
            // SAFETY: a nil sender is what a programmatic deselection passes.
            None => unsafe { table.deselectAll(None) },
        }
        list.quiet.set(false);
    }
}

impl Places for Pane {
    fn check(&self) -> Check {
        let lint = self.app.lint_apart();
        Box::new(move || lint(&Options::default()))
    }

    fn rows(&self, report: &Report) -> Vec<Row> {
        let traced = self.trace.get().zip(self.traced());
        places::sheet(
            &self.app,
            report,
            self.calculations.borrow().as_deref(),
            traced.as_ref().map(|(at, found)| (*at, found)),
        )
    }

    fn go(&self, go: &Go) {
        match go {
            Go::Sheet(sheet) => self.show_sheet(*sheet),
            Go::Address(address) => {
                if let Some((sheet, selection)) =
                    places::cells(&self.app, self.sheet.get(), address)
                {
                    self.show_sheet(sheet);
                    self.select(selection);
                    self.focus_grid();
                }
            }
        }
    }

    fn here(&self, rows: &[Row]) -> Option<usize> {
        let showing = Go::Sheet(self.sheet.get());
        rows.iter()
            .position(|row| row.go.as_ref() == Some(&showing))
    }

    fn watch(&self, listener: Box<dyn Fn()>) {
        self.listen_document(listener);
    }

    fn name_verb(&self, verb: NameVerb, name: &str, mtm: MainThreadMarker) {
        self.act_on_name(verb, name, mtm);
    }

    fn move_sheet(&self, from: usize, to: usize) -> bool {
        match self.app.move_sheet(from, to) {
            Ok(()) => {
                self.show_sheet(to);
                true
            }
            Err(error) => {
                self.say(Some((&error.to_string(), None)));
                false
            }
        }
    }
}

impl Places for TextPane {
    fn check(&self) -> Check {
        // Spelling as well, in the document's own language (`doc/spelling.md`): the page draws
        // no underlines yet, and Problems is where the words show up instead.
        grind_spell::ensure(&self.app);
        let lint = self.app.lint_apart();
        Box::new(move || lint(&Options::default()))
    }

    fn rows(&self, report: &Report) -> Vec<Row> {
        places::text(&self.app, report)
    }

    fn go(&self, go: &Go) {
        let Go::Address(address) = go else { return };
        if let Some(caret) = places::caret(&self.app, address) {
            self.go_to(caret);
        }
    }

    fn here(&self, _rows: &[Row]) -> Option<usize> {
        None
    }

    fn move_section(&self, from: &str, onto: &str) -> bool {
        let block = |address| places::caret(&self.app, address).map(|caret| caret.block);
        let (Some(from), Some(onto)) = (block(from), block(onto)) else {
            return false;
        };
        match self.app.move_section(from, onto) {
            Ok(moved) => {
                self.go_to(grind_text::Caret {
                    block: moved.start,
                    offset: 0,
                });
                true
            }
            Err(_) => false,
        }
    }

    fn watch(&self, listener: Box<dyn Fn()>) {
        self.listen_document(listener);
    }
}

impl Pane {
    /// The showing sheet's name.
    pub fn sheet_name(&self) -> String {
        self.app.sheet_name(self.sheet.get()).unwrap_or_default()
    }

    /// Insert ▸ Sheet: a sheet after the last, under the first free `SheetN`, shown.
    pub fn add_sheet(&self) {
        match self.app.add_sheet(&self.app.fresh_sheet_name()) {
            Ok(index) => self.show_sheet(index),
            Err(error) => self.say(Some((&error.to_string(), None))),
        }
    }

    /// Format ▸ Rename Sheet…: every reference that named the sheet follows it, and the banner
    /// says how many did — one ⌘Z takes the whole rename back.
    pub fn rename_sheet(&self, name: &str) {
        match self.app.rename_sheet(self.sheet.get(), name) {
            Ok(0) => self.say(None),
            Ok(count) => self.say(Some((&notice::references_renamed(count), None))),
            // The core's own sentence — an empty name, a duplicate — not a second copy of the
            // rule.
            Err(error) => self.say(Some((&error.to_string(), None))),
        }
    }

    /// Edit ▸ Delete Sheet. The last sheet stays, and the banner says why.
    pub fn delete_sheet(&self) {
        if self.app.sheet_count() <= 1 {
            self.say(Some((&notice::last_sheet(), None)));
            return;
        }
        if let Err(error) = self.app.remove_sheet(self.sheet.get()) {
            self.say(Some((&error.to_string(), None)));
        }
    }
}

fn rect(w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h))
}

/// The inspector's narrowest, in points: room for a label and a pop-up beside each other.
const INSPECTOR_WIDTH: f64 = 240.0;

/// `content` with the sidebar before it, listing `places`, and two inspectors after it — the
/// inspector, open, and the source pane, collapsed — as a split view controller for the window's
/// content. Also the sidebar's list, which the caller keeps, since the table holds its data
/// source weakly, and the two trailing items, which View ▸ Show Inspector and Show Source open
/// and close.
pub fn split(
    places: Rc<dyn Places>,
    content: &NSView,
    inspector: &NSView,
    trailing: &NSView,
    height: f64,
    mtm: MainThreadMarker,
) -> (
    Retained<NSSplitViewController>,
    Retained<Sidebar>,
    Retained<NSSplitViewItem>,
    Retained<NSSplitViewItem>,
) {
    let list: Retained<Sidebar> = {
        let this = Sidebar::alloc(mtm).set_ivars(List {
            places: places.clone(),
            rows: RefCell::new(Vec::new()),
            table: RefCell::new(None),
            quiet: Cell::new(false),
            menu_name: RefCell::new(None),
            pending: RefCell::new(None),
            report: RefCell::new(Report::default()),
            checking: RefCell::new(None),
            again: Cell::new(false),
        });
        // SAFETY: `init` is `NSObject`'s designated initialiser.
        unsafe { msg_send![super(this), init] }
    };
    let table = NSTableView::initWithFrame(NSTableView::alloc(mtm), rect(WIDTH, height));
    let column =
        NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &NSString::from_str("place"));
    table.addTableColumn(&column);
    table.setHeaderView(None);
    table.setStyle(NSTableViewStyle::SourceList);
    table.registerForDraggedTypes(&NSArray::from_retained_slice(&[
        sheet_type(),
        heading_type(),
    ]));
    // SAFETY: the list answers both protocols' methods it declares, and outlives the table —
    // the caller keeps it for as long as the window lives.
    unsafe {
        table.setDataSource(Some(ProtocolObject::from_ref(&*list)));
        table.setDelegate(Some(ProtocolObject::from_ref(&*list)));
    }
    *list.ivars().table.borrow_mut() = Some(Weak::from_retained(&table));
    // A context menu filled in for whichever row it opens on (`menuNeedsUpdate:`).
    let menu = NSMenu::new(mtm);
    menu.setDelegate(Some(ProtocolObject::from_ref(&*list)));
    // SAFETY: the menu is a plain one, and the table keeps it.
    unsafe { table.setMenu(Some(&menu)) };
    let weak = Weak::from_retained(&list);
    places.watch(Box::new(move || {
        if let Some(list) = weak.load() {
            list.refresh_soon();
        }
    }));
    list.show();
    // Not with the window still to be drawn: the check begins with a copy of the document.
    list.refresh_soon();

    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(WIDTH, height));
    scroll.setDocumentView(Some(&table));
    scroll.setHasVerticalScroller(true);

    let sidebar = NSViewController::new(mtm);
    sidebar.setView(&scroll);
    let main = NSViewController::new(mtm);
    main.setView(content);

    let inspecting = NSViewController::new(mtm);
    inspecting.setView(inspector);
    let inspector = NSSplitViewItem::inspectorWithViewController(&inspecting);
    inspector.setCanCollapse(true);
    inspector.setMinimumThickness(INSPECTOR_WIDTH);

    let code = NSViewController::new(mtm);
    code.setView(trailing);
    let source = NSSplitViewItem::inspectorWithViewController(&code);
    source.setCanCollapse(true);
    source.setCollapsed(true);

    let split = NSSplitViewController::new(mtm);
    split.addSplitViewItem(&NSSplitViewItem::sidebarWithViewController(&sidebar));
    split.addSplitViewItem(&NSSplitViewItem::splitViewItemWithViewController(&main));
    split.addSplitViewItem(&inspector);
    split.addSplitViewItem(&source);
    (split, list, inspector, source)
}
