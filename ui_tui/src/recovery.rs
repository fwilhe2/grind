// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A pane's recovery copy (`grind_open::Keeper`): told of edits and saves after every event,
//! and what the terminal says of a copy left behind.

use grind_core::tr;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use grind_open::{Copier, Keeper, Left, Taken};

/// Where copies are kept, and nowhere in a test, which is not to touch the person's own.
fn folder() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    grind_open::recovery_folder()
}

/// The copies left behind, newest first.
pub fn left_behind() -> Vec<Left> {
    folder().map_or_default(|folder| grind_open::left_behind(&folder))
}

/// What to say on opening `path` when newer work on it was left behind.
pub fn notice(path: &Path) -> Option<String> {
    let left = left_behind().into_iter().find(|left| left.is_of(path))?;
    let ago = left.ago(SystemTime::now());
    Some(tr!(
        "unsaved work on this file was kept {ago} — :welcome offers it",
        ago = ago
    ))
}

/// What a pane is told of the work it starts with.
pub struct Recovered {
    pub name: String,
    pub taken: Taken,
    pub said: String,
}

/// The copy of one pane's document, begun with its first edit.
#[derive(Default)]
pub struct Recovery {
    keeper: Option<Keeper>,
    /// The edit count last looked at, and whether there is anything to let go of.
    seen: u64,
    pending: bool,
}

/// A pane's document, as it is after an event.
pub struct Now<'a> {
    pub edits: u64,
    pub unsaved: bool,
    pub name: &'a str,
    pub path: Option<&'a Path>,
}

impl Recovery {
    /// Go on with the copy the pane's document was opened from.
    pub fn resumed(taken: Taken, copier: Copier) -> Recovery {
        Recovery {
            keeper: Some(Keeper::resume(taken, copier)),
            seen: 0,
            pending: true,
        }
    }

    pub fn keep(&mut self, now: &Now<'_>, copier: impl FnOnce() -> Copier) {
        let edited = self.seen != now.edits;
        self.seen = now.edits;
        if !now.unsaved {
            self.let_go();
        } else if edited {
            if self.keeper.is_none() {
                self.keeper = folder().map(|folder| Keeper::new(folder, copier()));
            }
            if let Some(keeper) = &self.keeper {
                keeper.belongs(now.name, now.path);
                keeper.edited();
                self.pending = true;
            }
        }
    }

    /// The document is saved, or its pane was left for good.
    pub fn let_go(&mut self) {
        if std::mem::take(&mut self.pending)
            && let Some(keeper) = &self.keeper
        {
            keeper.let_go();
        }
    }
}
