// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A file dropped on a document's page or grid: a document opens in a window of its own, as File ▸
//! Open would open it; a picture goes into a text document; anything else is refused in words
//! (`grind_open::dropped`).

use grind_core::tr;
use std::path::{Path, PathBuf};

use grind_core::DocumentKind;
use objc2::MainThreadMarker;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSDocumentController, NSDragOperation, NSDraggingInfo, NSPasteboardTypeFileURL, NSView,
};
use objc2_foundation::{NSArray, NSURL};

use crate::document::Controller;
use crate::prompt;

/// Let `view` take files dragged from the Finder.
pub fn accept(view: &NSView) {
    // SAFETY: the pasteboard type is AppKit's own constant.
    let kind = unsafe { NSPasteboardTypeFileURL };
    view.registerForDraggedTypes(&NSArray::from_slice(&[kind]));
}

/// The file a drag carries, as a path — a Finder drag carries a file reference URL, resolved here.
fn path(info: &ProtocolObject<dyn NSDraggingInfo>) -> Option<PathBuf> {
    // SAFETY: as in `accept`.
    let kind = unsafe { NSPasteboardTypeFileURL };
    let url = info.draggingPasteboard().stringForType(kind)?;
    NSURL::URLWithString(&url)?.filePathURL()?.to_file_path()
}

/// `draggingEntered:`'s answer: a copy for a drag that carries a file, nothing otherwise.
pub fn operation(info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
    match path(info) {
        Some(_) => NSDragOperation::Copy,
        None => NSDragOperation::None,
    }
}

/// `performDragOperation:` over a document of kind `onto`; `insert` puts a picture in.
pub fn perform(
    info: &ProtocolObject<dyn NSDraggingInfo>,
    onto: DocumentKind,
    insert: impl FnOnce(&Path),
    mtm: MainThreadMarker,
) -> bool {
    let Some(path) = path(info) else {
        return false;
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            prompt::tell(
                mtm,
                tr!("That file could not be read."),
                &format!("{}: {error}", path.display()),
            );
            return false;
        }
    };
    let name = path.display().to_string();
    match grind_open::dropped(&name, &bytes, Some(onto)) {
        grind_open::Dropped::Open => {
            let controller = NSDocumentController::sharedDocumentController(mtm);
            if let Ok(controller) = controller.downcast::<Controller>()
                && let Err(message) = controller.open_path(&path)
            {
                prompt::tell(mtm, tr!("The document could not be opened."), &message);
            }
        }
        grind_open::Dropped::Insert => insert(&path),
        grind_open::Dropped::Refuse => prompt::tell(
            mtm,
            tr!("That file cannot be dropped here."),
            &grind_open::refusal(&name, Some(onto)),
        ),
    }
    true
}
