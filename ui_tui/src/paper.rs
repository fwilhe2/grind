// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `:pdf` and `:print` (`doc/pdf-export.md`), the same words over either kind of document: each
//! hands in what makes its PDF, and gets back what to say on the status line.

use grind_core::tr;
use grind_print::{Options, Properties, Report};

type Made = Result<(Vec<u8>, Report), String>;

/// `:pdf`'s argument, `[--anonymous | --without-properties] <file>`, carried out.
pub fn export(rest: &str, pdf: impl FnOnce(&Options) -> Made) -> String {
    let (properties, path) = if let Some(path) = rest.strip_prefix("--anonymous ") {
        (Properties::Anonymous, path.trim())
    } else if let Some(path) = rest.strip_prefix("--without-properties ") {
        (Properties::Without, path.trim())
    } else {
        (Properties::remembered(), rest)
    };
    let title = std::path::Path::new(path)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned());
    let options = Options {
        paper: None,
        title,
        properties,
    };
    let written = pdf(&options).and_then(|(bytes, report)| {
        grind_core::atomic::write(path, bytes)
            .map(|()| report)
            .map_err(|e| format!("{path}: {e}"))
    });
    written.map_or_else(
        |e| e,
        |report| {
            tr!(
                "{summary} — wrote {path}",
                summary = report.summary(),
                path = path
            )
        },
    )
}

/// The document called `name` as a PDF, sent to the system's spooler.
pub fn print(name: &str, pdf: impl FnOnce(&Options) -> Made) -> String {
    let options = Options {
        paper: None,
        title: Some(name.to_owned()),
        properties: Properties::remembered(),
    };
    let sent = pdf(&options).and_then(|(bytes, report)| Ok((report, spool(&bytes, name)?)));
    sent.map_or_else(
        |e| e,
        |(report, said)| format!("{} \u{2014} {said}", report.summary()),
    )
}

/// Hand a PDF to `lp`, and say what it answered — its request id, usually.
fn spool(pdf: &[u8], title: &str) -> Result<String, String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut lp = Command::new("lp")
        .args(["-t", title])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tr!("lp: {why} — :pdf <file> writes one to print", why = e))?;
    if let Some(mut stdin) = lp.stdin.take() {
        stdin.write_all(pdf).map_err(|e| format!("lp: {e}"))?;
    }
    let out = lp.wait_with_output().map_err(|e| format!("lp: {e}"))?;
    let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
    if out.status.success() {
        Ok(match said(&out.stdout) {
            text if text.is_empty() => tr!("sent to the printer").to_owned(),
            text => text,
        })
    } else {
        Err(format!("lp: {}", said(&out.stderr)))
    }
}
