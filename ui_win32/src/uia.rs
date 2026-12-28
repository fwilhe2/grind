// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The spreadsheet in UI Automation, for a screen reader (`doc/windows-shell.md`,
//! *Accessibility*): `grind_sheet::place`'s parts as COM objects. An object holds
//! no more than which part it is, and asks the window for each answer, on the window's thread
//! (`ProviderOptions_UseComThreading`).

#![expect(clippy::inline_always, reason = "what `implement` writes")]

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4, VT_UNKNOWN};
use windows::Win32::UI::Accessibility::{
    IGridItemProvider, IGridItemProvider_Impl, IGridProvider, IGridProvider_Impl,
    IRawElementProviderFragment, IRawElementProviderFragment_Impl, IRawElementProviderFragmentRoot,
    IRawElementProviderFragmentRoot_Impl, IRawElementProviderSimple,
    IRawElementProviderSimple_Impl, ISelectionItemProvider, ISelectionItemProvider_Impl,
    ISelectionProvider, ISelectionProvider_Impl, ITableItemProvider, ITableItemProvider_Impl,
    ITableProvider, ITableProvider_Impl, IValueProvider, IValueProvider_Impl, NavigateDirection,
    NavigateDirection_FirstChild, NavigateDirection_LastChild, NavigateDirection_NextSibling,
    NavigateDirection_Parent, NavigateDirection_PreviousSibling, ProviderOptions,
    ProviderOptions_ServerSideProvider, ProviderOptions_UseComThreading, RowOrColumnMajor,
    RowOrColumnMajor_RowMajor, UIA_AutomationFocusChangedEventId, UIA_AutomationIdPropertyId,
    UIA_ControlTypePropertyId, UIA_DataGridControlTypeId, UIA_DataItemControlTypeId,
    UIA_E_ELEMENTNOTAVAILABLE, UIA_E_INVALIDOPERATION, UIA_FullDescriptionPropertyId,
    UIA_GridItemPatternId, UIA_GridPatternId, UIA_HasKeyboardFocusPropertyId,
    UIA_HeaderItemControlTypeId, UIA_IsKeyboardFocusablePropertyId, UIA_IsOffscreenPropertyId,
    UIA_NamePropertyId, UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_SelectionItemPatternId,
    UIA_SelectionPatternId, UIA_TableItemPatternId, UIA_TablePatternId, UIA_ValuePatternId,
    UIA_ValueValuePropertyId, UiaAppendRuntimeId, UiaClientsAreListening, UiaHostProviderFromHwnd,
    UiaRaiseAutomationEvent, UiaRaiseAutomationPropertyChangedEvent, UiaRect,
    UiaReturnRawElementProvider, UiaRootObjectId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::core::{BOOL, BSTR, Error, HRESULT, IUnknown, Interface, PCWSTR, Result, implement};

use windows_core::IUnknownImpl as _;

use grind_sheet::place::{Part, Scene};
use grind_sheet::{MAX_COLS, MAX_ROWS, Pos};

use crate::sheet::a11y;
use crate::sheet::geom::GridGeom;

/// A window's handle as a number, which any thread may hold. The window's state is its own
/// thread's, and a question asked on another finds nothing.
#[derive(Clone, Copy)]
struct Handle(isize);

impl Handle {
    fn new(window: HWND) -> Self {
        Self(window.0 as isize)
    }

    fn get(self) -> HWND {
        HWND(self.0 as *mut std::ffi::c_void)
    }
}

/// The window, whose one child is the grid. What it has besides, its title and its place, is the
/// host's to say.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot
)]
struct Window(Handle);

/// One part of the spreadsheet `sheet`.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IGridProvider,
    ITableProvider,
    ISelectionProvider,
    IGridItemProvider,
    ITableItemProvider,
    ISelectionItemProvider,
    IValueProvider
)]
struct Element {
    window: Handle,
    sheet: usize,
    part: Part,
}

/// An answer of "none", which is no failure.
fn none() -> Error {
    Error::empty()
}

fn gone() -> Error {
    Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))
}

fn refused() -> Error {
    Error::from_hresult(HRESULT(UIA_E_INVALIDOPERATION as i32))
}

/// Interfaces as the array UI Automation reads, which owns a reference to each.
fn array(parts: impl IntoIterator<Item = IRawElementProviderSimple>) -> Result<*mut SAFEARRAY> {
    let parts: Vec<IUnknown> = (parts.into_iter())
        .map(|p| p.cast())
        .collect::<Result<_>>()?;
    // SAFETY: the array has as many places as are filled, and putting an `IUnknown` in one adds
    // the array's own reference to it.
    unsafe {
        let array = SafeArrayCreateVector(VT_UNKNOWN, 0, parts.len() as u32);
        for (at, part) in (0i32..).zip(&parts) {
            SafeArrayPutElement(array, &raw const at, part.as_raw())?;
        }
        Ok(array)
    }
}

/// What UI Automation asks a window for, answered with the grid when it shows one.
pub fn answer(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    if lparam.0 as i32 != UiaRootObjectId || crate::win::scene(hwnd, |_, _| ()).is_none() {
        return None;
    }
    let root: IRawElementProviderSimple = Window(Handle::new(hwnd)).into();
    // SAFETY: the message's own arguments, and an object that is alive.
    Some(unsafe { UiaReturnRawElementProvider(hwnd, wparam, lparam, &root) })
}

/// The window is going: UI Automation lets go of what it holds of it.
pub fn close(hwnd: HWND) {
    TOLD.take();
    // SAFETY: the arguments the documentation gives for a window being destroyed.
    unsafe { UiaReturnRawElementProvider(hwnd, WPARAM(0), LPARAM(0), None) };
}

thread_local! {
    /// The sheet, the cell and its text that a listener was told of last.
    static TOLD: RefCell<Option<(usize, Part, String)>> = const { RefCell::new(None) };
}

/// The keyboard left the grid: when it is back, where it is has to be said again.
pub fn forget() {
    TOLD.take();
}

/// Tell whoever listens that the active cell is another one, or shows something else.
pub fn tell(hwnd: HWND) {
    // SAFETY: neither call has an argument.
    if !unsafe { UiaClientsAreListening().as_bool() && GetFocus() == hwnd } {
        return;
    }
    let now = crate::win::scene(hwnd, |scene, _| {
        let part = scene.active();
        let text = match part {
            Part::Cell(at) => scene.value(at),
            _ => String::new(),
        };
        (scene.sheet, part, text)
    });
    let before = TOLD.replace(now.clone());
    let Some((sheet, part, text)) = now else {
        return;
    };
    let element = || Element::provider(hwnd, sheet, part);
    // SAFETY: a live object, and variants that outlive the calls. The window's state is not
    // borrowed, so the questions these are answered with find it.
    let _ = unsafe {
        match before {
            Some((s, p, before)) if (s, p) == (sheet, part) => {
                if before == text {
                    return;
                }
                let (old, new) = (VARIANT::from(&*before), VARIANT::from(&*text));
                let id = UIA_ValueValuePropertyId;
                UiaRaiseAutomationPropertyChangedEvent(&element(), id, &old, &new)
            }
            _ => UiaRaiseAutomationEvent(&element(), UIA_AutomationFocusChangedEventId),
        }
    };
}

impl Element {
    fn provider(window: HWND, sheet: usize, part: Part) -> IRawElementProviderSimple {
        let element = Element {
            window: Handle::new(window),
            sheet,
            part,
        };
        element.into()
    }

    /// Ask the spreadsheet, as long as this part's sheet is the one shown.
    fn ask<T>(&self, f: impl FnOnce(&Scene) -> T) -> Result<T> {
        self.look(|scene, _| f(scene))
    }

    /// The same, with where things are drawn.
    fn look<T>(&self, f: impl FnOnce(&Scene, &GridGeom) -> T) -> Result<T> {
        let shown =
            |scene: &Scene, geom: &GridGeom| (scene.sheet == self.sheet).then(|| f(scene, geom));
        crate::win::scene(self.window.get(), shown)
            .flatten()
            .ok_or_else(gone)
    }

    fn beside(&self, part: Part) -> IRawElementProviderSimple {
        Element::provider(self.window.get(), self.sheet, part)
    }

    fn all(&self, parts: Vec<Part>) -> Result<*mut SAFEARRAY> {
        array(parts.into_iter().map(|part| self.beside(part)))
    }

    /// The cell this is; a question about cells asked of anything else is refused.
    fn cell(&self) -> Result<Pos> {
        match self.part {
            Part::Cell(at) => Ok(at),
            _ => Err(refused()),
        }
    }

    fn select(&self) -> Result<()> {
        let at = self.cell()?;
        self.ask(|_| ())?;
        crate::win::go_to(self.window.get(), at);
        Ok(())
    }

    fn has_focus(&self, scene: &Scene) -> bool {
        // SAFETY: the call has no arguments.
        scene.active() == self.part && unsafe { GetFocus() } == self.window.get()
    }
}

fn options() -> ProviderOptions {
    ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading
}

impl IRawElementProviderSimple_Impl for Window_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(options())
    }

    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        Err(none())
    }

    fn GetPropertyValue(&self, _: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(VARIANT::default())
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        // SAFETY: a window handle, live or not, is all this takes.
        unsafe { UiaHostProviderFromHwnd(self.0.get()) }
    }
}

impl Window_Impl {
    fn element(
        &self,
        pick: impl FnOnce(&Scene, &GridGeom) -> Option<Part>,
    ) -> Result<IRawElementProviderFragment> {
        let found = crate::win::scene(self.0.get(), |scene, geom| {
            Some((scene.sheet, pick(scene, geom)?))
        });
        let (sheet, part) = found.flatten().ok_or_else(none)?;
        Element::provider(self.0.get(), sheet, part).cast()
    }
}

impl IRawElementProviderFragment_Impl for Window_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        #[expect(non_upper_case_globals, reason = "the API's own names")]
        match direction {
            NavigateDirection_FirstChild | NavigateDirection_LastChild => {
                self.element(|_, _| Some(Part::Grid))
            }
            _ => Err(none()),
        }
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Err(none())
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(UiaRect::default())
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Err(none())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Window(self.0).into())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Window_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let mut at = POINT {
            x: x as i32,
            y: y as i32,
        };
        // SAFETY: the point is a live local.
        let _ = unsafe { ScreenToClient(self.0.get(), &raw mut at) };
        self.element(|scene, geom| a11y::at(scene, geom, f64::from(at.x), f64::from(at.y)))
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        self.element(|scene, _| Some(scene.active()))
    }
}

impl IRawElementProviderSimple_Impl for Element_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(options())
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        #[expect(non_upper_case_globals, reason = "the API's own names")]
        let has = match pattern {
            UIA_GridPatternId | UIA_TablePatternId | UIA_SelectionPatternId => {
                self.part == Part::Grid
            }
            UIA_GridItemPatternId
            | UIA_TableItemPatternId
            | UIA_SelectionItemPatternId
            | UIA_ValuePatternId => matches!(self.part, Part::Cell(_)),
            _ => false,
        };
        has.then(|| self.to_interface()).ok_or_else(none)
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        #[expect(non_upper_case_globals, reason = "the API's own names")]
        Ok(match property {
            UIA_NamePropertyId => VARIANT::from(&*self.ask(|scene| scene.name(self.part))?),
            UIA_AutomationIdPropertyId if self.part == Part::Grid => VARIANT::from("grid"),
            UIA_ControlTypePropertyId => VARIANT::from(match self.part {
                Part::Grid => UIA_DataGridControlTypeId.0,
                Part::Cell(_) => UIA_DataItemControlTypeId.0,
                Part::Column(_) | Part::Row(_) => UIA_HeaderItemControlTypeId.0,
            }),
            UIA_FullDescriptionPropertyId => match self.part {
                Part::Cell(at) => VARIANT::from(&*self.ask(|scene| scene.about(at))?),
                _ => VARIANT::default(),
            },
            UIA_IsKeyboardFocusablePropertyId => VARIANT::from(matches!(self.part, Part::Cell(_))),
            UIA_HasKeyboardFocusPropertyId => {
                VARIANT::from(self.ask(|scene| self.has_focus(scene))?)
            }
            UIA_IsOffscreenPropertyId => VARIANT::from(
                self.look(|scene, geom| a11y::rect(scene, geom, self.part).is_none())?,
            ),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        Err(none())
    }
}

impl IRawElementProviderFragment_Impl for Element_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let whole = self.part == Part::Grid;
        #[expect(non_upper_case_globals, reason = "the API's own names")]
        let to = match direction {
            NavigateDirection_Parent if whole => return Ok(Window(self.window).into()),
            NavigateDirection_Parent => Some(Part::Grid),
            NavigateDirection_FirstChild if whole => self.ask(|scene| scene.end(1))?,
            NavigateDirection_LastChild if whole => self.ask(|scene| scene.end(-1))?,
            NavigateDirection_NextSibling => self.ask(|scene| scene.beside(self.part, 1))?,
            NavigateDirection_PreviousSibling => self.ask(|scene| scene.beside(self.part, -1))?,
            _ => None,
        };
        self.beside(to.ok_or_else(none)?).cast()
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let (kind, row, col) = match self.part {
            Part::Grid => (0, 0, 0),
            Part::Column(col) => (1, 0, col),
            Part::Row(row) => (2, row, 0),
            Part::Cell(at) => (3, at.row, at.col),
        };
        let id = [UiaAppendRuntimeId, self.sheet as u32, kind, row, col];
        // SAFETY: an array of as many numbers as are put in, each a live local.
        unsafe {
            let array = SafeArrayCreateVector(VT_I4, 0, id.len() as u32);
            for (at, number) in (0i32..).zip(&id) {
                SafeArrayPutElement(array, &raw const at, std::ptr::from_ref(number).cast())?;
            }
            Ok(array)
        }
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let Some(rect) = self.look(|scene, geom| a11y::rect(scene, geom, self.part))? else {
            return Ok(UiaRect::default());
        };
        let mut corner = POINT::default();
        // SAFETY: the point is a live local.
        let _ = unsafe { ClientToScreen(self.window.get(), &raw mut corner) };
        Ok(UiaRect {
            left: rect.x + f64::from(corner.x),
            top: rect.y + f64::from(corner.y),
            width: rect.w,
            height: rect.h,
        })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Err(none())
    }

    fn SetFocus(&self) -> Result<()> {
        // SAFETY: a window of this thread; one that is gone is an error.
        unsafe { SetFocus(Some(self.window.get())) }?;
        match self.part {
            Part::Cell(_) => self.select(),
            _ => Ok(()),
        }
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(Window(self.window).into())
    }
}

impl IGridProvider_Impl for Element_Impl {
    fn GetItem(&self, row: i32, column: i32) -> Result<IRawElementProviderSimple> {
        let at = (u32::try_from(row).ok().filter(|&row| row < MAX_ROWS))
            .zip(u32::try_from(column).ok().filter(|&col| col < MAX_COLS))
            .map(|(row, col)| Pos::new(row, col))
            .ok_or_else(|| Error::from_hresult(windows::Win32::Foundation::E_INVALIDARG))?;
        Ok(self.beside(self.ask(|scene| scene.cell(at))?))
    }

    fn RowCount(&self) -> Result<i32> {
        Ok(MAX_ROWS as i32)
    }

    fn ColumnCount(&self) -> Result<i32> {
        Ok(MAX_COLS as i32)
    }
}

impl ITableProvider_Impl for Element_Impl {
    fn GetRowHeaders(&self) -> Result<*mut SAFEARRAY> {
        self.all(self.ask(|scene| scene.headings(false))?)
    }

    fn GetColumnHeaders(&self) -> Result<*mut SAFEARRAY> {
        self.all(self.ask(|scene| scene.headings(true))?)
    }

    fn RowOrColumnMajor(&self) -> Result<RowOrColumnMajor> {
        Ok(RowOrColumnMajor_RowMajor)
    }
}

impl ISelectionProvider_Impl for Element_Impl {
    #[expect(
        clippy::redundant_closure_for_method_calls,
        reason = "`Scene::selected` is of one lifetime, and `ask` wants any"
    )]
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        self.all(self.ask(|scene| scene.selected())?)
    }

    fn CanSelectMultiple(&self) -> Result<BOOL> {
        Ok(true.into())
    }

    fn IsSelectionRequired(&self) -> Result<BOOL> {
        Ok(true.into())
    }
}

impl IGridItemProvider_Impl for Element_Impl {
    fn Row(&self) -> Result<i32> {
        Ok(self.cell()?.row as i32)
    }

    fn Column(&self) -> Result<i32> {
        Ok(self.cell()?.col as i32)
    }

    fn RowSpan(&self) -> Result<i32> {
        let at = self.cell()?;
        self.ask(|scene| scene.span(at).0 as i32)
    }

    fn ColumnSpan(&self) -> Result<i32> {
        let at = self.cell()?;
        self.ask(|scene| scene.span(at).1 as i32)
    }

    fn ContainingGrid(&self) -> Result<IRawElementProviderSimple> {
        Ok(self.beside(Part::Grid))
    }
}

impl ITableItemProvider_Impl for Element_Impl {
    fn GetRowHeaderItems(&self) -> Result<*mut SAFEARRAY> {
        self.all(vec![Part::Row(self.cell()?.row)])
    }

    fn GetColumnHeaderItems(&self) -> Result<*mut SAFEARRAY> {
        self.all(vec![Part::Column(self.cell()?.col)])
    }
}

impl ISelectionItemProvider_Impl for Element_Impl {
    fn Select(&self) -> Result<()> {
        self.select()
    }

    fn AddToSelection(&self) -> Result<()> {
        Err(refused())
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        Err(refused())
    }

    fn IsSelected(&self) -> Result<BOOL> {
        let at = self.cell()?;
        self.ask(|scene| scene.selection.contains(at.row, at.col).into())
    }

    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        Ok(self.beside(Part::Grid))
    }
}

impl IValueProvider_Impl for Element_Impl {
    fn SetValue(&self, value: &PCWSTR) -> Result<()> {
        let at = self.cell()?;
        // SAFETY: the caller's NUL-terminated string, alive for the call.
        let text = unsafe { value.to_string() }?;
        self.ask(|_| ())?;
        crate::win::type_into(self.window.get(), at, &text).map_err(|_| refused())
    }

    fn Value(&self) -> Result<BSTR> {
        let at = self.cell()?;
        self.ask(|scene| BSTR::from(scene.value(at)))
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(false.into())
    }
}

/// What a script's `a11y` step prints: the window as another program finds it, from the grid to
/// the active cell.
pub fn read_back(window: HWND) -> Result<String> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement6, IUIAutomationElementArray,
        IUIAutomationSelectionPattern, IUIAutomationTableItemPattern, IUIAutomationValuePattern,
        TreeScope_Children,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let text = |text: BSTR| String::from_utf16_lossy(&text);
    // SAFETY: a client on a thread of its own, as UI Automation asks of one that looks at its own
    // process; every object is used here and nowhere else.
    unsafe {
        let name = |found: IUIAutomationElementArray| found.GetElement(0)?.CurrentName().map(text);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let client: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let root = client.ElementFromHandle(window)?;
        let any = client.CreateTrueCondition()?;
        let children = root.FindAll(TreeScope_Children, &any)?;
        let mut grid = None;
        for at in 0..children.Length()? {
            let child = children.GetElement(at)?;
            if child.CurrentControlType()? == UIA_DataGridControlTypeId {
                grid = Some(child);
            }
        }
        let grid = grid.ok_or_else(gone)?;
        let parts = grid.FindAll(TreeScope_Children, &any)?.Length()?;
        let selection: IUIAutomationSelectionPattern =
            grid.GetCurrentPatternAs(UIA_SelectionPatternId)?;
        // The keyboard is another window's on a desktop that lets none come to the front.
        let cell = if GetForegroundWindow() == window {
            client.GetFocusedElement()?
        } else {
            selection.GetCurrentSelection()?.GetElement(0)?
        };
        let value: IUIAutomationValuePattern = cell.GetCurrentPatternAs(UIA_ValuePatternId)?;
        let item: IUIAutomationTableItemPattern =
            cell.GetCurrentPatternAs(UIA_TableItemPatternId)?;
        let whole: IUIAutomationElement6 = cell.cast()?;
        Ok(format!(
            "a11y: grid {:?} of {parts} parts, at {:?}, value {:?}, column {:?}, row {:?}, \
             about {:?}, {} selected",
            text(grid.CurrentName()?),
            text(cell.CurrentName()?),
            text(value.CurrentValue()?),
            name(item.GetCurrentColumnHeaderItems()?)?,
            name(item.GetCurrentRowHeaderItems()?)?,
            text(whole.CurrentFullDescription()?),
            selection.GetCurrentSelection()?.Length()?,
        ))
    }
}
