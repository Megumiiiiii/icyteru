//! Group chats: several agents and the user in one room that Hermes runs.

use std::{collections::HashMap, rc::Rc, sync::Arc};

use base64::Engine;
use serde_json::{Value, json};
use slint::{ComponentHandle, VecModel};
use tokio::sync::mpsc;

use crate::{
    app::{Shared, State},
    client::{Command, View, rows_of},
    gateway::Conn,
    ops::Attachment,
    rows, sessions,
    ui::{AppWindow, GroupAction, GroupItem, GroupLine, GroupMember},
};

/// Hermes answers with at most so many events at a time.
const PAGE: u64 = 200;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    pub id: String,
    pub profile: String,
    pub label: String,
    /// What follows the @ to call it.
    pub handle: String,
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
    /// The conversation inside the room this belongs to.
    pub thread: String,
    pub files: Vec<File>,
    pub seq: u64,
    pub at: f64,
    pub said: Said,
    pub text: String,
}

/// A file that was sent to the room.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct File {
    pub id: String,
    pub name: String,
}

/// What happened between the messages, to tell whether a talk can go on.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    seq: u64,
    kind: String,
    talk: String,
    bounded: bool,
}

/// Something an agent waits for the user to decide.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Action {
    /// "approval", "retry" or "discard".
    pub kind: String,
    pub member: String,
    pub task: String,
    pub generation: u64,
    pub request: String,
    /// What it would do.
    pub detail: String,
    pub can_allow: bool,
    pub can_deny: bool,
}

/// An agent at work.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Busy {
    pub member: String,
    pub queued: bool,
    pub tool: String,
}

/// What the agents are told about the room, and who of them answers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub purpose: String,
    pub notes: String,
    /// "everyone", "lead", "auto", or empty on a Hermes without the choice.
    pub routing: String,
    pub lead: String,
}

/// The room that is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Room {
    pub id: String,
    pub loading: bool,
    pub sending: bool,
    pub working: bool,
    pub error: String,
    /// Why the last thing the user did here did not work.
    pub failed: String,
    pub changing: bool,
    pub events: Vec<Event>,
    pub marks: Vec<Mark>,
    pub cursor: u64,
    pub actions: Vec<Action>,
    pub busy: Vec<Busy>,
    /// Counted from one; zero when not known.
    pub round: u64,
    pub max_rounds: u64,
    pub max_continues: u64,
    pub modes: Vec<String>,
    pub about: Option<About>,
    pub revision: Option<u64>,
    /// The members exactly as Hermes keeps them, for changing them.
    pub seats: Vec<Value>,
    /// Counts up with every message Hermes took.
    pub sent: u64,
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
        let handle = Some(text(row, "handle")).filter(|h| !h.is_empty()).unwrap_or_else(|| id.clone());
        Some(Member { label: label.into_iter().find(|l| !l.is_empty())?, profile, id, handle })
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

fn files_from(payload: &Value) -> Vec<File> {
    let rows = payload["attachments"].as_array().cloned().unwrap_or_default();
    let files = rows.iter().map(|row| File { id: text(row, "attachment_id"), name: text(row, "name") });
    files.filter(|file| !file.id.is_empty()).collect()
}

fn mark_from(row: &Value) -> Option<Mark> {
    let kind = text(row, "kind");
    let payload = &row["payload"];
    matches!(
        kind.as_str(),
        "room.activity" | "room.continued" | "room.stop_requested" | "room.members_changed"
    )
    .then(|| Mark {
        seq: row["seq"].as_u64().unwrap_or(0),
        kind,
        talk: text(payload, "discussion_event_id"),
        bounded: payload["status"] == "bounded",
    })
}

fn action_from(row: &Value) -> Option<Action> {
    let approval = &row["approval"];
    let request = text(row, "request_id");
    let (command, about) = (text(approval, "command"), text(approval, "description"));
    let offers =
        |choice: &str| approval["choices"].as_array().is_some_and(|all| all.iter().any(|c| c == choice));
    // An answer must never reach another question than the one that is shown.
    let same = |key: &str| approval[key].as_str().is_none_or(|id| id.is_empty() || id == request);
    let known = !request.is_empty() && same("request_id") && same("prompt_id");
    let detail = if command.is_empty() || about.is_empty() || command == about {
        format!("{command}{}", if command.is_empty() { about.as_str() } else { "" })
    } else {
        format!("{about}\n{command}")
    };
    let action = Action {
        kind: text(row, "kind"),
        member: text(row, "member_id"),
        task: text(row, "task_id"),
        generation: row["execution_generation"].as_u64()?,
        can_allow: known && offers("once") && !detail.is_empty(),
        can_deny: known && offers("deny"),
        request,
        detail,
    };
    let whole = !action.member.is_empty() && !action.task.is_empty() && action.generation > 0;
    (whole && matches!(action.kind.as_str(), "approval" | "retry" | "discard")).then_some(action)
}

impl Action {
    /// The call for a decision: "once" or "deny" for an approval.
    pub fn call(&self, choice: &str) -> Option<(&'static str, Value)> {
        let mut params = json!({ "member_id": self.member, "task_id": self.task, "execution_generation": self.generation });
        let method = match self.kind.as_str() {
            "retry" => "groups.retry",
            "discard" => "groups.discard",
            "approval" if (choice == "once" && self.can_allow) || (choice == "deny" && self.can_deny) => {
                params["request_id"] = json!(self.request);
                params["choice"] = json!(choice);
                "groups.approve"
            }
            _ => return None,
        };
        Some((method, params))
    }
}

fn event_from(row: &Value) -> Option<Event> {
    let (id, kind, actor, payload) =
        (text(row, "event_id"), text(row, "kind"), &row["actor"], &row["payload"]);
    let (said, thread) = (text(payload, "text"), text(payload, "thread_id"));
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
        "room.activity" if payload["status"] == "bounded" => (Said::Notice, "The agents paused here".into()),
        _ => return None,
    };
    let event = Event {
        id,
        thread: thread,
        files: files_from(payload),
        seq: row["seq"].as_u64().unwrap_or(0),
        at: seconds(&row["created_at"]),
        said,
        text,
    };
    (!event.text.is_empty() || !event.files.is_empty()).then_some(event)
}

/// What the gateway knows of a room since `cursor`.
pub struct News {
    state: Result<Value, String>,
    events: Vec<Event>,
    marks: Vec<Mark>,
    cursor: u64,
}

pub async fn news(conn: &Conn, profile: &str, room: &str, mut cursor: u64) -> Result<News, String> {
    let (mut events, mut marks) = (Vec::new(), Vec::new());
    loop {
        let params = json!({ "room_id": room, "since_seq": cursor, "limit": PAGE, "profile": profile });
        let body = conn.rpc("groups.log", params).await?;
        let rows = rows_of(&body, &["events"]);
        events.extend(rows.iter().filter_map(event_from));
        marks.extend(rows.iter().filter_map(mark_from));
        let next = body["cursor"].as_u64().unwrap_or(cursor);
        let more = body["has_more"] == true && next > cursor;
        cursor = next;
        if !more {
            break;
        }
    }
    // After the log: a round that is over has all its messages in there.
    let state = conn.rpc("groups.state", json!({ "room_id": room, "profile": profile })).await;
    Ok(News { state, events, marks, cursor })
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
        for mark in news.marks {
            if !self.marks.iter().any(|known| known.seq == mark.seq) {
                self.marks.push(mark);
            }
        }
        self.marks.sort_by_key(|mark| mark.seq);
        match news.state {
            Ok(state) => {
                let driver = &state["driver_status"];
                self.working = driver["working"] == true;
                self.error = text(driver, "last_error");
                let rows = |key: &str| driver[key].as_array().cloned().unwrap_or_default();
                self.actions = rows("pending_actions").iter().filter_map(action_from).collect();
                let activity = rows("member_activity");
                self.busy = activity
                    .iter()
                    .map(|row| Busy {
                        member: text(row, "member_id"),
                        queued: row["status"] == "queued",
                        tool: text(row, "tool"),
                    })
                    .collect();
                let round = activity.iter().filter_map(|row| row["round_index"].as_u64()).max();
                self.round = round.map_or(0, |index| index + 1);
                self.max_rounds = driver["max_rounds"].as_u64().unwrap_or(0);
                self.max_continues = driver["max_continues"].as_u64().unwrap_or(0);
                self.modes =
                    rows("routing_modes").iter().filter_map(Value::as_str).map(String::from).collect();
                let about = &state["context"];
                self.about = about.is_object().then(|| About {
                    purpose: text(about, "purpose"),
                    notes: text(about, "notes"),
                    routing: text(about, "routing"),
                    lead: text(about, "lead_member_id"),
                });
                self.revision = state["room"]["revision"].as_u64();
                self.seats = state["room"]["members"].as_array().cloned().unwrap_or_default();
            }
            Err(error) => self.error = error,
        }
    }

    /// The talk that ran into its limit and may go on, by the rules Hermes
    /// itself applies to `groups.continue`. Any newer message hides it, also in
    /// another conversation: the user has moved on.
    pub fn paused(&self) -> Option<Pause<'_>> {
        let last = self.marks.iter().rfind(|mark| mark.kind == "room.activity" && mark.bounded)?;
        let own = || self.marks.iter().filter(|mark| mark.talk == last.talk);
        let went_on = own().any(|mark| mark.seq > last.seq);
        let grants = own().filter(|mark| mark.kind == "room.continued").count() as u64;
        let start =
            self.events.iter().find(|event| event.id == last.talk).map_or(last.seq, |event| event.seq);
        let fenced = self.marks.iter().any(|mark| {
            mark.seq > start && matches!(mark.kind.as_str(), "room.stop_requested" | "room.members_changed")
        }) || self.events.iter().any(|event| event.seq > start && event.said == Said::Me);
        (!went_on && !fenced && !self.working && grants < self.max_continues && !last.talk.is_empty())
            .then_some(Pause { talk: &last.talk, seq: last.seq, grants })
    }

    /// The pause to go on from without asking: it came up while the room was
    /// watched, never an old one of a room that was just opened.
    fn goes_on(&self, before: &Room, rounds: u64) -> Option<Pause<'_>> {
        let watched =
            before.id == self.id && !before.loading && before.max_continues > 0 && before.paused().is_none();
        let pause = self.paused().filter(|_| watched)?;
        // Every Continue is as many rounds again.
        (self.max_rounds * (pause.grants + 1) < rounds).then_some(pause)
    }
}

/// A talk that stopped at the limit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pause<'a> {
    pub talk: &'a str,
    seq: u64,
    /// How often it went on already.
    grants: u64,
}

fn go_on(pause: Pause) -> Command {
    Command::ChangeGroup(vec![("groups.continue", json!({ "discussion_event_id": pause.talk }))])
}

/// Upload one file; what comes back names it in the message.
pub async fn upload(conn: &Conn, profile: &str, room: &str, file: &Attachment) -> Result<Value, String> {
    let kind = match file.mime.as_str() {
        mime if mime.starts_with("image/") => "image",
        "application/pdf" => "pdf",
        _ => "file",
    };
    let data = base64::engine::general_purpose::STANDARD.encode(&*file.bytes);
    let params = json!({
        "room_id": room, "upload_id": uuid::Uuid::new_v4().to_string(), "kind": kind, "name": file.name,
        "mime": file.mime, "data_base64": data, "profile": profile
    });
    let kept = conn.rpc("groups.attachment.upload", params).await?;
    // The answer has more in it than a message may carry.
    let keys = ["attachment_id", "kind", "name", "mime", "size"];
    Ok(keys.iter().map(|key| (key.to_string(), kept[*key].clone())).collect::<serde_json::Map<_, _>>().into())
}

pub async fn download(
    conn: &Conn,
    profile: &str,
    room: &str,
    event: &str,
    file: &str,
) -> Result<Vec<u8>, String> {
    let params = json!({ "room_id": room, "event_id": event, "attachment_id": file, "profile": profile });
    let body = conn.rpc("groups.attachment.download", params).await?;
    let data = body["data_base64"].as_str().unwrap_or("");
    base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())
}

/// The members after a change: who stays keeps the seat as it is.
pub fn reseat(seats: &[Value], profiles: &[String]) -> Value {
    let kept = seats.iter().filter(|seat| {
        // Agents of another Hermes are not in the list to choose from.
        seat["target"]["kind"] == "peer" || profiles.iter().any(|p| seat["profile"] == p.as_str())
    });
    let new: Vec<String> = profiles
        .iter()
        .filter(|p| !seats.iter().any(|seat| seat["profile"] == p.as_str()))
        .cloned()
        .collect();
    let new = roster(&new).as_array().cloned().unwrap_or_default();
    kept.cloned().chain(new).collect()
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

/// What is being written to the open group.
#[derive(Default)]
pub struct Writing {
    pub files: Vec<Attachment>,
    /// The conversation that is answered.
    thread: Option<String>,
    /// Who is ticked in the list of agents, and what it is searched for.
    chosen: Vec<String>,
    filter: String,
    /// The pause that was gone on from without asking.
    went_on: u64,
}

/// The unfinished @name at the end of a text.
fn calling(text: &str) -> Option<&str> {
    let at = text.rfind('@')?;
    let before = text[..at].chars().next_back();
    let name = &text[at + 1..];
    (before.is_none_or(char::is_whitespace) && !name.contains(char::is_whitespace)).then_some(name)
}

fn paint_files(window: &AppWindow, files: &[Attachment]) {
    let names = files.iter().map(|file| file.name.as_str().into());
    window.set_group_files(Rc::new(VecModel::from(names.collect::<Vec<slint::SharedString>>())).into());
}

pub fn add_files(window: &AppWindow, state: &mut State, files: Vec<Attachment>) {
    state.group.files.extend(files);
    paint_files(window, &state.group.files);
}

fn clear(window: &AppWindow, writing: &mut Writing) {
    (writing.files, writing.thread) = (vec![], None);
    paint_files(window, &[]);
    window.set_group_reply("".into());
    window.set_group_draft("".into());
    window.set_group_mentions(Default::default());
}

/// The round, and what every agent does.
fn status(room: &Room, rounds: u64, label: impl Fn(&str) -> String) -> String {
    if !room.working && room.busy.is_empty() {
        return String::new();
    }
    let round = match (room.round, room.max_rounds) {
        (0, _) => String::new(),
        (round, 0) => format!("Round {round}"),
        (round, step) => format!("Round {round} of {}", rounds.max(round.div_ceil(step) * step)),
    };
    let agents = room.busy.iter().map(|busy| {
        let doing = match busy.tool.as_str() {
            _ if room.actions.iter().any(|a| a.member == busy.member) => "waiting for you".into(),
            _ if busy.queued => "waiting".into(),
            "" => "thinking".into(),
            tool => format!("running {}", tool.trim_start_matches("mcp__")),
        };
        format!("{} is {doing}", label(&busy.member))
    });
    let parts: Vec<String> = [round].into_iter().filter(|r| !r.is_empty()).chain(agents).collect();
    if parts.is_empty() { "The agents are answering…".into() } else { parts.join("  ·  ") }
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
            Said::Me => {
                out.extend(rows::own(&event.text, time).skip(event.text.is_empty() as usize).map(line))
            }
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
                    event: event.id.as_str().into(),
                    ..GroupLine::default()
                });
                out.extend(rows::document(&event.text).into_iter().map(line));
            }
        }
        out.extend(event.files.iter().map(|file| GroupLine {
            event: event.id.as_str().into(),
            file: file.id.as_str().into(),
            file_name: file.name.as_str().into(),
            own: event.said == Said::Me,
            ..GroupLine::default()
        }));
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
    let failed = if room.failed.is_empty() { &room.error } else { &room.failed };
    window.set_group_error(explain(failed).into());
    let label = |id: &str| {
        let member = group.and_then(|g| g.members.iter().find(|m| m.id == id));
        member.map_or(id.to_string(), |m| face(view, &m.profile, &m.label, 1).label)
    };
    let rounds = state.settings.rounds.get(&room.id).copied().unwrap_or(0);
    window.set_group_status(status(room, rounds, label).into());
    // Not for the moment it takes to go on by itself.
    let asks = |pause: Pause| pause.seq != state.group.went_on || !room.failed.is_empty();
    window.set_group_paused(room.paused().is_some_and(asks));
    window.set_group_changing(room.changing);
    window.set_group_can_edit(room.revision.is_some());
    let actions = room.actions.iter().map(|action| GroupAction {
        title: match action.kind.as_str() {
            "approval" => format!("{} wants approval", label(&action.member)),
            "retry" => format!("{} could not finish its turn", label(&action.member)),
            _ => format!("It is not clear whether {} finished its turn", label(&action.member)),
        }
        .into(),
        kind: action.kind.as_str().into(),
        detail: action.detail.as_str().into(),
        can_allow: action.can_allow,
        can_deny: action.can_deny,
    });
    window.set_group_actions(Rc::new(VecModel::from(actions.collect::<Vec<_>>())).into());
    window.set_group_loading(room.loading);
    let same = previous.is_some_and(|old| old.room.id == room.id && old.room.events == room.events);
    if !same {
        window.set_group_lines(Rc::new(VecModel::from(lines(view, group, pixels))).into());
        window.invoke_group_end();
    }
    paint_seats(window, state);
}

fn paint_seats(window: &AppWindow, state: &State) {
    let (view, writing) = (&state.view, &state.group);
    let groups = &view.groups;
    let pixels = (26.0 * window.window().scale_factor()).round() as u32;
    let wanted = writing.filter.trim().to_lowercase();
    let fits = |text: &str| text.to_lowercase().contains(&wanted);
    let seats = view.profiles.iter().filter(|p| fits(&p.label) || fits(&p.name)).map(|p| {
        let picture = view.avatars.get(&p.name).map(|picture| sessions::round(picture, pixels));
        let chosen = writing.chosen.contains(&p.name);
        let able = groups.seats.is_empty() || groups.seats.contains(&p.name);
        GroupMember {
            profile: p.name.as_str().into(),
            label: p.label.as_str().into(),
            initial: initial(&p.label),
            has_picture: picture.is_some(),
            picture: picture.unwrap_or_default(),
            chosen,
            note: if able { "".into() } else { "not run by this gateway".into() },
        }
    });
    // Who can sit comes first.
    let mut seats: Vec<GroupMember> = seats.collect();
    seats.sort_by_key(|seat| !seat.note.is_empty());
    window.set_group_seats(Rc::new(VecModel::from(seats)).into());
    window.set_group_chosen(writing.chosen.len() as i32);
    window.set_group_search(view.profiles.len() > 6);
    let labels = view.profiles.iter().filter(|p| writing.chosen.contains(&p.name));
    let leads = labels.map(|p| GroupItem {
        id: p.name.as_str().into(),
        name: p.label.as_str().into(),
        ..GroupItem::default()
    });
    window.set_group_leads(Rc::new(VecModel::from(leads.collect::<Vec<_>>())).into());
}

/// Named after its members when the user gave no name.
fn name_of(typed: &str, labels: &[String]) -> String {
    let typed = typed.trim();
    let name = if typed.is_empty() { labels.join(", ") } else { typed.into() };
    name.chars().take(80).collect()
}

fn labels(view: &View, profiles: &[String]) -> Vec<String> {
    profiles.iter().map(|name| face(view, name, name, 1).label).collect()
}

/// What differs from how the group is now. Members first: they are changed
/// against a revision that the other calls may move.
fn changes(
    room: &Room,
    old_name: &str,
    name: &str,
    chosen: &[String],
    about: About,
) -> Vec<(&'static str, Value)> {
    let event = || uuid::Uuid::new_v4().to_string();
    let mut out = Vec::new();
    let members = reseat(&room.seats, chosen);
    if let Some(revision) = room.revision
        && members.as_array() != Some(&room.seats)
    {
        out.push((
            "groups.members.update",
            json!({ "event_id": event(), "expected_revision": revision, "members": members }),
        ));
    }
    if !name.is_empty() && name != old_name {
        out.push(("groups.rename", json!({ "event_id": event(), "name": name })));
    }
    if let Some(old) = &room.about {
        // The lead is picked by agent and kept by seat.
        let seat = members.as_array().into_iter().flatten().find(|m| m["profile"] == about.lead.as_str());
        let lead = seat.map_or(String::new(), |seat| text(seat, "member_id"));
        let new = About { lead: if about.routing == "lead" { lead } else { old.lead.clone() }, ..about };
        if new != *old {
            let mut params = json!({ "event_id": event(), "purpose": new.purpose, "notes": new.notes });
            if !new.routing.is_empty() {
                params["routing"] = json!(new.routing);
                params["lead_member_id"] = json!(new.lead);
            }
            out.push(("groups.context", params));
        }
    }
    out
}

pub fn update(window: &AppWindow, state: &mut State, previous: &Arc<Groups>) {
    let room = &state.view.groups.room;
    // The words stay until Hermes has them.
    if room.id != previous.room.id || room.sent != previous.room.sent {
        clear(window, &mut state.group);
    }
    let rounds = state.settings.rounds.get(&room.id).copied().unwrap_or(0);
    if let (Some(pause), Some(commands)) = (room.goes_on(&previous.room, rounds), &state.commands) {
        state.group.went_on = pause.seq;
        let _ = commands.send(go_on(pause));
    }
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
    let (shared, tx) = (state.clone(), commands.clone());
    window.on_send_group(move |text| {
        let state = shared.borrow();
        let (files, thread) = (state.group.files.clone(), state.group.thread.clone());
        if !text.trim().is_empty() || !files.is_empty() {
            let _ = tx.send(Command::SendGroup { text: text.trim().into(), files, thread });
        }
    });
    let (shared, tx) = (state.clone(), commands.clone());
    window.on_act_group(move |index, choice| {
        let state = shared.borrow();
        let action = state.view.groups.room.actions.get(index as usize);
        if let Some(call) = action.and_then(|action| action.call(&choice)) {
            let _ = tx.send(Command::ChangeGroup(vec![call]));
        }
    });
    let (shared, tx) = (state.clone(), commands.clone());
    window.on_continue_group(move || {
        if let Some(pause) = shared.borrow().view.groups.room.paused() {
            let _ = tx.send(go_on(pause));
        }
    });
    let tx = commands.clone();
    window.on_save_group_file(move |event, file, name| {
        if let Some(target) = crate::media::pick_target(&name) {
            let _ = tx.send(Command::SaveGroupFile { event: event.into(), file: file.into(), target });
        }
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_remove_group_file(move |index| {
        let mut state = shared.borrow_mut();
        if (index as usize) < state.group.files.len() {
            state.group.files.remove(index as usize);
        }
        paint_files(&weak.unwrap(), &state.group.files);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_reply_group(move |event| {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        let state = &mut *state;
        let groups = &state.view.groups;
        let Some(event) = groups.room.events.iter().find(|e| e.id == event.as_str()) else {
            state.group.thread = None;
            return window.set_group_reply("".into());
        };
        let Said::Agent(id) = &event.said else { return };
        let group = groups.list.iter().find(|group| group.id == groups.room.id);
        let member = group.and_then(|g| g.members.iter().find(|m| m.id == *id));
        let label = member.map_or(id.clone(), |m| face(&state.view, &m.profile, &m.label, 1).label);
        let words = crate::markdown::plain(&event.text);
        let quote: String =
            words.lines().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(90).collect();
        state.group.thread = Some(event.thread.clone()).filter(|thread| !thread.is_empty());
        window.set_group_reply(format!("Replying to {label}: {quote}").into());
        let draft = window.get_group_draft();
        if let Some(member) = member {
            let tag = format!("@{}", member.handle);
            if !draft.trim_start().starts_with(&tag) {
                window.set_group_draft(format!("{tag} {draft}").into());
            }
        }
        window.invoke_group_type();
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_group_typed(move |text| {
        let state = shared.borrow();
        let groups = &state.view.groups;
        let group = groups.list.iter().find(|group| group.id == groups.room.id);
        let found = calling(&text).map(str::to_lowercase).zip(group).map(|(name, group)| {
            let members = group.members.iter().map(|m| (m, face(&state.view, &m.profile, &m.label, 1).label));
            let fits = members.filter(|(m, label)| {
                m.handle.to_lowercase().starts_with(&name) || label.to_lowercase().starts_with(&name)
            });
            let item = |(m, label): (&Member, String)| GroupItem {
                id: m.handle.as_str().into(),
                name: label.into(),
                detail: format!("@{}", m.handle).into(),
            };
            fits.map(item).collect::<Vec<_>>()
        });
        weak.unwrap().set_group_mentions(Rc::new(VecModel::from(found.unwrap_or_default())).into());
    });
    let weak = window.as_weak();
    window.on_pick_mention(move |handle| {
        let window = weak.unwrap();
        let draft = window.get_group_draft();
        if let Some(name) = calling(&draft) {
            let start = &draft[..draft.len() - name.len()];
            window.set_group_draft(format!("{start}{handle} ").into());
        }
        window.set_group_mentions(Default::default());
        window.invoke_group_type();
    });
    let tx = commands.clone();
    window.on_stop_group(move || drop(tx.send(Command::StopGroup)));
    let tx = commands.clone();
    window.on_disband_group(move |id| drop(tx.send(Command::DisbandGroup(id.into()))));

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_choose_seat(move |profile| {
        let mut state = shared.borrow_mut();
        let chosen = &mut state.group.chosen;
        if let Some(at) = chosen.iter().position(|name| *name == profile.as_str()) {
            chosen.remove(at);
        } else if chosen.len() < 6 {
            chosen.push(profile.into());
        }
        paint_seats(&weak.unwrap(), &state);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_search_seats(move |text| {
        let mut state = shared.borrow_mut();
        state.group.filter = text.into();
        paint_seats(&weak.unwrap(), &state);
    });
    let (weak, shared) = (window.as_weak(), state.clone());
    // The form for a new group, or for the open one.
    window.on_group_form(move |manage| {
        let (window, mut state) = (weak.unwrap(), shared.borrow_mut());
        let state = &mut *state;
        let groups = &state.view.groups;
        let group = groups.list.iter().find(|group| manage && group.id == groups.room.id);
        let about = groups.room.about.clone().filter(|_| manage).unwrap_or_default();
        state.group.filter.clear();
        state.group.chosen = group.map_or(vec![], |g| g.members.iter().map(|m| m.profile.clone()).collect());
        let lead = group.and_then(|g| g.members.iter().find(|m| m.id == about.lead));
        window.set_group_title(group.map_or("", |g| g.name.as_str()).into());
        window.set_group_purpose(about.purpose.into());
        window.set_group_notes(about.notes.into());
        window.set_group_routing(about.routing.into());
        window.set_group_lead(lead.map_or("", |m| m.profile.as_str()).into());
        window.set_group_has_about(manage && groups.room.about.is_some());
        let room = &groups.room;
        let choices = (1..=room.max_continues + 1).map(|times| (room.max_rounds * times) as i32);
        let choices = choices.filter(|_| room.max_rounds > 0 && room.max_continues > 0);
        window.set_group_round_choices(Rc::new(VecModel::from(choices.collect::<Vec<_>>())).into());
        let rounds = state.settings.rounds.get(&room.id).copied().unwrap_or(0);
        window.set_group_rounds(rounds.max(room.max_rounds) as i32);
        window.set_group_auto(groups.room.modes.iter().any(|mode| mode == "auto"));
        paint_seats(&window, state);
    });
    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_make_group(move || {
        let (window, state) = (weak.unwrap(), shared.borrow());
        let members = state.group.chosen.clone();
        let name = name_of(&window.get_group_title(), &labels(&state.view, &members));
        if (2..=6).contains(&members.len()) {
            let _ = tx.send(Command::MakeGroup { name, members });
        }
    });
    let (weak, shared, tx) = (window.as_weak(), state.clone(), commands.clone());
    window.on_save_group(move || {
        let window = weak.unwrap();
        {
            let mut state = shared.borrow_mut();
            let (id, step) = (state.view.groups.room.id.clone(), state.view.groups.room.max_rounds);
            let rounds = window.get_group_rounds() as u64;
            let old = if rounds > step {
                state.settings.rounds.insert(id, rounds)
            } else {
                state.settings.rounds.remove(&id)
            };
            if old.unwrap_or(step) != rounds {
                let _ = state.settings.save();
            }
        }
        let state = shared.borrow();
        let groups = &state.view.groups;
        let chosen = &state.group.chosen;
        let Some(group) = groups.list.iter().find(|group| group.id == groups.room.id) else { return };
        let about = About {
            purpose: window.get_group_purpose().trim().chars().take(500).collect(),
            notes: window.get_group_notes().trim().into(),
            routing: window.get_group_routing().into(),
            lead: window.get_group_lead().into(),
        };
        let name = name_of(&window.get_group_title(), &labels(&state.view, chosen));
        let _ = tx.send(Command::ChangeGroup(changes(&groups.room, &group.name, &name, chosen, about)));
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
        room.take(Ok(News { state: state(), events: events.clone(), marks: vec![], cursor: 6 }));
        room.take(Ok(News { state: state(), events, marks: vec![], cursor: 6 }));
        let said: Vec<_> = room.events.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(said, ["halo", "hai", "An agent could not answer: rate limited"]);
        assert_eq!(
            (room.events[1].said.clone(), room.working, room.loading),
            (Said::Agent("rin".into()), true, false)
        );
        room.take(Err("lost".into()));
        assert_eq!((room.error.as_str(), room.events.len()), ("lost", 3));
    }

    fn room_after(rows: &[Value], driver: Value) -> Room {
        let mut room = Room::default();
        let (events, marks) =
            (rows.iter().filter_map(event_from).collect(), rows.iter().filter_map(mark_from).collect());
        room.take(Ok(News { state: Ok(json!({ "driver_status": driver })), events, marks, cursor: 9 }));
        room
    }

    #[test]
    fn a_talk_at_its_limit_can_go_on_until_something_newer() {
        let row = |seq: u64, id: &str, kind: &str, payload: Value| json!({"event_id": id, "seq": seq, "kind": kind, "payload": payload});
        let driver = || json!({"working": false, "max_continues": 2});
        let talk = |status: &str| json!({"status": status, "discussion_event_id": "u1", "thread_id": "t"});
        let mut rows = vec![
            row(1, "u1", "message.user", json!({"text": "a", "thread_id": "t"})),
            row(2, "b1", "room.activity", talk("bounded")),
        ];
        assert_eq!(room_after(&rows, driver()).paused().map(|p| p.talk), Some("u1"));
        assert_eq!(room_after(&rows, json!({"working": false})).paused(), None);
        rows.push(row(3, "c1", "room.continued", talk("")));
        assert_eq!(room_after(&rows, driver()).paused(), None);
        rows.push(row(4, "b2", "room.activity", talk("bounded")));
        assert_eq!(room_after(&rows, driver()).paused().map(|p| p.talk), Some("u1"));
        rows.push(row(5, "u2", "message.user", json!({"text": "b", "thread_id": "other"})));
        assert_eq!(room_after(&rows, driver()).paused(), None);
    }

    #[test]
    fn a_watched_talk_goes_on_up_to_the_chosen_rounds() {
        let row = |seq: u64, kind: &str, status: &str| {
            json!({"event_id": format!("e{seq}"), "seq": seq, "kind": kind,
            "payload": {"status": status, "discussion_event_id": "e1", "thread_id": "t", "text": "a"}})
        };
        let driver = |working: bool| json!({"working": working, "max_continues": 5, "max_rounds": 3});
        let mut rows = vec![row(1, "message.user", "")];
        let before = room_after(&rows, driver(true));
        rows.push(row(2, "room.activity", "bounded"));
        let now = room_after(&rows, driver(false));
        assert!(now.goes_on(&before, 0).is_none() && now.goes_on(&before, 3).is_none());
        assert_eq!(now.goes_on(&before, 6).unwrap().talk, "e1");
        // Seen already, or just opened: only the user goes on.
        assert!(now.goes_on(&now, 6).is_none() && now.goes_on(&Room::default(), 6).is_none());
        rows.push(row(3, "room.continued", ""));
        let before = room_after(&rows, driver(true));
        rows.push(row(4, "room.activity", "bounded"));
        let now = room_after(&rows, driver(false));
        assert!(now.goes_on(&before, 6).is_none() && now.goes_on(&before, 9).is_some());
        let late = Room { working: true, round: 4, max_rounds: 3, ..Room::default() };
        assert_eq!(status(&late, 0, str::to_string), "Round 4 of 6");
        assert_eq!(status(&late, 9, str::to_string), "Round 4 of 9");
    }

    #[test]
    fn a_decision_goes_to_the_question_that_is_shown() {
        let ask = |approval: Value| {
            action_from(
                &json!({"kind": "approval", "member_id": "rin", "task_id": "k", "execution_generation": 2,
                "request_id": "r1", "approval": approval}),
            )
            .unwrap()
        };
        let good = ask(
            json!({"request_id": "r1", "command": "rm x", "description": "Deletes", "choices": ["once", "deny"]}),
        );
        assert_eq!(good.detail, "Deletes\nrm x");
        let (method, params) = good.call("once").unwrap();
        assert_eq!(
            (method, &params["request_id"], &params["choice"]),
            ("groups.approve", &json!("r1"), &json!("once"))
        );
        assert!(good.call("always").is_none());
        let other = ask(json!({"request_id": "r2", "command": "rm x", "choices": ["once", "deny"]}));
        assert!(other.call("once").is_none() && other.call("deny").is_none());
        let blind = ask(json!({"choices": ["once", "deny"]}));
        assert!(blind.call("once").is_none() && blind.call("deny").is_some());
        assert!(action_from(&json!({"kind": "retry", "member_id": "rin", "task_id": "k"})).is_none());
    }

    #[test]
    fn members_who_stay_keep_their_seat() {
        let seats = [
            json!({"member_id": "m1", "profile": "rin", "handle": "rinrin", "target": {"kind": "local"}}),
            json!({"member_id": "m2", "profile": "aino", "target": {"kind": "local"}}),
            json!({"member_id": "m3", "profile": "jauh", "target": {"kind": "peer"}}),
        ];
        let after = reseat(&seats, &["rin".into(), "hotaru".into()]);
        let ids: Vec<_> =
            after.as_array().unwrap().iter().map(|m| m["member_id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["m1", "m3", "hotaru"]);
        assert_eq!(after[0]["handle"], "rinrin");
    }

    #[test]
    fn only_what_changed_is_sent() {
        let seat = |id: &str, profile: &str| json!({"member_id": id, "profile": profile});
        let about = About { purpose: "p".into(), routing: "everyone".into(), ..About::default() };
        let room = Room {
            seats: vec![seat("m1", "rin"), seat("m2", "aino")],
            revision: Some(4),
            about: Some(about.clone()),
            ..Room::default()
        };
        let same = ["rin".to_string(), "aino".to_string()];
        assert!(changes(&room, "Rapat", "Rapat", &same, about.clone()).is_empty());
        let lead = About { routing: "lead".into(), lead: "aino".into(), ..about };
        let more = [same.to_vec(), vec!["hotaru".into()]].concat();
        let out = changes(&room, "Rapat", "Baru", &more, lead);
        let methods: Vec<_> = out.iter().map(|(method, _)| *method).collect();
        assert_eq!(methods, ["groups.members.update", "groups.rename", "groups.context"]);
        assert_eq!((&out[0].1["expected_revision"], &out[2].1["lead_member_id"]), (&json!(4), &json!("m2")));
    }

    #[test]
    fn a_name_is_completed_only_after_its_sign() {
        assert_eq!(calling("halo @ri"), Some("ri"));
        assert_eq!(calling("@"), Some(""));
        assert_eq!((calling("a@b"), calling("@rin halo"), calling("halo")), (None, None, None));
    }

    #[test]
    fn the_status_names_everyone_at_work() {
        let busy =
            |member: &str, tool: &str, queued| Busy { member: member.into(), tool: tool.into(), queued };
        let mut room = Room { working: true, round: 1, max_rounds: 3, ..Room::default() };
        room.busy = vec![busy("rin", "mcp__terminal", false), busy("aino", "", true)];
        let label = |id: &str| id.to_uppercase();
        assert_eq!(status(&room, 0, label), "Round 1 of 3  ·  RIN is running terminal  ·  AINO is waiting");
        room.actions = vec![Action { member: "rin".into(), ..Action::default() }];
        assert!(status(&room, 0, label).contains("RIN is waiting for you"));
        assert_eq!(status(&Room::default(), 0, label), "");
    }
}
