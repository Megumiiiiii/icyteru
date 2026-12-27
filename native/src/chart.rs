//! Bar and line charts, from a `hermes-ui` block or a table with numbers.

use serde_json::Value;

use crate::ui::{Mark, MarkKind};

#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub title: String,
    line: bool,
    labels: Vec<String>,
    series: Vec<(String, Vec<Option<f64>>)>,
    unit: String,
}

const SERIES: usize = 4;
const POINTS: usize = 24;

fn number(text: &str) -> Option<f64> {
    let text = text.trim().trim_start_matches(['$', '€', '£', '¥', '~', '≈', '+', '±']);
    let text = text.trim_end_matches(['%', 'x', '×']).replace(',', "");
    text.trim().parse::<f64>().ok().filter(|n| n.is_finite())
}

fn short(text: &str, limit: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= limit { text } else { text.chars().take(limit - 1).chain(['…']).collect() }
}

/// Labels that follow each other in time make a line.
fn temporal(label: &str) -> bool {
    let label = label.to_lowercase();
    let year =
        |s: &str| s.len() == 4 && (s.starts_with("19") || s.starts_with("20")) && s.parse::<u32>().is_ok();
    const NAMES: [&str; 23] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec", "mon", "tue",
        "wed", "thu", "fri", "sat", "sun", "week", "day", "month", "wk",
    ];
    let head: String = label.chars().take_while(|c| c.is_alphabetic()).collect();
    let quarter = head == "q" && label[1..].starts_with(['1', '2', '3', '4']);
    year(label.split(['-', '/']).next().unwrap_or(""))
        || quarter
        || NAMES.iter().any(|name| !head.is_empty() && head.starts_with(name))
}

impl Chart {
    fn from_value(value: &Value) -> Option<Self> {
        if value["type"] != "chart" {
            return None;
        }
        let text = |value: &Value| value.as_str().map_or_else(|| value.to_string(), str::to_string);
        let labels: Vec<String> =
            value["labels"].as_array()?.iter().take(POINTS).map(|l| short(&text(l), 40)).collect();
        let series = value["series"].as_array()?.iter().take(SERIES).filter_map(|entry| {
            let values = entry["values"].as_array()?;
            let values: Vec<Option<f64>> = (0..labels.len())
                .map(|i| values.get(i).and_then(|v| v.as_f64().or_else(|| number(v.as_str()?))))
                .collect();
            let name = entry["name"].as_str().unwrap_or("Value");
            values.iter().any(Option::is_some).then(|| (short(name, 40), values))
        });
        let series: Vec<_> = series.collect();
        let kind = value["kind"].as_str().unwrap_or("bar").to_lowercase();
        (labels.len() >= 2 && !series.is_empty()).then(|| Self {
            title: short(value["title"].as_str().unwrap_or(""), 100),
            line: ["line", "lines", "trend", "area", "sparkline"].contains(&kind.as_str()),
            labels,
            series,
            unit: short(value["unit"].as_str().unwrap_or(""), 16),
        })
    }

    /// Every chart of a `hermes-ui` block, or nothing when it holds more than charts.
    pub fn from_block(body: &str) -> Option<Vec<Self>> {
        let value: Value = serde_json::from_str(body).ok()?;
        let blocks = match (&value["blocks"], &value) {
            (Value::Array(blocks), _) | (_, Value::Array(blocks)) => blocks.clone(),
            _ => vec![value],
        };
        blocks.iter().map(Self::from_value).collect::<Option<Vec<_>>>().filter(|charts| !charts.is_empty())
    }

    /// A table whose first column names what the other columns count.
    pub fn from_table(rows: &[Vec<String>]) -> Option<Self> {
        let (header, rows) = rows.split_first()?;
        let whole = rows.iter().all(|row| row.len() == header.len() && !row[0].trim().is_empty());
        if !(2..=6).contains(&header.len()) || !(3..=POINTS).contains(&rows.len()) || !whole {
            return None;
        }
        let numeric = |column: usize| {
            let filled: Vec<&String> =
                rows.iter().map(|row| &row[column]).filter(|cell| !cell.trim().is_empty()).collect();
            filled.len() >= 2 && filled.iter().all(|cell| number(cell).is_some())
        };
        let columns: Vec<usize> = (1..header.len()).filter(|column| numeric(*column)).take(SERIES).collect();
        if columns.is_empty() || numeric(0) {
            return None;
        }
        let percent = columns.iter().all(|column| rows.iter().all(|row| row[*column].trim().ends_with('%')));
        Some(Self {
            title: String::new(),
            line: rows.iter().all(|row| temporal(row[0].trim())),
            labels: rows.iter().map(|row| short(&row[0], 40)).collect(),
            series: columns
                .iter()
                .map(|c| (short(&header[*c], 40), rows.iter().map(|row| number(&row[*c])).collect()))
                .collect(),
            unit: if percent { "%".into() } else { String::new() },
        })
    }

    fn label(&self, value: f64) -> String {
        let text = if value.abs() >= 100.0 { format!("{value:.0}") } else { format!("{value:.1}") };
        let text = text.strip_suffix(".0").unwrap_or(&text);
        format!("{}{}", if text == "-0" { "0" } else { text }, self.unit)
    }

    /// Everything to draw, placed between 0 and 1 inside the plot.
    pub fn marks(&self) -> Vec<Mark> {
        let values = || self.series.iter().flat_map(|(_, values)| values.iter().flatten().copied());
        let (low, high) = (values().fold(0.0, f64::min), values().fold(0.0, f64::max));
        let span = if high > low { high - low } else { 1.0 };
        let y = |value: f64| (1.0 - (value - low) / span) as f32;
        let mark = |kind, x: f32, y: f32, w: f32, h: f32, series: usize, text: String| Mark {
            kind,
            x,
            y,
            w,
            h,
            series: series as i32,
            text: text.into(),
        };
        let mut out: Vec<Mark> = [low, low + span / 2.0, low + span]
            .map(|tick| mark(MarkKind::Tick, 0.0, y(tick), 1.0, 0.0, 0, self.label(tick)))
            .into();
        let count = self.labels.len();
        let step = 1.0 / if self.line { count - 1 } else { count } as f32;
        let centre = |index: usize| if self.line { index as f32 * step } else { (index as f32 + 0.5) * step };
        // Few enough labels to stay apart.
        let every = if count <= 8 { 1 } else { count.div_ceil(6) };
        for (index, label) in self.labels.iter().enumerate().filter(|(index, _)| index % every == 0) {
            out.push(mark(MarkKind::Label, centre(index), 1.0, step * every as f32, 0.0, 0, label.clone()));
        }
        let width = step * 0.72 / self.series.len() as f32;
        for (series, (name, values)) in self.series.iter().enumerate() {
            let mut last: Option<(f32, f32)> = None;
            for (index, value) in values.iter().enumerate() {
                let Some(value) = value else {
                    last = None;
                    continue;
                };
                let tip = format!("{} · {name}: {}", self.labels[index], self.label(*value));
                if self.line {
                    let at = (centre(index), y(*value));
                    if let Some(from) = last {
                        out.push(mark(MarkKind::Segment, from.0, from.1, at.0, at.1, series, String::new()));
                    }
                    out.push(mark(MarkKind::Dot, at.0, at.1, 0.0, 0.0, series, tip));
                    last = Some(at);
                } else {
                    let left = index as f32 * step + step * 0.14 + series as f32 * width;
                    let (top, bottom) = (y(value.max(0.0)), y(value.min(0.0)));
                    out.push(mark(MarkKind::Bar, left, top, width, bottom - top, series, tip));
                }
            }
        }
        if self.series.len() > 1 {
            let names = self.series.iter().enumerate();
            out.extend(
                names.map(|(series, (name, _))| {
                    mark(MarkKind::Legend, 0.0, 0.0, 0.0, 0.0, series, name.clone())
                }),
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[&[&str]]) -> Vec<Vec<String>> {
        rows.iter().map(|row| row.iter().map(|cell| cell.to_string()).collect()).collect()
    }

    #[test]
    fn tables_with_numbers_become_charts() {
        let bars =
            table(&[&["App", "RAM", "Catatan"], &["A", "1,200", "x"], &["B", "~40", "y"], &["C", "0", "z"]]);
        let chart = Chart::from_table(&bars).unwrap();
        assert!(!chart.line && chart.series.len() == 1);
        let marks = chart.marks();
        let bar = marks.iter().find(|m| m.kind == MarkKind::Bar).unwrap();
        assert_eq!((bar.y, bar.h, bar.text.as_str()), (0.0, 1.0, "A · RAM: 1200"));
        assert_eq!(marks.iter().filter(|m| m.kind == MarkKind::Label).count(), 3);

        let line = table(&[&["Bulan", "Naik"], &["Jan", "1%"], &["Feb", "-2%"], &["Mar", "3%"]]);
        let chart = Chart::from_table(&line).unwrap();
        assert!(chart.line && chart.unit == "%");
        assert_eq!(chart.marks().iter().filter(|m| m.kind == MarkKind::Segment).count(), 2);
        assert_eq!(Chart::from_table(&table(&[&["A", "B"], &["x", "teks"], &["y", "1"], &["z", "2"]])), None);
        assert_eq!(Chart::from_table(&table(&[&["1", "2"], &["1", "2"], &["3", "4"], &["5", "6"]])), None);
    }

    #[test]
    fn blocks_are_read_strictly() {
        let block = r#"{"blocks":[{"type":"chart","kind":"line","title":"T","labels":["a","b"],"series":[{"name":"s","values":[1,null]}]}]}"#;
        assert_eq!(Chart::from_block(block).unwrap()[0].title, "T");
        assert_eq!(Chart::from_block(r#"[{"type":"stat","label":"x"}]"#), None);
        assert_eq!(Chart::from_block("{"), None);
    }
}
