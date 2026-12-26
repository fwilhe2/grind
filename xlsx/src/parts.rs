// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What hangs off a worksheet in a part of its own and has no home in the model — a pivot table —
//! **counted and never read**: found by relationship from the worksheet part, once per table
//! however many cache parts it took.

use crate::names::{RelType, Seen};
use crate::package::Package;
use crate::report::{Dropped, Report};

pub(crate) fn count(package: &mut Package, sheet_part: &str, report: &mut Report, seen: &mut Seen) {
    for rel in package.rels(sheet_part, seen) {
        if !rel.external && rel.kind == RelType::PivotTable {
            report.drop_one(Dropped::PivotTable);
        }
    }
}
