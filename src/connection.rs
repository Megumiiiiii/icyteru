//! The connections card. The gateway streams complete snapshots of an open
//! operation, so the card only ever swaps one snapshot for a newer one.

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use serde_json::{Map, Value};
use slint::{ComponentHandle, VecModel};
use tokio::sync::mpsc;

use crate::{
    app::Shared,
    client::Command,
    ui::{AppWindow, ConnectionField, ConnectionRow},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: String,
    pub label: String,
    pub default: String,
    pub required: bool,
    pub secret: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub name: String,
    pub alias: String,
    pub action: String,
    pub state: String,
    pub detail: String,
    pub instructions: String,
    pub url: String,
    pub resolved: bool,
    pub fields: Vec<Field>,
}

impl Target {
    pub fn waiting(&self) -> bool {
        !self.resolved && matches!(self.state.as_str(), "pending" | "initiated" | "not_connected")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: String,
    pub settled: bool,
    pub targets: Vec<Target>,
    seq: i64,
}

impl Card {
    pub fn waiting(&self) -> usize {
        self.targets.iter().filter(|t| t.waiting()).count()
    }

    /// `None` when the frame is not newer than `current`.
    pub fn newer(current: Option<&Card>, body: &Value) -> Option<Card> {
        let text = |value: &Value, key: &str| value[key].as_str().unwrap_or("").trim().to_string();
        let or = |value: String, fallback: &str| if value.is_empty() { fallback.to_string() } else { value };
        let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
        let id = Some(text(body, "op_id")).filter(|id| !id.is_empty())?;
        let seq = body["seq"].as_i64().unwrap_or(0);
        if current.is_some_and(|card| card.id == id && seq <= card.seq) {
            return None;
        }
        let field = |raw: &Value| {
            let name = Some(text(raw, "name")).filter(|n| !n.is_empty())?;
            Some(Field {
                label: or(text(raw, "prompt"), &name),
                default: text(raw, "default"),
                required: raw["required"] != false,
                secret: raw["secret"] != false,
                name,
            })
        };
        let target = |raw: &Value| {
            Some(Target {
                name: Some(text(raw, "name")).filter(|n| !n.is_empty())?,
                alias: text(raw, "alias"),
                action: or(text(raw, "action"), "connect"),
                state: or(text(raw, "state"), "pending"),
                detail: text(raw, "detail"),
                instructions: text(raw, "instructions"),
                url: text(raw, "connect_url"),
                resolved: raw["resolved"] == true,
                fields: list(&raw["required_env"]).iter().filter_map(field).collect(),
            })
        };
        let targets = list(&body["targets"]).iter().filter_map(target).collect();
        Some(Card { id, seq, settled: body["settled"] == true, targets })
    }
}

/// What the user did on the card so far. Typed credentials live only here.
#[derive(Default)]
pub struct Progress {
    id: String,
    /// Names of those whose page was opened.
    opened: HashSet<String>,
    confirming: bool,
    values: HashMap<(String, String), String>,
}

impl Progress {
    fn value(&self, target: &Target, field: &Field) -> String {
        let key = (target.name.clone(), field.name.clone());
        self.values.get(&key).unwrap_or(&field.default).trim().to_string()
    }
}

pub fn paint(window: &AppWindow, progress: &mut Progress, card: Option<&Card>) {
    let Some(card) = card else {
        *progress = Progress::default();
        window.set_connection_visible(false);
        return;
    };
    if progress.id != card.id {
        *progress = Progress { id: card.id.clone(), ..Progress::default() };
    }
    let rows = card.targets.iter().map(|target| {
        let fields = target.fields.iter().map(|field| ConnectionField {
            name: field.name.as_str().into(),
            label: field.label.as_str().into(),
            value: progress.value(target, field).into(),
            secret: field.secret,
        });
        let open = target.waiting() && !card.settled;
        let opened = progress.opened.contains(&target.name);
        let name = [target.name.as_str(), &target.alias];
        ConnectionRow {
            name: target.name.as_str().into(),
            title: name.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ").into(),
            status: match target.state.as_str() {
                "connected" => "Connected",
                "skipped" => "Skipped",
                "failed" => "Failed",
                "expired" => "Expired",
                "not_connected" => "Not connected",
                "initiated" => "Waiting for your browser",
                _ if opened => "Waiting for your browser",
                _ => "Waiting for you",
            }
            .into(),
            done: target.state == "connected",
            failed: matches!(target.state.as_str(), "failed" | "expired"),
            detail: [target.detail.as_str(), &target.instructions]
                .into_iter()
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
                .into(),
            url: if open { target.url.as_str().into() } else { "".into() },
            open_label: match target.action.as_str() {
                _ if opened => "Open again",
                "install" => "Install",
                "enable" => "Enable",
                _ => "Open",
            }
            .into(),
            open,
            fields: Rc::new(VecModel::from(if open { fields.collect() } else { vec![] })).into(),
        }
    });
    window.set_connections(Rc::new(VecModel::from(rows.collect::<Vec<_>>())).into());
    window.set_connection_visible(true);
    paint_footer(window, progress, card);
}

fn paint_footer(window: &AppWindow, progress: &Progress, card: &Card) {
    let waiting = card.waiting();
    window.set_connection_settled(card.settled);
    window.set_connection_ready(!progress.opened.is_empty() || waiting == 0);
    let note = match waiting {
        _ if card.settled => "This request is finished.",
        0 => "Everything is done.",
        _ if progress.confirming => "Not everything is connected. Press Continue again to go on without it.",
        _ if !progress.opened.is_empty() => "Finish in your browser, then press Continue.",
        _ => "Open or skip each one, then continue.",
    };
    window.set_connection_note(note.into());
}

pub fn wire(window: &AppWindow, state: &Shared, commands: &mpsc::UnboundedSender<Command>) {
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_connection_open(move |url| {
        let mut state = shared.borrow_mut();
        if let Some(card) = state.view.connection.clone() {
            let opened = card.targets.iter().filter(|target| target.url == url.as_str());
            state.connection.opened.extend(opened.map(|target| target.name.clone()));
            paint(&weak.unwrap(), &mut state.connection, Some(&card));
        }
        weak.unwrap().invoke_open_link(url);
    });
    let shared = state.clone();
    window.on_connection_typed(move |target, field, text| {
        shared.borrow_mut().connection.values.insert((target.into(), field.into()), text.into());
    });
    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_connection_answer(move |name, approve| {
        let state = shared.borrow();
        let Some(card) = &state.view.connection else { return };
        let Some(target) = card.targets.iter().find(|t| t.name == name.as_str()) else { return };
        let mut env = Map::new();
        for field in target.fields.iter().filter(|_| approve) {
            let value = state.connection.value(target, field);
            if value.is_empty() && field.required {
                return weak.unwrap().set_notice(format!("{} is still empty.", field.label).into());
            }
            if !value.is_empty() {
                env.insert(field.name.clone(), value.into());
            }
        }
        let _ =
            tx.send(Command::Connection { id: card.id.clone(), target: Some((name.into(), approve, env)) });
    });
    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_connection_continue(move || {
        let mut state = shared.borrow_mut();
        let Some(card) = state.view.connection.clone() else { return };
        // Continuing gives up on the rows still waiting, so say it once first.
        if card.waiting() > 0 && !state.connection.confirming {
            state.connection.confirming = true;
            return paint_footer(&weak.unwrap(), &state.connection, &card);
        }
        let _ = tx.send(Command::Connection { id: card.id.clone(), target: None });
    });
    let tx = commands.clone();
    window.on_connection_close(move || {
        let _ = tx.send(Command::HideConnection);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_newer_frames_replace_the_card() {
        let frame = |seq: i64, state: &str| {
            json!({ "op_id": "o", "seq": seq, "targets": [{ "name": "gmail", "state": state,
                "required_env": [{ "name": "KEY" }, {}] }, { "state": "pending" }] })
        };
        let card = Card::newer(None, &frame(2, "pending")).unwrap();
        assert_eq!((card.targets.len(), card.waiting()), (1, 1));
        assert!(card.targets[0].fields[0].secret && card.targets[0].fields.len() == 1);
        assert!(Card::newer(Some(&card), &frame(2, "connected")).is_none());
        assert_eq!(Card::newer(Some(&card), &frame(3, "connected")).unwrap().waiting(), 0);
        assert!(Card::newer(None, &json!({})).is_none());
    }
}
