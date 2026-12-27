// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Links on cells (`doc/xlsx-format.md` §4.18) onto the model's `Hyperlink`s. Excel's is the
//! cell's and ODF's is its text's, so a text cell's whole text becomes the link, and one on a
//! number, a formula or an empty cell is a `Dropped::Hyperlink`, as it is in LibreOffice.

use grind_sheet::{CellValue, Hyperlink, Pos, Sheet};

use crate::names::{RelType, Seen};
use crate::package::Package;
use crate::report::{Dropped, Report};

/// How many cells the links of one sheet are looked for on, all of them together: a small file can
/// name every cell in each of thousands.
const MAX_CELLS: u64 = 4_000_000;

/// A `<hyperlink>` of a worksheet.
pub struct Link {
    /// `ref`'s two corners.
    pub cells: (Pos, Pos),
    /// `r:id`: the relationship with the address.
    pub id: Option<String>,
    /// A place in the workbook, or in the file the address names.
    pub location: Option<String>,
}

/// Put the links read from the worksheet `sheet_part` on the cells of `sheet`.
pub(crate) fn place(
    links: Vec<Link>,
    package: &mut Package,
    sheet_part: &str,
    renames: &[(String, String)],
    sheet: &mut Sheet,
    report: &mut Report,
    seen: &mut Seen,
) {
    if links.is_empty() {
        return;
    }
    let mut targets = std::collections::HashMap::new();
    for rel in package.rels(sheet_part, seen) {
        if rel.external && rel.kind == RelType::Hyperlink {
            targets.insert(rel.id, rel.target);
        }
    }
    let (rows, cols) = (sheet.used_rows(), sheet.used_cols());
    let mut budget = MAX_CELLS;
    for link in links {
        let target = link.id.as_ref().and_then(|id| targets.get(id));
        let location = link.location.as_deref().filter(|at| !at.is_empty());
        let href = match (target, location) {
            (Some(target), Some(at)) => format!("{target}#{at}"),
            (Some(target), None) => target.clone(),
            (None, Some(at)) => format!("#{}", place_in_odf(at, renames)),
            (None, None) => {
                report.drop_one(Dropped::Hyperlink);
                continue;
            }
        };
        let (start, end) = link.cells;
        let mut held = false;
        let (rows, cols) = (
            (end.row.saturating_add(1).min(rows)).saturating_sub(start.row),
            (end.col.saturating_add(1).min(cols)).saturating_sub(start.col),
        );
        let area = u64::from(rows) * u64::from(cols);
        if area > budget {
            report.drop_one(Dropped::Hyperlink);
            continue;
        }
        budget -= area;
        for row in start.row..start.row + rows {
            for col in start.col..start.col + cols {
                let at = Pos::new(row, col);
                let length = match sheet.get(at) {
                    CellValue::Text(text) if sheet.formula(at).is_none() => text.chars().count(),
                    _ => continue,
                };
                let whole = Hyperlink {
                    chars: 0..length,
                    href: href.clone(),
                };
                sheet.set_links(at, &[whole]);
                held |= !sheet.links_at(at).is_empty();
            }
        }
        if !held {
            report.drop_one(Dropped::Hyperlink);
        }
    }
}

/// `'My Data'!B2` as ODF writes a place, `'My Data'.B2`. A cell or a name alone is the same in both.
/// A sheet renamed on the way in is named as it is now.
fn place_in_odf(location: &str, renames: &[(String, String)]) -> String {
    let Some((sheet, cell)) = location.rsplit_once('!') else {
        return location.to_owned();
    };
    let quoted = |s: &str| s.strip_prefix('\'')?.strip_suffix('\'').map(str::to_owned);
    let name = quoted(sheet).map_or_else(|| sheet.to_owned(), |name| name.replace("''", "'"));
    match renames.iter().find(|(from, _)| *from == name) {
        Some((_, to)) => format!("'{}'.{cell}", to.replace('\'', "''")),
        None => format!("{sheet}.{cell}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_named_as_odf_names_it() {
        let renames = [("Q1/Q2".to_owned(), "Q1's".to_owned())];
        for (excel, odf) in [
            ("B2", "B2"),
            ("Total", "Total"),
            ("Data!B2", "Data.B2"),
            ("'My ''own'!B2", "'My ''own'.B2"),
            ("'Q1/Q2'!B2:C3", "'Q1''s'.B2:C3"),
        ] {
            assert_eq!(place_in_odf(excel, &renames), odf);
        }
    }
}
