// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Frozen panes against the oracle, the one way it can show them: a headless conversion to ODF
//! writes no view settings (`doc/ods-format.md` §3.7), one to `.xlsx` writes a `<pane>`. So a
//! document frozen here goes out as flat ODF, through `soffice --convert-to xlsx`, and back in
//! through this import. Needs `soffice` on `PATH`; skips with a notice without one.

use std::process::Command;

use grind_sheet::{Document, Form, Sheet};

#[test]
fn a_freeze_survives_the_oracle_both_ways() {
    let have = Command::new("soffice")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !have {
        eprintln!("skipping: no `soffice` on PATH");
        return;
    }
    let mut doc = Document::default();
    doc.sheets[0].set_frozen(0, 1);
    for (name, rows, cols) in [("Both", 3, 2), ("Rows", 1, 0), ("None", 0, 0)] {
        let mut sheet = Sheet::new(name);
        sheet.set_frozen(rows, cols);
        doc.sheets.push(sheet);
    }
    let dir = std::env::temp_dir().join(format!("xlsx-freeze-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join("frozen.fods");
    std::fs::write(&input, grind_sheet::write_bytes(&doc, Form::Flat).unwrap()).unwrap();
    let status = Command::new("soffice")
        .arg("--headless")
        .arg(format!(
            "-env:UserInstallation=file://{}",
            dir.join("profile").display()
        ))
        .args(["--convert-to", "xlsx", "--outdir"])
        .arg(&dir)
        .arg(&input)
        .status()
        .expect("soffice failed to start");
    assert!(status.success(), "soffice exited with {status}");
    let (back, _) = grind_xlsx::import_file(&dir.join("frozen.xlsx")).expect("imports");
    let _ = std::fs::remove_dir_all(&dir);
    let frozen: Vec<(u32, u32)> = back.sheets.iter().map(Sheet::frozen).collect();
    assert_eq!(frozen, [(0, 1), (3, 2), (1, 0), (0, 0)]);
}
