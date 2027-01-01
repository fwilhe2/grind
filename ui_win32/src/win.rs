// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The window: its class, its procedure, and the loop that pumps it.
//!
//! **Windows only, and the only file in this crate that holds state.** Everything it decides is
//! decided somewhere portable — `sheet/geom.rs` where a cell is, `sheet/draw.rs` what it looks
//! like, `theme.rs` its colour — so this file translates Windows' messages into those answers,
//! and where the window's state lives.
//!
//! ## The window's state
//!
//! A window procedure is a C callback with an `HWND` and no context, and the process has one
//! window, so its [`Pane`] lives in a thread-local [`RefCell`]: put there in `WM_NCCREATE`, taken
//! out in `WM_NCDESTROY`, the *last* message a window gets, and reached in between only through
//! [`with_pane`]. **A message is never dispatched re-entrantly while the borrow is live**
//! (decision 7): each handler borrows for one message, and `dialog.rs`'s modals run nested
//! message loops, so a handler opening one borrows **on each side of the call and never across
//! it** — [`sheet_rename`] is the shape: one [`with_sheet`] to read, the prompt, a *fresh*
//! [`with_sheet`] to apply. The `RefCell` checks the rule rather than trusting it, and a call
//! Windows answers by sending a message straight back waits for [`after_borrow`].
//!
//! ## Editing state
//!
//! * a **mode** ([`crate::sheet::state::Mode`]) — Ready, Enter or Edit — stored here because the
//!   next keystroke depends on it;
//! * a child `EDIT` holding the in-progress text — a widget holding a keystroke, never the
//!   document (decision 2): emptied into `App::enter` and hidden again;
//! * a **dirty flag**, which the core does not have, set by an [`grind_core::Observer`] posting
//!   [`WM_DOC_CHANGED`], so undo, redo and a recalculation mark the document modified with no
//!   handler remembering to (rule 3).

#![cfg(windows)]

use grind_core::{said, said_keys, tr, tr_n};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, EndPaint, HDC, InvalidateRect, OPAQUE, PAINTSTRUCT, ScreenToClient,
    SetBkColor, SetBkMode, SetTextColor, UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CS_DBLCLKS, CW_USEDEFAULT, CheckMenuItem, CreateMenu, CreatePopupMenu,
    CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, DispatchMessageW, EN_CHANGE,
    EN_KILLFOCUS, ES_AUTOHSCROLL, GetCursorPos, GetMessageW, GetParent, GetWindowTextLengthW,
    GetWindowTextW, HMENU, IDC_ARROW, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE,
    IDC_SIZEWE, KillTimer, LoadCursorW, LoadIconW, MF_BYCOMMAND, MF_CHECKED, MF_GRAYED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, MoveWindow, PM_REMOVE, PeekMessageW, PostMessageW,
    PostQuitMessage, RegisterClassW, SB_BOTTOM, SB_HORZ, SB_LINEDOWN, SB_LINEUP, SB_PAGEDOWN,
    SB_PAGEUP, SB_THUMBPOSITION, SB_THUMBTRACK, SB_TOP, SB_VERT, SCROLLINFO, SCROLLINFO_MASK,
    SIF_PAGE, SIF_POS, SIF_RANGE, SPI_GETWHEELSCROLLLINES, SW_HIDE, SW_MAXIMIZE, SW_SHOW,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetCursor, SetTimer,
    SetWindowPos, SetWindowTextW, ShowWindow, SystemParametersInfoW, TPM_LEFTBUTTON, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenuEx, TranslateMessage, WHEEL_DELTA, WM_APP, WM_CHAR, WM_CLOSE,
    WM_COMMAND, WM_CONTEXTMENU, WM_CREATE, WM_CTLCOLOREDIT, WM_DESTROY, WM_DPICHANGED,
    WM_DROPFILES, WM_ENDSESSION, WM_ERASEBKGND, WM_GETOBJECT, WM_HSCROLL, WM_IME_COMPOSITION,
    WM_IME_ENDCOMPOSITION, WM_IME_SETCONTEXT, WM_IME_STARTCOMPOSITION, WM_INITMENUPOPUP,
    WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MENUSELECT,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_SETCURSOR, WM_SETFOCUS,
    WM_SETFONT, WM_SETTINGCHANGE, WM_SIZE, WM_SYSKEYDOWN, WM_TIMER, WM_VSCROLL, WNDCLASSW,
    WS_CHILD, WS_HSCROLL, WS_OVERLAPPEDWINDOW, WS_VSCROLL,
};
// Focus and mouse capture are Windows' input API rather than its window-management one, which
// is where its own metadata puts them.
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, VK_CONTROL, VK_MENU, VK_SHIFT, VkKeyScanW,
};
// An IME's composition: read and set in the text pane's line, its candidate list placed at the
// caret, and cancelled when a click moves the caret away.
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_CANDIDATEPOS, CFS_POINT, COMPOSITIONFORM, CPS_CANCEL, GCS_COMPSTR,
    GCS_CURSORPOS, GCS_RESULTSTR, IME_COMPOSITION_STRING, ISC_SHOWUICOMPOSITIONWINDOW,
    ImmGetCompositionStringW, ImmGetContext, ImmNotifyIME, ImmReleaseContext,
    ImmSetCandidateWindow, ImmSetCompositionWindow, NI_COMPOSITIONSTR,
};
// The caret API — a system caret's whole vocabulary — and the text pane's is Win32's real
// object rather than a drawn rectangle since `place_system_caret`.
use windows::Win32::UI::WindowsAndMessaging::{
    CreateCaret, DestroyCaret, HideCaret, SetCaretPos, ShowCaret,
};
// `SetScrollInfo` lives in the Controls namespace in Windows' own metadata, which is where the
// scrollbar API has always been. It is *not* a Common Controls v6 class and needs no manifest —
// `doc/windows-shell.md`'s rejection of a v6 toolbar does not reach it.
use windows::Win32::UI::Controls::{EM_GETSEL, EM_REPLACESEL, EM_SETSEL, SetScrollInfo};
use windows::core::PCWSTR;

use crate::clipboard;
use crate::code;
use crate::commandbar::{self, Target};
use crate::dialog::{self, Answer, Com};
use crate::gdi::{self, BackBuffer, Brush, Dib, Font};
use crate::menu::{self, Command, Item};
use crate::menubar;
use crate::notice;
use crate::opening;
use crate::problems;
use crate::recalculating;
use crate::recovery::{self, Recovery};
use crate::sheet::assist;
use crate::sheet::bar;
use crate::sheet::currency;
use crate::sheet::draw::{self, FormatStrip, Frame};
use crate::sheet::format;
use crate::sheet::geom::{Edge, GridGeom, Hit, MAX_COLS, MAX_ROWS, Rect, Sizes, mm_to_px, scale};
use crate::sheet::keymap::{self, Dir, Selection};
use crate::sheet::measure;
use crate::sheet::state::{self, Outcome, Seed};
use crate::sheet::status;
use crate::surrogate;
use crate::text;
use crate::text::geom::Page;
use crate::theme::{self, Mode, Theme};
use crate::welcome;
use grind_core::DocumentKind;
use grind_sheet::clip;
use grind_sheet::{App, BarChoice, Pos, RecalcMode, TableOptions, a1, csv, find};
use grind_text::caret::{Editor, Intent, Unit};
use grind_text::table_look::Axis;
use grind_text::{Caret, markdown};
use windows::Win32::UI::WindowsAndMessaging::{
    HTMENU, SC_KEYMENU, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCHITTEST, WM_NCLBUTTONDOWN,
    WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_NCPAINT, WM_SYSCOMMAND,
};

/// The display name, which is not the file name (`doc/windows-shell.md`, decision 1).
const APP_NAME: &str = "Grind";
/// The icon's number in `grind.rc`.
const ICON: usize = 1;
const CLASS_NAME: &str = "GrindWindowClass";

/// The face everything in this window is drawn in, **asked for rather than assumed**
/// (`gdi::ui_face`): *Segoe UI Variable Text* on Windows 11, Segoe UI on Windows 10, probed with
/// `EnumFontFamiliesExW` since GDI substitutes rather than fails. Under Wine neither is usually
/// installed, and GDI's substitute is what every screenshot there shows.
fn face() -> &'static str {
    gdi::ui_face()
}

/// The two child `EDIT`s, one id each — `WM_COMMAND`'s low word is how a notification says
/// which child it came from. Both are below [`menu::FIRST_ID`], which is what keeps a control's
/// notification and a menu item's click apart in the one message Win32 uses for both.
const ID_NAME_BOX: usize = 1;
const ID_EDITOR: usize = 2;

/// "A key went to one of our child controls", sent by the message loop. Enter, Escape, Tab and the
/// arrows never reach a child `EDIT`'s parent — the control swallows them — so the pump in [`run`]
/// relays them, the standard answer for a window with no dialog manager, and cheaper than a
/// subclass (a second procedure and lifetime). The reply makes it a question: non-zero for a key the shell
/// claimed, zero for one the control should handle.
const WM_CHILD_KEY: u32 = WM_APP + 1;

/// "The document changed", posted by [`Changed`].
const WM_DOC_CHANGED: u32 = WM_APP + 2;

/// The frame `--render-to` draws, in pixels at 96 dpi — fixed, since a size that could differ
/// between two runs would show up as a drawing change.
const RENDER_W: i32 = 1280;
const RENDER_H: i32 = 800;

/// Everything the window owns, reached through [`with_pane`]. **One binary, both document
/// types** (decision 1): which pane a window is comes from [`grind_core::kind()`] reading the
/// file's bytes, and every message below belongs to one pane — [`with_sheet`], [`with_text`] — or
/// is answered for all here. The arms keep their own path, theme and dirty flag rather than a
/// shared header. A pane is boxed because the arms differ greatly in size.
enum Pane {
    Sheet(Box<Sheet>),
    Text(Box<Text>),
    /// **No document at all** — the welcome screen (`crate::welcome`) a window opened with no file
    /// shows. A third arm rather than an empty spreadsheet: a `Pane` says what the window *is*.
    /// Every handler asking `with_sheet`/`with_text` already gets `None` for the wrong pane, so
    /// the arm cost nothing there.
    Welcome(Box<Welcome>),
}

impl Pane {
    fn sheet_mut(&mut self) -> Option<&mut Sheet> {
        match self {
            Pane::Sheet(sheet) => Some(sheet),
            _ => None,
        }
    }

    fn text_mut(&mut self) -> Option<&mut Text> {
        match self {
            Pane::Text(text) => Some(text),
            _ => None,
        }
    }

    fn welcome_mut(&mut self) -> Option<&mut Welcome> {
        match self {
            Pane::Welcome(welcome) => Some(welcome),
            _ => None,
        }
    }

    /// The pending `WM_CHAR` high surrogate, whichever pane this is — `typed_char`'s slot,
    /// reached through `Pane` rather than `with_sheet`/`with_text` because a supplementary-plane
    /// character can arrive whether the window is showing a grid or a document.
    fn surrogate_mut(&mut self) -> &mut Option<u16> {
        match self {
            Pane::Sheet(sheet) => &mut sheet.surrogate,
            Pane::Text(text) => &mut text.surrogate,
            // The welcome screen takes no text at all, so nothing is ever left half-arrived on it.
            Pane::Welcome(welcome) => &mut welcome.surrogate,
        }
    }

    fn theme(&self) -> Theme {
        match self {
            Pane::Sheet(sheet) => sheet.theme,
            Pane::Text(text) => text.theme,
            Pane::Welcome(welcome) => welcome.theme,
        }
    }

    /// Re-read the theme and throw away everything that was made in the old palette.
    fn retheme(&mut self, theme: Theme) {
        match self {
            Pane::Sheet(sheet) => {
                sheet.theme = theme;
                sheet.field_brush = None;
            }
            Pane::Text(text) => text.theme = theme,
            Pane::Welcome(welcome) => welcome.theme = theme,
        }
    }

    fn path(&self) -> Option<PathBuf> {
        match self {
            Pane::Sheet(sheet) => sheet.path.clone(),
            Pane::Text(text) => text.path.clone(),
            Pane::Welcome(_) => None,
        }
    }

    /// What the document is called and where Save As starts: its path, or — for an imported
    /// workbook, which has none — the ODF name beside the workbook (`import.rs`).
    fn suggested(&self) -> Option<PathBuf> {
        match self {
            Pane::Sheet(sheet) => sheet.path.clone().or_else(|| sheet.imported.clone()),
            Pane::Text(text) => text.path.clone().or_else(|| text.imported.clone()),
            Pane::Welcome(_) => self.path(),
        }
    }

    /// What Save As calls a document with no name yet.
    fn named_after(&self) -> Option<String> {
        match self {
            Pane::Sheet(sheet) => grind_open::named_after_sheet(&sheet.app),
            Pane::Text(text) => grind_open::named_after_text(&text.app),
            Pane::Welcome(_) => None,
        }
    }

    /// Which document kind this pane shows, for the Save dialog's filters and suggested name.
    /// `None` on the welcome screen — no document, so every caller decides what that means rather
    /// than being handed a guess; both are unreachable there (`menu::on_welcome`).
    fn kind(&self) -> Option<DocumentKind> {
        match self {
            Pane::Sheet(_) => Some(DocumentKind::Spreadsheet),
            Pane::Text(_) => Some(DocumentKind::Text),
            Pane::Welcome(_) => None,
        }
    }

    /// What the menu bar is being built for.
    fn surface(&self) -> menu::Surface {
        match self.kind() {
            Some(_) if matches!(self, Pane::Text(text) if text.app.is_markdown()) => {
                menu::Surface::Markdown
            }
            Some(kind) => menu::Surface::Document(kind),
            None => menu::Surface::Welcome,
        }
    }

    fn set_dirty(&mut self, dirty: bool) {
        match self {
            Pane::Sheet(sheet) => sheet.dirty = dirty,
            Pane::Text(text) => text.dirty = dirty,
            // Nothing to be dirty: the welcome screen holds no document, so there is nothing for
            // the close question to ask about and nothing for a `*` to mark.
            Pane::Welcome(_) => {}
        }
    }

    /// The document was edited: it is unsaved, and its recovery copy is due.
    fn edited(&mut self) {
        self.set_dirty(true);
        let (name, path) = (self.document_name(), self.path());
        match self {
            Pane::Sheet(sheet) => {
                let app = &sheet.app;
                let copier = || grind_open::copy_sheet(app.clone());
                sheet.recovery.edited(&name, path.as_deref(), copier);
            }
            Pane::Text(text) => {
                let app = &text.app;
                let copier = || grind_open::copy_text(app.clone());
                text.recovery.edited(&name, path.as_deref(), copier);
            }
            Pane::Welcome(_) => {}
        }
    }

    fn recovery(&mut self) -> Option<&mut Recovery> {
        match self {
            Pane::Sheet(sheet) => Some(&mut sheet.recovery),
            Pane::Text(text) => Some(&mut text.recovery),
            Pane::Welcome(_) => None,
        }
    }

    /// The document is saved or given up, so there is nothing to recover.
    fn let_go(&mut self) {
        if let Some(recovery) = self.recovery() {
            recovery.let_go();
        }
    }

    fn dirty(&self) -> bool {
        match self {
            Pane::Sheet(sheet) => sheet.dirty,
            Pane::Text(text) => text.dirty,
            Pane::Welcome(_) => false,
        }
    }

    /// What the document is called, for a title bar and for the close question.
    fn document_name(&self) -> String {
        if matches!(self, Pane::Welcome(_)) {
            return welcome::TITLE.to_owned();
        }
        let path = self.suggested();
        match &path {
            Some(path) => path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            ),
            None => tr!("Untitled").to_owned(),
        }
    }

    fn title(&self) -> String {
        // The welcome screen is the application and not a document in it, so its caption is the
        // application's name once rather than "Grind — Grind".
        if matches!(self, Pane::Welcome(_)) {
            return APP_NAME.to_owned();
        }
        // A leading `*` for unsaved changes: Windows' own convention, and one that survives being
        // truncated in a taskbar button where a trailing marker would not.
        let mark = if self.dirty() { "*" } else { "" };
        format!("{mark}{} — {APP_NAME}", self.document_name())
    }

    /// Write the document to `path`, whichever kind it is. The form is `Form::from_path`'s answer
    /// to the extension the user chose, inside the application's own `save_file`.
    fn save_file(&mut self, path: &Path) -> Result<(), String> {
        // Each application's own `save_file`, and each its own error type — reduced to a
        // sentence here, because what a caller does with a failed save is show it.
        let result = match self {
            Pane::Sheet(sheet) => {
                sheet
                    .app
                    .set_anonymous(grind_core::Person::remembered().anonymous);
                sheet
                    .app
                    .save_file(path, grind_core::Settings::here().document_form())
                    .map_err(|e| e.to_string())
            }
            Pane::Text(text) => {
                text.app
                    .set_anonymous(grind_core::Person::remembered().anonymous);
                text.app
                    .save_file(path, grind_core::Settings::here().document_form())
                    .map_err(|e| e.to_string())
            }
            Pane::Welcome(_) => Err(tr!("There is no document to save yet.").to_owned()),
        };
        match result {
            Ok(()) => {
                match self {
                    Pane::Sheet(sheet) => {
                        sheet.path = Some(path.to_owned());
                        sheet.imported = None;
                    }
                    Pane::Text(text) => {
                        text.path = Some(path.to_owned());
                        text.imported = None;
                    }
                    Pane::Welcome(_) => {}
                }
                self.set_dirty(false);
                self.let_go();
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
}

/// Everything the **welcome screen** owns, which is almost nothing: no document, viewport,
/// selection, history or save. Where the cards are and which is pointed at — a press acts on
/// *release*, so it can be taken back by moving off the card.
struct Welcome {
    theme: Theme,
    page: welcome::Page,
    /// Which card the pointer is over, and which one is held down.
    hover: Option<usize>,
    pressed: Option<usize>,
    /// Which card the keyboard is on — always one, because there is nothing else here to focus
    /// and Enter has to mean something the moment the window opens.
    focus: usize,
    /// Unused here, and present because [`Pane::surrogate_mut`] is asked for one whichever pane
    /// the window is: a supplementary-plane `WM_CHAR` can arrive on any window, and this pane
    /// drops it rather than being a special case in `typed_char`.
    surrogate: Option<u16>,
}

impl Welcome {
    fn relayout(&mut self, width: f64, height: f64, dpi: u32) {
        self.page = welcome::Page { width, height, dpi };
    }
}

/// Everything the *spreadsheet* pane owns.
pub struct Sheet {
    pub app: Arc<grind_sheet::App>,
    /// How far a long recalculation has got, while one runs.
    pub recalculating: Option<String>,
    recovery: Recovery,
    /// Where the last paint put the sheet tabs (`sheet::tabs`) — what a click on the status bar
    /// is tested against, so a tab is exactly as clickable as it looks. A `RefCell` because the
    /// paint borrows the state immutably.
    tabs: std::cell::RefCell<Vec<crate::sheet::tabs::Tab>>,
    path: Option<PathBuf>,
    /// For an imported workbook, which has no `path`: the ODF name beside it that the title shows
    /// and Save As starts from (`import.rs`). Cleared by the first save.
    imported: Option<PathBuf>,
    /// The sheet shown, by index.
    current: usize,
    pub geom: GridGeom,
    theme: Theme,
    /// An anchor and an active cell — presentation state; a range reaches `App` as two positions
    /// when something is done to it.
    selection: Selection,
    /// What the last undo or redo changed, and when, lit while it fades ([`FLASH_TIMER`]).
    touched: Option<(grind_sheet::Footprint, std::time::Instant)>,
    /// The sheet and range Copy Formatting took, whose look Paste Formatting lays down.
    format_source: Option<(usize, Pos, Pos)>,
    /// What a held mouse button is extending, if anything.
    drag: Option<Drag>,
    /// A header boundary being dragged to size a track: which, where the pointer was and how big
    /// the track was when it was taken. The live size is drawn from `geom`; the document is
    /// written once, on release, as one undo step.
    resize: Option<(Edge, f64, f64)>,
    /// The child `EDIT` that *is* the name box while somebody types in it — created hidden and
    /// shown over the drawn box on demand; `sheet/draw.rs` paints the box otherwise, so
    /// `--render-to` shows an address with no control.
    name_box: HWND,
    name_box_open: bool,
    /// The child `EDIT` holding an edit in progress — the in-cell editor and the formula bar,
    /// **one control in two places**. A widget holding a keystroke, not the document (decision 2):
    /// emptied into [`grind_sheet::App::enter`] and hidden.
    editor: HWND,
    /// Whether that control is on the formula bar rather than on the cell — true when the edit
    /// began by clicking the bar, and when the active cell is scrolled out of sight.
    editor_on_bar: bool,
    /// Ready, Enter or Edit. Decided by `sheet/state.rs`, which is a pure function; this is the
    /// one thing it needs remembered between two keystrokes — and it is also the answer to
    /// "is the editor up", which is why there is no second flag saying so.
    mode: state::Mode,
    /// Unsaved changes. The core deliberately has none — it has *undo*, which answers a
    /// different question — so the flag lives here, and it is set by [`Changed`] rather than by
    /// each handler remembering to.
    dirty: bool,
    /// What the notice bar says, or `None` for a document with nothing to say about itself.
    /// Always set through [`Sheet::say`], which is what keeps it and `geom.banner_h` agreeing.
    banner: Option<String>,
    /// What the notice bar's action button does, when it shows one.
    banner_action: Option<BannerAction>,
    /// Sheets already offered a header freeze in this window, so each is offered once.
    freeze_offered: std::collections::HashSet<String>,
    /// Where a drag of the fill handle has got to, while one is under way.
    filling: Option<Pos>,
    /// A sheet tab held by the pointer, and the tab it is over now: let go on another, the sheet
    /// moves there.
    tab_held: Option<(usize, usize)>,
    /// The last `App::undo_offer` the banner said, so each is said once.
    offered: Option<grind_sheet::UndoOffer>,
    /// The full report of the import this document came from; `None` for one that was not.
    import_report: Option<String>,
    /// The word Edit ▸ Find… last asked for — what F3 and Shift+F3 step through and Replace…
    /// offers. Empty until a search.
    needle: String,
    /// What is being offered to somebody typing a formula, and which offer Tab would take —
    /// `sheet/assist.rs`, recomputed from the editor's text on every keystroke rather than
    /// updated in place.
    assist: assist::Assist,
    /// Matching text in the active column while ordinary text is being entered.
    text_completion: Option<String>,
    /// The assist band's runs, as [`assist::band`] renders `assist`. Kept here rather than
    /// computed in the paint because their emptiness decides `geom.hint_h` — a band with height
    /// and nothing in it is a gap, one with runs and no height draws over the headers. Always set
    /// through [`Sheet::hint`], as [`Sheet::say`] sets the notice bar.
    hint: Vec<assist::Piece>,
    /// The reference being pointed at while a formula is typed (point mode): where its text is in
    /// the editor, as bytes, and the cell it names.
    pointing: Option<(std::ops::Range<usize>, Pos)>,
    /// Whether a formula cell draws its formula instead of its result (View ▸ Show Formulas).
    formulas: bool,
    /// Tools ▸ Scratch Calculator's tape, made the first time it opens and kept with the window,
    /// carried into the spreadsheet it opens as.
    tape: Option<grind_sheet::Tape>,
    /// The cell Trace Dependencies is on and how deep, kept while its cells are visited so the
    /// grid outlines them, and asked of the core again for each frame.
    trace: Option<(usize, Pos, usize)>,
    /// Whether the formula bar shows the friendly *reading* of a formula — View ▸ Friendly
    /// Formulas. Presentation state; the stored formula stays ODF's (R1).
    friendly: bool,
    /// The face the two child `EDIT`s are set in. Owned here because a `WM_SETFONT` does not
    /// take a copy: the handle has to outlive every paint of the control, and be deleted after
    /// it.
    ui_font: Option<Font>,
    /// The ground the child `EDIT`s are painted on, answered to `WM_CTLCOLOREDIT`. Built on
    /// demand and thrown away when the theme changes, because a brush is a colour and the
    /// colour is the theme's.
    field_brush: Option<Brush>,
    /// A `WM_CHAR` high surrogate waiting for its low half — `typed_char`'s state, per window
    /// rather than static. Only in Ready mode: once an edit is open, the native `EDIT` assembles
    /// the pair itself.
    surrogate: Option<u16>,
    /// `doc/view-modes.md`'s two overlays — presentation state like `selection`, never told to the
    /// core and asked for fresh on every `get_viewport_with`, which keeps a save with every
    /// overlay on byte-identical.
    overlays: grind_sheet::view::Overlays,
    /// The command bar's button under the pointer and the one held down — the text pane's
    /// `hover`/`pressed` pair: a press acts on *release*, so it can be taken back by moving off.
    bar_hover: Option<Target>,
    bar_pressed: Option<Target>,
    /// What is selected on a sheet, inspected for the command bar and the Details pane, kept until
    /// the sheet, the selection, the chart or the document changes: an inspection reads cells,
    /// and the pointer repaints often.
    inspected: std::cell::RefCell<Option<(BarKey, grind_sheet::inspect::Inspection)>>,
    /// Whether the Details pane is open (View ▸ Details Pane, Alt+Shift+P) — closed at first, as
    /// File Explorer's is.
    details: bool,
    /// The selected chart (`doc/chart-handling.md`), as its sheet and its index there: outlined
    /// and handled, and what the arrows, Delete and the Data menu's chart verbs mean. Read through
    /// [`Sheet::chart_now`], which lets go of one on another sheet or one deleted.
    chart_selected: Option<(usize, usize)>,
    /// A chart held by the pointer; the document is written once, on release.
    chart_grab: Option<crate::sheet::chart::Grab>,
    /// Spelling: the person's remembered choice (`grind_spell::preference`), so Check Spelling off
    /// here is off in every spreadsheet; what it came to for this document; and the dictionary
    /// Ignore All adds to. `checked` is `None` when nothing is checked, and nothing is underlined.
    spelling: grind_spell::Setting,
    /// The last setting that was not Off — what Shift+F7 turns spelling back on to.
    spelling_on: grind_spell::Setting,
    checked: Option<grind_spell::Choice>,
    speller: Option<std::sync::Arc<grind_spell::Speller>>,
    /// The guess has read all a guess reads and cannot change, so edits stop sampling it.
    settled: bool,
    /// The misspelt word F7 last stopped on, so the next F7 goes on to the word after it — in
    /// the same cell when it has another — rather than back to the cell's first.
    spell_stop: Option<grind_sheet::Misspelling>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BannerAction {
    FreezeHeader,
    /// Enter what the last entry may have been meant as (`App::entry_offer`), by this name.
    Reread(&'static str),
}

impl BannerAction {
    fn label(self) -> &'static str {
        match self {
            BannerAction::FreezeHeader => grind_sheet::verbs::FREEZE_HEADER_BUTTON,
            BannerAction::Reread(label) => label,
        }
    }
}

/// What a click on the strip landed on. The two fields there are *drawn* until somebody clicks
/// one, at which point the control that was hiding behind the drawing appears over it — which
/// is what lets `--render-to` show both with no window anywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Strip {
    NameBox,
    FormulaBar,
    Neither,
}

/// What `button_down` found under the pointer, before it decides what a click means — the
/// strip's own two fields, or an autofilter's dropdown button caught the same way, before the
/// click would otherwise have become an ordinary cell selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Click {
    Strip(Strip),
    /// The button in this column of the filter's heading row.
    FilterButton(u32),
    /// The button beside the active cell, which offers its list.
    ListButton,
}

/// Where the button that offers the active cell's list is, when the cell has one and is not being
/// edited.
fn offered_button(state: &Sheet) -> Option<crate::sheet::geom::Rect> {
    if state.mode.is_editing() {
        return None;
    }
    let at = grind_sheet::validation::offered_at(&state.app, state.current, state.selection)?;
    state.geom.list_button(at)
}

/// Which child a relayed key belongs to, and — for the editor — the mode to read it in.
#[derive(Clone, Copy, Debug)]
enum Focused {
    NameBox,
    Editor(state::Mode),
}

/// What a drag started on, which decides what moving the mouse extends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drag {
    Cells,
    Cols,
    Rows,
}

impl Sheet {
    /// A fit of `tracks` measured in the cell font by GDI, as the grid draws it.
    fn fit_plan(
        &self,
        sheet: usize,
        tracks: (std::ops::Range<u32>, std::ops::Range<u32>),
    ) -> Option<grind_sheet::fit::Plan> {
        let dib = gdi::Dib::new(1, 1)?;
        let dpi = self.geom.dpi;
        let metrics = crate::sheet::measure::CellMetrics {
            dc: dib.dc(),
            face: face(),
            dpi,
            default_pt: scale(theme::text::CELL, dpi).round() * 72.0 / f64::from(dpi),
            zoom: 1.0,
        };
        let room = grind_sheet::fit::Room::new(
            1.0 / crate::sheet::geom::mm_to_px(dpi)(1.0),
            2.0 * scale(4.0, dpi) + 6.0,
            2.0 * scale(2.0, dpi),
        );
        Some(grind_sheet::fit::plan_drawn(
            &self.app, sheet, tracks, &metrics, room,
        ))
    }

    /// Every sheet fitted, shown and not written: Fit on Open.
    fn show_fit(&self) {
        grind_sheet::fit::show_all(&self.app, |sheet, tracks| {
            self.fit_plan(sheet, tracks).unwrap_or_default()
        });
    }

    /// Attach what [`Sheet::spelling`] says to the document — on open and whenever the choice
    /// changes. A document in a language with no dictionary says so on the notice bar rather
    /// than having every word underlined.
    fn check_spelling(&mut self) {
        self.settled = false;
        match self.spelling.apply(&self.app) {
            Ok(Some((choice, speller))) => {
                self.checked = Some(choice);
                self.speller = Some(speller);
            }
            Ok(None) => {
                self.checked = None;
                self.speller = None;
            }
            Err(why) => {
                self.checked = None;
                self.speller = None;
                self.say(Some(notice::spelling_unchecked(&why.to_string())));
            }
        }
    }

    /// Choose a spelling setting, remember it for every spreadsheet, and apply it.
    fn set_spelling(&mut self, setting: grind_spell::Setting) {
        self.say(None);
        if let Err(why) =
            grind_spell::preference::save(grind_core::DocumentKind::Spreadsheet, setting)
        {
            self.say(Some(why));
        }
        self.adopt_spelling(setting);
    }

    /// Check spelling here as `setting` says.
    fn adopt_spelling(&mut self, setting: grind_spell::Setting) {
        self.spelling = setting;
        if setting != grind_spell::Setting::Off {
            self.spelling_on = setting;
        }
        self.check_spelling();
    }

    /// While the language is only a guess, guess again as the document grows
    /// (`grind_spell::reguess`), until it has more words than a guess reads.
    fn reconsider_spelling(&mut self) {
        let Some(choice) = self.checked else {
            return;
        };
        if self.settled
            || self.spelling != grind_spell::Setting::Automatic
            || !matches!(
                choice.source,
                grind_spell::Source::Guessed | grind_spell::Source::Default
            )
        {
            return;
        }
        let words = grind_core::spell::Spelled::sample(&self.app).len();
        if grind_spell::reguess(&self.app, self.spelling, choice, words) {
            self.check_spelling();
        } else if words >= grind_core::spell::GUESS_SAMPLE {
            self.settled = true;
        }
    }

    /// Rebuild the geometry for the current client size and DPI — from the *document's* lengths,
    /// never scaled from the last answer, so a window dragged between monitors and back is
    /// pixel-identical to one that never moved.
    fn relayout(&mut self, width: f64, height: f64, dpi: u32) {
        // The one place the sheet index is checked, since every path changing the document ends in
        // a relayout: deleting a sheet, undoing an insertion or opening a smaller document can
        // leave it past the end.
        self.current = self.current.min(self.app.sheet_count().saturating_sub(1));
        let widths = self.app.col_widths(self.current).unwrap_or_default();
        let heights = self.app.row_heights(self.current).unwrap_or_default();
        // Hiding is `table:visibility`, not a width of zero, so it is a second question and
        // three answers: a column hidden by hand, a row hidden by hand, and a row a *filter*
        // excludes — `App` keeps the last two apart and this shell draws both as gone.
        let hidden_cols = self.app.hidden_cols(self.current).unwrap_or_default();
        let mut hidden_rows = self
            .app
            .manually_hidden_rows(self.current)
            .unwrap_or_default();
        hidden_rows.extend(self.app.hidden_rows(self.current).unwrap_or_default());
        let (frozen_rows, frozen_cols) = self.app.frozen(self.current).unwrap_or_default();
        self.geom = GridGeom {
            // The format strip is one Fluent strip tall, like the name box's strip under it and
            // the text pane's own — three bands of chrome that measure the same in one window.
            format_h: scale(draw::STRIP_H, dpi),
            strip_h: scale(draw::STRIP_H, dpi),
            banner_h: banner_h(self.banner.as_deref(), dpi),
            hint_h: hint_h(&self.hint, dpi),
            header_w: scale(draw::HEADER_W, dpi),
            header_h: scale(draw::HEADER_H, dpi),
            status_h: scale(draw::STATUS_H, dpi),
            pane_w: if self.details {
                scale(draw::PANE_W, dpi).min(width * 0.4).round()
            } else {
                0.0
            },
            // Every cell track is built from the document's lengths, scaled by the zoom — the
            // arithmetic downstream stays in one space (`Sizes::scaled`) — and snapped to whole
            // pixels, or equal rows are drawn a pixel apart.
            cols: Sizes::from_lengths(
                scale(draw::COL_W, dpi),
                MAX_COLS,
                &widths,
                &hidden_cols,
                mm_to_px(dpi),
            )
            .scaled(self.geom.zoom)
            .snapped(),
            rows: Sizes::from_lengths(
                scale(draw::ROW_H, dpi),
                MAX_ROWS,
                &heights,
                &hidden_rows,
                mm_to_px(dpi),
            )
            .scaled(self.geom.zoom)
            .snapped(),
            first_row: self.geom.first_row,
            first_col: self.geom.first_col,
            width,
            height,
            dpi,
            zoom: self.geom.zoom,
            frozen_rows,
            frozen_cols,
            frozen_pane: (false, false),
        };
        // Every row with no height of its own grows to hold what is in it — a wrapping cell, or
        // one in a larger face — measured in GDI, the engine that draws it.
        if let Some(dib) = gdi::Dib::new(1, 1) {
            let metrics = measure::CellMetrics {
                dc: dib.dc(),
                face: face(),
                dpi,
                default_pt: theme::text::CELL * 72.0 / 96.0,
                zoom: self.geom.zoom,
            };
            let zoom = self.geom.zoom;
            let row_h = scale(draw::ROW_H, dpi) * zoom;
            // A cell's padding either side (`draw`'s `PAD`, 4 pixels at 100%).
            let pad = scale(4.0, dpi).round();
            let grown = grind_sheet::autoheight::grown_rows(
                &self.app,
                self.current,
                &|col| self.geom.cols.size_of(col),
                pad,
                2.0 * scale(2.0, dpi),
                row_h,
                &metrics,
            );
            let measured = self.app.measured_rows(self.current).unwrap_or_default();
            if !grown.is_empty() || !measured.is_empty() {
                // The document's own heights, and its hidden rows, go on after — `Sizes::new`
                // keeps the last entry given for a row, so they win, but for one that only
                // measures its content, which keeps the taller.
                let to_px = mm_to_px(dpi);
                let sized = heights
                    .iter()
                    .filter_map(|(row, length)| {
                        Some((
                            *row,
                            grind_core::style::length_mm(length).map(&to_px)? * zoom,
                        ))
                    })
                    .collect();
                let mut sizes = grind_sheet::autoheight::heights(grown, sized, &measured, row_h);
                sizes.extend(hidden_rows.iter().map(|row| (*row, 0.0)));
                self.geom.rows = Sizes::new(row_h, MAX_ROWS, sizes).snapped();
            }
        }
        // A window that grew may now show past the last row; clamp rather than leave the view
        // parked in blank space below the sheet.
        // Nor scrolled onto a frozen track, which is drawn where it is whatever the scroll.
        self.geom.first_row = self
            .geom
            .first_row
            .min(self.geom.max_first_row())
            .max(frozen_rows);
        self.geom.first_col = self
            .geom
            .first_col
            .min(self.geom.max_first_col())
            .max(frozen_cols);
    }

    /// How many rows Page Down moves: the rows in view, less one kept for context, as every
    /// other grid does.
    fn page(&self) -> u32 {
        let visible = u32::try_from(self.geom.page_rows()).unwrap_or(1);
        visible.saturating_sub(1).max(1)
    }

    /// Do what a keystroke asked for. [`keymap::Action::GoTo`] is not here: it opens a window,
    /// and nothing that touches a window happens while the state is borrowed (decision 7).
    fn act(&mut self, action: keymap::Action) {
        match action {
            keymap::Action::Move { motion, extend } => {
                self.selection = grind_sheet::nav::apply(
                    &self.app,
                    self.current,
                    self.selection,
                    (motion, extend),
                    self.page(),
                    (&self.geom.rows, &self.geom.cols),
                );
            }
            // Everything the sheet *uses*, with the active cell at A1 so that the view goes
            // home rather than to the far corner. An empty sheet selects the one cell it has.
            keymap::Action::SelectAll => {
                self.selection = grind_sheet::nav::all(&self.app, self.current, self.selection);
            }
            keymap::Action::GoTo => {}
        }
        self.reveal();
    }

    /// Scroll the least it takes to put the active cell in the body: one clamp per axis — the view
    /// may not start after the active cell, nor before the least first track that shows it. A cell
    /// already in view falls between and nothing moves. Also where a single cell landing inside a
    /// merge is moved onto its top-left cell, since every selection move ends here.
    fn reveal(&mut self) {
        let merges = grind_sheet::nav::merges(&self.app, self.current);
        self.selection = grind_sheet::nav::onto_merge(self.selection, &merges);
        let (body, active) = (self.geom.body(), self.selection.active);
        let g = &mut self.geom;
        // A frozen track is always in view; the others scroll in the room the frozen ones leave.
        let (frozen_w, frozen_h) = g.frozen_size();
        if active.row >= g.frozen_rows {
            let need = g
                .rows
                .start_showing(active.row, (body.h - frozen_h).max(1.0));
            g.first_row = g.first_row.clamp(need, active.row.max(need));
        }
        if active.col >= g.frozen_cols {
            let need = g
                .cols
                .start_showing(active.col, (body.w - frozen_w).max(1.0));
            g.first_col = g.first_col.clamp(need, active.col.max(need));
        }
        g.first_row = g.first_row.min(g.max_first_row()).max(g.frozen_rows);
        g.first_col = g.first_col.min(g.max_first_col()).max(g.frozen_cols);
    }

    /// Extend a drag to whatever is under the pointer, keeping the anchor where it was.
    fn drag_to(&mut self, hit: Hit) {
        let Some(drag) = self.drag else { return };
        let active = match (drag, hit) {
            (Drag::Cells, Hit::Cell { row, col }) => Pos::new(row, col),
            // A drag that leaves the grid keeps to its own axis: dragging along a header band
            // and dipping into the cells still selects whole columns.
            (Drag::Cols, Hit::Cell { col, .. } | Hit::ColHeader(col)) => Pos::new(0, col),
            (Drag::Rows, Hit::Cell { row, .. } | Hit::RowHeader(row)) => Pos::new(row, 0),
            _ => return,
        };
        if self.selection.active != active {
            self.selection.active = active;
            self.reveal();
        }
    }

    /// Move the active cell one step, after an edit that committed with an arrow key.
    fn move_by(&mut self, dir: Dir) {
        self.act(keymap::Action::Move {
            motion: keymap::Motion::By(dir),
            extend: false,
        });
    }

    /// The selected chart's index, if it is on the sheet showing and still exists.
    fn chart_now(&self) -> Option<usize> {
        let (sheet, index) = self.chart_selected?;
        let count = self
            .app
            .charts(self.current)
            .map_or(0, |charts| charts.len());
        (sheet == self.current && index < count).then_some(index)
    }

    /// The chart a chart verb means: the selected one, else the sheet's last.
    fn chart_target(&self) -> Option<usize> {
        self.chart_now().or_else(|| {
            self.app
                .charts(self.current)
                .ok()
                .and_then(|charts| charts.len().checked_sub(1))
        })
    }

    /// Put something in the notice bar, or take it away — the sentence and the height change
    /// together, since one without the other is nothing drawn or a bar nobody can dismiss.
    pub fn say(&mut self, notice: Option<String>) {
        self.banner_action = None;
        self.geom.banner_h = banner_h(notice.as_deref(), self.geom.dpi);
        self.banner = notice;
    }

    /// Offer once per sheet to freeze row 1 when the user scrolls past a heading row.
    fn maybe_offer_freeze_header(&mut self) {
        if !self.mode.is_editing()
            && self.geom.first_row > 0
            && self.banner.is_none()
            && grind_sheet::verbs::should_offer_freeze_header(&self.app, self.current)
            && let Ok(name) = self.app.sheet_name(self.current)
            && self.freeze_offered.insert(name)
        {
            self.say(Some(grind_sheet::verbs::FREEZE_HEADER_OFFER.to_owned()));
            self.banner_action = Some(BannerAction::FreezeHeader);
        }
    }

    /// Say a destructive edit's [`grind_sheet::App::undo_offer`] on the banner, once.
    fn say_offer(&mut self) {
        if let Some(offer) = self.app.undo_offer()
            && self.offered.as_ref() != Some(&offer)
        {
            self.say(Some(tr!(
                "{what} — Ctrl+Z takes it back",
                what = offer.said
            )));
            self.offered = Some(offer);
        }
    }

    /// Recompute the assist band from what the editor holds, setting its height with it, as
    /// [`Sheet::say`] does for the notice — the runs and the height change together. `caret` is a
    /// **byte** offset into `text` ([`state::byte_at`] converts `EM_GETSEL`'s). Returns whether
    /// the height changed: repaint the strip, or relayout, since the grid moves down when the band
    /// appears.
    fn assist(&mut self, text: &str, caret: usize) -> bool {
        let names: Vec<String> = self.app.names().into_iter().map(|(name, _)| name).collect();
        self.assist.refresh(text, caret, &names);
        self.text_completion = if !text.starts_with('=') && caret == text.len() {
            self.app
                .text_completion(self.current, self.selection.active, text)
        } else {
            None
        };
        let pieces = self.text_completion.as_ref().map_or_else(
            || assist::band(&self.assist, self.friendly),
            |completion| {
                vec![
                    assist::Piece {
                        text: completion.clone(),
                        ink: assist::Ink::Strong,
                    },
                    assist::Piece {
                        text: tr!("   Tab accepts").to_owned(),
                        ink: assist::Ink::Muted,
                    },
                ]
            },
        );
        self.hint(pieces)
    }

    /// Put runs in the assist band, or take it away, and move the height with them.
    fn hint(&mut self, pieces: Vec<assist::Piece>) -> bool {
        let was = self.geom.hint_h;
        self.geom.hint_h = hint_h(&pieces, self.geom.dpi);
        self.hint = pieces;
        was != self.geom.hint_h
    }

    /// An edit ended, by any door: no offers, no signature, no band.
    fn assist_done(&mut self) {
        self.assist.clear();
        self.text_completion = None;
        self.hint(Vec::new());
    }

    /// Where the edit control goes: over the active cell, unless it is scrolled out of sight or
    /// the edit began on the formula bar, where the text then is.
    fn editor_rect(&self) -> Rect {
        let active = self.selection.active;
        let cell = self.geom.editor_rect(active.row, active.col);
        if self.editor_on_bar || cell.w <= 0.0 || cell.h <= 0.0 {
            self.geom.formula_rect()
        } else {
            cell
        }
    }
}

/// One page's raster as drawn: kept while the page is in view or next to it, and drawn again only
/// when the page or the scale changed.
struct Tile {
    page: Arc<grind_print::ops::Page>,
    scale: u64,
    size: (u32, u32),
    bgra: Vec<u8>,
}

/// Everything the *word processor's* pane owns: the document, its pages as set and drawn, and
/// where in them the caret and the view are.
/// What focus mode took away, to put back: the window's style and place, and the Details pane.
/// `centred` is the caret and the body's height the view was last centred for, so a refresh that
/// moves neither leaves a view scrolled by the wheel alone.
struct Focus {
    style: isize,
    placement: windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT,
    details: bool,
    centred: Option<(Caret, f64)>,
}

struct Text {
    app: Arc<grind_text::App>,
    recovery: Recovery,
    /// The blocks the last undo or redo wrote, and when, lit while they fade ([`FLASH_TIMER`]).
    touched: Option<(std::ops::Range<usize>, std::time::Instant)>,
    path: Option<PathBuf>,
    /// For an imported markdown file, which has no `path`: the ODF name beside it, where Save As
    /// starts — `Sheet::imported`'s twin.
    imported: Option<PathBuf>,
    theme: Theme,
    dirty: bool,
    /// The window's bands and how far down the document the body starts.
    page: Page,
    /// The document's pages, set again when [`Text::edits`] has moved past [`Text::seen`].
    session: grind_print::session::Session,
    /// How many changes the core has reported, counted by its observer as they happen — ahead
    /// of `WM_DOC_CHANGED`, which is posted, so an edit's own refresh sees its pages.
    edits: Arc<AtomicU64>,
    seen: Cell<u64>,
    /// How large the pages are drawn: 1.0 is their printed size.
    zoom: f64,
    /// How far the pages are scrolled across, in pixels; [`Page::scroll`] is how far down.
    scroll_x: f64,
    /// Each page's raster as last drawn, and the rasteriser that keeps glyphs between them.
    tiles: RefCell<HashMap<usize, Tile>>,
    rasteriser: RefCell<Option<(Rc<grind_print::Typesetter>, grind_print::raster::Rasteriser)>>,
    /// The caret, the selection, the goal column, the style pending for the next character and
    /// an IME's composition, and every edit at them. Presentation state: the core is never told
    /// about the selection, exactly as the grid's `Selection` is never told to `grind_sheet::App`.
    editor: Editor,
    /// Whether a drag is extending the selection.
    dragging: bool,
    /// The table column's edge being dragged, and where across the window the pointer took it.
    column: Option<(grind_print::strip::ColumnGrip, f64)>,
    /// Whether a caret is drawn by the paint — only for `render`'s windowless frame, which has no
    /// system caret. In a real window the system caret (`place_system_caret`) is the caret and
    /// this stays `true`, ignored.
    caret_on: bool,
    banner: Option<String>,
    /// The full report of the import this document came from; `None` for one that was not.
    import_report: Option<String>,
    /// A `WM_CHAR` high surrogate waiting for its low half — `Sheet::surrogate`'s twin, and the
    /// one that matters every keystroke rather than only at the start of an edit: this pane has
    /// no native control to assemble a pair for it.
    surrogate: Option<u16>,
    /// `doc/view-modes.md`'s name overlay, this pane's own — `:names`' equivalent, a bookmark
    /// drawn beside the text it anchors. Presentation state, exactly like `Sheet::overlays`.
    show_names: bool,
    /// The word [`text_find`] last asked for, which F3 and Shift+F3 step through and Replace
    /// offers back.
    needle: String,
    /// What on the command bar is held down, and therefore what a release over it will
    /// activate. See `text_button_down`.
    pressed: Option<Target>,
    /// What on the command bar the pointer is over, repainted only when it changes.
    hover: Option<Target>,
    /// What is selected, inspected for the command bar and the Details pane, kept until the
    /// selection or the document changes.
    inspected: std::cell::RefCell<Option<(TextKey, grind_text::inspect::Inspection)>>,
    /// Whether the Details pane is open, as on the grid.
    details: bool,
    /// Focus mode, while it is on: what to put back on leaving it.
    focus: Option<Focus>,
    /// Spelling (`doc/spelling.md`): the choice made in the status bar or Preferences, what it
    /// came to for this document, and the dictionary Ignore All adds to. `checked` is `None`
    /// when nothing is checked, which is also when nothing is underlined.
    spelling: grind_spell::Setting,
    checked: Option<grind_spell::Choice>,
    speller: Option<std::sync::Arc<grind_spell::Speller>>,
    /// Grammar (`doc/grammar.md`): the remembered setting.
    grammar: grind_grammar::setting::Setting,
}

impl Text {
    /// Attach the built-in checker as [`Text::grammar`] says — on open and whenever the setting
    /// changes.
    fn check_grammar(&mut self) {
        self.app.set_checker(grind_grammar::checker(&self.grammar));
    }

    /// Change the grammar setting, remember it, and apply it.
    fn set_grammar(&mut self, change: impl FnOnce(&mut grind_grammar::setting::Setting)) {
        if let Err(why) = self.grammar.change(change) {
            self.say(Some(why));
        }
        self.check_grammar();
    }

    /// Every grammar finding in `blocks`; the checker leaves out the ignored rules.
    fn grammar_flags(&self, blocks: std::ops::Range<usize>) -> Vec<grind_text::grammar::Flag> {
        self.app.grammar(blocks)
    }

    /// Choose a spelling setting, remember it for every text document, and apply it.
    fn set_spelling(&mut self, setting: grind_spell::Setting) {
        self.say(None);
        if let Err(why) = grind_spell::preference::save(DocumentKind::Text, setting) {
            self.say(Some(why));
        }
        self.adopt_spelling(setting);
    }

    /// Check spelling here as `setting` says.
    fn adopt_spelling(&mut self, setting: grind_spell::Setting) {
        self.spelling = setting;
        self.check_spelling();
    }

    /// Attach what [`Text::spelling`] says to the document — on open and whenever the choice
    /// changes. A document in a language with no dictionary says so on the notice bar rather
    /// than having every word underlined.
    fn check_spelling(&mut self) {
        match self.spelling.apply(&self.app) {
            Ok(Some((choice, speller))) => {
                self.checked = Some(choice);
                self.speller = Some(speller);
            }
            Ok(None) => {
                self.checked = None;
                self.speller = None;
            }
            Err(why) => {
                self.checked = None;
                self.speller = None;
                self.say(Some(notice::spelling_unchecked(&why.to_string())));
            }
        }
    }

    /// While the language is only a guess, guess again as the document grows
    /// (`grind_spell::reguess`) — the first sentences typed into a new document deciding it.
    fn reconsider_spelling(&mut self) {
        if let Some(choice) = self.checked
            && matches!(
                choice.source,
                grind_spell::Source::Guessed | grind_spell::Source::Default
            )
            && grind_spell::reguess(&self.app, self.spelling, choice, self.app.counts().words)
        {
            self.check_spelling();
        }
    }

    /// The misspelt word at `at` — `at` anywhere from its first character to just past its last.
    fn misspelt_at(&self, at: Caret) -> Option<grind_text::Misspelling> {
        self.app
            .misspellings(at.block..at.block + 1)
            .into_iter()
            .find(|m| m.offset <= at.offset && at.offset <= m.offset + m.len)
    }

    /// Rebuild the bands for a window this size on a monitor of `dpi`, and keep the scroll inside
    /// the pages.
    fn relayout(&mut self, width: f64, height: f64, dpi: u32) {
        let held = self.shown().top_line();
        self.page = Page {
            width,
            height,
            banner_h: match self.banner {
                Some(_) => scale(text::geom::BANNER_H, dpi),
                None => 0.0,
            },
            strip_h: match self.focus {
                Some(_) => 0.0,
                None => scale(text::geom::STRIP_H, dpi),
            },
            status_h: match self.focus {
                Some(_) => 0.0,
                None => scale(text::geom::STATUS_H, dpi),
            },
            pane_w: if self.details {
                scale(draw::PANE_W, dpi).min(width * 0.4).round()
            } else {
                0.0
            },
            dpi,
            scroll: self.page.scroll,
        };
        // A column wraps anew at another width; the line at the top stays there.
        if let Some(top) = held.and_then(|held| self.shown().top_with(held)) {
            self.page.scroll = top;
        }
        self.clamp_scroll();
    }

    /// The pages as they are now, where this window shows them. Set again first if the document
    /// changed since they were.
    fn shown(&self) -> text::pages::Shown {
        let edits = self.edits.load(Ordering::SeqCst);
        if edits != self.seen.get() {
            self.session.changed();
            self.seen.set(edits);
        }
        let scale = text::pages::pixels_per_point(self.zoom, self.page.dpi);
        let body = self.page.body();
        (self.session).set_room(grind_print::strip::Strip::room(scale, body.w));
        text::pages::Shown::new(
            self.session.document(&self.app),
            scale,
            body,
            (self.scroll_x, self.page.scroll),
        )
    }

    fn clamp_scroll(&mut self) {
        let (across, down) = self.shown().limits();
        self.scroll_x = self.scroll_x.clamp(0.0, across);
        self.page.scroll = self.page.scroll.clamp(0.0, down);
    }

    /// Draw the pages larger or smaller, keeping the caret where it is on screen when it is in
    /// view, and in view when it is not.
    fn set_zoom(&mut self, zoom: f64) {
        let levels = grind_print::strip::ZOOMS;
        let zoom = zoom.clamp(levels[0], levels[levels.len() - 1]);
        let before = self.shown().spot(self.editor.caret, 1.0);
        self.zoom = zoom;
        let shown = self.shown();
        if let (Some(before), Some((x, y, _))) = (before, shown.spot_in_strip(self.editor.caret)) {
            let body = self.page.body();
            if body.contains(before.x, before.y) {
                self.scroll_x = x - (before.x - body.x);
                self.page.scroll = y - (before.y - body.y);
            }
        }
        self.clamp_scroll();
        self.reveal();
    }

    /// Whether anything is selected at all.
    fn has_selection(&self) -> bool {
        self.editor.selection().is_some()
    }

    /// The selection's two ends in document order — what every verb over a range is given; the
    /// caret twice when nothing is selected.
    fn range(&self) -> (Caret, Caret) {
        self.editor
            .selection()
            .unwrap_or((self.editor.caret, self.editor.caret))
    }

    /// Scroll the least it takes to put the caret's own line on screen, and no more.
    fn reveal(&mut self) {
        let shown = self.shown();
        let Some((x, y, height)) = shown.spot_in_strip(self.editor.caret) else {
            return;
        };
        let (width, down) = shown.strip().size();
        let body = self.page.body();
        let here = (self.editor.caret, body.h);
        self.page.scroll = match self.focus.as_mut() {
            Some(focus) if focus.centred != Some(here) => {
                focus.centred = Some(here);
                grind_text::layout::centre(body.h, down, y, height)
            }
            Some(_) => self.page.scroll,
            None => grind_print::strip::follow(self.page.scroll, body.h, down, y, height),
        };
        let room = grind_print::strip::GAP;
        self.scroll_x =
            grind_print::strip::follow(self.scroll_x, body.w, width, x - room, 2.0 * room);
    }

    /// Where the caret is drawn, in client pixels, and its size. `position_ime_composition` wants
    /// the point, so an IME's candidate list appears at the caret; `place_system_caret` wants all
    /// four, since `CreateCaret` takes a size and a heading's caret is taller.
    fn caret_geometry(&self) -> Option<(i32, i32, i32, i32)> {
        let width = scale(text::draw::CARET_W, self.page.dpi).max(1.0);
        let spot = self.shown().spot(self.editor.shown_caret(), width)?;
        let body = self.page.body();
        if spot.y + spot.h < body.y || spot.y > body.y + body.h {
            return None;
        }
        Some((
            spot.x.round() as i32,
            spot.y.round() as i32,
            spot.w.round() as i32,
            spot.h.max(1.0).round() as i32,
        ))
    }

    /// One block's plain text, for the questions that are about characters rather than about
    /// lines — word motion, and how long a block is.
    fn block_text(&self, index: usize) -> String {
        self.app
            .get_viewport(index..index + 1)
            .get(index)
            .map_or_default(|view| view.text.clone())
    }

    /// Move the caret, extending or collapsing the selection: `Editor::navigate` over the printed
    /// pages, a page being as many lines as the body holds.
    fn navigate(&mut self, motion: grind_text::caret::Motion, extend: bool) {
        let shown = self.shown();
        let page = self.page_lines();
        self.editor
            .navigate(&self.app, shown.set(), motion, extend, page);
        self.reveal();
    }

    /// Put the caret somewhere, forgetting the goal column, the selection (unless `extend`) and
    /// any style pending for the next character — a Bold pressed with nothing selected belongs to
    /// where it was pressed.
    fn place(&mut self, at: Caret, extend: bool) {
        self.editor.place(at, extend);
        self.reveal();
    }

    /// What an edit through the editor ended in: the banner cleared and the caret shown, or the
    /// core's sentence on the banner.
    fn edited(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.reveal();
                self.caret_on = true;
                self.say(None);
            }
            Err(error) => self.say(Some(error)),
        }
    }

    /// The caret a point in the window means — the page under it, or the nearer of two, and on
    /// it the nearest line: a click in a margin is the text beside it.
    fn caret_at(&self, x: f64, y: f64) -> Option<Caret> {
        self.shown().caret_at(x, y)
    }

    /// The table column's edge at a point in the window, over the pages.
    fn column_at(&self, x: f64, y: f64) -> Option<grind_print::strip::ColumnGrip> {
        let over = self.page.body().contains(x, y);
        over.then(|| self.shown().column_at(&self.app, x, y))?
    }

    /// How many lines Page Up or Down moves: as many of the caret's lines as the body holds, less
    /// one, keeping a line of context across the jump.
    fn page_lines(&self) -> isize {
        let shown = self.shown();
        let line = grind_print::place::locate(shown.set(), self.editor.caret)
            .map_or(20.0, |spot| f64::from(spot.height) * shown.strip().scale());
        ((self.page.body().h / line.max(1.0)) as isize - 1).max(1)
    }

    /// Put something in the notice bar, or take it away. The sentence and the *height* change
    /// together, which is the same rule [`Sheet::say`] follows.
    fn say(&mut self, notice: Option<String>) {
        self.page.banner_h = match notice {
            Some(_) => scale(text::geom::BANNER_H, self.page.dpi),
            None => 0.0,
        };
        self.banner = notice;
    }
}

/// How tall the notice bar is for a given notice — zero for no notice, which is the whole of
/// how the bar appears and disappears.
fn banner_h(notice: Option<&str>, dpi: u32) -> f64 {
    match notice {
        Some(_) => scale(draw::BANNER_H, dpi),
        None => 0.0,
    }
}

/// The same question for the assist band: zero when there is nothing to assist with.
fn hint_h(hint: &[assist::Piece], dpi: u32) -> f64 {
    if hint.is_empty() {
        0.0
    } else {
        scale(draw::HINT_H, dpi)
    }
}

/// The bridge from the core to the window: *something changed* (rule 3). It **posts** rather than
/// sends: `App::mutate` notifies with its write lock dropped but still inside the changing call,
/// and a `SendMessageW` there would re-enter this procedure while a handler holds `&mut State`.
/// The window is an `isize`, not an `HWND`, so this is `Send + Sync` without an unsafe promise, as
/// [`grind_core::Observer`] requires.
struct Changed(isize, Option<Arc<AtomicU64>>);

impl grind_core::Observer for Changed {
    fn changed(&self) {
        if let Some(edits) = &self.1 {
            edits.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: posting to a window that has already been destroyed is defined — it fails and
        // returns an error, which is why the result is discarded rather than checked.
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.0 as *mut std::ffi::c_void)),
                WM_DOC_CHANGED,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

/// Have the window told of each change to `pane`'s document, and pay a sheet's long recalculations
/// itself (`recalculating.rs`).
fn watch(hwnd: HWND, pane: &Pane) {
    let window = hwnd.0 as isize;
    match pane {
        Pane::Sheet(sheet) => {
            sheet.app.set_observer(Arc::new(Changed(window, None)));
            sheet.app.defer_recalc(true);
        }
        Pane::Text(text) => text
            .app
            .set_observer(Arc::new(Changed(window, Some(text.edits.clone())))),
        // No document, so nothing can change.
        Pane::Welcome(_) => {}
    }
}

/// A document, read, with a window's worth of state round it and no window — shared by [`run`] and
/// [`render`], so a render is a second caller of every answer the window uses (decision 5). **The
/// caller decides the pane**, from `grind_core::kind` reading the bytes. `None` is the welcome
/// screen.
fn opened(kind: Option<DocumentKind>, path: Option<PathBuf>, theme: Theme) -> Result<Pane, String> {
    match (kind, path) {
        (None, _) => Ok(Pane::Welcome(Box::new(opened_welcome(theme)))),
        (Some(kind), Some(path)) => {
            let read = opening::read(&path, kind)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            let saves_to = read.imported.is_none().then_some(path);
            Ok(shown(read, saves_to, theme))
        }
        (Some(DocumentKind::Spreadsheet), None) => Ok(Pane::Sheet(Box::new(new_sheet(theme)?))),
        (Some(DocumentKind::Text), None) => {
            let mut text = text_pane(grind_text::App::new(), None, theme);
            text.say(opening_notice(None));
            Ok(Pane::Text(Box::new(text)))
        }
        (Some(DocumentKind::Presentation), None) => Err(opening::presentation()),
    }
}

/// The pane over what was read. An import has no `saves_to`: it is unsaved, with no file for Save
/// to write over.
fn shown(read: opening::Read, saves_to: Option<PathBuf>, theme: Theme) -> Pane {
    match read.document {
        opening::Document::Sheet(app) => {
            Pane::Sheet(Box::new(shown_sheet(*app, saves_to, read.imported, theme)))
        }
        opening::Document::Text(app, pages) => {
            let text = shown_text(*app, saves_to, read.imported, theme);
            text.session.adopt(*pages);
            Pane::Text(Box::new(text))
        }
    }
}

/// The welcome screen. Infallible, unlike the other two: there is nothing to read.
fn opened_welcome(theme: Theme) -> Welcome {
    Welcome {
        theme,
        page: welcome::Page::default(),
        hover: None,
        pressed: None,
        // The first card, so Enter on a fresh window makes a spreadsheet — the default answer to a
        // question that was at least put.
        focus: 0,
        surrogate: None,
    }
}

/// What the notice bar says over the document at `path` when its file ended in the middle.
fn cut_short(cut: bool, path: Option<&Path>) -> Option<String> {
    let path = path.filter(|_| cut)?;
    Some(grind_open::cut_short(&path.display().to_string()))
}

/// What the notice bar says over a document just opened: what its import lost or its file lacks, and what is wrong
/// with the person's settings.
fn opening_notice(import: Option<String>) -> Option<String> {
    let settings = grind_spell::preference::settings().notice();
    let said: Vec<String> = import.into_iter().chain(settings).collect();
    (!said.is_empty()).then(|| said.join(" "))
}

/// The word processor's pane over a document read from a file.
fn shown_text(
    app: grind_text::App,
    path: Option<PathBuf>,
    imported: Option<grind_open::Imported>,
    theme: Theme,
) -> Text {
    let mut lost = cut_short(app.is_cut_short(), path.as_deref());
    let mut text = text_pane(app, path, theme);
    // A loss on the notice bar, where a state the document is in belongs; a clean import says
    // nothing.
    if let Some(imported) = imported {
        text.imported = Some(PathBuf::from(imported.name));
        text.dirty = true;
        lost = imported.warning.map(|w| notice::import_warning(&w));
        text.import_report = Some(imported.report);
    }
    text.say(opening_notice(lost));
    text
}

/// The user guide's pane: named after it, and saying on the notice bar that it is read-only.
fn opened_guide(theme: Theme) -> Result<Text, String> {
    let app = grind_text::App::new();
    app.open_read_only(grind_open::USER_GUIDE_NAME, grind_open::USER_GUIDE)
        .map_err(|error| error.to_string())?;
    let mut text = text_pane(app, None, theme);
    text.imported = Some(PathBuf::from(grind_open::USER_GUIDE_NAME));
    text.say(Some(tr!("The user guide is read-only.").to_owned()));
    Ok(text)
}

/// A text pane over a document already read, its spelling and grammar checked.
fn text_pane(app: grind_text::App, path: Option<PathBuf>, theme: Theme) -> Text {
    let mut text = Text {
        app: Arc::new(app),
        recovery: Recovery::default(),
        touched: None,
        imported: None,
        path,
        theme,
        dirty: false,
        page: Page {
            status_h: text::geom::STATUS_H,
            dpi: 96,
            ..Page::default()
        },
        session: grind_print::session::Session::new(false),
        edits: Arc::new(AtomicU64::new(0)),
        seen: Cell::new(u64::MAX),
        zoom: 1.0,
        scroll_x: 0.0,
        tiles: RefCell::default(),
        rasteriser: RefCell::default(),
        editor: Editor::default(),
        dragging: false,
        column: None,
        // On, so that a document opened and immediately rendered shows its caret — and so that
        // two `--render-to` frames of one document are identical, which is what that flag is for.
        caret_on: true,
        banner: None,
        import_report: None,
        surrogate: None,
        show_names: false,
        needle: String::new(),
        hover: None,
        pressed: None,
        inspected: std::cell::RefCell::new(None),
        details: false,
        focus: None,
        // Remembered for every text document, as the grid's is for every spreadsheet.
        spelling: grind_spell::preference::load(DocumentKind::Text),
        checked: None,
        speller: None,
        grammar: grind_grammar::setting::Setting::load(),
    };
    text.check_spelling();
    text.check_grammar();
    text
}

/// The locale a new spreadsheet or format takes: grind's settings, else Windows' Region setting.
fn locale() -> Option<grind_sheet::locale::Locale> {
    grind_sheet::locale::from_environment_or(|| {
        // LOCALE_NAME_MAX_LENGTH.
        let mut name = [0u16; 85];
        // SAFETY: the call writes at most the slice's length, which it is given.
        let written = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut name) };
        let len = usize::try_from(written).ok()?.checked_sub(1)?;
        grind_sheet::locale::Locale::parse(&String::from_utf16_lossy(name.get(..len)?))
    })
}

/// A new, empty spreadsheet.
fn new_sheet(theme: Theme) -> Result<Sheet, String> {
    let app = grind_sheet::App::new();
    app.open_document(grind_sheet::Document {
        locale: locale(),
        ..Default::default()
    })
    .map_err(|error| error.to_string())?;
    Ok(shown_sheet(app, None, None, theme))
}

/// The grid's pane over a document read from a file, or a new one.
fn shown_sheet(
    app: grind_sheet::App,
    path: Option<PathBuf>,
    imported: Option<grind_open::Imported>,
    theme: Theme,
) -> Sheet {
    let mut lost = cut_short(app.is_cut_short(), path.as_deref());
    let mut sheet = opened_sheet_on(app, path, theme);
    if grind_sheet::fit::on_open() {
        sheet.show_fit();
    }
    // A loss on the notice bar, where a state the document is in belongs; a clean import says
    // nothing.
    if let Some(imported) = imported {
        sheet.imported = Some(PathBuf::from(imported.name));
        sheet.dirty = true;
        lost = imported.warning.map(|w| notice::import_warning(&w));
        sheet.import_report = Some(imported.report);
    }
    sheet.say(opening_notice(lost));
    sheet
}

fn opened_sheet_on(app: grind_sheet::App, path: Option<PathBuf>, theme: Theme) -> Sheet {
    let remembered = grind_spell::preference::load(DocumentKind::Spreadsheet);
    let first = app.first_shown_sheet();
    let mut sheet = Sheet {
        recalculating: None,
        app: Arc::new(app),
        recovery: Recovery::default(),
        touched: None,
        tabs: std::cell::RefCell::new(Vec::new()),
        path,
        imported: None,
        current: first,
        geom: GridGeom {
            format_h: draw::STRIP_H,
            strip_h: draw::STRIP_H,
            banner_h: 0.0,
            hint_h: 0.0,
            header_w: draw::HEADER_W,
            header_h: draw::HEADER_H,
            status_h: draw::STATUS_H,
            pane_w: 0.0,
            rows: Sizes::new(draw::ROW_H, MAX_ROWS, Vec::new()),
            cols: Sizes::new(draw::COL_W, MAX_COLS, Vec::new()),
            first_row: 0,
            first_col: 0,
            width: 0.0,
            height: 0.0,
            dpi: 96,
            zoom: 1.0,
            frozen_rows: 0,
            frozen_cols: 0,
            frozen_pane: (false, false),
        },
        theme,
        selection: Selection::default(),
        format_source: None,
        drag: None,
        resize: None,
        name_box: HWND::default(),
        name_box_open: false,
        editor: HWND::default(),
        editor_on_bar: false,
        mode: state::Mode::default(),
        dirty: false,
        banner: None,
        banner_action: None,
        freeze_offered: std::collections::HashSet::new(),
        filling: None,
        tab_held: None,
        offered: None,
        import_report: None,
        needle: String::new(),
        assist: assist::Assist::default(),
        text_completion: None,
        hint: Vec::new(),
        pointing: None,
        formulas: false,
        tape: None,
        trace: None,
        // **On**, as in the GNOME window, so a formula reads the same in both unless somebody says
        // otherwise. The reading is only shown; opening the cell brings back the text that will be
        // stored.
        friendly: true,
        ui_font: None,
        field_brush: None,
        surrogate: None,
        overlays: grind_sheet::view::Overlays::NONE,
        bar_hover: None,
        bar_pressed: None,
        inspected: std::cell::RefCell::new(None),
        details: false,
        chart_selected: None,
        chart_grab: None,
        spelling: remembered,
        spelling_on: match remembered {
            grind_spell::Setting::Off => grind_spell::Setting::Automatic,
            on => on,
        },
        checked: None,
        speller: None,
        settled: false,
        spell_stop: None,
    };
    sheet.check_spelling();
    sheet
}

/// Draw one frame of a document to a `.bmp` and exit — **no window, no compositor, no display**
/// (decision 5). Not a user feature: how custom drawing gets an assertable output, a refactor
/// proved one when the file comes back byte-identical. Everything that could differ between runs
/// is pinned: the size is a constant and the theme the flag's.
pub fn render(
    kind: Option<DocumentKind>,
    path: Option<PathBuf>,
    target: &std::path::Path,
    dark: bool,
) -> Result<(), String> {
    // COM, for `image.rs`'s WIC calls — a picture is measured in `relayout` and drawn in
    // `draw_text_frame`, and this windowless path has no `run`'s own guard to lean on.
    let _com = Com::new();
    // The palette is the **flag's**, never the machine's: two renders on two machines must be the
    // same bytes, and `--dark` is how the dark palette is looked at without a Windows machine set
    // to dark.
    let mode = if dark { Mode::Dark } else { Mode::Light };
    let mut pane = opened(kind, path, Theme::of(mode))?;
    let (w, h) = (f64::from(RENDER_W), f64::from(RENDER_H));
    let dib = Dib::new(RENDER_W, RENDER_H).ok_or("could not make the drawing surface")?;
    match &mut pane {
        Pane::Sheet(sheet) => {
            sheet.relayout(w, h, 96);
            draw_frame(dib.dc(), sheet);
        }
        Pane::Text(text) => {
            text.relayout(w, h, 96);
            draw_text_frame(dib.dc(), text, false);
        }
        // `--render-to shot.bmp` with no file draws the welcome screen — the only way to look at
        // it without a Windows machine.
        Pane::Welcome(state) => {
            state.relayout(w, h, 96);
            draw_welcome_frame(dib.dc(), state);
        }
    }
    std::fs::write(target, dib.bmp()).map_err(|error| format!("{}: {error}", target.display()))
}

/// Open a window on a document and pump messages until it closes. `path` is `None` for a new,
/// empty document of `kind`; `kind` is `None` when nobody named a document, which opens the
/// welcome screen. `drive` is a script to play into it.
pub fn run(
    kind: Option<DocumentKind>,
    path: Option<PathBuf>,
    drive: Option<crate::args::Drive>,
) -> Result<(), String> {
    // Before *any* window exists: per-monitor v2 cannot be set once a window has been created, and
    // asking late fails silently and leaves a system-DPI-aware window, stretched and blurry at
    // 150%. Best-effort, since it also fails when a manifest set an awareness already.
    // SAFETY: no arguments to outlive the call.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // COM, for as long as there is a window: `IFileDialog` is a COM object and needs an
    // apartment, and this is the one place with a lifetime long enough to be it. An application
    // that never opens a file dialog pays for one `CoInitializeEx`.
    let _com = Com::new();

    let state = opened(kind, path.clone(), theme::current())?;

    let class = gdi::wide(CLASS_NAME);
    let title = gdi::wide(&state.title());

    STATE.with_borrow_mut(|slot| slot.pending = Some(state));

    // SAFETY: the class name and title buffers outlive the calls.
    unsafe {
        let instance = GetModuleHandleW(None).map_err(|error| format!("no module: {error}"))?;
        let wc = WNDCLASSW {
            // `CS_DBLCLKS` is what makes `WM_LBUTTONDBLCLK` arrive at all: without it Windows
            // sends two plain clicks and a grid has no way to tell a double one apart from a
            // fast pair. It is a class style, so it has to be right before the first window.
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: PCWSTR(class.as_ptr()),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            // `grind.rc`'s icon 1, for the title bar and the taskbar: Windows takes neither from
            // the executable by itself.
            hIcon: LoadIconW(
                Some(instance.into()),
                PCWSTR(std::ptr::without_provenance(ICON)),
            )
            .unwrap_or_default(),
            // No class brush at all: `WM_ERASEBKGND` is answered below and every pixel is
            // written by the painter, so a brush here would only be a flash of the wrong
            // colour before each frame.
            ..Default::default()
        };
        if RegisterClassW(&raw const wc) == 0 {
            return Err("could not register the window class".into());
        }

        let hwnd = CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE::default(),
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_VSCROLL | WS_HSCROLL,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            None,
            None::<HMENU>,
            Some(instance.into()),
            None,
        )
        .map_err(|error| format!("could not create the window: {error}"))?;

        let _ = ShowWindow(hwnd, SW_SHOW);
        // A second call: the first takes the launcher's STARTUPINFO over its argument.
        let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        recall_window(hwnd);
        let _ = UpdateWindow(hwnd);
        if let Some(drive) = drive {
            crate::drive::start(hwnd, drive);
        }
        offer_recovery(hwnd, path.as_deref());

        // `GetMessageW` has three answers, not two: positive for a message, zero for `WM_QUIT`,
        // and **-1 for an error** — on a destroyed window, say. `.as_bool()` is true for -1, so
        // the obvious loop spins forever on the one case that most needs to end.
        let mut message = MSG::default();
        while GetMessageW(&raw mut message, None, 0, 0).0 > 0 {
            relay(hwnd, &message);
            recalculating::replay(hwnd, |message| relay(hwnd, message));
        }
    }
    Ok(())
}

/// Hand a message to the window it is for.
fn relay(hwnd: HWND, message: &MSG) {
    // SAFETY: a message of this thread's queue, and nothing is borrowed while it is dispatched.
    unsafe {
        // Enter, Escape, Tab and the arrows inside a child `EDIT` never reach its parent: the
        // control eats them, and with no dialog manager nothing turns them into a command. So
        // the pump relays them (`WM_CHILD_KEY`) and asks rather than decides: it reaches no
        // state, and the window answers whether the key was claimed.
        if message.message == WM_KEYDOWN
            && GetParent(message.hwnd).is_ok_and(|parent| parent == hwnd)
            && SendMessageW(
                hwnd,
                WM_CHILD_KEY,
                Some(WPARAM(message.wParam.0)),
                Some(LPARAM(message.hwnd.0 as isize)),
            )
            .0 != 0
        {
            return;
        }
        let _ = TranslateMessage(message);
        DispatchMessageW(message);
    }
}

/// The window's state: `pending` from [`run`] until `WM_NCCREATE` names its window.
#[derive(Default)]
struct Slot {
    pending: Option<Pane>,
    window: Option<(HWND, Pane)>,
}

thread_local! {
    static STATE: RefCell<Slot> = RefCell::default();
    static AFTER: RefCell<Vec<Box<dyn FnOnce()>>> = RefCell::default();
}

/// Run `action` once the current [`with_pane`] has released its borrow: for a call that Windows
/// answers with a message sent straight back, such as `SetScrollInfo` changing the client area.
fn after_borrow(action: impl FnOnce() + 'static) {
    AFTER.with_borrow_mut(|after| after.push(Box::new(action)));
}

/// Run `f` with `hwnd`'s state, if it has any yet. The borrow lives only for the call: **nothing
/// that dispatches a message may be called from inside `f`**, and in a debug build doing so
/// panics rather than answering the nested message with `None`.
fn with_pane<T>(hwnd: HWND, f: impl FnOnce(&mut Pane) -> T) -> Option<T> {
    let answer = borrow_pane(hwnd, f);
    for action in AFTER.take() {
        action();
    }
    answer
}

fn borrow_pane<T>(hwnd: HWND, f: impl FnOnce(&mut Pane) -> T) -> Option<T> {
    STATE.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            crate::drive::reentered();
            debug_assert!(
                false,
                "a message re-entered the window while its state was borrowed"
            );
            return None;
        };
        match &mut slot.window {
            Some((window, pane)) if *window == hwnd => Some(f(pane)),
            _ => None,
        }
    })
}

/// Whether this message arrived inside a call that has the window's state.
fn state_borrowed() -> bool {
    STATE.with(|slot| slot.try_borrow_mut().is_err())
}

/// The same, for a handler that only means anything to the spreadsheet — `None` when the window
/// is showing a text document, which is what makes "this verb belongs to the other pane" a
/// missing answer rather than a wrong one.
pub fn with_sheet<T>(hwnd: HWND, f: impl FnOnce(&mut Sheet) -> T) -> Option<T> {
    with_pane(hwnd, |pane| pane.sheet_mut().map(f)).flatten()
}

/// And for the word processor's.
fn with_text<T>(hwnd: HWND, f: impl FnOnce(&mut Text) -> T) -> Option<T> {
    with_pane(hwnd, |pane| pane.text_mut().map(f)).flatten()
}

/// Ask `f` about the spreadsheet as a screen reader finds it (`uia.rs`), and where it is drawn.
pub fn scene<T>(
    hwnd: HWND,
    f: impl FnOnce(&grind_sheet::place::Scene, &GridGeom) -> T,
) -> Option<T> {
    with_sheet(hwnd, |state| {
        let geom = &state.geom;
        let view = (
            crate::sheet::a11y::rows(geom),
            crate::sheet::a11y::cols(geom),
        );
        let (app, sheet) = (&state.app, state.current);
        let scene =
            grind_sheet::place::Scene::new(app, sheet, view, state.selection, state.overlays);
        f(&scene, geom)
    })
}

/// Select the cell at `at` of the sheet shown.
pub fn go_to(hwnd: HWND, at: Pos) {
    with_sheet(hwnd, |state| state.selection = Selection::at(at));
    refresh(hwnd);
}

/// Enter `text` in the cell at `at` of the sheet shown, as if it was typed there.
pub fn type_into(hwnd: HWND, at: Pos, text: &str) -> Result<(), String> {
    let entered = with_sheet(hwnd, |state| {
        (state.app).enter(state.current, at, text, RecalcMode::Document)
    });
    refresh(hwnd);
    entered
        .ok_or("no spreadsheet")?
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// Where a script's clicks are counted from: the document's top left corner, in the client area.
pub fn document_corner(hwnd: HWND) -> (i32, i32) {
    with_pane(hwnd, |pane| match pane {
        Pane::Sheet(sheet) => {
            let geom = &sheet.geom;
            let corner = geom.cell_rect(geom.first_row, geom.first_col);
            (corner.x as i32, corner.y as i32)
        }
        Pane::Text(text) => {
            let body = text.page.body();
            (body.x as i32, body.y as i32)
        }
        Pane::Welcome(_) => (0, 0),
    })
    .unwrap_or_default()
}

/// What the window shows, for the menus it has.
pub fn surface(hwnd: HWND) -> menu::Surface {
    with_pane(hwnd, |pane| pane.surface()).unwrap_or(menu::Surface::Welcome)
}

extern "system" fn wndproc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if let Some(answer) = crate::drive::message(message, wparam, lparam, hwnd) {
        return answer;
    }
    if recalculating::hold_back(hwnd, message, wparam, lparam) {
        return LRESULT(0);
    }
    match message {
        WM_NCCREATE => {
            STATE.with_borrow_mut(|slot| {
                slot.window = slot.pending.take().map(|pane| (hwnd, pane));
            });
            // SAFETY: the default handler, with the arguments it was given.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_CREATE => {
            with_pane(hwnd, |pane| {
                let theme = theme::current();
                pane.retheme(theme);
                theme::apply_window_chrome(hwnd, theme);
                // The modals paint themselves in this palette too, and cannot be handed it
                // at the call site — `dialog::use_theme` says why — and so does the bar.
                dialog::use_theme(theme);
                menubar::set_theme(theme);
                // Registered here rather than in `opened`: it needs a window to post to, and a
                // document read before there is one must not arrive as a change the user made
                // — so no "loading" flag is needed.
                watch(hwnd, pane);
            });
            build_menu(hwnd);
            make_children(hwnd);
            // SAFETY: this window, which now takes files dropped from Explorer.
            unsafe { windows::Win32::UI::Shell::DragAcceptFiles(hwnd, true) };
            refresh(hwnd);
            LRESULT(0)
        }
        WM_DROPFILES => {
            dropped_files(hwnd, windows::Win32::UI::Shell::HDROP(wparam.0 as *mut _));
            LRESULT(0)
        }
        // The menu bar is this shell's own, drawn in the band above the client area that
        // Windows' would have taken (`menubar.rs`): the band is reserved here, painted on every
        // non-client repaint, and is the menu as far as hit-testing goes.
        WM_NCCALCSIZE => menubar::nc_calc_size(hwnd, wparam, lparam),
        WM_NCPAINT => {
            // SAFETY: the default frame first, with the message's own arguments.
            let result = unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
            menubar::nc_paint(hwnd);
            result
        }
        WM_NCACTIVATE => {
            // SAFETY: as above.
            let result = unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
            menubar::nc_paint(hwnd);
            result
        }
        WM_NCHITTEST => menubar::nc_hit(hwnd, lparam).unwrap_or_else(|| {
            // SAFETY: the default answer, with the message's own arguments.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }),
        WM_NCMOUSEMOVE => {
            menubar::nc_mouse_move(hwnd, lparam);
            // SAFETY: the default answer, with the message's own arguments.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_NCMOUSELEAVE => {
            menubar::nc_mouse_leave(hwnd);
            // SAFETY: the default answer, with the message's own arguments.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_NCLBUTTONDOWN if wparam.0 == HTMENU as usize => {
            if let Some(command) = menubar::nc_button_down(hwnd, lparam).and_then(menu::command_for)
            {
                do_command(hwnd, command);
            }
            LRESULT(0)
        }
        // Alt+Down, Alt+Shift+P and Alt+Shift+arrow. Alt makes them system keys, which would
        // otherwise reach the menu bar as letters no title has.
        WM_SYSKEYDOWN if let Some(command) = system_accelerator(hwnd, wparam.0 as u32) => {
            do_command(hwnd, command);
            LRESULT(0)
        }
        // Alt, F10 and Alt+letter, which Windows turns into this whether or not a window has a
        // bar of its own — and the drawn one answers it.
        WM_SYSCOMMAND if (wparam.0 & 0xfff0) == SC_KEYMENU as usize => {
            match menubar::key_menu(hwnd, lparam.0 as u32) {
                Some(picked) => {
                    if let Some(command) = picked.and_then(menu::command_for) {
                        do_command(hwnd, command);
                    }
                    LRESULT(0)
                }
                // SAFETY: Alt+Space, the window menu, handed back.
                None => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
            }
        }
        // Nothing to erase: the painter writes every pixel of the client area onto a back
        // buffer and blits it in one move, so letting the default erase first would show the
        // class brush for a frame. Answering non-zero is the documented way to say "done".
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            refresh(hwnd);
            LRESULT(0)
        }
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == FLASH_TIMER => {
            flash_tick(hwnd);
            LRESULT(0)
        }
        WM_VSCROLL => {
            scroll(hwnd, wparam, true);
            LRESULT(0)
        }
        WM_HSCROLL => {
            scroll(hwnd, wparam, false);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            mouse_move(hwnd, lparam);
            LRESULT(0)
        }
        // The two-headed arrow over a header boundary, and while one is being dragged — the
        // pointer is reset to the class cursor by every `WM_SETCURSOR`, so it is answered here or
        // not at all.
        WM_SETCURSOR if set_resize_cursor(hwnd) => LRESULT(1),
        WM_LBUTTONDOWN => {
            button_down(hwnd, lparam);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            button_up(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            double_click(hwnd, lparam);
            LRESULT(0)
        }
        // A right click, **and** Shift+F10 or the Menu key — Windows sends this one message for
        // all three, so the context menus answer the keyboard for free. `lparam`'s point is in
        // *screen* coordinates here, and `(-1, -1)` exactly when the keyboard asked.
        WM_CONTEXTMENU => {
            context_menu(hwnd, lparam);
            LRESULT(0)
        }
        // A menu is about to open, from the bar or a right click (`TrackPopupMenuEx` sends this
        // too). The checks that depend on the selection — the active cell's currency, the strip's
        // toggles — are set here, since `build_menu` runs only when the pane changes.
        // Where the highlight is, for the bar's Left and Right: a submenu's to open or close, or
        // the bar's to move along. `0xFFFF` with no menu is the menu closing.
        WM_MENUSELECT => {
            let flags = (wparam.0 >> 16) as u32 & 0xFFFF;
            if !(flags == 0xFFFF && lparam.0 == 0) {
                menubar::menu_select(HMENU(lparam.0 as *mut std::ffi::c_void), flags);
            }
            LRESULT(0)
        }
        WM_INITMENUPOPUP => {
            name_history(hwnd, HMENU(wparam.0 as *mut std::ffi::c_void));
            check_format(hwnd, HMENU(wparam.0 as *mut std::ffi::c_void));
            check_chart_kind(hwnd, HMENU(wparam.0 as *mut std::ffi::c_void));
            LRESULT(0)
        }
        // A character, after the keyboard layout and after the IME — which is why a printable
        // key is decided here and not in `WM_KEYDOWN`. Deciding "is this printable" on a
        // virtual-key code is the bug that makes an accented character unable to start an edit.
        WM_CHAR => {
            if typed_char(hwnd, wparam.0 as u32) {
                LRESULT(0)
            } else {
                // SAFETY: the default answer, with the message's own arguments.
                unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
            }
        }
        WM_KEYDOWN => {
            if key_down(hwnd, wparam.0 as u32) {
                LRESULT(0)
            } else {
                // SAFETY: the default answer, with the message's own arguments.
                unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
            }
        }
        // A composing IME is about to show its windows — moved to the caret first. The text
        // pane draws the composition itself; anywhere else the IME does.
        WM_IME_STARTCOMPOSITION => {
            position_ime_composition(hwnd);
            if is_text(hwnd) {
                return LRESULT(0);
            }
            // SAFETY: the arguments this message came with, unchanged.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        // The text pane sets a composition in its line (`text_ime_composition`), so the IME's
        // own composition window is not shown there; its candidate list still is.
        WM_IME_SETCONTEXT if is_text(hwnd) => {
            let shown = LPARAM(lparam.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize));
            // SAFETY: the arguments this message came with, less one flag the IME reads.
            unsafe { DefWindowProcW(hwnd, message, wparam, shown) }
        }
        // Answered here, not by `DefWindowProcW`, which would send the result again as `WM_CHAR`s.
        WM_IME_COMPOSITION if is_text(hwnd) => {
            text_ime_composition(hwnd, lparam);
            LRESULT(0)
        }
        WM_IME_ENDCOMPOSITION if is_text(hwnd) => {
            text_compose(hwnd, None);
            LRESULT(0)
        }
        // A key that went to one of the child `EDIT`s, relayed by the pump in `run`.
        WM_CHILD_KEY => LRESULT(isize::from(child_key(
            hwnd,
            wparam.0 as u32,
            HWND(lparam.0 as *mut std::ffi::c_void),
        ))),
        // A menu item (`lparam` is zero) or a notification from a child control (it is not).
        // Win32 puts both through one message and tells them apart by that, which is why the
        // control ids are below `menu::FIRST_ID` rather than merely different.
        WM_COMMAND => {
            let id = (wparam.0 & 0xffff) as u16;
            let code = ((wparam.0 >> 16) & 0xffff) as u32;
            match (lparam.0, code, usize::from(id)) {
                (0, _, _) => {
                    if let Some(command) = menu::command_for(id) {
                        do_command(hwnd, command);
                    }
                }
                // The name box lost the focus without being finished — a click on the grid, or
                // Alt+Tab. Closing without committing is what every address box does.
                (_, EN_KILLFOCUS, ID_NAME_BOX) => close_name_box(hwnd, false),
                // The editor lost it, which is *not* the same answer: a half-typed cell that
                // vanishes because the user clicked elsewhere is lost work, and every
                // spreadsheet commits instead.
                (_, EN_KILLFOCUS, ID_EDITOR) if state_borrowed() => {
                    crate::drive::reentered();
                    // Later rather than never: it carries what was typed.
                    // SAFETY: the message as it came, posted to this window.
                    unsafe {
                        let _ = PostMessageW(Some(hwnd), message, wparam, lparam);
                    }
                }
                (_, EN_KILLFOCUS, ID_EDITOR) => commit_edit(hwnd, None),
                // An in-cell edit is mirrored on the drawn formula bar as it is typed, so the
                // strip — and only the strip — is repainted per keystroke.
                (_, EN_CHANGE, ID_EDITOR) => editor_changed(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        // The document changed under us, posted by `Changed`. Every path that edits arrives
        // here, which is what makes the title's `*` impossible to forget.
        WM_DOC_CHANGED => {
            with_sheet(hwnd, |state| state.inspected.replace(None));
            let title = with_pane(hwnd, |pane| {
                pane.edited();
                pane.title()
            });
            if let Some(title) = title {
                let wide = gdi::wide(&title);
                // SAFETY: the borrow is released; the buffer is a NUL-terminated local.
                unsafe {
                    let _ = SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            recalculating::pay(hwnd);
            LRESULT(0)
        }
        // The child `EDIT`s are drawn by Windows and not by this shell, so this is the only
        // place they can be made to follow the theme — a white field in a dark window is the
        // one thing that makes a GDI shell look half-finished.
        WM_CTLCOLOREDIT => {
            // SAFETY: `wparam` is the control's `HDC` for this message, live for its duration.
            // The brush is owned by the state and outlives every paint that uses it, which is
            // what this message requires of the value it is given back.
            let brush = unsafe {
                let dc = HDC(wparam.0 as *mut std::ffi::c_void);
                with_sheet(hwnd, |state| {
                    SetBkMode(dc, OPAQUE);
                    SetTextColor(dc, COLORREF(state.theme.text.colorref()));
                    SetBkColor(dc, COLORREF(state.theme.card.colorref()));
                    let field = state.theme.card;
                    state
                        .field_brush
                        .get_or_insert_with(|| Brush::solid(field))
                        .handle()
                })
            };
            match brush {
                Some(brush) => LRESULT(brush.0 as isize),
                // SAFETY: no state yet, so the default answer with the arguments it was given.
                None => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
            }
        }
        // The X, Alt+F4 and Exit all arrive here, which makes them one verb — and this is the last
        // point where "cancel" is still an answer.
        WM_CLOSE => {
            close(hwnd);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            wheel(hwnd, wparam);
            LRESULT(0)
        }
        // The system caret exists only while this window has focus — `CreateCaret` is per-thread,
        // and a dialog or another application taking focus must not find one left behind.
        WM_SETFOCUS => {
            if is_text(hwnd) {
                place_system_caret(hwnd);
            }
            LRESULT(0)
        }
        WM_GETOBJECT => crate::uia::answer(hwnd, wparam, lparam).unwrap_or_else(|| {
            // SAFETY: the default handler, with the arguments it was given.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }),
        WM_KILLFOCUS => {
            crate::uia::forget();
            if is_text(hwnd) {
                // SAFETY: paired with `place_system_caret`'s `CreateCaret`; destroying with none
                // showing is documented as harmless, which covers the grid's own case for free.
                unsafe {
                    let _ = DestroyCaret();
                }
            }
            LRESULT(0)
        }
        // The user changed the theme while the window was open. `WM_SETTINGCHANGE` is sent for
        // many settings, so the registry is re-read rather than the message trusted.
        WM_SETTINGCHANGE => {
            // SAFETY: one borrow, released before the repaint is asked for; nothing inside runs
            // a nested message loop.
            unsafe {
                with_pane(hwnd, |pane| {
                    let theme = theme::current();
                    // The cached brush is the old palette's; `retheme` drops it, and the next
                    // `WM_CTLCOLOREDIT` makes one in the new one.
                    pane.retheme(theme);
                    theme::apply_window_chrome(hwnd, theme);
                    // The modals paint themselves in this palette too, and cannot be handed it
                    // at the call site — `dialog::use_theme` says why — and so does the bar.
                    dialog::use_theme(theme);
                    menubar::set_theme(theme);
                });
                menubar::nc_paint(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, false);
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
        }
        // The window has moved to a monitor with a different scaling. Windows suggests a
        // rectangle that keeps it the same *physical* size; taking it is what makes the drag
        // between two monitors look like one continuous window rather than a jump.
        WM_DPICHANGED => {
            // SAFETY: `lparam` is the suggested `RECT` for this message.
            unsafe {
                let suggested = &*(lparam.0 as *const windows::Win32::Foundation::RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
            refresh(hwnd);
            LRESULT(0)
        }
        // Windows shuts down and ends the program once this returns, so the last edits are written
        // now, by dropping what keeps the copy.
        WM_ENDSESSION if wparam.0 != 0 => {
            heed_changes(hwnd);
            let kept = with_pane(hwnd, |pane| pane.recovery().map(std::mem::take));
            drop(kept);
            LRESULT(0)
        }
        WM_DESTROY => {
            crate::uia::close(hwnd);
            // SAFETY: ends the message loop in `run`; nothing is freed here.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // The last message this window receives, so the state is dropped here — after the slot is
        // released, so a message arriving from within the drop finds no state.
        WM_NCDESTROY => {
            drop(STATE.with_borrow_mut(|slot| slot.window.take()));
            // SAFETY: the default handler, with the arguments it was given.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        // SAFETY: the default handler, with the arguments it was given.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// Recompute everything derived from the document and the client area, then repaint — one
/// function, since a different sheet has different tracks, which move the active cell, which moves
/// the child control on it, and each changes the frame and the title. Every path touching the
/// document ends here.
pub fn refresh(hwnd: HWND) {
    if is_welcome(hwnd) {
        welcome_refresh(hwnd);
        return;
    }
    if is_text(hwnd) {
        text_refresh(hwnd);
        return;
    }
    let rect = gdi::client_rect(hwnd);
    // SAFETY: `hwnd` is this window's; `GetDpiForWindow` needs nothing else.
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let after = with_sheet(hwnd, |state| {
        state.reconsider_spelling();
        state.say_offer();
        state.relayout(
            f64::from(rect.right - rect.left),
            f64::from(rect.bottom - rect.top),
            dpi,
        );
        // A window that grew or changed monitor may now show the active cell where it did
        // not, and — more to the point — may not show it any more.
        state.reveal();
        state.maybe_offer_freeze_header();
        sync_scrollbars(hwnd, state);
        // At most one child is ever up: the name box and the editor are opened by the same
        // keys, and each closes the other on its way in.
        if state.name_box_open {
            Some((state.name_box, state.geom.name_box_rect()))
        } else if state.mode.is_editing() {
            Some((state.editor, state.editor_rect()))
        } else {
            None
        }
    });
    // The title is the *window's* rather than the pane's, so it is asked for separately — one more
    // borrow, taken and released like every other.
    let title = with_pane(hwnd, |pane| pane.title());
    let (Some(child), Some(title)) = (after, title) else {
        return;
    };
    // SAFETY: the borrow above is released. `MoveWindow` on a visible child and `SetWindowTextW`
    // both dispatch messages, so they belong out here. The title is compared first, since this
    // runs on every `WM_SIZE` and rewriting the caption every pixel of a resize makes it flicker.
    unsafe {
        if let Some((edit, rect)) = child {
            move_to(edit, rect, true);
        }
        if window_text(hwnd) != title {
            let wide = gdi::wide(&title);
            let _ = SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// Put a child control on one of the geometry's rectangles — the one place `Rect`'s floats become
/// Win32's integers.
fn move_to(child: HWND, rect: Rect, repaint: bool) {
    // SAFETY: `child` is one of this window's controls and outlives the call.
    unsafe {
        let _ = MoveWindow(
            child,
            rect.x.round() as i32,
            rect.y.round() as i32,
            rect.w.round() as i32,
            rect.h.round() as i32,
            repaint,
        );
    }
}

/// Append a menu's items to `popup`, a submenu as a popup of its own, filtered the same way.
///
/// # Safety
///
/// `popup` must be a live menu this thread owns.
unsafe fn fill_popup(
    popup: HMENU,
    items: Vec<Item>,
    surface: menu::Surface,
    checked: &dyn Fn(Command) -> Option<bool>,
) {
    // SAFETY: the caller's menu; every label buffer outlives the `AppendMenuW` that reads it, and
    // a submenu appended with `MF_POPUP` belongs to `popup` and is destroyed with it.
    unsafe {
        let mut taken = Vec::new();
        for item in items {
            match item {
                Item::Separator => {
                    let _ = AppendMenuW(popup, MF_SEPARATOR, 0, PCWSTR::null());
                }
                Item::Sub { label, items } => {
                    let Ok(sub) = CreatePopupMenu() else {
                        continue;
                    };
                    fill_popup(sub, menu::shown(items, surface), surface, checked);
                    let label = gdi::wide(&menu::spoken(label, &mut taken));
                    let _ = AppendMenuW(popup, MF_POPUP, sub.0 as usize, PCWSTR(label.as_ptr()));
                }
                Item::Verb { command, label } => {
                    let label = gdi::wide(&menu::spoken(label, &mut taken));
                    let _ = AppendMenuW(
                        popup,
                        MF_STRING,
                        usize::from(command.id()),
                        PCWSTR(label.as_ptr()),
                    );
                    if let Some(on) = checked(command) {
                        let flag = if on { MF_CHECKED } else { MF_UNCHECKED };
                        let _ =
                            CheckMenuItem(popup, u32::from(command.id()), (MF_BYCOMMAND | flag).0);
                    }
                }
            }
        }
    }
}

/// The menu bar, built from [`menu::MENUS`] (decision 4): a command's id comes from its position,
/// so two items cannot share a `WM_COMMAND` id, and reachability is checked on Linux.
///
/// Every item the pane has no answer for (`menu::applies_to`) is **left out**, via
/// `menu::items_for`/`menu::menu_has_items`, rather than greyed: greying left the sheet's many
/// verbs visible and dead over a text document. A menu left empty — `&Sheet`/`&Data` on the text
/// pane — is not put in the bar. Rebuilt when the pane changes (`adopt`), not the selection; a
/// stale accelerator for a command with no item still reaches `do_command`, whose per-pane no-ops
/// make that safe.
fn build_menu(hwnd: HWND) {
    // The role overlay has no meaning on the text pane (`CellRole` is the grid's alone), so it
    // reads `false` there rather than a second flag nothing ever sets.
    let findings_on = with_sheet(hwnd, |state| state.overlays.findings).unwrap_or(false);
    let (surface, roles_on, names_on, friendly_on, formulas_on, spelling_on, grammar) =
        with_pane(hwnd, |pane| {
            let surface = pane.surface();
            match pane {
                Pane::Sheet(sheet) => (
                    surface,
                    sheet.overlays.roles,
                    sheet.overlays.names,
                    sheet.friendly,
                    sheet.formulas,
                    sheet.spelling != grind_spell::Setting::Off,
                    (false, false),
                ),
                Pane::Text(text) => (
                    surface,
                    false,
                    text.show_names,
                    false,
                    false,
                    text.spelling != grind_spell::Setting::Off,
                    (text.grammar.check, text.grammar.style),
                ),
                // No document, so none of the checkmarks means anything — and `items_for`
                // leaves every menu they live in out of the bar anyway.
                Pane::Welcome(_) => (surface, false, false, false, false, false, (false, false)),
            }
        })
        .unwrap_or((
            menu::Surface::Welcome,
            false,
            false,
            false,
            false,
            false,
            (false, false),
        ));
    // SAFETY: every label buffer outlives the `AppendMenuW` that reads it — Windows copies the
    // string — and the bar belongs to the window from `SetMenu` until it is destroyed with it.
    unsafe {
        let Ok(bar) = CreateMenu() else { return };
        let (mut titles, mut taken) = (Vec::new(), Vec::new());
        let mut popups = Vec::new();
        let details_on = with_sheet(hwnd, |state| state.details)
            .or_else(|| with_text(hwnd, |text| text.details))
            .unwrap_or(false);
        let checked = |command: Command| match command {
            // The overlays and the readings are this bar's checkable items, each read once above.
            Command::ToggleRoles => Some(roles_on),
            Command::ToggleFindings => Some(findings_on),
            Command::ToggleNames => Some(names_on),
            Command::ToggleFriendly => Some(friendly_on),
            Command::DetailsPane => Some(details_on),
            Command::ToggleFormulas => Some(formulas_on),
            Command::ToggleSpelling => Some(spelling_on),
            Command::FitOnOpen => Some(grind_sheet::fit::on_open()),
            Command::ToggleGrammar => Some(grammar.0),
            Command::GrammarStyle => Some(grammar.1),
            _ => None,
        };
        for menu in menu::MENUS {
            // A menu with nothing this pane answers to — `Sheet`/`Data` on the text pane — is
            // left out of the bar entirely rather than added with an
            // empty popup under its title.
            if !menu::menu_has_items(menu, surface) {
                continue;
            }
            let Ok(popup) = CreatePopupMenu() else {
                continue;
            };
            fill_popup(popup, menu::items_for(menu, surface), surface, &checked);
            let title = menu::spoken(menu.title, &mut taken);
            let wide = gdi::wide(&title);
            let _ = AppendMenuW(bar, MF_POPUP, popup.0 as usize, PCWSTR(wide.as_ptr()));
            titles.push(title);
            popups.push(popup);
        }
        // Kept rather than attached: attaching it is what would bring Windows' own bar back, and
        // the bar is drawn by `menubar.rs` in the band Windows' own would have taken.
        menubar::install(hwnd, bar, titles, popups);
    }
}

/// Whether a `WM_CONTEXTMENU` is about a chart — under the pointer (which it then selects, as a
/// right click on a cell moves the selection) or, from the keyboard, the one already selected.
fn context_on_chart(hwnd: HWND, lparam: LPARAM) -> bool {
    let (x, y) = point(lparam);
    let mut at = POINT {
        x: x.round() as i32,
        y: y.round() as i32,
    };
    let keyboard = (x, y) == (-1.0, -1.0);
    if !keyboard {
        // SAFETY: `hwnd` is this window's and `at` is a live local.
        unsafe {
            let _ = ScreenToClient(hwnd, &raw mut at);
        }
    }
    let on = with_sheet(hwnd, |state| {
        if keyboard {
            return state.chart_now().is_some();
        }
        let charts = state.app.charts(state.current).unwrap_or_default();
        let (x, y) = (f64::from(at.x), f64::from(at.y));
        match crate::sheet::chart::hit(&charts, &state.geom, state.chart_now(), x, y) {
            Some((index, _)) => {
                state.chart_selected = Some((state.current, index));
                true
            }
            None => false,
        }
    }) == Some(true);
    if on {
        // SAFETY: no borrow held.
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
            let _ = UpdateWindow(hwnd);
        }
    }
    on
}

/// The verb a key held with Alt asks of the document on show, if any.
fn system_accelerator(hwnd: HWND, vk: u32) -> Option<Command> {
    let command = menu::accelerator(keymap::key_for(vk), mods())?;
    let kind = if is_text(hwnd) {
        grind_core::DocumentKind::Text
    } else {
        with_sheet(hwnd, |_| grind_core::DocumentKind::Spreadsheet)?
    };
    menu::applies_to(command, kind).then_some(command)
}

/// The grid's context menu: the verbs of whole rows, of whole columns, or of cells, whichever are
/// selected once a click outside the selection has moved it to what is under the pointer.
fn grid_context(hwnd: HWND, lparam: LPARAM) -> &'static [Command] {
    let (x, y) = point(lparam);
    if (x, y) != (-1.0, -1.0) {
        let mut at = POINT {
            x: x.round() as i32,
            y: y.round() as i32,
        };
        // SAFETY: `hwnd` is this window's and `at` is a live local.
        unsafe {
            let _ = ScreenToClient(hwnd, &raw mut at);
        }
        if !settle_edit(hwnd) {
            return &[];
        }
        with_sheet(hwnd, |state| {
            let clicked = match state.geom.hit(f64::from(at.x), f64::from(at.y)) {
                Hit::Cell { row, col } => Selection::at(Pos::new(row, col)),
                Hit::ColHeader(col) => Selection::whole_col(col),
                Hit::RowHeader(row) => Selection::whole_row(row),
                Hit::Corner | Hit::Chrome => return,
            };
            state.selection = state.selection.or_clicked(clicked);
        });
        refresh(hwnd);
    }
    let selection = with_sheet(hwnd, |state| state.selection).unwrap_or_default();
    match (selection.is_rows(), selection.is_cols()) {
        (true, false) => &[
            Command::Cut,
            Command::Copy,
            Command::Paste,
            Command::ClearCells,
            Command::InsertRows,
            Command::InsertRowsBelow,
            Command::DeleteRows,
            Command::HideRows,
            Command::ShowRows,
            Command::RowHeight,
            Command::FitRows,
        ],
        (false, true) => &[
            Command::Cut,
            Command::Copy,
            Command::Paste,
            Command::ClearCells,
            Command::InsertCols,
            Command::InsertColsRight,
            Command::DeleteCols,
            Command::HideColumns,
            Command::ShowColumns,
            Command::ColumnWidth,
            Command::FitColumns,
            Command::DataBars,
        ],
        _ => &[
            Command::Cut,
            Command::Copy,
            Command::Paste,
            Command::ClearCells,
            Command::InsertRows,
            Command::InsertRowsBelow,
            Command::InsertCols,
            Command::InsertColsRight,
            Command::Comment,
            Command::ChooseEntry,
            Command::InsertToday,
            Command::PickDate,
            Command::AcceptEntries,
            Command::DataBars,
            Command::LinkCell,
            Command::FollowLink,
            Command::NumberFormat,
            Command::ClearFormatting,
            Command::CurrencyEuro,
            Command::CurrencyDollar,
            Command::CurrencyPound,
            Command::CurrencyMore,
        ],
    }
}

/// The context menus: the grid's ([`grid_context`]), the text pane's clipboard verbs plus
/// the strip's five toggles — a fixed list of real [`Command`]s from [`menu::MENUS`], so a
/// click here reaches the handler a click on the bar would.
fn context_menu(hwnd: HWND, lparam: LPARAM) {
    // The welcome screen's own: the three cards, which is what a right click on a screen made of
    // three choices can usefully offer. Clipboard verbs would be items over nothing.
    let on_tab = context_on_tab(hwnd, lparam);
    let on_summary = !on_tab && context_on_summary(hwnd, lparam);
    let on_chart = !on_tab && !is_welcome(hwnd) && !is_text(hwnd) && context_on_chart(hwnd, lparam);
    let commands: &[Command] = if is_welcome(hwnd) {
        &[Command::NewSheet, Command::NewText, Command::Open]
    } else if on_chart {
        // A chart's own menu, over the chart `context_on_chart` has just selected — the
        // verbs every window offers there, each of which has its key on a selected chart too.
        &[
            Command::ChartToBar,
            Command::ChartToLine,
            Command::ChartToPie,
            Command::ChartToArea,
            Command::RestyleChart,
            Command::MoveChart,
            Command::ExportChart,
            Command::DeleteChart,
        ]
    } else if on_summary {
        &[
            Command::CopyTotal,
            Command::InsertSum,
            Command::InsertCount,
            Command::InsertAverage,
            Command::PasteTransposed,
            Command::PasteAdd,
            Command::PasteSubtract,
            Command::PasteMultiply,
            Command::PasteDivide,
        ]
    } else if on_tab {
        // A tab's own menu: the three verbs the Sheet menu already has, over the tab under the
        // pointer — which `context_on_tab` has just brought to the front, so "this sheet" is
        // the one that was clicked rather than whichever happened to be showing.
        &[
            Command::SheetRename,
            Command::SheetHide,
            Command::SheetShow,
            Command::SheetDelete,
            Command::SheetAdd,
        ]
    } else if is_text(hwnd) {
        &[
            Command::Cut,
            Command::Copy,
            Command::Paste,
            Command::Bold,
            Command::Italic,
            Command::Underline,
            Command::Strike,
            Command::Code,
            Command::ClearFormatting,
            Command::Link,
        ]
    } else {
        grid_context(hwnd, lparam)
    };
    // `(-1, -1)` is Windows' own spelling of "the keyboard asked, not the mouse" — Shift+F10 or
    // the Menu key carry no position, so the menu opens over a point of this window's choosing
    // rather than the pointer's.
    let (x, y) = point(lparam);
    let at = match (x, y) {
        (-1.0, -1.0) => context_anchor(hwnd),
        _ => POINT {
            x: x.round() as i32,
            y: y.round() as i32,
        },
    };
    // Over a misspelt word the text pane's menu leads with what it might have been — the word
    // under the pointer, or for the keyboard the one the caret is in.
    if is_text(hwnd) && !is_welcome(hwnd) {
        let keyboard = (x, y) == (-1.0, -1.0);
        let mut client = at;
        // SAFETY: `hwnd` is this window's and `client` is a live local.
        unsafe {
            let _ = ScreenToClient(hwnd, &raw mut client);
        }
        let wrong = with_text(hwnd, |text| {
            text.checked?;
            let caret = if keyboard {
                text.editor.caret
            } else {
                text.caret_at(f64::from(client.x), f64::from(client.y))?
            };
            text.misspelt_at(caret)
        })
        .flatten();
        // Over a picture the menu offers its alt text, with the caret put beside it first so the
        // verb means *this* picture — the way a right click elsewhere moves the selection.
        let picture = with_text(hwnd, |text| {
            let caret = if keyboard {
                text.editor.caret
            } else {
                text.caret_at(f64::from(client.x), f64::from(client.y))?
            };
            let viewport = text.app.get_viewport(caret.block..caret.block + 1);
            let (offset, _) = grind_text::picture::at(viewport.get(caret.block)?, caret.offset)?;
            let at = Caret {
                block: caret.block,
                offset,
            };
            text.place(at, false);
            Some(at)
        })
        .flatten();
        let table = with_text(hwnd, |text| {
            let at = if keyboard {
                text.editor.caret
            } else {
                text.caret_at(f64::from(client.x), f64::from(client.y))?
            };
            text.app.table(at.block)
        })
        .flatten();
        let pictured = picture.map(|_| [Command::AltText, Command::ReplacePicture]);
        let with_alt: Vec<Command> = (pictured.into_iter().flatten())
            .chain(
                table
                    .map(|_| {
                        [
                            Command::RepeatHeaderRow,
                            Command::EqualColumns,
                            Command::MergeCells,
                            Command::UnmergeCells,
                            Command::InsertRows,
                            Command::InsertRowsBelow,
                            Command::InsertCols,
                            Command::InsertColsRight,
                            Command::DeleteRows,
                            Command::DeleteCols,
                        ]
                    })
                    .into_iter()
                    .flatten(),
            )
            .chain(commands.iter().copied())
            .collect();
        // A grammar finding under the pointer leads, ahead of a misspelling inside it.
        let finding = with_text(hwnd, |text| {
            let caret = if keyboard {
                text.editor.caret
            } else {
                text.caret_at(f64::from(client.x), f64::from(client.y))?
            };
            text.app.grammar_at(caret)
        })
        .flatten();
        if let Some(flag) = finding {
            grammar_popup(hwnd, at, flag, &with_alt);
            return;
        }
        spelling_popup(hwnd, at, wrong, &with_alt);
        return;
    }
    // Over a cell with a misspelt word in it the grid's menu leads the same way — the cell under
    // the pointer, or for the keyboard the active one.
    if !is_welcome(hwnd) && !on_tab && !on_chart {
        let keyboard = (x, y) == (-1.0, -1.0);
        let mut client = at;
        // SAFETY: `hwnd` is this window's and `client` is a live local.
        unsafe {
            let _ = ScreenToClient(hwnd, &raw mut client);
        }
        let wrong = with_sheet(hwnd, |state| {
            state.checked?;
            let pos = if keyboard {
                state.selection.active
            } else {
                match state.geom.hit(f64::from(client.x), f64::from(client.y)) {
                    crate::sheet::geom::Hit::Cell { row, col } => Pos::new(row, col),
                    _ => return None,
                }
            };
            state
                .app
                .misspellings(Some(state.current), Some((pos, pos)))
                .ok()?
                .into_iter()
                .next()
        })
        .flatten();
        if wrong.is_some() {
            sheet_spelling_popup(hwnd, at, wrong, commands);
            return;
        }
    }
    // SAFETY: the popup is built and destroyed within this call, and `TrackPopupMenuEx` is the
    // one nested message loop in it — decision 7's rule, and nothing is borrowed across it.
    let picked = unsafe {
        let Ok(popup) = CreatePopupMenu() else {
            return;
        };
        let mut taken = Vec::new();
        for (i, command) in commands.iter().enumerate() {
            if command.starts_group(i.checked_sub(1).map(|i| commands[i])) {
                let _ = AppendMenuW(popup, MF_SEPARATOR, 0, PCWSTR::null());
            }
            if let Some(label) = menu::label_for(*command) {
                let label = gdi::wide(&menu::spoken(label, &mut taken));
                let _ = AppendMenuW(
                    popup,
                    MF_STRING,
                    usize::from(command.id()),
                    PCWSTR(label.as_ptr()),
                );
            }
        }
        let result = TrackPopupMenuEx(
            popup,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
            at.x,
            at.y,
            hwnd,
            None,
        );
        let _ = DestroyMenu(popup);
        result
    };
    if let Some(command) = menu::command_for(picked.0 as u16) {
        do_command(hwnd, command);
    }
}

/// Where a keyboard-invoked context menu opens: the middle of the client area, in screen
/// coordinates — simpler than anchoring on the caret or the active cell, and the menu still
/// reaches every verb, which is what Shift+F10 promises.
fn context_anchor(hwnd: HWND) -> POINT {
    let rect = gdi::client_rect(hwnd);
    let mut point = POINT {
        x: (rect.right - rect.left) / 2,
        y: (rect.bottom - rect.top) / 2,
    };
    // SAFETY: `hwnd` is this window's and `point` is a live local.
    unsafe {
        let _ = ClientToScreen(hwnd, &raw mut point);
    }
    point
}

/// Create the two child `EDIT`s and their face — hidden from birth and shown on demand, so the
/// strip is drawn the rest of the time and appears in a `--render-to` frame. They hold an address
/// on its way to `status::locate` and a cell's text on its way to `App::enter`, never the document
/// (decision 2).
fn make_children(hwnd: HWND) {
    // The text pane has no child controls — it draws its own caret and holds its own keystrokes —
    // so a window showing one creates none. A window that *becomes* a spreadsheet comes back
    // through here, so this is idempotent.
    match with_sheet(hwnd, |state| state.editor.is_invalid()) {
        Some(true) => {}
        _ => return,
    }
    let class = gdi::wide("EDIT");
    // SAFETY: the class name outlives both calls; the controls are destroyed with their parent,
    // and the font they are given is owned by the state, which outlives both.
    unsafe {
        let dpi = GetDpiForWindow(hwnd).max(96);
        // The strip's own size, not a cell's: the two `EDIT`s stand in for the name box and the
        // formula bar, which are drawn at `theme::text::BODY`, and a control whose text is a
        // pixel smaller than the read-out it replaces makes the whole strip twitch on every edit.
        let font = Font::new(face(), scale(theme::text::BODY, dpi).round() as i32, false);
        let make = |id: usize| -> HWND {
            let Ok(edit) = CreateWindowExW(
                windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE::default(),
                PCWSTR(class.as_ptr()),
                PCWSTR::null(),
                windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(ES_AUTOHSCROLL as u32)
                    | WS_CHILD,
                0,
                0,
                0,
                0,
                Some(hwnd),
                Some(HMENU(id as *mut std::ffi::c_void)),
                None,
                None,
            ) else {
                return HWND::default();
            };
            SendMessageW(
                edit,
                WM_SETFONT,
                Some(WPARAM(font.handle().0 as usize)),
                Some(LPARAM(1)),
            );
            edit
        };
        let (name_box, editor) = (make(ID_NAME_BOX), make(ID_EDITOR));
        with_sheet(hwnd, |state| {
            state.name_box = name_box;
            state.editor = editor;
            // Kept alive here: `WM_SETFONT` does not copy the handle, so deleting the font
            // while a control still refers to it is the leak-shaped bug in reverse.
            state.ui_font = Some(font);
        });
    }
}

/// Tell Windows where the thumbs are and how big. The range is in **tracks, not pixels**: a
/// `SCROLLINFO` is `i32`, and this sheet is twenty million pixels but a million rows. Set once
/// the borrow is released ([`after_borrow`]): a bar appearing resizes the client area, which
/// Windows reports at once.
fn sync_scrollbars(hwnd: HWND, state: &Sheet) {
    let set = |bar, max: u32, pos: u32, page: i64| {
        let info = SCROLLINFO {
            cbSize: u32::try_from(std::mem::size_of::<SCROLLINFO>()).expect("small"),
            fMask: SCROLLINFO_MASK(SIF_RANGE.0 | SIF_PAGE.0 | SIF_POS.0),
            nMin: 0,
            // The maximum is the *last first track*, so the thumb reaches the end exactly when
            // the last row does — with `nPage` on top, which is how Win32 spells "the thumb has
            // a size" and is why the range is the whole sheet rather than the reachable part.
            nMax: i32::try_from(max.saturating_add(page.max(1) as u32 - 1)).unwrap_or(i32::MAX),
            nPage: u32::try_from(page.max(1)).unwrap_or(u32::MAX),
            nPos: i32::try_from(pos).unwrap_or(i32::MAX),
            nTrackPos: 0,
        };
        after_borrow(move || {
            // SAFETY: `info` is a fully initialised local read for the length of the call.
            unsafe {
                SetScrollInfo(hwnd, bar, &raw const info, true);
            }
        });
    };
    set(
        SB_VERT,
        state.geom.max_first_row(),
        state.geom.first_row,
        state.geom.page_rows(),
    );
    set(
        SB_HORZ,
        state.geom.max_first_col(),
        state.geom.first_col,
        state.geom.page_cols(),
    );
}

/// One scrollbar message, on whichever axis.
fn scroll(hwnd: HWND, wparam: WPARAM, vertical: bool) {
    if is_text(hwnd) {
        text_scroll(hwnd, wparam, vertical);
        return;
    }
    let code = (wparam.0 & 0xffff) as i32;
    let thumb = ((wparam.0 >> 16) & 0xffff) as u32;
    // SAFETY: no nested loop inside.
    unsafe {
        with_sheet(hwnd, |state| {
            let g = &mut state.geom;
            let (at, page) = if vertical {
                (g.first_row, g.page_rows())
            } else {
                (g.first_col, g.page_cols())
            };
            // Every arm becomes a signed number of tracks, so that the clamping and the
            // hidden-track stepping happen in one portable place rather than in five arms.
            let delta = match scroll_code(code) {
                SB_LINEUP => -1,
                SB_LINEDOWN => 1,
                SB_PAGEUP => -page,
                SB_PAGEDOWN => page,
                SB_TOP => -i64::from(MAX_ROWS),
                SB_BOTTOM => i64::from(MAX_ROWS),
                // Dragging reports an absolute position rather than a delta, and both codes are
                // handled so the view follows the thumb live instead of jumping on release.
                SB_THUMBPOSITION | SB_THUMBTRACK => i64::from(thumb) - i64::from(at),
                _ => return,
            };
            if vertical {
                g.scroll_rows(delta);
                state.maybe_offer_freeze_header();
            } else {
                g.scroll_cols(delta);
            }
            sync_scrollbars(hwnd, state);
        });
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// `SB_*` constants are `u32` in the `windows` crate and the message packs an `i32`; this names
/// the conversion instead of scattering casts through the match above.
fn scroll_code(code: i32) -> windows::Win32::UI::WindowsAndMessaging::SCROLLBAR_COMMAND {
    windows::Win32::UI::WindowsAndMessaging::SCROLLBAR_COMMAND(code)
}

/// The wheel, by the user's own `SPI_GETWHEELSCROLLLINES` — one line or a screenful, as the mouse
/// control panel set it. `WHEEL_DELTA` is one notch; a precision wheel's fractions are not
/// carried, so every notch moves at least one row.
fn wheel(hwnd: HWND, wparam: WPARAM) {
    let notches = f64::from(((wparam.0 >> 16) & 0xffff) as i16) / f64::from(WHEEL_DELTA);
    let mut lines = 3u32;
    // SAFETY: the out-parameter is a live local of the size the flag implies.
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some(std::ptr::from_mut(&mut lines).cast()),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        );
    }
    if is_text(hwnd) {
        text_wheel(hwnd, notches, lines);
        return;
    }
    // Ctrl+wheel zooms the grid, as it does in every spreadsheet.
    if mods().ctrl {
        zoom_by(hwnd, if notches > 0.0 { 1.25 } else { 0.8 });
        return;
    }
    // Zero means "do not scroll", which is a real setting. `WHEEL_PAGESCROLL` (0xFFFFFFFF) means a
    // screenful, and is answered with the page rather than with 4 294 967 295 rows.
    // SAFETY: no nested loop inside.
    unsafe {
        with_sheet(hwnd, |state| {
            let page = state.geom.page_rows();
            let lines = match lines {
                0 => return,
                u32::MAX => page,
                n => i64::from(n),
            };
            // Down on the wheel is a *negative* notch count and a *positive* row delta.
            let delta = -(notches * lines as f64).round() as i64;
            state.geom.scroll_rows(delta);
            state.maybe_offer_freeze_header();
            sync_scrollbars(hwnd, state);
        });
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// A drag in progress, following the pointer. Nothing happens with no button down: a plain mouse
/// move arrives on every pixel and must cost nothing.
fn mouse_move(hwnd: HWND, lparam: LPARAM) {
    let (x, y) = point(lparam);
    if is_welcome(hwnd) {
        welcome_mouse_move(hwnd, x, y);
        return;
    }
    if is_text(hwnd) {
        text_mouse_move(hwnd, x, y);
        return;
    }
    let moved = with_sheet(hwnd, |state| {
        // Off the tabs, a release moves nothing.
        if let Some((from, _)) = state.tab_held {
            let over = match sheet_tab_at(state, x, y) {
                Some(crate::sheet::tabs::Target::Sheet(over)) => over,
                _ => from,
            };
            state.tab_held = Some((from, over));
            return false;
        }
        if state.filling.is_some() {
            if let Hit::Cell { row, col } = state.geom.hit(x, y) {
                let to = Pos::new(row, col);
                if state.filling != Some(to) {
                    state.filling = Some(to);
                    state.say(Some(tr!("Fill to {cell}", cell = a1::format(None, to))));
                    return true;
                }
            }
            return false;
        }
        // A held chart follows the pointer; nothing is written until the button comes up.
        if let Some(grab) = state.chart_grab.as_mut() {
            grab.follow(x, y, mods().shift, &state.geom);
            return true;
        }
        // The format strip's hover, repainted only when it *changes*. `WM_MOUSELEAVE` is not
        // tracked: a pointer leaving the window through the strip is answered by the next move
        // anywhere. A track being sized follows the pointer, never smaller than a few pixels,
        // so it cannot be dragged out of reach (hiding is its own verb).
        if let Some((edge, from, size)) = state.resize {
            let min = scale(8.0, state.geom.dpi);
            match edge {
                Edge::Col(col) => {
                    let wide = (size + x - from).max(min);
                    state.geom.cols = state.geom.cols.with(col, wide);
                }
                Edge::Row(row) => {
                    let tall = (size + y - from).max(min);
                    state.geom.rows = state.geom.rows.with(row, tall);
                }
            }
            return true;
        }
        let hover = bar_hit(state, x, y);
        if hover != state.bar_hover {
            state.bar_hover = hover;
            if state.drag.is_none() {
                return true;
            }
        }
        if state.drag.is_none() {
            return false;
        }
        let before = state.selection;
        state.drag_to(state.geom.hit(x, y));
        let moved = state.selection != before;
        if moved {
            sync_scrollbars(hwnd, state);
        }
        moved
    });
    if moved == Some(true) {
        // SAFETY: the borrow above has been released.
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}

/// Show the resize cursor when the pointer is on a header boundary or a track is being sized.
/// `true` when it did, and `WM_SETCURSOR` is then answered.
fn set_resize_cursor(hwnd: HWND) -> bool {
    if is_welcome(hwnd) {
        return false;
    }
    let mut at = windows::Win32::Foundation::POINT::default();
    // SAFETY: `at` is a live local; the point is converted into this window's client space.
    unsafe {
        if GetCursorPos(&raw mut at).is_err() {
            return false;
        }
        let _ = ScreenToClient(hwnd, &raw mut at);
    }
    if is_text(hwnd) {
        let over = with_text(hwnd, |text| {
            text.column.is_some() || text.column_at(f64::from(at.x), f64::from(at.y)).is_some()
        });
        if over != Some(true) {
            return false;
        }
        // SAFETY: a system cursor, which is never freed.
        unsafe {
            if let Ok(cursor) = LoadCursorW(None, IDC_SIZEWE) {
                SetCursor(Some(cursor));
            }
        }
        return true;
    }
    let edge = with_sheet(hwnd, |state| {
        state
            .resize
            .map(|(edge, ..)| edge)
            .or_else(|| state.geom.edge_at(f64::from(at.x), f64::from(at.y)))
    })
    .flatten();
    let cursor = match edge {
        Some(Edge::Col(_)) => IDC_SIZEWE,
        Some(Edge::Row(_)) => IDC_SIZENS,
        // Over a chart, or holding one: the pointer says what a drag there would do.
        None => {
            let grip = with_sheet(hwnd, |state| {
                if let Some(grab) = state.chart_grab {
                    Some(grab.grip)
                } else {
                    let charts = state.app.charts(state.current).unwrap_or_default();
                    let (x, y) = (f64::from(at.x), f64::from(at.y));
                    crate::sheet::chart::hit(&charts, &state.geom, state.chart_now(), x, y)
                        .map(|(_, grip)| grip)
                }
            })
            .flatten();
            match grip.map(grind_core::Grip::cursor) {
                Some("move") => IDC_SIZEALL,
                Some("ns-resize") => IDC_SIZENS,
                Some("ew-resize") => IDC_SIZEWE,
                Some("nesw-resize") => IDC_SIZENESW,
                Some(_) => IDC_SIZENWSE,
                None => return false,
            }
        }
    };
    // SAFETY: a system cursor, which is never freed.
    unsafe {
        if let Ok(cursor) = LoadCursorW(None, cursor) {
            SetCursor(Some(cursor));
        }
    }
    true
}

/// Where a mouse message happened, in client space — two *signed* 16-bit numbers, so dragging
/// above or left of the client gives a negative coordinate, not a huge one.
fn point(lparam: LPARAM) -> (f64, f64) {
    (
        f64::from((lparam.0 & 0xffff) as i16),
        f64::from(((lparam.0 >> 16) & 0xffff) as i16),
    )
}

/// Which modifier keys are down, asked of the keyboard since `WM_KEYDOWN` carries only the key.
/// `GetKeyState`'s high bit is "down"; its low bit is the toggle state, which makes Caps Lock look
/// pressed to a test for non-zero.
fn mods() -> keymap::Mods {
    // SAFETY: no arguments, and the answer is a copy.
    let down = |vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| unsafe {
        GetKeyState(i32::from(vk.0)) < 0
    };
    keymap::Mods {
        ctrl: down(VK_CONTROL),
        shift: down(VK_SHIFT),
        alt: down(VK_MENU),
    }
}

/// The key `vk` is, held with `held`: `;` is on another key in every layout, and with Shift in
/// some, so the keyboard is asked for it.
fn key_with(vk: u32, held: keymap::Mods) -> keymap::Key {
    // SAFETY: no arguments but a character; the answer is a copy.
    let typed = unsafe { VkKeyScanW(u16::from(b';')) } as u16;
    if held.ctrl && u32::from(typed & 0xff) == vk && typed >> 8 == u16::from(held.shift) {
        return keymap::Key::Char(';');
    }
    keymap::key_for(vk)
}

/// One keystroke from the window itself; `false` hands it back to `DefWindowProc`, leaving Alt+F4
/// and the system menu working.
fn key_down(hwnd: HWND, vk: u32) -> bool {
    if is_welcome(hwnd) {
        return welcome_key(hwnd, vk);
    }
    if is_text(hwnd) {
        return text_key(hwnd, vk);
    }
    let mode = with_sheet(hwnd, |state| state.mode).unwrap_or_default();
    if !mode.is_editing() && chart_key(hwnd, vk) {
        return true;
    }
    // Escape with nothing else to let go of closes the notice bar.
    if !mode.is_editing()
        && keymap::key_for(vk) == keymap::Key::Escape
        && with_sheet(hwnd, |state| {
            let had = state.banner.is_some();
            state.say(None);
            had
        }) == Some(true)
    {
        refresh(hwnd);
        return true;
    }
    on_key(hwnd, mode, vk)
}

/// A press at `(x, y)` on the grid, asked of the charts first: on one it is selected and held —
/// `Some` — and anywhere else a selected chart is let go of.
fn chart_press(state: &mut Sheet, x: f64, y: f64) -> Option<()> {
    let charts = state.app.charts(state.current).unwrap_or_default();
    let selected = state.chart_now();
    let Some((index, grip)) = crate::sheet::chart::hit(&charts, &state.geom, selected, x, y) else {
        state.chart_selected = None;
        return None;
    };
    let start = crate::sheet::chart::frames(&charts, &state.geom)
        .get(index)
        .copied()
        .flatten()?;
    state.chart_selected = Some((state.current, index));
    state.chart_grab = Some(crate::sheet::chart::Grab {
        index,
        grip,
        start,
        from: (x, y),
        now: start,
        was_selected: selected == Some(index),
    });
    state.drag = None;
    Some(())
}

/// A key while a chart is selected (`grind_sheet::chart_frame::Key`): Delete and Backspace delete
/// it, Escape lets go, the arrows nudge it (Shift for a large step), Return changes it. Any other
/// key lets go of it and means what it always means — `false`.
fn chart_key(hwnd: HWND, vk: u32) -> bool {
    use grind_sheet::chart_frame::{self, Key};
    let Some(index) = (with_sheet(hwnd, |state| state.chart_now())).flatten() else {
        return false;
    };
    let held = mods();
    let key = match keymap::key_for(vk) {
        keymap::Key::Delete | keymap::Key::Backspace => Key::Delete,
        keymap::Key::Escape => Key::Deselect,
        keymap::Key::Left => chart_frame::nudge(-1, 0, held.shift),
        keymap::Key::Right => chart_frame::nudge(1, 0, held.shift),
        keymap::Key::Up => chart_frame::nudge(0, -1, held.shift),
        keymap::Key::Down => chart_frame::nudge(0, 1, held.shift),
        keymap::Key::Return => {
            restyle_chart(hwnd);
            return true;
        }
        // A modifier on its own is the start of a chord, not a reason to let go.
        _ if matches!(vk, 0x10..=0x12) => return false,
        _ => {
            with_sheet(hwnd, |state| state.chart_selected = None);
            // SAFETY: no borrow held.
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return false;
        }
    };
    match key {
        Key::Delete => delete_chart(hwnd),
        Key::Deselect => {
            with_sheet(hwnd, |state| state.chart_selected = None);
            refresh(hwnd);
        }
        nudge @ Key::Nudge(..) => {
            with_sheet(hwnd, |state| {
                let charts = state.app.charts(state.current).unwrap_or_default();
                let Some(Some(frame)) = crate::sheet::chart::frames(&charts, &state.geom)
                    .get(index)
                    .copied()
                else {
                    return;
                };
                let moved = crate::sheet::chart::nudged(frame, nudge, &state.geom);
                let [x, y, w, h] = crate::sheet::chart::lengths(moved, &state.geom);
                if let Err(error) = state
                    .app
                    .reshape_chart(state.current, index, &x, &y, &w, &h)
                {
                    state.say(Some(error.to_string()));
                }
            });
            refresh(hwnd);
        }
    }
    true
}

/// One keystroke relayed by the pump from a child control; `true` means the shell claimed it and
/// the control must not see it. The name box has two keys and no mode; the editor has
/// [`state::on_key`]'s whole table.
fn child_key(hwnd: HWND, vk: u32, child: HWND) -> bool {
    let focused = with_sheet(hwnd, |state| {
        if state.name_box_open && child == state.name_box {
            Some(Focused::NameBox)
        } else if state.mode.is_editing() && child == state.editor {
            Some(Focused::Editor(state.mode))
        } else {
            None
        }
    });
    match focused.flatten() {
        Some(Focused::NameBox) => match keymap::key_for(vk) {
            keymap::Key::Return => {
                close_name_box(hwnd, true);
                true
            }
            keymap::Key::Escape => {
                close_name_box(hwnd, false);
                true
            }
            _ => false,
        },
        // The offer list is asked **before** the editing machine, since the keys it claims mean
        // something else there; `assist::on_key` answers `None` unless a list is up.
        Some(Focused::Editor(mode)) => assist_key(hwnd, vk) || on_key(hwnd, mode, vk),
        None => false,
    }
}

/// A keystroke aimed at the completion list, if one is up. `true` means it was claimed.
fn assist_key(hwnd: HWND, vk: u32) -> bool {
    let held = mods();
    if keymap::key_for(vk) == keymap::Key::Tab
        && !held.ctrl
        && !held.shift
        && !held.alt
        && with_sheet(hwnd, |state| state.text_completion.is_some()).unwrap_or(false)
    {
        accept_text_offer(hwnd);
        return true;
    }
    let offering = with_sheet(hwnd, |state| state.assist.is_offering()).unwrap_or(false);
    let Some(reply) = assist::on_key(offering, keymap::key_for(vk), mods()) else {
        return false;
    };
    match reply {
        assist::Reply::Accept => accept_offer(hwnd),
        // Stepping and dismissing change only what the band says, so neither goes near the
        // document, the editor's text or the geometry — the band is already the height it wants.
        assist::Reply::Step(delta) => {
            with_sheet(hwnd, |state| {
                state.assist.step(delta);
                let pieces = assist::band(&state.assist, state.friendly);
                state.hint(pieces);
            });
            refresh_bands(hwnd);
        }
        assist::Reply::Dismiss => {
            // A full refresh, since the band going away moves the grid back up under it.
            with_sheet(hwnd, |state| {
                state.assist.dismiss();
                let pieces = assist::band(&state.assist, state.friendly);
                state.hint(pieces);
            });
            refresh(hwnd);
        }
    }
    true
}

/// Replace the typed text with its matching column entry, in one edit-control undo step.
fn accept_text_offer(hwnd: HWND) {
    let Some((edit, text)) = editor_text(hwnd) else {
        return;
    };
    let Some(Some(completion)) = with_sheet(hwnd, |state| state.text_completion.take()) else {
        return;
    };
    let wide = gdi::wide(&completion);
    let end = i32::try_from(text.encode_utf16().count()).unwrap_or(i32::MAX);
    // SAFETY: nothing is borrowed, and the buffer is a NUL-terminated local that outlives the
    // call. Both messages go to this window's own control and dispatch synchronously.
    unsafe {
        select(edit, 0, end);
        SendMessageW(
            edit,
            EM_REPLACESEL,
            Some(WPARAM(1)),
            Some(LPARAM(wide.as_ptr() as isize)),
        );
    }
    editor_changed(hwnd);
}

/// Put the highlighted offer into the editor in place of the word being typed — `EM_REPLACESEL`,
/// which leaves the caret after it (for `SUM(`, where the first argument goes) and is one undo
/// step in the control's own history.
fn accept_offer(hwnd: HWND) {
    let Some((edit, text)) = editor_text(hwnd) else {
        return;
    };
    let Some(Some((span, replacement))) = with_sheet(hwnd, |state| state.assist.accept()) else {
        return;
    };
    let (from, to) = (
        state::caret_at(&text, span.start),
        state::caret_at(&text, span.end),
    );
    let wide = gdi::wide(&replacement);
    // SAFETY: nothing is borrowed, and the buffer is a NUL-terminated local that outlives the
    // call. Both messages go to this window's own control and dispatch synchronously.
    unsafe {
        select(edit, from, to);
        SendMessageW(
            edit,
            EM_REPLACESEL,
            Some(WPARAM(1)),
            Some(LPARAM(wide.as_ptr() as isize)),
        );
    }
    // The control's `EN_CHANGE` will have arrived already; recompute from the new text so the
    // band shows the signature of the call that was just completed rather than the offers that
    // completed it.
    editor_changed(hwnd);
}

/// Repaint the strip and the two bands under it, and nothing below them.
fn refresh_bands(hwnd: HWND) {
    let Some(bottom) = with_sheet(hwnd, |state| state.geom.header_top().round() as i32) else {
        return;
    };
    // SAFETY: the rectangle is a live local read for the length of the call.
    unsafe {
        let rect = RECT {
            left: 0,
            top: 0,
            right: gdi::client_rect(hwnd).right,
            bottom,
        };
        let _ = InvalidateRect(Some(hwnd), Some(&raw const rect), false);
    }
}

/// What a key means, in whichever mode the grid is in — `sheet/state.rs` decides and this does
/// it. `false` means the key was not claimed: back to `DefWindowProc` from the window, and back
/// to the control from a child, which is what leaves the editor its caret and its own selection.
fn on_key(hwnd: HWND, mode: state::Mode, vk: u32) -> bool {
    let held = mods();
    let key = key_with(vk, held);
    // Point mode: where a reference could go, an arrow points at a cell and writes its address
    // (`assist::ref_eligible`); anything else ends it. Only Enter mode starts one — in Edit mode
    // the arrows are the caret's — but a reference already pointed at keeps moving in either.
    if mode.is_editing() {
        let arrow = matches!(
            key,
            keymap::Key::Left | keymap::Key::Right | keymap::Key::Up | keymap::Key::Down
        );
        if arrow && !held.ctrl && !held.shift && !held.alt && point_at(hwnd, mode, key) {
            return true;
        }
        if key == keymap::Key::F4 && !held.ctrl && !held.shift && !held.alt {
            cycle_absolute(hwnd);
            return true;
        }
        with_sheet(hwnd, |state| state.pointing = None);
    }
    match state::on_key(mode, key, held) {
        Outcome::Passthrough => false,
        // Opening the name box moves the focus and shows a window, so it happens with nothing
        // borrowed — decision 7's rule, applied to a control rather than to a dialog.
        Outcome::Navigate(keymap::Action::GoTo) => {
            open_name_box(hwnd);
            true
        }
        Outcome::Navigate(action) => {
            // SAFETY: no nested loop inside.
            unsafe {
                with_sheet(hwnd, |state| {
                    state.act(action);
                    sync_scrollbars(hwnd, state);
                });
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            true
        }
        Outcome::Do(command) => {
            do_command(hwnd, command);
            true
        }
        Outcome::Begin(seed) => {
            begin_edit(hwnd, seed, false);
            true
        }
        Outcome::Commit(dir) => {
            commit_edit(hwnd, dir);
            true
        }
        Outcome::Cancel => {
            cancel_edit(hwnd);
            true
        }
        Outcome::ToggleMode => {
            // Nothing on screen changes: F2 changes what the next arrow means.
            with_sheet(hwnd, |state| state.mode = state.mode.toggled());
            true
        }
    }
}

/// An arrow as point mode: start a reference one cell off the edited cell, or move the one being
/// pointed at, through `EM_REPLACESEL` so Ctrl+Z in the control still undoes it. `false` when a
/// reference could not go here and the arrow is the editor's (or, in Enter mode, a commit).
fn point_at(hwnd: HWND, mode: state::Mode, key: keymap::Key) -> bool {
    let Some((edit, text)) = editor_text(hwnd) else {
        return false;
    };
    let caret = editor_caret(edit, &text);
    let Some((pending, active)) = with_sheet(hwnd, |state| {
        (state.pointing.clone(), state.selection.active)
    }) else {
        return false;
    };
    let eligible =
        mode == state::Mode::Enter && grind_sheet::formula::assist::ref_eligible(&text, caret);
    if pending.is_none() && !eligible {
        return false;
    }
    let from = pending.as_ref().map_or(active, |(_, cell)| *cell);
    let cell = match key {
        keymap::Key::Up => Pos::new(from.row.saturating_sub(1), from.col),
        keymap::Key::Down => Pos::new((from.row + 1).min(MAX_ROWS - 1), from.col),
        keymap::Key::Left => Pos::new(from.row, from.col.saturating_sub(1)),
        _ => Pos::new(from.row, (from.col + 1).min(MAX_COLS - 1)),
    };
    let reference = grind_sheet::a1::format(None, cell);
    let span = pending.map_or(caret..caret, |(span, _)| span);
    let wide = gdi::wide(&reference);
    select(
        edit,
        state::caret_at(&text, span.start),
        state::caret_at(&text, span.end),
    );
    // SAFETY: nothing is borrowed, and the buffer is a NUL-terminated local that outlives the
    // call; the message goes to this window's own control and dispatches synchronously.
    unsafe {
        SendMessageW(
            edit,
            EM_REPLACESEL,
            Some(WPARAM(1)),
            Some(LPARAM(wide.as_ptr() as isize)),
        );
    }
    // `editor_changed` ran inside the message above and a keystroke clears nothing: remember the
    // reference after it, so it is the typed text that ends pointing and not the replacement.
    let end = span.start + reference.len();
    with_sheet(hwnd, |state| state.pointing = Some((span.start..end, cell)));
    true
}

/// F4: `B2` → `$B$2` → `B$2` → `$B2` → `B2`, on the reference being pointed at or the one under
/// the caret, through `EM_REPLACESEL` as [`point_at`] writes one.
fn cycle_absolute(hwnd: HWND) {
    let Some((edit, text)) = editor_text(hwnd) else {
        return;
    };
    let pending = with_sheet(hwnd, |state| state.pointing.clone()).flatten();
    let at = pending
        .as_ref()
        .map_or_else(|| editor_caret(edit, &text), |(span, _)| span.end);
    let Some((span, replacement)) = grind_sheet::formula::assist::cycle_absolute(&text, at) else {
        return;
    };
    let wide = gdi::wide(&replacement);
    select(
        edit,
        state::caret_at(&text, span.start),
        state::caret_at(&text, span.end),
    );
    // SAFETY: nothing is borrowed, and the buffer is a NUL-terminated local that outlives the
    // call; the message goes to this window's own control and dispatches synchronously.
    unsafe {
        SendMessageW(
            edit,
            EM_REPLACESEL,
            Some(WPARAM(1)),
            Some(LPARAM(wide.as_ptr() as isize)),
        );
    }
    let placed = span.start..span.start + replacement.len();
    with_sheet(hwnd, |state| {
        state.pointing = pending.map(|(_, cell)| (placed, cell));
    });
}

/// A character, after the keyboard layout and the IME; `true` when it started an edit or was
/// otherwise claimed. A character outside the BMP arrives as two `WM_CHAR`s: `surrogate::combine`
/// reassembles them, the first waiting in [`Pane::surrogate_mut`], per pane since a grid and a
/// document are different open documents once `adopt` has run.
fn typed_char(hwnd: HWND, code: u32) -> bool {
    let unit = code as u16;
    let resolved = with_pane(hwnd, |pane| {
        let pending = pane.surrogate_mut();
        if surrogate::is_high(unit) {
            *pending = Some(unit);
            return None;
        }
        match pending.take() {
            Some(high) => surrogate::combine(high, unit),
            // Not a low half completing a pair: either a plain code unit, which
            // `char::from_u32` accepts outright, or a lone low surrogate, which it correctly
            // refuses — there is no pair to make sense of it as.
            None => char::from_u32(code),
        }
    })
    .flatten();
    let Some(c) = resolved else { return false };
    if is_text(hwnd) {
        return text_char(hwnd, c);
    }
    // Space on a checkbox's cell ticks it, rather than starting an edit with a space.
    if c == ' ' {
        let ticked = with_sheet(hwnd, |state| {
            let at = state.selection.active;
            let boxed = state.mode == state::Mode::Ready
                && state.selection.is_single()
                && state
                    .app
                    .checkboxes(state.current)
                    .is_ok_and(|b| b.iter().any(|(p, _)| *p == at));
            boxed && state.app.toggle_checkbox(state.current, at).is_ok()
        });
        if ticked == Some(true) {
            refresh(hwnd);
            return true;
        }
    }
    let seed = with_sheet(hwnd, |state| state::typed(state.mode, c, mods()));
    match seed.flatten() {
        Some(seed) => {
            begin_edit(hwnd, seed, false);
            true
        }
        None => false,
    }
}

/// An IME's `WM_IME_COMPOSITION`: what it committed typed, and what it is composing now set into
/// the line at the caret.
fn text_ime_composition(hwnd: HWND, lparam: LPARAM) {
    let flags = lparam.0 as u32;
    let has = |what: IME_COMPOSITION_STRING| flags & what.0 != 0;
    // SAFETY: `ImmGetContext`/`ImmReleaseContext` paired within this block, as in
    // `position_ime_composition`; each read asks for the length first and fills a buffer of it.
    let (result, composing) = unsafe {
        let himc = ImmGetContext(hwnd);
        if himc.0.is_null() {
            return;
        }
        let read = |what: IME_COMPOSITION_STRING| {
            let bytes = ImmGetCompositionStringW(himc, what, None, 0);
            let mut units = vec![0u16; usize::try_from(bytes).unwrap_or(0) / 2];
            if !units.is_empty() {
                let size = u32::try_from(units.len() * 2).unwrap_or(0);
                ImmGetCompositionStringW(himc, what, Some(units.as_mut_ptr().cast()), size);
            }
            String::from_utf16_lossy(&units)
        };
        let result = has(GCS_RESULTSTR).then(|| read(GCS_RESULTSTR));
        let composing = has(GCS_COMPSTR).then(|| {
            let cursor = ImmGetCompositionStringW(himc, GCS_CURSORPOS, None, 0);
            (read(GCS_COMPSTR), usize::try_from(cursor).unwrap_or(0))
        });
        let _ = ImmReleaseContext(hwnd, himc);
        (result, composing)
    };
    if let Some(result) = result.filter(|result| !result.is_empty()) {
        text_type(hwnd, &result);
    }
    if let Some(composing) = composing {
        text_compose(hwnd, Some(composing));
    }
    position_ime_composition(hwnd);
}

/// Set `composing` — the text and the IME's caret in it, in UTF-16 units — into the line at the
/// caret, replacing the selection when a composition starts, as the commit would; `None` or
/// empty text takes it out again.
fn text_compose(hwnd: HWND, composing: Option<(String, usize)>) {
    with_text(hwnd, |text| {
        let (composed, cursor) = composing.unwrap_or_default();
        let cursor = text::pages::chars_in(&composed, cursor);
        let result = text.editor.mark(&text.app, &composed, cursor..cursor);
        if let Err(error) = result {
            text.say(Some(error));
        }
    });
    refresh(hwnd);
}

/// A composition the caret leaves is dropped, in the line and in the IME.
fn text_cancel_composition(hwnd: HWND) {
    let composing = with_text(hwnd, |text| text.editor.composing.is_some()).unwrap_or(false);
    if !composing {
        return;
    }
    // SAFETY: paired as in `position_ime_composition`; cancelling sends no message back that
    // this pane does not answer by taking the composition out, which `text_compose` does next.
    unsafe {
        let himc = ImmGetContext(hwnd);
        if !himc.0.is_null() {
            let _ = ImmNotifyIME(himc, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
            let _ = ImmReleaseContext(hwnd, himc);
        }
    }
    text_compose(hwnd, None);
}

/// Move a composing IME's composition and candidate windows to the caret. Only the text pane
/// needs it: the grid edits in a native `EDIT`, which positions its own IME, while this pane draws
/// its own caret, and with `CFS_DEFAULT` the windows stay wherever they last were.
fn position_ime_composition(hwnd: HWND) {
    let Some((x, y, _, h)) = with_text(hwnd, |text| text.caret_geometry()).flatten() else {
        return;
    };
    // SAFETY: `ImmGetContext`/`ImmReleaseContext` are paired within this call, on this thread,
    // with nothing else holding the context in between — `doc/windows-shell.md` decision 7's
    // rule for a nested message loop does not apply here because neither call runs one.
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc.0.is_null() {
            return;
        }
        let form = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: POINT { x, y },
            ..Default::default()
        };
        let _ = ImmSetCompositionWindow(himc, &raw const form);
        // The candidate list under the line, where it covers none of it.
        let candidates = CANDIDATEFORM {
            dwIndex: 0,
            dwStyle: CFS_CANDIDATEPOS,
            ptCurrentPos: POINT { x, y: y + h },
            ..Default::default()
        };
        let _ = ImmSetCandidateWindow(himc, &raw const candidates);
        let _ = ImmReleaseContext(hwnd, himc);
    }
}

/// A press of the left button: what it selects, and what dragging will extend.
fn button_down(hwnd: HWND, lparam: LPARAM) {
    if is_welcome(hwnd) {
        let (x, y) = point(lparam);
        welcome_button_down(hwnd, x, y);
        return;
    }
    if is_text(hwnd) {
        text_button_down(hwnd, lparam);
        return;
    }
    let (x, y) = point(lparam);
    // The notice bar's close button, before an open edit commits: closing a notice about a
    // formula is not a reason to store it.
    let closed = with_sheet(hwnd, |state| {
        if state.geom.banner_h <= 0.0 {
            return false;
        }
        let card = state.geom.card_in(state.geom.banner_rect());
        if crate::sheet::geom::dismiss_in(card).contains(x, y) {
            state.say(None);
            return true;
        }
        if let Some(action) = state.banner_action
            && crate::sheet::geom::banner_action_in(card, state.geom.dpi).contains(x, y)
        {
            let failed = match action {
                BannerAction::FreezeHeader => {
                    let _ = grind_sheet::verbs::freeze_first_row(&state.app, state.current);
                    None
                }
                BannerAction::Reread(_) => (state.app)
                    .take_entry_offer(RecalcMode::Document)
                    .and_then(Result::err),
            };
            state.say(failed.map(|error| error.to_string()));
            return true;
        }
        false
    });
    if closed == Some(true) {
        refresh(hwnd);
        return;
    }
    // Clicking elsewhere commits an edit in progress — **before** the selection moves, or the cell
    // being typed into would be the one just clicked. What will not store stays where it is.
    if !settle_edit(hwnd) {
        return;
    }
    // The command bar: **pressed here, done on release**.
    let target = with_sheet(hwnd, |state| bar_hit(state, x, y)).flatten();
    if let Some(target) = target {
        // SAFETY: one borrow; assigning fields dispatches nothing. `SetCapture` and `SetFocus`
        // send messages, which is why they come after it.
        unsafe {
            with_sheet(hwnd, |state| {
                state.bar_pressed = Some(target);
                state.bar_hover = Some(target);
            });
            let _ = SetCapture(hwnd);
            let _ = SetFocus(Some(hwnd));
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        return;
    }
    // A sheet tab (`sheet::tabs`): the sheet it names comes to the front, and `+` adds one.
    let tab = with_sheet(hwnd, |state| sheet_tab_at(state, x, y)).flatten();
    match tab {
        Some(crate::sheet::tabs::Target::Sheet(index)) => {
            sheet_show(hwnd, index);
            with_sheet(hwnd, |state| state.tab_held = Some((index, index)));
            // SAFETY: no borrow is held; capture keeps the release coming here off the tab.
            unsafe {
                let _ = SetCapture(hwnd);
            }
            return;
        }
        Some(crate::sheet::tabs::Target::Add) => {
            sheet_add(hwnd);
            return;
        }
        // The status bar's spelling language.
        Some(crate::sheet::tabs::Target::Spelling) => {
            sheet_spelling_language(hwnd);
            return;
        }
        None => {}
    }
    if with_sheet(hwnd, |state| state.geom.on_summary(x, y)) == Some(true) {
        if !go_to_error_cause(hwnd) {
            copy_total(hwnd);
        }
        return;
    }
    // The fill handle: a drag from it continues the selection where the button comes up.
    let on_handle = with_sheet(hwnd, |state| {
        let end = state.selection.rect().1;
        let on = !state.mode.is_editing()
            && state
                .geom
                .fill_handle(end)
                .is_some_and(|r| r.contains(x, y));
        if on {
            state.filling = Some(end);
        }
        on
    });
    if on_handle == Some(true) {
        // SAFETY: no borrow is held; capture keeps the release coming here off the window.
        unsafe {
            let _ = SetCapture(hwnd);
        }
        return;
    }
    // A chart floats over the cells, so it answers before any of them (`doc/chart-handling.md`): a
    // press on one selects it and takes hold of it — its body to move it, a handle of the selected
    // one to resize it. A press anywhere else lets go of a selected chart.
    let took = with_sheet(hwnd, |state| chart_press(state, x, y)).flatten();
    if took.is_some() {
        // SAFETY: no borrow held.
        unsafe {
            let _ = SetCapture(hwnd);
            let _ = SetFocus(Some(hwnd));
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        return;
    }
    // A header boundary: taken to size the track it ends. The size is previewed in `geom` while the
    // pointer moves and written once on release (`button_up`).
    let grabbed = with_sheet(hwnd, |state| {
        let edge = state.geom.edge_at(x, y)?;
        let (at, size) = match edge {
            Edge::Col(col) => (x, state.geom.cols.size_of(col)),
            Edge::Row(row) => (y, state.geom.rows.size_of(row)),
        };
        state.resize = Some((edge, at, size));
        state.drag = None;
        Some(())
    })
    .flatten();
    if grabbed.is_some() {
        // SAFETY: no borrow held.
        unsafe {
            let _ = SetCapture(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
        return;
    }
    let extend = mods().shift;
    // The two fields on the strip are drawn chrome until they are clicked, at which point the
    // control hiding behind the drawing appears over it. Deciding that needs the geometry, so it is
    // read here and acted on below the borrow.
    let click = with_sheet(hwnd, |state| {
        let hit = state.geom.hit(x, y);
        if hit == Hit::Chrome {
            return Click::Strip(if state.geom.name_box_rect().contains(x, y) {
                Strip::NameBox
            } else if state.geom.formula_rect().contains(x, y) {
                Strip::FormulaBar
            } else {
                Strip::Neither
            });
        }
        // A checkbox's box ticks it — the linked cell's value — and selects its cell.
        if let Hit::Cell { row, col } = hit
            && !extend
            && state
                .app
                .checkboxes(state.current)
                .is_ok_and(|b| b.iter().any(|(p, _)| *p == Pos::new(row, col)))
            && state.geom.checkbox(row, col).contains(x, y)
        {
            state.selection = Selection::at(Pos::new(row, col));
            if let Err(error) = state.app.toggle_checkbox(state.current, Pos::new(row, col)) {
                state.say(Some(error.to_string()));
            }
            state.drag = None;
            return Click::Strip(Strip::Neither);
        }
        // The button beside the selected cell offers its list.
        if !extend && offered_button(state).is_some_and(|button| button.contains(x, y)) {
            state.drag = None;
            return Click::ListButton;
        }
        // The filter's dropdown button lives inside an ordinary cell of its heading row —
        // caught here, before the click becomes a selection, the same way the strip's own
        // two fields are caught above.
        if let Hit::Cell { row, col } = hit
            && let Ok(Some(filter)) = state.app.filter(state.current)
            && filter.buttons
            && row == filter.start.row
            && (filter.start.col..=filter.end.col).contains(&col)
            && state
                .geom
                .filter_button(row, col)
                .is_some_and(|b| b.contains(x, y))
        {
            return Click::FilterButton(col);
        }
        state.selection = match (hit, extend) {
            // Shift keeps the anchor and moves the active cell, which is the same rule the
            // keyboard's Shift+arrow follows — one selection model, two ways in.
            (Hit::Cell { row, col }, true) => Selection {
                anchor: state.selection.anchor,
                active: Pos::new(row, col),
            },
            (Hit::Cell { row, col }, false) => Selection::at(Pos::new(row, col)),
            (Hit::ColHeader(col), _) => Selection::whole_col(col),
            (Hit::RowHeader(row), _) => Selection::whole_row(row),
            // The corner button selects everything the sheet uses. `Hit::Chrome` is
            // deliberately not this: the status bar is not a select-all button.
            (Hit::Corner, _) => {
                state.act(keymap::Action::SelectAll);
                state.selection
            }
            (Hit::Chrome, _) => state.selection,
        };
        state.drag = match hit {
            Hit::Cell { .. } => Some(Drag::Cells),
            Hit::ColHeader(_) => Some(Drag::Cols),
            Hit::RowHeader(_) => Some(Drag::Rows),
            _ => None,
        };
        state.reveal();
        state.maybe_offer_freeze_header();
        sync_scrollbars(hwnd, state);
        Click::Strip(Strip::Neither)
    });
    match click {
        Some(Click::Strip(Strip::NameBox)) => {
            open_name_box(hwnd);
            return;
        }
        Some(Click::FilterButton(col)) => {
            open_filter_menu(hwnd, col);
            return;
        }
        Some(Click::ListButton) => {
            open_list_menu(hwnd);
            return;
        }
        // Clicking the bar edits the cell it is showing, which is the one place an edit begins
        // somewhere other than on the cell itself.
        Some(Click::Strip(Strip::FormulaBar)) => {
            begin_edit(hwnd, Seed::Cell, true);
            return;
        }
        _ => {}
    }
    // Ctrl+click on a cell follows its link, and the press is spent: the button comes up over a
    // browser or another cell.
    if mods().ctrl
        && !extend
        && with_sheet(hwnd, |state| matches!(state.drag, Some(Drag::Cells))) == Some(true)
        && follow_link(hwnd)
    {
        with_sheet(hwnd, |state| state.drag = None);
        return;
    }
    // SAFETY: the borrow is released. `SetCapture` and `SetFocus` both send messages
    // synchronously, which is exactly why they are out here.
    unsafe {
        // Capture so that a drag that leaves the window still reports where it went, and take
        // the focus back off the name box if it had it.
        let _ = SetCapture(hwnd);
        let _ = SetFocus(Some(hwnd));
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// A double-click on a cell opens it for amending — F2, with the mouse, and every spreadsheet's
/// answer. The plain `WM_LBUTTONDOWN` has already selected the cell and started a drag; the drag
/// is cancelled here, because this gesture is not one.
fn double_click(hwnd: HWND, lparam: LPARAM) {
    // A double click on a card is the first click's verb, already run on the release in between —
    // by the time the second arrives the window is showing the document it asked for. Treated as
    // a plain press so that nothing is lost if the pane is somehow still up.
    if is_welcome(hwnd) {
        let (x, y) = point(lparam);
        welcome_button_down(hwnd, x, y);
        return;
    }
    let (x, y) = point(lparam);
    // **A double-click on a format strip is two clicks.** Windows turns the second press of a
    // quick pair into `WM_LBUTTONDBLCLK`, so a strip listening only for the press lost it: `+.0`
    // clicked twice stepped once, and on the text pane the second press selected a word in the
    // document. Treated as a press, and the release activates it.
    if is_text(hwnd) {
        let on_strip = with_text(hwnd, |text| text_bar_hit(text, x, y).is_some());
        match on_strip {
            Some(true) => text_button_down(hwnd, lparam),
            _ => text_double_click(hwnd, lparam),
        }
        return;
    }
    if with_sheet(hwnd, |state| bar_hit(state, x, y).is_some()) == Some(true) {
        button_down(hwnd, lparam);
        return;
    }
    let on_handle = with_sheet(hwnd, |state| {
        state.filling = None;
        state
            .geom
            .fill_handle(state.selection.rect().1)
            .is_some_and(|r| r.contains(x, y))
    });
    if on_handle == Some(true) {
        fill_down_beside(hwnd);
        return;
    }
    // A double-click on a chart changes it — Return on a selected one, with the mouse. The first
    // click has selected it, so the verb means this one.
    let on_chart = with_sheet(hwnd, |state| {
        let charts = state.app.charts(state.current).unwrap_or_default();
        crate::sheet::chart::hit(&charts, &state.geom, state.chart_now(), x, y).is_some()
    });
    if on_chart == Some(true) {
        restyle_chart(hwnd);
        return;
    }
    // A double-click on a header boundary fits the column to its widest text, or gives the row back
    // to its content.
    let edge = with_sheet(hwnd, |state| state.geom.edge_at(x, y)).flatten();
    match edge {
        Some(Edge::Col(col)) => {
            with_sheet(hwnd, |state| state.resize = None);
            fit_tracks(hwnd, Fit::Columns(Some(col..col + 1)));
            return;
        }
        Some(Edge::Row(row)) => {
            with_sheet(hwnd, |state| {
                state.resize = None;
                let _ = state.app.set_row_height(state.current, row..row + 1, None);
            });
            refresh(hwnd);
            return;
        }
        None => {}
    }
    let tab = with_sheet(hwnd, |state| sheet_tab_at(state, x, y)).flatten();
    if let Some(crate::sheet::tabs::Target::Sheet(_)) = tab {
        sheet_rename(hwnd);
        return;
    }
    let on_cell = with_sheet(hwnd, |state| match state.geom.hit(x, y) {
        Hit::Cell { row, col } => {
            state.selection = Selection::at(Pos::new(row, col));
            state.drag = None;
            true
        }
        _ => false,
    });
    if on_cell == Some(true) {
        begin_edit(hwnd, Seed::Cell, false);
    }
}

fn button_up(hwnd: HWND) {
    if is_welcome(hwnd) {
        welcome_button_up(hwnd);
        return;
    }
    if is_text(hwnd) {
        // A strip control pressed and still under the pointer is activated *now*, after the borrow
        // is released, since some open a modal and no borrow may be held across one (decision 7).
        let pressed = with_text(hwnd, |text| {
            text.dragging = false;
            if let Some((grip, _)) = text.column.take()
                && let Err(error) = grip.drop(&text.app)
            {
                text.say(Some(error.to_string()));
            }
            text.pressed.take().filter(|hit| text.hover == Some(*hit))
        })
        .flatten();
        // SAFETY: the borrow above is released.
        unsafe {
            let _ = ReleaseCapture();
        }
        match pressed {
            Some(Target::Button(command)) => do_command(hwnd, command),
            Some(Target::More) => bar_more(hwnd),
            Some(Target::Details) => toggle_details(hwnd),
            None => {}
        }
        // SAFETY: no borrow held.
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        return;
    }
    if let Some((from, to)) = with_sheet(hwnd, |state| state.tab_held.take()).flatten() {
        // SAFETY: no borrow held.
        unsafe {
            let _ = ReleaseCapture();
        }
        if from != to {
            sheet_move(hwnd, from, to);
        }
        return;
    }
    if let Some(to) = with_sheet(hwnd, |state| state.filling.take()).flatten() {
        // SAFETY: no borrow held.
        unsafe {
            let _ = ReleaseCapture();
        }
        fill_to(hwnd, to);
        return;
    }
    // A chart let go: a press that barely moved only selected it; any other is one
    // `App::reshape_chart`, one undo step.
    let released = with_sheet(hwnd, |state| {
        let grab = state.chart_grab.take()?;
        if grab.is_click(state.geom.dpi) {
            return Some(Ok(()));
        }
        let [x, y, w, h] = crate::sheet::chart::lengths(grab.now, &state.geom);
        Some(
            state
                .app
                .reshape_chart(state.current, grab.index, &x, &y, &w, &h),
        )
    })
    .flatten();
    if let Some(result) = released {
        // SAFETY: no borrow held.
        unsafe {
            let _ = ReleaseCapture();
        }
        if let Err(error) = result {
            with_sheet(hwnd, |state| state.say(Some(error.to_string())));
        }
        refresh(hwnd);
        return;
    }
    // A track let go: its new size is written once, in the document's own unit, as one undo step.
    let resized = with_sheet(hwnd, |state| {
        let (edge, _, from) = state.resize.take()?;
        let now = match edge {
            Edge::Col(col) => state.geom.cols.size_of(col),
            Edge::Row(row) => state.geom.rows.size_of(row),
        };
        // A press and release with no drag is a click on the boundary, not a new size.
        if (now - from).abs() < 0.5 {
            return Some(Ok(0));
        }
        let to_mm = 1.0 / (mm_to_px(state.geom.dpi)(1.0) * state.geom.zoom);
        Some(match edge {
            Edge::Col(col) => state.app.set_col_width(
                state.current,
                col..col + 1,
                Some(grind_sheet::style::mm_length(
                    state.geom.cols.size_of(col) * to_mm,
                )),
            ),
            Edge::Row(row) => state.app.set_row_height(
                state.current,
                row..row + 1,
                Some(grind_sheet::style::mm_length(
                    state.geom.rows.size_of(row) * to_mm,
                )),
            ),
        })
    })
    .flatten();
    if let Some(result) = resized {
        // SAFETY: no borrow held.
        unsafe {
            let _ = ReleaseCapture();
        }
        if let Err(error) = result {
            with_sheet(hwnd, |state| state.say(Some(error.to_string())));
        }
        refresh(hwnd);
        return;
    }
    // A bar button pressed and still under the pointer is activated now, after the borrow, since
    // several open a modal chooser (decision 7).
    let pressed = with_sheet(hwnd, |state| {
        state.drag = None;
        state
            .bar_pressed
            .take()
            .filter(|target| state.bar_hover == Some(*target))
    })
    .flatten();
    // SAFETY: the borrow above is released.
    unsafe {
        let _ = ReleaseCapture();
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    match pressed {
        Some(Target::Button(command)) => do_command(hwnd, command),
        Some(Target::More) => bar_more(hwnd),
        Some(Target::Details) => toggle_details(hwnd),
        None => {}
    }
}

/// What a sheet's command bar is keyed on: the sheet, the selection and the selected chart.
type BarKey = (usize, Selection, Option<usize>);

/// What is selected now, inspected (`grind_sheet::inspect`) — the selected chart, else the cells.
fn inspection(state: &Sheet) -> grind_sheet::inspect::Inspection {
    let key = (state.current, state.selection, state.chart_now());
    if let Some((held, seen)) = &*state.inspected.borrow()
        && *held == key
    {
        return seen.clone();
    }
    let seen = key
        .2
        .and_then(|index| grind_sheet::inspect::chart(&state.app, state.current, index))
        .unwrap_or_else(|| grind_sheet::inspect::cells(&state.app, state.current, state.selection));
    state.inspected.replace(Some((key, seen.clone())));
    seen
}

/// The bar's buttons and where each went, room kept at its end for the Details pane's toggle.
fn bar_laid(state: &Sheet) -> (Vec<commandbar::Button>, commandbar::Laid) {
    let buttons = bar::buttons(&inspection(state));
    let laid = state
        .geom
        .bar(&commandbar::slots(&buttons, gdi::icon_face().is_some()));
    (buttons, laid)
}

/// What on the command bar a point is on.
fn bar_hit(state: &Sheet, x: f64, y: f64) -> Option<Target> {
    if state.geom.details_toggle_rect().contains(x, y) {
        return Some(Target::Details);
    }
    let (buttons, laid) = bar_laid(state);
    if laid.on_more(x, y) {
        return Some(Target::More);
    }
    laid.hit(x, y)
        .map(|index| Target::Button(buttons[index].command))
}

/// What a text pane's command bar is keyed on: the document's revision and the selection.
type TextKey = (u64, Caret, Caret);

/// What is selected in the text pane now, inspected (`grind_text::inspect`).
fn text_inspection(text: &Text) -> grind_text::inspect::Inspection {
    let (from, to) = if text.has_selection() {
        text.range()
    } else {
        (text.editor.caret, text.editor.caret)
    };
    let key = (text.app.revision(), from, to);
    if let Some((held, seen)) = &*text.inspected.borrow()
        && *held == key
    {
        return seen.clone();
    }
    let Ok(seen) = grind_text::inspect::at(&text.app, from, to) else {
        return grind_text::inspect::Inspection {
            subject: grind_text::inspect::Subject::Caret,
            facts: Vec::new(),
            properties: Vec::new(),
            verbs: Vec::new(),
        };
    };
    text.inspected.replace(Some((key, seen.clone())));
    seen
}

/// The text pane's bar buttons and where each went.
fn text_bar_laid(text: &Text) -> (Vec<commandbar::Button>, commandbar::Laid) {
    let buttons = text::bar::buttons(&text_inspection(text));
    let laid = text
        .page
        .bar(&commandbar::slots(&buttons, gdi::icon_face().is_some()));
    (buttons, laid)
}

/// What on the text pane's command bar a point is on.
fn text_bar_hit(text: &Text, x: f64, y: f64) -> Option<Target> {
    if text.page.details_toggle_rect().contains(x, y) {
        return Some(Target::Details);
    }
    let (buttons, laid) = text_bar_laid(text);
    if laid.on_more(x, y) {
        return Some(Target::More);
    }
    laid.hit(x, y)
        .map(|index| Target::Button(buttons[index].command))
}

/// `…`: the buttons the window is too narrow for, then the formatting the bar leaves out, as a
/// menu under it — WinUI's overflow. Either pane's.
fn bar_more(hwnd: HWND) {
    let overflow = |buttons: Vec<commandbar::Button>, laid: commandbar::Laid| {
        let hidden: Vec<Command> = laid
            .overflow()
            .into_iter()
            .map(|index| buttons[index].command)
            .collect();
        laid.more.map(|more| (hidden, (more.x, more.y + more.h)))
    };
    let found = if is_text(hwnd) {
        with_text(hwnd, |text| {
            let (buttons, laid) = text_bar_laid(text);
            overflow(buttons, laid).map(|found| (found, text::bar::SECONDARY.as_slice()))
        })
    } else {
        with_sheet(hwnd, |state| {
            let (buttons, laid) = bar_laid(state);
            overflow(buttons, laid).map(|found| (found, bar::SECONDARY.as_slice()))
        })
    };
    let Some(((hidden, at), secondary)) = found.flatten() else {
        return;
    };
    let mut point = POINT {
        x: at.0.round() as i32,
        y: at.1.round() as i32,
    };
    // SAFETY: the popup is built and destroyed within this call, and `TrackPopupMenuEx` is the
    // one nested message loop in it — decision 7's rule, and nothing is borrowed across it.
    let picked = unsafe {
        let _ = ClientToScreen(hwnd, &raw mut point);
        let Ok(popup) = CreatePopupMenu() else {
            return;
        };
        let groups = [hidden.as_slice(), secondary];
        let mut taken = Vec::new();
        for (index, group) in groups.into_iter().filter(|g| !g.is_empty()).enumerate() {
            if index > 0 {
                let _ = AppendMenuW(popup, MF_SEPARATOR, 0, PCWSTR::null());
            }
            for command in group {
                if let Some(label) = menu::label_for(*command) {
                    let label = gdi::wide(&menu::spoken(label, &mut taken));
                    let _ = AppendMenuW(
                        popup,
                        MF_STRING,
                        usize::from(command.id()),
                        PCWSTR(label.as_ptr()),
                    );
                }
            }
        }
        let result = TrackPopupMenuEx(
            popup,
            (TPM_RETURNCMD | TPM_LEFTBUTTON).0,
            point.x,
            point.y,
            hwnd,
            None,
        );
        let _ = DestroyMenu(popup);
        result
    };
    if let Some(command) = menu::command_for(picked.0 as u16) {
        do_command(hwnd, command);
    }
}

/// Put the caret in the name box: move the control over the drawn box, fill it, select all, show
/// it — with **nothing borrowed**, since `ShowWindow` and `SetFocus` dispatch messages
/// synchronously.
fn open_name_box(hwnd: HWND) {
    // An edit and an address are two things to type in one window, and only one of them can
    // have the keyboard. Committing rather than cancelling is the same answer a click gets.
    if !settle_edit(hwnd) {
        return;
    }
    let Some((edit, rect, text)) = with_sheet(hwnd, |state| {
        state.name_box_open = true;
        state.drag = None;
        (
            state.name_box,
            state.geom.name_box_rect(),
            status::name_box_text(&state.app, state.current, state.selection),
        )
    }) else {
        return;
    };
    if edit.is_invalid() {
        return;
    }
    let wide = gdi::wide(&text);
    move_to(edit, rect, false);
    // SAFETY: the control is this window's child and outlives the call; the text buffer is a
    // NUL-terminated local, which is what `SetWindowTextW`'s `PCWSTR` wants.
    unsafe {
        let _ = SetWindowTextW(edit, PCWSTR(wide.as_ptr()));
        let _ = ShowWindow(edit, SW_SHOW);
        let _ = SetFocus(Some(edit));
        // Everything selected, so typing an address replaces the one that is there — the
        // behaviour of every other name box, and the reason it is worth pressing F5 twice.
        SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
}

/// Finish with the name box: go where it says, or put it away. Idempotent, and that matters:
/// hiding the control fires `EN_KILLFOCUS`, which calls back in here. The flag is cleared *first*,
/// so the second call returns rather than stealing the focus back.
fn close_name_box(hwnd: HWND, commit: bool) {
    let Some((edit, was_open)) = with_sheet(hwnd, |state| {
        (
            state.name_box,
            std::mem::replace(&mut state.name_box_open, false),
        )
    }) else {
        return;
    };
    if !was_open || edit.is_invalid() {
        return;
    }
    let typed = if commit {
        window_text(edit)
    } else {
        String::new()
    };
    // SAFETY: the borrow above is released; both calls dispatch messages synchronously.
    unsafe {
        let _ = ShowWindow(edit, SW_HIDE);
        let _ = SetFocus(Some(hwnd));
    }
    // SAFETY: a fresh borrow, taken after the window calls rather than across them.
    unsafe {
        with_sheet(hwnd, |state| {
            // Nonsense goes nowhere: the box closes and the selection stays, less alarming than an
            // error dialog for a typo.
            if let Some(to) = status::locate(&state.app, state.current, &typed) {
                state.selection = to;
                state.reveal();
            }
            sync_scrollbars(hwnd, state);
        });
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

// ---------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------

/// Start an edit: put the control where the text goes, seed it, and give it the focus.
///
/// `on_bar` forces it onto the formula bar; otherwise [`Sheet::editor_rect`] decides, and picks
/// the bar anyway for a cell that is scrolled out of sight.
fn begin_edit(hwnd: HWND, seed: Seed, on_bar: bool) {
    // Released before [`begin_edit_with`] takes its own borrow, which it must, since it moves a
    // window.
    let Some(text) = with_sheet(hwnd, |state| match seed {
        Seed::Char(c) => c.to_string(),
        Seed::Cell => status::formula_bar_text(&state.app, state.current, state.selection),
    }) else {
        return;
    };
    begin_edit_with(hwnd, text, seed.mode(), on_bar);
}

/// The same, with the text given rather than derived from a [`Seed`] — the function list's door
/// in, which starts an edit holding `=SUM(` and belongs to no cell's own content.
fn begin_edit_with(hwnd: HWND, text: String, mode: state::Mode, on_bar: bool) {
    let Some((edit, rect)) = with_sheet(hwnd, |state| {
        state.mode = mode;
        state.editor_on_bar = on_bar;
        state.drag = None;
        (state.editor, state.editor_rect())
    }) else {
        return;
    };
    if edit.is_invalid() {
        return;
    }
    let wide = gdi::wide(&text);
    let caret = state::caret_at(&text, text.len());
    move_to(edit, rect, false);
    // SAFETY: the borrow is released, which matters because `SetFocus` calls straight back in
    // with the `EN_KILLFOCUS` of whatever had the keyboard before. The text buffer is a
    // NUL-terminated local that outlives the call.
    unsafe {
        let _ = SetWindowTextW(edit, PCWSTR(wide.as_ptr()));
        let _ = ShowWindow(edit, SW_SHOW);
        let _ = SetFocus(Some(edit));
        // The caret goes to the end in both modes: typing over a cell has one character to be
        // after, and F2 opens a cell to be amended rather than replaced.
        select(edit, caret, caret);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    // What the seeded text says before a key is pressed: `=SUM(B2:B4)` opened with F2 shows its
    // signature at once, and the function list's `=AVERAGE(` its first argument.
    //
    // **Last**: `SetWindowTextW` fires `EN_CHANGE`, wired to [`editor_changed`], which reads
    // `EM_GETSEL` while the caret is still at zero — a band for an empty prefix, which is none.
    // Asking again here, with the caret placed, makes it stay; `editor_changed` also refreshes,
    // moving this control down when the band took height from the grid.
    editor_changed(hwnd);
}

/// Store what the editor holds and close it, moving the cursor if a key asked to — idempotent for
/// [`close_name_box`]'s reason, since hiding the control fires `EN_KILLFOCUS`.
fn commit_edit(hwnd: HWND, dir: Option<Dir>) {
    let Some((edit, open)) = with_sheet(hwnd, |state| (state.editor, state.mode.is_editing()))
    else {
        return;
    };
    if !open || edit.is_invalid() {
        return;
    }
    let text = window_text(edit);
    let store = match grind_sheet::formula::display::to_input(&text) {
        Ok(store) => store,
        // A formula that will not parse **does not commit**: the edit stays open with the caret on
        // the problem, rather than storing `=SUM(B2` as text.
        Err(error) => {
            let caret = state::caret_at(&text, error.at);
            with_sheet(hwnd, |state| {
                state.say(Some(notice::bad_formula(&error.message)));
            });
            // The banner takes its height out of the grid, so the cell the editor is sitting on
            // has just moved down by one banner. `refresh` is what moves the control with it —
            // and the reason that is a *shared* function rather than a `MoveWindow` here.
            refresh(hwnd);
            // SAFETY: nothing is borrowed; both calls dispatch messages.
            unsafe {
                let _ = SetFocus(Some(edit));
                select(edit, caret, caret);
            }
            return;
        }
    };
    // A refused entry stays open as well, to be put right. `App::enter` notifies its observer from
    // inside this borrow, which works because the observer *posts* rather than sends — see
    // [`Changed`].
    let entered = with_sheet(hwnd, |state| {
        let at = state.selection.active;
        (state.app).enter(state.current, at, &store, RecalcMode::Document)
    });
    if let Some(Err(error @ grind_sheet::Error::NotAccepted(_))) = &entered {
        with_sheet(hwnd, |state| state.say(Some(error.to_string())));
        refresh(hwnd);
        // SAFETY: nothing is borrowed; the call dispatches messages.
        unsafe {
            let _ = SetFocus(Some(edit));
        }
        return;
    }
    // Closed before the focus moves, so that the `EN_KILLFOCUS` hiding it fires finds nothing left
    // to do.
    with_sheet(hwnd, |state| {
        state.editor_on_bar = false;
        state.mode = state::Mode::Ready;
        // Whatever the banner was saying, it was about this edit, and so was the band.
        state.say(None);
        state.assist_done();
    });
    // SAFETY: the borrow is released; both calls dispatch messages synchronously.
    unsafe {
        let _ = ShowWindow(edit, SW_HIDE);
        let _ = SetFocus(Some(hwnd));
    }
    with_sheet(hwnd, |state| {
        match entered {
            // A recalculation that was skipped is a state the document is now in, and a
            // state is what the banner is for.
            Some(Ok(outcome)) => {
                if let Some(recalc) = outcome.recalc.filter(|recalc| recalc.spoiled > 0) {
                    state.say(Some(notice::recalc_skipped(recalc.spoiled)));
                } else if let Some(note) = outcome.note(state.app.locale().as_ref()) {
                    // `1.5` in a German document was read as one and a half — the core's
                    // sentence, as `error.to_string()` is below.
                    state.say(Some(note));
                    let offer = state.app.entry_offer();
                    state.banner_action = offer.map(|offer| BannerAction::Reread(offer.label));
                }
            }
            Some(Err(error)) => state.say(Some(error.to_string())),
            None => {}
        }
        if let Some(dir) = dir {
            state.move_by(dir);
        }
    });
    refresh(hwnd);
}

/// [`commit_edit`] before something else happens: `false` when what was typed will not store, and
/// the editor is still open on it.
fn settle_edit(hwnd: HWND) -> bool {
    commit_edit(hwnd, None);
    with_sheet(hwnd, |state| state.mode.is_editing()) != Some(true)
}

/// Throw the edit away. The document is not touched, which is the whole promise of Escape.
fn cancel_edit(hwnd: HWND) {
    let Some((edit, was_open)) = with_sheet(hwnd, |state| {
        let was_open = std::mem::replace(&mut state.mode, state::Mode::Ready).is_editing();
        state.editor_on_bar = false;
        state.say(None);
        state.assist_done();
        (state.editor, was_open)
    }) else {
        return;
    };
    if !was_open || edit.is_invalid() {
        return;
    }
    // SAFETY: the borrow is released; both calls dispatch messages synchronously.
    unsafe {
        let _ = ShowWindow(edit, SW_HIDE);
        let _ = SetFocus(Some(hwnd));
    }
    refresh(hwnd);
}

/// The editor's text changed, so the drawn formula bar mirroring it and the assist band are
/// recomputed and repainted — **only those two bands** when the band's height is unchanged, so a
/// keystroke does not redraw the grid; a full [`refresh`] when it appeared or disappeared, which
/// moves the editor too.
fn editor_changed(hwnd: HWND) {
    let Some((edit, text)) = editor_text(hwnd) else {
        return;
    };
    let caret = editor_caret(edit, &text);
    let Some(moved) = with_sheet(hwnd, |state| state.assist(&text, caret)) else {
        return;
    };
    if moved {
        refresh(hwnd);
    } else {
        refresh_bands(hwnd);
    }
}

/// The editor control and what it holds, or `None` when no edit is open.
fn editor_text(hwnd: HWND) -> Option<(HWND, String)> {
    let (edit, open) = (with_sheet(hwnd, |state| (state.editor, state.mode.is_editing())))?;
    (open && !edit.is_invalid()).then(|| (edit, window_text(edit)))
}

/// Where the caret is in the editor, as a **byte** offset into `text`: `EM_GETSEL` reports a
/// selection in UTF-16 units, whose end is the caret; [`state::byte_at`] converts.
fn editor_caret(edit: HWND, text: &str) -> usize {
    let mut end: u32 = 0;
    // SAFETY: `edit` is one of this window's controls, and the out-parameter is a live local.
    unsafe {
        SendMessageW(
            edit,
            EM_GETSEL,
            Some(WPARAM(0)),
            Some(LPARAM(std::ptr::from_mut(&mut end) as isize)),
        );
    }
    state::byte_at(text, i32::try_from(end).unwrap_or(i32::MAX))
}

/// `EM_SETSEL`, which counts UTF-16 units — see [`state::caret_at`], which is the conversion.
fn select(edit: HWND, from: i32, to: i32) {
    // SAFETY: `edit` is one of this window's controls and outlives the call.
    unsafe {
        SendMessageW(
            edit,
            EM_SETSEL,
            Some(WPARAM(from as usize)),
            Some(LPARAM(to as isize)),
        );
    }
}

/// A window's text, as a Rust string.
fn window_text(hwnd: HWND) -> String {
    // SAFETY: the length is asked for first and the buffer sized from it, with room for the
    // terminator `GetWindowTextW` always writes.
    unsafe {
        let length = GetWindowTextLengthW(hwnd);
        if length <= 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; length as usize + 1];
        let written = GetWindowTextW(hwnd, &mut buffer);
        String::from_utf16_lossy(&buffer[..written.max(0) as usize])
    }
}

// ---------------------------------------------------------------------------
// The verbs
// ---------------------------------------------------------------------------

/// Run a verb from a menu item or its accelerator. Every one acts on the **document**, so an edit
/// in progress is committed first — the half-typed cell is part of what Save writes and Undo takes
/// back. Exhaustive on purpose: a command with no handler fails the build, as one in no menu fails
/// `menu.rs`'s test.
fn do_command(hwnd: HWND, command: Command) {
    if is_welcome(hwnd) {
        welcome_command(hwnd, command);
        return;
    }
    if is_text(hwnd) {
        text_command(hwnd, command);
        return;
    }
    // The verbs meaning something *into* an open edit: a function picked while typing, and today's
    // date, go in at the caret, where committing first would try to store a half-formula.
    match command {
        Command::FunctionList => return function_list(hwnd),
        Command::InsertToday => return insert_today(hwnd),
        _ => {}
    }
    if !settle_edit(hwnd) && !matches!(command, Command::Exit) {
        return;
    }
    match command {
        Command::NewSheet => new_document(hwnd, DocumentKind::Spreadsheet),
        Command::NewText => new_document(hwnd, DocumentKind::Text),
        Command::NewFromBudget
        | Command::NewFromExpenses
        | Command::NewFromLetter
        | Command::NewFromMeeting => {
            start_from(hwnd, command.starter().unwrap_or_default());
        }
        Command::Welcome => welcome_screen(hwnd),
        Command::Open => open_document(hwnd),
        Command::Save => {
            save(hwnd);
        }
        Command::SaveAs => {
            save_as(hwnd);
        }
        // Not `DestroyWindow`: through `WM_CLOSE`, this item, Alt+F4 and the X are one verb with
        // one close question.
        Command::Exit => {
            // SAFETY: nothing is borrowed, and posting only queues the message.
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        Command::Undo => history(hwnd, true),
        Command::Redo => history(hwnd, false),
        Command::Cut => copy(hwnd, true),
        Command::Copy => copy(hwnd, false),
        Command::Paste => paste(hwnd),
        Command::ClearCells => clear_cells(hwnd),
        Command::FillDown => fill(hwnd, true),
        Command::FillRight => fill(hwnd, false),
        Command::FillAcross => fill_across(hwnd),
        Command::MergeCells => merge_cells(hwnd, true),
        Command::UnmergeCells => merge_cells(hwnd, false),
        Command::InsertRows => insert_lines(hwnd, grind_sheet::nav::Dir::Up),
        Command::InsertRowsBelow => insert_lines(hwnd, grind_sheet::nav::Dir::Down),
        Command::InsertCols => insert_lines(hwnd, grind_sheet::nav::Dir::Left),
        Command::InsertColsRight => insert_lines(hwnd, grind_sheet::nav::Dir::Right),
        Command::DeleteRows => delete_lines(hwnd, false),
        Command::DeleteCols => delete_lines(hwnd, true),
        Command::InsertChart => insert_chart(hwnd, None),
        Command::InsertBarChart
        | Command::InsertLineChart
        | Command::InsertPieChart
        | Command::InsertAreaChart => {
            insert_chart(hwnd, command.inserts_chart_kind());
        }
        Command::ChartToBar | Command::ChartToLine | Command::ChartToPie | Command::ChartToArea => {
            if let Some(kind) = command.chart_kind() {
                set_chart_kind(hwnd, kind);
            }
        }
        Command::PreviewChart => preview_chart(hwnd),
        Command::DeleteChart => delete_chart(hwnd),
        Command::RestyleChart => restyle_chart(hwnd),
        Command::MoveChart => move_chart(hwnd),
        Command::ExportChart => export_chart(hwnd),
        Command::WrapText => wrap_text(hwnd),
        Command::BordersAll => borders(hwnd, true),
        Command::BordersNone => borders(hwnd, false),
        Command::CopyValue => copy_value(hwnd),
        Command::CopyFormatting => copy_formatting(hwnd),
        Command::PasteFormatting => paste_formatting(hwnd),
        Command::FormulaToValue => formula_to_value(hwnd),
        Command::HideRows => hide_tracks(hwnd, true, true),
        Command::ShowRows => hide_tracks(hwnd, true, false),
        Command::HideColumns => hide_tracks(hwnd, false, true),
        Command::ShowColumns => hide_tracks(hwnd, false, false),
        Command::RowHeight => track_size(hwnd, true),
        Command::FitColumns => fit_columns(hwnd),
        Command::FitRows => fit_tracks(hwnd, Fit::Rows),
        Command::FitSheet => fit_tracks(hwnd, Fit::Sheet),
        Command::FitOnOpen => toggle_fit_on_open(hwnd),
        Command::KeepFit => keep_fit(hwnd),
        Command::ColumnWidth => track_size(hwnd, false),
        Command::Comment => comment_on_cell(hwnd),
        Command::ChooseEntry => open_list_menu(hwnd),
        Command::InsertToday => insert_today(hwnd),
        Command::PickDate => pick_date(hwnd),
        Command::AcceptEntries => accept_entries(hwnd),
        Command::DataBars => data_bars(hwnd),
        Command::LinkCell => link_cell(hwnd),
        Command::FollowLink => {
            if !follow_link(hwnd) {
                with_sheet(hwnd, |state| {
                    state.say(Some(tr!("No link in this cell").to_owned()));
                });
                refresh(hwnd);
            }
        }
        Command::DefineName => define_name(hwnd),
        Command::RenameName => rename_name(hwnd),
        Command::InlineName => inline_name(hwnd),
        Command::DeleteName => delete_name(hwnd),
        Command::DocumentLocale => document_locale(hwnd),
        Command::NormalizeLocale => normalize_locale(hwnd),
        Command::FindCalculation => find_calculation(hwnd),
        Command::TraceDependencies => trace_dependencies(hwnd),
        Command::ScratchCalculator => scratch_calculator(hwnd),
        Command::Evaluate => evaluate(hwnd),
        Command::GoTo => open_name_box(hwnd),
        Command::Find => find(hwnd),
        Command::FindNext => find_step(hwnd, find::Towards::Next),
        Command::FindPrevious => find_step(hwnd, find::Towards::Previous),
        Command::Replace => replace(hwnd),
        Command::ImportCsv => import_csv(hwnd, false),
        Command::ImportCsvWith => import_csv(hwnd, true),
        Command::ExportCsv => export_csv(hwnd),
        Command::ExportPdf => export_pdf(hwnd),
        Command::PrintPreview => print_preview(hwnd),
        Command::Print => print(hwnd),
        Command::Recalculate => recalculating::recalculate(hwnd),
        Command::ToggleFilter => toggle_filter(hwnd),
        Command::CopyTotal => copy_total(hwnd),
        Command::PasteTransposed => paste_special(hwnd, None),
        Command::PasteAdd => paste_special(hwnd, Some(clip::Operation::Add)),
        Command::PasteSubtract => paste_special(hwnd, Some(clip::Operation::Subtract)),
        Command::PasteMultiply => paste_special(hwnd, Some(clip::Operation::Multiply)),
        Command::PasteDivide => paste_special(hwnd, Some(clip::Operation::Divide)),
        Command::InsertSum => insert_total(hwnd, grind_sheet::inspect::Total::Sum),
        Command::InsertCount => insert_total(hwnd, grind_sheet::inspect::Total::Count),
        Command::InsertAverage => insert_total(hwnd, grind_sheet::inspect::Total::Average),
        Command::SortAscending => sort(hwnd, false),
        Command::SortDescending => sort(hwnd, true),
        Command::FormatTable => format_table(hwnd, None),
        Command::FormatTableTotals => format_table_totals(hwnd),
        Command::AddRule => add_rule(hwnd),
        Command::RemoveRule => remove_rule(hwnd),
        Command::GroupThousands => format_group_thousands(hwnd),
        Command::CurrencyEuro | Command::CurrencyDollar | Command::CurrencyPound => {
            if let Some(index) = command.currency() {
                set_currency(hwnd, index);
            }
        }
        Command::CurrencyMore => choose_currency(hwnd),
        Command::SheetAdd => sheet_add(hwnd),
        Command::SheetRename => sheet_rename(hwnd),
        Command::SheetDelete => sheet_delete(hwnd),
        Command::SheetHide => sheet_hide(hwnd),
        Command::SheetShow => sheet_unhide(hwnd),
        Command::Freeze => toggle_freeze(hwnd),
        Command::PrintRange => say_printed(hwnd, grind_sheet::verbs::toggle_print_range),
        Command::PrintRepeat => say_printed(hwnd, grind_sheet::verbs::toggle_print_repeat),
        Command::DetailsPane => toggle_details(hwnd),
        Command::SheetNext => sheet_step(hwnd, 1),
        Command::SheetPrevious => sheet_step(hwnd, -1),
        Command::ShowSource => show_source(hwnd),
        Command::CheckDocument => check_document(hwnd),
        Command::ToggleRoles => toggle_overlay(hwnd, |o| &mut o.roles),
        Command::ToggleFindings => toggle_overlay(hwnd, |o| &mut o.findings),
        Command::ToggleFormulas => toggle_formulas(hwnd),
        Command::ZoomIn => zoom_by(hwnd, 1.25),
        Command::ZoomOut => zoom_by(hwnd, 0.8),
        Command::ZoomReset => zoom_to(hwnd, 1.0),
        Command::ToggleNames => toggle_overlay(hwnd, |o| &mut o.names),
        // Handled above, before the commit — but the match stays exhaustive, which is what says
        // every command has a handler.
        Command::FunctionList => function_list(hwnd),
        Command::ExplainFormula => explain_formula(hwnd),
        Command::ToggleFriendly => toggle_friendly(hwnd),
        // The format strip's verbs, from the menu or a key — the same `format_control` a click on
        // the strip reaches, so the two cannot mean different things.
        Command::Bold => format_control(hwnd, format::Control::Bold),
        Command::Italic => format_control(hwnd, format::Control::Italic),
        Command::Underline => format_control(hwnd, format::Control::Underline),
        Command::Strike => format_control(hwnd, format::Control::Strike),
        Command::AlignLeft => format_control(hwnd, format::Control::AlignLeft),
        Command::AlignCenter => format_control(hwnd, format::Control::AlignCenter),
        Command::AlignRight => format_control(hwnd, format::Control::AlignRight),
        Command::IndentLess => format_control(hwnd, format::Control::Outdent),
        Command::IndentMore => format_control(hwnd, format::Control::Indent),
        Command::TextRotation => format_pick_rotation(hwnd),
        Command::PickColor => format_control(hwnd, format::Control::Color),
        Command::PickBackground => format_control(hwnd, format::Control::Background),
        Command::NumberFormat => format_control(hwnd, format::Control::Number),
        Command::FewerDecimals => format_control(hwnd, format::Control::FewerDecimals),
        Command::MoreDecimals => format_control(hwnd, format::Control::MoreDecimals),
        Command::ClearFormatting => format_control(hwnd, format::Control::Clear),
        // The text pane's, and this one has no run, block or outline to work with.
        Command::Code
        | Command::PickFamily
        | Command::PickSize
        | Command::PickHighlight
        | Command::Title
        | Command::Subtitle
        | Command::Paragraph
        | Command::Heading1
        | Command::Heading2
        | Command::Heading3
        | Command::BulletedList
        | Command::NumberedList
        | Command::Outline
        | Command::FocusMode
        | Command::BlockKindDialog
        | Command::InsertPicture
        | Command::AltText
        | Command::ReplacePicture
        | Command::InsertTable
        | Command::RepeatHeaderRow
        | Command::EqualColumns
        | Command::Bookmark
        | Command::InsertFootnote
        | Command::InsertEndnote
        | Command::EditNote
        | Command::Link
        | Command::RemoveLink
        | Command::ParagraphStyle
        | Command::ParagraphUp
        | Command::ParagraphDown
        | Command::ParagraphDelete
        | Command::ImportMarkdown
        | Command::ExportMarkdown
        | Command::PageSetup
        // Grammar is for documents, never a spreadsheet's labels.
        | Command::NextGrammarFinding
        | Command::ToggleGrammar
        | Command::GrammarStyle => {}
        Command::NextMisspelling => sheet_next_misspelling(hwnd),
        Command::PersonalDictionary => personal_dictionary(hwnd),
        Command::ToggleSpelling => sheet_toggle_spelling(hwnd),
        Command::ImportReport => show_import_report(hwnd),
        Command::Properties => show_properties(hwnd),
        Command::Preferences => preferences(hwnd, false),
        Command::Languages => preferences(hwnd, true),
        Command::UserGuide => open_user_guide(hwnd),
        Command::Shortcuts => show_shortcuts(hwnd),
        Command::About => dialog::about(hwnd),
        Command::Licences => dialog::licences(hwnd),
    }
}

/// The report of the import the document in this window came from, if it came from one.
fn import_report(hwnd: HWND) -> Option<String> {
    with_sheet(hwnd, |state| state.import_report.clone())
        .or_else(|| with_text(hwnd, |text| text.import_report.clone()))
        .flatten()
}

/// File ▸ Document Properties, read first and shown with no borrow held.
/// File ▸ Preferences…: every setting a row under its section's heading, the `languages` first for
/// Tools ▸ Languages…; *Edit…* flips a switch, offers a choice's list or asks for
/// the text. One a variable decides says so instead.
fn preferences(hwnd: HWND, languages: bool) {
    use grind_spell::preference::{Control, Page, Preference, prefer, sections};
    enum Row {
        Heading,
        Setting(Preference),
        Dictionary,
    }
    let mut at = 1;
    loop {
        let mut all = sections();
        all.sort_by_key(|section| (section.page == Page::Languages) != languages);
        let mut shown = Vec::new();
        let mut rows = Vec::new();
        for section in all {
            shown.push(match section.about {
                Some(about) => format!("— {} — {about}", section.title),
                None => format!("— {} —", section.title),
            });
            rows.push(Row::Heading);
            for one in section.rows {
                shown.push(format!("{}\t{}", one.title, one.shown()));
                rows.push(Row::Setting(one));
            }
            if section.dictionary {
                shown.push(tr!("Personal Dictionary…").to_owned());
                rows.push(Row::Dictionary);
            }
        }
        let Some(chosen) = dialog::edit_list(hwnd, tr!("Preferences"), &shown, at) else {
            return;
        };
        at = chosen;
        let one = match rows.get(chosen) {
            Some(Row::Setting(one)) => one,
            Some(Row::Dictionary) => {
                personal_dictionary(hwnd);
                continue;
            }
            Some(Row::Heading) | None => continue,
        };
        if let Some(variable) = &one.locked {
            dialog::error(
                hwnd,
                &tr!(
                    "{variable} is set and decides {setting}.",
                    variable = variable,
                    setting = one.key
                ),
            );
            continue;
        }
        let typed = match &one.control {
            Control::Switch => Some(if one.value == "on" { "off" } else { "on" }.to_owned()),
            Control::Choice(choices) => {
                let labels: Vec<String> = choices.iter().map(|(_, l)| said(l).to_owned()).collect();
                let now = choices
                    .iter()
                    .position(|(v, _)| *v == one.value)
                    .unwrap_or(0);
                dialog::choose(hwnd, one.about, &labels, now)
                    .and_then(|i| choices.get(i))
                    .map(|(value, _)| (*value).to_owned())
            }
            Control::Text => dialog::edit_line(hwnd, tr!("Preferences"), one.about, &one.value),
        };
        let Some(typed) = typed else { continue };
        match prefer(one.key, &typed) {
            Ok(()) => follow_setting(hwnd, one.key),
            Err(why) => dialog::error(hwnd, &why),
        }
    }
}

/// Do in this window what the setting `key`, just changed in Preferences, now says.
fn follow_setting(hwnd: HWND, key: &str) {
    use grind_spell::preference::load;
    if key == "spelling.spreadsheet" {
        let setting = load(DocumentKind::Spreadsheet);
        if with_sheet(hwnd, |state| state.adopt_spelling(setting)).is_some() {
            build_menu(hwnd);
            refresh(hwnd);
        }
    } else if key == "spelling.text" {
        let setting = load(DocumentKind::Text);
        if with_text(hwnd, |text| text.adopt_spelling(setting)).is_some() {
            text_refresh(hwnd);
        }
    } else if key.starts_with("grammar.") {
        let changed = with_text(hwnd, |text| {
            text.grammar = grind_grammar::setting::Setting::load();
            text.check_grammar();
        });
        if changed.is_some() {
            build_menu(hwnd);
            text_refresh(hwnd);
        }
    }
}

fn show_properties(hwnd: HWND) {
    let mut at = 0;
    loop {
        let Some(meta) = with_sheet(hwnd, |state| state.app.meta())
            .or_else(|| with_text(hwnd, |text| text.app.meta()))
        else {
            return;
        };
        let editable = meta.editable();
        let rows: Vec<String> = editable
            .iter()
            .cloned()
            .chain(meta.read_only_rows())
            .map(|(label, value)| format!("{}\t{value}", said(label)))
            .collect();
        let Some(chosen) = dialog::edit_list(hwnd, tr!("Document Properties"), &rows, at) else {
            return;
        };
        at = chosen;
        // A row past the editable ones is there to read: the list again.
        let Some((label, value)) = editable.get(chosen) else {
            continue;
        };
        let Some(text) = dialog::edit_line(hwnd, tr!("Document Properties"), said(label), value)
        else {
            continue;
        };
        let Some(changes) = grind_core::odf::MetaChanges::one(&meta, label, &text) else {
            continue;
        };
        let set = with_sheet(hwnd, |state| {
            state.app.set_meta(&changes).map_err(|e| e.to_string())
        })
        .or_else(|| {
            with_text(hwnd, |text| {
                text.app.set_meta(&changes).map_err(|e| e.to_string())
            })
        });
        if let Some(Err(error)) = set {
            dialog::error(hwnd, &error);
            return;
        }
        refresh(hwnd);
    }
}

/// File ▸ Import Report, read with no borrow held, since the dialog runs a message loop.
fn show_import_report(hwnd: HWND) {
    if let Some(report) = import_report(hwnd) {
        dialog::import_report(hwnd, &report);
    }
}

/// Undo or redo. The history is the core's — architecture rule 2 — and this is the whole of what
/// a shell does about it.
fn history(hwnd: HWND, undo: bool) {
    with_sheet(hwnd, |state| {
        let did = if undo {
            state.app.undo()
        } else {
            state.app.redo()
        };
        if did {
            // Whatever the banner said was about the document as it was.
            state.say(None);
        }
        state.touched = state
            .app
            .touched()
            .filter(|_| did)
            .map(|footprint| (footprint, std::time::Instant::now()));
    });
    start_flash(hwnd);
    refresh(hwnd);
}

/// The timer that repaints what an undo lit until it has faded.
const FLASH_TIMER: usize = 0x6C17;

/// How strong the light over a just-undone change is now — `grind_core::color::flash`.
fn flash_strength(since: std::time::Instant) -> Option<f64> {
    grind_core::color::flash(u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX))
}

fn start_flash(hwnd: HWND) {
    // SAFETY: `hwnd` is this window's; a timer with no callback posts `WM_TIMER` to it.
    unsafe {
        SetTimer(Some(hwnd), FLASH_TIMER, 30, None);
    }
}

/// `WM_TIMER` for [`FLASH_TIMER`]: repaint, and stop once nothing is lit.
fn flash_tick(hwnd: HWND) {
    let lit = with_sheet(hwnd, |state| {
        state.touched = state
            .touched
            .filter(|(_, at)| flash_strength(*at).is_some());
        state.touched.is_some()
    })
    .or_else(|| {
        with_text(hwnd, |text| {
            text.touched = text
                .touched
                .take()
                .filter(|(_, at)| flash_strength(*at).is_some());
            text.touched.is_some()
        })
    })
    .unwrap_or(false);
    // SAFETY: `hwnd` is this window's, and so is the timer.
    unsafe {
        if !lit {
            let _ = KillTimer(Some(hwnd), FLASH_TIMER);
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// Put the selection on the clipboard as `CF_UNICODETEXT`, tab- and CRLF-separated
/// (`grind_sheet::clip::rect_text`), with an HTML table of it beside, and with `cut` clear it — one `App::clear_shown`, one undo
/// step. Each cell's `App::input_text` travels, not what it displays (decision 6): pasted back it
/// reproduces the cells, and into Calc or Excel `1234.5` is a number where `1,234.50 €` is a
/// locale guess.
fn copy(hwnd: HWND, cut: bool) {
    with_sheet(hwnd, |state| {
        // A whole row or column is cut to what the sheet uses, or a copy of a column would
        // be a million lines (`nav::target`).
        let used = state.app.used_extent(state.current).unwrap_or((0, 0));
        let (start, end) = grind_sheet::nav::target(state.selection, used);
        let text = clip::rect_text(
            &state.app,
            state.current,
            start,
            end,
            App::input_text,
            "\r\n",
        );
        let html = clip::rect_html(&state.app, state.current, start, end);
        clipboard::set(hwnd, &text, Some(&html));
        if cut && let Err(error) = state.app.clear_shown(state.current, start, end) {
            state.say(Some(error.to_string()));
        }
    });
    refresh(hwnd);
}

/// Read the clipboard and fill from the selection's top-left — `App::paste_shown` under
/// `grind_sheet::clip::pasted`, one undo step. No text or table on the clipboard (an image, a
/// file list) does nothing.
fn paste(hwnd: HWND) {
    if let Some(rows) = pasted_rows(hwnd) {
        paste_rows(hwnd, &rows);
    }
}

/// The clipboard's rows, from its text or its HTML table as `grind_sheet::clip::pasted` chooses.
fn pasted_rows(hwnd: HWND) -> Option<Vec<Vec<String>>> {
    let text = clipboard::get_text(hwnd);
    let html = clipboard::get_html(hwnd);
    (text.is_some() || html.is_some()).then(|| clip::pasted(text.as_deref(), html.as_deref()))
}

/// Edit ▸ Paste Special: the clipboard transposed at the active cell, or its numbers combined
/// with the cells under the selection, a whole row or column cut to the part in use.
fn paste_special(hwnd: HWND, operation: Option<clip::Operation>) {
    let Some(rows) = pasted_rows(hwnd) else {
        return;
    };
    let Some(operation) = operation else {
        return paste_rows(hwnd, &clip::transpose(&rows));
    };
    with_sheet(hwnd, |state| {
        let used = state.app.used_extent(state.current).unwrap_or((0, 0));
        let (start, end) = grind_sheet::nav::target(state.selection, used);
        let done = state.app.paste_operation_shown(
            state.current,
            start,
            end,
            &rows,
            operation,
            RecalcMode::Document,
        );
        state.say(done.err().map(|error| error.to_string()));
    });
    refresh(hwnd);
}

fn paste_rows(hwnd: HWND, rows: &[Vec<String>]) {
    with_sheet(hwnd, |state| {
        let (start, _) = state.selection.rect();
        match state
            .app
            .paste_shown(state.current, start, rows, RecalcMode::Document)
        {
            Ok((outcome, last)) => {
                if let Some(recalc) = outcome.recalc.filter(|r| r.spoiled > 0) {
                    state.say(Some(notice::recalc_skipped(recalc.spoiled)));
                } else if let Some(note) = outcome.note(state.app.locale().as_ref()) {
                    state.say(Some(note));
                }
                state.selection = Selection {
                    anchor: start,
                    active: last,
                };
                state.reveal();
                sync_scrollbars(hwnd, state);
            }
            Err(error) => state.say(Some(error.to_string())),
        }
    });
    refresh(hwnd);
}

/// Empty the selected cells, keeping their formatting — Delete's verb, and the Edit menu's.
fn clear_cells(hwnd: HWND) {
    with_sheet(hwnd, |state| {
        let (start, end) = state.selection.rect();
        if let Err(error) = state.app.clear_shown(state.current, start, end) {
            state.say(Some(error.to_string()));
        }
    });
    refresh(hwnd);
}

/// Edit ▸ Fill Down / Fill Right (`grind_sheet::verbs::fill`).
fn fill(hwnd: HWND, down: bool) {
    with_sheet(hwnd, |state| {
        let done = grind_sheet::verbs::fill(&state.app, state.current, state.selection, down);
        state.say(Some(done.map_or_else(|why| why, notice::filled)));
    });
    refresh(hwnd);
}

/// Format ▸ Cells ▸ Merge Cells and Unmerge Cells — `App::merge`/`App::unmerge` over the selection,
/// a whole row or column cut to the part in use (`nav::target`); what the covered cells held stays.
fn merge_cells(hwnd: HWND, merge: bool) {
    with_sheet(hwnd, |state| {
        let used = state.app.used_extent(state.current).unwrap_or((0, 0));
        let (start, end) = grind_sheet::nav::target(state.selection, used);
        let said = if merge {
            match state.app.merge(state.current, start, end) {
                Ok(_) => {
                    state.selection = Selection::at(start);
                    None
                }
                Err(error) => Some(error.to_string()),
            }
        } else {
            match state.app.unmerge(state.current, start, end) {
                Ok(_) => None,
                Err(error) => Some(error.to_string()),
            }
        };
        state.say(said);
    });
    refresh(hwnd);
}

/// The status bar's arithmetic, clicked: its total on the clipboard.
/// The selection to the cell that made a lone selected cell's error, which the status bar names
/// (`place::error_cause`); `false` when there is none.
fn go_to_error_cause(hwnd: HWND) -> bool {
    let went = with_sheet(hwnd, |state| {
        let (_, sheet, pos) =
            grind_sheet::place::error_cause(&state.app, state.current, state.selection)?;
        state.current = sheet;
        state.selection = Selection::at(pos);
        Some(())
    })
    .flatten()
    .is_some();
    if went {
        refresh(hwnd);
    }
    went
}

fn copy_total(hwnd: HWND) {
    let number = with_sheet(hwnd, |state| {
        let (start, end) = state.selection.rect();
        grind_sheet::inspect::copied(&state.app, state.current, start, end)
    })
    .flatten();
    match number {
        Some(number) => {
            clipboard::set(hwnd, &number, None);
            with_sheet(hwnd, |state| {
                state.say(Some(tr!("Copied {number}", number = number)));
            });
        }
        None => {
            with_sheet(hwnd, |state| {
                state.say(Some(tr!("Nothing in the selection to add up").to_owned()));
            });
        }
    }
    refresh(hwnd);
}

/// The selection continued to `to`, a series where it defines one (`App::extend_shown`), and selected
/// with what it filled — the fill handle let go there.
fn fill_to(hwnd: HWND, to: Pos) {
    with_sheet(hwnd, |state| {
        let (start, end) = state.selection.rect();
        match state
            .app
            .extend_shown(state.current, start, end, to, RecalcMode::Document)
        {
            Ok(_) => {
                state.selection = Selection {
                    anchor: Pos::new(start.row.min(to.row), start.col.min(to.col)),
                    active: Pos::new(end.row.max(to.row), end.col.max(to.col)),
                };
                state.say(None);
            }
            Err(error) => state.say(Some(error.to_string())),
        }
    });
    refresh(hwnd);
}

/// The fill handle double-clicked: down as far as the filled column beside it goes
/// (`nav::fill_down_to`).
fn fill_down_beside(hwnd: HWND) {
    let to = with_sheet(hwnd, |state| {
        let (start, end) = state.selection.rect();
        let (rows, _) = state.app.used_extent(state.current).unwrap_or((0, 0));
        grind_sheet::nav::fill_down_to(
            start,
            end,
            rows,
            grind_sheet::nav::occupied(&state.app, state.current),
        )
    })
    .flatten();
    if let Some(to) = to {
        fill_to(hwnd, to);
    } else {
        with_sheet(hwnd, |state| {
            state.say(Some(
                tr!("Nothing beside the selection to fill along").to_owned(),
            ));
        });
        refresh(hwnd);
    }
}

/// Each selected column's total in the row under the selection, which is then selected.
fn insert_total(hwnd: HWND, total: grind_sheet::inspect::Total) {
    with_sheet(hwnd, |state| {
        let (start, end) = state.selection.rect();
        match grind_sheet::inspect::insert_below(&state.app, state.current, start, end, total) {
            Ok(Some(at)) => {
                state.selection = Selection::at(at);
                state.say(None);
            }
            Ok(None) => state.say(Some(tr!("Nothing in the selection to add up").to_owned())),
            Err(error) => state.say(Some(error.to_string())),
        }
    });
    refresh(hwnd);
}

/// Data ▸ Sort Ascending and Sort Descending — the selection, or the table around the cursor, by
/// the cursor's column (`grind_sheet::nav::sort`), left selected; a refusal is said.
fn sort(hwnd: HWND, descending: bool) {
    with_sheet(hwnd, |state| {
        match grind_sheet::nav::sort(&state.app, state.current, state.selection, descending) {
            Ok(sorted) => {
                state.selection = sorted;
                state.say(None);
            }
            Err(error) => state.say(Some(error.to_string())),
        }
    });
    refresh(hwnd);
}

/// Insert ▸ Insert Rows Above and its three siblings — as many lines as the selection spans, on
/// `side` of it, the selection moving onto them (`grind_sheet::nav::insert`); a refusal is said.
fn insert_lines(hwnd: HWND, side: grind_sheet::nav::Dir) {
    with_sheet(hwnd, |state| {
        // An edit that would not store is still open, and the cells under it must not move.
        if state.mode.is_editing() {
            return;
        }
        match grind_sheet::nav::insert(&state.app, state.current, state.selection, side) {
            Ok(inserted) => {
                state.selection = inserted;
                state.reveal();
                state.say(None);
            }
            Err(error) => state.say(Some(error.to_string())),
        }
    });
    refresh(hwnd);
}

/// Sheet ▸ Delete Rows and Delete Columns — those the selection spans, every reference following.
fn delete_lines(hwnd: HWND, cols: bool) {
    with_sheet(hwnd, |state| {
        if state.mode.is_editing() {
            return;
        }
        let (start, end) = state.selection.rect();
        let done = if cols {
            let count = end.col - start.col + 1;
            state.app.delete_cols(state.current, start.col, count)
        } else {
            let count = end.row - start.row + 1;
            state.app.delete_rows(state.current, start.row, count)
        };
        state.say(done.err().map(|error| error.to_string()));
    });
    refresh(hwnd);
}

/// Insert ▸ Chart ▸ Suggested Chart, and each kind — `grind_sheet::verbs::insert_chart` over
/// the selection, as `kind` or as the kind the cells want; this window says only where a column
/// and a row sit, in millimetres.
fn insert_chart(hwnd: HWND, kind: Option<grind_sheet::ChartKind>) {
    with_sheet(hwnd, |state| {
        let (start, end) = state.selection.rect();
        let px = 1.0 / (crate::sheet::geom::mm_to_px(state.geom.dpi)(1.0) * state.geom.zoom);
        let result = grind_sheet::verbs::insert_chart(
            &state.app,
            state.current,
            start,
            end,
            kind,
            |col, row| {
                (
                    state.geom.cols.offset_of(col) * px,
                    state.geom.rows.offset_of(row) * px,
                )
            },
        );
        state.say(Some(match result {
            Ok(_) => tr!("A chart beside the table. Ctrl+Z takes it back.").to_owned(),
            Err(error) => error.to_string(),
        }));
    });
    refresh(hwnd);
}

/// Insert ▸ Chart ▸ Chart Preview… — the chart Insert would make, in a dialog with the three kinds
/// to press, opening on the one the cells want; **Insert** is the menu's `insert_chart` as the kind
/// pressed, Cancel writes nothing. The borrow is released first (decision 7).
fn preview_chart(hwnd: HWND) {
    let made = with_sheet(hwnd, |state| {
        let (start, end) = state.selection.rect();
        let preview = |kind| {
            grind_sheet::verbs::preview_insert_chart(&state.app, state.current, start, end, kind)
        };
        let made = preview(None).and_then(|(guessed, _)| {
            let pictures = grind_sheet::ChartKind::ALL
                .into_iter()
                .map(|kind| preview(Some(kind)).map(|(chart, data)| (kind, chart, data)))
                .collect::<grind_sheet::Result<Vec<_>>>()?;
            let shown = grind_sheet::ChartKind::ALL
                .iter()
                .position(|kind| *kind == guessed.kind)
                .unwrap_or(0);
            Ok((pictures, shown))
        });
        if let Err(error) = &made {
            state.say(Some(error.to_string()));
        }
        made.ok()
            .map(|(pictures, shown)| (pictures, shown, state.geom.dpi))
    })
    .flatten();
    if let Some((pictures, shown, dpi)) = made
        && let Some(kind) = crate::dialog::chart_preview(hwnd, pictures, shown, dpi)
    {
        insert_chart(hwnd, Some(kind));
        return;
    }
    refresh(hwnd);
}

/// Format ▸ Chart ▸ Change to … Chart for each kind, and the same on a chart's own menu — the
/// selected chart, else the last, turned into `kind` (`verbs::set_chart_kind`).
fn set_chart_kind(hwnd: HWND, kind: grind_sheet::ChartKind) {
    with_sheet(hwnd, |state| {
        state.say(Some(match state.chart_target() {
            None => tr!("This sheet has no chart.").to_owned(),
            Some(index) => {
                match grind_sheet::verbs::set_chart_kind(&state.app, state.current, index, kind) {
                    Ok(said) => tr!("{said} Ctrl+Z takes it back.", said = said),
                    Err(why) => why,
                }
            }
        }));
    });
    refresh(hwnd);
}

/// Format ▸ Chart ▸ Change Chart… — the selected chart, else the last, in words
/// (`verbs::restyle_chart`). Return on a selected chart, a double click on one, and its menu.
fn restyle_chart(hwnd: HWND) {
    let Some(words) = dialog::prompt(
        hwnd,
        tr!("Change Chart"),
        &format!("{}:", said(grind_sheet::verbs::CHART_HINT)),
        "",
    ) else {
        return;
    };
    with_sheet(hwnd, |state| {
        state.say(Some(match state.chart_target() {
            None => tr!("This sheet has no chart.").to_owned(),
            Some(index) => {
                match grind_sheet::verbs::restyle_chart(&state.app, state.current, index, &words) {
                    Ok(said) => tr!("{said} Ctrl+Z takes it back.", said = said),
                    Err(why) => why,
                }
            }
        }));
    });
    refresh(hwnd);
}

/// Format ▸ Chart ▸ Move Chart Here — the selected chart, else the last: its corner to the active
/// cell's, its size kept (`verbs::move_chart`), over the offsets this window draws the grid at.
fn move_chart(hwnd: HWND) {
    with_sheet(hwnd, |state| {
        let px = 1.0 / (crate::sheet::geom::mm_to_px(state.geom.dpi)(1.0) * state.geom.zoom);
        state.say(Some(match state.chart_target() {
            None => tr!("This sheet has no chart.").to_owned(),
            Some(index) => match grind_sheet::verbs::move_chart(
                &state.app,
                state.current,
                index,
                state.selection.active,
                |col, row| {
                    (
                        state.geom.cols.offset_of(col) * px,
                        state.geom.rows.offset_of(row) * px,
                    )
                },
            ) {
                Ok(said) => tr!("{said} Ctrl+Z takes it back.", said = said),
                Err(why) => why,
            },
        }));
    });
    refresh(hwnd);
}

/// Format ▸ Chart ▸ Export Chart… — the selected chart, else the last, as a picture.
fn export_chart(hwnd: HWND) {
    let target = with_sheet(hwnd, |state| {
        let index = state.chart_target();
        if index.is_none() {
            state.say(Some(tr!("This sheet has no chart.").to_owned()));
        }
        index.map(|index| {
            let name = grind_print::chart_name(&state.app, state.current, index);
            (state.current, index, name)
        })
    });
    let Some((sheet, index, suggested)) = target.flatten() else {
        return refresh(hwnd);
    };
    let Some(path) = dialog::save_picture_path(hwnd, &suggested) else {
        return;
    };
    let name = path.to_string_lossy();
    let fonts = grind_print::Fonts::bundled();
    let written = with_sheet(hwnd, |state| {
        grind_print::export_chart(&state.app, sheet, index, &name, fonts)
    });
    let bytes = match written {
        Some(Ok(bytes)) => bytes,
        Some(Err(why)) => return dialog::error(hwnd, &why),
        None => return,
    };
    if let Err(error) = grind_core::atomic::write(&path, bytes) {
        return dialog::error(
            hwnd,
            &tr!(
                "Could not write {file}:\n\n{error}",
                file = path.display(),
                error = error
            ),
        );
    }
    with_sheet(hwnd, |state| {
        state.say(Some(tr!("Wrote {file}", file = path.display())));
    });
    refresh(hwnd);
}

/// Format ▸ Chart ▸ Delete Chart — the selected chart (Delete, Backspace, its menu), else the last.
fn delete_chart(hwnd: HWND) {
    with_sheet(hwnd, |state| {
        let target = state.chart_target();
        state.chart_selected = None;
        state.say(Some(match target {
            None => tr!("This sheet has no chart.").to_owned(),
            Some(index) => match state.app.remove_chart(state.current, index) {
                Ok(()) => grind_sheet::chart_frame::deleted_sentence(&said_keys("Ctrl+Z")),
                Err(error) => error.to_string(),
            },
        }));
    });
    refresh(hwnd);
}

/// Edit ▸ Fill Across — the cell the selection grew from, into the whole selection, references
/// shifted, as one `App::fill_shown` and so one undo step.
fn fill_across(hwnd: HWND) {
    with_sheet(hwnd, |state| {
        let (start, end) = state.selection.rect();
        state.say(Some(
            match state.app.fill_shown(
                state.current,
                // The cell the selection grew from, which is the one somebody means.
                state.selection.anchor,
                start,
                end,
                RecalcMode::Document,
            ) {
                Ok(done) => notice::filled(done.cells),
                Err(error) => error.to_string(),
            },
        ));
    });
    refresh(hwnd);
}

/// Format ▸ Alignment ▸ Wrap Text — `Toggle::Wrap` flipped over the selection, from the active
/// cell's state.
fn wrap_text(hwnd: HWND) {
    format_write(hwnd, |state, start, end| {
        let style = active_style(state);
        state.app.style_shown(
            state.current,
            start,
            end,
            grind_sheet::format::Toggle::Wrap.flipped(&style),
        )
    });
}

/// Format ▸ Cells ▸ All Borders / Remove Borders — read the active cell's style, set or clear the
/// hairline on every edge, write it over the selection: `grind_sheet::format::bordered`, one undo
/// step.
fn borders(hwnd: HWND, on: bool) {
    with_sheet(hwnd, |state| {
        let (start, end) = state.selection.rect();
        let style = state
            .app
            .style_at(state.current, state.selection.active)
            .ok()
            .flatten()
            .unwrap_or_default();
        if let Err(error) = state.app.style_shown(
            state.current,
            start,
            end,
            grind_sheet::format::bordered(&style, on),
        ) {
            state.say(Some(error.to_string()));
        }
    });
    refresh(hwnd);
}

/// Edit ▸ Copy Value — the selection as it is *shown*, on the clipboard as tab-separated text
/// (`App::value_text`). The bytes of Copy's own rectangle, with the answer instead of the source.
fn copy_value(hwnd: HWND) {
    with_sheet(hwnd, |state| {
        let used = state.app.used_extent(state.current).unwrap_or((0, 0));
        let (start, end) = grind_sheet::nav::target(state.selection, used);
        let text = clip::rect_text(
            &state.app,
            state.current,
            start,
            end,
            App::value_text,
            "\r\n",
        );
        let html = clip::rect_html(&state.app, state.current, start, end);
        clipboard::set(hwnd, &text, Some(&html));
    });
}

/// Edit ▸ Copy Formatting — the selection remembered, for Paste Formatting.
fn copy_formatting(hwnd: HWND) {
    with_sheet(hwnd, |state| {
        let used = state.app.used_extent(state.current).unwrap_or((0, 0));
        let (start, end) = grind_sheet::nav::target(state.selection, used);
        state.format_source = Some((state.current, start, end));
    });
}

/// Edit ▸ Paste Formatting — the copied cell styles and number formats over the selection,
/// repeated to fill it; one undo step.
fn paste_formatting(hwnd: HWND) {
    with_sheet(hwnd, |state| {
        let Some(source) = state.format_source else {
            state.say(Some(said(notice::FORMAT_FIRST).to_owned()));
            return;
        };
        let used = state.app.used_extent(state.current).unwrap_or((0, 0));
        let (start, end) = grind_sheet::nav::target(state.selection, used);
        if let Err(error) = state
            .app
            .clone_formatting_shown(source, (state.current, start, end))
        {
            state.say(Some(error.to_string()));
        }
    });
    refresh(hwnd);
}

/// Edit ▸ Formula to Value — every formula in the selection dropped, each cell keeping the value
/// it last computed.
fn formula_to_value(hwnd: HWND) {
    with_sheet(hwnd, |state| {
        let used = state.app.used_extent(state.current).unwrap_or((0, 0));
        let (start, end) = grind_sheet::nav::target(state.selection, used);
        state.say(Some(
            match grind_sheet::verbs::formulas_to_values(&state.app, state.current, start, end) {
                Ok(n) => notice::formulas_dropped(n),
                Err(error) => error.to_string(),
            },
        ));
    });
    refresh(hwnd);
}

/// Format ▸ Rows and Columns ▸ Hide / Show Rows or Columns — the run the selection spans,
/// `App::set_row_hidden` / `set_col_hidden`, one undo step. Showing reaches a hidden run because a
/// selection made with Shift+arrow across one still spans its indexes.
fn hide_tracks(hwnd: HWND, rows: bool, hidden: bool) {
    with_sheet(hwnd, |state| {
        let result = if rows {
            state.app.set_row_hidden(
                state.current,
                grind_sheet::verbs::rows(state.selection),
                hidden,
            )
        } else {
            state.app.set_col_hidden(
                state.current,
                grind_sheet::verbs::cols(state.selection),
                hidden,
            )
        };
        state.say(Some(match result {
            Ok(count) => notice::tracks_hidden(count, rows, hidden),
            Err(error) => error.to_string(),
        }));
    });
    refresh(hwnd);
}

/// Format ▸ Rows and Columns ▸ Row Height… / Column Width… — a length in a prompt (`2.5cm`,
/// `64pt`), over every selected row or column. `App` checks the length, so a nonsense one is the
/// notice's problem, not a column that silently vanishes. An empty answer clears the size back to
/// the default.
fn track_size(hwnd: HWND, rows: bool) {
    let prompt = if rows {
        tr!("Row height — 2.5cm, 1in or 64pt; empty for the default:")
    } else {
        tr!("Column width — 2.5cm, 1in or 64pt; empty for the default:")
    };
    let title = if rows {
        tr!("Row Height")
    } else {
        tr!("Column Width")
    };
    let Some(answer) = dialog::prompt(hwnd, title, prompt, "") else {
        return;
    };
    let size = Some(answer.trim().to_owned()).filter(|size| !size.is_empty());
    with_sheet(hwnd, |state| {
        let result = if rows {
            state.app.set_row_height(
                state.current,
                grind_sheet::verbs::rows(state.selection),
                size,
            )
        } else {
            state.app.set_col_width(
                state.current,
                grind_sheet::verbs::cols(state.selection),
                size,
            )
        };
        state.say(Some(match result {
            Ok(count) => notice::track_sized(count, rows),
            Err(error) => error.to_string(),
        }));
    });
    refresh(hwnd);
}

/// Format ▸ Rows and Columns ▸ Fit Column Width — each selected column as wide as what it holds,
/// measured in its drawing font (decision 3), with padding; an empty column keeps its width.
fn fit_columns(hwnd: HWND) {
    fit_tracks(hwnd, Fit::Columns(None));
}

/// What a fit covers: some columns (the selected ones when none are named — a double-click on a
/// column's edge names its own), the selected rows, or the whole sheet.
enum Fit {
    Columns(Option<std::ops::Range<u32>>),
    Rows,
    Sheet,
}

/// Columns fitted to what they hold and rows given back to their content, as one undo step
/// (`App::fit`): Format ▸ Rows and Columns ▸ Fit Column Width, Fit Row Height and Fit Content to
/// Cells.
fn fit_tracks(hwnd: HWND, fit: Fit) {
    with_sheet(hwnd, |state| {
        let sheet = state.current;
        let (start, end) = state.selection.rect();
        let (cols, rows) = match fit {
            Fit::Columns(cols) => (
                grind_sheet::fit::columns_in_use(
                    &state.app,
                    sheet,
                    cols.unwrap_or(start.col..end.col + 1),
                ),
                0..0,
            ),
            Fit::Rows => {
                let plan =
                    grind_sheet::fit::Plan::rows(&state.app, sheet, &(start.row..end.row + 1));
                let changed = state.app.fit(sheet, plan).unwrap_or(0);
                state.say(Some(notice::track_sized(changed, true)));
                return;
            }
            Fit::Sheet => (
                grind_sheet::fit::all_columns(&state.app, sheet),
                0..u32::MAX,
            ),
        };
        let Some(plan) = state.fit_plan(sheet, (cols, rows)) else {
            return;
        };
        let changed = state.app.fit(sheet, plan).unwrap_or(0);
        state.say(Some(notice::track_sized(changed, false)));
    });
    refresh(hwnd);
}

/// View ▸ Fit on Open: remembered for every spreadsheet, and the one open now fitted or back at
/// its own sizes. Neither writes the document.
fn toggle_fit_on_open(hwnd: HWND) {
    let on = !grind_sheet::fit::on_open();
    with_sheet(hwnd, |state| {
        if let Err(why) = grind_sheet::fit::remember_on_open(on) {
            return state.say(Some(why));
        }
        if on {
            state.show_fit();
        } else {
            for sheet in 0..state.app.sheet_count() {
                state.app.hide_fit(sheet);
            }
        }
    });
    build_menu(hwnd);
    refresh(hwnd);
}

/// View ▸ Keep These Sizes: the fit Fit on Open shows, written, one undo step per sheet.
fn keep_fit(hwnd: HWND) {
    with_sheet(hwnd, |state| {
        let sheets = 0..state.app.sheet_count();
        if !sheets.clone().any(|sheet| state.app.shows_fit(sheet)) {
            return state.say(Some(notice::no_fit_to_keep()));
        }
        for sheet in sheets {
            if let Err(error) = state.app.keep_fit(sheet) {
                return state.say(Some(error.to_string()));
            }
        }
    });
    refresh(hwnd);
}

/// Data ▸ Find a Calculation… — a word (empty for all), then every formula whose sheet, address,
/// formula text or function name has it, in a list; choosing one goes to its cell.
fn find_calculation(hwnd: HWND) {
    let Some(word) = dialog::prompt(
        hwnd,
        tr!("Find a Calculation"),
        tr!("A word in the formula, its address or a function it calls (empty lists all):"),
        "",
    ) else {
        return;
    };
    let Some(found) = with_sheet(hwnd, |state| {
        state
            .app
            .calculations()
            .into_iter()
            .filter(|calc| calc.matches(word.trim()))
            .collect::<Vec<_>>()
    }) else {
        return;
    };
    if found.is_empty() {
        with_sheet(hwnd, |state| {
            state.say(Some(
                tr!("Nothing here is calculated, or nothing matches. A cell starting with = is.")
                    .to_owned(),
            ));
        });
        return refresh(hwnd);
    }
    let rows: Vec<String> = found
        .iter()
        .map(|calc| format!("{}   {} = {}", calc.address(), calc.formula, calc.value))
        .collect();
    let Some(at) = dialog::choose(hwnd, tr!("Calculations"), &rows, 0) else {
        return;
    };
    if let Some(calc) = found.get(at) {
        go_to_address(hwnd, &calc.address());
    }
}

/// Data ▸ Trace Dependencies… — the active cell's trace outlined on the grid and listed, each line
/// with a cell a jump to it; on the traced cell again, the trace goes.
fn trace_dependencies(hwnd: HWND) {
    let Some(found) = with_sheet(hwnd, |state| {
        let at = (state.current, state.selection.active);
        if state
            .trace
            .is_some_and(|(sheet, pos, _)| (sheet, pos) == at)
        {
            state.trace = None;
            return None;
        }
        state.trace = Some((at.0, at.1, 2));
        let found = state.app.dependencies(at.0, at.1, 2).ok()?;
        let lines = found.lines(&state.app).ok()?;
        let name = state.app.sheet_name(at.0).unwrap_or_default();
        Some((grind_sheet::a1::format(Some(&name), at.1), lines))
    })
    .flatten() else {
        return refresh(hwnd);
    };
    refresh(hwnd);
    let (traced, lines) = found;
    let rows = crate::problems::trace_rows(&lines);
    let labels: Vec<String> = rows.iter().map(|(label, _)| label.clone()).collect();
    let Some(at) = dialog::choose(
        hwnd,
        &tr!("Dependencies of {cell}", cell = traced),
        &labels,
        0,
    ) else {
        return;
    };
    if let Some((_, Some(address))) = rows.get(at) {
        go_to_address(hwnd, address);
    }
}

/// Tools ▸ Scratch Calculator… — the tape as a notebook (`dialog::scratch`), kept with the window
/// between openings, and opened as a spreadsheet when it closes on that button.
fn scratch_calculator(hwnd: HWND) {
    let Some(tape) = with_sheet(hwnd, |state| {
        let locale = state.app.locale();
        state
            .tape
            .take()
            .unwrap_or_else(|| grind_sheet::Tape::new(locale))
    }) else {
        return;
    };
    let (tape, open) = dialog::scratch(hwnd, tape);
    with_sheet(hwnd, |state| state.tape = Some(tape));
    if open {
        open_tape(hwnd);
    }
}

/// The tape as a new spreadsheet in this window, the way an import arrives: unsaved, no path, and
/// Save As offering `tape.fods`. The tape comes along, for the next time.
fn open_tape(hwnd: HWND) {
    let Some(promoted) = (with_sheet(hwnd, |state| {
        state.tape.as_ref().map(grind_sheet::Tape::promote)
    }))
    .flatten() else {
        return;
    };
    let doc = match promoted {
        Ok(doc) => doc,
        Err(error) => return dialog::error(hwnd, &error.to_string()),
    };
    if !offer_to_save(hwnd) {
        return;
    }
    let app = grind_sheet::App::new();
    if let Err(error) = app.open_document(doc) {
        return dialog::error(hwnd, &error.to_string());
    }
    let Some((theme, tape)) = with_sheet(hwnd, |state| (state.theme, state.tape.take())) else {
        return;
    };
    let mut sheet = opened_sheet_on(app, None, theme);
    sheet.imported = Some(PathBuf::from("tape.fods"));
    sheet.dirty = true;
    sheet.tape = tape;
    adopt(hwnd, Pane::Sheet(Box::new(sheet)));
}

/// Data ▸ Document Locale… — a tag (`de-DE`, `fr`; empty for none) for how this document spells and
/// reads numbers. `grind_sheet::verbs::locale` reads the tag, `App::set_locale` is one undo step.
fn document_locale(hwnd: HWND) {
    let Some(now) = with_sheet(hwnd, |state| state.app.locale().map_or_default(|l| l.tag())) else {
        return;
    };
    let Some(typed) = dialog::prompt(
        hwnd,
        tr!("Document Locale"),
        tr!("A locale tag such as de-DE (empty for none):"),
        &now,
    ) else {
        return;
    };
    with_sheet(hwnd, |state| {
        state.say(Some(
            if let Ok(locale) = grind_sheet::verbs::locale(&typed) {
                match state.app.set_locale(locale) {
                    Ok(()) => tr!("The document's locale is set. Ctrl+Z takes it back.").to_owned(),
                    Err(error) => error.to_string(),
                }
            } else {
                tr!(
                    "“{locale}” is not a locale — try de-DE.",
                    locale = typed.trim()
                )
            },
        ));
    });
    refresh(hwnd);
}

/// *Normalize Number Locale* — every number spelled the document's way, one undo step.
fn normalize_locale(hwnd: HWND) {
    with_sheet(hwnd, |state| {
        let done = state
            .app
            .normalize_locale(None, grind_sheet::RecalcMode::Document);
        state.say(match done {
            // A change says itself, with how to take it back, when the window refreshes.
            Ok(done) if done.changed => None,
            Ok(done) => Some(done.sentence(state.app.locale().as_ref())),
            Err(error) => Some(error.to_string()),
        });
    });
    refresh(hwnd);
}

/// Sheet ▸ Link This Cell… — where the active cell's text links to; emptied, it is plain text
/// (`grind_sheet::verbs::link_on`).
fn link_cell(hwnd: HWND) {
    let Some((sheet, at, was)) = with_sheet(hwnd, |state| {
        let (sheet, at) = (state.current, state.selection.active);
        let was = grind_sheet::verbs::link_at(&state.app, sheet, at);
        (sheet, at, was.unwrap_or_default())
    }) else {
        return;
    };
    let address = grind_sheet::a1::format(None, at);
    let ask = tr!(
        "Where {address} goes: a web or mail address, or #Sheet1.A1 for a cell:",
        address = address
    );
    let Some(to) = dialog::edit_line(hwnd, tr!("Link Cell"), &ask, &was) else {
        return;
    };
    with_sheet(hwnd, |state| {
        let said = grind_sheet::verbs::link_on(&state.app, sheet, at, &to);
        state.say(Some(
            said.map_or_else(|error| error.to_string(), str::to_owned),
        ));
    });
    refresh(hwnd);
}

/// The first id in a cell's list menu, past every command's: `WM_INITMENUPOPUP` renames and checks
/// commands by id.
const FIRST_ENTRY: u16 = 40_000;

/// Sheet ▸ Choose from List — the entries of the active cell's list in a menu under it, the one it
/// holds checked, or the calendar of a cell that holds a date.
fn open_list_menu(hwnd: HWND) {
    use grind_sheet::{calendar, validation};
    let drops = with_sheet(hwnd, |state| {
        calendar::drops(&state.app, state.current, state.selection)
    });
    if drops == Some(calendar::Drop::Calendar) {
        pick_date(hwnd);
        return;
    }
    let Some((sheet, offered)) = with_sheet(hwnd, |state| {
        let offered = validation::offered_at(&state.app, state.current, state.selection);
        if offered.is_none() {
            state.say(Some(tr!("No list for this cell").to_owned()));
        }
        let offered = offered.map(|at| {
            let cell = state.geom.cell_rect(at.row, at.col);
            let below = POINT {
                x: cell.x.round() as i32,
                y: (cell.y + cell.h).round() as i32,
            };
            let choices = validation::choices(&state.app, state.current, at);
            let now = state.app.input_text(state.current, at).unwrap_or_default();
            (at, below, choices, now)
        });
        (state.current, offered)
    }) else {
        return;
    };
    let Some((at, mut below, choices, now)) = offered else {
        refresh(hwnd);
        return;
    };
    // SAFETY: the popup is built and destroyed within this call with nothing borrowed across its
    // message loop, and every label outlives the `AppendMenuW` that reads it.
    let picked = unsafe {
        let _ = ClientToScreen(hwnd, &raw mut below);
        let Ok(popup) = CreatePopupMenu() else {
            return;
        };
        for (id, choice) in (FIRST_ENTRY..=u16::MAX).zip(&choices) {
            // An ampersand would underline a letter and a tab start the column of keys.
            let label = gdi::wide(&choice.shown.replace('&', "&&").replace('\t', " "));
            let checked = if choice.input == now {
                MF_CHECKED
            } else {
                MF_STRING
            };
            let _ = AppendMenuW(popup, checked, usize::from(id), PCWSTR(label.as_ptr()));
        }
        let flags = (TPM_RETURNCMD | TPM_LEFTBUTTON).0;
        let result = TrackPopupMenuEx(popup, flags, below.x, below.y, hwnd, None);
        let _ = DestroyMenu(popup);
        result
    };
    let index = usize::try_from(picked.0)
        .ok()
        .and_then(|id| id.checked_sub(usize::from(FIRST_ENTRY)));
    let Some(choice) = index.and_then(|index| choices.get(index)) else {
        return;
    };
    with_sheet(hwnd, |state| {
        let entered = (state.app).enter(sheet, at, &choice.input, RecalcMode::Document);
        state.say(entered.err().map(|error| error.to_string()));
    });
    refresh(hwnd);
}

/// Sheet ▸ Accepted Entries… — what may be typed into the selected cells.
fn accept_entries(hwnd: HWND) {
    use grind_sheet::validation;
    let Some((sheet, selection, was)) = with_sheet(hwnd, |state| {
        let (sheet, selection) = (state.current, state.selection);
        let was = validation::accepted_line(&state.app, sheet, selection);
        (sheet, selection, was)
    }) else {
        return;
    };
    let Some(line) = dialog::edit_line(
        hwnd,
        tr!("Accepted Entries"),
        said(validation::LINE_HELP),
        &was,
    ) else {
        return;
    };
    with_sheet(hwnd, |state| {
        let said = validation::accept(&state.app, sheet, selection, &line);
        state.say(Some(
            said.map_or_else(|error| error.to_string(), str::to_owned),
        ));
    });
    refresh(hwnd);
}

/// Format ▸ Data Bars… — the selected cells' data bars, chosen beside them.
fn data_bars(hwnd: HWND) {
    let choice = with_sheet(hwnd, |state| {
        let app = state.app.clone();
        BarChoice::at(&app, state.current, state.selection).map(|choice| (app, choice))
    });
    if let Some(Ok((app, choice))) = choice {
        dialog::data_bars(hwnd, app, choice);
        refresh(hwnd);
    }
}

/// Follow the active cell's link (`place::follow`): to its cells, or with the program Windows opens
/// web and mail addresses with. Whether it has one.
fn follow_link(hwnd: HWND) -> bool {
    use grind_sheet::place::Goes;
    let goes = with_sheet(hwnd, |state| {
        grind_sheet::place::follow(&state.app, state.current, state.selection.active)
    });
    match goes.flatten() {
        None => return false,
        Some(Err(why)) => {
            with_sheet(hwnd, |state| state.say(Some(why)));
        }
        Some(Ok(Goes::Here(sheet, selection))) => {
            with_sheet(hwnd, |state| {
                state.current = sheet;
                state.selection = selection;
                state.reveal();
            });
        }
        Some(Ok(Goes::Out(address))) => {
            let (open, address) = (gdi::wide("open"), gdi::wide(&address));
            // SAFETY: both strings end in a nul and outlive the call, and no borrow is held while
            // the shell dispatches messages. The address is a web or mail one
            // (`grind_core::is_web_or_mail`), so this starts no program a file names.
            let done = unsafe {
                windows::Win32::UI::Shell::ShellExecuteW(
                    Some(hwnd),
                    PCWSTR(open.as_ptr()),
                    PCWSTR(address.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
                )
            };
            // Documented to answer 32 or less for a failure.
            if done.0 as usize <= 32 {
                with_sheet(hwnd, |state| {
                    state.say(Some(tr!("Windows could not open the link").to_owned()));
                });
            }
        }
    }
    refresh(hwnd);
    true
}

/// Sheet ▸ Comment on This Cell… — the text of the comment on the active cell, or of a new one;
/// emptied, the comment goes (`grind_sheet::verbs::comment_on`).
fn comment_on_cell(hwnd: HWND) {
    let Some((sheet, at, was)) = with_sheet(hwnd, |state| {
        let (sheet, at) = (state.current, state.selection.active);
        let was = grind_sheet::verbs::comment_at(&state.app, sheet, at);
        (sheet, at, was.map_or_default(|comment| comment.text))
    }) else {
        return;
    };
    let address = grind_sheet::a1::format(None, at);
    let ask = tr!(
        "What to say about {address}; empty takes the comment away:",
        address = address
    );
    let Some(text) = dialog::edit_line(hwnd, tr!("Comment on Cell"), &ask, &was) else {
        return;
    };
    with_sheet(hwnd, |state| {
        let said = grind_sheet::verbs::comment_on(&state.app, sheet, at, &text);
        state.say(Some(
            said.map_or_else(|error| error.to_string(), str::to_owned),
        ));
    });
    refresh(hwnd);
}

/// Sheet ▸ Names ▸ Define for the Selection… — a name for the selection, sheet-qualified so it
/// means the same place from every sheet (`grind_sheet::verbs::name_target`). Redefining one is
/// `grind sheet name`'s.
fn define_name(hwnd: HWND) {
    let Some(target) = with_sheet(hwnd, |state| {
        let sheet = state.app.sheet_name(state.current).unwrap_or_default();
        grind_sheet::verbs::name_target(&sheet, state.selection)
    }) else {
        return;
    };
    let Some(name) = dialog::prompt(
        hwnd,
        tr!("Define Name"),
        &tr!(
            "A name for {target}, to use in formulas instead of its address:",
            target = target
        ),
        "",
    ) else {
        return;
    };
    let name = name.trim().to_owned();
    if name.is_empty() {
        return;
    }
    with_sheet(hwnd, |state| {
        let result = grind_sheet::a1::definition(&state.app, &target)
            .and_then(|expression| state.app.set_name(&name, &expression));
        state.say(Some(match result {
            Ok(()) => notice::name_defined(&name, &target),
            Err(error) => error.to_string(),
        }));
    });
    refresh(hwnd);
}

/// The name asked for in a prompt, trimmed, or `None` when cancelled or empty.
fn ask_name(hwnd: HWND, title: &str, prompt: &str, default: &str) -> Option<String> {
    let name = dialog::prompt(hwnd, title, prompt, default)?;
    let name = name.trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// Sheet ▸ Names ▸ Rename… — the name and its new spelling; every formula and every other name that
/// uses it follows (`App::rename_name`, one undo step).
fn rename_name(hwnd: HWND) {
    let Some(from) = ask_name(hwnd, tr!("Rename Name"), tr!("Rename which name:"), "") else {
        return;
    };
    let Some(to) = ask_name(
        hwnd,
        tr!("Rename Name"),
        &tr!("Rename “{name}” to:", name = from),
        &from,
    ) else {
        return;
    };
    with_sheet(hwnd, |state| {
        state.say(Some(match state.app.rename_name(&from, &to) {
            Ok(uses) => {
                tr_n!(
                    "“{from}” is “{to}” now — {count} use rewritten. Ctrl+Z takes it back.",
                    "“{from}” is “{to}” now — {count} uses rewritten. Ctrl+Z takes it back.",
                    uses,
                    from = from,
                    to = to
                )
            }
            Err(error) => error.to_string(),
        }));
    });
    refresh(hwnd);
}

/// Sheet ▸ Names ▸ Inline into Formulas… — the name's definition written into every use, and the
/// name dropped (`App::inline_name`, one undo step).
fn inline_name(hwnd: HWND) {
    let Some(name) = ask_name(hwnd, tr!("Inline Name"), tr!("Inline which name:"), "") else {
        return;
    };
    with_sheet(hwnd, |state| {
        state.say(Some(match state.app.inline_name(&name) {
            Ok(uses) => tr_n!(
                "“{name}” inlined — {count} use rewritten, the name is gone. Ctrl+Z takes it back.",
                "“{name}” inlined — {count} uses rewritten, the name is gone. Ctrl+Z takes it back.",
                uses,
                name = name
            ),
            Err(error) => error.to_string(),
        }));
    });
    refresh(hwnd);
}

/// Sheet ▸ Names ▸ Delete… — the definition only; a formula that used it will say `#NAME?`.
fn delete_name(hwnd: HWND) {
    let Some(name) = ask_name(hwnd, tr!("Delete Name"), tr!("Delete which name:"), "") else {
        return;
    };
    with_sheet(hwnd, |state| {
        state.say(Some(if state.app.clear_name(&name) {
            tr!("“{name}” deleted. Ctrl+Z takes it back.", name = name)
        } else {
            tr!("There is no name “{name}”.", name = name)
        }));
    });
    refresh(hwnd);
}

/// Data ▸ Evaluate… — a formula typed in display syntax, worked out at the active cell and said in
/// the notice bar. `App::preview`: nothing stored, no undo step.
fn evaluate(hwnd: HWND) {
    let Some(typed) = dialog::prompt(
        hwnd,
        tr!("Evaluate"),
        tr!("A formula, worked out at the active cell without storing it:"),
        "=",
    ) else {
        return;
    };
    with_sheet(hwnd, |state| {
        let at = state.selection.active;
        state.say(Some(
            match grind_sheet::verbs::evaluated(&state.app, state.current, at, &typed) {
                Ok(value) => notice::evaluated(typed.trim(), &value),
                Err(why) => tr!("That cannot be worked out: {why}", why = why),
            },
        ));
    });
    refresh(hwnd);
}

// --- the source, the check, and the overlays ---

/// The document as its projection, opened on the line the selection or caret projects to
/// (`Projection::line_of`) — read-only, a modal list (`code.rs`) rather than a drawn pane.
fn show_source(hwnd: HWND) {
    let Some(projection) = (with_pane(hwnd, project)).flatten() else {
        return;
    };
    let rows = code::rows(&projection);
    if rows.is_empty() {
        dialog::error(hwnd, tr!("This document has no source to show."));
        return;
    }
    let initial = current_address(hwnd)
        .and_then(|address| projection.line_of(&address))
        .unwrap_or(0);
    let Some(line) = dialog::choose(hwnd, tr!("Show Source"), &rows, initial) else {
        return;
    };
    if let Some(target) = projection.address_on_line(line) {
        go_to_address(hwnd, target);
    }
}

/// Check Document — every finding `App::lint` reports, worst first, each row a jump.
fn check_document(hwnd: HWND) {
    let Some(report) = (with_pane(hwnd, lint)).flatten() else {
        return;
    };
    if report.is_empty() {
        dialog::error(hwnd, tr!("No problems found."));
        return;
    }
    let rows = problems::rows(&report);
    let Some(choice) = dialog::choose(hwnd, tr!("Check Document"), &rows, 0) else {
        return;
    };
    let Some(diagnostic) = report.diagnostics.get(choice) else {
        return;
    };
    // Empty for a finding about the document as a whole, which is nowhere to jump to.
    if !diagnostic.at.is_empty() {
        go_to_address(hwnd, &diagnostic.at.clone());
    }
}

/// `doc/view-modes.md`'s two overlays, flipped. Menu-only — neither has a key of its own, the
/// same as the four sheet verbs beside them — and the menu is rebuilt straight after so its
/// checkmark answers with the state it just changed to rather than the one before.
fn toggle_overlay(hwnd: HWND, flag: fn(&mut grind_sheet::view::Overlays) -> &mut bool) {
    with_sheet(hwnd, |state| {
        let on = flag(&mut state.overlays);
        *on = !*on;
    });
    build_menu(hwnd);
    refresh(hwnd);
}

/// View ▸ Zoom In / Out / 100% — a factor on every cell (25%–400%), a reading that is never stored:
/// nothing measured is saved zoomed. Ctrl+wheel does the same.
fn zoom_by(hwnd: HWND, factor: f64) {
    let now = with_sheet(hwnd, |state| state.geom.zoom).unwrap_or(1.0);
    zoom_to(hwnd, now * factor);
}

fn zoom_to(hwnd: HWND, zoom: f64) {
    let zoom = grind_sheet::look::within_zoom(zoom);
    with_sheet(hwnd, |state| {
        state.geom.zoom = zoom;
        state.say(Some(tr!(
            "Zoom {percent}%.",
            percent = (zoom * 100.0).round()
        )));
    });
    refresh(hwnd);
}

/// View ▸ Show Formulas — each formula cell draws its formula instead of its result. A reading:
/// nothing is written, and the menu is rebuilt for the checkmark's sake like the overlays'.
fn toggle_formulas(hwnd: HWND) {
    with_sheet(hwnd, |state| state.formulas = !state.formulas);
    build_menu(hwnd);
    refresh(hwnd);
}

/// Whether the formula bar shows a formula's friendly reading. The menu is rebuilt straight after,
/// or its check mark would answer with the state before the click.
fn toggle_friendly(hwnd: HWND) {
    with_sheet(hwnd, |state| state.friendly = !state.friendly);
    build_menu(hwnd);
    refresh(hwnd);
}

/// The function list: every function grind implements, and picking one writes the call.
/// `dialog::choose`'s listbox, rows from `assist::function_lines` (`grind sheet functions
/// --long`'s columns), so window and CLI agree.
fn function_list(hwnd: HWND) {
    let rows = assist::function_lines();
    let editing = with_sheet(hwnd, |state| state.mode.is_editing()).unwrap_or(false);
    let Some(at) = dialog::choose(hwnd, tr!("Functions"), &rows, 0) else {
        return;
    };
    let Some(insert) = assist::function_insert(at, editing) else {
        return;
    };
    if editing {
        let Some((edit, _)) = editor_text(hwnd) else {
            return;
        };
        insert_in_editor(hwnd, edit, &insert);
    } else {
        begin_edit_with(hwnd, insert, state::Mode::Enter, false);
    }
}

/// Put `text` in the cell being edited in place of what is selected there, or at the caret.
fn insert_in_editor(hwnd: HWND, edit: HWND, text: &str) {
    let wide = gdi::wide(text);
    // SAFETY: nothing is borrowed; the buffer is a NUL-terminated local that outlives the call,
    // and both calls dispatch synchronously to this window's own control.
    unsafe {
        let _ = SetFocus(Some(edit));
        SendMessageW(
            edit,
            EM_REPLACESEL,
            Some(WPARAM(1)),
            Some(LPARAM(wide.as_ptr() as isize)),
        );
    }
    editor_changed(hwnd);
}

/// Sheet ▸ Insert Today's Date — in the active cell, or at the caret of the one being edited.
fn insert_today(hwnd: HWND) {
    use grind_sheet::calendar;
    let editing = with_sheet(hwnd, |state| state.mode.is_editing()).unwrap_or(false);
    if editing {
        let Some((edit, text)) = editor_text(hwnd) else {
            return;
        };
        let before = &text[..editor_caret(edit, &text)];
        insert_in_editor(hwnd, edit, &calendar::today_after(before));
        return;
    }
    enter_day(hwnd, calendar::Day::today());
}

/// Sheet ▸ Pick a Date… — a calendar on the active cell's date, or on today.
fn pick_date(hwnd: HWND) {
    let day = with_sheet(hwnd, |state| {
        grind_sheet::calendar::opens_on(&state.app, state.current, state.selection.active)
    });
    if let Some(day) = day.and_then(|day| dialog::pick_date(hwnd, day)) {
        enter_day(hwnd, day);
    }
}

/// `day` typed into the active cell.
fn enter_day(hwnd: HWND, day: grind_sheet::calendar::Day) {
    with_sheet(hwnd, |state| {
        let (sheet, at) = (state.current, state.selection.active);
        let entered = (state.app).enter(sheet, at, &day.iso(), RecalcMode::Document);
        state.say(entered.err().map(|error| error.to_string()));
    });
    refresh(hwnd);
}

/// The active cell's formula explained — `formula::friendly::explain`, a line a row, read-only:
/// never parsed back, nothing written (R1).
fn explain_formula(hwnd: HWND) {
    let Some((address, text)) = with_sheet(hwnd, |state| {
        (
            grind_sheet::a1::format(None, state.selection.active),
            status::formula_bar_text(&state.app, state.current, state.selection),
        )
    }) else {
        return;
    };
    let Ok(explained) = grind_sheet::formula::friendly::explain(&text) else {
        // Not a formula, or one that will not parse: a sentence in the notice bar, where this
        // window talks about the cell it is on, rather than a modal saying no.
        with_sheet(hwnd, |state| {
            state.say(Some(notice::nothing_to_explain(&address)));
        });
        refresh(hwnd);
        return;
    };
    let rows: Vec<String> = explained.lines().map(str::to_owned).collect();
    dialog::show_list(hwnd, &tr!("{cell} explained", cell = address), &rows);
}

/// `Pane::project`, spelled so [`with_pane`] can be handed it directly rather than a closure that
/// only repeats the match `Pane::sheet_mut`/`text_mut` already exist to avoid writing twice.
fn project(pane: &mut Pane) -> Option<grind_core::projection::Projection> {
    match pane {
        Pane::Sheet(sheet) => Some(sheet.app.project()),
        Pane::Text(text) => Some(text.app.project()),
        // No document, so nothing to project one into. Not reachable from the welcome screen's own
        // menu bar (`menu::on_welcome`); answered rather than panicked on for a stale accelerator.
        Pane::Welcome(_) => None,
    }
}

/// `Pane::lint`, over the default options — every rule, hints off, the same defaults `grind lint`
/// runs with no flags.
fn lint(pane: &mut Pane) -> Option<grind_core::lint::Report> {
    let options = grind_core::lint::Options::default();
    match pane {
        Pane::Sheet(sheet) => Some(sheet.app.lint(&options)),
        // Spelling is in it, as `misspelt`, whenever a dictionary is attached.
        Pane::Text(text) => Some(text.app.lint(&options)),
        Pane::Welcome(_) => None,
    }
}

/// The address the pane's own selection or caret projects to — what `show_source` marks the
/// source on when it opens.
fn current_address(hwnd: HWND) -> Option<String> {
    if is_text(hwnd) {
        return with_text(hwnd, |text| {
            grind_text::loc::format(text.editor.caret.block)
        });
    }
    with_sheet(hwnd, |state| {
        let name = state.app.sheet_name(state.current).ok();
        grind_sheet::a1::format(name.as_deref(), state.selection.active)
    })
}

/// Jump either pane to an address Show Source or Check Document produced — [`text_go_to`]'s two
/// calls for a document, `a1::parse`/`a1::resolve` for the grid, **allowed to land on another
/// sheet**, unlike the name box, since a diagnostic may be about any sheet.
fn go_to_address(hwnd: HWND, address: &str) {
    if is_text(hwnd) {
        let outcome = with_text(hwnd, |text| {
            text.app.caret_of(address).map(|caret| {
                text.place(caret, false);
                text.caret_on = true;
            })
        });
        match outcome {
            Some(Err(message)) => dialog::error(hwnd, &message),
            Some(Ok(())) => refresh(hwnd),
            None => {}
        }
        return;
    }
    let outcome = with_sheet(hwnd, |state| {
        grind_sheet::a1::parse(address)
            .map_err(|e| e.to_string())
            .and_then(|reference| {
                grind_sheet::a1::resolve(&state.app, &reference).map_err(|e| e.to_string())
            })
            .map(|(found, start, end)| {
                state.current = found;
                state.selection = Selection {
                    anchor: end,
                    active: start,
                };
            })
    });
    match outcome {
        Some(Err(message)) => dialog::error(hwnd, &message),
        Some(Ok(())) => refresh(hwnd),
        None => {}
    }
}

/// The key list — `menu::shortcuts()` in `dialog::choose`'s read-only listbox; the row picked is
/// thrown away, the list being there to read.
fn show_shortcuts(hwnd: HWND) {
    let rows = menu::shortcuts();
    dialog::show_list(hwnd, tr!("Keyboard Shortcuts"), &rows);
}

/// An autofilter over the selection, or clear the sheet's — Data ▸ Autofilter. Over a sheet with
/// one this clears it; otherwise the selection becomes the range, its first row the heading.
/// Drawing the buttons and folding the hidden rows is `sheet/draw.rs`'s and `relayout`'s.
fn toggle_filter(hwnd: HWND) {
    with_sheet(hwnd, |state| {
        let done = grind_sheet::verbs::toggle_filter(&state.app, state.current, state.selection);
        if let Err(why) = done {
            state.say(Some(why));
        }
    });
    refresh(hwnd);
}

/// Open the list of one field, whose button `button_down` caught. Two `with_sheet` calls, since
/// `dialog::filter_values` runs a nested loop (decision 7).
fn open_filter_menu(hwnd: HWND, col: u32) {
    let Some((title, picker)) = (with_sheet(hwnd, |state| {
        let filter = state.app.filter(state.current).ok()??;
        let field = col - filter.start.col;
        let row = filter.start.row;
        let heading = state
            .app
            .get_viewport(state.current, row..row + 1, col..col + 1);
        let title = (heading.ok()?.text(row, col).map(str::to_owned))
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| tr!("Column {column}", column = field + 1));
        let picker = state.app.filter_list(state.current, field).ok()??;
        Some((title, picker))
    }))
    .flatten() else {
        return;
    };
    let Some(next) = dialog::filter_values(hwnd, &title, picker) else {
        return;
    };
    with_sheet(hwnd, |state| {
        if let Err(error) = state.app.set_filter(state.current, Some(next)) {
            state.say(Some(error.to_string()));
        }
    });
    refresh(hwnd);
}

/// Format the selection as a table — Format ▸ Format as Table. No dialog: the selection is the
/// range, its first row the heading, the name `Table1`, `Table2`, …. No un-format — ODF keeps no
/// table object — so its effects go by Undo (one step) or by hand, as after LibreOffice's
/// AutoFormat (`sheet/src/table_format.rs`).
fn format_table(hwnd: HWND, totals: Option<grind_sheet::TotalsFunction>) {
    with_sheet(hwnd, |state| {
        let (start, mut end) = state.selection.rect();
        // A single cell is a click, not a range — the same rule `sheet.filter` uses.
        if start == end
            && let Ok((rows, cols)) = state.app.used_extent(state.current)
        {
            end = Pos::new(rows.saturating_sub(1), cols.saturating_sub(1));
        }
        if end.row <= start.row {
            return state.say(Some(
                tr!("Select the rows to format, including their headings").to_owned(),
            ));
        }
        let options = TableOptions {
            header: true,
            totals,
            name: None,
        };
        if let Err(error) = state.app.format_table(state.current, start, end, options) {
            state.say(Some(error.to_string()));
        }
    });
    refresh(hwnd);
}

/// Format ▸ Number ▸ More Currencies… — the whole list, on the active cell's own.
fn choose_currency(hwnd: HWND) {
    let rows: Vec<String> = grind_sheet::numfmt::CURRENCIES
        .iter()
        .map(|(symbol, name)| format!("{}\t{symbol}", said(name)))
        .collect();
    let now = with_sheet(hwnd, |state| {
        let format = state
            .app
            .format_at(state.current, state.selection.active)
            .ok()
            .flatten();
        currency::chosen(format.as_ref())
    });
    let picked = dialog::choose(hwnd, tr!("Currency"), &rows, now.flatten().unwrap_or(0));
    if let Some(index) = picked {
        set_currency(hwnd, index);
    }
}

/// Format the selection as `numfmt::CURRENCIES[index]` — the Format menu's three items and the
/// cells' context menu. `sheet/currency.rs` decides: a currency cell keeps its decimals, grouping
/// and locale and changes its symbol; anything else gets the defaults. One `App::set_format`, one
/// undo step.
fn set_currency(hwnd: HWND, index: usize) {
    let Some((symbol, _)) = grind_sheet::numfmt::CURRENCIES.get(index) else {
        return;
    };
    with_sheet(hwnd, |state| {
        let used = state.app.used_extent(state.current).unwrap_or((0, 0));
        let (start, end) = grind_sheet::nav::target(state.selection, used);
        let current = state
            .app
            .format_at(state.current, state.selection.active)
            .ok()
            .flatten();
        let format = currency::format_for(current.as_ref(), symbol, locale());
        if let Err(error) = state
            .app
            .format_shown(state.current, start, end, Some(format))
        {
            state.say(Some(error.to_string()));
        }
    });
    refresh(hwnd);
}

/// What one format-strip control does once pressed and released over itself — and the same verb
/// from the Format menu or a key. Every write is one `App::set_style` or `App::set_format` over
/// the selection cut to the sheet in use (`grind_sheet::nav::target`), one Ctrl+Z; *Clear* makes
/// two calls, the core having one "plain again" per kind of property.
fn format_control(hwnd: HWND, control: format::Control) {
    use format::Control;
    match control {
        Control::Color => format_pick_color(hwnd, false),
        Control::Background => format_pick_color(hwnd, true),
        Control::Number => format_pick_number(hwnd),
        Control::Outdent => format_write(hwnd, |state, start, end| {
            let style = grind_sheet::format::indented(&active_style(state), -1);
            state.app.style_shown(state.current, start, end, style)
        }),
        Control::Indent => format_write(hwnd, |state, start, end| {
            let style = grind_sheet::format::indented(&active_style(state), 1);
            state.app.style_shown(state.current, start, end, style)
        }),
        Control::FewerDecimals => format_step_decimals(hwnd, -1),
        Control::MoreDecimals => format_step_decimals(hwnd, 1),
        Control::Clear => format_write(hwnd, |state, start, end| {
            state.app.style_shown(state.current, start, end, None)?;
            state.app.format_shown(state.current, start, end, None)
        }),
        toggle => format_write(hwnd, |state, start, end| {
            let style = active_style(state);
            match format::toggled(&style, toggle) {
                Some(written) => state.app.style_shown(state.current, start, end, written),
                None => Ok(0),
            }
        }),
    }
}

/// Run one formatting write over the selection's target rectangle, and say so in the notice bar
/// when the core refuses it — a million-cell request the target did not cut, say — rather than
/// doing nothing where somebody can see nothing happened.
fn format_write(
    hwnd: HWND,
    write: impl FnOnce(&mut Sheet, Pos, Pos) -> grind_sheet::Result<usize>,
) {
    with_sheet(hwnd, |state| {
        let used = state.app.used_extent(state.current).unwrap_or((0, 0));
        let (start, end) = grind_sheet::nav::target(state.selection, used);
        match write(state, start, end) {
            Ok(_) => state.say(None),
            Err(error) => state.say(Some(error.to_string())),
        }
    });
    refresh(hwnd);
}

/// The active cell's own style, or the plain one — what every toggle reads before it writes.
fn active_style(state: &Sheet) -> grind_sheet::style::CellStyle {
    state
        .app
        .style_at(state.current, state.selection.active)
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// *Text Colour* and *Cell Background* — `dialog::choose` over *Automatic* and
/// `grind_core::style::PALETTE`, the text pane's own picker and the same palette every shell and
/// `grind sheet style --color` offer, opening on the active cell's own colour.
fn format_pick_color(hwnd: HWND, background: bool) {
    let Some(style) = with_sheet(hwnd, |state| active_style(state)) else {
        return;
    };
    let current = if background {
        style.background.as_deref()
    } else {
        style.color.as_deref()
    };
    let items = crate::strip::colour_choices();
    let initial = crate::strip::colour_row(current);
    let title = if background {
        format::Control::Background.name()
    } else {
        format::Control::Color.name()
    };
    let Some(choice) = dialog::choose(hwnd, title, &items, initial) else {
        return;
    };
    let value = (choice != 0).then(|| grind_core::style::PALETTE[choice - 1].1.to_owned());
    format_write(hwnd, |state, start, end| {
        let written = format::coloured(&active_style(state), background, value);
        state.app.style_shown(state.current, start, end, written)
    });
}

/// *Number Format* — `dialog::choose` over `format::KINDS`, opening on the row the active cell
/// already is, and one click is the whole request (`format::format_for_kind`).
/// *Text Rotation…* — one of `format::ROTATIONS`, the active cell's checked first.
fn format_pick_rotation(hwnd: HWND) {
    use grind_sheet::format::{ROTATIONS, rotated, rotation_chosen};
    let Some(initial) = with_sheet(hwnd, |state| rotation_chosen(&active_style(state))) else {
        return;
    };
    let items: Vec<String> = ROTATIONS
        .iter()
        .map(|(_, name)| said(name).to_owned())
        .collect();
    let Some(choice) = dialog::choose(hwnd, tr!("Text Rotation"), &items, initial.unwrap_or(0))
    else {
        return;
    };
    format_write(hwnd, |state, start, end| {
        let style = rotated(&active_style(state), ROTATIONS[choice].0);
        state.app.style_shown(state.current, start, end, style)
    });
}

fn format_pick_number(hwnd: HWND) {
    let Some((current, items)) = with_sheet(hwnd, |state| {
        let at = state.selection.active;
        let current = state.app.format_at(state.current, at).ok().flatten();
        let locale = locale();
        // The live sample: what the cell would show under each row, `App::shown_as` and
        // nothing written — the line the GNOME popover and the Mac's menu items carry.
        let items: Vec<String> = format::KINDS
            .iter()
            .enumerate()
            .map(|(index, (label, _))| {
                let format = format::format_for_kind(current.as_ref(), index, locale.clone());
                let sample = state.app.shown_as(state.current, at, format.as_ref()).ok();
                format::row_label(said(label), sample.as_deref())
            })
            .collect();
        (current, items)
    }) else {
        return;
    };
    let initial = format::kind_of(current.as_ref()).unwrap_or(0);
    let Some(choice) = dialog::choose(hwnd, format::Control::Number.name(), &items, initial) else {
        return;
    };
    format_write(hwnd, |state, start, end| {
        let current = state
            .app
            .format_at(state.current, state.selection.active)
            .ok()
            .flatten();
        let written = format::format_for_kind(current.as_ref(), choice, locale());
        state.app.format_shown(state.current, start, end, written)
    });
}

/// One decimal more or fewer — `format::stepped`, starting a plain cell from the decimals it
/// *shows*, read off the viewport the way a renderer reads it.
/// Format ▸ Number ▸ Use 1000 Separator — [`format_step_decimals`]'s shape, over `format::grouped`.
fn format_group_thousands(hwnd: HWND) {
    format_write(hwnd, |state, start, end| {
        let active = state.selection.active;
        let current = state.app.format_at(state.current, active).ok().flatten();
        let shown = state
            .app
            .get_viewport(
                state.current,
                active.row..active.row + 1,
                active.col..active.col + 1,
            )
            .ok()
            .and_then(|view| {
                view.text(active.row, active.col)
                    .map(|text| format::decimals_shown(text, state.app.locale().as_ref()))
            })
            .unwrap_or(0);
        match grind_sheet::format::grouped(current.as_ref(), shown, locale()) {
            Some(written) => state
                .app
                .format_shown(state.current, start, end, Some(written)),
            None => Ok(0),
        }
    });
}

fn format_step_decimals(hwnd: HWND, step: i8) {
    format_write(hwnd, |state, start, end| {
        let active = state.selection.active;
        let current = state.app.format_at(state.current, active).ok().flatten();
        let shown = state
            .app
            .get_viewport(
                state.current,
                active.row..active.row + 1,
                active.col..active.col + 1,
            )
            .ok()
            .and_then(|view| {
                view.text(active.row, active.col)
                    .map(|text| format::decimals_shown(text, state.app.locale().as_ref()))
            })
            .unwrap_or(0);
        match format::stepped(current.as_ref(), step, shown, locale()) {
            Some(written) => state
                .app
                .format_shown(state.current, start, end, Some(written)),
            None => Ok(0),
        }
    });
}

/// Check the *Change to …* item naming the kind the chart those items act on already is — the
/// selected chart, else the last — in whichever menu is opening, `check_format`'s arrangement.
fn check_chart_kind(hwnd: HWND, popup: HMENU) {
    let Some(kind) = with_sheet(hwnd, |state| {
        let index = state.chart_target()?;
        state
            .app
            .charts(state.current)
            .ok()?
            .get(index)
            .map(|chart| chart.kind)
    }) else {
        return;
    };
    for (command, each) in Command::CHART_KINDS
        .into_iter()
        .zip(grind_sheet::ChartKind::ALL)
    {
        let flag = if kind == Some(each) {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };
        // SAFETY: `popup` is the menu Windows is about to show, alive for this message.
        unsafe {
            let _ = CheckMenuItem(popup, u32::from(command.id()), (MF_BYCOMMAND | flag).0);
        }
    }
}

/// Check the format items describing the active cell — its currency and the strip's pressed
/// toggles — and uncheck the rest, in whichever menu is opening. `MF_BYCOMMAND` on a popup holding
/// none of them finds nothing, so this needs no idea which menu it is.
/// Edit ▸ Undo and Redo say what they would do — *Undo Typing in B4* — as the menu opens.
fn name_history(hwnd: HWND, popup: HMENU) {
    let names =
        with_sheet(hwnd, |state| (state.app.undo_name(), state.app.redo_name())).or_else(|| {
            with_text(hwnd, |text| {
                (
                    text.app.undo_name().map(str::to_owned),
                    text.app.redo_name().map(str::to_owned),
                )
            })
        });
    let Some((undo, redo)) = names else { return };
    let mut taken = Vec::new();
    for (command, label, name) in [
        (Command::Undo, "&Undo\tCtrl+Z", undo),
        (Command::Redo, "&Redo\tCtrl+Y", redo),
    ] {
        let label = menu::spoken(label, &mut taken);
        let label = match (name, label.split_once('\t')) {
            (Some(name), Some((verb, key))) => {
                let step = name.replace('&', "&&");
                format!("{}\t{key}", tr!("{verb} {step}", verb = verb, step = step))
            }
            _ => label,
        };
        let wide: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
        let id = u32::from(command.id());
        // SAFETY: `popup` is the menu Windows is about to show, alive for this message; an id it
        // does not hold is ignored, and the label is a NUL-terminated local Windows copies.
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{MF_STRING, ModifyMenuW};
            let _ = ModifyMenuW(
                popup,
                id,
                MF_BYCOMMAND | MF_STRING,
                id as usize,
                PCWSTR(wide.as_ptr()),
            );
        }
    }
}

fn check_format(hwnd: HWND, popup: HMENU) {
    use windows::Win32::UI::WindowsAndMessaging::{EnableMenuItem, MF_ENABLED};
    let reported = import_report(hwnd).is_some();
    // SAFETY: `popup` is the menu Windows is about to show, alive for this message; an id it does
    // not hold is ignored.
    unsafe {
        let flag = if reported { MF_ENABLED } else { MF_GRAYED };
        let _ = EnableMenuItem(
            popup,
            u32::from(Command::ImportReport.id()),
            MF_BYCOMMAND | flag,
        );
    }
    // A Markdown document has no underline, font, size, colour or highlight to give.
    let markdown = with_text(hwnd, |text| text.app.is_markdown()).unwrap_or(false);
    for command in [
        Command::Underline,
        Command::PickFamily,
        Command::PickSize,
        Command::PickColor,
        Command::PickHighlight,
    ] {
        let flag = if markdown { MF_GRAYED } else { MF_ENABLED };
        // SAFETY: as above; an id the menu does not hold is ignored.
        unsafe {
            let _ = EnableMenuItem(popup, u32::from(command.id()), MF_BYCOMMAND | flag);
        }
    }
    // `None` off the grid, where no currency item is ever shown.
    let Some((chosen, grouped)) = with_sheet(hwnd, |state| {
        let current = state
            .app
            .format_at(state.current, state.selection.active)
            .ok()
            .flatten();
        (
            currency::chosen(current.as_ref()),
            grind_sheet::format::is_grouped(current.as_ref()),
        )
    }) else {
        return;
    };
    let check = |command: Command, on: bool| {
        let flag = if on { MF_CHECKED } else { MF_UNCHECKED };
        // SAFETY: `popup` is the menu Windows is about to show, alive for this message.
        unsafe {
            let _ = CheckMenuItem(popup, u32::from(command.id()), (MF_BYCOMMAND | flag).0);
        }
    };
    for (index, command) in Command::CURRENCIES.iter().enumerate() {
        check(*command, chosen == Some(index));
    }
    check(Command::GroupThousands, grouped);
    // The strip's five toggles, checked as the strip draws them pressed — so the menu and the strip
    // cannot disagree about whether the active cell is bold.
    let Some(style) = with_sheet(hwnd, |state| active_style(state)) else {
        return;
    };
    for (command, control) in [
        (Command::Bold, format::Control::Bold),
        (Command::Italic, format::Control::Italic),
        (Command::Underline, format::Control::Underline),
        (Command::Strike, format::Control::Strike),
        (Command::AlignLeft, format::Control::AlignLeft),
        (Command::AlignCenter, format::Control::AlignCenter),
        (Command::AlignRight, format::Control::AlignRight),
    ] {
        check(command, format::pressed(&style, control));
    }
}

/// *Format as Table with Totals…* — [`format_table`], having asked which aggregate the totals row
/// carries, in `dialog::choose` over `TotalsFunction::label`s, so the aggregates have the names
/// every client gives them. Chosen outside `with_sheet`, as the chooser runs a nested loop
/// (decision 7).
fn format_table_totals(hwnd: HWND) {
    let rows: Vec<String> = grind_sheet::TotalsFunction::ALL
        .iter()
        .map(|f| f.label().to_owned())
        .collect();
    let Some(picked) = dialog::choose(hwnd, tr!("Totals row"), &rows, 0) else {
        return;
    };
    let Some(function) = grind_sheet::TotalsFunction::ALL.get(picked).copied() else {
        return;
    };
    format_table(hwnd, Some(function));
}

// --- conditional formatting (`doc/conditional-format.md` §4) ---

/// Format ▸ Add Conditional Format… — the condition in a prompt, the look in a chooser, then
/// `grind_sheet::rule::add_from_input` over the selection. Both dialogs run nested loops, so the
/// selection is read in one borrow and the rule written in another (decision 7).
fn add_rule(hwnd: HWND) {
    use grind_sheet::rule::{self, Look};
    let Some((sheet, start, end)) = with_sheet(hwnd, |state| {
        let (start, end) = state.selection.rect();
        (state.current, start, end)
    }) else {
        return;
    };
    let range = rule::range_hint(start, end);
    let Some(condition) = dialog::prompt(
        hwnd,
        tr!("Add Conditional Format"),
        &tr!(
            "Draw {range} differently where this formula is true, written for its first cell:",
            range = range
        ),
        &rule::condition_hint(start),
    ) else {
        return;
    };
    let looks: Vec<String> = Look::ALL
        .iter()
        .map(|look| look.label().to_owned())
        .collect();
    let Some(look) = dialog::choose(hwnd, tr!("Draw It With"), &looks, 0)
        .and_then(|picked| Look::ALL.get(picked).copied())
    else {
        return;
    };
    with_sheet(hwnd, |state| {
        state.say(Some(
            match rule::add_from_input(&state.app, sheet, &range, &condition, look) {
                Ok((_, index)) => notice::rule_added(index, look.label()),
                Err(error) => error,
            },
        ));
    });
    refresh(hwnd);
}

/// Format ▸ Remove Conditional Format… — the sheet's rules in a chooser, in the order they are
/// tried, the first touching the selection picked; the one chosen is taken away.
fn remove_rule(hwnd: HWND) {
    let Some((sheet, rows, initial)) = with_sheet(hwnd, |state| {
        let (start, end) = state.selection.rect();
        let rules = state.app.rules(state.current).unwrap_or_default();
        let rows: Vec<String> = rules
            .iter()
            .enumerate()
            .map(|(index, r)| {
                format!(
                    "{}.  {}",
                    index + 1,
                    grind_sheet::rule::summary(r).replace('\t', "    ")
                )
            })
            .collect();
        let initial = rules
            .iter()
            .position(|r| r.touches(start, end))
            .unwrap_or(0);
        (state.current, rows, initial)
    }) else {
        return;
    };
    if rows.is_empty() {
        with_sheet(hwnd, |state| state.say(Some(notice::no_rules())));
        return refresh(hwnd);
    }
    let Some(picked) = dialog::choose(hwnd, tr!("Remove Conditional Format"), &rows, initial)
    else {
        return;
    };
    with_sheet(hwnd, |state| {
        state.say(Some(match state.app.remove_rule(sheet, picked) {
            Ok(_) => notice::rule_removed(picked),
            Err(error) => error.to_string(),
        }));
    });
    refresh(hwnd);
}

// --- CSV, the one non-ODF format (`doc/not-doing.md` §2) ---

/// Edit ▸ Find… — ask for a word, then land on the first cell holding it at or after the cursor,
/// across every sheet. The prompt runs a nested loop, so the word offered is read in one borrow
/// and the search is a second (decision 7).
fn find(hwnd: HWND) {
    let Some(offered) = with_sheet(hwnd, |state| state.needle.clone()) else {
        return;
    };
    let Some(needle) = dialog::prompt(hwnd, tr!("Find"), tr!("Find in every sheet:"), &offered)
    else {
        return;
    };
    if needle.is_empty() {
        return;
    }
    with_sheet(hwnd, |state| state.needle = needle);
    find_step(hwnd, find::Towards::Here);
}

/// F3 / Shift+F3, and Find…'s landing: `App::find` for the remembered word and
/// `grind_sheet::find::step` for the next hit, asked again each time since the document may have
/// changed.
fn find_step(hwnd: HWND, towards: find::Towards) {
    let asked = with_sheet(hwnd, |state| {
        if state.needle.is_empty() {
            return false;
        }
        let hits: Vec<(usize, Pos)> = state
            .app
            .find(&find::Search::new(state.needle.as_str()))
            .map_or_default(|hits| hits.into_iter().map(|hit| (hit.sheet, hit.pos)).collect());
        let here = (state.current, state.selection.active);
        let said = match find::step(&hits, here, towards) {
            Some(index) => {
                let (sheet, pos) = hits[index];
                state.current = sheet;
                state.selection = Selection::at(pos);
                notice::found(index, hits.len(), &state.needle)
            }
            None => notice::not_found(&state.needle),
        };
        state.say(Some(said));
        true
    });
    match asked {
        // Nothing searched for yet: F3 means "find", which is where the word comes from.
        Some(false) => find(hwnd),
        Some(true) => refresh(hwnd),
        None => {}
    }
}

/// F7 — select the next misspelt word after the caret, wrapping as F3 does
/// (`grind_text::find::step`), and open the spelling popup on it.
fn text_next_misspelling(hwnd: HWND) {
    let found = with_text(hwnd, |text| {
        let Some(choice) = text.checked else {
            text.say(Some(notice::spelling_off()));
            return None;
        };
        let all = text.app.misspellings(0..usize::MAX);
        let carets: Vec<Caret> = all.iter().map(grind_text::Misspelling::caret).collect();
        let (_, at) = grind_text::caret::ordered(text.editor.anchor, text.editor.caret);
        let Some(index) = grind_text::find::step(&carets, at, grind_text::find::Towards::Next)
        else {
            text.say(Some(notice::none_misspelt(&choice.describe())));
            return None;
        };
        let wrong = all[index].clone();
        text.place(wrong.caret(), false);
        text.place(
            Caret {
                block: wrong.block,
                offset: wrong.offset + wrong.len,
            },
            true,
        );
        text.caret_on = true;
        text.say(Some(notice::misspelt(index, all.len(), &wrong.word)));
        Some(wrong)
    })
    .flatten();
    text_refresh(hwnd);
    let Some(wrong) = found else {
        return;
    };
    // Under the word, where a right click on it would have opened the same popup.
    let geometry = with_text(hwnd, |text| text.caret_geometry()).flatten();
    let mut at = match geometry {
        Some((x, y, _, height)) => POINT { x, y: y + height },
        None => POINT { x: 0, y: 0 },
    };
    // SAFETY: `hwnd` is this window's and `at` is a live local.
    unsafe {
        let _ = ClientToScreen(hwnd, &raw mut at);
    }
    spelling_popup(hwnd, at, Some(wrong), &[]);
}

/// The languages spelling can be checked in, and Languages… for every other setting of the kind,
/// which opens Preferences there: what the status bar's picker offers.
fn choose_spelling(hwnd: HWND, current: grind_spell::Setting) -> Option<grind_spell::Setting> {
    let settings = grind_spell::Setting::ALL;
    let mut items: Vec<String> = settings
        .iter()
        .map(|s| said(s.label()).to_owned())
        .collect();
    items.push(tr!("Languages…").to_owned());
    let selected = settings.iter().position(|s| *s == current).unwrap_or(0);
    let picked = dialog::choose(hwnd, tr!("Check Spelling In"), &items, selected)?;
    let setting = settings.get(picked).copied();
    if setting.is_none() {
        preferences(hwnd, true);
    }
    setting
}

/// The status bar's spelling language over a text document.
fn text_spelling_language(hwnd: HWND) {
    if let Some(current) = with_text(hwnd, |text| text.spelling)
        && let Some(setting) = choose_spelling(hwnd, current)
    {
        with_text(hwnd, |text| text.set_spelling(setting));
        text_refresh(hwnd);
    }
}

/// What somebody picked from a spelling popup.
enum SpellPick {
    Nothing,
    Correct(String),
    Ignore,
    Add,
    Command(Command),
}

/// A popup with a misspelt word's suggestions, Ignore All and Add to Dictionary on top and
/// `commands` under — both panes' context menus and F7's popup, so a misspelling gets the same
/// rows everywhere. `word` is `None` over a word spelled right, leaving only the commands. A
/// nested loop (decision 7): suggestions are asked for before, the pick acted on after.
fn spelling_menu(
    hwnd: HWND,
    at: POINT,
    word: Option<&str>,
    offers: &[String],
    commands: &[Command],
) -> SpellPick {
    let ignore = menu::SPELLING_FIRST_ID + menu::SPELLING_IDS - 2;
    let add = ignore + 1;
    // SAFETY: the popup is built and destroyed within this call, and `TrackPopupMenuEx` is the
    // one nested message loop in it — nothing is borrowed across it.
    let picked = unsafe {
        let Ok(popup) = CreatePopupMenu() else {
            return SpellPick::Nothing;
        };
        let append = |flags, id: u16, label: &str| {
            let label = gdi::wide(label);
            let _ = AppendMenuW(popup, flags, usize::from(id), PCWSTR(label.as_ptr()));
        };
        let mut taken = Vec::new();
        if word.is_some() {
            for (i, word) in offers.iter().enumerate() {
                append(MF_STRING, menu::SPELLING_FIRST_ID + i as u16, word);
            }
            if offers.is_empty() {
                append(MF_STRING | MF_GRAYED, 0, tr!("No Suggestions"));
            }
            let _ = AppendMenuW(popup, MF_SEPARATOR, 0, PCWSTR::null());
            append(MF_STRING, ignore, &menu::spoken("&Ignore All", &mut taken));
            append(
                MF_STRING,
                add,
                &menu::spoken("&Add to Dictionary", &mut taken),
            );
            if !commands.is_empty() {
                let _ = AppendMenuW(popup, MF_SEPARATOR, 0, PCWSTR::null());
            }
        }
        for (i, command) in commands.iter().enumerate() {
            if command.starts_group(i.checked_sub(1).map(|i| commands[i])) {
                let _ = AppendMenuW(popup, MF_SEPARATOR, 0, PCWSTR::null());
            }
            if let Some(label) = menu::label_for(*command) {
                append(MF_STRING, command.id(), &menu::spoken(label, &mut taken));
            }
        }
        let result = TrackPopupMenuEx(
            popup,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
            at.x,
            at.y,
            hwnd,
            None,
        );
        let _ = DestroyMenu(popup);
        result.0 as u16
    };
    match picked {
        0 => SpellPick::Nothing,
        id if word.is_some() && id == ignore => SpellPick::Ignore,
        id if word.is_some() && id == add => SpellPick::Add,
        id if word.is_some() && (menu::SPELLING_FIRST_ID..ignore).contains(&id) => offers
            .get(usize::from(id - menu::SPELLING_FIRST_ID))
            .map_or(SpellPick::Nothing, |with| SpellPick::Correct(with.clone())),
        id => menu::command_for(id).map_or(SpellPick::Nothing, SpellPick::Command),
    }
}

/// The suggestions a popup offers for `word`, as many as it has rows for.
fn offers_for(suggestions: Vec<String>) -> Vec<String> {
    suggestions
        .into_iter()
        .take(usize::from(menu::SPELLING_IDS - 2))
        .collect()
}

/// Accept `word` into `speller` — for this session, and with `add` in the person's own list
/// too — and the sentence the notice bar says about it.
fn accept_word(speller: Option<&grind_spell::Speller>, word: &str, add: bool) -> Option<String> {
    let speller = speller?;
    speller.accept(word);
    Some(if add {
        match grind_spell::personal::add(word) {
            Ok(path) => notice::accepted(word, Some(&path.display().to_string())),
            Err(error) => error.to_string(),
        }
    } else {
        notice::accepted(word, None)
    })
}

/// The text pane's spelling popup: [`spelling_menu`] over a misspelt word in a paragraph.
fn spelling_popup(
    hwnd: HWND,
    at: POINT,
    wrong: Option<grind_text::Misspelling>,
    commands: &[Command],
) {
    // Asked before the popup opens: tens of milliseconds, and the core is not to be borrowed
    // across a nested message loop (decision 7).
    let offers: Vec<String> = match &wrong {
        // SAFETY: one borrow; `suggest` dispatches nothing.
        Some(wrong) => {
            offers_for(with_text(hwnd, |text| text.app.suggest(&wrong.word)).unwrap_or_default())
        }
        None => Vec::new(),
    };
    let picked = spelling_menu(
        hwnd,
        at,
        wrong.as_ref().map(|w| w.word.as_str()),
        &offers,
        commands,
    );
    match (picked, wrong) {
        (SpellPick::Command(command), _) => do_command(hwnd, command),
        (pick @ (SpellPick::Ignore | SpellPick::Add), Some(wrong)) => {
            with_text(hwnd, |text| {
                let add = matches!(pick, SpellPick::Add);
                if let Some(said) = accept_word(text.speller.as_deref(), &wrong.word, add) {
                    text.say(Some(said));
                }
            });
            text_refresh(hwnd);
        }
        (SpellPick::Correct(with), Some(wrong)) => {
            with_text(hwnd, |text| {
                match text.app.correct(wrong.caret(), &wrong.word, &with) {
                    Ok(()) => {
                        let end = Caret {
                            block: wrong.block,
                            offset: wrong.offset + with.chars().count(),
                        };
                        text.place(end, false);
                        text.say(None);
                    }
                    Err(error) => text.say(Some(error.to_string())),
                }
            });
            text_refresh(hwnd);
        }
        _ => {}
    }
}

/// The grid's spelling popup: [`spelling_menu`] over a misspelt word in a text cell, with the
/// cell menu's `commands` under it.
fn sheet_spelling_popup(
    hwnd: HWND,
    at: POINT,
    wrong: Option<grind_sheet::Misspelling>,
    commands: &[Command],
) {
    let offers: Vec<String> = match &wrong {
        // SAFETY: one borrow; `suggest` dispatches nothing.
        Some(wrong) => {
            offers_for(with_sheet(hwnd, |state| state.app.suggest(&wrong.word)).unwrap_or_default())
        }
        None => Vec::new(),
    };
    let picked = spelling_menu(
        hwnd,
        at,
        wrong.as_ref().map(|w| w.word.as_str()),
        &offers,
        commands,
    );
    match (picked, wrong) {
        (SpellPick::Command(command), _) => do_command(hwnd, command),
        (pick @ (SpellPick::Ignore | SpellPick::Add), Some(wrong)) => {
            with_sheet(hwnd, |state| {
                let add = matches!(pick, SpellPick::Add);
                if let Some(said) = accept_word(state.speller.as_deref(), &wrong.word, add) {
                    state.say(Some(said));
                }
                state.spell_stop = None;
            });
            refresh(hwnd);
        }
        (SpellPick::Correct(with), Some(wrong)) => {
            with_sheet(hwnd, |state| {
                match state
                    .app
                    .correct(wrong.sheet, wrong.pos, wrong.offset, &wrong.word, &with)
                {
                    Ok(_) => {
                        state.dirty = true;
                        state.spell_stop = None;
                        state.say(None);
                    }
                    Err(error) => state.say(Some(error.to_string())),
                }
            });
            refresh(hwnd);
        }
        _ => {}
    }
}

/// F7 over the grid — the next misspelt word in reading order, across every sheet and wrapping
/// as F3 does: its cell selected, and the spelling popup opened under it.
fn sheet_next_misspelling(hwnd: HWND) {
    let found = with_sheet(hwnd, |state| {
        let Some(choice) = state.checked else {
            state.say(Some(notice::spelling_off()));
            return None;
        };
        let all = state.app.misspellings(None, None).unwrap_or_default();
        if all.is_empty() {
            state.say(Some(notice::none_misspelt(&choice.describe())));
            return None;
        }
        let key = |m: &grind_sheet::Misspelling| (m.sheet, m.pos.row, m.pos.col, m.offset);
        let active = state.selection.active;
        // From the word F7 last stopped on while its cell is still the active one, else from
        // just before the active cell, so a cell's own first word is the next one.
        let after = match &state.spell_stop {
            Some(stop) if stop.sheet == state.current && stop.pos == active => key(stop),
            _ => (state.current, active.row, active.col, usize::MAX),
        };
        let fresh = !matches!(&state.spell_stop,
                Some(stop) if stop.sheet == state.current && stop.pos == active);
        let index = all
            .iter()
            .position(|m| {
                let k = key(m);
                if fresh {
                    (k.0, k.1, k.2) >= (after.0, after.1, after.2)
                } else {
                    k > after
                }
            })
            .unwrap_or(0);
        let wrong = all[index].clone();
        state.current = wrong.sheet;
        state.selection = Selection::at(wrong.pos);
        state.spell_stop = Some(wrong.clone());
        state.say(Some(notice::misspelt(index, all.len(), &wrong.word)));
        Some(wrong)
    })
    .flatten();
    refresh(hwnd);
    let Some(wrong) = found else {
        return;
    };
    // Under the cell, where a right click on it would have opened the same popup.
    let cell = with_sheet(hwnd, |state| {
        state.geom.cell_rect(wrong.pos.row, wrong.pos.col)
    });
    let mut at = match cell {
        Some(rect) => POINT {
            x: rect.x.round() as i32,
            y: (rect.y + rect.h).round() as i32,
        },
        None => POINT { x: 0, y: 0 },
    };
    // SAFETY: `hwnd` is this window's and `at` is a live local.
    unsafe {
        let _ = ClientToScreen(hwnd, &raw mut at);
    }
    sheet_spelling_popup(hwnd, at, Some(wrong), &[]);
}

/// The status bar's spelling language over a spreadsheet.
fn sheet_spelling_language(hwnd: HWND) {
    if let Some(current) = with_sheet(hwnd, |state| state.spelling)
        && let Some(setting) = choose_spelling(hwnd, current)
    {
        with_sheet(hwnd, |state| state.set_spelling(setting));
        build_menu(hwnd);
        refresh(hwnd);
    }
}

/// Tools ▸ Personal Dictionary… over either pane: the list in `dialog::choose`, whose first row
/// adds a word and each other row removes its word — asked again after each change, until Cancel.
/// The running speller is told at once (`Speller::accept`/`forget`).
fn personal_dictionary(hwnd: HWND) {
    use grind_spell::personal;
    let tell = |word: &str, add: bool| {
        let act = |speller: &Option<std::sync::Arc<grind_spell::Speller>>| {
            if let Some(speller) = speller {
                if add {
                    speller.accept(word);
                } else {
                    speller.forget(word);
                }
            }
        };
        let _ = with_sheet(hwnd, |state| act(&state.speller));
        let _ = with_text(hwnd, |state| act(&state.speller));
    };
    let mut said = None;
    loop {
        let words = personal::words();
        let mut items = vec![tr!("Add a word…").to_owned()];
        items.extend(words.iter().map(|word| tr!("Remove “{word}”", word = word)));
        let title = match &said {
            Some(said) => tr!("Personal Dictionary — {said}", said = said),
            None => tr!("Personal Dictionary").to_owned(),
        };
        let Some(picked) = dialog::choose(hwnd, &title, &items, 0) else {
            break;
        };
        said = Some(match picked {
            0 => {
                let Some(typed) = dialog::prompt(hwnd, tr!("Add a Word"), tr!("Word"), "") else {
                    continue;
                };
                match personal::word(&typed)
                    .map_err(str::to_owned)
                    .and_then(|word| {
                        personal::add(&word)
                            .map(|_| word)
                            .map_err(|e| e.to_string())
                    }) {
                    Ok(word) => {
                        tell(&word, true);
                        tr!("{word} added", word = word)
                    }
                    Err(why) => why,
                }
            }
            n => {
                let word = &words[n - 1];
                match personal::remove(word) {
                    Ok(_) => {
                        tell(word, false);
                        tr!("{word} removed", word = word)
                    }
                    Err(why) => why.to_string(),
                }
            }
        });
        refresh(hwnd);
    }
    refresh(hwnd);
}

/// Tools ▸ Check Spelling (Shift+F7) over the grid: off, or back on to the language it was last
/// on in — remembered, so off here is off in every spreadsheet until it is turned back on.
fn sheet_toggle_spelling(hwnd: HWND) {
    with_sheet(hwnd, |state| {
        let next = match state.spelling {
            grind_spell::Setting::Off => state.spelling_on,
            _ => grind_spell::Setting::Off,
        };
        state.set_spelling(next);
        if next == grind_spell::Setting::Off {
            state.say(Some(notice::spelling_turned_off()));
        }
    });
    build_menu(hwnd);
    refresh(hwnd);
}

/// Tools ▸ Check Spelling (Shift+F7) over a text document: off, or back on — the session's, as
/// the text pane's chooser is.
fn text_toggle_spelling(hwnd: HWND) {
    with_text(hwnd, |text| {
        let next = match text.spelling {
            grind_spell::Setting::Off => grind_spell::Setting::Automatic,
            _ => grind_spell::Setting::Off,
        };
        text.set_spelling(next);
    });
    build_menu(hwnd);
    text_refresh(hwnd);
}

/// Tools ▸ Check Grammar and Grammar Style Suggestions: change the remembered setting, apply it.
fn text_set_grammar(hwnd: HWND, change: impl FnOnce(&mut grind_grammar::setting::Setting)) {
    with_text(hwnd, |text| text.set_grammar(change));
    build_menu(hwnd);
    text_refresh(hwnd);
}

/// Ctrl+F7 — select the next grammar finding after the caret, wrapping, and open its popup.
fn text_next_grammar(hwnd: HWND) {
    let found = with_text(hwnd, |text| {
        let all = text.grammar_flags(0..usize::MAX);
        let carets: Vec<Caret> = all.iter().map(grind_text::grammar::Flag::caret).collect();
        let (_, at) = grind_text::caret::ordered(text.editor.anchor, text.editor.caret);
        let Some(index) = grind_text::find::step(&carets, at, grind_text::find::Towards::Next)
        else {
            text.say(Some(tr!("No grammar findings").to_owned()));
            return None;
        };
        let flag = all[index].clone();
        text.place(flag.caret(), false);
        text.place(
            Caret {
                block: flag.block,
                offset: flag.finding.range.end,
            },
            true,
        );
        text.caret_on = true;
        text.say(Some(flag.finding.message.clone()));
        Some(flag)
    })
    .flatten();
    text_refresh(hwnd);
    let Some(flag) = found else {
        return;
    };
    let geometry = with_text(hwnd, |text| text.caret_geometry()).flatten();
    let mut at = match geometry {
        Some((x, y, _, height)) => POINT { x, y: y + height },
        None => POINT { x: 0, y: 0 },
    };
    // SAFETY: `hwnd` is this window's and `at` is a live local.
    unsafe {
        let _ = ClientToScreen(hwnd, &raw mut at);
    }
    grammar_popup(hwnd, at, flag, &[]);
}

/// A popup over a grammar finding: its message (not a row to pick), its replacements, Ignore
/// Rule, and `commands` under — the text pane's context menu and Ctrl+F7's.
fn grammar_popup(hwnd: HWND, at: POINT, flag: grind_text::grammar::Flag, commands: &[Command]) {
    let offers: Vec<String> = flag
        .finding
        .replacements
        .iter()
        .take(usize::from(menu::GRAMMAR_IDS - 1))
        .cloned()
        .collect();
    let ignore = menu::GRAMMAR_FIRST_ID + menu::GRAMMAR_IDS - 1;
    // SAFETY: the popup is built and destroyed within this block, and `TrackPopupMenuEx` is the
    // one nested message loop in it — nothing is borrowed across it.
    let picked = unsafe {
        let Ok(popup) = CreatePopupMenu() else {
            return;
        };
        let append = |flags, id: u16, label: &str| {
            let label = gdi::wide(label);
            let _ = AppendMenuW(popup, flags, usize::from(id), PCWSTR(label.as_ptr()));
        };
        append(MF_STRING | MF_GRAYED, 0, &flag.finding.message);
        let _ = AppendMenuW(popup, MF_SEPARATOR, 0, PCWSTR::null());
        for (i, with) in offers.iter().enumerate() {
            let label = if with.is_empty() {
                tr!("Remove “{covered}”", covered = flag.covers)
            } else {
                with.clone()
            };
            append(MF_STRING, menu::GRAMMAR_FIRST_ID + i as u16, &label);
        }
        let mut taken = Vec::new();
        append(MF_STRING, ignore, &menu::spoken("&Ignore Rule", &mut taken));
        if !commands.is_empty() {
            let _ = AppendMenuW(popup, MF_SEPARATOR, 0, PCWSTR::null());
        }
        for command in commands {
            if let Some(label) = menu::label_for(*command) {
                append(MF_STRING, command.id(), &menu::spoken(label, &mut taken));
            }
        }
        let result = TrackPopupMenuEx(
            popup,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
            at.x,
            at.y,
            hwnd,
            None,
        );
        let _ = DestroyMenu(popup);
        result.0 as u16
    };
    match picked {
        0 => {}
        id if id == ignore => {
            let rule = flag.finding.rule;
            with_text(hwnd, |text| {
                text.set_grammar(|g| g.ignored.push(rule.clone()));
                text.say(Some(tr!("{rule} is ignored", rule = rule)));
            });
            text_refresh(hwnd);
        }
        id if (menu::GRAMMAR_FIRST_ID..ignore).contains(&id) => {
            let Some(with) = offers
                .get(usize::from(id - menu::GRAMMAR_FIRST_ID))
                .cloned()
            else {
                return;
            };
            with_text(hwnd, |text| match text.app.correct_flag(&flag, &with) {
                Ok(after) => {
                    text.place(after, false);
                    text.say(None);
                }
                Err(error) => text.say(Some(error.to_string())),
            });
            text_refresh(hwnd);
        }
        id => {
            if let Some(command) = menu::command_for(id) {
                do_command(hwnd, command);
            }
        }
    }
}

/// Edit ▸ Replace… — what, then with what, then `App::replace` over every sheet in one undo
/// step. Two prompts rather than a dialog of its own, since `dialog::prompt` is the one text
/// question this shell has and a replace is two words; neither is asked with anything borrowed.
fn replace(hwnd: HWND) {
    let Some(offered) = with_sheet(hwnd, |state| state.needle.clone()) else {
        return;
    };
    let Some(what) = dialog::prompt(hwnd, tr!("Replace"), tr!("Replace what:"), &offered) else {
        return;
    };
    if what.is_empty() {
        return;
    }
    let Some(with) = dialog::prompt(
        hwnd,
        tr!("Replace"),
        &tr!("Replace “{what}” with:", what = what),
        "",
    ) else {
        return;
    };
    with_sheet(hwnd, |state| {
        let said = match state.app.replace(
            &find::Search::new(what.as_str()),
            &with,
            RecalcMode::Document,
        ) {
            Ok(done) if done.cells == 0 && done.refused.is_empty() => notice::not_found(&what),
            Ok(done) => done.sentence(&what, "Ctrl+Z"),
            Err(error) => error.to_string(),
        };
        state.needle = what;
        state.say(Some(said));
    });
    refresh(hwnd);
}

/// File ▸ Import CSV… — a delimited file read in **at the cursor**, one undo step: a dialog for
/// the file and nothing else, since the delimiter is read from the content and the selection says
/// where the fields land (`csv::Import::sniffed`); every other knob is `grind sheet import-csv`'s.
fn import_csv(hwnd: HWND, with_options: bool) {
    // The dialog runs a nested message loop, so nothing may be borrowed across it (decision 7).
    let Some(path) = dialog::open_csv_path(hwnd) else {
        return;
    };
    let text = match std::fs::read(&path)
        .map_err(|error| error.to_string())
        .and_then(|bytes| csv::decode(bytes).map_err(str::to_owned))
    {
        Ok(text) => text,
        Err(why) => {
            return dialog::error(
                hwnd,
                &tr!(
                    "Could not read {file}:\n\n{why}",
                    file = path.display(),
                    why = why
                ),
            );
        }
    };
    // The options, in words, when they were asked for (`csv::Import::amended`) — after the file,
    // so the dialog that chose it is not left open under a prompt.
    let words = if with_options {
        match dialog::prompt(
            hwnd,
            tr!("Import CSV"),
            tr!("Options — delimiter=semicolon locale=de-DE text formulas trim no-dates:"),
            "",
        ) {
            Some(words) => words,
            None => return,
        }
    } else {
        String::new()
    };
    with_sheet(hwnd, |state| {
        let at = state.selection.active;
        let options = match csv::Import::sniffed(&text).amended(&words) {
            Ok(options) => options,
            Err(why) => return state.say(Some(why)),
        };
        match state
            .app
            .import_csv(state.current, at, &text, &options, RecalcMode::Document)
        {
            Ok(outcome) => {
                let spoiled = outcome.recalc.map_or(0, |recalc| recalc.spoiled);
                state.say(match spoiled {
                    0 => Some(outcome.noted(
                        notice::imported(outcome.cells, &a1::format(None, at)),
                        state.app.locale().as_ref(),
                    )),
                    n => Some(notice::recalc_skipped(n)),
                });
            }
            Err(error) => state.say(Some(error.to_string())),
        }
    });
    refresh(hwnd);
}

/// File ▸ Export CSV… — the selection, or everything the sheet uses when one cell is selected.
/// **Writes a file and changes nothing**: no undo entry, no dirty flag; what comes out is what
/// each cell shows (`App::export_csv`).
fn export_csv(hwnd: HWND) {
    let suggested = with_sheet(hwnd, |state| {
        let stem = state
            .path
            .as_deref()
            .and_then(std::path::Path::file_stem)
            .map(|stem| stem.to_string_lossy().into_owned());
        format!("{}.csv", stem.unwrap_or_else(|| tr!("Untitled").to_owned()))
    })
    .unwrap_or_else(|| "Untitled.csv".to_owned());
    let Some(path) = dialog::save_csv_path(hwnd, &suggested) else {
        return;
    };
    let dialect = csv::Dialect::for_name(&path.file_name().unwrap_or_default().to_string_lossy());
    let written = with_sheet(hwnd, |state| {
        let (mut start, mut end) = state.selection.rect();
        if start == end {
            let (rows, cols) = state.app.used_extent(state.current).unwrap_or((0, 0));
            if rows == 0 || cols == 0 {
                return Err(tr!("There is nothing in this sheet to export").to_owned());
            }
            (start, end) = (Pos::new(0, 0), Pos::new(rows - 1, cols - 1));
        }
        let options = csv::Export {
            dialect,
            ..csv::Export::default()
        };
        state
            .app
            .export_csv(state.current, start, end, &options)
            .map_err(|error| error.to_string())
            .map(|text| (text, start, end))
    });
    let Some(written) = written else {
        return;
    };
    let (text, start, end) = match written {
        Ok(written) => written,
        Err(why) => return dialog::error(hwnd, &why),
    };
    if let Err(error) = grind_core::atomic::write(&path, text) {
        return dialog::error(
            hwnd,
            &tr!(
                "Could not write {file}:\n\n{error}",
                file = path.display(),
                error = error
            ),
        );
    }
    with_sheet(hwnd, |state| {
        state.say(Some(notice::exported(
            &a1::format(None, start),
            &a1::format(None, end),
            &path.file_name().unwrap_or_default().to_string_lossy(),
        )));
    });
    refresh(hwnd);
}

// --- sheets ---

/// The tab under a client-space point, if the grid's status bar has one there.
fn sheet_tab_at(state: &Sheet, x: f64, y: f64) -> Option<crate::sheet::tabs::Target> {
    crate::sheet::tabs::hit(&state.tabs.borrow(), x, y)
}

/// Whether a `WM_CONTEXTMENU` landed on a sheet tab — and if it did, bring that sheet to the
/// front first, so the menu's verbs act on the tab that was right-clicked. The message carries
/// *screen* coordinates, and `(-1, -1)` for the keyboard, which is never on a tab.
fn context_on_tab(hwnd: HWND, lparam: LPARAM) -> bool {
    if is_welcome(hwnd) || is_text(hwnd) {
        return false;
    }
    let (x, y) = point(lparam);
    if (x, y) == (-1.0, -1.0) {
        return false;
    }
    let mut at = POINT {
        x: x.round() as i32,
        y: y.round() as i32,
    };
    // SAFETY: `at` is a live local the call writes through.
    unsafe {
        let _ = ScreenToClient(hwnd, &raw mut at);
    }
    let tab = with_sheet(hwnd, |state| {
        sheet_tab_at(state, f64::from(at.x), f64::from(at.y))
    })
    .flatten();
    match tab {
        Some(crate::sheet::tabs::Target::Sheet(index)) => {
            sheet_show(hwnd, index);
            true
        }
        _ => false,
    }
}

/// Whether a right click landed on the status bar's arithmetic (`Geom::on_summary`).
fn context_on_summary(hwnd: HWND, lparam: LPARAM) -> bool {
    if is_welcome(hwnd) || is_text(hwnd) {
        return false;
    }
    let (x, y) = point(lparam);
    if (x, y) == (-1.0, -1.0) {
        return false;
    }
    let mut at = POINT {
        x: x.round() as i32,
        y: y.round() as i32,
    };
    // SAFETY: `at` is a live local the call writes through.
    unsafe {
        let _ = ScreenToClient(hwnd, &raw mut at);
    }
    with_sheet(hwnd, |state| {
        state.geom.on_summary(f64::from(at.x), f64::from(at.y))
    }) == Some(true)
}

/// Bring one sheet to the front — a tab clicked. Its own selection starts at `A1`, as
/// Ctrl+PageDown's does.
fn sheet_show(hwnd: HWND, index: usize) {
    if !settle_edit(hwnd) {
        return;
    }
    with_sheet(hwnd, |state| {
        if index < state.app.sheet_count() && index != state.current {
            state.current = index;
            state.selection = Selection::default();
        }
    });
    refresh(hwnd);
}

/// A sheet moved to another place among the tabs, and shown there.
fn sheet_move(hwnd: HWND, from: usize, to: usize) {
    let moved = with_sheet(hwnd, |state| match state.app.move_sheet(from, to) {
        Ok(()) => true,
        Err(error) => {
            state.say(Some(error.to_string()));
            false
        }
    });
    if moved == Some(true) {
        with_sheet(hwnd, |state| state.current = to);
    }
    refresh(hwnd);
}

/// Move to another sheet, keeping the selection and the view — clamped, not wrapped:
/// Ctrl+PageDown on the last sheet does nothing, as in Excel.
fn sheet_step(hwnd: HWND, by: i64) {
    with_sheet(hwnd, |state| {
        // Past the hidden sheets, which have no tab to step onto.
        let shown = |index: &usize| !state.app.sheet_hidden(*index).unwrap_or(false);
        let next = if by > 0 {
            (state.current + 1..state.app.sheet_count()).find(shown)
        } else {
            (0..state.current).rev().find(shown)
        };
        if let Some(next) = next {
            state.current = next;
        }
    });
    refresh(hwnd);
}

fn sheet_add(hwnd: HWND) {
    let Some(suggested) = with_sheet(hwnd, |state| state.app.fresh_sheet_name()) else {
        return;
    };
    let Some(name) = dialog::prompt(
        hwnd,
        tr!("Add Sheet"),
        tr!("Name for the new sheet:"),
        &suggested,
    ) else {
        return;
    };
    let refused = with_sheet(hwnd, |state| match state.app.add_sheet(&name) {
        Ok(at) => {
            state.current = at;
            state.selection = Selection::default();
            None
        }
        // The core's own sentence, not a second copy of the rule: an empty name and a
        // duplicate are both refused by `check_sheet_name`, which says why.
        Err(error) => Some(error.to_string()),
    });
    if let Some(message) = refused.flatten() {
        dialog::error(hwnd, &message);
    }
    refresh(hwnd);
}

fn sheet_rename(hwnd: HWND) {
    let Some((sheet, current)) = with_sheet(hwnd, |state| {
        (
            state.current,
            state.app.sheet_name(state.current).unwrap_or_default(),
        )
    }) else {
        return;
    };
    let Some(name) = dialog::prompt(hwnd, tr!("Rename Sheet"), tr!("New name:"), &current) else {
        return;
    };
    let refused = with_sheet(hwnd, |state| match state.app.rename_sheet(sheet, &name) {
        // The answer is **how many references were rewritten**: a rename that carried three
        // hundred formulas is something to be told about, and taken back in one step.
        Ok(0) => None,
        Ok(rewritten) => {
            state.say(Some(notice::references_renamed(rewritten)));
            None
        }
        Err(error) => Some(error.to_string()),
    });
    if let Some(message) = refused.flatten() {
        dialog::error(hwnd, &message);
    }
    refresh(hwnd);
}

/// Delete the current sheet, after asking. The one destructive thing this milestone can do that
/// undo alone would not make obvious, which is why it is the one that confirms.
fn sheet_delete(hwnd: HWND) {
    let Some((sheet, name)) = with_sheet(hwnd, |state| {
        (
            state.current,
            state.app.sheet_name(state.current).unwrap_or_default(),
        )
    }) else {
        return;
    };
    // The last sheet is refused by `App::remove_sheet` itself, with a sentence saying why, and
    // that refusal arrives in the error box below. There is deliberately no check here: a rule
    // the core holds and a shell restates is a rule with two spellings.
    if !dialog::confirm(
        hwnd,
        &tr!("Delete {name}?", name = name),
        &tr!("{name} and everything on it will be deleted.", name = name),
        tr!("Delete"),
    ) {
        return;
    }
    let refused = with_sheet(hwnd, |state| match state.app.remove_sheet(sheet) {
        Ok(()) => {
            state.current = sheet.min(state.app.sheet_count().saturating_sub(1));
            state.selection = Selection::default();
            None
        }
        Err(error) => Some(error.to_string()),
    });
    if let Some(message) = refused.flatten() {
        dialog::error(hwnd, &message);
    }
    refresh(hwnd);
}

/// Sheet ▸ Hide Sheet Away — this sheet loses its tab, and the nearest one still shown comes to the
/// front.
fn sheet_hide(hwnd: HWND) {
    let refused = with_sheet(hwnd, |state| {
        let sheet = state.current;
        match state.app.set_sheet_hidden(sheet, true) {
            Ok(()) => {
                let shown = |i: &usize| !state.app.sheet_hidden(*i).unwrap_or(true);
                state.current = (sheet + 1..state.app.sheet_count())
                    .find(shown)
                    .or_else(|| (0..sheet).rev().find(shown))
                    .unwrap_or(0);
                state.selection = Selection::default();
                None
            }
            Err(error) => Some(error.to_string()),
        }
    });
    if let Some(message) = refused.flatten() {
        dialog::error(hwnd, &message);
    }
    refresh(hwnd);
}

/// Sheet ▸ Bring Back a Hidden Sheet… — which one, from a list, and then it is the one showing.
fn sheet_unhide(hwnd: HWND) {
    let Some(hidden) = with_sheet(hwnd, |state| {
        (0..state.app.sheet_count())
            .filter(|&i| state.app.sheet_hidden(i).unwrap_or(false))
            .map(|i| (i, state.app.sheet_name(i).unwrap_or_default()))
            .collect::<Vec<_>>()
    }) else {
        return;
    };
    if hidden.is_empty() {
        dialog::error(hwnd, tr!("No sheet is hidden."));
        return;
    }
    let names: Vec<String> = hidden.iter().map(|(_, name)| name.clone()).collect();
    let Some(chosen) = dialog::choose(hwnd, tr!("Show Sheet"), &names, 0) else {
        return;
    };
    let Some(&(sheet, _)) = hidden.get(chosen) else {
        return;
    };
    let refused = with_sheet(hwnd, |state| {
        match state.app.set_sheet_hidden(sheet, false) {
            Ok(()) => {
                state.current = sheet;
                state.selection = Selection::default();
                None
            }
            Err(error) => Some(error.to_string()),
        }
    });
    if let Some(message) = refused.flatten() {
        dialog::error(hwnd, &message);
    }
    refresh(hwnd);
}

/// View ▸ Details Pane: open or close it, the cells giving it room.
fn toggle_details(hwnd: HWND) {
    with_sheet(hwnd, |state| state.details = !state.details);
    with_text(hwnd, |text| text.details = !text.details);
    refresh(hwnd);
}

/// View ▸ Freeze Rows and Columns — at the active cell, or off on a sheet with a freeze.
fn toggle_freeze(hwnd: HWND) {
    let refused = with_sheet(hwnd, |state| {
        let at = state.selection.active;
        grind_sheet::verbs::toggle_freeze(&state.app, state.current, at).err()
    });
    if let Some(message) = refused.flatten() {
        dialog::error(hwnd, &message);
    }
    refresh(hwnd);
}

// --- files ---

/// Save to the path the document came from, or ask for one. `true` means it is on disk.
fn save(hwnd: HWND) -> bool {
    let path = with_pane(hwnd, |pane| pane.path()).flatten();
    match path {
        Some(path) => write(hwnd, &path),
        None => save_as(hwnd),
    }
}

fn save_as(hwnd: HWND) -> bool {
    let (path, suggested, kind) =
        with_pane(hwnd, |pane| (pane.path(), pane.suggested(), pane.kind()))
            .unwrap_or((None, None, None));
    // Nothing to save: the welcome screen holds no document, and `menu::on_welcome` keeps this verb
    // off its menu bar — so this is only reachable by a stale accelerator, and saying nothing is
    // the right answer to one.
    let Some(kind) = kind else {
        return false;
    };
    // A document with a path keeps its name and form; a new or imported one takes the setting's.
    let form = grind_core::Settings::here().document_form();
    let suggested = path.unwrap_or_else(|| {
        let name = (suggested.map(|p| p.display().to_string()))
            .or_else(|| with_pane(hwnd, |pane| pane.named_after()).flatten())
            .unwrap_or_else(|| tr!("Untitled").to_owned());
        PathBuf::from(grind_open::save_name(&name, kind, form))
    });
    let Some(path) = dialog::save_path(hwnd, &suggested, kind, form) else {
        return false;
    };
    write(hwnd, &path)
}

/// Handle what [`Changed`] has posted so far. Whether the document is changed is only right after
/// this: an edit stored just before has its message still waiting, and it would mark whatever the
/// window shows by the time it arrives.
pub fn heed_changes(hwnd: HWND) {
    // SAFETY: a live local; nothing is borrowed while the message is dispatched.
    unsafe {
        let mut waiting = MSG::default();
        while PeekMessageW(
            &raw mut waiting,
            Some(hwnd),
            WM_DOC_CHANGED,
            WM_DOC_CHANGED,
            PM_REMOVE,
        )
        .as_bool()
        {
            DispatchMessageW(&raw const waiting);
        }
    }
}

/// Write the document. A failure must never be quiet: the work is still only in memory, and a
/// close going ahead would lose it. Which form is written is `Form::from_path`'s answer to the
/// chosen extension, inside `grind_sheet::write_file`.
fn write(hwnd: HWND, path: &Path) -> bool {
    heed_changes(hwnd);
    // No "Saved" banner: the title's `*` clearing is the confirmation.
    let failed = with_pane(hwnd, |pane| pane.save_file(path).err()).flatten();
    if let Some(message) = failed {
        dialog::error(
            hwnd,
            &tr!(
                "Could not save {file}:\n\n{message}",
                file = path.display(),
                message = message
            ),
        );
        false
    } else {
        add_recent(path);
        refresh(hwnd);
        true
    }
}

/// Replace what the window shows — **including with a document of the other kind**. The observer
/// is registered again, being bound to an `App`, not the window; registering after the file is
/// read is why no "a load is not an edit" flag is needed.
fn adopt(hwnd: HWND, pane: Pane) {
    remember_window(hwnd);
    with_pane(hwnd, |slot| {
        watch(hwnd, &pane);
        // Saved or given up, as whoever asked was told.
        slot.let_go();
        *slot = pane;
    });
    // A window that has just become a spreadsheet needs the two `EDIT`s a spreadsheet edits
    // through; one that has just become a document or the welcome screen needs nothing and gets
    // nothing.
    make_children(hwnd);
    // The menu is built per surface (`build_menu`), and File ▸ Open, either New or the start
    // screen can change that surface in the same window — so it is rebuilt here rather than only
    // once at `WM_CREATE`.
    build_menu(hwnd);
    recall_window(hwnd);
    refresh(hwnd);
}

/// Keep this window's size, Details pane and zoom for the document it shows.
fn remember_window(hwnd: HWND) {
    let Some((path, details, zoom, focused)) = with_pane(hwnd, |pane| match pane {
        Pane::Sheet(sheet) => Some((sheet.path.clone()?, sheet.details, sheet.geom.zoom, None)),
        Pane::Text(text) => Some((
            text.path.clone()?,
            text.focus
                .as_ref()
                .map_or(text.details, |focus| focus.details),
            text.zoom,
            text.focus.as_ref().map(|focus| focus.placement),
        )),
        Pane::Welcome(_) => None,
    })
    .flatten() else {
        return;
    };
    // In focus mode, the place the window had before it filled the screen.
    let Some(placement) = focused.or_else(|| placement(hwnd)) else {
        return;
    };
    let normal = placement.rcNormalPosition;
    let _ = grind_core::remember_window(
        &path,
        grind_core::Remembered {
            width: normal.right - normal.left,
            height: normal.bottom - normal.top,
            maximized: placement.showCmd
                == windows::Win32::UI::WindowsAndMessaging::SW_SHOWMAXIMIZED.0 as u32,
            details,
            zoom,
        },
    );
}

/// Where the window is and how it shows: normal, maximised or minimised, and its normal rectangle.
fn placement(hwnd: HWND) -> Option<windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT> {
    let mut placement = windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT {
        length: std::mem::size_of::<windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT>()
            as u32,
        ..Default::default()
    };
    // SAFETY: `placement` is a live local with its `length` set, as the call requires.
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetWindowPlacement(hwnd, &raw mut placement)
    }
    .ok()?;
    Some(placement)
}

/// Focus mode, on or off: the window drops its frame and its menu band and covers the monitor,
/// the command bar, the status bar and the Details pane go, and the line being typed stays at the
/// middle. Off, the window goes back where it was.
fn text_focus(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetWindowLongPtrW, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SetWindowLongPtrW,
        SetWindowPlacement,
    };
    let Some(leaving) = with_text(hwnd, |text| text.focus.take()) else {
        return;
    };
    if let Some(focus) = leaving {
        with_text(hwnd, |text| text.details = focus.details);
        // SAFETY: this window's own style and placement, as they were before focus mode.
        unsafe {
            SetWindowLongPtrW(hwnd, GWL_STYLE, focus.style);
            let _ = SetWindowPlacement(hwnd, &raw const focus.placement);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
            );
        }
    } else {
        let Some(placement) = placement(hwnd) else {
            return;
        };
        // SAFETY: a read of this window's style.
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
        with_text(hwnd, |text| {
            text.focus = Some(Focus {
                style,
                placement,
                details: text.details,
                centred: None,
            });
            text.details = false;
        });
        let screen = monitor_area(hwnd);
        // SAFETY: this window's style, less its frame, and a place covering its monitor.
        unsafe {
            SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW.0 as isize));
            let _ = SetWindowPos(
                hwnd,
                None,
                screen.left,
                screen.top,
                screen.right - screen.left,
                screen.bottom - screen.top,
                SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
            );
        }
    }
    refresh(hwnd);
}

/// The whole of the monitor `hwnd` is on, taskbar included, in screen pixels.
fn monitor_area(hwnd: HWND) -> windows::Win32::Foundation::RECT {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    // SAFETY: `info` is a live local sized as the call requires.
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &raw mut info);
        info.rcMonitor
    }
}

/// Show the document as a window last showed it, if one did.
fn recall_window(hwnd: HWND) {
    let Some(path) = with_pane(hwnd, |pane| pane.path()).flatten() else {
        return;
    };
    let Some(seen) = grind_core::recall_window(&path) else {
        return;
    };
    with_sheet(hwnd, |state| {
        state.details = seen.details;
        state.geom.zoom = grind_sheet::look::within_zoom(seen.zoom);
    });
    with_text(hwnd, |text| {
        text.details = seen.details;
        text.set_zoom(seen.zoom);
    });
    // SAFETY: `hwnd` is this window's; neither call needs anything else.
    unsafe {
        if seen.maximized {
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        } else {
            let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_RESTORE);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                seen.width,
                seen.height,
                SWP_NOZORDER | SWP_NOACTIVATE | windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE,
            );
        }
    }
}

/// A new, empty document of the kind the caller names — either kind, from either pane.
fn new_document(hwnd: HWND, kind: DocumentKind) {
    if !offer_to_save(hwnd) {
        return;
    }
    let theme = with_pane(hwnd, |pane| pane.theme()).unwrap_or_else(theme::current);
    if let Ok(pane) = opened(Some(kind), None, theme) {
        adopt(hwnd, pane);
    }
}

/// A new document from one of `grind_open::STARTERS`, unsaved and named after it.
fn start_from(hwnd: HWND, at: usize) {
    let Some(starter) = grind_open::STARTERS.get(at) else {
        return;
    };
    if !offer_to_save(hwnd) {
        return;
    }
    let theme = with_pane(hwnd, |pane| pane.theme()).unwrap_or_else(theme::current);
    match opened_starter(starter, theme) {
        Ok(pane) => adopt(hwnd, pane),
        Err(error) => dialog::error(hwnd, &error),
    }
}

/// A starter's pane: its document read, no path for Save to write over, called by its name.
fn opened_starter(starter: &grind_open::Starter, theme: Theme) -> Result<Pane, String> {
    let bytes = starter.document(locale())?;
    let name = Some(PathBuf::from(starter.name));
    if starter.kind == DocumentKind::Spreadsheet {
        let app = grind_sheet::App::new();
        app.open_bytes(starter.name, &bytes)
            .map_err(|error| error.to_string())?;
        let mut sheet = opened_sheet_on(app, None, theme);
        sheet.imported = name;
        Ok(Pane::Sheet(Box::new(sheet)))
    } else {
        let app = grind_text::App::new();
        app.open_bytes(starter.name, &bytes)
            .map_err(|error| error.to_string())?;
        let mut text = text_pane(app, None, theme);
        text.imported = name;
        Ok(Pane::Text(Box::new(text)))
    }
}

/// Back to the welcome screen, closing what the window showed: ask about unsaved work, then adopt
/// a new pane — the operation above with `None` for the kind.
fn welcome_screen(hwnd: HWND) {
    if !offer_to_save(hwnd) {
        return;
    }
    let theme = with_pane(hwnd, |pane| pane.theme()).unwrap_or_else(theme::current);
    if let Ok(pane) = opened(None, None, theme) {
        adopt(hwnd, pane);
    }
}

/// The welcome screen's verbs: everything needing a document is a no-op, the match exhaustive for
/// `text_command`'s reason. The ones that mean something are `menu::on_welcome`'s list, and the
/// cards name commands that `welcome.rs` checks are in a menu.
fn welcome_command(hwnd: HWND, command: Command) {
    match command {
        Command::NewSheet => new_document(hwnd, DocumentKind::Spreadsheet),
        Command::NewText => new_document(hwnd, DocumentKind::Text),
        Command::NewFromBudget
        | Command::NewFromExpenses
        | Command::NewFromLetter
        | Command::NewFromMeeting => {
            start_from(hwnd, command.starter().unwrap_or_default());
        }
        Command::Open => open_document(hwnd),
        Command::Exit => {
            // SAFETY: nothing is borrowed, and posting only queues the message.
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        Command::UserGuide => open_user_guide(hwnd),
        Command::Shortcuts => show_shortcuts(hwnd),
        Command::About => dialog::about(hwnd),
        Command::Licences => dialog::licences(hwnd),
        Command::Preferences => preferences(hwnd, false),
        Command::Languages => preferences(hwnd, true),
        // Everything else acts on a document, and there is none. `menu::items_for` keeps all of
        // them off this pane's menu bar; these arms are what makes a stale accelerator harmless.
        Command::Welcome
        | Command::ImportReport
        | Command::Properties
        | Command::Save
        | Command::SaveAs
        | Command::Undo
        | Command::Redo
        | Command::Cut
        | Command::Copy
        | Command::Paste
        | Command::ClearCells
        | Command::FillDown
        | Command::FillRight
        | Command::CopyValue
        | Command::CopyFormatting
        | Command::PasteFormatting
        | Command::FormulaToValue
        | Command::FillAcross
        | Command::MergeCells
        | Command::UnmergeCells
        | Command::InsertRows
        | Command::InsertRowsBelow
        | Command::DeleteRows
        | Command::InsertCols
        | Command::InsertColsRight
        | Command::DeleteCols
        | Command::InsertChart
        | Command::InsertBarChart
        | Command::InsertLineChart
        | Command::InsertPieChart
        | Command::InsertAreaChart
        | Command::ChartToBar
        | Command::ChartToLine
        | Command::ChartToPie
        | Command::ChartToArea
        | Command::PreviewChart
        | Command::DeleteChart
        | Command::RestyleChart
        | Command::MoveChart
        | Command::ExportChart
        | Command::WrapText
        | Command::BordersAll
        | Command::BordersNone
        | Command::HideRows
        | Command::ShowRows
        | Command::HideColumns
        | Command::ShowColumns
        | Command::RowHeight
        | Command::FitColumns
        | Command::FitRows
        | Command::FitSheet
        | Command::FitOnOpen
        | Command::KeepFit
        | Command::ColumnWidth
        | Command::Comment
        | Command::ChooseEntry
        | Command::InsertToday
        | Command::PickDate
        | Command::AcceptEntries
        | Command::DataBars
        | Command::LinkCell
        | Command::FollowLink
        | Command::DefineName
        | Command::RenameName
        | Command::InlineName
        | Command::DeleteName
        | Command::DocumentLocale
        | Command::NormalizeLocale
        | Command::FindCalculation
        | Command::TraceDependencies
        | Command::ScratchCalculator
        | Command::Evaluate
        | Command::GoTo
        | Command::Find
        | Command::FindNext
        | Command::FindPrevious
        | Command::Replace
        | Command::ImportCsv
        | Command::ImportCsvWith
        | Command::ExportCsv
        | Command::Recalculate
        | Command::FunctionList
        | Command::ExplainFormula
        | Command::ToggleFriendly
        | Command::ToggleFilter
        | Command::SortAscending
        | Command::SortDescending
        | Command::CopyTotal
        | Command::InsertSum
        | Command::InsertCount
        | Command::InsertAverage
        | Command::PasteTransposed
        | Command::PasteAdd
        | Command::PasteSubtract
        | Command::PasteMultiply
        | Command::PasteDivide
        | Command::FormatTable
        | Command::FormatTableTotals
        | Command::AddRule
        | Command::RemoveRule
        | Command::CurrencyEuro
        | Command::CurrencyDollar
        | Command::CurrencyPound
        | Command::CurrencyMore
        | Command::GroupThousands
        | Command::AlignLeft
        | Command::AlignCenter
        | Command::AlignRight
        | Command::IndentLess
        | Command::IndentMore
        | Command::TextRotation
        | Command::PickBackground
        | Command::NumberFormat
        | Command::FewerDecimals
        | Command::MoreDecimals
        | Command::SheetAdd
        | Command::SheetRename
        | Command::SheetDelete
        | Command::SheetHide
        | Command::SheetShow
        | Command::Freeze
        | Command::PrintRange
        | Command::PrintRepeat
        | Command::DetailsPane
        | Command::SheetNext
        | Command::SheetPrevious
        | Command::Bold
        | Command::Italic
        | Command::Underline
        | Command::Strike
        | Command::Code
        | Command::PickFamily
        | Command::PickSize
        | Command::PickColor
        | Command::PickHighlight
        | Command::ClearFormatting
        | Command::Title
        | Command::Subtitle
        | Command::Paragraph
        | Command::Heading1
        | Command::Heading2
        | Command::Heading3
        | Command::BulletedList
        | Command::NumberedList
        | Command::Outline
        | Command::FocusMode
        | Command::BlockKindDialog
        | Command::InsertPicture
        | Command::AltText
        | Command::ReplacePicture
        | Command::InsertTable
        | Command::RepeatHeaderRow
        | Command::EqualColumns
        | Command::Bookmark
        | Command::InsertFootnote
        | Command::InsertEndnote
        | Command::EditNote
        | Command::Link
        | Command::RemoveLink
        | Command::ParagraphStyle
        | Command::ParagraphUp
        | Command::ParagraphDown
        | Command::ParagraphDelete
        | Command::ImportMarkdown
        | Command::ExportMarkdown
        | Command::ExportPdf
        | Command::PrintPreview
        | Command::NextMisspelling
        | Command::PersonalDictionary
        | Command::ToggleSpelling
        | Command::NextGrammarFinding
        | Command::ToggleGrammar
        | Command::GrammarStyle
        | Command::Print
        | Command::PageSetup
        | Command::ShowSource
        | Command::CheckDocument
        | Command::ToggleFormulas
        | Command::ZoomIn
        | Command::ZoomOut
        | Command::ZoomReset
        | Command::ToggleRoles
        | Command::ToggleFindings
        | Command::ToggleNames => {}
    }
}

/// The user guide in a text pane over a read-only core, in place of the document — which is asked
/// about first, as Open asks.
fn open_user_guide(hwnd: HWND) {
    if !offer_to_save(hwnd) {
        return;
    }
    let theme = with_pane(hwnd, |pane| pane.theme()).unwrap_or_else(theme::current);
    match opened_guide(theme) {
        Ok(text) => adopt(hwnd, Pane::Text(Box::new(text))),
        Err(error) => dialog::error(
            hwnd,
            &tr!("The user guide did not open:\n\n{error}", error = error),
        ),
    }
}

fn open_document(hwnd: HWND) {
    if !offer_to_save(hwnd) {
        return;
    }
    let Some(path) = dialog::open_path(hwnd) else {
        return;
    };
    open_at(hwnd, path);
}

/// Open the document at `path` in this window, which has already offered to save what it showed.
fn open_at(hwnd: HWND, path: PathBuf) {
    // The kind is read from the bytes, before parsing (`grind_core::kind`) — so a `.fodt` chosen
    // here replaces the grid with a text pane in the same window.
    let kind = match crate::sniff(&path) {
        Ok(kind) => kind,
        Err(message) => {
            dialog::error(hwnd, &message);
            return;
        }
    };
    let theme = with_pane(hwnd, |pane| pane.theme()).unwrap_or_else(theme::current);
    // Read into a *new* pane rather than over the live one, so that a file that turns out to be
    // unreadable, or is given up, leaves the window showing what it was showing.
    let opening = opening::Opening::start(path.clone(), kind);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let Some(read) = waited(hwnd, opening, &name) else {
        return;
    };
    match read {
        Ok(read) => {
            let saves_to = read.imported.is_none().then(|| path.clone());
            adopt(hwnd, shown(read, saves_to, theme));
            add_recent(&path);
            offer_recovery(hwnd, Some(&path));
        }
        Err(error) => dialog::error(
            hwnd,
            &tr!(
                "Could not open {file}:\n\n{error}",
                file = path.display(),
                error = error
            ),
        ),
    }
}

/// What `opening` reads, with a dialog to give it up once it takes long; `None` when that was done.
fn waited(
    hwnd: HWND,
    opening: opening::Opening,
    name: &str,
) -> Option<Result<opening::Read, String>> {
    (opening.within(opening::SOON)).or_else(|| {
        dialog::wait_for(hwnd, &tr!("Opening {name}…", name = name), move || {
            opening.now()
        })
    })
}

/// Offer what an earlier session left unsaved: of the file at `path`, or everything in a window
/// that starts without one.
fn offer_recovery(hwnd: HWND, path: Option<&Path>) {
    loop {
        let mut found = recovery::found(path);
        if found.is_empty() {
            return;
        }
        let rows = recovery::rows(&found, std::time::SystemTime::now());
        match dialog::recover(hwnd, &rows) {
            Some(dialog::Recover::Open(row)) if row < found.len() => {
                return recover(hwnd, found.swap_remove(row));
            }
            Some(dialog::Recover::Discard(row)) if row < found.len() => {
                if dialog::confirm(
                    hwnd,
                    tr!("Discard This Work?"),
                    tr!("It is kept nowhere else."),
                    tr!("Discard"),
                ) {
                    found[row].discard();
                }
            }
            _ => return,
        }
    }
}

/// Show what `left` holds: unsaved, and going on with its copy.
fn recover(hwnd: HWND, left: grind_open::Left) {
    let theme = with_pane(hwnd, |pane| pane.theme()).unwrap_or_else(theme::current);
    let opening = opening::Opening::recover(left.clone());
    let mut read = match waited(hwnd, opening, left.name()) {
        None => return,
        Some(Ok(read)) => read,
        Some(Err(error)) => {
            let said = tr!("Could not recover: {error}", error = error);
            return dialog::error(hwnd, &said);
        }
    };
    let taken = read.recovered.take();
    let mut pane = shown(read, left.saves_to().map(Path::to_owned), theme);
    let (called, said) = (Some(PathBuf::from(left.title())), left.said().to_owned());
    match &mut pane {
        Pane::Sheet(sheet) => {
            sheet.imported = called;
            sheet.say(Some(said));
            let app = sheet.app.clone();
            sheet.recovery =
                taken.map_or_default(|taken| Recovery::resume(taken, grind_open::copy_sheet(app)));
        }
        Pane::Text(text) => {
            text.imported = called;
            text.say(Some(said));
            let app = text.app.clone();
            text.recovery =
                taken.map_or_default(|taken| Recovery::resume(taken, grind_open::copy_text(app)));
        }
        Pane::Welcome(_) => {}
    }
    pane.set_dirty(true);
    adopt(hwnd, pane);
}

/// `WM_DROPFILES`: the first file dropped opens as File ▸ Open would open it, or as a picture goes
/// into the text document; anything else is refused in words (`grind_open::dropped`).
fn dropped_files(hwnd: HWND, drop: windows::Win32::UI::Shell::HDROP) {
    use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW};
    // SAFETY: `drop` is the handle this message carried: asked for the first name's length, the
    // name read into a buffer one longer for its NUL, and then released, as the message requires.
    let (buffer, length) = unsafe {
        let mut buffer = vec![0u16; DragQueryFileW(drop, 0, None) as usize + 1];
        let length = DragQueryFileW(drop, 0, Some(&mut buffer));
        DragFinish(drop);
        (buffer, length)
    };
    let Some(name) = buffer
        .get(..length as usize)
        .filter(|name| !name.is_empty())
    else {
        return;
    };
    drop_path(hwnd, PathBuf::from(String::from_utf16_lossy(name)));
}

fn drop_path(hwnd: HWND, path: PathBuf) {
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            dialog::error(
                hwnd,
                &tr!(
                    "Could not read {file}: {error}",
                    file = path.display(),
                    error = error
                ),
            );
            return;
        }
    };
    let onto = with_pane(hwnd, |pane| match pane {
        Pane::Sheet(_) => Some(DocumentKind::Spreadsheet),
        Pane::Text(_) => Some(DocumentKind::Text),
        Pane::Welcome(_) => None,
    })
    .flatten();
    let name = path.display().to_string();
    match grind_open::dropped(&name, &bytes, onto) {
        grind_open::Dropped::Open => {
            if offer_to_save(hwnd) {
                open_at(hwnd, path);
            }
        }
        grind_open::Dropped::Insert => insert_picture_from(hwnd, &path),
        grind_open::Dropped::Refuse => dialog::error(hwnd, &grind_open::refusal(&name, onto)),
    }
}

/// Tell Windows this document was used, for the taskbar jump list and every file dialog's *Recent*
/// — the platform's own list, so this window keeps none. Best-effort.
fn add_recent(path: &Path) {
    use windows::Win32::UI::Shell::{SHARD_PATHW, SHAddToRecentDocs};
    let wide = gdi::wide(&path.to_string_lossy());
    // SAFETY: the buffer is a NUL-terminated local that outlives the call, which only reads it.
    unsafe {
        SHAddToRecentDocs(SHARD_PATHW.0 as u32, Some(wide.as_ptr().cast()));
    }
}

fn offer_to_save(hwnd: HWND) -> bool {
    heed_changes(hwnd);
    // Borrowed and released before the dialog, which is why this is a function rather than three
    // lines in each of its three callers.
    let Some((dirty, name)) = with_pane(hwnd, |pane| (pane.dirty(), pane.document_name())) else {
        return true;
    };
    if !dirty {
        return true;
    }
    match dialog::confirm_close(hwnd, &name) {
        Answer::Save => save(hwnd),
        Answer::Discard => true,
        Answer::Cancel => false,
    }
}

/// The close question, and the only place this window is destroyed on purpose.
fn close(hwnd: HWND) {
    commit_edit(hwnd, None);
    if !offer_to_save(hwnd) {
        return;
    }
    remember_window(hwnd);
    with_pane(hwnd, Pane::let_go);
    // SAFETY: nothing is borrowed. `DestroyWindow` sends `WM_DESTROY` and `WM_NCDESTROY`
    // synchronously, and the second of those is what frees the state.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

/// Everything one frame needs, drawn onto a device context — an `HDC` and the state, nothing about
/// the window, so [`render`] is a second caller.
fn draw_frame(dc: HDC, state: &Sheet) {
    let rows = state.geom.visible_rows();
    let cols = state.geom.visible_cols();
    let viewport = state
        .app
        .get_viewport_with(state.current, rows, cols, state.overlays)
        .unwrap_or_else(|_| {
            state
                .app
                .get_viewport(0, 0..0, 0..0)
                .expect("an empty rectangle of the first sheet always reads")
        });
    // With frozen rows or columns, each pane reads the cells it draws.
    let panes: Vec<(crate::sheet::geom::Pane, grind_sheet::Viewport)> = state
        .geom
        .panes()
        .into_iter()
        .filter_map(|pane| {
            let (rows, cols) = (pane.geom.visible_rows(), pane.geom.visible_cols());
            let viewport = state
                .app
                .get_viewport_with(state.current, rows, cols, state.overlays)
                .ok()?;
            Some((pane, viewport))
        })
        .collect();
    let mut status_right = status::status_right(&state.app, state.current, state.selection);
    // With findings marked, the active cell's worst is said ahead of the arithmetic.
    let active = state.selection.active;
    if let Some(finding) = viewport.findings(active.row, active.col).first() {
        status_right = format!("{}  \u{b7}  {status_right}", finding.message);
    }
    if let Some(progress) = &state.recalculating {
        status_right.clone_from(progress);
    }
    // A hidden sheet has no tab unless something went to it by name.
    let sheets: Vec<Option<String>> = (0..state.app.sheet_count())
        .map(|index| {
            (index == state.current || !state.app.sheet_hidden(index).unwrap_or(false))
                .then(|| state.app.sheet_name(index).unwrap_or_default())
        })
        .collect();
    let name = status::name_box_text(&state.app, state.current, state.selection);
    // While an in-cell edit is open the bar mirrors the control, which is what makes the strip a
    // read-out of *the cell* rather than of the document underneath it. When the control is on
    // the bar it is covering this text, and reading it back would be drawing under a window.
    let editing = state.mode.is_editing();
    let formula = if editing && !state.editor_on_bar {
        window_text(state.editor)
    } else {
        status::formula_bar_text(&state.app, state.current, state.selection)
    };
    // The friendly reading, if it is on and there is a formula to read — never while editing,
    // because the text under the caret has to be the text that will be stored. A formula this
    // build cannot parse has no reading, and then the bar shows what it always shows.
    let friendly = (state.friendly && !editing)
        .then(|| assist::friendly_line(&formula))
        .flatten();
    // With the Names overlay on, a formula that uses a defined name reads through it
    // (`=tax_rate*subtotal`) in the bar's reading slot where the friendly one did not claim it —
    // the GNOME window's order, friendly first. Never while editing, for the reason above.
    let friendly = friendly.or_else(|| {
        (state.overlays.names && !editing)
            .then(|| {
                grind_sheet::place::named_reading(
                    &state.app,
                    state.current,
                    state.selection.active,
                    &formula,
                )
            })
            .flatten()
    });
    // The format strip reads the **active** cell, as every spreadsheet's toolbar does
    // (`sheet/format.rs`).
    let active = state.selection.active;
    let style = state
        .app
        .style_at(state.current, active)
        .ok()
        .flatten()
        .unwrap_or_default();
    let number = state.app.format_at(state.current, active).ok().flatten();
    // With formulas shown, the formula's own text stands in for the result in every formula cell
    // the viewport covers (`App::input_text`, display syntax).
    let mut formula_text = std::collections::HashMap::new();
    if state.formulas {
        for row in state.geom.visible_rows() {
            for col in state.geom.visible_cols() {
                let pos = Pos::new(row, col);
                if state
                    .app
                    .formula(state.current, pos)
                    .ok()
                    .flatten()
                    .is_some()
                    && let Ok(text) = state.app.input_text(state.current, pos)
                {
                    formula_text.insert((row, col), text);
                }
            }
        }
    }
    let charts = state.app.charts(state.current).unwrap_or_default();
    let chart_data: Vec<Option<grind_sheet::ChartData>> = (0..charts.len())
        .map(|index| state.app.chart_data(state.current, index).ok())
        .collect();
    let trace = state
        .trace
        .and_then(|(sheet, pos, depth)| state.app.dependencies(sheet, pos, depth).ok())
        .map_or_else(Vec::new, |found| found.marks(state.current));
    let (bar_buttons, bar_placed) = bar_laid(state);
    let details = if state.details {
        crate::sheet::details::rows(&state.app, state.selection, &inspection(state))
    } else {
        Vec::new()
    };
    let tabs = draw::paint(
        dc,
        &Frame {
            trace: &trace,
            charts: &charts,
            chart_data: &chart_data,
            chart_selected: state.chart_now(),
            chart_grab: state.chart_grab,
            formula_text: &formula_text,
            geom: &state.geom,
            theme: state.theme,
            format: FormatStrip {
                style: &style,
                number: &format::face(number.as_ref()),
                number_set: number.is_some(),
                hover: state.bar_hover,
                pressed: state.bar_pressed,
                buttons: &bar_buttons,
                laid: &bar_placed,
                details: &details,
                details_open: state.details,
            },
            viewport: &viewport,
            panes: &panes,
            sheets: &sheets,
            sheet: state.current,
            status_right: &status_right,
            status_picker: &state.spelling.chip(),
            name: &name,
            formula: friendly.as_deref().unwrap_or(&formula),
            friendly: friendly.is_some(),
            banner: state.banner.as_deref(),
            banner_action: state.banner_action.map(BannerAction::label),
            hint: &state.hint,
            selection: state.selection,
            flash: state
                .touched
                .and_then(|(footprint, at)| Some((footprint, flash_strength(at)?))),
            filter: state.app.filter(state.current).ok().flatten(),
            offered: offered_button(state)
                .is_some()
                .then_some(state.selection.active),
            used: state.app.used_extent(state.current).unwrap_or((0, 0)),
            font_px: (scale(theme::text::CELL, state.geom.dpi) * state.geom.zoom).round() as i32,
            caption_px: scale(theme::text::CAPTION, state.geom.dpi).round() as i32,
            body_px: scale(theme::text::BODY, state.geom.dpi).round() as i32,
            face: face(),
        },
    );
    *state.tabs.borrow_mut() = tabs;
}

/// One frame, through the back buffer.
fn paint(hwnd: HWND) {
    // The text pane's caret is Windows' own (`place_system_caret`), and `BitBlt` paints over it,
    // leaving a stray rectangle unless it is hidden first and shown after. The grid has none.
    let has_caret = is_text(hwnd);
    if has_caret {
        // SAFETY: no arguments to outlive the call.
        unsafe {
            let _ = HideCaret(Some(hwnd));
        }
    }
    let mut ps = PAINTSTRUCT::default();
    // SAFETY: `BeginPaint`/`EndPaint` are paired on every path below, including the early
    // return when the back buffer cannot be made.
    unsafe {
        let dc: HDC = BeginPaint(hwnd, &raw mut ps);
        let rect = gdi::client_rect(hwnd);
        if let Some(buffer) = BackBuffer::new(dc, rect.right - rect.left, rect.bottom - rect.top) {
            with_pane(hwnd, |pane| {
                buffer.clear(pane.theme().background);
                match pane {
                    Pane::Sheet(sheet) => draw_frame(buffer.dc(), sheet),
                    Pane::Text(text) => draw_text_frame(buffer.dc(), text, true),
                    Pane::Welcome(state) => draw_welcome_frame(buffer.dc(), state),
                }
            });
            buffer.present(dc);
        }
        let _ = EndPaint(hwnd, &raw const ps);
    }
    if has_caret {
        // Repositioned after every repaint, not trusted to whichever handler invalidated the
        // window — a resize or a theme change included — so a caret moved in a dozen places is
        // placed in one.
        place_system_caret(hwnd);
    }
    // Here for the same reason: every move of the active cell ends in a repaint.
    crate::uia::tell(hwnd);
}

// --- the welcome screen ---
//
// The third pane, and the smallest — no document, viewport, history, scrolling or save — with the
// four things the others have: a refresh, a frame taking an `HDC`, a hit test and a keymap.

/// Whether this window is showing the welcome screen rather than a document.
fn is_welcome(hwnd: HWND) -> bool {
    with_pane(hwnd, |pane| matches!(pane, Pane::Welcome(_))).unwrap_or(false)
}

/// Run `f` with the welcome screen's state, or `None` when the window is showing a document.
fn with_welcome<T>(hwnd: HWND, f: impl FnOnce(&mut Welcome) -> T) -> Option<T> {
    with_pane(hwnd, |pane| pane.welcome_mut().map(f)).flatten()
}

/// The welcome screen's [`refresh`]: re-measure, retitle, repaint. The scrollbars are flattened,
/// since a window that was a spreadsheet still has its thumbs.
fn welcome_refresh(hwnd: HWND) {
    let rect = gdi::client_rect(hwnd);
    // SAFETY: `hwnd` is this window's.
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    with_welcome(hwnd, |state| {
        state.relayout(
            f64::from(rect.right - rect.left),
            f64::from(rect.bottom - rect.top),
            dpi,
        );
    });
    let flat = SCROLLINFO {
        cbSize: u32::try_from(std::mem::size_of::<SCROLLINFO>()).expect("small"),
        fMask: SCROLLINFO_MASK(SIF_RANGE.0 | SIF_PAGE.0 | SIF_POS.0),
        nMin: 0,
        nMax: 0,
        nPage: 1,
        nPos: 0,
        nTrackPos: 0,
    };
    let title = with_pane(hwnd, |pane| pane.title());
    // SAFETY: `flat` and `wide` are locals that outlive the calls they are read by.
    unsafe {
        SetScrollInfo(hwnd, SB_VERT, &raw const flat, true);
        SetScrollInfo(hwnd, SB_HORZ, &raw const flat, true);
        if let Some(title) = title
            && window_text(hwnd) != title
        {
            let wide = gdi::wide(&title);
            let _ = SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// One frame of the welcome screen. Takes an `HDC` and the state and nothing about the window,
/// which is what makes [`render`] a second caller rather than a second drawing path.
fn draw_welcome_frame(dc: HDC, state: &Welcome) {
    welcome::paint(
        dc,
        &state.page,
        &welcome::Frame {
            theme: state.theme,
            face: face(),
            hover: state.hover,
            pressed: state.pressed,
            focus: state.focus,
        },
    );
}

/// The pointer moved over the welcome screen: which card it is on, repainted only when that
/// changed.
fn welcome_mouse_move(hwnd: HWND, x: f64, y: f64) {
    let moved = with_welcome(hwnd, |state| {
        let hover = state.page.hit(x, y);
        let moved = hover != state.hover;
        state.hover = hover;
        moved
    });
    if moved == Some(true) {
        // SAFETY: the borrow above is released.
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}

/// A press on a card. It is *held*, not run — [`welcome_button_up`] acts on release, so moving
/// off the card before letting go takes it back, which is what every button on this platform
/// does and what the text pane's format strip already does here.
fn welcome_button_down(hwnd: HWND, x: f64, y: f64) {
    with_welcome(hwnd, |state| {
        let hit = state.page.hit(x, y);
        state.hover = hit;
        state.pressed = hit;
        // A click also moves the keyboard's focus onto the card, so Enter afterwards repeats
        // what the pointer just did rather than whatever was focused before.
        if let Some(at) = hit {
            state.focus = at;
        }
    });
    // SAFETY: the borrow is released. Both of these dispatch.
    unsafe {
        let _ = SetCapture(hwnd);
        let _ = SetFocus(Some(hwnd));
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn welcome_button_up(hwnd: HWND) {
    // Released before the verb runs: two of the three open a nested message loop (a file dialog, a
    // close question).
    let pressed = with_welcome(hwnd, |state| {
        state.pressed.take().filter(|at| state.hover == Some(*at))
    })
    .flatten();
    // SAFETY: the borrow above is released.
    unsafe {
        let _ = ReleaseCapture();
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    if let Some(at) = pressed {
        do_command(hwnd, welcome::Choice::all()[at].command());
    }
}

/// The welcome screen's keyboard: step through the cards and run one. Tab is Down and Shift+Tab
/// Up, the convention for buttons with no dialog manager; `false` hands the key to
/// `DefWindowProcW`, so Alt+F4 and the menu bar's Alt work.
fn welcome_key(hwnd: HWND, vk: u32) -> bool {
    use crate::sheet::keymap::Key;

    let mods = mods();
    if let Some(command) = menu::accelerator(keymap::key_for(vk), mods) {
        do_command(hwnd, command);
        return true;
    }
    let step = match keymap::key_for(vk) {
        Key::Up => -1,
        Key::Tab if mods.shift => -1,
        Key::Down | Key::Tab => 1,
        Key::Return => {
            let focus = with_welcome(hwnd, |state| state.focus);
            if let Some(at) = focus {
                do_command(hwnd, welcome::Choice::all()[at].command());
            }
            return true;
        }
        _ => return false,
    };
    // SAFETY: one borrow; nothing inside dispatches.
    unsafe {
        with_welcome(hwnd, |state| {
            state.focus = welcome::step(state.focus, step);
            // The keyboard owns the highlight while it is being used: a hover left over from
            // wherever the pointer happens to be resting would draw a second card as lit.
            state.hover = None;
        });
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    true
}

// --- the text pane ---
//
// The word processor's pane, in the grid's shape: a refresh rebuilding everything derived, a frame
// taking an `HDC` and no `HWND`, and handlers borrowing the state for one message — two documents
// in one window, not two programs in one binary.

/// Whether this window shows a document rather than a spreadsheet — asked at the top of each
/// shared handler, since most messages are one pane's.
fn is_text(hwnd: HWND) -> bool {
    with_pane(hwnd, |pane| matches!(pane, Pane::Text(_))).unwrap_or(false)
}

/// Show the system caret at [`Text::caret_geometry`], creating it first: `CreateCaret` again
/// rather than only `SetCaretPos`, since a heading's caret is taller and recreating sets either
/// size. Windows blinks it at the user's `GetCaretBlinkTime`, which is why a system caret is worth
/// having; recreating resets the blink phase each keystroke, as every editor's caret does.
fn place_system_caret(hwnd: HWND) {
    let geometry = with_text(hwnd, |text| text.caret_geometry()).flatten();
    let Some((x, y, width, height)) = geometry else {
        return;
    };
    // SAFETY: `CreateCaret`, `SetCaretPos` and `ShowCaret` are user32's caret API — one per
    // thread, paired with `DestroyCaret` in `WM_KILLFOCUS` — and none of them runs a nested
    // message loop.
    unsafe {
        let _ = CreateCaret(hwnd, None, width, height);
        let _ = SetCaretPos(x, y);
        let _ = ShowCaret(Some(hwnd));
    }
}

/// The text pane's [`refresh`]: rebuild the bands, re-measure the document, follow the caret.
fn text_refresh(hwnd: HWND) {
    let rect = gdi::client_rect(hwnd);
    // SAFETY: `hwnd` is this window's.
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    with_text(hwnd, |text| {
        text.reconsider_spelling();
        text.relayout(
            f64::from(rect.right - rect.left),
            f64::from(rect.bottom - rect.top),
            dpi,
        );
        text.reveal();
        text_scrollbars(hwnd, text);
    });
    let title = with_pane(hwnd, |pane| pane.title());
    // SAFETY: `wide` is a NUL-terminated local that outlives the call.
    unsafe {
        if let Some(title) = title
            && window_text(hwnd) != title
        {
            let wide = gdi::wide(&title);
            let _ = SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    // Called from every motion and edit: `CreateCaret` with no change is documented as harmless,
    // and cheap next to a repaint.
    place_system_caret(hwnd);
}

/// The scrollbars over the pages, in **pixels** where the grid's are tracks: a page is as tall as
/// it is drawn. The horizontal one covers a page zoomed wider than the window.
fn text_scrollbars(hwnd: HWND, text: &Text) {
    let shown = text.shown();
    let (width, height) = shown.strip().size();
    let body = text.page.body();
    let info = |max: f64, page: f64, pos: f64| SCROLLINFO {
        cbSize: u32::try_from(std::mem::size_of::<SCROLLINFO>()).expect("small"),
        fMask: SCROLLINFO_MASK(SIF_RANGE.0 | SIF_PAGE.0 | SIF_POS.0),
        nMin: 0,
        nMax: max.round() as i32,
        nPage: page.max(1.0).round() as u32,
        nPos: pos.round() as i32,
        nTrackPos: 0,
    };
    let down = info(height, body.h, text.page.scroll);
    let across = info(width, body.w, text.scroll_x);
    after_borrow(move || {
        // SAFETY: both infos are fully initialised locals read for the length of the call.
        unsafe {
            SetScrollInfo(hwnd, SB_VERT, &raw const down, true);
            SetScrollInfo(hwnd, SB_HORZ, &raw const across, true);
        }
    });
}

/// Move the view by a number of pixels down, or across, clamped to the pages.
fn text_scroll_by(hwnd: HWND, delta: f64, vertical: bool) {
    // SAFETY: one borrow; nothing inside dispatches.
    unsafe {
        with_text(hwnd, |text| {
            let before = (text.scroll_x, text.page.scroll);
            if vertical {
                text.page.scroll += delta;
            } else {
                text.scroll_x += delta;
            }
            text.clamp_scroll();
            if before != (text.scroll_x, text.page.scroll) {
                text_scrollbars(hwnd, text);
            }
        });
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    place_system_caret(hwnd);
}

/// One scrollbar message on the pages.
fn text_scroll(hwnd: HWND, wparam: WPARAM, vertical: bool) {
    let code = (wparam.0 & 0xffff) as i32;
    let thumb = ((wparam.0 >> 16) & 0xffff) as i32;
    let Some((at, page)) = with_text(hwnd, |text| {
        let body = text.page.body();
        if vertical {
            (text.page.scroll, body.h)
        } else {
            (text.scroll_x, body.w)
        }
    }) else {
        return;
    };
    let line = scale(LINE_STEP, dpi_of(hwnd));
    let delta = match scroll_code(code) {
        SB_LINEUP => -line,
        SB_LINEDOWN => line,
        SB_PAGEUP => -page,
        SB_PAGEDOWN => page,
        SB_TOP => -at,
        SB_BOTTOM => f64::MAX / 4.0,
        // Dragging reports an absolute position rather than a delta, and both codes are handled
        // so the view follows the thumb live instead of jumping on release.
        SB_THUMBPOSITION | SB_THUMBTRACK => f64::from(thumb) - at,
        _ => return,
    };
    text_scroll_by(hwnd, delta, vertical);
}

/// How far one line of the wheel or a scrollbar arrow moves the pages, in pixels at 100%.
const LINE_STEP: f64 = 20.0;

/// The monitor's DPI for this window.
fn dpi_of(hwnd: HWND) -> u32 {
    // SAFETY: `hwnd` is this window's.
    unsafe { GetDpiForWindow(hwnd) }.max(96)
}

/// The wheel over the pages: the user's own `SPI_GETWHEELSCROLLLINES`; with Ctrl, a zoom step
/// about the caret.
fn text_wheel(hwnd: HWND, notches: f64, lines: u32) {
    if mods().ctrl {
        if notches != 0.0 {
            text_zoom(hwnd, |zoom| {
                grind_print::strip::zoom_step(zoom, notches > 0.0)
            });
        }
        return;
    }
    let Some(page) = with_text(hwnd, |text| text.page.body().h) else {
        return;
    };
    // Zero means "do not scroll", which is a real setting; `WHEEL_PAGESCROLL` means a screenful.
    let step = match lines {
        0 => return,
        u32::MAX => page,
        n => f64::from(n) * scale(LINE_STEP, dpi_of(hwnd)),
    };
    text_scroll_by(hwnd, -notches * step, true);
}

/// Set the zoom from what it is now: a step, a fit, 100%.
fn text_zoom(hwnd: HWND, to: impl FnOnce(f64) -> f64) {
    // SAFETY: one borrow; setting the zoom sets pages and dispatches nothing.
    unsafe {
        with_text(hwnd, |text| {
            let zoom = to(text.zoom);
            text.set_zoom(zoom);
            text_scrollbars(hwnd, text);
        });
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    place_system_caret(hwnd);
}

/// One keystroke in the text pane. `false` hands it back to `DefWindowProc`.
fn text_key(hwnd: HWND, vk: u32) -> bool {
    let key = keymap::key_for(vk);
    let mods = mods();
    // Verbs first, so that Ctrl+S is Save rather than whatever `S` would otherwise be — the same
    // order `sheet/state.rs` uses, and the same table.
    if let Some(command) = menu::accelerator(key, mods) {
        do_command(hwnd, command);
        return true;
    }
    // F5 and Ctrl+G are the grid's own way into `Command::GoTo` (`sheet/keymap.rs`'s
    // `Action::GoTo`) rather than the accelerator table's, so this pane matches them the same way
    // instead of teaching `menu::accelerator` a second spelling for one command.
    if (key == keymap::Key::F5 && !mods.ctrl) || (key == keymap::Key::Char('G') && mods.ctrl) {
        text_go_to(hwnd);
        return true;
    }
    if key == keymap::Key::Escape
        && with_text(hwnd, |text| {
            let had = text.banner.is_some();
            text.say(None);
            had
        }) == Some(true)
    {
        refresh(hwnd);
        return true;
    }
    let Some(action) = text::keymap::action_for(key, mods) else {
        return false;
    };
    match action {
        text::keymap::Action::Edit(Intent::Move { motion, extend }) => {
            // SAFETY: one borrow; every answer inside is the core's, and none of them dispatches.
            unsafe {
                with_text(hwnd, |text| {
                    text.navigate(motion, extend);
                    // A moving caret is a visible caret: blinking it off under the user's finger
                    // is the one thing a caret must never do.
                    text.caret_on = true;
                    text_scrollbars(hwnd, text);
                });
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        text::keymap::Action::SelectAll => {
            // SAFETY: one borrow; nothing inside dispatches.
            unsafe {
                with_text(hwnd, |text| {
                    text.editor.select_all(&text.app);
                    text.reveal();
                });
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        text::keymap::Action::Edit(Intent::Erase { unit, forward }) => {
            text_erase(hwnd, unit, forward);
        }
        text::keymap::Action::Edit(Intent::Split) => text_split(hwnd),
        text::keymap::Action::Edit(Intent::PageBreak) => text_page_break(hwnd),
        text::keymap::Action::Edit(Intent::Tab { back }) => text_indent(hwnd, back),
    }
    true
}

/// A character, after the layout, the IME and any surrogate pair (`typed_char`). Escape (`\u{1b}`)
/// and Enter (`\r`) arrive too, since `TranslateMessage` makes a `WM_CHAR` for both; Return and
/// Backspace are handled as keys.
fn text_char(hwnd: HWND, c: char) -> bool {
    let m = mods();
    if m.ctrl || m.alt || c.is_control() {
        return false;
    }
    text_type(hwnd, &c.to_string());
    true
}

/// Type through `App::type_markdown`, so `**bold**` is read as it is typed — a character, or
/// what an IME commits, which takes its composition out first and replaces a selection.
fn text_type(hwnd: HWND, typed: &str) {
    text_edit(hwnd, |editor, app| editor.type_text(app, typed));
}

/// Backspace and Delete: a selection, or as far as `unit` goes — by a character, at a block's
/// edge the break between two blocks.
fn text_erase(hwnd: HWND, unit: Unit, forward: bool) {
    with_text(hwnd, |text| {
        let shown = text.shown();
        let result = text.editor.erase(&text.app, shown.set(), unit, forward);
        text.edited(result);
    });
    refresh(hwnd);
}

/// The Return key: one block becomes two, and the caret goes to the front of the second.
fn text_split(hwnd: HWND) {
    text_edit(hwnd, Editor::split);
}

/// Ctrl+Enter: the split Return makes, the second block starting a page (`App::break_page`).
fn text_page_break(hwnd: HWND) {
    text_edit(hwnd, Editor::break_page);
}

/// One edit through the editor, its refusal on the banner.
fn text_edit(hwnd: HWND, edit: impl FnOnce(&mut Editor, &grind_text::App) -> Result<(), String>) {
    with_text(hwnd, |text| {
        let result = edit(&mut text.editor, &text.app);
        text.edited(result);
    });
    refresh(hwnd);
}

/// Erase whatever is selected, leaving the caret where it was; `true` when there was something.
fn text_drop_selection(text: &mut Text) -> bool {
    match text.editor.drop_selection(&text.app) {
        Ok(dropped) => {
            if dropped {
                text.say(None);
            }
            dropped
        }
        Err(error) => {
            text.say(Some(error));
            false
        }
    }
}

/// A press of the left button: the format strip first, since it sits over the document and a click
/// on chrome must not move the caret underneath; anywhere else the caret goes to the pointer, and
/// dragging extends.
fn text_button_down(hwnd: HWND, lparam: LPARAM) {
    let (x, y) = point(lparam);
    let closed = with_text(hwnd, |text| {
        let page = text.page;
        let on = page.banner_h > 0.0
            && crate::sheet::geom::dismiss_in(crate::sheet::geom::card_in(page.banner(), page.dpi))
                .contains(x, y);
        if on {
            text.say(None);
        }
        on
    });
    if closed == Some(true) {
        refresh(hwnd);
        return;
    }
    // The status bar's spelling language.
    if with_text(hwnd, |text| text.page.status_picker().contains(x, y)) == Some(true) {
        text_spelling_language(hwnd);
        return;
    }
    let hit = with_text(hwnd, |text| text_bar_hit(text, x, y)).flatten();
    if let Some(hit) = hit {
        // **Pressed here, done on release**, as every button on this platform does: a press can be
        // taken back by dragging off the control, so a mis-aimed click is not a formatting edit.
        // SAFETY: one borrow; assigning a field dispatches nothing.
        unsafe {
            with_text(hwnd, |text| {
                text.pressed = Some(hit);
                // The pointer is over it by definition, and `button_up` asks whether it still
                // is — a press that arrives before any `WM_MOUSEMOVE` (the window opened under
                // the pointer) would otherwise be released onto a stale `None`.
                text.hover = Some(hit);
            });
            SetCapture(hwnd);
            let _ = SetFocus(Some(hwnd));
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        return;
    }
    text_cancel_composition(hwnd);
    let extend = mods().shift;
    // SAFETY: one borrow; the hit test is arithmetic over a layout and dispatches nothing.
    unsafe {
        with_text(hwnd, |text| {
            if !extend {
                let grip = text.column_at(x, y);
                text.column = grip.map(|grip| (grip, x));
            }
            if text.column.is_some() {
                return;
            }
            if let Some(at) = text.caret_at(x, y) {
                text.place(at, extend);
                text.dragging = true;
                text.caret_on = true;
            }
        });
        // Capture, so that a drag that leaves the window still reports where it went — the same
        // arrangement the grid has, and the reason `button_up` releases it on both panes.
        SetCapture(hwnd);
        let _ = SetFocus(Some(hwnd));
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// A drag in progress. Nothing happens when no button is down: a plain move over a document has
/// to cost nothing, because it arrives on every pixel of travel.
fn text_mouse_move(hwnd: HWND, x: f64, y: f64) {
    let moved = with_text(hwnd, |text| {
        // The strip's hover, repainted only when it *changes*. `WM_MOUSELEAVE` is not needed:
        // the pointer cannot leave the window from inside the strip without passing the rest
        // of it, and any point off a control clears the hover.
        let hover = text_bar_hit(text, x, y);
        let hovered = hover != text.hover;
        text.hover = hover;
        if let Some((mut grip, from)) = text.column {
            grip.follow(text.shown().strip(), x - from);
            text.column = Some((grip, from));
            return true;
        }
        if !text.dragging {
            return hovered;
        }
        match text.caret_at(x, y) {
            Some(at) if at != text.editor.caret => {
                text.place(at, true);
                true
            }
            _ => hovered,
        }
    });
    if moved == Some(true) {
        // SAFETY: the borrow above has been released.
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}

/// A double click selects the word under it — [`grind_text::word::around`], what every shell
/// selects.
fn text_double_click(hwnd: HWND, lparam: LPARAM) {
    let (x, y) = point(lparam);
    // SAFETY: one borrow; nothing inside dispatches.
    unsafe {
        with_text(hwnd, |text| {
            let Some(at) = text.caret_at(x, y) else {
                return;
            };
            text.editor.select_word(&text.app, at);
            text.caret_on = true;
        });
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// A verb in the text pane, exhaustive on [`Command`] like the grid's. The spreadsheet's verbs are
/// no-ops here; the menu bar leaves them out over this pane, so only a stray accelerator reaches
/// them.
fn text_command(hwnd: HWND, command: Command) {
    match command {
        Command::NewSheet => new_document(hwnd, DocumentKind::Spreadsheet),
        Command::NewText => new_document(hwnd, DocumentKind::Text),
        Command::NewFromBudget
        | Command::NewFromExpenses
        | Command::NewFromLetter
        | Command::NewFromMeeting => {
            start_from(hwnd, command.starter().unwrap_or_default());
        }
        Command::Welcome => welcome_screen(hwnd),
        Command::Open => open_document(hwnd),
        Command::Save => {
            save(hwnd);
        }
        Command::SaveAs => {
            save_as(hwnd);
        }
        Command::Exit => {
            // SAFETY: nothing is borrowed, and posting only queues the message.
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        Command::Undo => text_history(hwnd, true),
        Command::Redo => text_history(hwnd, false),
        Command::Cut => text_copy(hwnd, true),
        Command::Copy => text_copy(hwnd, false),
        Command::Paste => text_paste(hwnd),
        // Delete's verb. A selection is erased; with no selection there is nothing to clear,
        // because a document has no cells to empty.
        Command::ClearCells => text_erase(hwnd, Unit::Char, true),
        Command::Bold => text_emphasise(hwnd, markdown::Emphasis::Bold),
        Command::Italic => text_emphasise(hwnd, markdown::Emphasis::Italic),
        Command::Underline => text_emphasise(hwnd, markdown::Emphasis::Underline),
        Command::Strike => text_emphasise(hwnd, markdown::Emphasis::Strike),
        Command::Code => text_emphasise(hwnd, markdown::Emphasis::Code),
        Command::PickFamily => text_pick_family(hwnd),
        Command::PickSize => text_pick_size(hwnd),
        Command::PickColor => text_pick_color(hwnd, false),
        Command::PickHighlight => text_pick_color(hwnd, true),
        Command::ClearFormatting => text_format(hwnd, grind_text::format::Change::Clear),
        Command::Paragraph => text_set_kind(hwnd, &grind_text::BlockKind::Paragraph, None),
        Command::Title => text_set_kind(hwnd, &grind_text::BlockKind::Paragraph, Some("Title")),
        Command::Subtitle => {
            text_set_kind(hwnd, &grind_text::BlockKind::Paragraph, Some("Subtitle"));
        }
        Command::Heading1 => text_set_kind(hwnd, &grind_text::BlockKind::Heading { level: 1 }, None),
        Command::Heading2 => text_set_kind(hwnd, &grind_text::BlockKind::Heading { level: 2 }, None),
        Command::Heading3 => text_set_kind(hwnd, &grind_text::BlockKind::Heading { level: 3 }, None),
        Command::BulletedList => text_set_list(hwnd, false),
        Command::NumberedList => text_set_list(hwnd, true),
        Command::GoTo => text_go_to(hwnd),
        Command::Find => text_find(hwnd),
        Command::FindNext => text_find_step(hwnd, grind_text::find::Towards::Next),
        Command::FindPrevious => text_find_step(hwnd, grind_text::find::Towards::Previous),
        Command::Replace => text_replace(hwnd),
        Command::Outline => text_outline(hwnd),
        Command::FocusMode => text_focus(hwnd),
        Command::BlockKindDialog => text_block_kind_dialog(hwnd),
        Command::InsertPicture => text_insert_picture(hwnd),
        Command::AltText => text_alt_text(hwnd),
        Command::ReplacePicture => text_replace_picture(hwnd),
        Command::InsertTable => text_insert_table(hwnd),
        Command::RepeatHeaderRow => text_header_row(hwnd),
        Command::EqualColumns => {
            let equal = |text: &mut Text| text.app.equal_columns(text.editor.caret.block);
            match with_text(hwnd, equal) {
                Some(Err(error)) => dialog::error(hwnd, &error.to_string()),
                _ => refresh(hwnd),
            }
        }
        Command::MergeCells => text_edit(hwnd, Editor::merge_cells),
        Command::UnmergeCells => text_edit(hwnd, Editor::unmerge_cells),
        Command::InsertRows => {
            text_edit(hwnd, |e, app| e.insert_table_lines(app, Axis::Rows, false));
        }
        Command::InsertRowsBelow => {
            text_edit(hwnd, |e, app| e.insert_table_lines(app, Axis::Rows, true));
        }
        Command::InsertCols => {
            text_edit(hwnd, |e, app| e.insert_table_lines(app, Axis::Columns, false));
        }
        Command::InsertColsRight => {
            text_edit(hwnd, |e, app| e.insert_table_lines(app, Axis::Columns, true));
        }
        Command::DeleteRows => {
            text_edit(hwnd, |e, app| e.delete_table_lines(app, Axis::Rows));
        }
        Command::DeleteCols => {
            text_edit(hwnd, |e, app| e.delete_table_lines(app, Axis::Columns));
        }
        Command::Bookmark => text_bookmark(hwnd),
        Command::InsertFootnote => text_insert_note(hwnd, false),
        Command::InsertEndnote => text_insert_note(hwnd, true),
        Command::EditNote => text_edit_note(hwnd),
        Command::Link => text_link(hwnd),
        Command::RemoveLink => text_unlink(hwnd),
        Command::ParagraphStyle => text_paragraph_style(hwnd),
        Command::ParagraphUp => text_move_paragraphs(hwnd, true),
        Command::ParagraphDown => text_move_paragraphs(hwnd, false),
        Command::ParagraphDelete => text_delete_paragraphs(hwnd),
        Command::ImportMarkdown => text_import_markdown(hwnd),
        Command::ExportMarkdown => text_export_markdown(hwnd),
        Command::ExportPdf => export_pdf(hwnd),
        // A shortcut asks without the menu, which leaves these out of a document without paper.
        command if command.for_paper() && paperless(hwnd) => {}
        Command::PrintPreview => print_preview(hwnd),
        Command::PageSetup => text_page_setup(hwnd),
        Command::NextMisspelling => text_next_misspelling(hwnd),
        Command::PersonalDictionary => personal_dictionary(hwnd),
        Command::ToggleSpelling => text_toggle_spelling(hwnd),
        Command::NextGrammarFinding => text_next_grammar(hwnd),
        Command::ToggleGrammar => text_set_grammar(hwnd, |g| g.check = !g.check),
        Command::GrammarStyle => text_set_grammar(hwnd, |g| g.style = !g.style),
        Command::Print => print(hwnd),
        Command::ShowSource => show_source(hwnd),
        Command::DetailsPane => toggle_details(hwnd),
        Command::CheckDocument => check_document(hwnd),
        Command::ToggleNames => text_toggle_names(hwnd),
        Command::ImportReport => show_import_report(hwnd),
        Command::Properties => show_properties(hwnd),
        Command::Preferences => preferences(hwnd, false),
        Command::Languages => preferences(hwnd, true),
        Command::UserGuide => open_user_guide(hwnd),
        Command::Shortcuts => show_shortcuts(hwnd),
        Command::About => dialog::about(hwnd),
        Command::Licences => dialog::licences(hwnd),
        // The spreadsheet's, and this pane has no answer to any of them: it has no sheets, no
        // cells for `CellRole` to classify, and no formulas to list, explain or read out.
        Command::Recalculate
        | Command::FillDown
        | Command::FillRight
        | Command::CopyValue
        | Command::CopyFormatting
        | Command::PasteFormatting
        | Command::FormulaToValue
        | Command::FillAcross
        | Command::InsertChart
        | Command::InsertBarChart
        | Command::InsertLineChart
        | Command::InsertPieChart
        | Command::InsertAreaChart
        | Command::ChartToBar
        | Command::ChartToLine
        | Command::ChartToPie
        | Command::ChartToArea
        | Command::PreviewChart
        | Command::DeleteChart
        | Command::RestyleChart
        | Command::MoveChart
        | Command::ExportChart
        | Command::WrapText
        | Command::BordersAll
        | Command::BordersNone
        | Command::HideRows
        | Command::ShowRows
        | Command::HideColumns
        | Command::ShowColumns
        | Command::RowHeight
        | Command::FitColumns
        | Command::FitRows
        | Command::FitSheet
        | Command::FitOnOpen
        | Command::KeepFit
        | Command::ColumnWidth
        | Command::Comment
        | Command::ChooseEntry
        | Command::InsertToday
        | Command::PickDate
        | Command::AcceptEntries
        | Command::DataBars
        | Command::LinkCell
        | Command::FollowLink
        | Command::DefineName
        | Command::RenameName
        | Command::InlineName
        | Command::DeleteName
        | Command::DocumentLocale
        | Command::NormalizeLocale
        | Command::FindCalculation
        | Command::TraceDependencies
        | Command::ScratchCalculator
        | Command::Evaluate
        | Command::SheetAdd
        | Command::SheetRename
        | Command::SheetDelete
        | Command::SheetHide
        | Command::SheetShow
        | Command::Freeze
        | Command::PrintRange
        | Command::PrintRepeat
        | Command::SheetNext
        | Command::SheetPrevious
        | Command::FunctionList
        | Command::ExplainFormula
        | Command::ToggleFriendly
        | Command::ToggleFilter
        | Command::SortAscending
        | Command::SortDescending
        | Command::CopyTotal
        | Command::InsertSum
        | Command::InsertCount
        | Command::InsertAverage
        | Command::PasteTransposed
        | Command::PasteAdd
        | Command::PasteSubtract
        | Command::PasteMultiply
        | Command::PasteDivide
        | Command::FormatTable
        | Command::FormatTableTotals
        | Command::AddRule
        | Command::RemoveRule
        | Command::CurrencyEuro
        | Command::CurrencyDollar
        | Command::CurrencyPound
        | Command::CurrencyMore
        | Command::GroupThousands
        // A cell's alignment, fill and number format: a run of text has none of the three.
        | Command::AlignLeft
        | Command::AlignCenter
        | Command::AlignRight
        | Command::IndentLess
        | Command::IndentMore
        | Command::TextRotation
        | Command::PickBackground
        | Command::NumberFormat
        | Command::FewerDecimals
        | Command::MoreDecimals
        // CSV is cells in both directions, so neither means anything here — and `applies_to`
        // keeps both out of this pane's File menu rather than leaving them to be no-ops.
        | Command::ImportCsv
        | Command::ImportCsvWith
        | Command::ExportCsv
        | Command::ToggleFormulas
        | Command::ToggleFindings
        | Command::ToggleRoles => {}
        Command::ZoomIn => text_zoom(hwnd, |zoom| grind_print::strip::zoom_step(zoom, true)),
        Command::ZoomOut => text_zoom(hwnd, |zoom| grind_print::strip::zoom_step(zoom, false)),
        Command::ZoomReset => text_zoom(hwnd, |_| 1.0),
    }
}

/// Whether the document on show is a Markdown one, which has no paper.
fn paperless(hwnd: HWND) -> bool {
    with_text(hwnd, |text| text.app.is_markdown()).unwrap_or(false)
}

/// `doc/view-modes.md`'s name overlay, flipped — `:names`' equivalent for this pane. Menu-only,
/// like the grid's own two, and the menu is rebuilt straight after for the same reason
/// [`toggle_overlay`] rebuilds it.
fn text_toggle_names(hwnd: HWND) {
    with_text(hwnd, |text| text.show_names = !text.show_names);
    build_menu(hwnd);
    refresh(hwnd);
}

/// Go to an address — `p12`, `#intro` or `§2.1.3` — in a modal prompt, since this pane owns no
/// child control for a box; `loc::parse` and `App::resolve_caret` are the calls.
fn text_go_to(hwnd: HWND) {
    let Some(address) = dialog::prompt(
        hwnd,
        tr!("Go To"),
        tr!("Address — p12, #bookmark or §2.1.3:"),
        "",
    ) else {
        return;
    };
    let outcome = with_text(hwnd, |text| {
        text.app.caret_of(&address).map(|caret| {
            text.place(caret, false);
            text.caret_on = true;
        })
    });
    match outcome {
        Some(Err(message)) => dialog::error(hwnd, &message),
        Some(Ok(())) => refresh(hwnd),
        None => {}
    }
}

/// File ▸ Page Setup… — the paper, how it lies and the margins, in words (`a5 landscape 15mm`),
/// the page as it is offered to edit.
fn text_page_setup(hwnd: HWND) {
    let Some(page) = with_text(hwnd, |text| text.app.page().unwrap_or_default()) else {
        return;
    };
    let Some(words) = dialog::prompt(
        hwnd,
        tr!("Page Setup"),
        tr!("Paper, orientation and margins — e.g. a5 landscape 15mm:"),
        &page.words(),
    ) else {
        return;
    };
    let page = match page.set_up(&words) {
        Ok(page) => page,
        Err(why) => return dialog::error(hwnd, &why),
    };
    let outcome = with_text(hwnd, |text| text.app.set_page(page));
    match outcome {
        Some(Err(error)) => dialog::error(hwnd, &error.to_string()),
        Some(Ok(())) => refresh(hwnd),
        None => {}
    }
}

/// Edit ▸ Find… over the page — ask for a word, then select the first occurrence at or after the
/// caret. The prompt runs a nested loop, so the word is read in one borrow and the search is a
/// second (decision 7). Case is ignored (`grind_text::find`).
fn text_find(hwnd: HWND) {
    let Some(offered) = with_text(hwnd, |text| text.needle.clone()) else {
        return;
    };
    let Some(needle) = dialog::prompt(hwnd, tr!("Find"), tr!("Find in the document:"), &offered)
    else {
        return;
    };
    if needle.is_empty() {
        return;
    }
    with_text(hwnd, |text| text.needle = needle);
    text_find_step(hwnd, grind_text::find::Towards::Here);
}

/// F3 / Shift+F3, and Find…'s landing: the occurrences are asked for again each time, and the next
/// is selected so typing replaces it.
fn text_find_step(hwnd: HWND, towards: grind_text::find::Towards) {
    use grind_text::find;
    let asked = with_text(hwnd, |text| {
        if text.needle.is_empty() {
            return false;
        }
        let hits = find::hits(&text.app, &text.needle);
        // From the selection's start when there is one — usually the last hit — and the
        // caret otherwise.
        let (at, _) = grind_text::caret::ordered(text.editor.anchor, text.editor.caret);
        let said = match find::step(&hits, at, towards) {
            Some(index) => {
                let from = hits[index];
                text.place(from, false);
                text.place(find::end_of(from, &text.needle), true);
                text.caret_on = true;
                notice::text_found(index, hits.len(), &text.needle)
            }
            None => notice::text_not_found(&text.needle),
        };
        text.say(Some(said));
        true
    });
    match asked {
        // Nothing searched for yet: F3 means "find", which is where the word comes from.
        Some(false) => text_find(hwnd),
        Some(true) => text_refresh(hwnd),
        None => {}
    }
}

/// Edit ▸ Replace… — what, then with what, then `App::replace` over the whole document in one
/// undo step. Two prompts, as the grid's is; neither is asked with anything borrowed. Exact in
/// case, since it writes: only finding is lenient.
fn text_replace(hwnd: HWND) {
    let Some(offered) = with_text(hwnd, |text| text.needle.clone()) else {
        return;
    };
    let Some(what) = dialog::prompt(hwnd, tr!("Replace"), tr!("Replace what:"), &offered) else {
        return;
    };
    if what.is_empty() {
        return;
    }
    let Some(with) = dialog::prompt(
        hwnd,
        tr!("Replace"),
        &tr!("Replace “{what}” with:", what = what),
        "",
    ) else {
        return;
    };
    with_text(hwnd, |text| {
        let said = match text.app.replace(&what, &with) {
            Ok(blocks) => notice::text_replaced(blocks, &what),
            Err(error) => error.to_string(),
        };
        text.needle = what;
        text.say(Some(said));
    });
    text_refresh(hwnd);
}

/// The outline dialog: every heading, indented by its depth, each a jump — straight to the block
/// index, rather than round-tripping the `§2.1.3` address through `loc::parse`. Move Up and Move
/// Down move the chosen heading's section (`Editor::move_section`) and open it again there.
fn text_outline(hwnd: HWND) {
    let mut initial = 0;
    let block = loop {
        let headings = with_text(hwnd, |text| text.app.outline()).unwrap_or_default();
        if headings.is_empty() {
            dialog::error(hwnd, tr!("This document has no headings."));
            return;
        }
        let items: Vec<String> = headings
            .iter()
            .map(|heading| {
                let indent = "    ".repeat(heading.path.len().saturating_sub(1));
                format!("{indent}{}  {}", heading.address(), heading.text)
            })
            .collect();
        match dialog::choose_or_move(hwnd, tr!("Outline"), &items, initial, true) {
            Some(dialog::Chosen::Row(row)) => match headings.get(row) {
                Some(heading) => break heading.index,
                None => return,
            },
            Some(dialog::Chosen::Move(row, down)) => {
                let Some(block) = headings.get(row).map(|h| h.index) else {
                    return;
                };
                with_text(hwnd, |text| text.place(Caret { block, offset: 0 }, false));
                text_edit(hwnd, |editor, app| editor.move_section(app, !down));
                let at = with_text(hwnd, |text| text.editor.caret.block).unwrap_or(block);
                initial = with_text(hwnd, |text| text.app.outline())
                    .unwrap_or_default()
                    .iter()
                    .position(|h| h.index == at)
                    .unwrap_or(0);
            }
            None => return,
        }
    };
    with_text(hwnd, |text| {
        text.place(Caret { block, offset: 0 }, false);
        text.caret_on = true;
    });
    refresh(hwnd);
}

/// The emphases [`text::draw::Frame::format`] reports, in its order.
const STRIP_BUTTONS: [markdown::Emphasis; 5] = [
    markdown::Emphasis::Bold,
    markdown::Emphasis::Italic,
    markdown::Emphasis::Underline,
    markdown::Emphasis::Strike,
    markdown::Emphasis::Code,
];

/// The style a toggle reads before it draws, and what every control changes:
/// `grind_text::format::here` — the selection's agreed style, or with nothing selected what the
/// next character would carry.
fn text_style_here(text: &Text) -> grind_text::CharStyle {
    let selection = text.has_selection().then(|| text.range());
    grind_text::format::here(
        &text.app,
        selection,
        text.editor.caret,
        text.editor.resume.as_ref(),
    )
}

/// Which of the five emphases the bar draws pressed in, for [`text::draw::paint`].
fn format_state(text: &Text) -> [bool; 5] {
    let style = text_style_here(text);
    STRIP_BUTTONS.map(|emphasis| grind_text::format::has(&style, emphasis))
}

/// Toggle one emphasis across the selection — the strip, Ctrl+B/I/U and the Format menu all
/// converge here: on across it, or off when every character has it (`Change::toggle`).
fn text_emphasise(hwnd: HWND, emphasis: markdown::Emphasis) {
    let style = with_text(hwnd, |text| text_style_here(text)).unwrap_or_default();
    text_format(hwnd, grind_text::format::Change::toggle(emphasis, &style));
}

/// Apply a format change over the selection — or, with nothing selected, hold it for the next
/// character typed (`Text::resume`): Bold, then type, is bold. `grind_text::format::apply` is the
/// rule.
fn text_format(hwnd: HWND, change: grind_text::format::Change) {
    with_text(hwnd, |text| {
        let selection = text.has_selection().then(|| text.range());
        let landed = grind_text::format::apply(
            &text.app,
            selection,
            text.editor.caret,
            text.editor.resume.as_ref(),
            &change,
        );
        match landed {
            Ok(grind_text::format::Landed::Written) => text.say(None),
            Ok(grind_text::format::Landed::Pending(style)) => {
                text.editor.resume = Some(style);
                text.say(None);
            }
            Err(error) => text.say(Some(error.to_string())),
        }
    });
    refresh(hwnd);
}

/// The families the picker offers — curated, not enumerated from the system (a named gap in
/// `doc/windows-shell.md`). A document's own family is added when it is not in the list, so a
/// document written elsewhere shows what it chose.
const FONT_CHOICES: [&str; 8] = [
    "Segoe UI",
    "Calibri",
    "Arial",
    "Times New Roman",
    "Georgia",
    "Verdana",
    "Consolas",
    "Courier New",
];

/// *Font* — `dialog::choose` over [`FONT_CHOICES`], [`grind_text::format::DEFAULT`] first.
fn text_pick_family(hwnd: HWND) {
    let style = with_text(hwnd, |text| text_style_here(text)).unwrap_or_default();
    let mut items: Vec<String> = std::iter::once(said(grind_text::format::DEFAULT).to_owned())
        .chain(FONT_CHOICES.iter().map(|name| (*name).to_owned()))
        .collect();
    if let Some(current) = style.font_family.as_deref()
        && !items.iter().any(|item| item == current)
    {
        items.insert(1, current.to_owned());
    }
    let initial = style
        .font_family
        .as_deref()
        .and_then(|current| items.iter().position(|item| item == current))
        .unwrap_or(0);
    let Some(choice) = dialog::choose(hwnd, tr!("Font"), &items, initial) else {
        return;
    };
    let value = (choice != 0).then(|| items[choice].clone());
    text_format(hwnd, grind_text::format::Change::Family(value));
}

/// *Size* — `dialog::choose` over [`grind_text::format::sizes`], the same ladder
/// `grind-text-gtk`'s drop-down offers.
fn text_pick_size(hwnd: HWND) {
    let style = with_text(hwnd, |text| text_style_here(text)).unwrap_or_default();
    let items = grind_text::format::sizes(style.font_size.as_deref());
    let initial = style
        .font_size
        .as_deref()
        .and_then(|current| items.iter().position(|item| item == current))
        .unwrap_or(0);
    let Some(choice) = dialog::choose(hwnd, tr!("Font Size"), &items, initial) else {
        return;
    };
    let value = (choice != 0).then(|| items[choice].clone());
    text_format(hwnd, grind_text::format::Change::Size(value));
}

/// Either swatch — `grind_core::style::PALETTE` as the choices, *Automatic* first, over the same
/// `dialog::choose` popup a colour name is one row of.
fn text_pick_color(hwnd: HWND, highlight: bool) {
    let style = with_text(hwnd, |text| text_style_here(text)).unwrap_or_default();
    let current = if highlight {
        style.background
    } else {
        style.color
    };
    let items = crate::strip::colour_choices();
    let initial = crate::strip::colour_row(current.as_deref());
    let title = if highlight {
        tr!("Highlight")
    } else {
        tr!("Text Colour")
    };
    let Some(choice) = dialog::choose(hwnd, title, &items, initial) else {
        return;
    };
    let value = (choice != 0).then(|| grind_core::style::PALETTE[choice - 1].1.to_owned());
    let change = if highlight {
        grind_text::format::Change::Highlight(value)
    } else {
        grind_text::format::Change::Color(value)
    };
    text_format(hwnd, change);
}

/// Turn every block the selection touches into this kind, wearing this named paragraph style
/// (`App::set_kinds`).
fn text_set_kind(hwnd: HWND, kind: &grind_text::BlockKind, style: Option<&str>) {
    with_text(hwnd, |text| {
        let done = text.app.set_kinds(touched(text), kind, style);
        text.say(done.err().map(|error| error.to_string()));
    });
    refresh(hwnd);
}

/// The blocks the selection touches, or the caret's.
fn touched(text: &Text) -> std::ops::Range<usize> {
    let caret = text.editor.caret;
    let (from, to) = text.editor.selection().unwrap_or((caret, caret));
    from.block..to.block + 1
}

/// Make a list of the blocks the selection touches, or switch the one they are in.
fn text_set_list(hwnd: HWND, numbered: bool) {
    with_text(hwnd, |text| {
        let done = text.app.set_list(touched(text), numbered);
        text.say(done.err().map(|error| error.to_string()));
    });
    refresh(hwnd);
}

/// Tab or Shift+Tab: nest a list item, un-nest one, or start one at a block's front
/// (`grind_text::indent_kind`); a literal tab mid-sentence. Shift+Tab with nothing to un-nest
/// types nothing.
fn text_indent(hwnd: HWND, back: bool) {
    text_edit(hwnd, |editor, app| editor.tab(app, back));
}

/// How many list levels the block-kind chooser offers. Every kind is listed rather than a key per
/// depth — headings past level 3 and lists with depths — in the `LISTBOX` `text_outline` opens.
/// Six heading levels, four list depths and Paragraph are the authoring ceiling.
const OFFERED_LIST_LEVELS: u32 = 4;

fn text_block_kind_dialog(hwnd: HWND) {
    let mut kinds = vec![grind_text::BlockKind::Paragraph];
    kinds.extend((1..=6).map(|level| grind_text::BlockKind::Heading { level }));
    for numbered in [false, true] {
        kinds.extend(
            (1..=OFFERED_LIST_LEVELS)
                .map(|depth| grind_text::BlockKind::ListItem { depth, numbered }),
        );
    }
    let items: Vec<String> = kinds
        .iter()
        .map(|kind| match kind {
            grind_text::BlockKind::Paragraph => tr!("Paragraph").to_owned(),
            grind_text::BlockKind::Heading { level } => tr!("Heading {level}", level = level),
            grind_text::BlockKind::ListItem { depth, numbered } => {
                grind_text::BlockKind::item_name(*depth, *numbered)
            }
        })
        .collect();
    let Some(choice) = dialog::choose(hwnd, tr!("Block Kind"), &items, 0) else {
        return;
    };
    let Some(kind) = kinds.get(choice) else {
        return;
    };
    text_set_kind(hwnd, kind, None);
}

/// Insert a picture — a file dialog, then `App::insert_image`, in a paragraph of its own: an empty
/// block as it stands, else a fresh paragraph after it, since a picture mid-sentence draws as the
/// placeholder character.
fn text_insert_picture(hwnd: HWND) {
    let Some(path) = dialog::open_image_path(hwnd) else {
        return;
    };
    insert_picture_from(hwnd, &path);
}

/// Put the picture at `path` in below the caret's paragraph and the caret past it.
fn insert_picture_from(hwnd: HWND, path: &Path) {
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(error) => {
            dialog::error(
                hwnd,
                &tr!(
                    "Could not read {file}: {error}",
                    file = path.display(),
                    error = error
                ),
            );
            return;
        }
    };
    let mime = match grind_text::picture::known(&data) {
        Ok(mime) => mime,
        Err(why) => return dialog::error(hwnd, &why.to_string()),
    };
    let outcome = with_text(hwnd, |text| {
        text.app.link_picture(text.path.as_deref(), path, &data);
        grind_text::picture::insert_below(&text.app, text.editor.caret.block, mime, data)
            .map_err(|error| error.to_string())
    });
    match outcome {
        // Past the picture, which is one caret position — so the next thing typed is a caption
        // rather than text wrapped around a frame nothing lays out yet.
        Some(Ok(at)) => {
            with_text(hwnd, |text| {
                text.place(
                    Caret {
                        block: at,
                        offset: 1,
                    },
                    false,
                );
                text.caret_on = true;
            });
            refresh(hwnd);
        }
        Some(Err(message)) => dialog::error(hwnd, &message),
        None => {}
    }
}

/// The picture beside the caret and where it is (`grind_text::picture::at`).
fn picture_here(hwnd: HWND) -> Option<(Caret, grind_text::ImageView)> {
    with_text(hwnd, |text| {
        let block = text.editor.caret.block;
        let viewport = text.app.get_viewport(block..block + 1);
        let (offset, image) =
            grind_text::picture::at(viewport.get(block)?, text.editor.caret.offset)?;
        Some((Caret { block, offset }, image.clone()))
    })
    .flatten()
}

/// Format ▸ Replace Picture… — a file picked for the picture beside the caret, which keeps its
/// width and its alternative text (`App::replace_image`). Picker first, borrow second.
fn text_replace_picture(hwnd: HWND) {
    let Some((at, image)) = picture_here(hwnd) else {
        with_text(hwnd, |text| {
            text.say(Some(
                tr!("Put the caret beside a picture first.").to_owned(),
            ));
        });
        refresh(hwnd);
        return;
    };
    let Some(path) = dialog::open_image_path(hwnd) else {
        return;
    };
    let data = match std::fs::read(&path) {
        Ok(data) => data,
        Err(error) => {
            dialog::error(
                hwnd,
                &tr!(
                    "Could not read {file}: {error}",
                    file = path.display(),
                    error = error
                ),
            );
            return;
        }
    };
    let mime = match grind_text::picture::known(&data) {
        Ok(mime) => mime,
        Err(why) => return dialog::error(hwnd, &why.to_string()),
    };
    let outcome = with_text(hwnd, |text| {
        text.app.link_picture(text.path.as_deref(), &path, &data);
        let done = text.app.replace_image(at, mime.to_owned(), data);
        // Alt text that said what the old picture showed may not say what this one does.
        if done.is_ok() && image.title.is_some() {
            text.say(Some(
                tr!("Picture replaced; its alt text was kept. Format ▸ Picture Alt Text… changes it.")
                    .to_owned(),
            ));
        }
        done
    });
    match outcome {
        Some(Err(error)) => dialog::error(hwnd, &error.to_string()),
        Some(Ok(())) => refresh(hwnd),
        None => {}
    }
}

/// Format ▸ Picture Alt Text… — the picture beside the caret (`grind_text::picture::at`), its
/// alternative text asked for in `dialog::alt_text`, written by `picture::set_alt`. Read first,
/// dialog second, write third: the dialog runs a nested message loop (decision 7).
fn text_alt_text(hwnd: HWND) {
    let Some((at, image)) = picture_here(hwnd) else {
        with_text(hwnd, |text| {
            text.say(Some(
                tr!("Put the caret beside a picture first.").to_owned(),
            ));
        });
        refresh(hwnd);
        return;
    };
    let Some((title, description)) = dialog::alt_text(
        hwnd,
        &image.data,
        image.title.as_deref().unwrap_or(""),
        image.description.as_deref().unwrap_or(""),
    ) else {
        return;
    };
    let outcome = with_text(hwnd, |text| {
        let done = grind_text::picture::set_alt(&text.app, at, &title, &description);
        if done.is_ok() {
            text.say(Some(if title.trim().is_empty() {
                tr!("The picture has no alt text.").to_owned()
            } else {
                tr!("Alt text saved.").to_owned()
            }));
        }
        done
    });
    match outcome {
        Some(Err(error)) => dialog::error(hwnd, &error.to_string()),
        Some(Ok(())) => refresh(hwnd),
        None => {}
    }
}

/// Insert ▸ Table… — one prompt for the size (`3x4`, `grind_text::table::parse_size`), then
/// the table below the caret's block, the caret on its first cell. Prompt first, borrow second:
/// the dialog runs a nested message loop (decision 7).
fn text_insert_table(hwnd: HWND) {
    let Some(answer) = dialog::prompt(
        hwnd,
        tr!("Insert Table"),
        tr!("Size — rows × columns:"),
        "3x3",
    ) else {
        return;
    };
    let Some((rows, columns)) = grind_text::table::parse_size(&answer) else {
        return dialog::error(
            hwnd,
            tr!("A table size looks like 3x4 — rows, then columns."),
        );
    };
    let outcome = with_text(hwnd, |text| {
        grind_text::table::insert_below(&text.app, text.editor.caret.block, rows, columns).map(
            |at| {
                text.place(
                    Caret {
                        block: at,
                        offset: 0,
                    },
                    false,
                );
                text.caret_on = true;
            },
        )
    });
    match outcome {
        Some(Err(error)) => dialog::error(hwnd, &error.to_string()),
        Some(Ok(())) => refresh(hwnd),
        None => {}
    }
}

/// Format ▸ Repeat Header Row, on the table at the caret.
fn text_header_row(hwnd: HWND) {
    let outcome = with_text(hwnd, |text| {
        grind_text::table::toggle_header_row(&text.app, text.editor.caret.block)
            .map(|said| text.say(Some(said.to_owned())))
    });
    match outcome {
        Some(Err(error)) => dialog::error(hwnd, &error.to_string()),
        Some(Ok(())) => refresh(hwnd),
        None => {}
    }
}

/// The selection, or the caret twice.
fn text_span(text: &Text) -> (Caret, Caret) {
    if text.has_selection() {
        text.range()
    } else {
        (text.editor.caret, text.editor.caret)
    }
}

/// Insert ▸ Link… (Ctrl+K) — an address, with the one already there filled in, then
/// `App::link_here`. Emptying the address of a link removes it.
fn text_link(hwnd: HWND) {
    let Some((span, href)) = with_text(hwnd, |text| {
        let (from, to) = text_span(text);
        let href = text
            .app
            .link_span(from, to)
            .ok()
            .flatten()
            .and_then(|(from, to)| text.app.link(from, to).ok().flatten());
        ((from, to), href)
    }) else {
        return;
    };
    let Some(answer) = dialog::prompt(
        hwnd,
        tr!("Link"),
        tr!("Address (https://… or #bookmark):"),
        href.as_deref().unwrap_or(""),
    ) else {
        return;
    };
    let answer = answer.trim().to_owned();
    if answer.is_empty() {
        if href.is_some() {
            text_unlink(hwnd);
        }
        return;
    }
    let outcome = with_text(hwnd, |text| {
        text.app
            .link_here(span.0, span.1, &answer)
            .map(|end| text.place(end, false))
    });
    match outcome {
        Some(Err(error)) => dialog::error(hwnd, &error.to_string()),
        Some(Ok(())) => refresh(hwnd),
        None => {}
    }
}

/// Insert ▸ Remove Link — the selection's link, or the whole link the caret is on.
fn text_unlink(hwnd: HWND) {
    let outcome = with_text(hwnd, |text| {
        let (from, to) = text_span(text);
        let Some((from, to)) = text.app.link_span(from, to)? else {
            text.say(Some(tr!("There is no link here.").to_owned()));
            return Ok(());
        };
        text.app.set_link(from, to, None).map(|_| ())
    });
    match outcome {
        Some(Err(error)) => dialog::error(hwnd, &error.to_string()),
        Some(Ok(())) => refresh(hwnd),
        None => {}
    }
}

/// Insert ▸ Footnote… and Endnote… — the note's text, cited at the caret.
fn text_insert_note(hwnd: HWND, endnote: bool) {
    let title = if endnote {
        tr!("Endnote")
    } else {
        tr!("Footnote")
    };
    let Some(note) = dialog::prompt(hwnd, title, tr!("Text:"), "") else {
        return;
    };
    let outcome = with_text(hwnd, |text| {
        text.app
            .insert_note(text.editor.caret, endnote, note.trim())
    });
    match outcome {
        Some(Err(error)) => dialog::error(hwnd, &error.to_string()),
        Some(Ok(())) => refresh(hwnd),
        None => {}
    }
}

/// Insert ▸ Edit Note… — the text of the note cited at the caret or just before it. The field
/// holds one line, so a note of several paragraphs is left to the CLI.
fn text_edit_note(hwnd: HWND) {
    let Some(Some((mark, initial))) = with_text(hwnd, |text| text.app.note_near(text.editor.caret))
    else {
        dialog::error(hwnd, tr!("No footnote or endnote is cited at the caret."));
        return;
    };
    if initial.contains('\n') {
        dialog::error(
            hwnd,
            tr!("This note has several paragraphs; change it with grind text set."),
        );
        return;
    }
    let Some(note) = dialog::edit_line(hwnd, tr!("Note"), tr!("Text:"), &initial) else {
        return;
    };
    match with_text(hwnd, |text| text.app.set_note_text(mark, note.trim())) {
        Some(Err(error)) => dialog::error(hwnd, &error.to_string()),
        Some(Ok(())) => refresh(hwnd),
        None => {}
    }
}

/// Insert ▸ Bookmark Here… — a name, then `App::set_bookmark` at the caret's block. The name
/// overlay goes on, so the anchor can be seen.
fn text_bookmark(hwnd: HWND) {
    let Some(name) = dialog::prompt(hwnd, tr!("Bookmark"), tr!("Bookmark name:"), "") else {
        return;
    };
    let name = name.trim().trim_start_matches('#').to_owned();
    if name.is_empty() {
        return;
    }
    let outcome = with_text(hwnd, |text| {
        text.app
            .set_bookmark(&name, Some(text.editor.caret.block))
            .map(|moved| {
                text.show_names = true;
                let said = if moved {
                    tr!("#{name} moved here.", name = name)
                } else {
                    tr!("#{name} anchored here.", name = name)
                };
                text.say(Some(said));
            })
    });
    match outcome {
        Some(Err(error)) => dialog::error(hwnd, &error.to_string()),
        Some(Ok(())) => {
            build_menu(hwnd);
            refresh(hwnd);
        }
        None => {}
    }
}

/// Format ▸ Paragraph Style ▸ Style Name… — `App::set_style` over the blocks the selection touches,
/// an empty answer removing the name.
fn text_paragraph_style(hwnd: HWND) {
    let Some(current) = with_text(hwnd, |text| {
        let (from, _) = grind_text::caret::ordered(text.editor.anchor, text.editor.caret);
        text.app
            .get_viewport(from.block..from.block + 1)
            .get(0)
            .and_then(|block| block.style.clone())
            .unwrap_or_default()
    }) else {
        return;
    };
    let Some(name) = dialog::prompt(
        hwnd,
        tr!("Paragraph Style"),
        tr!("Style name (empty removes):"),
        &current,
    ) else {
        return;
    };
    let name = name.trim().to_owned();
    let outcome = with_text(hwnd, |text| {
        let (from, to) = grind_text::caret::ordered(text.editor.anchor, text.editor.caret);
        text.app.set_style(
            from.block..to.block + 1,
            (!name.is_empty()).then(|| name.clone()),
        )
    });
    match outcome {
        Some(Err(error)) => dialog::error(hwnd, &error.to_string()),
        Some(Ok(_)) => refresh(hwnd),
        None => {}
    }
}

/// Edit ▸ Move Paragraph Up / Down — `Editor::move_paragraphs`, the caret and selection going
/// with the paragraphs.
fn text_move_paragraphs(hwnd: HWND, up: bool) {
    text_edit(hwnd, |editor, app| editor.move_paragraphs(app, up));
}

/// Edit ▸ Delete Paragraph — `Editor::delete_paragraphs`, the caret at the start of what
/// followed.
fn text_delete_paragraphs(hwnd: HWND) {
    text_edit(hwnd, Editor::delete_paragraphs);
}

/// File ▸ Import Markdown… — a markdown file read in before the caret's block, one undo step
/// (`App::import_markdown`). The dialog runs a nested message loop, so nothing is borrowed across
/// it (decision 7).
fn text_import_markdown(hwnd: HWND) {
    let Some(path) = dialog::open_markdown_path(hwnd) else {
        return;
    };
    let markdown = match std::fs::read(&path)
        .map_err(|error| error.to_string())
        .and_then(|bytes| String::from_utf8(bytes).map_err(|_| tr!("not UTF-8").to_owned()))
    {
        Ok(markdown) => markdown,
        Err(why) => {
            return dialog::error(
                hwnd,
                &tr!(
                    "Could not read {file}:\n\n{why}",
                    file = path.display(),
                    why = why
                ),
            );
        }
    };
    with_text(hwnd, |text| {
        let block = text.editor.caret.block;
        let resolve = grind_text::commonmark::beside(&path);
        match text.app.import_markdown(block, &markdown, &resolve) {
            Ok(count) => {
                text.place(Caret { block, offset: 0 }, false);
                text.caret_on = true;
                text.say(Some(tr_n!(
                    "Imported {count} block from Markdown.",
                    "Imported {count} blocks from Markdown.",
                    count
                )));
            }
            Err(error) => text.say(Some(error.to_string())),
        }
    });
    refresh(hwnd);
}

/// File ▸ Export Markdown… — the blocks the selection touches, or the whole document when there is
/// no selection, written as CommonMark. **Writes a file and changes nothing**: no undo entry, no
/// dirty flag.
fn text_export_markdown(hwnd: HWND) {
    let suggested = with_text(hwnd, |text| {
        let stem = text
            .path
            .as_deref()
            .or(text.imported.as_deref())
            .and_then(Path::file_stem)
            .map(|stem| stem.to_string_lossy().into_owned());
        format!("{}.md", stem.unwrap_or_else(|| tr!("Untitled").to_owned()))
    })
    .unwrap_or_else(|| "Untitled.md".to_owned());
    let Some(path) = dialog::save_markdown_path(hwnd, &suggested) else {
        return;
    };
    let written = with_text(hwnd, |text| {
        let blocks = if text.has_selection() {
            let blocks = text.editor.blocks();
            *blocks.start()..*blocks.end() + 1
        } else {
            0..text.app.block_count()
        };
        // The pictures go in a directory beside it (`notes.images\`), named for their bytes.
        let pictures = grind_text::commonmark::Pictures::beside(&path.display().to_string());
        text.app
            .export_markdown(blocks, &pictures)
            .map_err(|error| error.to_string())
    });
    let exported = match written {
        Some(Ok(exported)) => exported,
        Some(Err(why)) => return dialog::error(hwnd, &why),
        None => return,
    };
    let said = match exported.save(&path) {
        Ok(said) => said,
        Err(error) => {
            return dialog::error(hwnd, &tr!("Could not write it:\n\n{error}", error = error));
        }
    };
    with_text(hwnd, |text| {
        text.say(Some(said));
    });
    refresh(hwnd);
}

/// File ▸ Export PDF… — the document typeset and written as a PDF (`doc/pdf-export.md`); the
/// notice bar is the export's own report, which names any family it had to substitute. First it
/// asks how much of the document's properties go with it.
fn export_pdf(hwnd: HWND) {
    let remembered = grind_print::Properties::remembered();
    let choices = grind_print::Properties::CHOICES;
    let labels: Vec<String> = choices.iter().map(|c| c.label().to_owned()).collect();
    let initial = choices.iter().position(|c| *c == remembered).unwrap_or(0);
    let Some(properties) = dialog::choose(
        hwnd,
        tr!("Export PDF: Document Properties"),
        &labels,
        initial,
    )
    .and_then(|at| choices.get(at).copied()) else {
        return;
    };
    let stem = document_stem(hwnd);
    let Some(path) = dialog::save_pdf_path(hwnd, &format!("{stem}.pdf")) else {
        return;
    };
    let options = grind_print::Options {
        paper: None,
        title: Some(stem),
        properties,
    };
    let exported = with_pane(hwnd, |pane| match pane {
        Pane::Text(text) => {
            let fonts = grind_print::fonts_for(&text.app);
            Some(grind_print::export(&text.app, fonts, &options))
        }
        Pane::Sheet(sheet) => {
            let fonts = grind_print::fonts_for_sheets(&sheet.app);
            Some(grind_print::export_sheets(
                &sheet.app, fonts, &options, None,
            ))
        }
        Pane::Welcome(_) => None,
    })
    .flatten();
    let (bytes, report) = match exported {
        Some(Ok(done)) => done,
        Some(Err(why)) => return dialog::error(hwnd, &why),
        None => return,
    };
    if let Err(error) = grind_core::atomic::write(&path, bytes) {
        return dialog::error(
            hwnd,
            &tr!(
                "Could not write {file}:\n\n{error}",
                file = path.display(),
                error = error
            ),
        );
    }
    say(
        hwnd,
        tr!(
            "Wrote {file} — {report}",
            file = path.display(),
            report = report.summary()
        ),
    );
}

/// The document's name without its ending, or *Untitled*.
fn document_stem(hwnd: HWND) -> String {
    with_pane(hwnd, |pane| pane.suggested())
        .flatten()
        .as_deref()
        .and_then(Path::file_stem)
        .map_or_else(
            || tr!("Untitled").to_owned(),
            |stem| stem.to_string_lossy().into_owned(),
        )
}

/// Change what the sheet prints by the selection, and say what `verb` says of it.
fn say_printed(hwnd: HWND, verb: fn(&App, usize, Selection) -> grind_sheet::Result<String>) {
    let said = with_sheet(hwnd, |state| {
        verb(&state.app, state.current, state.selection)
    });
    if let Some(said) = said {
        say(hwnd, said.unwrap_or_else(|error| error.to_string()));
    }
}

/// Say `said` on the notice bar of whichever document is open.
fn say(hwnd: HWND, said: String) {
    with_pane(hwnd, |pane| match pane {
        Pane::Text(text) => text.say(Some(said)),
        Pane::Sheet(sheet) => sheet.say(Some(said)),
        Pane::Welcome(_) => {}
    });
    refresh(hwnd);
}

/// The document typeset once, for the preview and the printer: the pages as display lists, and
/// the typesetter whose faces they name. Says why when it cannot be.
fn typeset(hwnd: HWND) -> Option<(grind_print::ops::Document, grind_print::Typesetter)> {
    let options = grind_print::Options::default();
    let set = with_pane(hwnd, |pane| match pane {
        Pane::Text(text) => {
            let fonts = grind_print::fonts_for(&text.app);
            Some(Ok(grind_print::typeset(&text.app, fonts, &options)))
        }
        Pane::Sheet(sheet) => {
            let fonts = grind_print::fonts_for_sheets(&sheet.app);
            let setter = grind_print::Typesetter::new(fonts);
            let doc = grind_print::typeset_sheets(&sheet.app, &setter, &options, None);
            Some(doc.map(|doc| (doc, setter)))
        }
        Pane::Welcome(_) => None,
    })
    .flatten()?;
    set.map_err(|why| dialog::error(hwnd, &why.to_string()))
        .ok()
}

/// File ▸ Print Preview — every page as it prints (`doc/pdf-export.md` §4); Print… in it prints.
fn print_preview(hwnd: HWND) {
    let Some((doc, setter)) = typeset(hwnd) else {
        return;
    };
    let doc = Rc::new(doc);
    let sizes = doc.pages.iter().map(|page| (page.width, page.height));
    let sizes = sizes.collect();
    let titled = Rc::clone(&doc);
    let render = Box::new(move |page: usize, scale: f32| {
        let page = doc.pages.get(page)?;
        let raster = grind_print::raster::render(page, setter.fonts(), scale);
        Some((raster.width, raster.height, raster.rgba))
    });
    let title = Box::new(move |page: usize| {
        let paper = titled.pages.get(page).map(|page| page.paper());
        text::paper::title(page, titled.pages.len(), &paper.unwrap_or_default())
    });
    if dialog::page_preview(hwnd, sizes, render, title) {
        print(hwnd);
    }
}

/// File ▸ Print… — the system's print dialog, then every page as a raster at the printer's
/// resolution (at most [`text::paper::PRINT_DPI`]), scaled onto the printable area.
fn print(hwnd: HWND) {
    use windows::Win32::Graphics::Gdi::{DeleteDC, GetDeviceCaps, HORZRES, LOGPIXELSX, VERTRES};
    use windows::Win32::Storage::Xps::{DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};
    use windows::Win32::UI::Controls::Dialogs::{
        PD_RETURNDC, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW, PrintDlgW,
    };
    let Some((doc, setter)) = typeset(hwnd) else {
        return;
    };
    let name = document_stem(hwnd);
    let mut request = PRINTDLGW {
        lStructSize: u32::try_from(std::mem::size_of::<PRINTDLGW>()).expect("small"),
        hwndOwner: hwnd,
        Flags: PD_RETURNDC | PD_USEDEVMODECOPIESANDCOLLATE,
        nCopies: 1,
        ..Default::default()
    };
    // SAFETY: `request` is initialised and lives across the call. **A nested message loop**;
    // nothing borrowed.
    if !unsafe { PrintDlgW(&raw mut request) }.as_bool() || request.hDC.is_invalid() {
        return;
    }
    let dc = request.hDC;
    let title = gdi::wide(&name);
    // SAFETY: `dc` is the printer DC the dialog returned, deleted at the end; every buffer lives
    // across the calls that read it.
    let printed = unsafe {
        let dpi = u32::try_from(GetDeviceCaps(Some(dc), LOGPIXELSX)).unwrap_or(0);
        let area = (
            GetDeviceCaps(Some(dc), HORZRES),
            GetDeviceCaps(Some(dc), VERTRES),
        );
        let info = DOCINFOW {
            cbSize: i32::try_from(std::mem::size_of::<DOCINFOW>()).expect("small"),
            lpszDocName: PCWSTR(title.as_ptr()),
            ..Default::default()
        };
        let mut ok = StartDocW(dc, &raw const info) > 0;
        for page in &doc.pages {
            if !ok {
                break;
            }
            let raster =
                grind_print::raster::render(page, setter.fonts(), text::paper::print_scale(dpi));
            // The printable area at the page's own proportions, from its top-left corner.
            let fit = (area.0 as f32 / page.width).min(area.1 as f32 / page.height);
            let dest = (0, 0, (page.width * fit) as i32, (page.height * fit) as i32);
            ok = StartPage(dc) > 0
                && gdi::print_image(
                    dc,
                    dest,
                    (raster.width, raster.height),
                    &text::paper::bgra(&raster.rgba),
                )
                && EndPage(dc) > 0;
        }
        if ok {
            ok = EndDoc(dc) > 0;
        }
        let _ = DeleteDC(dc);
        ok
    };
    say(
        hwnd,
        if printed {
            tr_n!(
                "Sent {count} page to the printer.",
                "Sent {count} pages to the printer.",
                doc.pages.len()
            )
        } else {
            tr!("The printer did not take the document.").to_owned()
        },
    );
}

fn text_history(hwnd: HWND, undo: bool) {
    with_text(hwnd, |text| {
        // Whatever the banner said was about the document as it was.
        let did = text.editor.history(&text.app, undo);
        if did {
            text.say(None);
            text.reveal();
        }
        text.touched = text
            .app
            .touched()
            .filter(|_| did)
            .map(|blocks| (blocks, std::time::Instant::now()));
    });
    start_flash(hwnd);
    refresh(hwnd);
}

/// Copy the selection as `CF_UNICODETEXT`, and with `cut` erase it. The document's **plain text**
/// travels, one `\r\n` per block — what every program here reads — and across a table's cells an
/// HTML table beside it. Character formatting does not: a named gap.
fn text_copy(hwnd: HWND, cut: bool) {
    let copied = with_text(hwnd, |text| {
        if !text.has_selection() {
            return None;
        }
        let html = text.editor.selected_html(&text.app);
        let (from, to) = text.range();
        let mut out = String::new();
        for block in from.block..=to.block.min(text.app.block_count().saturating_sub(1)) {
            let line: Vec<char> = text.block_text(block).chars().collect();
            let start = if block == from.block {
                from.offset.min(line.len())
            } else {
                0
            };
            let end = if block == to.block {
                to.offset.min(line.len())
            } else {
                line.len()
            };
            if block > from.block {
                out.push_str("\r\n");
            }
            out.extend(&line[start.min(end)..end]);
        }
        Some((out, html))
    })
    .flatten();
    let Some((text, html)) = copied else { return };
    clipboard::set(hwnd, &text, html.as_deref());
    if cut {
        with_text(hwnd, |pane| {
            text_drop_selection(pane);
        });
        refresh(hwnd);
    }
}

/// Paste at the caret: an HTML table as a table, otherwise text, where a newline becomes a block
/// break — which is what makes pasting a paragraph of prose produce paragraphs rather than one
/// line with `\n` in it.
fn text_paste(hwnd: HWND) {
    let text = clipboard::get_text(hwnd);
    let html = clipboard::get_html(hwnd);
    if text.is_none() && html.is_none() {
        return;
    }
    text_edit(hwnd, |editor, app| {
        editor.paste_rich(app, text.as_deref().unwrap_or_default(), html.as_deref())
    });
}

/// Everything one frame of the text pane needs, drawn onto a device context — an `HDC` and the
/// state, so [`render`] is a second caller. `system_caret` is `false` only for [`render`]'s
/// windowless frame; elsewhere Windows draws its own caret, and drawing one here too would be two.
fn draw_text_frame(dc: HDC, state: &Text, system_caret: bool) {
    let shown = state.shown();
    let visible = shown.visible();
    let ppp = text::pages::pixels_per_point(state.zoom, state.page.dpi);
    // The pages in view and one either side, which a scroll reaches first, are kept.
    let tiles = text_tiles(state, &shown, visible.clone(), ppp);
    let sheets: Vec<text::draw::Sheet> = visible
        .clone()
        .filter_map(|number| {
            let tile = tiles.get(&number)?;
            Some(text::draw::Sheet {
                rect: shown.sheet(number)?,
                size: tile.size,
                pixels: &tile.bgra,
            })
        })
        .collect();

    let (from, to) = state.range();
    let selected = if from == to {
        Vec::new()
    } else {
        shown.bands(from, to)
    };
    let (touched, flash) = state
        .touched
        .as_ref()
        .and_then(|(blocks, at)| Some((blocks, flash_strength(*at)?)))
        .map_or((Vec::new(), 0.0), |(blocks, strength)| {
            let edge = |block| Caret { block, offset: 0 };
            (shown.bands(edge(blocks.start), edge(blocks.end)), strength)
        });
    let blocks = shown.blocks().unwrap_or(0..0);
    // The word still being typed is not underlined: the caret at its end with nothing selected
    // is somebody halfway through it, and every word processor waits.
    let at = |block: usize, offset: usize| Caret { block, offset };
    let misspelt: Vec<Rect> = state
        .app
        .misspellings(blocks.clone())
        .into_iter()
        .filter(|m| from != to || !m.being_typed(state.editor.shown_caret()))
        .flat_map(|m| shown.bands(at(m.block, m.offset), at(m.block, m.offset + m.len)))
        .collect();
    let flagged: Vec<(Rect, bool)> = state
        .grammar_flags(blocks.clone())
        .into_iter()
        .filter(|f| {
            from != to
                || !(f.block == state.editor.caret.block
                    && f.finding.range.end == state.editor.caret.offset)
        })
        .flat_map(|f| {
            let range = &f.finding.range;
            // A finding covering nothing (a missing comma) is marked across its neighbours.
            let (start, end) = if range.is_empty() {
                (range.start.saturating_sub(1), range.end + 1)
            } else {
                (range.start, range.end)
            };
            let quiet = matches!(
                f.finding.kind,
                grind_text::grammar::Kind::Typography | grind_text::grammar::Kind::Style
            );
            shown
                .bands(at(f.block, start), at(f.block, end))
                .into_iter()
                .map(move |band| (band, quiet))
        })
        .collect();
    let mut names = Vec::new();
    if state.show_names {
        let viewport = state.app.get_viewport(blocks.clone());
        for index in blocks {
            let Some(block) = viewport.get(index) else {
                continue;
            };
            for (offset, name) in &block.marks {
                let anchor = at(index, *offset);
                let Some(tick) = shown.spot(anchor, 1.0) else {
                    continue;
                };
                let end = grind_print::place::line_bounds(shown.set(), anchor)
                    .and_then(|(_, end)| shown.spot(end, 1.0))
                    .map_or(tick.x, |spot| spot.x);
                names.push((tick, end, name.clone()));
            }
        }
    }
    let caret = (state.caret_on && !system_caret && from == to)
        .then(|| {
            shown.spot(
                state.editor.shown_caret(),
                scale(text::draw::CARET_W, state.page.dpi),
            )
        })
        .flatten();
    let at = state.editor.caret;
    let composed = state.editor.composing.as_ref().map_or_default(|composing| {
        let end = Caret {
            offset: at.offset + composing.text.chars().count(),
            ..at
        };
        shown.bands(at, end)
    });

    let here = state
        .app
        .get_viewport(state.editor.caret.block..state.editor.caret.block + 1)
        .get(state.editor.caret.block)
        .map_or_default(|block| text::status::describe(&block.kind, block.style.as_deref()));
    // The language is the picker's to say, at the bar's end (`Page::status_picker`).
    let mut status = text::status::status_line(
        &here,
        state.app.counts_between(state.range().0, state.range().1),
        state.app.counts(),
    );
    let percent = (state.zoom * 100.0).round();
    if shown.set().continuous {
        status = format!("{percent}% · {status}");
    } else if let Some(spot) = grind_print::place::locate(shown.set(), state.editor.caret) {
        status = tr!(
            "Page {page} of {count} · {percent}% · {line}",
            page = spot.page + 1,
            count = shown.set().pages.len(),
            percent = percent,
            line = status
        );
    }
    let style = text_style_here(state);
    let (buttons, laid) = text_bar_laid(state);
    let details = if state.details {
        text::details::rows(&text_inspection(state))
    } else {
        Vec::new()
    };
    text::draw::paint(
        dc,
        &text::draw::Frame {
            page: &state.page,
            theme: state.theme,
            sheets: &sheets,
            paper: !shown.set().continuous,
            selected: &selected,
            touched: &touched,
            flash,
            caret,
            column: (state.column.as_ref())
                .and_then(|(grip, _)| shown.column_edge(grip, scale(2.0, state.page.dpi))),
            status: &status,
            status_picker: &state.spelling.chip(),
            banner: state.banner.as_deref(),
            font_px: scale(theme::text::CAPTION, state.page.dpi).round() as i32,
            body_px: scale(theme::text::BODY, state.page.dpi).round() as i32,
            face: face(),
            hover: state.hover,
            pressed: state.pressed,
            format: format_state(state),
            family: style.font_family.as_deref(),
            size: style.font_size.as_deref(),
            buttons: &buttons,
            laid: &laid,
            details: &details,
            details_open: state.details,
            names: &names,
            misspelt: &misspelt,
            flagged: &flagged,
            composed: &composed,
        },
    );
}

/// The rasters of the pages in `visible`, each drawn again only when its page or the scale
/// changed; the rest are dropped but for the neighbours either side.
fn text_tiles<'a>(
    state: &'a Text,
    shown: &text::pages::Shown,
    visible: std::ops::Range<usize>,
    scale: f64,
) -> std::cell::Ref<'a, HashMap<usize, Tile>> {
    {
        let setter = state.session.typesetter(&state.app);
        let mut rasteriser = state.rasteriser.borrow_mut();
        if !rasteriser
            .as_ref()
            .is_some_and(|(kept, _)| Rc::ptr_eq(kept, &setter))
        {
            *rasteriser = Some((setter.clone(), grind_print::raster::Rasteriser::default()));
            state.tiles.borrow_mut().clear();
        }
        let mut tiles = state.tiles.borrow_mut();
        let keep = visible.start.saturating_sub(1)..visible.end + 1;
        tiles.retain(|number, _| keep.contains(number));
        if let Some((_, rasteriser)) = rasteriser.as_mut() {
            for number in visible {
                let Some(page) = shown.set().pages.get(number) else {
                    continue;
                };
                let kept = tiles.get(&number).is_some_and(|tile| {
                    tile.scale == scale.to_bits()
                        && (Arc::ptr_eq(&tile.page, page) || tile.page == *page)
                });
                if kept {
                    continue;
                }
                let raster = rasteriser.render(page, setter.fonts(), scale as f32);
                tiles.insert(
                    number,
                    Tile {
                        page: Arc::clone(page),
                        scale: scale.to_bits(),
                        size: (raster.width, raster.height),
                        bgra: text::paper::bgra(&raster.rgba),
                    },
                );
            }
        }
    }
    state.tiles.borrow()
}
