// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! **What the document says about itself** — `grind sheet lint` and `grind text lint` with a list
//! in front of them. The rules, severities, messages and addresses are the core's; this is a
//! dialog. A dialog rather than a docked pane: the list is consulted, acted on and closed, and
//! activating a row closes it.
//!
//! Both GNOME windows compile this one file (`#[path]`, `doc/suite.md`): each hands in how its
//! document is checked, and how it goes to an address.

use std::rc::Rc;

use grind_core::lint::{Diagnostic, Options, Report, Severity};
use libadwaita as adw;
use libadwaita::gtk;
use libadwaita::prelude::*;

use gtk::glib;

/// The icon a severity is drawn with — Adwaita's own three, so a theme change carries them.
pub fn icon(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "dialog-error-symbolic",
        Severity::Warning => "dialog-warning-symbolic",
        Severity::Hint => "dialog-information-symbolic",
    }
}

/// The line under a finding: where, and which rule — shown because it is what `--off <rule>`
/// takes on the command line.
pub fn detail(diagnostic: &Diagnostic) -> String {
    if diagnostic.at.is_empty() {
        diagnostic.rule.to_owned()
    } else {
        format!("{} · {}", diagnostic.at, diagnostic.rule)
    }
}

/// The tally under the header — the same sentence the CLI prints, in a window.
pub fn summary(report: &Report) -> String {
    if report.is_empty() {
        return "No problems found".to_owned();
    }
    let count = |severity| {
        report
            .diagnostics
            .iter()
            .filter(|d| d.severity == severity)
            .count()
    };
    let mut parts = Vec::new();
    for (severity, one, many) in [
        (Severity::Error, "error", "errors"),
        (Severity::Warning, "warning", "warnings"),
        (Severity::Hint, "hint", "hints"),
    ] {
        match count(severity) {
            0 => {}
            1 => parts.push(format!("1 {one}")),
            n => parts.push(format!("{n} {many}")),
        }
    }
    let mut summary = parts.join(", ");
    if report.truncated {
        summary.push_str(" (stopped counting)");
    }
    summary
}

/// The findings `check` makes, with every row a jump to the place it is about. `go_to` answers
/// whether the dialog is done with: `false` leaves it open, for an address it cannot show.
pub fn dialog(
    check: impl Fn(&Options) -> Report + 'static,
    go_to: impl Fn(&str) -> bool + 'static,
) -> adw::Dialog {
    let hints = gtk::ToggleButton::builder()
        .label("Hints")
        .tooltip_text("Include house-style hints, which are off by default")
        .build();
    let tally = gtk::Label::builder().wrap(true).xalign(0.0).build();
    tally.add_css_class("dim-label");
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    list.add_css_class("boxed-list");

    let dialog = adw::Dialog::builder()
        .title("Check Document")
        .content_width(560)
        .content_height(520)
        .build();

    let go_to = Rc::new(go_to);
    let refresh: Rc<dyn Fn()> = {
        let (list, tally, hints) = (list.clone(), tally.clone(), hints.clone());
        let dialog = dialog.clone();
        Rc::new(move || {
            while let Some(row) = list.first_child() {
                list.remove(&row);
            }
            let report = check(&Options {
                hints: hints.is_active(),
                off: Vec::new(),
            });
            for diagnostic in &report.diagnostics {
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&diagnostic.message))
                    .subtitle(glib::markup_escape_text(&detail(diagnostic)))
                    .activatable(true)
                    .build();
                row.add_prefix(&gtk::Image::from_icon_name(icon(diagnostic.severity)));
                row.connect_activated(glib::clone!(
                    #[weak]
                    dialog,
                    #[strong]
                    go_to,
                    #[strong(rename_to = address)]
                    diagnostic.at,
                    move |_| {
                        if go_to(&address) {
                            dialog.close();
                        }
                    }
                ));
                list.append(&row);
            }
            tally.set_label(&summary(&report));
        })
    };
    refresh();
    hints.connect_toggled(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    let header_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    tally.set_hexpand(true);
    header_row.append(&tally);
    header_row.append(&hints);
    content.append(&header_row);
    content.append(&list);

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .child(&content)
        .build();
    let view = adw::ToolbarView::builder().content(&scroller).build();
    view.add_top_bar(&adw::HeaderBar::new());
    dialog.set_child(Some(&view));
    dialog
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tables, which can drift from the core's vocabulary; the widget half is exercised by
    /// `ui_text_gtk/src/view.rs`'s harness.
    #[test]
    fn every_severity_has_an_icon_of_its_own() {
        let icons: Vec<&str> = [Severity::Error, Severity::Warning, Severity::Hint]
            .into_iter()
            .map(icon)
            .collect();
        assert_eq!(icons.len(), 3);
        assert!(
            icons.iter().all(|name| name.ends_with("-symbolic")),
            "a themed icon, never a literal glyph: {icons:?}"
        );
        assert!(
            icons[0] != icons[1] && icons[1] != icons[2] && icons[0] != icons[2],
            "three severities the eye can tell apart: {icons:?}"
        );
    }

    fn diagnostic(severity: Severity, at: &str) -> Diagnostic {
        Diagnostic {
            rule: "stale-value",
            severity,
            at: at.to_owned(),
            message: "holds 99 and its formula computes 5".to_owned(),
            location: None,
        }
    }

    #[test]
    fn a_row_says_where_it_is_and_which_rule_said_so() {
        assert_eq!(
            detail(&diagnostic(Severity::Warning, "Sheet1.A3")),
            "Sheet1.A3 · stale-value"
        );
        // A finding about the document as a whole has no address and does not print an empty
        // one — `grind_core::lint`'s own rule, kept here so the two renderings agree.
        assert_eq!(detail(&diagnostic(Severity::Warning, "")), "stale-value");
    }

    #[test]
    fn the_tally_counts_each_severity_and_says_so_when_there_is_nothing() {
        let mut report = Report::default();
        assert_eq!(summary(&report), "No problems found");

        report.push(diagnostic(Severity::Error, "A1"));
        report.push(diagnostic(Severity::Warning, "A2"));
        report.push(diagnostic(Severity::Warning, "A3"));
        assert_eq!(summary(&report), "1 error, 2 warnings");

        report.truncated = true;
        assert!(summary(&report).ends_with("(stopped counting)"));
    }
}
