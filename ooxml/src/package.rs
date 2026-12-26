// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! OPC — the container (ECMA-376 Part 2). A zip whose `_rels/.rels` points at the main part and
//! whose `[Content_Types].xml` types the parts; parts are found by relationship, never by path. A
//! converter eats strangers' files, so the caps here are tested with hostile fixtures.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;

use crate::names::{RelType, Seen};
use crate::{Error, Result};

/// The zip local file header. Every OPC package starts with it.
const ZIP_MAGIC: &[u8] = b"PK\x03\x04";

/// The CFB/OLE compound-file signature. A password-protected `.xlsx` or `.docx` is not a zip:
/// agile encryption wraps the package in one of these, and recognising it is what lets a locked
/// file be [`Error::Encrypted`] rather than "not a document".
const CFB_MAGIC: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// No document has this many parts. A file that does is a zip bomb or a mistake.
const MAX_PARTS: usize = 16_384;

/// Any single part. A 4 GB `sharedStrings.xml` is not a document.
const MAX_PART_BYTES: u64 = 512 * 1024 * 1024;

/// Everything, decompressed. Bounds the amplification a zip bomb trades on.
const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// One `<Relationship>`.
#[derive(Clone, Debug)]
pub struct Rel {
    pub id: String,
    pub kind: RelType,
    /// Already resolved against the source part's directory, so it names a part.
    pub target: String,
    /// `TargetMode="External"` — a link to another workbook or a URL. **Never fetched.**
    pub external: bool,
}

pub struct Package<'a> {
    archive: zip::ZipArchive<Cursor<&'a [u8]>>,
    /// Lower-cased part name to the entry that holds it: part names compare case-insensitively
    /// (Part 2 §9.1.1.3) and producers disagree about case.
    index: BTreeMap<String, usize>,
    /// The parts asked for that are there and would not read.
    damaged: BTreeSet<String>,
    /// Why a part would not read, when that was this computer's doing rather than the file's.
    exhausted: Option<std::io::Error>,
}

/// Are these bytes a zip at all?
#[must_use]
pub fn is_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(ZIP_MAGIC)
}

/// Are these bytes an encrypted OOXML package rather than a plain one?
#[must_use]
pub fn is_encrypted(bytes: &[u8]) -> bool {
    bytes.starts_with(CFB_MAGIC)
}

/// Normalise an OPC part name into the form the zip index is keyed by. A leading `/`, backslashes,
/// `.` and `..` segments and percent encoding all name the plain form; a target climbing out of
/// the package is a zip-slip and refused.
#[must_use]
pub fn normalise(name: &str) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in name.replace('\\', "/").split('/') {
        let segment = percent_decode(raw);
        match segment.as_str() {
            "" | "." => {}
            ".." => {
                // Popping past the root would name something outside the package.
                out.pop()?;
            }
            _ => out.push(segment),
        }
    }
    (!out.is_empty()).then(|| out.join("/").to_lowercase())
}

/// Percent-decoding, byte-wise. Invalid escapes are left alone rather than rejected: this is
/// the read path, where tolerance is the rule.
fn percent_decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_owned();
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let decoded = (bytes[i] == b'%' && i + 2 < bytes.len())
            .then(|| {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
                u8::from_str_radix(hex, 16).ok()
            })
            .flatten();
        if let Some(byte) = decoded {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy_owned(out)
}

/// Resolve a relationship target against the part that declared it.
///
/// `xl/workbook.xml` + `worksheets/sheet1.xml` → `xl/worksheets/sheet1.xml`; an absolute
/// target ignores the base.
fn resolve_target(base: &str, target: &str) -> Option<String> {
    if target.starts_with('/') || target.starts_with('\\') {
        return normalise(target);
    }
    let dir = base.rsplit_once('/').map_or("", |(dir, _)| dir);
    normalise(&format!("{dir}/{target}"))
}

impl<'a> Package<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self> {
        if is_encrypted(bytes) {
            return Err(Error::Encrypted);
        }
        if !is_zip(bytes) {
            return Err(Error::Package("not a zip archive".into()));
        }
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|e| Error::Package(format!("not a readable package: {e}")))?;

        if archive.len() > MAX_PARTS {
            return Err(Error::Package(format!(
                "{} parts, more than the {MAX_PARTS} any document has",
                archive.len()
            )));
        }
        let mut total: u64 = 0;
        let mut index = BTreeMap::new();
        for i in 0..archive.len() {
            let entry = archive
                .by_index_raw(i)
                .map_err(|e| Error::Package(format!("unreadable entry {i}: {e}")))?;
            let size = entry.size();
            if size > MAX_PART_BYTES {
                return Err(Error::Package(format!(
                    "part {} claims {size} bytes",
                    String::from_utf8_lossy(entry.name_raw())
                )));
            }
            total = total.saturating_add(size);
            if total > MAX_TOTAL_BYTES {
                return Err(Error::Package(
                    "package decompresses to more than the cap".into(),
                ));
            }
            // A part whose name will not normalise cannot be referred to either, so dropping
            // it from the index is the same as not having it.
            if let Some(name) = normalise(&String::from_utf8_lossy(entry.name_raw())) {
                index.insert(name, i);
            }
        }
        Ok(Self {
            archive,
            index,
            damaged: BTreeSet::new(),
            exhausted: None,
        })
    }

    /// One part's bytes, by name. `None` when the package has no such part — which is not an
    /// error: half the parts a workbook may declare are optional — and when it is damaged, which
    /// [`Package::damaged`] counts.
    pub fn part(&mut self, name: &str) -> Option<Vec<u8>> {
        let name = normalise(name)?;
        let index = *self.index.get(&name)?;
        // Bounded whatever the header claimed, and never allocated from a claim. A corrupt deflate
        // stream is a damaged part, and losing one is no reason to refuse the file.
        let read = (self.archive.by_index(index))
            .map_err(std::io::Error::from)
            .and_then(|mut file| grind_core::odf::package::read_entry(&mut file));
        match read {
            Ok(bytes) => Some(utf8(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::OutOfMemory => {
                self.exhausted = Some(e);
                None
            }
            Err(_) => {
                self.damaged.insert(name);
                None
            }
        }
    }

    /// Whether the package has such a part, readable or not.
    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        normalise(name).is_some_and(|name| self.index.contains_key(&name))
    }

    /// How many of the parts asked for are damaged, for the filter's report. An error when one
    /// would not read for want of memory: the file is whole, so what was read must not pass for it.
    pub fn damaged(&mut self) -> Result<usize> {
        match self.exhausted.take() {
            Some(e) => Err(Error::Io(e)),
            None => Ok(self.damaged.len()),
        }
    }

    /// The relationships declared *by* a part, already resolved to part names.
    ///
    /// For `xl/workbook.xml` that is `xl/_rels/workbook.xml.rels`; for the package itself
    /// (`""`) it is `_rels/.rels`.
    pub fn rels(&mut self, part: &str, seen: &mut Seen) -> Vec<Rel> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let rels_part = if dir.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{dir}/_rels/{file}.rels")
        };
        let Some(bytes) = self.part(&rels_part) else {
            return Vec::new();
        };
        parse_rels(&bytes, part, seen)
    }

    /// The first relationship of a kind, from a part.
    pub fn rel_of(&mut self, part: &str, kind: RelType, seen: &mut Seen) -> Option<Rel> {
        self.rels(part, seen)
            .into_iter()
            .find(|rel| rel.kind == kind && !rel.external)
    }
}

/// `_rels/*.rels` — Part 2's own tiny vocabulary, in its own namespace.
/// A part's XML as UTF-8. OPC allows UTF-16 as well (`doc/xlsx-format.md` §1.5), told by its
/// byte-order mark or, without one, by how `<` is spelled (XML 1.0 Appendix F); every parser
/// here reads UTF-8 only. Anything else is handed back as it came.
fn utf8(bytes: Vec<u8>) -> Vec<u8> {
    let (big, body) = match bytes.as_slice() {
        [0xFE, 0xFF, rest @ ..] => (true, rest),
        [0xFF, 0xFE, rest @ ..] => (false, rest),
        all @ [0x00, b'<', 0x00, _, ..] => (true, all),
        all @ [b'<', 0x00, _, 0x00, ..] => (false, all),
        _ => return bytes,
    };
    let units = body.as_chunks::<2>().0.iter().map(|&pair| {
        if big {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        }
    });
    let text: String = char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect();
    text.into_bytes()
}

fn parse_rels(bytes: &[u8], base: &str, seen: &mut Seen) -> Vec<Rel> {
    use crate::xml::{Handled, Reader};

    let mut reader = Reader::new(bytes);
    let mut out = Vec::new();
    if reader.root().unwrap_or(None).is_none() {
        return out;
    }
    let _ = reader.children(|_, name, attrs| {
        if name.local != "Relationship" {
            return Ok(Handled::No);
        }
        let (Some(id), Some(kind), Some(target)) = (
            attrs.plain("Id"),
            attrs.plain("Type"),
            attrs.plain("Target"),
        ) else {
            return Ok(Handled::Yes);
        };
        // A relationship type is Part 1 vocabulary and votes on the flavour like a namespace URI,
        // so a Strict file is recognised before its parts are opened.
        crate::xml::note_flavour(seen, kind);
        let external = matches!(attrs.plain("TargetMode"), Some("External"));
        // An external target is a URL or another workbook. It is recorded so the report can
        // count it, and its "target" is deliberately left unresolved: nothing here fetches.
        let resolved = if external {
            target.to_owned()
        } else {
            match resolve_target(base, target) {
                Some(resolved) => resolved,
                None => return Ok(Handled::Yes),
            }
        };
        out.push(Rel {
            id: id.to_owned(),
            kind: RelType::from_uri(kind),
            target: resolved,
            external,
        });
        Ok(Handled::Yes)
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_name_is_normalised_before_it_is_looked_up() {
        assert_eq!(
            normalise("xl/workbook.xml").as_deref(),
            Some("xl/workbook.xml")
        );
        // The four spellings real producers use for the same part.
        assert_eq!(
            normalise("/xl/workbook.xml").as_deref(),
            Some("xl/workbook.xml")
        );
        assert_eq!(
            normalise("xl\\workbook.xml").as_deref(),
            Some("xl/workbook.xml")
        );
        assert_eq!(
            normalise("xl/./workbook.xml").as_deref(),
            Some("xl/workbook.xml")
        );
        assert_eq!(
            normalise("XL/Workbook.XML").as_deref(),
            Some("xl/workbook.xml")
        );
    }

    #[test]
    fn percent_escapes_name_the_same_part() {
        assert_eq!(
            normalise("xl/worksheets/my%20sheet.xml").as_deref(),
            Some("xl/worksheets/my sheet.xml")
        );
        // An invalid escape is text, not a refusal.
        assert_eq!(normalise("xl/a%zz.xml").as_deref(), Some("xl/a%zz.xml"));
        assert_eq!(percent_decode("abcd%41"), "abcdA");
        assert_eq!(percent_decode("a%4"), "a%4", "cut short at the end");
    }

    /// A stored zip of `names`, each part holding `content`.
    fn zipped(names: &[&str], content: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for name in names {
            zip.start_file(*name, stored).unwrap();
            zip.write_all(content).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    /// `zipped`, with each part's central directory entry claiming `sizes` decompressed: what a
    /// zip bomb's directory says.
    fn claiming(sizes: &[u64]) -> Vec<u8> {
        let names: Vec<String> = (0..sizes.len()).map(|n| format!("p{n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut bytes = zipped(&names, b"x");
        let mut sizes = sizes.iter();
        let mut at = 0;
        while let Some(found) = bytes[at..].windows(4).position(|w| w == b"PK\x01\x02") {
            at += found;
            let size = u32::try_from(*sizes.next().unwrap()).unwrap();
            bytes[at + 24..at + 28].copy_from_slice(&size.to_le_bytes());
            at += 4;
        }
        bytes
    }

    #[test]
    fn a_package_is_read_up_to_each_cap_and_refused_past_it() {
        let names: Vec<String> = (0..=MAX_PARTS).map(|n| format!("p{n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        assert!(Package::open(&zipped(&names[..MAX_PARTS], b"")).is_ok());
        assert!(Package::open(&zipped(&names, b"")).is_err());
        assert!(Package::open(&claiming(&[MAX_PART_BYTES])).is_ok());
        assert!(Package::open(&claiming(&[MAX_PART_BYTES + 1])).is_err());
        let total = MAX_TOTAL_BYTES / MAX_PART_BYTES;
        let whole = vec![MAX_PART_BYTES; usize::try_from(total).unwrap()];
        assert!(Package::open(&claiming(&whole)).is_ok());
        assert!(Package::open(&claiming(&[whole, vec![1]].concat())).is_err());
    }

    #[test]
    fn a_relationship_of_a_kind_is_the_first_inside_the_package() {
        let rels = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
            <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="https://example.invalid/a.xlsx" TargetMode="External"/>
            <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="theme.xml"/>
            <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="sheet.xml"/>
        </Relationships>"#;
        let bytes = zipped(&["_rels/.rels"], rels);
        let mut package = Package::open(&bytes).unwrap();
        let rel = package.rel_of("", RelType::Worksheet, &mut Seen::default());
        assert_eq!(rel.map(|rel| rel.id).as_deref(), Some("rId3"));
    }

    /// Zip-slip: a target that climbs out of the package names a file on the machine running
    /// the converter, and there is no reading of it that is a part.
    #[test]
    fn a_target_that_escapes_the_package_is_refused() {
        assert_eq!(normalise("../../etc/passwd"), None);
        assert_eq!(
            resolve_target("xl/workbook.xml", "../../../etc/passwd"),
            None
        );
    }

    #[test]
    fn a_target_resolves_against_the_part_that_declared_it() {
        assert_eq!(
            resolve_target("xl/workbook.xml", "worksheets/sheet1.xml").as_deref(),
            Some("xl/worksheets/sheet1.xml")
        );
        assert_eq!(
            resolve_target("xl/workbook.xml", "/xl/styles.xml").as_deref(),
            Some("xl/styles.xml")
        );
        assert_eq!(
            resolve_target("xl/workbook.xml", "../docProps/app.xml").as_deref(),
            Some("docprops/app.xml")
        );
    }

    #[test]
    fn a_cfb_container_is_locked_rather_than_unreadable() {
        let mut bytes = CFB_MAGIC.to_vec();
        bytes.extend_from_slice(&[0u8; 64]);
        assert!(matches!(Package::open(&bytes), Err(Error::Encrypted)));
    }

    #[test]
    fn something_that_is_not_a_zip_says_so() {
        assert!(matches!(
            Package::open(b"not a document at all"),
            Err(Error::Package(_))
        ));
    }

    #[test]
    fn relationships_resolve_and_carry_their_type() {
        let xml = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
            <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
        </Relationships>"#;
        let mut seen = Seen::default();
        let rels = parse_rels(xml, "", &mut seen);
        assert_eq!(rels.len(), 1);
        assert_eq!(rels[0].kind, RelType::OfficeDocument);
        assert_eq!(rels[0].target, "xl/workbook.xml");
        assert!(
            seen.transitional,
            "a relationship type votes on the flavour"
        );
    }

    #[test]
    fn an_external_target_is_recorded_and_never_resolved() {
        let xml = br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
            <Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="https://example.invalid/book.xlsx" TargetMode="External"/>
        </Relationships>"#;
        let rels = parse_rels(xml, "xl/workbook.xml", &mut Seen::default());
        assert!(rels[0].external);
        assert_eq!(rels[0].target, "https://example.invalid/book.xlsx");
    }

    fn utf16(text: &str, big: bool) -> Vec<u8> {
        text.encode_utf16()
            .flat_map(|u| {
                if big {
                    u.to_be_bytes()
                } else {
                    u.to_le_bytes()
                }
            })
            .collect()
    }

    #[test]
    fn a_utf16_part_is_read_as_utf8_with_or_without_its_mark() {
        let xml = r#"<?xml version="1.0" encoding="UTF-16"?><a b="Ärger 😀"/>"#;
        for big in [true, false] {
            let bare = utf16(xml, big);
            let mut marked = if big {
                vec![0xFE, 0xFF]
            } else {
                vec![0xFF, 0xFE]
            };
            marked.extend_from_slice(&bare);
            assert_eq!(utf8(bare), xml.as_bytes());
            assert_eq!(utf8(marked), xml.as_bytes());
        }
    }

    #[test]
    fn utf8_and_what_is_not_xml_pass_through_untouched() {
        for bytes in [&b"<a/>"[..], b"\xEF\xBB\xBF<a/>", b"\x00\x01", b""] {
            assert_eq!(utf8(bytes.to_vec()), bytes);
        }
    }

    #[test]
    fn a_lone_surrogate_becomes_a_replacement_character() {
        let bytes = [0x00, b'<', 0x00, b'a', 0xD8, 0x00, 0x00, b'>'];
        assert_eq!(
            String::from_utf8(utf8(bytes.to_vec())).unwrap(),
            "<a\u{FFFD}>"
        );
    }
}
