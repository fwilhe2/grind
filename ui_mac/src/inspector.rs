// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The inspector (`doc/native-chrome.md` §4.2): a trailing split item, open at first, toggled by
//! View ▸ Show Inspector (⌥⌘I) and the toolbar's trailing button. At its top what is selected,
//! in words, and what was found in it (`sheet/about.rs`); under that `tools::inspector`'s
//! sections, one shown at a time by a segmented control when there are more than one. Its
//! controls are the toolbar delegate's, so both read and write the selection the same way.

use grind_core::said;
use std::cell::RefCell;
use std::rc::Rc;

use grind_core::DocumentKind;
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSColor, NSFont, NSLayoutAttribute, NSLayoutConstraintOrientation, NSLayoutPriorityDefaultHigh,
    NSSegmentSwitchTracking, NSSegmentedControl, NSStackView, NSTextField,
    NSUserInterfaceLayoutOrientation, NSView,
};
use objc2_foundation::{NSArray, NSEdgeInsets, NSInteger, NSObject, NSObjectProtocol, NSString};

use crate::formatting::Formats;
use crate::toolbar::Toolbar;
use crate::tools::{Tool, inspector};

/// What the inspector's object holds.
pub struct Parts {
    formats: Rc<dyn Formats>,
    title: Retained<NSTextField>,
    facts: Retained<NSStackView>,
    /// The section switcher, when there is more than one section — made after this object, which
    /// is its target.
    tabs: RefCell<Option<Retained<NSSegmentedControl>>>,
    sections: Vec<Retained<NSStackView>>,
    /// Which section was chosen last; kept while a chart, which has none, is selected.
    chosen: RefCell<usize>,
}

// SAFETY: `NSObject` is the real superclass, and the method below has the Rust types of its
// selector's Objective-C signature.
define_class!(
    /// The inspector's controller: it fills the heading and answers the section switcher.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindInspector"]
    #[ivars = Parts]
    pub struct Inspector;

    unsafe impl NSObjectProtocol for Inspector {}

    impl Inspector {
        #[unsafe(method(sectionChosen:))]
        fn section_chosen(&self, sender: &AnyObject) {
            if let Some(tabs) = sender.downcast_ref::<NSSegmentedControl>() {
                *self.ivars().chosen.borrow_mut() =
                    usize::try_from(tabs.selectedSegment()).unwrap_or(0);
            }
            self.refresh();
        }
    }
);

fn vertical(
    views: &[Retained<NSView>],
    spacing: f64,
    mtm: MainThreadMarker,
) -> Retained<NSStackView> {
    let stack = NSStackView::stackViewWithViews(&NSArray::from_retained_slice(views), mtm);
    stack.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
    stack.setAlignment(NSLayoutAttribute::Leading);
    stack.setSpacing(spacing);
    stack
}

/// `stack`, as tall as what it holds: a stack view's own hugging is weak, so a stack inside the
/// root would otherwise take the inspector's spare height and push the ones under it down.
fn hugging(stack: Retained<NSStackView>) -> Retained<NSStackView> {
    stack.setHuggingPriority_forOrientation(
        NSLayoutPriorityDefaultHigh,
        NSLayoutConstraintOrientation::Vertical,
    );
    stack
}

fn label(text: &str, mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    label.setFont(Some(&NSFont::systemFontOfSize(
        NSFont::smallSystemFontSize(),
    )));
    label
}

impl Inspector {
    /// The heading and the section shown say what the selection now is.
    pub fn refresh(&self) {
        let mtm = self.mtm();
        let parts = self.ivars();
        let heading = parts.formats.heading();
        parts
            .title
            .setStringValue(&NSString::from_str(&heading.title));
        for old in &parts.facts.arrangedSubviews() {
            parts.facts.removeArrangedSubview(&old);
            old.removeFromSuperview();
        }
        for (name, value) in &heading.facts {
            let name = label(name, mtm);
            let value = NSTextField::labelWithString(&NSString::from_str(value), mtm);
            value.setSelectable(true);
            let row = NSStackView::stackViewWithViews(
                &NSArray::from_retained_slice(&[
                    Retained::into_super(Retained::into_super(name)),
                    Retained::into_super(Retained::into_super(value)),
                ]),
                mtm,
            );
            row.setSpacing(8.0);
            parts.facts.addArrangedSubview(&row);
        }
        parts.facts.setHidden(heading.facts.is_empty());
        let chosen = *parts.chosen.borrow();
        if let Some(tabs) = parts.tabs.borrow().as_ref() {
            tabs.setHidden(!heading.formatted);
            tabs.setSelectedSegment(chosen as NSInteger);
        }
        for (at, section) in parts.sections.iter().enumerate() {
            section.setHidden(!heading.formatted || at != chosen);
        }
    }
}

/// The inspector for a document of `kind`, its controls made by `toolbar`: the view to put in
/// the split, and the object to keep for as long as the window lives.
pub fn make(
    toolbar: &Toolbar,
    kind: DocumentKind,
    mtm: MainThreadMarker,
) -> (Retained<NSView>, Retained<Inspector>) {
    let title = NSTextField::labelWithString(&NSString::new(), mtm);
    title.setFont(Some(
        &NSFont::boldSystemFontOfSize(NSFont::systemFontSize()),
    ));
    let facts = hugging(vertical(&[], 4.0, mtm));
    let sections: Vec<Retained<NSStackView>> = inspector(kind)
        .iter()
        .map(|section| {
            let mut rows: Vec<Retained<NSView>> = Vec::new();
            for tool in section.tools {
                let Some(control) = toolbar.control(tool.id()) else {
                    continue;
                };
                // A checkbox carries its own words; every other control gets a label over it.
                if !matches!(tool, Tool::Check { .. }) {
                    rows.push(Retained::into_super(Retained::into_super(label(
                        said(tool.label()),
                        mtm,
                    ))));
                }
                rows.push(Retained::into_super(control));
            }
            hugging(vertical(&rows, 6.0, mtm))
        })
        .collect();
    let titles: Vec<&str> = inspector(kind)
        .iter()
        .map(|section| said(section.title))
        .collect();
    let this = Inspector::alloc(mtm).set_ivars(Parts {
        formats: toolbar.formats(),
        title: title.clone(),
        facts: facts.clone(),
        tabs: RefCell::new(None),
        sections: sections.clone(),
        chosen: RefCell::new(0),
    });
    // SAFETY: `init` is `NSObject`'s designated initialiser.
    let inspector: Retained<Inspector> = unsafe { msg_send![super(this), init] };
    let tabs = (titles.len() > 1).then(|| {
        let labels: Vec<Retained<NSString>> = titles
            .iter()
            .map(|title| NSString::from_str(title))
            .collect();
        let target: &AnyObject = &inspector;
        // SAFETY: the target is the inspector, which answers the action with one sender, and
        // the caller keeps it for as long as the control lives.
        unsafe {
            NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(
                &NSArray::from_retained_slice(&labels),
                NSSegmentSwitchTracking::SelectOne,
                Some(target),
                Some(sel!(sectionChosen:)),
                mtm,
            )
        }
    });
    let mut views: Vec<Retained<NSView>> = vec![
        Retained::into_super(Retained::into_super(title)),
        Retained::into_super(facts),
    ];
    if let Some(tabs) = &tabs {
        views.push(Retained::into_super(Retained::into_super(tabs.clone())));
    }
    views.extend(sections.into_iter().map(Retained::into_super));
    let root = vertical(&views, 14.0, mtm);
    root.setEdgeInsets(NSEdgeInsets {
        top: 16.0,
        left: 16.0,
        bottom: 16.0,
        right: 16.0,
    });
    root.setDetachesHiddenViews(true);
    *inspector.ivars().tabs.borrow_mut() = tabs;
    let weak = Weak::from_retained(&inspector);
    toolbar.formats().watch(Box::new(move || {
        if let Some(inspector) = weak.load() {
            inspector.refresh();
        }
    }));
    inspector.refresh();
    (Retained::into_super(root), inspector)
}
