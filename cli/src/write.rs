// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The one way a command writes a file: not over a document that a page of `grind serve` has
//! open, whose next save would collide with it (`doc/server.md` §6).

use std::path::Path;

use crate::failure::Failure;

pub(crate) fn bytes(path: &Path, bytes: impl AsRef<[u8]>) -> Result<(), Failure> {
    nobody_has_open(path)?;
    grind_core::atomic::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()).into())
}

pub(crate) fn sheet(app: &grind_sheet::App, path: &Path) -> Result<(), Failure> {
    nobody_has_open(path)?;
    app.set_anonymous(crate::anonymous());
    app.save_file(path, crate::in_doubt())
        .map_err(|e| e.to_string().into())
}

pub(crate) fn text(app: &grind_text::App, path: &Path) -> Result<(), Failure> {
    nobody_has_open(path)?;
    app.set_anonymous(crate::anonymous());
    app.save_file(path, crate::in_doubt())
        .map_err(|e| e.to_string().into())
}

/// What a write that goes another way asks first.
pub(crate) fn nobody_has_open(path: &Path) -> Result<(), Failure> {
    grind_server::open_in_a_page(path).map_or(Ok(()), |why| Err(why.into()))
}
