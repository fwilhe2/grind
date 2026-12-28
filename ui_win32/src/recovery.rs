// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The recovery copy of the document a pane shows (`doc/recovery.md`).

use grind_open::{Copier, Keeper, Left, Taken};
use std::path::Path;
use std::time::SystemTime;

/// The copy, begun with the first edit. Dropped, it stays, as after a crash.
#[derive(Default)]
pub struct Recovery(Option<Keeper>);

impl Recovery {
    /// Go on with the copy the document was opened from.
    pub fn resume(taken: Taken, copier: Copier) -> Self {
        Self(Some(Keeper::resume(taken, copier)))
    }

    /// The document, called `name` and saved at `path`, was edited.
    pub fn edited(&mut self, name: &str, path: Option<&Path>, copier: impl FnOnce() -> Copier) {
        if self.0.is_none() {
            let folder = grind_open::recovery_folder();
            self.0 = folder.map(|folder| Keeper::new(folder, copier()));
        }
        if let Some(keeper) = &self.0 {
            keeper.belongs(name, path);
            keeper.edited();
        }
    }

    /// The document was saved, or is given up.
    pub fn let_go(&self) {
        if let Some(keeper) = &self.0 {
            keeper.let_go();
        }
    }
}

/// What there is to recover, the newest first: of the file at `path`, or everything.
pub fn found(path: Option<&Path>) -> Vec<Left> {
    let folder = grind_open::recovery_folder();
    let mut found = folder.map_or_default(|folder| grind_open::left_behind(&folder));
    found.retain(|left| path.is_none_or(|path| left.is_of(path)));
    found
}

/// The rows of the list that offers it: a name, and how long ago it was kept.
pub fn rows(found: &[Left], now: SystemTime) -> Vec<String> {
    (found.iter())
        .map(|left| format!("{}\t{}", left.name().replace('\t', " "), left.ago(now)))
        .collect()
}
