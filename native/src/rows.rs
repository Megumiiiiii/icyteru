//! Turn messages into list rows, one per block, so the list can recycle them.

use std::{collections::HashMap, rc::Rc, sync::Arc};

use slint::{Model, ModelRc, SharedString, StyledText, VecModel};

use crate::{
    markdown::{self, Block},
    transcript::{Message, Role, tool_summary},
    ui::{Cell, Row, RowKind},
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
    }
}

fn styled(markdown: &str) -> StyledText {
    StyledText::from_markdown(markdown).unwrap_or_else(|_| StyledText::from_plain_text(markdown))
}

fn block_row(block: Block) -> Row {
    match block {
        Block::Text(text) => Row { styled: styled(&text), ..row(RowKind::Text) },
        Block::Heading(level, text) => {
            Row { styled: styled(&format!("**{text}**")), depth: level.into(), ..row(RowKind::Heading) }
        }
        Block::Item { depth, marker, text } => {
            Row { styled: styled(&text), label: marker.into(), depth: depth.into(), ..row(RowKind::Item) }
        }
        Block::Quote(text) => Row { styled: styled(&text), ..row(RowKind::Quote) },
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
            let cells: Vec<Cell> =
                cells.into_iter().map(|(text, weight)| Cell { text: styled(&text), weight }).collect();
            Row { flag: header, cells: Rc::new(VecModel::from(cells)).into(), ..row(RowKind::Table) }
        }
        Block::Rule => row(RowKind::Rule),
    }
}

fn message_rows(message: &Message) -> Vec<Row> {
    let mut rows = Vec::new();
    if message.role == Role::User {
        rows.push(Row { styled: StyledText::from_plain_text(&message.text), ..row(RowKind::User) });
    } else {
        // Calls sit at the point of the text where they happened.
        let mut from = 0;
        for tool in &message.tools {
            let at = message.text.floor_char_boundary(tool.at).max(from);
            rows.extend(markdown::parse(&message.text[from..at]).into_iter().map(block_row));
            from = at;
            rows.push(Row {
                label: tool.name.replace('_', " ").into(),
                text: tool_summary(tool).into(),
                flag: tool.running,
                ..row(RowKind::Tool)
            });
        }
        rows.extend(markdown::parse(&message.text[from..]).into_iter().map(block_row));
        if !message.pending && !message.text.trim().is_empty() {
            rows.push(Row {
                text: message.text.as_str().into(),
                label: message.id.as_str().into(),
                ..row(RowKind::Copy)
            });
        }
    }
    if !message.error.is_empty() {
        rows.push(Row { text: message.error.as_str().into(), ..row(RowKind::Error) });
    }
    rows
}

/// Keeps the visible model in step with the transcript, touching only rows
/// that changed. Unchanged messages are recognised by pointer.
pub struct Rows {
    pub model: Rc<VecModel<Row>>,
    cache: HashMap<*const Message, (Arc<Message>, Vec<Row>)>,
}

impl Default for Rows {
    fn default() -> Self {
        Self { model: Rc::new(VecModel::default()), cache: HashMap::new() }
    }
}

impl Rows {
    /// Returns how many rows appeared above the ones that stayed.
    pub fn update(&mut self, messages: &[Arc<Message>], has_more: bool) -> usize {
        let mut cache = HashMap::with_capacity(messages.len());
        let mut next = Vec::new();
        if has_more && !messages.is_empty() {
            next.push(row(RowKind::Earlier));
        }
        for message in messages {
            let key = Arc::as_ptr(message);
            // Holding the Arc keeps the address from being reused by another message.
            let entry = self.cache.remove(&key).unwrap_or_else(|| (message.clone(), message_rows(message)));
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
        t.push_user("local-1".into(), "hai");
        t.apply("message.delta", &json!({"text": "Satu"}));
        rows.update(&t.messages, false);
        assert_eq!(kinds(&rows), [RowKind::User, RowKind::Text]);
        t.apply("tool.start", &json!({"tool_id": "1", "name": "terminal", "args": {"command": "ls"}}));
        t.apply("message.delta", &json!({"text": "Satu\n\n- dua", "offset": 0}));
        rows.update(&t.messages, false);
        assert_eq!(kinds(&rows), [RowKind::User, RowKind::Text, RowKind::Tool, RowKind::Item]);
        t.apply("message.complete", &json!({"text": "Beda"}));
        rows.update(&t.messages, false);
        assert_eq!(kinds(&rows), [RowKind::User, RowKind::Tool, RowKind::Text, RowKind::Copy]);

        let mut older = Transcript::from_rows(&[json!({"role": "user", "content": "lama"})]).messages;
        older.extend(t.messages.iter().cloned());
        assert_eq!(rows.update(&older, false), 1);
        assert_eq!(rows.model.row_count(), 5);
        rows.update(&[], false);
        assert_eq!(rows.model.row_count(), 0);
    }
}
