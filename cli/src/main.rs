// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `grind` — the suite CLI, and the parity ratchet.
//!
//! Every capability the core has is reachable from here, and `doc/cli-parity-sheet.md` plus
//! `tests/parity.rs` make that a build failure rather than a promise. A subcommand is one
//! `match` arm that drives [`App`]; anything longer than that belongs in the core.
//!
//! [`args`] is the command line as clap parses it, [`sheet`] and [`text`] are the two
//! applications' arms, and this file is the suite-level verbs and what the three share.
//! Diagnostics go to stderr, results to stdout, and an error never appears on stdout in either
//! format.

mod args;
mod calc;
mod diff;
mod failure;
mod fit;
mod guide;
mod init;
mod merge;
mod report;
mod settings;
mod sheet;
mod text;
mod words;
mod write;

use args::sheet::Command;
use args::text::TextCommand;
use args::{Align, Cli, PasteOp, Style, Top, VAlign};
use clap::{Parser, Subcommand, ValueEnum};
use failure::Failure;
use grind_core::lint::{Options as LintOptions, Report as LintFindings, Rule, Severity};
use grind_core::{tr, tr_n};
use grind_sheet::a1;
use grind_sheet::formula::lex::column_name;
use grind_sheet::numfmt;
use grind_sheet::style::{self, CellStyle};
use grind_sheet::view::Overlays;
use grind_sheet::{App, CellValue, DocumentKind, Pos, RecalcMode, Session};
use grind_text::App as TextApp;
use report::{
    Cell, CellsReport, DocumentReport, Format, LintReport, Name, Report, SheetInfo, Shown,
    TextDocumentReport, TextReport,
};
use sheet::{delimiter, locale, run_sheet};
use std::io::Read;
use std::path::{Path, PathBuf};
use text::{paper, run_text};

/// Whether this run saves anonymously: `--anonymous`, or the setting.
static ANONYMOUS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

fn anonymous() -> bool {
    ANONYMOUS.get().copied().unwrap_or_default()
}

/// The form a new file is written in when its name does not say: the setting `document-form`.
static DOCUMENT_FORM: std::sync::OnceLock<grind_core::odf::Form> = std::sync::OnceLock::new();

fn in_doubt() -> grind_core::odf::Form {
    DOCUMENT_FORM
        .get()
        .copied()
        .unwrap_or(grind_core::odf::Form::Flat)
}

/// What a PDF says about its document: nothing when asked, no person when this run is anonymous.
fn pdf_properties(without: bool) -> grind_print::Properties {
    if without {
        grind_print::Properties::Without
    } else if anonymous() {
        grind_print::Properties::Anonymous
    } else {
        grind_print::Properties::All
    }
}

fn env(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(name)
}

/// `bytes` as they are, or scrubbed when this run is anonymous — for what is written without an
/// `App`.
fn as_saved(bytes: Vec<u8>) -> Result<Vec<u8>, Failure> {
    if !anonymous() {
        return Ok(bytes);
    }
    let moment = grind_core::Moment::fixed(env);
    grind_core::odf::scrub(&bytes, &moment).map_err(|e| e.to_string().into())
}

/// Say that `file` ended in the middle, on standard error so that no output changes: the command
/// goes on with what is there.
fn warn_if(cut_short: bool, file: &Path) {
    if cut_short {
        eprintln!(
            "grind: {}",
            grind_open::cut_short(&file.display().to_string())
        );
    }
}

/// The sentence for a file that `error` kept from being read.
fn unread(file: &Path, error: &std::io::Error) -> String {
    tr!(
        "cannot read {file}: {error}",
        file = file.display(),
        error = error
    )
}

/// Open a text document, refusing one that is not.
fn open_text(file: &Path) -> Result<TextApp, Failure> {
    open_text_bytes(file, &document_bytes(file)?)
}

fn open_text_bytes(file: &Path, bytes: &[u8]) -> Result<TextApp, Failure> {
    let app = TextApp::new();
    let pictures = grind_text::commonmark::beside(file);
    app.open_markdown(&file.display().to_string(), bytes, &pictures)
        .map_err(|e| unopened(file, e))?;
    warn_if(app.is_cut_short(), file);
    Ok(app)
}

/// [`open_text`], with spelling checked the way the person has said text documents should be
/// — by default in the document's own language — and grammar checked by
/// the built-in checker: what `lint` opens with, so its `misspelt`, `grammar` and `style` rules
/// have something to ask. A document in a language there is no dictionary for is linted without
/// spelling, silently: `grind text spell` is where that is worth saying.
fn open_text_checked(file: &Path, hints: bool) -> Result<TextApp, String> {
    let app = open_text(file)?;
    let _ = grind_spell::preference::load(DocumentKind::Text).apply(&app);
    // The built-in checker, its opt-in rules with the hints: what `--hints` asks for is the
    // fuller look.
    app.set_checker(Some(std::sync::Arc::new(grind_grammar::Builtin {
        picky: hints,
        ..grind_grammar::Builtin::default()
    })));
    Ok(app)
}

/// `--language`: a tag naming one of the dictionaries this build carries.
fn spell_language(tag: &str) -> Result<grind_spell::Language, String> {
    grind_spell::Language::from_tag(tag).ok_or_else(|| {
        let have: Vec<&str> = grind_spell::Language::ALL.iter().map(|l| l.tag()).collect();
        tr!(
            "no dictionary for {tag}; this build has {languages}",
            tag = format!("{tag:?}"),
            languages = have.join(", ")
        )
    })
}

/// `grind build` over a script that ended with a map of documents: each into `dir` under its
/// name, in the form `--as` names — flat ODF by default, because it is the one that diffs.
fn write_series(
    all: &[(String, std::rc::Rc<grind_build::Artifact>)],
    dir: &Path,
    series_as: Option<&str>,
    no_recalc: bool,
    cli: &Cli,
) -> Result<Report, Failure> {
    use grind_build::Artifact;
    let kind = all[0].1.kind();
    let ext = match (series_as, kind) {
        (Some(ext), _) => ext.trim_start_matches('.'),
        (None, DocumentKind::Spreadsheet) => "fods",
        (None, _) => "fodt",
    };
    if !matches!(ext, "fodt" | "odt" | "fods" | "ods" | "grind" | "pdf") {
        return Err(tr!(
            "{ext} is not something a series is written as: fodt, odt, fods, ods, grind or pdf",
            ext = format!("{ext:?}")
        )
        .into());
    }
    if dir.extension().is_some() {
        return Err(tr!(
            "{dir} has an extension, and a series is written into a directory: one file per document",
            dir = dir.display()
        )
        .into());
    }
    if !cli.dry_run {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut written = Vec::new();
    for (name, one) in all {
        let path = dir.join(format!("{name}.{ext}"));
        match &**one {
            Artifact::Spreadsheet(app) => {
                if !no_recalc {
                    app.recalc().say()?;
                }
                fit::widen_unsized(app).say()?;
                if !cli.dry_run {
                    write::sheet(app, &path)?;
                }
            }
            Artifact::Text(app) => match ext {
                "pdf" => {
                    if !cli.dry_run {
                        let options = grind_print::Options {
                            paper: None,
                            title: Some(name.clone()),
                            properties: pdf_properties(false),
                        };
                        let (bytes, _) = grind_print::export(app, fonts(app, true), &options)?;
                        write::bytes(&path, &bytes)?;
                    }
                }
                _ => {
                    if !cli.dry_run {
                        write::text(app, &path)?;
                    }
                }
            },
            Artifact::Series(_) => unreachable!("a series is never nested"),
        }
        written.push(show_path(&path));
    }
    text_lines(written)
}

/// The fonts a PDF command sets the document in: the machine's as well as the bundled ones,
/// unless `--bundled-fonts` asks for output that is the same everywhere.
fn fonts(app: &TextApp, bundled_only: bool) -> grind_print::Fonts {
    if bundled_only {
        grind_print::Fonts::bundled()
    } else {
        grind_print::fonts_for(app)
    }
}

/// Resolve one address against the document.
fn at(app: &TextApp, address: &str) -> Result<usize, String> {
    let loc = grind_text::loc::parse(address).map_err(|e| e.to_string())?;
    app.resolve(&loc).map_err(|e| e.to_string())
}

/// A plain list of lines, which is most of what `grind text` prints.
fn text_lines(lines: Vec<String>) -> Result<Report, Failure> {
    Ok(Report::Text(TextReport { lines }))
}

/// Every node of the projection as a VS Code snippet — `.vscode/grind-projection.code-snippets`,
/// the one copy, read at compile time so `grind definitions --projection` needs no repository.
const PROJECTION_SNIPPETS: &str = include_str!("../../.vscode/grind-projection.code-snippets");

/// `project --anchors --as-read`: the span map of the file as written, in `--anchors`' own
/// shape — `address<TAB>line<TAB>start<TAB>end` — so one reader takes either.
///
/// The line is counted in the file itself, which is the text the spans are into; a document
/// that was not read from a projection has no such map, and saying so beats printing nothing.
fn as_read_report(
    file: &Path,
    anchors: Vec<grind_core::projection::Anchor>,
) -> Result<Report, Failure> {
    if anchors.is_empty() {
        return Err(tr!(
            "{file} was not read from a projection; --as-read describes a .grind as written",
            file = file.display()
        )
        .into());
    }
    let text = std::fs::read_to_string(file).map_err(|e| unread(file, &e))?;
    let line = |offset: usize| text[..offset.min(text.len())].matches('\n').count() + 1;
    text_lines(
        anchors
            .iter()
            .map(|a| {
                format!(
                    "{}\t{}\t{}\t{}",
                    a.address,
                    line(a.span.start),
                    a.span.start,
                    a.span.end
                )
            })
            .collect(),
    )
}

/// `<app> project`, for either application — the projection, or one of the two maps beside it.
///
/// One function because there is one answer: `Projection` is the container's type, the same
/// whatever document it came from, so printing it is container work and not an application's.
/// The verb is per app (R9, and `App::project` is per app), and what it prints is not.
fn project_report(
    projection: &grind_sheet::projection::Projection,
    tokens: bool,
    anchors: bool,
) -> Result<Report, Failure> {
    let text = projection.text();
    // The line a byte offset is on, 1-based — the number an editor puts in its gutter, so that
    // a span map printed here can be fed straight to one.
    let line = |offset: usize| text[..offset].matches('\n').count() + 1;
    text_lines(match (tokens, anchors) {
        (true, _) => projection
            .tokens()
            .iter()
            .map(|token| {
                format!(
                    "{}\t{}\t{}",
                    token.kind.name(),
                    token.span.start,
                    token.span.end
                )
            })
            .collect(),
        (_, true) => projection
            .anchors()
            .iter()
            .map(|anchor| {
                format!(
                    "{}\t{}\t{}\t{}",
                    anchor.address,
                    line(anchor.span.start),
                    anchor.span.start,
                    anchor.span.end
                )
            })
            .collect(),
        // `lines()` drops the trailing newline the projection ends with; `text_lines` puts one
        // back, so this is the file byte for byte.
        _ => text.lines().map(str::to_owned).collect(),
    })
}

/// Save if anything changed, then report — `finish`'s twin for text documents.
fn finish_text(app: &TextApp, cli: &Cli, file: &Path, changed: bool) -> Result<Report, Failure> {
    let written = changed && !cli.dry_run;
    if written {
        write::text(app, file)?;
    }
    Ok(Report::TextDocument(text_document(
        app, file, changed, written,
    )))
}

fn text_document(app: &TextApp, file: &Path, changed: bool, written: bool) -> TextDocumentReport {
    let counts = app.counts();
    TextDocumentReport {
        path: show_path(file),
        kind: None,
        changed,
        written,
        blocks: counts.blocks,
        words: counts.words,
        characters: counts.characters,
        headings: counts.headings,
        reading_minutes: counts.reading_minutes(),
        bookmarks: app.bookmarks().into_iter().map(|(name, _)| name).collect(),
        page: None,
        can_undo: app.can_undo(),
        can_redo: app.can_redo(),
        undo: app.undo_name().map(str::to_owned),
        redo: app.redo_name().map(str::to_owned),
    }
}

/// The one directory a script may read data from: `--data`, or the script's own. The walls around
/// it are `grind_build::Directory`'s.
fn data_root(script: &Path, data: Option<&Path>) -> Result<grind_build::Directory, String> {
    let root = match data {
        Some(dir) => dir.to_path_buf(),
        None => match script.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
            _ => PathBuf::from("."),
        },
    };
    grind_build::Directory::new(&root).map_err(|e| format!("--data {e}"))
}

/// musl's own allocator made the static Linux build 1.6–1.8x slower at import and recalc.
#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// `exit` rather than an `ExitCode`, which a WASI runtime reduces to success or failure.
fn main() {
    std::process::exit(status().into())
}

/// Run the command line, and say how it went.
fn status() -> u8 {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    // A script that asks for JSON is answered in English, whoever runs it.
    let settings = grind_spell::preference::settings();
    let language = grind_open::language().filter(|_| !failure::wants_json(&args));
    let cli = match words::parse(&args, language.as_deref()) {
        Ok(cli) => cli,
        Err(e) if e.use_stderr() && failure::wants_json(&args) => {
            failure::usage(&e).print(Format::Json);
            return failure::USAGE;
        }
        Err(e) => e.exit(),
    };
    let threaded = match cli.command {
        Top::Lsp => Some("lsp"),
        Top::Serve { .. } => Some("serve"),
        _ => None,
    };
    if let Some(verb) = threaded.filter(|_| cfg!(target_os = "wasi")) {
        let refusal = Failure::from(tr!(
            "grind {verb} needs threads, which WebAssembly has none of; run it with the grind \
             made for your system",
            verb = verb
        ));
        refusal.print(cli.format);
        return refusal.exit_code();
    }
    // A setting that cannot be read ends every command but the one that says and mends it.
    if !settings.problems.is_empty() && !matches!(cli.command, Top::Settings { .. }) {
        let wrong: Vec<String> = settings.problems.iter().map(ToString::to_string).collect();
        let refusal = Failure::from(wrong.join("\n"));
        refusal.print(cli.format);
        return refusal.exit_code();
    }
    let _ = ANONYMOUS.set(cli.anonymous || settings.anonymous());
    let _ = DOCUMENT_FORM.set(settings.document_form());
    // The language server owns stdout for as long as it runs: nothing may be printed around
    // it, so it never reaches the report below.
    if let Top::Lsp = cli.command {
        return lsp();
    }
    if let Top::Calc {
        lines,
        locale,
        open,
        save,
        force,
        extract,
        nth,
    } = &cli.command
    {
        return calc::run(&calc::Options {
            lines,
            locale: locale
                .clone()
                .or_else(grind_sheet::locale::from_environment),
            open: open.as_deref(),
            save: save.as_deref(),
            force: *force,
            extract: extract.as_deref(),
            nth: *nth,
            format: cli.format,
        });
    }
    // The server runs until killed, and says where it is on stderr as it starts.
    if let Top::Serve {
        dir,
        port,
        page,
        hosts,
        history,
        user_header,
    } = &cli.command
    {
        return serve(
            dir,
            *port,
            page.clone(),
            hosts,
            *history,
            user_header.clone(),
        );
    }
    match run(&cli) {
        Ok(report) => {
            report.print(cli.format);
            // A check that ran and found something — an *error*-severity lint finding, not a
            // warning, so CI can gate on a document contradicting itself — is its own status;
            // `diff --exit-code` and a merge with clashes keep git's 1.
            match report.failed() {
                true if matches!(report, Report::Diff(_) | Report::Merge(_)) => failure::REFUSED,
                true => failure::CHECK_FAILED,
                false => failure::DONE,
            }
        }
        Err(failure) => {
            failure.print(cli.format);
            failure.exit_code()
        }
    }
}

/// `grind lsp`: the server, with what it may not link itself handed in (`grind_lsp::Host`).
fn lsp() -> u8 {
    struct Host;
    impl grind_lsp::Host for Host {
        fn definitions(&self) -> String {
            grind_build::definitions()
        }
        fn check_script(&self, source: &str) -> Result<(), grind_lsp::ScriptError> {
            grind_build::check(source, "<script>").map_err(|e| grind_lsp::ScriptError {
                line: e.line,
                column: e.column,
                message: e.message,
            })
        }
        fn attach_spelling_sheet(&self, app: &App) {
            check_spelling(app);
        }
        fn attach_spelling_text(&self, app: &TextApp) {
            let _ = grind_spell::preference::load(DocumentKind::Text).apply(app);
        }
    }
    match grind_lsp::serve(&Host) {
        Ok(()) => failure::DONE,
        Err(message) => {
            eprintln!("grind lsp: {message}");
            failure::REFUSED
        }
    }
}

/// `grind serve`. The page is `--page`, or the one installed beside the binary.
fn serve(
    dir: &Path,
    port: u16,
    page: Option<PathBuf>,
    hosts: &[String],
    history: bool,
    user_header: Option<String>,
) -> u8 {
    let page = page.or_else(|| {
        let exe = std::env::current_exe().ok()?;
        let installed = exe.parent()?.parent()?.join("share/grind/web");
        installed.join("index.html").is_file().then_some(installed)
    });
    let shown = dir.display().to_string();
    let options = grind_server::Options {
        dir: dir.to_owned(),
        port,
        page: page.clone(),
        hosts: hosts.to_vec(),
        anonymous: anonymous(),
        history,
        user_header,
    };
    let ready = |port| {
        let address = format!("http://127.0.0.1:{port}/");
        eprintln!(
            "grind serve: {}",
            tr!("{dir} at {address}", dir = shown, address = address)
        );
        if page.is_none() {
            eprintln!(
                "grind serve: {}",
                tr!("no browser version installed, so only the API answers (--page)")
            );
        }
    };
    #[cfg(unix)]
    if let Err(message) = stop_on_signal() {
        eprintln!("grind serve: {message}");
        return failure::REFUSED;
    }
    match grind_server::serve(options, ready) {
        Ok(()) => failure::DONE,
        Err(message) => {
            eprintln!("grind serve: {message}");
            failure::REFUSED
        }
    }
}

/// Exit on SIGTERM and SIGINT. As PID 1 in a container a signal with no handler is ignored, so
/// without this a stop waits out the grace period. Every save is a rename, so exiting is safe.
#[cfg(unix)]
fn stop_on_signal() -> Result<(), String> {
    use signal_hook::consts::{SIGINT, SIGTERM};
    let mut signals = signal_hook::iterator::Signals::new([SIGTERM, SIGINT])
        .map_err(|e| tr!("cannot handle signals: {why}", why = e))?;
    std::thread::spawn(move || {
        if signals.forever().next().is_some() {
            std::process::exit(0);
        }
    });
    Ok(())
}

fn run(cli: &Cli) -> Result<Report, Failure> {
    match &cli.command {
        Top::Sheet { command } => run_sheet(command, cli),
        Top::Text { command } => run_text(command, cli),

        // --- suite-level: whatever the document is ---
        //
        // These two are the reason `grind_core::kind` exists. Everything else in this file
        // knows which application it is under; these have to work it out, and they do it by
        // reading the file rather than by trusting its name.
        Top::Meta {
            file,
            title,
            subject,
            description,
            keywords,
            no_keywords,
            author,
            no_author,
        } => {
            document_kind(file)?;
            let bytes = std::fs::read(file).map_err(|e| Failure::unreadable(unread(file, &e)))?;
            if grind_open::is_markdown(&file.display().to_string(), &bytes) {
                return Err(tr!(
                    "{file}: a Markdown file has no document properties",
                    file = file.display()
                )
                .into());
            }
            let author = match author.as_deref() {
                _ if *no_author => Some(String::new()),
                None => None,
                Some(_) if anonymous() => {
                    return Err(tr!("anonymous mode is on, so no name is written; \
                         `grind settings set identity.anonymous off` turns it off")
                    .into());
                }
                Some("") => Some(grind_core::Person::remembered().name.ok_or(tr!(
                    "no name is known to write: `grind settings set identity.name` sets one, \
                     or give it, as in --author 'Ada Lovelace'"
                ))?),
                Some(name) => Some(name.to_owned()),
            };
            let changes = grind_core::odf::MetaChanges {
                title: title.clone(),
                subject: subject.clone(),
                description: description.clone(),
                keywords: (*no_keywords || !keywords.is_empty()).then(|| keywords.clone()),
                author,
            };
            let set = changes
                .apply(&bytes)
                .map_err(|e| Failure::unreadable(format!("{}: {e}", file.display())))?;
            let set = as_saved(set)?;
            if !cli.dry_run && set != bytes {
                write::bytes(file, &set)?;
            }
            let bytes = set;
            let meta = grind_core::odf::Meta::read(&bytes)
                .map_err(|e| Failure::unreadable(format!("{}: {e}", file.display())))?;
            Ok(Report::Meta(meta))
        }
        Top::Settings { command } => settings::run(command.as_ref(), cli.dry_run),
        Top::Info { file } => match document_kind(file)? {
            DocumentKind::Spreadsheet => {
                let app = open_as(file, DocumentKind::Spreadsheet, cli)?;
                let mut report = document(&app, file, false, false, 0);
                report.kind = Some(DocumentKind::Spreadsheet.label());
                Ok(Report::Document(report))
            }
            DocumentKind::Text => {
                let app = open_text(file)?;
                let mut report = text_document(&app, file, false, false);
                report.kind = Some(DocumentKind::Text.label());
                report.page = Some(report::PageReport::new(app.page()));
                Ok(Report::TextDocument(report))
            }
            kind @ DocumentKind::Presentation => Err(unsupported(file, Some(kind)).into()),
        },

        // The suite-level third: the kind decides which application's rules run, and the
        // answer has one shape either way because a diagnostic is document-type-neutral.
        Top::Lint { file, hints, off } => {
            let options = lint_options(*hints, off);
            let findings = match document_kind(file)? {
                DocumentKind::Spreadsheet => {
                    let app = open_as(file, DocumentKind::Spreadsheet, cli)?;
                    check_spelling(&app);
                    app.lint(&options)
                }
                DocumentKind::Text => open_text_checked(file, *hints)?.lint(&options),
                kind @ DocumentKind::Presentation => {
                    return Err(unsupported(file, Some(kind)).into());
                }
            };
            Ok(lint_report(file, findings))
        }

        Top::Search { dir, query } => {
            let found = grind_server::search(dir, query).map_err(Failure::unreadable)?;
            for unread in &found.unread {
                let why = tr!(
                    "{file} was not searched: {error}",
                    file = unread.name,
                    error = unread.error
                );
                eprintln!("grind: {why}");
            }
            text_lines(
                (found.hits.iter())
                    .map(|hit| format!("{}\t{}\t{}", hit.name, hit.at, hit.text))
                    .collect(),
            )
        }

        // Two files of one kind, compared by their core; neither is written.
        Top::Diff {
            files,
            git,
            exit_code,
        } => Ok(Report::Diff(diff::run(files, *git, *exit_code)?)),

        Top::Merge {
            base,
            mine,
            theirs,
            out,
            prefer,
        } => Ok(Report::Merge(merge::run(&merge::Merge {
            base,
            mine,
            theirs,
            out,
            prefer: prefer.map(Into::into),
            dry_run: cli.dry_run,
        })?)),

        // The same function the two application verbs call, so the three cannot print three
        // different projections of one file.
        Top::Project {
            file,
            tokens,
            anchors,
            as_read,
        } => match document_kind(file)? {
            DocumentKind::Spreadsheet => {
                let app = open_as(file, DocumentKind::Spreadsheet, cli)?;
                if *as_read {
                    as_read_report(file, app.source_anchors())
                } else {
                    project_report(&app.project(), *tokens, *anchors)
                }
            }
            DocumentKind::Text => {
                let app = open_text(file)?;
                if *as_read {
                    as_read_report(file, app.source_anchors())
                } else {
                    project_report(&app.project(), *tokens, *anchors)
                }
            }
            kind @ DocumentKind::Presentation => Err(unsupported(file, Some(kind)).into()),
        },

        // The one verb that runs a script, and the only place in the suite that links an
        // evaluator (R11). Note what it does *not* do: it never reads the output, so building
        // over an existing document replaces it rather than editing it — a build product is
        // the script's answer, not a document with a history.
        Top::Build {
            script,
            out,
            series_as,
            no_recalc,
            data,
        } => {
            let source = std::fs::read_to_string(script)
                .map_err(|e| Failure::unreadable(unread(script, &e)))?;
            // Data comes from one directory a *person* named — `--data`, or the one the script
            // is in, which is what makes `json("prices.json")` mean the file beside it. The
            // walls around it are `grind_build::Directory`'s, not this file's (doc/dsl.md §2).
            let root = data_root(script, data.as_deref())?;
            let built = grind_build::build_with(
                &source,
                &script.display().to_string(),
                std::rc::Rc::new(root),
            )?;
            match built {
                grind_build::Artifact::Series(all) => {
                    write_series(&all, out, series_as.as_deref(), *no_recalc, cli)
                }
                grind_build::Artifact::Spreadsheet(app) => {
                    if !no_recalc {
                        // A generated document has no cached values until something computes
                        // them, and a formula saved without one renders blank in LibreOffice.
                        let recalc = app.recalc().say()?;
                        if recalc.spoiled > 0 {
                            eprintln!(
                                "grind: {}",
                                tr_n!(
                                    "{count} cell uses a function this build does not \
                                     implement and was left as the script wrote it; see \
                                     `grind sheet functions`",
                                    "{count} cells use a function this build does not \
                                     implement and were left as the script wrote them; see \
                                     `grind sheet functions`",
                                    recalc.spoiled
                                )
                            );
                        }
                    }
                    fit::widen_unsized(&app).say()?;
                    finish(&app, cli, out, true)
                }
                grind_build::Artifact::Text(app) => finish_text(&app, cli, out, true),
            }
        }

        // The same script, built the same way, and its `test_` functions called with what it
        // built. Nothing is written; a failed test is the command's failure (`Report::failed`).
        Top::Test { script, data } => {
            let source = std::fs::read_to_string(script)
                .map_err(|e| Failure::unreadable(unread(script, &e)))?;
            let root = data_root(script, data.as_deref())?;
            let tests = grind_build::test::run(
                &source,
                &script.display().to_string(),
                std::rc::Rc::new(root),
            )?;
            Ok(Report::Tests(report::TestsReport::new(
                &show_path(script),
                &tests,
            )))
        }

        // No document, no script — the vocabulary itself, for an editor. The engine's own answer:
        // what `grind build` registered, so it cannot describe a function that is not there.
        //
        // The projection's snippets are the exception: written by hand, held to the grammar by
        // `cli/tests/editor.rs`, and compiled in so an installed `grind` can hand them to a
        // project with no copy of this repository.
        Top::Guide => text_lines(guide::GUIDE.lines().map(str::to_owned).collect()),
        Top::UserGuide { out } => {
            write::bytes(out, grind_open::USER_GUIDE)?;
            text_lines(vec![show_path(out)])
        }

        Top::Definitions {
            snippets,
            projection,
        } => Ok(Report::Text(TextReport {
            lines: match (*projection, *snippets) {
                (true, _) => PROJECTION_SNIPPETS.to_owned(),
                (false, true) => grind_build::snippets(),
                (false, false) => grind_build::definitions(),
            }
            .lines()
            .map(str::to_owned)
            .collect(),
        })),

        // Handled in `main`, before anything that prints: the server owns stdout.
        Top::Lsp => unreachable!("`main` runs the language server itself"),
        Top::Serve { .. } => unreachable!("`main` runs the server itself"),
        Top::Calc { .. } => unreachable!("`main` runs the tape itself"),

        // No document and no script: a directory around them (`doc/init.md`).
        Top::Init {
            dir,
            template,
            update,
            force,
        } => Ok(Report::Init(init::init(
            dir,
            init::Options {
                template: *template,
                force: *force,
                update: *update,
            },
            PROJECTION_SNIPPETS,
        )?)),

        // No document: the list is the core's, so every window's About and this agree.
        Top::Licences { list: true } => Ok(Report::Components(
            grind_core::third_party::components()
                .iter()
                .map(Into::into)
                .collect(),
        )),
        Top::Licences { list: false } => Ok(Report::Text(TextReport {
            lines: grind_core::third_party::notices()
                .lines()
                .map(str::to_owned)
                .collect(),
        })),

        Top::Words { add, remove } => {
            use grind_spell::personal;
            if let Some(typed) = add {
                personal::add(&personal::word(typed)?).map_err(|e| e.to_string())?;
            }
            if let Some(word) = remove
                && !personal::remove(word).map_err(|e| e.to_string())?
            {
                let word = format!("{word:?}");
                return Err(tr!("{word} is not in your dictionary", word = word).into());
            }
            text_lines(personal::words())
        }

        Top::Convert { file, out } => match document_kind(file)? {
            DocumentKind::Spreadsheet => {
                let app = open_as(file, DocumentKind::Spreadsheet, cli)?;
                finish(&app, cli, out, true)
            }
            DocumentKind::Text => {
                let app = open_text(file)?;
                finish_text(&app, cli, out, true)
            }
            kind @ DocumentKind::Presentation => Err(unsupported(file, Some(kind)).into()),
        },
    }
}

fn lint_options(hints: bool, off: &[String]) -> LintOptions {
    LintOptions {
        hints,
        off: off.to_vec(),
    }
}

/// The core's findings as the CLI's report: the same list, with the counts a script reads
/// instead of re-deriving and the path that says what was linted.
fn lint_report(file: &Path, findings: LintFindings) -> Report {
    let count = |severity| {
        findings
            .diagnostics
            .iter()
            .filter(|d| d.severity == severity)
            .count()
    };
    Report::Lint(LintReport {
        path: file.display().to_string(),
        errors: count(Severity::Error),
        warnings: count(Severity::Warning),
        hints: count(Severity::Hint),
        truncated: findings.truncated,
        diagnostics: findings.diagnostics,
    })
}

/// `--rules`: the rule table, `id<TAB>severity<TAB>what`.
///
/// Printed from the same `RULES` array the linter runs, so the list cannot describe rules that
/// do not exist — the `funcs::implemented()` argument, one crate over.
fn rule_list(rules: &[Rule]) -> Report {
    Report::Text(TextReport {
        lines: rules
            .iter()
            .map(|rule| format!("{}\t{}\t{}", rule.id, rule.severity, rule.what))
            .collect(),
    })
}

/// What kind of document a file holds, read from its bytes — or, for plain text that is not
/// ODF, from a Markdown name, which is a text document.
fn document_kind(file: &Path) -> Result<DocumentKind, Failure> {
    let bytes = std::fs::read(file).map_err(|e| Failure::unreadable(unread(file, &e)))?;
    grind_sheet::kind(&bytes)
        .or_else(|| {
            grind_open::is_markdown(&file.display().to_string(), &bytes)
                .then_some(DocumentKind::Text)
        })
        .ok_or_else(|| Failure::unreadable(unsupported(file, None)))
}

/// The diagnostic for a document this build has no application for — and, when there is one,
/// the command that would have worked. Telling a user what to type instead is most of the
/// value of knowing the kind at all.
fn unsupported(file: &Path, kind: Option<DocumentKind>) -> String {
    let file = file.display();
    let Some(kind) = kind else {
        return tr!("{file}: not an OpenDocument file", file = file);
    };
    let name = kind_name(kind);
    if let Some(command) = kind.command() {
        tr!(
            "{file} is a {kind}; try `grind {command}`",
            file = file,
            kind = name,
            command = command
        )
    } else {
        tr!(
            "{file} is a {kind}, which this build does not open",
            file = file,
            kind = name
        )
    }
}

/// A kind of document in a sentence.
fn kind_name(kind: DocumentKind) -> &'static str {
    match kind {
        DocumentKind::Spreadsheet => tr!("spreadsheet"),
        DocumentKind::Text => tr!("text document"),
        DocumentKind::Presentation => tr!("presentation"),
    }
}

/// Attach the remembered spreadsheet spelling setting to `app` — nothing at all when it is `off`.
/// A language with no dictionary is linted without
/// spelling, silently: `grind sheet spell` is where that is worth saying.
fn check_spelling(app: &App) {
    let _ = grind_spell::preference::load(DocumentKind::Spreadsheet).apply(app);
}

fn open_as(file: &Path, wanted: DocumentKind, cli: &Cli) -> Result<App, Failure> {
    let bytes = std::fs::read(file).map_err(|e| Failure::unreadable(unread(file, &e)))?;
    match grind_sheet::kind(&bytes) {
        Some(kind) if kind == wanted => load(file, cli),
        other => Err(unsupported(file, other).into()),
    }
}

trait Say<T> {
    fn say(self) -> Result<T, String>;
}

impl<T, E: std::fmt::Display> Say<T> for std::result::Result<T, E> {
    fn say(self) -> Result<T, String> {
        self.map_err(|e| e.to_string())
    }
}

/// The core's [`numfmt::Kind`] for a command-line style. The caller handles the
/// ones that are not a family.
fn kind(style: Style) -> numfmt::Kind {
    match style {
        Style::Number => numfmt::Kind::Number,
        Style::Percent => numfmt::Kind::Percentage,
        Style::Currency => numfmt::Kind::Currency,
        Style::Date => numfmt::Kind::Date,
        Style::Time => numfmt::Kind::Time,
        Style::Boolean => numfmt::Kind::Boolean,
        Style::Text => numfmt::Kind::Text,
        Style::General | Style::Datetime | Style::Duration | Style::Fraction => {
            unreachable!("handled by the caller")
        }
    }
}

/// The bytes of `file`, read once: it can be a pipe.
fn document_bytes(file: &Path) -> Result<Vec<u8>, Failure> {
    std::fs::read(file).map_err(|e| unopened(file, grind_core::Error::from(e)))
}

/// `file` is not a document this command opens, and why.
fn unopened(file: &Path, why: impl std::fmt::Display) -> Failure {
    Failure::unreadable(format!("{}: {why}", file.display()))
}

/// Say what importing `file` lost, if anything: with `--strict` as the failure, otherwise on standard
/// error — or in the report, where that is JSON.
fn say_lost(warning: Option<String>, strict: bool, cli: &Cli) -> Result<(), Failure> {
    match warning {
        Some(why) if strict => Err(Failure {
            kind: failure::Kind::Lossy,
            message: why,
            at: None,
        }),
        Some(why) => {
            if matches!(cli.format, report::Format::Text) {
                eprintln!("grind: {why}");
            }
            Ok(())
        }
        None => Ok(()),
    }
}

/// [`load`] for a command that writes no spreadsheet, so it takes an Excel workbook too. That one is
/// imported in memory, and `out` is where its report says it went.
fn load_to_export(
    file: &Path,
    out: Option<&Path>,
    strict: bool,
    cli: &Cli,
) -> Result<(App, Option<report::Imported>), Failure> {
    let bytes = document_bytes(file)?;
    if !grind_xlsx::sniff(&bytes) {
        return Ok((load_bytes(file, &bytes, cli)?, None));
    }
    let (document, read) = grind_xlsx::import_bytes(&bytes).map_err(|e| unopened(file, e))?;
    say_lost(read.warning(&file_name(file)), strict, cli)?;
    let import = report::ImportReport::new(
        &show_path(file),
        &out.map_or_else(|| "-".to_owned(), show_path),
        &document,
        &read,
        true,
        strict,
    );
    let app = App::new();
    app.open_document(document).say()?;
    Ok((app, Some(report::Imported::Sheet(Box::new(import)))))
}

/// [`open_text`] for a command that writes no text document, so it takes a Word document too, as
/// [`load_to_export`] does a workbook.
fn open_text_to_export(
    file: &Path,
    out: Option<&Path>,
    strict: bool,
    cli: &Cli,
) -> Result<(TextApp, Option<report::Imported>), Failure> {
    let bytes = document_bytes(file)?;
    if !grind_docx::sniff(&bytes) {
        return Ok((open_text_bytes(file, &bytes)?, None));
    }
    let (document, read) = grind_docx::import_bytes(&bytes).map_err(|e| unopened(file, e))?;
    say_lost(read.warning(&file_name(file)), strict, cli)?;
    let import = report::TextImportReport::new(
        &show_path(file),
        &out.map_or_else(|| "-".to_owned(), show_path),
        &document,
        &read,
        true,
        strict,
    );
    let app = TextApp::new();
    app.open_document(document).say()?;
    Ok((app, Some(report::Imported::Text(Box::new(import)))))
}

/// A path's last part, for a sentence about the file.
fn file_name(file: &Path) -> String {
    file.file_name()
        .unwrap_or(file.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// Open the document and, if a session file was named, resume its history.
fn load(file: &Path, cli: &Cli) -> Result<App, Failure> {
    load_bytes(file, &document_bytes(file)?, cli)
}

fn load_bytes(file: &Path, bytes: &[u8], cli: &Cli) -> Result<App, Failure> {
    let app = App::new();
    app.open_bytes(&file.display().to_string(), bytes)
        .map_err(|e| unopened(file, e))?;
    warn_if(app.is_cut_short(), file);
    if let Some(path) = &cli.session
        && path.exists()
    {
        let raw = std::fs::read_to_string(path).map_err(|e| {
            tr!(
                "cannot read session {file}: {why}",
                file = path.display(),
                why = e
            )
        })?;
        let session: Session = serde_json::from_str(&raw).map_err(|e| {
            tr!(
                "cannot parse session {file}: {why}",
                file = path.display(),
                why = e
            )
        })?;
        app.restore_session(session);
    }
    Ok(app)
}

/// Persist the document when it changed, then the session, then report.
///
/// Also the one place staleness is reported, because it is the one place every mutating
/// command passes through. A cached value and a formula are two claims about the same cell,
/// and editing a cell a formula *reads* makes them disagree without touching the formula's
/// own cell — so `set B2 4321` leaves `B5 = SUM([.B2:.B4])` on disk next to the total it
/// used to have. ODF has no dirty bit, and every reader including LibreOffice shows the
/// cached value, so a document written that way is quietly wrong until someone recalculates
/// it.
///
/// Warned about rather than fixed. Recalculating on every edit would be the wrong default
/// for the same reason `sheet recalc` prints `spoiled`: this build implements the Small
/// Group, a document is free to use any of Part 4's other ~370 functions, and recalculating
/// one that does turns good cached values into `#NAME?`. Choosing that is the user's, which
/// is what a separate command means.
fn finish(app: &App, cli: &Cli, file: &Path, changed: bool) -> Result<Report, Failure> {
    let written = changed && !cli.dry_run;
    if written {
        write::sheet(app, file)?;
    }
    save_session(app, cli)?;

    // Only after a change, and only over a document that has formulas — `stale` costs a
    // recalculation, and asking it of `sheet info` would make reading a document as
    // expensive as recalculating one.
    let stale = if changed && (0..app.sheet_count()).any(|i| app.formula_count(i).unwrap_or(0) > 0)
    {
        app.stale()
    } else {
        grind_sheet::Recalc::default()
    };
    if stale.changed > 0 {
        let mut said = tr_n!(
            "{count} formula cell now disagrees with its cached value — \
             run `grind sheet recalc`",
            "{count} formula cells now disagree with their cached values — \
             run `grind sheet recalc`",
            stale.changed
        );
        if stale.spoiled > 0 {
            said += "\n";
            said += &tr_n!(
                "{count} of them would become an error: a name that is no longer defined, or a \
                 function this build does not implement; see `grind sheet functions`",
                "{count} of them would become errors: a name that is no longer defined, or a \
                 function this build does not implement; see `grind sheet functions`",
                stale.spoiled
            );
        }
        eprintln!("grind: {said}");
    }
    Ok(Report::Document(document(
        app,
        file,
        changed,
        written,
        stale.changed,
    )))
}

fn save_session(app: &App, cli: &Cli) -> Result<(), String> {
    let (Some(path), false) = (&cli.session, cli.dry_run) else {
        return Ok(());
    };
    let session = serde_json::to_string(&app.session()).expect("session is serializable");
    grind_core::atomic::write(path, session).map_err(|e| {
        tr!(
            "cannot write session {file}: {why}",
            file = path.display(),
            why = e
        )
    })
}

fn document(app: &App, file: &Path, changed: bool, written: bool, stale: usize) -> DocumentReport {
    let sheets = (0..app.sheet_count())
        .map(|i| {
            let (rows, cols) = app.used_extent(i).unwrap_or((0, 0));
            SheetInfo {
                name: app.sheet_name(i).unwrap_or_default(),
                rows,
                cols,
                formulas: app.formula_count(i).unwrap_or(0),
                hidden: app.sheet_hidden(i).unwrap_or(false),
                frozen_rows: app.frozen(i).unwrap_or_default().0,
                frozen_cols: app.frozen(i).unwrap_or_default().1,
            }
        })
        .collect();
    DocumentReport {
        path: show_path(file),
        kind: None,
        changed,
        written,
        stale,
        sheets,
        names: app
            .names()
            .into_iter()
            .map(|(name, expression)| Name { name, expression })
            .collect(),
        locale: app.locale().map(|locale| locale.tag()),
        can_undo: app.can_undo(),
        can_redo: app.can_redo(),
        undo: app.undo_name(),
        redo: app.redo_name(),
    }
}

/// `key<TAB>value` lines, the shape every `--show` prints in.
/// `SortAscending` as `sort-ascending`.
fn kebab(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_uppercase() && !out.is_empty() {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn lines(rows: impl Iterator<Item = (String, String)>) -> Report {
    Report::Text(TextReport {
        lines: rows.map(|(key, value)| format!("{key}\t{value}")).collect(),
    })
}

/// A text file, or standard input for `-`.
///
/// Read as **bytes** and decoded by `csv::decode`, so a file in a legacy encoding — which is
/// what an older Excel writes when it is not asked for UTF-8 — gets a sentence naming the fix
/// rather than mojibake in a document. Guessing the encoding is the alternative, and a wrong
/// guess is silent: `doc/not-doing.md`'s rule about semantics applies to text as much as to
/// numbers. The sentence is the core's (`csv::NOT_UTF8`) now that three windows say it too;
/// what belongs here is the subject in front of it.
fn read_text_file_or_stdin(source: &str) -> Result<String, String> {
    let bytes = match source {
        "-" => {
            let mut bytes = Vec::new();
            std::io::stdin()
                .read_to_end(&mut bytes)
                .map_err(|e| tr!("cannot read stdin: {why}", why = e))?;
            bytes
        }
        path => std::fs::read(path).map_err(|e| format!("{path}: {e}"))?,
    };
    grind_sheet::csv::decode(bytes).map_err(|why| format!("{source}: {why}"))
}

fn read_stdin_if_dash(value: &str) -> Result<String, String> {
    if value != "-" {
        return Ok(value.to_owned());
    }
    let mut buffer = String::new();
    std::io::stdin()
        .read_to_string(&mut buffer)
        .map_err(|e| tr!("cannot read stdin: {why}", why = e))?;
    Ok(buffer.trim_end_matches('\n').to_owned())
}

fn show_path(path: &Path) -> String {
    path.display().to_string()
}
