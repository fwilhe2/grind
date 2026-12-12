// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The system clipboard, `CF_UNICODETEXT` and `HTML Format` — and the only file that touches
//! it, so "always closed, even on the early return" is a property of one file. The codec between
//! a rectangle and this module's `String` is `grind_sheet::clip`'s. `CF_UNICODETEXT` is what every
//! other spreadsheet reads (decision 6), so a copy here pastes into LibreOffice Calc or Excel and
//! back; `HTML Format` beside it carries a table into a word processor.

#[cfg(windows)]
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
#[cfg(windows)]
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
#[cfg(windows)]
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
#[cfg(windows)]
use windows::Win32::System::Ole::CF_UNICODETEXT;
#[cfg(windows)]
use windows::core::{PCWSTR, w};

/// `html` as `HTML Format` wants it: UTF-8 behind a header of byte offsets, the fragment being
/// what lies between `<body>` and `</body>`.
pub fn cf_html(html: &str) -> Vec<u8> {
    const START: &str = "<!--StartFragment-->";
    const END: &str = "<!--EndFragment-->";
    let open = html.find("<body>").map_or(0, |at| at + "<body>".len());
    let close = html
        .rfind("</body>")
        .filter(|&at| at >= open)
        .unwrap_or(html.len());
    let header = |numbers: [usize; 4]| {
        format!(
            "Version:0.9\r\nStartHTML:{:010}\r\nEndHTML:{:010}\r\nStartFragment:{:010}\r\nEndFragment:{:010}\r\n",
            numbers[0], numbers[1], numbers[2], numbers[3]
        )
    };
    let start_html = header([0; 4]).len();
    let start_fragment = start_html + open + START.len();
    let end_fragment = start_fragment + (close - open);
    let end_html = start_html + html.len() + START.len() + END.len();
    let mut out = header([start_html, end_html, start_fragment, end_fragment]);
    out.push_str(&html[..open]);
    out.push_str(START);
    out.push_str(&html[open..close]);
    out.push_str(END);
    out.push_str(&html[close..]);
    out.into_bytes()
}

/// Put `text` on the clipboard as `CF_UNICODETEXT`, and `html` beside it as `HTML Format`,
/// replacing what was there; `false` when another application had it open or an allocation
/// failed. `hwnd` is the owner Win32 asks for, so another application knows whom to ask to keep
/// rendering the data — which this shell does not do.
#[cfg(windows)]
pub fn set(hwnd: HWND, text: &str, html: Option<&str>) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` is a live slice of `u16`s, viewed as its own bytes for the copy below.
    let wide_bytes =
        unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2) };
    let html = html.map(|html| {
        let mut bytes = cf_html(html);
        bytes.push(0);
        bytes
    });
    // SAFETY: one `OpenClipboard`, closed on every path below. The block's `?`-shaped chain
    // stops at the first failure and `CloseClipboard` still runs, which is what keeps a half
    // finished copy from leaving the clipboard open for the rest of the process.
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let ok = (|| -> Option<()> {
            EmptyClipboard().ok()?;
            put(u32::from(CF_UNICODETEXT.0), wide_bytes)?;
            if let Some(html) = &html {
                put(RegisterClipboardFormatW(w!("HTML Format")), html)?;
            }
            Some(())
        })()
        .is_some();
        let _ = CloseClipboard();
        ok
    }
}

/// `bytes` on the open clipboard as `format`.
///
/// # Safety
///
/// The clipboard must be open and emptied by this process.
#[cfg(windows)]
unsafe fn put(format: u32, bytes: &[u8]) -> Option<()> {
    // SAFETY: moveable memory, which is what lets ownership pass to the system on success; the
    // copy stays inside the `bytes.len()` just allocated.
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
        let dest = GlobalLock(handle);
        if dest.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dest.cast(), bytes.len());
        let _ = GlobalUnlock(handle);
        SetClipboardData(format, Some(HANDLE(handle.0))).ok()?;
    }
    Some(())
}

/// The clipboard's `HTML Format`, header and all — the reader finds the table past it — or
/// `None` when it holds none.
#[cfg(windows)]
pub fn get_html(hwnd: HWND) -> Option<String> {
    // SAFETY: as `get_text`; the read stays inside the `GlobalSize` of the handle.
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return None;
        }
        let html = (|| -> Option<String> {
            let handle = GetClipboardData(RegisterClipboardFormatW(w!("HTML Format"))).ok()?;
            let size = GlobalSize(HGLOBAL(handle.0));
            let ptr = GlobalLock(HGLOBAL(handle.0));
            if ptr.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), size);
            let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
            let html = String::from_utf8_lossy(&bytes[..end]).into_owned();
            let _ = GlobalUnlock(HGLOBAL(handle.0));
            Some(html)
        })();
        let _ = CloseClipboard();
        html
    }
}

/// Read the clipboard's `CF_UNICODETEXT`, or `None` — another application's clipboard holds an
/// image, holds nothing, or the clipboard could not be opened at all.
#[cfg(windows)]
pub fn get_text(hwnd: HWND) -> Option<String> {
    // SAFETY: one `OpenClipboard`, closed on every path. The handle `GetClipboardData` returns
    // is owned by the clipboard, not by this call, so it is read and left alone rather than
    // freed.
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return None;
        }
        let text = (|| -> Option<String> {
            let handle = GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok()?;
            let ptr = GlobalLock(HGLOBAL(handle.0));
            if ptr.is_null() {
                return None;
            }
            let text = PCWSTR(ptr.cast()).to_string().ok();
            let _ = GlobalUnlock(HGLOBAL(handle.0));
            text
        })();
        let _ = CloseClipboard();
        text
    }
}

#[cfg(test)]
mod tests {
    use super::cf_html;

    #[test]
    fn the_header_points_at_the_document_and_the_fragment() {
        let html = grind_core::table_to_html(&[vec!["é".to_owned()]]);
        let bytes = cf_html(&html);
        let text = String::from_utf8(bytes.clone()).unwrap();
        let number = |key: &str| -> usize {
            let at = text.find(key).unwrap() + key.len();
            text[at..at + 10].parse().unwrap()
        };
        assert_eq!(
            &bytes[number("StartHTML:")..number("EndHTML:")],
            html.replace("<body>", "<body><!--StartFragment-->")
                .replace("</body>", "<!--EndFragment--></body>")
                .as_bytes()
        );
        assert_eq!(
            &bytes[number("StartFragment:")..number("EndFragment:")],
            "<table><tr><td>é</td></tr></table>".as_bytes()
        );
        assert_eq!(
            grind_core::table_from_html(&text),
            Some(vec![vec!["é".to_owned()]])
        );
    }
}
