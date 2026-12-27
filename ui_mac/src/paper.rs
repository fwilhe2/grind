// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Either kind of document on paper (`doc/pdf-export.md`): each pane hands in what makes its PDF.

use grind_core::tr;
use grind_print::{Properties, Report};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSModalResponseOK, NSSavePanel};
use objc2_foundation::NSString;

use crate::prompt;

pub type Made = Result<(Vec<u8>, Report), String>;

/// File ▸ Export as PDF…: the document typeset and written where the save panel says. A family
/// set in another face is said afterwards, since that is the one thing worth knowing about a
/// PDF that came out. A pop-up under the panel says how much of the document's properties
/// go with it.
pub fn export(mtm: MainThreadMarker, pdf: impl Fn(Properties) -> Made) {
    use objc2::MainThreadOnly;
    use objc2_app_kit::NSPopUpButton;
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    let panel = NSSavePanel::savePanel(mtm);
    panel.setNameFieldStringValue(&NSString::from_str(&format!("{}.pdf", tr!("Untitled"))));
    let choices = Properties::CHOICES;
    let popup = NSPopUpButton::initWithFrame_pullsDown(
        NSPopUpButton::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(360.0, 26.0)),
        false,
    );
    for choice in choices {
        popup.addItemWithTitle(&NSString::from_str(grind_core::said(choice.label())));
    }
    let remembered = Properties::remembered();
    let initial = choices.iter().position(|c| *c == remembered).unwrap_or(0);
    popup.selectItemAtIndex(isize::try_from(initial).unwrap_or(0));
    panel.setAccessoryView(Some(&popup));
    if panel.runModal() != NSModalResponseOK {
        return;
    }
    let Some(path) = panel.URL().and_then(|url| url.to_file_path()) else {
        return;
    };
    let properties = usize::try_from(popup.indexOfSelectedItem())
        .ok()
        .and_then(|at| choices.get(at).copied())
        .unwrap_or(remembered);
    let done = pdf(properties).and_then(|(bytes, report)| {
        grind_core::atomic::write(&path, bytes)
            .map(|()| report)
            .map_err(|error| format!("{}: {error}", path.display()))
    });
    match done {
        Ok(report) if !report.substitutions.is_empty() || report.missing_glyphs > 0 => {
            prompt::tell(mtm, tr!("The PDF was exported."), &report.summary());
        }
        Ok(_) => {}
        Err(why) => prompt::tell(mtm, tr!("That could not be exported."), &why),
    }
}

/// File ▸ Print…: the same PDF handed to the system's print panel through PDFKit — so the
/// panel's own preview is the PDF, page for page, rather than a second drawing of the page.
pub fn print(mtm: MainThreadMarker, pdf: impl Fn(Properties) -> Made) {
    use objc2::AllocAnyThread;
    use objc2_foundation::NSData;
    use objc2_pdf_kit::{PDFDocument, PDFPrintScalingMode};
    let bytes = match pdf(Properties::remembered()) {
        Ok((bytes, _)) => bytes,
        Err(why) => return prompt::tell(mtm, tr!("That could not be printed."), &why),
    };
    let data = NSData::with_bytes(&bytes);
    // SAFETY: `data` is a complete PDF that outlives the document made from it.
    let Some(document) = (unsafe { PDFDocument::initWithData(PDFDocument::alloc(), &data) }) else {
        return prompt::tell(
            mtm,
            tr!("That could not be printed."),
            tr!("PDFKit refused the PDF."),
        );
    };
    // SAFETY: on the main thread, as the marker proves; the operation runs modally and is
    // done with the document when it returns.
    let operation = unsafe {
        document.printOperationForPrintInfo_scalingMode_autoRotate(
            None,
            PDFPrintScalingMode::PageScaleNone,
            true,
            mtm,
        )
    };
    if let Some(operation) = operation {
        operation.runOperation();
    }
}
