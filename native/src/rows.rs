//! Turn messages into list rows, one per block, so the list can recycle them.

use std::{
    collections::{HashMap, VecDeque},
    rc::Rc,
    sync::Arc,
};

use slint::{Model, ModelRc, SharedString, StyledText, VecModel};

use crate::{
    client::Session,
    code,
    markdown::{self, Block},
    media,
    transcript::{
        Detail, Media, Message, Role, Thought, Tool, now, split_media, tool_details, tool_diff, tool_exit,
        tool_family, tool_label, tool_summary,
    },
    ui::{Cell, MediaState, Row, RowKind},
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
        badge: if media::is_playable(&file.name) { "▶".into() } else { badge(&file.name) },
        ..row(RowKind::Media)
    }
}

fn time_label(seconds: f64) -> SharedString {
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
            let title = text
                .split_once("<title>")
                .and_then(|(_, rest)| rest.split_once("</title>"))
                .map(|(title, _)| title.trim())
                .filter(|title| !title.is_empty())
                .unwrap_or(if lang == "svg" { "SVG image" } else { "HTML preview" });
            Row { label: title.into(), text: text.into(), ..row(RowKind::Artifact) }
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
        Block::Rule => row(RowKind::Rule),
    }
}

/// What a message contributes, in order. Calls and thoughts of neighbouring
/// messages are gathered into one group later.
enum Piece {
    Shown(Vec<Row>),
    Thought(usize),
    Tool(usize),
    /// Buttons and time under a reply; shown once its turn is over.
    Footer(Box<Row>),
}

fn pieces(message: &Message, sessions: &[Session]) -> Vec<Piece> {
    let mut out = Vec::new();
    if message.role == Role::User {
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
            let styled = StyledText::from_plain_text(text);
            rows.push(Row { styled, text: text.into(), ..row(RowKind::User) });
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
            let rows: Vec<Row> = blocks.chain(media.iter().map(|media| media_row(media, false))).collect();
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
    for piece in &mut out {
        if let Piece::Shown(rows) = piece {
            rows.iter_mut().for_each(|row| row.id = message.id.as_str().into());
        }
    }
    out
}

fn duration(seconds: f64) -> String {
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

/// What the rows were last made from, to make them again after a fold.
#[derive(Clone, Default)]
pub struct Source {
    pub messages: Vec<Arc<Message>>,
    pub has_more: bool,
    pub sessions: Arc<Vec<Session>>,
    pub streaming: bool,
    pub thoughts: bool,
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
}

impl Default for Rows {
    fn default() -> Self {
        Self {
            model: Rc::new(VecModel::default()),
            cache: HashMap::new(),
            pictures: VecDeque::new(),
            open: HashMap::new(),
            source: Source::default(),
        }
    }
}

impl Rows {
    fn set_media(&mut self, path: &str, state: MediaState, picture: slint::Image) {
        let wanted = |row: &Row| row.kind == RowKind::Media && row.text == path;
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

    pub fn show_thoughts(&mut self, show: bool) {
        self.source.thoughts = show;
        self.refresh();
    }

    /// Make the rows again from the same messages; running times go on.
    pub fn refresh(&mut self) {
        self.update(self.source.clone());
    }

    fn gather(&mut self, source: &Source) -> Vec<Row> {
        let mut cache = HashMap::with_capacity(source.messages.len());
        for message in &source.messages {
            let key = Arc::as_ptr(message);
            // Holding the Arc keeps the address from being reused by another message.
            let entry = self.cache.remove(&key).unwrap_or_else(|| {
                let mut pieces = pieces(message, &source.sessions);
                for piece in &mut pieces {
                    let Piece::Shown(rows) = piece else { continue };
                    for row in rows.iter_mut().filter(|row| row.kind == RowKind::Media) {
                        if let Some((_, picture)) = self.pictures.iter().find(|(path, _)| *path == row.text) {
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
        let last_user = source.messages.iter().rposition(|m| m.role == Role::User);
        // The group the work goes on in: the last one of the running turn.
        let is_act = |piece: &Piece| match piece {
            Piece::Thought(_) => source.thoughts,
            Piece::Tool(_) => true,
            _ => false,
        };
        let mut groups: Vec<(usize, Group)> = Vec::new();
        let mut footer: Option<&Row> = None;
        let mut group: Option<usize> = None;
        for (index, message) in source.messages.iter().enumerate() {
            if message.role == Role::User {
                out.extend(footer.take().cloned());
            }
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
                        out.extend(rows.iter().cloned());
                    }
                    Piece::Footer(row) => footer = Some(row.as_ref()),
                    _ => {}
                }
            }
            if message.role == Role::User {
                group = None;
            }
            let over = !source.streaming || last_user.is_some_and(|last| index < last);
            if index + 1 == source.messages.len() && over {
                out.extend(footer.take().cloned());
            }
        }
        let running = groups.len().checked_sub(1).filter(|index| {
            let (at, _) = &groups[*index];
            source.streaming && !out[*at..].iter().any(|row| row.kind == RowKind::User)
        });
        // Put the groups in from the back, so the positions noted before stay right.
        for (index, (at, group)) in groups.iter().enumerate().rev() {
            let mut rows = Vec::new();
            group.rows(running == Some(index), &self.open, &mut rows);
            out.splice(*at..*at, rows);
        }
        out
    }

    /// Returns how many rows appeared above the ones that stayed.
    pub fn update(&mut self, source: Source) -> usize {
        let mut next = self.gather(&source);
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
        if tail > 0 && head <= 1 { new_mid.saturating_sub(old_mid) } else { 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::Transcript;
    use serde_json::json;

    fn kinds(rows: &Rows) -> Vec<RowKind> {
        rows.model.iter().map(|r| r.kind).collect()
    }

    fn show(rows: &mut Rows, t: &Transcript) -> usize {
        let (messages, streaming) = (t.messages.clone(), t.streaming);
        rows.update(Source { messages, streaming, thoughts: true, ..Source::default() })
    }

    #[test]
    fn the_model_follows_streaming_and_prepending() {
        let mut t = Transcript::default();
        let mut rows = Rows::default();
        t.push_user("local-1".into(), "hai", vec![]);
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
        assert_eq!(rows.model.row_count(), 6);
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
        let header = rows.model.row_data(2).unwrap();
        assert_eq!((header.label.as_str(), header.open), ("Worked for 1m 5s · 2 tools", false));
        rows.toggle(&header.key, header.open);
        assert_eq!(kinds(&rows)[2..8], [Group, Thought, Tool, Thought, Tool, Text]);
        let tool = rows.model.row_data(4).unwrap();
        assert_eq!(
            (tool.label.as_str(), tool.text.as_str(), tool.note.as_str()),
            ("Ran command", "ls", "2 secs")
        );
        rows.toggle(&tool.key, tool.open);
        assert_eq!(kinds(&rows)[4..7], [Tool, Code, Code]);

        // Unfolded while it runs, folded once it is done; a fold by hand stays.
        t.push_user("local-2".into(), "lagi", vec![]);
        t.apply("reasoning.delta", &json!({ "text": "Baru" }));
        show(&mut rows, &t);
        let all = kinds(&rows);
        assert_eq!(all[all.len() - 2..], [Group, Thought]);
        assert_eq!(rows.model.row_data(all.len() - 1).unwrap().label, "Thinking");
        t.apply("message.complete", &json!({ "text": "Selesai" }));
        show(&mut rows, &t);
        let all = kinds(&rows);
        assert_eq!(all[all.len() - 3..], [Group, Text, Copy]);
        assert!(rows.model.row_data(2).unwrap().open);

        rows.show_thoughts(false);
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
        t.push_user("local-1".into(), "@session:default/a-1 @session:rin/b\n\ncek", vec![]);
        let mut rows = Rows::default();
        rows.update(Source { messages: t.messages, sessions: Arc::new(sessions), ..Source::default() });
        assert_eq!(kinds(&rows), [RowKind::User, RowKind::Mention, RowKind::Mention, RowKind::Time]);
        assert_eq!(rows.model.row_data(1).unwrap().label, "Rencana [baru]");
        assert_eq!(badge("a.tar.gz"), "GZ");
    }
}
