//! Split a reply into blocks the UI can lay out.
//!
//! Slint's `StyledText` parses inline Markdown only, so block structure
//! (headings, lists, tables, code) is resolved here and every inline run is
//! re-emitted as escaped Markdown that its parser always accepts.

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
    Rule,
}

const ARTIFACTS: [&str; 4] = ["html-preview", "widget", "html", "svg"];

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

pub fn parse(source: &str) -> Vec<Block> {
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
                        w.blocks.push(if ARTIFACTS.contains(&lang.as_str()) {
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
                w.marker = Some(if done { "✓" } else { "○" }.to_string());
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
    for (header, mut cells) in rows {
        cells.resize(columns, String::new());
        let cells = cells.into_iter().zip(&widths).map(|(cell, width)| (cell, width / total)).collect();
        blocks.push(Block::TableRow { header, cells });
    }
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
        assert_eq!(blocks[5], Block::Item { depth: 0, marker: "✓".into(), text: "beres".into() });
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
    fn plain_text_drops_the_markup() {
        assert_eq!(
            plain("**tebal** `kode` dan [tautan](https://a.id) &amp; 1 < 2"),
            "tebal kode dan tautan & 1 < 2"
        );
    }
}
