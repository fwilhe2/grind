module static;

/// `fo:text-align` — `left`, `center`, `right` or `justify`.
fn align(style: Style, align: string) -> Style;

/// Fail this test unless `condition` is true.
fn assert(condition: bool) -> ();

/// Fail this test with `message` unless `condition` is true.
fn assert(condition: bool, message: string) -> ();

/// Fail this test unless the two values are equal. A number compares as a number, so
/// `assert_eq(d.cell("B6").value, 15400)` holds for the float the cell holds.
fn assert_eq(actual: ?, expected: ?) -> ();

/// Fail this test if the two values are equal.
fn assert_ne(actual: ?, unexpected: ?) -> ();

/// Fail this test unless `actual` is within `tolerance` of `expected` — for a total of
/// fractions, where `0.1 + 0.2` is not `0.3` to the last bit.
fn assert_near(actual: float, expected: float, tolerance: float) -> ();

/// The address of a cell, from indices counted from 0 — `s.at(0, 1)` is `"B1"`.
///
/// The one place a script converts between an index and an address; the `+ 1` a
/// spreadsheet's rows carry is the core's, not the script's.
fn at(sheet: Sheet, row: int, column: int) -> string;

/// `fo:background-color`, in the same colours `color` takes.
fn background(style: Style, color: string) -> Style;

/// One block's text in the built text document, by address — `"p3"`, `"#intro"`,
/// `"§2.1"`.
fn block(document: Built, address: string) -> string;

/// How many blocks have been said.
fn blocks(document: Text) -> int;

/// The whole row bold.
fn bold(row: Row) -> Row;

/// `fo:font-weight` — bold.
fn bold(style: Style) -> Style;

/// Anchor a bookmark at the start of the block last said.
///
/// `#name` then addresses it — an address that survives editing above it, which
/// `p12` does not.
fn bookmark(document: Text, name: string) -> Text;

/// All four edges — a width, a line and a colour: `"0.5pt solid navy"`.
fn border(style: Style, border: string) -> Style;

/// The labels along the category axis, or a pie's slice names — `"A2:A9"`.
fn categories(chart: Chart, range: string) -> Chart;

/// One cell of the built spreadsheet, by address — `"B6"` on the first sheet, or
/// `"Summary.B6"`. Read after the document was recalculated.
fn cell(document: Built, address: string) -> Cell;

/// A chart — `"bar"`, `"line"` or `"pie"` — not yet on any sheet.
///
/// Give it `.series(…)` and put it on a sheet with `s.chart(…)`. Ranges are
/// addresses, `"B2:B9"` on the sheet it is put on or `"Data.B2:B9"` on another.
fn chart(kind: string) -> Chart;

/// Put a chart on this sheet.
///
/// Placed after every sheet of the document has been filled, so it may chart
/// cells on any of them.
fn chart(sheet: Sheet, chart: Chart) -> Sheet;

/// `fo:color` — a palette name (`navy`, `red`, `silver`, …), `#rrggbb`, or
/// `transparent`.
fn color(style: Style, color: string) -> Style;

/// Colours in the order of the series — or of the slices, for a pie. Palette names
/// (`navy`, `teal`, …) or `#rrggbb`. Fewer than there are series is fine: the rest
/// take the default cycle.
fn colors(chart: Chart, colors: array) -> Chart;

/// Fraction digits, 0 to 255. Exactly this many, never "up to".
fn decimals(format: Format, decimals: int) -> Format;

/// One document of a series, by the name the script gave it — a script that ended
/// with a map of names to documents. `d.doc("w1").block("#w1")`.
fn doc(document: Built, name: string) -> Built;

/// The names of a series' documents, in order; none for a single document.
fn docs(document: Built) -> array;

/// A number format by name: `general`, `number`, `percent`, `currency`, `date`,
/// `datetime`, `time`, `duration`, `fraction`, `boolean` or `text`.
///
/// Refine it with `.decimals(2)`, `.grouping()`, `.symbol("€")`, `.locale("de-DE")`.
fn format(kind: string) -> Format;

/// A number format over the row's own cells.
fn format(row: Row, format: Format) -> Row;

/// A number format by name over the row's own cells — `.format("percent")`.
fn format(row: Row, kind: string) -> Row;

/// A number format over a range — `s.format("B2:B8", format("currency"))`.
fn format(sheet: Sheet, range: string, format: Format) -> Sheet;

/// A number format by name over a range — `s.format("B17", "date")`.
fn format(sheet: Sheet, range: string, kind: string) -> Sheet;

/// An amount of money with two decimals: after the number with a space where the
/// locale writes a decimal comma (`1.234,50 €`), before it elsewhere (`$1,234.50`).
/// A plain space; a script that wants a no-break one says so.
fn format_money(x: ?, symbol: string, locale: string) -> string;

/// A number as text with exactly `decimals` fraction digits and the locale's own
/// separators — `format_number(1234.5, 2, "de-DE")` is `1.234,50`. A negative gets a
/// real minus sign (U+2212). The locale is an argument and never the machine's, so the
/// same script writes the same text anywhere.
fn format_number(x: ?, decimals: int, locale: string) -> string;

/// A fraction as a percentage — `format_percent(0.1648, 2, "de-DE")` is `16,48 %`,
/// and `16.48%` in English, where the sign is not set apart.
fn format_percent(fraction: ?, decimals: int, locale: string) -> string;

/// A formula written the way a formula bar shows one — `formula("SUM(B2:B7)")`.
///
/// Converted to ODF syntax by the core's own converter, so a formula that does not
/// parse is an error here. The other spelling is a plain string starting with `=`,
/// in ODF syntax, stored as written once it is checked the way `grind sheet set`
/// checks one.
fn formula(source: string) -> Cell;

/// How many blocks have been said.
fn get blocks(_: Text) -> int;

/// What the cell shows — its value through its number format.
fn get display(_: Cell) -> string;

/// The cell's formula in OpenFormula's syntax, `=SUM([.B2:.B5])`, or `()` if it has none.
fn get formula(_: Cell) -> ?;

/// How many rows have been written — where the next `push` will land.
fn get rows(_: Sheet) -> int;

/// What the cell holds: a number, a string, a bool, or `()` when it is empty.
fn get value(_: Cell) -> ?;

/// Rule gridlines across the plot from the value axis.
fn gridlines(chart: Chart) -> Chart;

/// Thousands separators.
fn grouping(format: Format) -> Format;

/// A heading, level 1 to 6.
///
/// The outline is implied by the levels and by nothing else — a heading does not
/// contain what follows it.
fn heading(document: Text, level: int, text: string) -> Text;

/// Row heights — `s.height("1:1", "8mm")`. The twin of `width`.
fn height(sheet: Sheet, rows: string, length: string) -> Sheet;

/// The whole row italic.
fn italic(row: Row) -> Row;

/// `fo:font-style` — italic.
fn italic(style: Style) -> Style;

/// A list item at depth 1.
fn item(document: Text, text: string) -> Text;

/// A list item, nested 1 to 9 deep.
fn item(document: Text, depth: int, text: string) -> Text;

/// The data in one JSON file, as values a script can use.
///
/// An object is a map, an array is an array, `null` is `()`, and object keys come
/// back sorted. The file is read from the data directory — the script's own, or
/// the one `--data` names — and `..`, an absolute path and a symlink pointing out
/// are all refused. Reading the same file twice is free.
fn json(name: string) -> ?;

/// Where the legend goes: `end`, `bottom`, `top`, `start`, or `none`.
///
/// Left unsaid, a chart with more than one thing to tell apart gets one at the end.
fn legend(chart: Chart, where: string) -> Chart;

/// Every error and warning `grind lint` would report, one string each —
/// `assert(d.lint().is_empty())` is a document that contradicts itself nowhere.
fn lint(document: Built) -> array;

/// The locale whose separators the format uses — `"de-DE"`.
fn locale(format: Format, tag: string) -> Format;

/// Count the value axis in powers of ten.
fn logarithmic(chart: Chart) -> Chart;

/// A named range (`"B2:B7"`) or a named expression (`"=MAX(budgeted)"`).
///
/// Written out qualified with this sheet, so the name means the same range read
/// from anywhere in the document.
fn name(sheet: Sheet, name: string, target: string) -> Sheet;

/// A numbered list item at depth 1.
fn numbered(document: Text, text: string) -> Text;

/// A numbered list item, nested 1 to 9 deep. Its number is where it stands.
fn numbered(document: Text, depth: int, text: string) -> Text;

/// The next paragraph, heading or item starts a new page.
///
/// Said as a paragraph style the document declares for it — `fo:break-before` —
/// so it works whatever template the document starts from, and none.
fn page_break(document: Text) -> Text;

/// A paragraph.
///
/// The text is read in the notation the whole suite types in: `**bold**`,
/// `_italic_`, `` `code` ``.
fn para(document: Text, text: string) -> Text;

/// A paragraph in a named paragraph style the template declares.
///
/// Without a template (`text_from`) no style is declared, and `grind lint` reports
/// the name as undeclared.
fn para(document: Text, style: string, text: string) -> Text;

/// Where the chart's top-left corner sits on the sheet, as two ODF lengths from
/// the sheet's own corner — `.position("0cm", "6cm")`.
fn position(chart: Chart, x: string, y: string) -> Chart;

/// Append a sheet. Sheets appear in the document in the order pushed.
fn push(document: Spreadsheet, sheet: Sheet) -> Spreadsheet;

/// Append a row from a bare array — `s.push(["Housing", 1800])`.
fn push(sheet: Sheet, cells: array) -> int;

/// Append a row, and answer the index of the row it landed on (counted from 0).
///
/// `s.at(s.push(…), 2)` is an address in the row just written.
fn push(sheet: Sheet, row: Row) -> int;

/// A row of cells, ready to push.
///
/// A number is a number, a string is text, a string starting with `=` is a formula
/// in ODF syntax, `()` leaves the cell empty. `.bold()`, `.italic()`, `.style(…)`
/// and `.format(…)` cover the whole row.
fn row(cells: array) -> Row;

/// How many rows have been written — where the next `push` will land.
fn rows(sheet: Sheet) -> int;

/// One series of numbers to draw — `"B2:B9"`. Say it again for another.
fn series(chart: Chart, values: string) -> Chart;

/// One series, with the cell that names it — `.series("B2:B9", "B1")`.
///
/// The name is an *address*, as in a spreadsheet, so the legend follows the cell.
fn series(chart: Chart, values: string, name: string) -> Chart;

/// One cell at one address — `s.set("B7", 1800)`. A range is an error.
///
/// A `set` below the rows pushed so far moves the next `push` under it, so mixing
/// the two cannot silently overwrite.
fn set(sheet: Sheet, at: string, value: ?) -> Sheet;

/// A sheet, not yet in any document.
///
/// Returning one *is* a one-sheet spreadsheet, so a script that builds one sheet
/// may end with it rather than with a `spreadsheet()` around it.
fn sheet(name: string) -> Sheet;

/// `fo:font-size` — an ODF length, `"9pt"`.
fn size(style: Style, size: string) -> Style;

/// How big the chart is, as two ODF lengths — `.size("16cm", "9cm")`.
fn size(chart: Chart, width: string, height: string) -> Chart;

/// An empty document. Push a sheet into it, and return it at the end of the script.
fn spreadsheet() -> Spreadsheet;

/// Styling, with nothing set yet: `style().bold().background("silver")`.
///
/// In a script styles *layer* — a later one adds to what is underneath.
fn style() -> Style;

/// Set the named paragraph style of the block last said, which the template
/// declares. `para(style, text)` is the same thing for a paragraph, in one call.
fn style(document: Text, style: string) -> Text;

/// Styling over the row's own cells — as many as the row holds, and no more.
fn style(row: Row, style: Style) -> Row;

/// Styling over a range, laid over whatever is already there.
///
/// A whole column (`"A:A"`) means the column the script actually filled.
fn style(sheet: Sheet, range: string, style: Style) -> Sheet;

/// The sum of the cells directly above this one.
///
/// Resolved where the cell lands, over the contiguous run of numbers or formulas
/// above it — an AutoSum's rule, so a header of text is not part of it.
fn sum_above() -> Cell;

/// The currency symbol — `"€"` (the default), `"$"`, `"£"`, `"CHF"`.
fn symbol(format: Format, symbol: string) -> Format;

/// A table: an array of rows, each an array of cell texts. Every row needs the
/// same number of cells. A cell's text is read in the suite's notation, so
/// `**bold**` makes a heading row.
fn table(document: Text, rows: array) -> Text;

/// A table whose columns are set in the paragraph styles the template declares —
/// `["Name", "Amount"]`, with `""` for a column with none. An amount's column is
/// where a right-aligned style goes.
fn table(document: Text, rows: array, styles: array) -> Text;

/// An empty text document. Say headings, paragraphs and list items into it, and
/// return it at the end of the script.
fn text() -> Text;

/// An empty text document that starts from a template: a flat ODF text document
/// (`.fodt`) in the data directory, whose page, master pages — letterhead,
/// footer — and named paragraph styles the document keeps. Its own body is
/// dropped; say new blocks into it, naming a style with `para(style, text)`.
///
/// The template is read through the same walls as `json`.
fn text_from(template: string) -> Text;

/// The chart's own title, drawn above it.
fn title(chart: Chart, text: string) -> Chart;

/// `style:vertical-align` — `top`, `middle` or `bottom`.
fn valign(style: Style, align: string) -> Style;

/// Column widths — `s.width("A:A", "4cm")`. An ODF length: cm, mm, pt, in.
///
/// `"A"` and `"A:A"` mean the same run of one.
fn width(sheet: Sheet, columns: string, length: string) -> Sheet;

/// `fo:wrap-option` — wrap the text inside the cell.
fn wrap(style: Style) -> Style;

/// A title for the category axis.
fn x_label(chart: Chart, text: string) -> Chart;

/// A title for the value axis.
fn y_label(chart: Chart, text: string) -> Chart;

/// End the value axis here rather than where the data puts it.
fn y_max(chart: Chart, value: ?) -> Chart;

/// Start the value axis here rather than where the data puts it.
fn y_min(chart: Chart, value: ?) -> Chart;


