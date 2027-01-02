//! The client actor: one task owns every piece of state, so a late answer can
//! only be applied after its epoch is checked, and the UI just paints views.

use std::{collections::HashMap, sync::Arc, time::Duration};

use serde_json::{Value, json};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep, sleep_until},
};

use sha2::{Digest, Sha256};

use crate::{
    agents::{self, Child, LiveAgent, Task},
    connection::Card,
    diary,
    gateway::{self, Conn, Credentials, LOST, SocketEvent},
    groups::{self, Group, Groups, Room},
    media::{SITE_ICONS, VIDEO_THUMBS},
    ops::{self, Chat, Draft, Inventory, ModelChange, ModelChoice, ModelPick, Quota, Submit},
    pet::{self, Pets, Pixels, Sheet},
    threads::{self, Report, Threads},
    transcript::{Media, Message, Role, STEER, Transcript, is_delegate, is_read_steer, now},
    usage::Usage,
    wiki::{self, Wiki},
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
    pub preview: String,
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
    pub pinned: bool,
    pub hidden: bool,
    active: f64,
    /// Everything the apps store about it; it is only ever saved whole.
    meta: Value,
}

/// How loud an [`Alert`] is.
pub const INFO: i32 = 0;
pub const WARN: i32 = 1;
pub const ERROR: i32 = 2;
pub const SUCCESS: i32 = 3;

/// Something the system itself has to say, outside of any reply.
#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    /// Counts up, so a reader knows which ones are new.
    pub number: u64,
    pub key: String,
    pub text: String,
    pub detail: String,
    pub level: i32,
    pub at: f64,
    /// How long to show it; `None` until it is closed.
    pub stay: Option<Duration>,
    /// Hermes took it back.
    pub gone: bool,
}

/// Something that happened in a chat, open or not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct News {
    /// Counts up, so a reader knows which ones are new.
    pub number: u64,
    pub session: String,
    pub profile: String,
    pub title: String,
    pub body: String,
}

/// What happened since then, by the gateway's clock. Without a time it only
/// finds out what the time is, so old news stays old.
///
/// Also tells the revision of the threads, `None` from a server without them.
async fn news(
    conn: &Conn,
    since: Option<f64>,
    profiles: Vec<String>,
) -> Option<(f64, Vec<News>, Option<u64>)> {
    /// After a long time away the latest are enough.
    const MOST: usize = 3;
    let path = format!("/api/plugins/icyteru-push/events?since={}", since.unwrap_or(0.0));
    let body = conn.get_json(&path).await.ok()?;
    let threads = body["threads"].as_u64();
    let rows = rows_of(&body, &["events"]);
    let latest = rows.iter().filter_map(|row| row["at"].as_f64()).fold(since.unwrap_or(0.0), f64::max);
    let mut found: Vec<News> = Vec::new();
    if since.is_none() {
        return Some((latest, found, threads));
    }
    for row in rows.iter().rev() {
        let session = string(row, "session_id");
        if found.len() == MOST || found.iter().any(|news| news.session == session) {
            continue;
        }
        let mut news =
            News { session, body: string(row, "body"), title: string(row, "title"), ..News::default() };
        let mut chat = None;
        for profile in &profiles {
            let path = format!("/api/sessions/{}?profile={}", encode(&news.session), encode(profile));
            if let Ok(detail) = conn.get_json(&path).await {
                let detail = if detail["session"].is_object() { detail["session"].clone() } else { detail };
                chat = Some((profile.clone(), detail));
                break;
            }
        }
        match chat {
            // Subagents and jobs answer to someone else.
            Some((_, chat)) if NOT_CHATS.contains(&chat["source"].as_str().unwrap_or("")) => continue,
            Some((profile, chat)) => {
                news.profile = profile;
                let name = string(&chat, "title");
                match row["kind"] == "reply" {
                    true if !name.is_empty() => news.title = name,
                    false if !name.is_empty() => news.title = format!("{}: {name}", news.title),
                    _ => {}
                }
            }
            None => news.session.clear(),
        }
        found.push(news);
    }
    found.reverse();
    Some((latest, found, threads))
}

/// A workspace Hermes knows by name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Project {
    pub name: String,
    pub path: String,
}

/// A project that is being made, and how the last try ended.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Making {
    pub busy: bool,
    pub error: String,
    /// Counts the projects made, so the form closes once for each.
    pub done: u64,
}

/// Where a project of this name would go: beside the others.
pub fn suggest_folder(projects: &[Project], name: &str) -> String {
    let mut slug = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        match c {
            c if c.is_alphanumeric() || c == '_' => slug.push(c),
            _ if !slug.is_empty() && !slug.ends_with('-') => slug.push('-'),
            _ => {}
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        return String::new();
    }
    let mut parents: HashMap<&str, usize> = HashMap::new();
    for project in projects {
        // The separator stays on, as it differs between systems.
        if let Some(end) = project.path.rfind(['/', '\\']) {
            *parents.entry(&project.path[..=end]).or_default() += 1;
        }
    }
    let usual = parents.into_iter().max_by_key(|(parent, count)| (*count, std::cmp::Reverse(parent.len())));
    format!("{}{slug}", usual.map_or("~/", |(parent, _)| parent))
}

async fn make_project(conn: &Conn, profile: &str, name: &str, folder: &str) -> Result<Project, String> {
    // Hermes only writes down where a project is, and a chat needs the folder to be there.
    conn.post_json("/api/files/mkdir", &json!({ "path": folder }))
        .await
        .map_err(|error| format!("Could not create the folder: {error}"))?;
    let params = json!({ "profile": profile, "name": name, "folders": [folder] });
    let made = conn.rpc("projects.create", params).await.map_err(|error| {
        match error.contains("already belongs to project") {
            true => "That folder already belongs to a project.".into(),
            false => format!("Could not create the project: {error}"),
        }
    })?;
    let row = &made["project"];
    match string(row, "primary_path") {
        path if path.is_empty() => Err("Hermes did not return the new project.".into()),
        path => Ok(Project { name: string(row, "name"), path }),
    }
}

/// Where the open chat works, or the next one will.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    /// The project's name, or that of a repository outside of any project.
    pub name: String,
    /// The folder of the project; empty outside of one.
    pub project: String,
    pub branch: String,
    /// Where its commands run, inside of a project or not.
    pub folder: String,
}

impl Place {
    fn from_info(info: &Value) -> Option<Place> {
        let folder = info["cwd"].as_str()?;
        let (project, branch) = (&info["project"], string(info, "branch"));
        let name = match string(project, "name") {
            // Without a repository it is only where the gateway happens to run.
            name if name.is_empty() && !branch.is_empty() => {
                folder.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("").into()
            }
            name => name,
        };
        Some(Place { name, project: string(project, "primary_path"), branch, folder: folder.into() })
    }
}

/// The projects shared with this profile, by name.
fn projects_from(payload: &Value, profile: &str) -> Vec<Project> {
    let mut projects: Vec<Project> = rows_of(payload, &["projects"])
        .iter()
        .filter(|row| row["archived"] != true)
        .filter(|row| {
            let agents = strings(&row["agents"]);
            agents.is_empty() || agents.iter().any(|agent| agent == profile)
        })
        .map(|row| Project { name: string(row, "name"), path: string(row, "primary_path") })
        .filter(|project| !project.path.is_empty())
        .collect();
    projects.sort_by_key(|project| project.name.to_lowercase());
    projects
}

/// A scheduled job.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: String,
    pub name: String,
    pub schedule: String,
    /// When it runs next; 0 when unknown.
    pub next: f64,
    pub active: bool,
    pub running: bool,
    pub failed: bool,
}

/// What a scheduled job left in the Inbox.
#[derive(Clone, Debug, PartialEq)]
pub struct Delivery {
    pub id: String,
    pub name: String,
    pub at: f64,
    pub preview: String,
    pub unread: bool,
    pub running: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub id: String,
    pub text: String,
    pub choices: Vec<String>,
    pub multi: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptKind {
    Approval,
    Clarify,
    /// One masked value: a password, a one-time code or a master password.
    Secret,
    /// An identifier and a password to keep in the vault.
    Login,
}

#[derive(Clone, Debug, PartialEq)]
enum Reply {
    /// A display test: nothing waits for the answer.
    Test(String),
    /// A control event, answered with an RPC.
    Control {
        session: String,
        prompt: String,
        generation: i64,
    },
    /// A server request, answered with its own frame id.
    Frame(Value),
    /// Prompts of other chats, answered over REST.
    RemoteApproval {
        session: String,
        id: String,
        command: String,
    },
    RemoteClarify(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    pub kind: PromptKind,
    pub title: String,
    pub body: String,
    /// Approval choices; empty for a clarify.
    pub choices: Vec<String>,
    pub questions: Vec<Question>,
    reply: Reply,
}

impl Prompt {
    /// Whether it belongs to another chat than the open one.
    pub fn is_remote(&self) -> bool {
        matches!(self.reply, Reply::RemoteApproval { .. } | Reply::RemoteClarify(_))
    }

    /// Whether a refusal can carry a reason to Hermes.
    pub fn takes_reason(&self) -> bool {
        self.kind == PromptKind::Approval && !matches!(self.reply, Reply::Frame(_))
    }

    pub fn key(&self) -> &str {
        match &self.reply {
            Reply::Control { prompt: id, .. }
            | Reply::Test(id)
            | Reply::RemoteApproval { id, .. }
            | Reply::RemoteClarify(id) => id,
            Reply::Frame(_) => "",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueState {
    Queued,
    Unknown,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Queued {
    pub id: String,
    pub text: String,
    pub files: Vec<String>,
    pub state: QueueState,
    session: String,
    profile: String,
    admission: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Compress {
    pub running: bool,
    pub failed: bool,
    pub message: String,
    pub started: Instant,
    pub session: String,
    request: String,
}

#[derive(Clone, Default)]
pub struct SplitView {
    pub active: String,
    pub title: String,
    pub messages: Vec<Arc<Message>>,
    pub streaming: bool,
    pub loading: bool,
    pub epoch: u64,
}

#[derive(Clone, Default)]
pub struct View {
    pub phase: Phase,
    /// Signing in with a saved login, so nobody has to type anything.
    pub saved: bool,
    pub notice: String,
    pub version: String,
    pub profiles: Arc<Vec<Profile>>,
    pub inbox: Arc<Vec<Delivery>>,
    pub jobs: Arc<Vec<Job>>,
    pub wiki: Arc<Wiki>,
    pub threads: Arc<Threads>,
    pub usage: Usage,
    pub groups: Arc<Groups>,
    /// Of the agent whose chats are shown; none while it is put away.
    pub pet: Option<Arc<Sheet>>,
    pub pets: Arc<Pets>,
    /// Unknown until asked for.
    pub projects: Option<Arc<Vec<Project>>>,
    /// The latest few, newest last.
    pub news: Arc<Vec<News>>,
    pub place: Place,
    pub making: Making,
    /// A file or page the agent wants to be seen, numbered.
    pub shown: Option<Arc<Shown>>,
    pub alerts: Arc<Vec<Alert>>,
    /// What Hermes learned from the open chat, and when.
    pub reviews: Vec<(f64, String)>,
    /// Pictures of the profiles, by name.
    pub avatars: Arc<HashMap<String, image::RgbaImage>>,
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
    /// All pending prompts (active chat first, followed by remote chats).
    pub prompts: Vec<Arc<Prompt>>,
    /// Side-by-side split chat pane (optional second live session).
    pub split: Option<Arc<SplitView>>,
    /// Changes whenever another chat is shown, so the view jumps to its end.
    pub epoch: u64,
    pub provider: String,
    pub models: Arc<Vec<ModelChoice>>,
    /// Question to answer before a guarded model is switched to.
    pub model_confirm: String,
    /// Effort chosen for this chat; empty when it follows `global_reasoning`.
    pub reasoning: String,
    pub global_reasoning: String,
    pub queued: Vec<Queued>,
    pub compress: Option<Compress>,
    /// Steers of the open chat that Hermes has not read yet.
    pub steers: Vec<String>,
    /// Drafts that could not be sent, each with its chat (see `key`), and numbered
    /// so it is put back only once.
    pub restore: Vec<(u64, String, Arc<Draft>)>,
    pub connection: Option<Arc<Card>>,
    pub quotas: Arc<Vec<Quota>>,
    pub tasks: Arc<Vec<Task>>,
    /// Subagents at work, and the stored chats of all of them.
    pub agents: Arc<Vec<LiveAgent>>,
    pub children: Arc<Vec<Child>>,
}

impl View {
    /// Names the open chat, or the one about to be started, across profiles.
    pub fn key(&self) -> String {
        chat_key(&self.profile, &self.active)
    }
}

fn chat_key(profile: &str, stored: &str) -> String {
    format!("{profile}/{stored}")
}

/// Receives a file's contents, off the UI thread.
pub type Fetched = Box<dyn FnOnce(Result<Vec<u8>, String>) + Send>;

/// Receives the stored rows of a chat, off the UI thread.
pub type FetchedRows = Box<dyn FnOnce(Result<Vec<Value>, String>) + Send>;

#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub number: u64,
    /// A path on the Hermes host, or an address.
    pub place: String,
    pub label: String,
}

/// Receives an answer of the gateway, off the UI thread.
pub type Answered = Box<dyn FnOnce(Result<Value, String>) + Send>;

/// Something to write, as path and body.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Post(String, Value),
    Put(String, Value),
}

/// Receives the answers to a list of writes, off the UI thread.
pub type Written = Box<dyn FnOnce(Result<Vec<Value>, String>) + Send>;

/// Receives the notes of the diary, off the UI thread.
pub type Noted = Box<dyn FnOnce(Result<Vec<diary::Note>, String>) + Send>;
pub type Boarded = Box<dyn FnOnce(Result<crate::kanban::Outcome, String>) + Send>;
/// Receives what a new agent still lacks.
pub type Made = Box<dyn FnOnce(Result<Vec<String>, String>) + Send>;

pub enum Command {
    Diary(diary::Work, Noted),
    Kanban(crate::kanban::Work, Boarded),
    /// What a web page calls itself.
    PageTitle(String, Box<dyn FnOnce(String) + Send>),
    MakeAgent {
        params: Value,
        title: String,
        done: Made,
    },
    /// One after the other, up to the first that fails or asks something.
    Write(Vec<Change>, Written),
    Fetch(String, Fetched),
    /// Look something up that only its asker cares about.
    Read(String, Answered),
    /// The newest messages of another chat of this profile, without opening it.
    ReadChat(String, FetchedRows),
    Connect {
        creds: Credentials,
        profile: String,
        saved: bool,
    },
    Disconnect,
    SelectProfile(String),
    Pin(String, bool),
    PinProfile(String, bool),
    HideProfile(String, bool),
    /// Only the shown name; the profile itself keeps its own.
    RenameProfile(String, String),
    /// Show another main model of an agent, which was just saved.
    ProfileModel(String, String),
    /// Without a picture the stored one is removed.
    SetAvatar(String, Option<image::RgbaImage>),
    /// Pixels per unit of length, for how large the pet has to be.
    PetDensity(f32),
    ShowPet(bool),
    PetScale(f32),
    /// Load the pets to choose from, or drop them.
    ShowPets(bool),
    PetThumb(String),
    UsePet(String),
    RemovePet(String),
    LoadInbox,
    /// Load the Memory Wiki, or drop it.
    ShowWiki(bool),
    ReadSkill(String),
    /// How full the open chat is.
    LoadUsage,
    /// Load the group chats, or drop them.
    ShowGroups(bool),
    OpenGroup(String),
    SendGroup {
        text: String,
        files: Vec<crate::ops::Attachment>,
        /// The conversation to answer in; a new one without.
        thread: Option<String>,
    },
    /// Any other change to the open room; its id and the agent are added here.
    /// Several are made one after the other, up to the first that fails.
    ChangeGroup(Vec<(&'static str, Value)>),
    SaveGroupFile {
        event: String,
        file: String,
        target: std::path::PathBuf,
    },
    StopGroup,
    MakeGroup {
        name: String,
        members: Vec<String>,
    },
    DisbandGroup(String),
    /// Open a chat of any agent, as soon as there is a connection.
    Visit {
        session: String,
        profile: String,
    },
    LoadProjects,
    /// Make a project and work in it.
    MakeProject {
        name: String,
        folder: String,
    },
    /// Work in the project at this path; empty for none, before a chat has started.
    SetProject(String),
    /// Run a scheduled job now, on top of its schedule.
    RunJob(String),
    /// Mark a delivery read or unread.
    ReadInbox(String, bool),
    Rename(String, String),
    /// The threads known from before.
    KnowThreads(Threads),
    /// Give a task its own chat, which reports to this one.
    NewThread {
        parent: String,
        title: String,
        task: String,
    },
    /// Go on in a copy of this chat.
    Branch(String),
    /// Every stored row of a chat, for a file.
    ReadWhole(String, Box<dyn FnOnce(Result<Vec<Value>, String>) + Send>),
    Open(String),
    NewChat,
    OpenSplit(String),
    CloseSplit,
    SendSplit(String),
    InterruptSplit,
    Send(Draft),
    Queue(Draft),
    Steer(String),
    Redirect(String),
    InterruptAndSend(Draft),
    EditQueued(String, String),
    RemoveQueued(String),
    SendQueuedNow(String),
    ResumeQueue,
    Compress,
    LoadModels,
    SetModel {
        model: String,
        provider: String,
    },
    ConfirmModel(bool),
    SetReasoning(String),
    Stop,
    LoadEarlier,
    /// One answer per question, the approval choice, or the secret values;
    /// empty strings skip a secret. Names the prompt that was on screen, so an
    /// answer can never land on one that replaced it meanwhile.
    Answer(Arc<Prompt>, Vec<String>),
    /// Approve or skip one row of the connections card, or continue past it.
    Connection {
        id: String,
        target: Option<(String, bool, serde_json::Map<String, Value>)>,
    },
    HideConnection,
    /// Whether Hermes should send the model's reasoning.
    ShowThoughts(bool),
    /// Ask the gateway for a harmless approval card.
    TestApproval,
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
    Sessions(u64, Result<(Vec<Session>, bool), String>),
    History(u64, Result<History, String>),
    Earlier(u64, Result<History, String>),
    Resumed(u64, Result<Value, String>),
    SplitHistory(u64, Result<History, String>),
    SplitResumed(u64, Result<Value, String>),
    SplitSent(u64, Result<(), String>),
    Created(u64, Value),
    Submitted(u64, String, Sent, Result<Value, String>),
    Queued(Queued, Draft, Result<Value, String>),
    PollQueue,
    Receipts(Vec<(String, Value)>),
    QueueEdited(String, String, Result<Value, String>),
    /// The entry left the queue; its text goes out as a steer when set.
    QueueRemoved(String, Option<String>, Result<bool, String>),
    /// Whether the running turn took the steer with this id.
    Steered(u64, String, Result<bool, String>),
    QueueSteered(String),
    /// A pin or a name was stored, or not.
    SessionSaved(Result<(), String>),
    /// The profiles as they were, in case the change was refused.
    Profiles(Vec<Profile>),
    ProfileSaved(Arc<Vec<Profile>>, Result<(), String>),
    /// `None` from a gateway without an Inbox.
    Inbox(String, Option<Vec<Delivery>>),
    Avatar(String, image::RgbaImage),
    /// All of these with the agent they are about.
    Pet(String, Result<Option<Arc<Sheet>>, String>),
    Pets(String, Result<Value, String>),
    PetThumb(String, Option<Pixels>),
    /// The one that is used now, or none.
    PetSet(String, Result<Option<String>, String>),
    PetGone(String, String, Result<(), String>),
    AvatarSaved(String, Result<Option<image::RgbaImage>, String>),
    Jobs(String, Result<Vec<Job>, String>),
    Wiki(String, wiki::Part),
    Usage(u64, Value, Option<u64>),
    /// The groups, and who may sit in one.
    Groups(String, Result<Vec<Group>, String>, Vec<String>),
    Room(String, Result<groups::News, String>, bool),
    PollRoom(String),
    GroupSent(String, Result<(), String>),
    GroupChanged(String, Result<(), String>),
    GroupFile(String),
    GroupMade(String, Result<String, String>),
    GroupGone(String, Result<(), String>),
    /// The chat it belongs to, the task to give back if it failed, and the new
    /// chat with a note.
    ThreadMade(String, String, Option<String>, Result<(String, String), String>),
    Report(String, String, Report),
    Projects(String, Result<Vec<Project>, String>),
    Moved(u64, Result<Value, String>),
    News(u64, Option<(f64, Vec<News>, Option<u64>)>),
    /// What the server knows of threads: who belongs where, and what to start.
    Threads(u64, u64, Result<Value, String>),
    /// A thread the agent asked for: its profile, the chat it belongs to, its id.
    AskedThread(String, String, Option<String>),
    PollNews(u64),
    ProjectMade(u64, String, Result<Project, String>),
    JobStarted(String, Result<(), String>),
    /// The newest stored rows, to see which steers were read.
    SteerRows(u64, Vec<Value>),
    /// Stored steps of the running turn, and which try this was.
    StepRows(u64, Vec<Value>, u32),
    Slash(u64, String, Draft, Result<(String, Option<String>), String>),
    Compressed(String, Result<(String, Option<String>), String>),
    CompressExpired(String),
    Models(u64, Result<Inventory, String>),
    ModelChanged(u64, Result<ModelChange, String>),
    Reasoning(u64, u64, String, String),
    ReasoningSet(u64, Result<String, String>),
    RefreshRows(u64),
    Rows(u64, Result<History, String>),
    Remote(u64, Option<Vec<Prompt>>),
    PollRemote(u64),
    /// Work beside the turn, and whether to look again later.
    Side(u64, Side, bool),
    PollSide(u64),
    RemoteAnswered(String, Result<(), String>),
    /// Quotas, whether more are on their way, and how often that was asked.
    Quotas(u64, (Vec<Quota>, bool), u8),
    Connection(String, Result<Value, String>),
    ConnectionAnswered(String, bool, Result<(), String>),
    PollConnection(String),
    Notice(String),
}

/// What could be read; `None` keeps what is shown.
struct Side {
    tasks: Option<Vec<Task>>,
    agents: Option<Vec<LiveAgent>>,
    children: Option<Vec<Child>>,
}

/// A submitted prompt, kept so a dropped socket can repeat it under the same id.
#[derive(Clone)]
struct Sent {
    input_id: String,
    draft: Draft,
}

impl Sent {
    fn message_id(&self) -> String {
        format!("local-{}", self.input_id)
    }
}

/// Where an operation runs: the open chat, or one that is created first.
enum Target {
    Open(Chat),
    New { conn: Arc<Conn>, create: Value, profile: String, epoch: u64, tx: mpsc::UnboundedSender<Input> },
}

impl Target {
    async fn ready(self) -> Result<Chat, String> {
        let (conn, create, profile, epoch, tx) = match self {
            Target::Open(chat) => return Ok(chat),
            Target::New { conn, create, profile, epoch, tx } => (conn, create, profile, epoch, tx),
        };
        let created = conn.rpc("session.create", create).await?;
        let id = created["session_id"].as_str().or_else(|| created["id"].as_str());
        let id = id.ok_or("Hermes did not return a session id.")?.to_string();
        let _ = conn.rpc("onboarding.skip", json!({ "session_id": id, "profile": profile })).await;
        let stored = created["stored_session_id"].as_str().unwrap_or(&id).to_string();
        // Creating does not subscribe, and uploads need a subscription; resuming does.
        let resume =
            json!({ "session_id": stored, "omit_messages": true, "defer_history": true, "profile": profile });
        let resumed = conn.rpc("session.resume", resume).await.unwrap_or(created);
        let live = resumed["session_id"].as_str().unwrap_or(&id).to_string();
        // Queued before the operation itself, so its events find the new chat.
        let _ = tx.send(Input::Created(epoch, resumed));
        Ok(Chat { conn, live, stored, profile })
    }
}

/// Words sent into a running turn, until Hermes reads them.
struct Steer {
    id: String,
    chat: String,
    draft: Draft,
    sent: f64,
    redirect: bool,
    /// The gateway has it.
    accepted: bool,
    /// The running calls ended since, and with them it is read.
    read: bool,
}

struct Live {
    live: String,
    stored: String,
    subscription: String,
    profile: String,
}

struct SplitState {
    live: Live,
    transcript: Transcript,
    title: String,
    epoch: u64,
    loading: bool,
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
    /// Counts the picks of an effort, as an answer from before one is out of date.
    effort_picks: u64,
    /// Where new chats start.
    next_place: Place,
    /// The gateway's time of the last news.
    news_since: Option<f64>,
    /// The revision of the server's threads that was read last.
    threads_seen: u64,
    shares_threads: bool,
    /// The chat and agent to open once connected.
    visit: Option<(String, String)>,
    transcript: Transcript,
    cursor: String,
    loaded: usize,
    paged: bool,
    loading_earlier: bool,
    refresh_queued: bool,
    pace: crate::usage::Pace,
    pet_density: f32,
    /// Pets whose picture is waited for, the newest last, and how many are on their way.
    pet_queue: Vec<String>,
    pet_asked: usize,
    /// Pets whose picture is there, the oldest first.
    pet_kept: std::collections::VecDeque<String>,
    /// Generation and admission of the running turn; both fence control calls.
    generation: i64,
    admission: String,
    /// Prompt whose socket died before the gateway confirmed it.
    /// A prompt lost with its connection, and the chat it belongs to.
    resend: Option<(String, Sent)>,
    polling: bool,
    thoughts: bool,
    steers: Vec<Steer>,
    /// Reviews by chat; Hermes does not store them.
    reviews: HashMap<String, Vec<(f64, String)>>,
    /// Names the running gateway process; another one means it was restarted.
    boot: String,
    restarted: bool,
    lost_at: Option<Instant>,
    /// The chat whose stored rows are being checked for read steers.
    watching: Option<u64>,
    restores: u64,
    model_pick: Option<ModelPick>,
    /// Prompts waiting in other chats, and those answered since the last poll.
    remote: Vec<Arc<Prompt>>,
    answered: Vec<String>,
    /// What the threads of the open chat said, and those being read.
    reports: HashMap<String, Report>,
    reading: Vec<String>,
    cards: Vec<Arc<Message>>,
    /// The list of the subagents' stored chats has to be read again.
    children_stale: bool,
    split: Option<SplitState>,
    split_epoch: u64,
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
        effort_picks: 0,
        next_place: Place::default(),
        news_since: None,
        threads_seen: u64::MAX,
        shares_threads: false,
        visit: None,
        transcript: Transcript::default(),
        cursor: String::new(),
        loaded: 0,
        paged: false,
        loading_earlier: false,
        refresh_queued: false,
        generation: 0,
        pace: crate::usage::Pace::default(),
        pet_density: 0.0,
        pet_queue: vec![],
        pet_asked: 0,
        pet_kept: Default::default(),
        admission: String::new(),
        resend: None,
        polling: false,
        thoughts: false,
        steers: vec![],
        reviews: HashMap::new(),
        boot: String::new(),
        restarted: false,
        lost_at: None,
        watching: None,
        restores: 0,
        model_pick: None,
        remote: vec![],
        answered: vec![],
        reports: HashMap::new(),
        reading: vec![],
        cards: vec![],
        children_stale: true,
        split: None,
        split_epoch: 0,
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

const OFFLINE: &str = "Not connected to Hermes yet.";
const UNSURE: &str = "The connection was lost, so check the chat before sending it again.";
const LATE_STEER: &str = "The task ended before your steer arrived, so it goes in as a new message.";
const PAUSED: &str = "Connection lost. Hermes keeps compressing; checking again after reconnecting…";

impl Queued {
    fn params(&self) -> Value {
        json!({ "session_id": self.session, "admission_id": self.admission, "profile": self.profile })
    }
}

/// Drop a queued message; false when it had already started and so still runs.
async fn cancel(conn: &Conn, entry: &Queued) -> Result<bool, String> {
    let receipt = conn.rpc("prompt.cancel", entry.params()).await?;
    let outcome = receipt["outcome"].as_str().unwrap_or("");
    if receipt["status"] == "terminal" && outcome == "cancelled" {
        return Ok(true);
    }
    if receipt["status"] == "started" || outcome == "interrupted" {
        return Ok(false);
    }
    Err("Hermes did not confirm the cancel. Check the chat before trying again.".into())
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

pub fn rows_of<'a>(value: &'a Value, keys: &[&str]) -> &'a [Value] {
    if let Some(rows) = value.as_array() {
        return rows;
    }
    keys.iter().find_map(|key| value[*key].as_array()).map(Vec::as_slice).unwrap_or(&[])
}

pub fn encode(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

/// How long a passing alert is shown.
const BRIEF: Duration = Duration::from_secs(8);

fn first_text(value: &Value, keys: &[&str]) -> String {
    keys.iter().map(|key| string(value, key)).find(|text| !text.is_empty()).unwrap_or_default()
}

const NOT_CHATS: [&str; 3] = ["cron", "oneshot", "subagent"];

pub fn sessions_from(payload: &Value) -> Vec<Session> {
    let clean = |value: &Value, most: usize| {
        let text = value.as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        text.chars().take(most).collect::<String>()
    };
    rows_of(payload, &["sessions", "rows", "data"])
        .iter()
        .filter_map(|row| {
            let id = row["session_id"].as_str().or_else(|| row["id"].as_str()).filter(|id| !id.is_empty())?;
            let source = string(row, "source");
            // Scheduled runs and one-shot jobs are not conversations.
            if NOT_CHATS.contains(&source.as_str()) {
                return None;
            }
            let title = [&row["title"], &row["preview"]]
                .into_iter()
                .map(|text| clean(text, 80))
                .find(|t| !t.is_empty())
                .unwrap_or_else(|| "New chat".into());
            let updated =
                ["last_active_at", "last_active", "started_at"].iter().find_map(|k| row[*k].as_f64());
            Some(Session {
                id: id.to_string(),
                title,
                preview: clean(&row["preview"], 200),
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
    let mut profiles: Vec<Profile> = rows_of(payload, &["profiles"])
        .iter()
        .filter_map(|row| {
            let name = row["name"].as_str().map(str::trim).filter(|n| !n.is_empty())?;
            let bots = &row["ui_meta"]["hermes-bots"];
            let label = [&bots["title"], &row["display_name"], &row["bot_title"]]
                .into_iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or(if name == "default" { "Hermes" } else { name });
            let active = ["canonical_session", "last_session"]
                .iter()
                .find_map(|key| row[*key]["last_active"].as_f64())
                .unwrap_or(0.0);
            Some(Profile {
                name: name.into(),
                label: label.into(),
                model: string(row, "model"),
                pinned: bots["pinned"] == true,
                hidden: bots["hidden"] == true,
                active,
                meta: if bots.is_object() { bots.clone() } else { json!({}) },
            })
        })
        .collect();
    sort_profiles(&mut profiles);
    profiles
}

/// All agents. The gateway names the model of its own profile only, the web API that of each.
async fn roster(conn: &Conn) -> Result<Vec<Profile>, String> {
    let listed = conn.rpc("profiles.list", json!({ "include_sessions": true })).await?;
    let mut profiles = profiles_from(&listed);
    if profiles.iter().any(|profile| profile.model.is_empty())
        && let Ok(body) = conn.get_json("/api/profiles").await
    {
        add_models(&mut profiles, &body);
    }
    Ok(profiles)
}

fn add_models(profiles: &mut [Profile], body: &Value) {
    for row in rows_of(body, &["profiles"]) {
        let name = string(&row, "name");
        if let Some(profile) = profiles.iter_mut().find(|p| p.name == name && p.model.is_empty()) {
            profile.model = string(&row, "model");
        }
    }
}

fn sort_profiles(profiles: &mut [Profile]) {
    profiles.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.active.total_cmp(&a.active)));
}

/// The jobs that will run first come first, paused ones last.
fn jobs_from(payload: &Value) -> Vec<Job> {
    let mut jobs: Vec<Job> = rows_of(payload, &["jobs"])
        .iter()
        .filter_map(|row| {
            let id = first_text(row, &["job_id", "id"]);
            let next =
                row["next_run_at"].as_str().and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok());
            let state = row["state"].as_str().unwrap_or("");
            (!id.is_empty()).then(|| Job {
                name: Some(string(row, "name")).filter(|name| !name.is_empty()).unwrap_or_else(|| id.clone()),
                schedule: first_text(row, &["schedule_display", "schedule"]),
                next: next.map_or(0.0, |at| at.timestamp() as f64),
                active: row["enabled"] != false && !matches!(state, "paused" | "completed"),
                running: state == "running",
                failed: row["last_status"]
                    .as_str()
                    .is_some_and(|status| matches!(status, "error" | "failed")),
                id,
            })
        })
        .collect();
    jobs.sort_by(|a, b| b.active.cmp(&a.active).then(a.next.total_cmp(&b.next)));
    jobs
}

fn deliveries_from(payload: &Value) -> Vec<Delivery> {
    rows_of(payload, &["items"])
        .iter()
        .filter_map(|row| {
            let id = row["session_id"].as_str().filter(|id| !id.is_empty())?;
            let name = [&row["job_name"], &row["job_id"]]
                .into_iter()
                .filter_map(Value::as_str)
                .find(|name| !name.trim().is_empty())
                .unwrap_or("Routine");
            Some(Delivery {
                id: id.into(),
                name: name.trim().into(),
                at: row["delivered_at"].as_f64().unwrap_or(0.0),
                preview: string(row, "preview"),
                unread: row["unread"] == true,
                running: row["running"] == true,
            })
        })
        .collect()
}

/// The picture of a profile, no larger than it is ever shown.
async fn avatar(conn: &Conn, name: &str) -> Option<image::RgbaImage> {
    let asked = conn.rpc("profiles.get_asset", json!({ "name": name, "asset": "avatar" })).await.ok()?;
    let encoded: String = asked["data"].as_str()?.split_once(";base64,")?.1.split_whitespace().collect();
    let decode = move || {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD.decode(encoded).ok()?;
        let picture = image::load_from_memory(&bytes).ok()?;
        Some(picture.resize_to_fill(144, 144, image::imageops::FilterType::Triangle).into_rgba8())
    };
    tokio::task::spawn_blocking(decode).await.ok()?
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
    let mut profiles = roster(&conn).await.unwrap_or_default();
    if profiles.is_empty() {
        profiles = conn.get_json("/api/profiles").await.map(|v| profiles_from(&v)).unwrap_or_default();
    }
    if profiles.is_empty() {
        profiles = profiles_from(&json!([{ "name": "default" }]));
    }
    Ok(Connected { conn, version, profiles, create_keys })
}

/// The socket lists at most 200 rows, most of which may be scheduled runs. This
/// route can leave those out, so chats further back are found as well.
/// Also tells whether every page arrived.
async fn stored_chats(conn: &Conn, profile: &str) -> (Vec<Vec<Session>>, bool) {
    const LIMIT: usize = 100;
    let mut pages = Vec::new();
    for page in 0..10 {
        let path = format!(
            "/api/sessions?limit={LIMIT}&offset={}&order=recent&exclude_sources={}&profile={}",
            page * LIMIT,
            NOT_CHATS.join(","),
            encode(profile)
        );
        let Ok(body) = conn.get_json(&path).await else { return (pages, false) };
        pages.push(sessions_from(&body));
        if rows_of(&body, &["sessions"]).len() < LIMIT {
            break;
        }
    }
    (pages, true)
}

pub async fn rename_session(conn: &Conn, id: &str, profile: &str, title: &str) -> Result<(), String> {
    let path = format!("/api/sessions/{}", encode(id));
    let state = conn.get_json(&format!("{path}/mutation-snapshot?profile={}", encode(profile))).await?;
    if state["exists"] == false {
        return Err("That chat no longer exists.".into());
    }
    let body = json!({
        "title": title,
        "profile": profile,
        "request_id": format!("icy-rename-{}", uuid::Uuid::new_v4()),
        "expected_revision": state["runtime_revision"],
        "expected_generation": state["runtime_generation"],
    });
    conn.patch_json(&path, &body).await.map(drop).map_err(|error| {
        let has = |words: &[&str]| words.iter().any(|word| error.contains(word));
        if has(&["session_busy"]) {
            "That chat is busy. Try again when its turn has ended.".into()
        } else if has(&["revision_conflict", "stale_revision", "stale_generation"]) {
            "That chat changed in the meantime. Try again.".into()
        } else {
            error
        }
    })
}

/// Every stored row of a chat, oldest first.
async fn whole_history(conn: &Conn, id: &str, profile: &str) -> Result<Vec<Value>, String> {
    let mut page = history_page(conn, id, profile, "", 0).await?;
    let mut pages = vec![std::mem::take(&mut page.rows)];
    while page.has_more && !page.cursor.is_empty() && pages.len() < 500 {
        page = history_page(conn, id, profile, &page.cursor, 0).await?;
        pages.push(std::mem::take(&mut page.rows));
    }
    Ok(pages.into_iter().rev().flatten().collect())
}

/// The chats, and whether that is all of them.
async fn list_sessions(conn: Arc<Conn>, profile: String) -> Result<(Vec<Session>, bool), String> {
    // The stored picker omits chats that are still live, so both pages are needed.
    let (older, stored, live) = tokio::join!(
        stored_chats(&conn, &profile),
        conn.rpc(
            "session.list",
            json!({ "scope": "stored", "limit": 200, "picker": true, "profile": profile })
        ),
        conn.rpc("session.list", json!({ "limit": 200, "picker": true, "profile": profile })),
    );
    // Later pages win: only the live one knows what is running.
    let (mut pages, mut complete) = older;
    let known = pages.len();
    let mut failure = String::new();
    for page in [stored, live] {
        match page {
            Ok(value) => pages.push(sessions_from(&value)),
            Err(error) => {
                failure = error;
                complete = false;
            }
        }
    }
    if pages.len() == known {
        let plain = conn.rpc("session.list", json!({ "limit": 200 })).await.map_err(|_| failure)?;
        pages.push(sessions_from(&plain));
    }
    Ok((merge_sessions(pages), complete))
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
    let reply = if body["test"] == true {
        Reply::Test(prompt.clone())
    } else {
        Reply::Control { session: session.into(), prompt: prompt.clone(), generation }
    };
    Some(if kind == "approval.request" {
        approval(body, reply)
    } else {
        clarify(vec![question_from(body, prompt)], reply)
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
    let title = "Hermes wants approval".into();
    Prompt { kind: PromptKind::Approval, title, body: text, choices, questions: vec![], reply }
}

fn clarify(questions: Vec<Question>, reply: Reply) -> Prompt {
    let title = "Hermes has a question".into();
    Prompt { kind: PromptKind::Clarify, title, body: String::new(), choices: vec![], questions, reply }
}

/// Prompts for a secret. The value goes straight back in the reply frame and
/// is never written to the transcript, a log or the disk.
fn secret(method: &str, body: &Value, reply: Reply) -> Option<Prompt> {
    let field = |keys: &[&str], fallback: &str| {
        let found = keys.iter().filter_map(|k| body[*k].as_str()).map(str::trim).find(|v| !v.is_empty());
        found.unwrap_or(fallback).to_string()
    };
    let site = field(&["site"], "this site");
    let mut kind = PromptKind::Secret;
    let (title, text) = match method {
        "vault.unlock_prompt" => (
            format!("Unlock {}", field(&["display_name", "backend"], "your password manager")),
            "Enter the master password here. It goes straight to the vault and never reaches the model."
                .into(),
        ),
        "vault.code" => (
            format!("Code for {site}"),
            field(
                &["hint"],
                "Enter the one-time code. It goes straight to the vault and never reaches the model.",
            ),
        ),
        "vault.save_login" => {
            kind = PromptKind::Login;
            let origin = field(&["origin"], &site);
            (
                format!("Save login for {site}"),
                format!("Save this login for {origin}? It stays in the vault and never reaches the model."),
            )
        }
        "sudo" => ("Hermes needs a password".into(), field(&["command"], "Leave it blank to skip.")),
        "secret" => ("Hermes needs a secret".into(), field(&["command"], "Leave it blank to skip.")),
        _ => return None,
    };
    Some(Prompt { kind, title, body: text, choices: vec![], questions: vec![], reply })
}

fn remote_source(key: &str) -> String {
    let named =
        [(":telegram:", "Telegram"), (":discord:", "Discord"), (":slack:", "Slack"), (":local:", "desktop")];
    match named.iter().find(|(part, _)| key.contains(part)) {
        Some((_, name)) => format!("a {name} chat"),
        None => "another chat".into(),
    }
}

/// The socket refuses a reason, so an explained denial goes over REST. False
/// when it did not land; the caller must then still deny without the reason.
async fn deny_with_reason(conn: &Conn, id: &str, reason: &str) -> bool {
    let Ok(pending) = conn.get_json("/api/plugins/icyteru-push/pending-approvals").await else {
        return false;
    };
    let Some(row) = rows_of(&pending, &["pending"]).iter().find(|row| row["request_id"] == id) else {
        return false;
    };
    let body =
        json!({ "session_key": row["session_key"], "request_id": id, "choice": "deny", "reason": reason });
    let answer = conn.post_json("/api/plugins/icyteru-push/answer-approval", &body).await;
    answer.is_ok_and(|answer| answer["ok"] == true)
}

/// Prompts of every chat on the gateway that still wait for an answer.
async fn remote_prompts(conn: &Conn) -> Option<Vec<Prompt>> {
    let (approvals, clarifies) = tokio::join!(
        conn.get_json("/api/plugins/icyteru-push/pending-approvals"),
        conn.get_json("/api/plugins/icyteru-push/pending-clarify"),
    );
    // A failed read must not look like "nothing is waiting".
    let (approvals, clarifies) = (approvals.ok()?, clarifies.ok()?);
    let mut prompts = Vec::new();
    for row in rows_of(&approvals, &["pending"]) {
        let (session, id, command) =
            (string(row, "session_key"), string(row, "request_id"), string(row, "command"));
        if session.is_empty() || id.is_empty() {
            continue;
        }
        let limited = row["smart_denied"] == true;
        let mut choices = vec!["once".to_string()];
        if row["allow_session"] == true && !limited {
            choices.push("session".into());
        }
        if row["allow_permanent"] == true && !limited {
            choices.push("always".into());
        }
        choices.push("deny".into());
        // The gateway takes an approval only for a command that was shown in full.
        let body = [string(row, "description"), command.clone()];
        prompts.push(Prompt {
            kind: PromptKind::Approval,
            title: format!("Approval needed in {}", remote_source(&session)),
            body: body.into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n"),
            choices,
            questions: vec![],
            reply: Reply::RemoteApproval { session, id, command },
        });
    }
    for row in rows_of(&clarifies, &["pending"]) {
        let id = string(row, "clarify_id");
        if id.is_empty() || string(row, "question").is_empty() {
            continue;
        }
        let mut prompt = clarify(vec![question_from(row, id.clone())], Reply::RemoteClarify(id));
        prompt.title = format!("Question in {}", remote_source(&string(row, "session_key")));
        prompts.push(prompt);
    }
    Some(prompts)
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
            (!questions.is_empty()).then(|| clarify(questions, reply))
        }
        _ => secret(method, body, reply),
    }
}

impl Client {
    fn touch(&mut self) {
        self.dirty = true;
    }

    fn snapshot(&self) -> View {
        let stored = self.live.as_ref().map(|l| l.stored.clone()).unwrap_or_default();
        let row = self.view.sessions.iter().find(|s| !stored.is_empty() && s.id == stored);
        let mut messages = self.transcript.messages.clone();
        if !messages.is_empty() {
            threads::place(&mut messages, &self.cards, self.view.has_more);
        }
        let mut prompts: Vec<Arc<Prompt>> = Vec::new();
        if let Some(local) = &self.view.prompt {
            prompts.push(local.clone());
        }
        for remote in &self.remote {
            if !prompts.iter().any(|p| p.key() == remote.key()) {
                prompts.push(remote.clone());
            }
        }
        let prompt = prompts.first().cloned();
        View {
            title: match (row, stored.is_empty()) {
                (Some(row), _) => row.title.clone(),
                (None, true) => "New chat".into(),
                (None, false) => self.view.title.clone(),
            },
            // Every chat's queue is tracked, but only the open one is shown.
            queued: self.view.queued.iter().filter(|q| q.session == stored).cloned().collect(),
            steers: self.steers.iter().filter(|s| s.chat == self.key()).map(|s| s.draft.body()).collect(),
            reviews: self.reviews.get(&self.key()).cloned().unwrap_or_default(),
            active: stored,
            messages,
            streaming: self.transcript.streaming,
            status: self.transcript.status.clone(),
            epoch: self.chat_epoch,
            prompt,
            prompts,
            split: self.split.as_ref().map(|s| {
                Arc::new(SplitView {
                    active: s.live.stored.clone(),
                    title: s.title.clone(),
                    messages: s.transcript.messages.clone(),
                    streaming: s.transcript.streaming,
                    loading: s.loading,
                    epoch: s.epoch,
                })
            }),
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
            Command::Connect { creds, profile, saved } => {
                self.reset();
                self.boot.clear();
                self.news_since = None;
                self.threads_seen = u64::MAX;
                self.shares_threads = false;
                self.lost_at = None;
                self.view = View {
                    phase: Phase::Connecting,
                    profile,
                    saved,
                    alerts: std::mem::take(&mut self.view.alerts),
                    threads: self.view.threads.clone(),
                    ..View::default()
                };
                self.creds = Some(creds);
                self.retries = 0;
                self.connect(Duration::ZERO);
            }
            Command::Fetch(url, done)
                if [SITE_ICONS, VIDEO_THUMBS].iter().any(|from| url.starts_with(from)) =>
            {
                tokio::spawn(async move { done(gateway::picture(&url).await) });
                return;
            }
            Command::ReadChat(id, done) => {
                let Some(conn) = self.conn.clone() else { return done(Err(OFFLINE.into())) };
                let profile = self.live.as_ref().map(|l| l.profile.clone()).unwrap_or_default();
                tokio::spawn(async move {
                    done(latest_history(conn, id, profile).await.map(|history| history.rows));
                });
                return;
            }
            Command::Diary(work, done) => {
                let Some(conn) = self.conn.clone() else { return done(Err(OFFLINE.into())) };
                tokio::spawn(async move { done(diary::run(&conn, work).await) });
                return;
            }
            Command::Kanban(work, done) => {
                let Some(conn) = self.conn.clone() else { return done(Err(OFFLINE.into())) };
                tokio::spawn(async move { done(crate::kanban::run(&conn, work).await) });
                return;
            }
            Command::PageTitle(link, done) => {
                tokio::spawn(async move { done(diary::page_title(&link).await) });
                return;
            }
            Command::MakeAgent { params, title, done } => {
                let Some(conn) = self.conn.clone() else { return done(Err(OFFLINE.into())) };
                let tx = self.tx.clone();
                tokio::spawn(async move {
                    // Copying a large agent takes its time.
                    let made =
                        conn.rpc_within("profiles.create", params.clone(), Duration::from_secs(300)).await;
                    let made = match made {
                        Ok(made) => made,
                        Err(error) => return done(Err(error)),
                    };
                    let look = json!({ "title": title, "created": (now() * 1000.0) as i64 });
                    let look = json!({ "name": params["name"], "ui_meta": { "hermes-bots": look } });
                    // Without it only the id is shown.
                    let _ = conn.rpc("profiles.configure", look).await;
                    if let Ok(profiles) = roster(&conn).await {
                        let _ = tx.send(Input::Profiles(profiles));
                    }
                    done(Ok(strings(&made["warnings"])));
                });
                return;
            }
            Command::Read(path, done) => {
                let Some(conn) = self.conn.clone() else { return done(Err(OFFLINE.into())) };
                tokio::spawn(async move { done(conn.get_json(&path).await) });
                return;
            }
            Command::Write(changes, done) => {
                let Some(conn) = self.conn.clone() else { return done(Err(OFFLINE.into())) };
                tokio::spawn(async move {
                    let mut answers = Vec::new();
                    for change in &changes {
                        let answer = match change {
                            Change::Post(path, body) => conn.post_json(path, body).await,
                            Change::Put(path, body) => conn.put_json(path, body).await,
                        };
                        match answer {
                            Ok(answer) => answers.push(answer),
                            Err(error) => return done(Err(error)),
                        }
                        if answers.last().is_some_and(|answer| answer["confirm_required"] == true) {
                            break;
                        }
                    }
                    done(Ok(answers));
                });
                return;
            }
            Command::Fetch(path, done) => {
                let Some(conn) = self.conn.clone() else { return done(Err(OFFLINE.into())) };
                tokio::spawn(async move { done(conn.media(&path).await) });
                return;
            }
            Command::Disconnect => {
                self.reset();
                self.creds = None;
                self.boot.clear();
                self.news_since = None;
                self.threads_seen = u64::MAX;
                self.shares_threads = false;
                self.next_place = Place::default();
                let (alerts, threads) = (std::mem::take(&mut self.view.alerts), self.view.threads.clone());
                self.view = View { alerts, threads, ..View::default() };
            }
            Command::SelectProfile(name) => {
                if name != self.view.profile && self.view.profiles.iter().any(|p| p.name == name) {
                    self.view.profile = name;
                    self.view.sessions = Default::default();
                    self.view.inbox = Default::default();
                    self.view.jobs = Default::default();
                    self.view.projects = None;
                    self.view.pet = None;
                    self.load_pet();
                    self.next_place = Place::default();
                    self.close_split();
                    self.new_chat();
                    self.refresh_sessions();
                }
            }
            Command::Open(id) => {
                if self.live.as_ref().is_none_or(|l| l.stored != id) {
                    self.open(id, false);
                }
            }
            Command::OpenSplit(id) => self.open_split(id),
            Command::CloseSplit => self.close_split(),
            Command::SendSplit(text) => self.send_split(text),
            Command::InterruptSplit => self.interrupt_split(),
            Command::PinProfile(name, pinned) => {
                self.change_profile(name, "pinned", pinned, |profile| profile.pinned = pinned);
            }
            Command::RenameProfile(name, label) => {
                if self.conn.is_none() {
                    return self.offline();
                }
                self.change_profile(name, "title", label.clone(), |profile| profile.label = label.clone());
            }
            Command::ProfileModel(name, model) => {
                if let Some(profile) =
                    Arc::make_mut(&mut self.view.profiles).iter_mut().find(|p| p.name == name)
                {
                    profile.model = model;
                }
            }
            Command::SetAvatar(name, picture) => {
                let Some(conn) = self.conn.clone() else { return self.offline() };
                self.spawn(async move {
                    let prepared = tokio::task::spawn_blocking(move || {
                        let Some(picture) = picture else { return Ok((None, None)) };
                        let filter = image::imageops::FilterType::Triangle;
                        let small = image::imageops::resize(&picture, 144, 144, filter);
                        crate::identity::encode(picture).map(|data| (Some(small), Some(data)))
                    });
                    let (small, data) = match prepared.await.map_err(|e| e.to_string()).and_then(|p| p) {
                        Ok(prepared) => prepared,
                        Err(error) => return Input::AvatarSaved(name, Err(error)),
                    };
                    let mut params = json!({ "name": name, "asset": "avatar" });
                    match data {
                        Some(data) => params["data"] = data.into(),
                        None => params["clear"] = true.into(),
                    }
                    let saved = conn.rpc("profiles.set_asset", params).await;
                    Input::AvatarSaved(name, saved.map(|_| small))
                });
            }
            Command::HideProfile(name, hidden) => {
                if hidden && self.view.profiles.iter().filter(|p| !p.hidden).count() < 2 {
                    self.view.notice = "Keep at least one visible agent.".into();
                } else {
                    self.change_profile(name, "hidden", hidden, |profile| profile.hidden = hidden);
                }
            }
            Command::Visit { session, profile } => {
                self.visit = Some((session, profile));
                self.visit();
            }
            Command::LoadInbox => {
                self.refresh_inbox();
                self.refresh_jobs(Duration::ZERO);
                return;
            }
            Command::ShowWiki(open) => {
                self.view.wiki = Arc::new(if open { self.view.wiki.opened() } else { Wiki::default() });
                if open {
                    let profile = encode(&self.view.profile);
                    // Only the default profile serves the plugin's files.
                    let pages =
                        format!("/api/plugins/icyteru-push/memwiki?profile=default&wiki_profile={profile}");
                    self.read_wiki(pages, wiki::Part::Pages);
                    self.read_wiki(format!("/api/profiles/{profile}/soul"), wiki::Part::Soul);
                    self.read_wiki(format!("/api/skills?profile={profile}"), wiki::Part::Skills);
                }
            }
            Command::LoadUsage => return self.load_usage(),
            Command::PetDensity(density) => {
                self.pet_density = density;
                self.load_pet();
                return;
            }
            Command::ShowPet(on) => {
                let Some(conn) = self.conn.clone() else { return self.offline() };
                let profile = self.view.profile.clone();
                self.spawn(async move {
                    let done = if on {
                        pet::wake(&conn, &profile).await.map(Some)
                    } else {
                        conn.rpc("pet.disable", json!({ "profile": profile })).await.map(|_| None)
                    };
                    Input::PetSet(profile, done)
                });
            }
            Command::PetScale(scale) => {
                let Some(conn) = self.conn.clone() else { return self.offline() };
                let (profile, active) =
                    (self.view.profile.clone(), self.view.pet.as_ref().map(|pet| pet.slug.clone()));
                self.spawn(async move {
                    // Whole hundredths: the pet is cut anew for every other number.
                    let scale = (f64::from(scale) * 100.0).round() / 100.0;
                    let done = conn.rpc("pet.scale", json!({ "profile": profile, "scale": scale })).await;
                    Input::PetSet(profile, done.map(|_| active))
                });
            }
            Command::ShowPets(open) => {
                self.view.pets = Arc::new(Pets { open, loading: open, ..Pets::default() });
                self.pet_queue.clear();
                self.pet_kept.clear();
                if open {
                    self.load_pets();
                }
            }
            Command::PetThumb(slug) => {
                let known = self.view.pets.thumbs.contains_key(&slug) || self.pet_queue.contains(&slug);
                if slug.is_empty() || known || !self.view.pets.open {
                    return;
                }
                self.pet_queue.push(slug);
                // Those were scrolled past long ago.
                if self.pet_queue.len() > 40 {
                    self.pet_queue.remove(0);
                }
                return self.load_thumbs();
            }
            Command::UsePet(slug) => {
                let Some(conn) = self.conn.clone() else { return self.offline() };
                let pets = Arc::make_mut(&mut self.view.pets);
                if !pets.busy.is_empty() {
                    return;
                }
                (pets.busy, pets.error) = (slug.clone(), String::new());
                let profile = self.view.profile.clone();
                self.spawn(async move {
                    let done = conn.rpc("pet.select", json!({ "profile": profile, "slug": slug })).await;
                    Input::PetSet(profile, done.map(|_| Some(slug)))
                });
            }
            Command::RemovePet(slug) => {
                let Some(conn) = self.conn.clone() else { return self.offline() };
                let pets = Arc::make_mut(&mut self.view.pets);
                if !pets.busy.is_empty() {
                    return;
                }
                (pets.busy, pets.error) = (slug.clone(), String::new());
                let profile = self.view.profile.clone();
                self.spawn(async move {
                    let done = conn.rpc("pet.remove", json!({ "profile": profile, "slug": slug })).await;
                    Input::PetGone(profile, slug, done.map(drop))
                });
            }
            Command::ShowGroups(open) => {
                self.view.groups = Arc::new(Groups { open, loading: open, ..Groups::default() });
                if open {
                    self.load_groups();
                }
            }
            Command::OpenGroup(id) => {
                let groups = Arc::make_mut(&mut self.view.groups);
                if groups.room.id != id {
                    groups.room = Room { id: id.clone(), loading: !id.is_empty(), ..Room::default() };
                    self.load_room(true);
                }
            }
            Command::SendGroup { text, files, thread } => {
                let room = self.view.groups.room.id.clone();
                let Some(conn) = self.conn.clone() else { return self.offline() };
                if room.is_empty() || self.view.groups.room.sending {
                    return;
                }
                let state = &mut Arc::make_mut(&mut self.view.groups).room;
                (state.sending, state.failed) = (true, String::new());
                let profile = self.view.profile.clone();
                self.spawn(async move {
                    let event = uuid::Uuid::new_v4().to_string();
                    let mut kept = Vec::new();
                    for file in &files {
                        match groups::upload(&conn, &profile, &room, file).await {
                            Ok(file) => kept.push(file),
                            Err(error) => {
                                let error = format!("Could not send {}: {error}", file.name);
                                return Input::GroupSent(room, Err(error));
                            }
                        }
                    }
                    let thread = thread.unwrap_or_else(|| event.clone());
                    let mut payload = json!({ "text": text, "thread_id": thread });
                    if !kept.is_empty() {
                        payload["attachments"] = kept.into();
                    }
                    let params =
                        json!({ "room_id": room, "event_id": event, "payload": payload, "profile": profile });
                    Input::GroupSent(room, conn.rpc("groups.send", params).await.map(drop))
                });
            }
            Command::StopGroup => {
                let (room, profile) = (self.view.groups.room.id.clone(), self.view.profile.clone());
                let Some(conn) = self.conn.clone() else { return self.offline() };
                self.spawn(async move {
                    let cancel = uuid::Uuid::new_v4().to_string();
                    let params = json!({ "room_id": room, "cancel_id": cancel, "profile": profile });
                    Input::GroupChanged(room, conn.rpc("groups.stop", params).await.map(drop))
                });
            }
            Command::ChangeGroup(changes) => {
                let (room, profile) = (self.view.groups.room.id.clone(), self.view.profile.clone());
                let Some(conn) = self.conn.clone() else { return self.offline() };
                if room.is_empty() || changes.is_empty() {
                    return;
                }
                let state = &mut Arc::make_mut(&mut self.view.groups).room;
                (state.changing, state.failed) = (true, String::new());
                self.spawn(async move {
                    for (method, mut params) in changes {
                        (params["room_id"], params["profile"]) = (json!(room), json!(profile));
                        if let Err(error) = conn.rpc(method, params).await {
                            return Input::GroupChanged(room, Err(error));
                        }
                    }
                    Input::GroupChanged(room, Ok(()))
                });
            }
            Command::SaveGroupFile { event, file, target } => {
                let (room, profile) = (self.view.groups.room.id.clone(), self.view.profile.clone());
                let Some(conn) = self.conn.clone() else { return self.offline() };
                self.spawn(async move {
                    let bytes = groups::download(&conn, &profile, &room, &event, &file).await;
                    let saved = bytes.and_then(|b| std::fs::write(&target, b).map_err(|e| e.to_string()));
                    Input::GroupFile(crate::media::saved_note(&target, saved))
                });
            }
            Command::MakeGroup { name, members } => {
                let Some(conn) = self.conn.clone() else { return self.offline() };
                let profile = self.view.profile.clone();
                Arc::make_mut(&mut self.view.groups).error.clear();
                self.spawn(async move {
                    let room = uuid::Uuid::new_v4().to_string();
                    let params = json!({
                        "room_id": room, "name": name, "members": groups::roster(&members), "profile": profile
                    });
                    Input::GroupMade(profile, conn.rpc("groups.create", params).await.map(|_| room))
                });
            }
            Command::DisbandGroup(room) => {
                let Some(conn) = self.conn.clone() else { return self.offline() };
                let profile = self.view.profile.clone();
                self.spawn(async move {
                    let params = json!({ "room_id": room, "profile": profile });
                    Input::GroupGone(room, conn.rpc("groups.disband", params).await.map(drop))
                });
            }
            Command::ReadSkill(name) => {
                let path = format!(
                    "/api/skills/content?name={}&profile={}",
                    encode(&name),
                    encode(&self.view.profile)
                );
                self.read_wiki(path, |answer| wiki::Part::Skill(name, answer));
            }
            Command::KnowThreads(known) => {
                Arc::make_mut(&mut self.view.threads).extend(known);
                self.look_at_threads();
            }
            Command::NewThread { parent, title, task } => self.new_thread(parent, title, task),
            Command::Branch(id) => {
                let Some(conn) = self.conn.clone() else { return self.offline() };
                let profile = self.view.profile.clone();
                self.view.notice = "Copying the chat…".into();
                self.spawn(async move {
                    let chat = Chat { conn, live: id.clone(), stored: id.clone(), profile: profile.clone() };
                    let made = chat.branch().await.map(|made| (made, String::new()));
                    Input::ThreadMade(profile, id, None, made)
                });
            }
            Command::RunJob(id) => {
                let Some(conn) = self.conn.clone() else { return };
                let path =
                    format!("/api/cron/jobs/{}/trigger?profile={}", encode(&id), encode(&self.view.profile));
                let name = self.view.jobs.iter().find(|j| j.id == id).map_or(id, |j| j.name.clone());
                self.spawn(async move {
                    Input::JobStarted(name, conn.post_json(&path, &json!({})).await.map(drop))
                });
            }
            Command::ReadInbox(id, read) => {
                let Some(conn) = self.conn.clone() else { return };
                for item in Arc::make_mut(&mut self.view.inbox).iter_mut().filter(|i| i.id == id) {
                    item.unread = !read;
                }
                let params = json!({ "session_id": id, "read": read, "profile": self.view.profile });
                self.spawn(async move {
                    Input::Notice(match conn.rpc("inbox.read", params).await {
                        Ok(_) => String::new(),
                        Err(error) => format!("Could not update the Inbox: {error}"),
                    })
                });
            }
            Command::Pin(id, pinned) => {
                let Some(conn) = self.conn.clone() else { return };
                self.list_epoch += 1;
                let mut rows = self.view.sessions.to_vec();
                rows.iter_mut().filter(|s| s.id == id).for_each(|s| s.pinned = pinned);
                self.view.sessions = Arc::new(merge_sessions(vec![rows]));
                self.spawn(async move {
                    let body = json!({ "session_id": id, "pinned": pinned });
                    let result = conn.post_json("/api/plugins/icyteru-push/session-pin", &body).await;
                    Input::SessionSaved(
                        result.map(drop).map_err(|e| format!("Could not change the pin: {e}")),
                    )
                });
            }
            Command::Rename(id, title) => {
                let Some(conn) = self.conn.clone() else { return };
                // A list that is on its way still has the old name.
                self.list_epoch += 1;
                for row in Arc::make_mut(&mut self.view.sessions).iter_mut().filter(|s| s.id == id) {
                    row.title = title.clone();
                }
                let profile = self.view.profile.clone();
                self.spawn(async move {
                    let result = rename_session(&conn, &id, &profile, &title).await;
                    Input::SessionSaved(result.map_err(|e| format!("Could not rename: {e}")))
                });
            }
            Command::ReadWhole(id, done) => {
                let Some(conn) = self.conn.clone() else { return done(Err(OFFLINE.into())) };
                let profile = self.view.profile.clone();
                tokio::spawn(async move { done(whole_history(&conn, &id, &profile).await) });
                return;
            }
            Command::NewChat => {
                self.new_chat();
                self.load_reasoning();
                self.refresh_sessions();
            }
            Command::Send(draft) => self.compose(draft),
            Command::Queue(draft) => self.queue(draft),
            Command::Steer(text) => self.steer(text.as_str().into(), false),
            Command::Redirect(text) => self.steer(text.as_str().into(), true),
            Command::InterruptAndSend(draft) => self.send(draft, true),
            Command::EditQueued(id, text) => self.edit_queued(id, text),
            Command::RemoveQueued(id) => self.remove_queued(id),
            Command::SendQueuedNow(id) => self.send_queued_now(id),
            Command::ResumeQueue => self.resume_queue(),
            Command::Compress => self.compress(),
            Command::LoadModels => self.load_models(),
            Command::SetModel { model, provider } => {
                self.set_model(ModelPick { model, provider, confirm: String::new() });
            }
            Command::ConfirmModel(yes) => {
                self.view.model_confirm.clear();
                if let (Some(pick), true) = (self.model_pick.take(), yes) {
                    self.set_model(pick);
                }
            }
            Command::SetReasoning(level) => self.set_reasoning(level),
            Command::LoadProjects => {
                self.view.making.error.clear();
                self.load_projects();
            }
            Command::MakeProject { name, folder } => {
                let (name, folder) = (name.trim().to_string(), folder.trim().to_string());
                if self.view.making.busy || name.is_empty() || folder.is_empty() {
                    return;
                }
                let Some(conn) = self.conn.clone() else {
                    self.view.making.error = OFFLINE.into();
                    return self.touch();
                };
                self.view.making = Making { busy: true, error: String::new(), ..self.view.making };
                let (epoch, profile) = (self.chat_epoch, self.view.profile.clone());
                self.spawn(async move {
                    let result = make_project(&conn, &profile, &name, &folder).await;
                    Input::ProjectMade(epoch, profile, result)
                });
            }
            Command::SetProject(path) => self.set_project(path),
            Command::Stop => self.stop(),
            Command::LoadEarlier => self.load_earlier(),
            Command::Answer(prompt, answers) => self.answer(prompt, answers),
            Command::Connection { id, target } => self.answer_connection(id, target),
            Command::TestApproval => {
                let Some(conn) = self.conn.clone() else { return };
                let session = self.live.as_ref().map(|l| l.stored.clone()).unwrap_or_default();
                self.spawn(async move {
                    let path = "/api/plugins/icyteru-push/test-approval";
                    Input::Notice(match conn.post_json(path, &json!({ "session_id": session })).await {
                        Ok(_) => "Test approval sent. It runs nothing, whatever you answer.".into(),
                        Err(error) => format!("Could not send a test approval: {error}"),
                    })
                });
            }
            Command::ShowThoughts(show) => {
                self.thoughts = show;
                self.ask_thoughts();
            }
            Command::HideConnection => self.view.connection = None,
            Command::ClearNotice => self.view.notice.clear(),
        }
        self.touch();
    }

    fn reset(&mut self) {
        self.conn_epoch += 1;
        self.list_epoch += 1;
        self.remote.clear();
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
        // Before the first sign-in there is no chat to show meanwhile.
        let first = self.view.profiles.is_empty();
        self.view.phase = if first { Phase::Connecting } else { Phase::Reconnecting };
        crate::report::note("connection", &reason);
        self.view.notice = reason;
        self.connect(Duration::from_secs(DELAYS[self.retries.min(DELAYS.len() - 1)]));
        self.retries += 1;
    }

    /// Tell something outside of the chat; the same key replaces what it said before.
    fn alert(&mut self, key: &str, level: i32, text: &str, detail: &str, stay: Option<Duration>) {
        const KEPT: usize = 40;
        // The words carry their own sign; the card draws one.
        let text = text.trim_start_matches(|c: char| !c.is_alphanumeric() && c != '/' && c != '"').trim();
        if text.is_empty() {
            return;
        }
        let alerts = Arc::make_mut(&mut self.view.alerts);
        if !key.is_empty() {
            alerts.iter_mut().filter(|a| a.key == key).for_each(|a| a.gone = true);
        }
        alerts.push(Alert {
            number: alerts.last().map_or(1, |a| a.number + 1),
            key: key.into(),
            text: text.into(),
            detail: detail.trim().into(),
            level,
            at: now(),
            stay,
            gone: false,
        });
        let extra = alerts.len().saturating_sub(KEPT);
        alerts.drain(..extra);
    }

    fn change_profile(
        &mut self,
        name: String,
        key: &str,
        value: impl Into<Value>,
        change: impl Fn(&mut Profile),
    ) {
        let Some(conn) = self.conn.clone() else { return };
        let before = self.view.profiles.clone();
        let mut profiles = before.to_vec();
        let Some(profile) = profiles.iter_mut().find(|p| p.name == name) else { return };
        change(profile);
        profile.meta[key] = value.into();
        let params = json!({ "name": name, "ui_meta": { "hermes-bots": profile.meta } });
        sort_profiles(&mut profiles);
        self.view.profiles = Arc::new(profiles);
        self.spawn(async move {
            Input::ProfileSaved(before, conn.rpc("profiles.configure", params).await.map(drop))
        });
    }

    fn refresh_inbox(&mut self) {
        let Some(conn) = self.conn.clone() else { return };
        let profile = self.view.profile.clone();
        self.spawn(async move {
            let params = json!({ "limit": 200, "profile": profile });
            let items = conn.rpc("inbox.list", params).await.map(|body| deliveries_from(&body));
            Input::Inbox(profile, items.ok())
        });
    }

    fn offline(&mut self) {
        self.view.notice = OFFLINE.into();
        self.touch();
    }

    /// What a new thread is created with, and whether it may name a model.
    fn thread_params(&self, profile: &str) -> (Value, bool) {
        let mut create = self.create_params();
        // The project of the next new chat has no say here.
        let fields = create.as_object_mut().unwrap();
        fields.remove("cwd");
        fields.remove("cwd_explicit");
        create["profile"] = profile.into();
        let model_too = self
            .create_keys
            .as_ref()
            .is_some_and(|(_, keys)| ["model", "provider"].iter().all(|key| keys.iter().any(|k| k == key)));
        (create, model_too)
    }

    fn new_thread(&mut self, parent: String, title: String, task: String) {
        let Some(conn) = self.conn.clone() else {
            let chat = chat_key(&self.view.profile, &parent);
            self.give_back_to(chat, Draft::from(task.as_str()), OFFLINE);
            return self.touch();
        };
        let profile = self.view.profile.clone();
        let (create, model_too) = self.thread_params(&profile);
        let origin = ops::SessionRef { id: parent.clone(), title: String::new(), profile: profile.clone() };
        self.spawn(async move {
            let made = threads::start(conn, create, model_too, origin, &title, &task).await;
            Input::ThreadMade(profile, parent, Some(task), made)
        });
    }

    /// Start a thread that the agent asked for, unless another app has it.
    fn start_asked(&self, request: &Value) {
        let Some(conn) = self.conn.clone() else { return };
        let [id, profile, parent, title, task] =
            ["id", "profile", "parent", "title", "task"].map(|key| string(request, key));
        if id.is_empty() || parent.is_empty() || task.is_empty() {
            return;
        }
        let (create, model_too) = self.thread_params(&profile);
        self.spawn(async move {
            if conn.post_json(&format!("{}/take", threads::SHARED), &json!({ "id": id })).await.is_err() {
                return Input::AskedThread(profile, parent, None);
            }
            let origin =
                ops::SessionRef { id: parent.clone(), title: String::new(), profile: profile.clone() };
            let made = threads::start(conn.clone(), create, model_too, origin, &title, &task).await;
            let (thread, error) = match made {
                Ok((thread, _)) => (Some(thread), String::new()),
                Err(error) => (None, error),
            };
            let told = json!({ "id": id, "thread": thread.as_deref().unwrap_or(""), "error": error });
            let _ = conn.post_json(&format!("{}/finish", threads::SHARED), &told).await;
            Input::AskedThread(profile, parent, thread)
        });
    }

    /// Let the other apps and the wiki know where threads belong.
    fn share_threads(&self, links: &Threads) {
        let Some(conn) = self.conn.clone().filter(|_| self.shares_threads && !links.is_empty()) else {
            return;
        };
        let body = json!({ "links": links });
        tokio::spawn(async move { conn.post_json(&format!("{}/link", threads::SHARED), &body).await });
    }

    /// Bring the cards of the open chat up to date, and read new reports.
    fn look_at_threads(&mut self) {
        let chat = self.live.as_ref().map(|live| live.stored.clone()).unwrap_or_default();
        let (profile, all) = (self.view.profile.clone(), self.view.threads.clone());
        self.cards = threads::cards(&chat, &profile, &all, &self.view.sessions, &self.reports);
        let Some(conn) = self.conn.clone() else { return };
        let sessions = self.view.sessions.clone();
        for thread in sessions.iter().filter(|s| !s.running && all.get(&s.id) == Some(&chat)) {
            let known = self.reports.get(&thread.id).is_some_and(|r| r.updated == thread.updated);
            if known || self.reading.contains(&thread.id) {
                continue;
            }
            self.reading.push(thread.id.clone());
            let (conn, profile, id, updated) =
                (conn.clone(), profile.clone(), thread.id.clone(), thread.updated);
            self.spawn(async move {
                let path = format!(
                    "/api/sessions/{}/messages?limit=30&offset=0&order=latest&tool_preview_chars=64&profile={}",
                    encode(&id),
                    encode(&profile)
                );
                let body = conn.get_json(&path).await;
                // After a failure the next change of the list tries again.
                let updated = if body.is_ok() { updated } else { -1.0 };
                let text = threads::last_words(rows_of(&body.unwrap_or_default(), &["messages"]));
                Input::Report(profile, id, Report { updated, text })
            });
        }
    }

    fn read_wiki(
        &self,
        path: String,
        part: impl FnOnce(Result<Value, String>) -> wiki::Part + Send + 'static,
    ) {
        let conn = self.conn.clone();
        let profile = self.view.profile.clone();
        self.spawn(async move {
            Input::Wiki(
                profile,
                part(match conn {
                    Some(conn) => conn.get_json(&path).await,
                    None => Err(OFFLINE.into()),
                }),
            )
        });
    }

    fn refresh_jobs(&mut self, after: Duration) {
        let Some(conn) = self.conn.clone() else { return };
        let profile = self.view.profile.clone();
        self.spawn(async move {
            sleep(after).await;
            let path = format!("/api/cron/jobs?profile={}", encode(&profile));
            Input::Jobs(profile, conn.get_json(&path).await.map(|body| jobs_from(&body)))
        });
    }

    fn visit(&mut self) {
        let Some((session, profile)) = self.visit.take_if(|_| self.conn.is_some()) else { return };
        if profile != self.view.profile && self.view.profiles.iter().any(|p| p.name == profile) {
            self.command(Command::SelectProfile(profile));
        }
        self.command(Command::Open(session));
    }

    fn poll_news(&self) {
        let Some(conn) = self.conn.clone() else { return };
        let (epoch, since) = (self.conn_epoch, self.news_since);
        let mut profiles: Vec<String> = self.view.profiles.iter().map(|p| p.name.clone()).collect();
        // Most news is about the agent in use.
        profiles.sort_by_key(|name| *name != self.view.profile);
        self.spawn(async move { Input::News(epoch, news(&conn, since, profiles).await) });
    }

    fn refresh_sessions(&mut self) {
        let Some(conn) = self.conn.clone() else { return };
        self.list_epoch += 1;
        let (epoch, profile) = (self.list_epoch, self.view.profile.clone());
        self.spawn(async move { Input::Sessions(epoch, list_sessions(conn, profile).await) });
        self.refresh_inbox();
    }

    /// Forget the open chat and stop receiving its events.
    fn close_split(&mut self) {
        let Some(split) = self.split.take() else { return };
        // The gateway keys subscriptions by session on a connection: never detach a session the
        // main pane is also holding, or its next prompt is refused as `resume required`.
        if self.live.as_ref().is_some_and(|l| l.live == split.live.live || l.stored == split.live.stored) {
            return;
        }
        if let Some(conn) = self.conn.clone()
            && !split.live.subscription.is_empty()
        {
            tokio::spawn(async move {
                let params = json!({
                    "session_id": split.live.live,
                    "subscription_id": split.live.subscription,
                    "profile": split.live.profile,
                });
                let _ = conn.rpc("session.detach", params).await;
            });
        }
    }

    /// Attach the split session again on the current connection (initial open, or after a
    /// reconnect dropped every subscription the old socket held). Bumps the split epoch so a
    /// late reply from an earlier attach is ignored.
    fn resume_split(&mut self) {
        let Some(conn) = self.conn.clone() else { return };
        let Some(split) = self.split.as_mut() else { return };
        split.live.subscription.clear();
        split.epoch += 1;
        let epoch = split.epoch;
        let (id, profile) = (split.live.stored.clone(), split.live.profile.clone());
        let (rest, rest_id, rest_profile) = (conn.clone(), id.clone(), profile.clone());
        self.spawn(
            async move { Input::SplitHistory(epoch, latest_history(rest, rest_id, rest_profile).await) },
        );
        self.spawn(async move {
            let params = json!({
                "session_id": id,
                "omit_messages": true,
                "defer_history": true,
                "profile": profile,
            });
            let mut result = conn.rpc("session.resume", params).await;
            if result.as_ref().is_err_and(|e| e.contains("invalid") || e.contains("Extra")) {
                result = conn.rpc("session.resume", json!({ "session_id": id, "profile": profile })).await;
            }
            Input::SplitResumed(epoch, result)
        });
    }

    fn attach_split_again(&mut self) {
        let Some(split) = self.split.as_ref() else { return };
        if self.live.as_ref().is_some_and(|l| l.live == split.live.live || l.stored == split.live.stored) {
            // An old state held the same chat in both panes; one subscription cannot be shared.
            self.split = None;
            return;
        }
        self.resume_split();
    }

    fn open_split(&mut self, id: String) {
        let Some(_conn) = self.conn.clone() else { return };
        if self.split.as_ref().is_some_and(|s| s.live.stored == id) {
            return;
        }
        if self.live.as_ref().is_some_and(|l| l.live == id || l.stored == id) {
            self.view.notice = "That chat is already open on the left. Pick another for the split.".into();
            return;
        }
        self.close_split();
        self.split_epoch += 1;
        let epoch = self.split_epoch;
        let profile = self.view.profile.clone();
        let title = self
            .view
            .sessions
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Chat".into());
        self.split = Some(SplitState {
            live: Live {
                live: id.clone(),
                stored: id.clone(),
                subscription: String::new(),
                profile: profile.clone(),
            },
            transcript: Transcript::default(),
            title,
            epoch,
            loading: true,
        });
        self.resume_split();
    }

    fn send_split(&mut self, text: String) {
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(conn) = self.conn.clone() else { return self.offline() };
        let Some(split) = self.split.as_mut() else { return };
        if split.live.subscription.is_empty() {
            self.view.notice = "The split chat is still connecting. Try again in a moment.".into();
            return;
        }
        let chat = Chat {
            conn,
            live: split.live.live.clone(),
            stored: split.live.stored.clone(),
            profile: split.live.profile.clone(),
        };
        let epoch = split.epoch;
        let draft = Draft { text, ..Draft::default() };
        split.transcript.streaming = true;
        let mut msg = Message::new(uuid::Uuid::new_v4().to_string(), Role::User, draft.text.clone());
        msg.timestamp = now();
        split.transcript.messages.push(Arc::new(msg));
        self.spawn(async move {
            let admission = uuid::Uuid::new_v4().to_string();
            let res = chat.submit(&draft, &admission, Submit::default()).await.map(|_| ());
            Input::SplitSent(epoch, res)
        });
    }

    fn interrupt_split(&mut self) {
        let (Some(conn), Some(split)) = (self.conn.clone(), self.split.as_ref()) else { return };
        let params = json!({ "session_id": split.live.live, "profile": split.live.profile });
        tokio::spawn(async move {
            let _ = conn.rpc("turn.interrupt", params).await;
        });
    }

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
        self.view.connection = None;
        self.view.tasks = Default::default();
        self.view.agents = Default::default();
        self.view.children = Default::default();
        self.children_stale = true;
        self.view.model_confirm.clear();
        self.view.reasoning.clear();
        self.view.usage = Usage::default();
        self.pace.clear();
        self.model_pick = None;
        self.generation = 0;
        self.admission.clear();
        self.transcript = Transcript::default();
        self.cards.clear();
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
        self.view.place = self.next_place.clone();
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
        if self.split.as_ref().is_some_and(|s| s.live.stored == id || s.live.live == id) {
            // Main takes this session over: its split subscription would fight for the same key.
            self.close_split();
        }
        let kept = keep.then(|| std::mem::take(&mut self.transcript));
        self.leave_chat();
        if !keep {
            self.view.place = Place::default();
        }
        if let Some(mut kept) = kept {
            kept.settle();
            self.transcript = kept;
        }
        let profile = self.view.profile.clone();
        if let Some(row) = self.view.sessions.iter().find(|s| s.id == id) {
            self.view.title = row.title.clone();
            self.view.model = row.model.clone();
        } else if let Some(item) = self.view.inbox.iter().find(|i| i.id == id) {
            // The chat list leaves scheduled runs out.
            self.view.title = item.name.clone();
        } else if !keep {
            self.view.title = self.view.wiki.title_of(&id).unwrap_or("Chat").to_string();
        }
        self.live = Some(Live {
            live: id.clone(),
            stored: id.clone(),
            subscription: String::new(),
            profile: profile.clone(),
        });
        self.look_at_threads();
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

    fn chat(&self) -> Option<Chat> {
        let (conn, live) = (self.conn.clone()?, self.live.as_ref()?);
        Some(Chat {
            conn,
            live: live.live.clone(),
            stored: live.stored.clone(),
            profile: live.profile.clone(),
        })
    }

    fn target(&self) -> Option<Target> {
        if self.view.phase != Phase::Ready {
            return None;
        }
        self.chat().map(Target::Open).or_else(|| {
            Some(Target::New {
                conn: self.conn.clone()?,
                create: self.create_params(),
                profile: self.view.profile.clone(),
                epoch: self.chat_epoch,
                tx: self.tx.clone(),
            })
        })
    }

    /// Names the open chat the way `View::key` does.
    fn key(&self) -> String {
        chat_key(&self.view.profile, self.live.as_ref().map_or("", |live| &live.stored))
    }

    /// Put a draft back in the composer and say why it was not sent.
    fn give_back(&mut self, draft: Draft, reason: &str) {
        self.give_back_to(self.key(), draft, reason);
    }

    /// The same for a chat that may have been left meanwhile.
    fn give_back_to(&mut self, chat: String, draft: Draft, reason: &str) {
        self.view.notice = match chat == self.key() {
            true => reason.into(),
            false => format!("A message in another chat was not sent and waits there as a draft. {reason}"),
        };
        self.restores += 1;
        self.view.restore.push((self.restores, chat, Arc::new(draft)));
        // The view has long taken the older ones.
        let extra = self.view.restore.len().saturating_sub(8);
        self.view.restore.drain(..extra);
    }

    fn send_again(&mut self) {
        let Some((chat, sent)) = self.resend.take() else { return };
        if chat == self.key() {
            self.submit(sent, false);
        } else {
            self.give_back_to(chat, sent.draft, UNSURE);
        }
    }

    /// Decide what a composed message is: an answer, a command or a prompt.
    fn compose(&mut self, draft: Draft) {
        if draft.is_empty() {
            return;
        }
        let body = draft.body();
        // Typing under an open question answers it; a new turn would let it time out.
        let single = |p: &&Arc<Prompt>| p.kind == PromptKind::Clarify && p.questions.len() == 1;
        if let Some(prompt) = self.view.prompt.as_ref().filter(single).filter(|_| draft.files.is_empty()) {
            return self.answer(prompt.clone(), vec![body]);
        }
        let Some(command) =
            body.strip_prefix('/').filter(|c| c.starts_with(|c: char| c.is_ascii_alphanumeric()))
        else {
            return self.send(draft, false);
        };
        let (name, arg) = command.split_once(char::is_whitespace).unwrap_or((command, ""));
        let arg = arg.trim();
        // "/home/me/file is broken" is a sentence about a path, not a command.
        if name.contains('/') {
            return self.send(draft, false);
        }
        let name = name.to_lowercase();
        if name == "queue" {
            if arg.is_empty() && draft.files.is_empty() {
                return self.give_back(draft, "Usage: /queue <message>");
            }
            return self.queue(Draft { text: arg.into(), ..draft });
        }
        if !draft.files.is_empty() {
            return self.give_back(draft, "Slash commands do not take attachments.");
        }
        match name.as_str() {
            "steer" if arg.is_empty() => self.give_back(draft, "Usage: /steer <message>"),
            "steer" => self.steer(arg.into(), false),
            "compress" | "compact" => self.compress(),
            "new" => self.command(Command::NewChat),
            _ => {
                let Some(target) = self.target() else { return self.give_back(draft, OFFLINE) };
                let (epoch, chat) = (self.chat_epoch, self.key());
                self.spawn(async move {
                    let result = async { target.ready().await?.slash(&body).await };
                    Input::Slash(epoch, chat, draft, result.await)
                });
            }
        }
    }

    fn send(&mut self, draft: Draft, interrupt: bool) {
        if draft.is_empty() {
            return;
        }
        if self.target().is_none() {
            return self.give_back(draft, OFFLINE);
        }
        if self.live.as_ref().is_some_and(|l| l.subscription.is_empty()) {
            return self.give_back(draft, "The chat is still connecting. Try again in a moment.");
        }
        if self.transcript.streaming && !interrupt {
            return self.queue(draft);
        }
        self.submit(Sent { input_id: uuid::Uuid::new_v4().to_string(), draft }, interrupt);
    }

    fn submit(&mut self, sent: Sent, interrupt: bool) {
        let Some(target) = self.target() else { return self.give_back(sent.draft, OFFLINE) };
        if interrupt {
            self.transcript.settle();
        }
        let id = sent.message_id();
        if !self.transcript.messages.iter().any(|m| m.id == id) {
            let media = sent.draft.files.iter().map(|file| Media {
                path: format!("{id}/{}", file.name),
                name: file.name.clone(),
                image: file.is_image(),
                bytes: Some(file.bytes.clone()),
            });
            let media = media.collect();
            self.transcript.push_user(id, &sent.draft.body(), media, sent.draft.reply.clone());
        }
        self.transcript.streaming = true;
        let (epoch, key) = (self.chat_epoch, self.key());
        let replaces = if interrupt { self.admission.clone() } else { String::new() };
        self.spawn(async move {
            let result = async {
                let chat = target.ready().await?;
                if interrupt && replaces.is_empty() {
                    let _ = chat.interrupt().await;
                }
                let options = Submit { queued: false, interrupt: &replaces };
                chat.submit(&sent.draft, &sent.input_id, options).await
            }
            .await;
            Input::Submitted(epoch, key, sent, result)
        });
    }

    fn queue(&mut self, draft: Draft) {
        let Some(chat) = self.chat().filter(|_| self.view.phase == Phase::Ready) else {
            // Nothing can be running in a chat that does not exist yet.
            return if self.target().is_some() {
                self.send(draft, false)
            } else {
                self.give_back(draft, OFFLINE)
            };
        };
        if self.live.as_ref().is_some_and(|l| l.subscription.is_empty()) {
            return self.give_back(draft, "The chat is still connecting. Try again in a moment.");
        }
        let entry = Queued {
            id: uuid::Uuid::new_v4().to_string(),
            text: draft.body(),
            files: draft.files.iter().map(|f| f.name.clone()).collect(),
            state: QueueState::Queued,
            session: chat.stored.clone(),
            profile: chat.profile.clone(),
            admission: String::new(),
        };
        self.spawn(async move {
            let options = Submit { queued: true, interrupt: "" };
            let result = chat.submit(&draft, &entry.id, options).await;
            Input::Queued(entry, draft, result)
        });
    }

    fn poll_queue(&mut self) {
        let waiting = self.view.queued.iter().any(|q| q.state != QueueState::Failed);
        if self.polling || !waiting {
            return;
        }
        self.polling = true;
        self.spawn(async {
            sleep(Duration::from_millis(1500)).await;
            Input::PollQueue
        });
    }

    fn read_receipts(&mut self) {
        let Some(conn) = self.conn.clone() else { return };
        let entries: Vec<Queued> =
            self.view.queued.iter().filter(|q| q.state != QueueState::Failed).cloned().collect();
        self.spawn(async move {
            let mut receipts = Vec::new();
            for entry in entries {
                // A failed read keeps the entry; only a receipt may remove it.
                if let Ok(receipt) = conn.rpc("prompt.receipt", entry.params()).await {
                    receipts.push((entry.id, receipt));
                }
            }
            Input::Receipts(receipts)
        });
    }

    fn queued(&self, id: &str) -> Option<(Arc<Conn>, Queued)> {
        let entry = self.view.queued.iter().find(|q| q.id == id)?.clone();
        Some((self.conn.clone()?, entry))
    }

    fn edit_queued(&mut self, id: String, text: String) {
        let text = text.trim().to_string();
        let Some((conn, entry)) = self.queued(&id).filter(|_| !text.is_empty()) else { return };
        self.spawn(async move {
            let mut params = entry.params();
            params["submission_id"] = uuid::Uuid::new_v4().to_string().into();
            params["text"] = text.as_str().into();
            Input::QueueEdited(id, text, conn.rpc("prompt.replace_queued", params).await)
        });
    }

    fn remove_queued(&mut self, id: String) {
        let Some((conn, entry)) = self.queued(&id) else {
            return self.view.notice = OFFLINE.into();
        };
        if entry.state == QueueState::Failed {
            return self.view.queued.retain(|q| q.id != id);
        }
        self.spawn(async move { Input::QueueRemoved(id, None, cancel(&conn, &entry).await) });
    }

    /// Hand a queued message to the running turn, atomically when the gateway can.
    fn send_queued_now(&mut self, id: String) {
        let Some((conn, entry)) = self.queued(&id).filter(|(_, q)| q.state != QueueState::Failed) else {
            return;
        };
        self.spawn(async move {
            let result = match conn.rpc("prompt.steer_queued", entry.params()).await {
                Ok(receipt)
                    if matches!(receipt["status"].as_str(), Some("queued" | "started"))
                        || receipt["steering"] == true
                        || receipt["ok"] == true =>
                {
                    return Input::QueueSteered(id);
                }
                Ok(_) => cancel(&conn, &entry).await,
                Err(error) => {
                    let error = error.to_lowercase();
                    let known = ["method", "invalid", "unsupported", "not_found"];
                    if known.iter().any(|word| error.contains(word)) {
                        cancel(&conn, &entry).await
                    } else {
                        Err(error)
                    }
                }
            };
            Input::QueueRemoved(id, Some(entry.text), result)
        });
    }

    fn resume_queue(&mut self) {
        let Some(chat) = self.chat() else { return };
        self.spawn(async move {
            let params = json!({ "session_id": chat.live, "profile": chat.profile });
            match chat.conn.rpc("prompt.resume_queue", params).await {
                Ok(_) => Input::PollQueue,
                Err(error) => Input::Notice(format!("Could not resume the queue: {error}")),
            }
        });
    }

    fn steer(&mut self, draft: Draft, redirect: bool) {
        if draft.is_empty() {
            return;
        }
        let Some(chat) = self.chat().filter(|_| self.transcript.streaming) else {
            return self.send(draft, false);
        };
        let id = self.add_steer(draft.clone(), redirect);
        let (epoch, generation) = (self.chat_epoch, self.generation);
        self.spawn(async move {
            let result = chat.steer(&draft.body(), generation, redirect).await;
            Input::Steered(epoch, id, result)
        });
    }

    fn add_steer(&mut self, draft: Draft, redirect: bool) -> String {
        let id = format!("{STEER}{}", uuid::Uuid::new_v4());
        self.steers.push(Steer {
            id: id.clone(),
            chat: self.key(),
            draft,
            sent: now(),
            redirect,
            accepted: false,
            read: false,
        });
        id
    }

    /// The events only hint at when a steer is read; the stored rows know.
    fn watch_steers(&mut self) {
        let chat = self.key();
        if self.watching == Some(self.chat_epoch) || !self.steers.iter().any(|s| s.chat == chat) {
            return;
        }
        let (Some(conn), Some(live)) = (self.conn.clone(), &self.live) else { return };
        let path = format!(
            "/api/sessions/{}/messages?limit=30&offset=0&order=latest&tool_preview_chars=64&profile={}",
            encode(&live.stored),
            encode(&live.profile)
        );
        let epoch = self.chat_epoch;
        self.watching = Some(epoch);
        self.spawn(async move {
            sleep(Duration::from_secs(2)).await;
            let body = conn.get_json(&path).await.unwrap_or_default();
            Input::SteerRows(epoch, rows_of(&body, &["messages"]).to_vec())
        });
    }

    /// The row of a step is stored about when its calls begin.
    fn look_for_preamble(&self, tries: u32) {
        let (Some(conn), Some(live)) = (self.conn.clone(), &self.live) else { return };
        let path = format!(
            "/api/sessions/{}/messages?limit=8&offset=0&order=latest&tool_preview_chars=64&profile={}",
            encode(&live.stored),
            encode(&live.profile)
        );
        let epoch = self.chat_epoch;
        self.spawn(async move {
            sleep(Duration::from_millis(400) * tries).await;
            let body = conn.get_json(&path).await.unwrap_or_default();
            Input::StepRows(epoch, rows_of(&body, &["messages"]).to_vec(), tries)
        });
    }

    /// Turn waiting steers of the open chat into messages: those that were read, or all.
    fn land_steers(&mut self, all: bool) {
        let chat = self.key();
        for steer in self.steers.extract_if(.., |s| s.chat == chat && s.accepted && (all || s.read)) {
            self.transcript.steered(steer.id, &steer.draft.body());
        }
    }

    fn compress(&mut self) {
        if self.view.compress.as_ref().is_some_and(|c| c.running) {
            return;
        }
        let Some(chat) = self.chat().filter(|_| self.view.phase == Phase::Ready) else {
            self.view.notice = "Send a message first, then compress this chat.".into();
            return;
        };
        if self.transcript.streaming {
            self.view.notice = "Wait for the reply to finish, then compress.".into();
            return;
        }
        self.view.compress = Some(Compress {
            running: true,
            failed: false,
            message: "Summarizing older turns…".into(),
            started: Instant::now(),
            session: chat.stored.clone(),
            request: format!("compress:{}", uuid::Uuid::new_v4()),
        });
        self.run_compress(chat);
    }

    fn run_compress(&self, chat: Chat) {
        let Some(request) = self.view.compress.as_ref().map(|c| c.request.clone()) else { return };
        self.spawn(async move {
            let result = chat.compress(&request).await;
            Input::Compressed(request, result)
        });
    }

    fn load_quotas(&self, tries: u8) {
        let Some(conn) = self.conn.clone() else { return };
        let (epoch, profile) = (self.conn_epoch, self.view.profile.clone());
        self.spawn(async move {
            if tries > 0 {
                sleep(Duration::from_secs(2)).await;
            }
            Input::Quotas(epoch, ops::quotas(&conn, &profile).await, tries)
        });
    }

    fn load_models(&self) {
        let Some(conn) = self.conn.clone() else { return };
        let (epoch, profile) = (self.chat_epoch, self.view.profile.clone());
        let live = self.live.as_ref().map(|l| l.live.clone());
        self.load_quotas(0);
        self.spawn(
            async move { Input::Models(epoch, ops::inventory(&conn, live.as_deref(), &profile).await) },
        );
    }

    /// The pet of the agent, unless it is there already as it should be.
    fn load_pet(&self) {
        let Some(conn) = self.conn.clone() else { return };
        // Not before it is known how large it is drawn.
        if self.pet_density == 0.0 {
            return;
        }
        let (profile, density, have) = (self.view.profile.clone(), self.pet_density, self.view.pet.clone());
        self.spawn(async move {
            let pet = pet::load(&conn, &profile, density, have).await;
            Input::Pet(profile, pet)
        });
    }

    fn load_pets(&self) {
        let (profile, conn) = (self.view.profile.clone(), self.conn.clone());
        self.spawn(async move {
            let list = match conn {
                Some(conn) => conn.rpc("pet.gallery", json!({ "profile": profile })).await,
                None => Err(OFFLINE.into()),
            };
            Input::Pets(profile, list)
        });
    }

    /// A few at a time: the gateway fetches a whole sheet for each new one.
    fn load_thumbs(&mut self) {
        while self.pet_asked < 4 {
            let (Some(conn), Some(slug)) = (self.conn.clone(), self.pet_queue.pop()) else { return };
            let Some(entry) = self.view.pets.list.iter().find(|pet| pet.slug == slug).cloned() else {
                continue;
            };
            let profile = self.view.profile.clone();
            self.pet_asked += 1;
            self.spawn(async move { Input::PetThumb(slug, pet::thumb(&conn, &profile, &entry).await) });
        }
    }

    fn load_groups(&self) {
        let profile = self.view.profile.clone();
        let conn = self.conn.clone();
        self.spawn(async move {
            let Some(conn) = conn else { return Input::Groups(profile, Err(OFFLINE.into()), vec![]) };
            let (list, able) = tokio::join!(
                conn.rpc("groups.list", json!({ "limit": 100, "offset": 0, "profile": profile })),
                conn.rpc("groups.capabilities", json!({ "profile": profile }))
            );
            let seats = able.unwrap_or_default()["seatable_profiles"].as_array().cloned().unwrap_or_default();
            let seats = seats.iter().filter_map(Value::as_str).map(String::from).collect();
            Input::Groups(profile, list.map(|body| groups::list_from(&body)), seats)
        });
    }

    /// Read what is new in the open room, and with `again` keep doing so.
    fn load_room(&self, again: bool) {
        let room = &self.view.groups.room;
        if room.id.is_empty() {
            return;
        }
        let (id, cursor, profile, conn) =
            (room.id.clone(), room.cursor, self.view.profile.clone(), self.conn.clone());
        self.spawn(async move {
            let news = match conn {
                Some(conn) => groups::news(&conn, &profile, &id, cursor).await,
                None => Err(OFFLINE.into()),
            };
            Input::Room(id, news, again)
        });
    }

    fn load_usage(&self) {
        let Some(chat) = self.chat() else { return };
        let epoch = self.chat_epoch;
        self.spawn(async move {
            let (path, params) = (
                format!("/api/sessions/{}?profile={}", encode(&chat.stored), encode(&chat.profile)),
                json!({ "session_id": chat.live, "profile": chat.profile }),
            );
            let (row, context) =
                tokio::join!(chat.conn.get_json(&path), chat.conn.rpc("session.context_breakdown", params));
            // Older gateways do not know it; then the ring stays empty.
            Input::Usage(
                epoch,
                context.unwrap_or_default(),
                row.ok().and_then(|r| r["message_count"].as_u64()),
            )
        });
    }

    fn load_reasoning(&self) {
        let Some(conn) = self.conn.clone() else { return };
        let (epoch, picks, profile) = (self.chat_epoch, self.effort_picks, self.view.profile.clone());
        let live = self.live.as_ref().map(|l| l.live.clone());
        self.spawn(async move {
            let (session, global) = ops::reasoning(&conn, live.as_deref(), &profile).await;
            Input::Reasoning(epoch, picks, session, global)
        });
    }

    fn set_model(&mut self, pick: ModelPick) {
        let Some(target) = self.target() else {
            return self.view.notice = OFFLINE.into();
        };
        let (epoch, reasoning) = (self.chat_epoch, self.view.reasoning.clone());
        self.spawn(async move {
            let result = async {
                let chat = target.ready().await?;
                let change = chat.set_model(&pick).await?;
                // A new model starts from its own defaults; keep the chosen effort.
                if matches!(change, ModelChange::Done { .. }) && !reasoning.is_empty() {
                    let _ = chat.set_reasoning(&reasoning).await;
                }
                Ok(change)
            };
            Input::ModelChanged(epoch, result.await)
        });
    }

    fn set_reasoning(&mut self, level: String) {
        self.effort_picks += 1;
        let Some(target) = self.target() else {
            return self.view.notice = OFFLINE.into();
        };
        let epoch = self.chat_epoch;
        self.spawn(async move {
            let result = async { target.ready().await?.set_reasoning(&level).await };
            Input::ReasoningSet(epoch, result.await)
        });
    }

    fn load_projects(&self) {
        let Some(conn) = self.conn.clone() else { return };
        let profile = self.view.profile.clone();
        self.spawn(async move {
            let result = conn.rpc("projects.list", json!({ "profile": profile })).await;
            let projects = result.map(|body| projects_from(&body, &profile));
            Input::Projects(profile, projects)
        });
    }

    fn set_project(&mut self, path: String) {
        let Some(chat) = self.chat() else {
            let known = self.view.projects.iter().flat_map(|all| all.iter()).find(|p| p.path == path);
            self.next_place = known.map_or_else(Place::default, |project| Place {
                name: project.name.clone(),
                folder: project.path.clone(),
                project: project.path.clone(),
                branch: String::new(),
            });
            return self.view.place = self.next_place.clone();
        };
        if path.is_empty() || path == self.view.place.project {
            return;
        }
        let epoch = self.chat_epoch;
        self.spawn(async move { Input::Moved(epoch, chat.move_to(&path).await) });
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
        if !self.next_place.project.is_empty() {
            params["cwd"] = self.next_place.project.clone().into();
            params["cwd_explicit"] = true.into();
        }
        params
    }

    fn stop(&mut self) {
        let (Some(conn), Some(live)) = (self.conn.clone(), &self.live) else { return };
        let params = json!({ "session_id": live.live, "profile": live.profile });
        self.transcript.settle();
        // Hermes drops unread steers with the turn.
        let chat = self.key();
        for steer in self.steers.extract_if(.., |s| s.chat == chat).collect::<Vec<_>>() {
            self.give_back(steer.draft, "Stopped before Hermes read your steer, so it is back here.");
        }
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

    /// Every chat has its own switch on the gateway; without it nothing is sent.
    fn ask_thoughts(&self) {
        let Some(chat) = self.chat() else { return };
        let value = if self.thoughts { "1" } else { "0" };
        tokio::spawn(async move {
            let params = json!({
                "session_id": chat.live, "key": "show_reasoning", "value": value, "profile": chat.profile
            });
            // Older gateways do not know it; then stored reasoning still shows.
            let _ = chat.conn.rpc("config.set", params).await;
        });
    }

    /// Look at background commands and subagents. `again` keeps looking until
    /// another chat is opened.
    fn poll_side(&mut self, again: bool) {
        let Some(chat) = self.chat() else { return };
        let epoch = self.chat_epoch;
        let delegates =
            self.transcript.messages.iter().flat_map(|m| &m.tools).any(|tool| is_delegate(&tool.name));
        // Their calls may be in a part of the chat that is not loaded.
        let children = std::mem::take(&mut self.children_stale);
        self.spawn(async move {
            let params = json!({ "session_id": chat.live, "profile": chat.profile });
            let limit = Duration::from_secs(10);
            let agents = async {
                match delegates {
                    true => chat.conn.rpc_within("subagent.list", params.clone(), limit).await.ok(),
                    false => None,
                }
            };
            let stored = async {
                let path = format!(
                    "/api/plugins/icyteru-push/subagents?parent={}&profile={}",
                    encode(&chat.stored),
                    encode(&chat.profile)
                );
                if children { chat.conn.get_json(&path).await.ok() } else { None }
            };
            // Older gateways know none of these; then nothing is shown.
            let (tasks, agents, stored) =
                tokio::join!(chat.conn.rpc_within("process.list", params.clone(), limit), agents, stored);
            let side = Side {
                tasks: tasks.ok().map(|body| agents::tasks_from(&body)),
                agents: agents.map(|body| agents::live_from(&body)),
                children: stored.map(|body| agents::children_from(&body)),
            };
            Input::Side(epoch, side, again)
        });
    }

    fn poll_remote(&self) {
        let Some(conn) = self.conn.clone() else { return };
        let epoch = self.conn_epoch;
        self.spawn(async move { Input::Remote(epoch, remote_prompts(&conn).await) });
    }

    fn poll_connection(&self, wait: u64) {
        let Some(card) = self.view.connection.as_ref().filter(|c| !c.settled && c.waiting() > 0) else {
            return;
        };
        let id = card.id.clone();
        self.spawn(async move {
            sleep(Duration::from_secs(wait)).await;
            Input::PollConnection(id)
        });
    }

    fn show_connection(&mut self, body: &Value) {
        let current = self.view.connection.as_deref();
        let known = current.map(|c| c.id.clone());
        let settled = current.is_some_and(|c| c.settled);
        if let Some(mut card) = Card::newer(current, body) {
            let fresh = known.as_ref() != Some(&card.id);
            // A frame sent before the answer arrived must not reopen the card.
            card.settled |= settled && !fresh;
            self.view.connection = Some(Arc::new(card));
            if fresh {
                self.poll_connection(4);
            }
        }
    }

    fn answer_connection(
        &mut self,
        id: String,
        target: Option<(String, bool, serde_json::Map<String, Value>)>,
    ) {
        let Some(chat) = self.chat() else { return };
        let done = target.is_none();
        let targets: Vec<Value> = target
            .into_iter()
            .map(|(name, approve, env)| {
                let mut row = json!({ "name": name, "status": if approve { "approved" } else { "skipped" } });
                if !env.is_empty() {
                    row["env"] = env.into();
                }
                row
            })
            .collect();
        let settled = if done { json!("continue") } else { Value::Null };
        self.spawn(async move {
            let params = json!({
                "owner": { "type": "session", "session_id": chat.live },
                "op_id": id,
                "result": { "targets": targets, "settled_by": settled },
            });
            let result = chat.conn.rpc("connection.respond", params).await;
            Input::ConnectionAnswered(id, done, result.map(drop))
        });
    }

    fn answer(&mut self, prompt: Arc<Prompt>, answers: Vec<String>) {
        let Some(conn) = self.conn.clone() else { return };
        if self.view.prompt.as_ref() == Some(&prompt) {
            self.view.prompt = None;
        } else if let Some(index) = self.remote.iter().position(|p| *p == prompt) {
            self.remote.remove(index);
        } else {
            self.view.notice = "That question is no longer open.".into();
            return;
        }
        // The next poll may still list it.
        self.answered.push(prompt.key().to_string());
        let first = answers.first().cloned().unwrap_or_default();
        let approval = prompt.kind == PromptKind::Approval;
        match prompt.reply.clone() {
            Reply::Test(_) => {}
            Reply::Frame(id) if approval => conn.respond(id, json!({ "choice": first })),
            Reply::Frame(id) if prompt.kind == PromptKind::Secret => {
                conn.respond(id, json!({ "value": first }))
            }
            Reply::Frame(id) if prompt.kind == PromptKind::Login => {
                let password = answers.get(1).cloned().unwrap_or_default();
                let skipped = first.trim().is_empty() || password.is_empty();
                let login = json!({ "identifier": first.trim(), "password": password }).to_string();
                conn.respond(id, json!({ "value": if skipped { String::new() } else { login } }));
            }
            Reply::Frame(id) => {
                let answers: serde_json::Map<String, Value> =
                    prompt.questions.iter().zip(answers).map(|(q, a)| (q.id.clone(), a.into())).collect();
                conn.respond(id, json!({ "answers": answers, "outcome": "submitted" }));
            }
            Reply::RemoteApproval { session, id, command } => {
                let mut body = json!({ "session_key": session, "request_id": id, "choice": first });
                if first != "deny" {
                    let digest = Sha256::digest(command.as_bytes());
                    body["command_digest"] =
                        digest.iter().map(|b| format!("{b:02x}")).collect::<String>().into();
                } else if let Some(reason) = answers.get(1).map(|r| r.trim()).filter(|r| !r.is_empty()) {
                    body["reason"] = reason.into();
                }
                self.spawn(async move {
                    let path = "/api/plugins/icyteru-push/answer-approval";
                    Input::RemoteAnswered(id, conn.post_json(path, &body).await.map(drop))
                });
            }
            Reply::RemoteClarify(id) => {
                // Offered choices are answered by their 1-based position.
                let choices = prompt.questions.iter().flat_map(|q| &q.choices);
                let picked = choices.into_iter().position(|c| *c == first).map(|i| (i + 1).to_string());
                let body = json!({ "clarify_id": id, "answer": picked.unwrap_or(first) });
                self.spawn(async move {
                    let path = "/api/plugins/icyteru-push/answer-clarify";
                    Input::RemoteAnswered(id, conn.post_json(path, &body).await.map(drop))
                });
            }
            Reply::Control { session, prompt: id, generation } => {
                let mut params = json!({
                    "session_id": session,
                    "execution_generation": generation,
                    "prompt_id": id,
                    "profile": self.live.as_ref().map(|l| &l.profile).unwrap_or(&self.view.profile),
                });
                params[if approval { "choice" } else { "answer" }] = first.into();
                let method = if approval { "approval.respond" } else { "clarify.respond" };
                let reason = answers.get(1).map(|r| r.trim().to_string()).unwrap_or_default();
                let explained = approval && params["choice"] == "deny" && !reason.is_empty();
                self.spawn(async move {
                    if explained && deny_with_reason(&conn, &id, &reason).await {
                        return Input::Notice(String::new());
                    }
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
        // Steers read while another chat was open.
        let chat = self.key();
        self.steers.retain(|steer| {
            let body = steer.draft.body();
            steer.chat != chat || !history.rows.iter().any(|row| is_read_steer(row, &body, steer.sent))
        });
        for message in tail {
            let stored = next
                .messages
                .iter()
                .rev()
                .take(if message.id.starts_with(STEER) { usize::MAX } else { 3 })
                .any(|m| {
                    let joined = message.id.starts_with(STEER) && m.text.contains(&message.text);
                    m.role == message.role && (joined || m.text == message.text)
                });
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
                Ok((mut rows, complete)) => {
                    // A page that failed must not make its chats vanish, nor may the open one.
                    let open = self.live.as_ref().map(|live| live.stored.clone()).unwrap_or_default();
                    let missing = |old: &&Session| {
                        (!complete || old.id == open) && !rows.iter().any(|row| row.id == old.id)
                    };
                    let kept: Vec<Session> = self.view.sessions.iter().filter(missing).cloned().collect();
                    if !kept.is_empty() {
                        rows.extend(kept.into_iter().map(|old| Session { running: false, ..old }));
                        rows = merge_sessions(vec![rows]);
                    }
                    self.view.sessions = Arc::new(rows);
                    self.look_at_threads();
                }
                Err(error) => self.view.notice = format!("Could not load the chat list: {error}"),
            },
            Input::SplitHistory(epoch, result) => {
                if let Some(split) = self.split.as_mut().filter(|s| s.epoch == epoch) {
                    split.loading = false;
                    match result {
                        Ok(history) => {
                            let running = split.transcript.streaming;
                            let mut next = Transcript::from_rows(&history.rows);
                            next.streaming = running;
                            split.transcript = next;
                        }
                        Err(error) => self.view.notice = format!("Could not load split chat: {error}"),
                    }
                }
            }
            Input::SplitResumed(epoch, result) => {
                if let Some(split) = self.split.as_mut().filter(|s| s.epoch == epoch) {
                    match result {
                        Ok(body) => {
                            if let Some(id) = body["session_id"].as_str().filter(|s| !s.is_empty()) {
                                split.live.live = id.to_string();
                            }
                            if let Some(id) = body["stored_session_id"].as_str().filter(|s| !s.is_empty()) {
                                split.live.stored = id.to_string();
                            }
                            split.live.subscription = string(&body, "subscription_id");
                            if let Some(true) = body["running"].as_bool() {
                                split.transcript.streaming = true;
                            } else if let Some(false) = body["running"].as_bool() {
                                split.transcript.settle();
                            }
                        }
                        Err(error) => {
                            split.loading = false;
                            self.view.notice = format!("Could not attach the split chat: {error}");
                        }
                    }
                }
            }
            Input::SplitSent(epoch, result) => {
                if let Some(split) = self.split.as_mut().filter(|s| s.epoch == epoch) {
                    if let Err(error) = result {
                        split.transcript.settle();
                        self.view.notice = format!("Could not send in split chat: {error}");
                    }
                }
            }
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
                        Some(false) => {
                            self.transcript.settle();
                            let chat = self.key();
                            self.steers.retain(|s| s.chat != chat);
                        }
                        None => {}
                    }
                    self.load_usage();
                    self.load_reasoning();
                    if self.thoughts {
                        self.ask_thoughts();
                    }
                    self.poll_side(true);
                    self.watch_steers();
                    self.send_again();
                    let interrupted = |c: &Compress| c.running && c.message == PAUSED;
                    if self.view.compress.as_ref().is_some_and(interrupted)
                        && let (Some(chat), Some(compress)) = (self.chat(), &mut self.view.compress)
                    {
                        compress.message = "Summarizing older turns…".into();
                        self.run_compress(chat);
                    }
                }
                // A finished job has history but nothing to attach to.
                Err(error) => self.view.notice = format!("Opened read-only: {error}"),
            },
            Input::Created(epoch, body) if epoch == self.chat_epoch => {
                self.attach(&body);
                if self.thoughts {
                    self.ask_thoughts();
                }
                self.poll_side(true);
                self.refresh_sessions();
            }
            Input::Submitted(epoch, chat, sent, Err(error)) if epoch != self.chat_epoch => {
                let reason = if error == LOST { UNSURE } else { &error };
                self.give_back_to(chat, sent.draft, reason);
            }
            Input::Submitted(epoch, _, sent, result) if epoch == self.chat_epoch => match result {
                Ok(receipt) => {
                    if let Some(id) = receipt["admission_id"].as_str() {
                        self.admission = id.to_string();
                    }
                }
                // The gateway deduplicates by input id, so repeating is safe.
                Err(error) if error == LOST => self.resend = Some((self.key(), sent)),
                Err(error) => {
                    self.transcript.fail(&sent.message_id(), &error);
                    self.give_back(sent.draft, &error);
                }
            },
            Input::Queued(mut entry, draft, result) => {
                let receipt = match result {
                    Ok(receipt) => receipt,
                    Err(error) => {
                        let chat = chat_key(&entry.profile, &entry.session);
                        self.give_back_to(chat, draft, &format!("Could not queue the message: {error}"));
                        return self.touch();
                    }
                };
                match receipt["status"].as_str().unwrap_or("") {
                    "started" | "streaming" | "terminal" => self.queue_refresh(),
                    status @ ("queued" | "unknown") if receipt["admission_id"].is_string() => {
                        entry.admission = string(&receipt, "admission_id");
                        entry.state =
                            if status == "queued" { QueueState::Queued } else { QueueState::Unknown };
                        self.view.queued.push(entry);
                        self.poll_queue();
                    }
                    "rejected" | "failed" => {
                        let chat = chat_key(&entry.profile, &entry.session);
                        self.give_back_to(chat, draft, "Hermes could not queue that message.");
                    }
                    // Accepted without a usable receipt: giving it back could send it twice.
                    _ => {
                        self.view.notice =
                            "Hermes sent no queue receipt. Check the chat before resending.".into()
                    }
                }
            }
            Input::PollQueue => {
                self.polling = false;
                self.read_receipts();
            }
            Input::Receipts(receipts) => {
                for (id, receipt) in receipts {
                    let status = receipt["status"].as_str().unwrap_or("");
                    let failed = matches!(status, "failed" | "rejected") || receipt["outcome"] == "failed";
                    if !failed && matches!(status, "started" | "terminal" | "cancelled") {
                        self.view.queued.retain(|q| q.id != id);
                        self.queue_refresh();
                    } else if let Some(entry) = self.view.queued.iter_mut().find(|q| q.id == id) {
                        entry.state = match status {
                            _ if failed => QueueState::Failed,
                            "queued" => QueueState::Queued,
                            _ => QueueState::Unknown,
                        };
                    }
                }
                self.poll_queue();
            }
            Input::QueueEdited(id, text, result) => match result {
                Ok(receipt)
                    if !matches!(receipt["status"].as_str(), Some("failed" | "rejected"))
                        && receipt["outcome"] != "failed" =>
                {
                    // The gateway admits an edit as a new entry at the back of its queue.
                    if let Some(index) = self.view.queued.iter().position(|q| q.id == id) {
                        let mut entry = self.view.queued.remove(index);
                        if let Some(admission) = receipt["admission_id"].as_str() {
                            entry.admission = admission.to_string();
                        }
                        entry.text = text;
                        entry.state = QueueState::Queued;
                        self.view.queued.push(entry);
                    }
                }
                Ok(_) => self.view.notice = "Hermes could not save that edit.".into(),
                Err(error) => self.view.notice = format!("Could not save that edit: {error}"),
            },
            Input::QueueRemoved(id, steer, result) => match result {
                Ok(true) => {
                    let entry = self.view.queued.iter().position(|q| q.id == id);
                    let entry = entry.map(|index| self.view.queued.remove(index));
                    let chat = entry.map(|entry| chat_key(&entry.profile, &entry.session));
                    match steer {
                        // The reader may have moved to another chat meanwhile.
                        Some(text) if chat.as_ref().is_none_or(|chat| *chat == self.key()) => {
                            self.steer(text.as_str().into(), false);
                        }
                        Some(text) => {
                            let reason = "That chat was closed first.";
                            self.give_back_to(chat.unwrap_or_default(), text.as_str().into(), reason);
                        }
                        None => {}
                    }
                }
                Ok(false) => {
                    self.view.queued.retain(|q| q.id != id);
                    self.view.notice = "That message already started running.".into();
                    self.queue_refresh();
                }
                Err(error) => self.view.notice = error,
            },
            Input::Steered(epoch, id, result) => {
                let Some(index) = self.steers.iter().position(|s| s.id == id) else { return };
                if result == Ok(true) {
                    let steer = &mut self.steers[index];
                    steer.accepted = true;
                    // A redirect does not wait for the running calls.
                    steer.read |= steer.redirect;
                    // The calls may have ended before this answer came.
                    if epoch == self.chat_epoch {
                        self.land_steers(false);
                        self.watch_steers();
                    }
                    return self.touch();
                }
                let steer = self.steers.remove(index);
                match result {
                    Err(error) => {
                        self.give_back_to(steer.chat, steer.draft, &format!("Steer was not sent: {error}"));
                    }
                    Ok(_) if epoch != self.chat_epoch => {
                        self.give_back_to(steer.chat, steer.draft, "The turn had already ended.");
                    }
                    Ok(_) => {
                        // The turn ended first: the text becomes the next one.
                        self.view.notice = LATE_STEER.into();
                        self.transcript.settle();
                        self.generation = 0;
                        self.send(steer.draft, false);
                    }
                }
            }
            Input::QueueSteered(id) => {
                let Some(index) = self.view.queued.iter().position(|q| q.id == id) else { return };
                let entry = self.view.queued.remove(index);
                if chat_key(&entry.profile, &entry.session) == self.key() && self.transcript.streaming {
                    self.add_steer(entry.text.as_str().into(), false);
                    self.steers.last_mut().unwrap().accepted = true;
                    self.watch_steers();
                }
            }
            Input::Profiles(profiles) => {
                if !profiles.is_empty() {
                    self.view.profiles = Arc::new(profiles);
                }
            }
            Input::ProfileSaved(before, result) => {
                if let Err(error) = result {
                    self.view.profiles = before;
                    self.view.notice = format!("Could not change that agent: {error}");
                }
            }
            Input::Avatar(name, picture) => {
                Arc::make_mut(&mut self.view.avatars).insert(name, picture);
            }
            Input::Pet(profile, pet) => {
                // Without an answer the one that is there stays.
                let (true, Ok(pet)) = (profile == self.view.profile, pet) else { return };
                self.view.pet = pet;
            }
            Input::Pets(profile, body) => {
                if !self.view.pets.open || profile != self.view.profile {
                    return;
                }
                let pets = Arc::make_mut(&mut self.view.pets);
                pets.loading = false;
                match body {
                    Ok(body) => {
                        pets.enabled = body["enabled"] == true;
                        pets.active = string(&body, "active");
                        pets.list = Arc::new(pet::list_from(&body));
                    }
                    Err(error) => pets.error = error,
                }
            }
            Input::PetThumb(slug, picture) => {
                self.pet_asked = self.pet_asked.saturating_sub(1);
                self.load_thumbs();
                if !self.view.pets.open {
                    return;
                }
                let pets = Arc::make_mut(&mut self.view.pets);
                pets.thumbs.insert(slug.clone(), picture);
                self.pet_kept.push_back(slug);
                if self.pet_kept.len() > 120
                    && let Some(old) = self.pet_kept.pop_front()
                {
                    pets.thumbs.remove(&old);
                }
            }
            Input::PetSet(profile, done) => {
                if profile != self.view.profile {
                    return;
                }
                let pets = Arc::make_mut(&mut self.view.pets);
                pets.busy.clear();
                match done {
                    Ok(slug) => {
                        pets.enabled = slug.is_some();
                        if let Some(slug) = slug {
                            if let Some(pet) =
                                Arc::make_mut(&mut pets.list).iter_mut().find(|p| p.slug == slug)
                            {
                                pet.installed = true;
                            }
                            pets.active = slug;
                        }
                        self.load_pet();
                    }
                    Err(error) if pets.open => pets.error = error,
                    Err(error) => self.view.notice = pet::explain(&error),
                }
            }
            Input::PetGone(profile, slug, done) => {
                if profile != self.view.profile {
                    return;
                }
                let pets = Arc::make_mut(&mut self.view.pets);
                pets.busy.clear();
                match done {
                    Ok(()) => {
                        if let Some(pet) = Arc::make_mut(&mut pets.list).iter_mut().find(|p| p.slug == slug) {
                            pet.installed = false;
                        }
                        if pets.active == slug {
                            (pets.enabled, pets.active) = (false, String::new());
                        }
                        self.load_pet();
                    }
                    Err(error) => pets.error = error,
                }
            }
            Input::AvatarSaved(name, saved) => match saved {
                Ok(Some(picture)) => drop(Arc::make_mut(&mut self.view.avatars).insert(name, picture)),
                Ok(None) => drop(Arc::make_mut(&mut self.view.avatars).remove(&name)),
                Err(error) => self.view.notice = format!("Could not change that picture: {error}"),
            },
            Input::Inbox(profile, items) => {
                if let (Some(items), true) = (items, profile == self.view.profile) {
                    self.view.inbox = Arc::new(items);
                }
            }
            Input::Jobs(profile, jobs) => match jobs {
                Ok(jobs) if profile == self.view.profile => self.view.jobs = Arc::new(jobs),
                Err(error) => self.view.notice = format!("Could not load the schedules: {error}"),
                _ => {}
            },
            Input::Threads(epoch, revision, answer) => {
                if epoch != self.conn_epoch {
                    return;
                }
                // Not marked as seen after a failure, so the next look tries again.
                let Ok(shared) = answer else { return };
                self.threads_seen = revision;
                let links: Threads = serde_json::from_value(shared["links"].clone()).unwrap_or_default();
                let missing: Threads = self
                    .view
                    .threads
                    .iter()
                    .filter(|(id, _)| !links.contains_key(*id))
                    .map(|(id, parent)| (id.clone(), parent.clone()))
                    .collect();
                self.share_threads(&missing);
                Arc::make_mut(&mut self.view.threads).extend(links);
                self.look_at_threads();
                for request in rows_of(&shared, &["requests"]) {
                    self.start_asked(request);
                }
            }
            Input::AskedThread(profile, parent, made) => {
                let Some(id) = made else { return };
                Arc::make_mut(&mut self.view.threads).insert(id, parent);
                if profile == self.view.profile {
                    self.refresh_sessions();
                }
            }
            Input::ThreadMade(profile, parent, task, made) => {
                self.view.notice.clear();
                match made {
                    Ok((id, note)) => {
                        let threads = Arc::make_mut(&mut self.view.threads);
                        threads.insert(id.clone(), parent.clone());
                        self.share_threads(&[(id.clone(), parent)].into());
                        self.view.notice = note;
                        if profile == self.view.profile {
                            self.refresh_sessions();
                            // A thread goes on by itself; a branch is made to be written in.
                            if task.is_none() {
                                self.open(id, false);
                            }
                        }
                    }
                    Err(error) => match task {
                        Some(task) => {
                            let reason = format!("Could not start the thread: {error}");
                            self.give_back_to(
                                chat_key(&profile, &parent),
                                Draft::from(task.as_str()),
                                &reason,
                            );
                        }
                        None => self.view.notice = format!("Could not branch this chat: {error}"),
                    },
                }
            }
            Input::Report(profile, id, report) => {
                self.reading.retain(|reading| *reading != id);
                let old = self.reports.get(&id).filter(|_| report.updated < 0.0);
                let text = old.map_or(report.text, |old| old.text.clone());
                self.reports.insert(id, Report { text, ..report });
                if profile == self.view.profile {
                    let chat = self.live.as_ref().map(|live| live.stored.as_str()).unwrap_or("");
                    let (all, sessions) = (&self.view.threads, &self.view.sessions);
                    self.cards = threads::cards(chat, &profile, all, sessions, &self.reports);
                }
            }
            Input::Groups(profile, list, seats) => {
                if !self.view.groups.open || profile != self.view.profile {
                    return;
                }
                let groups = Arc::make_mut(&mut self.view.groups);
                groups.loading = false;
                match list {
                    Ok(list) => (groups.list, groups.error) = (list, String::new()),
                    Err(error) => groups.error = error,
                }
                if !seats.is_empty() {
                    groups.seats = seats;
                }
            }
            Input::Room(id, news, again) => {
                if self.view.groups.room.id != id {
                    return;
                }
                let before = self.view.groups.clone();
                Arc::make_mut(&mut self.view.groups).room.take(news);
                if again {
                    self.spawn(async move {
                        sleep(Duration::from_secs(2)).await;
                        Input::PollRoom(id)
                    });
                }
                if before.room == self.view.groups.room {
                    self.view.groups = before;
                    return;
                }
            }
            Input::PollRoom(id) => {
                if self.view.groups.room.id == id {
                    self.load_room(true);
                }
                return;
            }
            Input::GroupSent(id, sent) => {
                if self.view.groups.room.id != id {
                    return;
                }
                let room = &mut Arc::make_mut(&mut self.view.groups).room;
                room.sending = false;
                match sent {
                    Ok(()) => {
                        room.sent += 1;
                        self.load_room(false);
                    }
                    Err(error) => room.failed = error,
                }
            }
            Input::GroupChanged(id, done) => {
                if self.view.groups.room.id != id {
                    return;
                }
                let room = &mut Arc::make_mut(&mut self.view.groups).room;
                room.changing = false;
                room.failed = done.err().unwrap_or_default();
                // Also after a refusal: what was decided may be gone. The name or members may be new.
                self.load_room(false);
                self.load_groups();
            }
            Input::GroupFile(note) => self.view.notice = note,
            Input::GroupMade(profile, made) => {
                if !self.view.groups.open || profile != self.view.profile {
                    return;
                }
                match made {
                    Ok(id) => {
                        let room = Room { id, loading: true, ..Room::default() };
                        Arc::make_mut(&mut self.view.groups).room = room;
                        self.load_groups();
                        self.load_room(true);
                    }
                    Err(error) => Arc::make_mut(&mut self.view.groups).error = error,
                }
            }
            Input::GroupGone(id, gone) => {
                let groups = Arc::make_mut(&mut self.view.groups);
                match gone {
                    Ok(()) => {
                        groups.list.retain(|group| group.id != id);
                        if groups.room.id == id {
                            groups.room = Room::default();
                        }
                    }
                    Err(error) => groups.room.failed = error,
                }
            }
            Input::Usage(epoch, body, messages) => {
                if epoch != self.chat_epoch {
                    return;
                }
                self.view.usage.take(&body);
                self.view.usage.messages = messages.unwrap_or(self.view.usage.messages);
            }
            Input::Wiki(profile, part) => {
                if !self.view.wiki.open || profile != self.view.profile {
                    return;
                }
                Arc::make_mut(&mut self.view.wiki).take(part);
            }
            Input::Projects(profile, projects) if profile == self.view.profile => {
                self.view.projects = Some(Arc::new(projects.unwrap_or_else(|error| {
                    self.view.notice = format!("Could not load the projects: {error}");
                    Vec::new()
                })));
            }
            Input::ProjectMade(epoch, profile, result) => {
                self.view.making.busy = false;
                match result {
                    Ok(project) => {
                        self.view.making.done += 1;
                        if profile == self.view.profile {
                            let mut all = self.view.projects.as_deref().cloned().unwrap_or_default();
                            all.push(project.clone());
                            self.view.projects = Some(Arc::new(all));
                            self.load_projects();
                        }
                        // Another chat may have been opened meanwhile; that one stays where it is.
                        if epoch == self.chat_epoch {
                            self.set_project(project.path);
                        }
                    }
                    Err(error) => self.view.making.error = error,
                }
            }
            Input::Moved(epoch, result) if epoch == self.chat_epoch => match result {
                Ok(info) => self.adopt_place(&info),
                Err(error) if error.contains("busy") => {
                    self.view.notice = "Wait until this turn ends, then change the project.".into();
                }
                Err(error) => self.view.notice = format!("Could not change the project: {error}"),
            },
            Input::JobStarted(name, result) => match result {
                Ok(()) => {
                    self.alert("", SUCCESS, &format!("Started: {name}"), "", Some(BRIEF));
                    self.refresh_jobs(Duration::from_secs(2));
                }
                Err(error) => self.alert("", ERROR, &format!("Could not start {name}"), &error, Some(BRIEF)),
            },
            Input::SessionSaved(result) => {
                if let Err(error) = result {
                    self.view.notice = error;
                }
                // Shows the stored state again when it was refused.
                self.refresh_sessions();
            }
            Input::SteerRows(epoch, rows) => {
                if self.watching == Some(epoch) {
                    self.watching = None;
                }
                if epoch != self.chat_epoch {
                    return;
                }
                let chat = self.key();
                for steer in self.steers.iter_mut().filter(|s| s.chat == chat) {
                    let body = steer.draft.body();
                    steer.read |= rows.iter().any(|row| is_read_steer(row, &body, steer.sent));
                }
                self.land_steers(false);
                self.watch_steers();
            }
            Input::Slash(epoch, chat, draft, Err(error)) if epoch != self.chat_epoch => {
                self.give_back_to(chat, draft, &error);
            }
            Input::Slash(epoch, _, draft, result) if epoch == self.chat_epoch => match result {
                Ok((note, prompt)) => {
                    self.view.notice = note;
                    if let Some(prompt) = prompt {
                        self.send(prompt.as_str().into(), false);
                    }
                }
                Err(error) => self.give_back(draft, &error),
            },
            Input::Compressed(request, result) => {
                let Some(compress) = self.view.compress.as_mut().filter(|c| c.request == request) else {
                    return;
                };
                match result {
                    // Hermes keeps compressing without us; ask again once reconnected.
                    Err(error) if error == LOST => compress.message = PAUSED.into(),
                    Err(error) => {
                        compress.running = false;
                        compress.failed = true;
                        compress.message = error;
                    }
                    Ok((note, target)) => {
                        compress.running = false;
                        compress.message = note;
                        let session = compress.session.clone();
                        if self.live.as_ref().is_some_and(|l| l.stored == session) {
                            self.open(target.unwrap_or(session), true);
                        }
                        self.refresh_sessions();
                    }
                }
                if self.view.compress.as_ref().is_some_and(|c| !c.running) {
                    self.spawn(async move {
                        sleep(Duration::from_secs(8)).await;
                        Input::CompressExpired(request)
                    });
                }
            }
            Input::CompressExpired(request) => {
                if self.view.compress.as_ref().is_some_and(|c| c.request == request) {
                    self.view.compress = None;
                }
            }
            Input::Models(epoch, result) if epoch == self.chat_epoch => match result {
                Ok(inventory) => {
                    if self.view.model.is_empty() {
                        self.view.model = inventory.model.clone();
                    }
                    if ops::same_model(&self.view.model, &inventory.model) {
                        self.view.provider = inventory.provider;
                    }
                    if !inventory.choices.is_empty() {
                        self.view.models = Arc::new(inventory.choices);
                    }
                }
                Err(error) => self.view.notice = format!("Could not load the models: {error}"),
            },
            Input::ModelChanged(epoch, result) if epoch == self.chat_epoch => match result {
                Ok(ModelChange::Confirm(message, pick)) => {
                    self.view.model_confirm = message;
                    self.model_pick = Some(pick);
                }
                Ok(ModelChange::Done { model, provider }) => {
                    let active = self.live.as_ref().map(|l| l.stored.clone()).unwrap_or_default();
                    if let Some(index) = self.view.sessions.iter().position(|s| s.id == active) {
                        Arc::make_mut(&mut self.view.sessions)[index].model = model.clone();
                    }
                    self.view.model = model;
                    self.view.provider = provider;
                    self.view.notice = "Model saved for this chat. New messages use it.".into();
                }
                Ok(ModelChange::Deferred { model }) => {
                    if !model.is_empty() {
                        self.view.model = model;
                    }
                    self.view.notice =
                        "The model switches from your next message. This reply keeps the old one.".into();
                }
                Err(error) => self.view.notice = format!("Could not change the model: {error}"),
            },
            Input::Reasoning(epoch, picks, session, global) if epoch == self.chat_epoch => {
                if picks == self.effort_picks {
                    self.view.reasoning = session;
                }
                self.view.global_reasoning = global;
            }
            Input::ReasoningSet(epoch, result) if epoch == self.chat_epoch => match result {
                // Not read back: the gateway reports the old level until the next turn.
                Ok(level) => self.view.reasoning = level,
                Err(error) => self.view.notice = format!("Could not change reasoning: {error}"),
            },
            Input::RefreshRows(epoch) if epoch == self.chat_epoch => {
                self.refresh_queued = false;
                if let (Some(conn), Some(live), false) =
                    (self.conn.clone(), &self.live, self.transcript.streaming)
                {
                    let (id, profile) = (live.stored.clone(), live.profile.clone());
                    self.spawn(async move { Input::Rows(epoch, latest_history(conn, id, profile).await) });
                }
            }
            Input::StepRows(epoch, rows, tries) => {
                if epoch != self.chat_epoch || !self.transcript.may_hide_preamble() {
                    return;
                }
                if !self.transcript.reveal_preamble(&rows) {
                    // Most thoughts hold no preamble, so it soon gives up.
                    if tries < 3 {
                        self.look_for_preamble(tries + 1);
                    }
                    return;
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
            Input::Remote(epoch, prompts) => {
                if epoch != self.conn_epoch {
                    return;
                }
                self.spawn(async move {
                    sleep(Duration::from_secs(4)).await;
                    Input::PollRemote(epoch)
                });
                let Some(mut prompts) = prompts else { return };
                // Forget an answer once the gateway stopped listing it.
                self.answered.retain(|id| prompts.iter().any(|p| p.key() == id));
                prompts.retain(|p| !self.answered.iter().any(|id| id == p.key()));
                if prompts.iter().eq(self.remote.iter().map(Arc::as_ref)) {
                    return;
                }
                self.remote = prompts.into_iter().map(Arc::new).collect();
            }
            Input::Side(epoch, side, again) => {
                if epoch != self.chat_epoch {
                    return;
                }
                let before = (self.view.tasks.clone(), self.view.agents.clone(), self.view.children.clone());
                if let Some(tasks) = side.tasks {
                    self.view.tasks = Arc::new(tasks);
                }
                if let Some(agents) = side.agents {
                    self.children_stale |= agents.len() != self.view.agents.len();
                    self.view.agents = Arc::new(agents);
                }
                if let Some(children) = side.children {
                    self.view.children = Arc::new(children);
                }
                if again {
                    let working = self.transcript.streaming
                        || !self.view.agents.is_empty()
                        || self.view.tasks.iter().any(|task| task.state == agents::RUNNING);
                    let wait = Duration::from_secs(if working { 3 } else { 10 });
                    self.spawn(async move {
                        sleep(wait).await;
                        Input::PollSide(epoch)
                    });
                }
                if before == (self.view.tasks.clone(), self.view.agents.clone(), self.view.children.clone()) {
                    return;
                }
            }
            Input::PollSide(epoch) => {
                if epoch == self.chat_epoch {
                    self.poll_side(true);
                }
                return;
            }
            Input::News(epoch, result) => {
                if epoch != self.conn_epoch {
                    return;
                }
                self.spawn(async move {
                    sleep(Duration::from_secs(4)).await;
                    Input::PollNews(epoch)
                });
                let Some((latest, found, revision)) = result else { return };
                self.news_since = Some(latest);
                self.shares_threads = revision.is_some();
                if let Some(revision) = revision
                    && revision != self.threads_seen
                    && let Some(conn) = self.conn.clone()
                {
                    self.spawn(async move {
                        Input::Threads(epoch, revision, conn.get_json(threads::SHARED).await)
                    });
                }
                if found.is_empty() {
                    return;
                }
                let all = Arc::make_mut(&mut self.view.news);
                for news in found {
                    let number = all.last().map_or(1, |last| last.number + 1);
                    all.push(News { number, ..news });
                }
                let extra = all.len().saturating_sub(10);
                all.drain(..extra);
                // Threads work in chats that are not open.
                self.refresh_sessions();
            }
            Input::PollNews(epoch) => {
                if epoch == self.conn_epoch {
                    self.poll_news();
                }
                return;
            }
            Input::PollRemote(epoch) => {
                if epoch == self.conn_epoch {
                    self.poll_remote();
                }
                return;
            }
            Input::RemoteAnswered(id, result) => {
                if let Err(error) = result {
                    // Let the next poll bring it back if it is still open.
                    self.answered.retain(|known| *known != id);
                    self.view.notice = format!("Hermes did not take the answer: {error}");
                }
            }
            Input::Quotas(epoch, (quotas, pending), tries) => {
                if epoch != self.conn_epoch {
                    return;
                }
                if pending && tries < 5 {
                    self.load_quotas(tries + 1);
                }
                if !quotas.is_empty() || !pending {
                    self.view.quotas = Arc::new(quotas);
                }
            }
            Input::PollConnection(id) => {
                let open = self.view.connection.as_ref().is_some_and(|c| c.id == id && !c.settled);
                if let (true, Some(chat)) = (open, self.chat()) {
                    self.spawn(async move {
                        let owner = json!({ "type": "session", "session_id": chat.live });
                        let params = json!({ "owner": owner, "op_id": id });
                        let result = chat.conn.rpc("connectors.operation.status", params).await;
                        Input::Connection(id, result)
                    });
                }
                return;
            }
            Input::Connection(id, result) => {
                if self.view.connection.as_ref().is_none_or(|c| c.id != id) {
                    return;
                }
                match result {
                    Ok(body) => self.show_connection(&body),
                    Err(error) if error == LOST => {}
                    // The gateway drops an operation once nothing is left to answer.
                    Err(_) => self.view.connection = None,
                }
                self.poll_connection(4);
            }
            Input::ConnectionAnswered(id, done, result) => {
                let Some(card) = self.view.connection.as_mut().filter(|c| c.id == id) else { return };
                match result {
                    // Kept on screen, so it shows what was connected and what was not.
                    Ok(()) if done => Arc::make_mut(card).settled = true,
                    Ok(()) => {}
                    Err(error) => {
                        let gone = ["no open operation", "no such operation", "not found", "expired"];
                        if gone.iter().any(|part| error.to_lowercase().contains(part)) {
                            self.view.connection = None;
                        } else {
                            self.view.notice = format!("Hermes did not take the answer: {error}");
                        }
                    }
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
                let again = self.view.phase == Phase::Reconnecting || self.view.saved;
                if again && !refused.iter().any(|r| error.contains(r)) {
                    self.retry(error);
                } else {
                    self.view.phase = Phase::SignedOut;
                    self.view.saved = false;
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
        crate::report::note("connection", &format!("ready, Hermes {}", self.view.version));
        let away = self.lost_at.take().map(|at| at.elapsed().as_secs());
        if std::mem::take(&mut self.restarted) {
            let detail =
                away.map(|seconds| format!("Back after {seconds} s. A turn that was running was stopped."));
            let text = format!("Gateway restarted, Hermes {} is online", self.view.version);
            self.alert("gateway.restart", SUCCESS, &text, &detail.unwrap_or_default(), Some(BRIEF));
        }
        if !ready.profiles.iter().any(|p| p.name == self.view.profile) {
            let home = ready.profiles.iter().find(|p| p.name == "default").unwrap_or(&ready.profiles[0]);
            self.view.profile = home.name.clone();
        }
        self.view.profiles = Arc::new(ready.profiles);
        self.load_pet();
        for name in self.view.profiles.iter().map(|p| p.name.clone()) {
            if let (Some(conn), false) = (self.conn.clone(), self.view.avatars.contains_key(&name)) {
                let tx = self.tx.clone();
                tokio::spawn(async move {
                    if let Some(picture) = avatar(&conn, &name).await {
                        let _ = tx.send(Input::Avatar(name, picture));
                    }
                });
            }
        }
        match self.live.as_mut().map(|l| std::mem::take(&mut l.stored)) {
            Some(id) => {
                // The old subscription died with its socket.
                self.live = None;
                self.open(id, true);
            }
            None if self.transcript.messages.is_empty() => {
                self.new_chat();
                self.load_reasoning();
                self.send_again();
            }
            None => {
                self.send_again();
            }
        }
        // The split pane's subscription died with the old socket too; attach it again.
        self.attach_split_again();
        self.poll_queue();
        self.poll_remote();
        self.poll_news();
        self.refresh_sessions();
        self.visit();
    }

    fn adopt_place(&mut self, info: &Value) {
        if let Some(place) = Place::from_info(info) {
            self.view.place = place;
        }
    }

    /// A `session.updated` push: a model or reasoning mutation landed, was deferred, or grew into a
    /// confirmation ask (the deferred pick at its turn boundary). The committed model always paints
    /// back; a `confirmation_required` ask becomes the same Switch anyway/Cancel card as a direct RPC.
    fn session_updated(&mut self, payload: &Value) {
        let status = payload["status"].as_str().unwrap_or("");
        if status == "confirmation_required" {
            let message = string(payload, "confirm_message");
            let token = string(payload, "confirm");
            let asked = &payload["payload"];
            let target = |direct: &str, field: &str, fallback: &str| {
                [string(payload, direct), string(asked, field)]
                    .into_iter()
                    .find(|v| !v.is_empty())
                    .unwrap_or_else(|| fallback.to_string())
            };
            let model = target("target_model", "model", "");
            let provider = target("target_provider", "provider", &self.view.provider);
            if !token.is_empty() && !model.is_empty() {
                self.view.model_confirm = if message.is_empty() {
                    "This model needs confirmation on Hermes.".into()
                } else {
                    message.into()
                };
                self.model_pick = Some(ModelPick { model, provider, confirm: token });
            }
            if let Some(model) = payload["committed_model"].as_str().filter(|m| !m.is_empty()) {
                self.view.model = model.to_string();
            }
            if let Some(provider) = payload["committed_provider"].as_str().filter(|p| !p.is_empty()) {
                self.view.provider = provider.to_string();
            }
        } else if matches!(status, "refused" | "failed") {
            // The deferred pick could not resolve: the committed model is the old one again.
            if let Some(model) = payload["model"].as_str().filter(|m| !m.is_empty()) {
                self.view.model = model.to_string();
            }
            if let Some(provider) = payload["provider"].as_str().filter(|p| !p.is_empty()) {
                self.view.provider = provider.to_string();
            }
            let reason = ["detail", "message", "reason"]
                .iter()
                .map(|key| string(payload, key))
                .find(|value| !value.is_empty())
                .unwrap_or_else(|| "Hermes did not change the model.".into());
            self.view.notice = format!("Could not change the model: {reason}");
        }
    }

    fn attach(&mut self, body: &Value) {
        self.adopt_place(&body["info"]);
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
        if body["pending_connection"].is_object() {
            self.show_connection(&body["pending_connection"]);
        }
        if let Some(generation) = body["execution_generation"].as_i64() {
            self.generation = generation;
        }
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
                self.lost_at.get_or_insert_with(Instant::now);
                self.remote.clear();
                self.view.prompt = None;
                self.transcript.settle();
                if let Some(split) = self.split.as_mut() {
                    split.live.subscription.clear();
                    split.transcript.settle();
                }
                self.retry(reason);
            }
            SocketEvent::Request { id, method, params } => match request_prompt(&id, &method, &params) {
                Some(prompt) => self.view.prompt = Some(Arc::new(prompt)),
                None => {
                    if let Some(conn) = &self.conn {
                        conn.respond_error(id, &format!("Icyteru does not answer {method}."));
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
        let for_split = !active
            && self
                .split
                .as_ref()
                .is_some_and(|s| !session.is_empty() && (s.live.live == session || s.live.stored == session));
        if for_split {
            if let Some(split) = self.split.as_mut() {
                match kind {
                    "session.info" => {
                        if let Some(running) = payload["running"].as_bool() {
                            if running {
                                split.transcript.streaming = true;
                            } else {
                                split.transcript.settle();
                            }
                        }
                    }
                    "session.title" => {
                        let title = string(payload, "title");
                        if !title.is_empty() {
                            split.title = title;
                        }
                    }
                    _ => {
                        split.transcript.apply(kind, payload);
                    }
                }
                return;
            }
        }
        if let (true, Some(generation)) = (active, generation) {
            self.generation = generation;
        }
        match kind {
            "gateway.ready" => {
                let boot = payload["replay_epoch"].as_str().unwrap_or("");
                if !boot.is_empty() && boot != self.boot {
                    self.restarted = !self.boot.is_empty();
                    self.boot = boot.into();
                }
            }
            "notification.show" => {
                let level = match payload["level"].as_str().unwrap_or("") {
                    "warn" | "warning" => WARN,
                    "error" => ERROR,
                    "success" => SUCCESS,
                    _ => INFO,
                };
                let stay = match (payload["kind"].as_str(), payload["ttl_ms"].as_u64()) {
                    (Some("sticky"), _) => None,
                    (_, Some(ms)) => Some(Duration::from_millis(ms.clamp(3_000, 60_000))),
                    _ => Some(BRIEF),
                };
                let key = first_text(payload, &["key", "id"]);
                self.alert(&key, level, &string(payload, "text"), &string(payload, "detail"), stay);
            }
            "notification.clear" => {
                let key = string(payload, "key");
                if !key.is_empty() {
                    let alerts = Arc::make_mut(&mut self.view.alerts);
                    alerts.iter_mut().filter(|a| a.key == key).for_each(|a| a.gone = true);
                }
            }
            // Also from another app, or the command line.
            "pet.changed" => return self.load_pet(),
            // Work in another chat must not take over the panel.
            "preview.open" if active => {
                let place = string(payload, "url").trim().to_string();
                if !place.is_empty() {
                    let number = self.view.shown.as_ref().map_or(1, |shown| shown.number + 1);
                    let label = string(payload, "label");
                    self.view.shown = Some(Arc::new(Shown { number, place, label }));
                }
            }
            "notice" => self.alert("", INFO, &string(payload, "message"), "", Some(BRIEF)),
            "review.summary" if active => {
                let text = string(payload, "text");
                // "💾 Self-improvement review: …": the row names it already.
                let text = text.split_once("review:").map_or(text.as_str(), |(_, rest)| rest).trim();
                if !text.is_empty() {
                    self.reviews.entry(self.key()).or_default().push((now(), text.into()));
                }
            }
            "session.updated" if active => self.session_updated(payload),
            "approval.request" | "clarify.request" => {
                if let Some(prompt) = control_prompt(kind, session, generation, payload) {
                    self.view.prompt = Some(Arc::new(prompt));
                }
            }
            "approval.settled" | "clarify.settled" => {
                let settled = payload["prompt_id"].as_str().unwrap_or("");
                let same = self.view.prompt.as_ref().is_some_and(|p| match &p.reply {
                    Reply::Control { prompt, .. } | Reply::Test(prompt) => {
                        settled.is_empty() || prompt == settled
                    }
                    _ => settled.is_empty(),
                });
                if !settled.is_empty() {
                    self.remote.retain(|p| p.key() != settled);
                    self.answered.push(settled.to_string());
                }
                if same {
                    self.view.prompt = None;
                }
            }
            "connection.request" | "connection.update" if active || session.is_empty() => {
                self.show_connection(payload);
            }
            "session.info" => {
                if active {
                    self.adopt_place(payload);
                    // The gateway repaints model and provider on the committed policy.
                    if let Some(model) = payload["model"].as_str().filter(|m| !m.is_empty()) {
                        self.view.model = model.to_string();
                    }
                    if let Some(provider) = payload["provider"].as_str().filter(|p| !p.is_empty()) {
                        self.view.provider = provider.to_string();
                    }
                }
                let Some(running) = payload["running"].as_bool() else { return };
                if active {
                    if running {
                        self.transcript.streaming = true;
                    } else {
                        self.transcript.settle();
                        self.admission.clear();
                        self.land_steers(true);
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
            "session.usage" if active => self.view.usage.take(&payload["usage"]),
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
                // Show at once what a call started or ended.
                let name = payload["name"].as_str().unwrap_or("");
                let finished = kind == "tool.complete"
                    && (is_delegate(name) || matches!(name, "terminal" | "process_manage"));
                if finished || matches!(kind, "subagent.start" | "subagent.complete") {
                    self.children_stale |= finished && is_delegate(name) || kind == "subagent.complete";
                    self.poll_side(false);
                }
                // Whatever comes after the calls ended was written with the steer read.
                let more = kind.starts_with("message.")
                    || kind.starts_with("reasoning.")
                    || matches!(kind, "thinking.delta" | "tool.start" | "tool.generating");
                if more {
                    self.land_steers(false);
                }
                let length = |t: &crate::transcript::Transcript| {
                    let last = t.messages.last();
                    last.map_or(0, |m| m.text.len() + m.thoughts.iter().map(|t| t.text.len()).sum::<usize>())
                };
                let before = length(&self.transcript);
                let applied = self.transcript.apply(kind, payload);
                if kind.ends_with(".delta") {
                    // A delta may also repeat what is there already.
                    let grown = length(&self.transcript).saturating_sub(before);
                    let chars = payload["text"].as_str().map_or(0, |text| text.chars().count()).min(grown);
                    if chars > 0 {
                        self.view.usage.pace = self.pace.note(std::time::Instant::now(), chars);
                    }
                } else if kind == "tool.start" || kind == "message.complete" {
                    self.pace.clear();
                    self.view.usage.pace = None;
                }
                let busy = self.transcript.messages.iter().flat_map(|m| &m.tools).any(|tool| tool.running);
                if kind == "tool.start" && self.transcript.may_hide_preamble() {
                    self.look_for_preamble(1);
                }
                if kind == "tool.complete" && !busy {
                    let chat = self.key();
                    self.steers.iter_mut().filter(|s| s.chat == chat).for_each(|s| s.read = true);
                }
                if applied && kind == "message.complete" {
                    // Too late to be read, so Hermes makes it the next turn.
                    self.land_steers(true);
                    self.load_usage();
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

#[cfg(test)]
mod tests {
    use serde_json::Value;

    /// The gateway sends what is newer than the time it gets back, so a time
    /// that comes back lower repeats its news with every look.
    #[test]
    fn times_go_back_to_the_gateway_as_they_came() {
        for text in ["1798387325.3828201", "1798384601.0729547", "1798386900.6616359"] {
            let row: Value = serde_json::from_str(&format!("{{\"at\":{text}}}")).unwrap();
            assert_eq!(row["at"].as_f64().unwrap().to_string(), text);
        }
    }
}
