// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The rest of [`App`](crate::App)'s methods, by what they act on. The type, its plumbing, editing,
//! history, the document and reading it are in the crate root.

mod charts;
mod fill;
mod formatting;
mod names;
mod paste;
mod rows;
mod shown;
mod sort;

pub use sort::Sorted;
mod spelling;
mod structure;
pub(crate) mod turns;
pub use structure::ErrorCause;
pub use turns::Turned;
