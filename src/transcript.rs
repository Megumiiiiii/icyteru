//! Transcript state: stored rows and live gateway events, ported from
//! `shared/protocol.ts` (`historyFromRows`, `applyGatewayEvent`).

use crate::{
    notice::{self, Notice},
    ops::ReplyTo,
};
use std::{collections::HashMap, sync::Arc};

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
    /// Hermes itself; see `Message::notice`.
    Notice,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub id: String,
    pub name: String,
    pub args: String,
    pub result: String,
    pub running: bool,
    /// Byte offset of the message text at which this call happened.
    pub at: usize,
    /// Seconds since the epoch; 0 when unknown.
    pub started: f64,
    pub finished: f64,
}

/// A stretch of the model's reasoning.
#[derive(Clone, Debug, PartialEq)]
pub struct Thought {
    pub text: String,
    /// How many of the message's calls came before it.
    pub after: usize,
    pub at: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Media {
    pub path: String,
    pub name: String,
    pub image: bool,
    /// Contents of a file that was just sent and has no path on the host yet.
    pub bytes: Option<Arc<Vec<u8>>>,
}

impl Media {
    pub fn at(path: &str) -> Self {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
        let lower = name.to_lowercase();
        let image = [".png", ".jpg", ".jpeg", ".webp", ".gif"].iter().any(|e| lower.ends_with(e));
        Self { path: path.to_string(), name, image, bytes: None }
    }
}

/// Take the `MEDIA:/path` tags out of a reply. While it streams, a tag at the
/// very end may still be growing, so it is hidden rather than loaded.
pub fn split_media(text: &str, streaming: bool) -> (String, Vec<Media>) {
    const TAG: &str = "MEDIA:";
    let (mut out, mut media, mut rest) = (String::new(), Vec::<Media>::new(), text);
    while let Some(start) = rest.find(TAG) {
        let after = &rest[start + TAG.len()..];
        let raw = after.trim_start_matches(' ');
        let length = raw.find(char::is_whitespace).unwrap_or(raw.len());
        let path = raw[..length].trim_end_matches([')', ']', '}', ';', '.', ',']);
        let alone = rest[..start].chars().next_back().is_none_or(char::is_whitespace);
        if !alone || !path.starts_with(['/', '~']) {
            out.push_str(&rest[..start + TAG.len()]);
            rest = after;
            continue;
        }
        out.push_str(&rest[..start]);
        rest = &raw[length..];
        if !(streaming && rest.is_empty()) && !media.iter().any(|m| m.path == path) {
            media.push(Media::at(path));
        }
    }
    out.push_str(rest);
    (out, media)
}

#[derive(Clone, Debug)]
pub struct Message {
    pub id: String,
    pub role: Role,
    pub text: String,
    pub tools: Vec<Tool>,
    pub thoughts: Vec<Thought>,
    pub pending: bool,
    pub error: String,
    pub media: Vec<Media>,
    /// The words this message answers.
    pub reply: Option<ReplyTo>,
    pub notice: Option<Notice>,
    /// Seconds since the epoch; 0 when unknown.
    pub timestamp: f64,
    segments: Vec<(String, String)>,
}

impl Message {
    pub fn notice(id: String, timestamp: f64, notice: Notice) -> Self {
        Self { timestamp, notice: Some(notice), ..Self::new(id, Role::Notice, String::new()) }
    }

    /// The newest thought that calls followed without a word in between.
    fn hidden_preamble(&self) -> Option<usize> {
        let which = self.thoughts.iter().rposition(|t| t.after < self.tools.len())?;
        let thought = &self.thoughts[which];
        (thought.at == self.text.len() && thought.text.trim().contains("\n\n")).then_some(which)
    }

    pub fn new(id: String, role: Role, text: String) -> Self {
        Self {
            id,
            role,
            text,
            tools: vec![],
            thoughts: vec![],
            pending: false,
            error: String::new(),
            media: vec![],
            reply: None,
            notice: None,
            timestamp: 0.0,
            segments: vec![],
        }
    }
}

/// The quote stored with a message; the metadata may come as JSON text.
fn reply_of(metadata: &Value) -> Option<ReplyTo> {
    let parsed = metadata.as_str().and_then(|text| serde_json::from_str::<Value>(text).ok());
    let reply = &parsed.as_ref().unwrap_or(metadata)["reply_to"];
    let excerpt = reply["excerpt"].as_str()?.trim();
    (!excerpt.is_empty()).then(|| ReplyTo {
        from_user: reply["author"] == "user",
        excerpt: excerpt.into(),
        row_id: reply["row_id"].as_i64(),
    })
}

/// Messages are shared by pointer, so a finished turn is never copied or
/// re-parsed while a later one streams.
#[derive(Clone, Default)]
pub struct Transcript {
    pub messages: Vec<Arc<Message>>,
    pub streaming: bool,
    pub status: String,
    counter: u64,
}

fn text_of(row: &Value) -> String {
    if let Some(text) = row["text"].as_str() {
        return text.into();
    }
    match &row["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| {
                part.as_str().or_else(|| part["text"].as_str()).map(str::to_string).or_else(|| {
                    part["type"].as_str().filter(|t| t.contains("image")).map(|_| "[image]".into())
                })
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Beginning of the ids of steers shown before the gateway stored them.
pub const STEER: &str = "local-steer-";

/// The gateway wraps a steered message for the model; readers see what was typed.
pub fn strip_steer(text: &str) -> String {
    const OPEN: &str = "[OUT-OF-BAND USER MESSAGE";
    const CLOSE: &str = "[/OUT-OF-BAND USER MESSAGE]";
    let mut value = text.trim().to_string();
    while value.starts_with(OPEN) {
        let Some(open) = value.find(']') else { break };
        value = match value.find(CLOSE) {
            Some(close) if close > open => {
                format!("{}{}", &value[open + 1..close], &value[close + CLOSE.len()..]).trim().to_string()
            }
            _ => value[open + 1..].trim().to_string(),
        };
    }
    value
}

/// The gateway appends the raw contents of referenced files for the model;
/// the reader already sees the file itself.
fn strip_context(text: &str) -> &str {
    let mut end = text.len();
    for marker in ["--- Attached Context ---", "--- Context Warnings ---"] {
        let found = text.match_indices(marker).map(|(i, _)| i).find(|&i| i == 0 || text[..i].ends_with('\n'));
        end = end.min(found.unwrap_or(end));
    }
    &text[..end]
}

/// Claude's calls are announced as `mcp__terminal` but run as `terminal`. A real
/// MCP tool also names its server: `mcp__server__tool`.
fn bare(name: &str) -> &str {
    name.strip_prefix("mcp__").filter(|rest| !rest.contains("__")).unwrap_or(name)
}

/// Whether a stored row is a steer Hermes has read. Several read at once share a row.
pub fn is_read_steer(row: &Value, body: &str, sent: f64) -> bool {
    // The clocks may differ a little.
    row["role"] == "user"
        && seconds(first_present(row, &["timestamp", "created_at", "createdAt"])) > sent - 60.0
        && split_user(&text_of(row)).0.contains(split_user(body).0.as_str())
}

/// What the user typed, and the files that came with it.
pub fn split_user(text: &str) -> (String, Vec<Media>) {
    let text = strip_steer(text).replace("<konteks>", "").replace("</konteks>", "");
    let mut media: Vec<Media> = Vec::new();
    let mut out: Vec<&str> = Vec::new();
    for line in strip_context(&text).lines() {
        let trimmed = line.trim();
        let reference = trimmed
            .strip_prefix("@image:")
            .map(|p| (p, true))
            .or_else(|| trimmed.strip_prefix("@file:").map(|p| (p, false)));
        match reference.map(|(p, image)| (p.trim().trim_matches('`'), image)) {
            Some((path, image)) if !path.is_empty() && !path.contains(char::is_whitespace) => {
                let file = Media::at(path);
                if !media.iter().any(|m| m.name == file.name) {
                    media.push(Media { image: image || file.image, ..file });
                }
            }
            _ => out.push(line),
        }
    }
    (out.join("\n").trim().to_string(), media)
}

/// Seconds since the epoch, whatever unit or format the row carries.
fn seconds(value: &Value) -> f64 {
    let number = value.as_f64().or_else(|| value.as_str().and_then(|t| t.parse().ok())).unwrap_or(0.0);
    if number > 1e11 { number / 1000.0 } else { number }
}

pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

fn preview(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => clip(text, 4000),
        other => clip(&other.to_string(), 4000),
    }
}

fn first_present<'a>(payload: &'a Value, keys: &[&str]) -> &'a Value {
    keys.iter().map(|key| &payload[*key]).find(|value| !value.is_null()).unwrap_or(&Value::Null)
}

/// Gateway offsets count UTF-16 code units (`tui_gateway/stream_segments.py`).
fn apply_delta(current: &str, text: &str, offset: Option<usize>) -> String {
    let cut = offset.and_then(|n| {
        let mut units = 0;
        for (index, c) in current.char_indices() {
            if units >= n {
                return Some(index);
            }
            units += c.len_utf16();
        }
        (units == n).then_some(current.len())
    });
    let Some(cut) = cut else { return format!("{current}{text}") };
    if current[cut..].starts_with(text) {
        return current.to_string();
    }
    format!("{}{}", &current[..cut], text)
}

/// Drop a preamble the gateway repeats from the bubble just above.
fn strip_echo(previous: Option<&str>, text: &str) -> String {
    let (trimmed, previous) = (text.trim(), previous.unwrap_or("").trim());
    if trimmed.is_empty() || previous.is_empty() {
        return text.to_string();
    }
    match trimmed.strip_prefix(previous) {
        Some("") => String::new(),
        Some(rest) if rest.starts_with(char::is_whitespace) => rest.trim_start().to_string(),
        _ => text.to_string(),
    }
}

impl Transcript {
    pub fn from_rows(rows: &[Value]) -> Self {
        let mut calls: HashMap<String, (String, String)> = HashMap::new();
        for row in rows {
            let parsed;
            let list = match &row["tool_calls"] {
                Value::String(raw) => {
                    parsed = serde_json::from_str::<Value>(raw).unwrap_or(Value::Null);
                    &parsed
                }
                other => other,
            };
            for call in list.as_array().into_iter().flatten() {
                let Some(id) = first_present(call, &["id", "call_id", "tool_call_id"]).as_str() else {
                    continue;
                };
                let function = &call["function"];
                let args = match &function["arguments"] {
                    Value::String(raw) => raw.clone(),
                    Value::Null => String::new(),
                    other => other.to_string(),
                };
                calls
                    .entry(id.to_string())
                    .or_insert((function["name"].as_str().unwrap_or("").to_string(), args));
            }
        }

        let mut messages: Vec<Message> = Vec::new();
        let mut called = 0.0;
        for row in rows {
            if row["display_kind"] == "hidden" {
                continue;
            }
            let role = row["role"].as_str().unwrap_or("");
            let call_id = row["tool_call_id"].as_str().unwrap_or("");
            let name = first_present(row, &["name", "tool_name"]).as_str().unwrap_or("");
            let text = text_of(row);
            let timestamp = seconds(first_present(row, &["timestamp", "created_at", "createdAt"]));
            let speaker = matches!(role, "user" | "assistant");
            if matches!(role, "tool" | "function") || !call_id.is_empty() || (!name.is_empty() && !speaker) {
                if messages.last().is_none_or(|m| m.role != Role::Assistant) {
                    messages.push(Message::new(
                        format!("h-{}", messages.len()),
                        Role::Assistant,
                        String::new(),
                    ));
                }
                let host = messages.last_mut().unwrap();
                let call = calls.get(call_id);
                let own_args = preview(first_present(row, &["args", "arguments"]));
                host.tools.push(Tool {
                    id: call_id.to_string(),
                    name: Some(name)
                        .filter(|n| !n.is_empty())
                        .or(call.map(|c| c.0.as_str()).filter(|n| !n.is_empty()))
                        .unwrap_or("tool")
                        .to_string(),
                    args: if own_args.is_empty() {
                        call.map(|c| clip(&c.1, 4000)).unwrap_or_default()
                    } else {
                        own_args
                    },
                    result: clip(&text, 4000),
                    running: false,
                    at: host.text.len(),
                    started: called,
                    finished: timestamp,
                });
                continue;
            }
            let (role, mut text, media) = match role {
                "user" => {
                    let (notices, typed) = notice::of_row(row, &text);
                    for notice in notices {
                        messages.push(Message {
                            timestamp,
                            notice: Some(notice),
                            ..Message::new(format!("notice-{}", messages.len()), Role::Notice, String::new())
                        });
                    }
                    let (text, media) = split_user(&typed);
                    (Role::User, text, media)
                }
                "assistant" => (Role::Assistant, text, vec![]),
                _ => continue,
            };
            // Most steps of a turn carry only reasoning and calls, no text.
            let mut thoughts = Vec::new();
            if role == Role::Assistant {
                called = timestamp;
                let (thought, said) = reasoning_of(row);
                if !thought.is_empty() {
                    thoughts.push(Thought { text: thought, after: 0, at: 0 });
                }
                if !said.is_empty() {
                    text = said;
                }
            }
            if text.trim().is_empty() && media.is_empty() && thoughts.is_empty() {
                continue;
            }
            let id = match &row["row_id"] {
                Value::Null => format!("h-{}", messages.len()),
                id => format!("row-{id}"),
            };
            let reply = if role == Role::User { reply_of(&row["display_metadata"]) } else { None };
            messages.push(Message { media, reply, timestamp, thoughts, ..Message::new(id, role, text) });
        }
        Self { messages: messages.into_iter().map(Arc::new).collect(), ..Default::default() }
    }

    /// The step that just began a call may have said its preamble as a thought.
    /// Only the stored row tells the two apart.
    pub fn may_hide_preamble(&self) -> bool {
        self.messages.last().filter(|m| m.pending).is_some_and(|m| m.hidden_preamble().is_some())
    }

    /// Take the preamble out of the thought, as the stored rows have it.
    pub fn reveal_preamble(&mut self, rows: &[Value]) -> bool {
        let Some(message) = self.messages.last_mut().filter(|m| m.pending) else { return false };
        let Some(which) = message.hidden_preamble() else { return false };
        let live = one_line(&message.thoughts[which].text);
        let step = rows.iter().filter(|row| row["role"] == "assistant").map(reasoning_of);
        let Some((thought, said)) =
            step.into_iter().find(|(a, b)| !b.is_empty() && one_line(&format!("{a} {b}")) == live)
        else {
            return false;
        };
        let message = Arc::make_mut(message);
        let (end, after) = (message.text.len(), message.thoughts[which].after);
        if message.segments.is_empty() && !message.text.is_empty() {
            message.segments.push(("before".into(), message.text.clone()));
        }
        message.segments.push((format!("preamble:{after}"), said.clone()));
        if !message.text.is_empty() {
            message.text.push_str("\n\n");
        }
        message.text.push_str(&said);
        message.thoughts[which].text = thought;
        let now = message.text.len();
        message.tools.iter_mut().skip(after).filter(|t| t.at == end).for_each(|t| t.at = now);
        message.thoughts.iter_mut().skip(which + 1).filter(|t| t.at == end).for_each(|t| t.at = now);
        true
    }

    pub fn push_user(&mut self, id: String, text: &str, media: Vec<Media>, reply: Option<ReplyTo>) {
        let (text, _) = split_user(text);
        self.messages.push(Arc::new(Message {
            media,
            reply,
            timestamp: now(),
            ..Message::new(id, Role::User, text)
        }));
        self.streaming = true;
    }

    /// A steer Hermes has read: what follows answers it, so it goes in between.
    pub fn steered(&mut self, id: String, text: &str) {
        if let Some(message) = self.messages.last_mut().filter(|m| m.pending) {
            Arc::make_mut(message).pending = false;
        }
        let (text, _) = split_user(text);
        let message = Message { timestamp: now(), ..Message::new(id, Role::User, text) };
        self.messages.push(Arc::new(message));
    }

    pub fn fail(&mut self, id: &str, error: &str) {
        if let Some(message) = self.messages.iter_mut().find(|m| m.id == id) {
            Arc::make_mut(message).error = error.to_string();
        }
        self.streaming = false;
    }

    /// The turn is over: nothing may keep spinning.
    pub fn settle(&mut self) {
        self.streaming = false;
        self.status.clear();
        for message in &mut self.messages {
            if message.pending || message.tools.iter().any(|t| t.running) {
                let message = Arc::make_mut(message);
                message.pending = false;
                for tool in message.tools.iter_mut().filter(|t| t.running) {
                    tool.running = false;
                    tool.finished = now();
                }
            }
        }
    }

    fn assistant(&mut self) -> &mut Message {
        if !self.messages.last().is_some_and(|m| m.role == Role::Assistant && m.pending) {
            self.counter += 1;
            let mut message = Message::new(format!("live-{}", self.counter), Role::Assistant, String::new());
            message.pending = true;
            message.timestamp = now();
            self.messages.push(Arc::new(message));
        }
        self.streaming = true;
        Arc::make_mut(self.messages.last_mut().unwrap())
    }

    /// Text of the finished assistant bubble above the pending one.
    fn previous(&self) -> Option<String> {
        let pending = self.messages.last().is_some_and(|m| m.role == Role::Assistant && m.pending);
        let end = self.messages.len() - usize::from(pending);
        let message = self.messages[..end].iter().rfind(|m| !m.id.starts_with(STEER))?;
        (message.role == Role::Assistant && !message.pending).then(|| message.text.clone())
    }

    /// Apply one live event; returns whether anything visible changed.
    pub fn apply(&mut self, kind: &str, payload: &Value) -> bool {
        match kind {
            "message.delta" | "message.interim" => self.write(kind == "message.interim", payload),
            "thinking.delta" => {
                let text = first_present(payload, &["text", "delta"]).as_str().unwrap_or("");
                self.status = text.trim().trim_end_matches('.').to_string();
                self.streaming = true;
            }
            "thinking.complete" => self.status.clear(),
            "reasoning.delta" | "reasoning.complete" => self.think(kind == "reasoning.complete", payload),
            "tool.generating" | "tool.start" => self.tool_start(kind == "tool.start", payload),
            "tool.complete" | "tool.progress" => self.tool_update(kind == "tool.complete", payload),
            "message.complete" => self.complete(payload),
            "error" => {
                let text = first_present(payload, &["message", "error"])
                    .as_str()
                    .unwrap_or("Hermes reported an error.");
                let text = text.to_string();
                self.assistant().error = text;
                self.settle();
            }
            _ => return false,
        }
        true
    }

    fn write(&mut self, interim: bool, payload: &Value) {
        self.streaming = true;
        let Some(text) = payload["text"].as_str() else { return };
        let started = self.messages.last().is_some_and(|m| m.pending && !m.text.trim().is_empty());
        // An interim frame seals a segment whose deltas already arrived.
        if interim && started && payload["already_streamed"] == true {
            return;
        }
        let previous = self.previous();
        let text = if started { text.to_string() } else { strip_echo(previous.as_deref(), text) };
        if text.is_empty() {
            return;
        }
        let key = format!(
            "{}:{}",
            payload["turn_id"].as_str().unwrap_or("turn"),
            payload["segment"].as_i64().unwrap_or(if interim { 1000 } else { 0 })
        );
        let offset = payload["offset"].as_u64().map(|n| n as usize);
        let message = self.assistant();
        let index = match message.segments.iter().position(|(k, _)| *k == key) {
            Some(index) => index,
            None => {
                let seed = if message.segments.is_empty() { message.text.clone() } else { String::new() };
                message.segments.push((key, seed));
                message.segments.len() - 1
            }
        };
        let current = &message.segments[index].1;
        let next = if interim && offset.is_none() {
            if !current.trim().is_empty() && current.trim().ends_with(text.trim()) {
                return;
            }
            text
        } else {
            apply_delta(current, &text, offset)
        };
        message.segments[index].1 = next;

        let mut parts: Vec<String> = Vec::new();
        for (_, segment) in &message.segments {
            let segment = strip_echo(parts.last().map(String::as_str), segment.trim());
            if !segment.is_empty() && parts.last().is_none_or(|p| !p.ends_with(&segment)) {
                parts.push(segment);
            }
        }
        message.text = strip_echo(previous.as_deref(), &parts.join("\n\n"));
        self.status.clear();
    }

    fn think(&mut self, whole: bool, payload: &Value) {
        self.streaming = true;
        let Some(text) = first_present(payload, &["text", "delta", "reasoning", "thinking"]).as_str() else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let offset = payload["offset"].as_u64().map(|n| n as usize);
        let message = self.assistant();
        let (after, at) = (message.tools.len(), message.text.len());
        match message.thoughts.last_mut().filter(|thought| thought.after == after) {
            Some(last) if whole => last.text = text.to_string(),
            Some(last) => last.text = apply_delta(&last.text, text, offset),
            None => message.thoughts.push(Thought { text: text.to_string(), after, at }),
        }
    }

    fn tool_start(&mut self, started: bool, payload: &Value) {
        let name = bare(first_present(payload, &["name", "tool"]).as_str().unwrap_or("tool")).to_string();
        let message = self.assistant();
        let placeholder =
            message.tools.iter().rposition(|t| t.running && t.id.starts_with("gen:") && t.name == name);
        if !started {
            if placeholder.is_none() {
                let (id, at) = (format!("gen:{}", message.tools.len()), message.text.len());
                message.tools.push(Tool {
                    id,
                    name,
                    args: String::new(),
                    result: String::new(),
                    running: true,
                    at,
                    started: now(),
                    finished: 0.0,
                });
            }
            return;
        }
        let id = match first_present(payload, &["tool_id", "id"]).as_str() {
            Some(id) => id.to_string(),
            None => format!("tool-{}", message.tools.len()),
        };
        let args = preview(first_present(payload, &["args", "args_text", "preview", "context"]));
        match message.tools.iter().position(|t| t.id == id).or(placeholder) {
            Some(index) => {
                let tool = &mut message.tools[index];
                tool.id = id;
                tool.running = true;
                if !args.is_empty() {
                    tool.args = args;
                }
            }
            None => {
                let at = message.text.len();
                let (started, finished) = (now(), 0.0);
                message.tools.push(Tool {
                    id,
                    name,
                    args,
                    result: String::new(),
                    running: true,
                    at,
                    started,
                    finished,
                });
            }
        }
    }

    fn tool_update(&mut self, done: bool, payload: &Value) {
        let id = first_present(payload, &["tool_id", "id"]).as_str().unwrap_or("").to_string();
        let name = bare(payload["name"].as_str().unwrap_or("tool")).to_string();
        // A late completion belongs to the bubble that owns the call.
        let owner =
            self.messages.iter().rposition(|m| m.tools.iter().any(|t| !id.is_empty() && t.id == id)).or_else(
                || self.messages.iter().rposition(|m| m.tools.iter().any(|t| t.running && t.name == name)),
            );
        let message = match owner {
            Some(index) => Arc::make_mut(&mut self.messages[index]),
            None => self.assistant(),
        };
        let index = message
            .tools
            .iter()
            .position(|t| !id.is_empty() && t.id == id)
            .or_else(|| message.tools.iter().rposition(|t| t.running && t.name == name))
            .unwrap_or_else(|| {
                let at = message.text.len();
                message.tools.push(Tool {
                    id: id.clone(),
                    name: name.clone(),
                    args: String::new(),
                    result: String::new(),
                    running: true,
                    at,
                    started: now(),
                    finished: 0.0,
                });
                message.tools.len() - 1
            });
        let tool = &mut message.tools[index];
        if done {
            tool.running = false;
            tool.finished = now();
            tool.result = preview(first_present(payload, &["summary", "result_text", "result", "preview"]));
            if !payload["args"].is_null() {
                tool.args = preview(&payload["args"]);
            }
        } else if let Some(text) = payload["message"].as_str().filter(|t| !t.is_empty()) {
            tool.result = clip(text, 4000);
        }
        self.streaming = true;
    }

    fn complete(&mut self, payload: &Value) {
        let previous = self.previous();
        let full =
            payload["text"].as_str().filter(|t| !t.trim().is_empty() && payload["response_reused"] != true);
        if !self.messages.last().is_some_and(|m| m.pending) {
            // A repeat of the finished bubble must not open an empty one.
            let fresh = full.map(|t| strip_echo(previous.as_deref(), t)).is_some_and(|t| !t.is_empty());
            if !fresh && payload["error"].as_str().is_none_or(str::is_empty) {
                self.settle();
                return;
            }
        }
        let message = self.assistant();
        if let Some(full) = full {
            let text = strip_echo(previous.as_deref(), full);
            message.segments.clear();
            // Offsets only stay meaningful when the answer continues the stream.
            if message.text.is_empty() || !text.starts_with(message.text.as_str()) {
                message.tools.iter_mut().for_each(|t| t.at = 0);
                message.thoughts.iter_mut().for_each(|t| t.at = 0);
            }
            message.text = text;
        }
        if let Some(error) = payload["error"].as_str().filter(|e| !e.is_empty()) {
            message.error = error.to_string();
        } else if matches!(payload["status"].as_str(), Some("failed" | "error")) {
            message.error = payload["failure_reason"]
                .as_str()
                .unwrap_or("Hermes could not finish this reply.")
                .to_string();
        }
        self.settle();
    }
}

fn key(name: &str) -> String {
    name.to_lowercase().replace(['_', '-'], "")
}

/// What a stored step thought, and what it said although it came as a thought.
///
/// Claude at times sends the words before a call as a second block of thinking
/// and leaves the reply empty. Hermes stores all blocks joined and then each
/// one again.
fn reasoning_of(row: &Value) -> (String, String) {
    let whole = ["reasoning_content", "reasoning"].iter().filter_map(|key| row[*key].as_str());
    let Some(whole) = whole.map(str::trim).find(|text| !text.is_empty()) else { return Default::default() };
    let details = match &row["reasoning_details"] {
        Value::String(text) => serde_json::from_str(text).unwrap_or_default(),
        other => other.clone(),
    };
    let mut blocks: Vec<String> = details
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "thinking")
        .filter_map(|block| block["thinking"].as_str())
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
        .collect();
    if blocks.len() < 2 {
        let parts: Vec<&str> = whole.split("\n\n\n\n").map(str::trim).filter(|p| !p.is_empty()).collect();
        let (first, second) = parts.split_at(parts.len() / 2);
        if first.len() < 2 || first != second {
            return (whole.to_string(), String::new());
        }
        blocks = first.iter().map(|part| part.to_string()).collect();
    }
    let calls = match &row["tool_calls"] {
        Value::Array(calls) => !calls.is_empty(),
        Value::String(calls) => calls.trim_start().starts_with("[{"),
        _ => false,
    };
    let silent = row["content"].as_str().is_none_or(|text| text.trim().is_empty());
    let said = if calls && silent { blocks.pop().unwrap_or_default() } else { String::new() };
    (blocks.join("\n\n"), said)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One line saying what a call did: its real argument, never its output.
pub fn tool_summary(tool: &Tool) -> String {
    let args: Value = serde_json::from_str(&tool.args).unwrap_or(Value::Null);
    let first =
        |keys: &[&str]| keys.iter().filter_map(|k| args[*k].as_str()).map(one_line).find(|s| !s.is_empty());
    let base = |path: String| path.rsplit(['/', '\\']).find(|p| !p.is_empty()).unwrap_or("").to_string();
    let path = || first(&["path", "file", "filepath"]).map(base);
    let line = match key(&tool.name).as_str() {
        "readfile" => path().map(|path| match args["offset"].as_u64() {
            Some(offset) if offset > 0 => format!("{path}:{offset}"),
            _ => path,
        }),
        "patch" | "writefile" | "editfile" => path(),
        "visionanalyze" => first(&["image_url", "image", "url"]).map(base),
        "websearch" | "searchfiles" | "sessionsearchrecall" => first(&["query", "pattern"]),
        "clarify" => first(&["question", "prompt"]),
        "memory" => {
            let parts = [first(&["action"]), first(&["content", "query", "target"])];
            Some(parts.into_iter().flatten().collect::<Vec<_>>().join(": "))
        }
        _ => first(&["command", "code", "query", "path", "url", "prompt", "text", "content", "name"]),
    };
    let line = line.unwrap_or_else(|| if args.is_null() { one_line(&tool.args) } else { String::new() });
    clip(&line, 160)
}

/// What a call is, in words; the same as in the main app.
pub fn tool_label(name: &str) -> String {
    let label = match key(name).as_str() {
        "terminal" | "bash" | "shell" | "runcommand" => "Ran command",
        "executecode" => "Ran code",
        "patch" => "Patch",
        "writefile" => "Write file",
        "editfile" => "Edit file",
        "readfile" => "Read file",
        "searchfiles" => "Searched files",
        "websearch" => "Web search",
        "webextract" => "Read web page",
        "visionanalyze" => "Looked at image",
        "memory" => "Memory",
        "cronjobmanage" => "Scheduled job",
        "todolist" => "Todo list",
        "processmanage" => "Process",
        "delegatetask" => "Subagent",
        "imagegenerate" => "Image",
        "skillslist" | "skillview" | "skillmanage" => "Skills",
        "clarify" => "Clarify",
        _ => return name.replace(['_', '-'], " "),
    };
    label.into()
}

/// The family a call belongs to, which decides its icon.
pub fn tool_family(name: &str) -> &'static str {
    match key(name).as_str() {
        "terminal" | "bash" | "shell" | "runcommand" | "executecode" | "processmanage" => "terminal",
        "patch" | "writefile" | "editfile" => "edit",
        "readfile" => "file",
        "listfiles" | "searchfiles" => "files",
        "websearch" | "sessionsearchrecall" | "skillview" | "skillslist" | "skillmanage" => "search",
        "webextract" | "browserexec" | "browsercdp" | "browsernavigate" | "browserclick" => "globe",
        "visionanalyze" | "museedit" => "eye",
        "cronjobmanage" | "todo" | "todolist" => "clock",
        "clarify" | "askuser" => "question",
        "imagegenerate" | "imggenerate" => "image",
        _ => "tools",
    }
}

pub fn is_delegate(name: &str) -> bool {
    key(name).contains("delegate")
}

/// One step of a todo list; the state is counted as in `agents`.
#[derive(Clone, Debug, PartialEq)]
pub struct Todo {
    pub id: String,
    pub text: String,
    pub state: i32,
    /// Below another step.
    pub nested: bool,
}

/// The newest todo list among these calls. A call may carry only the steps it
/// changed, so its result, the whole list, is read first.
pub fn todos_of(tools: &[&Tool]) -> Option<Vec<Todo>> {
    let named = |tool: &&&Tool| ["todo", "plan", "steps"].iter().any(|word| key(&tool.name).contains(word));
    tools.iter().rev().filter(named).find_map(|tool| {
        [&tool.result, &tool.args].into_iter().find_map(|raw| {
            let value: Value = serde_json::from_str(raw).ok()?;
            let list = ["todos", "items", "steps", "plan"].iter().find_map(|key| value[*key].as_array())?;
            let steps = list.iter().enumerate().filter_map(|(index, step)| {
                let text = ["content", "title", "text", "label", "task"]
                    .iter()
                    .find_map(|key| step[*key].as_str())?;
                Some(Todo {
                    id: step["id"].as_str().map_or_else(|| index.to_string(), str::to_string),
                    text: one_line(text),
                    state: match step["status"].as_str().unwrap_or("") {
                        "completed" | "done" => 2,
                        "in_progress" | "running" | "active" => 1,
                        "cancelled" | "canceled" => 3,
                        _ => 0,
                    },
                    nested: step["parent"].as_str().is_some_and(|parent| !parent.is_empty()),
                })
            });
            let mut steps: Vec<Todo> = steps.filter(|step| !step.text.is_empty()).collect();
            // Steps added later come last; show each below the one it belongs to.
            let parents: Vec<(String, String)> = list
                .iter()
                .filter_map(|step| {
                    Some((step["id"].as_str()?.to_string(), step["parent"].as_str()?.to_string()))
                })
                .collect();
            for (id, parent) in &parents {
                let place = |steps: &[Todo], id: &str| steps.iter().position(|step| step.id == id);
                let Some(from) = place(&steps, id) else { continue };
                let step = steps.remove(from);
                let to = place(&steps, parent).map(|at| {
                    let below = steps[at + 1..].iter();
                    let family = |s: &&Todo| parents.iter().any(|(id, p)| *id == s.id && p == parent);
                    at + 1 + below.take_while(family).count()
                });
                steps.insert(to.unwrap_or(from), step);
            }
            Some(steps).filter(|steps| !steps.is_empty())
        })
    })
}

/// Lines added and removed by a call that edited a file.
pub fn tool_diff(tool: &Tool) -> (i32, i32) {
    if tool.running || !matches!(key(&tool.name).as_str(), "patch" | "writefile" | "editfile" | "applypatch")
    {
        return (0, 0);
    }
    let parsed: Value = serde_json::from_str(&tool.result).unwrap_or(Value::Null);
    // A long result is cut off and no longer parses, but its diff still counts.
    let raw = parsed["diff"].as_str().map(str::to_string).unwrap_or_else(|| tool.result.replace("\\n", "\n"));
    if !raw.lines().any(|line| line.starts_with("@@")) {
        return (0, 0);
    }
    let count = |mark: char, header: &str| {
        raw.lines().filter(|line| line.starts_with(mark) && !line.starts_with(header)).count() as i32
    };
    (count('+', "+++"), count('-', "---"))
}

/// One side of a call, ready to show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    pub text: String,
    pub lang: String,
}

/// `key: value` lines, with long texts below their key.
fn readable(value: &Value) -> Option<Detail> {
    let fields = value.as_object().filter(|fields| !fields.is_empty())?;
    let lines = fields.iter().map(|(key, value)| match value {
        Value::String(text) if text.contains('\n') => {
            let lines: Vec<String> = text.trim_end().lines().map(|line| format!("  {line}")).collect();
            format!("{key}:\n{}", lines.join("\n"))
        }
        Value::String(text) => format!("{key}: {text}"),
        Value::Array(_) | Value::Object(_) => {
            format!("{key}: {}", serde_json::to_string_pretty(value).unwrap_or_default())
        }
        other => format!("{key}: {other}"),
    });
    Some(Detail { text: lines.collect::<Vec<_>>().join("\n"), lang: "yaml".into() })
}

/// The text of one string field of JSON that was cut off and no longer parses.
fn salvaged(raw: &str, key: &str) -> Option<String> {
    let start = raw.find(&format!("\"{key}\": \""))? + key.len() + 5;
    let (mut end, mut escaped) = (raw.len(), false);
    for (index, c) in raw[start..].char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => {
                end = start + index;
                break;
            }
            _ => {}
        }
    }
    // A cut can fall inside an escape such as \u00e9.
    let body = &raw[start..end];
    (0..7).find_map(|cut| {
        let cut = body.len().checked_sub(cut).filter(|at| body.is_char_boundary(*at))?;
        serde_json::from_str(&format!("\"{}\"", &body[..cut])).ok()
    })
}

/// Arguments and result as a reader wants them: the bare command or output
/// where there is one, readable fields otherwise.
pub fn tool_details(tool: &Tool) -> (Detail, Detail) {
    let family = tool_family(&tool.name);
    let args: Value = serde_json::from_str(&tool.args).unwrap_or(Value::Null);
    let lone = |value: &Value, keys: &[&str]| {
        keys.iter()
            .find_map(|k| value[*k].as_str())
            .filter(|t| !t.trim().is_empty())
            .map(|t| t.trim_end().to_string())
    };
    let plain = |raw: &str, lang: &str| Detail { text: raw.trim().to_string(), lang: lang.into() };

    let input = match lone(&args, if family == "terminal" { &["command", "code"] } else { &[] }) {
        Some(text) => Detail { text, lang: if args["code"].is_string() { "py" } else { "sh" }.into() },
        None => readable(&args).unwrap_or_else(|| plain(&tool.args, "")),
    };
    let keys: &[&str] =
        if family == "edit" { &["diff", "error"] } else { &["output", "content", "stdout", "error"] };
    let lang = match family {
        "edit" => "diff",
        "file" => crate::code::lang_of(args["path"].as_str().unwrap_or("")),
        _ => "log",
    };
    let output = match serde_json::from_str::<Value>(&tool.result) {
        Ok(value) => match (lone(&value, keys), value.as_str()) {
            (Some(text), _) => Detail { text, lang: lang.into() },
            (None, Some(text)) => plain(text, lang),
            // Nothing was printed.
            (None, None) if family == "terminal" && value["output"] == "" => Detail::default(),
            _ => plain(&serde_json::to_string_pretty(&value).unwrap_or_default(), "json"),
        },
        Err(_) => match keys.iter().find_map(|key| salvaged(&tool.result, key)) {
            Some(text) => plain(&text, lang),
            None => plain(&tool.result, lang),
        },
    };
    (input, output)
}

/// How a command ended, when that was not well.
pub fn tool_exit(tool: &Tool) -> Option<i64> {
    let value: Value = serde_json::from_str(&tool.result).unwrap_or(Value::Null);
    value["exit_code"].as_i64().filter(|code| *code != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn text(t: &Transcript) -> Vec<&str> {
        t.messages.iter().map(|m| m.text.as_str()).collect()
    }

    #[test]
    fn deltas_accumulate_and_replays_are_ignored() {
        let mut t = Transcript::default();
        t.apply("message.delta", &json!({"text": "Hal💖", "offset": 0, "turn_id": "a", "segment": 0}));
        assert_eq!(apply_delta("Hal💖", "!", Some(5)), "Hal💖!");
        t = Transcript::default();
        t.apply("message.delta", &json!({"text": "Halo ♡", "offset": 0, "turn_id": "a", "segment": 0}));
        t.apply("message.delta", &json!({"text": " dunia", "offset": 6, "turn_id": "a", "segment": 0}));
        t.apply("message.delta", &json!({"text": " dunia", "offset": 6, "turn_id": "a", "segment": 0}));
        t.apply(
            "message.interim",
            &json!({"text": "Halo ♡ dunia", "already_streamed": true, "turn_id": "a", "segment": 0}),
        );
        assert_eq!(text(&t), ["Halo ♡ dunia"]);
        assert!(t.streaming);
        t.apply("message.complete", &json!({"text": "Halo ♡ dunia!"}));
        assert_eq!(text(&t), ["Halo ♡ dunia!"]);
        assert!(!t.streaming && !t.messages[0].pending);
    }

    #[test]
    fn an_echoed_preamble_is_not_shown_twice() {
        let mut t = Transcript::default();
        t.apply("message.delta", &json!({"text": "Aku cek dulu."}));
        t.apply("message.complete", &json!({"text": "Aku cek dulu."}));
        t.apply("tool.start", &json!({"tool_id": "1", "name": "terminal", "args": {"command": "ls"}}));
        t.apply("message.interim", &json!({"text": "Aku cek dulu."}));
        t.apply("tool.complete", &json!({"tool_id": "1", "name": "terminal", "result": "ok"}));
        t.apply("message.complete", &json!({"text": "Aku cek dulu.\n\nBeres."}));
        t.apply("message.complete", &json!({"text": "Beres."}));
        assert_eq!(text(&t), ["Aku cek dulu.", "Beres."]);
        assert_eq!(tool_summary(&t.messages[1].tools[0]), "ls");
        assert!(!t.messages[1].tools[0].running);
    }

    #[test]
    fn an_announced_claude_call_is_the_one_that_runs() {
        let mut t = Transcript::default();
        t.apply("tool.generating", &json!({"name": "mcp__terminal"}));
        t.apply("tool.start", &json!({"tool_id": "x", "name": "terminal"}));
        t.apply("tool.complete", &json!({"tool_id": "x", "name": "terminal", "result": "ok"}));
        assert_eq!(t.messages[0].tools.len(), 1);
        assert!(!t.messages[0].tools[0].running);
        assert_eq!(bare("mcp__rea__xrefs"), "mcp__rea__xrefs");
    }

    #[test]
    fn generating_placeholder_becomes_the_real_call() {
        let mut t = Transcript::default();
        t.apply("tool.generating", &json!({"name": "read_file"}));
        t.apply("tool.start", &json!({"tool_id": "x", "name": "read_file", "args": {"path": "/a/b.rs"}}));
        assert_eq!(t.messages[0].tools.len(), 1);
        assert_eq!(tool_summary(&t.messages[0].tools[0]), "b.rs");
        t.settle();
        assert!(!t.messages[0].tools[0].running);
    }

    #[test]
    fn history_joins_calls_to_results_and_hides_wrappers() {
        let rows = [
            json!({"role": "user", "content": "[OUT-OF-BAND USER MESSAGE x] hai [/OUT-OF-BAND USER MESSAGE]\n@image:/tmp/a.png"}),
            json!({"role": "assistant", "content": "", "tool_calls": "[{\"id\":\"c1\",\"function\":{\"name\":\"terminal\",\"arguments\":\"{\\\"command\\\":\\\"pwd\\\"}\"}}]"}),
            json!({"role": "tool", "tool_call_id": "c1", "content": "/home"}),
            json!({"role": "user", "content": "internal", "display_kind": "hidden"}),
            json!({"role": "assistant", "content": "Selesai", "row_id": 9}),
        ];
        let t = Transcript::from_rows(&rows);
        assert_eq!(text(&t), ["hai", "", "Selesai"]);
        assert_eq!(t.messages[0].media, [Media::at("/tmp/a.png")]);
        assert_eq!(t.messages[1].tools[0].name, "terminal");
        assert_eq!(tool_summary(&t.messages[1].tools[0]), "pwd");
        assert_eq!(t.messages[2].id, "row-9");
    }

    #[test]
    fn media_tags_become_files() {
        let (text, media) =
            split_media("Ini:\n\nMEDIA:/x/setup.exe\n\nlalu `MEDIA:/y` dan MEDIA:/z/a.png", false);
        assert_eq!(text, "Ini:\n\n\n\nlalu `MEDIA:/y` dan ");
        assert_eq!(media, [Media::at("/x/setup.exe"), Media::at("/z/a.png")]);
        assert_eq!(split_media("ya MEDIA:/x/se", true), ("ya ".into(), vec![]));
    }

    #[test]
    fn injected_file_contents_are_hidden() {
        let raw = "@file:/a/memory.txt\n\n@image:/b/x.png\n\n- seret\n\n--- Attached Context ---\n\n📄 @file:/a/memory.txt (42 tokens)\n```\ncpu\n```";
        let (text, media) = split_user(raw);
        assert_eq!(text, "- seret");
        assert_eq!(
            media.iter().map(|m| (m.name.as_str(), m.image)).collect::<Vec<_>>(),
            [("memory.txt", false), ("x.png", true)]
        );
        assert_eq!(
            split_user("aku nulis --- Attached Context --- di tengah").0,
            "aku nulis --- Attached Context --- di tengah"
        );
        assert_eq!(seconds(&json!(1_766_750_040_000i64)), 1_766_750_040.0);
    }

    #[test]
    fn reasoning_keeps_its_place_between_calls() {
        let mut t = Transcript::default();
        t.apply("reasoning.delta", &json!({"text": "Cek ", "offset": 0}));
        t.apply("reasoning.delta", &json!({"text": "dulu", "offset": 4}));
        t.apply("reasoning.delta", &json!({"text": ""}));
        t.apply("tool.start", &json!({"tool_id": "1", "name": "terminal", "args": {"command": "ls"}}));
        t.apply("tool.complete", &json!({"tool_id": "1", "name": "terminal", "result": "ok"}));
        t.apply("reasoning.delta", &json!({"text": "Beres"}));
        let thoughts: Vec<_> = t.messages[0].thoughts.iter().map(|x| (x.text.as_str(), x.after)).collect();
        assert_eq!(thoughts, [("Cek dulu", 0), ("Beres", 1)]);

        let rows = [
            json!({"role": "assistant", "content": "", "reasoning_content": " Pikir ", "timestamp": 10, "tool_calls": [{"id": "c", "function": {"name": "terminal", "arguments": "{}"}}]}),
            json!({"role": "tool", "tool_call_id": "c", "content": "x", "timestamp": 14}),
            json!({"role": "assistant", "content": "Jadi", "reasoning_content": "Akhir", "timestamp": 15}),
        ];
        let t = Transcript::from_rows(&rows);
        assert_eq!(t.messages.len(), 2);
        assert_eq!((t.messages[0].thoughts[0].text.as_str(), t.messages[0].tools.len()), ("Pikir", 1));
        assert_eq!((t.messages[0].tools[0].started, t.messages[0].tools[0].finished), (10.0, 14.0));
        assert_eq!(t.messages[1].thoughts[0].text, "Akhir");
    }

    #[test]
    fn calls_are_described_for_people() {
        let tool = |name: &str, args: Value, result: &str| Tool {
            id: "1".into(),
            name: name.into(),
            args: args.to_string(),
            result: result.into(),
            running: false,
            at: 0,
            started: 0.0,
            finished: 0.0,
        };
        let read = tool("read_file", json!({"path": "/a/b.rs", "offset": 40}), "");
        assert_eq!((tool_label(&read.name).as_str(), tool_summary(&read).as_str()), ("Read file", "b.rs:40"));
        let patch =
            tool("patch", json!({"path": "x"}), r#"{"diff": "--- a\n+++ b\n@@ -1 +1,2 @@\n-a\n+b\n+c"}"#);
        assert_eq!(tool_diff(&patch), (2, 1));
        let run =
            tool("terminal", json!({"command": "ls\npwd"}), r#"{"output": "satu\ndua\n", "exit_code": 0}"#);
        let (input, output) = tool_details(&run);
        assert_eq!((input.text.as_str(), input.lang.as_str()), ("ls\npwd", "sh"));
        assert_eq!((output.text.as_str(), output.lang.as_str()), ("satu\ndua", "log"));
        assert_eq!(tool_details(&read).0.text, "offset: 40\npath: /a/b.rs");
        let cut = tool("terminal", json!({"command": "ls"}), "{\"output\": \"satu\\ndu\\u00");
        assert_eq!(tool_details(&cut).1.text, "satu\ndu");
        let failed = tool("terminal", json!({"command": "x"}), r#"{"output": "", "exit_code": 2}"#);
        assert_eq!((tool_exit(&failed), tool_details(&failed).1.text.as_str()), (Some(2), ""));
        assert_eq!(tool_diff(&run), (0, 0));
    }

    #[test]
    fn todo_steps_stand_below_their_parent() {
        let tool = |name: &str, args: Value, result: &str| Tool {
            id: "1".into(),
            name: name.into(),
            args: args.to_string(),
            result: result.into(),
            running: false,
            at: 0,
            started: 0.0,
            finished: 0.0,
        };
        let whole = json!({"todos": [
            {"id": "a", "content": "Satu", "status": "completed"}, {"id": "b", "content": "Dua", "status": "in_progress"},
            {"id": "a2", "content": "Anak dua", "status": "pending", "parent": "a"}, {"id": "a1", "content": "Anak satu", "status": "cancelled", "parent": "a"}
        ]});
        let call = tool(
            "todo_list",
            json!({"todos": [{"id": "b", "content": "Dua", "status": "in_progress"}]}),
            &whole.to_string(),
        );
        let steps = todos_of(&[&tool("terminal", json!({}), "x"), &call]).unwrap();
        let seen: Vec<_> = steps.iter().map(|s| (s.id.as_str(), s.state, s.nested)).collect();
        assert_eq!(seen, [("a", 2, false), ("a2", 0, true), ("a1", 3, true), ("b", 1, false)]);
        let started =
            tool("todo_list", json!({"todos": [{"id": "b", "content": "Dua", "status": "pending"}]}), "");
        assert_eq!(todos_of(&[&started]).unwrap().len(), 1);
        assert_eq!(todos_of(&[&tool("terminal", json!({}), "x")]), None);
    }

    fn step(thinking: &str, said: &str, content: &str) -> Value {
        // The way Hermes stores two blocks.
        let (a, b) = (format!("{thinking}\n\n"), format!("{said}\n\n"));
        json!({
            "role": "assistant", "content": content, "timestamp": 10,
            "reasoning_content": format!("{a}\n\n{b}\n\n{a}\n\n{b}"),
            "tool_calls": [{"id": "c", "function": {"name": "terminal", "arguments": "{}"}}],
        })
    }

    #[test]
    fn a_preamble_sent_as_a_thought_is_said() {
        let mut row = step("One.\n\nTwo.", "Aku cek dulu.", "");
        assert_eq!(reasoning_of(&row), ("One.\n\nTwo.".into(), "Aku cek dulu.".into()));
        // Blocks that end without a gap are only told apart by the details.
        row["reasoning_content"] = "One.\n\nSaid\n\nOne.\n\nSaid".into();
        assert_eq!(reasoning_of(&row).1, "");
        row["reasoning_details"] =
            json!([{"type": "thinking", "thinking": "One."}, {"type": "thinking", "thinking": "Said"}]);
        assert_eq!(reasoning_of(&row), ("One.".into(), "Said".into()));
        row["reasoning_details"] = row["reasoning_details"].to_string().into();
        assert_eq!(reasoning_of(&row), ("One.".into(), "Said".into()));
        row["tool_calls"] = row["tool_calls"].to_string().into();
        assert_eq!(reasoning_of(&row).1, "Said");
        // With a reply of its own nothing moves, but nothing is repeated.
        assert_eq!(reasoning_of(&step("A", "B", "Halo")), ("A\n\nB".into(), String::new()));
        // One block stays as it is.
        let single = json!({"role": "assistant", "content": "", "reasoning_content": "A\n\nB", "tool_calls": [{"id": "c"}]});
        assert_eq!(reasoning_of(&single), ("A\n\nB".into(), String::new()));

        let t = Transcript::from_rows(&[step("Mikir", "Aku cek dulu.", "")]);
        assert_eq!(text(&t), ["Aku cek dulu."]);
        assert_eq!(t.messages[0].thoughts[0].text, "Mikir");
    }

    #[test]
    fn a_running_step_lets_go_of_its_preamble() {
        let mut t = Transcript::default();
        t.apply("reasoning.delta", &json!({"text": "One.\n\nTwo.\n\n"}));
        t.apply("reasoning.delta", &json!({"text": "Aku cek dulu.\n\n"}));
        assert!(!t.may_hide_preamble());
        t.apply("tool.start", &json!({"tool_id": "c", "name": "terminal"}));
        assert!(t.may_hide_preamble());
        assert!(!t.reveal_preamble(&[step("Lain", "Bukan ini.", "")]));
        assert!(t.reveal_preamble(&[step("One.\n\nTwo.", "Aku cek dulu.", "")]));
        let message = &t.messages[0];
        assert_eq!(
            (message.text.as_str(), message.thoughts[0].text.as_str()),
            ("Aku cek dulu.", "One.\n\nTwo.")
        );
        assert_eq!((message.thoughts[0].at, message.tools[0].at), (0, message.text.len()));
        assert!(!t.may_hide_preamble());
        // What is said next goes below it.
        t.apply("tool.complete", &json!({"tool_id": "c", "name": "terminal", "result": "ok"}));
        t.apply("message.delta", &json!({"text": "Lanjut", "offset": 0, "turn_id": "a", "segment": 1}));
        assert_eq!(text(&t), ["Aku cek dulu.\n\nLanjut"]);
    }
}
