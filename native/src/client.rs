//! The client actor: one task owns every piece of state, so a late answer can
//! only be applied after its epoch is checked, and the UI just paints views.

use std::{sync::Arc, time::Duration};

use serde_json::{Value, json};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep, sleep_until},
};

use crate::{
    gateway::{Conn, Credentials, SocketEvent},
    transcript::{Message, Role, Transcript},
};

const PAGE: usize = 120;
/// Streaming repaints are coalesced to this interval.
const FRAME: Duration = Duration::from_millis(40);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    SignedOut,
    Connecting,
    Ready,
    Reconnecting,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub source: String,
    pub model: String,
    pub updated: f64,
    pub pinned: bool,
    pub running: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    pub label: String,
    pub model: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub id: String,
    pub text: String,
    pub choices: Vec<String>,
    pub multi: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Reply {
    /// A control event, answered with an RPC.
    Control { session: String, prompt: String, generation: i64 },
    /// A server request, answered with its own frame id.
    Frame(Value),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    pub approval: bool,
    pub body: String,
    /// Approval choices; empty for a clarify.
    pub choices: Vec<String>,
    pub questions: Vec<Question>,
    reply: Reply,
}

#[derive(Clone, Default)]
pub struct View {
    pub phase: Phase,
    pub notice: String,
    pub version: String,
    pub profiles: Arc<Vec<Profile>>,
    pub profile: String,
    pub sessions: Arc<Vec<Session>>,
    pub active: String,
    pub title: String,
    pub model: String,
    pub messages: Vec<Arc<Message>>,
    pub streaming: bool,
    pub status: String,
    pub loading: bool,
    pub has_more: bool,
    pub prompt: Option<Arc<Prompt>>,
    /// Changes whenever another chat is shown, so the view jumps to its end.
    pub epoch: u64,
}

pub enum Command {
    Connect {
        creds: Credentials,
        profile: String,
    },
    Disconnect,
    SelectProfile(String),
    Open(String),
    NewChat,
    Send(String),
    Stop,
    LoadEarlier,
    /// One answer per question, or the single approval choice.
    Answer(Vec<String>),
    ClearNotice,
}

struct Connected {
    conn: Arc<Conn>,
    version: String,
    profiles: Vec<Profile>,
    create_keys: Option<(Vec<String>, Vec<String>)>,
}

struct History {
    rows: Vec<Value>,
    cursor: String,
    has_more: bool,
}

enum Input {
    Socket(u64, SocketEvent),
    Connected(u64, Result<Connected, String>),
    Sessions(u64, Result<Vec<Session>, String>),
    History(u64, Result<History, String>),
    Earlier(u64, Result<History, String>),
    Resumed(u64, Result<Value, String>),
    Created(u64, Value),
    Submitted(u64, String, Result<(), String>),
    RefreshRows(u64),
    Rows(u64, Result<History, String>),
    Notice(String),
}

struct Live {
    live: String,
    stored: String,
    subscription: String,
    profile: String,
}

struct Client {
    tx: mpsc::UnboundedSender<Input>,
    creds: Option<Credentials>,
    conn: Option<Arc<Conn>>,
    /// Bumped per connection, profile and opened chat; stale answers are dropped.
    conn_epoch: u64,
    list_epoch: u64,
    chat_epoch: u64,
    retries: usize,
    create_keys: Option<(Vec<String>, Vec<String>)>,
    live: Option<Live>,
    transcript: Transcript,
    cursor: String,
    loaded: usize,
    paged: bool,
    loading_earlier: bool,
    refresh_queued: bool,
    view: View,
    dirty: bool,
}

pub async fn run(mut commands: mpsc::UnboundedReceiver<Command>, emit: impl Fn(View) + Send + 'static) {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut client = Client {
        tx,
        creds: None,
        conn: None,
        conn_epoch: 0,
        list_epoch: 0,
        chat_epoch: 0,
        retries: 0,
        create_keys: None,
        live: None,
        transcript: Transcript::default(),
        cursor: String::new(),
        loaded: 0,
        paged: false,
        loading_earlier: false,
        refresh_queued: false,
        view: View::default(),
        dirty: false,
    };
    let mut next_frame = Instant::now();
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(command) => client.command(command),
                None => break,
            },
            Some(input) = rx.recv() => client.input(input),
            _ = sleep_until(next_frame), if client.dirty => {
                client.dirty = false;
                next_frame = Instant::now() + FRAME;
                emit(client.snapshot());
            }
        }
    }
    if let Some(conn) = client.conn {
        conn.close();
    }
}

fn string(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or("").to_string()
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))
        .collect()
}

fn rows_of<'a>(value: &'a Value, keys: &[&str]) -> &'a [Value] {
    if let Some(rows) = value.as_array() {
        return rows;
    }
    keys.iter().find_map(|key| value[*key].as_array()).map(Vec::as_slice).unwrap_or(&[])
}

fn encode(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

fn sessions_from(payload: &Value) -> Vec<Session> {
    let clean = |value: &Value| {
        let text = value.as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        text.chars().take(80).collect::<String>()
    };
    rows_of(payload, &["sessions", "rows", "data"])
        .iter()
        .filter_map(|row| {
            let id = row["session_id"].as_str().or_else(|| row["id"].as_str()).filter(|id| !id.is_empty())?;
            let count = ["message_count", "messages_count", "num_messages"]
                .iter()
                .find_map(|k| row[*k].as_i64())
                .unwrap_or(0);
            let source = string(row, "source");
            // A scheduled run that stored nothing is only noise.
            if source == "cron" && count == 0 {
                return None;
            }
            let title = [&row["title"], &row["preview"]]
                .into_iter()
                .map(clean)
                .find(|t| !t.is_empty())
                .unwrap_or_else(|| "New chat".into());
            let updated =
                ["last_active_at", "last_active", "started_at"].iter().find_map(|k| row[*k].as_f64());
            Some(Session {
                id: id.to_string(),
                title,
                source,
                model: string(row, "model"),
                updated: updated.unwrap_or(0.0),
                pinned: row["pinned"] == true,
                running: row["running"] == true,
            })
        })
        .collect()
}

fn merge_sessions(pages: Vec<Vec<Session>>) -> Vec<Session> {
    let mut merged: Vec<Session> = Vec::new();
    for row in pages.into_iter().flatten() {
        match merged.iter_mut().find(|r| r.id == row.id) {
            Some(existing) => {
                let pinned = existing.pinned || row.pinned;
                *existing = Session { pinned, ..row };
            }
            None => merged.push(row),
        }
    }
    merged.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.updated.total_cmp(&a.updated)));
    merged
}

fn profiles_from(payload: &Value) -> Vec<Profile> {
    rows_of(payload, &["profiles"])
        .iter()
        .filter_map(|row| {
            let name = row["name"].as_str().map(str::trim).filter(|n| !n.is_empty())?;
            let bots = &row["ui_meta"]["hermes-bots"];
            if bots["hidden"] == true {
                return None;
            }
            let label = [&bots["title"], &row["display_name"], &row["bot_title"]]
                .into_iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or(if name == "default" { "Hermes" } else { name });
            Some(Profile { name: name.into(), label: label.into(), model: string(row, "model") })
        })
        .collect()
}

async fn establish(
    epoch: u64,
    creds: Credentials,
    tx: mpsc::UnboundedSender<Input>,
) -> Result<Connected, String> {
    let (event_tx, mut event_rx) = mpsc::unbounded_channel();
    let (conn, version) = Conn::connect(creds, event_tx).await?;
    tokio::spawn(async move {
        while let Some(event) = event_rx.recv().await {
            if tx.send(Input::Socket(epoch, event)).is_err() {
                break;
            }
        }
    });
    let _ = conn.rpc("client.capabilities", json!({ "server_requests": true })).await;
    let describe = conn.rpc("runtime.describe", json!({})).await.unwrap_or(Value::Null);
    let create = &describe["session_create"];
    let create_keys =
        create.is_object().then(|| (strings(&create["sources"]), strings(&create["parameters"])));
    let listed = conn.rpc("profiles.list", json!({ "include_sessions": true })).await.unwrap_or(Value::Null);
    let mut profiles = profiles_from(&listed);
    if profiles.is_empty() {
        profiles = conn.get_json("/api/profiles").await.map(|v| profiles_from(&v)).unwrap_or_default();
    }
    if profiles.is_empty() {
        profiles.push(Profile { name: "default".into(), label: "Hermes".into(), model: String::new() });
    }
    Ok(Connected { conn, version, profiles, create_keys })
}

async fn list_sessions(conn: Arc<Conn>, profile: String) -> Result<Vec<Session>, String> {
    // The stored picker omits chats that are still live, so both pages are needed.
    let (stored, live) = tokio::join!(
        conn.rpc(
            "session.list",
            json!({ "scope": "stored", "limit": 200, "picker": true, "profile": profile })
        ),
        conn.rpc("session.list", json!({ "limit": 200, "picker": true, "profile": profile })),
    );
    let mut pages = Vec::new();
    let mut failure = String::new();
    for page in [stored, live] {
        match page {
            Ok(value) => pages.push(sessions_from(&value)),
            Err(error) => failure = error,
        }
    }
    if pages.is_empty() {
        let plain = conn.rpc("session.list", json!({ "limit": 200 })).await.map_err(|_| failure)?;
        pages.push(sessions_from(&plain));
    }
    Ok(merge_sessions(pages))
}

async fn history_page(
    conn: &Conn,
    id: &str,
    profile: &str,
    cursor: &str,
    offset: usize,
) -> Result<History, String> {
    let position = if cursor.is_empty() {
        format!("offset={offset}")
    } else {
        format!("before_cursor={}", encode(cursor))
    };
    let path = format!(
        "/api/sessions/{}/messages?limit={PAGE}&{position}&order=latest&include_compacted=true&tool_preview_chars=2048&profile={}",
        encode(id),
        encode(profile)
    );
    let mut body = conn.get_json(&path).await?;
    let cursor = string(&body["pagination"], "next_cursor");
    let more = body["pagination"]["has_more"].as_bool();
    let mut rows = match body {
        Value::Array(rows) => rows,
        _ => match body["messages"].take() {
            Value::Array(rows) => rows,
            _ => return Err("Hermes sent no history for this chat.".into()),
        },
    };
    let at = |row: Option<&Value>| row.and_then(|r| r["timestamp"].as_f64()).unwrap_or(0.0);
    if at(rows.first()) > at(rows.last()) {
        rows.reverse();
    }
    Ok(History { has_more: more.unwrap_or(rows.len() >= PAGE), rows, cursor })
}

/// The newest page, extended until the prompt that started the turn is visible.
async fn latest_history(conn: Arc<Conn>, id: String, profile: String) -> Result<History, String> {
    let mut page = history_page(&conn, &id, &profile, "", 0).await?;
    for _ in 0..5 {
        if !page.has_more || page.rows.iter().any(|r| r["role"] == "user") {
            break;
        }
        let Ok(older) = history_page(&conn, &id, &profile, &page.cursor, page.rows.len()).await else {
            break;
        };
        if older.rows.is_empty() {
            break;
        }
        let mut rows = older.rows;
        rows.append(&mut page.rows);
        page = History { rows, ..older };
    }
    Ok(page)
}

fn control_prompt(kind: &str, session: &str, generation: Option<i64>, body: &Value) -> Option<Prompt> {
    let prompt = body["prompt_id"].as_str().or_else(|| body["request_id"].as_str())?.to_string();
    let generation = body["execution_generation"].as_i64().or(generation).unwrap_or(0);
    let reply = Reply::Control { session: session.into(), prompt: prompt.clone(), generation };
    Some(if kind == "approval.request" {
        approval(body, reply)
    } else {
        let question = question_from(body, prompt);
        Prompt { approval: false, body: String::new(), choices: vec![], questions: vec![question], reply }
    })
}

fn approval(body: &Value, reply: Reply) -> Prompt {
    let mut choices = strings(&body["choices"]);
    if choices.is_empty() {
        choices = vec!["once".into(), "deny".into()];
    }
    let text = ["tool_name", "command", "description"]
        .iter()
        .filter_map(|k| body[*k].as_str().filter(|t| !t.is_empty()))
        .collect::<Vec<_>>()
        .join("\n");
    Prompt { approval: true, body: text, choices, questions: vec![], reply }
}

fn question_from(body: &Value, fallback: String) -> Question {
    let id = ["qid", "id"].iter().find_map(|k| body[*k].as_str()).map(str::to_string).unwrap_or(fallback);
    let text = body["question"].as_str().unwrap_or("Hermes has a question").to_string();
    Question { id, text, choices: strings(&body["choices"]), multi: body["multi_select"] == true }
}

fn request_prompt(id: &Value, method: &str, body: &Value) -> Option<Prompt> {
    let reply = Reply::Frame(id.clone());
    match method {
        "approval" => Some(approval(body, reply)),
        "clarify" => {
            let mut questions: Vec<Question> = body["questions"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(index, q)| question_from(q, index.to_string()))
                .collect();
            if questions.is_empty() && body["question"].is_string() {
                let id = ["prompt_id", "request_id"].iter().find_map(|k| body[*k].as_str()).unwrap_or("0");
                questions.push(question_from(body, id.to_string()));
            }
            (!questions.is_empty()).then(|| Prompt {
                approval: false,
                body: String::new(),
                choices: vec![],
                questions,
                reply,
            })
        }
        _ => None,
    }
}

impl Client {
    fn touch(&mut self) {
        self.dirty = true;
    }

    fn snapshot(&self) -> View {
        let stored = self.live.as_ref().map(|l| l.stored.clone()).unwrap_or_default();
        let row = self.view.sessions.iter().find(|s| !stored.is_empty() && s.id == stored);
        View {
            title: match (row, stored.is_empty()) {
                (Some(row), _) => row.title.clone(),
                (None, true) => "New chat".into(),
                (None, false) => self.view.title.clone(),
            },
            active: stored,
            messages: self.transcript.messages.clone(),
            streaming: self.transcript.streaming,
            status: self.transcript.status.clone(),
            epoch: self.chat_epoch,
            ..self.view.clone()
        }
    }

    /// Run `work` and feed its result back into the actor.
    fn spawn(&self, work: impl Future<Output = Input> + Send + 'static) {
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let _ = tx.send(work.await);
        });
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Connect { creds, profile } => {
                self.reset();
                self.view = View { phase: Phase::Connecting, profile, ..View::default() };
                self.creds = Some(creds);
                self.retries = 0;
                self.connect(Duration::ZERO);
            }
            Command::Disconnect => {
                self.reset();
                self.creds = None;
                self.view = View::default();
            }
            Command::SelectProfile(name) => {
                if name != self.view.profile && self.view.profiles.iter().any(|p| p.name == name) {
                    self.view.profile = name;
                    self.view.sessions = Default::default();
                    self.new_chat();
                    self.refresh_sessions();
                }
            }
            Command::Open(id) => {
                if self.live.as_ref().is_none_or(|l| l.stored != id) {
                    self.open(id, false);
                }
            }
            Command::NewChat => {
                self.new_chat();
                self.refresh_sessions();
            }
            Command::Send(text) => self.send(text),
            Command::Stop => self.stop(),
            Command::LoadEarlier => self.load_earlier(),
            Command::Answer(answers) => self.answer(answers),
            Command::ClearNotice => self.view.notice.clear(),
        }
        self.touch();
    }

    fn reset(&mut self) {
        self.conn_epoch += 1;
        self.list_epoch += 1;
        self.leave_chat();
        if let Some(conn) = self.conn.take() {
            conn.close();
        }
    }

    fn connect(&mut self, delay: Duration) {
        let Some(creds) = self.creds.clone() else { return };
        self.conn_epoch += 1;
        let (epoch, tx) = (self.conn_epoch, self.tx.clone());
        self.spawn(async move {
            sleep(delay).await;
            Input::Connected(epoch, establish(epoch, creds, tx).await)
        });
    }

    fn retry(&mut self, reason: String) {
        const DELAYS: [u64; 6] = [1, 2, 5, 10, 20, 30];
        self.view.phase = Phase::Reconnecting;
        self.view.notice = reason;
        self.connect(Duration::from_secs(DELAYS[self.retries.min(DELAYS.len() - 1)]));
        self.retries += 1;
    }

    fn refresh_sessions(&mut self) {
        let Some(conn) = self.conn.clone() else { return };
        self.list_epoch += 1;
        let (epoch, profile) = (self.list_epoch, self.view.profile.clone());
        self.spawn(async move { Input::Sessions(epoch, list_sessions(conn, profile).await) });
    }

    /// Forget the open chat and stop receiving its events.
    fn leave_chat(&mut self) {
        self.chat_epoch += 1;
        self.refresh_queued = false;
        self.loading_earlier = false;
        self.paged = false;
        self.loaded = 0;
        self.cursor.clear();
        self.view.has_more = false;
        self.view.loading = false;
        self.view.prompt = None;
        self.transcript = Transcript::default();
        if let (Some(live), Some(conn)) = (self.live.take(), self.conn.clone())
            && !live.subscription.is_empty()
        {
            tokio::spawn(async move {
                let params = json!({ "session_id": live.live, "subscription_id": live.subscription, "profile": live.profile });
                let _ = conn.rpc("session.detach", params).await;
            });
        }
    }

    fn new_chat(&mut self) {
        self.leave_chat();
        self.view.title = "New chat".into();
        self.view.model = self
            .view
            .profiles
            .iter()
            .find(|p| p.name == self.view.profile)
            .map(|p| p.model.clone())
            .unwrap_or_default();
    }

    /// `keep` repaints an already visible chat after a reconnect.
    fn open(&mut self, id: String, keep: bool) {
        let Some(conn) = self.conn.clone() else { return };
        let kept = keep.then(|| std::mem::take(&mut self.transcript));
        self.leave_chat();
        if let Some(mut kept) = kept {
            kept.settle();
            self.transcript = kept;
        }
        let profile = self.view.profile.clone();
        if let Some(row) = self.view.sessions.iter().find(|s| s.id == id) {
            self.view.title = row.title.clone();
            self.view.model = row.model.clone();
        }
        self.live = Some(Live {
            live: id.clone(),
            stored: id.clone(),
            subscription: String::new(),
            profile: profile.clone(),
        });
        self.view.loading = self.transcript.messages.is_empty();
        let epoch = self.chat_epoch;
        let (rest, rest_id, rest_profile) = (conn.clone(), id.clone(), profile.clone());
        self.spawn(async move { Input::History(epoch, latest_history(rest, rest_id, rest_profile).await) });
        self.spawn(async move {
            let params =
                json!({ "session_id": id, "omit_messages": true, "defer_history": true, "profile": profile });
            let mut result = conn.rpc("session.resume", params).await;
            if result.as_ref().is_err_and(|e| e.contains("invalid") || e.contains("Extra")) {
                result = conn.rpc("session.resume", json!({ "session_id": id, "profile": profile })).await;
            }
            Input::Resumed(epoch, result)
        });
    }

    fn send(&mut self, text: String) {
        let text = text.trim().to_string();
        let Some(conn) = self.conn.clone().filter(|_| self.view.phase == Phase::Ready) else {
            self.view.notice = "Not connected to Hermes yet.".into();
            return;
        };
        if text.is_empty() || self.transcript.streaming {
            return;
        }
        let input_id = uuid::Uuid::new_v4().to_string();
        let local = format!("local-{input_id}");
        self.transcript.push_user(local.clone(), &text);
        let epoch = self.chat_epoch;
        let tx = self.tx.clone();
        let profile = self.live.as_ref().map(|l| &l.profile).unwrap_or(&self.view.profile).clone();
        let live = self.live.as_ref().map(|l| l.live.clone());
        let create = self.create_params();
        self.spawn(async move {
            let submit = async {
                let session = match live {
                    Some(live) => live,
                    None => {
                        let created = conn.rpc("session.create", create).await?;
                        let id = created["session_id"].as_str().or_else(|| created["id"].as_str());
                        let id = id.ok_or("Hermes did not return a session id.")?.to_string();
                        let _ = conn
                            .rpc("onboarding.skip", json!({ "session_id": id, "profile": profile }))
                            .await;
                        let stored = created["stored_session_id"].as_str().unwrap_or(&id).to_string();
                        // Creating does not subscribe; resuming does.
                        let resume = json!({ "session_id": stored, "omit_messages": true, "defer_history": true, "profile": profile });
                        let resumed = conn.rpc("session.resume", resume).await.unwrap_or(created);
                        let live = resumed["session_id"].as_str().unwrap_or(&id).to_string();
                        // Queued before the submit, so its events find the new chat.
                        let _ = tx.send(Input::Created(epoch, resumed));
                        live
                    }
                };
                let params = json!({ "session_id": session, "text": text, "input_id": input_id, "profile": profile });
                conn.rpc("prompt.submit", params).await.map(drop)
            };
            let result: Result<(), String> = submit.await;
            Input::Submitted(epoch, local, result)
        });
    }

    fn create_params(&self) -> Value {
        let mut params = json!({ "source": "gui" });
        if let Some((sources, keys)) = &self.create_keys {
            let source = ["gui", "tui", "cli"]
                .iter()
                .find(|s| sources.iter().any(|x| x == *s))
                .map(|s| s.to_string())
                .or_else(|| sources.first().cloned())
                .unwrap_or_else(|| "gui".into());
            let all = json!({
                "source": source,
                "request_id": uuid::Uuid::new_v4().to_string(),
                "client": { "name": "icyteru", "version": env!("CARGO_PKG_VERSION") },
            });
            params = json!({});
            for (key, value) in all.as_object().unwrap() {
                if keys.contains(key) {
                    params[key] = value.clone();
                }
            }
        }
        params["profile"] = self.view.profile.clone().into();
        params
    }

    fn stop(&mut self) {
        let (Some(conn), Some(live)) = (self.conn.clone(), &self.live) else { return };
        let params = json!({ "session_id": live.live, "profile": live.profile });
        self.transcript.settle();
        self.spawn(async move {
            match conn.rpc("session.interrupt", params).await {
                Ok(_) => Input::Notice(String::new()),
                Err(error) => Input::Notice(format!("Could not stop the reply: {error}")),
            }
        });
    }

    fn load_earlier(&mut self) {
        let (Some(conn), Some(live)) = (self.conn.clone(), &self.live) else { return };
        if self.loading_earlier || !self.view.has_more {
            return;
        }
        self.loading_earlier = true;
        let (epoch, id, profile) = (self.chat_epoch, live.stored.clone(), live.profile.clone());
        let (cursor, loaded) = (self.cursor.clone(), self.loaded);
        self.spawn(async move {
            Input::Earlier(epoch, history_page(&conn, &id, &profile, &cursor, loaded).await)
        });
    }

    fn answer(&mut self, answers: Vec<String>) {
        let (Some(conn), Some(prompt)) = (self.conn.clone(), self.view.prompt.take()) else { return };
        let first = answers.first().cloned().unwrap_or_default();
        match prompt.reply.clone() {
            Reply::Frame(id) if prompt.approval => conn.respond(id, json!({ "choice": first })),
            Reply::Frame(id) => {
                let answers: serde_json::Map<String, Value> =
                    prompt.questions.iter().zip(answers).map(|(q, a)| (q.id.clone(), a.into())).collect();
                conn.respond(id, json!({ "answers": answers, "outcome": "submitted" }));
            }
            Reply::Control { session, prompt: id, generation } => {
                let mut params = json!({
                    "session_id": session,
                    "execution_generation": generation,
                    "prompt_id": id,
                    "profile": self.live.as_ref().map(|l| &l.profile).unwrap_or(&self.view.profile),
                });
                params[if prompt.approval { "choice" } else { "answer" }] = first.into();
                let method = if prompt.approval { "approval.respond" } else { "clarify.respond" };
                self.spawn(async move {
                    match conn.rpc(method, params).await {
                        // Another device can settle the same prompt first.
                        Err(error) if !error.contains("not_found") => {
                            Input::Notice(format!("Hermes did not take the answer: {error}"))
                        }
                        _ => Input::Notice(String::new()),
                    }
                });
            }
        }
    }

    fn show_history(&mut self, history: History) {
        self.loaded = history.rows.len();
        self.cursor = history.cursor;
        self.view.has_more = history.has_more;
        let streaming = self.transcript.streaming;
        let status = std::mem::take(&mut self.transcript.status);
        // Keep what arrived live while the page was on its way.
        let tail: Vec<_> = self
            .transcript
            .messages
            .iter()
            .filter(|m| m.pending || (streaming && m.id.starts_with("local-")))
            .cloned()
            .collect();
        let mut next = Transcript::from_rows(&history.rows);
        for message in tail {
            let stored =
                next.messages.iter().rev().take(3).any(|m| m.role == message.role && m.text == message.text);
            if !stored || message.pending {
                next.messages.push(message);
            }
        }
        next.streaming = streaming;
        next.status = status;
        self.transcript = next;
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Socket(epoch, event) if epoch == self.conn_epoch => self.socket(event),
            Input::Connected(epoch, result) => {
                if epoch != self.conn_epoch {
                    if let Ok(stale) = result {
                        stale.conn.close();
                    }
                    return;
                }
                self.connected(result);
            }
            Input::Sessions(epoch, result) if epoch == self.list_epoch => match result {
                Ok(rows) => self.view.sessions = Arc::new(rows),
                Err(error) => self.view.notice = format!("Could not load the chat list: {error}"),
            },
            Input::History(epoch, result) if epoch == self.chat_epoch => {
                self.view.loading = false;
                match result {
                    Ok(history) => self.show_history(history),
                    Err(error) => self.view.notice = format!("Could not load this chat: {error}"),
                }
            }
            Input::Earlier(epoch, result) if epoch == self.chat_epoch => {
                self.loading_earlier = false;
                match result {
                    Ok(history) => {
                        self.paged = true;
                        self.loaded += history.rows.len();
                        self.cursor = history.cursor;
                        self.view.has_more = history.has_more && !history.rows.is_empty();
                        let mut messages = Transcript::from_rows(&history.rows).messages;
                        messages.append(&mut self.transcript.messages);
                        self.transcript.messages = messages;
                    }
                    Err(error) => self.view.notice = format!("Could not load earlier messages: {error}"),
                }
            }
            Input::Resumed(epoch, result) if epoch == self.chat_epoch => match result {
                Ok(body) => {
                    self.attach(&body);
                    match body["running"].as_bool() {
                        Some(true) => self.transcript.streaming = true,
                        Some(false) => self.transcript.settle(),
                        None => {}
                    }
                }
                // A finished job has history but nothing to attach to.
                Err(error) => self.view.notice = format!("Opened read-only: {error}"),
            },
            Input::Created(epoch, body) if epoch == self.chat_epoch => {
                self.attach(&body);
                self.refresh_sessions();
            }
            Input::Submitted(epoch, id, result) if epoch == self.chat_epoch => {
                if let Err(error) = result {
                    self.transcript.fail(&id, &error);
                }
            }
            Input::RefreshRows(epoch) if epoch == self.chat_epoch => {
                self.refresh_queued = false;
                if let (Some(conn), Some(live), false) =
                    (self.conn.clone(), &self.live, self.transcript.streaming)
                {
                    let (id, profile) = (live.stored.clone(), live.profile.clone());
                    self.spawn(async move { Input::Rows(epoch, latest_history(conn, id, profile).await) });
                }
            }
            Input::Rows(epoch, Ok(history)) if epoch == self.chat_epoch => {
                // Stored rows replace the live copy only when they hold the same ending.
                let fresh = Transcript::from_rows(&history.rows);
                let last = |t: &Transcript| t.messages.last().map(|m| (m.role, m.text.trim().to_string()));
                let clean = self.transcript.messages.iter().all(|m| m.error.is_empty());
                if !self.transcript.streaming
                    && !self.paged
                    && clean
                    && last(&fresh) == last(&self.transcript)
                {
                    self.show_history(history);
                }
            }
            Input::Notice(text) => {
                if !text.is_empty() {
                    self.view.notice = text;
                }
            }
            _ => return,
        }
        self.touch();
    }

    fn connected(&mut self, result: Result<Connected, String>) {
        let ready = match result {
            Ok(ready) => ready,
            Err(error) => {
                let refused = ["refused that", "needs a username", "gateway URL", "does not offer"];
                if self.view.phase == Phase::Reconnecting && !refused.iter().any(|r| error.contains(r)) {
                    self.retry(error);
                } else {
                    self.view.phase = Phase::SignedOut;
                    self.view.notice = error;
                }
                return;
            }
        };
        self.retries = 0;
        self.conn = Some(ready.conn);
        self.create_keys = ready.create_keys;
        self.view.phase = Phase::Ready;
        self.view.notice.clear();
        self.view.version = ready.version;
        if !ready.profiles.iter().any(|p| p.name == self.view.profile) {
            let home = ready.profiles.iter().find(|p| p.name == "default").unwrap_or(&ready.profiles[0]);
            self.view.profile = home.name.clone();
        }
        self.view.profiles = Arc::new(ready.profiles);
        match self.live.as_mut().map(|l| std::mem::take(&mut l.stored)) {
            Some(id) => {
                // The old subscription died with its socket.
                self.live = None;
                self.open(id, true);
            }
            None if self.transcript.messages.is_empty() => self.new_chat(),
            None => {}
        }
        self.refresh_sessions();
    }

    fn attach(&mut self, body: &Value) {
        let Some(live) = &mut self.live else {
            let id = body["session_id"].as_str().or_else(|| body["id"].as_str()).unwrap_or("").to_string();
            self.live = Some(Live {
                stored: body["stored_session_id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&id)
                    .to_string(),
                live: id,
                subscription: string(body, "subscription_id"),
                profile: self.view.profile.clone(),
            });
            return self.adopt_model(body);
        };
        if let Some(id) = body["session_id"].as_str().filter(|s| !s.is_empty()) {
            live.live = id.to_string();
        }
        if let Some(id) = body["stored_session_id"].as_str().filter(|s| !s.is_empty()) {
            live.stored = id.to_string();
        }
        live.subscription = string(body, "subscription_id");
        self.adopt_model(body);
    }

    fn adopt_model(&mut self, body: &Value) {
        if let Some(model) = body["info"]["model"].as_str().filter(|m| !m.is_empty())
            && self.view.model.is_empty()
        {
            self.view.model = model.to_string();
        }
    }

    fn socket(&mut self, event: SocketEvent) {
        match event {
            SocketEvent::Closed(reason) => {
                self.conn = None;
                self.view.prompt = None;
                self.transcript.settle();
                self.retry(reason);
            }
            SocketEvent::Request { id, method, params } => match request_prompt(&id, &method, &params) {
                Some(prompt) => self.view.prompt = Some(Arc::new(prompt)),
                None => {
                    if let Some(conn) = &self.conn {
                        conn.respond_error(id, &format!("Icyteru Native does not answer {method}."));
                    }
                    self.view.notice =
                        format!("Hermes asked for {method}. Answer it in the main Icyteru app.");
                }
            },
            SocketEvent::Event { kind, session, generation, payload } => {
                self.event(&kind, &session, generation, &payload);
            }
        }
    }

    fn event(&mut self, kind: &str, session: &str, generation: Option<i64>, payload: &Value) {
        let active = self
            .live
            .as_ref()
            .is_some_and(|l| !session.is_empty() && (l.live == session || l.stored == session));
        match kind {
            "approval.request" | "clarify.request" => {
                if let Some(prompt) = control_prompt(kind, session, generation, payload) {
                    self.view.prompt = Some(Arc::new(prompt));
                }
            }
            "approval.settled" | "clarify.settled" => {
                let settled = payload["prompt_id"].as_str().unwrap_or("");
                let same = self.view.prompt.as_ref().is_some_and(|p| match &p.reply {
                    Reply::Control { prompt, .. } => settled.is_empty() || prompt == settled,
                    Reply::Frame(_) => settled.is_empty(),
                });
                if same {
                    self.view.prompt = None;
                }
            }
            "session.info" => {
                let Some(running) = payload["running"].as_bool() else { return };
                if active {
                    if running {
                        self.transcript.streaming = true;
                    } else {
                        self.transcript.settle();
                        self.queue_refresh();
                    }
                }
                let id = if active { self.live.as_ref().unwrap().stored.as_str() } else { session };
                if let Some(index) =
                    self.view.sessions.iter().position(|s| s.id == id && s.running != running)
                {
                    Arc::make_mut(&mut self.view.sessions)[index].running = running;
                }
            }
            "session.title" => {
                let title = string(payload, "title");
                let id = if active { self.live.as_ref().unwrap().stored.as_str() } else { session };
                match self.view.sessions.iter().position(|s| s.id == id) {
                    Some(index) if !title.is_empty() => {
                        Arc::make_mut(&mut self.view.sessions)[index].title = title;
                    }
                    _ => self.refresh_sessions(),
                }
            }
            // Another chat's turn must never be painted into this one.
            _ if active => {
                if self.transcript.apply(kind, payload) && kind == "message.complete" {
                    self.queue_refresh();
                    self.refresh_sessions();
                }
            }
            "message.complete" => self.refresh_sessions(),
            _ => {}
        }
    }

    fn queue_refresh(&mut self) {
        if self.refresh_queued || !self.transcript.messages.iter().any(|m| m.role == Role::Assistant) {
            return;
        }
        self.refresh_queued = true;
        let epoch = self.chat_epoch;
        self.spawn(async move {
            sleep(Duration::from_millis(1500)).await;
            Input::RefreshRows(epoch)
        });
    }
}
