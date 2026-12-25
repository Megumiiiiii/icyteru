//! Transcript state: stored rows and live gateway events, ported from
//! `shared/protocol.ts` (`historyFromRows`, `applyGatewayEvent`).

use std::{collections::HashMap, sync::Arc};

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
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
}

#[derive(Clone, Debug)]
pub struct Message {
    pub id: String,
    pub role: Role,
    pub text: String,
    pub tools: Vec<Tool>,
    pub pending: bool,
    pub error: String,
    segments: Vec<(String, String)>,
}

impl Message {
    fn new(id: String, role: Role, text: String) -> Self {
        Self { id, role, text, tools: vec![], pending: false, error: String::new(), segments: vec![] }
    }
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

/// The gateway wraps a steered message for the model; readers see what was typed.
fn strip_steer(text: &str) -> String {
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

/// `@image:` / `@file:` lines become one readable attachment line each.
pub fn user_text(text: &str) -> String {
    let text = strip_steer(text).replace("<konteks>", "").replace("</konteks>", "");
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let path = trimmed.strip_prefix("@image:").or_else(|| trimmed.strip_prefix("@file:"));
        match path.map(str::trim).filter(|p| !p.is_empty() && !p.contains(char::is_whitespace)) {
            Some(path) => {
                let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_string();
                if !seen.contains(&name) {
                    out.push(format!("[attachment: {name}]"));
                    seen.push(name);
                }
            }
            None => out.push(line.to_string()),
        }
    }
    out.join("\n").trim().to_string()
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
        for row in rows {
            if row["display_kind"] == "hidden" {
                continue;
            }
            let role = row["role"].as_str().unwrap_or("");
            let call_id = row["tool_call_id"].as_str().unwrap_or("");
            let name = first_present(row, &["name", "tool_name"]).as_str().unwrap_or("");
            let text = text_of(row);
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
                });
                continue;
            }
            let (role, text) = match role {
                "user" => (Role::User, user_text(&text)),
                "assistant" => (Role::Assistant, text),
                _ => continue,
            };
            if text.trim().is_empty() {
                continue;
            }
            let id = match &row["row_id"] {
                Value::Null => format!("h-{}", messages.len()),
                id => format!("row-{id}"),
            };
            messages.push(Message::new(id, role, text));
        }
        Self { messages: messages.into_iter().map(Arc::new).collect(), ..Default::default() }
    }

    pub fn push_user(&mut self, id: String, text: &str) {
        self.messages.push(Arc::new(Message::new(id, Role::User, user_text(text))));
        self.streaming = true;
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
                message.tools.iter_mut().for_each(|t| t.running = false);
            }
        }
    }

    fn assistant(&mut self) -> &mut Message {
        if !self.messages.last().is_some_and(|m| m.role == Role::Assistant && m.pending) {
            self.counter += 1;
            let mut message = Message::new(format!("live-{}", self.counter), Role::Assistant, String::new());
            message.pending = true;
            self.messages.push(Arc::new(message));
        }
        self.streaming = true;
        Arc::make_mut(self.messages.last_mut().unwrap())
    }

    /// Text of the finished assistant bubble above the pending one.
    fn previous(&self) -> Option<String> {
        let pending = self.messages.last().is_some_and(|m| m.role == Role::Assistant && m.pending);
        let index = self.messages.len().checked_sub(if pending { 2 } else { 1 })?;
        let message = &self.messages[index];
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
            "reasoning.delta" | "reasoning.complete" => self.streaming = true,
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

    fn tool_start(&mut self, started: bool, payload: &Value) {
        let name = first_present(payload, &["name", "tool"]).as_str().unwrap_or("tool").to_string();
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
                message.tools.push(Tool { id, name, args, result: String::new(), running: true, at });
            }
        }
    }

    fn tool_update(&mut self, done: bool, payload: &Value) {
        let id = first_present(payload, &["tool_id", "id"]).as_str().unwrap_or("").to_string();
        let name = payload["name"].as_str().unwrap_or("tool").to_string();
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
                });
                message.tools.len() - 1
            });
        let tool = &mut message.tools[index];
        if done {
            tool.running = false;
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

/// One line saying what a call did: its real argument, never its output.
pub fn tool_summary(tool: &Tool) -> String {
    let args: Value = serde_json::from_str(&tool.args).unwrap_or(Value::Null);
    let first = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| args[*k].as_str())
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    let base = |path: String| path.rsplit(['/', '\\']).find(|p| !p.is_empty()).unwrap_or("").to_string();
    let name = tool.name.to_lowercase().replace(['_', '-'], "");
    let line = match name.as_str() {
        "readfile" | "patch" | "writefile" | "editfile" => first(&["path", "file", "filepath"]).map(base),
        "visionanalyze" => first(&["image_url", "image", "url"]).map(base),
        _ => first(&[
            "command", "code", "query", "pattern", "question", "path", "url", "prompt", "text", "content",
            "name",
        ]),
    };
    let line = line.unwrap_or_else(|| {
        if args.is_null() {
            tool.args.split_whitespace().collect::<Vec<_>>().join(" ")
        } else {
            String::new()
        }
    });
    clip(&line, 160)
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
        assert_eq!(text(&t), ["hai \n[attachment: a.png]", "", "Selesai"]);
        assert_eq!(t.messages[1].tools[0].name, "terminal");
        assert_eq!(tool_summary(&t.messages[1].tools[0]), "pwd");
        assert_eq!(t.messages[2].id, "row-9");
    }
}
