// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `<dataBar>`, a conditional format of its own kind, in the 2007 form and with the 2010 one that
//! says more about the same bar (`doc/xlsx-format.md` §4.12, *Data bars*).

use grind_sheet::model::{Pos, Sheet};
use grind_sheet::{BarAxis, BarEnd, DataBar};

use crate::color;
use crate::report::{Dropped, Report};
use crate::rules::{condition, note_functions, sqref};
use crate::sheet::Context;
use crate::xml::{Attrs, Handled, Reader};

/// What a dark window draws light, as the model has it when no axis colour is said.
const BLACK: &str = "#000000";

/// The bars of one sheet as they are read, each with its `priority` and the `x14:id` of its newer
/// half, ordered when the sheet ends.
#[derive(Default)]
pub(crate) struct Pending {
    bars: Vec<Read>,
}

struct Read {
    priority: u64,
    id: Option<String>,
    bar: Option<DataBar>,
}

impl Pending {
    /// Hand the sheet its bars, in priority order, and count what is none.
    pub(crate) fn finish(mut self, sheet: &mut Sheet, report: &mut Report) {
        self.bars.sort_by_key(|read| read.priority);
        let mut bars = Vec::new();
        for read in self.bars {
            let Some(bar) = read.bar else {
                report.drop_one(Dropped::ConditionalFormat);
                continue;
            };
            for end in [&bar.ends.0, &bar.ends.1] {
                if let BarEnd::Formula(formula) = end {
                    note_functions(formula, report);
                }
            }
            bars.push(bar);
        }
        report.rules += bars.len();
        if !bars.is_empty() {
            sheet.set_bars(bars);
        }
    }

    /// The bar of a 2007 `<cfRule>`, from what is in it.
    pub(crate) fn push(
        &mut self,
        priority: u64,
        ranges: &[(Pos, Pos)],
        said: Option<Said>,
        id: Option<String>,
        (context, index): (&Context<'_>, usize),
    ) {
        let bar = said.and_then(|said| {
            let color = said.color?;
            let mut bar = plain(ranges, &color)?;
            bar.lengths = said.lengths;
            bar.show_value = said.show_value;
            let (short, long) = ends(&said.ends, bar.ranges[0].0, (context, index));
            bar.ends = (short?, long?);
            Some(bar)
        });
        self.bars.push(Read { priority, id, bar });
    }

    /// `x14:conditionalFormattings`: the newer half of the bars read so far, and the rules only it
    /// has, of which a data bar is the one the model holds.
    pub(crate) fn newer(
        &mut self,
        reader: &mut Reader<'_>,
        context: &Context<'_>,
        index: usize,
        report: &mut Report,
    ) -> crate::Result<()> {
        reader.children(|reader, name, _| {
            if name.local != "conditionalFormatting" {
                return Ok(Handled::No);
            }
            let mut cells = String::new();
            let mut found = Vec::new();
            reader.children(|reader, name, attrs| {
                match name.local.as_str() {
                    "sqref" => cells = reader.text()?,
                    "cfRule" if attrs.plain("type") == Some("dataBar") => {
                        let id = attrs.plain("id").map(str::to_owned);
                        let priority = priority(attrs);
                        let mut said = None;
                        reader.children(|reader, name, attrs| {
                            if name.local != "dataBar" {
                                return Ok(Handled::No);
                            }
                            said = Some(Said::read(reader, attrs, context)?);
                            Ok(Handled::Yes)
                        })?;
                        found.push((id, priority, said));
                    }
                    "cfRule" => {
                        report.drop_one(Dropped::ConditionalFormat);
                        return Ok(Handled::No);
                    }
                    _ => return Ok(Handled::No),
                }
                Ok(Handled::Yes)
            })?;
            for (id, priority, said) in found {
                let older = (self.bars.iter_mut()).find(|read| id.is_some() && read.id == id);
                let color = said.as_ref().and_then(|said| said.color.clone());
                let (from, or) = match &older {
                    Some(read) => (
                        read.bar.clone(),
                        read.bar.as_ref().map(|bar| bar.ends.clone()),
                    ),
                    None => (color.and_then(|color| plain(&sqref(&cells), &color)), None),
                };
                let bar = said
                    .zip(from)
                    .and_then(|(said, from)| said.over(from, or, (context, index)));
                match older {
                    // The 2007 half says enough to draw it where the newer one cannot be read.
                    Some(read) => read.bar = bar.or(read.bar.take()),
                    None => self.bars.push(Read { priority, id, bar }),
                }
            }
            Ok(Handled::Yes)
        })?;
        Ok(())
    }
}

pub(crate) fn priority(attrs: &Attrs) -> u64 {
    (attrs.plain("priority"))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(u64::MAX)
}

/// A bar with nothing said but its cells and its colour.
fn plain(ranges: &[(Pos, Pos)], color: &str) -> Option<DataBar> {
    let &(start, end) = ranges.first()?;
    Some(DataBar {
        ranges: ranges.to_vec(),
        negative: None,
        axis: BarAxis::None,
        ..DataBar::over(start, end, color)
    })
}

/// A `<dataBar>` of either form, as the file says it.
pub(crate) struct Said {
    lengths: (f64, f64),
    show_value: bool,
    gradient: bool,
    axis: BarAxis,
    /// A negative number's bar has the bar's own colour, whatever `negative` says.
    same: bool,
    /// Each end's `type` and value.
    ends: Vec<(String, String)>,
    color: Option<String>,
    negative: Option<String>,
    axis_color: Option<String>,
}

impl Said {
    pub(crate) fn read(
        reader: &mut Reader<'_>,
        attrs: &Attrs,
        context: &Context<'_>,
    ) -> crate::Result<Said> {
        let length = |name: &str, or: f64| {
            let said = attrs.plain(name).and_then(|v| v.trim().parse().ok());
            said.map_or(or, |n: u32| f64::from(n.min(100)))
        };
        let on = |name: &str| attrs.plain(name).is_none() || attrs.flag(name);
        let mut said = Said {
            lengths: (length("minLength", 10.0), length("maxLength", 90.0)),
            show_value: on("showValue"),
            gradient: on("gradient"),
            axis: match attrs.plain("axisPosition") {
                Some("middle") => BarAxis::Middle,
                Some("none") => BarAxis::None,
                _ => BarAxis::Automatic,
            },
            same: attrs.flag("negativeBarColorSameAsPositive"),
            ends: Vec::new(),
            color: None,
            negative: None,
            axis_color: None,
        };
        reader.children(|reader, name, attrs| {
            let color = || context.styles.color(&color::read(attrs));
            match name.local.as_str() {
                "cfvo" => {
                    let kind = attrs.plain("type").unwrap_or_default().to_owned();
                    let mut value = attrs.plain("val").unwrap_or_default().to_owned();
                    reader.children(|reader, name, _| {
                        if name.local != "f" {
                            return Ok(Handled::No);
                        }
                        value = reader.text()?;
                        Ok(Handled::Yes)
                    })?;
                    said.ends.push((kind, value));
                    return Ok(Handled::Yes);
                }
                "color" | "fillColor" => said.color = color(),
                "negativeFillColor" => said.negative = color(),
                "axisColor" => said.axis_color = color(),
                _ => {}
            }
            Ok(Handled::No)
        })?;
        Ok(said)
    }

    /// What the 2010 form says of the bar the 2007 form began, whose ends `or` are where this one's
    /// have no value to read.
    fn over(
        self,
        from: DataBar,
        or: Option<(BarEnd, BarEnd)>,
        at: (&Context<'_>, usize),
    ) -> Option<DataBar> {
        let (short, long) = ends(&self.ends, from.ranges.first()?.0, at);
        let (or_short, or_long) = or.unzip();
        Some(DataBar {
            ends: (short.or(or_short)?, long.or(or_long)?),
            axis: self.axis,
            axis_color: self.axis_color.filter(|color| color != BLACK),
            negative: self.negative.filter(|_| !self.same),
            lengths: self.lengths,
            gradient: self.gradient,
            show_value: self.show_value && from.show_value,
            ..from
        })
    }
}

/// The two ends, the shortest bar's first.
fn ends(
    said: &[(String, String)],
    base: Pos,
    (context, index): (&Context<'_>, usize),
) -> (Option<BarEnd>, Option<BarEnd>) {
    let end = |(kind, value): &(String, String)| {
        let value = value.trim();
        let number = || value.parse().ok().filter(|n: &f64| n.is_finite());
        let share = || number().filter(|n| (0.0..=100.0).contains(n));
        let formula = || {
            Some(BarEnd::Formula(
                condition(value, base, context, index)?.to_string(),
            ))
        };
        match kind.as_str() {
            "min" | "max" => Some(BarEnd::Extreme),
            "autoMin" | "autoMax" => Some(BarEnd::Automatic),
            "num" => number().map(BarEnd::Number).or_else(formula),
            "percent" => share().map(BarEnd::Percent),
            "percentile" => share().map(BarEnd::Percentile),
            "formula" => formula(),
            _ => None,
        }
    };
    let [short, long] = said else {
        return (None, None);
    };
    // The largest number as the shortest bar's end, or the other way round, has no words in the
    // model.
    let kept =
        |said: &(String, String), other: &str| end(said).filter(|_| !said.0.ends_with(other));
    (kept(short, "ax"), kept(long, "in"))
}
