// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Getting at `content.xml`, whichever physical form the document takes. **\[GENERIC\]**
//!
//! An ODF document is either a zip (`.ods`) or a single flat XML file (`.fods`); both
//! carry the same logical content model, and only the packaging differs
//! (doc/ods-format.md §1). Nothing below is spreadsheet-specific.

use std::fmt::Write as _;
use std::io::{Cursor, Read};

use crate::{Error, Result};

/// Zip local file header. The package form always starts with it, because `mimetype` must
/// be the first entry (§1.1).
const ZIP_MAGIC: &[u8] = b"PK\x03\x04";

/// No document has this many parts. A package that does is a zip bomb or a mistake — the same
/// line `grind_xlsx`'s package reader draws.
pub const MAX_PARTS: usize = 16_384;

/// Any single part, decompressed. A 4 GB `content.xml` is not a document.
pub const MAX_PART_BYTES: u64 = 512 * 1024 * 1024;

/// Every part together, decompressed — what a zip bomb's amplification is measured against.
pub const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Open a package, refusing one whose own directory says it is a bomb: more parts than
/// [`MAX_PARTS`], or sizes claimed past [`MAX_PART_BYTES`] or [`MAX_TOTAL_BYTES`]. A claim is only
/// a claim; [`read_entry`] enforces the limits on what actually arrives.
pub fn archive<B: AsRef<[u8]>>(bytes: B) -> Result<zip::ZipArchive<Cursor<B>>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| Error::Package(format!("not a readable ODF package: {e}")))?;
    if archive.len() > MAX_PARTS {
        return Err(Error::Package(format!(
            "{} parts, more than the {MAX_PARTS} any document has",
            archive.len()
        )));
    }
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let entry = archive
            .by_index_raw(i)
            .map_err(|e| Error::Package(format!("unreadable entry {i}: {e}")))?;
        let size = entry.size();
        if size > MAX_PART_BYTES {
            return Err(Error::Package(format!(
                "{} claims {size} bytes, more than any document's part",
                String::from_utf8_lossy(entry.name_raw())
            )));
        }
        total = total.saturating_add(size);
        if total > MAX_TOTAL_BYTES {
            return Err(Error::Package(
                "the package decompresses to more than any document does".to_owned(),
            ));
        }
    }
    Ok(archive)
}

/// One entry's bytes, but never more than [`MAX_PART_BYTES`] whatever its header claimed, never
/// allocated from that claim, and an allocation failure is an error rather than an abort. Every
/// decompression of a package part goes through here.
pub fn read_entry(entry: &mut impl Read) -> std::io::Result<Vec<u8>> {
    read_bounded(entry, MAX_PART_BYTES)
}

fn read_bounded(entry: &mut impl Read, limit: u64) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let n = match entry.read(&mut chunk) {
            Ok(0) => return Ok(out),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if out.len() as u64 + n as u64 > limit {
            return Err(std::io::Error::other(format!(
                "decompresses to more than {limit} bytes"
            )));
        }
        out.try_reserve(n).map_err(|_| {
            let why = "not enough memory to decompress it";
            std::io::Error::new(std::io::ErrorKind::OutOfMemory, why)
        })?;
        out.extend_from_slice(&chunk[..n]);
    }
}

/// Is this the package form rather than the flat form? Sniffed from the bytes, never the
/// extension.
#[must_use]
pub fn is_package(bytes: &[u8]) -> bool {
    bytes.starts_with(ZIP_MAGIC)
}

/// Extract `content.xml` from a document in either form.
///
/// Known gap: LibreOffice falls back to a brute-force scan for local file headers when a zip's
/// central directory is unusable (§9). That belongs with the explicit repair mode of §8.2, and
/// waits for a corpus file that needs it.
pub fn content_xml(bytes: &[u8]) -> Result<Vec<u8>> {
    if !is_package(bytes) {
        return Ok(bytes.to_vec());
    }

    let mut archive = archive(bytes)?;

    if is_encrypted(&mut archive) {
        return Err(Error::Encrypted);
    }

    let mut file = archive
        .by_name("content.xml")
        .map_err(|e| Error::Package(format!("no content.xml in package: {e}")))?;
    // Not `?`: a corrupt entry (bad CRC, truncated deflate) arrives as an `io::Error`, and
    // converting it to [`Error::Io`] would blame the filesystem for a damaged file.
    read_entry(&mut file)
        .map_err(|e| Error::Package(format!("content.xml will not decompress: {e}")))
}

/// `styles.xml`, if the package has one. Optional, so every failure is `None`: a style that lived
/// only there is lost, never the document.
#[must_use]
pub fn styles_xml(bytes: &[u8]) -> Option<Vec<u8>> {
    part(bytes, "styles.xml")
}

/// Any other part of a package by its path, such as `Pictures/foo.jpg`. `None` for the flat form
/// and for a part the zip does not hold.
#[must_use]
pub fn part(bytes: &[u8], path: &str) -> Option<Vec<u8>> {
    if !is_package(bytes) {
        return None;
    }
    let mut archive = archive(bytes).ok()?;
    let mut file = archive.by_name(path).ok()?;
    read_entry(&mut file).ok()
}

/// A package opened once to read many parts — a reader resolving every picture a document
/// names, where [`part`] would read the package's directory again for each.
pub struct Parts(zip::ZipArchive<Cursor<Vec<u8>>>);

impl Parts {
    /// `None` for the flat form or an unreadable package.
    #[must_use]
    pub fn open(bytes: Vec<u8>) -> Option<Parts> {
        if !is_package(&bytes) {
            return None;
        }
        archive(bytes).ok().map(Parts)
    }

    /// A part by path; `None` for a missing or unreadable one.
    pub fn part(&mut self, path: &str) -> Option<Vec<u8>> {
        read_entry(&mut self.0.by_name(path).ok()?).ok()
    }
}

/// Does the manifest declare any part as encrypted? Without this, a password-protected document
/// reports a bogus XML syntax error.
fn is_encrypted<R: std::io::Read + std::io::Seek>(archive: &mut zip::ZipArchive<R>) -> bool {
    let Ok(mut manifest) = archive.by_name("META-INF/manifest.xml") else {
        return false;
    };
    let Ok(buf) = read_entry(&mut manifest) else {
        return false;
    };
    // `manifest:encryption-data` appears only on entries that are actually encrypted, so
    // its presence anywhere is sufficient — no parse needed for a yes/no question.
    buf.windows(b"encryption-data".len())
        .any(|w| w == b"encryption-data")
}

/// The ODF version this build writes. One constant for every document type, because a package
/// declares it in the manifest and each content part declares it again on its root.
pub const VERSION: &str = "1.4";

/// A document inside the package — an embedded object's own directory with a `content.xml` rooted
/// at `office:document-content`, declared in the manifest with its media type. This is how
/// LibreOffice writes an embedded chart in a package, and the only way it reads one there: it
/// drops an inline `office:document` inside a package's `draw:object` (`doc/chart-format.md`).
pub struct SubDocument {
    /// The directory, with no leading `./` and no trailing `/` — `Object 1`.
    pub directory: String,
    /// The sub-document's own media type, which is what its manifest entry declares.
    pub mimetype: &'static str,
    /// Its `content.xml`, complete.
    pub content: String,
}

/// The path of every entry in a package — empty for the flat form or an unreadable zip.
#[must_use]
pub fn entry_names(bytes: &[u8]) -> Vec<String> {
    if !is_package(bytes) {
        return Vec::new();
    }
    let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(bytes)) else {
        return Vec::new();
    };
    (0..archive.len())
        .filter_map(|i| {
            archive
                .by_index_raw(i)
                .ok()
                .map(|f| String::from_utf8_lossy(f.name_raw()).into_owned())
        })
        .collect()
}

/// The two manifest entries a [`SubDocument`] needs: its directory, carrying its media type,
/// and the `content.xml` inside it.
#[must_use]
pub fn subdocument_entries(sub: &SubDocument) -> [String; 2] {
    let dir = crate::odf::xml::esc(&sub.directory);
    [
        format!(
            "<manifest:file-entry manifest:full-path=\"{dir}/\" manifest:version=\"{VERSION}\" \
             manifest:media-type=\"{}\"/>",
            sub.mimetype
        ),
        format!(
            "<manifest:file-entry manifest:full-path=\"{dir}/content.xml\" \
             manifest:media-type=\"text/xml\"/>"
        ),
    ]
}

/// `META-INF/manifest.xml` for a minimal package: the document itself and `content.xml`, and
/// nothing the package does not hold (§1.4).
#[must_use]
pub fn manifest(mimetype: &str) -> String {
    manifest_with(mimetype, false, &[])
}

/// [`manifest`], plus `styles.xml` when the package holds one, and two entries per
/// [`SubDocument`]: its directory, carrying its media type, and the `content.xml` inside it.
fn manifest_with(mimetype: &str, styles: bool, subdocuments: &[SubDocument]) -> String {
    let mut entries = String::new();
    if styles {
        entries.push_str(
            "\x20<manifest:file-entry manifest:full-path=\"styles.xml\" \
             manifest:media-type=\"text/xml\"/>\n",
        );
    }
    for sub in subdocuments {
        for entry in subdocument_entries(sub) {
            let _ = writeln!(entries, "\x20{entry}");
        }
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <manifest:manifest \
         xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" \
         manifest:version=\"{VERSION}\">\n\
         \x20<manifest:file-entry manifest:full-path=\"/\" manifest:version=\"{VERSION}\" \
         manifest:media-type=\"{mimetype}\"/>\n\
         \x20<manifest:file-entry manifest:full-path=\"content.xml\" \
         manifest:media-type=\"text/xml\"/>\n\
         {entries}\
         </manifest:manifest>\n"
    )
}

/// Wrap a `content.xml` as a package (§1.1), with a `styles.xml` when there are common styles to
/// put in one — the part `office:styles` lives in, since `content.xml`'s root does not allow it —
/// and [`SubDocument`]s beside the content. `mimetype` goes first, stored uncompressed, with no
/// trailing newline: readers sniff it at a fixed offset.
pub fn write_package(
    mimetype: &str,
    content: &str,
    styles: Option<&str>,
    subdocuments: &[SubDocument],
) -> Result<Vec<u8>> {
    use std::io::Write as _;

    let zip = |e: zip::result::ZipError| Error::Package(e.to_string());
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));

    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    w.start_file("mimetype", stored).map_err(zip)?;
    w.write_all(mimetype.as_bytes())?;

    let deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    w.start_file("META-INF/manifest.xml", deflated)
        .map_err(zip)?;
    w.write_all(manifest_with(mimetype, styles.is_some(), subdocuments).as_bytes())?;

    w.start_file("content.xml", deflated).map_err(zip)?;
    w.write_all(content.as_bytes())?;

    if let Some(styles) = styles {
        w.start_file("styles.xml", deflated).map_err(zip)?;
        w.write_all(styles.as_bytes())?;
    }

    for sub in subdocuments {
        w.start_file(format!("{}/content.xml", sub.directory), deflated)
            .map_err(zip)?;
        w.write_all(sub.content.as_bytes())?;
    }

    Ok(w.finish().map_err(zip)?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::assert_matches;

    /// A package whose `content.xml` *claims* `size` bytes, in both the local header and the
    /// central directory — what a hostile file costs nothing to write.
    fn lying(size: u32) -> Vec<u8> {
        let mut bytes = write_package(
            "application/vnd.oasis.opendocument.spreadsheet",
            "<office:document-content/>",
            None,
            &[],
        )
        .expect("writes");
        let name = b"content.xml";
        let local = bytes
            .windows(4)
            .enumerate()
            .filter(|(_, w)| *w == b"PK\x03\x04")
            .map(|(i, _)| i)
            .find(|&i| bytes[i + 30..].starts_with(name))
            .expect("a local header");
        bytes[local + 22..local + 26].copy_from_slice(&size.to_le_bytes());
        let central = bytes
            .windows(4)
            .enumerate()
            .filter(|(_, w)| *w == b"PK\x01\x02")
            .map(|(i, _)| i)
            .find(|&i| bytes[i + 46..].starts_with(name))
            .expect("a central entry");
        bytes[central + 24..central + 28].copy_from_slice(&size.to_le_bytes());
        bytes
    }

    /// A part's header may claim gigabytes; trusting it with `Vec::with_capacity` aborts the
    /// process.
    #[test]
    fn a_part_claiming_gigabytes_is_an_error_not_an_abort() {
        let bytes = lying(0xFFFF_FFF0);
        assert_matches!(content_xml(&bytes), Err(Error::Package(_)));
        assert_eq!(part(&bytes, "content.xml"), None);
        // Sniffing the kind reads the same part, and must not trust the claim either.
        let _ = crate::kind::kind(&bytes);
    }

    /// A header can also claim *less* than the part holds; the reader stops at its own limit
    /// whatever the header said, and allocates only what actually arrived.
    #[test]
    fn reading_stops_at_the_limit_whatever_the_stream_holds() {
        let mut endless = std::io::repeat(0);
        let error = read_bounded(&mut endless, 1 << 20).expect_err("stops");
        assert!(error.to_string().contains("more than"), "{error}");

        let mut small = &b"<x/>"[..];
        assert_eq!(read_bounded(&mut small, 1 << 20).unwrap(), b"<x/>");
    }

    /// §1.1's fixed-offset contract: `mimetype` first, stored, with no extra field, or the file is
    /// a valid zip nothing recognises.
    #[test]
    fn the_package_starts_with_an_uncompressed_mimetype_entry() {
        const MEDIA: &str = "application/vnd.oasis.opendocument.text";
        let bytes = write_package(MEDIA, "<x/>", None, &[]).expect("writes");

        assert_eq!(&bytes[..4], b"PK\x03\x04");
        // Local header is 30 bytes, then the name, then the raw media type.
        assert_eq!(
            &bytes[8..10],
            &[0, 0],
            "mimetype must be stored, not deflated"
        );
        assert_eq!(
            &bytes[28..30],
            &[0, 0],
            "mimetype entry must carry no extra field"
        );
        assert_eq!(&bytes[30..38], b"mimetype");
        assert_eq!(&bytes[38..38 + MEDIA.len()], MEDIA.as_bytes());
    }

    /// A sub-document is a directory the manifest declares with its own media type, and a
    /// `content.xml` inside it a reader can reach by path.
    #[test]
    fn a_sub_document_is_declared_and_readable() {
        const CHART: &str = "application/vnd.oasis.opendocument.chart";
        let bytes = write_package(
            "application/vnd.oasis.opendocument.spreadsheet",
            "<x/>",
            None,
            &[SubDocument {
                directory: "Object 1".to_owned(),
                mimetype: CHART,
                content: "<y/>".to_owned(),
            }],
        )
        .expect("writes");
        assert_eq!(
            part(&bytes, "Object 1/content.xml").as_deref(),
            Some(&b"<y/>"[..])
        );
        let manifest = String::from_utf8(part(&bytes, "META-INF/manifest.xml").unwrap()).unwrap();
        assert!(manifest.contains(&format!(
            "manifest:full-path=\"Object 1/\" manifest:version=\"{VERSION}\" \
             manifest:media-type=\"{CHART}\""
        )));
        assert!(manifest.contains("manifest:full-path=\"Object 1/content.xml\""));
    }

    /// A zip of `claims.len()` empty stored parts, each claiming its size in both headers.
    fn claiming(claims: &[u32]) -> Vec<u8> {
        use std::io::Write as _;
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for i in 0..claims.len() {
            w.start_file(format!("p{i:05}"), stored).unwrap();
            w.write_all(b"").unwrap();
        }
        let mut bytes = w.finish().unwrap().into_inner();
        let mut local = 0;
        let mut central = 0;
        for (i, &size) in claims.iter().enumerate() {
            let name = format!("p{i:05}");
            let at = |magic: &[u8], from: usize, name_at: usize, bytes: &[u8]| {
                (from..bytes.len() - 4)
                    .find(|&j| {
                        &bytes[j..j + 4] == magic
                            && bytes[j + name_at..].starts_with(name.as_bytes())
                    })
                    .expect("a header")
            };
            local = at(b"PK\x03\x04", local, 30, &bytes);
            bytes[local + 22..local + 26].copy_from_slice(&size.to_le_bytes());
            central = at(b"PK\x01\x02", central, 46, &bytes);
            bytes[central + 24..central + 28].copy_from_slice(&size.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn a_part_may_claim_exactly_the_limit_and_no_more() {
        let limit = u32::try_from(MAX_PART_BYTES).unwrap();
        assert!(archive(claiming(&[limit])).is_ok());
        let error = archive(claiming(&[limit + 1])).expect_err("refused");
        assert!(error.to_string().contains("p00000 claims"), "{error}");
    }

    #[test]
    fn the_parts_may_claim_exactly_the_total_and_no_more() {
        let part = u32::try_from(MAX_PART_BYTES).unwrap();
        assert!(archive(claiming(&[part; 4])).is_ok());
        let error = archive(claiming(&[part, part, part, part, 1])).expect_err("refused");
        assert!(
            error.to_string().contains("more than any document"),
            "{error}"
        );
    }

    #[test]
    fn a_package_may_have_exactly_max_parts_and_no_more() {
        assert_eq!(
            archive(claiming(&vec![0; MAX_PARTS])).unwrap().len(),
            MAX_PARTS
        );
        let error = archive(claiming(&vec![0; MAX_PARTS + 1])).expect_err("refused");
        assert!(error.to_string().contains("16385 parts"), "{error}");
    }

    /// Hands out `n` bytes at a time, after one interruption.
    struct Trickle {
        left: usize,
        step: usize,
        interrupted: bool,
    }

    impl Read for Trickle {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if !self.interrupted {
                self.interrupted = true;
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            let n = self.left.min(self.step).min(buf.len());
            buf[..n].fill(b'x');
            self.left -= n;
            Ok(n)
        }
    }

    #[test]
    fn reading_holds_exactly_the_limit_and_retries_an_interruption() {
        let trickle = |left, step| Trickle {
            left,
            step,
            interrupted: false,
        };
        assert_eq!(
            read_bounded(&mut trickle(10, 3), 10).unwrap(),
            b"xxxxxxxxxx"
        );
        assert!(read_bounded(&mut trickle(11, 3), 10).is_err());
        assert!(read_bounded(&mut trickle(11, 11), 10).is_err());
        // A sum, not a product: 4 bytes then 4 more against a limit of 7.
        assert!(read_bounded(&mut trickle(8, 4), 7).is_err());
        assert_eq!(read_bounded(&mut trickle(2, 1), 2).unwrap(), b"xx");

        assert_eq!(
            read_bounded(&mut Broken, 10).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
    }

    struct Broken;

    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::InvalidData.into())
        }
    }

    #[test]
    fn styles_and_parts_are_read_from_a_package_and_never_from_the_flat_form() {
        let bytes = write_package(
            "application/vnd.oasis.opendocument.text",
            "<x/>",
            Some("<s/>"),
            &[],
        )
        .unwrap();
        assert_eq!(styles_xml(&bytes).as_deref(), Some(&b"<s/>"[..]));
        let mut parts = Parts::open(bytes.clone()).expect("a package");
        assert_eq!(parts.part("content.xml").as_deref(), Some(&b"<x/>"[..]));
        assert_eq!(parts.part("nothing.xml"), None);
        assert!(Parts::open(b"<office:document/>".to_vec()).is_none());
        assert_eq!(styles_xml(b"<office:document/>"), None);
        assert!(manifest_with("m", true, &[]).contains("full-path=\"styles.xml\""));
    }

    #[test]
    fn an_encrypted_manifest_is_reported_as_encryption() {
        use std::io::Write as _;
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        w.start_file("META-INF/manifest.xml", options).unwrap();
        w.write_all(b"<m><manifest:encryption-data/></m>").unwrap();
        w.start_file("content.xml", options).unwrap();
        w.write_all(b"garbage").unwrap();
        let bytes = w.finish().unwrap().into_inner();
        assert_matches!(content_xml(&bytes), Err(Error::Encrypted));
    }

    #[test]
    fn the_minimal_manifest_is_exactly_this() {
        assert_eq!(
            manifest("application/x"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" \
             manifest:version=\"1.4\">\n \
             <manifest:file-entry manifest:full-path=\"/\" manifest:version=\"1.4\" \
             manifest:media-type=\"application/x\"/>\n \
             <manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>\n\
             </manifest:manifest>\n"
        );
    }

    #[test]
    fn a_written_package_reads_its_own_content_back() {
        let bytes = write_package("application/vnd.oasis.opendocument.text", "<x/>", None, &[])
            .expect("writes");
        assert!(is_package(&bytes));
        assert_eq!(content_xml(&bytes).expect("has content.xml"), b"<x/>");
    }
}
