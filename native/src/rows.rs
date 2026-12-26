//! Turn messages into list rows, one per block, so the list can recycle them.

use std::{
    collections::{HashMap, VecDeque},
    rc::Rc,
    sync::Arc,
};

use slint::{Model, ModelRc, SharedString, StyledText, VecModel};

use crate::{
    client::Session,
    markdown::{self, Block},
    media,
    transcript::{Media, Message, Role, split_media, tool_summary},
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
        Block::Code { lang, text } => Row { text: text.into(), label: lang.into(), ..row(RowKind::Code) },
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

fn message_rows(message: &Message, sessions: &[Session]) -> Vec<Row> {
    let mut rows = Vec::new();
    if message.role == Role::User {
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
            rows.push(Row {
                styled: StyledText::from_plain_text(text),
                text: text.into(),
                ..row(RowKind::User)
            });
        }
        rows.extend(mentions);
        rows.extend(message.media.iter().map(|media| media_row(media, true)));
        let label = time_label(message.timestamp);
        if !label.is_empty() {
            rows.push(Row { label, ..row(RowKind::Time) });
        }
    } else {
        // Calls sit at the point of the text where they happened.
        let mut from = 0;
        let prose = |part: &str, last: bool| {
            let (text, media) = split_media(part, last && message.pending);
            let blocks = markdown::parse(&link_mentions(&text, sessions)).into_iter().map(block_row);
            blocks.chain(media.iter().map(|media| media_row(media, false))).collect::<Vec<_>>()
        };
        for tool in &message.tools {
            let at = message.text.floor_char_boundary(tool.at).max(from);
            rows.extend(prose(&message.text[from..at], false));
            from = at;
            rows.push(Row {
                label: tool.name.replace('_', " ").into(),
                text: tool_summary(tool).into(),
                flag: tool.running,
                ..row(RowKind::Tool)
            });
        }
        rows.extend(prose(&message.text[from..], true));
        if !message.pending && !message.text.trim().is_empty() {
            rows.push(Row {
                text: message.text.as_str().into(),
                label: message.id.as_str().into(),
                styled: StyledText::from_plain_text(&time_label(message.timestamp)),
                ..row(RowKind::Copy)
            });
        }
    }
    if !message.error.is_empty() {
        rows.push(Row { text: message.error.as_str().into(), ..row(RowKind::Error) });
    }
    for row in &mut rows {
        row.id = message.id.as_str().into();
    }
    rows
}

/// Keeps the visible model in step with the transcript, touching only rows
/// that changed. Unchanged messages are recognised by pointer.
pub struct Rows {
    pub model: Rc<VecModel<Row>>,
    cache: HashMap<*const Message, (Arc<Message>, Vec<Row>)>,
    pictures: VecDeque<(SharedString, slint::Image)>,
}

impl Default for Rows {
    fn default() -> Self {
        Self { model: Rc::new(VecModel::default()), cache: HashMap::new(), pictures: VecDeque::new() }
    }
}

impl Rows {
    fn set_media(&mut self, path: &str, state: MediaState, picture: slint::Image) {
        let wanted = |row: &Row| row.kind == RowKind::Media && row.text == path;
        for row in self.cache.values_mut().flat_map(|entry| entry.1.iter_mut()).filter(|row| wanted(row)) {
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

    /// Returns how many rows appeared above the ones that stayed.
    pub fn update(&mut self, messages: &[Arc<Message>], has_more: bool, sessions: &[Session]) -> usize {
        let mut cache = HashMap::with_capacity(messages.len());
        let mut next = Vec::new();
        if has_more && !messages.is_empty() {
            next.push(row(RowKind::Earlier));
        }
        for message in messages {
            let key = Arc::as_ptr(message);
            // Holding the Arc keeps the address from being reused by another message.
            let entry = self.cache.remove(&key).unwrap_or_else(|| {
                let mut rows = message_rows(message, sessions);
                for row in rows.iter_mut().filter(|row| row.kind == RowKind::Media) {
                    if let Some((_, picture)) = self.pictures.iter().find(|(path, _)| *path == row.text) {
                        row.picture = picture.clone();
                        row.state = MediaState::Ready;
                    }
                }
                (message.clone(), rows)
            });
            next.extend(entry.1.iter().cloned());
            cache.insert(key, entry);
        }
        self.cache = cache;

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

    #[test]
    fn the_model_follows_streaming_and_prepending() {
        let mut t = Transcript::default();
        let mut rows = Rows::default();
        t.push_user("local-1".into(), "hai", vec![]);
        t.apply("message.delta", &json!({"text": "Satu"}));
        rows.update(&t.messages, false, &[]);
        assert_eq!(kinds(&rows), [RowKind::User, RowKind::Time, RowKind::Text]);
        t.apply("tool.start", &json!({"tool_id": "1", "name": "terminal", "args": {"command": "ls"}}));
        t.apply("message.delta", &json!({"text": "Satu\n\n- dua", "offset": 0}));
        rows.update(&t.messages, false, &[]);
        assert_eq!(kinds(&rows), [RowKind::User, RowKind::Time, RowKind::Text, RowKind::Tool, RowKind::Item]);
        t.apply("message.complete", &json!({"text": "Beda"}));
        rows.update(&t.messages, false, &[]);
        assert_eq!(kinds(&rows), [RowKind::User, RowKind::Time, RowKind::Tool, RowKind::Text, RowKind::Copy]);

        let mut older = Transcript::from_rows(&[json!({"role": "user", "content": "lama"})]).messages;
        older.extend(t.messages.iter().cloned());
        assert_eq!(rows.update(&older, false, &[]), 1);
        assert_eq!(rows.model.row_count(), 6);
        rows.update(&[], false, &[]);
        assert_eq!(rows.model.row_count(), 0);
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
        rows.update(&t.messages, false, &sessions);
        assert_eq!(kinds(&rows), [RowKind::User, RowKind::Mention, RowKind::Mention, RowKind::Time]);
        assert_eq!(rows.model.row_data(1).unwrap().label, "Rencana [baru]");
        assert_eq!(badge("a.tar.gz"), "GZ");
    }
}
