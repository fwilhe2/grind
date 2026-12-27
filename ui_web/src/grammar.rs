// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Grammar in the browser (`doc/grammar.md`): the built-in checker of every other client.

use grind_core::tr;
use grind_grammar::setting::Setting;

use crate::command::Entry;
use crate::menu::Row;

/// The palette's rows for the grammar finding at the caret: each replacement as
/// `grammar.fix:N`, then Ignore the rule — offered for an empty query, the words that name them,
/// or what the finding covers.
#[must_use]
pub fn offers(finding: &grind_text::grammar::Finding, covered: &str, query: &str) -> Vec<Entry> {
    let query = query.trim().to_lowercase();
    let asks = query.is_empty()
        || ["grammar", "replace", "correct", "ignore", "remove"]
            .iter()
            .any(|name| name.contains(query.as_str()))
        || covered.to_lowercase().contains(&query)
        || finding.message.to_lowercase().contains(&query);
    if !asks {
        return Vec::new();
    }
    let mut out: Vec<Entry> = finding
        .replacements
        .iter()
        .take(5)
        .enumerate()
        .map(|(n, with)| {
            let title = if with.trim().is_empty() && with.len() < 2 && with.is_empty() {
                tr!("Remove “{covered}”", covered = covered)
            } else {
                tr!(
                    "Replace “{covered}” with “{with}”",
                    covered = covered,
                    with = with
                )
            };
            Entry::target(
                format!("grammar.fix:{n}"),
                format!("{title} \u{2014} {}", finding.message),
                "Grammar",
            )
        })
        .collect();
    out.push(Entry::target(
        "grammar.ignore",
        tr!("Ignore this rule ({rule})", rule = finding.rule),
        "Grammar",
    ));
    out
}

/// The right-click menu's rows for a finding: what is wrong, then what [`offers`] has.
pub(crate) fn rows(finding: &grind_text::grammar::Finding) -> Vec<Row> {
    let mut out = vec![Row::new("", finding.message.as_str())];
    out.extend(
        finding
            .replacements
            .iter()
            .take(5)
            .enumerate()
            .map(|(n, with)| {
                let title = match with.as_str() {
                    "" => tr!("Remove"),
                    " " => tr!("One space"),
                    with => with,
                };
                Row::new(format!("grammar.fix:{n}"), title)
            }),
    );
    out.push(Row::new("grammar.ignore", tr!("Ignore this rule")));
    out
}

impl crate::Shell {
    /// A `grammar.*` command: switching the checker or its style rules, going to the next
    /// finding, or acting on the one at the caret. Only the word processor has grammar.
    pub(crate) fn run_grammar(&self, id: &str) {
        let before = Setting::of(&crate::settings::load());
        let mut setting = before.clone();
        let changed = match id {
            "grammar.on" => {
                setting.check = true;
                true
            }
            "grammar.off" => {
                setting.check = false;
                true
            }
            "grammar.style-on" | "grammar.style-off" => {
                setting.style = id == "grammar.style-on";
                true
            }
            "grammar.ignore" => {
                if let Some(flag) = self.text.grammar_here() {
                    setting.ignored.push(flag.finding.rule.clone());
                    self.set_message(tr!("{rule} is ignored", rule = flag.finding.rule));
                    true
                } else {
                    self.set_message(tr!("No grammar finding here").to_owned());
                    false
                }
            }
            "grammar.next" => {
                self.text.next_grammar();
                false
            }
            _ => {
                match id
                    .strip_prefix("grammar.fix:")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    Some(n) => self.text.fix_grammar(n),
                    None => self.set_message(tr!("No such command: {id}", id = id)),
                }
                false
            }
        };
        if changed {
            if let Err(why) = crate::settings::remember(&before.changes(&setting)) {
                self.set_message(why);
            }
            self.text.apply_grammar(&setting);
        }
        crate::request_repaint(&self.pending);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use grind_text::grammar::{Finding, Kind};

    #[test]
    fn a_finding_offers_its_replacements_and_ignoring_its_rule() {
        let finding = Finding {
            range: 3..7,
            rule: "builtin:repeated-word".into(),
            kind: Kind::Grammar,
            message: "\u{201c}the\u{201d} twice".into(),
            replacements: vec![String::new()],
            url: None,
        };
        let rows: Vec<(String, String)> = offers(&finding, " the", "")
            .into_iter()
            .map(|e| (e.id, e.title))
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "grammar.fix:0".to_owned(),
                    "Remove \u{201c} the\u{201d} \u{2014} \u{201c}the\u{201d} twice".to_owned()
                ),
                (
                    "grammar.ignore".to_owned(),
                    "Ignore this rule (builtin:repeated-word)".to_owned()
                ),
            ]
        );
        assert!(offers(&finding, " the", "zebra").is_empty(), "not asked");
        assert_eq!(offers(&finding, " the", "grammar").len(), 2);
    }
}
