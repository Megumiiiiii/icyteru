//! Group chats: several agents and the user in one room that Hermes runs.

use std::{collections::HashMap, rc::Rc, sync::Arc};

use serde_json::{Value, json};
use slint::{ComponentHandle, Model, VecModel};
use tokio::sync::mpsc;

use crate::{
    app::{Shared, State},
    client::{Command, View, rows_of},
    gateway::Conn,
    rows, sessions,
    ui::{AppWindow, GroupItem, GroupLine, GroupMember},
};

/// Hermes answers with at most so many events at a time.
const PAGE: u64 = 200;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub id: String,
    pub profile: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub members: Vec<Member>,
    pub updated: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Me,
    /// By this member.
    Agent(String),
    Notice,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub id: String,
    pub seq: u64,
    pub at: f64,
    pub said: Said,
    pub text: String,
}

/// The room that is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Room {
    pub id: String,
    pub loading: bool,
    pub sending: bool,
    pub working: bool,
    pub error: String,
    pub events: Vec<Event>,
    pub cursor: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Groups {
    /// Only while the page is shown.
    pub open: bool,
    pub loading: bool,
    pub error: String,
    pub list: Vec<Group>,
    /// Who can be a member.
    pub seats: Vec<String>,
    pub room: Room,
}

fn text(row: &Value, key: &str) -> String {
    row[key].as_str().unwrap_or("").trim().to_string()
}

fn seconds(value: &Value) -> f64 {
    let at = value.as_f64().unwrap_or(0.0);
    if at > 1e12 { at / 1000.0 } else { at }
}

fn members_from(row: &Value) -> Vec<Member> {
    let member = |row: &Value| {
        let profile = text(row, "profile");
        let id = [text(row, "member_id"), text(row, "handle"), profile.clone()];
        let id = id.into_iter().find(|id| !id.is_empty())?;
        let label = [text(row, "display_name"), profile.clone(), id.clone()];
        Some(Member { label: label.into_iter().find(|l| !l.is_empty())?, profile, id })
    };
    rows_of(&row["members"], &[]).iter().filter_map(member).collect()
}

pub fn list_from(payload: &Value) -> Vec<Group> {
    let mut groups: Vec<Group> = rows_of(payload, &["rooms"])
        .iter()
        .filter(|row| row["disbanded_at"].is_null() && !text(row, "room_id").is_empty())
        .map(|row| Group {
            id: text(row, "room_id"),
            name: Some(text(row, "name")).filter(|name| !name.is_empty()).unwrap_or_else(|| "Group".into()),
            members: members_from(row),
            updated: seconds(&row["updated_at"]),
        })
        .collect();
    groups.sort_by(|a, b| b.updated.total_cmp(&a.updated));
    groups
}

fn event_from(row: &Value) -> Option<Event> {
    let (id, kind, actor, payload) =
        (text(row, "event_id"), text(row, "kind"), &row["actor"], &row["payload"]);
    let said = text(payload, "text");
    let (said, text) = match kind.as_str() {
        _ if id.is_empty() => return None,
        "message.user" => (Said::Me, said),
        "message.member" => (Said::Agent(text(actor, "id")), said),
        "message" if text(actor, "kind") == "user" => (Said::Me, said),
        "message" => (Said::Agent(text(actor, "id")), said),
        "turn.failed" => {
            let why = text(payload, "reason_code").replace('_', " ");
            (
                Said::Notice,
                format!("An agent could not answer{}{why}", if why.is_empty() { "" } else { ": " }),
            )
        }
        "room.members_changed" => (Said::Notice, "Members changed".into()),
        "room.renamed" => (Said::Notice, "The group was renamed".into()),
        "room.assignment" => (Said::Notice, "A task was given out".into()),
        "room.stop_requested" => (Said::Notice, "Stopped".into()),
        // The end of a round that went on for too long.
        "room.activity" if payload["status"] == "bounded" => {
            (Said::Notice, "The agents paused here. Write something to go on.".into())
        }
        _ => return None,
    };
    let event =
        Event { id, seq: row["seq"].as_u64().unwrap_or(0), at: seconds(&row["created_at"]), said, text };
    (!event.text.is_empty()).then_some(event)
}

/// What the gateway knows of a room since `cursor`.
pub struct News {
    state: Result<Value, String>,
    events: Vec<Event>,
    cursor: u64,
}

pub async fn news(conn: &Conn, profile: &str, room: &str, mut cursor: u64) -> Result<News, String> {
    let mut events = Vec::new();
    loop {
        let params = json!({ "room_id": room, "since_seq": cursor, "limit": PAGE, "profile": profile });
        let body = conn.rpc("groups.log", params).await?;
        events.extend(rows_of(&body, &["events"]).iter().filter_map(event_from));
        let next = body["cursor"].as_u64().unwrap_or(cursor);
        let more = body["has_more"] == true && next > cursor;
        cursor = next;
        if !more {
            break;
        }
    }
    // After the log: a round that is over has all its messages in there.
    let state = conn.rpc("groups.state", json!({ "room_id": room, "profile": profile })).await;
    Ok(News { state, events, cursor })
}

impl Room {
    pub fn take(&mut self, news: Result<News, String>) {
        self.loading = false;
        let news = match news {
            Ok(news) => news,
            Err(error) => return self.error = error,
        };
        self.cursor = self.cursor.max(news.cursor);
        for event in news.events {
            if !self.events.iter().any(|known| known.id == event.id) {
                self.events.push(event);
            }
        }
        self.events.sort_by_key(|event| event.seq);
        match news.state {
            Ok(state) => {
                let driver = &state["driver_status"];
                self.working = driver["working"] == true;
                self.error = text(driver, "last_error");
            }
            Err(error) => self.error = error,
        }
    }
}

/// The members of a new group, as Hermes wants them.
pub fn roster(profiles: &[String]) -> Value {
    let member = |profile: &String| json!({ "member_id": profile, "profile": profile, "handle": profile, "target": { "kind": "local", "profile": profile } });
    profiles.iter().map(member).collect()
}

/// In words for people.
pub fn explain(error: &str) -> String {
    if error.contains("runtime_coordination_required") {
        "This Hermes does not run groups at the moment.".into()
    } else if error.contains("unknown method") {
        "This Hermes does not have groups yet.".into()
    } else {
        error.into()
    }
}

fn initial(label: &str) -> slint::SharedString {
    label.chars().next().unwrap_or('H').to_uppercase().to_string().into()
}

/// How an agent is called and what it looks like.
struct Face {
    label: String,
    picture: Option<slint::Image>,
}

fn face(view: &View, profile: &str, fallback: &str, pixels: u32) -> Face {
    let known = view.profiles.iter().find(|p| p.name == profile);
    Face {
        label: known.map_or(fallback, |p| p.label.as_str()).to_string(),
        picture: view.avatars.get(profile).map(|picture| sessions::round(picture, pixels)),
    }
}

fn lines(view: &View, group: Option<&Group>, pixels: u32) -> Vec<GroupLine> {
    let room = &view.groups.room;
    let line = |row| GroupLine { row, ..GroupLine::default() };
    let mut faces: HashMap<&str, Face> = HashMap::new();
    let mut out = Vec::new();
    for event in &room.events {
        let time = rows::time_label(event.at);
        match &event.said {
            Said::Me => out.extend(rows::own(&event.text, time).map(line)),
            Said::Notice => {
                out.push(GroupLine { notice: event.text.as_str().into(), ..GroupLine::default() });
            }
            Said::Agent(id) => {
                let member = group.and_then(|g| g.members.iter().find(|m| m.id == *id));
                let face = faces.entry(id).or_insert_with(|| {
                    let (profile, label) =
                        member.map_or((id.as_str(), id.as_str()), |m| (&m.profile, &m.label));
                    face(view, profile, label, pixels)
                });
                out.push(GroupLine {
                    name: face.label.as_str().into(),
                    initial: initial(&face.label),
                    has_picture: face.picture.is_some(),
                    picture: face.picture.clone().unwrap_or_default(),
                    time,
                    ..GroupLine::default()
                });
                out.extend(rows::document(&event.text).into_iter().map(line));
            }
        }
    }
    out
}

pub fn paint(window: &AppWindow, state: &State, previous: Option<&Groups>) {
    let view = &state.view;
    let groups = &*view.groups;
    let pixels = (26.0 * window.window().scale_factor()).round() as u32;
    let items = groups.list.iter().map(|group| {
        let names: Vec<String> =
            group.members.iter().map(|m| face(view, &m.profile, &m.label, 1).label).collect();
        GroupItem {
            id: group.id.as_str().into(),
            name: group.name.as_str().into(),
            detail: names.join(", ").into(),
        }
    });
    window.set_groups(Rc::new(VecModel::from(items.collect::<Vec<_>>())).into());
    window.set_groups_note(match () {
        _ if !groups.error.is_empty() => explain(&groups.error).into(),
        _ if groups.loading && groups.list.is_empty() => "Loading…".into(),
        _ if groups.list.is_empty() => "No groups yet".into(),
        _ => "".into(),
    });

    let room = &groups.room;
    let group = groups.list.iter().find(|group| group.id == room.id);
    window.set_group_id(room.id.as_str().into());
    window.set_group_name(group.map_or("", |g| g.name.as_str()).into());
    window.set_group_sending(room.sending);
    window.set_group_working(room.working);
    window.set_group_error(explain(&room.error).into());
    window.set_group_loading(room.loading);
    let same = previous.is_some_and(|old| old.room.id == room.id && old.room.events == room.events);
    if !same {
        window.set_group_lines(Rc::new(VecModel::from(lines(view, group, pixels))).into());
        window.invoke_group_end();
    }
    // The words stay until Hermes has them.
    if previous.is_some_and(|old| old.room.sending && old.room.id == room.id)
        && !room.sending
        && room.error.is_empty()
    {
        window.set_group_draft("".into());
    }

    let chosen: Vec<String> = window
        .get_group_seats()
        .iter()
        .filter(|seat| seat.chosen)
        .map(|seat| seat.profile.to_string())
        .collect();
    let seats = view.profiles.iter().filter(|p| groups.seats.is_empty() || groups.seats.contains(&p.name));
    let seats = seats.map(|p| {
        let picture = view.avatars.get(&p.name).map(|picture| sessions::round(picture, pixels));
        GroupMember {
            profile: p.name.as_str().into(),
            label: p.label.as_str().into(),
            initial: initial(&p.label),
            has_picture: picture.is_some(),
            picture: picture.unwrap_or_default(),
            chosen: chosen.contains(&p.name),
        }
    });
    let seats: Vec<GroupMember> = seats.collect();
    window.set_group_chosen(seats.iter().filter(|seat| seat.chosen).count() as i32);
    window.set_group_seats(Rc::new(VecModel::from(seats)).into());
}

pub fn update(window: &AppWindow, state: &State, previous: &Arc<Groups>) {
    if window.get_page() == "groups" && !Arc::ptr_eq(&state.view.groups, previous) {
        paint(window, state, Some(previous));
    }
}

pub fn wire(window: &AppWindow, state: &Shared, commands: &mpsc::UnboundedSender<Command>) {
    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_groups_visible(move |open| {
        let _ = tx.send(Command::ShowGroups(open));
        if open {
            paint(&weak.unwrap(), &shared.borrow(), None);
        }
    });
    let tx = commands.clone();
    window.on_open_group(move |id| drop(tx.send(Command::OpenGroup(id.into()))));
    let tx = commands.clone();
    window.on_send_group(move |text| {
        if !text.trim().is_empty() {
            let _ = tx.send(Command::SendGroup(text.trim().into()));
        }
    });
    let tx = commands.clone();
    window.on_stop_group(move || drop(tx.send(Command::StopGroup)));
    let tx = commands.clone();
    window.on_disband_group(move |id| drop(tx.send(Command::DisbandGroup(id.into()))));

    let weak = window.as_weak();
    window.on_choose_seat(move |index| {
        let window = weak.unwrap();
        let seats = window.get_group_seats();
        let Some(mut seat) = seats.row_data(index as usize) else { return };
        let count = window.get_group_chosen();
        if !seat.chosen && count >= 6 {
            return;
        }
        seat.chosen = !seat.chosen;
        window.set_group_chosen(if seat.chosen { count + 1 } else { count - 1 });
        seats.set_row_data(index as usize, seat);
    });
    let (weak, tx) = (window.as_weak(), commands.clone());
    window.on_make_group(move |name| {
        let seats = weak.unwrap().get_group_seats();
        let members: Vec<String> =
            seats.iter().filter(|seat| seat.chosen).map(|seat| seat.profile.to_string()).collect();
        let name: String = name.trim().chars().take(80).collect();
        if !name.is_empty() && (2..=6).contains(&members.len()) {
            let _ = tx.send(Command::MakeGroup { name, members });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rooms_are_listed_newest_first() {
        let groups = list_from(&json!({"rooms": [
            {"room_id": "a", "name": "Rapat", "updated_at": 10.0, "members": [{"member_id": "m1", "profile": "rin", "handle": "rin"}]},
            {"room_id": "b", "name": " ", "updated_at": 20.0, "members": [{"member_id": "m2", "display_name": "Aino"}, {}]},
            {"room_id": "c", "name": "Bubar", "updated_at": 30.0, "disbanded_at": 31.0}
        ]}));
        let seen: Vec<_> = groups.iter().map(|g| (g.id.as_str(), g.name.as_str(), g.members.len())).collect();
        assert_eq!(seen, [("b", "Group", 1), ("a", "Rapat", 1)]);
        assert_eq!(
            (groups[0].members[0].label.as_str(), groups[1].members[0].label.as_str()),
            ("Aino", "rin")
        );
    }

    #[test]
    fn news_is_added_once_and_in_order() {
        let event = |seq: u64, kind: &str, payload: Value| {
            event_from(&json!({"event_id": format!("e{seq}"), "seq": seq, "kind": kind, "created_at": 5.0,
                "actor": {"kind": "member", "id": "rin"}, "payload": payload}))
        };
        let events: Vec<Event> = [
            event(3, "message.member", json!({"text": "hai"})),
            event(2, "message.user", json!({"text": "halo", "thread_id": "x"})),
            event(4, "turn.failed", json!({"reason_code": "rate_limited"})),
            event(5, "room.activity", json!({"status": "settled"})),
            event(6, "room.routed", json!({})),
        ]
        .into_iter()
        .flatten()
        .collect();
        assert_eq!(events.len(), 3);
        let mut room = Room { loading: true, ..Room::default() };
        let state = || Ok(json!({"driver_status": {"working": true, "last_error": null}}));
        room.take(Ok(News { state: state(), events: events.clone(), cursor: 6 }));
        room.take(Ok(News { state: state(), events, cursor: 6 }));
        let said: Vec<_> = room.events.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(said, ["halo", "hai", "An agent could not answer: rate limited"]);
        assert_eq!(
            (room.events[1].said.clone(), room.working, room.loading),
            (Said::Agent("rin".into()), true, false)
        );
        room.take(Err("lost".into()));
        assert_eq!((room.error.as_str(), room.events.len()), ("lost", 3));
    }
}
