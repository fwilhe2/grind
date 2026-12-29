// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! One line asked for, and a sentence said: an `NSAlert`, which is the platform's own shape for
//! both — a sheet's new name, an address on a page, a column's width, a name for a range, a
//! table's size. One function, so every question in the shell looks and behaves alike.

use grind_core::{said, tr};
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertThirdButtonReturn, NSFont, NSPopUpButton,
    NSTextField, NSTextView,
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

/// Say what went wrong, in an alert with nothing to answer but OK. Nobody would press it while a
/// script plays, so there it ends the run.
pub fn tell(mtm: MainThreadMarker, message: &str, detail: &str) {
    if crate::drive::playing() {
        eprintln!("grind-mac: {message}");
        eprintln!("{detail}");
        std::process::exit(1);
    }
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

/// Grind ▸ Settings…, opened at `page`: every setting beside its label under its section's heading,
/// a pop-up for a switch or a choice and a field for the rest; one a variable decides shows why
/// instead. The settings changed, each `(key, value as typed)`, and whether *Personal Dictionary…*
/// saved them, which wants that opened next.
pub fn settings(
    mtm: MainThreadMarker,
    page: grind_spell::preference::Page,
) -> (Vec<(&'static str, String)>, bool) {
    use grind_spell::preference::{Control, Page, Preference, sections};
    use objc2_app_kit::{NSFont, NSTabView, NSTabViewItem, NSView};
    const LABEL_W: f64 = 260.0;
    const FIELD_W: f64 = 240.0;
    const ROW_H: f64 = 24.0;
    const GAP: f64 = 8.0;
    /// What the tabs and their frame take around a page.
    const TABS: (f64, f64) = (24.0, 48.0);
    enum Row {
        Pick(objc2::rc::Retained<NSPopUpButton>, Vec<&'static str>),
        Field(objc2::rc::Retained<NSTextField>),
        Locked,
    }
    let label = |text: &str| NSTextField::labelWithString(&NSString::from_str(text), mtm);
    let control = |one: &Preference, view: &NSView, at: NSRect| -> Row {
        if let Some(variable) = &one.locked {
            let why = tr!(
                "{value} — {variable} is set and decides",
                value = one.shown(),
                variable = variable
            );
            let label = label(&why);
            label.setFrame(at);
            view.addSubview(&label);
            return Row::Locked;
        }
        let choices: Vec<(&'static str, &'static str)> = match &one.control {
            Control::Switch => vec![("on", tr!("On")), ("off", tr!("Off"))],
            Control::Choice(choices) => choices.clone(),
            Control::Text => {
                let field = NSTextField::textFieldWithString(&NSString::from_str(&one.value), mtm);
                field.setFrame(at);
                view.addSubview(&field);
                return Row::Field(field);
            }
        };
        let popup = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), at, false);
        for (_, label) in &choices {
            popup.addItemWithTitle(&NSString::from_str(said(label)));
        }
        let now = choices
            .iter()
            .position(|(value, _)| *value == one.value)
            .unwrap_or(0);
        popup.selectItemAtIndex(isize::try_from(now).unwrap_or(0));
        view.addSubview(&popup);
        Row::Pick(popup, choices.into_iter().map(|(value, _)| value).collect())
    };

    let all = sections();
    // A heading, a sentence where there is one, and a line for each setting.
    let lines = |page: Page| -> usize {
        (all.iter().filter(|section| section.page == page))
            .map(|section| 1 + usize::from(section.about.is_some()) + section.rows.len())
            .sum()
    };
    let width = LABEL_W + GAP + FIELD_W;
    let height = lines(Page::General).max(lines(Page::Languages)) as f64 * (ROW_H + GAP) - GAP;
    let tabs = NSTabView::initWithFrame(
        NSTabView::alloc(mtm),
        NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(width + TABS.0, height + TABS.1),
        ),
    );
    let mut rows: Vec<(&Preference, Row)> = Vec::new();
    for (index, (which, title)) in [
        (Page::General, tr!("General")),
        (Page::Languages, tr!("Languages")),
    ]
    .into_iter()
    .enumerate()
    {
        let view = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
        );
        let mut at = 0.0;
        let mut frame = |x: f64, w: f64, last: bool| {
            let y = height - ROW_H - at * (ROW_H + GAP);
            at += if last { 1.0 } else { 0.0 };
            NSRect::new(NSPoint::new(x, y), NSSize::new(w, ROW_H))
        };
        for section in all.iter().filter(|section| section.page == which) {
            let heading = label(section.title);
            heading.setFont(Some(
                &NSFont::boldSystemFontOfSize(NSFont::systemFontSize()),
            ));
            heading.setFrame(frame(0.0, width, true));
            view.addSubview(&heading);
            if let Some(about) = section.about {
                let about = label(about);
                about.setFrame(frame(0.0, width, true));
                view.addSubview(&about);
            }
            for one in &section.rows {
                let name = label(one.title);
                name.setFrame(frame(0.0, LABEL_W, false));
                view.addSubview(&name);
                let row = control(one, &view, frame(LABEL_W + GAP, FIELD_W, true));
                rows.push((one, row));
            }
        }
        let tab = NSTabViewItem::new();
        tab.setLabel(&NSString::from_str(title));
        tab.setView(Some(&view));
        tabs.addTabViewItem(&tab);
        if which == page {
            tabs.selectTabViewItemAtIndex(isize::try_from(index).unwrap_or(0));
        }
    }

    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(tr!("Settings")));
    alert.setInformativeText(&NSString::from_str(tr!("For every document you open.")));
    alert.addButtonWithTitle(&NSString::from_str(tr!("Save")));
    alert.addButtonWithTitle(&NSString::from_str(tr!("Cancel")));
    alert.addButtonWithTitle(&NSString::from_str(tr!("Personal Dictionary…")));
    alert.setAccessoryView(Some(&tabs));
    alert.layout();
    let answer = alert.runModal();
    let words = answer == NSAlertThirdButtonReturn;
    if answer != NSAlertFirstButtonReturn && !words {
        return (Vec::new(), false);
    }
    let changed = rows
        .iter()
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
        .collect();
    (changed, words)
}
