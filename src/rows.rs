//! Turn messages into list rows, one per block, so the list can recycle them.

use std::{
    cell::OnceCell,
    collections::{HashMap, VecDeque},
    rc::Rc,
    sync::Arc,
};

use slint::{Model, ModelRc, SharedString, StyledText, VecModel};

use crate::{
    agents::{self, Agent, Child, LiveAgent},
    artifact::{self, Kind},
    client::Session,
    code,
    markdown::{self, Block},
    media, notice,
    transcript::{
        Detail, Media, Message, Role, Thought, Tool, now, split_media, todos_of, tool_details, tool_diff,
        tool_exit, tool_family, tool_label, tool_summary,
    },
    ui::{Cell, MediaState, Row, RowItem, RowKind},
};

fn row(kind: RowKind) -> Row {
    Row {
        kind,
        styled: StyledText::default(),
        text: SharedString::default(),
        label: SharedString::default(),
        depth: 0,
        flag: false,
        cells: ModelRc::default(),
        picture: slint::Image::default(),
        state: MediaState::Idle,
        badge: SharedString::default(),
        id: SharedString::default(),
        key: SharedString::default(),
        note: SharedString::default(),
        open: false,
        added: 0,
        removed: 0,
        items: ModelRc::default(),
        marks: ModelRc::default(),
        inside: false,
        bubble: 0,
    }
}

/// Short file kind for a card, such as "TXT".
pub fn badge(name: &str) -> SharedString {
    let kind = name.rsplit_once('.').map(|(_, kind)| kind).filter(|k| !k.is_empty() && k.len() <= 4);
    kind.map(str::to_uppercase).unwrap_or_else(|| "FILE".into()).into()
}

/// Links to a chat open inside the app.
pub const CHAT_LINK: &str = "icyteru-session:";

fn chat_title(id: &str, sessions: &[Session]) -> String {
    sessions.iter().find(|s| s.id == id).map(|s| s.title.clone()).unwrap_or_else(|| "Another chat".into())
}

/// Splits at the next `@session:profile/id` outside of code.
fn next_mention(text: &str) -> Option<(&str, &str, &str)> {
    const TAG: &str = "@session:";
    let mut from = 0;
    while let Some(found) = text[from..].find(TAG) {
        let start = from + found;
        let rest = &text[start + TAG.len()..];
        let part = |c: char| c.is_ascii_alphanumeric() || "-_./:".contains(c);
        let length = rest.find(|c| !part(c)).unwrap_or(rest.len());
        let target = rest[..length].trim_end_matches(['.', ':', '/']);
        let quoted = text[..start].ends_with(|c: char| c == '`' || c.is_alphanumeric());
        let whole = target.split_once('/').is_some_and(|(profile, id)| !profile.is_empty() && !id.is_empty());
        if whole && !quoted {
            return Some((&text[..start], target, &rest[target.len()..]));
        }
        from = start + TAG.len();
    }
    None
}

/// Show mentioned chats as links carrying their titles.
fn link_mentions(text: &str, sessions: &[Session]) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some((before, target, after)) = next_mention(rest) {
        let id = target.split_once('/').map(|(_, id)| id).unwrap_or(target);
        let title: String = chat_title(id, sessions).chars().filter(|c| !"[]<>\\`*_".contains(*c)).collect();
        out.push_str(&format!("{before}[{title}](<{CHAT_LINK}{target}>)"));
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Thumbnails kept decoded; older ones load again when scrolled back to.
const PICTURES: usize = 30;

fn media_row(file: &Media, own: bool) -> Row {
    Row {
        text: file.path.as_str().into(),
        label: file.name.as_str().into(),
        flag: file.image,
        depth: own.into(),
        badge: if media::is_playable(&file.name) { "play".into() } else { badge(&file.name) },
        ..row(RowKind::Media)
    }
}

pub fn time_label(seconds: f64) -> SharedString {
    use chrono::{Datelike, Local, TimeZone};
    let Some(at) = Local.timestamp_opt(seconds as i64, 0).single().filter(|_| seconds > 0.0) else {
        return SharedString::default();
    };
    let year = if at.year() == Local::now().year() { "" } else { " %Y" };
    at.format(&format!("%-d %b{year} at %H:%M")).to_string().into()
}

fn styled(markdown: &str) -> StyledText {
    StyledText::from_markdown(markdown).unwrap_or_else(|_| StyledText::from_plain_text(markdown))
}

fn block_row(block: Block) -> Row {
    match block {
        Block::Text(text) => {
            Row { styled: styled(&text), text: markdown::plain(&text).into(), ..row(RowKind::Text) }
        }
        Block::Heading(level, text) => Row {
            text: markdown::plain(&text).into(),
            styled: styled(&format!("**{text}**")),
            depth: level.into(),
            ..row(RowKind::Heading)
        },
        Block::Item { depth, marker, text } => Row {
            text: markdown::plain(&text).into(),
            styled: styled(&text),
            label: marker.into(),
            depth: depth.into(),
            ..row(RowKind::Item)
        },
        Block::Quote(text) => {
            Row { styled: styled(&text), text: markdown::plain(&text).into(), ..row(RowKind::Quote) }
        }
        Block::Code { lang, text } => Row {
            styled: code::styled(&text, &lang),
            text: text.into(),
            label: lang.into(),
            ..row(RowKind::Code)
        },
        Block::Artifact { lang, text } => {
            let kind = Kind::of(&lang);
            let title = artifact::title(kind, &text).unwrap_or_else(|| kind.name().into());
            // A drawing needs no browser.
            let picture = (lang == "svg" && text.len() < 200_000)
                .then(|| slint::Image::load_from_svg_data(text.as_bytes()).ok())
                .flatten()
                .unwrap_or_default();
            Row {
                label: title.into(),
                note: kind.name().into(),
                badge: lang.into(),
                text: text.into(),
                picture,
                ..row(RowKind::Artifact)
            }
        }
        Block::TableRow { header, cells } => {
            let text = cells.iter().map(|(text, _)| markdown::plain(text)).collect::<Vec<_>>().join("\t");
            let cells: Vec<Cell> =
                cells.into_iter().map(|(text, weight)| Cell { text: styled(&text), weight }).collect();
            Row {
                flag: header,
                text: text.into(),
                cells: Rc::new(VecModel::from(cells)).into(),
                ..row(RowKind::Table)
            }
        }
        Block::Chart(chart, folded) => Row {
            label: chart.title.as_str().into(),
            flag: folded,
            open: !folded,
            marks: ModelRc::from(Rc::new(VecModel::from(chart.marks()))),
            ..row(RowKind::Chart)
        },
        Block::Rule => row(RowKind::Rule),
    }
}

/// A message of the user outside of the chat, and its time.
pub fn own(text: &str, time: SharedString) -> impl Iterator<Item = Row> {
    let words = Row { styled: bubble(text, &[]), text: text.into(), ..row(RowKind::User) };
    [words, Row { label: time, ..row(RowKind::Time) }].into_iter()
}

/// A text on its own, outside of the chat.
pub fn document(source: &str) -> Vec<Row> {
    markdown::parse(source).into_iter().map(block_row).collect()
}

/// Cards for the links in a text.
pub fn linked(source: &str) -> impl Iterator<Item = Row> {
    markdown::links(source).into_iter().map(|link| link_row(&link))
}

/// Plain words set apart from the text below them.
pub fn quoted(words: &str) -> Option<Row> {
    let styled = StyledText::from_plain_text(words);
    (!words.is_empty()).then(|| Row { styled, text: words.into(), ..row(RowKind::Quote) })
}

/// A page a reply points to. Its picture is a thumbnail for a video, the site's
/// icon for anything else.
fn link_row(link: &str) -> Row {
    let url = url::Url::parse(link).ok();
    let host =
        url.as_ref().and_then(|url| url.host_str()).unwrap_or("").trim_start_matches("www.").to_string();
    let path = url.as_ref().map(|url| match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_string(),
    });
    let video = url.as_ref().and_then(|url| {
        let first = url.path().trim_matches('/').to_string();
        let id = match (host.as_str(), first.split_once('/')) {
            ("youtu.be", None) => first,
            ("youtube.com" | "m.youtube.com", None) if first == "watch" => {
                url.query_pairs().find(|(key, _)| key == "v").map(|(_, id)| id.into_owned())?
            }
            ("youtube.com" | "m.youtube.com", Some(("shorts" | "live" | "embed", id))) => id.to_string(),
            _ => return None,
        };
        let valid = id.len() == 11 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        valid.then(|| format!("{}{id}/hqdefault.jpg", media::VIDEO_THUMBS))
    });
    Row {
        text: link.into(),
        label: if video.is_some() { "YouTube".into() } else { host.as_str().into() },
        note: path.filter(|path| path != "/").unwrap_or_default().into(),
        flag: video.is_some(),
        key: video.unwrap_or_else(|| format!("{}{host}", media::SITE_ICONS)).into(),
        ..row(RowKind::Link)
    }
}

/// What a message contributes, in order. Calls and thoughts of neighbouring
/// messages are gathered into one group later.
enum Piece {
    Shown(Vec<Row>),
    Thought(usize),
    Tool(usize),
    /// Its card, and the rows under it once they were needed.
    Notice(Box<Row>, OnceCell<Vec<Row>>),
    /// Buttons and time under a reply; shown once its turn is over.
    Footer(Box<Row>),
}

fn bubble(text: &str, sessions: &[Session]) -> StyledText {
    markdown::bubble(&link_mentions(text, sessions))
        .and_then(|text| StyledText::from_markdown(&text).ok())
        .unwrap_or_else(|| StyledText::from_plain_text(text))
}

fn pieces(message: &Message, sessions: &[Session]) -> Vec<Piece> {
    let mut out = Vec::new();
    if let Some(notice) = &message.notice {
        let kind = match notice.kind {
            notice::Kind::Task => "task",
            notice::Kind::Team => "team",
            notice::Kind::Job => "job",
            notice::Kind::Thread => "thread",
            notice::Kind::Note => "note",
        };
        let card = Row {
            label: notice.title.as_str().into(),
            // The card shows one line of it.
            text: notice.about.chars().take(200).collect::<String>().into(),
            note: time_label(message.timestamp),
            badge: kind.into(),
            flag: notice.failed,
            open: notice.open,
            // Its place in the chat changes when older messages load.
            key: format!("notice:{}:{}", message.timestamp, notice.title).into(),
            ..row(RowKind::Notice)
        };
        out.push(Piece::Notice(Box::new(card), OnceCell::new()));
    } else if message.role == Role::User {
        let mut rows = Vec::new();
        let (mut text, mut mentions) = (message.text.as_str(), Vec::new());
        while let Some(("", target, after)) = next_mention(text) {
            let id = target.split_once('/').map(|(_, id)| id).unwrap_or(target);
            mentions.push(Row {
                label: chat_title(id, sessions).into(),
                text: format!("{CHAT_LINK}{target}").into(),
                ..row(RowKind::Mention)
            });
            text = after.trim_start();
        }
        if !text.is_empty() {
            let styled = bubble(text, sessions);
            let (note, flag) = match &message.reply {
                Some(reply) => {
                    let words = reply.excerpt.split_whitespace().take(60).collect::<Vec<_>>().join(" ");
                    (words.into(), reply.from_user)
                }
                None => Default::default(),
            };
            rows.push(Row { styled, note, flag, text: text.into(), ..row(RowKind::User) });
        }
        rows.extend(mentions);
        rows.extend(message.media.iter().map(|media| media_row(media, true)));
        let label = time_label(message.timestamp);
        if !label.is_empty() {
            rows.push(Row { label, ..row(RowKind::Time) });
        }
        out.push(Piece::Shown(rows));
    } else {
        // Calls sit at the point of the text where they happened.
        let mut from = 0;
        let mut prose = |until: usize, last: bool, out: &mut Vec<Piece>| {
            let at = message.text.floor_char_boundary(until).max(from);
            let (text, media) = split_media(&message.text[from..at], last && message.pending);
            from = at;
            let blocks = markdown::parse(&link_mentions(&text, sessions)).into_iter().map(block_row);
            // A half-written address would point nowhere.
            let links = if message.pending { vec![] } else { markdown::links(&text) };
            let rows: Vec<Row> = blocks
                .chain(links.iter().map(|link| link_row(link)))
                .chain(media.iter().map(|media| media_row(media, false)))
                .collect();
            if !rows.is_empty() {
                out.push(Piece::Shown(rows));
            }
        };
        for index in 0..=message.tools.len() {
            for (which, thought) in message.thoughts.iter().enumerate().filter(|(_, t)| t.after == index) {
                prose(thought.at, false, &mut out);
                out.push(Piece::Thought(which));
            }
            if let Some(tool) = message.tools.get(index) {
                prose(tool.at, false, &mut out);
                out.push(Piece::Tool(index));
            }
        }
        prose(message.text.len(), true, &mut out);
        if !message.pending && !message.text.trim().is_empty() {
            out.push(Piece::Footer(Box::new(Row {
                text: message.text.as_str().into(),
                label: message.id.as_str().into(),
                id: message.id.as_str().into(),
                styled: StyledText::from_plain_text(&time_label(message.timestamp)),
                ..row(RowKind::Copy)
            })));
        }
    }
    if !message.error.is_empty() {
        let error = Row { text: message.error.as_str().into(), ..row(RowKind::Error) };
        out.push(Piece::Shown(vec![error]));
    }
    let mut charts = 0;
    for piece in &mut out {
        if let Piece::Shown(rows) = piece {
            for row in rows.iter_mut() {
                row.id = message.id.as_str().into();
                if row.kind == RowKind::Chart {
                    charts += 1;
                    row.key = format!("chart:{}:{charts}", message.id).into();
                }
            }
        }
    }
    out
}

pub fn duration(seconds: f64) -> String {
    match seconds.max(0.0).round() as u64 {
        1 => "1 sec".into(),
        s @ 0..60 => format!("{s} secs"),
        s => format!("{}m {}s", s / 60, s % 60),
    }
}

/// Lines of a call's input or output shown before it is opened fully.
const FOLDED: usize = 14;

fn detail_row(label: &str, detail: Detail, key: String, open: &HashMap<String, bool>) -> Row {
    let count = detail.text.lines().count();
    let long = count > FOLDED + 4;
    let open = open.get(&key).copied().unwrap_or(false);
    let end = detail.text.match_indices('\n').nth(FOLDED - 1).map_or(detail.text.len(), |(at, _)| at);
    let shown = if long && !open { &detail.text[..end] } else { &detail.text };
    Row {
        label: label.into(),
        styled: code::styled(shown, &detail.lang),
        note: match (long, open) {
            (false, _) => SharedString::default(),
            (true, true) => "Show less".into(),
            (true, false) => format!("Show all {count} lines").into(),
        },
        text: detail.text.into(),
        depth: 1,
        key: key.into(),
        open,
        ..row(RowKind::Code)
    }
}

enum Act<'a> {
    Thought(&'a Thought),
    Tool(&'a Tool),
}

/// Consecutive calls and thoughts, folded behind one line.
#[derive(Default)]
struct Group<'a> {
    acts: Vec<Act<'a>>,
}

impl Act<'_> {
    /// Stays the same when a finished turn is read again from the gateway.
    fn key(&self) -> String {
        match self {
            Act::Tool(tool) => tool.id.clone(),
            Act::Thought(thought) => thought.text.trim_start().chars().take(48).collect(),
        }
    }
}

impl Group<'_> {
    fn summary(&self, live: bool) -> String {
        let tools: Vec<&Tool> = self
            .acts
            .iter()
            .filter_map(|act| if let Act::Tool(tool) = act { Some(*tool) } else { None })
            .collect();
        if tools.is_empty() {
            return "Thought process".into();
        }
        let noun = if tools.len() == 1 { "tool" } else { "tools" };
        let first = tools.iter().map(|t| t.started).filter(|t| *t > 0.0).fold(f64::INFINITY, f64::min);
        if first.is_infinite() {
            return format!("{} {noun}", tools.len());
        }
        let last =
            if live { now() } else { tools.iter().map(|t| t.finished.max(t.started)).fold(first, f64::max) };
        let verb = if live { "Working" } else { "Worked" };
        format!("{verb} for {} · {} {noun}", duration(last - first), tools.len())
    }

    fn rows(&self, live: bool, open: &HashMap<String, bool>, out: &mut Vec<Row>) {
        let all = open;
        let thinks = self.acts.iter().any(|act| matches!(act, Act::Thought(_)));
        let running = live || self.acts.iter().any(|act| matches!(act, Act::Tool(tool) if tool.running));
        let mut keys = self.acts.iter().map(|act| format!("group:{}", act.key()));
        // Reasoning that was only stored, not streamed, puts another act in front later.
        let chosen = keys.clone().find_map(|key| open.get(&key).copied());
        let key = keys.next().unwrap_or_default();
        // Follows the work while it happens and folds itself afterwards, until told otherwise.
        let shown = chosen.unwrap_or(live && thinks);
        out.push(Row {
            label: self.summary(running).into(),
            key: key.into(),
            flag: running,
            open: shown,
            ..row(RowKind::Group)
        });
        if !shown {
            return;
        }
        for (index, act) in self.acts.iter().enumerate() {
            match act {
                Act::Thought(thought) => {
                    let current = live && index + 1 == self.acts.len();
                    let key = format!("thought:{}", act.key());
                    let open = open.get(&key).copied().unwrap_or(current);
                    let text = thought.text.trim();
                    out.push(Row {
                        label: if current { "Thinking" } else { "Thought" }.into(),
                        styled: if open { StyledText::from_plain_text(text) } else { StyledText::default() },
                        // Folded, only two lines show; there is no need to lay out the rest.
                        note: text.split_whitespace().take(80).collect::<Vec<_>>().join(" ").into(),
                        text: text.into(),
                        key: key.into(),
                        open,
                        ..row(RowKind::Thought)
                    });
                }
                Act::Tool(tool) => {
                    let key = format!("tool:{}", act.key());
                    let open = open.get(&key).copied().unwrap_or(false);
                    let took = tool.finished - tool.started;
                    let (added, removed) = tool_diff(tool);
                    out.push(Row {
                        label: tool_label(&tool.name).into(),
                        text: tool_summary(tool).into(),
                        badge: tool_family(&tool.name).into(),
                        note: match tool.running {
                            true => "Running".into(),
                            false if tool.started > 0.0 && took >= 1.0 => duration(took).into(),
                            false => SharedString::default(),
                        },
                        key: key.into(),
                        flag: tool.running,
                        open,
                        added,
                        removed,
                        ..row(RowKind::Tool)
                    });
                    if open {
                        let (input, output) = tool_details(tool);
                        for (label, detail) in [("Input", input), ("Output", output)] {
                            if !detail.text.is_empty() {
                                let mut row = detail_row(label, detail, format!("{label}:{}", tool.id), all);
                                let exit = tool_exit(tool).filter(|_| label == "Output");
                                row.badge =
                                    exit.map(|code| format!("exit {code}")).unwrap_or_default().into();
                                out.push(row);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// How replies are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub bubbles: bool,
    pub plain: bool,
}

/// Names a reply by its words: ids change when a chat is read again.
pub fn reaction_key(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.trim()).iter().take(12).map(|byte| format!("{byte:02x}")).collect()
}

/// The day a message was written, for the line above it.
fn day_label(at: chrono::NaiveDate, today: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    match (today - at).num_days() {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        2..7 => at.format("%A").to_string(),
        _ if at.year() == today.year() => at.format("%A, %-d %B").to_string(),
        _ => at.format("%-d %B %Y").to_string(),
    }
}

/// Words only: no headings, bold or links that hide where they go.
fn plain(row: Row) -> Row {
    match row.kind {
        RowKind::Text | RowKind::Quote | RowKind::Item => {
            Row { styled: StyledText::from_plain_text(&row.text), ..row }
        }
        RowKind::Heading => {
            Row { styled: StyledText::from_plain_text(&row.text), kind: RowKind::Text, depth: 0, ..row }
        }
        RowKind::Table => {
            let words = row.text.split('\t').map(StyledText::from_plain_text);
            let cells: Vec<Cell> =
                row.cells.iter().zip(words).map(|(cell, text)| Cell { text, ..cell }).collect();
            Row { cells: Rc::new(VecModel::from(cells)).into(), ..row }
        }
        _ => row,
    }
}

/// Marks which rows make up a bubble: 1 its top, 2 its middle, 3 its end, 4 all of it.
fn wrap(rows: &mut [Row]) {
    let within = |row: &Row| {
        !row.inside
            && matches!(
                row.kind,
                RowKind::Text
                    | RowKind::Heading
                    | RowKind::Item
                    | RowKind::Quote
                    | RowKind::Code
                    | RowKind::Table
                    | RowKind::Rule
                    | RowKind::Chart
                    | RowKind::Artifact
                    | RowKind::Link
            )
    };
    for at in 0..rows.len() {
        if within(&rows[at]) {
            let first = at == 0 || !within(&rows[at - 1]);
            let last = rows.get(at + 1).is_none_or(|next| !within(next));
            rows[at].bubble = match (first, last) {
                (true, true) => 4,
                (true, false) => 1,
                (false, true) => 3,
                (false, false) => 2,
            };
        }
    }
}

/// What the rows were last made from, to make them again after a fold.
#[derive(Clone, Default)]
pub struct Source {
    pub messages: Vec<Arc<Message>>,
    pub has_more: bool,
    pub sessions: Arc<Vec<Session>>,
    pub streaming: bool,
    pub thoughts: bool,
    pub links: bool,
    pub look: Look,
    pub reactions: Rc<HashMap<String, String>>,
    /// Steers that wait to be read, below everything else.
    pub steers: Vec<String>,
    /// What Hermes learned after a turn, and when.
    pub reviews: Vec<(f64, String)>,
    pub live: Arc<Vec<LiveAgent>>,
    pub children: Arc<Vec<Child>>,
}

/// Keeps the visible model in step with the transcript, touching only rows
/// that changed. Unchanged messages are recognised by pointer.
pub struct Rows {
    pub model: Rc<VecModel<Row>>,
    cache: HashMap<*const Message, (Arc<Message>, Vec<Piece>)>,
    pictures: VecDeque<(SharedString, slint::Image)>,
    /// Groups, calls and thoughts that were folded or unfolded by hand.
    open: HashMap<String, bool>,
    source: Source,
    /// Lists inside rows, updated in place.
    lists: HashMap<String, Rc<VecModel<RowItem>>>,
    /// Every subagent of the chat, oldest first.
    pub agents: Vec<Agent>,
}

impl Default for Rows {
    fn default() -> Self {
        Self {
            model: Rc::new(VecModel::default()),
            cache: HashMap::new(),
            pictures: VecDeque::new(),
            open: HashMap::new(),
            source: Source::default(),
            lists: HashMap::new(),
            agents: vec![],
        }
    }
}

/// Where the picture of a row is loaded from.
fn picture_of(row: &Row) -> Option<&str> {
    match row.kind {
        RowKind::Media => Some(&row.text),
        RowKind::Link => Some(&row.key),
        _ => None,
    }
}

/// The todo list and the subagents of one turn, shown at its end.
fn turn_cards(
    tools: &[&Tool],
    source: &Source,
    open: &HashMap<String, bool>,
    agents: &mut Vec<Agent>,
) -> Vec<(Row, Vec<RowItem>)> {
    let mut out = Vec::new();
    // Named after the first call, so a fold survives the calls that follow.
    let first = |found: &dyn Fn(&Tool) -> bool| {
        tools.iter().find(|tool| found(tool)).map_or("", |tool| tool.id.as_str())
    };
    if let Some(steps) = todos_of(tools) {
        let key = format!("todo:{}", first(&|tool| todos_of(&[tool]).is_some()));
        let card = Row { key: key.into(), ..row(RowKind::Todo) };
        let items = steps.into_iter().map(|step| RowItem {
            id: step.id.into(),
            label: step.text.into(),
            state: step.state,
            depth: step.nested.into(),
            ..RowItem::default()
        });
        out.push((card, items.collect()));
    }
    let team = agents::of_turn(tools, &source.live, &source.children);
    if !team.is_empty() {
        let running = team.iter().filter(|agent| agent.state == agents::RUNNING).count();
        let noun = if team.len() == 1 { "subagent" } else { "subagents" };
        let key = format!("agents:{}", first(&|tool| crate::transcript::is_delegate(&tool.name)));
        let card = Row {
            label: format!("{} {noun}", team.len()).into(),
            note: match running {
                0 => "all finished".into(),
                running => format!("{running} working").into(),
            },
            flag: running > 0,
            open: open.get(&key).copied().unwrap_or(true),
            key: key.into(),
            ..row(RowKind::Agents)
        };
        out.push((card, team.iter().map(agent_item).collect()));
        agents.extend(team);
    }
    out
}

pub fn agent_item(agent: &Agent) -> RowItem {
    RowItem {
        id: agent.id.as_str().into(),
        label: agent.goal.split_whitespace().take(40).collect::<Vec<_>>().join(" ").into(),
        note: match agent.tools {
            0 => agent.note.as_str().into(),
            1 => format!("{}, 1 tool", agent.note).into(),
            count => format!("{}, {count} tools", agent.note).into(),
        },
        detail: agent.model.rsplit('/').next().unwrap_or("").into(),
        time: spent(agent.state, agent.started, agent.seconds),
        state: agent.state,
        ..RowItem::default()
    }
}

/// How long work has taken: up to now while it runs, `seconds` once it is over.
pub fn spent(state: agents::State, started: f64, seconds: f64) -> slint::SharedString {
    let seconds = match state {
        agents::RUNNING if started > 0.0 => now() - started,
        agents::RUNNING => 0.0,
        _ => seconds,
    };
    if seconds >= 1.0 { duration(seconds).into() } else { Default::default() }
}

/// Bring a list up to date line by line, so a click or a hover on it survives.
pub fn sync(model: &VecModel<RowItem>, next: Vec<RowItem>) {
    if model.row_count() != next.len() {
        return model.set_vec(next);
    }
    for (at, item) in next.into_iter().enumerate() {
        if model.row_data(at).as_ref() != Some(&item) {
            model.set_row_data(at, item);
        }
    }
}

impl Rows {
    fn set_media(&mut self, path: &str, state: MediaState, picture: slint::Image) {
        let wanted = |row: &Row| picture_of(row) == Some(path);
        let shown =
            self.cache.values_mut().flat_map(|entry| entry.1.iter_mut()).filter_map(|piece| match piece {
                Piece::Shown(rows) => Some(rows.iter_mut()),
                _ => None,
            });
        for row in shown.flatten().filter(|row| wanted(row)) {
            row.state = state;
            row.picture = picture.clone();
        }
        for (index, mut row) in self.model.iter().enumerate().filter(|(_, row)| wanted(row)) {
            row.state = state;
            row.picture = picture.clone();
            self.model.set_row_data(index, row);
        }
    }

    /// Store a loaded thumbnail, or that there is none to show.
    pub fn show_picture(&mut self, path: &str, picture: Option<slint::Image>) {
        let Some(picture) = picture else {
            return self.set_media(path, MediaState::Failed, slint::Image::default());
        };
        self.set_media(path, MediaState::Ready, picture.clone());
        self.pictures.retain(|(old, _)| old != path);
        self.pictures.push_back((path.into(), picture));
        while self.pictures.len() > PICTURES {
            if let Some((old, _)) = self.pictures.pop_front() {
                self.set_media(&old, MediaState::Idle, slint::Image::default());
            }
        }
    }

    /// Fold or unfold the row with this key. Returns how many rows appeared.
    pub fn toggle(&mut self, key: &str, open: bool) -> usize {
        let before = self.model.row_count();
        self.open.insert(key.to_string(), !open);
        self.refresh();
        self.model.row_count().saturating_sub(before)
    }

    /// The colours of code are part of its text.
    pub fn recolor(&mut self, dark: bool) {
        code::set_dark(dark);
        self.cache.clear();
        self.refresh();
    }

    pub fn keep(&mut self, reactions: Rc<HashMap<String, String>>, reviews: Vec<(f64, String)>) {
        (self.source.reactions, self.source.reviews) = (reactions, reviews);
    }

    pub fn show(&mut self, thoughts: bool, links: bool, look: Look) {
        (self.source.thoughts, self.source.links, self.source.look) = (thoughts, links, look);
        self.refresh();
    }

    /// Make the rows again from the same messages; running times go on.
    pub fn refresh(&mut self) {
        self.update(self.source.clone());
    }

    fn gather(&mut self, source: &Source) -> Vec<Row> {
        let (mut lists, mut team) = (std::mem::take(&mut self.lists), Vec::new());
        let mut kept = HashMap::new();
        let mut cache = HashMap::with_capacity(source.messages.len());
        for message in &source.messages {
            let key = Arc::as_ptr(message);
            // Holding the Arc keeps the address from being reused by another message.
            let entry = self.cache.remove(&key).unwrap_or_else(|| {
                let mut pieces = pieces(message, &source.sessions);
                for piece in &mut pieces {
                    let Piece::Shown(rows) = piece else { continue };
                    for row in rows.iter_mut() {
                        let known =
                            self.pictures.iter().find(|(path, _)| Some(path.as_str()) == picture_of(row));
                        if let Some((_, picture)) = known {
                            row.picture = picture.clone();
                            row.state = MediaState::Ready;
                        }
                    }
                }
                (message.clone(), pieces)
            });
            cache.insert(key, entry);
        }
        self.cache = cache;

        let mut out = Vec::new();
        if source.has_more && !source.messages.is_empty() {
            out.push(row(RowKind::Earlier));
        }
        let last_user = source.messages.iter().rposition(|m| m.role != Role::Assistant);
        // The group the work goes on in: the last one of the running turn.
        let is_act = |piece: &Piece| match piece {
            Piece::Thought(_) => source.thoughts,
            Piece::Tool(_) => true,
            _ => false,
        };
        let mut groups: Vec<(usize, Group)> = Vec::new();
        let mut footer: Option<Row> = None;
        let mut calls: Vec<&Tool> = Vec::new();
        let mut finish = |calls: &mut Vec<&Tool>, out: &mut Vec<Row>| {
            for (mut card, items) in turn_cards(calls, source, &self.open, &mut team) {
                let key = card.key.to_string();
                let list = lists.remove(&key).unwrap_or_default();
                sync(&list, items);
                card.items = ModelRc::from(list.clone());
                kept.insert(key, list);
                out.push(card);
            }
            calls.clear();
        };
        let mut reviews = source.reviews.iter().peekable();
        let learned = |text: &String| Row { text: text.as_str().into(), ..row(RowKind::Review) };
        let mut group: Option<usize> = None;
        let today = chrono::Local::now().date_naive();
        let written = |seconds: f64| {
            let at = chrono::DateTime::from_timestamp(seconds as i64, 0).filter(|_| seconds > 0.0)?;
            Some(at.with_timezone(&chrono::Local).date_naive())
        };
        let (mut day, mut divider) = (None, None);
        for (index, message) in source.messages.iter().enumerate() {
            // Within a turn it would tear its steps apart.
            if (message.role != Role::Assistant || index == 0)
                && let Some(at) = written(message.timestamp)
                && day != Some(at)
            {
                day = Some(at);
                divider = Some(at);
            }
            if message.role != Role::Assistant {
                finish(&mut calls, &mut out);
                out.extend(footer.take());
                while let Some((_, text)) = reviews.next_if(|(at, _)| *at < message.timestamp) {
                    out.push(learned(text));
                }
            }
            if let Some(at) = divider.take() {
                group = None;
                out.push(Row { label: day_label(at, today).into(), ..row(RowKind::Day) });
            }
            calls.extend(&message.tools);
            for piece in &self.cache[&Arc::as_ptr(message)].1 {
                match piece {
                    piece if is_act(piece) => {
                        let act = match piece {
                            Piece::Thought(which) => Act::Thought(&message.thoughts[*which]),
                            Piece::Tool(which) => Act::Tool(&message.tools[*which]),
                            _ => continue,
                        };
                        let current = *group.get_or_insert_with(|| {
                            groups.push((out.len(), Group::default()));
                            groups.len() - 1
                        });
                        groups[current].1.acts.push(act);
                    }
                    Piece::Shown(rows) => {
                        group = None;
                        for row in rows.iter().filter(|row| source.links || row.kind != RowKind::Link) {
                            let open = self.open.get(row.key.as_str()).copied().unwrap_or(row.open);
                            let row = Row { open, ..row.clone() };
                            let plainly = source.look.plain && message.role == Role::Assistant;
                            out.push(if plainly { plain(row) } else { row });
                        }
                    }
                    Piece::Notice(card, inner) => {
                        let open = self.open.get(card.key.as_str()).copied().unwrap_or(card.open);
                        out.push(Row { open, ..card.as_ref().clone() });
                        if open && let Some(notice) = &message.notice {
                            out.extend(
                                inner
                                    .get_or_init(|| {
                                        let rows = document(&notice.body).into_iter();
                                        rows.map(|row| Row { inside: true, ..row }).collect()
                                    })
                                    .iter()
                                    .cloned(),
                            );
                        }
                    }
                    Piece::Footer(row) => {
                        let mark = source
                            .reactions
                            .get(&reaction_key(&row.text))
                            .filter(|_| !source.reactions.is_empty());
                        footer =
                            Some(Row { badge: mark.map_or("", |mark| mark).into(), ..row.as_ref().clone() });
                    }
                    _ => {}
                }
            }
            if message.role != Role::Assistant {
                group = None;
            }
            let over = !source.streaming || last_user.is_some_and(|last| index < last);
            if index + 1 == source.messages.len() {
                finish(&mut calls, &mut out);
                if over {
                    out.extend(footer.take());
                }
            }
        }
        out.extend(reviews.map(|(_, text)| learned(text)));
        let running = groups.len().checked_sub(1).filter(|index| {
            let (at, _) = &groups[*index];
            source.streaming
                && !out[*at..].iter().any(|row| matches!(row.kind, RowKind::User | RowKind::Notice))
        });
        // Put the groups in from the back, so the positions noted before stay right.
        for (index, (at, group)) in groups.iter().enumerate().rev() {
            let mut rows = Vec::new();
            group.rows(running == Some(index), &self.open, &mut rows);
            out.splice(*at..*at, rows);
        }
        if source.look.bubbles {
            wrap(&mut out);
        }
        for text in &source.steers {
            let styled = bubble(text, &source.sessions);
            out.push(Row { styled, text: text.as_str().into(), depth: 1, ..row(RowKind::User) });
        }
        if !source.steers.is_empty() {
            out.push(Row { label: "Not read yet".into(), ..row(RowKind::Time) });
        }
        let mut agents = agents::earlier(&team, &source.live, &source.children);
        agents.append(&mut team);
        (self.lists, self.agents) = (kept, agents);
        out
    }

    /// Returns how many rows appeared above the ones that stayed.
    pub fn update(&mut self, source: Source) -> usize {
        let mut next = self.gather(&source);
        if !next.is_empty() {
            next.push(row(RowKind::End));
        }
        self.source = source;

        let old = self.model.row_count();
        let same = |i: usize, j: usize| self.model.row_data(i).as_ref() == next.get(j);
        let shorter = old.min(next.len());
        let head = (0..shorter).take_while(|&i| same(i, i)).count();
        let tail = (0..shorter - head).take_while(|&i| same(old - 1 - i, next.len() - 1 - i)).count();
        let (old_mid, new_mid) = (old - head - tail, next.len() - head - tail);
        if old_mid > 64 && new_mid > 64 {
            // Another chat: one reset is cheaper than hundreds of notifications.
            self.model.set_vec(next);
            return 0;
        }
        for (offset, row) in next.drain(head..head + new_mid).enumerate() {
            if offset < old_mid {
                self.model.set_row_data(head + offset, row);
            } else {
                self.model.insert(head + offset, row);
            }
        }
        for _ in new_mid..old_mid {
            self.model.remove(head + new_mid);
        }
        // The end row always stays.
        if tail > 1 && head <= 1 { new_mid.saturating_sub(old_mid) } else { 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::Transcript;
    use serde_json::json;

    fn kinds(rows: &Rows) -> Vec<RowKind> {
        let kinds: Vec<RowKind> = rows.model.iter().map(|r| r.kind).collect();
        assert!(kinds.iter().rev().skip(1).all(|kind| *kind != RowKind::End));
        kinds.into_iter().filter(|kind| !matches!(kind, RowKind::End | RowKind::Day)).collect()
    }

    /// A row by its place among those `kinds` lists.
    fn at(rows: &Rows, index: usize) -> Row {
        rows.model.iter().filter(|row| row.kind != RowKind::Day).nth(index).unwrap()
    }

    fn show(rows: &mut Rows, t: &Transcript) -> usize {
        let (messages, streaming) = (t.messages.clone(), t.streaming);
        rows.update(Source { messages, streaming, thoughts: true, ..Source::default() })
    }

    #[test]
    fn the_model_follows_streaming_and_prepending() {
        let mut t = Transcript::default();
        let mut rows = Rows::default();
        t.push_user("local-1".into(), "hai", vec![], None);
        t.apply("message.delta", &json!({"text": "Satu"}));
        show(&mut rows, &t);
        assert_eq!(kinds(&rows), [RowKind::User, RowKind::Time, RowKind::Text]);
        t.apply("tool.start", &json!({"tool_id": "1", "name": "terminal", "args": {"command": "ls"}}));
        t.apply("message.delta", &json!({"text": "Satu\n\n- dua", "offset": 0}));
        show(&mut rows, &t);
        assert_eq!(
            kinds(&rows),
            [RowKind::User, RowKind::Time, RowKind::Text, RowKind::Group, RowKind::Item]
        );
        t.apply("message.complete", &json!({"text": "Beda"}));
        show(&mut rows, &t);
        let done = [RowKind::User, RowKind::Time, RowKind::Group, RowKind::Text, RowKind::Copy];
        assert_eq!(kinds(&rows), done);

        let older = Transcript::from_rows(&[json!({"role": "user", "content": "lama"})]).messages;
        t.messages.splice(0..0, older);
        assert_eq!(show(&mut rows, &t), 1);
        // With the day above it all.
        assert_eq!(rows.model.row_count(), 8);
        show(&mut rows, &Transcript::default());
        assert_eq!(rows.model.row_count(), 0);
    }

    #[test]
    fn work_folds_into_groups() {
        let call = |id: &str| json!([{ "id": id, "function": { "name": "terminal", "arguments": "{\"command\": \"ls\"}" } }]);
        let step = |id: &str, thought: &str, at: i64| json!({ "role": "assistant", "content": "", "reasoning_content": thought, "tool_calls": call(id), "timestamp": at });
        let result = |id: &str, at: i64| json!({ "role": "tool", "tool_call_id": id, "content": "ok", "timestamp": at });
        let mut t = Transcript::from_rows(&[
            json!({ "role": "user", "content": "tolong", "timestamp": 1 }),
            step("a", "Pertama", 10),
            result("a", 12),
            step("b", "Kedua", 13),
            result("b", 75),
            json!({ "role": "assistant", "content": "Sebentar", "timestamp": 80 }),
            step("c", "Ketiga", 81),
            result("c", 82),
            json!({ "role": "assistant", "content": "Beres", "timestamp": 90 }),
        ]);
        let mut rows = Rows::default();
        show(&mut rows, &t);
        use RowKind::*;
        // One group per stretch of work, one footer per turn.
        assert_eq!(kinds(&rows), [User, Time, Group, Text, Group, Text, Copy]);
        let header = at(&rows, 2);
        assert_eq!((header.label.as_str(), header.open), ("Worked for 1m 5s · 2 tools", false));
        rows.toggle(&header.key, header.open);
        assert_eq!(kinds(&rows)[2..8], [Group, Thought, Tool, Thought, Tool, Text]);
        let tool = at(&rows, 4);
        assert_eq!(
            (tool.label.as_str(), tool.text.as_str(), tool.note.as_str()),
            ("Ran command", "ls", "2 secs")
        );
        rows.toggle(&tool.key, tool.open);
        assert_eq!(kinds(&rows)[4..7], [Tool, Code, Code]);

        // Unfolded while it runs, folded once it is done; a fold by hand stays.
        t.push_user("local-2".into(), "lagi", vec![], None);
        t.apply("reasoning.delta", &json!({ "text": "Baru" }));
        show(&mut rows, &t);
        let all = kinds(&rows);
        assert_eq!(all[all.len() - 2..], [Group, Thought]);
        assert_eq!(at(&rows, all.len() - 1).label, "Thinking");
        t.apply("message.complete", &json!({ "text": "Selesai" }));
        show(&mut rows, &t);
        let all = kinds(&rows);
        assert_eq!(all[all.len() - 3..], [Group, Text, Copy]);
        assert!(at(&rows, 2).open);

        rows.show(false, false, Look::default());
        assert!(!kinds(&rows).contains(&Thought));
    }

    #[test]
    fn mentioned_chats_become_links() {
        let row = json!({ "id": "a-1", "title": "Rencana [baru]", "message_count": 1 });
        let sessions = crate::client::sessions_from(&json!([row]));
        let linked = link_mentions("lihat @session:default/a-1. dan `@session:default/a-1`", &sessions);
        assert_eq!(linked, "lihat [Rencana baru](<icyteru-session:default/a-1>). dan `@session:default/a-1`");
        assert_eq!(link_mentions("a@session:x/y @session:kosong", &[]), "a@session:x/y @session:kosong");

        let mut t = Transcript::default();
        t.push_user("local-1".into(), "@session:default/a-1 @session:rin/b\n\ncek", vec![], None);
        let mut rows = Rows::default();
        rows.update(Source { messages: t.messages, sessions: Arc::new(sessions), ..Source::default() });
        assert_eq!(kinds(&rows), [RowKind::User, RowKind::Mention, RowKind::Mention, RowKind::Time]);
        assert_eq!(at(&rows, 1).label, "Rencana [baru]");
        assert_eq!(badge("a.tar.gz"), "GZ");
    }

    #[test]
    fn a_turn_ends_with_its_tasks_and_agents() {
        let mut t = Transcript::default();
        let mut rows = Rows::default();
        t.push_user("local-1".into(), "kerjakan", vec![], None);
        let todo = |status: &str| json!({"todos": [{"id": "a", "content": "Satu", "status": status}, {"id": "b", "content": "Dua"}]});
        t.apply("tool.start", &json!({"tool_id": "1", "name": "todo_list", "args": todo("in_progress")}));
        t.apply("tool.start", &json!({"tool_id": "2", "name": "delegate_task", "args": {"goal": "Cari"}}));
        show(&mut rows, &t);
        use RowKind::*;
        assert_eq!(kinds(&rows), [User, Time, Group, Todo, Agents]);
        let card = at(&rows, 3);
        let states = |card: &Row| card.items.iter().map(|item| item.state).collect::<Vec<_>>();
        assert_eq!(states(&card), [1, 0]);
        // A list stays the same model, so nothing is built again.
        show(&mut rows, &t);
        assert!(at(&rows, 3).items == card.items);
        assert_eq!(rows.agents[0].goal, "Cari");

        t.apply(
            "tool.complete",
            &json!({"tool_id": "1", "name": "todo_list", "result": todo("completed").to_string()}),
        );
        t.apply("message.complete", &json!({"text": "Lihat https://a.id/b"}));
        t.push_user("local-2".into(), "lagi", vec![], None);
        rows.update(Source { messages: t.messages.clone(), links: true, ..Source::default() });
        assert_eq!(kinds(&rows), [User, Time, Group, Text, Link, Todo, Agents, Copy, User, Time]);
        let card = at(&rows, 5);
        assert_eq!(states(&card), [2, 0]);
        let link = at(&rows, 4);
        assert_eq!((link.label.as_str(), link.note.as_str()), ("a.id", "/b"));
        let video = link_row("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=3");
        assert!(video.flag && video.key.ends_with("/dQw4w9WgXcQ/hqdefault.jpg"));
    }

    #[test]
    fn an_answer_shows_what_it_answers() {
        let mut rows = Rows::default();
        let quoted = json!({"reply_to": {"author": "assistant", "excerpt": "dua\nbaris"}});
        let t = Transcript::from_rows(&[
            json!({"row_id": 1, "role": "user", "content": "oke", "display_metadata": quoted}),
            json!({"row_id": 2, "role": "user", "content": "oke", "display_metadata": quoted.to_string()}),
            json!({"row_id": 3, "role": "user", "content": "- oke"}),
        ]);
        show(&mut rows, &t);
        let notes: Vec<_> = rows.model.iter().filter(|r| r.kind == RowKind::User).map(|r| r.note).collect();
        assert_eq!(notes, ["dua baris", "dua baris", ""]);
    }

    #[test]
    fn a_review_follows_the_turn_it_is_about() {
        let mut rows = Rows::default();
        let t = Transcript::from_rows(&[
            json!({"row_id": 1, "role": "user", "content": "satu", "timestamp": 10}),
            json!({"row_id": 2, "role": "assistant", "content": "beres", "timestamp": 11}),
            json!({"row_id": 3, "role": "user", "content": "dua", "timestamp": 20}),
        ]);
        let reviews = vec![(15.0, "ingat ini".to_string()), (25.0, "dan ini".to_string())];
        rows.update(Source { messages: t.messages.clone(), reviews, ..Source::default() });
        let shown: Vec<_> =
            rows.model.iter().filter(|r| matches!(r.kind, RowKind::User | RowKind::Review)).collect();
        assert_eq!(
            shown.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
            ["satu", "ingat ini", "dua", "dan ini"]
        );
    }

    #[test]
    fn days_are_named_from_today() {
        let day = |text: &str| chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap();
        let label = |at: &str| day_label(day(at), day("2026-12-29"));
        assert_eq!((label("2026-12-29"), label("2026-12-28")), ("Today".into(), "Yesterday".into()));
        assert_eq!(
            (label("2026-12-26"), label("2026-12-22")),
            ("Saturday".into(), "Tuesday, 22 December".into())
        );
        assert_eq!(label("2025-12-29"), "29 December 2025");
    }

    #[test]
    fn a_day_stands_above_its_first_message() {
        let mut t = Transcript::default();
        t.apply("message.start", &json!({}));
        t.apply("message.complete", &json!({ "text": "# Judul\n\n**halo**" }));
        let mut rows = Rows::default();
        let source = Source {
            messages: t.messages.clone(),
            look: Look { bubbles: true, plain: true },
            reactions: Rc::new([(reaction_key("# Judul\n\n**halo**"), "x".to_string())].into()),
            ..Source::default()
        };
        rows.update(source);
        let all: Vec<Row> = rows.model.iter().collect();
        let seen: Vec<_> = all.iter().map(|row| (row.kind, row.bubble)).collect();
        assert_eq!(
            seen,
            [
                (RowKind::Day, 0),
                (RowKind::Text, 1),
                (RowKind::Text, 3),
                (RowKind::Copy, 0),
                (RowKind::End, 0)
            ]
        );
        assert_eq!((all[0].label.as_str(), all[3].badge.as_str()), ("Today", "x"));
    }
}
