// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The rest of [`App`](crate::App)'s methods, by what they act on. The type, its plumbing, the
//! document, reading it, editing its text and history are in the crate root.

pub(crate) mod contents;
mod formatting;
mod grammar;
mod layout;
mod notes;
mod spelling;
pub(crate) mod structure;
mod styles;
mod table_lines;
