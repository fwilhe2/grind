// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `<dataValidations>`: what may be typed into a cell, as the model's
//! [`Validation`](grind_sheet::validation::Validation) (`doc/xlsx-format.md` §4.19).

use grind_sheet::formula::parse::Expr;
use grind_sheet::model::Sheet;
use grind_sheet::validation::{
    Accepts, Is, Listing, Measure, Message, Severity, Test, Validation, placed,
};

use crate::report::{Dropped, Report};
use crate::rules::{condition, note_functions, sqref};
use crate::sheet::Context;
use crate::xml::{Attrs, Handled, Reader};

/// `<dataValidations>`, or the `x14` one of the same name for formulas that name another sheet,
/// where the cells are an element and a formula is one deeper.
pub(crate) fn read(
    reader: &mut Reader<'_>,
    context: &Context<'_>,
    index: usize,
    sheet: &mut Sheet,
    report: &mut Report,
) -> crate::Result<()> {
    reader.children(|reader, name, attrs| {
        if name.local != "dataValidation" {
            return Ok(Handled::No);
        }
        let mut said = Said {
            cells: attrs.plain("sqref").unwrap_or_default().to_owned(),
            ..Said::default()
        };
        reader.children(|reader, name, _| {
            match name.local.as_str() {
                "formula1" => reader.text()?.trim().clone_into(&mut said.formulas.0),
                "formula2" => reader.text()?.trim().clone_into(&mut said.formulas.1),
                "sqref" => said.cells = reader.text()?,
                _ => return Ok(Handled::No),
            }
            Ok(Handled::Yes)
        })?;
        if let Some(rule) = rule(attrs, &said, context, index) {
            for formula in rule.accepts.formulas() {
                note_functions(formula, report);
            }
            sheet.set_validations(placed(sheet.validations(), rule));
            report.validations += 1;
        } else {
            report.drop_one(Dropped::DataValidation);
        }
        Ok(Handled::Yes)
    })?;
    Ok(())
}

/// What a `<dataValidation>` holds besides its attributes.
#[derive(Default)]
struct Said {
    cells: String,
    formulas: (String, String),
}

fn rule(attrs: &Attrs, said: &Said, context: &Context<'_>, index: usize) -> Option<Validation> {
    let ranges = sqref(&said.cells);
    let (base, _) = *ranges.first()?;
    let translate = |text: &str| condition(text, base, context, index);
    let kind = attrs.plain("type").unwrap_or("none");
    let accepts = match kind {
        "none" => Accepts::Anything,
        "custom" => Accepts::While(translate(&said.formulas.0)?.to_string()),
        "list" => match translate(&said.formulas.0)? {
            // Spaces before an entry go, those after it stay.
            Expr::Text(list) => {
                Accepts::OneOf(list.split(',').map(|e| e.trim_start().to_owned()).collect())
            }
            range => Accepts::From(range.to_string()),
        },
        kind => {
            let measure = match kind {
                "whole" => Measure::Whole,
                "decimal" => Measure::Decimal,
                "date" => Measure::Date,
                "time" => Measure::Time,
                "textLength" => Measure::Length,
                _ => return None,
            };
            let is = match attrs.plain("operator").unwrap_or("between") {
                "between" => Is::Between,
                "notBetween" => Is::NotBetween,
                "equal" => Is::Equal,
                "notEqual" => Is::NotEqual,
                "lessThan" => Is::Less,
                "lessThanOrEqual" => Is::AtMost,
                "greaterThan" => Is::Greater,
                "greaterThanOrEqual" => Is::AtLeast,
                _ => return None,
            };
            let to = match is {
                Is::Between | Is::NotBetween => Some(translate(&said.formulas.1)?.to_string()),
                _ => None,
            };
            let bound = translate(&said.formulas.0)?.to_string();
            Accepts::Measured(measure, Test { is, bound, to })
        }
    };
    let message = |title: &str, text: &str, shown: &str| Message {
        title: attrs.plain(title).unwrap_or_default().to_owned(),
        text: attrs.plain(text).unwrap_or_default().to_owned(),
        shown: attrs.flag(shown),
    };
    Some(Validation {
        ranges,
        base,
        accepts,
        allow_empty: attrs.flag("allowBlank"),
        // The reverse of its name.
        listing: if attrs.flag("showDropDown") {
            Listing::Hidden
        } else {
            Listing::Unsorted
        },
        help: Some(message("promptTitle", "prompt", "showInputMessage")),
        error: Some(message("errorTitle", "error", "showErrorMessage")),
        severity: match attrs.plain("errorStyle") {
            Some("warning") => Severity::Warning,
            Some("information") => Severity::Information,
            _ => Severity::Stop,
        },
    })
}
