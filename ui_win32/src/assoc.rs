// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! File associations: **offered, never taken** (`doc/windows-shell.md`, "File associations"). Per
//! extension, a `ProgID` of ours goes under `.ext\OpenWithProgids` — Explorer's *Open with* and the
//! "How do you want to open this file?" chooser — and the set is published as `Capabilities` under
//! `RegisteredApplications`, which lists Grind in Settings > Apps > Default apps. **The
//! extension's own default value is never written**, nor anything under `UserChoice`: whatever
//! opens a double-clicked `.xlsx` today still does tomorrow, and switching is the user's click in
//! a dialog Windows owns. Where nothing is registered (a `.fods`, a `.grind`), Windows asks on the
//! first double-click and offers Grind.
//!
//! Everything is per-user (`HKEY_CURRENT_USER\Software\…`): no elevation. The window writes it
//! whenever it starts from a different place ([`needed`]), since the `.exe` can be copied
//! anywhere and an association naming its old place is a failing double-click. `--unregister`
//! removes exactly what this file writes, which is why the list is data; the installer writes
//! and removes the same list itself, rendered into `packaging/windows/associations.wxs` by a test
//! below, so installing and uninstalling never run this executable.
//!
//! The portable half — types, `ProgIDs`, every value and where it goes — is tested on Linux; the
//! `cfg(windows)` block at the bottom only walks the lists.

use grind_core::{said, tr, tr_later};

/// One type this shell opens, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileType {
    pub extension: &'static str,
    pub prog_id: &'static str,
    /// What the type is called, as Explorer would show it if Grind were its default.
    pub description: &'static str,
}

/// Every type the window opens: the three forms of both ODF kinds, the Excel workbooks the import
/// reads (`.xlsm` included — the macro is counted and never run), Word's `.docx` and `.docm`, and
/// CSV/TSV (`grind_sheet::csv::open`). Not `.xls`, `.xlsb` or `.doc`, which the filters do not
/// read; `.tab` opens but is not offered, since nothing on Windows calls a file that. The import
/// rows are compiled out with their features: offering a type the binary then refuses would be
/// worse than not offering it.
pub const TYPES: &[FileType] = &[
    FileType {
        extension: ".fods",
        prog_id: "Grind.Spreadsheet",
        description: tr_later!("OpenDocument Spreadsheet (flat)"),
    },
    FileType {
        extension: ".ods",
        prog_id: "Grind.SpreadsheetPackage",
        description: tr_later!("OpenDocument Spreadsheet"),
    },
    FileType {
        extension: ".fodt",
        prog_id: "Grind.Document",
        description: tr_later!("OpenDocument Text (flat)"),
    },
    FileType {
        extension: ".odt",
        prog_id: "Grind.DocumentPackage",
        description: tr_later!("OpenDocument Text"),
    },
    FileType {
        extension: ".grind",
        prog_id: "Grind.Projection",
        description: tr_later!("Grind Projection"),
    },
    FileType {
        extension: ".xlsx",
        prog_id: "Grind.Workbook",
        description: tr_later!("Excel Workbook (opened as a new ODF document)"),
    },
    FileType {
        extension: ".xlsm",
        prog_id: "Grind.MacroWorkbook",
        description: tr_later!("Excel Macro-Enabled Workbook (opened as a new ODF document)"),
    },
    FileType {
        extension: ".docx",
        prog_id: "Grind.WordDocument",
        description: tr_later!("Word Document (opened as a new ODF document)"),
    },
    FileType {
        extension: ".docm",
        prog_id: "Grind.MacroWordDocument",
        description: tr_later!("Word Macro-Enabled Document (opened as a new ODF document)"),
    },
    FileType {
        extension: ".csv",
        prog_id: "Grind.Csv",
        description: tr_later!("Comma-Separated Values (opened as a new ODF document)"),
    },
    FileType {
        extension: ".tsv",
        prog_id: "Grind.Tsv",
        description: tr_later!("Tab-Separated Values (opened as a new ODF document)"),
    },
    FileType {
        extension: ".md",
        prog_id: "Grind.Markdown",
        description: tr_later!("Markdown (opened as a new ODF document)"),
    },
];

/// The name the application goes by in *Open with* and in Default apps.
pub const APPLICATION: &str = "Grind";

/// What Default apps says under the name.
pub const DESCRIPTION: &str = tr_later!(
    "Your work, made simple. Opens OpenDocument spreadsheets and \
text documents, and Excel workbooks, Word documents and CSV files by importing them into a new \
ODF document — never writing one back."
);

/// Where the capabilities live, relative to `HKEY_CURRENT_USER`.
const CAPABILITIES: &str = r"Software\Grind\Capabilities";

/// One string value to write, under `HKEY_CURRENT_USER`. `name` of `None` is the key's default
/// value. An `OpenWithProgids` entry's data is empty: its *name* is the whole message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    pub key: String,
    pub name: Option<String>,
    pub data: String,
}

/// One thing `--unregister` removes: a whole key of ours, or a single value of ours inside a
/// key that is somebody else's (`.xlsx\OpenWithProgids` belongs to everyone who opens one).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Removal {
    Tree(String),
    Value { key: String, name: String },
}

fn value(key: impl Into<String>, name: Option<&str>, data: impl Into<String>) -> Value {
    Value {
        key: key.into(),
        name: name.map(str::to_owned),
        data: data.into(),
    }
}

/// The command a double-click runs: the executable, and the file quoted, since both paths may
/// hold spaces (`C:\Program Files\…`, `Quarterly Sales Report.fods`).
pub fn command(exe: &str) -> String {
    format!("\"{exe}\" \"%1\"")
}

/// The file name `Applications\…` is keyed by — whatever this copy of the executable is called.
fn file_name(exe: &str) -> &str {
    exe.rsplit(['\\', '/']).next().unwrap_or(exe)
}

/// Every value that offers this executable, at `exe`, for every type in [`TYPES`].
pub fn register(exe: &str) -> Vec<Value> {
    let open = command(exe);
    let icon = format!("\"{exe}\",0");
    let application = format!(r"Software\Classes\Applications\{}", file_name(exe));
    let mut values = Vec::new();

    for ty in TYPES {
        let prog = format!(r"Software\Classes\{}", ty.prog_id);
        values.push(value(&prog, None, said(ty.description)));
        values.push(value(&prog, Some("FriendlyTypeName"), said(ty.description)));
        values.push(value(format!(r"{prog}\DefaultIcon"), None, &icon));
        values.push(value(
            format!(r"{prog}\Application"),
            Some("ApplicationName"),
            APPLICATION,
        ));
        values.push(value(format!(r"{prog}\shell\open\command"), None, &open));
        // The offer itself. Note what is *not* here: `.ext`'s own default value, which is the
        // one that would make Grind the handler.
        values.push(value(
            format!(r"Software\Classes\{}\OpenWithProgids", ty.extension),
            Some(ty.prog_id),
            "",
        ));
        values.push(value(
            format!(r"{application}\SupportedTypes"),
            Some(ty.extension),
            "",
        ));
        values.push(value(
            format!(r"{CAPABILITIES}\FileAssociations"),
            Some(ty.extension),
            ty.prog_id,
        ));
    }

    values.push(value(&application, Some("FriendlyAppName"), APPLICATION));
    values.push(value(
        format!(r"{application}\shell\open\command"),
        None,
        &open,
    ));
    values.push(value(CAPABILITIES, Some("ApplicationName"), APPLICATION));
    values.push(value(
        CAPABILITIES,
        Some("ApplicationDescription"),
        said(DESCRIPTION),
    ));
    values.push(value(
        r"Software\RegisteredApplications",
        Some(APPLICATION),
        CAPABILITIES,
    ));
    values
}

/// Everything [`register`] wrote, as what to remove — whole keys where the key is ours, single
/// values where it is shared. `exe` names the `Applications\…` key, which is per file name.
pub fn unregister(exe: &str) -> Vec<Removal> {
    let mut removals: Vec<Removal> = TYPES
        .iter()
        .map(|ty| Removal::Tree(format!(r"Software\Classes\{}", ty.prog_id)))
        .collect();
    removals.extend(TYPES.iter().map(|ty| Removal::Value {
        key: format!(r"Software\Classes\{}\OpenWithProgids", ty.extension),
        name: ty.prog_id.to_owned(),
    }));
    removals.push(Removal::Tree(format!(
        r"Software\Classes\Applications\{}",
        file_name(exe)
    )));
    removals.push(Removal::Tree(r"Software\Grind".to_owned()));
    removals.push(Removal::Value {
        key: r"Software\RegisteredApplications".to_owned(),
        name: APPLICATION.to_owned(),
    });
    removals
}

/// Whether the offer has to be (re)written: when any type's command is missing, or runs a
/// different copy of the executable than this one. `registered` is what each of
/// [`witnesses`] holds, in that order.
pub fn needed(registered: &[Option<String>], exe: &str) -> bool {
    let open = command(exe);
    registered.len() != TYPES.len() || registered.iter().any(|r| r.as_deref() != Some(&open))
}

/// The keys [`needed`] reads: every `ProgID`'s open command, one per type.
pub fn witnesses() -> Vec<String> {
    TYPES
        .iter()
        .map(|ty| format!(r"Software\Classes\{}\shell\open\command", ty.prog_id))
        .collect()
}

/// What `--register` and `--unregister` tell the user they did.
pub fn registered_message() -> String {
    let extensions: Vec<&str> = TYPES.iter().map(|ty| ty.extension).collect();
    tr!(
        "Grind is now offered for {extensions} — in Explorer's \"Open with\" menu and in \
         Settings > Apps > Default apps.\n\nYour default apps are unchanged: whatever opened \
         these files before still does.",
        extensions = extensions.join(", ")
    )
}

pub const UNREGISTERED_MESSAGE: &str = tr_later!(
    "Grind is no longer offered for any file type. Nothing \
else was changed.\n\nStarting grind-win32 again offers it again; delete the executable after \
this if you are removing it."
);

#[cfg(windows)]
pub use registry::{offer, register_self, unregister_self};

/// The half that touches the registry: walk the lists above, and nothing else.
#[cfg(windows)]
mod registry {
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ, REG_VALUE_TYPE, RegCloseKey,
        RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetKeyValueW,
    };
    use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    use windows::core::PCWSTR;

    use grind_core::tr;

    use super::{Removal, Value};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// This executable's own path, as a double-click must spell it.
    fn exe() -> Result<String, String> {
        std::env::current_exe()
            .map_err(|e| tr!("where is this executable? {error}", error = e))
            .map(|path| path.display().to_string())
    }

    /// Write every value in `values`, then tell Explorer the associations changed so the
    /// *Open with* menu reflects them without a sign-out.
    fn apply(values: &[Value]) -> Result<(), String> {
        for v in values {
            let key = wide(&v.key);
            let name = v.name.as_deref().map(wide);
            let name_ptr = name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()));
            let bytes: Vec<u8> = wide(&v.data)
                .iter()
                .flat_map(|unit| unit.to_le_bytes())
                .collect();
            // `RegSetKeyValueW` creates the subkey when it is missing, so one call is one value.
            // SAFETY: the key, name and data are NUL-terminated and outlive the call, and `bytes`
            // is as long as it says.
            let set = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    PCWSTR(key.as_ptr()),
                    name_ptr,
                    REG_SZ.0,
                    Some(bytes.as_ptr().cast()),
                    bytes.len() as u32,
                )
            };
            if set.is_err() {
                return Err(tr!(
                    "could not write {key}",
                    key = format!("HKCU\\{}", v.key)
                ));
            }
        }
        notify();
        Ok(())
    }

    /// Remove every key and value in `removals`. One that is already gone is not an error:
    /// `--unregister` twice is the same as once.
    fn remove(removals: &[Removal]) -> Result<(), String> {
        for removal in removals {
            match removal {
                Removal::Tree(key) => {
                    let name = wide(key);
                    // SAFETY: `name` is NUL-terminated and outlives the call.
                    let result =
                        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(name.as_ptr())) };
                    if result.is_err() && result != ERROR_FILE_NOT_FOUND {
                        return Err(tr!("could not remove {key}", key = format!("HKCU\\{key}")));
                    }
                }
                Removal::Value { key, name } => {
                    let key_name = wide(key);
                    let mut open = HKEY::default();
                    // SAFETY: as above; `open` is closed on the one path that opened it.
                    if unsafe {
                        RegOpenKeyExW(
                            HKEY_CURRENT_USER,
                            PCWSTR(key_name.as_ptr()),
                            None,
                            KEY_SET_VALUE,
                            &raw mut open,
                        )
                    }
                    .is_err()
                    {
                        continue;
                    }
                    let value = wide(name);
                    // SAFETY: `open` is open for setting values and `value` outlives the call.
                    let result = unsafe { RegDeleteValueW(open, PCWSTR(value.as_ptr())) };
                    // SAFETY: `open` is not used again.
                    let _ = unsafe { RegCloseKey(open) };
                    if result.is_err() && result != ERROR_FILE_NOT_FOUND {
                        return Err(tr!(
                            "could not remove {name} from {key}",
                            name = name,
                            key = format!("HKCU\\{key}")
                        ));
                    }
                }
            }
        }
        notify();
        Ok(())
    }

    /// A key's default value as a string, or `None` when there is none.
    fn read_default(key: &str) -> Option<String> {
        let name = wide(key);
        let mut open = HKEY::default();
        // SAFETY: as above.
        unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(name.as_ptr()),
                None,
                KEY_READ,
                &raw mut open,
            )
        }
        .ok()
        .ok()?;
        let mut buffer = [0u16; 1024];
        let mut size = (buffer.len() * 2) as u32;
        let mut kind = REG_VALUE_TYPE::default();
        // SAFETY: `buffer` is `size` bytes long and outlives the call.
        let result = unsafe {
            RegQueryValueExW(
                open,
                PCWSTR::null(),
                None,
                Some(&raw mut kind),
                Some(buffer.as_mut_ptr().cast()),
                Some(&raw mut size),
            )
        };
        // SAFETY: `open` is not used again.
        let _ = unsafe { RegCloseKey(open) };
        if result.is_err() || kind != REG_SZ {
            return None;
        }
        let units = (size as usize / 2).min(buffer.len());
        let text = String::from_utf16_lossy(&buffer[..units]);
        Some(text.trim_end_matches('\0').to_owned())
    }

    fn notify() {
        // SAFETY: SHCNE_ASSOCCHANGED takes no items.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }

    /// What the window does on every start: write the offer when it is missing or names another
    /// copy of the executable, otherwise nothing, so an ordinary launch touches no key and
    /// notifies nothing. Best effort: an unwritable registry is no reason to refuse to open a
    /// document.
    pub fn offer() {
        let Ok(exe) = exe() else { return };
        let registered: Vec<Option<String>> = super::witnesses()
            .iter()
            .map(|key| read_default(key))
            .collect();
        if super::needed(&registered, &exe) {
            let _ = apply(&super::register(&exe));
        }
    }

    /// `--register`.
    pub fn register_self() -> Result<(), String> {
        apply(&super::register(&exe()?))
    }

    /// `--unregister`.
    pub fn unregister_self() -> Result<(), String> {
        remove(&super::unregister(&exe()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Program Files\Grind\grind-win32.exe";

    fn written(key: &str, name: Option<&str>) -> Option<String> {
        register(EXE)
            .into_iter()
            .find(|v| v.key == key && v.name.as_deref() == name)
            .map(|v| v.data)
    }

    /// The whole point: an extension's own default value — the one that says which program
    /// *is* its handler — is never among the values written, for any type. What is written
    /// under the extension is one `OpenWithProgids` entry, which only adds Grind to the list.
    #[test]
    fn no_extension_is_taken_only_offered() {
        let values = register(EXE);
        for ty in TYPES {
            let own = format!(r"Software\Classes\{}", ty.extension);
            assert!(
                !values.iter().any(|v| v.key == own),
                "{} has a value written on the extension's own key — that would make Grind \
                 its default",
                ty.extension
            );
            assert!(
                values
                    .iter()
                    .filter(|v| v.key.starts_with(&format!("{own}\\")))
                    .all(|v| v.key == format!(r"{own}\OpenWithProgids")),
                "only OpenWithProgids is touched under {}",
                ty.extension
            );
            assert_eq!(
                written(&format!(r"{own}\OpenWithProgids"), Some(ty.prog_id)),
                Some(String::new())
            );
        }
        assert!(
            !values.iter().any(|v| v.key.contains("UserChoice")),
            "UserChoice is the user's, and Windows guards it for that reason"
        );
    }

    #[test]
    fn excel_workbooks_are_offered_both_extensions() {
        for (ext, prog) in [
            (".xlsx", "Grind.Workbook"),
            (".xlsm", "Grind.MacroWorkbook"),
        ] {
            assert_eq!(
                written(
                    &format!(r"Software\Classes\{prog}\shell\open\command"),
                    None
                ),
                Some(format!("\"{EXE}\" \"%1\"")),
                "{ext}"
            );
            assert_eq!(
                written(r"Software\Grind\Capabilities\FileAssociations", Some(ext)),
                Some(prog.to_owned()),
                "{ext} is listed in Default apps"
            );
        }
    }

    #[test]
    fn default_apps_can_find_the_capabilities() {
        assert_eq!(
            written(r"Software\RegisteredApplications", Some("Grind")),
            Some(r"Software\Grind\Capabilities".to_owned())
        );
        assert_eq!(
            written(
                r"Software\Classes\Applications\grind-win32.exe",
                Some("FriendlyAppName")
            ),
            Some("Grind".to_owned())
        );
    }

    /// Every key `register` creates is ours or holds exactly one value of ours, and
    /// `unregister` removes each: a tree for what is wholly ours, a value where the key is
    /// shared. Nothing written survives an unregister, and nothing else is removed.
    #[test]
    fn unregister_removes_exactly_what_register_wrote() {
        let removals = unregister(EXE);
        let covered = |v: &Value| {
            removals.iter().any(|r| match r {
                Removal::Tree(tree) => v.key == *tree || v.key.starts_with(&format!("{tree}\\")),
                Removal::Value { key, name } => v.key == *key && v.name.as_deref() == Some(name),
            })
        };
        for v in register(EXE) {
            assert!(covered(&v), "{v:?} would survive --unregister");
        }
        for r in &removals {
            if let Removal::Tree(tree) = r {
                assert!(
                    !TYPES
                        .iter()
                        .any(|ty| tree.ends_with(&format!(r"\{}", ty.extension))),
                    "{tree} is an extension's key, which is not ours to delete"
                );
            }
        }
    }

    #[test]
    fn a_moved_or_damaged_offer_is_written_again_and_an_intact_one_is_not() {
        let all = |exe: &str| vec![Some(command(exe)); TYPES.len()];
        assert!(
            needed(&vec![None; TYPES.len()], EXE),
            "nothing registered yet"
        );
        assert!(!needed(&all(EXE), EXE));
        assert!(
            needed(&all(r"D:\grind-win32.exe"), EXE),
            "registered from the test disc, now run from somewhere else"
        );
        let mut one_gone = all(EXE);
        one_gone[0] = None;
        assert!(needed(&one_gone, EXE), "one ProgID deleted by hand");
        assert_eq!(witnesses().len(), TYPES.len());
        for key in witnesses() {
            assert!(
                register(EXE)
                    .iter()
                    .any(|v| v.key == key && v.name.is_none()),
                "{key} is read but never written"
            );
        }
    }

    #[test]
    fn the_command_quotes_both_paths() {
        assert_eq!(
            command(EXE),
            r#""C:\Program Files\Grind\grind-win32.exe" "%1""#
        );
        assert_eq!(file_name(EXE), "grind-win32.exe");
        assert_eq!(file_name("grind.exe"), "grind.exe");
    }

    /// Windows Installer writes [`register`]'s values for the installed window and deletes
    /// [`unregister`]'s keys on uninstall: rendered into `packaging/windows/associations.wxs`,
    /// which this rewrites and fails on when it is stale.
    #[test]
    fn the_installer_writes_the_same_list() {
        use std::fmt::Write as _;

        const FOLDER: &str = r"C:\INSTALLFOLDER\";
        let exe = format!("{FOLDER}grind-win32.exe");
        // A bracket, a brace or a leading `#` means something in a Windows Installer value.
        let installed = |s: &str| {
            assert!(
                !s.contains(['[', ']', '{', '}']) && !s.starts_with('#'),
                "{s} would be read as installer syntax"
            );
            s.replace(FOLDER, "[INSTALLFOLDER]")
        };
        let xml = |s: &str| {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
        };

        let mut wxs = String::from(
            r#"<?xml version="1.0" encoding="utf-8"?>
<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: AGPL-3.0-or-later
-->
<!-- Written by `cargo test -p grind-win32` from ui_win32/src/assoc.rs: edit that, not this. -->
<Wix xmlns="http://schemas.microsoft.com/wix/2006/wi">
  <Fragment>
    <DirectoryRef Id="INSTALLFOLDER">
    <Component Id="Associations" Guid="5bfea479-e2d6-4353-b273-39fffa49c6a1">
      <RegistryValue Root="HKCU" Key="Software\Grind\Installer" Name="Associations" Type="integer"
                     Value="1" KeyPath="yes" />
"#,
        );
        for v in register(&exe) {
            let name = v
                .name
                .map_or_default(|n| format!(r#" Name="{}""#, xml(&installed(&n))));
            let (key, data) = (xml(&installed(&v.key)), xml(&installed(&v.data)));
            writeln!(
                wxs,
                r#"      <RegistryValue Root="HKCU" Key="{key}"{name} Type="string" Value="{data}" />"#
            )
            .unwrap();
        }
        for removal in unregister(&exe) {
            if let Removal::Tree(key) = removal {
                // In the Registry table, a value named `-` with no data deletes its key and
                // everything under it on uninstall, and writes nothing on install.
                let key = xml(&installed(&key));
                writeln!(
                    wxs,
                    r#"      <RegistryValue Root="HKCU" Key="{key}" Name="-" Type="string" Value="" />"#
                )
                .unwrap();
            }
        }
        wxs.push_str("    </Component>\n    </DirectoryRef>\n  </Fragment>\n</Wix>\n");

        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../packaging/windows/associations.wxs"
        );
        // A Windows checkout may have turned every line ending into CRLF.
        let current = std::fs::read_to_string(path).map(|s| s.replace("\r\n", "\n"));
        if current.ok().as_deref() != Some(&wxs) {
            std::fs::write(path, &wxs).expect("write associations.wxs");
            panic!("{path} was stale and is rewritten: commit it");
        }
    }
}
