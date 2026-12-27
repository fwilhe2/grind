// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Reading and writing OpenDocument — the part that is the same for every document type: packaging
//! in both forms, the reading architecture and name resolution (`doc/ods-format.md` §1, §8, §8.1).
//! **\[GENERIC\]** Each document type adds its own `read` and `write`, driven by
//! [`context::parse`].

pub mod context;
pub mod envelope;
pub mod forms;
mod lost;
mod meta;
pub mod names;
pub mod package;
mod unread;
pub mod xml;

pub use lost::losses_in_words;
pub use meta::{Meta, MetaChanges, scrub};
pub use unread::{Read, Spelling, Unread, Vocabulary};

use std::path::Path;

/// Which physical form a document takes (`doc/ods-format.md` §1). Reading sniffs the form from the
/// bytes; writing has to choose one.
///
/// The projection (`doc/dsl.md` §9) is the third form and a peer of the other two: it is bijective
/// with the model, so every caller that asks "which form?" gets it for free.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// A zip package — `.ods`, `.odt` (§1.1).
    Package,
    /// One flat XML file — `.fods`, `.fodt` (§1.2).
    Flat,
    /// The projection — `.grind`, KDL rather than XML (`doc/dsl.md`).
    Projection,
}

impl Form {
    /// The form a path's extension asks for, and `in_doubt` when it asks for nothing: the setting
    /// `document-form`, which the caller reads, flat unless someone chose the package
    /// (`doc/flat-first.md`).
    #[must_use]
    pub fn from_path(path: &Path, in_doubt: Form) -> Form {
        Form::named_by(path).unwrap_or(in_doubt)
    }

    /// The form a path's extension asks for, or `None` when it names none: no extension, or one
    /// that says nothing about the form (`book.backup`).
    #[must_use]
    pub fn named_by(path: &Path) -> Option<Form> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "ods" | "odt" | "odp" | "zip" => Some(Form::Package),
            "fods" | "fodt" | "fodp" | "xml" => Some(Form::Flat),
            crate::projection::EXTENSION => Some(Form::Projection),
            _ => None,
        }
    }

    /// The form to save to `path` in: the one its name asks for, else the one the document
    /// already there has, so saving never converts a file, else `in_doubt` ([`Form::from_path`]).
    #[must_use]
    pub fn for_saving(path: &Path, in_doubt: Form) -> Form {
        Form::named_by(path)
            .or_else(|| {
                // Reading a pipe or a device would wait for it or eat what is in it.
                path.is_file()
                    .then(|| Form::of(&std::fs::read(path).ok()?))?
            })
            .unwrap_or(in_doubt)
    }

    /// The form these bytes are in, or `None` when they are not a document.
    fn of(bytes: &[u8]) -> Option<Form> {
        crate::kind::kind(bytes)?;
        Some(if package::is_package(bytes) {
            Form::Package
        } else if crate::projection::is_projection(bytes).is_some() {
            Form::Projection
        } else {
            Form::Flat
        })
    }

    /// The extension a new document of this kind is saved under, so a shell's Save As and the CLI
    /// agree (`doc/flat-first.md`).
    #[must_use]
    pub fn extension(self, kind: crate::DocumentKind) -> &'static str {
        use crate::DocumentKind::{Presentation, Spreadsheet, Text};
        match (self, kind) {
            (Form::Flat, Spreadsheet) => "fods",
            (Form::Flat, Text) => "fodt",
            (Form::Flat, Presentation) => "fodp",
            (Form::Package, Spreadsheet) => "ods",
            (Form::Package, Text) => "odt",
            (Form::Package, Presentation) => "odp",
            // One extension for every kind, because the kind is *in the file* — its first
            // line is `grind spreadsheet` (`doc/dsl.md` §3.1). The ODF forms need six
            // extensions to say the same thing.
            (Form::Projection, _) => crate::projection::EXTENSION,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_package_extensions_are_named_and_everything_else_is_flat() {
        for package in ["a.ods", "a.odt", "a.odp", "a.ODS", "a.zip"] {
            assert_eq!(
                Form::from_path(Path::new(package), Form::Flat),
                Form::Package,
                "{package}"
            );
        }
        for flat in ["a.fods", "a.fodt", "a.FODT", "a.xml"] {
            assert_eq!(
                Form::from_path(Path::new(flat), Form::Package),
                Form::Flat,
                "{flat}"
            );
        }
        for projection in ["a.grind", "a.GRIND"] {
            assert_eq!(
                Form::from_path(Path::new(projection), Form::Flat),
                Form::Projection,
                "{projection}"
            );
        }
    }

    /// `doc/flat-first.md`: naming `.ods` is a decision and gets the package; naming nothing is
    /// doubt, and doubt gets what the caller says, the setting `document-form`.
    #[test]
    fn a_path_that_asks_for_nothing_gets_the_form_in_doubt() {
        for undecided in ["a", "report", "a.", "a.odss", "a.txt", "a.tar.gz"] {
            for in_doubt in [Form::Flat, Form::Package] {
                assert_eq!(
                    Form::from_path(Path::new(undecided), in_doubt),
                    in_doubt,
                    "{undecided}"
                );
            }
        }
    }

    /// A name that asks for nothing keeps the form of the document already there, and one that asks
    /// is obeyed whatever is there. Something that is no document has no form to keep.
    #[test]
    fn saving_over_a_file_whose_name_says_nothing_keeps_its_form() {
        let dir = std::env::temp_dir().join(format!("grind-form-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let flat = concat!(
            r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" "#,
            r#"office:mimetype="application/vnd.oasis.opendocument.text"/>"#
        );
        let package = forms::convert(flat.as_bytes(), Form::Package).unwrap();
        let cases: [(&[u8], Form); 5] = [
            (&package, Form::Package),
            (flat.as_bytes(), Form::Flat),
            (b"grind text\n", Form::Projection),
            (b"PK\x03\x04nonsense", Form::Package),
            (b"", Form::Package),
        ];
        for (bytes, form) in cases {
            for name in ["report", "report.backup"] {
                let path = dir.join(name);
                std::fs::write(&path, bytes).unwrap();
                assert_eq!(Form::for_saving(&path, Form::Package), form, "{name}");
            }
        }
        let named = dir.join("report.fodt");
        std::fs::write(&named, &package).unwrap();
        assert_eq!(Form::for_saving(&named, Form::Package), Form::Flat);
        assert_eq!(Form::for_saving(&dir.join("new"), Form::Flat), Form::Flat);
        assert_eq!(
            Form::for_saving(&dir.join("new"), Form::Package),
            Form::Package
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_form_and_kind_has_the_extension_a_new_document_takes() {
        use crate::DocumentKind::{Spreadsheet, Text};
        assert_eq!(Form::Flat.extension(Spreadsheet), "fods");
        assert_eq!(Form::Flat.extension(Text), "fodt");
        assert_eq!(Form::Package.extension(Spreadsheet), "ods");
        assert_eq!(Form::Package.extension(Text), "odt");
        // One extension for both kinds, because the projection says its kind in its first line.
        assert_eq!(Form::Projection.extension(Spreadsheet), "grind");
        assert_eq!(Form::Projection.extension(Text), "grind");
        // And the pair round-trips: an extension this hands out is one `from_path` reads back.
        for kind in [Spreadsheet, Text] {
            for form in [Form::Flat, Form::Package, Form::Projection] {
                let name = format!("a.{}", form.extension(kind));
                assert_eq!(
                    Form::from_path(Path::new(&name), Form::Flat),
                    form,
                    "{name}"
                );
            }
        }
    }
}
