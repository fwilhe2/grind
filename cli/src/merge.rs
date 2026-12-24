// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `grind merge`: what `mine` changed since `base` brought into `theirs` by the cores
//! (`App::merge_changes`), written, or the clashes listed and nothing written.

use std::path::{Path, PathBuf};

use grind_core::odf::Form;
use grind_core::projection::is_projection;
use grind_core::{Clash, Outcome, Side};
use grind_sheet::DocumentKind;
use serde::Serialize;

use crate::failure::Failure;

#[derive(Debug, Serialize)]
pub struct MergeReport {
    pub path: String,
    pub kind: &'static str,
    /// Whether every clash was settled, which `--prefer` does.
    pub settled: bool,
    /// Whether the result says something `theirs` does not.
    pub changed: bool,
    pub written: bool,
    pub clashes: Vec<Clash>,
    /// What the merge left for a person to bring up to date.
    pub stale: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefer: Option<Side>,
}

pub struct Merge<'a> {
    pub base: &'a Path,
    pub mine: &'a Path,
    pub theirs: &'a Path,
    pub out: &'a PathBuf,
    pub prefer: Option<Side>,
    pub dry_run: bool,
}

/// One version: read before anything is written, since the result may go over one of them. It is
/// told by its bytes, as git hands over files with names of its own.
struct Version<'a> {
    path: &'a Path,
    bytes: Vec<u8>,
}

impl<'a> Version<'a> {
    fn read(path: &'a Path) -> Result<Self, Failure> {
        let bytes = std::fs::read(path)
            .map_err(|e| Failure::unreadable(format!("cannot read {}: {e}", path.display())))?;
        Ok(Version { path, bytes })
    }

    fn kind(&self) -> Result<DocumentKind, Failure> {
        grind_sheet::kind(&self.bytes)
            .ok_or_else(|| Failure::unreadable(super::unsupported(self.path, None)))
    }

    fn form(&self) -> Form {
        if is_projection(&self.bytes).is_some() {
            Form::Projection
        } else if self.bytes.starts_with(b"PK") {
            Form::Package
        } else {
            Form::Flat
        }
    }

    fn opened<A: Mergeable>(&self) -> Result<A, Failure> {
        A::open(&self.bytes)
            .map_err(|e| Failure::unreadable(format!("{}: {e}", self.path.display())))
    }
}

/// The two applications, as a merge uses them.
trait Mergeable: Sized {
    fn open(bytes: &[u8]) -> Result<Self, String>;
    fn merge(
        &self,
        base: &Self,
        mine: &Self,
        settle: &dyn Fn(&Clash) -> Option<Side>,
    ) -> Result<Outcome, String>;
    fn save(&self, form: Form) -> Result<Vec<u8>, String>;
}

macro_rules! mergeable {
    ($app:ty) => {
        impl Mergeable for $app {
            fn open(bytes: &[u8]) -> Result<Self, String> {
                let app = <$app>::new();
                app.open_bytes("", bytes).map_err(|e| e.to_string())?;
                app.set_anonymous(super::anonymous());
                Ok(app)
            }

            fn merge(
                &self,
                base: &Self,
                mine: &Self,
                settle: &dyn Fn(&Clash) -> Option<Side>,
            ) -> Result<Outcome, String> {
                self.merge_changes(base, mine, settle)
                    .map_err(|e| e.to_string())
            }

            fn save(&self, form: Form) -> Result<Vec<u8>, String> {
                self.save_bytes(form).map_err(|e| e.to_string())
            }
        }
    };
}

mergeable!(grind_sheet::App);
mergeable!(grind_text::App);

pub fn run(merge: &Merge) -> Result<MergeReport, Failure> {
    if grind_text::commonmark::is_markdown_name(&merge.out.display().to_string()) {
        let out = merge.out.display();
        return Err(format!("{out}: a merge writes OpenDocument, not Markdown").into());
    }
    let versions = [
        Version::read(merge.base)?,
        Version::read(merge.mine)?,
        Version::read(merge.theirs)?,
    ];
    let [base, mine, theirs] = &versions;
    let kind = theirs.kind()?;
    for other in [base, mine] {
        if other.kind()? != kind {
            return Err(format!(
                "{} and {} are different kinds of document",
                other.path.display(),
                theirs.path.display()
            )
            .into());
        }
    }
    match kind {
        DocumentKind::Spreadsheet => merged::<grind_sheet::App>(merge, &versions, kind),
        DocumentKind::Text => merged::<grind_text::App>(merge, &versions, kind),
        kind @ DocumentKind::Presentation => {
            Err(super::unsupported(merge.theirs, Some(kind)).into())
        }
    }
}

fn merged<A: Mergeable>(
    merge: &Merge,
    [base, mine, theirs]: &[Version; 3],
    kind: DocumentKind,
) -> Result<MergeReport, Failure> {
    let app: A = theirs.opened()?;
    let outcome = app.merge(&base.opened()?, &mine.opened()?, &|_| merge.prefer)?;
    let written = outcome.settled && !merge.dry_run;
    if outcome.settled {
        let form = Form::for_saving(merge.out, theirs.form());
        // With nothing of mine to bring in, the result is their file and not one that says the same.
        let as_it_is = !outcome.changed && form == theirs.form() && !super::anonymous();
        let bytes = if as_it_is {
            theirs.bytes.clone()
        } else {
            app.save(form)?
        };
        if written {
            grind_core::atomic::write(merge.out, &bytes)
                .map_err(|e| format!("cannot write {}: {e}", merge.out.display()))?;
        }
    }
    Ok(MergeReport {
        path: merge.out.display().to_string(),
        kind: kind.label(),
        settled: outcome.settled,
        changed: outcome.changed,
        written,
        clashes: outcome.clashes,
        stale: outcome.stale,
        prefer: merge.prefer,
    })
}

impl MergeReport {
    pub fn failed(&self) -> bool {
        !self.settled
    }

    pub fn print_text(&self) {
        for clash in &self.clashes {
            println!("! {}: {}", clash.at, clash.what);
            for (side, lines) in [("mine", &clash.mine), ("theirs", &clash.theirs)] {
                if lines.is_empty() {
                    println!("    {side}: nothing");
                }
                for line in lines {
                    println!("    {side}: {line}");
                }
            }
        }
        for line in &self.stale {
            println!("note: {line}");
        }
        let clashes = match self.clashes.len() {
            1 => "1 clash".to_owned(),
            n => format!("{n} clashes"),
        };
        match (self.settled, self.prefer) {
            (false, _) => println!(
                "{clashes}, nothing written: --prefer mine or --prefer theirs settles them"
            ),
            (true, Some(side)) if !self.clashes.is_empty() => {
                let side = match side {
                    Side::Mine => "mine",
                    Side::Theirs => "theirs",
                };
                println!("{}: merged, {clashes} settled for {side}", self.path);
            }
            (true, _) if self.changed => println!("{}: merged", self.path),
            (true, _) => println!("{}: nothing to merge", self.path),
        }
    }
}
