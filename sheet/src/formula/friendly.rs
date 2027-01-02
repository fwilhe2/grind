// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A read-only, IDE-flavoured rendering of a formula: full names instead of abbreviations, one
//! argument per line once a call stops fitting, and each argument labelled with its parameter —
//! `Present Value(Rate: 0.05, …)` rather than `PV(0.05; …)`.
//!
//! Presentation only: nothing here parses back, and the stored formula stays ODF's (R1). An
//! editable version would need a label syntax that cannot be confused with `=` as a comparison
//! inside an argument.
//!
//! Parameter names come from the catalog's `Syntax:` line, where each declaration is separated by
//! exactly one `;`. Only a call that is the whole expression or a bare argument of another call
//! unfolds; one inside an operator (`1+PV(…)`) prints inline. ponytail: unfolding those needs
//! `serialize`'s private precedence bracketing exposed.

use super::funcs;
use super::lex::SyntaxError;
use super::parse::{Expr, parse};
use super::serialize::Bare;

/// How wide a call is allowed to stay on one line before it unfolds.
const WIDTH: usize = 60;

/// The friendly name for an abbreviated function name, e.g. `PV` → `Present Value`. Ours, not the
/// spec's.
#[must_use]
pub fn alias(name: &str) -> Option<&'static str> {
    ALIASES
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, a)| *a)
}

/// Render a formula (canonical `of:=…` form, or anything [`parse`] accepts) as multi-line,
/// aliased, parameter-labelled text.
pub fn explain(formula: &str) -> Result<String, SyntaxError> {
    Ok(render(&parse(formula)?, 0, WIDTH))
}

/// The same rendering, never unfolded, for one line such as a formula bar.
pub fn explain_inline(formula: &str) -> Result<String, SyntaxError> {
    Ok(render(&parse(formula)?, 0, usize::MAX))
}

/// The friendly spelling of a function's signature: its aliased name and one label per parameter,
/// `…` on the last when it repeats — the names [`explain`] uses, so a hint and an explanation
/// agree.
#[must_use]
pub fn signature(name: &str) -> Option<(String, Vec<String>)> {
    let info = funcs::catalog()
        .iter()
        .find(|info| info.name.eq_ignore_ascii_case(name))?;
    let (raw, repeating) = signature_params(info.signature);
    let mut labels: Vec<String> = raw.iter().map(|raw| param_alias(info.name, raw)).collect();
    if repeating > 0
        && let Some(last) = labels.last_mut()
    {
        last.push('…');
    }
    Some((alias(info.name).unwrap_or(info.name).to_owned(), labels))
}

fn render(e: &Expr, indent: usize, width: usize) -> String {
    match e {
        Expr::Call { name, args } => render_call(name, args, indent, width),
        _ => Bare(e).to_string(),
    }
}

fn render_call(name: &str, args: &[Expr], indent: usize, width: usize) -> String {
    let head = alias(name).unwrap_or(name);
    let labels = param_labels(name, args.len());
    let items: Vec<String> = args
        .iter()
        .zip(labels)
        .map(|(arg, label)| {
            let value = render(arg, indent + 1, width);
            match label {
                Some(label) if !matches!(arg, Expr::Empty) => format!("{label}: {value}"),
                _ => value,
            }
        })
        .collect();

    let inline = format!("{head}({})", items.join(", "));
    if inline.chars().count() <= width && !inline.contains('\n') {
        return inline;
    }

    let pad = "  ".repeat(indent + 1);
    let close_pad = "  ".repeat(indent);
    format!(
        "{head}(\n{pad}{}\n{close_pad})",
        items.join(&format!(",\n{pad}"))
    )
}

/// The parameter name for each of `count` actual arguments to `name`, from the catalog's
/// signature — `None` per argument for a function the catalog does not know.
fn param_labels(name: &str, count: usize) -> Vec<Option<String>> {
    let Some(info) = funcs::catalog()
        .iter()
        .find(|info| info.name.eq_ignore_ascii_case(name))
    else {
        return vec![None; count];
    };
    let (names, group) = signature_params(info.signature);
    if names.is_empty() {
        return vec![None; count];
    }
    let fixed = names.len() - group;
    (0..count)
        .map(|i| {
            let Some(past) = i.checked_sub(fixed) else {
                return Some(param_alias(name, &names[i]));
            };
            // A repeated *group* — `[ ; Reference R2 ; Criterion C2 ]...` — numbers its members
            // by pass: the second time round, `R2` labels the third range.
            let pass = past.checked_div(group)?;
            let label = param_alias(name, &names[fixed + past % group]);
            Some(match group {
                1 if count == names.len() => label,
                1 => format!("{label} {}", pass + 1),
                _ => renumber(&label, pass),
            })
        })
        .collect()
}

/// `Range 2` on its `pass`th repetition past the first: `Range 2`, `Range 3`, … A label
/// with no number of its own is left as it is.
fn renumber(label: &str, pass: usize) -> String {
    let stem = label.trim_end_matches(|c: char| c.is_ascii_digit());
    match label[stem.len()..].parse::<usize>() {
        Ok(first) => format!("{stem}{}", first + pass),
        Err(_) => label.to_owned(),
    }
}

/// How many parameters `name`'s signature lists, and how many at its end repeat as a group. `None`
/// for a function the catalog does not know.
#[must_use]
pub fn shape(name: &str) -> Option<(usize, usize)> {
    let info = funcs::catalog()
        .iter()
        .find(|info| info.name.eq_ignore_ascii_case(name))?;
    let (names, group) = signature_params(info.signature);
    Some((names.len(), group))
}

/// The friendly name for a catalog parameter token, e.g. `Pv` → `Present Value`. The spec reuses a
/// few single letters per function (`D` is a database in `D*` functions and a date in `DAY`), so
/// [`OVERRIDES`] is checked first; everything else is one global mapping.
fn param_alias(func: &str, raw: &str) -> String {
    if let Some((_, _, alias)) = OVERRIDES
        .iter()
        .find(|(f, n, _)| f.eq_ignore_ascii_case(func) && *n == raw)
    {
        return (*alias).to_owned();
    }
    PARAM_ALIASES
        .iter()
        .find(|(n, _)| *n == raw)
        .map_or_else(|| raw.to_owned(), |(_, a)| (*a).to_owned())
}

/// A catalog `Syntax:` line's ordered parameter names, and how many at the end repeat as a
/// group ([`funcs::parameters`]).
fn signature_params(signature: &str) -> (Vec<String>, usize) {
    let (params, group) = funcs::parameters(signature);
    (params.into_iter().map(|(_, name)| name).collect(), group)
}

/// One entry per catalog function (checked by a test below), a plain-English name for its
/// abbreviation.
static ALIASES: &[(&str, &str)] = &[
    ("ABS", "Absolute Value"),
    ("ACOS", "Arc Cosine"),
    ("ADDRESS", "Address"),
    ("AND", "And"),
    ("ARABIC", "Number From Roman Numeral"),
    ("AREAS", "Area Count"),
    ("ASIN", "Arc Sine"),
    ("ATAN", "Arc Tangent"),
    ("ATAN2", "Arc Tangent (2 Argument)"),
    ("AVEDEV", "Average Deviation"),
    ("AVERAGE", "Average"),
    ("AVERAGEA", "Average, Text As Zero"),
    ("AVERAGEIF", "Average If"),
    ("AVERAGEIFS", "Average If All"),
    ("BASE", "Number In Base"),
    ("BIN2DEC", "Binary To Decimal"),
    ("BIN2HEX", "Binary To Hexadecimal"),
    ("BIN2OCT", "Binary To Octal"),
    ("CEILING", "Round Up To Multiple"),
    ("CHAR", "Character"),
    ("CHOOSE", "Choose"),
    ("CLEAN", "Remove Control Characters"),
    ("CODE", "Character Code"),
    ("COLUMN", "Column"),
    ("COLUMNS", "Column Count"),
    (
        "COM.MICROSOFT.AGGREGATE",
        "Subtotal Skipping Errors (Excel)",
    ),
    ("COM.MICROSOFT.CEILING", "Round Up To Multiple (Excel)"),
    (
        "COM.MICROSOFT.CEILING.MATH",
        "Round Up To Multiple, Math (Excel)",
    ),
    (
        "COM.MICROSOFT.CEILING.PRECISE",
        "Round Up To Multiple, Precise (Excel)",
    ),
    ("COM.MICROSOFT.CONCAT", "Join Text And Ranges (Excel)"),
    ("COM.MICROSOFT.FLOOR", "Round Down To Multiple (Excel)"),
    (
        "COM.MICROSOFT.FLOOR.MATH",
        "Round Down To Multiple, Math (Excel)",
    ),
    (
        "COM.MICROSOFT.FLOOR.PRECISE",
        "Round Down To Multiple, Precise (Excel)",
    ),
    ("COM.MICROSOFT.FORECAST.LINEAR", "Forecast (Excel)"),
    ("COM.MICROSOFT.GAMMA.DIST", "Gamma Distribution (Excel)"),
    ("COM.MICROSOFT.IFS", "First True Condition (Excel)"),
    (
        "COM.MICROSOFT.ISO.CEILING",
        "Round Up To Multiple, ISO (Excel)",
    ),
    ("COM.MICROSOFT.MAXIFS", "Maximum If All (Excel)"),
    ("COM.MICROSOFT.MINIFS", "Minimum If All (Excel)"),
    ("COM.MICROSOFT.MODE.SNGL", "Most Frequent (Excel)"),
    (
        "COM.MICROSOFT.NETWORKDAYS.INTL",
        "Working Days Between, Any Weekend (Excel)",
    ),
    ("COM.MICROSOFT.NORM.DIST", "Normal Distribution (Excel)"),
    ("COM.MICROSOFT.NORM.INV", "Inverse Normal (Excel)"),
    (
        "COM.MICROSOFT.NORM.S.DIST",
        "Standard Normal Distribution (Excel)",
    ),
    (
        "COM.MICROSOFT.NORM.S.INV",
        "Inverse Standard Normal (Excel)",
    ),
    (
        "COM.MICROSOFT.PERCENTILE.EXC",
        "Percentile, Exclusive (Excel)",
    ),
    ("COM.MICROSOFT.PERCENTILE.INC", "Percentile (Excel)"),
    (
        "COM.MICROSOFT.PERCENTRANK.EXC",
        "Percent Rank, Exclusive (Excel)",
    ),
    ("COM.MICROSOFT.PERCENTRANK.INC", "Percent Rank (Excel)"),
    ("COM.MICROSOFT.QUARTILE.EXC", "Quartile, Exclusive (Excel)"),
    ("COM.MICROSOFT.QUARTILE.INC", "Quartile (Excel)"),
    ("COM.MICROSOFT.RANK.AVG", "Rank, Ties Averaged (Excel)"),
    ("COM.MICROSOFT.RANK.EQ", "Rank (Excel)"),
    (
        "COM.MICROSOFT.STDEV.P",
        "Standard Deviation (Population, Excel)",
    ),
    ("COM.MICROSOFT.STDEV.S", "Standard Deviation (Excel)"),
    ("COM.MICROSOFT.SWITCH", "Switch (Excel)"),
    ("COM.MICROSOFT.TEXTJOIN", "Join Text With Delimiter (Excel)"),
    ("COM.MICROSOFT.VAR.P", "Variance (Population, Excel)"),
    ("COM.MICROSOFT.VAR.S", "Variance (Excel)"),
    (
        "COM.MICROSOFT.WORKDAY.INTL",
        "Working Day After, Any Weekend (Excel)",
    ),
    ("COM.MICROSOFT.XLOOKUP", "Lookup (Excel)"),
    ("COM.MICROSOFT.XMATCH", "Position Of (Excel)"),
    ("COMBIN", "Combinations"),
    ("CONCATENATE", "Concatenate"),
    ("CORREL", "Correlation"),
    ("COS", "Cosine"),
    ("COUNT", "Count Numbers"),
    ("COUNTA", "Count All"),
    ("COUNTBLANK", "Count Blank"),
    ("COUNTIF", "Count If"),
    ("COUNTIFS", "Count If All"),
    ("DATE", "Date"),
    ("DATEDIF", "Date Difference"),
    ("DAVERAGE", "Database Average"),
    ("DAY", "Day"),
    ("DAYS", "Days Between"),
    ("DAYS360", "Days Between, 360-Day Year"),
    ("DB", "Declining Balance Depreciation"),
    ("DCOUNT", "Database Count"),
    ("DCOUNTA", "Database Count All"),
    ("DDB", "Declining Balance Depreciation"),
    ("DEC2BIN", "Decimal To Binary"),
    ("DEC2HEX", "Decimal To Hexadecimal"),
    ("DEC2OCT", "Decimal To Octal"),
    ("DECIMAL", "Number From Base"),
    ("DEGREES", "Radians To Degrees"),
    ("DEVSQ", "Squared Deviations"),
    ("DGET", "Database Get"),
    ("DMAX", "Database Maximum"),
    ("DMIN", "Database Minimum"),
    ("DPRODUCT", "Database Product"),
    ("DSTDEV", "Database Standard Deviation"),
    ("DSTDEVP", "Database Standard Deviation (Population)"),
    ("DSUM", "Database Sum"),
    ("DVAR", "Database Variance"),
    ("DVARP", "Database Variance (Population)"),
    ("EDATE", "Add Months"),
    ("EOMONTH", "End Of Month"),
    ("ERROR.TYPE", "Error Number"),
    ("EVEN", "Round Up To Even"),
    ("EXACT", "Text Equals (Case-Sensitive)"),
    ("EXP", "Exponential"),
    ("FACT", "Factorial"),
    ("FALSE", "False"),
    ("FIND", "Find Text"),
    ("FIXED", "Number As Text"),
    ("FLOOR", "Round Down To Multiple"),
    ("FORECAST", "Forecast"),
    ("FORMULA", "Formula Text"),
    ("FREQUENCY", "Frequency Counts"),
    ("FV", "Future Value"),
    ("GEOMEAN", "Geometric Mean"),
    ("HARMEAN", "Harmonic Mean"),
    ("HEX2BIN", "Hexadecimal To Binary"),
    ("HEX2DEC", "Hexadecimal To Decimal"),
    ("HEX2OCT", "Hexadecimal To Octal"),
    ("HLOOKUP", "Horizontal Lookup"),
    ("HOUR", "Hour"),
    ("HYPERLINK", "Hyperlink"),
    ("IF", "If"),
    ("IFERROR", "If Error"),
    ("IFNA", "If Not Available"),
    ("INDEX", "Index"),
    ("INDIRECT", "Reference From Text"),
    ("INT", "Integer Part"),
    ("INTERCEPT", "Intercept"),
    ("IPMT", "Interest Payment"),
    ("IRR", "Internal Rate Of Return"),
    ("ISBLANK", "Is Blank"),
    ("ISERR", "Is Error (Not #N/A)"),
    ("ISERROR", "Is Error"),
    ("ISEVEN", "Is Even"),
    ("ISFORMULA", "Is Formula"),
    ("ISLOGICAL", "Is Logical"),
    ("ISNA", "Is #N/A"),
    ("ISNONTEXT", "Is Not Text"),
    ("ISNUMBER", "Is Number"),
    ("ISODD", "Is Odd"),
    ("ISOWEEKNUM", "ISO Week Number"),
    ("ISREF", "Is Reference"),
    ("ISTEXT", "Is Text"),
    ("LARGE", "Nth Largest"),
    ("LEFT", "Left Characters"),
    ("LEGACY.NORMSDIST", "Standard Normal"),
    ("LEGACY.NORMSINV", "Inverse Standard Normal"),
    ("LEN", "Length"),
    ("LN", "Natural Logarithm"),
    ("LOG", "Logarithm"),
    ("LOG10", "Logarithm (Base 10)"),
    ("LOOKUP", "Lookup In Sorted"),
    ("LOWER", "Lowercase"),
    ("MATCH", "Match Position"),
    ("MAX", "Maximum"),
    ("MAXA", "Maximum, Text As Zero"),
    ("MDETERM", "Matrix Determinant"),
    ("MEDIAN", "Median"),
    ("MID", "Middle Characters"),
    ("MIN", "Minimum"),
    ("MINA", "Minimum, Text As Zero"),
    ("MINUTE", "Minute"),
    ("MINVERSE", "Matrix Inverse"),
    ("MMULT", "Matrix Product"),
    ("MOD", "Modulo"),
    ("MODE", "Most Frequent"),
    ("MONTH", "Month"),
    ("MROUND", "Round To Multiple"),
    ("MUNIT", "Unit Matrix"),
    ("N", "To Number"),
    ("NA", "Not Available"),
    ("NETWORKDAYS", "Working Days Between"),
    ("NORMDIST", "Normal Distribution"),
    ("NORMINV", "Inverse Normal"),
    ("NOT", "Not"),
    ("NOW", "Now"),
    ("NPER", "Number Of Periods"),
    ("NPV", "Net Present Value"),
    ("NUMBERVALUE", "Number From Text"),
    ("OCT2BIN", "Octal To Binary"),
    ("OCT2DEC", "Octal To Decimal"),
    ("OCT2HEX", "Octal To Hexadecimal"),
    ("ODD", "Round Up To Odd"),
    ("OFFSET", "Offset Reference"),
    ("OR", "Or"),
    ("PEARSON", "Pearson Correlation"),
    ("PERCENTILE", "Percentile"),
    ("PERCENTRANK", "Percent Rank"),
    ("PERMUT", "Permutations"),
    ("PI", "Pi"),
    ("PMT", "Payment"),
    ("POWER", "Power"),
    ("PPMT", "Principal Payment"),
    ("PRODUCT", "Product"),
    ("PROPER", "Title Case"),
    ("PV", "Present Value"),
    ("QUARTILE", "Quartile"),
    ("QUOTIENT", "Integer Quotient"),
    ("RADIANS", "Degrees To Radians"),
    ("RAND", "Random Number"),
    ("RANDBETWEEN", "Random Whole Number Between"),
    ("RANK", "Rank"),
    ("RATE", "Interest Rate"),
    ("REPLACE", "Replace Characters"),
    ("REPT", "Repeat Text"),
    ("RIGHT", "Right Characters"),
    ("ROMAN", "Roman Numeral"),
    ("ROUND", "Round"),
    ("ROUNDDOWN", "Round Down"),
    ("ROUNDUP", "Round Up"),
    ("ROW", "Row"),
    ("ROWS", "Row Count"),
    ("RSQ", "R Squared"),
    ("SEARCH", "Search Text"),
    ("SECOND", "Second"),
    ("SHEET", "Sheet Number"),
    ("SHEETS", "Sheet Count"),
    ("SIGN", "Sign"),
    ("SIN", "Sine"),
    ("SLN", "Straight-Line Depreciation"),
    ("SLOPE", "Slope"),
    ("SMALL", "Nth Smallest"),
    ("SQRT", "Square Root"),
    ("STANDARDIZE", "Standardize"),
    ("STDEV", "Standard Deviation"),
    ("STDEVP", "Standard Deviation (Population)"),
    ("SUBSTITUTE", "Substitute Text"),
    ("SUBTOTAL", "Subtotal"),
    ("SUM", "Sum"),
    ("SUMIF", "Sum If"),
    ("SUMIFS", "Sum If All"),
    ("SUMPRODUCT", "Sum Of Products"),
    ("SUMSQ", "Sum Of Squares"),
    ("SYD", "Sum-Of-Years-Digits Depreciation"),
    ("T", "To Text"),
    ("TAN", "Tangent"),
    ("TEXT", "Number As Formatted Text"),
    ("TIME", "Time"),
    ("TODAY", "Today"),
    ("TRANSPOSE", "Transpose"),
    ("TRIM", "Trim Spaces"),
    ("TRUE", "True"),
    ("TRUNC", "Truncate"),
    ("UNICHAR", "Unicode Character"),
    ("UNICODE", "Unicode Code Point"),
    ("UPPER", "Uppercase"),
    ("VALUE", "Text To Number"),
    ("VAR", "Variance"),
    ("VARP", "Variance (Population)"),
    ("VLOOKUP", "Vertical Lookup"),
    ("WEEKDAY", "Weekday"),
    ("WEEKNUM", "Week Number"),
    ("WORKDAY", "Working Day"),
    ("XIRR", "Internal Rate Of Return, Dated"),
    ("XNPV", "Net Present Value, Dated"),
    ("YEAR", "Year"),
    ("YEARFRAC", "Year Fraction"),
];

/// `(function, raw token)` → alias, for the handful of single-letter tokens the spec reuses
/// with a different meaning per function. Checked before [`PARAM_ALIASES`].
static OVERRIDES: &[(&str, &str, &str)] = &[
    ("AVERAGEIFS", "A", "Average Range"),
    ("SUMIFS", "R", "Sum Range"),
    ("COM.MICROSOFT.MAXIFS", "M", "Maximum Range"),
    ("COM.MICROSOFT.MINIFS", "M", "Minimum Range"),
    ("DAY", "D", "Date"),
    ("ISOWEEKNUM", "D", "Date"),
    ("WEEKNUM", "D", "Date"),
    ("WEEKDAY", "D", "Date"),
    ("YEAR", "D", "Date"),
    ("FACT", "F", "Number"),
    ("COMBIN", "R", "Chosen"),
    ("FIXED", "D", "Decimals"),
    ("HOUR", "T", "Time"),
    ("IPMT", "Type", "Payment Type"),
    ("PPMT", "Type", "Payment Type"),
    ("MINUTE", "T", "Time"),
    ("SECOND", "T", "Time"),
    ("MDETERM", "A", "Matrix"),
    ("MINVERSE", "A", "Matrix"),
    ("MMULT", "A", "Matrix A"),
    ("MMULT", "B", "Matrix B"),
    ("TRANSPOSE", "A", "Matrix"),
    ("MUNIT", "N", "Size"),
];

/// One entry per raw parameter token the catalog's signatures produce (checked by a test
/// below), a plain-English name for it. Single-letter tokens get the meaning they carry in
/// the majority of the functions that use them — [`OVERRIDES`] covers the rest.
static PARAM_ALIASES: &[(&str, &str)] = &[
    ("A", "Number"),
    ("A1", "A1 Style"),
    ("A1Style", "A1 Style"),
    ("Abs", "Absolute"),
    ("Alpha", "Alpha"),
    ("Alternative", "Alternative"),
    ("AnyValue", "Value"),
    ("AreaNumber", "Area Number"),
    ("ArrayX", "X Values"),
    ("ArrayY", "Y Values"),
    ("B", "Number"),
    ("Base", "Base"),
    ("Beta", "Beta"),
    ("Bins", "Bins"),
    ("C", "Criterion"),
    ("C1", "Criterion 1"),
    ("C2", "Criterion 2"),
    ("Column", "Column"),
    ("ColumnOffset", "Columns Across"),
    ("Condition", "Condition"),
    ("Condition1", "Condition 1"),
    ("Condition2", "Condition 2"),
    ("Cost", "Cost"),
    ("Count", "Count"),
    ("Cumulative", "Cumulative"),
    ("D", "Database"),
    ("Data", "Data"),
    ("DataSource", "Data Source"),
    ("Data_X", "X Values"),
    ("Data_Y", "Y Values"),
    ("Date", "Date"),
    ("Date1", "Start Date"),
    ("Date2", "End Date"),
    ("Dates", "Dates"),
    ("Day", "Day"),
    ("Days", "Days"),
    ("DecimalSeparator", "Decimal Separator"),
    ("DeclinationFactor", "Declination Factor"),
    ("Delimiter", "Delimiter"),
    ("DependentValues", "Y Values"),
    ("Digits", "Digits"),
    ("E", "Error"),
    ("EndDate", "End Date"),
    ("Expression", "Expression"),
    ("F", "Field"),
    ("FV", "Future Value"),
    ("Find", "Lookup Value"),
    ("Format", "Format"),
    ("FormatCode", "Format Code"),
    ("Function", "Function Number"),
    ("FunctionResult", "Shown Value"),
    ("Future", "Future Value"),
    ("Fv", "Future Value"),
    ("GroupSeparator", "Group Separator"),
    ("Guess", "Guess"),
    ("Holidays", "Holidays"),
    ("Hours", "Hours"),
    ("IRI", "Link Address"),
    ("IfFalse", "If False"),
    ("IfNotFound", "If Not Found"),
    ("IfTrue", "If True"),
    ("IgnoreEmpty", "Ignore Empty"),
    ("IndependentValues", "X Values"),
    ("Index", "Index"),
    ("K", "Chosen"),
    ("Key", "Lookup Value"),
    ("L", "Logical Value"),
    ("Length", "Length"),
    ("LifeTime", "Life Time"),
    ("List", "List"),
    ("Lookup", "Lookup Value"),
    ("LookupArray", "Lookup Range"),
    ("M", "Range"),
    ("MatchMode", "Match Mode"),
    ("MatchType", "Match Type"),
    ("Mean", "Mean"),
    ("Method", "European Method"),
    ("MinimumLength", "Minimum Length"),
    ("Minutes", "Minutes"),
    ("Mode", "Mode"),
    ("Month", "Month"),
    ("MonthAdd", "Months To Add"),
    ("N", "Number"),
    ("N1", "Values 1"),
    ("N2", "Values 2"),
    ("New", "New Text"),
    ("NewHeight", "Height"),
    ("NewWidth", "Width"),
    ("Nper", "Number Of Periods"),
    ("Offset", "Working Days"),
    ("Old", "Old Text"),
    ("OmitSeparators", "Omit Separators"),
    ("Options", "What To Skip"),
    ("Order", "Order"),
    ("P", "Probability"),
    ("PV", "Present Value"),
    ("PayType", "Payment Type"),
    ("Payment", "Payment"),
    ("Period", "Period"),
    ("Present", "Present Value"),
    ("Pv", "Present Value"),
    ("Quart", "Quartile"),
    ("R", "Reference"),
    ("R1", "Range 1"),
    ("R2", "Range 2"),
    ("Radix", "Base"),
    ("RangeLookup", "Range Lookup"),
    ("Rate", "Rate"),
    ("Ref", "Reference Text"),
    ("Result1", "Result 1"),
    ("Result2", "Result 2"),
    ("Results", "Result Range"),
    ("ReturnArray", "Return Range"),
    ("Row", "Row"),
    ("RowOffset", "Rows Down"),
    ("S", "Reference"),
    ("Salvage", "Salvage Value"),
    ("Search", "Search"),
    ("SearchMode", "Search Mode"),
    ("SearchRegion", "Search Region"),
    ("Searched", "Searched Range"),
    ("Seconds", "Seconds"),
    ("Sequence", "Range"),
    ("Sheet", "Sheet"),
    ("Sigma", "Standard Deviation"),
    ("Significance", "Multiple Of"),
    ("StandardDeviation", "Standard Deviation"),
    ("Start", "Start"),
    ("StartDate", "Start Date"),
    ("T", "Text"),
    ("T1", "Text 1"),
    ("T2", "Text 2"),
    ("Type", "Type"),
    ("Value", "Value"),
    ("Value1", "Value 1"),
    ("Value2", "Value 2"),
    ("Values", "Values"),
    ("Weekend", "Weekend"),
    ("Which", "Occurrence"),
    ("Workdays", "Work Week"),
    ("X", "Value"),
    ("Y", "Y Values"),
    ("Year", "Year"),
    ("Z", "Z"),
    ("x", "X"),
    ("y", "Y"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalogued_function_has_an_alias() {
        for info in funcs::catalog() {
            assert!(alias(info.name).is_some(), "{} has no alias", info.name);
        }
    }

    #[test]
    fn simple_calls_stay_on_one_line_with_labelled_parameters() {
        assert_eq!(
            explain("of:=ROUND([.A1];2)").unwrap(),
            "Round(Value: A1, Digits: 2)"
        );
    }

    #[test]
    fn a_wide_call_unfolds_one_argument_per_line() {
        let out = explain("of:=RATE(12;-100;1000;0;0;0.05)").unwrap();
        assert_eq!(
            out,
            "Interest Rate(\n  Number Of Periods: 12,\n  Payment: -100,\n  Present Value: 1000,\n  Future Value: 0,\n  Payment Type: 0,\n  Guess: 0.05\n)"
        );
    }

    #[test]
    fn variadic_arguments_are_numbered_past_the_first() {
        assert_eq!(
            explain("of:=SUM(1;2;3)").unwrap(),
            "Sum(Number 1: 1, Number 2: 2, Number 3: 3)"
        );
        assert_eq!(explain("of:=SUM(1)").unwrap(), "Sum(Number: 1)");
    }

    #[test]
    fn a_repeated_pair_of_parameters_is_numbered_by_pair() {
        // `[ ; Reference R2 ; Criterion C2 ]...` repeats two parameters together, and the
        // third pair is the third range and the third criterion.
        assert_eq!(
            explain_inline("of:=COUNTIFS([.A1:.A2];1;[.B1:.B2];2;[.C1:.C2];3)").unwrap(),
            "Count If All(Range 1: A1:A2, Criterion 1: 1, Range 2: B1:B2, Criterion 2: 2, \
             Range 3: C1:C2, Criterion 3: 3)"
        );
        assert_eq!(
            explain_inline("of:=SUMIFS([.B1:.B2];[.A1:.A2];1)").unwrap(),
            "Sum If All(Sum Range: B1:B2, Range 1: A1:A2, Criterion 1: 1)"
        );
        let (_, params) = signature("COUNTIFS").expect("COUNTIFS is in the catalog");
        assert_eq!(
            params,
            ["Range 1", "Criterion 1", "Range 2", "Criterion 2…"]
        );
    }

    #[test]
    fn nested_calls_that_are_call_arguments_unfold_too() {
        let out = explain("of:=IF([.A1]>0;ROUND([.A1];2);0)").unwrap();
        assert_eq!(
            out,
            "If(\n  Condition: A1>0,\n  If True: Round(Value: A1, Digits: 2),\n  If False: 0\n)"
        );
    }

    #[test]
    fn a_call_nested_inside_an_arithmetic_expression_stays_inline() {
        // The documented ceiling: only a Call that is the whole expression or a bare call
        // argument unfolds. One buried inside `+` prints through the ordinary Bare printer.
        assert_eq!(explain("of:=1+PV(1;2;3)").unwrap(), "1+PV(1;2;3)");
    }

    #[test]
    fn an_omitted_argument_is_not_mislabelled_with_a_stray_colon() {
        assert_eq!(
            explain("of:=IF([.A1];;2)").unwrap(),
            "If(Condition: A1, , If False: 2)"
        );
    }

    /// Every token [`signature_params`] can produce is a key of [`PARAM_ALIASES`];
    /// [`param_alias`]'s fallback cannot tell a missing entry from one aliased to itself.
    #[test]
    fn every_catalogued_parameter_token_has_an_alias() {
        for info in funcs::catalog() {
            let (names, _) = signature_params(info.signature);
            for raw in names {
                assert!(
                    PARAM_ALIASES.iter().any(|(n, _)| *n == raw),
                    "{} has no alias for parameter {raw:?} of {}",
                    raw,
                    info.name
                );
            }
        }
    }

    #[test]
    fn the_inline_rendering_never_unfolds_however_wide_it_gets() {
        let out = explain_inline("of:=RATE(12;-100;1000;0;0;0.05)").unwrap();
        assert!(!out.contains('\n'), "{out}");
        assert!(
            out.starts_with("Interest Rate(Number Of Periods: 12, "),
            "{out}"
        );
    }

    #[test]
    fn a_signature_reads_in_the_same_names_the_explanation_labels_with() {
        let (head, params) = signature("RATE").expect("RATE is in the catalog");
        assert_eq!(head, "Interest Rate");
        assert_eq!(params[0], "Number Of Periods");
        assert_eq!(params[1], "Payment");

        // A repeating tail says so, and case does not matter.
        let (head, params) = signature("sum").expect("SUM is in the catalog");
        assert_eq!(head, "Sum");
        assert_eq!(params, vec!["Number…".to_owned()]);
        assert_eq!(signature("NOSUCHFUNCTION"), None);
    }

    #[test]
    fn unknown_functions_render_positionally() {
        assert_eq!(
            explain("of:=COM.MICROSOFT.X(1;2)").unwrap(),
            "COM.MICROSOFT.X(1, 2)"
        );
    }

    #[test]
    fn a_call_two_deep_is_indented_twice() {
        assert_eq!(
            explain(
                "of:=IF([.A1]>0;RATE(12;-100;1000;0;IF([.A1]>1000;[.B1];[.B2]+[.B3]+[.B4]);0.05);0)"
            )
            .unwrap(),
            "If(\n  Condition: A1>0,\n  If True: Interest Rate(\n    Number Of Periods: 12,\n    \
             Payment: -100,\n    Present Value: 1000,\n    Future Value: 0,\n    \
             Payment Type: If(Condition: A1>1000, If True: B1, If False: B2+B3+B4),\n    \
             Guess: 0.05\n  ),\n  If False: 0\n)"
        );
    }

    /// More arguments than the signature has names for: the rest go without.
    #[test]
    fn an_argument_too_many_has_no_label_and_a_fixed_signature_no_ellipsis() {
        assert_eq!(
            explain("of:=ROUND(1;2;3)").unwrap(),
            "Round(Value: 1, Digits: 2, 3)"
        );
        assert_eq!(signature("ROUND").unwrap().1, ["Value", "Digits"]);
        assert_eq!(signature("SUM").unwrap().1, ["Number…"]);
    }
}
