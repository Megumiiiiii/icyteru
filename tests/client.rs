//! Drives the real client against `mock_gateway.py`. Needs Python with aiohttp,
//! so it only runs when ICYTERU_MOCK names the interpreter.

use std::{
    process::{Child, Command as Process},
    time::Duration,
};

use icyteru_native::{
    client::{self, Change, Command, Phase, View},
    gateway::Credentials,
    ops::{Attachment, Draft, SessionRef},
    transcript::Role,
};
use tokio::sync::{mpsc, watch};

struct Mock(Child);

impl Drop for Mock {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Harness {
    commands: mpsc::UnboundedSender<Command>,
    views: watch::Receiver<View>,
}

impl Harness {
    fn send(&self, command: Command) {
        self.commands.send(command).unwrap();
    }

    async fn until(&mut self, what: &str, check: impl Fn(&View) -> bool) -> View {
        let wait = async { self.views.wait_for(|view| check(view)).await.unwrap().clone() };
        let found = tokio::time::timeout(Duration::from_secs(15), wait).await;
        found.unwrap_or_else(|_| {
            let view = self.views.borrow();
            let (phase, notice, tail) = (view.phase, &view.notice, view.messages.last());
            panic!("never saw: {what} (phase {phase:?}, notice {notice:?}, {tail:#?})")
        })
    }
}

fn last(view: &View) -> &str {
    view.messages.last().map(|m| m.text.as_str()).unwrap_or("")
}

/// Start the mock and a client; `None` when no Python is configured.
async fn start() -> Option<(Mock, Harness, impl Fn(&str) -> Credentials)> {
    let Ok(python) = std::env::var("ICYTERU_MOCK") else {
        eprintln!("skipped: set ICYTERU_MOCK to a Python with aiohttp");
        return None;
    };
    // Below the ports systems hand out by themselves, so nothing else takes it first.
    static NEXT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
    let offset = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let port = 21_000 + (std::process::id() % 200) as u16 * 50 + offset;
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mock_gateway.py");
    let mock = Mock(Process::new(python).arg(script).arg(port.to_string()).spawn().unwrap());
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let (commands, receiver) = mpsc::unbounded_channel();
    let (view_tx, views) = watch::channel(View::default());
    tokio::spawn(client::run(receiver, move |view| {
        let _ = view_tx.send(view);
    }));
    let app = Harness { commands, views };
    let creds = move |password: &str| Credentials {
        url: format!("http://127.0.0.1:{port}"),
        username: "demo".into(),
        password: password.into(),
        token: String::new(),
    };
    Some((mock, app, creds))
}

fn users<'a>(view: &'a View, text: &str) -> usize {
    view.messages.iter().filter(|m| m.role == Role::User && m.text == text).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_whole_session_works() {
    let Some((_mock, mut app, creds)) = start().await else { return };

    app.send(Command::Connect { creds: creds("wrong"), profile: String::new(), saved: false });
    app.until("refused login", |v| v.phase == Phase::SignedOut && v.notice.contains("refused")).await;

    app.send(Command::Connect { creds: creds("smoke"), profile: String::new(), saved: false });
    let view = app.until("session list", |v| v.phase == Phase::Ready && v.sessions.len() == 83).await;
    assert_eq!(view.profile, "default");
    assert_eq!(view.profiles.iter().find(|p| p.name == "default").unwrap().label, "Ineffa");

    app.send(Command::Open("long".into()));
    let view = app.until("history", |v| v.active == "long" && !v.messages.is_empty()).await;
    assert!(view.has_more && !view.streaming);
    let shown = view.messages.len();
    app.send(Command::LoadEarlier);
    let view = app.until("earlier page", |v| v.messages.len() > shown).await;
    assert!(last(&view).starts_with("Jawaban 149"));

    app.send(Command::NewChat);
    app.until("empty chat", |v| v.active.is_empty() && v.messages.is_empty()).await;
    app.send(Command::Send("halo".into()));
    app.until("running tool", |v| v.messages.last().is_some_and(|m| m.tools.iter().any(|t| t.running))).await;
    app.until("partial text", |v| v.streaming && last(v).starts_with("## Hasil")).await;
    let view = app.until("finished reply", |v| !v.streaming && last(v).contains("Kartu demo")).await;
    assert_eq!(view.messages.len(), 2, "{:#?}", view.messages);
    assert!(
        last(&view).contains("(づ￣ ³￣)づ♡ ini `kode` dan [tautan](https://example.com) 💖\n\n| Bagian")
    );

    app.send(Command::Send("approve".into()));
    let view = app.until("approval", |v| v.prompt.is_some()).await;
    let prompt = view.prompt.unwrap();
    assert_eq!(prompt.choices, ["once", "session", "deny"]);
    app.send(Command::Answer(prompt, vec!["session".into()]));
    app.until("approved", |v| !v.streaming && v.prompt.is_none() && last(v) == "Pilihan: session").await;

    for (reason, answer) in
        [("terlalu berbahaya", "Pilihan: deny (terlalu berbahaya)"), ("", "Pilihan: deny")]
    {
        app.send(Command::Send("approve".into()));
        let view = app.until("approval again", |v| v.prompt.is_some()).await;
        let prompt = view.prompt.unwrap();
        assert!(prompt.takes_reason() && !prompt.is_remote());
        app.send(Command::Answer(prompt, vec!["deny".into(), reason.into()]));
        app.until("denied", |v| !v.streaming && v.prompt.is_none() && last(v) == answer).await;
    }

    app.send(Command::Send("clarify".into()));
    let asked = |v: &View| v.prompt.as_ref().is_some_and(|p| p.questions[0].choices.len() == 2);
    let view = app.until("question", asked).await;
    app.send(Command::Answer(view.prompt.unwrap(), vec!["Melati".into()]));
    app.until("answered", |v| !v.streaming && last(v).contains(r#""q1": "Melati""#)).await;

    app.send(Command::Send("drop".into()));
    app.until("lost connection", |v| v.phase == Phase::Reconnecting).await;
    let view =
        app.until("recovered reply", |v| v.phase == Phase::Ready && last(v).contains("Kartu demo")).await;
    let asked = view.messages.iter().filter(|m| m.role == Role::User && m.text == "drop").count();
    assert_eq!(asked, 1, "a reconnect must not repeat the prompt");

    app.send(Command::SelectProfile("rin".into()));
    app.until("other profile", |v| v.profile == "rin" && v.active.is_empty() && v.sessions.is_empty()).await;
    app.send(Command::Disconnect);
    app.until("signed out", |v| v.phase == Phase::SignedOut && v.profiles.is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn composing_never_loses_or_repeats_a_message() {
    let Some((_mock, mut app, creds)) = start().await else { return };

    // Offline: the draft comes back.
    app.send(Command::Send("terlalu cepat".into()));
    let view = app.until("returned draft", |v| !v.restore.is_empty()).await;
    assert_eq!(view.restore[0].2.text, "terlalu cepat");

    app.send(Command::Connect { creds: creds("smoke"), profile: String::new(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready && v.global_reasoning == "medium").await;

    // Attachments, in a chat that does not exist yet.
    let file = |name: &str, mime: &str| Attachment {
        name: name.into(),
        mime: mime.into(),
        bytes: std::sync::Arc::new(b"isi".to_vec()),
    };
    let files = vec![file("a.png", "image/png"), file("b.txt", "text/plain")];
    app.send(Command::Send(Draft { text: "lihat ini".into(), files, ..Draft::default() }));
    let view = app.until("reply", |v| !v.streaming && last(v).contains("Kartu demo")).await;
    assert_eq!(view.messages[0].text, "lihat ini");
    let names: Vec<_> = view.messages[0].media.iter().map(|m| (m.name.as_str(), m.image)).collect();
    assert_eq!(names, [("a.png", true), ("b.txt", false)]);
    let (done, fetched) = std::sync::mpsc::channel();
    app.send(Command::Fetch("/w/kotak.png".into(), Box::new(move |result| done.send(result).unwrap())));
    let bytes = tokio::task::spawn_blocking(move || fetched.recv().unwrap()).await.unwrap().unwrap();
    assert!(bytes.starts_with(b"\x89PNG"));

    // Queue, edit, remove, then steer a queued one into the running turn.
    app.send(Command::Send("slow".into()));
    app.until("busy", |v| v.streaming && v.messages.last().is_some_and(|m| !m.tools.is_empty())).await;
    for text in ["satu", "dua", "tiga"] {
        app.send(Command::Queue(text.into()));
        app.until("queued", |v| v.queued.iter().any(|q| q.text == text)).await;
    }
    let id = |v: &View, text: &str| v.queued.iter().find(|q| q.text == text).unwrap().id.clone();
    let view = app.until("three", |v| v.queued.len() == 3).await;
    app.send(Command::RemoveQueued(id(&view, "satu")));
    app.send(Command::EditQueued(id(&view, "dua"), "dua baru".into()));
    let view = app.until("edited", |v| v.queued.len() == 2 && v.queued[1].text == "dua baru").await;
    app.send(Command::SendQueuedNow(id(&view, "tiga")));
    app.until("steered from the queue", |v| v.messages.iter().any(|m| m.text == "Diarahkan: tiga")).await;
    let view = app
        .until("queue drained", |v| v.queued.is_empty() && !v.streaming && last(v).contains("Kartu demo"))
        .await;
    assert!(!view.messages.iter().any(|m| m.text == "satu"));

    // A queue belongs to its chat: hidden elsewhere, back on return, drained while away.
    let home = view.active.clone();
    app.send(Command::Send("slow".into()));
    app.until("busy at home", |v| {
        v.streaming && v.messages.last().is_some_and(|m| m.tools.iter().any(|t| t.running))
    })
    .await;
    app.send(Command::Queue("nanti".into()));
    app.until("queued at home", |v| v.queued.len() == 1).await;
    app.send(Command::Open("long".into()));
    let view = app.until("other chat", |v| v.active == "long" && !v.messages.is_empty()).await;
    assert!(view.queued.is_empty());
    app.send(Command::Open(home.clone()));
    app.until("queue is back", |v| v.active == home && v.streaming && v.queued.len() == 1).await;
    app.send(Command::Steer("lanjut".into()));
    app.until("drained at home", |v| v.queued.is_empty() && !v.streaming && last(v).contains("Kartu demo"))
        .await;

    // Steer a running turn; with none running the words become a new turn.
    app.send(Command::Send("slow".into()));
    app.until("busy again", |v| {
        v.streaming && v.messages.last().is_some_and(|m| m.tools.iter().any(|t| t.running))
    })
    .await;
    app.send(Command::Send("/steer belok kiri".into()));
    app.until("steered", |v| !v.streaming && last(v) == "Diarahkan: belok kiri").await;
    app.send(Command::Steer("sudah selesai".into()));
    let view = app.until("sent instead", |v| !v.streaming && last(v).contains("Kartu demo")).await;
    assert_eq!(users(&view, "sudah selesai"), 1);

    // Replace the running turn.
    app.send(Command::Send("slow".into()));
    app.until("busy once more", |v| {
        v.streaming && v.messages.last().is_some_and(|m| m.tools.iter().any(|t| t.running))
    })
    .await;
    app.send(Command::InterruptAndSend("clarify".into()));
    app.until("question", |v| v.prompt.is_some()).await;
    // Typing under a question answers it.
    app.send(Command::Send("Kamboja".into()));
    app.until("typed answer", |v| !v.streaming && last(v).contains(r#""q1": "Kamboja""#)).await;

    // The socket dies before the prompt is confirmed: sent again, run once.
    app.send(Command::Send("lose".into()));
    app.until("lost", |v| v.phase == Phase::Reconnecting).await;
    let view = app.until("sent after reconnecting", |v| !v.streaming && last(v).contains("Kartu demo")).await;
    assert!(!view.messages.iter().any(|m| m.text.contains("dobel")));
}

#[tokio::test(flavor = "multi_thread")]
async fn chat_controls_work() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: String::new(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready && !v.sessions.is_empty()).await;
    app.send(Command::Open("short".into()));
    app.until("history", |v| v.active == "short" && !v.messages.is_empty() && !v.global_reasoning.is_empty())
        .await;

    app.send(Command::LoadModels);
    let view = app.until("models", |v| v.models.len() == 4).await;
    let current: Vec<_> = view.models.iter().filter(|m| m.is_current(&view.model, &view.provider)).collect();
    assert_eq!(current.len(), 1);
    app.send(Command::SetReasoning("high".into()));
    app.until("effort", |v| v.reasoning == "high").await;
    app.send(Command::SetModel { model: "mahal".into(), provider: "anthropic".into() });
    let view = app.until("guard", |v| v.model_confirm == "Model ini mahal.").await;
    assert_ne!(view.model, "mahal");
    app.send(Command::ConfirmModel(true));
    let view = app.until("switched", |v| v.model == "mahal" && v.provider == "anthropic").await;
    assert_eq!(view.reasoning, "high");
    // A pick the gateway deferred only tells us the next message uses it; the boundary then asks
    // for confirmation as a session.updated event, which paints the committed model back.
    app.send(Command::SetModel { model: "wait".into(), provider: "anthropic".into() });
    let view = app.until("deferred notice", |v| v.notice.contains("next message")).await;
    assert_eq!(view.model, "wait");
    let view = app.until("deferred ask", |v| v.model_confirm == "Model ini menunggu.").await;
    assert_eq!(view.model, "mahal");
    app.send(Command::ConfirmModel(true));
    app.until("deferred switched", |v| v.model == "wait" && v.provider == "anthropic").await;

    assert_eq!((view.place.name.as_str(), view.place.project.as_str()), ("repo-lepas", ""));
    app.send(Command::LoadProjects);
    let view = app.until("projects", |v| v.projects.is_some()).await;
    let names: Vec<_> = view.projects.unwrap().iter().map(|p| p.name.clone()).collect();
    assert_eq!(names, ["evmlp", "kirame"]);
    app.send(Command::SetProject("/home/u/evmlp".into()));
    let view = app.until("moved", |v| v.place.name == "evmlp").await;
    assert_eq!((view.place.project.as_str(), view.place.branch.as_str()), ("/home/u/evmlp", "main"));

    app.send(Command::Send("/status now".into()));
    app.until("command output", |v| v.notice == "ran status now").await;
    app.send(Command::Send("vault".into()));
    let view = app.until("login card", |v| v.prompt.is_some()).await;
    let prompt = view.prompt.unwrap();
    assert_eq!(prompt.kind, client::PromptKind::Login);
    app.send(Command::Answer(prompt, vec!["megumi".into(), "rahasia".into()]));
    app.until("saved", |v| !v.streaming && last(v) == "Tersimpan: megumi (7 huruf)").await;

    app.send(Command::Send("/compress".into()));
    app.until("compressing", |v| v.compress.is_some()).await;
    let view = app.until("compressed", |v| last(v) == "Ringkasan obrolan").await;
    assert_eq!(view.messages.len(), 1);
    assert_eq!(view.compress.unwrap().message, "compressed 40 -> 1 messages");
}

#[tokio::test(flavor = "multi_thread")]
async fn other_chats_and_connections_are_answered() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: String::new(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;

    // A mentioned chat goes out as a reference.
    let chat = SessionRef { id: "long".into(), title: "Obrolan long".into(), profile: "default".into() };
    app.send(Command::Send(Draft { text: "remote".into(), ..Draft::default() }));
    let view = app.until("remote approval", |v| v.prompt.as_ref().is_some_and(|p| p.is_remote())).await;
    let prompt = view.prompt.unwrap();
    assert_eq!(prompt.choices, ["once", "session", "deny"]);
    assert_eq!(prompt.title, "Approval needed in a Telegram chat");
    assert!(prompt.body.contains("rm -rf /tmp/♡"));
    app.send(Command::Answer(prompt.clone(), vec!["once".into(), String::new()]));
    let view = app.until("remote question", |v| v.prompt.as_ref().is_some_and(|p| **p != *prompt)).await;
    // Answering the approval again must not land on the question that took its place.
    app.send(Command::Answer(prompt, vec!["deny".into()]));
    let view_after = app.until("refused repeat", |v| v.notice.contains("no longer open")).await;
    assert_eq!(view_after.prompt, view.prompt);
    app.send(Command::Answer(view.prompt.unwrap(), vec!["Biru".into()]));
    app.until("nothing waiting", |v| v.prompt.is_none()).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    app.until("still nothing waiting", |v| v.prompt.is_none()).await;
    let log: Vec<String> =
        reqwest::get(format!("{}/log", creds("").url)).await.unwrap().json().await.unwrap();
    let answered: Vec<_> = log.iter().filter(|l| l.contains(' ')).collect();
    assert_eq!(answered, ["approval once", "clarify 2"]);

    app.send(Command::Send(Draft { text: "cek".into(), refs: vec![chat], ..Draft::default() }));
    app.until("mention sent", |v| {
        !v.streaming && users(v, "@session:default/long\n\ncek") == 1 && last(v).contains("Kartu demo")
    })
    .await;

    app.send(Command::Send("connect".into()));
    let view = app.until("card", |v| v.connection.as_ref().is_some_and(|c| c.waiting() == 2)).await;
    let id = view.connection.unwrap().id.clone();
    let env = serde_json::json!({ "API_KEY": "kunci" }).as_object().unwrap().clone();
    app.send(Command::Connection { id: id.clone(), target: Some(("cuaca".into(), true, env)) });
    app.until("one saved", |v| v.connection.as_ref().is_some_and(|c| c.waiting() == 1)).await;
    app.send(Command::Connection {
        id: id.clone(),
        target: Some(("gmail".into(), false, Default::default())),
    });
    app.until("one skipped", |v| v.connection.as_ref().is_some_and(|c| c.waiting() == 0)).await;
    app.send(Command::Connection { id, target: None });
    app.until("continued", |v| {
        last(v) == "Koneksi: skipped, connected" && v.connection.as_ref().is_some_and(|c| c.settled)
    })
    .await;

    app.send(Command::LoadModels);
    let view = app.until("quota", |v| !v.quotas.is_empty()).await;
    assert_eq!((view.quotas[0].provider.as_str(), view.quotas[0].remaining), ("opencode-go", 73));

    app.send(Command::TestApproval);
    let view = app.until("test approval", |v| v.prompt.is_some()).await;
    app.send(Command::Answer(view.prompt.unwrap(), vec!["once".into()]));
    app.until("test answered", |v| v.prompt.is_none()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_chat_starts_in_the_chosen_project() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: String::new(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    app.send(Command::NewChat);
    app.send(Command::LoadProjects);
    app.until("projects", |v| v.projects.is_some()).await;
    app.send(Command::SetProject("/home/u/kirame".into()));
    app.until("chosen", |v| v.active.is_empty() && v.place.name == "kirame").await;
    app.send(Command::SetReasoning("high".into()));
    // The branch comes from the gateway, so the chat was really made there.
    app.until("created", |v| !v.active.is_empty() && v.place.name == "kirame" && v.place.branch == "main")
        .await;
    app.send(Command::NewChat);
    app.until("the next one too", |v| v.active.is_empty() && v.place.name == "kirame").await;
    app.send(Command::SetProject(String::new()));
    let view = app.until("none", |v| v.place == client::Place::default()).await;

    let known = view.projects.unwrap();
    assert_eq!(client::suggest_folder(&known, " Bot Baru! v2 "), "/home/u/bot-baru-v2");
    assert_eq!(client::suggest_folder(&[], "Bot"), "~/bot");
    assert_eq!(client::suggest_folder(&known, " !"), "");
    let make = |name: &str, folder: &str| Command::MakeProject { name: name.into(), folder: folder.into() };
    app.send(make("Dobel", "/home/u/evmlp"));
    let view = app.until("refused", |v| !v.making.error.is_empty()).await;
    assert_eq!(view.making.error, "That folder already belongs to a project.");
    app.send(make("Root", "/root/x"));
    app.until("no folder", |v| v.making.error.contains("not writable")).await;
    app.send(make("Bot Baru", "/home/u/bot-baru"));
    let view = app.until("made", |v| v.making.done == 1 && v.place.name == "Bot Baru").await;
    assert!(view.active.is_empty() && view.making.error.is_empty() && !view.making.busy);
    app.send(Command::SetReasoning("high".into()));
    app.until("started there", |v| {
        !v.active.is_empty() && v.place.name == "Bot Baru" && v.place.branch == "main"
    })
    .await;
    // Still without a message, but the chat exists now and has to be moved.
    app.send(Command::SetProject("/home/u/kirame".into()));
    let view = app.until("moved before the first message", |v| v.place.name == "kirame").await;
    assert_eq!(view.notice, "");
}

#[tokio::test(flavor = "multi_thread")]
async fn news_of_other_chats_arrives_and_can_be_opened() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    let creds = creds("smoke");
    let happen = |what: serde_json::Value| {
        let post = reqwest::Client::new().post(format!("{}/happen", creds.url));
        post.header("Cookie", "hermes_session_at=smoke").json(&what).send()
    };
    // Asked for before there is a connection, like a click that starts the app.
    app.send(Command::Visit { session: "short".into(), profile: "default".into() });
    app.send(Command::Connect { creds: creds.clone(), profile: String::new(), saved: false });
    app.until("visited", |v| v.active == "short").await;
    // Long enough for the first look, which only learns the time.
    tokio::time::sleep(Duration::from_secs(1)).await;
    happen(serde_json::json!([
        ["anak", "reply", "Subagent selesai"],
        ["short", "reply", "Satu"],
        ["short", "reply", "Dua"],
        ["rin1", "approval", "rm -rf build"],
        ["hilang", "reply", "Tanpa chat"],
    ]))
    .await
    .unwrap();
    let view = app.until("news", |v| !v.news.is_empty()).await;
    let news: Vec<_> = view
        .news
        .iter()
        .map(|n| (n.number, n.session.as_str(), n.profile.as_str(), n.title.as_str(), n.body.as_str()))
        .collect();
    assert_eq!(
        news,
        [
            (1, "short", "default", "Obrolan short", "Dua"),
            (2, "rin1", "rin", "Approval needed: Chat Rin", "rm -rf build"),
            (3, "", "", "Icyteru", "Tanpa chat"),
        ]
    );
    app.send(Command::Visit { session: "rin1".into(), profile: "rin".into() });
    app.until("the other agent", |v| v.profile == "rin").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn work_beside_the_turn_is_followed() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: String::new(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    app.send(Command::Send(Draft { text: "team".into(), ..Draft::default() }));
    let view = app.until("a subagent", |v| !v.agents.is_empty() && !v.children.is_empty()).await;
    assert_eq!((view.agents[0].id.as_str(), view.agents[0].tools, view.agents[0].running), ("sa-0", 4, true));
    let view = app.until("background commands", |v| v.tasks.len() == 3).await;
    assert_eq!(view.tasks[1].note, "Failed, exit code 1");

    // Its work can be read without leaving this chat.
    let (tx, rx) = std::sync::mpsc::channel();
    app.send(Command::ReadChat("short".into(), Box::new(move |rows| drop(tx.send(rows)))));
    let rows = tokio::task::spawn_blocking(move || rx.recv_timeout(Duration::from_secs(10))).await.unwrap();
    assert!(!rows.unwrap().unwrap().is_empty());

    app.until("the reply", |v| !v.streaming && last(v).contains("youtube")).await;
    app.send(Command::NewChat);
    let view = app.until("an empty chat", |v| v.messages.is_empty()).await;
    assert!(view.tasks.is_empty() && view.agents.is_empty() && view.children.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_message_returns_to_its_own_chat() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: String::new(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    app.send(Command::Open("short".into()));
    let view = app.until("a chat", |v| v.active == "short" && !v.loading).await;
    let home = view.key();

    app.send(Command::Send("lose".into()));
    app.until("lost", |v| v.phase == Phase::Reconnecting).await;
    app.send(Command::NewChat);
    let view = app.until("returned", |v| v.phase == Phase::Ready && !v.restore.is_empty()).await;
    let (_, chat, draft) = &view.restore[0];
    assert_eq!((chat, draft.text.as_str()), (&home, "lose"));
    assert!(view.active.is_empty() && view.messages.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_steer_waits_until_it_is_read() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: String::new(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    let texts = |v: &View| v.messages.iter().map(|m| m.text.clone()).collect::<Vec<_>>();

    // Read once the running call ends: it stands between the call and the answer to it.
    app.send(Command::Send("slow".into()));
    app.until("busy", |v| v.messages.iter().any(|m| !m.tools.is_empty())).await;
    app.send(Command::Steer("belok".into()));
    app.until("waiting", |v| v.steers == ["belok"]).await;
    let view = app.until("read", |v| !v.streaming && last(v) == "Diarahkan: belok").await;
    assert!(view.steers.is_empty());
    assert_eq!(texts(&view), ["slow", "", "belok", "Diarahkan: belok"]);

    // The events never say that all calls ended, but the stored rows show it was read.
    app.send(Command::Send("stuck".into()));
    app.until("busy with two", |v| v.messages.last().is_some_and(|m| m.tools.len() == 2)).await;
    app.send(Command::Steer("putar".into()));
    app.until("waiting for the rows", |v| v.steers == ["putar"]).await;
    let view = app.until("found in the rows", |v| v.steers.is_empty()).await;
    assert!(view.streaming && last(&view) == "putar");
    app.until("done", |v| !v.streaming).await;

    // No call ends any more: it becomes the next message.
    app.send(Command::Send("team".into()));
    app.until("calls are over", |v| v.streaming && !v.agents.is_empty()).await;
    app.send(Command::Steer("telat".into()));
    app.until("waiting again", |v| v.steers == ["telat"]).await;
    let view = app.until("next message", |v| v.steers.is_empty()).await;
    assert_eq!(last(&view), "telat");
    // Else the next one waits in line, and the steer goes to a turn that is over.
    app.until("at rest", |v| !v.streaming).await;

    // Stopping drops it at the gateway, so the words come back.
    app.send(Command::Send("team".into()));
    let twice = |v: &View| v.messages.iter().filter(|m| m.text == "team").count() == 2;
    // While a call runs a steer is read at its end, and there is nothing to return.
    let called = |v: &View| {
        let tools = v.messages.last().map(|m| m.tools.iter().map(|t| t.running).collect::<Vec<_>>());
        tools == Some(vec![false, false])
    };
    app.until("busy again", |v| v.streaming && twice(v) && called(v)).await;
    app.send(Command::Steer("batal".into()));
    app.until("waiting to be stopped", |v| v.steers == ["batal"]).await;
    app.send(Command::Stop);
    let view = app.until("returned", |v| !v.restore.is_empty()).await;
    assert!(view.steers.is_empty() && view.restore[0].2.text == "batal");
}

#[tokio::test(flavor = "multi_thread")]
async fn chats_are_listed_pinned_renamed_and_read() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: String::new(), saved: true });
    let view = app.until("the list", |v| !v.sessions.is_empty()).await;
    let has = |v: &View, id: &str| v.sessions.iter().any(|s| s.id == id);
    // Found through the route that leaves scheduled runs out.
    assert!(has(&view, "tua") && !has(&view, "jadwal"));

    app.send(Command::Pin("tua".into(), true));
    app.until("on top", |v| v.sessions[0].id == "tua").await;
    app.send(Command::Rename("tua".into(), "Nama baru".into()));
    app.send(Command::Rename("x3".into(), "sibuk".into()));
    let view = app.until("refused", |v| v.notice.contains("busy")).await;
    assert_eq!(view.sessions[0].title, "Nama baru");
    app.until("the old name", |v| v.sessions.iter().any(|s| s.title == "Sesi lama 3")).await;

    // The page with this chat fails from now on; it stays in the list all the same.
    app.send(Command::Rename("x5".into(), "gagal".into()));
    app.until("stored", |v| v.sessions.iter().any(|s| s.title == "gagal")).await;
    app.send(Command::NewChat);
    app.send(Command::Send("smoke".into()));
    let view = app.until("a fresh list", |v| v.sessions.iter().any(|s| s.id.starts_with("new"))).await;
    assert!(has(&view, "tua"));

    let (tx, rx) = tokio::sync::oneshot::channel();
    app.send(Command::ReadWhole("long".into(), Box::new(move |rows| drop(tx.send(rows)))));
    assert_eq!(rx.await.unwrap().unwrap().len(), 600);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_saved_login_keeps_trying_but_not_when_refused() {
    let Some((mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("salah"), profile: String::new(), saved: true });
    app.until("refused", |v| v.phase == Phase::SignedOut && !v.notice.is_empty()).await;
    drop(mock);
    app.send(Command::Connect { creds: creds("smoke"), profile: String::new(), saved: true });
    app.until("trying again", |v| v.phase == Phase::Connecting && v.saved && !v.notice.is_empty()).await;
    app.send(Command::Disconnect);
    app.until("given up", |v| v.phase == Phase::SignedOut).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_and_the_inbox_are_kept_in_order() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: "default".into(), saved: false });
    let view = app.until("a delivery", |v| v.inbox.iter().any(|i| i.unread)).await;
    assert!(view.profiles.iter().any(|p| p.name == "simpan" && p.hidden));
    // The roster leaves this one out.
    assert!(view.profiles.iter().any(|p| p.name == "rin" && p.model == "refuseless/rin-model"));

    let view = app.until("a picture", |v| !v.avatars.is_empty()).await;
    assert_eq!(view.avatars["default"].dimensions(), (144, 144));

    app.send(Command::PinProfile("rin".into(), true));
    app.until("rin first", |v| v.profiles[0].name == "rin").await;
    app.send(Command::RenameProfile("rin".into(), "Rin-chan".into()));
    app.send(Command::SetAvatar("rin".into(), Some(image::RgbaImage::new(512, 512))));
    let new = |v: &View| v.profiles[0].label == "Rin-chan" && v.avatars.contains_key("rin");
    let view = app.until("a new name and picture", new).await;
    assert_eq!(view.avatars["rin"].dimensions(), (144, 144));
    app.send(Command::SetAvatar("rin".into(), None));
    let view = app.until("no picture", |v| !v.avatars.contains_key("rin")).await;
    assert_eq!((view.profiles[0].label.as_str(), view.notice.as_str()), ("Rin-chan", ""));
    app.send(Command::HideProfile("rin".into(), true));
    app.send(Command::HideProfile("default".into(), true));
    app.until("one must stay", |v| v.notice.contains("at least one")).await;
    app.send(Command::HideProfile("simpan".into(), false));
    app.until("shown again", |v| v.profiles.iter().any(|p| p.name == "simpan" && !p.hidden)).await;

    app.send(Command::Open("jadwal".into()));
    let view = app.until("the report", |v| last(v) == "CI hijau semua.").await;
    assert_eq!(view.title, "Laporan pagi");
    app.send(Command::ReadInbox("jadwal".into(), true));
    app.until("read", |v| v.inbox.iter().all(|i| !i.unread)).await;
    app.send(Command::LoadInbox);
    let view = app.until("schedules", |v| !v.jobs.is_empty()).await;
    assert_eq!(
        view.jobs.iter().map(|j| j.id.as_str()).collect::<Vec<_>>(),
        ["cek", "pagi", "p0", "p1", "p2"]
    );
    assert!(view.jobs[1].failed && !view.jobs[2].active);
    app.send(Command::RunJob("cek".into()));
    let view = app.until("running", |v| v.jobs[0].running).await;
    assert_eq!(view.alerts[0].text, "Started: Cek pm2");
    app.send(Command::NewChat);
    let view = app.until("a new chat", |v| v.active.is_empty()).await;
    assert!(!view.inbox[0].unread);
}

#[tokio::test(flavor = "multi_thread")]
async fn system_news_and_reviews_arrive() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: String::new(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    app.send(Command::Send("kabar".into()));
    let view = app.until("a review", |v| !v.reviews.is_empty()).await;
    assert_eq!(view.reviews[0].1, "Skill 'icyteru-app' updated: native build notes");
    let alert = &view.alerts[0];
    assert!(alert.text.starts_with("Low disk") && alert.detail.contains("state.db") && alert.stay.is_none());
    app.send(Command::Send("pulih".into()));
    app.until("taken back", |v| v.alerts[0].gone).await;

    // A dropped line is no restart, another process is.
    app.send(Command::Send("drop".into()));
    app.until("dropped", |v| v.phase == Phase::Reconnecting).await;
    let view = app.until("back", |v| v.phase == Phase::Ready).await;
    assert_eq!(view.alerts.len(), 1);
    app.until("quiet", |v| !v.streaming && !v.loading).await;
    app.send(Command::Send("restart".into()));
    let view = app.until("restarted", |v| v.phase == Phase::Ready && v.alerts.len() == 2).await;
    assert!(view.alerts[1].text.starts_with("Gateway restarted"));

    app.send(Command::NewChat);
    app.until("another chat", |v| v.active.is_empty() && v.reviews.is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_preamble_leaves_the_thought_while_the_call_runs() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: String::new(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    app.send(Command::Send("preamble".into()));
    let view = app.until("the first one", |v| last(v) == "Aku cek dulu berkasnya.").await;
    let message = view.messages.last().unwrap();
    assert!(view.streaming && message.tools[0].running);
    assert_eq!(message.thoughts[0].text, "I should look at file 0.\n\nThen decide.");
    let both = "Aku cek dulu berkasnya.\n\nKetemu, sekarang aku perbaiki.";
    let view = app.until("the second one", |v| last(v) == both).await;
    let message = view.messages.last().unwrap();
    assert!(message.tools[0].at < message.tools[1].at && message.tools[1].at == both.len());

    // The stored chat reads the same.
    let view = app.until("stored", |v| !v.streaming && v.messages.len() == 4).await;
    let texts: Vec<_> = view.messages.iter().map(|m| m.text.as_str()).collect();
    assert_eq!(
        texts,
        ["preamble", "Aku cek dulu berkasnya.", "Ketemu, sekarang aku perbaiki.", "Beres semua."]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_wiki_is_only_kept_while_it_is_shown() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: "default".into(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    app.send(Command::ShowWiki(true));
    let view = app
        .until("all chapters", |v| {
            v.wiki.chapters[..4].iter().all(|c| !c.is_empty())
                && v.wiki.chapters[4].len() == 3
                && v.wiki.chapters[5].len() == 40
        })
        .await;
    assert_eq!(view.wiki.chapters[4][2].text, "# default\n\n- Ceria\n- Jujur");
    app.send(Command::ReadSkill("skill-01".into()));
    let read = |v: &View, name: &str| v.wiki.skill.clone().filter(|(n, _)| n == name).map(|(_, text)| text);
    let view = app.until("a skill", |v| read(v, "skill-01").is_some()).await;
    assert!(read(&view, "skill-01").unwrap().unwrap().starts_with("# Isi skill-01"));
    app.send(Command::ReadSkill("skill-05".into()));
    let view = app.until("a refusal", |v| read(v, "skill-05").is_some()).await;
    assert!(read(&view, "skill-05").unwrap().is_err());

    // A chat that the list does not have goes by its name in the wiki.
    app.send(Command::Open("short".into()));
    app.until("a listed chat", |v| v.title == "Obrolan short").await;
    app.send(Command::Open("kuno".into()));
    app.until("its own title", |v| v.active == "kuno" && v.title == "Obrolan lama sekali").await;

    // An answer that comes too late does not bring it back.
    app.send(Command::ReadSkill("skill-02".into()));
    app.send(Command::ShowWiki(false));
    app.until("dropped", |v| v.wiki.chapters[5].is_empty()).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(app.views.borrow().wiki.skill.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_notice_is_not_a_message_of_the_user() {
    use icyteru_native::transcript::Role;
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: String::new(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    app.send(Command::Send("tugas".into()));
    let view = app.until("the notice", |v| !v.streaming && v.messages.len() == 4).await;
    let roles: Vec<_> = view.messages.iter().map(|m| m.role).collect();
    assert_eq!(roles, [Role::User, Role::Notice, Role::User, Role::Assistant]);
    let notice = view.messages[1].notice.as_ref().unwrap();
    assert_eq!((notice.title.as_str(), notice.about.as_str()), ("Background task finished", "npm test"));
    assert_eq!(view.messages[2].text, "udah kah?");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_thread_works_aside_and_reports_back() {
    use icyteru_native::{notice::Kind, transcript::Role};
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::KnowThreads([("lama".to_string(), "short".to_string())].into()));
    app.send(Command::Connect { creds: creds("smoke"), profile: "default".into(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    app.send(Command::Open("short".into()));
    app.until("the chat", |v| v.active == "short" && !v.messages.is_empty()).await;
    app.send(Command::NewThread {
        parent: "short".into(),
        title: "Urusan".into(),
        task: "kerjain utas".into(),
    });
    let card = |v: &View| v.messages.last().and_then(|m| m.notice.clone()).filter(|n| n.kind == Kind::Thread);
    let view = app.until("it works", |v| card(v).is_some_and(|n| n.title == "Thread working: Urusan")).await;
    // The chat itself stays open and free.
    assert_eq!((view.active.as_str(), view.streaming), ("short", false));
    assert_eq!(view.threads.values().filter(|parent| *parent == "short").count(), view.threads.len());
    assert!(view.threads.contains_key("lama"));
    app.send(Command::Send("halo".into()));
    app.until("an answer meanwhile", |v| {
        !v.streaming
            && v.messages.last().is_some_and(|m| m.role == Role::Assistant || m.notice.is_some())
            && v.messages.iter().any(|m| m.text == "halo")
    })
    .await;
    let done = |v: &View| {
        v.messages.iter().filter_map(|m| m.notice.clone()).find(|n| n.title == "Thread report: Urusan")
    };
    // Any event of another chat makes it look.
    app.send(Command::Open("long".into()));
    app.until("another chat", |v| v.active == "long").await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    app.send(Command::Send("halo".into()));
    app.until("sent there", |v| !v.streaming && v.messages.iter().any(|m| m.text == "halo")).await;
    app.send(Command::Open("short".into()));
    let view = app.until("the report", |v| v.active == "short" && done(v).is_some()).await;
    let report = done(&view).unwrap();
    assert!(report.body.starts_with("**Laporan:** utasnya beres."), "{}", report.body);
    assert!(report.about.starts_with("Laporan: utasnya") && report.body.contains("Open this thread"));

    // A branch takes everything along and is opened.
    app.send(Command::Branch("short".into()));
    let view = app.until("the branch", |v| v.active.starts_with("new") && !v.messages.is_empty()).await;
    assert_eq!(view.threads.get(&view.active).map(String::as_str), Some("short"));
    // What fails gives the task back.
    app.send(Command::Disconnect);
    app.send(Command::NewThread { parent: "short".into(), title: "x".into(), task: "jangan hilang".into() });
    let view = app.until("given back", |v| !v.restore.is_empty()).await;
    assert_eq!(view.restore[0].2.text, "jangan hilang");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_agent_can_ask_for_a_thread() {
    use icyteru_native::notice::Kind;
    let Some((_mock, mut app, creds)) = start().await else { return };
    let creds = creds("smoke");
    let shared = format!("{}/api/plugins/icyteru-push/threads", creds.url);
    app.send(Command::KnowThreads([("dari-laptop".to_string(), "short".to_string())].into()));
    app.send(Command::Connect { creds, profile: "default".into(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    // Both sides learn what the other one knew.
    app.until("the server's", |v| v.threads.contains_key("dari-server")).await;
    app.send(Command::Open("short".into()));
    app.until("the chat", |v| v.active == "short" && !v.messages.is_empty()).await;

    let web = reqwest::Client::new();
    let ask = serde_json::json!({ "id": "r1", "profile": "default", "parent": "short", "title": "Titipan", "task": "kerjain utas" });
    web.post(format!("{shared}/ask")).json(&ask).send().await.unwrap();
    let running = |v: &View| {
        v.messages
            .iter()
            .filter_map(|m| m.notice.as_ref())
            .any(|n| n.kind == Kind::Thread && n.title.ends_with(": Titipan"))
    };
    let view = app.until("it was started", running).await;
    assert_eq!(view.active, "short");
    let state: serde_json::Value = web
        .post(format!("{shared}/link"))
        .json(&serde_json::json!({ "links": {} }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let (links, request) = (&state["all"]["links"], &state["all"]["requests"][0]);
    assert_eq!((&links["dari-laptop"], &request["state"]), (&"short".into(), &"done".into()));
    assert_eq!(links[request["thread"].as_str().unwrap()], "short");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_tells_how_full_it_is() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: "default".into(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    app.send(Command::Open("short".into()));
    let view = app.until("the context", |v| v.usage.percent.is_some() && v.usage.messages > 0).await;
    assert_eq!((view.usage.percent, view.usage.limit, view.usage.messages), (Some(51), 1_000_000, 1234));
    assert_eq!(view.usage.categories.len(), 5);
    let before = view.usage.used;
    app.send(Command::Send("halo".into()));
    app.until("it grew", |v| !v.streaming && v.usage.used > before).await;
    // The next chat does not start with the numbers of the last one.
    app.send(Command::NewChat);
    app.until("empty again", |v| v.active.is_empty() && v.usage.percent.is_none()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_is_made_talked_to_and_disbanded() {
    use icyteru_native::groups::Said;
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: "default".into(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    app.send(Command::ShowGroups(true));
    app.until("nothing yet", |v| !v.groups.loading && v.groups.seats.len() == 3).await;
    let members = vec!["default".to_string(), "rin".to_string()];
    app.send(Command::MakeGroup { name: "Rapat".into(), members });
    let view = app.until("the new room", |v| v.groups.list.len() == 1 && !v.groups.room.loading).await;
    assert_eq!(view.groups.room.id, view.groups.list[0].id);
    assert_eq!(view.groups.list[0].members[1].profile, "rin");

    app.send(Command::SendGroup { text: "halo".into(), files: vec![], thread: None });
    app.until("they work", |v| v.groups.room.working && !v.groups.room.sending).await;
    let view =
        app.until("both answered", |v| !v.groups.room.working && v.groups.room.events.len() == 3).await;
    let said: Vec<_> = view.groups.room.events.iter().map(|e| e.said.clone()).collect();
    assert_eq!(said, [Said::Me, Said::Agent("default".into()), Said::Agent("rin".into())]);

    app.send(Command::SendGroup { text: "lagi".into(), files: vec![], thread: None });
    app.until("they work again", |v| v.groups.room.working).await;
    app.send(Command::StopGroup);
    app.until("stopped", |v| {
        !v.groups.room.working && v.groups.room.events.iter().any(|e| e.said == Said::Notice)
    })
    .await;

    // Reopened, the whole log is read again.
    let (id, count) = {
        let view = app.views.borrow();
        (view.groups.room.id.clone(), view.groups.room.events.len())
    };
    app.send(Command::ShowGroups(false));
    app.until("closed", |v| v.groups.list.is_empty() && v.groups.room.id.is_empty()).await;
    app.send(Command::ShowGroups(true));
    app.send(Command::OpenGroup(id.clone()));
    app.until("read again", |v| v.groups.room.events.len() == count).await;
    app.send(Command::DisbandGroup(id));
    app.until("gone", |v| v.groups.list.is_empty() && v.groups.room.id.is_empty() && !v.groups.loading).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_asks_goes_on_and_is_changed() {
    use icyteru_native::{groups, ops::Attachment};
    use serde_json::json;
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: "default".into(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    app.send(Command::ShowGroups(true));
    let members = vec!["default".to_string(), "rin".to_string()];
    app.send(Command::MakeGroup { name: "Rapat".into(), members });
    app.until("the new room", |v| v.groups.list.len() == 1 && v.groups.room.about.is_some()).await;
    let say = |text: &str| Command::SendGroup { text: text.into(), files: vec![], thread: None };

    app.send(say("minta izin"));
    let view = app.until("a question", |v| !v.groups.room.actions.is_empty()).await;
    let action = &view.groups.room.actions[0];
    assert_eq!((action.member.as_str(), action.can_allow), ("rin", true));
    assert_eq!((view.groups.room.round, view.groups.room.max_rounds), (1, 3));
    app.send(Command::ChangeGroup(vec![action.call("once").unwrap()]));
    app.until("the round is over", |v| {
        let room = &v.groups.room;
        room.actions.is_empty() && !room.working && !room.changing && room.events.len() == 3
    })
    .await;

    app.send(say("sampai batas"));
    let view = app.until("the limit", |v| v.groups.room.paused().is_some()).await;
    let talk = view.groups.room.paused().unwrap().talk.to_string();
    app.send(Command::ChangeGroup(vec![("groups.continue", json!({ "discussion_event_id": talk }))]));
    app.until("it went on", |v| v.groups.room.working && v.groups.room.paused().is_none()).await;
    app.until("over again", |v| !v.groups.room.working).await;

    // A file goes along and comes back whole.
    let file = Attachment { name: "a.txt".into(), mime: "text/plain".into(), bytes: b"isi".to_vec().into() };
    app.send(Command::SendGroup { text: String::new(), files: vec![file], thread: Some(talk.clone()) });
    let view = app.until("the file", |v| v.groups.room.events.iter().any(|e| !e.files.is_empty())).await;
    let event = view.groups.room.events.iter().find(|e| !e.files.is_empty()).unwrap();
    assert_eq!((event.thread.as_str(), event.files[0].name.as_str()), (talk.as_str(), "a.txt"));
    let target = std::env::temp_dir().join(format!("group-{}.txt", std::process::id()));
    let (event, file) = (event.id.clone(), event.files[0].id.clone());
    app.send(Command::SaveGroupFile { event, file, target: target.clone() });
    app.until("saved", |v| v.notice.contains("Saved to")).await;
    assert_eq!(std::fs::read(&target).unwrap(), b"isi");
    let _ = std::fs::remove_file(target);

    let view = app.until("quiet", |v| !v.groups.room.working && v.groups.room.sent == 3).await;
    let room = &view.groups.room;
    let more = groups::reseat(&room.seats, &["default".into(), "rin".into(), "simpan".into()]);
    app.send(Command::ChangeGroup(vec![
        (
            "groups.members.update",
            json!({ "event_id": "m", "expected_revision": room.revision, "members": more }),
        ),
        ("groups.rename", json!({ "event_id": "n", "name": "Baru" })),
    ]));
    app.until("changed", |v| v.groups.list[0].name == "Baru" && v.groups.list[0].members.len() == 3).await;

    // A refusal is told and stays to be read.
    let stale = json!({ "event_id": "o", "expected_revision": 1, "members": more });
    app.send(Command::ChangeGroup(vec![("groups.members.update", stale)]));
    app.until("refused", |v| !v.groups.room.failed.is_empty() && !v.groups.room.changing).await;
    tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
    assert!(!app.views.borrow().groups.room.failed.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pet_is_chosen_resized_and_put_away() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::PetDensity(1.5));
    app.send(Command::Connect { creds: creds("smoke"), profile: "default".into(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    assert!(app.views.borrow().pet.is_none());
    app.send(Command::ShowPets(true));
    app.until("the list", |v| v.pets.list.len() == 304 && !v.pets.loading).await;
    for slug in ["boba", "cat", "dog", "pet-1", "pet-2", "pet-3", "boba"] {
        app.send(Command::PetThumb(slug.into()));
    }
    app.until("six pictures", |v| v.pets.thumbs.len() == 6 && v.pets.thumbs.values().all(Option::is_some))
        .await;

    app.send(Command::UsePet("linnea-2".into()));
    let view = app.until("the pet", |v| v.pet.is_some() && v.pets.busy.is_empty()).await;
    assert_eq!(view.pet.as_ref().unwrap().name, "Linnea");
    assert_eq!((view.pets.active.as_str(), view.pets.enabled), ("linnea-2", true));
    assert!(view.pets.list.iter().any(|p| p.slug == "linnea-2" && p.installed));

    app.send(Command::PetScale(0.5));
    app.until("a larger one", |v| v.pet.as_ref().is_some_and(|p| p.scale == 0.5)).await;
    app.send(Command::ShowPets(false));
    app.until("the list is gone", |v| v.pets.list.is_empty() && v.pets.thumbs.is_empty()).await;
    app.send(Command::ShowPet(false));
    app.until("put away", |v| v.pet.is_none()).await;
    app.send(Command::ShowPet(true));
    app.until("back", |v| v.pet.as_ref().is_some_and(|p| p.slug == "linnea-2")).await;

    app.send(Command::RemovePet("linnea-2".into()));
    app.until("removed", |v| v.pet.is_none()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn folders_and_changes_are_looked_up() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    let read = |app: &Harness, path: &str| {
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.send(Command::Read(path.into(), Box::new(move |answer| drop(tx.send(answer)))));
        rx
    };
    assert!(read(&app, "/api/fs/list?path=/home/u").await.unwrap().is_err());

    app.send(Command::Connect { creds: creds("smoke"), profile: "default".into(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    app.send(Command::Open("short".into()));
    app.until("where it works", |v| v.place.folder == "/home/u/repo-lepas").await;
    let list = read(&app, "/api/fs/list?path=/home/u/repo-lepas").await.unwrap().unwrap();
    assert_eq!(list["entries"][0]["name"], "src");
    let changes = read(&app, "/api/git/review/list?path=/home/u/repo-lepas&scope=uncommitted").await.unwrap();
    assert_eq!(changes.unwrap()["files"].as_array().unwrap().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_stop_at_a_question_or_a_mistake() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: "default".into(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    let write = |app: &Harness, changes: Vec<Change>| {
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.send(Command::Write(changes, Box::new(move |answer| drop(tx.send(answer)))));
        rx
    };
    let set = |scope: &str, task: &str, sure: bool| {
        let body = serde_json::json!({ "scope": scope, "task": task, "provider": "opencode-go", "model": "glm-5",
            "confirm_expensive_model": sure });
        Change::Post("/api/model/set".into(), body)
    };
    let fallbacks = serde_json::json!({ "config": { "fallback_providers": [] }, "profile": "default" });
    let config = Change::Put("/api/config".into(), fallbacks);

    let asked = write(&app, vec![set("main", "", false), config.clone()]).await.unwrap().unwrap();
    assert_eq!((asked.len(), &asked[0]["confirm_required"]), (1, &serde_json::json!(true)));
    let done = write(&app, vec![set("main", "", true), config, set("auxiliary", "mcp", true)]).await.unwrap();
    assert_eq!(done.unwrap().len(), 3);
    let error = write(&app, vec![set("auxiliary", "nope", true)]).await.unwrap().unwrap_err();
    assert!(error.contains("unknown"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_the_agent_shows_is_noted() {
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: "default".into(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    app.send(Command::Send("buka /home/u/a.md".into()));
    let view = app.until("shown", |v| v.shown.is_some()).await;
    let first = view.shown.clone().unwrap();
    assert_eq!((first.number, first.place.as_str()), (1, "/home/u/a.md"));
    app.until("over", |v| !v.streaming).await;
    // The same file again is news too.
    app.send(Command::Send("buka /home/u/a.md".into()));
    app.until("shown again", |v| v.shown.as_ref().is_some_and(|shown| shown.number == 2)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn notes_are_kept_and_an_agent_is_made() {
    use icyteru_native::diary::{self, Work};
    let Some((_mock, mut app, creds)) = start().await else { return };
    app.send(Command::Connect { creds: creds("smoke"), profile: "default".into(), saved: false });
    app.until("ready", |v| v.phase == Phase::Ready).await;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let work = |app: &Harness, work: Work| {
        let tx = tx.clone();
        app.send(Command::Diary(work, Box::new(move |notes| drop(tx.send(notes)))));
    };
    // There is no folder yet.
    work(&app, Work::Load);
    assert_eq!(rx.recv().await.unwrap(), Ok(vec![]));
    let (one, two) = (diary::note("Satu\nisi"), diary::note("Dua"));
    // At once, and still neither is lost.
    work(&app, Work::Put(one.clone()));
    work(&app, Work::Put(two.clone()));
    rx.recv().await.unwrap().unwrap();
    assert_eq!(rx.recv().await.unwrap().unwrap().len(), 2);
    // What fails leaves the file as it was.
    work(&app, Work::Put(diary::Note { body: "tolak".into(), ..one.clone() }));
    assert!(rx.recv().await.unwrap().unwrap_err().contains("Disk full"));
    work(&app, Work::Drop(two));
    assert_eq!(rx.recv().await.unwrap(), Ok(vec![one]));

    let params = serde_json::json!({ "name": "rin-kecil", "description": "", "clone_from": null,
        "soul": "# Rin Kecil", "no_skills": false, "share_auth": true, "mirror_credentials": true });
    let (tx, rx) = tokio::sync::oneshot::channel();
    let done = Box::new(move |made| drop(tx.send(made)));
    app.send(Command::MakeAgent { params, title: "Rin Kecil".into(), done });
    assert_eq!(rx.await.unwrap(), Ok(vec!["No key for the model yet.".to_string()]));
    app.until("listed", |v| v.profiles.iter().any(|p| p.name == "rin-kecil" && p.label == "Rin Kecil")).await;
}
