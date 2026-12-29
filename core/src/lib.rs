// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! ODF plumbing shared by every document type. **\[GENERIC\]**
//!
//! No document type's vocabulary appears here (R8): the container, namespaces, the tolerant
//! reading architecture, style primitives, telling document types apart, line layout, the
//! projection container and what a diagnostic is. `grind-sheet` and `grind-text` each add a model,
//! a reader, a writer and an `App`. There is no trait over those `App`s yet; `observer.rs` says
//! why. `tests/generic.rs` checks R8.

#![warn(unreachable_pub)]

use std::fmt;

mod alongside;
pub mod atomic;
pub mod build_info;
pub mod color;
mod frame;
pub mod grammar;
mod html;
pub mod kind;
pub mod layout;
mod link;
pub mod lint;
pub mod locale;
mod merge;
mod observer;
pub mod odf;
pub mod page;
mod person;
pub mod projection;
pub mod search;
mod settings;
pub mod spell;
pub mod style;
pub mod third_party;
mod turns;
pub mod utf16;
mod window;
mod words;

pub use alongside::alongside;
pub use frame::{Frame, Grip};
pub use html::{table_from_html, table_to_html};
pub use kind::{DocumentKind, kind};
pub use link::is_web_or_mail;
pub use merge::{Clash, Outcome, Side, Taken, choose, merge_meta};
pub use observer::Observer;
pub use odf::Form;
pub use person::{Moment, Person};
pub use settings::{
    Answer, Changes, HasDictionary, LIST as SETTINGS, Problem, Setting, Settings, Source, Takes,
    config_home,
};
pub use turns::at_once;
pub use window::{Remembered, recall_window, remember_window, state_file};
pub use words::{Catalogue, fill, language_or, said, said_keys, said_of, speak};

/// What can go wrong with an ODF document, whatever kind of document it is. Each document type's
/// own error enum wraps this one (R8).
#[derive(Debug)]
pub enum Error {
    /// The XML would not parse at all. Per doc/ods-format.md §8.2 this is the *structural*
    /// failure case — unrecognised content never reaches here, it is ignored instead.
    Xml(String),
    /// The XML ends before its elements do, as a file does whose copy broke off. A document's
    /// reader reads what is there ([`odf::context::mend`]) and says so.
    CutShort,
    /// The zip container would not open, or holds no `content.xml`.
    Package(String),
    /// Password-protected. The document is fine; we have no key. Distinct from [`Error::Xml`]
    /// so callers can tell "cannot open" from "will not parse".
    Encrypted,
    /// A projection (`doc/dsl.md` layer 0) that will not parse, or that does not declare its kind.
    Projection(String),
    /// A document whose kind this build has no reader for, or bytes that are not an ODF document
    /// at all — carrying what `kind` made of it, since the two want different words for a user.
    UnsupportedKind(Option<DocumentKind>),
    /// A save that would make the file worse, refused: the document on disk is left as it was.
    /// Carries what would have gone, in a person's words.
    WouldLose(Vec<String>),
    /// An edit refused with nothing changed, saying why in a person's words: a place not in the
    /// document, a range that runs backwards, a save that would not read back.
    Refused(String),
    /// An edit to a document opened only to be read, refused with nothing changed.
    ReadOnly,
    /// An edit the file's format has no way to write, refused rather than dropped on save:
    /// which format, and what it cannot say.
    Unsayable {
        format: &'static str,
        what: String,
    },
    Io(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Xml(e) => write!(f, "xml: {e}"),
            Error::CutShort => f.write_str(crate::tr!("the file ends in the middle")),
            Error::Package(e) => write!(f, "package: {e}"),
            Error::Encrypted => f.write_str(crate::tr!("password-protected document")),
            Error::Projection(e) => write!(f, "projection: {e}"),
            Error::UnsupportedKind(Some(kind)) => match kind.command() {
                Some(command) => f.write_str(&crate::tr!("that is a {kind}; try `grind {command}`", kind = said(kind.label()), command = command)),
                None => f.write_str(&crate::tr!("{kind}s are not something grind opens", kind = said(kind.label()))),
            },
            Error::UnsupportedKind(None) => f.write_str(crate::tr!("not an OpenDocument file")),
            Error::WouldLose(what) => f.write_str(&crate::tr!("not saved: grind cannot keep everything in this file, and saving it would lose {what} — undo the edit that changed it", what = what.join(", "))),
            Error::Refused(why) => f.write_str(why),
            Error::ReadOnly => f.write_str(crate::tr!("this document is read-only")),
            Error::Unsayable { format, what } => f.write_str(&crate::tr!("{format} has no way to say {what}: save a copy as OpenDocument to use it", format = format, what = what)),
            Error::Io(e) => write!(f, "io: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
