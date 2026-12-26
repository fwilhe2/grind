// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Which font file a run is set in (`doc/pdf-export.md`, "Fonts").
//!
//! Most of what makes a PDF look wrong is *matching*, not PDF bytes, so this is the part with
//! rules. A family is resolved in this order, and the answer says which step found it, because
//! a substitution is part of the output ([`crate::Report`]) rather than something to hide:
//!
//! 1. the family itself, if any face here has that name;
//! 2. a **metric-compatible** substitute: Liberation for Times New Roman, Arial and Courier New,
//!    Carlito for Calibri, Caladea for Cambria. Each pair is the substitute font's own published
//!    claim, and a substitute with the same advance widths breaks lines in the same places;
//! 3. the generic families ODF and CSS share (`serif`, `sans-serif`, `monospace`);
//! 4. Liberation Serif, Writer's own default face.
//!
//! The bundled set is Liberation Sans, Serif and Mono in four styles each (OFL-1.1, see
//! `REUSE.toml`). It is always present, so every family resolves to *something* and a test or a
//! browser with no fonts installed gets the same answer as a desktop with none of the named ones.

use std::sync::Arc;

/// A font file's bytes: compiled in, or read at run time and shared between every face of a
/// collection. Both are what the PDF writer can take without copying.
#[derive(Clone)]
pub enum Data {
    Static(&'static [u8]),
    Shared(Arc<Vec<u8>>),
}

impl Data {
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        match self {
            Data::Static(bytes) => bytes,
            Data::Shared(bytes) => bytes,
        }
    }
}

/// Four megabytes of glyphs are not a useful thing to print.
impl std::fmt::Debug for Data {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Data({} bytes)", self.bytes().len())
    }
}

/// One face: a font file, or one font of a collection, and what it calls itself.
#[derive(Clone, Debug)]
pub struct Face {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    /// Its weight class, 100 to 900: which of a family's upright faces is its regular.
    pub weight: f32,
    pub data: Data,
    /// Which font of a collection; 0 for a plain `.ttf`/`.otf`.
    pub index: u32,
}

impl Face {
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.data.bytes()
    }

    /// The font as skrifa reads it.
    pub(crate) fn font(&self) -> skrifa::FontRef<'_> {
        skrifa::FontRef::from_index(self.bytes(), self.index)
            .expect("a face is read before it is added")
    }
}

/// A face, by its position in a [`Fonts`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FaceId(pub usize);

/// How a family was found — the steps in the module's own documentation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Match {
    /// The family asked for.
    Exact,
    /// A face with the same metrics under another name.
    Compatible,
    /// A generic family (`serif`, …) or nothing at all, set in the face it means.
    Generic,
    /// A named family nothing here has, and nothing is metric-compatible with.
    Fallback,
}

/// The answer to "set this family, this weight, this slant".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub face: FaceId,
    pub how: Match,
}

/// Every face this export may use.
#[derive(Clone, Debug, Default)]
pub struct Fonts {
    faces: Vec<Face>,
}

/// The bundled faces' file names, in `print/fonts/`: what a build without them compiled in (the
/// browser's, `bundled-fonts` off) fetches and hands to [`Fonts::add`].
pub const BUNDLED_NAMES: [&str; 12] = [
    "LiberationSerif-Regular.ttf",
    "LiberationSerif-Bold.ttf",
    "LiberationSerif-Italic.ttf",
    "LiberationSerif-BoldItalic.ttf",
    "LiberationSans-Regular.ttf",
    "LiberationSans-Bold.ttf",
    "LiberationSans-Italic.ttf",
    "LiberationSans-BoldItalic.ttf",
    "LiberationMono-Regular.ttf",
    "LiberationMono-Bold.ttf",
    "LiberationMono-Italic.ttf",
    "LiberationMono-BoldItalic.ttf",
];

/// The bundled faces, compiled in, in [`BUNDLED_NAMES`]' order.
#[cfg(feature = "bundled-fonts")]
const BUNDLED: [&[u8]; 12] = [
    include_bytes!("../fonts/LiberationSerif-Regular.ttf"),
    include_bytes!("../fonts/LiberationSerif-Bold.ttf"),
    include_bytes!("../fonts/LiberationSerif-Italic.ttf"),
    include_bytes!("../fonts/LiberationSerif-BoldItalic.ttf"),
    include_bytes!("../fonts/LiberationSans-Regular.ttf"),
    include_bytes!("../fonts/LiberationSans-Bold.ttf"),
    include_bytes!("../fonts/LiberationSans-Italic.ttf"),
    include_bytes!("../fonts/LiberationSans-BoldItalic.ttf"),
    include_bytes!("../fonts/LiberationMono-Regular.ttf"),
    include_bytes!("../fonts/LiberationMono-Bold.ttf"),
    include_bytes!("../fonts/LiberationMono-Italic.ttf"),
    include_bytes!("../fonts/LiberationMono-BoldItalic.ttf"),
];

/// Metric-compatible pairs: the family a document names, and the one with its advance widths.
/// Each is the substitute's own published claim — Liberation's for the first three, Carlito's
/// and Caladea's for the last two, which are found only when installed.
const COMPATIBLE: [(&str, &str); 5] = [
    ("times new roman", "Liberation Serif"),
    ("arial", "Liberation Sans"),
    ("courier new", "Liberation Mono"),
    ("calibri", "Carlito"),
    ("cambria", "Caladea"),
];

/// The generic families, and Writer's default face for a run that names none.
const GENERIC: [(&str, &str); 3] = [
    ("serif", "Liberation Serif"),
    ("sans-serif", "Liberation Sans"),
    ("monospace", "Liberation Mono"),
];
const DEFAULT: &str = "Liberation Serif";

/// What kind of face a family nothing here has falls back to, by its name: fontconfig's own
/// classes (`45-latin.conf`), which outrank a file's `style:font-family-generic` because files
/// get that wrong (Corbel marked `roman`).
const KIND: [(&str, &str); 63] = [
    ("bitstream vera serif", "Liberation Serif"),
    ("cambria", "Liberation Serif"),
    ("constantia", "Liberation Serif"),
    ("dejavu serif", "Liberation Serif"),
    ("elephant", "Liberation Serif"),
    ("garamond", "Liberation Serif"),
    ("georgia", "Liberation Serif"),
    ("liberation serif", "Liberation Serif"),
    ("luxi serif", "Liberation Serif"),
    ("ms serif", "Liberation Serif"),
    ("nimbus roman no9 l", "Liberation Serif"),
    ("nimbus roman", "Liberation Serif"),
    ("palatino linotype", "Liberation Serif"),
    ("thorndale amt", "Liberation Serif"),
    ("thorndale", "Liberation Serif"),
    ("times new roman", "Liberation Serif"),
    ("times", "Liberation Serif"),
    ("albany amt", "Liberation Sans"),
    ("albany", "Liberation Sans"),
    ("arial unicode ms", "Liberation Sans"),
    ("arial", "Liberation Sans"),
    ("bitstream vera sans", "Liberation Sans"),
    ("britannic", "Liberation Sans"),
    ("calibri", "Liberation Sans"),
    ("candara", "Liberation Sans"),
    ("century gothic", "Liberation Sans"),
    ("corbel", "Liberation Sans"),
    ("dejavu sans", "Liberation Sans"),
    ("helvetica lt std", "Liberation Sans"),
    ("helvetica", "Liberation Sans"),
    ("haettenschweiler", "Liberation Sans"),
    ("liberation sans", "Liberation Sans"),
    ("ms sans serif", "Liberation Sans"),
    ("nimbus sans l", "Liberation Sans"),
    ("nimbus sans", "Liberation Sans"),
    ("luxi sans", "Liberation Sans"),
    ("tahoma", "Liberation Sans"),
    ("trebuchet ms", "Liberation Sans"),
    ("twentieth century", "Liberation Sans"),
    ("verdana", "Liberation Sans"),
    ("andale mono", "Liberation Mono"),
    ("bitstream vera sans mono", "Liberation Mono"),
    ("consolas", "Liberation Mono"),
    ("courier new", "Liberation Mono"),
    ("courier std", "Liberation Mono"),
    ("courier", "Liberation Mono"),
    ("cumberland amt", "Liberation Mono"),
    ("cumberland", "Liberation Mono"),
    ("dejavu sans mono", "Liberation Mono"),
    ("fixedsys", "Liberation Mono"),
    ("inconsolata", "Liberation Mono"),
    ("liberation mono", "Liberation Mono"),
    ("luxi mono", "Liberation Mono"),
    ("nimbus mono l", "Liberation Mono"),
    ("nimbus mono", "Liberation Mono"),
    ("nimbus mono ps", "Liberation Mono"),
    ("terminal", "Liberation Mono"),
    ("adwaita sans", "Liberation Sans"),
    ("cantarell", "Liberation Sans"),
    ("noto sans ui", "Liberation Sans"),
    ("segoe ui", "Liberation Sans"),
    ("segoe ui historic", "Liberation Sans"),
    ("segoe ui symbol", "Liberation Sans"),
];

/// Where a character no face of the document's has is looked for, in this order: broad text
/// faces, then symbols and mathematics, a monochrome emoji face, then other scripts. A colour
/// emoji face is never one: its glyphs are pictures, not outlines this pipeline can draw.
///
/// ponytail: a variable face is drawn at its default instance, which for Noto Sans CJK's is
/// Thin. Upgrade: set the `wght` axis to the run's weight when shaping, rasterising and
/// embedding (`doc/page-model.md`).
pub(crate) const FALLBACK: [&str; 14] = [
    "DejaVu Sans",
    "Noto Sans",
    "Noto Sans Symbols",
    "Noto Sans Symbols 2",
    "Noto Sans Math",
    "Noto Emoji",
    "Symbola",
    "OpenSymbol",
    "Noto Sans CJK SC",
    "Noto Sans CJK JP",
    "Noto Sans Arabic",
    "Noto Sans Hebrew",
    "Noto Sans Devanagari",
    "Noto Sans Thai",
];

impl Fonts {
    /// Only the bundled faces — what a test and a reproducible build use. **Empty** in a build
    /// without `bundled-fonts`, whose caller fetches [`BUNDLED_NAMES`] and adds them itself.
    #[must_use]
    pub fn bundled() -> Self {
        #[allow(unused_mut, reason = "changed only where `bundled-fonts` is on")]
        let mut fonts = Fonts::default();
        #[cfg(feature = "bundled-fonts")]
        for bytes in BUNDLED {
            fonts.add_data(Data::Static(bytes));
        }
        // The tests are about what is done with the faces, not how they arrived, so without the
        // feature they read the same files from the tree the way the browser fetches them.
        #[cfg(all(test, not(feature = "bundled-fonts")))]
        for name in BUNDLED_NAMES {
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts");
            fonts.add(std::fs::read(dir.join(name)).expect("the bundled fonts are in the tree"));
        }
        fonts
    }

    /// Add every face in a font file or collection. Answers how many were added: nothing that
    /// does not parse as a font is an error, it is simply not a face.
    pub fn add(&mut self, data: Vec<u8>) -> usize {
        self.add_data(Data::Shared(Arc::new(data)))
    }

    fn add_data(&mut self, data: Data) -> usize {
        use skrifa::MetadataProvider;
        use skrifa::raw::FileRef;
        use skrifa::string::StringId;
        let Ok(file) = FileRef::new(data.bytes()) else {
            return 0;
        };
        let mut added = Vec::new();
        for (index, font) in file.fonts().enumerate() {
            let Ok(font) = font else { continue };
            // The typographic family groups a family's weights under one name, where the legacy
            // one is split into "Foo Light" and so on; prefer it when a font has one.
            let family = [StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME]
                .into_iter()
                .find_map(|id| font.localized_strings(id).english_or_first())
                .map(|name| name.to_string());
            let Some(family) = family else { continue };
            let attributes = font.attributes();
            added.push(Face {
                family,
                bold: attributes.weight.value() >= 600.0,
                italic: attributes.style != skrifa::attribute::Style::Normal,
                weight: attributes.weight.value(),
                data: data.clone(),
                index: index as u32,
            });
        }
        let count = added.len();
        self.faces.extend(added);
        count
    }

    /// The face of `family` nearest this weight and slant, if any face has that family. A
    /// slant outranks a weight: an upright face set where italic was asked loses the emphasis,
    /// a regular one set for bold only some of it.
    fn nearest(&self, family: &str, bold: bool, italic: bool) -> Option<FaceId> {
        self.faces
            .iter()
            .enumerate()
            .filter(|(_, face)| face.family.eq_ignore_ascii_case(family))
            .min_by_key(|(_, face)| {
                let wanted = if bold { 700.0 } else { 400.0 };
                (
                    2 * u8::from(face.italic != italic) + u8::from(face.bold != bold),
                    (face.weight - wanted).abs() as u32,
                )
            })
            .map(|(at, _)| FaceId(at))
    }

    /// Whether `face` has a glyph for `c`.
    #[must_use]
    pub fn covers(&self, face: FaceId, c: char) -> bool {
        use skrifa::MetadataProvider;
        self.face(face).font().charmap().map(c).is_some()
    }

    /// The face to draw `c` from when the face it is set in has no glyph for it: the first of
    /// [`FALLBACK`]'s families here that has one, nearest this weight and slant, else any face
    /// here that has one.
    #[must_use]
    pub(crate) fn fallback_for(&self, c: char, bold: bool, italic: bool) -> Option<FaceId> {
        FALLBACK
            .iter()
            .filter_map(|family| self.nearest(family, bold, italic))
            .chain((0..self.faces.len()).map(FaceId))
            .find(|&face| self.covers(face, c))
    }

    /// Every face, in order.
    #[must_use]
    pub fn faces(&self) -> &[Face] {
        &self.faces
    }

    /// The face at `id`.
    #[must_use]
    pub fn face(&self, id: FaceId) -> &Face {
        &self.faces[id.0]
    }

    /// The face to set `family` in, at this weight and slant.
    #[must_use]
    pub fn resolve(&self, family: Option<&str>, bold: bool, italic: bool) -> Resolved {
        self.resolve_hinted(family, bold, italic, None)
    }

    /// [`Fonts::resolve`], with what kind of face the family is (`style:font-family-generic`:
    /// `roman`, `swiss`, `modern`, …) for the last step: a family nothing here has, and nothing
    /// is metric-compatible with, falls back to the bundled face of that kind rather than to
    /// Writer's serif.
    pub(crate) fn resolve_hinted(
        &self,
        family: Option<&str>,
        bold: bool,
        italic: bool,
        generic: Option<&str>,
    ) -> Resolved {
        // A list (`'Droid Sans Mono', monospace`) is the first of its families found here, and
        // otherwise the fallback for its first (`doc/odt-format.md` §5c fact 82).
        if let Some(list) = family.filter(|f| f.contains(',')) {
            let mut entries = families(list);
            let first = entries.next();
            return first
                .into_iter()
                .chain(entries)
                .map(|entry| self.resolve_hinted(Some(entry), bold, italic, None))
                .find(|r| r.how != Match::Fallback)
                .unwrap_or_else(|| self.resolve_hinted(first, bold, italic, generic));
        }
        let asked = family.map(str::trim).filter(|f| !f.is_empty());
        let found = |name: &str, how: Match| {
            self.nearest(name, bold, italic)
                .map(|face| Resolved { face, how })
        };
        let lower = asked.map(str::to_ascii_lowercase);
        let lower = lower.as_deref();
        asked
            .and_then(|name| found(name, Match::Exact))
            .or_else(|| {
                let twin = COMPATIBLE.iter().find(|(name, _)| Some(*name) == lower)?.1;
                found(twin, Match::Compatible)
            })
            .or_else(|| {
                let generic = match lower {
                    None => DEFAULT,
                    Some(name) => GENERIC.iter().find(|(g, _)| *g == name)?.1,
                };
                found(generic, Match::Generic)
            })
            .or_else(|| {
                let by_name = KIND.iter().find(|(name, _)| Some(*name) == lower);
                let kind = by_name.map_or(
                    match generic {
                        Some("swiss") => "Liberation Sans",
                        Some("modern") => "Liberation Mono",
                        _ => DEFAULT,
                    },
                    |(_, face)| face,
                );
                found(kind, Match::Fallback)
            })
            .unwrap_or(Resolved {
                // Only a database built by hand with no Liberation in it gets here; its first
                // face is as good an answer as any, and an empty one has none to give.
                face: FaceId(0),
                how: Match::Fallback,
            })
    }
}

/// The families an `svg:font-family` names, in order, unquoted: SVG's `font-family` is a
/// comma-separated list.
fn families(list: &str) -> impl Iterator<Item = &str> {
    list.split(',')
        .map(|entry| entry.trim().trim_matches(['\'', '"']).trim())
        .filter(|entry| !entry.is_empty())
}

/// The families worth looking for on the machine to set `named` in: each name itself and, when
/// there is one, its metric-compatible twin — so a document in Calibri finds an installed
/// Carlito even where Calibri is not installed.
pub fn wanted<'a>(named: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |name: &str| {
        if !out.iter().any(|seen| seen.eq_ignore_ascii_case(name)) {
            out.push(name.to_owned());
        }
    };
    for name in named.into_iter().flat_map(families) {
        push(name);
        let lower = name.to_ascii_lowercase();
        if let Some((_, twin)) = COMPATIBLE.iter().find(|(asked, _)| *asked == lower) {
            push(twin);
        }
    }
    out
}

#[cfg(feature = "system-fonts")]
impl Fonts {
    /// The fonts installed on this machine, indexed but not read: only their names and where
    /// they are. Reading a face is [`Fonts::add_families`]'s, and only for the families asked for.
    #[must_use]
    pub(crate) fn system_database() -> fontdb::Database {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        // In a Flatpak the machine's fonts and the person's own are where the sandbox puts them.
        for dir in ["/run/host/fonts", "/run/host/user-fonts"] {
            if std::path::Path::new(dir).is_dir() {
                db.load_fonts_dir(dir);
            }
        }
        db
    }

    /// Whether any face has a glyph for `c`.
    pub(crate) fn has(&self, c: char) -> bool {
        (0..self.faces.len()).any(|face| self.covers(FaceId(face), c))
    }

    /// Read every face of these families that `db` knows of and add it, unless a face of that
    /// family is already here (the bundled Liberation is not replaced by an installed copy).
    /// Answers how many faces were added.
    pub(crate) fn add_families(&mut self, db: &fontdb::Database, families: &[String]) -> usize {
        let missing: Vec<&String> = families
            .iter()
            .filter(|family| {
                !self
                    .faces
                    .iter()
                    .any(|face| face.family.eq_ignore_ascii_case(family))
            })
            .collect();
        let mut files: Vec<std::path::PathBuf> = Vec::new();
        for info in db.faces() {
            let named = info.families.iter().any(|(name, _)| {
                missing
                    .iter()
                    .any(|family| family.eq_ignore_ascii_case(name))
            });
            if let (true, fontdb::Source::File(path)) = (named, &info.source)
                && !files.contains(path)
            {
                files.push(path.clone());
            }
        }
        let before = self.faces.len();
        for path in files {
            if let Ok(bytes) = std::fs::read(&path) {
                self.add_data(Data::Shared(Arc::new(bytes)));
            }
        }
        // A collection holds other families as well; keep only what was asked for.
        let mut at = before;
        while at < self.faces.len() {
            if missing
                .iter()
                .any(|family| family.eq_ignore_ascii_case(&self.faces[at].family))
            {
                at += 1;
            } else {
                self.faces.remove(at);
            }
        }
        self.faces.len() - before
    }

    /// Add those of `families` that `db` has and that hold a glyph for one of `wanted` no face here
    /// has, each only if it does ([`FALLBACK`]).
    pub(crate) fn add_fallbacks(
        &mut self,
        db: &fontdb::Database,
        families: &[&str],
        wanted: &[char],
    ) {
        let mut missing: Vec<char> = wanted.iter().copied().filter(|&c| !self.has(c)).collect();
        for family in families {
            if missing.is_empty() {
                break;
            }
            let start = self.faces.len();
            self.add_families(db, &[(*family).to_owned()]);
            let left: Vec<char> = missing.iter().copied().filter(|&c| !self.has(c)).collect();
            if left.len() == missing.len() {
                self.faces.truncate(start);
            }
            missing = left;
        }
    }
}

/// Fonts made up for a test, and a machine that has them installed.
#[cfg(all(test, feature = "system-fonts"))]
pub(crate) mod made {
    /// A font calling itself `family`, with one character: `c`, drawn as the bundled sans's `A`.
    pub(crate) fn font(family: &str, c: char) -> Vec<u8> {
        let mut font = include_bytes!("../fonts/LiberationSans-Regular.ttf").to_vec();
        let name: Vec<u8> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let mut names = [0, 2, 6 + 2 * 12].map(u16::to_be_bytes).concat();
        for id in [1, 6] {
            let record = [3, 1, 0x409, id, name.len() as u16, 0];
            names.extend(record.iter().flat_map(|n| n.to_be_bytes()));
        }
        names.extend(name);
        let mut map = [0_u16, 1, 3, 10].map(u16::to_be_bytes).concat();
        let c = u32::from(c);
        // Format 12: its length, its language, one group and that group.
        for n in [12, 12 << 16, 28, 0, 1, c, c, 36] {
            map.extend(u32::to_be_bytes(n));
        }
        for (tag, table) in [(b"name", names), (b"cmap", map)] {
            let at = record(&font, *tag);
            let place = [font.len() as u32, table.len() as u32];
            font[at + 8..at + 16].copy_from_slice(&place.map(u32::to_be_bytes).concat());
            font.extend(table);
            font.resize(font.len().next_multiple_of(4), 0);
        }
        font
    }

    /// Where `tag`'s record is in a font's table directory.
    fn record(font: &[u8], tag: [u8; 4]) -> usize {
        let records = font[12..].chunks(16);
        12 + 16 * records.take_while(|record| record[..4] != tag).count()
    }

    /// The fonts in one file.
    pub(crate) fn collection(fonts: &[Vec<u8>]) -> Vec<u8> {
        let start = 12 + 4 * fonts.len();
        let mut head = b"ttcf\0\x01\0\0".to_vec();
        head.extend((fonts.len() as u32).to_be_bytes());
        let mut body = Vec::new();
        for font in fonts {
            let at = (start + body.len()) as u32;
            head.extend(at.to_be_bytes());
            let mut font = font.clone();
            let tables = usize::from(u16::from_be_bytes([font[4], font[5]]));
            for record in font[12..12 + 16 * tables].chunks_mut(16) {
                let offset = u32::from_be_bytes(record[8..12].try_into().unwrap());
                record[8..12].copy_from_slice(&(offset + at).to_be_bytes());
            }
            body.extend(font);
        }
        head.extend(body);
        head
    }

    /// A machine with these font files, under a name of the test's own.
    pub(crate) fn installed(test: &str, files: &[Vec<u8>]) -> fontdb::Database {
        let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target");
        let dir = target.join("made-fonts").join(test);
        std::fs::create_dir_all(&dir).unwrap();
        let mut db = fontdb::Database::new();
        for (at, file) in files.iter().enumerate() {
            let path = dir.join(format!("{at}.ttf"));
            if std::fs::read(&path).ok().as_ref() != Some(file) {
                std::fs::write(&path, file).unwrap();
            }
            db.load_font_file(path).unwrap();
        }
        db
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(fonts: &Fonts, r: &Resolved) -> (String, bool, bool) {
        let face = fonts.face(r.face);
        (face.family.clone(), face.bold, face.italic)
    }

    #[test]
    fn the_bundled_set_is_three_families_in_four_styles() {
        let fonts = Fonts::bundled();
        assert_eq!(fonts.faces().len(), 12);
        for family in ["Liberation Serif", "Liberation Sans", "Liberation Mono"] {
            for bold in [false, true] {
                for italic in [false, true] {
                    let r = fonts.resolve(Some(family), bold, italic);
                    assert_eq!(r.how, Match::Exact, "{family} {bold} {italic}");
                    assert_eq!(named(&fonts, &r), (family.to_owned(), bold, italic));
                }
            }
        }
    }

    /// A list is the first of its families there is a face for: a family by name, its
    /// metric-compatible twin or a generic name all count; nothing found is its first's fallback.
    #[test]
    fn a_family_list_is_its_first_family_found() {
        let fonts = Fonts::bundled();
        for (list, face, how) in [
            (
                "'Droid Sans Mono', monospace, monospace",
                "Liberation Mono",
                Match::Generic,
            ),
            (
                "'Nowhere Face', 'Liberation Sans', serif",
                "Liberation Sans",
                Match::Exact,
            ),
            (
                "Liberation Mono, Liberation Sans",
                "Liberation Mono",
                Match::Exact,
            ),
            ("\"Nowhere\", Arial", "Liberation Sans", Match::Compatible),
            (
                "'Nowhere Face', 'Elsewhere'",
                "Liberation Serif",
                Match::Fallback,
            ),
        ] {
            let r = fonts.resolve(Some(list), false, false);
            assert_eq!((named(&fonts, &r).0.as_str(), r.how), (face, how), "{list}");
        }
        let r = fonts.resolve_hinted(Some("Nowhere, Elsewhere"), false, false, Some("modern"));
        assert_eq!(
            named(&fonts, &r).0,
            "Liberation Mono",
            "the hint still applies"
        );
    }

    #[test]
    fn a_family_is_matched_whatever_its_case() {
        let fonts = Fonts::bundled();
        let r = fonts.resolve(Some("liberation sans"), false, false);
        assert_eq!(r.how, Match::Exact);
        assert_eq!(named(&fonts, &r).0, "Liberation Sans");
    }

    #[test]
    fn the_office_fonts_are_set_in_their_metric_compatible_twins() {
        let fonts = Fonts::bundled();
        for (asked, twin) in [
            ("Times New Roman", "Liberation Serif"),
            ("Arial", "Liberation Sans"),
            ("Courier New", "Liberation Mono"),
        ] {
            let r = fonts.resolve(Some(asked), true, false);
            assert_eq!(r.how, Match::Compatible, "{asked}");
            assert_eq!(named(&fonts, &r), (twin.to_owned(), true, false), "{asked}");
        }
    }

    #[test]
    fn the_generic_families_mean_the_bundled_faces() {
        let fonts = Fonts::bundled();
        for (asked, face) in [
            (Some("serif"), "Liberation Serif"),
            (Some("sans-serif"), "Liberation Sans"),
            (Some("monospace"), "Liberation Mono"),
            (None, "Liberation Serif"),
        ] {
            let r = fonts.resolve(asked, false, false);
            assert_eq!(r.how, Match::Generic, "{asked:?}");
            assert_eq!(named(&fonts, &r).0, face, "{asked:?}");
        }
    }

    #[test]
    fn a_family_nobody_has_falls_back_to_writers_default_and_says_so() {
        let fonts = Fonts::bundled();
        let r = fonts.resolve(Some("Comic Neue Angular"), false, true);
        assert_eq!(r.how, Match::Fallback);
        assert_eq!(
            named(&fonts, &r),
            ("Liberation Serif".to_owned(), false, true)
        );
    }

    /// A family nobody has, whose font declaration says what kind of face it is
    /// (`style:font-family-generic`), falls back to the bundled face of that kind — still a
    /// substitution, and still reported as one, but the right shape of letter.
    #[test]
    fn a_missing_family_falls_back_to_the_kind_of_face_its_declaration_names() {
        let fonts = Fonts::bundled();
        for (generic, face) in [
            ("swiss", "Liberation Sans"),
            ("roman", "Liberation Serif"),
            ("modern", "Liberation Mono"),
            ("decorative", "Liberation Serif"),
        ] {
            let r = fonts.resolve_hinted(Some("Nowhere Grotesk"), false, false, Some(generic));
            assert_eq!(r.how, Match::Fallback, "{generic}");
            assert_eq!(named(&fonts, &r).0, face, "{generic}");
        }
        // A family that is here wins over its hint.
        let r = fonts.resolve_hinted(Some("Liberation Serif"), false, false, Some("swiss"));
        assert_eq!(
            (r.how.clone(), named(&fonts, &r).0),
            (Match::Exact, "Liberation Serif".to_owned())
        );
    }

    /// fontconfig knows Corbel is a sans-serif, whatever the file says.
    #[test]
    fn a_family_fontconfig_knows_falls_back_to_its_own_kind() {
        let fonts = Fonts::bundled();
        for (family, face) in [
            ("Corbel", "Liberation Sans"),
            ("Georgia", "Liberation Serif"),
            ("consolas", "Liberation Mono"),
        ] {
            let r = fonts.resolve_hinted(Some(family), false, false, Some("decorative"));
            assert_eq!(r.how, Match::Fallback, "{family}");
            assert_eq!(named(&fonts, &r).0, face, "{family}");
        }
    }

    #[test]
    fn a_missing_style_takes_the_nearest_face_of_the_family() {
        let mut fonts = Fonts::default();
        let regular = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/fonts/LiberationSans-Regular.ttf"
        ))
        .unwrap();
        assert_eq!(fonts.add(regular), 1);
        let r = fonts.resolve(Some("Liberation Sans"), true, true);
        assert_eq!(r.how, Match::Exact);
        assert_eq!(
            named(&fonts, &r),
            ("Liberation Sans".to_owned(), false, false)
        );
    }

    /// A build without the fonts compiled in (the browser's) fetches them by these names from
    /// wherever it serves them; the list and the files must not drift apart.
    #[test]
    fn every_bundled_name_is_a_font_file_in_the_tree() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts");
        let mut on_disk: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| {
                std::path::Path::new(name)
                    .extension()
                    .is_some_and(|e| e == "ttf")
            })
            .collect();
        on_disk.sort();
        let mut named: Vec<String> = BUNDLED_NAMES.iter().map(|n| (*n).to_owned()).collect();
        named.sort();
        assert_eq!(named, on_disk);
        let mut fonts = Fonts::default();
        for name in BUNDLED_NAMES {
            fonts.add(std::fs::read(dir.join(name)).unwrap());
        }
        assert_eq!(
            fonts.faces().len(),
            12,
            "the same twelve faces Fonts::bundled has"
        );
    }

    #[test]
    fn a_family_is_looked_for_with_its_twin() {
        assert_eq!(
            wanted(["Calibri", "Georgia", "arial", "Calibri"]),
            vec!["Calibri", "Carlito", "Georgia", "arial", "Liberation Sans"]
        );
        assert_eq!(
            wanted(["'Droid Sans Mono', monospace", "Calibri, \"Noto Sans\""]),
            vec![
                "Droid Sans Mono",
                "monospace",
                "Calibri",
                "Carlito",
                "Noto Sans"
            ],
            "each family of a list"
        );
    }

    /// A slant is kept before a weight, and of two as near the one nearest the weight asked for.
    #[test]
    fn the_nearest_face_keeps_the_slant_then_the_weight() {
        let face = |italic: bool, weight: f32| Face {
            family: "Test".into(),
            bold: weight >= 600.0,
            italic,
            weight,
            ..Fonts::bundled().faces()[0].clone()
        };
        let of = |faces: &[(bool, f32)], bold: bool, italic: bool| {
            let fonts = Fonts {
                faces: faces.iter().map(|&(i, w)| face(i, w)).collect(),
            };
            fonts.nearest("test", bold, italic).unwrap().0
        };
        assert_eq!(of(&[(false, 700.0), (true, 400.0)], true, true), 1);
        assert_eq!(of(&[(false, 700.0), (true, 400.0)], false, false), 0);
        assert_eq!(of(&[(false, 200.0), (false, 400.0)], false, false), 1);
        assert_eq!(of(&[(false, 500.0), (false, 400.0)], false, false), 1);
        assert_eq!(of(&[(false, 900.0), (false, 700.0)], true, false), 1);
        assert_eq!(of(&[(false, 600.0), (false, 700.0)], true, false), 1);
    }

    #[test]
    fn a_faces_bytes_are_only_counted_when_it_is_printed() {
        assert_eq!(format!("{:?}", Data::Static(b"abc")), "Data(3 bytes)");
    }

    #[cfg(feature = "system-fonts")]
    #[test]
    fn a_collection_gives_only_the_families_asked_for() {
        let of = |family: &str, c: char| made::font(family, c);
        let db = made::installed(
            "collection",
            &[made::collection(&[
                of("One", 'a'),
                of("Two", 'b'),
                of("Three", 'c'),
            ])],
        );
        let mut fonts = Fonts::default();
        assert_eq!(fonts.add_families(&db, &["Two".into(), "Three".into()]), 2);
        let got: Vec<(&str, u32)> = (fonts.faces().iter())
            .map(|face| (face.family.as_str(), face.index))
            .collect();
        assert_eq!(got, [("Two", 1), ("Three", 2)]);
        assert!(fonts.has('b') && fonts.has('c') && !fonts.has('a'));
    }

    #[cfg(feature = "system-fonts")]
    #[test]
    fn a_fallback_is_added_only_for_a_character_nothing_has() {
        let db = made::installed(
            "fallbacks",
            &[
                made::font("One", '\u{E001}'),
                made::font("Two", '\u{E002}'),
                made::font("Three", '\u{E003}'),
                made::font("Four", '\u{E002}'),
            ],
        );
        let after = |wanted: &[char]| {
            let mut fonts = Fonts::bundled();
            fonts.add_fallbacks(&db, &["Nowhere", "One", "Two", "Four", "Three"], wanted);
            let added = fonts.faces().iter().skip(12).map(|f| f.family.clone());
            added.collect::<Vec<_>>()
        };
        assert_eq!(after(&['a', '\u{E002}', '\u{E003}']), ["Two", "Three"]);
        assert_eq!(after(&['a', '\u{E009}']), Vec::<String>::new());
        assert_eq!(after(&[]), Vec::<String>::new());
    }

    #[cfg(feature = "system-fonts")]
    #[test]
    fn only_the_families_asked_for_are_read_from_the_machine() {
        let mut db = fontdb::Database::new();
        db.load_fonts_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/fonts"));
        assert_eq!(
            db.faces().count(),
            12,
            "a directory standing in for the machine"
        );
        let mut fonts = Fonts::default();
        assert_eq!(fonts.add_families(&db, &["liberation mono".to_owned()]), 4);
        let r = fonts.resolve(Some("Liberation Mono"), true, true);
        assert_eq!(
            (r.how.clone(), named(&fonts, &r)),
            (Match::Exact, ("Liberation Mono".to_owned(), true, true))
        );
        assert!(
            fonts
                .faces
                .iter()
                .all(|face| face.family == "Liberation Mono")
        );
        assert_eq!(
            fonts.add_families(&db, &["Liberation Mono".to_owned()]),
            0,
            "already here"
        );
        assert_eq!(fonts.add_families(&db, &["Nowhere Sans".to_owned()]), 0);
    }

    #[test]
    fn bytes_that_are_not_a_font_add_nothing() {
        let mut fonts = Fonts::default();
        assert_eq!(fonts.add(b"not a font".to_vec()), 0);
        assert_eq!(fonts.faces().len(), 0);
    }
}
