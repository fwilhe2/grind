// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `--drive`: a script of keys, clicks and menu items played into the real window, for a machine
//! with nobody in front of it (`doc/windows-shell.md`). The script's language is `script.rs`'s.
//!
//! **The script runs on a thread of its own** and posts what a keyboard and a mouse would, so a
//! dialog's or a menu's own message loop is driven like the window's. What the program would say
//! in a box goes to standard error and fails the run, as do a message that found the window's
//! state borrowed ([`reentered`]), a dialog left open and a window that stops answering.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::script::Key;

/// Whether a script is playing.
static PLAYING: AtomicBool = AtomicBool::new(false);
/// How many messages found the window's state borrowed.
static REENTERED: AtomicUsize = AtomicUsize::new(0);

pub fn playing() -> bool {
    PLAYING.load(Ordering::Relaxed)
}

/// A message arrived while the window's state was borrowed, and was not acted on.
pub fn reentered() {
    REENTERED.fetch_add(1, Ordering::Relaxed);
}

/// How long a recalculation took, how long the window went without looking at its messages, and how
/// many of them wait for it.
#[cfg(windows)]
pub fn recalculated(took: std::time::Duration, longest: std::time::Duration, held: usize) {
    if playing() {
        println!("{}", crate::script::recalculated(took, longest, held));
    }
}

/// The virtual-key code of a script's key: `winuser.h`'s, where a letter's is its capital.
fn virtual_key(key: &Key) -> Result<u16, String> {
    if key.mods.command {
        return Err("Windows has no cmd key".into());
    }
    let named = match key.name.as_str() {
        "return" => 0x0d,
        "tab" => 0x09,
        "space" => 0x20,
        "delete" => 0x08,
        "forwarddelete" => 0x2e,
        "escape" => 0x1b,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        // Where a US keyboard has it.
        ";" => 0xba,
        _ => 0,
    };
    if named != 0 {
        return Ok(named);
    }
    if let Some(number) = key
        .name
        .strip_prefix('f')
        .and_then(|n| n.parse::<u16>().ok())
    {
        return Ok(0x70 + number - 1);
    }
    match key.name.chars().next() {
        Some(c) if c.is_ascii_alphanumeric() => Ok(c.to_ascii_uppercase() as u16),
        _ => Err(format!("`{}` has no key here; type it", key.name)),
    }
}

#[cfg(windows)]
pub use play::{complain, message, start};

#[cfg(windows)]
mod play {
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{BitBlt, GetDC, ReleaseDC, SRCCOPY};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardState, IsWindowEnabled, SetKeyboardState, VK_CONTROL, VK_LCONTROL, VK_LMENU,
        VK_LSHIFT, VK_MENU, VK_SHIFT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GUITHREADINFO, GetClassNameW, GetGUIThreadInfo, GetLastActivePopup, GetWindowRect,
        GetWindowTextW, GetWindowThreadProcessId, PostMessageW, SMTO_ABORTIFHUNG,
        SMTO_NOTIMEOUTIFNOTHUNG, SendMessageTimeoutW, SetForegroundWindow, WM_APP, WM_CHAR,
        WM_COMMAND, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    use grind_core::DocumentKind;

    use super::{PLAYING, REENTERED, virtual_key};
    use crate::args::Drive;
    use crate::gdi::Dib;
    use crate::menu::{self, Surface};
    use crate::script::{Mods, Step};

    /// What the playing thread asks of the window's: one message, its verb in `wparam`.
    const WM_DRIVE: u32 = WM_APP + 90;
    const TURN: usize = 0;
    const HOLD: usize = 1;
    const FIND: usize = 2;
    const SURFACE: usize = 3;

    /// How long a window may take to answer before the run has failed.
    const PATIENCE: Duration = Duration::from_secs(30);

    static TURNS: AtomicU32 = AtomicU32::new(0);
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// The window has something to say that nobody would dismiss.
    pub fn complain(text: &str) {
        eprintln!("grind-win32: {text}");
        if let Ok(mut said) = SAID.lock() {
            said.push(text.to_owned());
        }
    }

    /// The window's half: `None` for a message that is not the script's.
    pub fn message(message: u32, wparam: WPARAM, lparam: LPARAM, window: HWND) -> Option<LRESULT> {
        if message != WM_DRIVE {
            return None;
        }
        Some(match wparam.0 {
            TURN => {
                TURNS.fetch_add(1, Ordering::SeqCst);
                LRESULT(0)
            }
            HOLD => {
                hold(lparam.0);
                LRESULT(0)
            }
            FIND => {
                let (x, y) = crate::win::document_corner(window);
                LRESULT(((y as isize) << 16) | x as isize)
            }
            _ => LRESULT(match crate::win::surface(window) {
                Surface::Welcome => 0,
                Surface::Document(DocumentKind::Text) => 1,
                Surface::Markdown => 2,
                Surface::Document(_) => 3,
            }),
        })
    }

    /// Hold down the modifiers in `bits` for this thread, and let go of the others.
    fn hold(bits: isize) {
        let mut keys = [0u8; 256];
        // SAFETY: a buffer of the 256 bytes both calls want.
        unsafe {
            let _ = GetKeyboardState(&mut keys);
            for (bit, both, left) in [
                (1, VK_CONTROL, VK_LCONTROL),
                (2, VK_SHIFT, VK_LSHIFT),
                (4, VK_MENU, VK_LMENU),
            ] {
                let down = if bits & bit == 0 { 0 } else { 0x80 };
                keys[usize::from(both.0)] = down;
                keys[usize::from(left.0)] = down;
            }
            let _ = SetKeyboardState(&keys);
        }
    }

    /// Play `drive`'s script into `window`, and end the process with what came of it.
    pub fn start(window: HWND, drive: Drive) {
        PLAYING.store(true, Ordering::Relaxed);
        // A window's handle is a number to any thread; only its messages are its own thread's.
        let window = window.0 as isize;
        std::thread::spawn(move || {
            let player = Player {
                window: HWND(window as *mut std::ffi::c_void),
                out: &drive.out,
            };
            let code = match player.play(&drive.script) {
                Ok(()) => 0,
                Err(why) => {
                    eprintln!("grind-win32: {}: {why}", drive.script.display());
                    let _ = player.snap("failed");
                    1
                }
            };
            std::process::exit(code);
        });
    }

    struct Player<'a> {
        window: HWND,
        out: &'a Path,
    }

    impl Player<'_> {
        fn play(&self, script: &Path) -> Result<(), String> {
            let text = std::fs::read_to_string(script).map_err(|error| error.to_string())?;
            let steps =
                crate::script::parse(&text).map_err(|(line, why)| format!("line {line}: {why}"))?;
            std::fs::create_dir_all(self.out)
                .map_err(|error| format!("{}: {error}", self.out.display()))?;
            // SAFETY: a live window; not being given the foreground is an answer.
            let front = unsafe { SetForegroundWindow(self.window) }.as_bool();
            self.settle()?;
            println!("start: {}, foreground {front}", self.stands());
            for (at, step) in steps.iter().enumerate() {
                let done = self
                    .step(step)
                    .and_then(|()| self.settle())
                    .and_then(|()| Self::unsaid());
                println!("step {}: {step:?} → {}", at + 1, self.stands());
                done.map_err(|why| format!("step {}: {why}", at + 1))?;
            }
            // SAFETY: a live window.
            if !unsafe { IsWindowEnabled(self.window) }.as_bool() {
                return Err("a dialog is still open at the end".into());
            }
            match REENTERED.load(Ordering::Relaxed) {
                0 => Ok(()),
                count => Err(format!(
                    "{count} messages came while the window's state was borrowed, and were dropped"
                )),
            }
        }

        fn step(&self, step: &Step) -> Result<(), String> {
            match step {
                Step::Key(key) => self.press(virtual_key(key)?, key.mods),
                Step::Type(text) => {
                    let mut units = [0; 2];
                    for c in text.chars() {
                        for unit in c.encode_utf16(&mut units) {
                            Self::post(self.focus(), WM_CHAR, usize::from(*unit), 1)?;
                        }
                        self.settle()?;
                    }
                    Ok(())
                }
                Step::Click { x, y } => {
                    let found = self.send(FIND, 0)?;
                    let (left, top) = (found & 0xffff, (found >> 16) & 0xffff);
                    let at = ((top + *y as isize) << 16) | ((left + *x as isize) & 0xffff);
                    Self::post(self.window, WM_LBUTTONDOWN, 1, at)?;
                    Self::post(self.window, WM_LBUTTONUP, 0, at)
                }
                Step::Menu(path) => {
                    let command = menu::find(path, self.surface()?)?;
                    Self::post(self.window, WM_COMMAND, usize::from(command.id()), 0)
                }
                Step::Save => {
                    let save = usize::from(menu::Command::Save.id());
                    Self::post(self.window, WM_COMMAND, save, 0)
                }
                Step::Wait(seconds) => {
                    std::thread::sleep(Duration::from_secs_f64(*seconds));
                    Ok(())
                }
                Step::Snap(name) => self.snap(name),
                Step::Accessibility => {
                    let read = crate::uia::read_back(self.window);
                    println!("{}", read.map_err(|error| error.to_string())?);
                    Ok(())
                }
                Step::Mark(_)
                | Step::Commit(_)
                | Step::Sidebar(_)
                | Step::Open(..)
                | Step::Meanwhile(_) => Err("this step is the Mac's alone".into()),
            }
        }

        /// What the window shows, which decides what its menus have.
        fn surface(&self) -> Result<Surface, String> {
            Ok(match self.send(SURFACE, 0)? {
                0 => Surface::Welcome,
                1 => Surface::Document(DocumentKind::Text),
                2 => Surface::Markdown,
                _ => Surface::Document(DocumentKind::Spreadsheet),
            })
        }

        /// Where a key goes: the menu that is open, or whatever has the keyboard.
        fn focus(&self) -> HWND {
            let mut info = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            // SAFETY: a live window, and a local of the size it says.
            let known = unsafe {
                let thread = GetWindowThreadProcessId(self.window, None);
                GetGUIThreadInfo(thread, &raw mut info).is_ok()
            };
            [info.hwndMenuOwner, info.hwndFocus, info.hwndActive]
                .into_iter()
                .find(|hwnd| known && !hwnd.is_invalid())
                .unwrap_or(self.window)
        }

        fn press(&self, key: u16, mods: Mods) -> Result<(), String> {
            let bits = [(mods.control, 1), (mods.shift, 2), (mods.option, 4)]
                .into_iter()
                .filter_map(|(on, bit)| on.then_some(bit))
                .sum::<isize>();
            self.send(HOLD, bits)?;
            let to = self.focus();
            // Bit 29 is Alt held, 30 and 31 a key that was down and is let go.
            let (down, up, alt) = if mods.option && !mods.control {
                (WM_SYSKEYDOWN, WM_SYSKEYUP, 1 << 29)
            } else {
                (WM_KEYDOWN, WM_KEYUP, 0)
            };
            Self::post(to, down, usize::from(key), 1 | alt)?;
            self.settle()?;
            // The key may have closed what had the keyboard, and a key up there says nothing.
            let _ = Self::post(to, up, usize::from(key), 1 | alt | (3 << 30));
            self.settle()?;
            self.send(HOLD, 0).map(|_| ())
        }

        fn post(to: HWND, message: u32, w: usize, l: isize) -> Result<(), String> {
            // SAFETY: posting copies its arguments; a window that is gone is an error.
            unsafe { PostMessageW(Some(to), message, WPARAM(w), LPARAM(l)) }
                .map_err(|error| format!("nothing took the message: {error}"))
        }

        /// Ask the window's thread, and wait for the answer.
        fn send(&self, verb: usize, l: isize) -> Result<isize, String> {
            let mut answer = 0;
            // SAFETY: a live window and a live local.
            let sent = unsafe {
                SendMessageTimeoutW(
                    self.window,
                    WM_DRIVE,
                    WPARAM(verb),
                    LPARAM(l),
                    SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG,
                    PATIENCE.as_millis() as u32,
                    Some(&raw mut answer),
                )
            };
            if sent.0 == 0 {
                return Err("the window does not answer".into());
            }
            Ok(answer as isize)
        }

        /// Wait until everything posted so far has been handled, and what that posted in turn.
        fn settle(&self) -> Result<(), String> {
            for _ in 0..3 {
                let before = TURNS.load(Ordering::SeqCst);
                Self::post(self.window, WM_DRIVE, TURN, 0)?;
                let since = Instant::now();
                while TURNS.load(Ordering::SeqCst) == before {
                    if since.elapsed() > PATIENCE {
                        return Err("the window stopped answering".into());
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            Ok(())
        }

        /// What the window said that nobody dismissed.
        fn unsaid() -> Result<(), String> {
            let said = SAID.lock().map(|mut said| std::mem::take(&mut *said));
            match said {
                Ok(said) if !said.is_empty() => Err(format!("it said: {}", said.join("; "))),
                _ => Ok(()),
            }
        }

        /// The dialog that is open, or the window.
        fn shown(&self) -> HWND {
            // SAFETY: a live window; with no popup the answer is the window itself.
            unsafe { GetLastActivePopup(self.window) }
        }

        /// One line of what a step left: the title, and what has the keyboard.
        fn stands(&self) -> String {
            let read = |hwnd: HWND, class: bool| {
                let mut buffer = [0u16; 200];
                // SAFETY: the buffer is a live local and its length goes with it.
                let length = unsafe {
                    if class {
                        GetClassNameW(hwnd, &mut buffer)
                    } else {
                        GetWindowTextW(hwnd, &mut buffer)
                    }
                };
                String::from_utf16_lossy(&buffer[..usize::try_from(length).unwrap_or(0)])
            };
            format!(
                "window {:?}, keyboard {:?}",
                read(self.shown(), false),
                read(self.focus(), true)
            )
        }

        /// The screen where the window or its dialog is, as a `.bmp`: what a person would see.
        fn snap(&self, name: &str) -> Result<(), String> {
            // Painting is the last thing a window does, and the screen shows it a moment later.
            std::thread::sleep(Duration::from_millis(400));
            let mut at = RECT::default();
            // SAFETY: a live window, a live local, and the screen's own device context, given
            // back below.
            let bytes = unsafe {
                // A popup may close between being found and being measured.
                GetWindowRect(self.shown(), &raw mut at)
                    .or_else(|_| GetWindowRect(self.window, &raw mut at))
                    .map_err(|error| error.to_string())?;
                let (width, height) = (at.right - at.left, at.bottom - at.top);
                let dib = Dib::new(width, height).ok_or("no surface for the picture")?;
                let screen = GetDC(None);
                let copied = BitBlt(
                    dib.dc(),
                    0,
                    0,
                    width,
                    height,
                    Some(screen),
                    at.left,
                    at.top,
                    SRCCOPY,
                );
                ReleaseDC(None, screen);
                copied.map_err(|error| error.to_string())?;
                dib.bmp()
            };
            let path = self.out.join(format!("{name}.bmp"));
            std::fs::write(&path, bytes).map_err(|error| format!("{}: {error}", path.display()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::{Mods, NAMED};

    fn key(name: &str) -> Key {
        Key {
            mods: Mods::default(),
            name: name.to_owned(),
        }
    }

    #[test]
    fn every_key_a_script_can_name_is_one_here() {
        let mut seen = std::collections::HashSet::new();
        for name in NAMED {
            assert!(seen.insert(virtual_key(&key(name)).unwrap()), "{name}");
        }
        assert_eq!(virtual_key(&key("f7")), Ok(0x76));
        assert_eq!(virtual_key(&key("b")), Ok(0x42));
        assert_eq!(virtual_key(&key("5")), Ok(0x35));
        assert!(virtual_key(&key(",")).is_err());
        let mut mac = key("b");
        mac.mods.command = true;
        assert!(virtual_key(&mac).is_err());
    }
}
