// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The structural verbs — Fill Down and Right, hiding, showing and sizing tracks, a name for the
//! selection, Export as CSV, and on a page a table and a bookmark. Each is one core call over
//! what `sheet/verbs.rs` reads off the selection, with a question asked through `prompt.rs`
//! where the verb needs an answer first.

use grind_core::{said, tr};
use std::path::Path;

use grind_sheet::nav::Dir;
use grind_sheet::{Pos, RecalcMode};
use grind_text::caret::Editor;
use grind_text::table_look::Axis;
use grind_text::{App, Caret};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSModalResponseOK, NSOpenPanel, NSSavePanel};
use objc2_foundation::NSString;

use crate::grid_view::Pane;
use crate::menu::{Command, Track};
use crate::notice;
use crate::page_view::TextPane;
use crate::places::NameVerb;
use crate::prompt;
use crate::sheet::chart;
use crate::sheet::filter;
use crate::sheet::geom::{HEADER_H, HEADER_W, PT_PER_MM};
use crate::sheet::verbs;
use crate::text::state::table_size;
use grind_text::picture;

impl Pane {
    /// As many rows or columns as are selected, on `side` of them, the selection moving onto the
    /// new ones (`nav::insert`).
    fn insert_lines(&self, side: Dir) -> grind_sheet::Result<()> {
        let inserted =
            grind_sheet::nav::insert(&self.app, self.sheet.get(), self.selection.get(), side)?;
        self.select(inserted);
        Ok(())
    }

    /// What the spreadsheet prints as a PDF, in the bundled faces and the Mac's own.
    fn pdf(&self, properties: grind_print::Properties) -> crate::paper::Made {
        let options = grind_print::Options {
            properties,
            ..grind_print::Options::default()
        };
        let fonts = grind_print::fonts_for_sheets(&self.app);
        grind_print::export_sheets(&self.app, fonts, &options, None)
    }

    /// One of the grid's structural verbs.
    pub fn structure(&self, command: Command, mtm: MainThreadMarker) {
        let ends_edit = matches!(
            command,
            Command::InsertRows
                | Command::InsertRowsBelow
                | Command::DeleteRows
                | Command::InsertCols
                | Command::InsertColsRight
                | Command::DeleteCols
                | Command::ChooseEntry
                | Command::AcceptEntries
                | Command::DataBars
        );
        if ends_edit && !self.settled() {
            return;
        }
        let (sheet, selection) = (self.sheet.get(), self.selection.get());
        let done = match command {
            // ponytail: a fill over several columns is one `App::fill_shown` each, so as many ⌘Z as
            // columns. `fill` takes one source; the trigger is a user filling a wide block.
            Command::Fill(down) => grind_sheet::nav::fills(selection, down)
                .into_iter()
                .try_for_each(|(source, start, end)| {
                    self.app
                        .fill_shown(sheet, source, start, end, RecalcMode::Document)
                        .map(|_| ())
                }),
            // The cell the selection grew from into the whole selection — one `App::fill_shown`, one undo step.
            Command::FillAcross => {
                let (start, end) = selection.rect();
                self.app
                    .fill_shown(sheet, selection.anchor, start, end, RecalcMode::Document)
                    .map(|_| ())
            }
            // A whole row or column is cut to the part in use first (`nav::target`).
            Command::Merge(merge) => {
                let used = self.app.used_extent(sheet).unwrap_or((0, 0));
                let (start, end) = grind_sheet::nav::target(selection, used);
                if merge {
                    self.app.merge(sheet, start, end).map(|_| ())
                } else {
                    self.app.unmerge(sheet, start, end).map(|_| ())
                }
            }
            Command::InsertRows => self.insert_lines(Dir::Up),
            Command::InsertRowsBelow => self.insert_lines(Dir::Down),
            Command::InsertCols => self.insert_lines(Dir::Left),
            Command::InsertColsRight => self.insert_lines(Dir::Right),
            Command::DeleteRows => {
                let rows = verbs::rows(selection);
                self.app
                    .delete_rows(sheet, rows.start, rows.end - rows.start)
            }
            Command::DeleteCols => {
                let cols = verbs::cols(selection);
                self.app
                    .delete_cols(sheet, cols.start, cols.end - cols.start)
            }
            Command::Rows(Track::Hide) => self
                .app
                .set_row_hidden(sheet, verbs::rows(selection), true)
                .map(|_| ()),
            Command::Rows(Track::Show) => self
                .app
                .set_row_hidden(sheet, verbs::rows(selection), false)
                .map(|_| ()),
            Command::Columns(Track::Hide) => self
                .app
                .set_col_hidden(sheet, verbs::cols(selection), true)
                .map(|_| ()),
            Command::Columns(Track::Show) => self
                .app
                .set_col_hidden(sheet, verbs::cols(selection), false)
                .map(|_| ()),
            // A row given back to its content is a row without a height of its own.
            Command::Rows(Track::Fit) => self
                .app
                .set_row_height(sheet, verbs::rows(selection), None)
                .map(|_| ()),
            // Only the columns in use: a whole row selected is sixteen thousand of them, and
            // past the used extent there is no text to fit to (`fit::columns_in_use`).
            Command::Columns(Track::Fit) => {
                let cols =
                    grind_sheet::fit::columns_in_use(&self.app, sheet, verbs::cols(selection));
                self.fit(cols, 0..0)
            }
            Command::HideSheet => {
                let hidden = self.app.set_sheet_hidden(sheet, true);
                if hidden.is_ok() {
                    let shown = |i: &usize| !self.app.sheet_hidden(*i).unwrap_or(true);
                    let next = (sheet + 1..self.app.sheet_count())
                        .find(shown)
                        .or_else(|| (0..sheet).rev().find(shown))
                        .unwrap_or(0);
                    self.show_sheet(next);
                }
                hidden
            }
            Command::ShowSheet => {
                let hidden: Vec<String> = (0..self.app.sheet_count())
                    .filter(|&i| self.app.sheet_hidden(i).unwrap_or(false))
                    .filter_map(|i| self.app.sheet_name(i).ok())
                    .collect();
                let Some(first) = hidden.first() else {
                    prompt::tell(mtm, tr!("No sheet is hidden."), "");
                    return;
                };
                let Some(name) = prompt::ask(
                    mtm,
                    tr!("Show Hidden Sheet"),
                    &tr!("Hidden: {sheets}.", sheets = hidden.join(", ")),
                    tr!("Show"),
                    first,
                ) else {
                    return;
                };
                grind_sheet::a1::sheet(&self.app, name.trim()).and_then(|shown| {
                    self.app.set_sheet_hidden(shown, false)?;
                    self.show_sheet(shown);
                    Ok(())
                })
            }
            Command::Freeze => match self.app.frozen(sheet) {
                Ok((0, 0)) => {
                    self.app
                        .set_frozen(sheet, selection.active.row, selection.active.col)
                }
                Ok(_) => self.app.set_frozen(sheet, 0, 0),
                Err(error) => Err(error),
            },
            Command::PrintRange => verbs::toggle_print_range(&self.app, sheet, selection)
                .map(|said| self.say(Some((&said, None)))),
            Command::PrintRepeat => verbs::toggle_print_repeat(&self.app, sheet, selection)
                .map(|said| self.say(Some((&said, None)))),
            Command::FitAll => {
                self.fit(grind_sheet::fit::all_columns(&self.app, sheet), 0..u32::MAX)
            }
            Command::FitOnOpen => {
                let on = !grind_sheet::fit::on_open();
                match grind_sheet::fit::remember_on_open(on) {
                    Ok(()) if on => self.show_fit(),
                    Ok(()) => self.hide_fit(),
                    Err(why) => self.say(Some((&why, None))),
                }
                return;
            }
            Command::KeepFit => {
                let sheets = 0..self.app.sheet_count();
                if !sheets.clone().any(|sheet| self.app.shows_fit(sheet)) {
                    prompt::tell(
                        mtm,
                        tr!("No fitted sizes to keep."),
                        tr!("View ▸ Fit on Open shows them."),
                    );
                    return;
                }
                sheets
                    .into_iter()
                    .try_for_each(|sheet| self.app.keep_fit(sheet).map(|_| ()))
            }
            Command::Rows(Track::Size) | Command::Columns(Track::Size) => {
                let rows = matches!(command, Command::Rows(_));
                let Some(size) = prompt::ask(
                    mtm,
                    if rows {
                        tr!("Row Height")
                    } else {
                        tr!("Column Width")
                    },
                    tr!("A length, such as 2.5cm, 1in or 64pt."),
                    tr!("Set"),
                    "",
                ) else {
                    return;
                };
                if rows {
                    self.app
                        .set_row_height(sheet, verbs::rows(selection), Some(size))
                } else {
                    self.app
                        .set_col_width(sheet, verbs::cols(selection), Some(size))
                }
                .map(|_| ())
            }
            Command::Comment => {
                let at = selection.active;
                let was = verbs::comment_at(&self.app, sheet, at);
                let Some(text) = prompt::edit(
                    mtm,
                    &tr!(
                        "Comment on {address}",
                        address = grind_sheet::a1::format(None, at)
                    ),
                    tr!("Leave it empty to take the comment away."),
                    tr!("Set"),
                    &was.map_or_default(|comment| comment.text),
                ) else {
                    return;
                };
                verbs::comment_on(&self.app, sheet, at, &text).map(|_| ())
            }
            Command::ChooseEntry => {
                if !self.grid_view().is_some_and(|view| view.offer_list()) {
                    self.say(Some((tr!("No list for this cell"), None)));
                }
                return;
            }
            Command::AcceptEntries => {
                let Some(line) = prompt::edit(
                    mtm,
                    tr!("Accepted Entries"),
                    said(grind_sheet::validation::LINE_HELP),
                    tr!("Set"),
                    &grind_sheet::validation::accepted_line(&self.app, sheet, selection),
                ) else {
                    return;
                };
                grind_sheet::validation::accept(&self.app, sheet, selection, &line).map(|_| ())
            }
            Command::DataBars => {
                let Some(line) = prompt::edit(
                    mtm,
                    tr!("Data Bars"),
                    said(grind_sheet::BAR_LINE_HELP),
                    tr!("Set"),
                    &grind_sheet::bar_line(&self.app, sheet, selection),
                ) else {
                    return;
                };
                grind_sheet::set_bar_line(&self.app, sheet, selection, &line).map(|_| ())
            }
            Command::LinkCell => {
                let at = selection.active;
                let Some(address) = prompt::edit(
                    mtm,
                    &tr!(
                        "Link {address}",
                        address = grind_sheet::a1::format(None, at)
                    ),
                    tr!(
                        "A web or mail address, or #Sheet1.A1 for a cell. Leave it empty for plain text."
                    ),
                    tr!("Set"),
                    &verbs::link_at(&self.app, sheet, at).unwrap_or_default(),
                ) else {
                    return;
                };
                verbs::link_on(&self.app, sheet, at, &address).map(|_| ())
            }
            Command::FollowLink => {
                if !self.follow_link(selection.active) {
                    self.say(Some((tr!("No link in this cell"), None)));
                }
                return;
            }
            Command::DefineName => {
                let target = verbs::name_target(&self.sheet_name(), selection);
                let Some(name) = prompt::ask(
                    mtm,
                    tr!("Define Name"),
                    &tr!(
                        "A name for {target}, to use in formulas instead of its address.",
                        target = target
                    ),
                    tr!("Define"),
                    "",
                ) else {
                    return;
                };
                grind_sheet::a1::definition(&self.app, &target)
                    .and_then(|expression| self.app.set_name(&name, &expression))
            }
            Command::AddRule => {
                use grind_sheet::rule::{self, Look};
                let (start, end) = selection.rect();
                let range = rule::range_hint(start, end);
                let Some(condition) = prompt::ask(
                    mtm,
                    tr!("Add Conditional Format"),
                    &tr!(
                        "Draw {range} differently where this formula is true, written for its first cell.",
                        range = range
                    ),
                    tr!("Next"),
                    &rule::condition_hint(start),
                ) else {
                    return;
                };
                let looks: Vec<String> = Look::ALL
                    .iter()
                    .map(|look| look.label().to_owned())
                    .collect();
                let Some(look) = prompt::pick(
                    mtm,
                    tr!("Draw It With"),
                    tr!("Drawn over the cell's own formatting while the condition holds."),
                    tr!("Add"),
                    &looks,
                    0,
                )
                .and_then(|picked| Look::ALL.get(picked).copied()) else {
                    return;
                };
                if let Err(why) = rule::add_from_input(&self.app, sheet, &range, &condition, look) {
                    prompt::tell(mtm, tr!("That rule cannot be added."), &why);
                    return;
                }
                Ok(())
            }
            Command::RemoveRule => {
                let rules = self.app.rules(sheet).unwrap_or_default();
                if rules.is_empty() {
                    prompt::tell(
                        mtm,
                        tr!("This sheet has no conditional formats."),
                        tr!("Format ▸ Conditional Formatting ▸ Add Rule… makes one."),
                    );
                    return;
                }
                let (start, end) = selection.rect();
                let rows: Vec<String> = rules
                    .iter()
                    .enumerate()
                    .map(|(index, r)| {
                        format!(
                            "{}. {}",
                            index + 1,
                            grind_sheet::rule::summary(r).replace('\t', "  ")
                        )
                    })
                    .collect();
                let initial = rules
                    .iter()
                    .position(|r| r.touches(start, end))
                    .unwrap_or(0);
                let Some(picked) = prompt::pick(
                    mtm,
                    tr!("Remove Conditional Format"),
                    tr!("Rules are tried in this order; the first that holds at a cell is drawn."),
                    tr!("Remove"),
                    &rows,
                    initial,
                ) else {
                    return;
                };
                self.app.remove_rule(sheet, picked).map(|_| ())
            }
            Command::ExportCsv => {
                self.export_csv(mtm);
                return;
            }
            Command::ExportPdf => {
                return crate::paper::export(mtm, |properties| self.pdf(properties));
            }
            Command::Print => return crate::paper::print(mtm, |properties| self.pdf(properties)),
            Command::ImportCsv => {
                self.import_csv(mtm, false);
                return;
            }
            Command::ImportCsvWith => {
                self.import_csv(mtm, true);
                return;
            }
            Command::InsertChart(kind) => self.insert_chart(kind),
            Command::PreviewChart => {
                let (start, end) = selection.rect();
                let preview =
                    |kind| verbs::preview_insert_chart(&self.app, sheet, start, end, kind);
                let pictures = preview(None).and_then(|(guessed, _)| {
                    let pictures = grind_sheet::ChartKind::ALL
                        .into_iter()
                        .map(|kind| preview(Some(kind)).map(|(chart, data)| (kind, chart, data)))
                        .collect::<grind_sheet::Result<Vec<_>>>()?;
                    let shown = grind_sheet::ChartKind::ALL
                        .iter()
                        .position(|kind| *kind == guessed.kind)
                        .unwrap_or(0);
                    Ok((pictures, shown))
                });
                match pictures {
                    Ok((pictures, shown)) => {
                        match crate::chart_preview::choose(mtm, &pictures, shown) {
                            Some(kind) => self.insert_chart(Some(kind)),
                            None => Ok(()),
                        }
                    }
                    Err(error) => Err(error),
                }
            }
            Command::Evaluate => {
                let at = selection.active;
                let Some(typed) = prompt::ask(
                    mtm,
                    tr!("Evaluate"),
                    &tr!(
                        "A formula, worked out at {cell} without storing it.",
                        cell = grind_sheet::a1::format(None, at)
                    ),
                    tr!("Evaluate"),
                    "=",
                ) else {
                    return;
                };
                match verbs::evaluated(&self.app, sheet, at, &typed) {
                    Ok(value) => prompt::tell(mtm, &value, typed.trim()),
                    Err(why) => prompt::tell(mtm, tr!("That cannot be worked out."), &why),
                }
                return;
            }
            Command::DocumentLocale => {
                let now = self.app.locale().map_or_default(|locale| locale.tag());
                let Some(typed) = prompt::ask(
                    mtm,
                    tr!("Document Locale"),
                    tr!(
                        "How this document writes numbers and reads them typed: a tag such as \
                         en-US, de-DE or fr-FR, or nothing for this Mac's own."
                    ),
                    tr!("Set"),
                    &now,
                ) else {
                    return;
                };
                if let Ok(locale) = verbs::locale(&typed) {
                    self.app.set_locale(locale)
                } else {
                    prompt::tell(
                        mtm,
                        tr!("That is not a locale."),
                        tr!("A tag such as de-DE."),
                    );
                    return;
                }
            }
            Command::NormalizeLocale => self
                .app
                .normalize_locale(None, grind_sheet::RecalcMode::Document)
                // A change says itself on the banner, with Undo.
                .map(|done| {
                    if !done.changed {
                        let sentence = done.sentence(self.app.locale().as_ref());
                        prompt::tell(mtm, tr!("Normalize Number Locale"), &sentence);
                    }
                }),
            Command::TraceDependencies => {
                self.toggle_trace();
                return;
            }
            // On: asked what to search for, listed in the sidebar. On already: off.
            Command::Calculations => {
                if self.calculations.borrow().is_some() {
                    self.show_calculations(None);
                    return;
                }
                let Some(needle) = prompt::ask(
                    mtm,
                    tr!("Calculations"),
                    tr!(
                        "Every formula in the document, listed in the sidebar. Search for a \
                         function, an address or a piece of a formula — or leave it empty for \
                         all of them."
                    ),
                    tr!("Show"),
                    "",
                ) else {
                    return;
                };
                self.show_calculations(Some(needle.trim().to_owned()));
                return;
            }
            Command::CopyValue => {
                self.copy_value();
                return;
            }
            Command::CopyStyle => {
                let used = self.app.used_extent(sheet).unwrap_or((0, 0));
                let (start, end) = grind_sheet::nav::target(selection, used);
                self.style_source.set(Some((sheet, start, end)));
                return;
            }
            Command::PasteStyle => {
                let Some(source) = self.style_source.get() else {
                    prompt::tell(
                        mtm,
                        tr!("Nothing to paste"),
                        tr!("Copy Style first, from the cells whose look you want."),
                    );
                    return;
                };
                let used = self.app.used_extent(sheet).unwrap_or((0, 0));
                let (start, end) = grind_sheet::nav::target(selection, used);
                self.app
                    .clone_formatting_shown(source, (sheet, start, end))
                    .map(|_| ())
            }
            Command::FormulaToValue => {
                let used = self.app.used_extent(sheet).unwrap_or((0, 0));
                let (start, end) = grind_sheet::nav::target(selection, used);
                verbs::formulas_to_values(&self.app, sheet, start, end).map(|_| ())
            }
            Command::PasteSpecial(operation) => {
                self.paste_special(operation);
                return;
            }
            Command::CopyTotal => {
                self.copy_total();
                return;
            }
            Command::InsertTotal(total) => {
                let (start, end) = selection.rect();
                grind_sheet::inspect::insert_below(&self.app, sheet, start, end, total).map(|at| {
                    if let Some(at) = at {
                        self.select(grind_sheet::nav::Selection::at(at));
                    }
                })
            }
            Command::Sort(descending) => {
                grind_sheet::nav::sort(&self.app, sheet, selection, descending)
                    .map(|sorted| self.select(sorted))
            }
            Command::Filter => {
                if self.app.filter(sheet).ok().flatten().is_some() {
                    self.app.set_filter(sheet, None)
                } else {
                    let used = self.app.used_extent(sheet).unwrap_or((0, 0));
                    match filter::range(selection.rect(), used) {
                        Ok((start, end)) => self.app.set_filter(
                            sheet,
                            Some(grind_sheet::Filter::new(filter::NAME, start, end)),
                        ),
                        Err(why) => {
                            self.say(Some((why, None)));
                            return;
                        }
                    }
                }
            }
            _ => return,
        };
        match done {
            Ok(()) => self.say(None),
            Err(error) => self.say(Some((&error.to_string(), None))),
        }
    }

    /// Insert ▸ Chart: the table the selection is in, read the way `chart-add --from` reads one
    /// (`App::suggest_chart` — which way the series run, what names them, and what kind of chart
    /// the cells want), placed beside that table at the GNOME window's size, and brought into
    /// sight — as `kind` when one was chosen (Insert ▸ Bar/Line/Pie Chart, or the preview's
    /// control). One undo step; a chart's own menu changes it afterwards.
    fn insert_chart(&self, kind: Option<grind_sheet::ChartKind>) -> grind_sheet::Result<()> {
        let sheet = self.sheet.get();
        let (start, end) = self.selection.get().rect();
        verbs::insert_chart(&self.app, sheet, start, end, kind, |col, row| {
            let grid = self.grid.borrow();
            (
                grid.cols.offset_of(col) / PT_PER_MM,
                grid.rows.offset_of(row) / PT_PER_MM,
            )
        })?;
        let added = self
            .app
            .charts(sheet)
            .ok()
            .and_then(|charts| charts.last().and_then(chart::frame_of));
        if let (Some(frame), Some(view)) = (added, self.grid_view()) {
            view.scrollRectToVisible(crate::grid_view::ns_rect(frame.offset(HEADER_W, HEADER_H)));
        }
        Ok(())
    }

    /// File ▸ Import CSV…: a delimited file read into this sheet at the active cell, its
    /// delimiter sniffed and each field read as if typed (`csv::Import::sniffed`, the one answer
    /// every window gives), in one undo step. Not UTF-8 is refused with `csv::NOT_UTF8`'s words.
    fn import_csv(&self, mtm: MainThreadMarker, with_options: bool) {
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseDirectories(false);
        panel.setAllowsMultipleSelection(false);
        panel.setPrompt(Some(&NSString::from_str(tr!("Import"))));
        if panel.runModal() != NSModalResponseOK {
            return;
        }
        let Some(path) = panel.URL().and_then(|url| url.to_file_path()) else {
            return;
        };
        let text = std::fs::read(&path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| grind_sheet::csv::decode(bytes).map_err(str::to_owned));
        let text = match text {
            Ok(text) => text,
            Err(why) => {
                return prompt::tell(
                    mtm,
                    tr!("That file could not be imported."),
                    &format!("{}: {why}", path.display()),
                );
            }
        };
        // The options in words (`csv::Import::amended`), asked after the file so the panel that
        // chose it is not left open under a question.
        let words = if with_options {
            let Some(words) = prompt::ask(
                mtm,
                tr!("Import Options"),
                tr!(
                    "delimiter=semicolon locale=de-DE text formulas trim no-dates — or leave it empty to let the file decide."
                ),
                tr!("Import"),
                "",
            ) else {
                return;
            };
            words
        } else {
            String::new()
        };
        let at = self.selection.get().active;
        let options = match grind_sheet::csv::Import::sniffed(&text).amended(&words) {
            Ok(options) => options,
            Err(why) => return prompt::tell(mtm, tr!("Those options cannot be used."), &why),
        };
        match self
            .app
            .import_csv(self.sheet.get(), at, &text, &options, RecalcMode::Document)
        {
            Ok(outcome) => self.say(Some((&notice::imported(outcome.cells, at), None))),
            Err(error) => prompt::tell(
                mtm,
                tr!("That file could not be imported."),
                &error.to_string(),
            ),
        }
    }

    /// File ▸ Export as CSV…: the sheet showing, everything it uses, as comma-separated values
    /// in a file the save panel names — the cells' shown values, as `grind sheet export-csv`
    /// writes them by default.
    fn export_csv(&self, mtm: MainThreadMarker) {
        let sheet = self.sheet.get();
        let panel = NSSavePanel::savePanel(mtm);
        panel.setNameFieldStringValue(&NSString::from_str(&format!("{}.csv", self.sheet_name())));
        if panel.runModal() != NSModalResponseOK {
            return;
        }
        let Some(path) = panel.URL().and_then(|url| url.to_file_path()) else {
            return;
        };
        // One past the last used row and column — and an empty sheet is an empty file, as the
        // CLI writes one, rather than one blank field.
        let (rows, cols) = self.app.used_extent(sheet).unwrap_or((0, 0));
        let text = if rows == 0 || cols == 0 {
            Ok(String::new())
        } else {
            self.app.export_csv(
                sheet,
                Pos::new(0, 0),
                Pos::new(rows - 1, cols - 1),
                &grind_sheet::csv::Export {
                    dialect: grind_sheet::csv::Dialect::for_name(&path.display().to_string()),
                    ..Default::default()
                },
            )
        };
        let written = text.map_err(|error| error.to_string()).and_then(|text| {
            grind_core::atomic::write(&path, text)
                .map_err(|error| format!("{}: {error}", path.display()))
        });
        if let Err(message) = written {
            self.say(Some((&message, None)));
        }
    }
}

impl TextPane {
    /// An edit of the table at the caret, or why it was refused.
    fn table(
        &self,
        mtm: MainThreadMarker,
        edit: impl FnOnce(&mut Editor, &App) -> Result<(), String>,
    ) {
        let mut why = None;
        self.act_on(|page, app, _| {
            why = edit(page, app).err();
            Ok(())
        });
        if let Some(why) = why {
            prompt::tell(mtm, tr!("That could not be done."), &why);
        }
    }

    /// The selection, or the caret twice.
    fn span(&self) -> (Caret, Caret) {
        let state = self.state.borrow();
        state.selection().unwrap_or((state.caret, state.caret))
    }

    /// Insert ▸ Link… — the address already there offered, then `App::link_here`. Remove Link
    /// unlinks: an alert's empty answer is a cancel.
    fn link(&self, mtm: MainThreadMarker) {
        let (from, to) = self.span();
        let href = self
            .app
            .link_span(from, to)
            .ok()
            .flatten()
            .and_then(|(from, to)| self.app.link(from, to).ok().flatten());
        let Some(answer) = prompt::ask(
            mtm,
            tr!("Link"),
            tr!("A web address, or #name for a bookmark in this document."),
            tr!("Link"),
            href.as_deref().unwrap_or(""),
        ) else {
            return;
        };
        match self.app.link_here(from, to, &answer) {
            Ok(end) => self.go_to(end),
            Err(error) => prompt::tell(mtm, tr!("That could not be done."), &error.to_string()),
        }
    }

    /// Insert ▸ Edit Note… — the text of the note cited at the caret or just before it. The
    /// field holds one line, so a note of several paragraphs is left to the CLI.
    fn edit_note(&self, mtm: MainThreadMarker) {
        let caret = self.state.borrow().caret;
        let Some((mark, text)) = self.app.note_near(caret) else {
            prompt::tell(
                mtm,
                tr!("There is no note here."),
                tr!("Put the insertion point just after a footnote's or endnote's number."),
            );
            return;
        };
        if text.contains('\n') {
            prompt::tell(
                mtm,
                tr!("This note has several paragraphs."),
                tr!("Change it with grind text set."),
            );
            return;
        }
        let Some(answer) = prompt::ask(
            mtm,
            tr!("Edit Note"),
            tr!("The note's text."),
            tr!("Change"),
            &text,
        ) else {
            return;
        };
        if let Err(error) = self.app.set_note_text(mark, &answer) {
            prompt::tell(mtm, tr!("That could not be done."), &error.to_string());
        }
    }

    /// One of the page's structural verbs: a table after the caret's block, a bookmark on it, or
    /// a picture.
    pub fn structure(&self, command: Command, mtm: MainThreadMarker) {
        let block = self.state.borrow().caret.block;
        let done = match command {
            Command::InsertTable => {
                let Some(answer) = prompt::ask(
                    mtm,
                    tr!("Insert Table"),
                    tr!("Columns by rows, such as 3x2."),
                    tr!("Insert"),
                    "3x2",
                ) else {
                    return;
                };
                let Some((columns, rows)) = table_size(&answer) else {
                    prompt::tell(
                        mtm,
                        tr!("That is not a table's size."),
                        tr!("Columns by rows, such as 3x2."),
                    );
                    return;
                };
                self.app.insert_table(block + 1, rows, columns, None)
            }
            Command::RepeatHeaderRow => {
                grind_text::table::toggle_header_row(&self.app, block).map(|_| ())
            }
            Command::EqualColumns => self.app.equal_columns(block),
            Command::InsertBookmark => {
                let Some(name) = prompt::ask(
                    mtm,
                    tr!("Insert Bookmark"),
                    tr!("A name for this paragraph, so #name reaches it from anywhere."),
                    tr!("Insert"),
                    "",
                ) else {
                    return;
                };
                self.app.set_bookmark(&name, Some(block)).map(|_| ())
            }
            Command::InsertNote(endnote) => {
                let Some(text) = prompt::ask(
                    mtm,
                    if endnote {
                        tr!("Insert Endnote")
                    } else {
                        tr!("Insert Footnote")
                    },
                    tr!("The note's text, cited at the insertion point."),
                    tr!("Insert"),
                    "",
                ) else {
                    return;
                };
                let caret = self.state.borrow().caret;
                self.app.insert_note(caret, endnote, &text)
            }
            Command::EditNote => return self.edit_note(mtm),
            Command::Link => return self.link(mtm),
            Command::RemoveLink => {
                let (from, to) = self.span();
                match self.app.link_span(from, to) {
                    Ok(Some((from, to))) => self.app.set_link(from, to, None).map(|_| ()),
                    Ok(None) => return,
                    Err(error) => Err(error),
                }
            }
            Command::InsertPicture => return self.insert_picture(mtm),
            Command::ImageDescription => return self.describe_picture(mtm),
            Command::ReplaceImage => return self.replace_picture(mtm),
            Command::ImportMarkdown => return self.import_markdown(mtm),
            Command::ExportMarkdown => return self.export_markdown(mtm),
            Command::ExportPdf => {
                return crate::paper::export(mtm, |properties| self.pdf(properties));
            }
            Command::Print => return crate::paper::print(mtm, |properties| self.pdf(properties)),
            Command::PageSetup => {
                let page = self.app.page().unwrap_or_default();
                let offered = format!(
                    "{} {} {}mm",
                    page.iso_name().unwrap_or_default().to_lowercase(),
                    if page.width > page.height {
                        "landscape"
                    } else {
                        "portrait"
                    },
                    page.top
                );
                let Some(words) = prompt::ask(
                    mtm,
                    tr!("Page Setup"),
                    tr!("The paper, how it lies and the margins — a5 landscape 15mm, say."),
                    tr!("Set"),
                    offered.trim(),
                ) else {
                    return;
                };
                match page.set_up(&words) {
                    Ok(page) => self.app.set_page(page),
                    Err(why) => {
                        prompt::tell(mtm, tr!("That is not a page."), &why);
                        return;
                    }
                }
            }
            Command::MoveParagraph(up) => {
                return self.act_on(|page, app, _| page.move_paragraphs(app, up));
            }
            Command::Merge(true) => return self.table(mtm, Editor::merge_cells),
            Command::Merge(false) => return self.table(mtm, Editor::unmerge_cells),
            Command::InsertRows => {
                return self.table(mtm, |e, app| e.insert_table_lines(app, Axis::Rows, false));
            }
            Command::InsertRowsBelow => {
                return self.table(mtm, |e, app| e.insert_table_lines(app, Axis::Rows, true));
            }
            Command::InsertCols => {
                return self.table(mtm, |e, app| {
                    e.insert_table_lines(app, Axis::Columns, false)
                });
            }
            Command::InsertColsRight => {
                return self.table(mtm, |e, app| e.insert_table_lines(app, Axis::Columns, true));
            }
            Command::DeleteRows => {
                return self.table(mtm, |e, app| e.delete_table_lines(app, Axis::Rows));
            }
            Command::DeleteCols => {
                return self.table(mtm, |e, app| e.delete_table_lines(app, Axis::Columns));
            }
            Command::DeleteParagraph => {
                return self.act_on(|page, app, _| page.delete_paragraphs(app));
            }
            // A name kept and not interpreted, unless it is Title or Subtitle
            // (`doc/text-core.md`'s Styles section) — `grind text style`'s verb.
            Command::ParagraphStyle => {
                let blocks = self.state.borrow().blocks();
                let now = self
                    .app
                    .get_viewport(*blocks.start()..*blocks.start() + 1)
                    .get(*blocks.start())
                    .and_then(|view| view.style.clone())
                    .unwrap_or_default();
                let Some(name) = prompt::ask(
                    mtm,
                    tr!("Paragraph Style"),
                    tr!(
                        "A named style for the selected paragraphs, as LibreOffice names them — \
                     Quotations, Text Body — or nothing to take it off."
                    ),
                    tr!("Set"),
                    &now,
                ) else {
                    return;
                };
                let name = Some(name.trim().to_owned()).filter(|name| !name.is_empty());
                self.app
                    .set_style(*blocks.start()..*blocks.end() + 1, name)
                    .map(|_| ())
            }
            _ => return,
        };
        if let Err(error) = done {
            prompt::tell(mtm, tr!("That could not be done."), &error.to_string());
        }
    }
}

impl TextPane {
    /// File ▸ Import Markdown…: a markdown file read in before the caret's block, one undo step
    /// (`App::import_markdown`) — where Open would make it a document of its own.
    fn import_markdown(&self, mtm: MainThreadMarker) {
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseDirectories(false);
        panel.setAllowsMultipleSelection(false);
        panel.setPrompt(Some(&NSString::from_str(tr!("Import"))));
        if panel.runModal() != NSModalResponseOK {
            return;
        }
        let Some(path) = panel.URL().and_then(|url| url.to_file_path()) else {
            return;
        };
        let text = std::fs::read(&path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| String::from_utf8(bytes).map_err(|_| tr!("not UTF-8").to_owned()));
        let block = self.state.borrow().caret.block;
        let resolve = grind_text::commonmark::beside(&path);
        let done = text
            .and_then(|text| {
                self.app
                    .import_markdown(block, &text, &resolve)
                    .map_err(|error| error.to_string())
            })
            .map_err(|why| format!("{}: {why}", path.display()));
        match done {
            Ok(_) => self.go_to(grind_text::Caret { block, offset: 0 }),
            Err(why) => prompt::tell(mtm, tr!("That file could not be imported."), &why),
        }
    }

    /// File ▸ Export as Markdown…: the selected paragraphs, or the whole page with no selection,
    /// as CommonMark in a file the save panel names. Writes a file and changes nothing.
    fn export_markdown(&self, mtm: MainThreadMarker) {
        let panel = NSSavePanel::savePanel(mtm);
        panel.setNameFieldStringValue(&NSString::from_str(&format!("{}.md", tr!("Untitled"))));
        if panel.runModal() != NSModalResponseOK {
            return;
        }
        let Some(path) = panel.URL().and_then(|url| url.to_file_path()) else {
            return;
        };
        let blocks = {
            let state = self.state.borrow();
            if state.selection().is_some() {
                let blocks = state.blocks();
                *blocks.start()..*blocks.end() + 1
            } else {
                0..self.app.block_count()
            }
        };
        // The pictures go in a directory beside it (`notes.images/`), named for their bytes.
        let pictures = grind_text::commonmark::Pictures::beside(&path.display().to_string());
        let done = self
            .app
            .export_markdown(blocks, &pictures)
            .map_err(|error| error.to_string())
            .and_then(|exported| exported.save(&path));
        if let Err(why) = done {
            prompt::tell(mtm, tr!("That could not be exported."), &why);
        }
    }

    /// The page typeset as a PDF, in the bundled faces and the Mac's own (`doc/pdf-export.md`).
    fn pdf(&self, properties: grind_print::Properties) -> crate::paper::Made {
        let options = grind_print::Options {
            properties,
            ..grind_print::Options::default()
        };
        grind_print::export(&self.app, grind_print::fonts_for(&self.app), &options)
    }

    /// Insert ▸ Picture…: a file the open panel names, embedded — a picture is its bytes, never a
    /// link — in a paragraph of its own: the caret's when empty, otherwise a new one after it. The
    /// caret lands just past the picture, so what is typed next is its caption.
    fn insert_picture(&self, mtm: MainThreadMarker) {
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseDirectories(false);
        panel.setAllowsMultipleSelection(false);
        panel.setPrompt(Some(&NSString::from_str(tr!("Insert"))));
        if panel.runModal() != NSModalResponseOK {
            return;
        }
        let Some(path) = panel.URL().and_then(|url| url.to_file_path()) else {
            return;
        };
        self.insert_picture_from(&path, mtm);
    }

    /// The picture at `path` put in as Insert ▸ Picture… puts one — also a picture dropped on the
    /// page.
    pub fn insert_picture_from(&self, path: &Path, mtm: MainThreadMarker) {
        let data = match std::fs::read(path) {
            Ok(data) => data,
            Err(error) => {
                return prompt::tell(
                    mtm,
                    tr!("That file could not be read."),
                    &format!("{}: {error}", path.display()),
                );
            }
        };
        let Some(mime) = picture::mime(&data) else {
            return prompt::tell(
                mtm,
                tr!("That file is not a picture."),
                tr!("A PNG, JPEG, GIF, TIFF, WebP, HEIC, BMP or SVG file can be inserted."),
            );
        };
        let block = self.state.borrow().caret.block;
        let done = grind_text::picture::insert_below(&self.app, block, mime, data);
        match done {
            Ok(at) => self.go_to(grind_text::Caret {
                block: at,
                offset: 1,
            }),
            Err(error) => prompt::tell(mtm, tr!("That could not be done."), &error.to_string()),
        }
    }
}

impl TextPane {
    /// Format ▸ Replace Image…: a file picked for the picture beside the caret, which keeps its
    /// width and description (`App::replace_image`) — one undo step.
    fn replace_picture(&self, mtm: MainThreadMarker) {
        let caret = self.state.borrow().caret;
        let viewport = self.app.get_viewport(caret.block..caret.block + 1);
        let Some((offset, _)) = viewport
            .get(caret.block)
            .and_then(|block| grind_text::picture::at(block, caret.offset))
        else {
            return prompt::tell(
                mtm,
                tr!("There is no picture here."),
                tr!("Put the insertion point beside a picture, or Control-click one."),
            );
        };
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseDirectories(false);
        panel.setAllowsMultipleSelection(false);
        panel.setPrompt(Some(&NSString::from_str(tr!("Replace"))));
        if panel.runModal() != NSModalResponseOK {
            return;
        }
        let Some(path) = panel.URL().and_then(|url| url.to_file_path()) else {
            return;
        };
        let data = match std::fs::read(&path) {
            Ok(data) => data,
            Err(error) => {
                return prompt::tell(
                    mtm,
                    tr!("That file could not be read."),
                    &format!("{}: {error}", path.display()),
                );
            }
        };
        let Some(mime) = picture::mime(&data) else {
            return prompt::tell(
                mtm,
                tr!("That file is not a picture."),
                tr!("A PNG, JPEG, GIF, TIFF, WebP, HEIC, BMP or SVG file can take its place."),
            );
        };
        let at = grind_text::Caret {
            block: caret.block,
            offset,
        };
        if let Err(error) = self.app.replace_image(at, mime.to_owned(), data) {
            prompt::tell(mtm, tr!("That could not be done."), &error.to_string());
        }
    }

    /// Format ▸ Image Description…: the picture beside the caret (`grind_text::picture::at`),
    /// asked about in `describe.rs`, written by `picture::set_alt` — one undo step.
    fn describe_picture(&self, mtm: MainThreadMarker) {
        let caret = self.state.borrow().caret;
        let viewport = self.app.get_viewport(caret.block..caret.block + 1);
        let Some((offset, image)) = viewport
            .get(caret.block)
            .and_then(|block| grind_text::picture::at(block, caret.offset))
        else {
            return prompt::tell(
                mtm,
                tr!("There is no picture here."),
                tr!("Put the insertion point beside a picture, or Control-click one."),
            );
        };
        let Some((title, description)) = crate::describe::ask(
            mtm,
            &image.data,
            image.title.as_deref().unwrap_or(""),
            image.description.as_deref().unwrap_or(""),
        ) else {
            return;
        };
        let at = grind_text::Caret {
            block: caret.block,
            offset,
        };
        if let Err(error) = grind_text::picture::set_alt(&self.app, at, &title, &description) {
            prompt::tell(mtm, tr!("That could not be done."), &error.to_string());
        }
    }
}

impl Pane {
    /// A defined name's context menu in the sidebar: rename it with every use following, point it
    /// elsewhere, write it out into every formula using it, or delete it — each one core call and
    /// one undo step.
    pub fn act_on_name(&self, verb: NameVerb, name: &str, mtm: MainThreadMarker) {
        let said = match verb {
            NameVerb::Rename => {
                let Some(to) = prompt::ask(
                    mtm,
                    tr!("Rename Name"),
                    &tr!(
                        "A new name for {name}. Every formula using it follows.",
                        name = name
                    ),
                    tr!("Rename"),
                    name,
                ) else {
                    return;
                };
                self.app
                    .rename_name(name, to.trim())
                    .map(|count| Some(notice::name_renamed(count)))
                    .map_err(|error| error.to_string())
            }
            NameVerb::Redefine => {
                let now = self
                    .app
                    .names()
                    .into_iter()
                    .find(|(defined, _)| defined.eq_ignore_ascii_case(name))
                    .map_or_default(|(_, expression)| verbs::shown_definition(&expression));
                let Some(typed) = prompt::ask(
                    mtm,
                    tr!("Redefine Name"),
                    &tr!(
                        "What {name} stands for: a range such as Sheet1.A1:B9, or a formula.",
                        name = name
                    ),
                    tr!("Redefine"),
                    &now,
                ) else {
                    return;
                };
                verbs::definition(&self.app, &typed)
                    .and_then(|expression| {
                        self.app
                            .set_name(name, &expression)
                            .map_err(|error| error.to_string())
                    })
                    .map(|()| None)
            }
            NameVerb::Inline => self
                .app
                .inline_name(name)
                .map(|count| Some(notice::name_inlined(name, count)))
                .map_err(|error| error.to_string()),
            NameVerb::Delete => {
                self.app.clear_name(name);
                Ok(None)
            }
        };
        match said {
            Ok(sentence) => self.say(sentence.as_deref().map(|sentence| (sentence, None))),
            Err(why) => prompt::tell(mtm, tr!("That could not be done."), &why),
        }
    }
}
