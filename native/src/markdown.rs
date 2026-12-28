//! Split a reply into blocks the UI can lay out.
//!
//! Slint's `StyledText` parses inline Markdown only, so block structure
//! (headings, lists, tables, code) is resolved here and every inline run is
//! re-emitted as escaped Markdown that its parser always accepts.

use crate::chart::Chart;
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Text(String),
    Heading(u8, String),
    Item {
        depth: u8,
        marker: String,
        text: String,
    },
    Quote(String),
    Code {
        lang: String,
        text: String,
    },
    /// A runnable document (`html-preview`, `svg`, ...), shown as a card.
    Artifact {
        lang: String,
        text: String,
    },
    TableRow {
        header: bool,
        cells: Vec<(String, f32)>,
    },
    /// A chart, and whether it waits below its table to be asked for.
    Chart(Chart, bool),
    Rule,
}

const CHARTS: [&str; 5] = ["hermes-ui", "hermes_ui", "hermesui", "haui", "vivid"];
const ARTIFACTS: [&str; 6] = ["html-preview", "widget", "html", "svg", "mermaid", "slint"];
/// A shorter one is an example, not a document.
const DOCUMENT: usize = 12;

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '\n' | '\r' => out.push(' '),
            // Private-use characters double as interpolation markers in Slint.
            '\u{E000}'..='\u{F8FF}' => {}
            c if c.is_control() => {}
            c if c.is_ascii_punctuation() => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
}

fn code_span(text: &str, out: &mut String) {
    let text: String =
        text.chars().filter(|c| !c.is_control() && !('\u{E000}'..='\u{F8FF}').contains(c)).collect();
    if text.trim().is_empty() {
        return;
    }
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') { " " } else { "" };
    out.push_str(&format!("{fence}{pad}{text}{pad}{fence}"));
}

#[derive(Default)]
struct Writer {
    blocks: Vec<Block>,
    inline: String,
    /// Marker waiting for the first text of a list item.
    marker: Option<String>,
    lists: Vec<Option<u64>>,
    quotes: usize,
    links: Vec<String>,
}

impl Writer {
    fn flush(&mut self) {
        let text = std::mem::take(&mut self.inline).trim().to_string();
        if text.is_empty() {
            return;
        }
        let depth = self.lists.len().saturating_sub(1).min(6) as u8;
        self.blocks.push(if !self.lists.is_empty() {
            Block::Item { depth, marker: self.marker.take().unwrap_or_default(), text }
        } else if self.quotes > 0 {
            Block::Quote(text)
        } else {
            Block::Text(text)
        });
    }
}

/// Bare addresses, outside of code and of links already made, as links.
fn autolink(source: &str) -> std::borrow::Cow<'_, str> {
    if !source.contains("https://") && !source.contains("http://") {
        return source.into();
    }
    let (mut out, mut fence) = (String::with_capacity(source.len() + 16), None);
    for line in source.split_inclusive('\n') {
        let start = line.trim_start();
        let mark = ["```", "~~~"].into_iter().find(|mark| start.starts_with(mark));
        match (fence, mark) {
            (None, Some(mark)) => fence = Some(mark),
            (Some(open), Some(mark)) if open == mark => fence = None,
            _ => {}
        }
        let mut rest = line;
        let mut ticks = 0;
        while let Some(at) = rest.find("http").filter(|_| fence.is_none() && mark.is_none()) {
            let (before, from) = rest.split_at(at);
            ticks += before.matches('`').count();
            let bare = before.is_empty() && out.ends_with(['\n', ' ']) || out.is_empty() && before.is_empty();
            let bare = bare
                || before.ends_with([' ', '\t', '|', '*', ':'])
                || before.ends_with('(') && !before.ends_with("](");
            let end =
                from.find(|c: char| c.is_whitespace() || "<>[]|\"'`*".contains(c)).unwrap_or(from.len());
            let mut url = from[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '_', '~']);
            if url.ends_with(')') && !url.contains('(') {
                url = url.trim_end_matches(')');
            }
            let web = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
            out.push_str(before);
            if bare && ticks % 2 == 0 && web.is_some_and(|host| !host.is_empty()) {
                out.push_str(&format!("<{url}>"));
                rest = &from[url.len()..];
            } else {
                out.push_str("http");
                rest = &from[4..];
            }
        }
        out.push_str(rest);
    }
    out.into()
}

pub fn parse(source: &str) -> Vec<Block> {
    let source = &autolink(source);
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut w = Writer::default();
    let mut code: Option<(String, String)> = None;
    let mut table: Vec<(bool, Vec<String>)> = Vec::new();
    let mut in_table = false;

    for event in Parser::new_ext(source, options) {
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {}
                Tag::Heading { .. } => w.flush(),
                Tag::BlockQuote(_) => {
                    w.flush();
                    w.quotes += 1;
                }
                Tag::CodeBlock(kind) => {
                    w.flush();
                    let lang = match kind {
                        CodeBlockKind::Fenced(info) => {
                            info.split([' ', ',', '{']).next().unwrap_or("").to_lowercase()
                        }
                        CodeBlockKind::Indented => String::new(),
                    };
                    code = Some((lang, String::new()));
                }
                Tag::List(start) => {
                    w.flush();
                    w.lists.push(start);
                }
                Tag::Item => {
                    w.flush();
                    w.marker = Some(match w.lists.last_mut() {
                        Some(Some(n)) => {
                            *n += 1;
                            format!("{}.", *n - 1)
                        }
                        _ => "•".to_string(),
                    });
                }
                Tag::Table(_) => {
                    w.flush();
                    in_table = true;
                }
                Tag::TableHead => table.push((true, Vec::new())),
                Tag::TableRow => table.push((false, Vec::new())),
                Tag::Emphasis => w.inline.push('*'),
                Tag::Strong => w.inline.push_str("**"),
                Tag::Strikethrough => w.inline.push_str("~~"),
                Tag::Link { dest_url, .. } => {
                    w.inline.push('[');
                    w.links.push(dest_url.to_string());
                }
                Tag::Image { dest_url, .. } => {
                    w.inline.push('[');
                    w.links.push(dest_url.to_string());
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph => w.flush(),
                TagEnd::Heading(level) => {
                    let text = std::mem::take(&mut w.inline).trim().to_string();
                    let level = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        _ => 3,
                    };
                    if !text.is_empty() {
                        w.blocks.push(Block::Heading(level, text));
                    }
                }
                TagEnd::BlockQuote(_) => {
                    w.flush();
                    w.quotes = w.quotes.saturating_sub(1);
                }
                TagEnd::CodeBlock => {
                    if let Some((lang, text)) = code.take() {
                        let text = text.trim_end_matches('\n').to_string();
                        let charts =
                            CHARTS.contains(&lang.as_str()).then(|| Chart::from_block(&text)).flatten();
                        if let Some(charts) = charts {
                            w.blocks.extend(charts.into_iter().map(|chart| Block::Chart(chart, false)));
                            continue;
                        }
                        let document =
                            matches!(lang.as_str(), "markdown" | "md") && text.lines().count() >= DOCUMENT;
                        w.blocks.push(if document || ARTIFACTS.contains(&lang.as_str()) {
                            Block::Artifact { lang, text }
                        } else {
                            Block::Code { lang, text }
                        });
                    }
                }
                TagEnd::Item => {
                    w.flush();
                    w.marker = None;
                }
                TagEnd::List(_) => {
                    w.flush();
                    w.lists.pop();
                }
                TagEnd::TableCell => {
                    let cell = std::mem::take(&mut w.inline).trim().to_string();
                    if let Some((_, cells)) = table.last_mut() {
                        cells.push(cell);
                    }
                }
                TagEnd::Table => {
                    in_table = false;
                    push_table(&mut w.blocks, std::mem::take(&mut table));
                }
                TagEnd::Emphasis => w.inline.push('*'),
                TagEnd::Strong => w.inline.push_str("**"),
                TagEnd::Strikethrough => w.inline.push_str("~~"),
                TagEnd::Link | TagEnd::Image => {
                    let url = w.links.pop().unwrap_or_default();
                    let url: String = url
                        .chars()
                        .filter(|c| !c.is_whitespace() && !c.is_control() && !matches!(c, '<' | '>' | '\\'))
                        .collect();
                    w.inline.push_str(&format!("](<{url}>)"));
                }
                _ => {}
            },
            Event::Text(text) => match &mut code {
                Some((_, body)) => body.push_str(&text),
                None => escape(&text, &mut w.inline),
            },
            Event::Code(text) => code_span(&text, &mut w.inline),
            Event::Html(text) | Event::InlineHtml(text) => {
                if matches!(text.trim(), "<br>" | "<br/>" | "<br />") {
                    w.inline.push(' ');
                } else {
                    escape(&text, &mut w.inline);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                w.inline.push_str(if in_table { " " } else { "\\\n" });
            }
            Event::Rule => {
                w.flush();
                w.blocks.push(Block::Rule);
            }
            Event::TaskListMarker(done) => {
                w.marker = Some(if done { "x" } else { "o" }.to_string());
            }
            _ => {}
        }
    }
    w.flush();
    w.blocks
}

/// Column widths follow the content, bounded so one long cell cannot starve the rest.
fn push_table(blocks: &mut Vec<Block>, rows: Vec<(bool, Vec<String>)>) {
    let columns = rows.iter().map(|(_, cells)| cells.len()).max().unwrap_or(0);
    if columns == 0 {
        return;
    }
    let mut widths = vec![6.0f32; columns];
    for (_, cells) in &rows {
        for (width, cell) in widths.iter_mut().zip(cells) {
            *width = width.max((unicode_width::UnicodeWidthStr::width(cell.as_str()) as f32).min(42.0));
        }
    }
    let total: f32 = widths.iter().sum();
    let cells: Vec<Vec<String>> =
        rows.iter().map(|(_, cells)| cells.iter().map(|cell| plain(cell)).collect()).collect();
    let chart = Chart::from_table(&cells);
    for (header, mut cells) in rows {
        cells.resize(columns, String::new());
        let cells = cells.into_iter().zip(&widths).map(|(cell, width)| (cell, width / total)).collect();
        blocks.push(Block::TableRow { header, cells });
    }
    blocks.extend(chart.map(|chart| Block::Chart(chart, true)));
}

/// A whole message as one text, for a bubble that is selected as a unit. `None`
/// when Markdown would lose something, such as the lines of pasted HTML.
pub fn bubble(source: &str) -> Option<String> {
    const BREAK: &str = "\\\n";
    if Parser::new(source).any(|event| matches!(event, Event::Html(_))) {
        return None;
    }
    let mut out = String::new();
    let mut last = 0;
    for block in parse(source) {
        // Lines of the same kind stay together, and a list follows its introduction.
        let (kind, text) = match block {
            Block::Text(text) => (1, text),
            Block::Heading(_, text) => (2, format!("**{text}**")),
            Block::Item { depth, marker, text } => {
                let mut item = "\u{a0}".repeat(usize::from(depth) * 4);
                let marker = match marker.as_str() {
                    "x" => "[x]",
                    "o" => "[ ]",
                    other => other,
                };
                escape(marker, &mut item);
                (3, format!("{item} {text}"))
            }
            Block::Quote(text) => {
                (4, text.split(BREAK).map(|line| format!("| {line}")).collect::<Vec<_>>().join(BREAK))
            }
            Block::Code { text, .. } | Block::Artifact { text, .. } => {
                use unicode_width::UnicodeWidthStr;
                let text = text.replace('\t', "    ").replace(' ', "\u{a0}");
                // Filled up to one width, so the lines look like one block.
                let widest = text.lines().map(UnicodeWidthStr::width).max().unwrap_or(0).min(60);
                let lines = text.lines().map(|line| {
                    let mut out = String::new();
                    let fill = "\u{a0}".repeat(widest.saturating_sub(line.width()));
                    code_span(&format!("{line}{fill}"), &mut out);
                    out
                });
                (5, lines.collect::<Vec<_>>().join(BREAK))
            }
            Block::TableRow { header, cells } => {
                let cells = cells.into_iter().map(|(cell, _)| match header && !cell.is_empty() {
                    true => format!("**{cell}**"),
                    false => cell,
                });
                (6, cells.collect::<Vec<_>>().join(" | "))
            }
            Block::Chart(_, true) => continue,
            Block::Chart(_, false) => return None,
            Block::Rule => (7, "———".into()),
        };
        if last != 0 {
            let tight = matches!((last, kind), (1 | 2, 3) | (3, 3) | (6, 6));
            out.push_str(if tight { BREAK } else { "\\\n\\\n" });
        }
        out.push_str(&text);
        last = kind;
    }
    (!out.is_empty()).then_some(out)
}

/// Web pages a reply points to, outside of code: at most three, each once.
pub fn links(source: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for event in Parser::new(&autolink(source)) {
        let Event::Start(Tag::Link { dest_url: url, .. }) = event else { continue };
        let valid =
            url::Url::parse(&url).is_ok_and(|url| url.scheme() == "https" && url.host_str().is_some());
        if valid && out.len() < 3 && !out.iter().any(|old| *old == *url) {
            out.push(url.to_string());
        }
    }
    out
}

/// The text a reader sees for a block's inline Markdown.
pub fn plain(markdown: &str) -> String {
    use pulldown_cmark::{Event, Parser};
    let mut out = String::new();
    for event in Parser::new(markdown) {
        match event {
            Event::Text(text) | Event::Code(text) | Event::InlineHtml(text) | Event::Html(text) => {
                out.push_str(&text)
            }
            Event::SoftBreak | Event::HardBreak => out.push('\n'),
            _ => {}
        }
    }
    out
}

/// The text without its colour tags.
#[cfg(test)]
pub fn shown(markdown: &str) -> String {
    let mut out = String::new();
    for event in Parser::new(markdown) {
        match event {
            Event::Text(text) => out.push_str(&text),
            Event::SoftBreak | Event::HardBreak => out.push('\n'),
            Event::InlineHtml(tag) if tag.starts_with("<font") || tag.starts_with("</font") => {}
            Event::Start(Tag::Paragraph) | Event::End(TagEnd::Paragraph) => {}
            other => panic!("read as markup: {other:?}"),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every inline run must be accepted by Slint's own parser.
    fn assert_renderable(blocks: &[Block]) {
        for block in blocks {
            let texts: Vec<&String> = match block {
                Block::Text(t) | Block::Heading(_, t) | Block::Quote(t) | Block::Item { text: t, .. } => {
                    vec![t]
                }
                Block::TableRow { cells, .. } => cells.iter().map(|c| &c.0).collect(),
                _ => vec![],
            };
            for text in texts {
                if let Err(error) = slint::StyledText::from_markdown(text) {
                    panic!("{text:?}: {error}");
                }
            }
        }
    }

    #[test]
    fn blocks_are_split_in_order() {
        let blocks = parse(
            "# Judul\n\nHalo **dunia** `a<b>` (づ￣ ³￣)づ♡\n\n1. satu\n2. dua\n   - anak\n\n- [x] beres\n\n> kutip\n\n```rust\nfn main() {}\n```\n\n---\n\n| A | B |\n|---|---|\n| x | **y** |\n\n```html-preview\n<b>hi</b>\n```",
        );
        assert_renderable(&blocks);
        assert_eq!(blocks[0], Block::Heading(1, "Judul".into()));
        assert!(matches!(&blocks[1], Block::Text(t) if t.contains("**dunia** `a<b>`")));
        assert_eq!(blocks[2], Block::Item { depth: 0, marker: "1.".into(), text: "satu".into() });
        assert_eq!(blocks[4], Block::Item { depth: 1, marker: "•".into(), text: "anak".into() });
        assert_eq!(blocks[5], Block::Item { depth: 0, marker: "x".into(), text: "beres".into() });
        assert_eq!(blocks[6], Block::Quote("kutip".into()));
        assert_eq!(blocks[7], Block::Code { lang: "rust".into(), text: "fn main() {}".into() });
        assert_eq!(blocks[8], Block::Rule);
        assert!(matches!(&blocks[9], Block::TableRow { header: true, cells } if cells.len() == 2));
        assert!(matches!(&blocks[11], Block::Artifact { lang, .. } if lang == "html-preview"));
    }

    #[test]
    fn hostile_or_half_streamed_input_still_renders() {
        for source in [
            "<script>alert(1)</script> <u>open",
            "**belum selesai",
            "[link](https://a.b/c_d?e=1&f=(x)) dan ![gambar](x y.png)",
            "``a`b`` \u{E541} {} \\ $5 & &amp; #1 1. x",
            "| a |\n|--",
            "```js\nlet x",
            "* \n* **a** *b* ~~c~~\nbaris dua",
            "**[tebal](u)** ***semua***",
            "<br> <font color=\"zzz\">x</font>",
            "a**b**c *d*e_f_g",
        ] {
            assert_renderable(&parse(source));
        }
        assert!(matches!(&parse("```js\nlet x")[0], Block::Code { text, .. } if text == "let x"));
    }

    #[test]
    fn pages_are_found_outside_of_code() {
        let source = "Lihat https://a.id/x_y?z=1. dan [b](https://b.id) `https://kode.id`\n\n```\nhttps://blok.id\n```\n\nhttps://a.id/x_y?z=1 http://c.id";
        assert_eq!(links(source), ["https://a.id/x_y?z=1", "https://b.id"]);
        let linked = "(https://a.id/b), **https://c.id/** a@http.id ![x](https://d.id) | https://e.id/w_(x) |\nhttps://f.id";
        assert_eq!(
            autolink(linked),
            "(<https://a.id/b>), **<https://c.id/>** a@http.id ![x](https://d.id) | <https://e.id/w_(x)> |\n<https://f.id>"
        );
        assert_renderable(&parse(linked));
    }

    #[test]
    fn numbers_in_a_table_offer_a_chart() {
        let blocks = parse("| App | RAM |\n|---|---|\n| A | **1** |\n| B | 2 |\n| C | 3 |");
        assert!(matches!(blocks.last(), Some(Block::Chart(_, true))));
        let blocks = parse(
            "```hermes-ui\n{\"type\":\"chart\",\"labels\":[\"a\",\"b\"],\"series\":[{\"values\":[1,2]}]}\n```",
        );
        assert!(matches!(&blocks[..], [Block::Chart(_, false)]));
    }

    #[test]
    fn plain_text_drops_the_markup() {
        assert_eq!(
            plain("**tebal** `kode` dan [tautan](https://a.id) &amp; 1 < 2"),
            "tebal kode dan tautan & 1 < 2"
        );
    }

    #[test]
    fn a_bubble_keeps_every_line() {
        let shown = |source: &str| {
            let text = slint::StyledText::from_markdown(&bubble(source).unwrap()).unwrap();
            i_slint_core::styled_text::get_raw_text(&text).replace('\u{a0}', " ")
        };
        assert_eq!(shown("- satu\n- **dua**\n  - anak"), "• satu\n• dua\n    • anak");
        assert_eq!(shown("halo\nbaris *dua*\n\nakhir_x"), "halo\nbaris dua\n\nakhir_x");
        assert_eq!(shown("coba:\n1. a\n2. b\n\n> kutip"), "coba:\n1. a\n2. b\n\n| kutip");
        assert_eq!(shown("```rust\nif x {\n  y\n}\n```"), "if x {\n  y   \n}     ");
        assert_eq!(bubble("<div>\n  a\n</div>"), None);
    }
}
