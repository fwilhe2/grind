// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `--drive`'s script — parsed and checked with no Mac (decision 9). A drive opens a real window
//! and replays synthesized events through `NSApp.sendEvent`, so each takes a real key's path: key
//! equivalents and the menu bar, the responder chain, `interpretKeyEvents:`. The script's language
//! is `script.rs`'s; here are its keys as AppKit has them, and the replay.
//!
//! `mark` and `commit` call the key view's `NSTextInputClient` methods directly, as an input
//! method does: the runner has none to select, so this proves the protocol, not the experience.
//! The transcript and assertions on the saved document through the CLI make it a test; the
//! snapshots are for a person.

use crate::script::{Key, Mods};

/// A key and its modifiers, as `NSEvent` wants them: the characters it produces and the
/// hardware key code of an ANSI keyboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub mods: Mods,
    pub characters: String,
    pub code: u16,
}

/// The named keys a script may use, with the characters AppKit reports for each — a function key
/// is a private-use character from `NSEvent.h` — and its `kVK_` code from Carbon's `Events.h`.
const NAMED: &[(&str, &str, u16)] = &[
    ("return", "\r", 0x24),
    ("tab", "\t", 0x30),
    ("space", " ", 0x31),
    ("delete", "\u{7f}", 0x33),
    ("escape", "\u{1b}", 0x35),
    ("forwarddelete", "\u{f728}", 0x75),
    ("left", "\u{f702}", 0x7b),
    ("right", "\u{f703}", 0x7c),
    ("down", "\u{f701}", 0x7d),
    ("up", "\u{f700}", 0x7e),
    ("home", "\u{f729}", 0x73),
    ("end", "\u{f72b}", 0x77),
    ("pageup", "\u{f72c}", 0x74),
    ("pagedown", "\u{f72d}", 0x79),
    ("f1", "\u{f704}", 0x7a),
    ("f2", "\u{f705}", 0x78),
    ("f3", "\u{f706}", 0x63),
    ("f4", "\u{f707}", 0x76),
    ("f5", "\u{f708}", 0x60),
    ("f6", "\u{f709}", 0x61),
    ("f7", "\u{f70a}", 0x62),
    ("f8", "\u{f70b}", 0x64),
    ("f9", "\u{f70c}", 0x65),
    ("f10", "\u{f70d}", 0x6d),
    ("f11", "\u{f70e}", 0x67),
    ("f12", "\u{f70f}", 0x6f),
];

/// The ANSI keyboard's letters, digits and punctuation with their `kVK_ANSI_` codes.
const ANSI: &[(char, u16)] = &[
    ('a', 0x00),
    ('s', 0x01),
    ('d', 0x02),
    ('f', 0x03),
    ('h', 0x04),
    ('g', 0x05),
    ('z', 0x06),
    ('x', 0x07),
    ('c', 0x08),
    ('v', 0x09),
    ('b', 0x0b),
    ('q', 0x0c),
    ('w', 0x0d),
    ('e', 0x0e),
    ('r', 0x0f),
    ('y', 0x10),
    ('t', 0x11),
    ('1', 0x12),
    ('2', 0x13),
    ('3', 0x14),
    ('4', 0x15),
    ('6', 0x16),
    ('5', 0x17),
    ('=', 0x18),
    ('9', 0x19),
    ('7', 0x1a),
    ('-', 0x1b),
    ('8', 0x1c),
    ('0', 0x1d),
    (']', 0x1e),
    ('o', 0x1f),
    ('u', 0x20),
    ('[', 0x21),
    ('i', 0x22),
    ('p', 0x23),
    ('l', 0x25),
    ('j', 0x26),
    ('\'', 0x27),
    ('k', 0x28),
    (';', 0x29),
    ('\\', 0x2a),
    (',', 0x2b),
    ('/', 0x2c),
    ('n', 0x2d),
    ('m', 0x2e),
    ('.', 0x2f),
    ('`', 0x32),
    (' ', 0x31),
];

/// The stroke a character is typed with: its ANSI key when it has one, and code zero otherwise —
/// AppKit's text system reads the characters, and the code only matters to a key equivalent.
pub fn stroke_for(c: char) -> Stroke {
    let lower = c.to_ascii_lowercase();
    let code = ANSI
        .iter()
        .find(|(key, _)| *key == lower)
        .map_or(0, |(_, code)| *code);
    Stroke {
        mods: Mods {
            shift: c.is_ascii_uppercase(),
            ..Mods::default()
        },
        characters: c.to_string(),
        code,
    }
}

/// What AppKit is told of a script's `key`.
pub fn stroke(key: &Key) -> Stroke {
    let named = NAMED.iter().find(|(name, ..)| *name == key.name);
    let (characters, code) = match named {
        Some((_, characters, code)) => ((*characters).to_owned(), *code),
        None => (
            key.name.clone(),
            key.name.chars().next().map_or(0, |c| stroke_for(c).code),
        ),
    };
    Stroke {
        mods: key.mods,
        characters,
        code,
    }
}

#[cfg(target_os = "macos")]
pub use mac::{meanwhile, playing, recalculated, replay};

thread_local! {
    /// What the views were told since a transcript last asked — `keyDown:`, the selector the
    /// text system answered with, the text it inserted — so a key that changed nothing says
    /// where it stopped.
    static HEARD: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A view was told `what`: kept for the next transcript line. Costs one push outside a drive.
pub fn hear(what: impl Into<String>) {
    HEARD.with(|heard| {
        let mut heard = heard.borrow_mut();
        // Bounded, so a long session that is never driven does not keep growing it.
        if heard.len() < 64 {
            heard.push(what.into());
        }
    });
}

/// Everything heard since the last call, and forget it.
pub fn heard() -> String {
    HEARD.with(|heard| heard.borrow_mut().drain(..).collect::<Vec<_>>().join(" "))
}

/// The replay — synthesized events through `NSApp.sendEvent`, so each takes the path a real one
/// takes, in-process and so with no Accessibility or Input Monitoring permission.
#[cfg(target_os = "macos")]
mod mac {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObjectProtocol, Sel};
    use objc2::{MainThreadMarker, MainThreadOnly, msg_send, sel};
    use objc2_app_kit::{
        NSApplication, NSBitmapImageFileType, NSDocument, NSDocumentController, NSEvent,
        NSEventMask, NSEventModifierFlags, NSEventType, NSMenu, NSMenuItem, NSResponder, NSView,
        NSWindow,
    };
    use objc2_foundation::{
        NSArray, NSDate, NSDefaultRunLoopMode, NSDictionary, NSPoint, NSProcessInfo, NSRange,
        NSRect, NSString,
    };

    use super::{Stroke, stroke, stroke_for};
    use crate::args::Drive;
    use crate::document::Document;
    use crate::script::{Key, Mods, Step, parse};
    use crate::text::input::NOT_FOUND;

    /// Let the run loop turn for `seconds`, dispatching whatever arrives — how a drive waits for
    /// a window to draw, a menu action to land or a save to finish.
    fn pump(app: &NSApplication, seconds: f64) {
        let until = NSDate::dateWithTimeIntervalSinceNow(seconds);
        // SAFETY: the default run-loop mode is a constant Foundation exports.
        let mode = unsafe { NSDefaultRunLoopMode };
        while let Some(event) = app.nextEventMatchingMask_untilDate_inMode_dequeue(
            NSEventMask::Any,
            Some(&until),
            mode,
            true,
        ) {
            app.sendEvent(&event);
        }
    }

    /// The modifiers a real keyboard would have set: the stroke's own, and for a key from
    /// AppKit's function-key range (U+F700–U+F8FF) the Function flag — with `NumericPad` as well
    /// for the four arrows, which is what the hardware sends for them.
    fn flags(stroke: &Stroke) -> NSEventModifierFlags {
        let mut flags = NSEventModifierFlags::empty();
        if let Some(c) = stroke.characters.chars().next()
            && ('\u{f700}'..='\u{f8ff}').contains(&c)
        {
            flags |= NSEventModifierFlags::Function;
            if ('\u{f700}'..='\u{f703}').contains(&c) {
                flags |= NSEventModifierFlags::NumericPad;
            }
        }
        for (on, flag) in [
            (stroke.mods.command, NSEventModifierFlags::Command),
            (stroke.mods.shift, NSEventModifierFlags::Shift),
            (stroke.mods.option, NSEventModifierFlags::Option),
            (stroke.mods.control, NSEventModifierFlags::Control),
        ] {
            if on {
                flags |= flag;
            }
        }
        flags
    }

    /// The window a step acts on: the key window, or failing that the first one there is.
    fn window(app: &NSApplication) -> Result<Retained<NSWindow>, String> {
        app.keyWindow()
            .or_else(|| app.windows().firstObject())
            .ok_or_else(|| "there is no window".to_owned())
    }

    /// The item a ⌘-key is the key equivalent of, anywhere in `menu`.
    fn equivalent(menu: &NSMenu, stroke: &Stroke) -> Option<Retained<NSMenuItem>> {
        let modifiers = NSEventModifierFlags::Command
            | NSEventModifierFlags::Shift
            | NSEventModifierFlags::Option
            | NSEventModifierFlags::Control;
        for item in &menu.itemArray() {
            if let Some(submenu) = item.submenu() {
                if let Some(found) = equivalent(&submenu, stroke) {
                    return Some(found);
                }
                continue;
            }
            let key = item.keyEquivalent().to_string();
            if !key.is_empty()
                && key == stroke.characters.to_lowercase()
                && item.keyEquivalentModifierMask() & modifiers == flags(stroke) & modifiers
            {
                return Some(item);
            }
        }
        None
    }

    /// Send `item`'s action to `target` if it answers it — validated first, as the menu would
    /// have validated it. `Ok(false)` when it does not answer it.
    fn deliver(app: &NSApplication, target: &AnyObject, item: &NSMenuItem) -> Result<bool, String> {
        let Some(action) = item.action() else {
            return Err(format!("{} has no action", item.title()));
        };
        if !target.class().responds_to(action) {
            return Ok(false);
        }
        if target.class().responds_to(sel!(validateMenuItem:)) {
            // SAFETY: the target answers `validateMenuItem:`, which takes an item and answers a
            // BOOL.
            let enabled: bool = unsafe { msg_send![target, validateMenuItem: item] };
            if !enabled {
                return Err(format!("{} is disabled here", item.title()));
            }
        }
        // SAFETY: the target answers the action, which takes one sender.
        unsafe { app.sendAction_to_from(action, Some(target), Some(item)) };
        Ok(true)
    }

    /// `item`'s action, sent where AppKit would send it were `window` key. A runner's window never
    /// becomes key (*Evidence*), and a targetless action starts at the key window, so a driven
    /// ⌘-key reached nothing. This walks AppKit's documented path for a document application from
    /// `window`: the first responder up its views to the window, its delegate, controller and
    /// document, then the application, its delegate and the document controller. A key window gets
    /// the real path.
    fn send(app: &NSApplication, window: &NSWindow, item: &NSMenuItem) -> Result<(), String> {
        let mut responder = window.firstResponder();
        while let Some(current) = responder {
            if deliver(app, &current, item)? {
                return Ok(());
            }
            // SAFETY: an ordinary read of the responder chain.
            responder = unsafe { current.nextResponder() };
        }
        if let Some(delegate) = window.delegate()
            && deliver(app, delegate.as_ref(), item)?
        {
            return Ok(());
        }
        if let Some(controller) = window.windowController() {
            if deliver(app, &controller, item)? {
                return Ok(());
            }
            // SAFETY: an ordinary read of the controller's document.
            if let Some(document) = unsafe { controller.document() }
                && deliver(app, &document, item)?
            {
                return Ok(());
            }
        }
        if deliver(app, app, item)? {
            return Ok(());
        }
        if let Some(delegate) = app.delegate()
            && deliver(app, delegate.as_ref(), item)?
        {
            return Ok(());
        }
        let controller = NSDocumentController::sharedDocumentController(app.mtm());
        if deliver(app, &controller, item)? {
            Ok(())
        } else {
            Err(format!("nothing answers {}", item.title()))
        }
    }

    fn key(app: &NSApplication, stroke: &Stroke) -> Result<(), String> {
        let window = window(app)?;
        // A key equivalent, when the window cannot be key to receive it the real way.
        if stroke.mods.command
            && !window.isKeyWindow()
            && let Some(item) = app.mainMenu().and_then(|menu| equivalent(&menu, stroke))
        {
            return send(app, &window, &item);
        }
        for event in strokes(&window, stroke)? {
            app.sendEvent(&event);
        }
        Ok(())
    }

    /// A key pressed and let go, for `window`.
    fn strokes(window: &NSWindow, stroke: &Stroke) -> Result<[Retained<NSEvent>; 2], String> {
        let characters = NSString::from_str(&stroke.characters);
        // A real event's timestamp is the system's uptime; one at zero is older than anything
        // the text-input system has seen, and an active application's input context may drop
        // it as stale.
        let now = NSProcessInfo::processInfo().systemUptime();
        let event = |kind| {
            NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind,
                NSPoint::new(0.0, 0.0),
                flags(stroke),
                now,
                window.windowNumber(),
                None,
                &characters,
                &characters,
                false,
                stroke.code,
            )
            .ok_or("NSEvent would not build a key event")
        };
        Ok([event(NSEventType::KeyDown)?, event(NSEventType::KeyUp)?])
    }

    fn click(
        app: &NSApplication,
        document: Option<&NSDocument>,
        x: f64,
        y: f64,
    ) -> Result<(), String> {
        let window = window(app)?;
        let (view, (dx, dy)) = document
            .and_then(|document| document.downcast_ref::<Document>())
            .and_then(Document::click_target)
            .ok_or("this window has no grid and no page")?;
        let at = view.convertPoint_toView(NSPoint::new(x + dx, y + dy), None);
        for kind in [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp] {
            let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind,
                at,
                NSEventModifierFlags::empty(),
                0.0,
                window.windowNumber(),
                None,
                0,
                1,
                1.0,
            )
            .ok_or("NSEvent would not build a mouse event")?;
            app.sendEvent(&event);
        }
        Ok(())
    }

    fn menu(app: &NSApplication, path: &[String]) -> Result<(), String> {
        let mut menu = app.mainMenu().ok_or("there is no menu bar")?;
        for (at, title) in path.iter().enumerate() {
            let item = menu
                .itemWithTitle(&NSString::from_str(title))
                .ok_or_else(|| format!("no menu item {title}"))?;
            if at + 1 == path.len() {
                let window = window(app)?;
                if !window.isKeyWindow() {
                    return send(app, &window, &item);
                }
                menu.performActionForItemAtIndex(menu.indexOfItem(&item));
                return Ok(());
            }
            menu = item
                .submenu()
                .ok_or_else(|| format!("{title} is not a menu"))?;
        }
        Err("a menu step names at least one item".into())
    }

    /// The key view, when it takes text from an input method — the page does; the grid does not.
    fn input_client(app: &NSApplication) -> Result<Retained<NSResponder>, String> {
        let responder = window(app)?
            .firstResponder()
            .ok_or("nothing has the keyboard")?;
        if responder.respondsToSelector(sel!(setMarkedText:selectedRange:replacementRange:)) {
            Ok(responder)
        } else {
            Err("what has the keyboard takes no input method's text".into())
        }
    }

    /// `setMarkedText:selectedRange:replacementRange:`, with the input method's caret after the
    /// marked text and nothing to replace.
    fn mark(app: &NSApplication, text: &str) -> Result<(), String> {
        let client = input_client(app)?;
        let text = NSString::from_str(text);
        let end = text.length();
        // SAFETY: the responder answers this selector (asked above), which takes an object and
        // two ranges and returns nothing.
        unsafe {
            let _: () = msg_send![&*client, setMarkedText: &*text, selectedRange: NSRange::new(end, 0), replacementRange: NSRange::new(NOT_FOUND, 0)];
        }
        Ok(())
    }

    /// `insertText:replacementRange:`, replacing nothing — an input method's commit.
    fn commit(app: &NSApplication, text: &str) -> Result<(), String> {
        let client = input_client(app)?;
        let text = NSString::from_str(text);
        // SAFETY: as above; this selector takes an object and a range.
        unsafe {
            let _: () = msg_send![&*client, insertText: &*text, replacementRange: NSRange::new(NOT_FOUND, 0)];
        }
        Ok(())
    }

    /// What the key view answers the questions a screen reader asks, and what the grid last
    /// announced — one line, for a transcript.
    fn accessibility(app: &NSApplication, document: Option<&NSDocument>) -> Result<String, String> {
        let responder = window(app)?
            .firstResponder()
            .ok_or("nothing has the keyboard")?;
        // SAFETY: every responder that is a view answers the informal NSAccessibility
        // protocol these four selectors are from, with these return types.
        let (role, value, range, line) = unsafe {
            let role: Option<Retained<NSString>> = msg_send![&*responder, accessibilityRole];
            let value: Option<Retained<AnyObject>> = msg_send![&*responder, accessibilityValue];
            let range: NSRange = msg_send![&*responder, accessibilitySelectedTextRange];
            let line: isize = msg_send![&*responder, accessibilityInsertionPointLineNumber];
            (role, value, range, line)
        };
        let value = value
            .and_then(|value| value.downcast::<NSString>().ok())
            .map(|value| value.to_string());
        let table = responder
            .downcast_ref::<crate::grid_view::GridView>()
            .map_or_default(explored);
        let announced = document
            .and_then(|document| document.downcast_ref::<Document>())
            .and_then(Document::announced)
            .unwrap_or_default();
        Ok(format!(
            "{table}a11y: role {:?}, value {:?}, selected {}+{}, line {line}, announced {announced:?}",
            role.map_or_default(|role| role.to_string()),
            value.unwrap_or_default(),
            range.location,
            range.length,
        ))
    }

    /// The grid as VoiceOver goes through it: its rows, their cells, and the one selected with where
    /// it is on the screen.
    fn explored(view: &crate::grid_view::GridView) -> String {
        let ask = |of: &AnyObject, selector: Sel| -> Vec<Retained<AnyObject>> {
            // SAFETY: both selectors asked for are the accessibility protocol's, take nothing and
            // answer an array or nothing.
            let found: Option<Retained<NSArray>> =
                unsafe { msg_send![of, performSelector: selector] };
            found.map_or_default(|found| found.to_vec())
        };
        // SAFETY: selectors of the protocol every accessibility element answers, with its types.
        let label = |of: &AnyObject| unsafe {
            let label: Option<Retained<NSString>> = msg_send![of, accessibilityLabel];
            label.map_or_default(|label| label.to_string())
        };
        let rows = ask(view, sel!(accessibilityRows));
        let cells: Vec<_> = (rows.iter())
            .flat_map(|row| ask(row, sel!(accessibilityChildren)))
            .collect();
        let selected = ask(view, sel!(accessibilitySelectedCells));
        let at = selected.first().map_or_default(|cell| {
            // SAFETY: as above; this one answers a rectangle.
            let frame: NSRect = unsafe { msg_send![&**cell, accessibilityFrame] };
            let drawn = frame.size.width > 10.0 && frame.size.height > 10.0;
            let listed = cells
                .iter()
                .any(|other| Retained::as_ptr(other) == Retained::as_ptr(cell));
            format!("{:?}, drawn {drawn}, among them {listed}", label(cell))
        });
        format!(
            "a11y: table {:?} of {} rows and {} cells, at {at}\n",
            label(view),
            rows.len(),
            cells.len(),
        )
    }

    /// The window, frame and all, as a PNG — for a person to look at; the assertions are made on
    /// the saved document. Caching a view into a bitmap needs no Screen Recording permission.
    fn snap(app: &NSApplication, drive: &Drive, name: &str) -> Result<(), String> {
        let window = window(app)?;
        picture(&window, &drive.out.join(format!("{name}.png")))?;
        for (n, child) in window.childWindows().iter().flatten().enumerate() {
            picture(&child, &drive.out.join(format!("{name}-popover-{n}.png")))?;
        }
        Ok(())
    }

    fn picture(window: &NSWindow, path: &std::path::Path) -> Result<(), String> {
        let content = window
            .contentView()
            .ok_or("the window has no content view")?;
        // SAFETY: `superview` is an ordinary read of the view hierarchy.
        let frame: Retained<NSView> = unsafe { content.superview() }.unwrap_or(content);
        let bounds = frame.bounds();
        let rep = frame
            .bitmapImageRepForCachingDisplayInRect(bounds)
            .ok_or("the window would not cache into a bitmap")?;
        frame.cacheDisplayInRect_toBitmapImageRep(bounds, &rep);
        // SAFETY: an empty property dictionary is the documented "no options".
        let png = unsafe {
            rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
        }
        .ok_or("no PNG of the window")?;
        std::fs::write(path, png.to_vec()).map_err(|error| format!("{}: {error}", path.display()))
    }

    /// One line of what a step left: the window, whether the document is edited, and where the
    /// selection is — what drives assert on.
    fn transcript(app: &NSApplication, document: Option<&NSDocument>) -> String {
        let title = window(app).map_or_else(|_| "no window".to_owned(), |w| w.title().to_string());
        let edited = document.is_some_and(objc2_app_kit::NSDocument::isDocumentEdited);
        let selection = document
            .and_then(|document| document.downcast_ref::<Document>())
            .map_or_else(|| "no grid".to_owned(), Document::selection_text);
        let heard = super::heard();
        format!("window {title:?}, edited {edited}, heard [{heard}], selection {selection}")
    }

    /// Which object has the keyboard — its class's name, for the first line of a transcript,
    /// since a key that changed nothing is otherwise silent about where it went.
    fn responder(app: &NSApplication) -> String {
        window(app)
            .ok()
            .and_then(|window| window.firstResponder())
            .map_or_else(
                || "nothing".to_owned(),
                |responder| responder.class().name().to_string_lossy().into_owned(),
            )
    }

    /// Open the file at `path` as a person does, and say how long the windows went without an answer
    /// while it was read, and while its window was made.
    fn open(
        app: &NSApplication,
        mtm: MainThreadMarker,
        path: &str,
        give_up: bool,
    ) -> Result<String, String> {
        let controller = NSDocumentController::sharedDocumentController(mtm)
            .downcast::<crate::document::Controller>()
            .map_err(|_| "there is no document controller")?;
        let before = controller.documents().count();
        let started = Instant::now();
        controller.open_later(std::path::Path::new(path));
        let (mut longest, mut said, mut last) = (Duration::ZERO, false, Duration::ZERO);
        while let Some(says) = controller.is_opening() {
            longest = longest.max(last);
            said |= says;
            if says && give_up {
                controller.give_up(None);
            }
            if started.elapsed() > Duration::from_secs(100) {
                return Err(format!("{path} is still being opened"));
            }
            let turn = Instant::now();
            pump(app, 0.01);
            last = turn.elapsed();
        }
        let took = started.elapsed().as_millis();
        pump(app, 1.0);
        Ok(format!(
            "open: {took} ms, without an answer {} ms reading and {} ms showing, said so {said}, \
             documents {before} then {}",
            longest.as_millis(),
            last.as_millis(),
            controller.documents().count(),
        ))
    }

    /// What a script types once a recalculation runs.
    static MEANWHILE: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// Put what the script types during a recalculation on the queue, where a keyboard would.
    pub fn meanwhile(app: &NSApplication) {
        let words = std::mem::take(&mut *MEANWHILE.lock().unwrap());
        let Some(window) = (!words.is_empty()).then(|| window(app).ok()).flatten() else {
            return;
        };
        for word in words {
            let done = Key {
                mods: Mods::default(),
                name: "return".to_owned(),
            };
            for stroke in word.chars().map(stroke_for).chain([stroke(&done)]) {
                for event in strokes(&window, &stroke).into_iter().flatten() {
                    app.postEvent_atStart(&event, false);
                }
            }
        }
    }

    /// How long a recalculation took, how long the windows went without an answer, and how many
    /// events wait for it.
    pub fn recalculated(took: Duration, longest: Duration, held: usize) {
        if playing() {
            println!("{}", crate::script::recalculated(took, longest, held));
        }
    }

    /// Whether a script is playing.
    static PLAYING: AtomicBool = AtomicBool::new(false);

    pub fn playing() -> bool {
        PLAYING.load(Ordering::Relaxed)
    }

    /// Replay `drive`'s script against the application `launch` just opened, and answer the
    /// process's exit code: zero when every step ran.
    pub fn replay(mtm: MainThreadMarker, drive: &Drive, document: Option<&NSDocument>) -> i32 {
        let script = match std::fs::read_to_string(&drive.script) {
            Ok(script) => script,
            Err(error) => {
                eprintln!("grind-mac: {}: {error}", drive.script.display());
                return 2;
            }
        };
        let steps = match parse(&script) {
            Ok(steps) => steps,
            Err((line, message)) => {
                eprintln!("grind-mac: {}:{line}: {message}", drive.script.display());
                return 2;
            }
        };
        if let Err(error) = std::fs::create_dir_all(&drive.out) {
            eprintln!("grind-mac: {}: {error}", drive.out.display());
            return 2;
        }
        PLAYING.store(true, Ordering::Relaxed);
        let app = NSApplication::sharedApplication(mtm);
        app.activate();
        // Deprecated, and still the one call that may take focus from a runner's own session;
        // a window that cannot be key is driven anyway (`send`), and the first line says which.
        #[expect(
            deprecated,
            reason = "the one call that may take focus from a runner's own session"
        )]
        app.activateIgnoringOtherApps(true);
        if let Ok(window) = window(&app) {
            window.makeKeyAndOrderFront(None);
        }
        pump(&app, 1.0);
        let is_key = window(&app).is_ok_and(|window| window.isKeyWindow());
        // How many documents and windows there are: one each, for a drive that opened one
        // file. Two is how AppKit opening the command line a second time once showed itself.
        let documents = NSDocumentController::sharedDocumentController(mtm)
            .documents()
            .count();
        println!(
            "start: {}, active {}, key window {is_key}, keyboard {}, documents {documents}, windows {}",
            transcript(&app, document),
            app.isActive(),
            responder(&app),
            app.windows().count()
        );
        for (at, step) in steps.iter().enumerate() {
            let done = match step {
                Step::Key(named) => key(&app, &stroke(named)),
                Step::Type(text) => text.chars().try_for_each(|c| key(&app, &stroke_for(c))),
                Step::Click { x, y } => click(&app, document, *x, *y),
                Step::Menu(path) => menu(&app, path),
                Step::Wait(seconds) => {
                    pump(&app, *seconds);
                    Ok(())
                }
                Step::Snap(name) => snap(&app, drive, name),
                Step::Mark(text) => mark(&app, text),
                Step::Commit(text) => commit(&app, text),
                Step::Meanwhile(words) => {
                    MEANWHILE.lock().unwrap().clone_from(words);
                    Ok(())
                }
                Step::Accessibility => accessibility(&app, document).map(|line| println!("{line}")),
                Step::Sidebar(text) => document
                    .and_then(|document| document.downcast_ref::<Document>())
                    .ok_or_else(|| "there is no document".to_owned())
                    .and_then(|document| {
                        // Problems are found on a worker, so their rows come later.
                        let until = Instant::now() + Duration::from_secs(5);
                        loop {
                            let chosen = document.choose_place(text);
                            if chosen.is_ok() || Instant::now() > until {
                                return chosen;
                            }
                            pump(&app, 0.05);
                        }
                    }),
                Step::Open(path, give_up) => {
                    open(&app, mtm, path, *give_up).map(|line| println!("{line}"))
                }
                Step::Save => match document {
                    Some(document) => {
                        // SAFETY: `saveDocument:` is an action, and a nil sender is allowed.
                        unsafe { document.saveDocument(None) };
                        Ok(())
                    }
                    None => Err("there is no document to save".into()),
                },
            };
            // Every step lets the run loop turn a little, so what it caused has happened before
            // the next one — and before the transcript says what the step left behind.
            pump(&app, 0.2);
            println!("step {}: {step:?} → {}", at + 1, transcript(&app, document));
            if let Err(message) = done {
                eprintln!("grind-mac: step {}: {message}", at + 1);
                return 1;
            }
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::SHIFT_CMD;
    use crate::script::{self, Step};

    #[test]
    fn named_keys_are_the_characters_appkit_reports() {
        let pressed = |line: &str| match script::parse(line).unwrap().remove(0) {
            Step::Key(key) => stroke(&key),
            other => panic!("{other:?}"),
        };
        let left = pressed("key left");
        assert_eq!((left.characters.as_str(), left.code), ("\u{f702}", 0x7b));
        let undo = pressed("key cmd+shift+z");
        assert_eq!((undo.mods, undo.code), (SHIFT_CMD, 0x06));
        for name in script::NAMED {
            assert!(NAMED.iter().any(|(known, ..)| known == name), "{name}");
        }
    }

    #[test]
    fn a_capital_is_typed_with_shift() {
        let stroke = stroke_for('T');
        assert!(stroke.mods.shift);
        assert_eq!((stroke.characters.as_str(), stroke.code), ("T", 0x11));
        assert_eq!(stroke_for(' ').code, 0x31, "the space bar");
        assert_eq!(
            stroke_for('€').code,
            0,
            "no ANSI key, and AppKit reads the text"
        );
    }
}
