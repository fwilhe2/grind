// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! One line asked for, and a sentence said: an `NSAlert`, which is the platform's own shape for
//! both — a sheet's new name, an address on a page, a column's width, a name for a range, a
//! table's size. One function, so every question in the shell looks and behaves alike.

use grind_core::{said, tr};
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSFont, NSPopUpButton, NSTextField, NSTextView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

/// Ask for one line: `title` and `detail` above a field holding `initial`, answered with
/// `action` or Cancel. The answer trimmed, or `None` when cancelled or left empty.
pub fn ask(
    mtm: MainThreadMarker,
    title: &str,
    detail: &str,
    action: &str,
    initial: &str,
) -> Option<String> {
    edit(mtm, title, detail, action, initial).filter(|answer| !answer.is_empty())
}

/// [`ask`], where an empty answer is one too.
pub fn edit(
    mtm: MainThreadMarker,
    title: &str,
    detail: &str,
    action: &str,
    initial: &str,
) -> Option<String> {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(detail));
    alert.addButtonWithTitle(&NSString::from_str(action));
    alert.addButtonWithTitle(&NSString::from_str(tr!("Cancel")));
    let field = NSTextField::textFieldWithString(&NSString::from_str(initial), mtm);
    field.setFrame(NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(240.0, 24.0),
    ));
    alert.setAccessoryView(Some(&field));
    alert.window().setInitialFirstResponder(Some(&field));
    (alert.runModal() == NSAlertFirstButtonReturn)
        .then(|| field.stringValue().to_string().trim().to_owned())
}

/// Ask for one of `items`: a pop-up under an alert, `initial` chosen, answered with `action` or
/// Cancel. The chosen row's index, or `None` when cancelled.
pub fn pick(
    mtm: MainThreadMarker,
    title: &str,
    detail: &str,
    action: &str,
    items: &[String],
    initial: usize,
) -> Option<usize> {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(detail));
    alert.addButtonWithTitle(&NSString::from_str(action));
    alert.addButtonWithTitle(&NSString::from_str(tr!("Cancel")));
    let popup = NSPopUpButton::initWithFrame_pullsDown(
        NSPopUpButton::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(320.0, 26.0)),
        false,
    );
    for item in items {
        popup.addItemWithTitle(&NSString::from_str(item));
    }
    popup.selectItemAtIndex(isize::try_from(initial).unwrap_or(0));
    alert.setAccessoryView(Some(&popup));
    (alert.runModal() == NSAlertFirstButtonReturn)
        .then(|| usize::try_from(popup.indexOfSelectedItem()).ok())
        .flatten()
}

/// A long read-only text under `title`, scrolling, selectable so it can be copied — the import
/// report.
pub fn read(mtm: MainThreadMarker, title: &str, text: &str) {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    let scroll = NSTextView::scrollableTextView(mtm);
    scroll.setFrame(NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(460.0, 320.0),
    ));
    scroll.setBorderType(objc2_app_kit::NSBorderType::BezelBorder);
    if let Some(view) = scroll
        .documentView()
        .and_then(|view| view.downcast::<NSTextView>().ok())
    {
        view.setString(&NSString::from_str(text));
        view.setFont(Some(&NSFont::systemFontOfSize(NSFont::systemFontSize())));
        view.setRichText(false);
        view.setEditable(false);
    }
    alert.setAccessoryView(Some(&scroll));
    alert.runModal();
}

/// Say what went wrong, in an alert with nothing to answer but OK.
pub fn tell(mtm: MainThreadMarker, message: &str, detail: &str) {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(message));
    alert.setInformativeText(&NSString::from_str(detail));
    alert.runModal();
}

/// File ▸ Document Properties…: the [`grind_core::odf::Meta::editable`] fields, a label beside
/// each, and the rest read-only above them; what changed on Save, `None` when cancelled or
/// nothing did.
pub fn properties(
    mtm: MainThreadMarker,
    meta: &grind_core::odf::Meta,
) -> Option<grind_core::odf::MetaChanges> {
    use objc2_app_kit::NSView;
    const LABEL_W: f64 = 96.0;
    const FIELD_W: f64 = 300.0;
    const ROW_H: f64 = 24.0;
    const GAP: f64 = 8.0;
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(tr!("Document Properties")));
    let read_only: Vec<String> = meta
        .read_only_rows()
        .into_iter()
        .map(|(label, value)| format!("{}: {value}", said(label)))
        .collect();
    alert.setInformativeText(&NSString::from_str(&read_only.join("\n")));
    alert.addButtonWithTitle(&NSString::from_str(tr!("Save")));
    alert.addButtonWithTitle(&NSString::from_str(tr!("Cancel")));
    let fields = meta.editable();
    let height = fields.len() as f64 * (ROW_H + GAP) - GAP;
    let accessory = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(LABEL_W + GAP + FIELD_W, height),
        ),
    );
    // Bottom up: an alert's accessory view is not flipped.
    let entries: Vec<_> = fields
        .iter()
        .enumerate()
        .map(|(at, (label, value))| {
            let y = height - (at as f64 + 1.0) * ROW_H - at as f64 * GAP;
            let name = NSTextField::labelWithString(&NSString::from_str(said(label)), mtm);
            name.setFrame(NSRect::new(
                NSPoint::new(0.0, y + 3.0),
                NSSize::new(LABEL_W, ROW_H - 6.0),
            ));
            let field = NSTextField::textFieldWithString(&NSString::from_str(value), mtm);
            field.setFrame(NSRect::new(
                NSPoint::new(LABEL_W + GAP, y),
                NSSize::new(FIELD_W, ROW_H),
            ));
            accessory.addSubview(&name);
            accessory.addSubview(&field);
            field
        })
        .collect();
    alert.setAccessoryView(Some(&accessory));
    alert.layout();
    if let Some(first) = entries.first() {
        alert.window().setInitialFirstResponder(Some(first));
    }
    if alert.runModal() != NSAlertFirstButtonReturn {
        return None;
    }
    let typed: [String; 5] = std::array::from_fn(|at| {
        entries
            .get(at)
            .map_or_else(String::new, |field| field.stringValue().to_string())
    });
    Some(grind_core::odf::MetaChanges::edited(meta, typed)).filter(|changes| !changes.is_empty())
}

/// Grind ▸ Settings…: every setting beside its label, a pop-up for a switch or a choice and a
/// field for the rest; one a variable decides shows why instead. The settings changed on Save,
/// each `(key, value as typed)`.
pub fn settings(mtm: MainThreadMarker) -> Vec<(&'static str, String)> {
    use grind_spell::preference::{Control, preferences};
    use objc2_app_kit::NSView;
    const LABEL_W: f64 = 260.0;
    const FIELD_W: f64 = 240.0;
    const ROW_H: f64 = 24.0;
    const GAP: f64 = 8.0;
    enum Row {
        Pick(objc2::rc::Retained<NSPopUpButton>, Vec<&'static str>),
        Field(objc2::rc::Retained<NSTextField>),
        Locked,
    }
    let all = preferences();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(tr!("Settings")));
    alert.setInformativeText(&NSString::from_str(tr!("For every document you open.")));
    alert.addButtonWithTitle(&NSString::from_str(tr!("Save")));
    alert.addButtonWithTitle(&NSString::from_str(tr!("Cancel")));
    let height = all.len() as f64 * (ROW_H + GAP) - GAP;
    let accessory = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(LABEL_W + GAP + FIELD_W, height),
        ),
    );
    let frame = |at: usize, x: f64, w: f64| {
        let y = height - (at as f64 + 1.0) * ROW_H - at as f64 * GAP;
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, ROW_H))
    };
    let rows: Vec<Row> = all
        .iter()
        .enumerate()
        .map(|(at, one)| {
            let name = NSTextField::labelWithString(&NSString::from_str(said(one.about)), mtm);
            name.setFrame(frame(at, 0.0, LABEL_W));
            accessory.addSubview(&name);
            let control_at = frame(at, LABEL_W + GAP, FIELD_W);
            if let Some(variable) = &one.locked {
                let why = tr!(
                    "{value} — {variable} is set and decides",
                    value = one.value,
                    variable = variable
                );
                let label = NSTextField::labelWithString(&NSString::from_str(&why), mtm);
                label.setFrame(control_at);
                accessory.addSubview(&label);
                return Row::Locked;
            }
            let choices: Vec<(&'static str, &'static str)> = match &one.control {
                Control::Switch => vec![("on", tr!("On")), ("off", tr!("Off"))],
                Control::Choice(choices) => choices.clone(),
                Control::Text => {
                    let field =
                        NSTextField::textFieldWithString(&NSString::from_str(&one.value), mtm);
                    field.setFrame(control_at);
                    accessory.addSubview(&field);
                    return Row::Field(field);
                }
            };
            let popup = NSPopUpButton::initWithFrame_pullsDown(
                NSPopUpButton::alloc(mtm),
                control_at,
                false,
            );
            for (_, label) in &choices {
                popup.addItemWithTitle(&NSString::from_str(said(label)));
            }
            let now = choices
                .iter()
                .position(|(value, _)| *value == one.value)
                .unwrap_or(0);
            popup.selectItemAtIndex(isize::try_from(now).unwrap_or(0));
            accessory.addSubview(&popup);
            Row::Pick(popup, choices.into_iter().map(|(value, _)| value).collect())
        })
        .collect();
    alert.setAccessoryView(Some(&accessory));
    alert.layout();
    if alert.runModal() != NSAlertFirstButtonReturn {
        return Vec::new();
    }
    all.iter()
        .zip(&rows)
        .filter_map(|(one, row)| {
            let typed = match row {
                Row::Pick(popup, values) => usize::try_from(popup.indexOfSelectedItem())
                    .ok()
                    .and_then(|at| values.get(at))
                    .map(|value| (*value).to_owned())?,
                Row::Field(field) => field.stringValue().to_string().trim().to_owned(),
                Row::Locked => return None,
            };
            (typed != one.value).then_some((one.key, typed))
        })
        .collect()
}
